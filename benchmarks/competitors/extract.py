#!/usr/bin/env python3
"""Read each tool's call edges out of its own store, in one shape:

  {"resolved": [[caller_file, callee_file, callee_name, callee_line], ...],
   "by_name":  [[caller_file, callee_name], ...]}   # targets the tool left as a bare name

Paths relative to the repository root. Read from the "timed" runs of
index_bench.py, written to WORK/edges.

  python extract.py TOOL REPO
  python extract.py all REPO ...
"""

from __future__ import annotations

import json
import os
import re
import sqlite3
import subprocess
import sys
from pathlib import Path

from common import CBM, EDGES, NPMBIN, WORK
from common import RUNS as _RUNS

RUNS = _RUNS / "timed"


def bare(name: str) -> str:
    name = (name or "").strip()
    name = re.sub(r"\(\)$", "", name)
    name = name.lstrip(".")
    for sep in ("::", "#", "."):
        if sep in name:
            name = name.rsplit(sep, 1)[-1]
    return name


def rel(path: str, root: Path) -> str:
    p = str(path or "")
    r = str(root) + "/"
    if p.startswith(r):
        p = p[len(r) :]
    return p[2:] if p.startswith("./") else p


def tool_env(tool: str, repo: str) -> dict[str, str]:
    home = RUNS / tool / f"home-{repo}"
    env = dict(os.environ)
    env.update(
        HOME=str(home),
        XDG_CACHE_HOME=str(home / ".cache"),
        XDG_CONFIG_HOME=str(home / ".config"),
        XDG_DATA_HOME=str(home / ".local/share"),
    )
    return env


def node_link(path: Path) -> dict:
    g = json.loads(path.read_text())
    nodes = {n["id"]: n for n in g["nodes"]}
    out = []
    for e in g.get("links") or g.get("edges") or []:
        if e.get("relation") != "calls":
            continue
        a, b = nodes.get(e["source"]), nodes.get(e["target"])
        if not a or not b or not b.get("source_file"):
            continue
        m = re.match(r"L(\d+)", str(b.get("source_location") or ""))
        line = int(m.group(1)) if m else int(b.get("line") or 0)
        out.append(
            [
                a.get("source_file") or e.get("source_file"),
                b["source_file"],
                bare(b.get("label", "")),
                line,
            ]
        )
    return {"resolved": out, "by_name": []}


def graphlore(repo: str) -> dict:
    return node_link(RUNS / "graphlore" / repo / "graphlore-out/graph.json")


def graphify(repo: str) -> dict:
    return node_link(RUNS / "graphify" / repo / "graphify-out/graph.json")


def code_review_graph(repo: str) -> dict:
    root = RUNS / "code-review-graph" / repo
    c = sqlite3.connect(root / ".code-review-graph/graph.db")
    by_q = {
        q: (rel(f, root), n, ln)
        for q, f, n, ln in c.execute(
            "select qualified_name, file_path, name, line_start from nodes"
        )
    }
    res, by_name = [], []
    q = "select source_qualified, target_qualified, file_path from edges where kind='CALLS'"
    for src, tgt, f in c.execute(q):
        caller = by_q.get(src, (rel(f, root),))[0]
        t = by_q.get(tgt)
        if t:
            res.append([caller, t[0], bare(t[1]), t[2] or 0])
        else:
            by_name.append([caller, bare(tgt)])
    return {"resolved": res, "by_name": by_name}


def codegraph(repo: str) -> dict:
    root = RUNS / "codegraph" / repo
    c = sqlite3.connect(root / ".codegraph/codegraph.db")
    rows = c.execute(
        "select s.file_path, t.file_path, t.name, t.start_line from edges e "
        "join nodes s on s.id=e.source join nodes t on t.id=e.target where e.kind='calls'"
    ).fetchall()
    return {
        "resolved": [[rel(a, root), rel(b, root), bare(n), ln] for a, b, n, ln in rows],
        "by_name": [],
    }


