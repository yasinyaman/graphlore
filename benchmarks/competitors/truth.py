#!/usr/bin/env python3
"""Ground truth call edges from a SCIP index made by the language's own indexer
(scip-python / scip-typescript / scip-go / rust-analyzer / scip-java).

A truth edge is (caller file, callee definition) for every occurrence of a
project function or method that is a call: the next character after the name
is "(" (or a generic / turbofish argument list before it). Uses on import
lines and definitions are not calls. Constructors are left out (the index binds
`Foo(...)` to the class in some languages, to the constructor in others).

  python truth.py REPO ...   # reads WORK/truth/REPO/index.scip, writes WORK/truthjson/REPO.json
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

from common import TRUTH_DIR, TRUTH_JSON  # noqa: E402  (also puts graphlore/src on the path)

from graphlore import scip  # noqa: E402  (a stdlib protobuf reader, no graph logic)

CTORS = {"__init__", "constructor", "<init>", "<constructor>", ".ctor"}
CALL_AFTER = re.compile(r"\s*(\(|<[^()<>]*(<[^()<>]*>[^()<>]*)*>\s*\(|::<[^()]*>\s*\()")


def main(repo: Path, out: Path) -> None:
    idx = scip.Index()
    data = (repo / "index.scip").read_bytes()
    scip.read_index(data, repo, idx, "index.scip")
    imports = {}
    try:
        import oracle_scip  # the import lines of Python files

        imports = oracle_scip.import_lines(repo, {o.file for o in idx.refs})
    except Exception:
        pass
    docs = set(idx.made) or {f for f, _ in idx.defs.values()}
    docs |= {o.file for o in idx.refs}
    callables: dict[str, list[tuple[str, int]]] = {}
    for sym, where in idx.defs.items():
        if not sym.endswith(")."):
            continue
        name = scip.bare_name(sym)
        if (
            not name
            or name in CTORS
            or scip.constructed_type(sym)
            or any(c in scip.descriptor(sym) for c in CTORS)
        ):
            continue
        callables[sym] = idx.more_defs.get(sym, [where])
    lines_cache: dict[str, list[str]] = {}

    def src(f: str) -> list[str]:
        if f not in lines_cache:
            try:
                lines_cache[f] = (
                    (repo / f).read_text(encoding="utf-8", errors="replace").splitlines()
                )
            except OSError:
                lines_cache[f] = []
        return lines_cache[f]

    # TS/JS: `const name = (...) => ...` / `= function` / `= async (`: the index
    # writes a term, the code is a function
    for sym, where in idx.defs.items():
        if sym.endswith(").") or not sym.endswith(".") or sym in callables:
            continue
        f, ln = where
        if not f.endswith((".ts", ".tsx", ".js", ".jsx", ".mts", ".cts", ".mjs")):
            continue
        name = scip.bare_name(sym)
        lines = src(f)
        if not name or ln - 1 >= len(lines):
            continue
        text = " ".join(lines[ln - 1 : ln + 1])
        if re.search(
            rf"\b{re.escape(name)}\s*(?::[^=]+)?=\s*(?:async\s+)?(?:function\b|\(|<[^>]*>\s*\(|[A-Za-z_$][\w$]*\s*=>)",
            text,
        ):
            callables[sym] = idx.more_defs.get(sym, [where])
    edges: set[tuple[str, str, int]] = set()
    sites = 0
    for o in idx.refs:
        if o.roles & (scip.IMPORT | scip.DEFINITION) or o.line in imports.get(o.file, ()):
            continue
        defs = callables.get(o.symbol)
        if not defs:
            continue
        lines = lines_cache.get(o.file)
        if lines is None:
            try:
                lines = (repo / o.file).read_text(encoding="utf-8", errors="replace").splitlines()
            except OSError:
                lines = []
            lines_cache[o.file] = lines
        if o.line - 1 >= len(lines):
            continue
        rest = lines[o.line - 1][o.end_char :]
        if not CALL_AFTER.match(rest):
            continue
        sites += 1
        for f, ln in defs:
            edges.add((o.file, f, ln))
    defs_out = [
        {"file": f, "line": ln, "name": scip.bare_name(sym)}
        for sym, ds in callables.items()
        for f, ln in ds
    ]
    out.write_text(
        json.dumps(
            {
                "repo": str(repo),
                "tools": idx.tools,
                "documents": sorted(docs),
                "callables": defs_out,
                "call_sites": sites,
                "edges": sorted(edges),
            }
        )
    )
    xfile = sum(1 for a, b, _ in edges if a != b)
    print(
        f"{repo.name}: {len(docs)} docs, {len(defs_out)} callables, {sites} call sites, "
        f"{len(edges)} edges ({xfile} cross-file), mismatched={idx.mismatched}"
    )


if __name__ == "__main__":
    TRUTH_JSON.mkdir(parents=True, exist_ok=True)
    for key in sys.argv[1:]:
        main(TRUTH_DIR / key, TRUTH_JSON / f"{key}.json")
