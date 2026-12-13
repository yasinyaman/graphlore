"""graph.json loading + schema-tolerant node/edge/traversal helpers.

Pure graph-data utilities with no dependency on the MCP surface; reads the project
location from :mod:`graphlore.config`.
"""
from __future__ import annotations

import contextlib
import copy
import difflib
import functools
import gc
import json
import re
import threading
from collections import Counter, deque
from collections.abc import Callable, Iterable, Iterator, Sequence
from pathlib import Path
from typing import Any, NamedTuple

from . import config, engine


def _out_dir() -> Path:
    return config.out_dir(config.PROJECT_DIR)


def _graph_path() -> Path:
    return _out_dir() / "graph.json"


# Parsed graph.json cache, keyed by path -> (mtime, data). Avoids re-parsing a
# multi-MB graph on every tool call; keyed on path (not just mtime) so distinct
# graphs in tests can't collide on a coarse-resolution mtime.
_GRAPH_CACHE: dict[str, tuple[float, dict[str, Any]]] = {}
# id(nodes list) -> (nodes, the graph's `graph` header): lets helpers that get
# only the node list (resolve.py) ask which engine wrote it. Identity-guarded
# like the other id-keyed caches.
_GRAPH_META: dict[int, tuple[list, dict[str, Any]]] = {}
_GRAPH_META_MAX = 8
# How many source files the graph loaded last names: the per-file caches
# (spans.py's `_cached_file_analysis`) hold twice that, so that a tool reading
# every file of a large repository finds them still cached for the next tool.
_LOADED_FILES = 0


def _load_graph() -> dict[str, Any] | str:
    """Load graph.json (cached by path+mtime); return an error message if missing.

    With ``GRAPHLORE_GRAPHS`` set, the other projects' graphs are read with it
    as one (``_combined``)."""
    gp = _graph_path()
    if not gp.exists():
        return (
            f"ERROR: {gp} not found. Run the graphlore_build tool first "
            f"(project directory: {config.PROJECT_DIR})."
        )
    main = _read_graph_file(gp)
    if isinstance(main, str):
        return main
    try:
        extras = config.extra_graphs()
    except ValueError as e:
        return f"ERROR: GRAPHLORE_GRAPHS: {e}"
    return _combined(main, extras) if extras else main


def _read_graph_file(gp: Path) -> dict[str, Any] | str:
    """One graph.json, parsed (cached by path+mtime), or an error message."""
    try:
        mtime = gp.stat().st_mtime
        key = str(gp)
        cached = _GRAPH_CACHE.get(key)
        if cached is not None and cached[0] == mtime:
            return cached[1]
        # the native engine reads it a piece at a time (engine.load_json);
        # without it, or on a file it cannot read, the whole text is parsed
        data = engine.load_json(gp)
        if data is None:
            data = json.loads(gp.read_text(encoding="utf-8"))
        if not isinstance(data, dict):
            # Callers guard errors with isinstance(graph, str), so any valid-JSON
            # non-object (a top-level array/string/number) must become an error
            # string here — not leak through and AttributeError inside every tool.
            return f"ERROR: graph.json must be a JSON object, not {type(data).__name__}"
        _GRAPH_CACHE[key] = (mtime, data)
        _thaw()
        _remember_meta(data)
        _count_files(data)
        return data
    except json.JSONDecodeError as e:
        return f"ERROR: failed to parse graph.json: {e}"
    except (OSError, UnicodeDecodeError) as e:
        # stat/read can fail mid-rebuild (file swapped between exists() and stat)
        # or on undecodable bytes; both are "graph unavailable", not a crash.
        return f"ERROR: failed to read graph.json: {e}"


# The graphs GRAPHLORE_GRAPHS reads as one, keyed on every file's path and mtime.
_COMBINED_CACHE: dict[tuple, dict[str, Any]] = {}
_COMBINED_MAX = 4
# What separates a package's name from the module path an import names after it.
_MODULE_SEPS = re.compile(r"\.|/|::|\\")


def _slug(s: str) -> str:
    """The engine's ``ids::slug``: lower-case alphanumeric words joined by
    ``_`` (``?`` and ``!`` spelled out), as external node ids are made."""
    words: list[str] = []
    word = ""
    for ch in s:
        if ch.isalnum():
            word += ch.lower()
            continue
        if word:
            words.append(word)
            word = ""
        if ch in "?!":
            words.append("pred" if ch == "?" else "bang")
    if word:
        words.append(word)
    return "_".join(words)


def _marked_external(n: dict) -> bool:
    """A node the engine marked external (an imported package or module): the
    same id in two graphs is the same thing."""
    return _node_type(n) == "external" or n.get("external") is True


def _combined(main: dict[str, Any], extras: list[tuple[str, Path]]) -> dict[str, Any]:
    """``main`` and the graphs ``extras`` name, read as one graph.

    Each other graph's nodes get ``<name>/`` before their id and file (its
    communities a number past the ones before it), and ``from_graph``; an
    external node with the same id in two graphs is one node. An import of a
    package another graph declares (a ``type: "package"`` node of the same
    ecosystem whose name, as the engine slugs it, is the import's or leads it)
    is joined to that package: the edge to the external node goes to the
    package instead and keeps the external's id in ``via_external``. A graph
    that cannot be read is reported under ``graph.graphs`` and left out. Nothing
    is resolved across graphs beyond that: a workspace built as one is."""
    key: list[Any] = [str(_graph_path()), _mtime(_graph_path())]
    parts: list[tuple[str, Path, dict[str, Any] | str]] = []
    for name, folder in extras:
        gp = config.out_dir(folder) / "graph.json"
        got: dict[str, Any] | str
        if (config.PROJECT_DIR / name).exists():
            got = (f"'{name}' is also a file or folder of this project: name the "
                   "graph otherwise")
        elif not gp.is_file():
            got = f"{gp} not found: build that project first (graphlore build in {folder})"
        else:
            got = _read_graph_file(gp)
        parts.append((name, folder, got))
        key += [name, str(folder), _mtime(gp), got if isinstance(got, str) else ""]
    cache_key = tuple(key)
    hit = _COMBINED_CACHE.get(cache_key)
    if hit is not None:
        return hit
    m_nodes, m_edges = _nodes_edges(main)
    nodes: list[dict] = list(m_nodes)
    edges: list[dict] = list(m_edges)
    ids = {_node_id(n) for n in nodes}
    owner: dict[str, str] = {}  # node id -> the graph it came from ("" for this one)
    next_community = _next_community(m_nodes)
    info: dict[str, Any] = {}
    for name, folder, g in parts:
        if isinstance(g, str):
            info[name] = {"dir": str(folder), "error": g.removeprefix("ERROR: ")}
            continue
        g_nodes, g_edges = _nodes_edges(g)
        offset = next_community
        renamed: dict[str, str] = {}
        added = 0
        for n in g_nodes:
            nid = _node_id(n)
            if _marked_external(n):
                renamed[nid] = nid
                if nid not in ids:
                    ids.add(nid)
                    nodes.append(n)
                continue
            new = dict(n)
            new["id"] = renamed[nid] = f"{name}/{nid}"
            for k in ("file", "path", "source_file"):
                if new.get(k):
                    new[k] = f"{name}/{new[k]}"
            c = n.get("community", n.get("cluster"))
            if isinstance(c, int) and not isinstance(c, bool):
                new["community"] = c + offset
                next_community = max(next_community, c + offset + 1)
            new["from_graph"] = name
            owner[new["id"]] = name
            ids.add(new["id"])
            nodes.append(new)
            added += 1
        for e in g_edges:
            s, t = _edge_ends(e)
            new = {k: v for k, v in e.items() if k not in ("from", "to", "src", "dst")}
            new["source"], new["target"] = renamed.get(s, f"{name}/{s}"), \
                renamed.get(t, f"{name}/{t}")
            if new.get("source_file"):
                new["source_file"] = f"{name}/{new['source_file']}"
            edges.append(new)
        raw_header = g.get("graph")
        header: dict[str, Any] = raw_header if isinstance(raw_header, dict) else {}
        info[name] = {"dir": str(folder), "nodes": added, "edges": len(g_edges),
                      "built_at_commit": g.get("built_at_commit"),
                      "engine_version": header.get("engine_version"),
                      "community_offset": offset}
    joined = _join_packages(nodes, edges, owner)
    if joined["edges"]:
        # an external every edge of which now goes to the package stands for nothing
        used = {x for e in edges for x in _edge_ends(e)}
        nodes = [n for n in nodes if not _marked_external(n) or _node_id(n) in used]
    raw_meta = main.get("graph")
    meta: dict[str, Any] = dict(raw_meta) if isinstance(raw_meta, dict) else {}
    meta["graphs"] = info
    meta["graphs_joined"] = joined
    out = {k: v for k, v in main.items() if k not in ("nodes", "vertices", "edges", "links")}
    out.update(graph=meta, nodes=nodes, links=edges)
    if len(_COMBINED_CACHE) >= _COMBINED_MAX:
        _COMBINED_CACHE.pop(next(iter(_COMBINED_CACHE)), None)
    _COMBINED_CACHE[cache_key] = out
    _remember_meta(out)
    return out


def _mtime(p: Path) -> float | None:
    try:
        return p.stat().st_mtime
    except OSError:
        return None


def _next_community(nodes: list[dict]) -> int:
    ints = [c for n in nodes for c in [n.get("community", n.get("cluster"))]
            if isinstance(c, int) and not isinstance(c, bool)]
    return max(ints) + 1 if ints else 0


def _join_packages(nodes: list[dict], edges: list[dict], owner: dict[str, str]
                   ) -> dict[str, Any]:
    """Point each edge from one graph to an external package another graph
    declares at that package's node; what was joined, and what was not."""
    packages: dict[tuple[str, str], list[str]] = {}
    for n in nodes:
        if _node_type(n) == "package" and n.get("ecosystem"):
            k = (str(n["ecosystem"]), _slug(_node_label(n)))
            packages.setdefault(k, []).append(_node_id(n))
    ambiguous = sorted(f"{eco}:{name}" for (eco, name), v in packages.items() if len(v) > 1)
    target: dict[str, str] = {}
    for n in nodes:
        if not _marked_external(n) or not n.get("ecosystem"):
            continue
        label, eco = _node_label(n), str(n["ecosystem"])
        cuts = [m.start() for m in _MODULE_SEPS.finditer(label)] + [len(label)]
        for cut in cuts:  # the shortest leading name a package has
            found = packages.get((eco, _slug(label[:cut])))
            if found and len(found) == 1:
                target[_node_id(n)] = found[0]
                break
    rewired = 0
    linked: set[str] = set()
    for e in edges:
        s, t = _edge_ends(e)
        pkg = target.get(t)
        if pkg is None or owner.get(s, "") == owner.get(pkg, ""):
            continue  # not an external package, or the package's own graph
        e["via_external"] = t
        e["target"] = pkg
        rewired += 1
        linked.add(pkg)
    return {"edges": rewired, "packages": sorted(linked), "ambiguous": ambiguous}


# The collector during a tool call (`_collector_paused`). A first call on a large
# graph builds millions of small tuples and lists; each time the collector runs
# meanwhile it walks every container still alive, the graph's millions of dicts
# among them. Paused for the call, then one collection and `gc.freeze()` at its
# end: what the call built and kept (the caches) moves to the permanent
# generation, which the collector never walks again, and no deferred collection
# lands on the next call. A frozen object that later becomes cyclic garbage is
# never collected, so a new graph (`_load_graph`) or project thaws them all.
_GC_LOCK = threading.Lock()
_GC_DEPTH = 0
_GC_WAS_ENABLED = False


@contextlib.contextmanager
def _collector_paused() -> Iterator[None]:
    """Pause the cyclic collector for the block; collect and freeze at its end.

    Nested and concurrent blocks (threads of the HTTP transport) share one pause:
    the last to leave collects, freezes and turns the collector back on, and only
    if it was on when the first entered. ``GRAPHLORE_GC_PAUSE=0`` leaves the
    collector alone."""
    global _GC_DEPTH, _GC_WAS_ENABLED
    if config.env("GC_PAUSE") == "0":
        yield
        return
    with _GC_LOCK:
        if _GC_DEPTH == 0:
            _GC_WAS_ENABLED = gc.isenabled()
            gc.disable()
        _GC_DEPTH += 1
    try:
        yield
    finally:
        with _GC_LOCK:
            _GC_DEPTH -= 1
            if _GC_DEPTH == 0:
                try:
                    if _GC_WAS_ENABLED:
                        gc.collect()
                        gc.freeze()
                finally:
                    if _GC_WAS_ENABLED:
                        gc.enable()


def _thaw() -> None:
    """Hand what earlier calls froze back to the collector (a new graph or project):
    the next call's collection is a full one, then it freezes again."""
    gc.unfreeze()


def _count_files(data: dict[str, Any]) -> None:
    global _LOADED_FILES
    nodes = data.get("nodes") or data.get("vertices")
    if isinstance(nodes, list):
        _LOADED_FILES = len({f for n in nodes if isinstance(n, dict) and (f := _node_file(n))})


def _remember_meta(data: dict[str, Any]) -> None:
    nodes = data.get("nodes") or data.get("vertices")
    meta = data.get("graph")
    if not isinstance(nodes, list) or not isinstance(meta, dict):
        return
    if id(nodes) not in _GRAPH_META and len(_GRAPH_META) >= _GRAPH_META_MAX:
        _GRAPH_META.pop(next(iter(_GRAPH_META)), None)  # FIFO
    _GRAPH_META[id(nodes)] = (nodes, meta)


def _graph_meta(nodes: list) -> dict[str, Any]:
    """The `graph` header of the loaded graph these nodes came from ({} if none)."""
    entry = _GRAPH_META.get(id(nodes))
    return entry[1] if entry is not None and entry[0] is nodes else {}


def _native_concurrency(nodes: list) -> bool:
    """Whether the native engine wrote this graph's concurrency context (schema
    8 on): `concurrent` / `locked` / `unsafe` on `reads` / `writes` edges,
    `sync` / `guarded_by` on state nodes, `spawns` edges."""
    meta = _graph_meta(nodes)
    try:
        return meta.get("engine") == "graphlore" and int(meta.get("schema_version", 0)) >= 8
    except (TypeError, ValueError):
        return False


def _native_routes(nodes: list) -> bool:
    """Whether the native engine wrote this graph's routes (schema 5 on): route
    nodes with their full paths, `handles` and `http_calls` edges."""
    meta = _graph_meta(nodes)
    try:
        return meta.get("engine") == "graphlore" and int(meta.get("schema_version", 0)) >= 5
    except (TypeError, ValueError):
        return False


