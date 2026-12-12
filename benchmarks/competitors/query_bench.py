#!/usr/bin/env python3
"""What an agent sees: each tool's own "who calls X" command on the same
targets. Reply size (characters / 4 as a token estimate) and the share of the
true caller files (SCIP) the reply names.

Targets: functions whose bare name is defined once in the repository (so no
tool has to disambiguate) with callers in at least two files.

  python query_bench.py REPO ...
"""

from __future__ import annotations

import collections
import json
import random
import re
import statistics
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from common import CRG, RESULTS, TOOLS, TRUTH_DIR, TRUTH_JSON, WORK, repo_keys  # noqa: E402
from common import GL_PY as GL  # noqa: E402
from common import GRAPHIFY as GFY  # noqa: E402
from common import REPOWISE as RW  # noqa: E402
from extract import CBM, NPMBIN, RUNS, tool_env  # noqa: E402


def cbm_project(root: Path, env: dict) -> str:
    p = subprocess.run(
        [str(CBM), "cli", "--quiet", "list_projects", '{"format":"json"}'],
        env=env,
        capture_output=True,
        text=True,
        cwd=root,
    )
    return next(
        x["name"] for x in json.loads(p.stdout)["projects"] if x.get("root_path") == str(root)
    )


def command(tool: str, repo: str, name: str, file: str) -> tuple[list[str], Path, dict]:
    root = RUNS / tool / repo
    env = tool_env(tool, repo)
    env["PATH"] = f"{NPMBIN}:{env['PATH']}"
    if tool == "graphlore":
        env["GRAPHLORE_PROJECT_DIR"] = str(root)
        code = (
            "import sys; from graphlore import server; "
            "print(server.graphlore_neighbors(sys.argv[1]))"
        )
        return [str(GL), "-c", code, name], root, env
    if tool == "codegraph":
        return [str(NPMBIN / "codegraph"), "callers", name], root, env
    if tool == "gitnexus":
        return [str(NPMBIN / "gitnexus"), "context", name], root, env
    if tool == "code-review-graph":
        return [str(CRG), "query", "callers_of", name, "--repo", str(root)], root, env
    if tool == "graphify":
        return [str(GFY), "explain", name], root, env
    if tool == "codebase-memory-mcp":
        proj = cbm_project(root, env)
        args = {"project": proj, "function_name": name, "direction": "inbound", "depth": 1}
        return [str(CBM), "cli", "--quiet", "trace_path", json.dumps(args)], root, env
    if tool == "repowise":
        return [str(RW), "context", f"{file}::{name}", "--include", "callers"], root, env
    raise KeyError(tool)


def caller_functions(repo: str, tg: dict) -> list[list[str]]:
    """(file, enclosing function or "") of every call site of the target, from
    the SCIP index: the nearest callable definition above the call in its file."""
    from graphlore import scip

    root = TRUTH_DIR / repo
    key = str(root)
    if key not in _IDX:
        idx = scip.Index()
        scip.read_index((root / "index.scip").read_bytes(), root, idx, "x")
        _IDX[key] = idx
    idx = _IDX[key]
    t = json.loads((TRUTH_JSON / f"{repo}.json").read_text())
    defs = collections.defaultdict(list)
    for d in t["callables"]:
        defs[d["file"]].append((d["line"], d["name"]))
    target_syms = [s for s, w in idx.defs.items() if w == (tg["file"], tg["line"])]
    out = set()
    for o in idx.refs:
        if o.symbol not in target_syms or o.roles & (scip.IMPORT | scip.DEFINITION):
            continue
        above = [d for d in defs.get(o.file, []) if d[0] <= o.line]
        fn = max(above)[1] if above else ""
        if fn == tg["name"] and o.file == tg["file"]:
            continue  # recursion
        out.add((o.file, fn))
    return sorted(map(list, out))


_IDX: dict = {}


