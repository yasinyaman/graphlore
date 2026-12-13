#!/usr/bin/env python3
"""Dogfood: graphlore's working tree, asked about graphlore itself.

Every other benchmark runs graphlore on someone else's code. This one runs the
checkout's own graphlore (the package under src/, and the native engine built
from engine/ of the same checkout) on this repository, and asks it questions
whose answers the repository already states: AGENTS.md's layering (written
down as .graphlore-layers.json), where a named function lives, what reaches it,
which tests exercise it, what a natural-language question lands on. Each answer
is checked against that, timed, and measured in tokens, so a change that makes
graphlore worse at reading the code it is made of shows here first.

  python benchmarks/dogfood.py                  # update the graph (build it when missing), then ask
  python benchmarks/dogfood.py --no-build       # ask the graph that is there
  python benchmarks/dogfood.py --rebuild        # a full build first
  python benchmarks/dogfood.py --json OUT.json  # the results as JSON as well

It refuses to run on an engine that is not engine/'s: build it first with
`maturin develop -m engine/Cargo.toml --release` in the environment that runs
this script (or pass --any-engine to ask the installed one anyway, and say so).
Exits 1 when a check fails. It writes nothing but graphlore-out/ (gitignored).
"""
from __future__ import annotations

import argparse
import json
import re
import sys
import time
from collections.abc import Callable
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "src"))

from graphlore import config  # noqa: E402
from graphlore import graph as gl_graph  # noqa: E402
from graphlore import server as s  # noqa: E402


def _engine_problem() -> tuple[str, str | None]:
    """Which engine answers, and why it is not this checkout's (None when it is).

    The version alone cannot tell: the wheel on PyPI carries the same number as
    engine/Cargo.toml until the next release. What can is where it was installed
    from (``direct_url.json``: ``maturin develop`` and a local wheel name a path
    in this checkout, PyPI names none) and whether engine/src changed after."""
    from importlib import metadata

    try:
        dist = metadata.distribution("graphlore-engine")
    except metadata.PackageNotFoundError:
        return "no graphlore-engine", "graphlore-engine is not installed"
    note = f"graphlore-engine {dist.version}"
    origin = json.loads(dist.read_text("direct_url.json") or "{}").get("url", "")
    if str(ROOT) not in origin:
        return note + " (from PyPI)", "it was not built from this checkout's engine/"
    module = next((Path(str(dist.locate_file(f))) for f in dist.files or ()
                   if f.suffix in (".so", ".pyd")), None)
    newest = max((p.stat().st_mtime for p in (ROOT / "engine" / "src").rglob("*.rs")),
                 default=0.0)
    if module is not None and module.is_file() and module.stat().st_mtime < newest:
        return note + " (from engine/)", "engine/src changed after it was built"
    return note + " (from engine/)", None


def _files(payload: Any) -> set[str]:
    """Every source file a reply names, wherever in the payload it sits."""
    out: set[str] = set()

    def walk(x: Any) -> None:
        if isinstance(x, dict):
            for k, v in x.items():
                if k in ("file", "source_file", "path") and isinstance(v, str):
                    out.add(v.split(":")[0])
                walk(v)
        elif isinstance(x, list):
            for v in x:
                walk(v)
        elif isinstance(x, str):
            m = re.match(r"((?:src|tests|engine|benchmarks)/[\w./-]+\.\w+)(?::L?\d+)?$", x)
            if m:
                out.add(m.group(1))

    walk(payload)
    return out


def _check(name: str, call: Callable[[], str], expect: Callable[[dict], str | None]) -> dict:
    """Run one tool call, parse its JSON, and judge it: ``expect`` returns None
    when the answer is right, else what is wrong."""
    t0 = time.perf_counter()
    try:
        text = call()
        error = None
    except Exception as e:  # a tool that raises is a finding, not a crash of the run
        text, error = "", f"raised {type(e).__name__}: {e}"
    seconds = time.perf_counter() - t0
    row: dict[str, Any] = {"check": name, "seconds": round(seconds, 2),
                           "tokens": gl_graph._count_tokens(text)}
    if error is None:
        try:
            payload = json.loads(text)
        except json.JSONDecodeError:
            error = "the reply is not JSON"
        else:
            if isinstance(payload, dict) and payload.get("error"):
                error = f"tool error: {str(payload['error'])[:200]}"
            else:
                error = expect(payload)
    row["ok"] = error is None
    if error:
        row["problem"] = error
    return row


def _build(update: bool) -> dict:
    """graphlore_build of this repository. Its reply is text (the tool takes no
    as_json): it went well when it says no ERROR and graph.json is there."""
    graph = ROOT / config.OUT_DIR_NAME / "graph.json"
    t0 = time.perf_counter()
    text = s.graphlore_build(str(ROOT), update=update)
    row: dict[str, Any] = {"check": f"build ({'update' if update else 'full'})",
                           "seconds": round(time.perf_counter() - t0, 2),
                           "tokens": gl_graph._count_tokens(text)}
    row["ok"] = graph.is_file() and not text.lstrip().startswith("ERROR")
    if not row["ok"]:
        row["problem"] = text.strip().splitlines()[0][:200] if text.strip() else "no reply"
    return row


def _has(files: set[str], want: str) -> bool:
    return any(f == want or f.endswith("/" + want) for f in files)


def _expect_files(*want: str) -> Callable[[dict], str | None]:
    def judge(payload: dict) -> str | None:
        files = _files(payload)
        missing = [w for w in want if not _has(files, w)]
        return f"no {', '.join(missing)} in the answer" if missing else None
    return judge


