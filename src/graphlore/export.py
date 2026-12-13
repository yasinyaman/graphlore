"""``graphlore export graphml|cypher|mermaid|wiki|obsidian``: graph.json in the
formats other tools read.

- ``graphml``: ``graph.graphml``, for Gephi, yEd, Cytoscape or networkx.
- ``cypher``: ``graph.cypher``, ``MERGE`` statements for Neo4j or another
  Cypher database (``cypher-shell -f graph.cypher``). Nothing is pushed: the
  file is the hand-off, and graphlore keeps no database credentials.
- ``mermaid``: ``architecture.md``, a Markdown file of Mermaid flowcharts
  (the communities and the edges between them, then each community's most
  connected nodes) that GitHub and most editors draw.
- ``wiki``: a folder of Markdown pages, an index, a page per community and a
  page per most connected node, joined by relative links.
- ``obsidian``: the same pages as an Obsidian vault (``[[links]]`` and front
  matter).

Each writer is a function of the nodes and edges that returns text (a folder:
a dict of file name to text), deterministic: rows sorted by id, nothing that
depends on the time. Text from the repository is escaped for the format it
goes into and never becomes markup. A list that is cut says what it left out.
A folder is written only where every file there is one this export wrote
before (its manifest), unless forced.

Imports ``graph`` and ``config`` only; ``run`` takes the scope module lazily.
"""
from __future__ import annotations

import json
import re
from collections import Counter, defaultdict
from pathlib import Path
from typing import Any
from xml.sax.saxutils import escape, quoteattr

from . import config
from .graph import (
    _NON_DEPENDENCY_RELATIONS,
    _edge_ends,
    _edge_rel,
    _is_external_node,
    _node_file,
    _node_id,
    _node_label,
    _node_line,
    _node_type,
)

FORMATS = ("graphml", "cypher", "mermaid", "wiki", "obsidian")
FOLDER_FORMATS = ("wiki", "obsidian")
DEFAULT_OUTPUT = {
    "graphml": "graph.graphml", "cypher": "graph.cypher", "mermaid": "architecture.md",
    "wiki": "wiki", "obsidian": "obsidian",
}
MANIFEST = ".graphlore-export.json"

# How much a drawing or a page holds before it says what it left out.
MERMAID_COMMUNITIES = 30
MERMAID_LINKS = 60
MERMAID_MEMBERS = 15
WIKI_MEMBERS = 40
WIKI_TOP_NODES = 25
WIKI_NEIGHBOURS = 30

_XML_ILLEGAL = re.compile("[\x00-\x08\x0b\x0c\x0e-\x1f\ufffe\uffff]")


class ExportError(Exception):
    """An export that would overwrite what it did not write, or cannot be read."""


# ── what the formats share ───────────────────────────────────────────────────


def _kind(n: dict) -> str:
    return str(n.get("kind") or _node_type(n) or "")


def _community(n: dict) -> str | None:
    raw = n.get("community", n.get("cluster"))
    return None if raw is None or raw == "" else str(raw)


def _line(n: dict) -> int | None:
    try:
        line = int(_node_line(n))
    except (TypeError, ValueError):
        return None
    return line if line > 0 else None


def _site(n: dict) -> str:
    f, line = _node_file(n), _line(n)
    return f"{f}:{line}" if f and line else (f or "")


def _edge_site(e: dict) -> str:
    f = str(e.get("source_file") or "")
    m = re.match(r"L?(\d+)", str(e.get("source_location") or ""))
    return f"{f}:{m.group(1)}" if f and m else f


def community_names(nodes: list[dict], labels: dict[str, str] | None = None) -> dict[str, str]:
    """Community id -> name: ``.graphlore_labels.json`` first, then the name the
    engine gave (``community_name``), else ``Community <id>``."""
    labels = labels or {}
    names: dict[str, str] = {}
    for n in sorted(nodes, key=_node_id):
        c = _community(n)
        if c is None or c in names:
            continue
        given = labels.get(c) or n.get("community_name")
        names[c] = str(given).strip() if given and str(given).strip() else f"Community {c}"
    return names


