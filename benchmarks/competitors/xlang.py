#!/usr/bin/env python3
"""Cross-language edges in each tool's graph of a full-stack repository: every
edge, of any relation, with one end in a .ts/.tsx file and the other in a .py
file; and the relations each tool writes for HTTP routes.

  python xlang.py [REPO ...]   # default: the xlang-* repositories of repos.json
"""

from __future__ import annotations

import collections
import json
import sqlite3
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from common import RESULTS, WORK, repo_keys  # noqa: E402
from extract import CBM, NPMBIN, RUNS, rel, tool_env  # noqa: E402

REPO = ""  # the repository being read; main() sets it


def lang(f: str) -> str:
    f = f or ""
    return "py" if f.endswith(".py") else "ts" if f.endswith((".ts", ".tsx")) else ""


def node_link(path: Path) -> list:
    g = json.loads(path.read_text())
    nodes = {n["id"]: n for n in g["nodes"]}
    out = []
    for e in g.get("links") or []:
        a, b = nodes.get(e["source"], {}), nodes.get(e["target"], {})
        out.append(
            (
                a.get("source_file"),
                b.get("source_file"),
                e.get("relation"),
                a.get("label"),
                b.get("label"),
            )
        )
    return out


def crg() -> list:
    root = RUNS / "code-review-graph" / REPO
    c = sqlite3.connect(root / ".code-review-graph/graph.db")
    by_q = {
        q: (rel(f, root), n)
        for q, f, n in c.execute("select qualified_name, file_path, name from nodes")
    }
    out = []
    for s, t, k in c.execute("select source_qualified, target_qualified, kind from edges"):
        a, b = by_q.get(s, ("", "")), by_q.get(t, ("", ""))
        out.append((a[0], b[0], k, a[1], b[1]))
    return out


def codegraph() -> list:
    root = RUNS / "codegraph" / REPO
    c = sqlite3.connect(root / ".codegraph/codegraph.db")
    return [
        (rel(a, root), rel(b, root), k, x, y)
        for a, b, k, x, y in c.execute(
            "select s.file_path, t.file_path, e.kind, s.name, t.name from edges e "
            "join nodes s on s.id=e.source join nodes t on t.id=e.target"
        )
    ]


def gitnexus() -> list:
    root = RUNS / "gitnexus" / REPO
    q = (
        "MATCH (a)-[r:CodeRelation]->(b) RETURN a.filePath AS af, b.filePath AS bf, r.type AS t, "
        "a.name AS an, b.name AS bn"
    )
    tmp = WORK / "gn-x.out"
    with open(tmp, "w") as fh:
        subprocess.run(
            [str(NPMBIN / "gitnexus"), "cypher", "-l", "1000000", q],
            cwd=root,
            env=tool_env("gitnexus", REPO),
            stdout=fh,
            stderr=subprocess.DEVNULL,
            timeout=600,
        )
    text = tmp.read_text()
    md = json.loads(text[text.index("{") :])["markdown"]
    out = []
    for line in md.splitlines()[2:]:
        cells = [x.strip() for x in line.strip().strip("|").split("|")]
        if len(cells) == 5:
            out.append(tuple(cells))
    return out


def cbm() -> list:
    root = RUNS / "codebase-memory-mcp" / REPO
    env = tool_env("codebase-memory-mcp", REPO)
    p = subprocess.run(
        [str(CBM), "cli", "--quiet", "list_projects", '{"format":"json"}'],
        env=env,
        capture_output=True,
        text=True,
        cwd=root,
    )
    proj = json.loads(p.stdout)
    name = next(x["name"] for x in proj["projects"] if x.get("root_path") == str(root))

    def ask(q: str) -> list:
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
        return json.loads(p.stdout)["rows"]

    total = int(ask("MATCH (a)-[r]->(b) RETURN count(r)")[0][0])
    rows: list = []
    while len(rows) < total:
        got = ask(
            "MATCH (a)-[r]->(b) RETURN a.file_path, b.file_path, type(r), a.name, b.name "
            f"ORDER BY a.file_path, b.file_path, a.name, b.name SKIP {len(rows)} LIMIT 100"
        )
        if not got:
            break
        rows += got
    return [tuple(r) for r in rows]


def repowise() -> list:
    root = RUNS / "repowise" / REPO
    c = sqlite3.connect(root / ".repowise/wiki.db")
    out = []
    for s, t, k in c.execute("select source_node_id, target_node_id, edge_type from graph_edges"):
        out.append((s.split("::", 1)[0], t.split("::", 1)[0], k, s, t))
    return out


TOOLS = {
    "graphlore": lambda: node_link(RUNS / "graphlore" / REPO / "graphlore-out/graph.json"),
    "graphify": lambda: node_link(RUNS / "graphify" / REPO / "graphify-out/graph.json"),
    "code-review-graph": crg,
    "codegraph": codegraph,
    "gitnexus": gitnexus,
    "codebase-memory-mcp": cbm,
    "repowise": repowise,
}


def main() -> None:
    global REPO
    res = {}
    default = [r for r in repo_keys() if r.startswith(("fastapi", "nextjs", "flask"))]
    for REPO in sys.argv[1:] or default:
        print("==", REPO)
        for tool, fn in TOOLS.items():
            edges = fn()
            x = [e for e in edges if {lang(e[0]), lang(e[1])} == {"py", "ts"}]
            route_rels = collections.Counter(
                e[2]
                for e in edges
                if any(w in str(e[2]).lower() for w in ("http", "route", "handl"))
            )
            vue = sum(1 for e in edges if str(e[0]).endswith(".vue") or str(e[1]).endswith(".vue"))
            res.setdefault(REPO, {})[tool] = {
                "edges": len(edges),
                "ts_py_edges": len(x),
                "by_relation": dict(collections.Counter(e[2] for e in x)),
                "route_relations": dict(route_rels),
                "vue_edges": vue,
                "examples": [list(map(str, e)) for e in x[:5]],
            }
            print(f"  {tool:22} ts<->py={len(x):4} route relations={dict(route_rels)} vue={vue}")
    RESULTS.mkdir(exist_ok=True)
    (RESULTS / "xlang.json").write_text(json.dumps(res, indent=1, sort_keys=True))


if __name__ == "__main__":
    main()