def _nodes_edges(graph: dict[str, Any]) -> tuple[list[dict], list[dict]]:
    """Schema-tolerant node/edge extraction."""
    nodes = graph.get("nodes") or graph.get("vertices") or []
    edges = graph.get("edges") or graph.get("links") or []
    return nodes, edges


def _first_present(d: dict, keys: tuple[str, ...]) -> Any:
    """First value among ``keys`` that is present and non-empty.

    Key-presence based, NOT an ``or``-chain: a falsy-but-valid value (integer id
    ``0`` in a networkx node-link export) must win, not fall through to the next
    key or a ``"?"`` placeholder.
    """
    for k in keys:
        v = d.get(k)
        if v is not None and v != "":
            return v
    return None


def _node_id(n: dict) -> str:
    v = _first_present(n, ("id", "name", "label"))
    return "?" if v is None else str(v)


def _node_label(n: dict) -> str:
    v = _first_present(n, ("label", "name", "id"))
    return "?" if v is None else str(v)


def _node_line(n: dict) -> Any:
    """Source line across schema variants.

    graphify stores the line as ``source_location`` like ``"L295"`` (or a range
    ``"L295-L312"``); other graph schemas use line/lineno/start_line.
    """
    for k in ("line", "lineno", "start_line"):
        v = n.get(k)
        if v not in (None, ""):
            return v
    digits = ""
    for ch in str(n.get("source_location") or "").lstrip("Ll"):
        if ch.isdigit():
            digits += ch
        else:
            break
    return int(digits) if digits else ""


def _node_file(n: dict) -> str:
    """Source file of a node across schema variants (file / path / source_file).

    Empty string when the node carries no source file (external-source / concept
    nodes), so callers can skip nodes that don't correspond to a file on disk.
    """
    v = _first_present(n, ("file", "path", "source_file"))
    return "" if v is None else str(v)


def _node_rows(nodes: list[dict]) -> Iterator[tuple[str, str, str, Any]]:
    """``(_node_id(n), _node_label(n), _node_file(n), _node_line(n))`` of each
    node, in order: the accessors inlined for the keys every graph graphlore
    builds uses (`id`, `label`, `source_file`, `source_location`), the other
    spellings asked as they would be, and each `source_location` read once.
    A pass over a million nodes is most of what building the search overlay
    took."""
    lines: dict[Any, Any] = {}
    for n in nodes:
        get = n.get
        i = get("id")
        if i is None or i == "":
            i = _first_present(n, ("name", "label"))
        lab = get("label")
        if lab is None or lab == "":
            lab = _first_present(n, ("name", "id"))
        f = get("file")
        if f is None or f == "":
            f = get("path")
            if f is None or f == "":
                f = get("source_file")
                if f == "":
                    f = None
        if "line" in n or "lineno" in n or "start_line" in n:
            line = _node_line(n)
        else:
            loc = get("source_location")
            try:
                line = lines[loc]
            except KeyError:
                line = lines[loc] = _node_line({"source_location": loc})
            except TypeError:  # unhashable: read as it is
                line = _node_line(n)
        yield ("?" if i is None else i if type(i) is str else str(i),
               "?" if lab is None else lab if type(lab) is str else str(lab),
               "" if f is None else f if type(f) is str else str(f),
               line)


def _edge_ends(e: dict) -> tuple[str, str]:
    s = _first_present(e, ("source", "from", "src"))
    t = _first_present(e, ("target", "to", "dst"))
    return ("?" if s is None else str(s), "?" if t is None else str(t))


def _edge_rel(e: dict) -> str:
    v = _first_present(e, ("relation", "label", "type"))
    return "->" if v is None else str(v)


def _node_type(n: dict) -> str:
    """What kind of thing a node is: ``type`` where the schema has it, else
    graphify >= 0.9's ``file_type`` (code / document / concept / rationale)."""
    v = n.get("type") or n.get("file_type")
    return "" if v is None else str(v)


def _is_declaration(n: dict) -> bool:
    """A C/C++ prototype, or a method declared in its class: a node whose body is
    another node's, the one a use of its name resolves to. The native engine
    marks it ``declaration`` (0.5.84 on); a graph an earlier engine built has no
    such mark, and every node reads as a definition there."""
    return n.get("declaration") is True


def _declared_definitions(nodes: list[dict]) -> set[tuple[str, str]]:
    """(language family, qualname) of every code node that is no declaration:
    a declaration of one of these has its definition in the graph."""
    out: set[tuple[str, str]] = set()
    family: dict[str, str] = {}  # once per file
    for n in nodes:
        qual = n.get("qualname")
        if qual and n.get("declaration") is not True:  # _is_declaration
            f = _node_file(n)
            fam = family.get(f)
            if fam is None:
                fam = family[f] = _lang_family(f) or ""
            out.add((fam, str(qual)))
    return out


def _has_definition(n: dict, defined: set[tuple[str, str]]) -> bool:
    """A declaration whose definition (same language family and qualname) is a
    node of the graph: the two are one function, and the definition stands for it."""
    qual = n.get("qualname")
    return (_is_declaration(n) and bool(qual)
            and ((_lang_family(_node_file(n)) or ""), str(qual)) in defined)


def _bare_name(label: str) -> str:
    """``.dump()`` -> ``dump``, ``helper()`` -> ``helper``, ``TableSchema`` -> itself.

    A scope written with ``::`` (Ruby ``Faraday::Utils::Headers``, C++ / PHP
    ``Session::SetOption()``) is dropped like a dotted one. Only the part before a
    ``<`` is cut, so type arguments (``Callback<a.B>``) and ``operator<<`` survive.
    """
    name = label.strip()
    if name.endswith("()"):
        name = name[:-2]
    head, lt, tail = name.lstrip(".").partition("<")
    if not head:  # `<anonymous>`, `<init>`: nothing to cut
        return name.lstrip(".")
    return head.replace("::", ".").rsplit(".", 1)[-1] + lt + tail


def _is_surprise_edge(e: dict) -> bool:
    """A genuinely flagged surprise edge.

    Note: an "inferred" confidence (graphify's EXTRACTED/INFERRED/AMBIGUOUS) is
    NOT a surprise — only an explicit surprise flag or type counts. Used by both
    graphlore_overview and graphlore_surprises so they agree on one definition.
    """
    return bool(
        e.get("surprise")
        or e.get("is_surprise")
        or str(e.get("type", "")).lower() == "surprise"
    )


# --- shared state ------------------------------------------------------------


# How far a call path between two definitions sharing state is looked for.
_CALL_PATH_HOPS = 6
# Pairs listed per shared state row.
_SHARED_PAIRS_LIMIT = 10


def _in_test_code(n: dict) -> bool:
    """A node of a test file, or one the native engine marked as test code
    inside a source file (`test`: a Rust `#[cfg(test)]` module)."""
    f = _node_file(n)
    return n.get("test") is True or (bool(f) and _is_test_path(f))


def _engine_pairs(state: dict) -> dict[frozenset[str], tuple[str, int | None]]:
    """The pairs the native engine listed on a state node (`coupling.listed`,
    rows of `[writer, other, hops, forward]`): pair -> (the end its call path
    starts at, hops), hops None for a hidden pair. Empty when the node carries
    none, and a pair missing from a cut list is simply not answered."""
    coupling = state.get("coupling")
    rows = coupling.get("listed") if isinstance(coupling, dict) else None
    out: dict[frozenset[str], tuple[str, int | None]] = {}
    for row in rows if isinstance(rows, list) else []:
        if not (isinstance(row, list) and len(row) == 4):
            continue
        writer, other, n, forward = row
        if isinstance(writer, str) and isinstance(other, str):
            hidden = not isinstance(n, int) or isinstance(n, bool)
            out[frozenset((writer, other))] = (
                writer if forward or hidden else other, None if hidden else n)
    return out


# id(edges) -> (edges, their call adjacency, each node's hop distances over it
# as far as they were asked): the call paths of shared state, the same for
# every call on one graph. Identity-guarded like _ADJ_CACHE.
_CALL_REACH_CACHE: dict[int, tuple[list[dict], _Adj, dict[str, dict[str, int]]]] = {}


def _call_reach(edges: list[dict]) -> tuple[_Adj, dict[str, dict[str, int]]]:
    """The adjacency a call path of shared state walks (calls, dispatch and
    HTTP), built on the first pair the graph does not answer, and the hop
    distances found on it so far."""
    cached = _CALL_REACH_CACHE.get(id(edges))
    if cached is not None and cached[0] is edges:
        return cached[1], cached[2]
    adj = _relation_adjacency(edges, _CALL_RELATIONS | {"dispatches_to"} | _HTTP_RELATIONS)
    if id(edges) not in _CALL_REACH_CACHE and len(_CALL_REACH_CACHE) >= _ADJ_CACHE_MAX:
        _CALL_REACH_CACHE.pop(next(iter(_CALL_REACH_CACHE)), None)  # FIFO
    _CALL_REACH_CACHE[id(edges)] = (edges, adj, {})
    return adj, _CALL_REACH_CACHE[id(edges)][2]


def _shared_state(
    nodes: list[dict], edges: list[dict], labels: Any = None,
    call_edges: list[dict] | None = None,
    coupled: Callable[[str, str], tuple[int, float] | None] | None = None,
    named: int | None = None,
) -> list[dict]:
    """Variables, fields and resources that code in one file writes and code in
    another file reads or writes: implicit coupling, strongest first.

    Each pair of a writer and another definition touching the state says
    whether a call path joins them (`call_path`, either way, over calls,
    dispatch and HTTP, within 6 hops) and whether their files change together.
    The call path is the native engine's answer where the state node carries
    one (`coupling.listed`, schema 6 on); otherwise it is looked for here, on
    `call_edges` — the graph's edges by default. `co_change` comes from
    `coupled(file_a, file_b)`, the git history). A score per state node: +2 when
    some pair has no call path between them (a hidden pair), +2 when the
    touching files sit in different top-level directories, +1 when they are in
    different communities, +2 when the files of a hidden pair change together.
    Test code is left out (a test setting a global is how tests work) unless
    the state itself is test code. With `named`, the state of only the first
    `named` rows is named, the rest keep node ids and the order of their
    scores alone, and every row keeps its writers, readers and pairs as node
    ids, for the caller to name the ones it lists (an ambiguous name is
    qualified by reading its file: a caller that lists a few asks for no more).
    """
    byid = {_node_id(n): n for n in nodes}
    name = (lambda i: labels.get(i, i)) if labels is not None else (
        lambda i: _node_label(byid[i]) if i in byid else i)
    readers: dict[str, set[str]] = {}
    writers: dict[str, set[str]] = {}
    for s, t, rel in _edge_table(edges):
        if rel in _STATE_RELATIONS:
            (writers if rel == "writes" else readers).setdefault(t, set()).add(s)
    walked = call_edges if call_edges is not None else edges

    def hops(a: str, b: str) -> int | None:
        adj, reach = _call_reach(walked)
        got = reach.get(a)
        if got is None:
            got = reach[a] = _hop_distances(adj, a, _CALL_PATH_HOPS)
        return got.get(b)

    def call_path(w: str, o: str, known: dict[frozenset[str], Any]) -> dict | None:
        """How a call path joins the two, or None for a hidden pair."""
        got = known.get(frozenset((w, o)))
        if got is not None:
            start, n = got
            return None if n is None else {
                "direction": "a→b" if start == w else "b→a", "hops": n}
        ab, ba = hops(w, o), hops(o, w)
        return ({"direction": "a→b", "hops": ab} if ab is not None
                else {"direction": "b→a", "hops": ba} if ba is not None else None)

    out: list[dict] = []
    for sid, ws in writers.items():
        state = byid.get(sid)
        if state is None:
            continue
        test_state = _in_test_code(state)

        def keep(i: str, test_state: bool = test_state) -> bool:
            n = byid.get(i)
            return n is not None and bool(_node_file(n)) and (
                test_state or not _in_test_code(n))

        ws_kept = sorted(i for i in ws if keep(i))
        rs_kept = sorted(i for i in readers.get(sid, set()) - ws if keep(i))
        touch = ws_kept + rs_kept
        if not ws_kept or len(touch) < 2:
            continue
        file_of = {i: _node_file(byid[i]) for i in touch}
        files = sorted(set(file_of.values()))
        if len(files) < 2:
            continue
        why: list[str] = []
        score = 1
        file_pairs = [(file_of[w], file_of[o]) for w in ws_kept for o in touch
                      if file_of[o] != file_of[w]]
        pairs: list[dict] = []
        seen: set[frozenset[str]] = set()
        known = _engine_pairs(state)
        for w in ws_kept:
            for o in touch:
                if o == w or frozenset((w, o)) in seen:
                    continue
                seen.add(frozenset((w, o)))
                path = call_path(w, o, known)
                cc = (coupled(file_of[w], file_of[o])
                      if coupled is not None and file_of[w] != file_of[o] else None)
                pairs.append({
                    "writer": w, "other": o,
                    "effect": "both write it" if o in ws else "the other reads what it writes",
                    "call_path": path,
                    "co_change": {"commits": cc[0], "degree": round(cc[1], 2)} if cc else None,
                })
        hidden = [p for p in pairs if p["call_path"] is None]
        co_hidden = [p for p in hidden if p["co_change"]]
        if hidden:
            score += 2
            why.append(f"{len(hidden)} of {len(pairs)} pair(s) share it with no call "
                       "path between them")
        elif pairs:
            why.append("every pair is joined by a call path as well")
        if any(_top_dir(a) != _top_dir(b) for a, b in file_pairs):
            score += 2
            why.append("crosses top-level directories")
        comm = {i: byid[i].get("community", byid[i].get("cluster")) for i in touch}
        if len({c for c in comm.values() if c is not None}) > 1:
            score += 1
            why.append("touched from more than one community")
        if co_hidden:
            score += 2
            why.append(f"{len(co_hidden)} hidden pair(s) whose files change together")
        pairs.sort(key=lambda p: (p["call_path"] is not None, p["co_change"] is None))
        row_pairs = pairs[:_SHARED_PAIRS_LIMIT]
        extra: dict[str, Any] = {}
        if len(pairs) > len(row_pairs):
            extra["pairs_left_out"] = len(pairs) - len(row_pairs)
        out.append({
            "state": sid,
            "kind": str(state.get("kind") or state.get("resource") or _node_type(state) or ""),
            "file": _node_file(state) or None,
            "writers": ws_kept,
            "readers": rs_kept,
            "files": len(files),
            "score": score,
            "strength": "strong" if score >= 5 else "medium" if score >= 3 else "weak",
            "why": why,
            "pairs": row_pairs,
            "hidden_pairs": len(hidden),
            "co_changing_pairs": len(co_hidden),
            **extra,
        })
    def rank(r: dict) -> tuple[int, int, int]:
        return -r["score"], -r["files"], -len(r["writers"])

    out.sort(key=rank)
    # the rows that can be among the first `named`: the ties of the last one too
    listed = len(out) if named is None else min(max(0, named), len(out))
    cut = 0
    if listed:
        last = rank(out[listed - 1])
        cut = listed
        while cut < len(out) and rank(out[cut]) == last:
            cut += 1
    head = out[:cut]
    for r in head:
        r["state"] = name(r["state"])
    head.sort(key=lambda r: (*rank(r), r["state"]))
    out[:cut] = head
    for r in out if named is None else ():
        r["writers"] = [name(i) for i in r["writers"]]
        r["readers"] = [name(i) for i in r["readers"]]
        for p in r["pairs"]:
            p["writer"], p["other"] = name(p["writer"]), name(p["other"])
    return out


