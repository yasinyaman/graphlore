"""graphlore's native engine, the extractor that builds the graph.

The native engine is the ``graphlore-engine`` distribution (import name
``graphlore_engine``), a dependency of graphlore written in Rust with its
tree-sitter grammars compiled in (prebuilt wheels): it extracts definitions with
their real spans, containment, document headings, the imports, calls, bases and
type references it resolves from the source, and communities by its own
weighting; ``update=True`` parses only the files that changed.
``GRAPHLORE_ENGINE`` is read at call time: ``auto`` (the default) and ``native``
both mean the native engine. ``graphify``, the external CLI that built the graph
before 0.9.0, is refused.

Nothing here imports ``graphlore_engine`` at module import: ``available`` asks
``importlib`` whether it exists, builds run it in a child process, and
``file_spans`` imports it on first use.
"""

from __future__ import annotations

import importlib.util
import json
import subprocess
import sys
from pathlib import Path
from typing import Any

from . import config

ENGINES = ("native", "auto")
DEFAULT_ENGINE = "auto"
# graph.json schema versions of the native engine this graphlore reads.
SUPPORTED_SCHEMAS = frozenset({1, 2, 3, 4, 5, 6, 7, 8})
INSTALL_HINT = (
    "graphlore-engine is a dependency of graphlore: reinstall graphlore, or "
    "pip install graphlore-engine (from a checkout of graphlore: pip install maturin "
    "&& maturin develop -m engine/Cargo.toml --release)."
)
# What a native graph does not have yet; said after every native build so an
# empty answer is not mistaken for a codebase without structure.
NATIVE_GAPS = (
    "Built by graphlore's native engine: this graph has files, definitions with "
    "their spans, containment, document headings and the code they name, the "
    "imports, calls, bases and type references it could resolve from the source, "
    "and communities by its own "
    "weighting (edge kind, confidence and directory). "
    "update=True parses only the files that changed."
)
# The same for a graph written before the engine detected communities.
NATIVE_GAPS_NO_COMMUNITIES = (
    "Built by graphlore's native engine: this graph has files, definitions with "
    "their spans, containment, document headings and the imports, calls, bases and "
    "type references it could resolve from the source, but no communities, and "
    "update=True rebuilds the whole graph. A current graphlore-engine detects them."
)


def requested() -> str:
    """``GRAPHLORE_ENGINE``, lower-cased; the default when unset. Read per call."""
    return (config.env("ENGINE", "") or "").strip().lower() or DEFAULT_ENGINE


def available() -> bool:
    """Whether ``graphlore_engine`` is importable, without importing it."""
    try:
        return importlib.util.find_spec("graphlore_engine") is not None
    except (ImportError, ValueError):
        return False


def refusal(*, requested: str, native_found: bool) -> str:
    """Why a build cannot run, as an ``ERROR`` message; "" when it can.

    ``requested`` is ``GRAPHLORE_ENGINE`` (``requested()``), ``native_found``
    whether the engine is installed (``available()``).
    """
    if requested == "graphify":
        return (
            "ERROR: GRAPHLORE_ENGINE=graphify: the graphify CLI was removed as "
            "graphlore's extractor in 0.9.0; graphlore's native engine builds the graph. "
            "Unset GRAPHLORE_ENGINE (or set it to native)."
        )
    if requested not in ENGINES:
        return (
            f"ERROR: GRAPHLORE_ENGINE={requested!r} is not an engine "
            f"({', '.join(ENGINES)}). Unset it for the default (auto)."
        )
    if not native_found:
        return (
            "ERROR: graphlore's native engine (graphlore_engine) is not installed, "
            f"and it is what builds the graph. {INSTALL_HINT}"
        )
    return ""


# What GRAPHLORE_COMMUNITY_RESOLUTION takes: the engine's `RESOLUTION_RANGE`.
RESOLUTION_RANGE = (0.1, 10.0)
RESOLUTION_ENGINE = "0.5.87"


def resolution() -> float | str | None:
    """``GRAPHLORE_COMMUNITY_RESOLUTION``, read at call time: Leiden's resolution
    for the communities (above 1 more, smaller ones), ``None`` when unset (the
    engine keeps the previous graph's, else 1), or an ``ERROR`` string."""
    raw = (config.env("COMMUNITY_RESOLUTION") or "").strip()
    if not raw:
        return None
    lo, hi = RESOLUTION_RANGE
    try:
        value = float(raw)
    except ValueError:
        value = float("nan")
    if not lo <= value <= hi:
        return (f"ERROR: GRAPHLORE_COMMUNITY_RESOLUTION={raw!r}: the community resolution "
                f"is a number from {lo:g} to {hi:g} (above 1, more and smaller communities; "
                "below 1, fewer and larger ones).")
    return value


