"""The graph's edges, checked against the project's SCIP index when it has one.

The native engine resolves calls and imports from the source itself; what this
module adds is a compiler's answer (``scip.py``): edges confirmed, added or
contradicted by an index, and the edges an enabled plugin adds (``plugin.py``),
at read time and never written back to graph.json.
"""
from __future__ import annotations

from dataclasses import dataclass
from typing import Any

from . import plugin as plugin_mod
from .graph import (
    _CALL_RELATIONS,
    _CONTAINMENT_RELATIONS,
    _DISPATCH_RELATIONS,
    _NON_DEPENDENCY_RELATIONS,
    _bare_name,
    _edge_ends,
    _edge_rel,
    _is_file_hub_node,
    _node_file,
    _node_id,
    _node_label,
    _node_line,
    _rel,
)
from .spans import (
    _node_for_location,
    _nodes_by_file,
    _norm_relpath,
    _resolve_in_project,
)


@dataclass
class Resolved:
    """The graph's edges as a SCIP index confirmed, added or contradicted them.

    ``edges`` IS the list passed in when no index was read, so identity-keyed
    caches keep hitting; otherwise it is built once per graph and index.
    """

    edges: list[dict]
    # what a SCIP index said of the edges (``_precise``): None when none was read
    precision: dict[str, Any] | None = None
    # what each enabled plugin's edge providers gave (``_plugin_edges``): None
    # when no plugin gives edges
    plugins: dict[str, Any] | None = None

    def payload(self) -> dict[str, Any]:
        out: dict[str, Any] = {}
        if self.precision is not None:
            out["precision"] = self.precision
        if self.plugins is not None:
            out["plugin_edges"] = self.plugins
        return out

    def note(self) -> str:
        """One line naming what the index and the plugins said; "" when neither
        did."""
        return " ".join(t for t in (self._scip_note(), self._plugin_note()) if t)

    def _plugin_note(self) -> str:
        if not self.plugins:
            return ""
        bits = []
        for name, p in self.plugins.items():
            if p.get("error"):
                bits.append(f"{name}: failed ({p['error']})")
            else:
                bits.append(f"{name}: {p['added']} edge(s) added"
                            + (f", {p['dropped']} dropped" if p["dropped"] else ""))
        return ("Edges from plugins (resolved_by plugin:<name>, not in graph.json): "
                + "; ".join(bits) + ".")

    def _scip_note(self) -> str:
        p = self.precision
        if p is None:
            return ""
        text = (
            f"Checked against a SCIP index ({', '.join(p['tools']) or 'unknown indexer'}): "
            f"{p['confirmed']} edge(s) confirmed, {p['added']} added, "
            f"{p['contradicted']} contradicted (marked AMBIGUOUS, kept)."
        )
        impl = p.get("implementations") or {}
        if impl.get("confirmed") or impl.get("added"):
            text += (f" Implementations and overrides the index names: {impl['confirmed']} "
                     f"confirmed, {impl['added']} added.")
        return text


def _resolved(nodes: list[dict], edges: list[dict]) -> Resolved:
    """``edges`` checked against a SCIP index when the project has one
    (``_precise``), then with the edges enabled plugins add (``_plugin_edges``).
    Cached on the identity of the lists and of the index."""
    return _plugin_edges(nodes, _precise(nodes, Resolved(edges)))


# --- what plugins add -----------------------------------------------------------------

# (id(nodes), id(base edges), plugin generation) -> (nodes, edges, Resolved)
_PLUGIN_CACHE: dict[tuple[int, int, int], tuple[list[dict], list[dict], Resolved]] = {}
_PLUGIN_CACHE_MAX = 4
# what a plugin's edge may carry besides its ends and relation
_PLUGIN_EDGE_KEYS = ("confidence", "source_file", "source_location", "context", "weight")


