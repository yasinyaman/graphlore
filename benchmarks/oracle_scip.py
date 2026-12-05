# ruff: noqa: E501
"""The native engine's edges against a SCIP index of the same repository.

A SCIP index (``scip-python``, ``scip-typescript``, ``scip-java``,
``rust-analyzer scip``, ``scip-go``, ``scip-dotnet``, …) records, for every
occurrence of a name, the symbol a compiler-grade indexer binds it to and
where that symbol is defined. This script reads one with graphlore's own
reader (``src/graphlore/scip.py``), builds the native graph of the repository
and compares as ``oracle_typescript.py`` does: an edge whose site the index has
an answer for, does it go to the definition the index names; and a use the
index binds to a definition the graph has, is there an edge.

It is the whole-repository oracle for the languages with no compiler oracle
of their own here (Python, JavaScript / TypeScript), and a second opinion for
the others.

    npx @sourcegraph/scip-python index REPO --project-name x --output REPO/index.scip
    python benchmarks/oracle_scip.py REPO                 # reads REPO/index.scip
    python benchmarks/oracle_scip.py REPO --index other.scip --samples 20 --json out.json
    python benchmarks/oracle_scip.py --dump PROJECT       # scip-python's bindings, one line each (verify_cases.py --binding)
"""
from __future__ import annotations

import argparse
import ast
import sys
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "src"))
import oracle_typescript as oracle  # noqa: E402

from graphlore import scip  # noqa: E402

# what the graph is built from besides the documents the index has
MANIFESTS = ("pyproject.toml", "setup.py", "setup.cfg", "package.json", "tsconfig.json",
             "go.mod", "Cargo.toml", "pom.xml", "build.gradle", "build.gradle.kts")


def import_lines(root: Path, files: set[str]) -> dict[str, set[int]]:
    """The lines of each Python file's import statements: a name written there
    binds an import, which `compare` (calls, references, reads) does not
    judge. scip-python marks it a read, not an import."""
    out: dict[str, set[int]] = {}
    for rel in files:
        if not rel.endswith(".py"):
            continue
        try:
            tree = ast.parse((root / rel).read_text(encoding="utf-8", errors="replace"))
        except (OSError, SyntaxError, ValueError):
            continue
        lines: set[int] = set()
        for n in ast.walk(tree):
            if isinstance(n, (ast.Import, ast.ImportFrom)):
                lines.update(range(n.lineno, (n.end_lineno or n.lineno) + 1))
        out[rel] = lines
    return out


def uses_of(index: scip.Index, imports: dict[str, set[int]] | None = None) -> list[dict[str, Any]]:
    """The index's occurrences in the shape `oracle.compare` reads."""
    uses = []
    imports = imports or {}
    for o in index.refs:
        if o.roles & scip.IMPORT or o.line in imports.get(o.file, ()):
            continue
        name = scip.bare_name(o.symbol)
        if not name:
            continue
        decls = index.defs_of(o.symbol)
        # `new X(…)`: the graph writes a construction as a call of the class
        # as well as of its constructor, so the class answers a use the index
        # binds to the constructor
        built = scip.constructed_type(o.symbol)
        if decls and built:
            decls = decls + [d for d in index.defs_of(built) if d not in decls]
        # (one the compiler writes under a type of the project: no answer)
        if not decls and index.synthetic(o.symbol):
            continue
        uses.append({"file": o.file, "line": o.line, "expr": name, "symbol": o.symbol,
                     "decls": decls, "lib": not decls, "alias": False,
                     "declares": bool(o.roles & scip.DEFINITION)})
    return uses