def targets(repo: str, k: int = 5) -> list[dict]:
    t = json.loads((TRUTH_JSON / f"{repo}.json").read_text())
    names = collections.Counter(d["name"] for d in t["callables"])
    callers: dict[tuple[str, int], set[str]] = collections.defaultdict(set)
    for cf, df, ln in t["edges"]:
        callers[(df, ln)].add(cf)
    pool = [
        {
            "name": d["name"],
            "file": d["file"],
            "line": d["line"],
            "callers": sorted(callers[(d["file"], d["line"])]),
        }
        for d in t["callables"]
        if names[d["name"]] == 1
        and len(callers[(d["file"], d["line"])]) >= 2
        and len(d["name"]) > 3
    ]
    pool.sort(key=lambda x: (x["file"], x["line"]))
    random.Random(7).shuffle(pool)
    return pool[:k]


def named(files: list[str], out: str) -> int:
    hits = 0
    for f in files:
        base = f.rsplit("/", 1)[-1]
        if f in out or re.search(rf"(?<![\w.-]){re.escape(base)}(?![\w-])", out):
            hits += 1
    return hits


def summary(res: dict) -> None:
    """Per tool: the median reply size, and the share of callers named, averaged per target
    (a total would be one target's: marshmallow's `load` has 131 callers)."""
    head = ("targets", 8), ("tok med", 9), ("tok sum", 9), ("callers", 9), ("all", 6), ("none", 6)
    print(f"{'tool':22}" + "".join(f"{h:>{w}}" for h, w in head))
    for tool in TOOLS:
        rows = [t[tool] for r in res.values() for t in r.values() if tool in t]
        if not rows:
            continue
        share = [x["callers_named"] / x["callers"] for x in rows if x["callers"]]
        print(
            f"{tool:22}{len(rows):>8}{statistics.median(x['tokens_est'] for x in rows):>9.0f}"
            f"{sum(x['tokens_est'] for x in rows):>9}{statistics.mean(share):>9.0%}"
            f"{sum(x['callers_named'] == x['callers'] for x in rows):>6}"
            f"{sum(x['callers_named'] == 0 for x in rows):>6}"
        )


def main() -> None:
    out_file = RESULTS / "query.json"
    res = json.loads(out_file.read_text()) if out_file.exists() else {}
    if sys.argv[1:] == ["--summary"]:
        summary(res)
        return
    for repo in sys.argv[1:] or repo_keys("held-out"):
        for tg in targets(repo):
            for tool in TOOLS:
                argv, cwd, env = command(tool, repo, tg["name"], tg["file"])
                try:
                    p = subprocess.run(
                        argv, cwd=cwd, env=env, capture_output=True, text=True, timeout=300
                    )
                    out, rc = p.stdout, p.returncode
                except subprocess.TimeoutExpired:
                    out, rc = "", -1
                # the target's own file is named by every reply; count the others
                others = [f for f in tg["callers"] if f != tg["file"]]
                fns = caller_functions(repo, tg)
                hit = 0
                for f, fn in fns:
                    if fn and re.search(rf"(?<![\w]){re.escape(fn)}(?![\w])", out):
                        hit += 1
                    elif not fn and named([f], out):
                        hit += 1
                r = {
                    "chars": len(out),
                    "tokens_est": len(out) // 4,
                    "caller_files": len(others),
                    "named": named(others, out),
                    "callers": len(fns),
                    "callers_named": hit,
                    "rc": rc,
                }
                (WORK / "query-out").mkdir(exist_ok=True)
                (WORK / "query-out" / f"{repo}--{tg['name']}--{tool}.txt").write_text(out)
                res.setdefault(repo, {}).setdefault(tg["name"], {})[tool] = r
                print(repo, tg["name"], tool, r, flush=True)
            RESULTS.mkdir(exist_ok=True)
            out_file.write_text(json.dumps(res, indent=1, sort_keys=True))
    summary(res)


if __name__ == "__main__":
    main()