def _ordered(nodes: list[dict], edges: list[dict]) -> tuple[list[dict], list[dict], int]:
    """Nodes by id, the edges whose ends are both nodes by (source, target,
    relation), and how many edges were left out for an end that is no node."""
    ids = {_node_id(n) for n in nodes}
    kept = []
    dropped = 0
    for e in edges:
        s, t = _edge_ends(e)
        if s in ids and t in ids:
            kept.append(e)
        else:
            dropped += 1
    kept.sort(key=lambda e: (*_edge_ends(e), _edge_rel(e)))
    return sorted(nodes, key=_node_id), kept, dropped


def _dependency(e: dict) -> bool:
    return _edge_rel(e).strip().lower() not in _NON_DEPENDENCY_RELATIONS


def _degree(nodes: list[dict], edges: list[dict]) -> Counter[str]:
    deg: Counter[str] = Counter({_node_id(n): 0 for n in nodes})
    for e in edges:
        if _dependency(e):
            s, t = _edge_ends(e)
            deg[s] += 1
            deg[t] += 1
    return deg


# ── GraphML ──────────────────────────────────────────────────────────────────


def _xml(v: object) -> str:
    return escape(_XML_ILLEGAL.sub("", str(v)))


def to_graphml(nodes: list[dict], edges: list[dict],
               names: dict[str, str] | None = None) -> str:
    """The graph as GraphML: a node per node with its label, file, line, kind
    and community, an edge per edge with its relation, confidence and site."""
    names = names if names is not None else community_names(nodes)
    nodes, edges, _dropped = _ordered(nodes, edges)
    out = [
        '<?xml version="1.0" encoding="UTF-8"?>',
        '<graphml xmlns="http://graphml.graphdrawing.org/xmlns">',
    ]
    keys = (("label", "node", "string"), ("file", "node", "string"),
            ("line", "node", "int"), ("kind", "node", "string"),
            ("community", "node", "string"), ("community_name", "node", "string"),
            ("external", "node", "boolean"),
            ("relation", "edge", "string"), ("confidence", "edge", "string"),
            ("site", "edge", "string"))
    for key, where, typ in keys:
        out.append(f'  <key id="{key}" for="{where}" attr.name="{key}" attr.type="{typ}"/>')
    out.append('  <graph id="graphlore" edgedefault="directed">')
    for n in nodes:
        c = _community(n)
        data = {"label": _node_label(n), "file": _node_file(n), "line": _line(n),
                "kind": _kind(n), "community": c,
                "community_name": names.get(c) if c is not None else None,
                "external": "true" if _is_external_node(n) else None}
        out.append(f"    <node id={quoteattr(_XML_ILLEGAL.sub('', _node_id(n)))}>")
        out += [f'      <data key="{k}">{_xml(v)}</data>' for k, v in data.items()
                if v not in (None, "")]
        out.append("    </node>")
    for i, e in enumerate(edges):
        s, t = _edge_ends(e)
        out.append(f"    <edge id=\"e{i}\" source={quoteattr(_XML_ILLEGAL.sub('', s))} "
                   f"target={quoteattr(_XML_ILLEGAL.sub('', t))}>")
        data = {"relation": _edge_rel(e), "confidence": e.get("confidence"),
                "site": _edge_site(e)}
        out += [f'      <data key="{k}">{_xml(v)}</data>' for k, v in data.items()
                if v not in (None, "")]
        out.append("    </edge>")
    out += ["  </graph>", "</graphml>", ""]
    return "\n".join(out)


# ── Cypher ───────────────────────────────────────────────────────────────────


def _cypher_str(v: object) -> str:
    s = str(v).replace("\\", "\\\\").replace("'", "\\'")
    s = s.replace("\n", "\\n").replace("\r", "\\r").replace("\t", "\\t")
    return "'" + s + "'"


def _cypher_name(v: str, fallback: str) -> str:
    """A label or relationship type: letters, digits and ``_``, starting with a
    letter (anything else is dropped), so no text of the graph is ever code."""
    name = re.sub(r"[^A-Za-z0-9_]", "_", v).strip("_")
    name = re.sub(r"_+", "_", name)
    return name if name and name[0].isalpha() else fallback