# --- computed surprises -----------------------------------------------------
# A graph built by local AST extraction carries no surprise flag and often no
# community info, so the flag check above returns nothing on it. Rather than
# reporting an empty list (which reads as "this codebase has no surprising
# couplings" when it means "this tool computed nothing"), score the edges.

# Relation vocabularies shared by the analysis tools (cycles, layers, unreferenced,
# same-names, surprises). Compared against ``_edge_rel(e).strip().lower()``.
_IMPORT_RELATIONS = frozenset({
    "imports", "imports_from", "dynamic_import", "re_exports", "requires",
})
_CALL_RELATIONS = frozenset({"calls", "indirect_call"})
# A method -> each method written for it (an override, a trait impl's).
_DISPATCH_RELATIONS = frozenset({"dispatches_to"})
# The ones the graph works out from an `inherits` edge or from a Protocol's
# shape, the declaration first: where a call of it may land, not a dependency
# of the base on what overrides it (that one runs the other way).
_DERIVED_DISPATCH_CONTEXTS = frozenset({"override", "protocol"})
# Parent -> member. graphify >= 0.9 also writes `defines` (a class's field, a
# script's function) and `case_of` (an enum's case).
_CONTAINMENT_RELATIONS = frozenset({"contains", "method", "defines", "case_of"})
# A pair of definitions that share state with no call path between them (the
# native engine, schema 6 on): `couples_with` from the definition that sees the
# state to the one that writes it. Derived from the `reads` / `writes` edges,
# which stay in the graph, so it is never counted as a dependency of its own.
_COUPLING_RELATIONS = frozenset({"couples_with"})
# A document naming code (the native engine, schema 7 on): `documents` from the
# heading a Markdown or reStructuredText document names it under to the one
# definition the name means. The document describes the code; it is no part of it.
# `cites` (schema 8 on): from the definition whose comment names a decision
# record (`ADR-12`, `RFC 42`) to the document of the project that is that record.
_DOCUMENT_RELATIONS = frozenset({"documents", "cites"})
# A definition running a function on another thread, goroutine or task (the
# native engine, schema 8 on): `spawns` beside the call or the function value
# that hands it over (`go worker()`, `thread::spawn(worker)`, `Task.Run(Work)`),
# so it repeats a dependency the graph already counts.
_SPAWN_RELATIONS = frozenset({"spawns"})
# What a package manifest declares (the native engine, schema 8 on):
# `depends_on` from a package of the project to a package it names, with the
# manifest's line and a `context` (runtime, dev, optional, peer, build,
# indirect), and `includes` from a package to its files. A manifest line is no
# code depending on code: impact, cycles and the rankings never walk them.
_PACKAGE_RELATIONS = frozenset({"depends_on", "includes"})
# Edges that say nothing about one piece of code depending on another: structural
# containment, a docstring/comment node or a document pointing at the code it
# describes, the pairs derived from shared state, the spawns beside a call and
# what a manifest declares.
_NON_DEPENDENCY_RELATIONS = (
    _CONTAINMENT_RELATIONS | {"rationale_for"} | _DOCUMENT_RELATIONS | _COUPLING_RELATIONS
    | _SPAWN_RELATIONS | _PACKAGE_RELATIONS
)
# A definition reading or writing a variable, a field, a constant or a resource
# (the native engine). Two definitions touching one such node affect each other
# without either calling the other: shared state.
_STATE_RELATIONS = frozenset({"reads", "writes"})
# A web route and the code on either side of it (the native engine): `handles`
# from a route node to its handler, `http_calls` from a client's definition to
# the route its request reaches. Each is a real dependency across the wire.
_HTTP_RELATIONS = frozenset({"handles", "http_calls"})
# Node kinds that hold state (the native engine's `kind`).
_STATE_KINDS = frozenset({"variable", "property", "constant"})


def _is_state_node(n: dict) -> bool:
    """A variable, field or constant, or a resource node (env, file, table, …)."""
    return str(n.get("kind", "")).lower() in _STATE_KINDS or _is_resource_node(n)


def _is_resource_node(n: dict) -> bool:
    """Something outside the program's memory that code reads or writes: an
    environment variable, a file, a table, an event (`type: resource`)."""
    return str(n.get("type", "")).lower() == "resource"


def _is_rationale_node(n: dict) -> bool:
    """A comment that states a reason (`# NOTE:`, `// TODO:`; the native engine,
    schema 8 on) or a graphify docstring node: ``file_type`` or ``type``
    ``rationale``."""
    return "rationale" in (str(n.get("type", "")).lower(), str(n.get("file_type", "")).lower())


def _is_package_node(n: dict) -> bool:
    """A package of the project, as a manifest names it (``type: "package"``)."""
    return str(n.get("type", "")).lower() == "package"


# Ecosystems whose manifests name a package by the name its imports write
# (after the engine's mapping: PyYAML is `yaml`): only there is a declared name
# compared with what the code imports. A Maven `group:artifact`, a Composer
# `vendor/name`, a NuGet id or a gem is matched by no import: it is `unmapped`,
# never "unused".
_DECLARED_MATCHABLE = frozenset({"py", "npm", "crate", "go"})
_SUBPATH_SEPARATORS = (".", "/", "::", "\\")


class Declared(NamedTuple):
    """What the project's manifests declare (``_declared``)."""

    # dependency label -> each declaration: manifest, line, context, package
    where: dict[str, list[dict[str, Any]]]
    # dependency label -> its ecosystem
    ecosystem: dict[str, str]
    # labels declared in a matchable ecosystem that no import of the code reaches
    never_imported: list[str]
    # declared labels in an ecosystem no import is matched in, by ecosystem
    unmapped: dict[str, int]
    # ecosystems a manifest of the project speaks for
    ecosystems: frozenset[str]

    def of(self, label: str) -> list[dict[str, Any]]:
        """The declarations of ``label`` (an import), or of the package it is
        under (``github.com/a/b`` for ``github.com/a/b/pkg``); [] for none."""
        found: list[dict[str, Any]] = []
        for d, rows in self.where.items():
            if label == d or label.startswith(tuple(d + s for s in _SUBPATH_SEPARATORS)):
                found.extend(rows)
        return found

    def speaks_for(self, path: str) -> bool:
        """Whether a manifest of the project speaks for the ecosystem of the
        file at ``path``: only there is an undeclared import a finding."""
        eco = _file_ecosystem(path)
        return eco in _DECLARED_MATCHABLE and eco in self.ecosystems


_ECOSYSTEM_OF_SUFFIX = {
    ".py": "py", ".pyi": "py", ".rs": "crate", ".go": "go",
    **dict.fromkeys((".js", ".jsx", ".mjs", ".cjs", ".ts", ".tsx", ".mts", ".cts",
                     ".vue", ".svelte", ".astro"), "npm"),
}


def _file_ecosystem(path: str) -> str:
    """The package ecosystem a source file's imports are declared in, by its
    suffix; "" where no manifest declares them by import name."""
    return _ECOSYSTEM_OF_SUFFIX.get(Path(path).suffix.lower(), "")


def _declared(nodes: list[dict], edges: list[dict]) -> Declared | None:
    """What the manifests declare and whether the code imports it, from the
    graph's ``depends_on`` edges; None for a graph with none (no manifest read,
    or a graph from before schema 8)."""
    byid = {_node_id(n): n for n in nodes}
    where: dict[str, list[dict[str, Any]]] = {}
    eco: dict[str, str] = {}
    ecosystems: set[str] = set()
    reached: set[str] = set()     # external labels some code edge reaches
    seen = False
    for e in edges:
        rel = _edge_rel(e).strip().lower()
        s, t = _edge_ends(e)
        if rel == "depends_on":
            seen = True
            target, source = byid.get(t), byid.get(s)
            if target is None or _is_package_node(target):
                continue       # (one of the project's own packages)
            label = _node_label(target)
            where.setdefault(label, []).append({
                "manifest": str(e.get("source_file") or _node_file(source or {})),
                "line": _loc_line(e.get("source_location")),
                "context": str(e.get("context") or ""),
                "package": _node_label(source) if source else "",
            })
            eco[label] = str(target.get("ecosystem") or "")
            if source is not None and source.get("ecosystem"):
                ecosystems.add(str(source["ecosystem"]))
        elif rel not in _PACKAGE_RELATIONS:
            target = byid.get(t)
            if target is not None and _is_external_node(target):
                reached.add(_node_label(target))
    if not seen:
        return None
    for rows in where.values():
        rows.sort(key=lambda r: (r["manifest"], r["line"] or 0, r["context"]))

    def imported(label: str) -> bool:
        heads = tuple(label + sep for sep in _SUBPATH_SEPARATORS)
        return any(r == label or r.startswith(heads) for r in reached)

    never = sorted(d for d in where if eco[d] in _DECLARED_MATCHABLE and not imported(d))
    unmapped: Counter[str] = Counter(eco[d] for d in where if eco[d] not in _DECLARED_MATCHABLE)
    return Declared(where, eco, never, dict(sorted(unmapped.items())), frozenset(ecosystems))


def _loc_line(loc: Any) -> int | None:
    m = re.match(r"L?(\d+)", str(loc or ""))
    return int(m.group(1)) if m else None


def _is_route_node(n: dict) -> bool:
    """A web route the native engine found (`type: route`): its method, full
    pattern and framework, at the line that registers it."""
    return str(n.get("type", "")).lower() == "route"


_SHARED_STATE_CACHE: dict[int, tuple[list[dict], list[dict]]] = {}
# What the native engine says of a state access's site (schema 8): run on
# another thread, under a lock, in unsafe code, through a fresh object.
_ACCESS_KEYS = ("concurrent", "locked", "unsafe", "fresh")


def _with_written_by(edges: list[dict]) -> list[dict]:
    """``edges`` plus, for each ``writes`` edge W → R, a ``written_by`` edge
    R → W, so a walk can go from a writer through what it writes to its
    readers. It keeps the write's ``context`` as ``access`` and the engine's
    concurrency keys (``concurrent``, ``locked``, ``unsafe``, ``fresh``).
    Cached on the identity of ``edges``, like the adjacency."""
    cached = _SHARED_STATE_CACHE.get(id(edges))
    if cached is not None and cached[0] is edges:
        return cached[1]
    out = list(edges)
    for e in edges:
        if _rel(e) == "writes":
            s, t = _edge_ends(e)
            v = {k: e[k] for k in ("confidence", "source_file", "source_location",
                                   *_ACCESS_KEYS) if k in e}
            if e.get("context"):
                v["access"] = e["context"]
            out.append({"source": t, "target": s, "relation": "written_by",
                        "context": "shared_state", **v})
    if len(_SHARED_STATE_CACHE) >= 4:
        _SHARED_STATE_CACHE.pop(next(iter(_SHARED_STATE_CACHE)), None)
    _SHARED_STATE_CACHE[id(edges)] = (edges, out)
    return out


# --- concurrency -------------------------------------------------------------

# The languages whose concurrency the native engine reads (`engine/src/concurrency.rs`).
_CONCURRENCY_LANGUAGES = frozenset({
    "python", "javascript", "typescript", "tsx", "go", "java", "kotlin", "scala", "csharp",
    "rust", "swift", "c", "cpp", "ruby", "php"})
# Languages whose threads share no memory: a JavaScript worker has its own
# heap (bar a SharedArrayBuffer), PHP serves each request with nothing shared
# and ext-parallel copies what it hands a thread. Their spawns and locks are
# read; their state is never a race candidate.
_SHARED_NOTHING = frozenset({"javascript", "typescript", "tsx", "php"})
# Where `volatile` makes a store visible to other threads (in C and C++ it
# does not: it is no synchronization there).
_VOLATILE_SYNCS = frozenset({"java", "csharp", "kotlin", "scala"})
# The call relation the native engine marks `locked` when every site of it
# holds a lock (`engine/src/resolve/mod.rs`); a function value handed on
# (`indirect_call`) can be called anywhere.
_LOCKED_CALL_RELATIONS = frozenset({"calls"})
# How far calls are followed from a function that runs on another thread
# (a spawned function, a web route's handler) to the code it runs there.
_RACE_HOPS = 4


def _concurrent_defs(
    byid: dict[str, dict], edges: list[dict],
) -> dict[str, dict[str, Any]]:
    """Each definition that runs on another thread, goroutine or task, with how:
    a `spawns` edge's target, a web route's handler (a server runs each request
    on its own), and what those call within `_RACE_HOPS` hops (calls, function
    values, dispatch). Value: `{"entry", "ctx", "by", "hops"}`, the nearest, a
    thread before a coroutine (which shares its thread with the others)."""
    entries: dict[str, dict[str, Any]] = {}
    for e in edges:
        rel = _rel(e)
        s, t = _edge_ends(e)
        n = byid.get(t)
        if n is None or not _node_file(n):
            continue
        if rel in _SPAWN_RELATIONS:
            entries.setdefault(t, {"entry": t, "ctx": e.get("context") or "thread",
                                   "by": s, "hops": 0})
        elif rel == "handles" and str(n.get("language", "")) in (
                _CONCURRENCY_LANGUAGES - _SHARED_NOTHING):
            entries.setdefault(t, {"entry": t, "ctx": "request", "by": s, "hops": 0})
    if not entries:
        return {}
    adj = _relation_adjacency(edges, _CALL_RELATIONS | _DISPATCH_RELATIONS | _SPAWN_RELATIONS)
    out: dict[str, dict[str, Any]] = {}
    for start in sorted(entries):
        how = entries[start]
        for node, hops in _hop_distances(adj, start, _RACE_HOPS).items():
            got = out.get(node)
            if got is None or ((how["ctx"] == "coroutine", hops)
                               < (got["ctx"] == "coroutine", got["hops"])):
                out[node] = {**how, "hops": hops}
    return out


