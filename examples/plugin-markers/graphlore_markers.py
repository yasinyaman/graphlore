"""A sample graphlore plugin: what comments in the code say.

- a tool, ``markers_todo``: the TODO / FIXME / XXX / HACK comments of the
  graph's source files, each with the definition around it;
- a section of ``graphlore report`` that counts them by file, with a finding
  for the FIXMEs;
- a section of ``graphlore review``: the markers in the files a change touches;
- edges: a comment ``graphlore: uses <name>`` declares a dependency the code
  makes in a way no parser follows (reflection, a name in a config file). The
  name is read as graphlore's tools read one (``config.currency``,
  ``Quote.total``); one that several nodes share is skipped. The definition
  around the comment gets a ``references`` edge to the node named, which
  ``graphlore_impact`` and the other node tools then walk.

It reads only the graph and files inside the project (``api.read_source``),
and reaches no network. docs/plugins.md explains each part.
"""
from __future__ import annotations

import re
from typing import Any

from mcp.types import ToolAnnotations

GRAPHLORE_PLUGIN_API = 1

_MARKER = re.compile(r"(?:#|//|/\*|--|;)\s*(TODO|FIXME|XXX|HACK)\b[:(]?\s*(.*)")
_USES = re.compile(r"(?:#|//|/\*|--|;)\s*graphlore:\s*uses\s+([A-Za-z_$][\w$.:]*(?:\(\))?)")


def _line(api: Any, n: dict) -> int | None:
    try:
        return int(api.node_line(n))
    except (TypeError, ValueError):
        return None


def _files(api: Any, nodes: list[dict]) -> dict[str, list[tuple[int, dict]]]:
    """Each source file of the graph -> its nodes with a line, by line."""
    out: dict[str, list[tuple[int, dict]]] = {}
    for n in nodes:
        f, ln = api.node_file(n), _line(api, n)
        if f:
            out.setdefault(f, [])
            if ln is not None:
                out[f].append((ln, n))
    for rows in out.values():
        rows.sort(key=lambda r: r[0])
    return out


def _around(rows: list[tuple[int, dict]], line: int) -> dict | None:
    """The node that starts nearest above ``line`` in its file."""
    best = None
    for ln, n in rows:
        if ln > line:
            break
        best = n
    return best


def _scan(api: Any, nodes: list[dict], pattern: re.Pattern[str], prefix: str = ""
          ) -> list[dict[str, Any]]:
    found = []
    for f, rows in sorted(_files(api, nodes).items()):
        if prefix and not f.startswith(prefix):
            continue
        for i, text in enumerate(api.read_source(f) or [], 1):
            m = pattern.search(text)
            if m:
                found.append({"file": f, "line": i, "match": m, "node": _around(rows, i)})
    return found


def register(api: Any) -> None:
    @api.tool(annotations=ToolAnnotations(read_only_hint=True, destructive_hint=False))
    def markers_todo(path_prefix: str = "", limit: int = 50, as_json: bool = False) -> str:
        """TODO, FIXME, XXX and HACK comments in the graph's source files, each with its definition.

        Use it to find unfinished work before changing an area; grep is faster for
        one exact word.

        Args:
            path_prefix: Only files whose project-relative path starts with this.
            limit: Most markers listed; the reply counts the rest.
        """
        graph = api.load_graph()
        if isinstance(graph, str):
            return api.err(graph, as_json)
        nodes, _edges = api.nodes_edges(graph)
        hits = _scan(api, nodes, _MARKER, path_prefix)
        rows = [{"kind": h["match"].group(1), "text": h["match"].group(2).strip()[:200],
                 "site": f"{h['file']}:{h['line']}",
                 "in": api.node_label(h["node"]) if h["node"] else None}
                for h in hits[:max(0, limit)]]
        payload: dict[str, Any] = {"markers": rows, "total": len(hits),
                                   "content_trust": api.CONTENT_TRUST,
                                   "untrusted_fields": ["markers"]}
        if len(hits) > len(rows):
            payload["truncated"] = True
            payload["hint"] = "raise limit, or narrow with path_prefix"
        body = "\n".join(f"{r['site']}  {r['kind']}: {r['text']}"
                         + (f"  (in {r['in']})" if r["in"] else "") for r in rows)
        text = f"{len(hits)} marker(s)." + ("\n" + api.frame_repo_text(body) if rows else "")
        if payload.get("truncated"):
            text += f"\n{len(hits) - len(rows)} more not listed: {payload['hint']}."
        return api.fmt(payload, as_json, text)

    def report(ctx: Any) -> dict[str, Any]:
        hits = _scan(api, ctx.scoped_nodes, _MARKER)
        by_file: dict[str, dict[str, int]] = {}
        for h in hits:
            counts = by_file.setdefault(h["file"], {})
            counts[h["match"].group(1)] = counts.get(h["match"].group(1), 0) + 1
        rows = sorted(({"file": f, "markers": sum(c.values()),
                        "kinds": ", ".join(f"{k} {v}" for k, v in sorted(c.items()))}
                       for f, c in by_file.items()), key=lambda r: (-r["markers"], r["file"]))
        fixmes = [h for h in hits if h["match"].group(1) == "FIXME"]
        return {
            "text": [f"{len(hits)} TODO / FIXME / XXX / HACK comment(s) in {len(rows)} file(s)."],
            "columns": ["file", "markers", "kinds"], "rows": rows[:ctx.top], "total": len(rows),
            "findings": [{"severity": "low", "kind": "fixme", "title": "FIXME comments",
                          "evidence": f"{h['file']}:{h['line']}"} for h in fixmes],
        }

    api.report_section("Comments that mark unfinished work", report)

    def review(rv: dict[str, Any], nodes: list[dict], _edges: list[dict]) -> dict[str, Any]:
        # a comment-only change is cosmetic: those files are listed apart
        changed = {f["path"] for f in rv.get("files", []) if f.get("kind") != "removed"}
        changed |= set(rv.get("cosmetic_files", []))
        hits = [h for h in _scan(api, nodes, _MARKER) if h["file"] in changed]
        return {"items": [f"{h['file']}:{h['line']} {h['match'].group(1)}: "
                          f"{h['match'].group(2).strip()[:120]}" for h in hits]}

    api.review_section("Unfinished-work comments in the changed files", review)

    def uses(nodes: list[dict], _edges: list[dict]) -> list[dict[str, Any]]:
        out = []
        for h in _scan(api, nodes, _USES):
            # several matches (`matched`) or only a substring: not this comment's node
            target, matched, _text = api.pick_node(nodes, h["match"].group(1))
            if h["node"] is not None and target is not None and matched is None:
                out.append({"source": api.node_id(h["node"]), "target": api.node_id(target),
                            "relation": "references", "source_file": h["file"],
                            "source_location": f"L{h['line']}", "context": "graphlore: uses"})
        return out

    api.edges(uses)