def judge(root: Path, index_path: Path) -> dict[str, Any] | None:
    index = scip.Index()
    scip.read_index(index_path.read_bytes(), root, index, index_path.name)
    if index.errors:
        print("\n".join(index.errors), file=sys.stderr)
    documents = {o.file for o in index.refs} | {f for f, _ in index.defs.values()}
    files: dict[str, list[str]] = {}
    for rel in sorted(documents):
        p = root / rel
        if p.is_file():
            files[rel] = p.read_text(encoding="utf-8", errors="replace").split("\n")
    for p in sorted(root.rglob("*")):
        rel = p.relative_to(root).as_posix()
        if p.name in MANIFESTS and p.is_file() and "/." not in "/" + rel and "node_modules" not in rel:
            files.setdefault(rel, p.read_text(encoding="utf-8", errors="replace").split("\n"))
    print(f"{root.name}: {index.documents} documents ({', '.join(index.tools) or 'unknown indexer'}), "
          f"{len(index.refs)} uses, {index.mismatched} left out (the source does not write "
          "their symbol's name there)", file=sys.stderr)
    result = oracle.compare(root.name, files, uses_of(index, import_lines(root, set(files))),
                            slack=(-3, 3))
    if result:
        for row in result["wrong"] + result["missed"]:
            row["case"] = f"{root.name}/{row['file']}"
    return result


def dump(root: Path) -> int:
    """Each use scip-python (or, for a TypeScript project, scip-typescript)
    binds to a definition of the project, one JSON line in `oracle_go.py`'s
    shape (`file`, `line`, `expr`, `to_file`, `to_line`): what
    `verify_cases.py --binding` reads. The index is written to a temporary
    directory, never into the project."""
    import json
    import subprocess
    import tempfile
    typescript = any(p.suffix in (".ts", ".tsx") for p in root.rglob("*")
                     if "node_modules" not in p.parts)
    with tempfile.TemporaryDirectory() as tmp:
        out = Path(tmp) / "index.scip"
        if typescript:
            # (no tsconfig.json of its own: scip-typescript infers one)
            cmd = ["scip-typescript", "index", "--cwd", str(root), "--output", str(out)]
            if not (root / "tsconfig.json").exists():
                cmd.append("--infer-tsconfig")
        else:
            cmd = ["scip-python", "index", ".", "--project-name", "case",
                   "--project-version", "0", "--output", str(out), "--quiet"]
        done = subprocess.run(cmd, cwd=root, capture_output=True, text=True)
        if not out.is_file():
            print(done.stdout[-300:] + done.stderr[-300:], file=sys.stderr)
            return 1
        index = scip.Index()
        scip.read_index(out.read_bytes(), root, index, out.name)
    files = {o.file for o in index.refs}
    for u in uses_of(index, import_lines(root, files)):
        if u["declares"]:
            continue
        for to_file, to_line in u["decls"]:
            print(json.dumps({"file": u["file"], "line": u["line"], "expr": u["expr"],
                              "to_file": to_file, "to_line": to_line}))
    return 0


def main() -> int:
    if sys.argv[1:2] == ["--dump"] and len(sys.argv) == 3:
        return dump(Path(sys.argv[2]).resolve())
    ap = argparse.ArgumentParser(description=(__doc__ or "").split("\n\n")[0])
    ap.add_argument("repos", nargs="+", help="repositories, each with its SCIP index")
    ap.add_argument("--index", help="the index file (default: REPO/index.scip); one repository only")
    ap.add_argument("--samples", type=int, default=6)
    ap.add_argument("--json", help="write every wrong and missed row here")
    args = ap.parse_args()
    if args.index and len(args.repos) > 1:
        ap.error("--index names the index of one repository")
    results = []
    for repo in args.repos:
        root = Path(repo).resolve()
        path = Path(args.index).resolve() if args.index else root / scip.DEFAULT_NAME
        if not path.is_file():
            print(f"{root.name}: no index at {path}", file=sys.stderr)
            continue
        r = judge(root, path)
        if r:
            results.append(r)
    oracle.report(results, len(args.repos), args.samples, args.json)
    return 0


if __name__ == "__main__":
    sys.exit(main())
