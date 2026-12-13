"""`graphlore report`: the whole repository as one document, read off the code graph.

``graphlore review`` reports on a commit range; this reports on the codebase:
what it is made of, a register of what the graph's tools found (import cycles,
layer violations, state shared with no call path, files the graph hangs by,
unreferenced and duplicated code), the routes and packages it has, and what
the graph cannot say. It is for a reader who decides, not one who navigates:
graph.html is the workbench, this is the page that is handed over.

It holds observations only. Every finding is a count with where it is in the
code and the tool that gives it again; its place in the register comes from a
fixed table (``RULES``), never from a model and never as a number. Judgement,
recommendations and what a fix costs are the reader's, or of whoever writes
on top of the JSON (``SCHEMA``), which is the contract.

Like ``change_review`` it sits on top of the stack: it imports ``server`` and
calls the tools' own functions, so a report and an agent asking the same
questions get the same answers. Deterministic, offline, no model; nothing in
it is the time it was made.
"""

from __future__ import annotations

import html
import json
from collections import Counter
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from . import config, engine
from . import plugin as plugin_mod
from . import server as srv
from .change_review import _code, _md_text
from .graph import (
    _CONTAINMENT_RELATIONS,
    _DOCUMENT_RELATIONS,
    _is_external_node,
    _is_file_hub_node,
)

SCHEMA = 1
TEMPLATE = Path(__file__).with_name("report.html")
FORMATS = ("html", "markdown", "json")
SEVERITIES = ("high", "medium", "low")
DEFAULT_TOP = 15
# rows of evidence a finding of the register carries; its section has the rest
_EVIDENCE = 3
# every route is read (which of them nothing requests is counted over all)
_ALL = 100_000


@dataclass(frozen=True)
class Rule:
    """One kind of finding: where the register puts it, and which tool gives it."""
    kind: str
    severity: str
    title: str
    tool: str
    why: str


# The register's order: severity by kind, as written here; within a severity
# the larger count first. The report prints this table, so its reader sees the
# rule and not only its result.
RULES: tuple[Rule, ...] = (
    Rule("runtime_import_cycle", "high", "Runtime import cycles", "graphlore_cycles",
         "modules that import each other at import time: the ones that fail at start-up "
         "and cannot be loaded, tested or moved apart"),
    Rule("layer_violation", "high", "Layer rule violations", "graphlore_layers",
         "an import the project's own rules (.graphlore-layers.json) forbid"),
    Rule("co_changing_hidden_state", "high", "Shared state that changes together unseen",
         "graphlore_surprises",
         "code that writes a table, an event, a variable or a cache entry others touch, with "
         "no call between them, in files the history shows changing together"),
    Rule("hidden_shared_state", "medium", "State shared with no call path",
         "graphlore_surprises",
         "the same coupling through shared state, without a history that shows it yet"),
    Rule("cut_point", "medium", "Files the dependency graph hangs by", "graphlore_bridges",
         "a file whose removal splits the dependency graph: everything on one side reaches "
         "the other only through it"),
    Rule("call_cycle", "medium", "Call cycles", "graphlore_cycles",
         "definitions that call each other in a loop"),
    Rule("deferred_import_cycle", "medium", "Deferred import cycles", "graphlore_cycles",
         "an import loop held open by an import inside a function"),
    Rule("identical_bodies", "medium", "Identical function bodies", "graphlore_duplication_scan",
         "functions whose bodies are the same once names and layout are set aside"),
    Rule("hidden_co_change", "low", "Files that change together with no link",
         "graphlore_surprises",
         "pairs the history shows changing together that no edge of the graph connects"),
    Rule("unreferenced", "low", "Unreferenced definitions", "graphlore_unreferenced",
         "dead-code candidates: nothing in the graph refers to them and the repository's "
         "text does not mention them"),
    Rule("same_names", "low", "Names defined more than once", "graphlore_same_names",
         "classes or top-level functions that share a name across modules"),
    Rule("unrequested_route", "low", "Routes nothing in the graph requests", "graphlore_routes",
         "routes with no client call in this graph, counted only when the graph holds "
         "clients of other routes"),
    Rule("undeclared_import", "low", "Packages imported and declared in no manifest",
         "graphlore_package_apis",
         "an external package the code imports that no manifest of its language names: "
         "installed by hand or through another dependency"),
    Rule("unimported_dependency", "low", "Dependencies no code imports",
         "graphlore_package_apis",
         "a package a manifest declares that no import in the graph reaches; a plugin, a "
         "command-line tool or a type stub looks the same"),
    Rule("type_only_import_cycle", "low", "Type-only import cycles", "graphlore_cycles",
         "an import loop that exists for the type checker alone"),
)
_RULE = {r.kind: r for r in RULES}

# What a technical review of a codebase covers and a code graph does not answer.
NOT_COVERED: tuple[tuple[str, str], ...] = (
    ("Security", "vulnerabilities in the code or its dependencies, secrets, authentication "
                 "and authorization"),
    ("Infrastructure and operations", "hosting, deployment, cost, availability, monitoring, "
                                      "backups"),
    ("Delivery practice", "the pipeline, review habits, release cadence, incident history"),
    ("Tests", "whether the tests pass and what they cover when run: nothing here was "
              "executed"),
    ("Runtime behaviour", "performance, load, and calls made through reflection, dynamic "
                          "dispatch or configuration, which the graph may not hold"),
    ("Licences and ownership", "the licences of dependencies and who owns the code"),
    ("People and roadmap", "the team, its knowledge of the code, and what is planned"),
)


class ReportError(Exception):
    """A report that cannot be made here: no graph and none can be built, an
    unknown scope. The message says what to do."""


# --- the graph -----------------------------------------------------------------

def _head() -> str:
    """The commit checked out in the project's own repository, or ""."""
    return (srv._git(["rev-parse", "HEAD"]) or "").strip()


def _graph(build: bool) -> dict:
    """The project's graph, built when it is missing or not at the commit
    checked out (``build`` and the native engine allowing). A workspace's graph
    and a folder that is no repository are read as they are: the report's
    freshness part says how old they are."""
    graph = srv._load_graph()
    exists = isinstance(graph, dict)
    built = str(graph.get("built_at_commit") or "") if isinstance(graph, dict) else ""
    head = _head()
    if isinstance(graph, dict) and (
            not head or srv._workspace(graph)
            or (built and (head.startswith(built) or built.startswith(head)))):
        return graph
    what = (f"the graph is not built at the commit checked out (it is at {built[:10]})"
            if exists and built else
            "the graph was built without a commit" if exists else "there is no graph")
    if not build:
        raise ReportError(f"{what}: run `graphlore report` without --no-build, or build it "
                          "first (graphlore_build).")
    refusal = engine.refusal(requested=engine.requested(), native_found=engine.available())
    if refusal:
        raise ReportError(f"{what}, and it cannot be built here: "
                          + refusal.removeprefix("ERROR: "))
    # graphlore_build's own steps, without the graph.html page a report never reads
    out = srv._build_native(".", code_only=False, verbose=False, note="",
                            update=exists and bool(built), viz_page=False)
    if out.startswith("ERROR"):
        raise ReportError(out.removeprefix("ERROR: "))
    graph = srv._load_graph()
    if isinstance(graph, str):
        raise ReportError(graph.removeprefix("ERROR: "))
    return graph


class _Tools:
    """The tools' own answers. One that fails costs its part of the report and
    a line of ``notes``, never the report."""

    def __init__(self, scope: str):
        self.scope = scope
        self.notes: list[str] = []

    def __call__(self, name: str, scoped: bool = True, **kw: Any) -> dict[str, Any] | None:
        if scoped and self.scope:
            kw["scope"] = self.scope
        try:
            with srv._collector_paused():  # as the server runs a tool
                got = json.loads(getattr(srv, name)(as_json=True, **kw))
        except Exception as e:  # a failure costs this part, never the report
            self.notes.append(f"{name}: {type(e).__name__}: {e}")
            return None
        if not isinstance(got, dict) or "error" in got:
            self.notes.append(f"{name}: {got.get('error') if isinstance(got, dict) else got}")
            return None
        return got


