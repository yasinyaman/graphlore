"""``graphlore def|callers|callees|chain|importers|tests|outline|query|path|explain|build``:
the graph read from a shell, a script or a CI job, with no MCP client.

On top of the stack like ``change_review`` and ``audit_report``: each command
asks the tools' own functions (or the helpers they use) and prints what they
answer. stdout carries the answer alone, in the shape ``rg`` prints
(``file:line  text``, one per line); notes, cuts and warnings go to stderr.
``--json`` prints one JSON document instead, on every path.

Exit codes, for scripts: ``0`` an answer (an empty one included), ``1`` no graph
or a tool error, ``2`` usage, ``3`` the name matched several definitions (the
candidates go to stderr; ``--first`` takes the one the tools would), ``4`` the
name matched nothing (with the closest names). ``def`` lists every definition of
a name: several are its answer, not an ambiguity.
"""
from __future__ import annotations

import json
import re
import sys
from collections.abc import Callable
from typing import Any

EXIT_OK, EXIT_ERROR, EXIT_USAGE, EXIT_AMBIGUOUS, EXIT_NOT_FOUND = 0, 1, 2, 3, 4

# A reply's own cap is meant for a model's context; a shell reads more.
_BUDGET = 20000
_SITE = re.compile(r"^(?P<file>.*?):L?(?P<line>\d+)(?:-L?\d+)?$")


class _Out:
    """Where a command writes: the answer to stdout, everything else to stderr."""

    def __init__(self, as_json: bool) -> None:
        self.as_json = as_json

    def line(self, text: str) -> None:
        sys.stdout.write(text + "\n")

    def note(self, text: str) -> None:
        sys.stderr.write(text + "\n")

    def doc(self, payload: Any) -> None:
        sys.stdout.write(json.dumps(payload, ensure_ascii=False) + "\n")


def _call(fn: Callable[..., str], *args: Any, **kwargs: Any) -> tuple[str, Any, bool]:
    """Run a tool function and hand back (reply, payload, is_error): the record
    ``_fmt`` / ``_err`` fill for the MCP result."""
    from . import server

    rec = server._CallRecord()
    token = server._CALL.set(rec)
    try:
        out = fn(*args, **kwargs)
    finally:
        server._CALL.reset(token)
    return out, rec.payload, rec.is_error


def _error_exit(payload: Any) -> int:
    return EXIT_NOT_FOUND if isinstance(payload, dict) and payload.get(
        "code") == "not_found" else EXIT_ERROR


def _graph(out: _Out) -> tuple[list[dict], list[dict]] | int:
    from . import server

    graph = server._load_graph()
    if isinstance(graph, str):
        if out.as_json:
            out.doc({"error": graph, "code": "no_graph"})
        else:
            out.note(graph + " On the command line: graphlore build.")
        return EXIT_ERROR
    return server._nodes_edges(graph)


def _site_of(n: dict) -> str:
    from . import server

    return server._site(n) or "(no source location)"


def _source_line(site: str) -> str:
    """The text of the line a ``file:line`` site names, stripped; '' when unknown."""
    from . import server

    m = _SITE.match(site)
    if not m:
        return ""
    got = server._read_source_lines(m.group("file"), int(m.group("line")), int(m.group("line")))
    return got[0][0].strip() if got else ""


def _plain_site(site: object) -> str:
    """``src/a.py:L12`` -> ``src/a.py:12`` (a tool row's site, as ``rg`` writes it)."""
    m = _SITE.match(str(site or ""))
    return f"{m.group('file')}:{m.group('line')}" if m else str(site or "")


def _candidate(n: dict, labels: Any) -> dict[str, str]:
    from . import server

    nid = server._node_id(n)
    return {"id": nid, "label": labels.name(nid, server._node_label(n)), "site": _site_of(n)}


