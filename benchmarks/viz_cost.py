# ruff: noqa: E501
"""What graph.html costs a build: time per analysis, time to render, bytes per part.

    python benchmarks/viz_cost.py REPO            # the graph already built in REPO/graphlore-out
    python benchmarks/viz_cost.py REPO --build    # build it first (native engine), timed apart
    python benchmarks/viz_cost.py REPO --json     # the numbers as JSON

The page is written after every build, so what it works out is paid on every
build. This runs the page's own steps in this process on one repository: the
analysis (`server._viz_analysis`, per section where the server times them),
`viz.page_data`, the JSON embedding and the write; then the size of the page by
top-level key and by key of `analysis`. Nothing is written but REPO's own
`graphlore-out/` (graph.html, and graph.json with `--build`).
"""
from __future__ import annotations

import argparse
import json
import sys
import time
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent


def measure(repo: Path, build: bool) -> dict:
    sys.path.insert(0, str(REPO_ROOT / "src"))
    from graphlore import server  # noqa: E402

    server.config.PROJECT_DIR = repo
    out: dict = {"repo": repo.name}
    gp = repo / server.config.OUT_DIR_NAME / "graph.json"
    if build:
        t = time.monotonic()
        # the engine alone: the page is timed below, step by step
        report = server.engine.build(repo, documents=True, commit="", timeout=3600, incremental=False)
        out["build_seconds"] = round(time.monotonic() - t, 2)
        if isinstance(report, str):
            raise SystemExit(report)
    if not gp.is_file():
        raise SystemExit(f"no graph at {gp}: pass --build")
    server._GRAPH_CACHE.clear()
    server._VIZ_ANALYSIS.clear()
    graph = json.loads(gp.read_text(encoding="utf-8"))
    nodes, edges = server._nodes_edges(graph)
    out["nodes"], out["edges"] = len(nodes), len(edges)

    t = time.monotonic()
    analysis, note = server._viz_analysis(gp)
    out["analysis_seconds"] = round(time.monotonic() - t, 2)
    out["analysis_note"] = note
    timings = getattr(server, "_VIZ_TIMINGS", None)
    if timings:
        out["section_seconds"] = {k: round(v, 3) for k, v in sorted(timings.items(), key=lambda kv: -kv[1])}

    names = server._read_labels(gp.parent)
    source = server._viz_source(repo, graph)
    t = time.monotonic()
    data = server.viz.page_data(graph, names, analysis, source)
    out["page_data_seconds"] = round(time.monotonic() - t, 2)
    t = time.monotonic()
    page = server.viz.render(graph, f"{repo.name} — graphlore", names, analysis, source)
    out["render_seconds"] = round(time.monotonic() - t, 2)
    out["page_bytes"] = len(page.encode("utf-8"))
    out["template_bytes"] = server.viz.TEMPLATE.stat().st_size

    def size(v: object) -> int:
        return len(json.dumps(v, ensure_ascii=False, separators=(",", ":")).encode("utf-8"))

    out["data_bytes"] = {k: size(v) for k, v in sorted(data.items(), key=lambda kv: -size(kv[1]))}
    if analysis:
        out["analysis_bytes"] = {k: size(v) for k, v in sorted(analysis.items(), key=lambda kv: -size(kv[1]))}
        out["analysis_notes"] = analysis.get("notes", [])
    return out


def show(r: dict) -> None:
    def kb(n: int) -> str:
        return f"{n / 1024:,.0f} KB"

    print(f"{r['repo']}: {r['nodes']:,} nodes, {r['edges']:,} edges")
    if "build_seconds" in r:
        print(f"  engine build      {r['build_seconds']:>8.2f} s")
    print(f"  analysis          {r['analysis_seconds']:>8.2f} s")
    for k, v in r.get("section_seconds", {}).items():
        print(f"    {k:<22}{v:>8.3f} s")
    print(f"  page_data         {r['page_data_seconds']:>8.2f} s")
    print(f"  render (all of it){r['render_seconds']:>8.2f} s")
    print(f"  page              {kb(r['page_bytes']):>10}  (template {kb(r['template_bytes'])})")
    for k, v in r["data_bytes"].items():
        print(f"    {k:<22}{kb(v):>10}")
    if "analysis_bytes" in r:
        print("  analysis, by key")
        for k, v in r["analysis_bytes"].items():
            print(f"    {k:<22}{kb(v):>10}")
    for n in r.get("analysis_notes", []):
        print(f"  note: {n}")


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    ap.add_argument("repos", nargs="+", type=Path)
    ap.add_argument("--build", action="store_true", help="build each graph first with the native engine")
    ap.add_argument("--json", action="store_true")
    args = ap.parse_args()
    results = [measure(r.resolve(), args.build) for r in args.repos]
    if args.json:
        print(json.dumps(results, indent=1))
    else:
        for r in results:
            show(r)


if __name__ == "__main__":
    main()