def _part(rows: list[Any], total: int, tool: str, top: int, **more: Any) -> dict[str, Any]:
    """A list of the report: the first ``top`` rows, how many there are, and
    the tool that lists the rest."""
    shown = rows[:max(0, top)]
    return {"total": total, "listed": len(shown), "rows": shown, "tool": tool, **more}


# --- the parts -----------------------------------------------------------------

def _summary(graph: dict, nodes: list[dict], edges: list[dict]) -> dict[str, Any]:
    header = graph.get("graph")
    meta: dict[str, Any] = header if isinstance(header, dict) else {}
    langs = meta.get("languages")
    files_by_lang: dict[str, int] = (
        {str(k): int(v) for k, v in langs.items() if isinstance(v, int)}
        if isinstance(langs, dict) else {})
    defs_by_lang: Counter[str] = Counter()
    files: set[str] = set()
    definitions = tests = 0
    for n in nodes:
        if _is_external_node(n):
            continue
        f = str(srv._node_file(n) or "")
        if f:
            files.add(f)
        if _is_file_hub_node(n) or not srv._is_code_definition(n):
            continue
        definitions += 1
        tests += 1 if srv._is_test_node(n) else 0
        lang = n.get("language")
        if isinstance(lang, str) and lang:
            defs_by_lang[lang] += 1
    languages = [{"language": lang, "files": files_by_lang.get(lang, 0),
                  "definitions": defs_by_lang.get(lang, 0)}
                 for lang in sorted(set(files_by_lang) | set(defs_by_lang),
                                    key=lambda k: (-files_by_lang.get(k, 0),
                                                   -defs_by_lang.get(k, 0), k))]
    out: dict[str, Any] = {
        "files": len(files), "definitions": definitions, "test_definitions": tests,
        "nodes": len(nodes), "edges": len(edges), "languages": languages,
        "documents": meta.get("documents") if isinstance(meta.get("documents"), int) else 0,
    }
    # a workspace has no commit of its own: each repository has the one it was built at
    repos = srv._workspace(graph)
    if repos:
        out["repositories"] = [{"repository": name, "commit": str(repos[name] or "")[:12]}
                               for name in sorted(repos)]
    return out


def _between_communities(nodes: list[dict], edges: list[dict], names: dict[str, str]
                         ) -> list[dict[str, Any]]:
    """Dependency edges between two communities, counted: how the parts of the
    codebase lean on each other. Containment is no dependency and is left out."""
    of: dict[str, str] = {}
    for n in nodes:
        c = n.get("community", n.get("cluster"))
        if c is not None and c != "" and not _is_external_node(n):
            of[str(srv._node_id(n))] = str(c)
    between: Counter[tuple[str, str]] = Counter()
    for e in edges:
        if srv._edge_rel(e).strip().lower() in _CONTAINMENT_RELATIONS:
            continue
        s, t = srv._edge_ends(e)
        a, b = of.get(str(s)), of.get(str(t))
        if a is not None and b is not None and a != b:
            between[(a, b) if a < b else (b, a)] += 1
    name = lambda c: names.get(c) or f"Community {c}"  # noqa: E731
    return [{"a": name(a), "b": name(b), "edges": w}
            for (a, b), w in sorted(between.items(), key=lambda kv: (-kv[1], kv[0]))]


def _architecture(tool: _Tools, nodes: list[dict], edges: list[dict], top: int
                  ) -> dict[str, Any]:
    out: dict[str, Any] = {}
    names: dict[str, str] = {}
    c = tool("graphlore_communities", scoped=False, limit=_ALL, members=3)
    if c is not None:
        rows = []
        for item in c.get("communities", []):
            cid = str(item.get("id"))
            names[cid] = str(item.get("name") or f"Community {cid}")
            rows.append({"name": names[cid], "size": item.get("size", 0),
                         "members": item.get("members", [])})
        out["communities"] = _part(rows, c.get("total", len(rows)), "graphlore_communities", top)
    links = _between_communities(nodes, edges, names)
    # counted here from the graph's edges: no tool lists them (graph.html draws them)
    out["links"] = _part(links, len(links), "", top)
    g = tool("graphlore_god_nodes", top_n=top, rank="pagerank")
    if g is not None:
        rows = [{"node": x.get("node", ""), "degree": x.get("degree", 0)}
                for x in g.get("god_nodes", [])]
        out["core"] = _part(rows, g.get("total", len(rows)), "graphlore_god_nodes", top)
    return out


def _cycles(tool: _Tools, top: int) -> dict[str, Any] | None:
    c = tool("graphlore_cycles", max_cycles=_ALL)
    if c is None:
        return None
    rows = [{"kind": r.get("kind", ""), "runs": r.get("import_kind", ""),
             "size": r.get("size", len(r.get("nodes", []))), "path": r.get("path", [])}
            for r in c.get("cycles", [])]
    counts = {"runtime_import": c.get("runtime_import_cycle_count", 0),
              "deferred_import": c.get("deferred_import_cycle_count", 0),
              "type_only_import": c.get("type_only_import_cycle_count", 0),
              "call": c.get("call_cycle_count", 0), "other": c.get("other_cycle_count", 0)}
    return _part(rows, c.get("cycle_count", len(rows)), "graphlore_cycles", top, counts=counts)


def _layers(tool: _Tools, top: int) -> dict[str, Any] | None:
    rules = srv._resolve_in_project(srv._LAYERS_DEFAULT_FILE)
    if rules is None or not rules.is_file():
        return {"skipped": f"no {srv._LAYERS_DEFAULT_FILE} in the repository: the project "
                           "states no layer rules, so none was checked",
                "tool": "graphlore_layers"}
    got = tool("graphlore_layers", limit=_ALL)
    if got is None:
        return None
    rows = [{"layer": layer.get("layer", ""), "site": v.get("site", ""),
             "to_file": v.get("to_file", ""), "to_layer": v.get("to_layer", ""),
             "runs": v.get("import", "")}
            for layer in got.get("layers", []) for v in layer.get("violations", [])]
    return _part(rows, got.get("violation_count", len(rows)), "graphlore_layers", top,
                 rules_source=got.get("rules_source", ""),
                 imports_checked=got.get("imports_checked", 0),
                 layers=len(got.get("layers", [])))


def _coupling(tool: _Tools, top: int) -> dict[str, Any] | None:
    s = tool("graphlore_surprises", limit=_ALL)
    if s is None:
        return None
    tname = "graphlore_surprises"
    hist = s.get("history") or {}
    state = [{"state": r.get("state", ""), "kind": r.get("kind", ""),
              "writers": r.get("writers_total", len(r.get("writers") or [])),
              "readers": r.get("readers_total", len(r.get("readers") or [])),
              "files": r.get("files", 0),
              "hidden_pairs": r.get("hidden_pairs") or 0,
              "co_changing_pairs": r.get("co_changing_pairs") or 0,
              "example": [(r.get("pairs") or [{}])[0].get("writer", ""),
                          (r.get("pairs") or [{}])[0].get("other", "")]
              if r.get("pairs") else [],
              "why": r.get("why", [])}
             for r in s.get("shared_state", [])]
    co = [{"files": r.get("files", []), "commits": r.get("commits", 0), "why": r.get("why", [])}
          for r in s.get("co_change", [])]
    # a heading that names code describes it and depends on nothing: left out, and counted
    found = s.get("surprises", [])
    links = [{"from": r.get("from", ""), "to": r.get("to", ""), "relation": r.get("relation", ""),
              "from_file": r.get("from_file") or "", "to_file": r.get("to_file") or "",
              "strength": r.get("strength", ""), "why": r.get("why", [])}
             for r in found if str(r.get("relation", "")).lower() not in _DOCUMENT_RELATIONS]
    return {
        "shared_state": _part(state, s.get("shared_state_total", len(state)), tname, top,
                              hidden=sum(1 for r in state if r["hidden_pairs"]),
                              co_changing=sum(1 for r in state if r["co_changing_pairs"])),
        "co_change": _part(co, s.get("co_change_total", len(co)), tname, top),
        "unexpected_links": _part(links, len(links), tname, top, basis=s.get("basis", ""),
                                  documents_left_out=len(found) - len(links)),
        "history": hist,
        # a short or shallow history says nothing of what changes together
        "history_usable": bool(hist) and not hist.get("note"),
    }