def _resolution_args() -> list[str] | str:
    r = resolution()
    if isinstance(r, str):
        return r
    return [] if r is None else ["--resolution", repr(r)]


def _failed(proc: subprocess.CompletedProcess[str]) -> str:
    detail = (proc.stderr or proc.stdout or "").strip()
    if "unrecognized arguments" in detail and "--resolution" in detail:
        return (f"ERROR: GRAPHLORE_COMMUNITY_RESOLUTION needs graphlore-engine "
                f"{RESOLUTION_ENGINE} or later: unset it, or upgrade the engine. {INSTALL_HINT}")
    if detail.startswith("ERROR"):
        return detail
    if proc.returncode in (-9, 137) and not detail:  # SIGKILL, as a signal or a shell's 128+9
        return _KILLED.format(code=proc.returncode)
    return f"ERROR (native engine, exit {proc.returncode}):\n{detail}"


# A build killed with no word of its own: on Linux that is almost always the
# kernel's out-of-memory killer (or a container's memory limit).
_KILLED = (
    "ERROR: the native engine was killed (exit {code}) before it could say why, "
    "most likely for running out of memory. A build resolves on several threads, "
    "each with its own index of the project: GRAPHLORE_RESOLVE_THREADS=1 resolves on "
    "one and needs the least memory. docs/native-engine.md, \"Build time\", "
    "has what a large repository takes."
)


def build(
    target: Path,
    *,
    documents: bool = True,
    commit: str | None = None,
    timeout: int = 600,
    incremental: bool = False,
) -> dict[str, Any] | str:
    """Build ``target``'s graph with the native engine, in a child process.

    Writes ``target/<out dir>/graph.json`` and returns the engine's report, or an
    ``ERROR`` string. A child process, so that a crash in a grammar cannot take
    the server down and the timeout is a real one.
    """
    out = target / config.OUT_DIR_NAME / "graph.json"
    argv = [
        sys.executable, "-m", "graphlore_engine", "build", str(target),
        "--out", str(out), "--out-dir-name", config.OUT_DIR_NAME,
    ]
    if commit:
        argv += ["--commit", commit]
    if not documents:
        argv.append("--no-docs")
    if incremental:
        argv.append("--incremental")
    if (config.env("VENDOR") or "").strip().lower() in ("1", "true", "yes"):
        argv.append("--vendor")
    extra = _resolution_args()
    if isinstance(extra, str):
        return extra
    argv += extra
    try:
        proc = subprocess.run(
            argv, capture_output=True, text=True, encoding="utf-8", errors="replace",
            timeout=timeout,
        )
    except subprocess.TimeoutExpired:
        return f"ERROR: the native engine did not finish within {timeout}s (GRAPHLORE_TIMEOUT)."
    except OSError as e:
        return f"ERROR: failed to run the native engine: {e}"
    if proc.returncode != 0:
        return _failed(proc)
    try:
        report = json.loads(proc.stdout)
    except ValueError:
        return f"ERROR: the native engine's report is not JSON:\n{proc.stdout[:500]}"
    if not isinstance(report, dict):
        return "ERROR: the native engine's report is not a JSON object."
    if report.get("schema_version") not in SUPPORTED_SCHEMAS:
        return (
            f"ERROR: the native engine writes graph schema {report.get('schema_version')}, "
            f"which this graphlore does not read (it reads {sorted(SUPPORTED_SCHEMAS)}). "
            "Install a matching graphlore-engine."
        )
    return report


def cluster(graph: Path, *, timeout: int = 600) -> dict[str, Any] | str:
    """Detect the communities of the native graph at ``graph`` again, in a child
    process, with ``GRAPHLORE_COMMUNITY_RESOLUTION`` when it is set; returns the
    engine's community report or an ``ERROR`` string."""
    extra = _resolution_args()
    if isinstance(extra, str):
        return extra
    argv = [sys.executable, "-m", "graphlore_engine", "cluster", str(graph), *extra]
    try:
        proc = subprocess.run(
            argv, capture_output=True, text=True, encoding="utf-8", errors="replace",
            timeout=timeout,
        )
    except subprocess.TimeoutExpired:
        return f"ERROR: the native engine did not finish within {timeout}s (GRAPHLORE_TIMEOUT)."
    except OSError as e:
        return f"ERROR: failed to run the native engine: {e}"
    if proc.returncode != 0:
        return _failed(proc)
    try:
        report = json.loads(proc.stdout)
    except ValueError:
        return f"ERROR: the native engine's report is not JSON:\n{proc.stdout[:500]}"
    if not isinstance(report, dict):
        return "ERROR: the native engine's report is not a JSON object."
    return report