def to_cypher(nodes: list[dict], edges: list[dict],
              names: dict[str, str] | None = None) -> str:
    """``MERGE`` statements, one per line: every node as ``:Node`` (plus its kind
    as a second label) keyed by ``id``, every edge as a relationship whose type is
    its relation in capitals."""
    names = names if names is not None else community_names(nodes)
    nodes, edges, _dropped = _ordered(nodes, edges)
    out = [
        f"// graphlore export cypher: {len(nodes)} nodes, {len(edges)} relationships.",
        "// Load: cypher-shell -f graph.cypher (an empty database, or one this file "
        "wrote before).",
        "CREATE CONSTRAINT graphlore_node_id IF NOT EXISTS FOR (n:Node) REQUIRE n.id IS UNIQUE;",
    ]
    for n in nodes:
        c = _community(n)
        props = {"label": _node_label(n), "file": _node_file(n), "line": _line(n),
                 "kind": _kind(n), "community": c,
                 "community_name": names.get(c) if c is not None else None,
                 "external": True if _is_external_node(n) else None}
        sets = ", ".join(
            f"n.{k} = {v if isinstance(v, int) and not isinstance(v, bool) else 'true' if v is True else _cypher_str(v)}"  # noqa: E501
            for k, v in props.items() if v not in (None, ""))
        kind = _cypher_name(_kind(n).title().replace(" ", ""), "")
        extra = f" SET n:{kind}" if kind and kind != "Node" else ""
        out.append(f"MERGE (n:Node {{id: {_cypher_str(_node_id(n))}}})"
                   + (f" SET {sets}" if sets else "") + extra + ";")
    for e in edges:
        s, t = _edge_ends(e)
        rel = _cypher_name(_edge_rel(e).upper(), "RELATED")
        props = {"relation": _edge_rel(e), "confidence": e.get("confidence"),
                 "site": _edge_site(e)}
        sets = ", ".join(f"r.{k} = {_cypher_str(v)}" for k, v in props.items()
                         if v not in (None, ""))
        out.append(f"MATCH (a:Node {{id: {_cypher_str(s)}}}), (b:Node {{id: {_cypher_str(t)}}}) "
                   f"MERGE (a)-[r:{rel}]->(b)" + (f" SET {sets}" if sets else "") + ";")
    out.append("")
    return "\n".join(out)


# ── Mermaid ──────────────────────────────────────────────────────────────────


def _mermaid_text(v: object, limit: int = 60) -> str:
    """Text for a Mermaid ``["..."]`` label: entity codes for what the parser or
    its HTML would read, one line, cut."""
    s = re.sub(r"\s+", " ", str(v)).strip()
    if len(s) > limit:
        s = s[:limit - 1] + "…"
    for ch, code in (("#", "#35;"), ('"', "#quot;"), ("<", "#lt;"), (">", "#gt;"),
                     ("`", "#96;"), ("&", "#38;")):
        s = s.replace(ch, code)
    return s


def _md_text(v: object) -> str:
    """Repository text as Markdown text: every character Markdown or HTML reads."""
    return re.sub(r"([\\`*_{}\[\]()#+\-.!|<>~&])", r"\\\1", re.sub(r"\s+", " ", str(v)).strip())


def _code(v: object) -> str:
    """Repository text as a Markdown code span, fenced past any backticks it holds."""
    s = re.sub(r"\s+", " ", str(v)).strip()
    run = max((len(m) for m in re.findall(r"`+", s)), default=0)
    fence = "`" * (run + 1)
    pad = " " if s.startswith("`") or s.endswith("`") or not s else ""
    return f"{fence}{pad}{s}{pad}{fence}"


def _groups(nodes: list[dict]) -> dict[str, list[dict]]:
    by: dict[str, list[dict]] = defaultdict(list)
    for n in nodes:
        c = _community(n)
        if c is not None and not _is_external_node(n):
            by[c].append(n)
    return dict(by)


def _between(nodes: list[dict], edges: list[dict]) -> Counter[tuple[str, str]]:
    """Dependency edges between two communities, counted per ordered pair."""
    comm = {_node_id(n): _community(n) for n in nodes if not _is_external_node(n)}
    count: Counter[tuple[str, str]] = Counter()
    for e in edges:
        if not _dependency(e):
            continue
        s, t = _edge_ends(e)
        a, b = comm.get(s), comm.get(t)
        if a is not None and b is not None and a != b:
            count[(a, b)] += 1
    return count


def _by_size(groups: dict[str, list[dict]]) -> list[str]:
    return sorted(groups, key=lambda c: (-len(groups[c]), c))