def _caller_locked(byid: dict[str, dict], edges: list[dict]) -> set[str]:
    """The definitions every caller of which holds a lock: called at least
    once from production code, and every such call `locked` (the engine's key)
    or made by a definition that is itself held. One that serves a route, is
    handed on as a function value or is dispatched to is never held; one
    handed to a spawn has a call edge the engine leaves unlocked. A caller
    outside the project is not seen: a public method may be called with no
    lock."""
    callers: dict[str, list[tuple[str, bool]]] = {}
    free: set[str] = set()
    for e in edges:
        rel = _rel(e)
        s, t = _edge_ends(e)
        if rel in _LOCKED_CALL_RELATIONS:
            n = byid.get(s)
            if n is not None and not _in_test_code(n):
                callers.setdefault(t, []).append((s, bool(e.get("locked"))))
        elif rel in _CALL_RELATIONS or rel in _DISPATCH_RELATIONS or rel == "handles":
            free.add(t)
    held: set[str] = set()
    changed = True
    while changed:
        changed = False
        for t, cs in callers.items():
            if t in held or t in free:
                continue
            if all(locked or s in held for s, locked in cs if s != t):
                if any(s != t for s, _l in cs):
                    held.add(t)
                    changed = True
    return held


def _owners(edges: list[dict]) -> dict[str, str]:
    """Each definition's container (its class, its file), by containment."""
    owner: dict[str, str] = {}
    for e in edges:
        if _rel(e) in _CONTAINMENT_RELATIONS:
            s, t = _edge_ends(e)
            owner.setdefault(t, s)
    return owner


def _confined(byid: dict[str, dict], edges: list[dict]) -> dict[str, str]:
    """The methods only ever called on an object no other thread sees yet,
    each with the class it is a member of: called at least once from
    production code, and every such call on an object made just before it
    (`receiver: "new"`, the engine's key: `Builder().parse(s)`, a chain on one,
    a fresh local, what a factory makes) or on the caller's own object
    (`receiver: "self"`) from a method that is itself confined. One that
    serves a route, is handed on as a function value or is dispatched to
    never is. A caller outside the project is not seen, nor a method that
    hands its own object on (`registry.add(this)`)."""
    owner = _owners(edges)
    callers: dict[str, list[tuple[str, str]]] = {}
    free: set[str] = set()
    for e in edges:
        rel = _rel(e)
        s, t = _edge_ends(e)
        if rel in _LOCKED_CALL_RELATIONS:
            n = byid.get(s)
            if n is not None and not _in_test_code(n):
                callers.setdefault(t, []).append((s, str(e.get("receiver", ""))))
        elif rel in _CALL_RELATIONS or rel in _DISPATCH_RELATIONS or rel == "handles":
            free.add(t)
    confined: set[str] = set()
    changed = True
    while changed:
        changed = False
        for t, cs in callers.items():
            if t in confined or t in free or t not in owner:
                continue
            others = [(s, r) for s, r in cs if s != t]
            if others and all(r == "new" or (r == "self" and s in confined) for s, r in others):
                confined.add(t)
                changed = True
    return {m: owner[m] for m in confined}


def _race_candidates(nodes: list[dict], edges: list[dict]) -> tuple[list[dict], dict[str, int]]:
    """State that code on another thread touches, written somewhere, and not
    always under a lock: candidates to read for a data race, strongest first.

    A state node is a candidate when (1) some definition writes it, (2) some
    access is concurrent: the site runs in a spawned closure (`concurrent` on
    the edge), or its definition runs on another thread (`_concurrent_defs`);
    a coroutine (`coroutine`: asyncio, trio, a Swoole coroutine) shares its
    thread with the others and is no such access, (3) not every access holds a lock
    (`locked` on every edge: Eraser's lockset, as one boolean) and (4) its
    declaration does not synchronize it (`sync`: a mutex, an atomic, a
    channel, a concurrent collection, a once, a thread-local) nor name its
    guard (`guarded_by`). A `volatile` state counts only when a write is more
    than a plain store (`x++`, `x += 1`); a Rust state only when a write is
    unsafe code (the borrow checker rules out the rest). JavaScript /
    TypeScript and PHP state never is: their threads share no memory. A write through a
    local holding an object made in its function and handed nowhere yet
    (`fresh`) touches nothing shared and is not counted, nor is a field's
    access by a method of its class only ever called on such an object
    (`_confined`: builders). A field touched by
    one definition alone counts only when that definition runs beside
    itself (a spawned closure's site, a request handler). A site in a
    definition every caller of which holds a lock (`_caller_locked`) holds
    it too, unless it is in a closure spawned there. Test code is left
    out unless the state is test code. Returns the rows and why the rest were
    left out (counts)."""
    byid = {_node_id(n): n for n in nodes}
    conc = _concurrent_defs(byid, edges)
    held = _caller_locked(byid, edges)
    confined = _confined(byid, edges)
    owner = _owners(edges)

    def locked(u: tuple[str, str, dict]) -> bool:
        # (a lock a caller holds does not hold in a closure spawned here)
        return bool(u[2].get("locked")) or (u[0] in held and not u[2].get("concurrent"))

    touching: dict[str, list[tuple[str, str, dict]]] = {}
    for e in edges:
        rel = _rel(e)
        if rel not in _STATE_RELATIONS:
            continue
        s, t = _edge_ends(e)
        touching.setdefault(t, []).append((s, rel, e))
    skipped: dict[str, int] = {}

    def skip(why: str) -> None:
        skipped[why] = skipped.get(why, 0) + 1

    rows: list[dict] = []
    for sid in sorted(touching):
        state = byid.get(sid)
        if state is None or str(state.get("kind", "")).lower() not in _STATE_KINDS:
            continue
        lang = str(state.get("language", ""))
        if lang not in _CONCURRENCY_LANGUAGES:
            continue
        test_state = _in_test_code(state)
        every = [(d, rel, e) for d, rel, e in touching[sid]
                 if d in byid and _node_file(byid[d])
                 and (test_state or not _in_test_code(byid[d]))]

        def concurrent(u: tuple[str, str, dict]) -> bool:
            # on another thread: a coroutine (asyncio, a Swoole coroutine)
            # shares its thread with every other, and is interleaved only
            # where it waits
            site = u[2].get("concurrent")
            how = conc.get(u[0], {}).get("ctx")
            return (bool(site) and site != "coroutine") or (how is not None and how != "coroutine")

        def cooperative(u: tuple[str, str, dict]) -> bool:
            return bool(u[2].get("concurrent")) or u[0] in conc

        def counts(us: list[tuple[str, str, dict]], on=concurrent) -> bool:
            return any(u[1] == "writes" for u in us) and any(on(u) for u in us)

        # a write through a local that holds an object made there and handed
        # nowhere yet (`fresh`) touches what no other thread sees, and so does
        # a method only ever called on such an object (`_confined`), on its
        # own class's field
        shared = [u for u in every if not (u[1] == "writes" and u[2].get("fresh"))]
        home = owner.get(sid)
        uses = [u for u in shared if home is None or confined.get(u[0]) != home]
        if not counts(uses):
            if counts(uses, cooperative):
                skip("cooperative")
            elif counts(shared):
                skip("confined")
            elif counts(every):
                skip("fresh_writes")
            continue
        if lang in _SHARED_NOTHING:
            skip("shared_nothing")
            continue
        writes = [u for u in uses if u[1] == "writes"]
        hot = [u for u in uses if concurrent(u)]
        sync = state.get("sync")
        if state.get("guarded_by"):
            skip("guarded_by")
            continue
        if sync and sync != "volatile":
            skip(f"sync:{sync}")
            continue
        if sync == "volatile" and lang in _VOLATILE_SYNCS and all(
                str(w[2].get("context", "")) == "assign" for w in writes):
            skip("volatile_stores")
            continue
        if lang == "rust" and not any(w[2].get("unsafe") for w in writes):
            skip("rust_safe")
            continue
        unlocked = [u for u in uses if not locked(u)]
        if not unlocked:
            skip("all_locked" if all(u[2].get("locked") for u in uses) else "caller_locked")
            continue
        kind = str(state.get("kind", "")).lower()
        # A race takes two accesses at once. One definition alone is that only
        # when it runs beside itself on the same storage: a package / static
        # variable, a site in a spawned closure, a handler serving requests.
        # One method on its own object's field (a callback's flag) is not.
        if (len({d for d, _r, _e in uses}) == 1 and kind != "variable"
                and not any(u[2].get("concurrent")
                            or conc.get(u[0], {}).get("ctx") == "request" for u in uses)):
            skip("one_toucher")
            continue
        hot_writes = [u for u in hot if u[1] == "writes" and not locked(u)]
        files = {_node_file(byid[d]) for d, _r, _e in uses}
        score = 0
        why: list[str] = []
        if hot_writes:
            score += 3
            why.append("written on another thread without a lock")
        else:
            why.append("read on another thread, written elsewhere, not always under a lock")
        if any(u[2].get("concurrent") for u in hot):
            score += 1
            why.append("a site is in a spawned closure")
        if kind == "variable":
            score += 2
            why.append("a module / package / static variable")
        if len(files) > 1:
            score += 1
            why.append(f"touched from {len(files)} files")
        if any(locked(u) for u in uses):
            score += 1
            why.append("locked at some sites and not at others")

        def site(u: tuple[str, str, dict]) -> dict[str, Any]:
            d, rel, e = u
            how = conc.get(d)
            row: dict[str, Any] = {
                "node": d, "access": rel, "context": e.get("context", ""),
                "file": e.get("source_file") or _node_file(byid[d]),
                "line": _node_line(byid[d]),
                "location": e.get("source_location", ""),
                "locked": locked(u),
            }
            if locked(u) and not e.get("locked"):
                row["caller_locked"] = True
            if e.get("concurrent"):
                row["concurrent"] = e["concurrent"]
            elif how is not None:
                row["concurrent"] = how["ctx"]
                row["via"] = {"entry": how["entry"], "by": how["by"], "hops": how["hops"]}
            if e.get("unsafe"):
                row["unsafe"] = True
            return row

        ordered = sorted(uses, key=lambda u: (
            not concurrent(u), u[1] != "writes", locked(u), u[0]))
        rows.append({
            "state": sid, "kind": kind, "language": lang,
            "file": _node_file(state), "line": _node_line(state),
            **({"sync": sync} if sync else {}),
            "score": score,
            "strength": "strong" if score >= 5 else "medium" if score >= 3 else "weak",
            "why": why,
            "writers": len({d for d, _r, _e in writes}),
            "readers": len({d for d, r, _e in uses if r == "reads"}),
            "concurrent_sites": len(hot),
            "unlocked_sites": len(unlocked),
            "sites": [site(u) for u in ordered],
        })
    rows.sort(key=lambda r: (-r["score"], r["file"], str(r["line"]), r["state"]))
    return rows, skipped


_FILE_KEYS = ("file", "path", "source_file")


def _rel(e: dict) -> str:
    """Normalized relation name of an edge (lower-case, stripped)."""
    return _edge_rel(e).strip().lower()


def _is_external_node(n: dict, file: str | None = None) -> bool:
    """A node standing for code outside the repository (``file``: its
    `_node_file`, for a caller that has read it).

    Either explicitly marked (graphify >= 0.9: ``type: "external"`` on imported
    packages such as ``json``/``pytest``), or carrying a source-file key that is
    present but EMPTY — how graphify records a name it could not resolve to a
    file (``Protocol``, a decorator's ``get``, gettext's ``_``). A node with no
    file key at all is not treated as external: that is a schema without file
    info, not an unresolved reference.
    """
    if n.get("external") is True or str(n.get("type", "")).lower() == "external":
        return True
    if _node_file(n) if file is None else file:
        return False
    return any(k in n for k in _FILE_KEYS)


# Containment/import scaffolding: structurally expected, never surprising.
_SURPRISE_STRUCTURAL_RELS = _CONTAINMENT_RELATIONS | {"imports", "imports_from"}
# Inferred edges of these kinds claim "this code refers to that code"; a resolver
# that matched on the bare name leaves one with no import to back it.
_SURPRISE_NAME_RESOLVED_RELS = frozenset({
    "calls", "indirect_call", "uses", "references", "inherits", "extends", "implements",
})
# A package's entry file: importing it reaches the modules next to it.
_PACKAGE_ENTRY_STEMS = frozenset({"__init__", "index", "mod"})
_LANG_FAMILY = {
    ".py": "python", ".pyi": "python",
    ".js": "js", ".jsx": "js", ".mjs": "js", ".cjs": "js",
    ".ts": "js", ".tsx": "js", ".mts": "js", ".cts": "js",
    ".vue": "js", ".svelte": "js", ".astro": "js",
    ".go": "go", ".rs": "rust",
    ".java": "jvm", ".kt": "jvm", ".kts": "jvm", ".scala": "jvm",
    ".rb": "ruby", ".php": "php", ".cs": "dotnet", ".swift": "swift",
    ".c": "c", ".h": "c", ".cc": "c", ".cpp": "c", ".hpp": "c", ".cxx": "c", ".hxx": "c",
    ".m": "objc", ".mm": "objc", ".lua": "lua", ".zig": "zig",
    ".ex": "elixir", ".exs": "elixir",
}
_TEST_DIR_PARTS = frozenset({"test", "tests", "spec", "specs", "__tests__", "testing", "e2e"})
# A camelCase or dotted name that ends in Test(s): Gradle source sets
# (`jvmTest`, `androidTest`), .NET projects (`Foo.Tests`, `Foo.Tests.Xml`) and the
# file convention of the JVM, .NET, PHP and Swift (`OwnerControllerTests`), and
# a module of what tests share (`ArgumentParserTestHelpers`, `FooTestSupport`,
# `CoreTestUtilities`). A number after it is a second project of the kind
# (roslyn's `CSharpTest2`), and `_` with a capital a part of one class's tests
# (`ParserTests_RealWorld`); a .NET project may start with it (`Test.Next`,
# `Test.Utilities`). `Spec` is left out: it is a production suffix too
# (`TypeSpec`, `FunSpec`).
_TEST_NAME = re.compile(
    r"[a-z0-9.](?:Tests?\d*|TestCase|TestHelpers?|TestSupport|TestUtil(?:s|ities)?)"
    r"(?:$|\.|_[A-Z])|^Tests?(?:\d+$|\.)")


def _lang_family(path: str) -> str | None:
    dot = path.rfind(".")
    return _LANG_FAMILY.get(path[dot:].lower()) if dot > 0 else None


@functools.lru_cache(maxsize=1 << 16)
def _is_test_path(path: str) -> bool:
    """A test file or a file under a test directory, by its path alone
    (remembered: every analysis asks it of every node's file)."""
    parts = path.split("/")
    if any(p.lower() in _TEST_DIR_PARTS or _TEST_NAME.search(p) for p in parts[:-1]):
        return True
    stem = parts[-1].rsplit(".", 1)[0]
    low = stem.lower()
    return (
        low.startswith("test_") or low == "conftest"
        or low.endswith(("_test", "_tests", ".test", ".spec", "_spec"))
        or bool(_TEST_NAME.search(stem))
    )