def _plugin_edges(nodes: list[dict], base: Resolved) -> Resolved:
    """``base`` with the edges each enabled plugin's providers give
    (``api.edges``), never written back.

    A provider is called with the nodes and ``base.edges``. An edge whose ends
    are not both nodes, whose relation is no string, or that ``base`` (or an
    earlier provider) already has as ``(source, target, relation)`` is dropped
    and counted; the rest carry ``resolved_by: "plugin:<name>"`` and a
    ``confidence`` (``INFERRED`` unless the plugin says ``EXTRACTED`` or
    ``AMBIGUOUS``). A provider that raises adds nothing and its error is
    reported. With no provider ``base`` comes back as it is, so identity-keyed
    caches keep hitting."""
    providers = plugin_mod.edge_providers()
    if not providers:
        return base
    ident = (id(nodes), id(base.edges), plugin_mod.GENERATION)
    hit = _PLUGIN_CACHE.get(ident)
    if hit is not None and hit[0] is nodes and hit[1] is base.edges:
        return hit[2]
    ids = {str(_node_id(n)) for n in nodes}
    have = {(*_edge_ends(e), _edge_rel(e)) for e in base.edges}
    added: list[dict] = []
    stats: dict[str, Any] = {}
    for prov in providers:
        st = stats.setdefault(prov.plugin, {"added": 0, "dropped": 0})
        mine: list[dict] = []
        mine_keys: set[tuple[str, str, str]] = set()
        dropped = 0
        try:
            for e in plugin_mod.iterate(prov.fn(nodes, base.edges)):
                if not isinstance(e, dict):
                    dropped += 1
                    continue
                s, t, rel = e.get("source"), e.get("target"), e.get("relation")
                if not (isinstance(rel, str) and rel.strip()) or str(s) not in ids \
                        or str(t) not in ids:
                    dropped += 1
                    continue
                key = (str(s), str(t), rel)
                if key in have or key in mine_keys:
                    dropped += 1
                    continue
                mine_keys.add(key)
                edge = {"source": str(s), "target": str(t), "relation": rel}
                edge.update({k: e[k] for k in _PLUGIN_EDGE_KEYS if k in e})
                if edge.get("confidence") not in plugin_mod.CONFIDENCES:
                    edge["confidence"] = "INFERRED"
                edge["resolved_by"] = f"plugin:{prov.plugin}"
                mine.append(edge)
        except Exception as exc:  # noqa: BLE001 - a plugin's failure must not fail the tool
            st["error"] = f"{type(exc).__name__}: {str(exc).strip()[:200]}"
            continue
        have |= mine_keys
        added += mine
        st["added"] += len(mine)
        st["dropped"] += dropped
    result = Resolved(base.edges + added if added else base.edges, base.precision, stats)
    if ident not in _PLUGIN_CACHE and len(_PLUGIN_CACHE) >= _PLUGIN_CACHE_MAX:
        _PLUGIN_CACHE.pop(next(iter(_PLUGIN_CACHE)), None)  # FIFO
    _PLUGIN_CACHE[ident] = (nodes, base.edges, result)
    return result


# --- a compiler's answer: a SCIP index ------------------------------------------------

SCIP_BY = "scip"
# the nodes a use reads or writes (the native engine's `kind`)
_STATE_KINDS = frozenset({"variable", "property", "constant", "field"})
# a type -> a type it is written from or satisfies (Go: a struct that embeds
# a type has its methods, and so satisfies what that type does)
_HERITAGE_RELATIONS = frozenset({"inherits", "extends", "implements", "mixes_in", "embeds"})
# the kinds of symbol a type implements rather than inherits (`scip.KINDS`)
_IMPLEMENTED_KINDS = frozenset({"Interface", "Trait", "Protocol", "TypeClass", "Concept"})
_WRITE_OPERATORS = ("=", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>=",
                    "??=", "&^=", "++", "--")
# how far a SCIP definition's line may be from the node's (a decorator, a comment
# the extractor counted in) and still be that node
_DEF_LINE_SLACK = 3
# (id(nodes), id(base edges), id(index)) -> (nodes, edges, index, Resolved)
_PRECISE_CACHE: dict[tuple[int, int, int], tuple[list[dict], list[dict], Any, Resolved]] = {}
_PRECISE_CACHE_MAX = 4