def render_communities(c: dict[str, Any]) -> str:
    """One line on the communities a native build or re-cluster found."""
    line = (
        f"communities: {c.get('count', 0)} (largest {c.get('largest', 0)} nodes, "
        f"modularity {c.get('modularity', 0)})"
    )
    r = c.get("resolution")
    if isinstance(r, (int, float)) and r != 1.0:
        line += f", resolution {r:g}"
        if resolution() is None:
            line += " (the previous graph's; GRAPHLORE_COMMUNITY_RESOLUTION changes it)"
    if c.get("kept_ids"):
        line += f", {c['kept_ids']} kept their id from the previous graph"
    if c.get("renamed_labels"):
        line += (
            f"; {_plural(c['renamed_labels'], 'saved name')} dropped from "
            ".graphlore_labels.json because its community changed beyond recognition"
        )
    return line


def _plural(n: int, word: str) -> str:
    return f"{n} {word}" + ("" if n == 1 else "s")


def render_report(report: dict[str, Any], verbose: bool = False, update: bool = False) -> str:
    """The build reply: counts first, then everything that was left out."""
    langs: dict[str, dict[str, int]] = report.get("languages") or {}
    secs = (report.get("elapsed_ms") or 0) / 1000
    head = (
        f"native engine {report.get('engine_version', '?')}: "
        f"{report.get('nodes', 0)} nodes, {report.get('edges', 0)} edges from "
        f"{_plural(report.get('files', 0), 'source file')} "
        f"({_plural(len(langs), 'language')}) and "
        f"{_plural(report.get('documents', 0), 'document')} in {secs:.1f}s"
    )
    lines = [head]
    if langs:
        rows = [
            f"{name} {_plural(s.get('files', 0), 'file')}, "
            f"{_plural(s.get('definitions', 0), 'definition')}"
            for name, s in sorted(langs.items(), key=lambda kv: -kv[1].get("files", 0))
        ]
        lines.append("  " + " · ".join(rows if verbose else rows[:8])
                     + ("" if verbose or len(rows) <= 8 else f" · +{len(rows) - 8} more"))
    resolution: dict[str, dict[str, Any]] = report.get("resolution") or {}
    if resolution:
        rows = []
        for fam, r in sorted(resolution.items()):
            edges = sum((r.get("edges") or {}).values())
            if not edges and not r.get("unresolved"):
                continue
            bit = f"{fam} {_plural(edges, 'edge')}"
            if r.get("inferred"):
                bit += f" ({r['inferred']} inferred)"
            if r.get("unresolved"):
                bit += f", {r['unresolved']} unresolved"
            rows.append(bit)
        if rows:
            lines.append("  resolved: " + " · ".join(rows if verbose else rows[:8])
                         + ("" if verbose or len(rows) <= 8 else f" · +{len(rows) - 8} more"))
            if any(r.get("unresolved") for r in resolution.values()):
                # (the count was read as a number of defects: it is mostly the
                # standard library's and the dependencies' names)
                lines.append("    unresolved: a call or a type name that no definition of the "
                             "project answers; most are a library's or a builtin's")
    if report.get("documents"):
        line = f"  documents: {_plural(report.get('headings', 0), 'heading')}"
        if "doc_links" in report:
            line += (f", {_plural(report['doc_links'], 'link')} to the definition a name "
                     "of code in them means")
        lines.append(line)
    inc = report.get("incremental")
    if isinstance(inc, dict) and inc.get("cache"):
        line = (f"  update: {_plural(inc.get('parsed', 0), 'file')} parsed, "
                f"{inc.get('reused', 0)} unchanged reused from the cache")
        if inc.get("removed"):
            line += f", {inc['removed']} gone since the last build"
        lines.append(line)
    elif isinstance(inc, dict) and update:
        lines.append("  update: no cache from this engine version and options, "
                     "so every file was parsed")
    state = report.get("state")
    if isinstance(state, dict) and (state.get("reads") or state.get("writes")):
        line = (f"  shared state: {_plural(state.get('state_nodes', 0), 'variable/field')}, "
                f"{state.get('reads', 0)} reads, {state.get('writes', 0)} writes")
        res = state.get("resources") or {}
        if res:
            line += "; resources: " + ", ".join(f"{k} {v}" for k, v in sorted(res.items()))
        if state.get("single_touch"):
            line += f" ({state['single_touch']} more touched in one place only, not shown)"
        lines.append(line)
    coupling = report.get("coupling")
    if isinstance(coupling, dict) and coupling.get("pairs"):
        line = (f"  implicit coupling: {_plural(coupling['pairs'], 'pair')} of definitions "
                f"share state, {coupling.get('hidden', 0)} with no call path between them")
        if coupling.get("hidden_without_edge"):
            line += (f" ({coupling['hidden_without_edge']} of them past the limit of "
                     "couples_with edges per state node: listed on the node only)")
        lines.append(line)
    communities = report.get("communities")
    if isinstance(communities, dict) and communities.get("count"):
        lines.append("  " + render_communities(communities))
    errors = {k: v for k, v in langs.items() if v.get("parse_errors")}
    if errors:
        rows = []
        for lang, stats in sorted(errors.items()):
            row = f"{lang} {_plural(stats['parse_errors'], 'file')} with error regions"
            missing = stats.get("not_recovered", 0)
            if missing:
                row += (f"; {_plural(missing, 'definition')} not recovered in "
                        f"{_plural(stats.get('not_recovered_files', 0), 'file')}")
            elif lang == "c" and "not_recovered" in stats:
                row += "; no unrecovered definitions detected"
            rows.append(row)
        lines.append("  parse errors: " + ", ".join(rows))
    gaps = report.get("not_recovered") or []
    if verbose:
        for d in gaps:
            lines.append(f"  not recovered: {d.get('language', '?')} "
                         f"{d.get('path', '?')}:{d.get('line', '?')} {d.get('name', '?')}")
    not_read = report.get("not_read") or {}
    if not_read:
        lines.append(
            "  not read (no module for these source files): "
            + ", ".join(f"{ext} {n}" for ext, n in sorted(not_read.items()))
        )
    for key, what in (
        ("too_large", f"skipped as larger than {(report.get('max_file_bytes') or 0) // 1024} KB"),
        ("timed_out", "parse timed out"),
        ("unreadable", "could not be read"),
    ):
        count = report.get(f"{key}_count") or 0
        if count:
            sample = report.get(key) or []
            shown = sample if verbose else sample[:3]
            more = f", +{count - len(shown)} more" if count > len(shown) else ""
            lines.append(f"  {what}: {_plural(count, 'file')} ({', '.join(shown)}{more})")
    vendored = report.get("vendored_skipped") or []
    if vendored:
        dirs = vendored if verbose else vendored[:3]
        more = f", +{len(vendored) - len(dirs)} more" if len(vendored) > len(dirs) else ""
        count = _plural(report.get("vendored_skipped_count", 0), "source file")
        lines.append(f"  Go vendor/ left out: {count} in {', '.join(dirs)}{more} "
                     "(GRAPHLORE_VENDOR=1 reads them)")
    hidden = report.get("hidden_skipped") or []
    if hidden:
        shown = hidden if verbose else hidden[:3]
        count = report.get("hidden_skipped_count") or len(hidden)
        more = f", +{count - len(shown)} more" if count > len(shown) else ""
        lines.append(f"  not read, under a hidden path: {_plural(count, 'tracked file')} "
                     f"({', '.join(shown)}{more})")
    if report.get("non_utf8_paths"):
        skipped = _plural(report["non_utf8_paths"], "file")
        lines.append(f"  skipped {skipped} whose name is not UTF-8")
    phases = report.get("phases_ms")
    if verbose and isinstance(phases, dict) and phases:
        lines.append("  time per phase: " + ", ".join(f"{k} {v} ms" for k, v in phases.items()))
    raw = report.get("memory_mb")
    # (VmRSS and VmHWM after each phase, in MB; only Linux reports them)
    memory: dict[str, tuple[int, int]] = {
        str(k): (m[0], m[1]) for k, m in (raw.items() if isinstance(raw, dict) else ())
        if isinstance(m, list | tuple) and len(m) == 2}
    if memory:
        lines.append(f"  peak memory: {max(p for _, p in memory.values())} MB")
        if verbose:
            order = list(phases) if isinstance(phases, dict) else []
            by_phase = sorted(memory.items(), key=lambda kv: (
                order.index(kv[0]) if kv[0] in order else len(order), kv[0]))
            lines.append("  memory after each phase (resident / peak MB): "
                         + ", ".join(f"{k} {r} / {p}" for k, (r, p) in by_phase))
    wanted, workers = report.get("resolve_workers_wanted"), report.get("resolve_workers")
    if isinstance(wanted, int) and isinstance(workers, int):
        lines.append(f"  resolved with {_plural(workers, 'worker')} of {wanted}: the memory left "
                     "held no more (GRAPHLORE_RESOLVE_THREADS sets the number)")
    elif verbose and isinstance(workers, int) and workers:
        lines.append(f"  resolved with {_plural(workers, 'worker')}")
    if verbose and report.get("id_collisions"):
        lines.append(f"  {report['id_collisions']} node id(s) suffixed _2, _3… to stay unique")
    has = isinstance(communities, dict) and bool(communities.get("count"))
    lines.append(NATIVE_GAPS if has or not report.get("nodes") else NATIVE_GAPS_NO_COMMUNITIES)
    return "\n".join(lines)