def _expect_labels(*want: str) -> Callable[[dict], str | None]:
    """The rows name these nodes (a neighbor row carries a label, not a file)."""
    def judge(payload: dict) -> str | None:
        text = json.dumps(payload)
        missing = [w for w in want if json.dumps(w) not in text]
        return f"no {', '.join(missing)} in the answer" if missing else None
    return judge


def checks() -> list[tuple[str, Callable[[], str], Callable[[dict], str | None]]]:
    """The questions, each with the answer this repository states."""
    def overview(p: dict) -> str | None:
        return None if p.get("nodes") and p.get("edges") else "no nodes or edges"

    def fresh(p: dict) -> str | None:
        if "stale" not in p:
            return "no stale field"
        return f"stale: {p.get('reason')}" if p["stale"] else None

    # A judge reads the field it names and fails when the field is not there,
    # so a renamed field cannot pass the check by its absence.
    def no_violations(p: dict) -> str | None:
        if p.get("rules_source") != ".graphlore-layers.json" or not p.get("imports_checked"):
            return f"read {p.get('rules_source')!r}, {p.get('imports_checked')} import(s)"
        n = p.get("violation_count")
        return None if n == 0 else f"{n} import(s) cross AGENTS.md's layers"

    def no_runtime_cycles(p: dict) -> str | None:
        n = p.get("runtime_import_cycle_count")
        return None if n == 0 else f"{n} runtime import cycle(s)"

    return [
        ("overview", lambda: s.graphlore_overview(as_json=True), overview),
        ("freshness after the build", lambda: s.graphlore_freshness(as_json=True), fresh),
        ("layers: AGENTS.md's module order (.graphlore-layers.json)",
         lambda: s.graphlore_layers(as_json=True, limit=20), no_violations),
        ("cycles: no runtime import cycle in src/graphlore",
         lambda: s.graphlore_cycles(kind="imports", scope="src/graphlore", as_json=True),
         no_runtime_cycles),
        ("locate: the definition span of a node",
         lambda: s.graphlore_locate("find the source span of a definition at a file and line",
                                    as_json=True),
         _expect_files("src/graphlore/spans.py")),
        ("locate: the layer rule check",
         lambda: s.graphlore_locate("check imports against layer rules", as_json=True),
         _expect_files("src/graphlore/server.py")),
        ("impact: what reaches _resolve_in_project",
         lambda: s.graphlore_impact("_resolve_in_project", as_json=True),
         _expect_files("src/graphlore/server.py")),
        ("tests_for: _frame_repo_text",
         lambda: s.graphlore_tests_for("_frame_repo_text", as_json=True),
         _expect_files("tests/test_tools.py")),
        ("neighbors: the tools that call _load_graph",
         lambda: s.graphlore_neighbors("_load_graph", as_json=True),
         _expect_labels("graphlore_layers()", "graphlore_overview()")),
        ("fetch: graphlore_layers' source",
         lambda: s.graphlore_fetch(["graphlore_layers"], as_json=True),
         lambda p: None if "def graphlore_layers" in json.dumps(p) else "the source is not in it"),
        ("query: the incremental resolver (Rust)",
         lambda: s.graphlore_query("incremental resolution trace reuse", as_json=True),
         _expect_files("engine/src/resolve/trace.rs")),
    ]


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--no-build", action="store_true", help="ask the graph that is there")
    ap.add_argument("--rebuild", action="store_true", help="a full build first, not an update")
    ap.add_argument("--any-engine", action="store_true",
                    help="run on an engine that is not engine/'s version (said in the output)")
    ap.add_argument("--json", metavar="PATH", help="write the results here as well")
    args = ap.parse_args()

    engine_note, engine_problem = _engine_problem()
    if engine_problem and not args.any_engine:
        print(f"{engine_note}: {engine_problem}. Build it first:\n"
              "  maturin develop -m engine/Cargo.toml --release\n"
              "or pass --any-engine.", file=sys.stderr)
        return 2
    if engine_problem:
        engine_note += f", {engine_problem}"
    imported = Path(s.__file__).resolve()
    if ROOT / "src" not in imported.parents:
        print(f"graphlore was imported from {imported}, not this checkout", file=sys.stderr)
        return 2

    config.PROJECT_DIR = ROOT
    rows: list[dict] = []
    if not args.no_build:
        has_graph = (ROOT / config.OUT_DIR_NAME / "graph.json").is_file()
        update = has_graph and not args.rebuild
        rows.append(_build(update))
        if not rows[-1]["ok"]:
            return _report(rows, engine_note, args.json)
    for name, call, expect in checks():
        rows.append(_check(name, call, expect))
    return _report(rows, engine_note, args.json)


def _report(rows: list[dict], engine_note: str, json_path: str | None) -> int:
    print(f"graphlore {s.__version__} from src/, {engine_note}\n")
    width = max(len(r["check"]) for r in rows)
    for r in rows:
        mark = "ok  " if r["ok"] else "FAIL"
        line = f"{mark} {r['check']:<{width}}  {r['seconds']:>7.2f}s  {r['tokens']:>6} tok"
        print(line + (f"  {r['problem']}" if not r["ok"] else ""))
    failed = [r for r in rows if not r["ok"]]
    print(f"\n{len(rows) - len(failed)}/{len(rows)} ok")
    if json_path:
        result = {"graphlore": s.__version__, "engine": engine_note, "checks": rows}
        Path(json_path).write_text(json.dumps(result, indent=1) + "\n", encoding="utf-8")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