def _precise(nodes: list[dict], base: Resolved) -> Resolved:
    """``base`` checked against the project's SCIP index (``scip.py``).

    Each use the index records, other than a definition or an import, is given
    to the node whose span holds it (the source) and the node its symbol's
    definition is (the target, by file, name and nearest line). Then:

    * an edge the graph has between the two is **confirmed**: a copy with
      ``confidence: EXTRACTED`` and ``scip: "confirmed"``;
    * a pair the graph lacks is **added**: ``calls`` when a ``(`` follows the
      name in the source, else ``references``, ``resolved_by: "scip"``;
    * a call or reference the graph has at a site where the index names the
      same name as something else (another node, or a library's symbol) is
      **contradicted**: a copy with ``confidence: AMBIGUOUS`` and
      ``scip: "contradicted"``. It is never removed.

    What the index says implements what (a symbol's ``is_implementation``
    relationships) is read the same way: a method and the method it is written
    for are a ``dispatches_to`` edge from the declaration to the
    implementation, a type and the type it satisfies ``implements`` (or
    ``inherits``), confirmed where the graph has the edge and added where it
    does not; one that a chain of the others already says is left out.

    Nothing changes without an index; the result is cached on the identity of
    the lists and of the index (which ``scip.load`` caches on its files)."""
    from . import scip

    index = scip.load()
    if index is None or not index.documents:
        return base
    ident = (id(nodes), id(base.edges), id(index))
    hit = _PRECISE_CACHE.get(ident)
    if hit is not None and hit[0] is nodes and hit[1] is base.edges and hit[2] is index:
        return hit[3]
    result = _apply_scip(nodes, base, index)
    if ident not in _PRECISE_CACHE and len(_PRECISE_CACHE) >= _PRECISE_CACHE_MAX:
        _PRECISE_CACHE.pop(next(iter(_PRECISE_CACHE)), None)  # FIFO
    _PRECISE_CACHE[ident] = (nodes, base.edges, index, result)
    return result


def _site_line(e: dict) -> int | None:
    raw = str(e.get("source_location") or "")
    digits = raw.lstrip("Ll").split("-")[0].split(":")[0]
    return int(digits) if digits.isdigit() else None


class _Owners:
    """The node a line of a file belongs to: the innermost definition whose
    span holds it, else the file's own node."""

    def __init__(self, nodes: list[dict]) -> None:
        self.nodes = nodes
        self.by_file = _nodes_by_file(nodes)
        self.owners: dict[tuple[str, int], str | None] = {}
        # a native graph's nodes carry their spans: (start, end, id) per file,
        # and the file's own node for what no definition holds
        self.regions: dict[str, tuple[list[tuple[int, int, str]], str | None] | None] = {}

    def spans_of(self, file: str) -> tuple[list[tuple[int, int, str]], str | None] | None:
        if file not in self.regions:
            rows, hub = [], None
            for n in self.by_file.get(file, []):
                if _is_file_hub_node(n):
                    hub = _node_id(n)
                    continue
                try:
                    end = int(n.get("end_line") or 0)
                    start = int(n.get("region_start") or _node_line(n))
                except (TypeError, ValueError):
                    continue
                if end >= start > 0:
                    rows.append((start, end, _node_id(n)))
            self.regions[file] = (rows, hub) if rows else None
        return self.regions[file]

    def of(self, file: str, line: int) -> str | None:
        key = (file, line)
        if key not in self.owners:
            known = self.spans_of(file)
            if known is not None:
                rows, hub = known
                inside = [r for r in rows if r[0] <= line <= r[1]]
                self.owners[key] = (min(inside, key=lambda r: (r[1] - r[0], -r[0]))[2]
                                    if inside else hub)
            else:
                n = (_node_for_location(self.nodes, file, line, line)
                     if self.by_file.get(file) else None)
                self.owners[key] = _node_id(n) if n is not None else None
        return self.owners[key]


# (id(nodes), id(index)) -> (nodes, index, the uses)
_EXTERNAL_CACHE: dict[tuple[int, int], tuple[list[dict], Any, dict]] = {}