def load_json(path: Path) -> Any | None:
    """A JSON file read by the native engine straight into Python objects, or
    None when the engine is not installed, predates it (0.5.86) or cannot read
    the file, which the caller then reads itself.

    ``json.loads(path.read_text())`` holds the whole file as one string first:
    a single character outside ASCII makes CPython store every character of it
    in four bytes, so a 1.4 GB graph.json peaked at 8.2 GB while loading, where
    this reads it a piece at a time and makes one object of a string met again
    (1.35 GB at the peak, 1.28 GB held after, against 2.9). The objects are the ones
    ``json.loads`` gives, keys in file order and the last of a repeated key
    kept; an integer beyond 64 bits reads as a float, which no graph holds."""
    try:
        import graphlore_engine
    except ImportError:
        return None
    read = getattr(graphlore_engine, "load_json", None)
    if read is None:
        return None
    try:
        return read(str(path))
    except Exception:  # noqa: BLE001 - the caller's own read says what is wrong
        return None


def body_fingerprints(src: bytes, rel: str) -> dict[int, tuple[str, int]] | None:
    """The native engine's ``{def line: (digest, body lines)}`` of one file's
    function bodies, the ones a graph's file hub lists under ``bodies``; None
    when the engine is not installed, has no ``body_fingerprints`` or cannot
    read it."""
    try:
        import graphlore_engine
    except ImportError:
        return None
    read = getattr(graphlore_engine, "body_fingerprints", None)
    if read is None:
        return None
    try:
        return {int(line): (str(digest), int(lines)) for line, digest, lines in read(src, rel)}
    except Exception:  # noqa: BLE001 - a backend that fails reads as "not read"
        return None