def _resolve(out: _Out, nodes: list[dict], name: str, first: bool) -> dict | int:
    """The one node ``name`` means, or the exit code that says why there is none.

    A name several code definitions share is ambiguous: their candidates are
    listed and the exit is 3, unless ``first`` takes the tools' pick (said on
    stderr). A heading or other document node sharing a definition's name does
    not make it ambiguous. A match by substring alone is said on stderr."""
    from . import server

    picked = server._pick_node(nodes, name)
    if picked.node is None:
        close = server._suggestions(nodes, name)
        if out.as_json:
            out.doc({"error": f"No node matching '{name}'.", "code": "not_found",
                     "did_you_mean": close})
        else:
            out.note(f"not found: no node matching '{name}'")
            for c in close:
                out.note(f"  did you mean {c['label']}  ({c['site']})")
        return EXIT_NOT_FOUND
    candidates = [picked.node, *picked.others]
    if server._is_code_definition(picked.node):
        rivals = [n for n in picked.others if server._is_code_definition(n)]
    else:
        rivals = list(picked.others)
    if picked.how != "id" and rivals and not first:
        labels = server._display_labels(nodes)
        rows = [_candidate(n, labels) for n in candidates]
        if out.as_json:
            out.doc({"error": f"'{name}' matches {picked.total} nodes; pass an id, a "
                     "qualified name or --first.", "code": "ambiguous", "candidates": rows})
        else:
            out.note(f"ambiguous: '{name}' matches {picked.total} nodes; pass an id, a "
                     "qualified name (Class.method) or --first")
            for r in rows:
                out.note(f"  {r['site']}  {r['label']}  id={r['id']}")
        return EXIT_AMBIGUOUS
    if not out.as_json and (rivals or picked.how in ("substring", "unqualified")):
        how = {"substring": "by substring", "unqualified": "by its last name alone"}.get(
            str(picked.how), f"one of {picked.total}")
        out.note(f"'{name}' matched {how}: using {server._node_label(picked.node)} "
                 f"({_site_of(picked.node)})")
    return picked.node


# ── the commands ─────────────────────────────────────────────────────────────


def cmd_def(name: str, *, as_json: bool = False) -> int:
    """Every definition of ``name``: ``file:line  source line``."""
    from . import server

    out = _Out(as_json)
    got = _graph(out)
    if isinstance(got, int):
        return got
    nodes, _ = got
    picked = server._pick_node(nodes, name)
    if picked.node is None:
        missing = _resolve(out, nodes, name, first=False)
        return missing if isinstance(missing, int) else EXIT_NOT_FOUND
    labels = server._display_labels(nodes)
    found = [picked.node, *picked.others]
    found.sort(key=lambda n: server._is_test_node(n))  # stable: production first
    rows = [{**_candidate(n, labels), "text": _source_line(_site_of(n))} for n in found]
    if picked.how == "substring":  # no definition has that name
        if as_json:
            out.doc({"error": f"No node is named '{name}'.", "code": "not_found",
                     "did_you_mean": rows[:10]})
        else:
            out.note(f"not found: no node is named '{name}'; these contain it:")
            for r in rows[:10]:
                out.note(f"  {r['site']}  {r['label']}")
        return EXIT_NOT_FOUND
    if as_json:
        out.doc({"name": name, "matched_by": picked.how, "definitions": rows})
        return EXIT_OK
    for r in rows:
        out.line(f"{r['site']}  {r['text'] or r['label']}")
    return EXIT_OK


def _walk(name: str, direction: str, *, hops: int, as_json: bool, first: bool,
          scope: str) -> int:
    """callers / callees: the call edges ``graphlore_impact`` walks, one row per
    call site, ``file:line  name`` (indented one step per hop past the first)."""
    from . import server

    out = _Out(as_json)
    got = _graph(out)
    if isinstance(got, int):
        return got
    nodes, _ = got
    node = _resolve(out, nodes, name, first)
    if isinstance(node, int):
        return node
    reply, payload, is_error = _call(
        server.graphlore_impact, server._node_id(node), direction=direction, hops=hops,
        budget_tokens=_BUDGET, as_json=True, relations="calls", scope=scope)
    if is_error or not isinstance(payload, dict):
        out.doc(payload) if as_json else out.note(str(payload.get("error") if isinstance(
            payload, dict) else reply))
        return _error_exit(payload)
    if as_json:
        out.doc(payload)
        return EXIT_OK
    for row in payload.get("impacted", []):
        indent = "  " * (int(row.get("distance") or 1) - 1)
        out.line(f"{_plain_site(row.get('site'))}  {indent}{row.get('node')}")
    _say_cut(out, payload)
    if not payload.get("impacted"):
        out.note(server._EMPTY_NOTE)
    return EXIT_OK