def _external_uses(nodes: list[dict]) -> dict[str, Any] | None:
    """The uses of other packages' symbols the project's SCIP index records,
    None without an index: ``{"tools": [...], "packages": {(manager, name,
    version): {symbol: {"files": {file: uses}, "by": {node id: file}}}}}``.

    A symbol is another package's when the index defines it nowhere in the
    project, the compiler did not write it under a type of the project
    (``Index.synthetic``) and its package is none the project's definitions
    are of. Imports and the names of modules and packages themselves are left
    out: what is counted is a use of something a package holds. A lower bound,
    as the index is: a use under an alias is not read (``mismatched``)."""
    from . import scip

    index = scip.load()
    if index is None or not index.documents:
        return None
    ident = (id(nodes), id(index))
    hit = _EXTERNAL_CACHE.get(ident)
    if hit is not None and hit[0] is nodes and hit[1] is index:
        return hit[2]
    own = {scip.package_of(s)[:2] for s in index.defs}
    owner = _Owners(nodes).of
    external: dict[str, tuple[str, str, str] | None] = {}
    packages: dict[tuple[str, str, str], dict[str, dict[str, Any]]] = {}
    for occ in index.refs:
        if occ.roles & (scip.DEFINITION | scip.IMPORT):
            continue
        pkg = external.get(occ.symbol, ())
        if pkg == ():
            pkg = None
            where = scip.package_of(occ.symbol)
            desc = scip.descriptor(occ.symbol).rstrip()
            if (where[1] and where[:2] not in own and desc
                    and not desc.endswith(("/", "__init__:"))
                    and scip.bare_name(occ.symbol)
                    and not index.defs_of(occ.symbol) and not index.synthetic(occ.symbol)):
                pkg = where
            external[occ.symbol] = pkg
        if pkg is None:
            continue
        row = packages.setdefault(pkg, {}).setdefault(  # type: ignore[arg-type]
            occ.symbol, {"files": {}, "by": {}})
        row["files"][occ.file] = row["files"].get(occ.file, 0) + 1
        src = owner(occ.file, occ.line)
        if src is not None:
            row["by"].setdefault(src, occ.file)
    out = {"tools": list(index.tools), "packages": packages}
    if len(_EXTERNAL_CACHE) >= _PRECISE_CACHE_MAX:
        _EXTERNAL_CACHE.pop(next(iter(_EXTERNAL_CACHE)), None)
    _EXTERNAL_CACHE[ident] = (nodes, index, out)
    return out


