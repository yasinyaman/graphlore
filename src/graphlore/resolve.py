"""The graph's edges, checked against the project's SCIP index when it has one.

The native engine resolves calls and imports from the source itself; what this
module adds is a compiler's answer (``scip.py``): edges confirmed, added or
contradicted by an index, at read time and never written back to graph.json.
"""
from __future__ import annotations

from dataclasses import dataclass
from typing import Any

from .graph import (
    _CALL_RELATIONS,
    _CONTAINMENT_RELATIONS,
    _DISPATCH_RELATIONS,
    _NON_DEPENDENCY_RELATIONS,
    _bare_name,
    _edge_ends,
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

    def payload(self) -> dict[str, Any]:
        out: dict[str, Any] = {}
        if self.precision is not None:
            out["precision"] = self.precision
        return out

    def note(self) -> str:
        """One line naming what the index said; "" when none was read."""
        p = self.precision
        if p is None:
            return ""
        return (
            f"Checked against a SCIP index ({', '.join(p['tools']) or 'unknown indexer'}): "
            f"{p['confirmed']} edge(s) confirmed, {p['added']} added, "
            f"{p['contradicted']} contradicted (marked AMBIGUOUS, kept)."
        )


def _resolved(nodes: list[dict], edges: list[dict]) -> Resolved:
    """``edges`` checked against a SCIP index when the project has one
    (``_precise``). Cached on the identity of the lists and of the index."""
    return _precise(nodes, Resolved(edges))


# --- a compiler's answer: a SCIP index ------------------------------------------------

SCIP_BY = "scip"
# the nodes a use reads or writes (the native engine's `kind`)
_STATE_KINDS = frozenset({"variable", "property", "constant", "field"})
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
        for file, line in (index.defs_of(symbol) if name else []):
            best = None
            for n in by_file.get(file, []):
                if _is_file_hub_node(n) or _bare_name(_node_label(n)) not in wanted:
                    continue
                try:
                    d = abs(int(_node_line(n)) - line)
                except (TypeError, ValueError):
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

    owners: dict[tuple[str, int], str | None] = {}
    # a native graph's nodes carry their spans: (start, end, id) per file, and
    # the file's own node for what no definition holds
    regions: dict[str, tuple[list[tuple[int, int, str]], str | None] | None] = {}

    def spans_of(file: str) -> tuple[list[tuple[int, int, str]], str | None] | None:
        if file not in regions:
            rows, hub = [], None
            for n in by_file.get(file, []):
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
            regions[file] = (rows, hub) if rows else None
        return regions[file]

    def owner(file: str, line: int) -> str | None:
        key = (file, line)
        if key not in owners:
            known = spans_of(file)
            if known is not None:
                rows, hub = known
                inside = [r for r in rows if r[0] <= line <= r[1]]
                owners[key] = min(inside, key=lambda r: (r[1] - r[0], -r[0]))[2] if inside else hub
            else:
                n = _node_for_location(nodes, file, line, line) if by_file.get(file) else None
                owners[key] = _node_id(n) if n is not None else None
        return owners[key]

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

    # what the index names at each site: (file, line) -> [(name, nodes, outside)]
    sites: dict[tuple[str, int], list[tuple[str, frozenset[str], bool]]] = {}
    confirmed: set[int] = set()
    added: dict[tuple[str, str], dict] = {}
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
        if len(tgts) == 1 and (src, tgt) not in added and not (
                def_line.get(src) == occ.line and holds(tgt, src)):
            added[(src, tgt)] = {
                "source": src, "target": tgt,
                "relation": relation(occ, tgt),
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
    if index.errors:
        precision["errors"] = index.errors
    if not (confirmed or added or contradicted):
        return Resolved(base.edges, precision)
    out: list[dict] = []
    for i, e in enumerate(base.edges):
        if i in confirmed:
            out.append({**e, "confidence": "EXTRACTED", "scip": "confirmed"})
        elif i in contradicted:
            out.append({**e, "confidence": "AMBIGUOUS", "scip": "contradicted"})
        else:
            out.append(e)
    out += added.values()
    return Resolved(out, precision)