def _say_cut(out: _Out, payload: dict) -> None:
    if payload.get("truncated"):
        dropped = payload.get("dropped") or payload.get("not_listed") or "some"
        out.note(f"truncated: {dropped} more row(s) left out"
                 + (f"; {payload['hint']}" if payload.get("hint") else ""))
    elif payload.get("beyond_hops"):
        out.note(f"{payload['beyond_hops']} more past the hops walked (raise --hops)")


def cmd_callers(name: str, *, hops: int = 1, as_json: bool = False, first: bool = False,
                scope: str = "") -> int:
    return _walk(name, "dependents", hops=hops, as_json=as_json, first=first, scope=scope)


def cmd_callees(name: str, *, hops: int = 1, as_json: bool = False, first: bool = False,
                scope: str = "") -> int:
    return _walk(name, "dependencies", hops=hops, as_json=as_json, first=first, scope=scope)


def cmd_chain(src: str, dst: str, *, as_json: bool = False, first: bool = False,
              scope: str = "") -> int:
    """The shortest directed call path from ``src`` to ``dst``: one node per line,
    ``file:line  name``, over the edges the node tools walk (a SCIP index's
    included)."""
    from . import server
    from .graph import _shortest_path

    out = _Out(as_json)
    got = _graph(out)
    if isinstance(got, int):
        return got
    nodes, edges = got
    a = _resolve(out, nodes, src, first)
    if isinstance(a, int):
        return a
    b = _resolve(out, nodes, dst, first)
    if isinstance(b, int):
        return b
    nav = server._nav_view(nodes, edges, scope, True, (a, b))
    if isinstance(nav, str):
        payload = json.loads(nav)
        out.doc(payload) if as_json else out.note(str(payload.get("error")))
        return EXIT_ERROR
    view, _resolved = nav
    calls = [e for e in view.edges if server._edge_rel(e) in server._CALL_RELATIONS]
    forward, _reverse = server._directed_adjacency(calls)
    members = {server._node_id(n) for n in view.nodes}
    ids = _shortest_path(forward, members, server._node_id(a), server._node_id(b))
    by_id = {server._node_id(n): n for n in nodes}
    labels = server._display_labels(nodes)
    rows = [_candidate(by_id[i], labels) for i in ids if i in by_id]
    if as_json:
        out.doc({"from": server._node_label(a), "to": server._node_label(b),
                 "found": bool(rows), "path": rows, "scope": view.payload()})
        return EXIT_OK
    for r in rows:
        out.line(f"{r['site']}  {r['label']}")
    if not rows:
        out.note(f"no call path from {server._node_label(a)} to {server._node_label(b)} "
                 "in the index (`graphlore path` follows every kind of edge, either way)")
    return EXIT_OK


def cmd_importers(target: str, *, as_json: bool = False, first: bool = False) -> int:
    """The files that import a file, a module or a package: ``file:line  runs``,
    where ``runs`` says when the import runs (``ImportChecker``)."""
    from . import server
    from .imports import ImportChecker

    out = _Out(as_json)
    got = _graph(out)
    if isinstance(got, int):
        return got
    nodes, edges = got
    node = _resolve(out, nodes, target, first)
    if isinstance(node, int):
        return node
    tid = server._node_id(node)
    tfile = server._norm_relpath(server._node_file(node))
    hub = server._is_file_hub_node(node)
    # an import of a file may name the file or a definition of it
    targets = {tid} | ({server._node_id(n) for n in nodes
                        if server._norm_relpath(server._node_file(n)) == tfile} if hub else set())
    by_id = {server._node_id(n): n for n in nodes}
    checker = ImportChecker()
    rows: dict[tuple[str, int], dict[str, Any]] = {}
    for e in edges:
        if server._edge_rel(e) not in server._IMPORT_RELATIONS:
            continue
        s, t = server._edge_ends(e)
        if t not in targets or s not in by_id:
            continue
        importer = server._norm_relpath(server._node_file(by_id[s]))
        if not importer or (hub and importer == tfile):
            continue
        loc = str(e.get("source_location") or "")
        m = re.match(r"L?(\d+)", loc)
        line = int(m.group(1)) if m else 0
        imported = tfile or server._node_label(node)
        rows.setdefault((importer, line), {
            "file": importer, "line": line or None,
            "relation": server._edge_rel(e),
            "runs": checker.kind(importer, imported, e),
            "test": server._is_test_node(by_id[s]),
        })
    ordered = sorted(rows.values(), key=lambda r: (r["test"], r["file"], r["line"] or 0))
    if as_json:
        out.doc({"target": server._node_label(node), "importers": ordered,
                 "unclassified": checker.unclassified})
        return EXIT_OK
    for r in ordered:
        site = f"{r['file']}:{r['line']}" if r["line"] else r["file"]
        out.line(f"{site}  {r['runs']}")
    if not ordered:
        out.note(f"nothing in the index imports {server._node_label(node)}")
    return EXIT_OK