def gitnexus(repo: str) -> dict:
    root = RUNS / "gitnexus" / repo
    q = (
        "MATCH (a)-[r:CodeRelation]->(b) WHERE r.type='CALLS' "
        "RETURN a.filePath AS af, b.filePath AS bf, b.name AS bn, b.startLine AS bl"
    )
    # node exits before a pipe is flushed: write to a file
    tmp = WORK / f"gn-{repo}.out"
    with open(tmp, "w") as fh:
        subprocess.run(
            [str(NPMBIN / "gitnexus"), "cypher", "-l", "1000000", q],
            cwd=root,
            env=tool_env("gitnexus", repo),
            stdout=fh,
            stderr=subprocess.DEVNULL,
            timeout=600,
        )
    text = tmp.read_text()
    data = json.loads(text[text.index("{") :])
    assert data.get("row_count") == len(data["markdown"].splitlines()) - 2, "gitnexus rows"
    md = data.get("markdown", "")
    res = []
    for line in md.splitlines()[2:]:
        cells = [x.strip() for x in line.strip().strip("|").split("|")]
        if len(cells) != 4:
            continue
        af, bf, bn, bl = cells
        res.append(
            [af, bf, bare(bn), int(bl) + 1 if bl.lstrip("-").isdigit() else 0]
        )  # 0-based in GitNexus
    return {"resolved": res, "by_name": [], "line_base": 0}


def codebase_memory_mcp(repo: str) -> dict:
    root = RUNS / "codebase-memory-mcp" / repo
    env = tool_env("codebase-memory-mcp", repo)
    p = subprocess.run(
        [str(CBM), "cli", "--quiet", "list_projects", '{"format":"json"}'],
        env=env,
        capture_output=True,
        text=True,
        cwd=root,
    )
    proj = json.loads(p.stdout)
    name = next(
        x
        for x in (proj.get("projects") or proj.get("rows") or [])
        if (isinstance(x, dict) and x.get("root_path") == str(root))
        or (isinstance(x, list) and str(root) in x)
    )
    name = name["name"] if isinstance(name, dict) else name[0]

    def ask(q: str) -> dict:
        p = subprocess.run(
            [
                str(CBM),
                "cli",
                "--quiet",
                "query_graph",
                json.dumps({"project": name, "query": q, "format": "json", "max_rows": 100000}),
            ],
            env=env,
            capture_output=True,
            text=True,
            cwd=root,
            timeout=600,
        )
        return json.loads(p.stdout)

    total = int(ask("MATCH (a)-[r:CALLS]->(b) RETURN count(r)")["rows"][0][0])
    rows: list = []
    page = 100
    while True:
        q = (
            "MATCH (a)-[r:CALLS]->(b) RETURN a.file_path, b.file_path, b.name, b.start_line "
            f"ORDER BY a.file_path, b.file_path, b.name, b.start_line SKIP {len(rows)} LIMIT {page}"
        )
        got = ask(q)["rows"]
        rows += got
        if not got or len(rows) >= total:
            break
    assert len(rows) == total, (len(rows), total)
    return {"resolved": [[a, b, bare(n), int(ln or 0)] for a, b, n, ln in rows], "by_name": []}


def repowise(repo: str) -> dict:
    root = RUNS / "repowise" / repo
    c = sqlite3.connect(root / ".repowise/wiki.db")
    sym = {
        sid: (f, n, ln)
        for sid, f, n, ln in c.execute(
            "select symbol_id, file_path, name, start_line from wiki_symbols"
        )
    }
    res, by_name = [], []
    for src, tgt in c.execute(
        "select source_node_id, target_node_id from graph_edges where edge_type='calls'"
    ):
        cf = src.split("::", 1)[0]
        t = sym.get(tgt)
        if t:
            res.append([cf, t[0], bare(t[1]), t[2] or 0])
        elif "::" in tgt:
            f, q = tgt.split("::", 1)
            by_name.append([cf, bare(q)]) if not f else res.append([cf, f, bare(q), 0])
    return {"resolved": res, "by_name": by_name}


EXTRACT = {
    "graphlore": graphlore,
    "graphify": graphify,
    "code-review-graph": code_review_graph,
    "codegraph": codegraph,
    "gitnexus": gitnexus,
    "codebase-memory-mcp": codebase_memory_mcp,
    "repowise": repowise,
}


def main() -> None:
    tools = list(EXTRACT) if sys.argv[1] == "all" else [sys.argv[1]]
    EDGES.mkdir(parents=True, exist_ok=True)
    for repo in sys.argv[2:]:
        for tool in tools:
            out = EXTRACT[tool](repo)
            (EDGES / f"{tool}--{repo}.json").write_text(json.dumps(out))
            print(tool, repo, len(out["resolved"]), "resolved,", len(out["by_name"]), "by name")


if __name__ == "__main__":
    main()