def to_mermaid(nodes: list[dict], edges: list[dict], names: dict[str, str] | None = None,
               title: str = "", note: str = "") -> str:
    """A Markdown page of Mermaid flowcharts: the communities with the edges
    between them, then each community's most connected nodes."""
    names = names if names is not None else community_names(nodes)
    nodes, edges, _dropped = _ordered(nodes, edges)
    groups = _groups(nodes)
    order = _by_size(groups)
    shown = order[:MERMAID_COMMUNITIES]
    between = _between(nodes, edges)
    links = sorted(((k, v) for k, v in between.items() if k[0] in shown and k[1] in shown),
                   key=lambda kv: (-kv[1], kv[0]))
    cid = {c: f"c{i}" for i, c in enumerate(shown)}
    out = [f"# {_md_text(title or 'Architecture')}", "",
           f"Drawn by `graphlore export mermaid` from graph.json: {len(nodes)} nodes, "
           f"{len(edges)} edges, {len(groups)} communities. An arrow is the dependency "
           "edges (calls, imports, references) from one community to another, with "
           "their count.", ""]
    if note:
        out += [_md_text(note), ""]
    if not groups:
        out += ["The graph has no communities: build it with `graphlore build`.", ""]
        return "\n".join(out)
    if len(order) > len(shown):
        out += [f"The {len(shown)} largest communities of {len(order)} are drawn.", ""]
    if len(links) > MERMAID_LINKS:
        out += [f"The {MERMAID_LINKS} heaviest links of {len(links)} are drawn.", ""]
    out += ["## Communities", "", "```mermaid", "flowchart LR"]
    for c in shown:
        out.append(f'  {cid[c]}["{_mermaid_text(names.get(c, c))} ({len(groups[c])})"]')
    for (a, b), count in links[:MERMAID_LINKS]:
        out.append(f"  {cid[a]} -->|{count}| {cid[b]}")
    out += ["```", ""]
    deg = _degree(nodes, edges)
    for c in shown:
        members = sorted(groups[c], key=lambda n: (-deg[_node_id(n)], _node_id(n)))
        top = members[:MERMAID_MEMBERS]
        ids = {_node_id(n): f"n{i}" for i, n in enumerate(top)}
        inner = [e for e in edges if _dependency(e)
                 and _edge_ends(e)[0] in ids and _edge_ends(e)[1] in ids
                 and _edge_ends(e)[0] != _edge_ends(e)[1]]
        pairs = sorted({(_edge_ends(e)[0], _edge_ends(e)[1]) for e in inner})
        out += [f"## {_md_text(names.get(c, c))}", ""]
        if len(members) > len(top):
            out += [f"Its {len(top)} most connected nodes of {len(members)}.", ""]
        out += ["```mermaid", "flowchart LR"]
        for n in top:
            out.append(f'  {ids[_node_id(n)]}["{_mermaid_text(_node_label(n))}"]')
        for s, t in pairs:
            out.append(f"  {ids[s]} --> {ids[t]}")
        out += ["```", ""]
    return "\n".join(out)


# ── wiki and Obsidian ────────────────────────────────────────────────────────