def _top_dir(path: str) -> str:
    """First path component of a project-relative file ("." for a root-level file)."""
    head, sep, _ = path.partition("/")
    return head if sep else "."


# From this many edges on, two directories are joined by a dependency, not by a
# surprise: an inbound adapter using the application layer in dozens of places is
# the architecture, not a finding.
_ESTABLISHED_PAIR_EDGES = 10


def _diverging(a: str, b: str) -> tuple[str, str]:
    """Where two file paths part ways: ``pkg/adapters/cli/x.py`` and
    ``pkg/application/svc/y.py`` -> (``pkg/adapters``, ``pkg/application``).
    Two files in one directory diverge at the files themselves."""
    pa, pb = a.split("/"), b.split("/")
    common = 0
    for x, y in zip(pa[:-1], pb[:-1], strict=False):
        if x != y:
            break
        common += 1
    return "/".join(pa[: common + 1]), "/".join(pb[: common + 1])


def _is_package_entry_of(entry: str, member: str) -> bool:
    """True if ``entry`` is the entry file (``__init__.py``, ``index.ts``, ``mod.rs``)
    of a package directory that contains ``member``."""
    d, _, name = entry.rpartition("/")
    if name.rsplit(".", 1)[0] not in _PACKAGE_ENTRY_STEMS:
        return False
    return not d or member.startswith(d + "/")


def _dir_distance(a: str, b: str) -> tuple[int, bool]:
    """(tree distance between the two dirnames, do their top-level dirs differ)."""
    da, db = a.split("/")[:-1], b.split("/")[:-1]
    common = 0
    for x, y in zip(da, db, strict=False):
        if x != y:
            break
        common += 1
    return (len(da) - common) + (len(db) - common), da[:1] != db[:1]


def _is_file_hub_node(n: dict, file: str | None = None, label: str | None = None) -> bool:
    """A node standing for a whole file.

    Its label is the file's basename, or a trailing part of its path: graphify
    >= 0.9 labels package entry files ``pkg/__init__.py`` so they can be told apart.
    ``file`` and ``label`` are its `_node_file` and `_node_label`, for a caller
    that has read them.
    """
    f = _node_file(n) if file is None else file
    if not f:
        return False
    if label is None:
        label = _node_label(n)
    return label == f.rsplit("/", 1)[-1] or f == label or f.endswith("/" + label)


# When the import behind an edge runs (see graphlore.imports, which reads it from
# the source). Unclassified = the source could not be read as Python; such an
# import is assumed to run at import time.
IMPORT_MODULE_LEVEL = "module-level"
IMPORT_DEFERRED = "deferred"            # inside a function body
IMPORT_TYPE_CHECKING = "type-checking"  # under `if TYPE_CHECKING:`
IMPORT_UNCLASSIFIED = "unclassified"
# The values an edge's `runs` field may carry (native engine): every kind but
# unclassified.
_IMPORT_RUNS = frozenset({IMPORT_MODULE_LEVEL, IMPORT_DEFERRED, IMPORT_TYPE_CHECKING})
_IMPORT_RUNS_AT_IMPORT = frozenset({IMPORT_MODULE_LEVEL, IMPORT_UNCLASSIFIED})
# (importing file, imported file, edge) -> one of the kinds above.
ImportKind = Callable[[str, str, dict], str]


def _file_import_edges(
    nodes: list[dict], edges: list[dict], kind_of: ImportKind | None = None,
) -> list[tuple[str, str, dict, dict, str]]:
    """Import edges lifted to file level:
    ``(source file, target file, edge, target node, import kind)``.

    graphify recorded an import as file -> file (``imports_from``) or as file ->
    imported symbol (``imports``); both say "this module imports that module".
    Edges with an endpoint outside the repository (no source file) and imports
    within one file are dropped. With ``kind_of`` (an
    :class:`graphlore.imports.ImportChecker`'s ``kind``) each edge carries when
    its import runs; without it every edge is ``IMPORT_UNCLASSIFIED``. The
    lifting is done once per graph (`_lifted_imports`); when an import runs is
    asked on every call, since it is read from the source.
    """
    out: list[tuple[str, str, dict, dict, str]] = []
    for sf, tf, e, dst, from_function in _lifted_imports(nodes, edges):
        if kind_of is not None:
            kind = kind_of(sf, tf, e)
        else:
            # an extractor that read the statement says when it runs
            carried = e.get("runs")
            kind = carried if carried in _IMPORT_RUNS else IMPORT_UNCLASSIFIED
        if kind == IMPORT_UNCLASSIFIED and kind_of is not None and from_function:
            # The source could not be read, but the graph recorded this import
            # on a function rather than on its file: it runs when that is called.
            kind = IMPORT_DEFERRED
        out.append((sf, tf, e, dst, kind))
    return out


# (id(nodes), id(edges)) -> (nodes, edges, their import edges lifted to file
# level), identity-guarded like _ADJ_CACHE.
_LIFTED_CACHE: dict[
    tuple[int, int], tuple[list[dict], list[dict], list[tuple[str, str, dict, dict, bool]]]
] = {}


def _lifted_imports(
    nodes: list[dict], edges: list[dict]
) -> list[tuple[str, str, dict, dict, bool]]:
    """``(source file, target file, edge, target node, from a function)`` of
    each import edge between two files, built once per graph."""
    key = (id(nodes), id(edges))
    cached = _LIFTED_CACHE.get(key)
    if cached is not None and cached[0] is nodes and cached[1] is edges:
        return cached[2]
    byid = {_node_id(n): n for n in nodes}
    rows: list[tuple[str, str, dict, dict, bool]] = []
    for e, (sid, tid, rel) in zip(edges, _edge_table(edges), strict=True):
        if rel not in _IMPORT_RELATIONS:
            continue
        src, dst = byid.get(sid), byid.get(tid)
        if src is None or dst is None:
            continue
        sf, tf = _node_file(src), _node_file(dst)
        if not (sf and tf) or sf == tf:
            continue
        rows.append((sf, tf, e, dst,
                     not _is_file_hub_node(src) and _node_label(src).endswith("()")))
    if key not in _LIFTED_CACHE and len(_LIFTED_CACHE) >= _ADJ_CACHE_MAX:
        _LIFTED_CACHE.pop(next(iter(_LIFTED_CACHE)), None)  # FIFO
    _LIFTED_CACHE[key] = (nodes, edges, rows)
    return rows


def _derived_dispatch(e: dict) -> bool:
    """A ``dispatches_to`` edge from a method to one written for it (an
    override, a class of a Protocol's shape): derived from the class's base or
    shape, and pointing from the declaration, so no dependency of its own."""
    return (_edge_rel(e).strip().lower() in _DISPATCH_RELATIONS
            and e.get("context") in _DERIVED_DISPATCH_CONTEXTS)


# id(edges) -> (edges, their _edge_table), identity-guarded like _ADJ_CACHE.
_EDGE_TABLE_CACHE: dict[int, tuple[list[dict], list[tuple[str, str, str]]]] = {}


def _edge_table(edges: list[dict]) -> list[tuple[str, str, str]]:
    """``(source, target, _rel(e))`` of each edge, in order: the accessors read
    once per graph, for the analyses that walk its edges. One relation name is
    one string object, however many edges carry it. Read it, never change it."""
    cached = _EDGE_TABLE_CACHE.get(id(edges))
    if cached is not None and cached[0] is edges:
        return cached[1]
    out = _build_edge_table(edges)
    if id(edges) not in _EDGE_TABLE_CACHE and len(_EDGE_TABLE_CACHE) >= _ADJ_CACHE_MAX:
        _EDGE_TABLE_CACHE.pop(next(iter(_EDGE_TABLE_CACHE)), None)  # FIFO
    _EDGE_TABLE_CACHE[id(edges)] = (edges, out)
    return out


def _remember_edge_table(edges: list[dict], table: list[tuple[str, str, str]]) -> None:
    """Keep ``table`` as ``edges``' `_edge_table`, for a caller that filtered
    a list and its table together (a `ScopeView`'s edges)."""
    if id(edges) not in _EDGE_TABLE_CACHE and len(_EDGE_TABLE_CACHE) >= _ADJ_CACHE_MAX:
        _EDGE_TABLE_CACHE.pop(next(iter(_EDGE_TABLE_CACHE)), None)  # FIFO
    _EDGE_TABLE_CACHE[id(edges)] = (edges, table)


def _edge_rows(edges: list[dict]) -> Iterator[tuple[str, str, str]]:
    """``(*_edge_ends(e), _edge_rel(e))`` of each edge, in order: the two
    accessors inlined for the keys every graph graphlore builds uses
    (`source`, `target`, `relation`), the other spellings asked through
    `_first_present` as they would be. One pass over millions of edges is
    most of what the first call of a whole-graph tool takes."""
    for e in edges:
        get = e.get
        s = get("source")
        if s is None or s == "":
            s = _first_present(e, ("from", "src"))
        t = get("target")
        if t is None or t == "":
            t = _first_present(e, ("to", "dst"))
        raw = get("relation")
        if raw is None or raw == "":
            raw = _first_present(e, ("label", "type"))
        yield ("?" if s is None else s if type(s) is str else str(s),
               "?" if t is None else t if type(t) is str else str(t),
               raw if type(raw) is str else "->" if raw is None else str(raw))


def _build_edge_table(edges: list[dict]) -> list[tuple[str, str, str]]:
    rels: dict[str, str] = {}
    out: list[tuple[str, str, str]] = []
    append = out.append
    for s, t, raw in _edge_rows(edges):
        rel = rels.get(raw)
        if rel is None:
            rel = rels[raw] = raw.strip().lower()
        append((s, t, rel))
    return out


# (id(nodes), id(edges), whether `reaches` was given) -> (nodes, edges, items,
# diagnostics, what `reaches` answered): a graph's surprises are the same for
# every call that the source answers the same, and took 14 s on vscode.
# Identity-guarded like _ADJ_CACHE.
_SURPRISES_CACHE: dict[
    tuple[int, int, bool],
    tuple[list[dict], list[dict], list[dict], dict[str, Any], dict[tuple[str, str], bool | None]],
] = {}
_SURPRISES_CACHE_MAX = 4


def _computed_surprises(
    nodes: list[dict], edges: list[dict],
    reaches: Callable[[str, str], bool | None] | None = None,
) -> tuple[list[dict], dict[str, Any]]:
    """`_scored_surprises`, remembered per graph: a later call asks ``reaches``
    again only what the first asked, and reuses the answer when each reply is
    the same (the score reads nothing else of the source)."""
    key = (id(nodes), id(edges), reaches is not None)
    cached = _SURPRISES_CACHE.get(key)
    if cached is not None and cached[0] is nodes and cached[1] is edges and (
            reaches is None or all(reaches(a, b) == said for (a, b), said in cached[4].items())):
        return list(cached[2]), copy.deepcopy(cached[3])
    asked: dict[tuple[str, str], bool | None] = {}

    def recorded(a: str, b: str) -> bool | None:
        got = asked[(a, b)] = reaches(a, b)  # type: ignore[misc]
        return got

    items, diag = _scored_surprises(nodes, edges, recorded if reaches is not None else None)
    if key not in _SURPRISES_CACHE and len(_SURPRISES_CACHE) >= _SURPRISES_CACHE_MAX:
        _SURPRISES_CACHE.pop(next(iter(_SURPRISES_CACHE)), None)  # FIFO
    _SURPRISES_CACHE[key] = (nodes, edges, items, diag, asked)
    return list(items), copy.deepcopy(diag)