def _fragility(tool: _Tools, top: int) -> dict[str, Any] | None:
    b = tool("graphlore_bridges", level="file", top_n=_ALL)
    if b is None:
        return None
    counts = b.get("counts") or {}
    cuts = [{"file": r.get("node", ""), "cuts_off": r.get("cuts_off", 0),
             "pieces": r.get("pieces", 0)} for r in b.get("cut_points", [])]
    bridges = [{"between": r.get("between", []), "cuts_off": r.get("cuts_off", 0)}
               for r in b.get("bridges", [])]
    # the tool lists the ones that cut off at least `min_size` files and counts
    # the rest (a file with one leaf behind it): the report counts as it lists
    return {
        "cut_points": _part(cuts, len(cuts), "graphlore_bridges", top,
                            smaller=max(0, counts.get("cut_points", len(cuts)) - len(cuts))),
        "bridges": _part(bridges, len(bridges), "graphlore_bridges", top,
                         smaller=max(0, counts.get("bridges", len(bridges)) - len(bridges))),
        "files": b.get("units", 0), "links": b.get("links", 0),
        "min_size": b.get("min_size", 2),
    }


def _apis(tool: _Tools, top: int) -> dict[str, Any]:
    out: dict[str, Any] = {}
    r = tool("graphlore_routes", limit=_ALL)
    if r is not None:
        rows = [{"method": x.get("method", ""), "pattern": x.get("pattern", ""),
                 "framework": x.get("framework", ""), "handler": x.get("node") or "",
                 "site": f"{x.get('file', '')}:L{x.get('line')}" if x.get("line")
                 else str(x.get("file", "")),
                 "requested_by": x.get("called_by")}
                for x in r.get("routes", [])]
        # who requests a route is in the graph alone, and only where it holds clients
        known = [x for x in rows if isinstance(x["requested_by"], int)]
        clients = any(x["requested_by"] for x in known)
        unrequested = [x for x in known if not x["requested_by"]] if clients else []
        out["routes"] = _part(
            rows, r.get("count", len(rows)), "graphlore_routes", top,
            frameworks=dict(sorted(Counter(x["framework"] for x in rows).items())),
            clients_in_graph=clients, source=r.get("source", ""),
            **({"not_read": r["not_read"]} if r.get("not_read") else {}))
        out["unrequested"] = _part(unrequested, len(unrequested), "graphlore_routes", top)
    p = tool("graphlore_package_apis", limit=_ALL)
    if p is not None:
        rows = [{"package": x.get("package", ""), "files": x.get("file_count", 0),
                 "names_used": len(x.get("symbols", []))} for x in p.get("packages", [])]
        out["packages"] = _part(
            rows, p.get("total", len(rows)), "graphlore_package_apis", top,
            standard_library=p.get("stdlib_packages", 0),
            **({"not_read": p["not_read"]} if p.get("not_read") else {}))
        if "declared_never_imported" in p:
            # (the graph holds what the manifests declare: schema 8 and a manifest read)
            undeclared = [{"package": x.get("package", ""), "files": x.get("file_count", 0)}
                          for x in p.get("packages", []) if x.get("declared") == []]
            never = list(p.get("declared_never_imported", []))
            out["undeclared"] = _part(undeclared, len(undeclared), "graphlore_package_apis", top)
            out["unimported"] = _part([{"package": x} for x in never], len(never),
                                      "graphlore_package_apis", top)
    return out


def _dead_code(tool: _Tools, top: int) -> dict[str, Any] | None:
    u = tool("graphlore_unreferenced", limit=_ALL)
    if u is None:
        return None
    rows = [{"node": r.get("node", ""), "kind": r.get("kind", ""),
             "site": f"{r.get('file', '')}:L{r.get('line')}"}
            for r in u.get("unreferenced", [])]
    return _part(rows, u.get("unreferenced_count", len(rows)), "graphlore_unreferenced", top,
                 examined=u.get("examined", 0),
                 mentioned_elsewhere=u.get("mentioned_elsewhere", 0))


def _duplication(tool: _Tools, nodes: list[dict], edges: list[dict], top: int
                 ) -> dict[str, Any]:
    out: dict[str, Any] = {}
    # the exact tier of graphlore_duplication_scan alone: its semantic tier may
    # load a model, and a report asks none
    try:
        view = srv._scoped(nodes, edges, tool.scope, default_tests=True)
        if isinstance(view, str):
            raise ValueError(view)
        labels = srv._display_labels(nodes)
        groups = srv._identical_bodies(view.nodes, nodes, edges, False)
        rows = [{"copies": g["copies"], "lines": g["lines"],
                 "definitions": [{"node": labels.name(d["id"], d["id"]),
                                  "site": f"{d['file']}:L{d['line']}"}
                                 for d in g["definitions"]]}
                for g in groups]
        out["identical_bodies"] = _part(rows, len(rows), "graphlore_duplication_scan", top)
    except Exception as e:  # this part, never the report
        tool.notes.append(f"identical bodies: {type(e).__name__}: {e}")
    s = tool("graphlore_same_names", limit=_ALL)
    if s is not None:
        rows = [{"name": g.get("name", ""), "language": g.get("language", ""),
                 "modules": g.get("modules", 0),
                 "sites": [f"{d.get('file', '')}:L{d.get('line')}"
                           for d in g.get("definitions", [])]}
                for g in s.get("names", [])]
        out["same_names"] = _part(rows, s.get("name_count", len(rows)), "graphlore_same_names", top)
    return out


def _health(tool: _Tools) -> dict[str, Any]:
    out: dict[str, Any] = {}
    v = tool("graphlore_validate", limit=0)
    if v is not None:
        out["graph"] = {"healthy": v.get("healthy"), "issues": v.get("issues", {}),
                        "total_issues": v.get("total_issues", 0), "tool": "graphlore_validate"}
        # what a SCIP index of the project made of the edges; empty without one
        # (the plugins' edges are reported by their own sections, not here)
        out["compiler_index"] = (v.get("resolved_edges") or {}).get("precision") or {}
    f = tool("graphlore_freshness", scoped=False)
    if f is not None:
        out["freshness"] = {"stale": f.get("stale"), "head": f.get("head"),
                            "built_at_commit": f.get("built_at_commit"),
                            "recommendation": f.get("recommendation", ""),
                            "counts": f.get("counts", {}), "tool": "graphlore_freshness"}
    return out


def _site(site: str) -> tuple[str, int]:
    """``file:L12`` as (file, 12); a site with no line is (site, 0)."""
    file, sep, line = str(site).rpartition(":L")
    return (file, int(line)) if sep and line.isdigit() else (str(site), 0)