def cmd_tests(name: str, *, as_json: bool = False, first: bool = False, scope: str = "") -> int:
    """The tests that reach ``name`` (``graphlore_tests_for``): ``file:line  test``,
    the direct ones first, then each further tier under a stderr heading."""
    from . import server

    out = _Out(as_json)
    got = _graph(out)
    if isinstance(got, int):
        return got
    nodes, _ = got
    node = _resolve(out, nodes, name, first)
    if isinstance(node, int):
        return node
    reply, payload, is_error = _call(
        server.graphlore_tests_for, server._node_id(node), limit=10000, as_json=True,
        scope=scope)
    if is_error or not isinstance(payload, dict):
        out.doc(payload) if as_json else out.note(str(payload.get("error") if isinstance(
            payload, dict) else reply))
        return _error_exit(payload)
    if as_json:
        out.doc(payload)
        return EXIT_OK
    shown = 0
    for key, rows in payload.items():
        if not isinstance(rows, list) or not rows or not isinstance(rows[0], dict) \
                or "test" not in rows[0]:
            continue
        if key != "direct":
            out.note(f"-- {key.replace('_', ' ')}")
        for r in rows:
            site = (f"{r['file']}:{r['line']}" if r.get("file") and r.get("line")
                    else _plain_site(r.get("site")))
            out.line(f"{site}  {r['test']}")
            shown += 1
    if not shown:
        out.note(f"no test in the index reaches {server._node_label(node)}")
    _say_cut(out, payload)
    return EXIT_OK


def cmd_outline(file: str, *, as_json: bool = False) -> int:
    """The definitions of a file in line order: ``line  kind  name``."""
    from pathlib import Path

    from . import config, server

    out = _Out(as_json)
    got = _graph(out)
    if isinstance(got, int):
        return got
    nodes, _ = got
    rel = server._norm_relpath(file)
    p = Path(file)
    if p.is_absolute():
        try:
            rel = p.resolve().relative_to(Path(config.PROJECT_DIR).resolve()).as_posix()
        except ValueError:
            rel = file
    labels = server._display_labels(nodes)
    rows = []
    for n in nodes:
        if server._norm_relpath(server._node_file(n)) != rel or server._is_file_hub_node(n):
            continue
        try:
            line = int(server._node_line(n))
        except (TypeError, ValueError):
            continue
        nid = server._node_id(n)
        rows.append({"line": line, "kind": str(n.get("kind") or server._node_type(n) or ""),
                     "name": labels.name(nid, server._node_label(n)), "id": nid})
    if not rows:
        msg = f"no definition of '{file}' in the graph (a path relative to the project)"
        if as_json:
            out.doc({"error": msg, "code": "not_found", "file": rel})
        else:
            out.note(msg)
        return EXIT_NOT_FOUND
    rows.sort(key=lambda r: (r["line"], r["name"]))
    if as_json:
        out.doc({"file": rel, "definitions": rows})
        return EXIT_OK
    for r in rows:
        out.line(f"{r['line']}  {r['kind'] or '-'}  {r['name']}")
    return EXIT_OK


def cmd_tool(fn_name: str, *args: Any, as_json: bool = False, **kwargs: Any) -> int:
    """query / path / explain / build: the tool's own reply, as an agent reads it."""
    from . import server

    fn = getattr(server, fn_name)
    if "as_json" in fn.__code__.co_varnames:
        kwargs["as_json"] = as_json
    reply, payload, is_error = _call(fn, *args, **kwargs)
    if is_error or (payload is None and reply.startswith("ERROR")):
        if as_json:
            sys.stdout.write(reply + "\n")
        else:
            sys.stderr.write(reply + "\n")
        return _error_exit(payload)
    sys.stdout.write(reply + ("" if reply.endswith("\n") else "\n"))
    return EXIT_OK