def _scored_surprises(
    nodes: list[dict], edges: list[dict],
    reaches: Callable[[str, str], bool | None] | None = None,
) -> tuple[list[dict], dict[str, Any]]:
    """Score cross-file edges for "surprisingness" when the graph carries no flag.

    Returns (ranked candidates, diagnostics). Diagnostics name *why* edges were
    skipped and which signals the graph lacks, so a caller can distinguish
    "nothing surprising here" from "nothing computable here" — the distinction
    the flag-only check silently collapsed.

    One O(N+E) pass plus a sort of the survivors; no betweenness, so it stays
    usable on large graphs. ``reaches(importer, imported)`` (``ImportChecker.
    reaches``) answers from the source for a file whose imports the graph did not
    record: False means none of its import statements can mean that file.
    """
    byid = {_node_id(n): n for n in nodes}
    # Each edge's ends and relation, each node's file and each file's facts are
    # read once: the passes below walk millions of edges on a large repository
    # (vscode: 152 s, most of it in the accessors and _is_test_path).
    table = _edge_table(edges)
    file_of = {nid: _node_file(n) for nid, n in byid.items()}
    test_file: dict[str, bool] = {}
    top_of: dict[str, str] = {}
    hub: dict[str, bool] = {}
    diverge: dict[tuple[str, str], tuple[str, str]] = {}

    def _test(f: str) -> bool:
        got = test_file.get(f)
        if got is None:
            got = test_file[f] = _is_test_path(f)
        return got

    def _top(f: str) -> str:
        got = top_of.get(f)
        if got is None:
            got = top_of[f] = _top_dir(f)
        return got

    def _pair(fu: str, fv: str) -> tuple[str, str]:
        got = diverge.get((fu, fv))
        if got is None:
            got = diverge[(fu, fv)] = _diverging(fu, fv)
        return got

    def _derived(e: dict, rel: str) -> bool:
        return rel in _DISPATCH_RELATIONS and e.get("context") in _DERIVED_DISPATCH_CONTEXTS

    degree: dict[str, int] = {}
    for s, t, _ in table:
        degree[s] = degree.get(s, 0) + 1
        degree[t] = degree.get(t, 0) + 1
    comm = {nid: n.get("community", n.get("cluster")) for nid, n in byid.items()}
    has_comm = any(c is not None for c in comm.values())
    ranked_deg = sorted(degree.values())
    # Reaching the graph's biggest hub is the least surprising thing in it, so
    # the peripheral->hub bonus stops applying at the god-node cut.
    god_cut = max(20, ranked_deg[int(len(ranked_deg) * 0.99)] if ranked_deg else 20)

    # Which files import which, and which top-level directories other directories
    # depend on. Both come from the graph's own edges, so a graph without import
    # edges (or with a single directory) simply leaves the two checks off.
    file_imports: dict[str, set[str]] = {}
    has_imports: set[str] = set()
    for s, _t, rel in table:
        if rel in _IMPORT_RELATIONS and file_of.get(s):
            has_imports.add(file_of[s])
    # (when an import runs changes no score: none is asked)
    for sf, tf, _e, _dst, _kind in _file_import_edges(nodes, edges):
        file_imports.setdefault(sf, set()).add(tf)

    def _imported(fu: str, fv: str) -> bool:
        got = file_imports.get(fu, ())
        return fv in got or any(_is_package_entry_of(g, fv) for g in got)

    source_says: dict[tuple[str, str], bool | None] = {}

    def _name_guess(e: dict, rel: str, fu: str, fv: str) -> bool:
        """The resolver guessed this target, and the source file imports neither
        the target's module nor its package: a same-named function in an
        unrelated directory, not a coupling. Judged from the graph's import edges
        when it recorded any for the file; otherwise from the file's own import
        statements (``reaches``), so a file importing only the standard library —
        which leaves no import edge at all — is judged too, not exempted."""
        conf = str(e.get("confidence") or "EXTRACTED").upper()
        if conf not in ("INFERRED", "AMBIGUOUS") or rel not in _SURPRISE_NAME_RESOLVED_RELS:
            return False
        if fu in has_imports:
            return not _imported(fu, fv)
        if reaches is None:
            return False
        key = (fu, fv)
        if key not in source_says:
            source_says[key] = reaches(fu, fv)
        return source_says[key] is False

    # Who depends on what, by top-level directory and by file — counted over the
    # edges that can be trusted: a resolver guess from the package into a script
    # must not make that script look depended upon. Test code is nobody's
    # dependent here; it uses everything.
    dependents_of: dict[str, set[str]] = {}
    file_dependents: dict[str, set[str]] = {}
    # ...and how many edges join each pair of directories. One edge between two
    # parts of a codebase is a lead; dozens are a dependency someone designed.
    pair_edges: dict[tuple[str, str], int] = {}
    for e, (sid, tid, rel) in zip(edges, table, strict=True):
        if rel in _NON_DEPENDENCY_RELATIONS or _derived(e, rel):
            continue
        fu, fv = file_of.get(sid), file_of.get(tid)
        if fu is None or fv is None:
            continue
        if not (fu and fv) or fu == fv or _test(fu) or _name_guess(e, rel, fu, fv):
            continue
        file_dependents.setdefault(fv, set()).add(fu)
        pair = _pair(fu, fv)
        pair_edges[pair] = pair_edges.get(pair, 0) + 1
        if _top(fu) != _top(fv):
            dependents_of.setdefault(_top(fv), set()).add(_top(fu))

    skipped: dict[str, int] = {}
    confidences: set[str] = set()
    scored: list[dict] = []

    for e, (sid, tid, rel) in zip(edges, table, strict=True):
        if rel in _SURPRISE_STRUCTURAL_RELS:
            skipped["structural"] = skipped.get("structural", 0) + 1
            continue
        if _derived(e, rel):
            # a base method to its override in a test file read as production
            # code depending on a test, on top of every list; the `inherits`
            # edge it is derived from is scored, from the side that depends
            skipped["derived_dispatch"] = skipped.get("derived_dispatch", 0) + 1
            continue
        nu, nv = byid.get(sid), byid.get(tid)
        if nu is None or nv is None:
            skipped["dangling"] = skipped.get("dangling", 0) + 1
            continue
        fu, fv = file_of[sid], file_of[tid]
        if not fu or not fv:
            skipped["no_source_file"] = skipped.get("no_source_file", 0) + 1
            continue
        if fu == fv:
            skipped["same_file"] = skipped.get("same_file", 0) + 1
            continue
        hub_u = hub.get(sid)
        if hub_u is None:
            hub_u = hub[sid] = _is_file_hub_node(nu)
        hub_v = hub.get(tid)
        if hub_v is None:
            hub_v = hub[tid] = _is_file_hub_node(nv)
        if hub_u or hub_v:
            skipped["file_hub"] = skipped.get("file_hub", 0) + 1
            continue

        conf = str(e.get("confidence") or "EXTRACTED").upper()
        confidences.add(conf)
        if _name_guess(e, rel, fu, fv):
            skipped["inferred_unimported"] = skipped.get("inferred_unimported", 0) + 1
            continue
        cat_u = str(nu.get("file_type") or "code").lower()
        cat_v = str(nv.get("file_type") or "code").lower()
        lang_u, lang_v = _lang_family(fu), _lang_family(fv)
        cross_lang = bool(lang_u and lang_v and lang_u != lang_v)
        # An inferred call/uses edge that also crosses a language or code<->doc
        # boundary is usually the resolver guessing, not a real coupling. Both
        # this and the two expected couplings below withhold the structural bonuses.
        resolver_noise = conf == "INFERRED" and rel in ("calls", "uses", "indirect_call") and (
            cross_lang or {cat_u, cat_v} == {"code", "document"}
        )
        # Test code using anything — the source under test, or shared fakes and
        # fixtures in another test directory — is routine. (Non-test code that
        # depends on test code is not, and keeps its bonuses.)
        from_test = _test(fu)
        # A directory nothing depends on (bench/, demo/, examples/), or a script
        # nothing depends on (docker/smoke/make_catalog.py), using a directory
        # that several others depend on is what it is there for.
        top_u, top_v = _top(fu), _top(fv)
        consumer_edge = (
            top_u != top_v and len(dependents_of.get(top_v, ())) >= 2
            and (not dependents_of.get(top_u) or not file_dependents.get(fu))
        )
        pair = _pair(fu, fv)
        established = pair_edges.get(pair, 0) >= _ESTABLISHED_PAIR_EDGES
        suppress = resolver_noise or from_test or consumer_edge or established
        # An inferred edge into a module the source file imports is resolved by
        # that import, not guessed: it scores like an extracted one.
        guessed = (
            conf in ("AMBIGUOUS", "INFERRED")
            and not (rel in _SURPRISE_NAME_RESOLVED_RELS and _imported(fu, fv))
        )

        score = 0
        why: list[str] = []
        if not resolver_noise:
            score += {"AMBIGUOUS": 3, "INFERRED": 2}.get(conf, 1) if guessed else 1
            if guessed:
                why.append(f"{conf.lower()} link — the resolver guessed this target")
        if not suppress:
            if cat_u != cat_v:
                score += 2
                why.append(f"crosses file types ({cat_u} ↔ {cat_v})")
            dist, cross_top = _dir_distance(fu, fv)
            if cross_top:
                score += 2
                why.append("crosses top-level directories")
            elif dist >= 2:
                score += 1
                why.append("distant directories")
            if has_comm and comm.get(sid) is not None and comm.get(tid) is not None \
                    and comm[sid] != comm[tid]:
                score += 1
                why.append(f"bridges community {comm[sid]} → {comm[tid]}")
        du, dv = degree.get(sid, 0), degree.get(tid, 0)
        if min(du, dv) <= 2 and 5 <= max(du, dv) < god_cut:
            score += 1
            why.append("peripheral node reaches a well-connected node")
        if rel == "semantically_similar_to":
            score = int(score * 1.5)
        if from_test:
            why.append("(from test code: routine coupling, structural bonuses withheld)")
        elif consumer_edge:
            what = f"{top_u}/" if not dependents_of.get(top_u) else fu
            why.append(
                f"({what} only consumes {top_v}/: expected coupling, "
                "structural bonuses withheld)"
            )
        elif established:
            why.append(
                f"({pair_edges[pair]} edges join {pair[0]} and {pair[1]}: an established "
                "dependency, structural bonuses withheld)"
            )

        scored.append({
            "from": _node_label(nu), "to": _node_label(nv), "relation": _edge_rel(e),
            "from_file": fu, "to_file": fv, "score": score,
            "strength": "strong" if score >= 5 else ("moderate" if score >= 3 else "weak"),
            "why": why,
        })

    scored.sort(key=lambda c: (-c["score"], c["from_file"], c["to_file"]))
    seen_pairs: set[tuple[str, str, str]] = set()
    per_target: dict[str, int] = {}
    items: list[dict] = []
    for c in scored:
        key = (c["from_file"], c["to_file"], c["relation"])
        if key in seen_pairs or per_target.get(c["to"], 0) >= 2:
            continue  # one row per file pair+relation, and no target may dominate
        seen_pairs.add(key)
        per_target[c["to"]] = per_target.get(c["to"], 0) + 1
        items.append(c)

    diagnostics = {
        "scorable_edges": len(scored),
        "skipped": skipped,
        "has_community_info": has_comm,
        "confidence_values": sorted(confidences),
        "max_score": max((c["score"] for c in items), default=0),
    }
    return items, diagnostics


# Exact id/label -> node index, keyed by id(nodes) with an identity guard (same
# scheme as _ADJ_CACHE below). _resolve_node runs once per requested node in
# graphlore_fetch and once per call in most node-centric tools, so the exact
# pass — the overwhelmingly common case — should not rescan all N nodes.
_RESOLVE_CACHE: dict[int, tuple[list[dict], dict[str, dict]]] = {}
_RESOLVE_CACHE_MAX = 8


def _exact_node_index(nodes: list[dict]) -> dict[str, dict]:
    cached = _RESOLVE_CACHE.get(id(nodes))
    if cached is not None and cached[0] is nodes:
        return cached[1]
    index: dict[str, dict] = {}
    # setdefault in list order preserves the linear scan's first-match winner
    # even when one node's label collides with a later node's id.
    for n in nodes:
        index.setdefault(_node_id(n), n)
        index.setdefault(_node_label(n), n)
    if id(nodes) not in _RESOLVE_CACHE and len(_RESOLVE_CACHE) >= _RESOLVE_CACHE_MAX:
        _RESOLVE_CACHE.pop(next(iter(_RESOLVE_CACHE)), None)  # FIFO
    _RESOLVE_CACHE[id(nodes)] = (nodes, index)
    return index


class _NameIndex:
    """Label -> nodes and bare name -> nodes, each list in graph order.

    ``bare`` leaves file hub nodes out (a file is named by its path, not by a
    symbol name). ``pool`` maps each lowercased bare name to its first node, the
    candidate set for "did you mean" suggestions.
    """

    __slots__ = ("labels", "bare", "pos", "pool")

    def __init__(self, nodes: list[dict]) -> None:
        self.labels: dict[str, list[dict]] = {}
        self.bare: dict[str, list[dict]] = {}
        self.pos: dict[int, int] = {}
        self.pool: dict[str, dict] = {}
        for i, n in enumerate(nodes):
            self.pos[id(n)] = i
            label = _node_label(n)
            self.labels.setdefault(label, []).append(n)
            if not _is_file_hub_node(n):
                name = _bare_name(label)
                self.bare.setdefault(name, []).append(n)
                if name:
                    self.pool.setdefault(name.lower(), n)

    def by_name(self, label: str, bare: str) -> list[dict]:
        """Nodes labelled ``label`` or (non-hub) with bare name ``bare``, in graph order."""
        hits = {id(n): n for n in self.labels.get(label, ())}
        for n in self.bare.get(bare, ()):
            hits.setdefault(id(n), n)
        return sorted(hits.values(), key=lambda n: self.pos[id(n)])


# Same identity-guarded FIFO scheme as _RESOLVE_CACHE.
_NAME_CACHE: dict[int, tuple[list[dict], _NameIndex]] = {}


def _name_index(nodes: list[dict]) -> _NameIndex:
    cached = _NAME_CACHE.get(id(nodes))
    if cached is not None and cached[0] is nodes:
        return cached[1]
    index = _NameIndex(nodes)
    if id(nodes) not in _NAME_CACHE and len(_NAME_CACHE) >= _RESOLVE_CACHE_MAX:
        _NAME_CACHE.pop(next(iter(_NAME_CACHE)), None)  # FIFO
    _NAME_CACHE[id(nodes)] = (nodes, index)
    return index


def _substring_matches(nodes: list[dict], key: str, cap: int = 6) -> tuple[list[dict], int]:
    """Nodes whose label or id contains ``key`` (case-insensitive), first ``cap`` in
    graph order, and how many match in all. The first is what ``_resolve_node``
    picks."""
    k = key.lower()
    hits: list[dict] = []
    total = 0
    for n in nodes:
        if k in _node_label(n).lower() or k in _node_id(n).lower():
            total += 1
            if len(hits) < cap:
                hits.append(n)
    return hits, total


# Above this many distinct names, the "did you mean" pool is narrowed before
# difflib (whose cost is per candidate) runs.
_CLOSE_MATCH_POOL = 5000


def _close_matches(nodes: list[dict], key: str, n: int = 5) -> list[dict]:
    """Nodes whose bare name is close to ``key`` (difflib ratio >= 0.6), best first.

    For a name that matched nothing. The candidate pool is bounded on big graphs:
    names of a comparable length first, then names sharing the first letter, then
    graph order.
    """
    want = _bare_name(key).lower()
    if not want:
        return []
    pool = _name_index(nodes).pool
    names = list(pool)
    if len(names) > _CLOSE_MATCH_POOL:
        lo, hi = len(want) * 0.6, len(want) / 0.6
        names = [s for s in names if lo <= len(s) <= hi]
    if len(names) > _CLOSE_MATCH_POOL:
        names = [s for s in names if s[:1] == want[:1]]
    names = names[:_CLOSE_MATCH_POOL]
    return [pool[s] for s in difflib.get_close_matches(want, names, n=n, cutoff=0.6)]


def _resolve_node(nodes: list[dict], key: str) -> dict | None:
    """Match a node by exact id/label, else case-insensitive substring."""
    exact = _exact_node_index(nodes).get(key)
    if exact is not None:
        return exact
    k = key.lower()
    for n in nodes:
        if k in _node_label(n).lower() or k in _node_id(n).lower():
            return n
    return None


# node id -> list of (neighbor id, relation); the shape every traversal walks.
_Adj = dict[str, list[tuple[str, str]]]


def _build_adjacency(edges: list[dict]) -> _Adj:
    """Undirected adjacency: node -> list of (neighbor, relation)."""
    adj: dict[str, list[tuple[str, str]]] = {}
    for s, t, rel in _edge_rows(edges):
        adj.setdefault(s, []).append((t, rel))
        adj.setdefault(t, []).append((s, rel))
    return adj


# Adjacency cache keyed by id(edges) with an identity guard: if the previous edges
# list was freed and its id recycled, the stored reference won't be `is`-identical
# to the new list, so a stale hit is impossible. _load_graph hands back the SAME
# edges list while the parsed graph stays cached (path+mtime), so repeat
# subgraph/locate/neighbors calls reuse the built adjacency; a changed graph file
# re-parses to a fresh list and misses. Bounded FIFO so old graphs don't pin memory.
_ADJ_CACHE: dict[int, tuple[list[dict], _Adj]] = {}
_ADJ_CACHE_MAX = 8


def _adjacency(edges: list[dict]) -> _Adj:
    """Undirected adjacency for `edges`, cached on the edges-list identity.

    Repeat traversals over an unchanged graph reuse the built adjacency instead of
    rebuilding it every call; a reload (changed file) hands a fresh list, which
    misses and rebuilds. See _ADJ_CACHE.
    """
    cached = _ADJ_CACHE.get(id(edges))
    if cached is not None and cached[0] is edges:
        return cached[1]
    adj = _build_adjacency(edges)
    if id(edges) not in _ADJ_CACHE and len(_ADJ_CACHE) >= _ADJ_CACHE_MAX:
        _ADJ_CACHE.pop(next(iter(_ADJ_CACHE)), None)  # FIFO: drop the oldest entry
    _ADJ_CACHE[id(edges)] = (edges, adj)
    return adj