def finding_rows(r: dict[str, Any]
                 ) -> tuple[dict[str, list[dict[str, Any]]], dict[str, str]]:
    """Each kind of ``RULES`` the report checked, with its rows; and the kinds
    it could not check here, each with why. A row is ``text`` (the evidence as
    the register prints it), ``key`` (what names the finding whatever line it
    moves to: files, names, a route; never a line number), ``file`` and
    ``line`` where it is (empty and 0 when the part gives no file) and
    ``node``, a display label that places it when it has no file of its own.

    ``analyze(top=...)`` cuts each part's rows: with a ``top`` past every
    total, the rows here are all of them (``graphlore check`` reads it so)."""
    rows: dict[str, list[dict[str, Any]]] = {}
    skipped: dict[str, str] = {}

    def row(text: str, key: list[str], file: str = "", line: int = 0, node: str = ""
            ) -> dict[str, Any]:
        return {"text": text, "key": [str(k) for k in key], "file": file, "line": line,
                "node": node}

    cyc = r.get("cycles")
    if cyc:
        for kind, pick in (
                ("runtime_import_cycle",
                 lambda x: x["kind"] == "imports" and x["runs"] == "runtime"),
                ("deferred_import_cycle",
                 lambda x: x["kind"] == "imports" and x["runs"] == "deferred"),
                ("type_only_import_cycle",
                 lambda x: x["kind"] == "imports" and x["runs"] == "type-only"),
                ("call_cycle", lambda x: x["kind"] == "calls")):
            # an import cycle's path is of files; a call cycle's of definitions
            rows[kind] = [
                row(" → ".join(x["path"]), sorted(set(x["path"])),
                    file=x["path"][0] if x["kind"] == "imports" and x["path"] else "",
                    line=1 if x["kind"] == "imports" and x["path"] else 0,
                    node=x["path"][0] if x["kind"] != "imports" and x["path"] else "")
                for x in cyc["rows"] if pick(x)]
    lay = r.get("layers")
    if lay and "skipped" in lay:
        skipped["layer_violation"] = lay["skipped"]
    elif lay:
        rows["layer_violation"] = [
            row(f"{v['site']} imports {v['to_file']}",
                [_site(v["site"])[0], v["to_file"]], *_site(v["site"]))
            for v in lay["rows"]]
    cou = r.get("coupling")
    if cou:
        state = cou["shared_state"]

        def where(x: dict[str, Any]) -> str:
            pair = " and ".join(p for p in x["example"] if p)
            return f"{x['kind']} {x['state']}" + (f": {pair}" if pair else "")

        def shared(x: dict[str, Any]) -> dict[str, Any]:
            return row(where(x), [x["kind"], x["state"]],
                       node=next((p for p in x["example"] if p), ""))

        rows["hidden_shared_state"] = [shared(x) for x in state["rows"]
                                       if x["hidden_pairs"] and not x["co_changing_pairs"]]
        if cou["history_usable"]:
            rows["co_changing_hidden_state"] = [shared(x) for x in state["rows"]
                                                if x["co_changing_pairs"]]
            rows["hidden_co_change"] = [
                row(" and ".join(x["files"]), sorted(x["files"]),
                    *((sorted(x["files"])[0], 1) if x["files"] else ("", 0)))
                for x in cou["co_change"]["rows"]]
        else:
            why = str(cou["history"].get("note") or "no git history was read")
            skipped["co_changing_hidden_state"] = skipped["hidden_co_change"] = why
    fra = r.get("fragility")
    if fra:
        rows["cut_point"] = [row(f"{x['file']} (cuts off {x['cuts_off']} file(s))",
                                 [x["file"]], x["file"], 1)
                             for x in fra["cut_points"]["rows"]]
    dup = r.get("duplication") or {}
    if "identical_bodies" in dup:
        rows["identical_bodies"] = [
            row(" = ".join(d["site"] for d in g["definitions"][:2]),
                sorted(f"{_site(d['site'])[0]}:{d['node']}" for d in g["definitions"]),
                *(_site(g["definitions"][0]["site"]) if g["definitions"] else ("", 0)))
            for g in dup["identical_bodies"]["rows"]]
    if "same_names" in dup:
        rows["same_names"] = [
            row(f"{g['name']} ({', '.join(g['sites'][:2])})", [g["language"], g["name"]],
                *(_site(g["sites"][0]) if g["sites"] else ("", 0)))
            for g in dup["same_names"]["rows"]]
    dead = r.get("dead_code")
    if dead:
        rows["unreferenced"] = [row(f"{x['node']} ({x['site']})",
                                    [_site(x["site"])[0], x["node"]], *_site(x["site"]))
                                for x in dead["rows"]]
    apis = r.get("apis") or {}
    if "routes" in apis and apis["routes"]["clients_in_graph"]:
        rows["unrequested_route"] = [
            row(f"{x['method']} {x['pattern']} ({x['site']})",
                [x["method"], x["pattern"], _site(x["site"])[0]], *_site(x["site"]))
            for x in apis["unrequested"]["rows"]]
    elif "routes" in apis:
        skipped["unrequested_route"] = ("the graph holds no client of any route, so it "
                                        "cannot tell which are requested")
    if "undeclared" in apis:
        rows["undeclared_import"] = [
            row(f"{x['package']} ({x['files']} file(s))", [x["package"]])
            for x in apis["undeclared"]["rows"]]
        rows["unimported_dependency"] = [row(x["package"], [x["package"]])
                                         for x in apis["unimported"]["rows"]]
    elif "packages" in apis:
        skipped["undeclared_import"] = skipped["unimported_dependency"] = (
            "the graph holds no manifest's dependencies (none read, or a graph built "
            "before schema 8)")
    return rows, skipped


def _findings(r: dict[str, Any]
              ) -> tuple[list[dict[str, Any]], list[str], list[dict[str, str]]]:
    """The register: each kind of ``RULES`` with what was counted of it and its
    first evidence, most severe first; the kinds that were checked and found
    none; and the kinds that could not be checked here, each with why. "None
    found" is said only of what was looked for."""
    rows, skipped = finding_rows(r)
    # how many there are is each part's total; its rows may be cut (``top``)
    totals: dict[str, int] = {kind: len(found) for kind, found in rows.items()}
    cyc = r.get("cycles")
    if cyc:
        totals.update({
            "runtime_import_cycle": cyc["counts"]["runtime_import"],
            "deferred_import_cycle": cyc["counts"]["deferred_import"],
            "type_only_import_cycle": cyc["counts"]["type_only_import"],
            "call_cycle": cyc["counts"]["call"]})
    if "layer_violation" in rows:
        totals["layer_violation"] = r["layers"]["total"]
    cou = r.get("coupling")
    if cou and "hidden_shared_state" in rows:
        state = cou["shared_state"]
        totals["hidden_shared_state"] = state["hidden"] - state["co_changing"]
        if "co_changing_hidden_state" in rows:
            totals["co_changing_hidden_state"] = state["co_changing"]
            totals["hidden_co_change"] = cou["co_change"]["total"]
    for kind, part in (("cut_point", (r.get("fragility") or {}).get("cut_points")),
                       ("identical_bodies", (r.get("duplication") or {}).get("identical_bodies")),
                       ("same_names", (r.get("duplication") or {}).get("same_names")),
                       ("unreferenced", r.get("dead_code")),
                       ("unrequested_route", (r.get("apis") or {}).get("unrequested")),
                       ("undeclared_import", (r.get("apis") or {}).get("undeclared")),
                       ("unimported_dependency", (r.get("apis") or {}).get("unimported"))):
        if kind in rows and part:
            totals[kind] = part["total"]
    found: dict[str, tuple[int, list[str]]] = {
        kind: (int(totals.get(kind) or 0), [x["text"] for x in rows[kind] if x["text"]][:_EVIDENCE])
        for kind in rows}

    # RULES is written most severe first, and a stable sort keeps a kind's place in it
    hits = sorted((rule for rule in RULES if found.get(rule.kind, (0, []))[0] > 0),
                  key=lambda rule: (SEVERITIES.index(rule.severity), -found[rule.kind][0]))
    listed: list[dict[str, Any]] = [
        {"kind": rule.kind, "severity": rule.severity, "title": rule.title,
         "count": found[rule.kind][0], "evidence": found[rule.kind][1], "tool": rule.tool}
        for rule in hits]
    # a plugin's findings, after graphlore's of the same severity (a stable sort)
    listed = sorted(listed + _plugin_findings(r.get("plugins") or []),
                    key=lambda f: SEVERITIES.index(f["severity"]))
    clear = [rule.title for rule in RULES if rule.kind in found and found[rule.kind][0] == 0]
    not_checked = [{"title": rule.title,
                    "why": skipped.get(rule.kind) or f"{rule.tool} gave no answer"}
                   for rule in RULES if rule.kind not in found]
    return listed, clear, not_checked