# per name, (index into the paths, count) of each file that mentions it
MentionTally = list[tuple[str, list[tuple[int, int]]]]


def count_mentions(
    paths: list[str], names: set[str], max_files: int,
) -> tuple[MentionTally, MentionTally, int, bool] | None:
    """The native engine's ``review._count_mentions`` of the files of ``paths``,
    read in parallel: (identifiers, those written after a dot, files read,
    stopped at ``max_files``). None when the engine is not installed, has no
    ``count_mentions`` or fails."""
    try:
        import graphlore_engine
    except ImportError:
        return None
    count = getattr(graphlore_engine, "count_mentions", None)
    if count is None:
        return None
    try:
        return count(paths, sorted(names), max_files)  # type: ignore[no-any-return]
    except Exception:  # noqa: BLE001 - a backend that fails reads as "not read"
        return None


def file_spans(src: bytes, rel: str) -> list[tuple[int, int, int, str]] | None:
    """The native engine's ``(region_start, end_line, def_line, qualname)`` spans
    of one file, or None when the engine is not installed or cannot read it."""
    try:
        import graphlore_engine
    except ImportError:
        return None
    # `definition_spans` (engine 0.5.80) is the same answer without reading the
    # rest of the file's facts, about five times faster
    read = getattr(graphlore_engine, "definition_spans", None) or graphlore_engine.file_spans
    try:
        return [tuple(s) for s in read(src, rel)]  # type: ignore[misc]
    except Exception:  # noqa: BLE001 - a span backend that fails reads as "no spans"
        return None