def _pages(nodes: list[dict], edges: list[dict], names: dict[str, str], link: Any,
           front: Any, title: str, note: str = "") -> dict[str, str]:
    """The pages both folder formats share; ``link(page, text)`` and
    ``front(kind, **fields)`` are the format's own."""
    nodes, edges, _dropped = _ordered(nodes, edges)
    groups = _groups(nodes)
    order = _by_size(groups)
    deg = _degree(nodes, edges)
    by_id = {_node_id(n): n for n in nodes}
    between = _between(nodes, edges)
    page_of_c = {c: f"community-{i + 1}" for i, c in enumerate(order)}
    top = sorted((n for n in nodes if not _is_external_node(n) and deg[_node_id(n)] > 0),
                 key=lambda n: (-deg[_node_id(n)], _node_id(n)))[:WIKI_TOP_NODES]
    page_of_n = {_node_id(n): f"node-{i + 1}" for i, n in enumerate(top)}

    def node_ref(nid: str) -> str:
        n = by_id[nid]
        text = f"{_code(_node_label(n))}"
        if nid in page_of_n:
            text = link(page_of_n[nid], _node_label(n))
        site = _site(n)
        return text + (f" ({_code(site)})" if site else "")

    pages: dict[str, str] = {}
    index = [front("index"), f"# {_md_text(title or 'Code graph')}", "",
             f"{len(nodes)} nodes, {len(edges)} edges, {len(groups)} communities, written "
             "by `graphlore export` from graph.json.", ""]
    if note:
        index += [_md_text(note), ""]
    index += ["## Communities", ""]
    for c in order:
        index.append(f"- {link(page_of_c[c], names.get(c, c))}: {len(groups[c])} nodes")
    index += ["", "## Most connected", ""]
    for n in top:
        index.append(f"- {node_ref(_node_id(n))}: {deg[_node_id(n)]} edges")
    pages["index"] = "\n".join(index) + "\n"

    for c in order:
        members = sorted(groups[c], key=lambda n: (-deg[_node_id(n)], _node_id(n)))
        files = sorted({_node_file(n) for n in members if _node_file(n)})
        lines = [front("community", community=c), f"# {_md_text(names.get(c, c))}", "",
                 f"{len(members)} nodes in {len(files)} file{'' if len(files) == 1 else 's'}. "
                 f"{link('index', 'All communities')}.", "", "## Most connected", ""]
        for n in members[:WIKI_MEMBERS]:
            lines.append(f"- {node_ref(_node_id(n))}")
        if len(members) > WIKI_MEMBERS:
            lines.append(f"- … and {len(members) - WIKI_MEMBERS} more")
        for heading, pairs in (
            ("Depends on", sorted(((b, k) for (a, b), k in between.items() if a == c),
                                  key=lambda x: (-x[1], x[0]))),
            ("Depended on by", sorted(((a, k) for (a, b), k in between.items() if b == c),
                                      key=lambda x: (-x[1], x[0]))),
        ):
            lines += ["", f"## {heading}", ""]
            lines += [f"- {link(page_of_c[o], names.get(o, o))}: {k} edges"
                      for o, k in pairs] or ["- none"]
        lines += ["", "## Files", ""]
        lines += [f"- {_code(f)}" for f in files[:WIKI_MEMBERS]]
        if len(files) > WIKI_MEMBERS:
            lines.append(f"- … and {len(files) - WIKI_MEMBERS} more")
        pages[page_of_c[c]] = "\n".join(lines) + "\n"

    out_edges: dict[str, list[tuple[str, str]]] = defaultdict(list)
    in_edges: dict[str, list[tuple[str, str]]] = defaultdict(list)
    for e in edges:
        if not _dependency(e):
            continue
        s, t = _edge_ends(e)
        if s in page_of_n:
            out_edges[s].append((_edge_rel(e), t))
        if t in page_of_n:
            in_edges[t].append((_edge_rel(e), s))
    for n in top:
        nid = _node_id(n)
        nc = _community(n)
        lines = [front("node", kind=_kind(n)), f"# {_md_text(_node_label(n))}", ""]
        facts = [f"- Kind: {_md_text(_kind(n) or 'unknown')}"]
        if _site(n):
            facts.append(f"- Defined at: {_code(_site(n))}")
        if nc is not None and nc in page_of_c:
            facts.append(f"- Community: {link(page_of_c[nc], names.get(nc, nc))}")
        facts.append(f"- Edges: {deg[nid]}")
        lines += facts
        for heading, rows in (("Uses", out_edges[nid]), ("Used by", in_edges[nid])):
            rows = sorted(set(rows))
            lines += ["", f"## {heading}", ""]
            lines += [f"- {_md_text(rel)}: {node_ref(o)}" for rel, o in rows[:WIKI_NEIGHBOURS]]
            if len(rows) > WIKI_NEIGHBOURS:
                lines.append(f"- … and {len(rows) - WIKI_NEIGHBOURS} more")
            if not rows:
                lines.append("- none in the graph")
        pages[page_of_n[nid]] = "\n".join(lines) + "\n"
    return {f"{name}.md": text for name, text in pages.items()}


def to_wiki(nodes: list[dict], edges: list[dict], names: dict[str, str] | None = None,
            title: str = "", note: str = "") -> dict[str, str]:
    """Markdown pages joined by relative links."""
    names = names if names is not None else community_names(nodes)

    def link(page: str, text: str) -> str:
        return f"[{_md_text(text)}]({page}.md)"

    def front(_page: str, **_fields: Any) -> str:
        return "<!-- written by graphlore export wiki -->"
    return _pages(nodes, edges, names, link, front, title, note)


def _obsidian_link_text(v: object) -> str:
    return re.sub(r"[\[\]|#^\n\r]", " ", str(v)).strip()