def _plugins(tool: _Tools, nodes: list[dict], edges: list[dict], view: Any, top: int,
             scope: str) -> list[dict[str, Any]]:
    """Each enabled plugin's report section (``api.report_section``). One that
    raises or returns something malformed costs its section and a line of
    ``notes``, never the report."""
    parts: list[dict[str, Any]] = []
    for sec in plugin_mod.report_sections():
        ctx = plugin_mod.ReportContext(nodes, edges, view.nodes, view.edges, scope, top)
        try:
            with srv._collector_paused():
                parts.append(plugin_mod.report_part(sec.plugin, sec.title, sec.fn(ctx), top))
        except Exception as e:  # noqa: BLE001 - a plugin's failure costs its section
            tool.notes.append(f"plugin {sec.plugin} ({sec.title}): {type(e).__name__}: {e}")
    return parts


def _plugin_findings(parts: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """The plugins' findings as rows of the register: one per kind, with how many
    there are, the most severe severity given and the first evidence."""
    rows: dict[str, dict[str, Any]] = {}
    for part in parts:
        for f in part["findings"]:
            row = rows.setdefault(f["kind"], {
                "kind": f["kind"], "severity": f["severity"], "title": f["title"],
                "count": 0, "evidence": [], "tool": f"plugin {part['plugin']}",
                "plugin": part["plugin"]})
            row["count"] += 1
            if SEVERITIES.index(f["severity"]) < SEVERITIES.index(row["severity"]):
                row["severity"] = f["severity"]
            if f["evidence"] and len(row["evidence"]) < _EVIDENCE:
                row["evidence"].append(f["evidence"])
    return sorted(rows.values(), key=lambda x: (SEVERITIES.index(x["severity"]), -x["count"]))


# --- the report -----------------------------------------------------------------

def analyze(*, build: bool = True, top: int = DEFAULT_TOP, scope: str = "") -> dict[str, Any]:
    """The report of the active project as a dict (``render_html`` and
    ``render_markdown`` print it; as JSON it is the contract, ``SCHEMA``).

    ``top`` is how many rows each list shows; every list says how many there
    are. ``scope`` is the analysis scope the tools take (path prefixes, globs,
    ``+tests``, ``+vendored``, ``+external``), given to each of them."""
    srv._load_plugins()  # GRAPHLORE_PLUGINS: their report sections
    scope = scope.strip()
    top = max(1, int(top))
    graph = _graph(build)
    nodes, edges = srv._nodes_edges(graph)
    view = srv._scoped(nodes, edges, scope, default_tests=True)
    if isinstance(view, str):
        raise ReportError(view.removeprefix("ERROR: "))
    tool = _Tools(scope)
    head = _head()
    built = str(graph.get("built_at_commit") or "")
    r: dict[str, Any] = {
        "schema": SCHEMA, "generator": srv._SERVER,
        "project": config.PROJECT_DIR.name,
        "commit": (built or head)[:12],
        "dirty_worktree": bool(head and (srv._git(
            ["status", "--porcelain", "--untracked-files=no"]) or "").strip()),
        "scope": view.payload(),
        "summary": _summary(graph, nodes, edges),
        "architecture": _architecture(tool, nodes, edges, top),
        "cycles": _cycles(tool, top),
        "layers": _layers(tool, top),
        "coupling": _coupling(tool, top),
        "fragility": _fragility(tool, top),
        "apis": _apis(tool, top),
        "dead_code": _dead_code(tool, top),
        "duplication": _duplication(tool, nodes, edges, top),
        "health": _health(tool),
        "plugins": _plugins(tool, nodes, edges, view, top, scope),
    }
    r["findings"], r["clear"], r["not_checked"] = _findings(r)
    r["severity_counts"] = {s: sum(1 for f in r["findings"] if f["severity"] == s)
                            for s in SEVERITIES}
    r["ranking_rule"] = [{"kind": x.kind, "severity": x.severity, "title": x.title,
                          "tool": x.tool, "why": x.why} for x in RULES]
    r["not_covered"] = [{"area": a, "what": w} for a, w in NOT_COVERED]
    r["notes"] = tool.notes
    r["content_trust"] = srv._CONTENT_TRUST
    r["untrusted_fields"] = [
        "project", "findings[].evidence", "architecture", "cycles.rows", "layers.rows",
        "coupling", "fragility", "apis", "dead_code.rows", "duplication", "scope", "notes",
        "plugins", "findings[].title"]
    return r


# --- rendering ------------------------------------------------------------------
#
# The report is written once, as blocks (`_document`), and printed twice. Text
# from the repository (a name, a path, a route) is a `Repo`: Markdown writes it
# as a code span, HTML escapes it into a <code>, and neither can let it become
# markup, a link or a mention.

class Repo(str):
    """Text that comes from the repository."""


class Plain(Repo):
    """Text from the repository or a plugin, written as prose (not as code) and
    escaped: Markdown can read no markup in it, HTML none either."""


class Tool(Repo):
    """A tool's name: written like repository text, and never broken."""


@dataclass(frozen=True)
class Sev:
    """A severity, shown as a badge."""
    level: str


@dataclass(frozen=True)
class Lines:
    """Cells that each take a line of their own where the format has lines."""
    items: list[Any]


Cell = Any          # str | Repo | Sev | Lines | int | list of them
Block = tuple[Any, ...]


def _repo_list(items: list[Any], sep: str = ", ") -> list[Any]:
    out: list[Any] = []
    for i, x in enumerate(items):
        if i:
            out.append(sep)
        out.append(Repo(str(x)))
    return out


def _more(part: dict[str, Any], what: str) -> Block | None:
    """The line a cut list ends with: how many it left out and who lists them."""
    left = part["total"] - part["listed"]
    if left <= 0:
        return None
    if not part["tool"]:
        return ("p", [f"{left:,} more {what} not listed; --top raises how many are."], "note")
    return ("p", [f"{left:,} more {what} not listed; ", Tool(part["tool"]),
                  " lists them all."], "note")


def _table(part: dict[str, Any], headers: list[str], row: Any, what: str,
           numeric: tuple[int, ...] = ()) -> list[Block]:
    blocks: list[Block] = [("table", headers, [row(x) for x in part["rows"]], numeric)]
    more = _more(part, what)
    return blocks + ([more] if more else [])


def _missing(name: str) -> list[Block]:
    return [("p", [f"Not available: {name} could not be read (see the notes at the end)."],
             "note")]


def _document(r: dict[str, Any], title: str) -> list[Block]:
    s = r["summary"]
    sev = r["severity_counts"]
    doc: list[Block] = [("header", title, r)]

    # --- summary ---
    langs = s["languages"]
    doc.append(("tiles", [
        (f"{s['files']:,}", "files", ""), (f"{s['definitions']:,}", "definitions", ""),
        (f"{len(langs):,}", "language" if len(langs) == 1 else "languages", ""),
        (f"{(r['architecture'].get('communities') or {}).get('total', 0):,}", "communities", ""),
        (f"{((r['apis'].get('routes')) or {}).get('total', 0):,}", "HTTP routes", ""),
        *((f"{sev[level]}", f"{level} finding" + ("" if sev[level] == 1 else "s"),
           level if sev[level] else "") for level in SEVERITIES),
    ]))
    if s.get("repositories"):
        doc.append(("p", ["A workspace of ", str(len(s["repositories"])), " repositories: ",
                          *_repo_list([x["repository"] + (f" at {x['commit']}" if x["commit"]
                                                          else "")
                                       for x in s["repositories"]]), "."], ""))
    if langs:
        most = max(x["files"] for x in langs) or 1
        doc.append(("bars", [(Repo(x["language"]), x["files"], most,
                              f"{x['files']:,} files", "") for x in langs]))

    # --- the register ---
    doc.append(("h2", "Risk register", False))
    doc.append(("p", [
        "What the code graph's tools found, most severe first. Each row is an observation: "
        "a count, where it is in the code, and the tool that gives it again. Its severity "
        "comes from a fixed table by kind (printed under “How to read this report”), not "
        "from a model, and it is not a judgement of the codebase."], "lead"))
    if r["findings"]:
        doc.append(("table", ["Severity", "Finding and its tool", "Count", "First evidence"],
                    [[Sev(f["severity"]), Lines([f["title"], Tool(f["tool"])]), f["count"],
                      Lines([Repo(e) for e in f["evidence"]]) if f["evidence"] else "—"]
                     for f in r["findings"]], (2,)))
        if any(f.get("plugin") for f in r["findings"]):
            doc.append(("p", ["A row whose tool is a plugin carries the severity that plugin "
                              "gives; graphlore's table does not rank it."], "note"))
    else:
        doc.append(("p", ["Nothing of the kinds the register holds was found."], ""))
    lower = lambda t: t[0].lower() + t[1:]  # noqa: E731
    if r["clear"]:
        doc.append(("p", ["Checked and found none: "
                          + ", ".join(lower(t) for t in r["clear"]) + "."], "note"))
    for x in r["not_checked"]:
        doc.append(("p", [f"Not checked: {lower(x['title'])} ({x['why'].rstrip('.')})."],
                    "note"))

    # --- architecture ---
    arch = r["architecture"]
    doc.append(("h2", "Architecture", True))
    doc.append(("p", [
        "The codebase as the graph groups it: communities are sets of definitions that "
        "depend on each other more than on the rest, found from the edges and not from "
        "the folders."], "lead"))
    comms = arch.get("communities")
    if comms:
        most = max((x["size"] for x in comms["rows"]), default=1) or 1
        doc.append(("h3", "Communities"))
        doc.append(("bars", [(Repo(x["name"]), x["size"], most, f"{x['size']:,}", "")
                             for x in comms["rows"]]))
        more = _more(comms, "communities")
        if more:
            doc.append(more)
    else:
        doc += _missing("the communities")
    links = arch["links"]
    if links["rows"]:
        doc.append(("h3", "How the communities lean on each other"))
        doc += _table(links, ["Between", "And", "Dependency edges"],
                      lambda x: [Repo(x["a"]), Repo(x["b"]), x["edges"]], "pairs", (2,))
    core = arch.get("core")
    if core:
        doc.append(("h3", "What most of the code depends on"))
        doc.append(("p", ["Ranked by PageRank over the dependency edges: a definition "
                          "ranks high when much depends on it, directly or through "
                          "others."], "note"))
        rank = iter(range(1, len(core["rows"]) + 1))
        doc += _table(core, ["Rank", "Definition", "Edges"],
                      lambda x: [next(rank), Repo(x["node"]), x["degree"]],
                      "definitions", (0, 2))

    # --- cycles ---
    doc.append(("h2", "Circular dependencies", False))
    cyc = r["cycles"]
    if cyc is None:
        doc += _missing("the cycles")
    elif not cyc["total"]:
        doc.append(("p", ["No import or call cycle in the graph."], ""))
    else:
        c = cyc["counts"]
        doc.append(("p", [
            f"{cyc['total']:,} cycle(s): {c['runtime_import']} runtime, "
            f"{c['deferred_import']} deferred and {c['type_only_import']} type-only import "
            f"cycle(s), {c['call']} call cycle(s). A runtime import cycle fails or misleads "
            "at start-up; a deferred one is held open by an import inside a function."], "lead"))
        doc += _table(cyc, ["Kind", "Files or definitions", "Loop"],
                      lambda x: [f"{x['runs']} import" if x["kind"] == "imports" else x["kind"],
                                 x["size"], _repo_list(x["path"], " → ")], "cycles", (1,))

    # --- layers ---
    doc.append(("h2", "Layer rules", False))
    lay = r["layers"]
    if lay is None:
        doc += _missing("the layer rules")
    elif "skipped" in lay:
        doc.append(("p", ["Not checked: " + lay["skipped"] + "."], ""))
    else:
        doc.append(("p", [
            f"{lay['imports_checked']:,} import(s) checked against {lay['layers']} layer(s) of ",
            Repo(lay["rules_source"]), f": {lay['total']:,} violation(s)."], "lead"))
        if lay["rows"]:
            doc += _table(lay, ["Layer", "Import at", "Reaches", "Runs"],
                          lambda x: [Repo(x["layer"]), Repo(x["site"]), Repo(x["to_file"]),
                                     x["runs"]], "violations")

    # --- coupling ---
    doc.append(("h2", "Hidden coupling", True))
    cou = r["coupling"]
    if cou is None:
        doc += _missing("the shared state and co-change")
    else:
        doc.append(("p", [
            "Code can depend on other code without calling it: two places write the same "
            "table, one publishes an event another consumes, both read one environment "
            "variable. No call graph shows it, and it crosses languages and services."], "lead"))
        state = cou["shared_state"]
        doc.append(("h3", "Shared state"))
        if state["rows"]:
            doc.append(("p", [f"{state['total']:,} piece(s) of state with more than one user; "
                              f"{state['hidden']:,} shared with no call path between the "
                              "users" + (f", {state['co_changing']:,} of those in files that "
                                         "change together." if cou["history_usable"] else
                                         ".")], ""))
            doc += _table(
                state, ["State", "Kind", "Writers", "Readers", "Pairs with no call path",
                        "For example"],
                lambda x: [Repo(x["state"]), x["kind"], x["writers"], x["readers"],
                           x["hidden_pairs"], _repo_list(x["example"], " and ") or "—"],
                "pieces of state", (2, 3, 4))
        else:
            doc.append(("p", ["No state with more than one user in the graph."], ""))
        hist = cou["history"]
        doc.append(("h3", "Files that change together"))
        if cou["co_change"]["rows"]:
            doc.append(("p", ["Pairs the git history shows changing together that no edge "
                              "of the graph connects."], ""))
            doc += _table(cou["co_change"], ["Files", "Commits together"],
                          lambda x: [_repo_list(x["files"], " and "), x["commits"]],
                          "pairs", (1,))
        elif cou["history_usable"]:
            doc.append(("p", ["None found that the graph does not already connect."], ""))
        else:
            why = str(hist.get("note") or "no git history was read").rstrip(".")
            doc.append(("p", [f"Not known: {why}."], ""))
        links = cou["unexpected_links"]
        if links["rows"]:
            doc.append(("h3", "Unexpected links"))
            doc.append(("p", ["Edges between parts of the code that are otherwise far "
                              "apart: across communities, top-level directories or "
                              "languages. Links from a document's headings to the code "
                              "they name are left out"
                              + (f" ({links['documents_left_out']:,})."
                                 if links["documents_left_out"] else ".")], "note"))
            doc += _table(links, ["From", "To", "Relation", "Why it stands out"],
                          lambda x: [Lines([Repo(v) for v in (x["from"], x["from_file"]) if v]),
                                     Lines([Repo(v) for v in (x["to"], x["to_file"]) if v]),
                                     x["relation"], "; ".join(str(w) for w in x["why"])],
                          "links")

    # --- fragility ---
    doc.append(("h2", "Single points of connection", False))
    fra = r["fragility"]
    if fra is None:
        doc += _missing("the bridges and cut points")
    else:
        cuts, bridges = fra["cut_points"], fra["bridges"]
        doc.append(("p", [
            f"Of {fra['files']:,} file(s) joined by {fra['links']:,} dependency link(s), "
            f"{cuts['total']:,} are cut points (removing the file splits the graph) and "
            f"{bridges['total']:,} link(s) are bridges (the only link between two parts), "
            f"counting those that cut off at least {fra['min_size']} files. They are where "
            "a change reaches furthest and where a boundary could be drawn."], "lead"))
        if cuts["smaller"] or bridges["smaller"]:
            doc.append(("p", [f"{cuts['smaller']:,} more cut point(s) and "
                              f"{bridges['smaller']:,} more bridge(s) cut off fewer files "
                              "and are not counted here."], "note"))
        if cuts["rows"]:
            doc += _table(cuts, ["Cut point", "Files it cuts off", "Pieces"],
                          lambda x: [Repo(x["file"]), x["cuts_off"], x["pieces"]],
                          "cut points", (1, 2))
        if bridges["rows"]:
            doc += _table(bridges, ["Bridge between", "Files it cuts off"],
                          lambda x: [_repo_list(x["between"], " and "), x["cuts_off"]],
                          "bridges", (1,))

    # --- APIs ---
    doc.append(("h2", "API inventory", True))
    apis = r["apis"]
    routes = apis.get("routes")
    if routes is None:
        doc += _missing("the routes")
    elif not routes["total"]:
        doc.append(("p", ["No HTTP route found in the frameworks graphlore reads."], ""))
    else:
        fw = ", ".join(f"{k or 'unknown'} {v}" for k, v in routes["frameworks"].items())
        doc.append(("p", [f"{routes['total']:,} HTTP route(s) ({fw}). “Requested by” counts "
                          "the client calls in this graph that reach the route; "
                          + ("a route with none is requested from outside this code, or "
                             "by nothing." if routes["clients_in_graph"] else
                             "this graph holds no client of any route, so it says nothing "
                             "about who calls them.")], "lead"))
        doc += _table(routes, ["Method", "Route", "Handler", "At", "Requested by"],
                      lambda x: [x["method"], Repo(x["pattern"]), Repo(x["handler"]) if
                                 x["handler"] else "—", Repo(x["site"]),
                                 x["requested_by"] if isinstance(x["requested_by"], int)
                                 else "—"], "routes", (4,))
        unreq = apis["unrequested"]
        if unreq["rows"]:
            doc.append(("h3", "Routes nothing in the graph requests"))
            doc += _table(unreq, ["Method", "Route", "At"],
                          lambda x: [x["method"], Repo(x["pattern"]), Repo(x["site"])],
                          "routes")
    pk = apis.get("packages")
    if pk is not None and pk["rows"]:
        doc.append(("h3", "External packages"))
        doc.append(("p", [f"{pk['total']:,} package(s) used ({pk['standard_library']:,} of "
                          "them the language's standard library), by how many files use "
                          "each. A lower bound: dynamic imports are not seen."], "note"))
        doc += _table(pk, ["Package", "Files", "Names used"],
                      lambda x: [Repo(x["package"]), x["files"], x["names_used"]],
                      "packages", (1, 2))
    undeclared, unimported = apis.get("undeclared"), apis.get("unimported")
    if undeclared is not None and undeclared["rows"]:
        doc.append(("h3", "Packages imported and declared in no manifest"))
        doc.append(("p", ["Only where a manifest of the importing file's language was "
                          "read: such a package comes through another dependency or was "
                          "installed by hand."], "note"))
        doc += _table(undeclared, ["Package", "Files"],
                      lambda x: [Repo(x["package"]), x["files"]], "packages", (1,))
    if unimported is not None and unimported["rows"]:
        doc.append(("h3", "Dependencies no code imports"))
        doc.append(("p", ["Declared in a manifest of Python, JavaScript/TypeScript, Rust "
                          "or Go, and reached by no import in the graph. Candidates: a "
                          "plugin loaded by name, a command-line tool, a type stub or a "
                          "build dependency looks the same."], "note"))
        doc += _table(unimported, ["Package"], lambda x: [Repo(x["package"])], "packages")

    # --- dead code and duplication ---
    doc.append(("h2", "Unreferenced and duplicated code", False))
    dead = r["dead_code"]
    doc.append(("h3", "Unreferenced definitions"))
    if dead is None:
        doc += _missing("the unreferenced definitions")
    elif not dead["total"]:
        doc.append(("p", [f"None among {dead['examined']:,} definitions examined."], ""))
    else:
        doc.append(("p", [
            f"{dead['total']:,} of {dead['examined']:,} definitions have no reference in "
            "the graph, are registered by no decorator and are not mentioned in the "
            "repository's text. Candidates, not proof: code called by a framework, by "
            "reflection or from outside the repository looks the same."], ""))
        doc += _table(dead, ["Definition", "Kind", "At"],
                      lambda x: [Repo(x["node"]), x["kind"], Repo(x["site"])], "definitions")
    dup = r["duplication"]
    same_body = dup.get("identical_bodies")
    if same_body is not None:
        doc.append(("h3", "Identical bodies"))
        if same_body["rows"]:
            doc += _table(same_body, ["Copies", "Lines each", "Where"],
                          lambda x: [x["copies"], x["lines"],
                                     _repo_list([f"{d['node']} ({d['site']})"
                                                 for d in x["definitions"]], "; ")],
                          "groups", (0, 1))
        else:
            doc.append(("p", ["No two functions with the same body."], ""))
    same_name = dup.get("same_names")
    if same_name is not None and same_name["rows"]:
        doc.append(("h3", "Names defined more than once"))
        doc += _table(same_name, ["Name", "Language", "Modules", "Where"],
                      lambda x: [Repo(x["name"]), x["language"], x["modules"],
                                 _repo_list(x["sites"], "; ")], "names", (2,))

    # --- what plugins add ---
    for part in r.get("plugins") or []:
        doc.append(("h2", Plain(part["title"]), False))
        doc.append(("p", ["From the plugin ", Tool(part["plugin"]),
                          " (GRAPHLORE_PLUGINS), not from graphlore's own tools."], "note"))
        doc += [("p", [Plain(t)], "") for t in part["text"]]
        if part["rows"]:
            doc += _table({**part, "tool": ""}, [Plain(c) for c in part["columns"]],
                          lambda x, cols=part["columns"]: [Repo(x[c]) for c in cols], "rows")
        elif not part["text"]:
            doc.append(("p", ["Nothing to list."], ""))

    # --- how to read ---
    doc.append(("h2", "How to read this report", True))
    doc.append(("h3", "Where it comes from"))
    health = r["health"]
    idx = health.get("compiler_index")
    fresh = health.get("freshness") or {}
    lines: list[list[Any]] = [[
        "The graph is built by graphlore's own engine from the source files: definitions, "
        "imports, calls, inheritance, shared state and routes, resolved by each language's "
        "name and scope rules. Nothing was run and no model was asked; the same commit "
        "gives the same report."]]
    if idx:
        lines.append(["A compiler-grade index (SCIP) of the project was read as well: " + ", ".join(
            f"{k.replace('_', ' ')} {v:,}" for k, v in idx.items()
            if isinstance(v, int) and not isinstance(v, bool)) + "."])
    elif idx is not None:
        lines.append(["No compiler index (SCIP) of the project was read, so no edge here is "
                      "confirmed by a type checker: a call through an object whose type the "
                      "rules cannot tell, a callback or dynamic dispatch can be missing. "
                      "`graphlore scip` names the indexer that makes one."])
    if fresh:
        lines.append(["Freshness: " + (str(fresh.get("recommendation") or "unknown")) + "."])
    if r["dirty_worktree"]:
        lines.append(["The working tree had uncommitted changes when the graph was read."])
    left = (r["scope"] or {}).get("left_out") or {}
    out_bits = [f"{left[k]:,} {label}" for k, label in (
        ("vendored_nodes", "vendored or minified"), ("external_nodes", "external"),
        ("test_nodes", "test"), ("filtered_nodes", "filtered-out")) if left.get(k)]
    lines.append(["Scope: ", Repo(str((r["scope"] or {}).get("spec", "default"))),
                  ". Left out of the analysis: " + (", ".join(out_bits) + " node(s)."
                                                   if out_bits else "nothing.")])
    not_read = {**((apis.get("routes") or {}).get("not_read") or {}),
                **((apis.get("packages") or {}).get("not_read") or {})}
    if not_read:
        lines.append(["Some source files have no reader for routes or package use: "
                      + json.dumps(not_read, ensure_ascii=False, sort_keys=True) + "."])
    doc.append(("list", lines))
    if r["notes"]:
        doc.append(("h3", "Parts that could not be read"))
        doc.append(("list", [[Repo(n)] for n in r["notes"]]))

    doc.append(("h3", "How the register is ordered"))
    doc.append(("p", ["By the severity of the kind, as in this table, then by count. "
                      "A kind is listed in the register only when something of it was "
                      "found."], "note"))
    doc.append(("table", ["Severity", "Kind", "What it is", "Tool"],
                [[Sev(x["severity"]), x["title"], x["why"], Tool(x["tool"])]
                 for x in r["ranking_rule"]], ()))

    doc.append(("h3", "What this report does not cover"))
    doc.append(("p", ["It reads the structure of the code. A technical review of a "
                      "product also asks what a code graph cannot answer:"], ""))
    doc.append(("table", ["Area", "Not read here"],
                [[x["area"], x["what"]] for x in r["not_covered"]], ()))
    doc.append(("footer", r))
    return doc


def _meta_line(r: dict[str, Any]) -> list[Any]:
    s = r["summary"]
    bits: list[Any] = []
    if r["commit"]:
        bits += ["Commit ", Repo(r["commit"]), " · "]
    bits.append(f"{s['nodes']:,} nodes and {s['edges']:,} edges in the graph · {r['generator']}")
    return bits


_FOOT = ("Deterministic and offline: read from the code graph by graphlore; no model was "
         "asked and nothing left the machine.")


# Markdown

def _md_cell(cell: Cell) -> str:
    if isinstance(cell, list):
        return "".join(_md_cell(c) for c in cell)
    if isinstance(cell, Lines):
        return "; ".join(_md_cell(c) for c in cell.items)
    if isinstance(cell, Plain):
        return _md_text(cell)
    if isinstance(cell, Repo):
        return _code(cell)
    if isinstance(cell, Sev):
        return cell.level
    if isinstance(cell, bool):
        return str(cell)
    if isinstance(cell, int):
        return f"{cell:,}"
    return str(cell)


def render_markdown(r: dict[str, Any], title: str = "") -> str:
    out: list[str] = []
    for b in _document(r, title or f"Architecture audit: {r['project']}"):
        kind = b[0]
        if kind == "header":
            # the title can be the project's folder name: escaped as text
            out += [f"# {_md_text(b[1])}", "", _md_cell(_meta_line(r)), ""]
        elif kind == "tiles":
            out += [" · ".join(f"**{v}** {label}" for v, label, _cls in b[1]), ""]
        elif kind in ("h2", "h3"):
            out += [("## " if kind == "h2" else "### ") + _md_cell(b[1]), ""]
        elif kind == "p":
            out += [_md_cell(b[1]), ""]
        elif kind == "bars":
            out += [f"- {_md_cell(name)}: {text}" for name, _v, _m, text, _c in b[1]] + [""]
        elif kind == "list":
            out += [f"- {_md_cell(item)}" for item in b[1]] + [""]
        elif kind == "table":
            out.append("| " + " | ".join(_md_cell(h) for h in b[1]) + " |")
            out.append("|" + "|".join("---:" if i in b[3] else "---"
                                      for i in range(len(b[1]))) + "|")
            out += ["| " + " | ".join(_md_cell(c).replace("|", "\\|") for c in row) + " |"
                    for row in b[2]]
            out.append("")
        elif kind == "footer":
            out += ["---", "", f"<sub>{_FOOT}</sub>"]
    return "\n".join(out) + "\n"


# HTML

def _h(text: object) -> str:
    return html.escape(str(text), quote=True)


def _html_cell(cell: Cell) -> str:
    if isinstance(cell, list):
        return "".join(_html_cell(c) for c in cell)
    if isinstance(cell, Lines):
        return "".join(f"<div>{_html_cell(c)}</div>" for c in cell.items)
    if isinstance(cell, Tool):
        return f'<code class="tool">{_h(cell)}</code>'
    if isinstance(cell, Plain):
        return _h(cell)
    if isinstance(cell, Repo):
        return f"<code>{_h(cell)}</code>"
    if isinstance(cell, Sev):
        level = cell.level if cell.level in SEVERITIES else "low"
        return f'<span class="sev {level}">{level}</span>'
    if isinstance(cell, bool):
        return _h(cell)
    if isinstance(cell, int):
        return f"{cell:,}"
    return _h(cell)


def _bar(value: int, most: int, cls: str) -> str:
    width = max(0.0, min(100.0, 100.0 * value / most)) if most else 0.0
    return ('<svg viewBox="0 0 100 10" preserveAspectRatio="none" aria-hidden="true">'
            '<rect class="track" width="100" height="10" rx="2"/>'
            f'<rect class="{("fill " + cls).strip()}" width="{width:.2f}" height="10" rx="2"/>'
            "</svg>")


def render_html(r: dict[str, Any], title: str = "") -> str:
    """The report as one self-contained page: no script, no request, and a
    print style sheet, so the browser's "Save as PDF" gives the document."""
    title = title or f"Architecture audit: {r['project']}"
    out: list[str] = []
    open_section = False
    for b in _document(r, title):
        kind = b[0]
        if kind == "header":
            out.append('<header><p class="kicker">Architecture audit · read from the code '
                       f'graph</p><h1>{_h(b[1])}</h1>'
                       f'<p class="meta">{_html_cell(_meta_line(r))}</p></header>')
        elif kind == "tiles":
            out.append('<div class="tiles">' + "".join(
                f'<div class="{("tile " + cls).strip()}"><b>{_h(v)}</b>'
                f"<span>{_h(label)}</span></div>"
                for v, label, cls in b[1]) + "</div>")
        elif kind == "h2":
            if open_section:
                out.append("</section>")
            out.append(('<section class="page">' if b[2] else "<section>")
                       + f"<h2>{_h(b[1])}</h2>")
            open_section = True
        elif kind == "h3":
            out.append(f"<h3>{_h(b[1])}</h3>")
        elif kind == "p":
            out.append((f'<p class="{b[2]}">' if b[2] else "<p>") + _html_cell(b[1]) + "</p>")
        elif kind == "bars":
            out.append('<div class="bars">' + "".join(
                f'<div class="bar"><span class="name">{_html_cell(name)}</span>'
                f'{_bar(value, most, cls)}<span class="num">{_h(text)}</span></div>'
                for name, value, most, text, cls in b[1]) + "</div>")
        elif kind == "list":
            out.append("<ul>" + "".join(f"<li>{_html_cell(i)}</li>" for i in b[1]) + "</ul>")
        elif kind == "table":
            num = b[3]
            head = "".join(('<th class="num">' if i in num else "<th>") + _h(h) + "</th>"
                           for i, h in enumerate(b[1]))
            body = "".join(
                "<tr>" + "".join(
                    ('<td class="num">' if i in num else
                     '<td class="fit">' if isinstance(c, (Sev, Tool)) else "<td>")
                    + _html_cell(c) + "</td>" for i, c in enumerate(row)) + "</tr>"
                for row in b[2])
            out.append(f'<div class="scroll"><table><thead><tr>{head}</tr></thead>'
                       f"<tbody>{body}</tbody></table></div>")
        elif kind == "footer":
            if open_section:
                out.append("</section>")
                open_section = False
            out.append(f"<footer>{_h(_FOOT)}</footer>")
    page = TEMPLATE.read_text(encoding="utf-8")
    return (page.replace("__GRAPHLORE_TITLE__", _h(title))
                .replace("__GRAPHLORE_BODY__", "\n".join(out)))


def render(r: dict[str, Any], fmt: str = "html", title: str = "") -> str:
    if fmt == "json":
        return json.dumps(r, indent=2, ensure_ascii=False) + "\n"
    return render_markdown(r, title) if fmt == "markdown" else render_html(r, title)


def run(*, fmt: str = "html", output: str = "", build: bool = True, top: int = DEFAULT_TOP,
        scope: str = "", title: str = "") -> int:
    """The CLI's entry: 0 the report was written, 2 no report could be made.

    HTML with no ``output`` is written beside the graph (``graphlore-out/report.html``)
    and its path printed; Markdown and JSON go to stdout. ``output="-"`` is stdout."""
    import sys

    try:
        report = analyze(build=build, top=top, scope=scope)
    except ReportError as e:
        print(f"graphlore report: {e}", file=sys.stderr)
        return 2
    text = render(report, fmt, title)
    if not output and fmt == "html":
        output = str(config.PROJECT_DIR / config.OUT_DIR_NAME / "report.html")
    if output and output != "-":
        path = Path(output)
        try:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text, encoding="utf-8")
        except OSError as e:
            print(f"graphlore report: {path} could not be written: {e}", file=sys.stderr)
            return 2
        if fmt == "html":
            print(f"report written: {path} (open it in a browser; it reaches no network)")
    else:
        sys.stdout.write(text)
    return 0