def _build_directed_adjacency(edges: list[dict]) -> tuple[_Adj, _Adj]:
    """Directed adjacency, preserving edge orientation that _adjacency flattens away.

    Returns (forward, reverse): ``forward[s]`` lists the targets ``s`` points at
    (what s depends on), ``reverse[t]`` lists the sources pointing at ``t`` (what
    depends on t). Reverse is the blast radius — who breaks if t changes.
    """
    forward: dict[str, list[tuple[str, str]]] = {}
    reverse: dict[str, list[tuple[str, str]]] = {}
    for e in edges:
        s, t = _edge_ends(e)
        rel = _edge_rel(e)
        forward.setdefault(s, []).append((t, rel))
        reverse.setdefault(t, []).append((s, rel))
    return forward, reverse


# Same id(edges)+identity-guard scheme as _ADJ_CACHE (see there).
_DIR_ADJ_CACHE: dict[int, tuple[list[dict], tuple[_Adj, _Adj]]] = {}


def _directed_adjacency(edges: list[dict]) -> tuple[_Adj, _Adj]:
    """(forward, reverse) directed adjacency for `edges`, cached on list identity."""
    cached = _DIR_ADJ_CACHE.get(id(edges))
    if cached is not None and cached[0] is edges:
        return cached[1]
    pair = _build_directed_adjacency(edges)
    if id(edges) not in _DIR_ADJ_CACHE and len(_DIR_ADJ_CACHE) >= _ADJ_CACHE_MAX:
        _DIR_ADJ_CACHE.pop(next(iter(_DIR_ADJ_CACHE)), None)  # FIFO
    _DIR_ADJ_CACHE[id(edges)] = (edges, pair)
    return pair


# Same id(edges)+identity-guard scheme as _ADJ_CACHE (see there).
_EDGE_SET_CACHE: dict[int, tuple[list[dict], set[tuple[str, str, str]]]] = {}


def _edge_set(edges: list[dict]) -> set[tuple[str, str, str]]:
    """Directed ``(source, target, relation)`` triples, cached on list identity.

    The orientation oracle for traversals over the undirected adjacency: lets
    _bfs_subgraph emit each collected edge in its TRUE direction instead of the
    (possibly reversed) direction it happened to be traversed in.
    """
    cached = _EDGE_SET_CACHE.get(id(edges))
    if cached is not None and cached[0] is edges:
        return cached[1]
    es = set(_edge_rows(edges))
    if id(edges) not in _EDGE_SET_CACHE and len(_EDGE_SET_CACHE) >= _ADJ_CACHE_MAX:
        _EDGE_SET_CACHE.pop(next(iter(_EDGE_SET_CACHE)), None)  # FIFO
    _EDGE_SET_CACHE[id(edges)] = (edges, es)
    return es


# Token-estimate heuristic. 4.0 chars/token is the common English rule of thumb,
# but code — dotted identifiers, punctuation, camelCase — packs more tokens per
# char, so we use a conservative 3.5 (≈ +14%) to avoid systematically
# UNDER-reporting how much of a budget a subgraph consumes. The result is an
# estimate (±~20%), not an exact tokenizer count.
_CHARS_PER_TOKEN = 3.5
# Fixed allowance for the JSON envelope around the edge array (the wrapper keys
# center/hops/nodes/truncated/approx_tokens), so the budget and the reported token
# count reflect the whole returned payload, not just the bare edge list.
_PAYLOAD_ENVELOPE_CHARS = 96


def _approx_tokens(text: str) -> int:
    """Conservative chars→tokens estimate (see ``_CHARS_PER_TOKEN``); an estimate, not exact."""
    return max(1, int(len(text) / _CHARS_PER_TOKEN))


# Optional exact token counting. _TIKTOKEN_ENC: None = not yet probed, False =
# unavailable (extra not installed), else a cached encoder.
_TIKTOKEN_ENC: Any = None


def _tiktoken_encoder() -> Any:
    global _TIKTOKEN_ENC
    if _TIKTOKEN_ENC is None and config.offline():
        # tiktoken fetches its encoding file on first use unless it is cached;
        # offline, count with the heuristic (and probe again once back online)
        return None
    if _TIKTOKEN_ENC is None:
        try:
            import tiktoken

            _TIKTOKEN_ENC = tiktoken.get_encoding("cl100k_base")
        except Exception:
            _TIKTOKEN_ENC = False
    return _TIKTOKEN_ENC or None


def _count_tokens(text: str) -> int:
    """Token count for ``text``: exact via tiktoken when ``GRAPHLORE_TOKENIZER=tiktoken``
    and the optional ``[tiktoken]`` extra is installed, else the conservative
    chars/3.5 estimate (``_approx_tokens``). Falls back silently if tiktoken is
    requested but unavailable, so it's always safe to call."""
    if config.env("TOKENIZER", "").strip().lower() == "tiktoken":
        enc = _tiktoken_encoder()
        if enc is not None:
            return max(1, len(enc.encode(text)))
    return _approx_tokens(text)


_EdgeFlags = dict[tuple[str, str, str], dict[str, str]]
_EDGE_FLAGS_CACHE: dict[int, tuple[list[dict], _EdgeFlags]] = {}


def _edge_flags(edges: list[dict]) -> _EdgeFlags:
    """``(source, target, relation) -> {"confidence"?, "resolved_by"?, "scip"?}``
    for the edges whose provenance is worth showing next to them: inferred or
    ambiguous ones, ones graphlore resolved from the source, and what a SCIP index
    said of one (``resolve._precise``). An extracted graph edge is
    the default and has no entry. Cached on list identity like _edge_set."""
    cached = _EDGE_FLAGS_CACHE.get(id(edges))
    if cached is not None and cached[0] is edges:
        return cached[1]
    flags: _EdgeFlags = {}
    for e in edges:
        f: dict[str, str] = {}
        conf = str(e.get("confidence") or "EXTRACTED").upper()
        if conf != "EXTRACTED":
            f["confidence"] = conf
        if e.get("resolved_by"):
            f["resolved_by"] = str(e["resolved_by"])
        if e.get("scip"):
            # what a SCIP index said of it: confirmed, added, contradicted
            f["scip"] = str(e["scip"])
        if f:
            flags.setdefault((*_edge_ends(e), _edge_rel(e)), f)
    if id(edges) not in _EDGE_FLAGS_CACHE and len(_EDGE_FLAGS_CACHE) >= _ADJ_CACHE_MAX:
        _EDGE_FLAGS_CACHE.pop(next(iter(_EDGE_FLAGS_CACHE)), None)  # FIFO
    _EDGE_FLAGS_CACHE[id(edges)] = (edges, flags)
    return flags


def _flag_suffix(flags: dict[str, str] | None) -> str:
    """``, inferred`` / ``, resolved`` for a text row, as graphlore_impact prints."""
    if not flags:
        return ""
    out = ""
    if flags.get("confidence"):
        out += ", " + flags["confidence"].lower()
    if flags.get("resolved_by") == "scip":
        out += ", from scip"
    elif flags.get("resolved_by", "").startswith("plugin:"):
        out += ", from " + flags["resolved_by"]
    elif flags.get("resolved_by"):
        out += ", resolved"
    if flags.get("scip") == "contradicted":
        out += ", scip disagrees"
    return out


def _bfs_subgraph(
    adj: dict[str, list[tuple[str, str]]],
    labels: Any,  # id -> display label; dict or server._DisplayLabels (duck-typed .get)
    start_id: str,
    hops: int,
    budget_tokens: int,
    edge_set: set[tuple[str, str, str]] | None = None,
    order: Callable[[tuple[str, str]], Any] | None = None,
    *,
    edge_flags: _EdgeFlags | None = None,
    also: Sequence[str] = (),
    depth_first: bool = False,
) -> tuple[set[str], list[dict], bool, int]:
    """BFS around start_id collecting edges until a token budget is hit.

    Returns (visited_ids, edges, truncated, approx_tokens). Shared by
    graphlore_subgraph and graphlore_locate. ``edge_set`` (from :func:`_edge_set`)
    restores the true orientation of each collected edge: the undirected
    adjacency flattens direction, and an edge reached via its reverse entry must
    not be reported as ``B —calls→ A`` when the graph says ``A —calls→ B``.
    ``order`` is a sort key over a node's ``(neighbor, relation)`` entries: what
    comes first is what the budget keeps. ``edge_flags`` (from :func:`_edge_flags`)
    adds ``confidence`` / ``resolved_by`` to the edges that carry them.
    ``also`` are more nodes to start from (each at depth 0, after ``start_id``),
    and ``depth_first`` follows each branch to ``hops`` before the next one:
    graphlore_query's seeds and its ``dfs``.
    """
    starts = list(dict.fromkeys([start_id, *also]))
    visited = set(starts)
    frontier = deque((s, 0) for s in (reversed(starts) if depth_first else starts))
    collected_edges: list[dict] = []
    seen_pairs: set[tuple[str, ...]] = set()
    truncated = False
    running_chars = 2 + _PAYLOAD_ENVELOPE_CHARS  # "[]" of the edge array + JSON envelope

    while frontier:
        cur, depth = frontier.pop() if depth_first else frontier.popleft()
        if depth >= hops:
            continue
        neighbours = adj.get(cur, [])
        ranked = sorted(neighbours, key=order) if order else neighbours
        pushed: list[tuple[str, int]] = []
        for nb, rel in ranked:
            src, dst = cur, nb
            if (edge_set is not None and (src, dst, rel) not in edge_set
                    and (dst, src, rel) in edge_set):
                src, dst = dst, src  # traversed backwards: emit the true direction
            key = tuple(sorted((cur, nb)) + [rel])  # type: ignore
            if key not in seen_pairs:
                seen_pairs.add(key)
                edge = {"from": labels.get(src, src), "to": labels.get(dst, dst), "relation": rel}
                if edge_flags:
                    edge.update(edge_flags.get((src, dst, rel), {}))
                collected_edges.append(edge)
                # running size estimate instead of re-serializing the whole list (O(n^2))
                running_chars += len(json.dumps(edge, ensure_ascii=False)) + 2
            if nb not in visited:
                visited.add(nb)
                pushed.append((nb, depth + 1))
            if running_chars / _CHARS_PER_TOKEN >= budget_tokens:
                truncated = True
                frontier.clear()
                pushed.clear()
                break
        # a stack pops the last pushed first: push in reverse so the best-ranked
        # neighbour is the branch followed next
        frontier.extend(reversed(pushed) if depth_first else pushed)

    # Report the count via _count_tokens (exact under GRAPHLORE_TOKENIZER=tiktoken,
    # else the heuristic). The budget gate above stays on the fast char heuristic,
    # so the cap is approximate while the reported figure can be exact.
    serialized = json.dumps(collected_edges, ensure_ascii=False)
    envelope_tokens = _approx_tokens("x" * _PAYLOAD_ENVELOPE_CHARS)
    return visited, collected_edges, truncated, max(1, _count_tokens(serialized) + envelope_tokens)


def _strongly_connected_components(forward: _Adj, node_ids: list[str]) -> list[list[str]]:
    """Tarjan's SCC, iterative (no recursion limit on deep/large graphs).

    Each returned component is a maximal set of mutually-reachable nodes; a component
    of size >= 2 (or a single node with a self-edge) contains a cycle.
    """
    index: dict[str, int] = {}
    low: dict[str, int] = {}
    on_stack: dict[str, bool] = {}
    stack: list[str] = []
    counter = 0
    out: list[list[str]] = []
    for root in node_ids:
        if root in index:
            continue
        work: list[tuple[str, int]] = [(root, 0)]
        while work:
            v, pi = work[-1]
            if pi == 0:
                index[v] = low[v] = counter
                counter += 1
                stack.append(v)
                on_stack[v] = True
            recursed = False
            neigh = forward.get(v, [])
            j = pi
            while j < len(neigh):
                w = neigh[j][0]
                if w not in index:
                    work[-1] = (v, j + 1)
                    work.append((w, 0))
                    recursed = True
                    break
                if on_stack.get(w):
                    low[v] = min(low[v], index[w])
                j += 1
            if recursed:
                continue
            if low[v] == index[v]:  # v is an SCC root: pop the component
                comp: list[str] = []
                while True:
                    w = stack.pop()
                    on_stack[w] = False
                    comp.append(w)
                    if w == v:
                        break
                out.append(comp)
            work.pop()
            if work:  # fold v's lowlink back into its parent
                low[work[-1][0]] = min(low[work[-1][0]], low[v])
    return out


def _find_cycles(forward: _Adj) -> tuple[list[list[str]], list[str]]:
    """(cycles, self_loops) from a directed adjacency.

    ``cycles`` are SCCs of size >= 2 (mutually-dependent node groups), largest first;
    ``self_loops`` are nodes with an edge to themselves (reported separately, since a
    self-edge is a degenerate 1-node cycle).
    """
    ids: set[str] = set(forward)
    for lst in forward.values():
        for w, _ in lst:
            ids.add(w)
    self_loops = {s for s in forward for w, _ in forward[s] if w == s}
    sccs = _strongly_connected_components(forward, sorted(ids))
    cycles = sorted((c for c in sccs if len(c) >= 2), key=lambda c: (-len(c), min(c)))
    return cycles, sorted(self_loops)


def _cycle_path(forward: _Adj, comp: list[str]) -> list[str]:
    """One shortest concrete route through a cycle group: ``[a, b, ..., a]``.

    An SCC proves its members are mutually reachable; this names one actual loop
    so a reader can follow it. Starts at the smallest member for a stable result.
    """
    members = set(comp)
    start = min(comp)
    prev: dict[str, str] = {}
    queue = deque([start])
    while queue:
        cur = queue.popleft()
        for nb, _rel_name in forward.get(cur, []):
            if nb == start:
                path = [cur]
                while path[-1] != start:
                    path.append(prev[path[-1]])
                path.reverse()
                return [*path, start]
            if nb in members and nb not in prev:
                prev[nb] = cur
                queue.append(nb)
    return []


# (id(edges), relations) -> (edges, adjacency), identity-guarded like _ADJ_CACHE.
_REL_ADJ_CACHE: dict[tuple[int, frozenset[str]], tuple[list[dict], _Adj]] = {}