def _apply_scip(nodes: list[dict], base: Resolved, index: Any) -> Resolved:
    from . import scip

    by_file = _nodes_by_file(nodes)
    def_node: dict[str, frozenset[str]] = {}

    def node_of(symbol: str) -> frozenset[str]:
        """The nodes a symbol's definitions are: several for a partial type
        or for namesakes the indexer gives one symbol."""
        if symbol in def_node:
            return def_node[symbol]
        got: set[str] = set()
        name = scip.bare_name(symbol)
        # a constructor is named as its type, or (TypeScript) `constructor`
        wanted = {name, "constructor"} if scip.constructed_type(symbol) else {name}
        # the nodes of the type a member hangs off (`…/Svc#Base.` is `…/Svc#`'s)
        held_by = scip.owner_of(symbol) if name else ""
        types = node_of(held_by) if held_by.endswith("#") else frozenset()
        for file, line in (index.defs_of(symbol) if name else []):
            best = None
            for n in by_file.get(file, []):
                if _is_file_hub_node(n) or _bare_name(_node_label(n)) not in wanted:
                    continue
                try:
                    d = abs(int(_node_line(n)) - line)
                except (TypeError, ValueError):
                    continue
                # a namesake a few lines off is the member only when its type
                # holds it (Go's embedded field `util.Base` of `Svc` has no
                # node, and `var Base` three lines above is not it)
                if d and types and not any(holds(t, _node_id(n)) for t in types):
                    continue
                if d <= _DEF_LINE_SLACK and (best is None or d < best[0]):
                    best = (d, _node_id(n))
            # C, C++: the definitions of one name in one file are the
            # branches of an `#if` (`typedef UNITY_INT64 UNITY_INT;` beside its
            # 32-bit twin), which the engine and the indexer may read apart:
            # any of them, as namesakes (a use of one confirms, adds no
            # edge); never another type's member of the name
            if file.rsplit(".", 1)[-1].lower() in scip.C_FAMILY_SUFFIXES:
                same = [n for n in by_file.get(file, []) if not _is_file_hub_node(n)
                        and _bare_name(_node_label(n)) in wanted]
                quals = {str(n.get("qualname") or _node_label(n)) for n in same}
                if best is not None:
                    q = next(str(n.get("qualname") or _node_label(n)) for n in same
                             if _node_id(n) == best[1])
                    got.update(_node_id(n) for n in same
                               if str(n.get("qualname") or _node_label(n)) == q)
                elif len(quals) == 1:
                    got.update(_node_id(n) for n in same)
            if best:
                got.add(best[1])
        def_node[symbol] = frozenset(got)
        return def_node[symbol]

    owner = _Owners(nodes).of

    lines_of: dict[str, list[str] | None] = {}

    def after(occ: Any) -> str:
        """The source after the use's name, on its line."""
        if occ.file not in lines_of:
            path = _resolve_in_project(occ.file)
            try:
                lines_of[occ.file] = (path.read_text(encoding="utf-8-sig", errors="replace")
                                      .split("\n") if path else None)
            except OSError:
                lines_of[occ.file] = None
        text = lines_of[occ.file]
        if not text or occ.line > len(text):
            return ""
        return text[occ.line - 1][occ.end_char:].lstrip()

    state = {_node_id(n) for n in nodes if n.get("kind") in _STATE_KINDS}

    def relation(occ: Any, tgt: str) -> str:
        """What a use is, from the source after its name (the indexers mark
        no access): `(` a call; of state, an assignment (or a Go composite
        literal's key, `Command{Use: "c"}`) a write, else a read; else a
        reference."""
        rest = after(occ)
        if rest.startswith(("(", "!(", "::<")):
            return "calls"
        if tgt not in state:
            return "references"
        # an index that marks a write says so; a read it marks says nothing
        # (scip-go and scip-python mark every use a read, writes too)
        if occ.roles & scip.WRITE:
            return "writes"
        if rest.startswith(_WRITE_OPERATORS) and not rest.startswith(("==", "=>")):
            return "writes"
        if occ.file.endswith(".go") and rest.startswith(":") and not rest.startswith(":="):
            return "writes"
        return "reads"

    dependency = [
        i for i, e in enumerate(base.edges)
        if _rel(e) not in _NON_DEPENDENCY_RELATIONS and _rel(e) not in _CONTAINMENT_RELATIONS
    ]
    pairs: dict[tuple[str, str], list[int]] = {}
    for i in dependency:
        s, t = _edge_ends(base.edges[i])
        pairs.setdefault((s, t), []).append(i)
    # a method and the methods written for it (`dispatches_to`): an indexer
    # that names the implementation a call runs (rust-analyzer's `impl Show
    # for Num`) confirms the graph's edge to the trait's method it calls
    overrider_of: dict[str, set[str]] = {}
    for e in base.edges:
        if _rel(e) in _DISPATCH_RELATIONS:
            s, t = _edge_ends(e)
            overrider_of.setdefault(t, set()).add(s)
    # what holds each node, and the line it is defined on: a definition's own
    # signature naming what holds it (a Go method's receiver, `func (m *Mux)
    # Route(`) says what the containment edge says, and adds nothing
    parent: dict[str, str] = {}
    for e in base.edges:
        if _rel(e) in _CONTAINMENT_RELATIONS:
            s, t = _edge_ends(e)
            parent.setdefault(t, s)
    def_line: dict[str, int] = {}
    for n in nodes:
        try:
            def_line[_node_id(n)] = int(_node_line(n))
        except (TypeError, ValueError):
            pass

    label_of = {_node_id(n): _bare_name(_node_label(n)) for n in nodes}
    # a constructor -> its type (a definition named as what holds it)
    ctor_of = {c: p for c, p in parent.items()
               if label_of.get(c) and (label_of.get(c) == label_of.get(p)
                                       or label_of.get(c) == "constructor")}

    def holds(tgt: str, src: str) -> bool:
        seen = {src}
        cur = parent.get(src)
        while cur is not None and cur not in seen:
            if cur == tgt:
                return True
            seen.add(cur)
            cur = parent.get(cur)
        return False

    # --- implementations: what the index says is written for what -----------------
    heritage: dict[tuple[str, str], list[int]] = {}
    dispatch: dict[tuple[str, str], list[int]] = {}
    for i, e in enumerate(base.edges):
        r = _rel(e)
        if r in _HERITAGE_RELATIONS:
            heritage.setdefault(_edge_ends(e), []).append(i)
        elif r in _DISPATCH_RELATIONS:
            dispatch.setdefault(_edge_ends(e), []).append(i)
    # (impl type, base type) -> the base's symbol; (base method, impl method)
    said_types: dict[tuple[str, str], str] = {}
    said_methods: set[tuple[str, str]] = set()
    for sym, info in index.info.items():
        if not info.implements:
            continue
        mine = node_of(sym)
        if len(mine) != 1:
            continue
        impl = next(iter(mine))
        is_type = sym.rstrip().endswith("#")
        for base_sym in info.implements:
            if base_sym.rstrip().endswith("#") != is_type:
                continue
            theirs = node_of(base_sym)
            if len(theirs) != 1 or impl in theirs:
                continue
            if is_type:
                said_types.setdefault((impl, next(iter(theirs))), base_sym)
            else:
                said_methods.add((next(iter(theirs)), impl))

    def without_chains(said: set[tuple[str, str]],
                       have: set[tuple[str, str]]) -> list[tuple[str, str]]:
        """The pairs of ``said`` the graph lacks and no chain of the others
        says: an indexer lists every base of a type (and every declaration a
        method is written for), the nearest and the ones above it."""
        nxt: dict[str, set[str]] = {}
        for a, b in said | have:
            nxt.setdefault(a, set()).add(b)

        def reaches(start: str, goal: str) -> bool:
            seen, todo = {start}, [start]
            while todo:
                for n in nxt.get(todo.pop(), ()):
                    if n == goal:
                        return True
                    if n not in seen:
                        seen.add(n)
                        todo.append(n)
            return False

        return sorted((a, b) for a, b in said - have
                      if not any(mid != b and reaches(mid, b) for mid in nxt.get(a, ())))

    impl_confirmed: set[int] = set()
    for pair in said_methods:
        impl_confirmed.update(dispatch.get(pair, ()))
    for pair in said_types:
        impl_confirmed.update(heritage.get(pair, ()))
    file_of = {_node_id(n): _node_file(n) for n in nodes}
    impl_added: list[dict] = []

    def said_edge(src: str, tgt: str, relation: str, at: str, **extra: str) -> None:
        impl_added.append({
            "source": src, "target": tgt, "relation": relation, "confidence": "EXTRACTED",
            "source_file": _norm_relpath(str(file_of.get(at) or "")),
            "source_location": f"L{def_line[at]}" if at in def_line else "",
            **extra, "resolved_by": SCIP_BY, "scip": "added",
        })

    for decl, impl in without_chains(said_methods, set(dispatch)):
        said_edge(decl, impl, "dispatches_to", impl, context="override")
        # a use the index binds to the implementation confirms the graph's
        # edge to the declaration, as with the graph's own dispatch edges
        overrider_of.setdefault(impl, set()).add(decl)
    for impl, base_node in without_chains(set(said_types), set(heritage)):
        kind = index.info[said_types[(impl, base_node)]].kind if \
            said_types[(impl, base_node)] in index.info else ""
        said_edge(impl, base_node,
                  "implements" if kind in _IMPLEMENTED_KINDS else "inherits", impl)

    # what the index names at each site: (file, line) -> [(name, nodes, outside)]
    sites: dict[tuple[str, int], list[tuple[str, frozenset[str], bool]]] = {}
    confirmed: set[int] = set()
    # one edge per pair; of state, one per pair and relation (a definition
    # that reads a field and writes it has both)
    added: dict[tuple[str, str, str], dict] = {}
    names: dict[str, str] = {}
    # the uses, one per range and name: scip-typescript writes both accessors
    # of a property (`<get>body`, `<set>body`) at every use of it, which is
    # one use of either, as two namesakes are
    uses: dict[tuple[str, int, int, int, str], list[Any]] = {}
    for occ in index.refs:
        if occ.roles & (scip.DEFINITION | scip.IMPORT):
            continue
        name = names.get(occ.symbol)
        if name is None:
            name = names[occ.symbol] = scip.bare_name(occ.symbol)
        if name:
            uses.setdefault((occ.file, occ.line, occ.char, occ.end_char, name), []).append(occ)
    for (_f, _l, _c, _e, name), same_use in uses.items():
        occ = same_use[0]
        tgts = frozenset().union(*(node_of(o.symbol) for o in same_use))
        sites.setdefault((occ.file, occ.line), []).append(
            (name, tgts, not any(index.defs_of(o.symbol) or index.synthetic(o.symbol)
                                 for o in same_use)))
        if not tgts:
            continue
        src = owner(occ.file, occ.line)
        if src is None or src in tgts:
            continue
        # a constructor's use is a use of its type too (`[Option(…)]`, an
        # edge the graph writes to `OptionAttribute`; `new Command()`, to
        # the class beside the constructor)
        have = [i for t in tgts for i in pairs.get((src, t), ())]
        have += [i for t in tgts if (p := ctor_of.get(t)) is not None
                 for i in pairs.get((src, p), ())]
        have += [i for t in tgts for b in overrider_of.get(t, ()) for i in pairs.get((src, b), ())]
        if have:
            confirmed.update(have)
            continue
        # a use of one of several namesakes adds no edge: which one is not said
        tgt = next(iter(tgts))
        if len(tgts) != 1 or (src, tgt, "") in added:
            continue
        rel_ = relation(occ, tgt) if tgt in state else ""
        if (src, tgt, rel_) not in added and not (
                def_line.get(src) == occ.line and holds(tgt, src)):
            added[(src, tgt, rel_)] = {
                "source": src, "target": tgt,
                "relation": rel_ or relation(occ, tgt),
                "confidence": "EXTRACTED", "source_file": occ.file,
                "source_location": f"L{occ.line}", "resolved_by": SCIP_BY, "scip": "added",
            }

    labels = label_of
    # only an edge to the project's own code can be contradicted: one to an
    # external node already says "the library's", as the index does
    own = {_node_id(n) for n in nodes if _node_file(n) and n.get("type") != "external"}
    contradicted: set[int] = set()
    for i in dependency:
        if i in confirmed:
            continue
        e = base.edges[i]
        if _rel(e) not in _CALL_RELATIONS and _rel(e) != "references":
            continue
        line = _site_line(e)
        file = _norm_relpath(str(e.get("source_file") or ""))
        said = sites.get((file, line)) if line is not None else None
        if not said:
            continue
        s, t = _edge_ends(e)
        if t not in own:
            continue
        name = labels.get(t, "")
        same = [x for x in said if x[0] == name]
        # the index names this name here as something else: another node of the
        # graph, or a symbol defined outside the project
        # (a constructor is its type where the index names only the type:
        # scip-dotnet's `new RestRequest()`)
        held_by = ctor_of.get(t)
        if same and all((x[1] and t not in x[1] and held_by not in x[1]
                         and not any(ctor_of.get(c) == t for c in x[1]))
                        or (not x[1] and x[2]) for x in same):
            contradicted.add(i)

    precision = {
        "source": index.sources, "tools": index.tools, "documents": index.documents,
        "confirmed": len(confirmed), "added": len(added), "contradicted": len(contradicted),
        # uses whose source text is not their symbol's name: not read
        "mismatched": index.mismatched,
    }
    if index.info:
        precision["implementations"] = {"confirmed": len(impl_confirmed),
                                        "added": len(impl_added)}
    if index.errors:
        precision["errors"] = index.errors
    if not (confirmed or added or contradicted or impl_confirmed or impl_added):
        return Resolved(base.edges, precision)
    out: list[dict] = []
    for i, e in enumerate(base.edges):
        if i in confirmed or i in impl_confirmed:
            out.append({**e, "confidence": "EXTRACTED", "scip": "confirmed"})
        elif i in contradicted:
            out.append({**e, "confidence": "AMBIGUOUS", "scip": "contradicted"})
        else:
            out.append(e)
    out += added.values()
    out += impl_added
    return Resolved(out, precision)
