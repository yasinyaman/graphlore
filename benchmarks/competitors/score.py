#!/usr/bin/env python3
"""Score each tool's call edges against the SCIP ground truth.

An edge is (caller file, callee definition). A tool edge is judged only when
both files are documents of the index and its callee is a function or method
the index defines (by file + bare name, the nearest definition line; a single
definition of that name in the file is taken at any line, several need to be
within 10 lines). Edges to classes, constructors, externals: not judged.

  python score.py [repo ...]
"""

from __future__ import annotations

import collections
import json
import sys

from common import EDGES, RESULTS, TOOLS, TRUTH_JSON, repo_keys


def score(repo: str, tool: str) -> dict | None:
    tf = TRUTH_JSON / f"{repo}.json"
    ef = EDGES / f"{tool}--{repo}.json"
    if not tf.exists() or not ef.exists():
        return None
    t = json.loads(tf.read_text())
    e = json.loads(ef.read_text())
    docs = set(t["documents"])
    truth = {tuple(x) for x in t["edges"]}
    by_fn: dict[tuple[str, str], list[int]] = collections.defaultdict(list)
    by_name: dict[str, list[tuple[str, int]]] = collections.defaultdict(list)
    for d in t["callables"]:
        by_fn[(d["file"], d["name"])].append(d["line"])
        by_name[d["name"]].append((d["file"], d["line"]))

    def place(df: str, name: str, line: int) -> int | None:
        lines = by_fn.get((df, name))
        if not lines:
            return None
        if len(lines) == 1:
            return lines[0]
        best = min(lines, key=lambda x: abs(x - line))
        return best if abs(best - line) <= 10 else None

    pred: set[tuple[str, str, int]] = set()
    unjudged = 0
    for cf, df, name, line in e["resolved"]:
        if cf not in docs or df not in docs:
            unjudged += 1
            continue
        tl = place(df, name, int(line or 0))
        if tl is None:
            unjudged += 1
            continue
        pred.add((cf, df, tl))
    named: set[tuple[str, str, int]] = set()
    for cf, name in e.get("by_name", []):
        if cf not in docs:
            continue
        for df, tl in by_name.get(name, []):
            named.add((cf, df, tl))

    def prf(p: set) -> dict:
        tp = len(p & truth)
        tx = {x for x in truth if x[0] != x[1]}
        px = {x for x in p if x[0] != x[1]}
        return {
            "edges": len(p),
            "tp": tp,
            "precision": round(tp / len(p), 3) if p else None,
            "recall": round(tp / len(truth), 3) if truth else None,
            "recall_xfile": round(len(px & tx) / len(tx), 3) if tx else None,
            "precision_xfile": round(len(px & tx) / len(px), 3) if px else None,
        }

    out = {"truth": len(truth), "unjudged": unjudged, **prf(pred)}
    if named:
        out["with_by_name"] = prf(pred | named)
    return out


def main() -> None:
    repos = sys.argv[1:] or repo_keys("corpus") + repo_keys("held-out")
    res = {}
    for repo in repos:
        for tool in TOOLS:
            r = score(repo, tool)
            if r:
                res.setdefault(repo, {})[tool] = r
    RESULTS.mkdir(exist_ok=True)
    (RESULTS / "accuracy.json").write_text(json.dumps(res, indent=1, sort_keys=True))
    head = ("tool", "P", "R", "F1", "R-xfile", "P-xfile", "edges", "unjudged")
    for repo, tools in res.items():
        print(f"\n## {repo} (truth edges: {next(iter(tools.values()))['truth']})")
        print("{:22} {:>6} {:>6} {:>6} {:>8} {:>8} {:>7} {:>9}".format(*head))
        for tool, r in tools.items():
            print(_row(tool, r) + f" {r['unjudged']:9}")
            if "with_by_name" in r:
                print(_row("  + name-only targets", r["with_by_name"]))


def _row(label: str, r: dict) -> str:
    p, rc = r["precision"] or 0, r["recall"] or 0
    f1 = 2 * p * rc / (p + rc) if p + rc else 0
    rx, px = r["recall_xfile"] or 0, r["precision_xfile"] or 0
    return f"{label:22} {p:6.3f} {rc:6.3f} {f1:6.3f} {rx:8.3f} {px:8.3f} {r['edges']:7}"


if __name__ == "__main__":
    main()