def _relation_adjacency(edges: list[dict], relations: frozenset[str]) -> _Adj:
    """Directed adjacency over the edges of the given relations, self-edges
    dropped; built once per graph and relation set. Read it, never change it."""
    key = (id(edges), relations)
    cached = _REL_ADJ_CACHE.get(key)
    if cached is not None and cached[0] is edges:
        return cached[1]
    forward: _Adj = {}
    for s, t, rel in _edge_table(edges):
        if rel in relations and s != t:
            forward.setdefault(s, []).append((t, rel))
    if key not in _REL_ADJ_CACHE and len(_REL_ADJ_CACHE) >= _ADJ_CACHE_MAX:
        _REL_ADJ_CACHE.pop(next(iter(_REL_ADJ_CACHE)), None)  # FIFO
    _REL_ADJ_CACHE[key] = (edges, forward)
    return forward


# id(forward) -> (forward, _find_cycles(forward)), for the adjacencies built
# once per graph (`_relation_adjacency`'s); identity-guarded like _ADJ_CACHE.
_CYCLES_CACHE: dict[int, tuple[_Adj, tuple[list[list[str]], list[str]]]] = {}


def _graph_cycles(forward: _Adj) -> tuple[list[list[str]], list[str]]:
    """``_find_cycles(forward)`` remembered for an adjacency that is kept: the
    same object is the same graph. Its answer is read, never changed."""
    cached = _CYCLES_CACHE.get(id(forward))
    if cached is not None and cached[0] is forward:
        return cached[1]
    got = _find_cycles(forward)
    if id(forward) not in _CYCLES_CACHE and len(_CYCLES_CACHE) >= 4:
        _CYCLES_CACHE.pop(next(iter(_CYCLES_CACHE)), None)  # FIFO
    _CYCLES_CACHE[id(forward)] = (forward, got)
    return got


def _module_import_adjacency(
    nodes: list[dict], edges: list[dict], kind_of: ImportKind | None = None
) -> tuple[_Adj, int]:
    """(file -> [(imported file, import kind)], implicit-package edges ignored).

    The second item of each adjacency entry is WHEN the import runs (see
    ``IMPORT_*``), not a relation name; several edges between two files collapse
    to the one that runs earliest.

    A module's import of its own package's entry file is left out when the edge
    targets the file as a whole: ``from . import x`` makes graphify link the
    module to ``__init__.py``, but the parent package is always imported before
    its submodules, so that edge can never be the reason an import fails. An
    import of a *symbol* defined in ``__init__.py`` is kept.
    """
    return _module_adjacency_of(_file_import_edges(nodes, edges, kind_of))


def _module_adjacency_of(rows: list[tuple[str, str, dict, dict, str]]) -> tuple[_Adj, int]:
    """`_module_import_adjacency` of `_file_import_edges`' rows."""
    rank = {IMPORT_MODULE_LEVEL: 0, IMPORT_UNCLASSIFIED: 1, IMPORT_DEFERRED: 2,
            IMPORT_TYPE_CHECKING: 3}
    best: dict[tuple[str, str], str] = {}
    implicit = 0
    for sf, tf, _e, dst, kind in rows:
        if _is_file_hub_node(dst) and _is_package_entry_of(tf, sf):
            implicit += 1
            continue
        known = best.get((sf, tf))
        if known is None or rank[kind] < rank[known]:
            best[(sf, tf)] = kind
    forward: _Adj = {}
    for (sf, tf), kind in best.items():
        forward.setdefault(sf, []).append((tf, kind))
    return forward, implicit


# (id(nodes), id(edges)) -> (nodes, edges, the kind of each lifted import edge,
# the cycles, implicit-package edges ignored), identity-guarded like _ADJ_CACHE.
_IMPORT_CYCLES_CACHE: dict[
    tuple[int, int], tuple[list[dict], list[dict], list[str], list[dict[str, Any]], int]
] = {}


def _import_cycles(
    nodes: list[dict], edges: list[dict], kind_of: ImportKind | None = None
) -> tuple[list[dict[str, Any]], int]:
    """(`_tiered_import_cycles` of the graph's modules, implicit-package edges
    ignored), remembered per graph. When each import runs is asked again on
    every call, since it is read from the source; the adjacency and its cycles
    are built again only when an answer differs. Read the result, never
    change it."""
    rows = _file_import_edges(nodes, edges, kind_of)
    kinds = [row[4] for row in rows]
    key = (id(nodes), id(edges))
    cached = _IMPORT_CYCLES_CACHE.get(key)
    if (cached is not None and cached[0] is nodes and cached[1] is edges
            and cached[2] == kinds):
        return cached[3], cached[4]
    forward, implicit = _module_adjacency_of(rows)
    tiered = _tiered_import_cycles(forward)
    if key not in _IMPORT_CYCLES_CACHE and len(_IMPORT_CYCLES_CACHE) >= _ADJ_CACHE_MAX:
        _IMPORT_CYCLES_CACHE.pop(next(iter(_IMPORT_CYCLES_CACHE)), None)  # FIFO
    _IMPORT_CYCLES_CACHE[key] = (nodes, edges, kinds, tiered, implicit)
    return tiered, implicit


def _shortest_path(forward: _Adj, members: set[str], src: str, dst: str) -> list[str]:
    """Shortest ``src -> ... -> dst`` route staying inside ``members`` ([] if none)."""
    if src == dst:
        return [src]
    prev: dict[str, str] = {}
    queue = deque([src])
    while queue:
        cur = queue.popleft()
        for nb, _kind in forward.get(cur, []):
            if nb not in members or nb in prev or nb == src:
                continue
            prev[nb] = cur
            if nb == dst:
                path = [dst]
                while path[-1] != src:
                    path.append(prev[path[-1]])
                return path[::-1]
            queue.append(nb)
    return []


def _route(
    adj: _Adj, src: str, dst: str, skip: frozenset[str] = frozenset(),
    avoid: frozenset[str] | set[str] = frozenset(),
) -> list[tuple[str, str, str]] | None:
    """Shortest ``src -> ... -> dst`` walk over ``adj`` as ``(from, to, relation)``
    steps, never along a relation in ``skip`` nor through a node in ``avoid``
    (which may still be an end); ``[]`` when ``src == dst``, None when ``dst``
    cannot be reached. Of two routes of one length the one whose neighbours
    come first in ``adj`` wins, so the answer is deterministic."""
    if src == dst:
        return []
    prev: dict[str, tuple[str, str]] = {}
    queue = deque([src])
    while queue:
        cur = queue.popleft()
        for nb, rel in adj.get(cur, []):
            if rel in skip or nb == src or nb in prev or (nb in avoid and nb != dst):
                continue
            prev[nb] = (cur, rel)
            if nb == dst:
                steps: list[tuple[str, str, str]] = []
                at = dst
                while at != src:
                    back, how = prev[at]
                    steps.append((back, at, how))
                    at = back
                return steps[::-1]
            queue.append(nb)
    return None


# The three kinds of import cycle, most serious first, with the import kinds
# each one's loops may use.
_IMPORT_CYCLE_TIERS: tuple[tuple[str, frozenset[str]], ...] = (
    ("runtime", _IMPORT_RUNS_AT_IMPORT),
    ("deferred", _IMPORT_RUNS_AT_IMPORT | {IMPORT_DEFERRED}),
    ("type-only", _IMPORT_RUNS_AT_IMPORT | {IMPORT_DEFERRED, IMPORT_TYPE_CHECKING}),
)


def _tiered_import_cycles(forward: _Adj) -> list[dict[str, Any]]:
    """Import cycles between modules, classified by when their imports run.

    ``runtime``   — some loop consists of module-level imports only: it can fail
                    at start-up.
    ``deferred``  — the group only closes through an import inside a function.
    ``type-only`` — the group only closes through an import under
                    ``if TYPE_CHECKING:``; it exists for the type checker alone.
    A group is reported once, in the first tier where it is a cycle, with one
    loop through an import that tier needed (``path``) and the kind of each hop
    (``hops``).
    """
    out: list[dict[str, Any]] = []
    seen: set[frozenset[str]] = set()
    lower_of: dict[str, int] = {}  # node -> its cycle group in the previous tier

    def _apart(u: str, v: str) -> bool:
        gu, gv = lower_of.get(u), lower_of.get(v)
        return gu is None or gv is None or gu != gv

    for tier, allowed in _IMPORT_CYCLE_TIERS:
        sub: _Adj = {
            s: [(t, k) for t, k in lst if k in allowed] for s, lst in forward.items()
        }
        groups = _find_cycles(sub)[0]
        for comp in groups:
            key = frozenset(comp)
            if key in seen:
                continue
            seen.add(key)
            members = set(comp)
            path: list[str] = []
            if tier != "runtime":
                # Lead with an import this tier added that joins two parts the
                # earlier tiers kept apart — the edge the cycle depends on.
                newest = IMPORT_DEFERRED if tier == "deferred" else IMPORT_TYPE_CHECKING
                for u in sorted(members):
                    for v, k in sorted(sub.get(u, [])):
                        if k == newest and v in members and _apart(u, v):
                            back = _shortest_path(sub, members, v, u)
                            if back:
                                path = [u, *back]
                                break
                    if path:
                        break
            if not path:
                path = _cycle_path(sub, comp)
            kinds = {(u, v): k for u in members for v, k in sub.get(u, [])}
            out.append({
                "tier": tier, "nodes": comp, "path": path,
                "hops": [kinds.get((a, b), IMPORT_UNCLASSIFIED)
                         for a, b in zip(path, path[1:], strict=False)],
            })
        for i, comp in enumerate(groups):
            for n in comp:
                lower_of[n] = i
    return out


def _hop_distances(
    adj: dict[str, list[tuple[str, str]]], start_id: str, max_hops: int,
    targets: Iterable[str] | None = None,
) -> dict[str, int]:
    """Shortest hop distance from start_id to each node reachable within max_hops.

    With ``targets`` the walk stops once every target has its distance: the reply
    then holds those (and whatever was reached on the way), each still exact,
    since a breadth-first walk reaches a node first by a shortest path.
    """
    dist = {start_id: 0}
    left = None if targets is None else set(targets) - {start_id}
    if left is not None and not left:
        return dist
    frontier = deque([(start_id, 0)])
    while frontier:
        cur, d = frontier.popleft()
        if d >= max_hops:
            continue
        for nb, _rel in adj.get(cur, []):
            if nb not in dist:
                dist[nb] = d + 1
                frontier.append((nb, d + 1))
                if left is not None:
                    left.discard(nb)
                    if not left:
                        return dist
    return dist


# node id -> list of (neighbor id, the whole edge dict). _directed_adjacency keeps
# only the relation, which is all hop-counting needs; impact also wants the
# traversed edge's own recorded position (the reference site), so it needs the edge.
_EAdj = dict[str, list[tuple[str, dict]]]


def _build_directed_edge_adjacency(edges: list[dict]) -> tuple[_EAdj, _EAdj]:
    """(forward, reverse) directed adjacency carrying each traversed edge."""
    forward: _EAdj = {}
    reverse: _EAdj = {}
    for e, (s, t, _rel) in zip(edges, _edge_table(edges), strict=True):
        forward.setdefault(s, []).append((t, e))
        reverse.setdefault(t, []).append((s, e))
    return forward, reverse


# Same id(edges)+identity-guard scheme as _ADJ_CACHE (see there).
_DIR_EDGE_ADJ_CACHE: dict[int, tuple[list[dict], tuple[_EAdj, _EAdj]]] = {}


def _directed_edge_adjacency(edges: list[dict]) -> tuple[_EAdj, _EAdj]:
    """(forward, reverse) edge-carrying adjacency, cached on the edges-list identity."""
    cached = _DIR_EDGE_ADJ_CACHE.get(id(edges))
    if cached is not None and cached[0] is edges:
        return cached[1]
    pair = _build_directed_edge_adjacency(edges)
    if id(edges) not in _DIR_EDGE_ADJ_CACHE and len(_DIR_EDGE_ADJ_CACHE) >= _ADJ_CACHE_MAX:
        _DIR_EDGE_ADJ_CACHE.pop(next(iter(_DIR_EDGE_ADJ_CACHE)), None)  # FIFO
    _DIR_EDGE_ADJ_CACHE[id(edges)] = (edges, pair)
    return pair


def _hop_records(
    adj: _EAdj,
    start_id: str,
    max_hops: int,
    relations: frozenset[str] | None = None,
    seeds: Iterable[str] = (),
    exclude: frozenset[str] = frozenset(),
    edge_ok: Callable[[dict], bool] | None = None,
    expand: Callable[[str], bool] | None = None,
) -> dict[str, tuple[int, str, dict | None]]:
    """Like :func:`_hop_distances`, but records HOW each node was reached.

    Returns ``{node_id: (distance, reached_via_id, discovery_edge)}`` — the edge
    that first reached the node on a shortest path. ``relations=None`` walks
    every edge type, so the distances match _hop_distances exactly. ``seeds`` are
    extra depth-0 entries (used to keep a class's own members reachable when
    containment edges are filtered out); they carry ``None`` as their edge so
    callers can tell them from real hits. ``exclude`` names relations never
    walked, whatever ``relations`` says; ``edge_ok`` rejects single edges (an
    inferred one, under a strict walk); ``expand`` says whether a node reached
    (never the start or a seed) is walked on from: one it refuses is listed
    and goes no further.
    """
    out: dict[str, tuple[int, str, dict | None]] = {start_id: (0, "", None)}
    frontier = deque([(start_id, 0)])
    for s in seeds:
        if s not in out:
            out[s] = (0, "", None)
            frontier.append((s, 0))
    while frontier:
        cur, d = frontier.popleft()
        if d >= max_hops:
            continue
        if expand is not None and out[cur][2] is not None and not expand(cur):
            continue
        for nb, e in adj.get(cur, []):
            rel = _rel(e)
            if rel in exclude or (relations is not None and rel not in relations):
                continue
            if edge_ok is not None and not edge_ok(e):
                continue
            if nb in out:
                continue
            out[nb] = (d + 1, cur, e)
            frontier.append((nb, d + 1))
    return out


def _beyond_hops(
    adj: _EAdj,
    recs: dict[str, tuple[int, str, dict | None]],
    max_hops: int,
    relations: frozenset[str] | None = None,
    exclude: frozenset[str] = frozenset(),
    edge_ok: Callable[[dict], bool] | None = None,
    expand: Callable[[str], bool] | None = None,
) -> int:
    """How many nodes one more hop past ``max_hops`` would add to ``recs`` (a
    :func:`_hop_records` result walked with the same filters). Zero means the
    walk reached everything it could: the hop limit cut nothing off."""
    more: set[str] = set()
    for nid, (d, _via, edge) in recs.items():
        if d != max_hops:
            continue
        if expand is not None and edge is not None and not expand(nid):
            continue
        for nb, e in adj.get(nid, []):
            rel = _rel(e)
            if rel in exclude or (relations is not None and rel not in relations):
                continue
            if edge_ok is not None and not edge_ok(e):
                continue
            if nb not in recs:
                more.add(nb)
    return len(more)