def to_obsidian(nodes: list[dict], edges: list[dict], names: dict[str, str] | None = None,
                title: str = "", note: str = "") -> dict[str, str]:
    """The wiki's pages as an Obsidian vault: ``[[page|text]]`` links and front
    matter that tags each page with what it is."""
    names = names if names is not None else community_names(nodes)

    def link(page: str, text: str) -> str:
        return f"[[{page}|{_obsidian_link_text(text)}]]"

    def front(page: str, **fields: Any) -> str:
        rows = ["---", f"tags: [graphlore, {page}]"]
        rows += [f"{k}: {json.dumps(str(v))}" for k, v in sorted(fields.items()) if v]
        return "\n".join(rows + ["---"])
    return _pages(nodes, edges, names, link, front, title, note)


# ── writing ──────────────────────────────────────────────────────────────────


def write_folder(folder: Path, pages: dict[str, str], force: bool = False) -> list[str]:
    """Write ``pages`` into ``folder``, and take out the pages an earlier export
    wrote that this one does not. A folder holding a file no export wrote is
    refused unless ``force``."""
    manifest = folder / MANIFEST
    before: list[str] = []
    if folder.exists():
        try:
            data = json.loads(manifest.read_text(encoding="utf-8")) if manifest.exists() else {}
            before = [str(f) for f in data.get("files", [])] if isinstance(data, dict) else []
        except (OSError, ValueError):
            before = []
        foreign = sorted(p.name for p in folder.iterdir()
                         if p.name != MANIFEST and p.name not in before)
        if foreign and not force:
            raise ExportError(
                f"{folder} holds files this export did not write ({', '.join(foreign[:5])}"
                + (", …" if len(foreign) > 5 else "") + "): pass --force to write there "
                "anyway, or --output another folder")
    folder.mkdir(parents=True, exist_ok=True)
    for name in before:
        if name not in pages and "/" not in name and name != MANIFEST:
            (folder / name).unlink(missing_ok=True)
    for name, text in sorted(pages.items()):
        (folder / name).write_text(text, encoding="utf-8", newline="\n")
    manifest.write_text(json.dumps({"files": sorted(pages)}, indent=1) + "\n",
                        encoding="utf-8")
    return sorted(pages)


def _labels(out_dir: Path) -> dict[str, str]:
    try:
        data = json.loads(config.labels_path(out_dir).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}
    return {str(k): str(v) for k, v in data.items()} if isinstance(data, dict) else {}


def run(fmt: str, *, output: str = "", scope: str = "", force: bool = False,
        title: str = "") -> tuple[list[str], str]:
    """Export the active project's graph: (lines to print, where it went). The
    text formats print to stdout with ``output="-"``."""
    from .graph import _load_graph, _nodes_edges
    from .scope import _scoped

    graph = _load_graph()
    if isinstance(graph, str):
        raise ExportError(graph + " On the command line: graphlore build.")
    nodes, edges = _nodes_edges(graph)
    note, dropped = "", 0
    if scope:
        view = _scoped(nodes, edges, scope, navigation=True)
        if isinstance(view, str):
            raise ExportError(view)
        dropped = len(nodes) - len(view.nodes)
        nodes, edges = view.nodes, view.edges
        note = f" (scope {scope!r}: {dropped} nodes left out)"
    scoped = f"Scope {scope!r}: {dropped} nodes of the graph are left out." if scope else ""
    out_dir = config.out_dir()
    names = community_names(nodes, _labels(out_dir))
    title = title or Path(config.PROJECT_DIR).name
    target = Path(output) if output else out_dir / DEFAULT_OUTPUT[fmt]
    if fmt in FOLDER_FORMATS:
        maker = to_wiki if fmt == "wiki" else to_obsidian
        files = write_folder(target, maker(nodes, edges, names, title, scoped), force=force)
        return [f"{fmt}: {len(files)} pages written to {target}{note}"], str(target)
    if fmt == "mermaid":
        text = to_mermaid(nodes, edges, names, title, scoped)
    elif fmt == "graphml":
        text = to_graphml(nodes, edges, names)
    else:
        text = to_cypher(nodes, edges, names)
    if output == "-":
        return [text], "-"
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(text, encoding="utf-8", newline="\n")
    _n, kept, dropped_edges = _ordered(nodes, edges)
    extra = f"; {dropped_edges} edges to no node left out" if dropped_edges else ""
    return [f"{fmt}: {len(nodes)} nodes, {len(kept)} edges written to {target}{note}{extra}"], \
        str(target)

