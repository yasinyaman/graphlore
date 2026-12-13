"""`graphlore check`: the repository's own quality gate for CI.

``graphlore review`` gates the lines a pull request changes; this gates the
whole repository, read the way ``graphlore report`` reads it: the same tools,
the same kinds of finding (``audit_report.RULES``), every row of each. A kind
named in ``--fail-on`` fails the step when it is found; with a baseline
(``.graphlore-baseline.json``) only a finding the baseline does not hold does,
so a codebase with a history of import cycles can still stop a new one.

A finding is named by what it is, never by a line number (``audit_report.
finding_rows``'s ``key``: the files of a cycle, a definition's file and name,
a route), so an edit that moves code keeps it the same finding. The baseline
holds those keys, sorted, and nothing that changes from run to run.

What cannot be checked is said, never passed: a kind named in ``--fail-on``
that the project gives no way to check (layer rules with no
``.graphlore-layers.json``, what changes together with a history too short to
tell) is exit 2; reached through a severity, it is listed as not checked.

Outputs: text, JSON (``SCHEMA``), SARIF 2.1.0 (GitHub code scanning reads it)
and GitLab's Code Quality report. Deterministic, offline, no model. Like
``audit_report`` it sits on top of the stack.
"""

from __future__ import annotations

import hashlib
import json
import re
from pathlib import Path
from typing import Any

from . import audit_report, config
from . import server as srv
from .audit_report import RULES, SEVERITIES, ReportError

SCHEMA = 1
FORMATS = ("text", "json", "sarif", "codequality")
BASELINE = config.BASELINE_FILE
DEFAULT_FAIL_ON = "high"
_RULE = {r.kind: r for r in RULES}
# a report's level / severity for each of the register's
_SARIF_LEVEL = {"high": "error", "medium": "warning", "low": "note"}
_CODEQUALITY = {"high": "critical", "medium": "major", "low": "minor"}
_DOCS = "https://yasinyaman.github.io/graphlore/docs/check.html"
# rows of new findings the text output prints for each kind; the JSON has all
_TEXT_ROWS = 20


class CheckError(Exception):
    """A check that cannot be made here. The message says what to do."""


def parse_fail_on(spec: str) -> tuple[list[str], set[str]]:
    """``--fail-on`` as (kinds, the kinds named by name rather than by severity).

    Kinds are ``RULES``' kinds; ``high``, ``medium``, ``low`` stand for every
    kind of that severity, ``all`` for every kind, ``none`` for none (report
    only)."""
    kinds: list[str] = []
    named: set[str] = set()
    for word in (w.strip() for w in spec.split(",")):
        if not word or word == "none":
            continue
        if word == "all":
            picked = [r.kind for r in RULES]
        elif word in SEVERITIES:
            picked = [r.kind for r in RULES if r.severity == word]
        elif word in _RULE:
            picked = [word]
            named.add(word)
        else:
            raise CheckError(
                f"unknown --fail-on value {word!r}: use high, medium, low, all, none or "
                f"a kind ({', '.join(r.kind for r in RULES)})")
        kinds += [k for k in picked if k not in kinds]
    return kinds, named


def fingerprint(kind: str, key: list[str]) -> str:
    """A finding's stable id: its kind and key, hashed (no line number in it)."""
    return hashlib.sha256(json.dumps([kind, *key]).encode("utf-8")).hexdigest()[:32]


def _key_text(key: list[str]) -> str:
    return " | ".join(key)


def read_baseline(path: Path) -> dict[str, set[str]] | None:
    """The baseline's keys by kind, or None when there is no file."""
    if not path.is_file():
        return None
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as e:
        raise CheckError(f"{path} is not a baseline graphlore can read: {e}") from e
    if not isinstance(data, dict) or data.get("schema") != SCHEMA:
        raise CheckError(f"{path} is not a graphlore baseline of schema {SCHEMA}: write it "
                         "again with `graphlore check --update-baseline`")
    found = data.get("findings")
    if not isinstance(found, dict):
        raise CheckError(f"{path} holds no `findings`")
    return {str(k): {str(x) for x in v} for k, v in found.items() if isinstance(v, list)}


def render_baseline(findings: dict[str, list[dict[str, Any]]]) -> str:
    """The baseline file: every finding's key by kind, sorted; nothing else
    that changes between runs."""
    out = {"schema": SCHEMA,
           "about": "graphlore check: findings already known; only one missing here fails "
                    "the gate. Written by `graphlore check --update-baseline`.",
           "findings": {kind: sorted({_key_text(f["key"]) for f in rows})
                        for kind, rows in sorted(findings.items()) if rows}}
    return json.dumps(out, indent=2, ensure_ascii=False) + "\n"


def _placed(rows: list[dict[str, Any]], where: dict[str, tuple[str, int]]
            ) -> list[dict[str, Any]]:
    """Each row with a file and a line: its own, or its node's in the graph."""
    out = []
    for x in rows:
        file, line = x["file"], x["line"]
        if not file and x["node"] in where:
            file, line = where[x["node"]]
        out.append({**x, "file": file, "line": line})
    return out


def _node_places(graph: dict) -> dict[str, tuple[str, int]]:
    """Display label -> (file, line), for findings named by a definition."""
    nodes, _edges = srv._nodes_edges(graph)
    labels = srv._display_labels(nodes)
    out: dict[str, tuple[str, int]] = {}
    for n in nodes:
        nid = str(srv._node_id(n))
        name = labels.name(nid, nid) or nid
        file = srv._node_file(n)
        if file and name not in out:
            out[name] = (file, _line(n))
    return out


def _line(n: dict) -> int:
    """A node's first line as a number (``L12``, ``12-30`` and the like), 1 if none."""
    m = re.match(r"\D*(\d+)", str(srv._node_line(n) or ""))
    return int(m.group(1)) if m else 1


def analyze(*, fail_on: str = DEFAULT_FAIL_ON, baseline: str = BASELINE, build: bool = True,
            scope: str = "") -> dict[str, Any]:
    """The check of the active project as a dict (the JSON output, ``SCHEMA``)."""
    kinds, named = parse_fail_on(fail_on)
    try:
        report = audit_report.analyze(build=build, top=audit_report._ALL, scope=scope)
    except ReportError as e:
        raise CheckError(str(e)) from e
    rows, skipped = audit_report.finding_rows(report)
    graph = srv._load_graph()                  # the graph the report just read
    where = _node_places(graph) if isinstance(graph, dict) else {}
    found = {kind: _placed(rows[kind], where) for kind in rows}

    base_path = Path(baseline) if Path(baseline).is_absolute() else config.PROJECT_DIR / baseline
    known = read_baseline(base_path) if baseline else None

    results: list[dict[str, Any]] = []
    fixed: dict[str, int] = {}
    for rule in RULES:
        if rule.kind not in found:
            continue
        keys = known.get(rule.kind, set()) if known is not None else set()
        mine = set()
        for x in found[rule.kind]:
            text_key = _key_text(x["key"])
            mine.add(text_key)
            results.append({
                "kind": rule.kind, "severity": rule.severity, "title": rule.title,
                "tool": rule.tool, "evidence": x["text"], "key": x["key"],
                "fingerprint": fingerprint(rule.kind, x["key"]),
                "file": x["file"], "line": x["line"],
                "new": known is None or text_key not in keys,
                "gates": rule.kind in kinds,
            })
        if keys - mine:
            fixed[rule.kind] = len(keys - mine)
    unchecked = [{"kind": k, "title": _RULE[k].title,
                  "why": skipped.get(k) or f"{_RULE[k].tool} gave no answer"}
                 for k in kinds if k not in found]
    failing = [x for x in results if x["gates"] and x["new"]]
    order = [rule.kind for rule in RULES]
    failed_kinds = sorted({x["kind"] for x in failing}, key=order.index)
    cannot = [x for x in unchecked if x["kind"] in named]
    return {
        "schema": SCHEMA, "generator": srv._SERVER,
        "project": config.PROJECT_DIR.name, "commit": report["commit"],
        "dirty_worktree": report["dirty_worktree"], "scope": report["scope"],
        "fail_on": kinds,
        "baseline": ({"path": baseline, "known": sum(len(v) for v in known.values()),
                      "fixed": fixed} if known is not None else None),
        "findings": results,
        "counts": {r.kind: sum(1 for x in results if x["kind"] == r.kind)
                   for r in RULES if r.kind in found},
        "new_failing": len(failing), "failed": failed_kinds,
        "not_checked": unchecked, "cannot_check": [x["kind"] for x in cannot],
        "notes": report["notes"],
        "exit_code": 2 if cannot else 1 if failing else 0,
        "content_trust": srv._CONTENT_TRUST,
        "untrusted_fields": ["project", "findings[].evidence", "findings[].key",
                             "findings[].file", "scope", "notes"],
    }


# --- rendering ------------------------------------------------------------------

def render_text(r: dict[str, Any]) -> str:
    lines: list[str] = []
    gate = ", ".join(r["fail_on"]) or "nothing (report only)"
    if r["cannot_check"]:
        head = ("cannot check " + ", ".join(r["cannot_check"])
                + ": the gate names it and this project gives no way to check it")
    elif r["failed"]:
        head = (f"{r['new_failing']} new finding(s) fail the gate: " + ", ".join(r["failed"]))
    else:
        head = "passed"
    lines.append(f"graphlore check: {head}")
    lines.append(f"  commit {r['commit'] or '(none)'}"
                 + (" (uncommitted changes)" if r["dirty_worktree"] else "")
                 + f"; gate: {gate}")
    base = r["baseline"]
    if base is None:
        lines.append("  no baseline: every finding counts as new "
                     "(`graphlore check --update-baseline` writes one)")
    else:
        fixed = sum(base["fixed"].values())
        lines.append(f"  baseline {base['path']}: {base['known']} known finding(s)"
                     + (f", {fixed} no longer found (`--update-baseline` drops them)"
                        if fixed else ""))
    for rule in RULES:
        mine = [x for x in r["findings"] if x["kind"] == rule.kind]
        if not mine:
            continue
        new = [x for x in mine if x["new"]]
        mark = "FAIL" if rule.kind in r["failed"] else "gate" if mine[0]["gates"] else "    "
        lines.append(f"{mark} {rule.severity:<6} {rule.title}: {len(mine)}"
                     + (f" ({len(new)} new)" if r["baseline"] is not None else "")
                     + f"  [{rule.tool}]")
        show = new if r["baseline"] is not None else mine
        for x in show[:_TEXT_ROWS]:
            lines.append(f"       {x['evidence']}")
        if len(show) > _TEXT_ROWS:
            lines.append(f"       … {len(show) - _TEXT_ROWS} more (--format json lists them all)")
    for x in r["not_checked"]:
        lines.append(f"not checked: {x['title']}: {x['why']}")
    for note in r["notes"]:
        lines.append(f"note: {note}")
    return "\n".join(lines) + "\n"


def render_sarif(r: dict[str, Any]) -> str:
    """SARIF 2.1.0: one rule per kind, one result per finding. A finding with
    no file (a state no definition of the graph places) has no location."""
    rules = [{"id": rule.kind, "name": rule.title,
              "shortDescription": {"text": rule.title},
              "fullDescription": {"text": rule.why},
              "helpUri": _DOCS,
              "defaultConfiguration": {"level": _SARIF_LEVEL[rule.severity]},
              "properties": {"severity": rule.severity, "tool": rule.tool}}
             for rule in RULES]
    index = {rule.kind: i for i, rule in enumerate(RULES)}
    results = []
    for x in r["findings"]:
        res: dict[str, Any] = {
            "ruleId": x["kind"], "ruleIndex": index[x["kind"]],
            "level": _SARIF_LEVEL[x["severity"]],
            "message": {"text": f"{x['title']}: {x['evidence']}"},
            "partialFingerprints": {"graphlore/v1": x["fingerprint"]},
            "baselineState": "new" if x["new"] else "unchanged",
        }
        if x["file"]:
            res["locations"] = [{"physicalLocation": {
                "artifactLocation": {"uri": x["file"], "uriBaseId": "%SRCROOT%"},
                "region": {"startLine": max(1, int(x["line"] or 1))}}}]
        results.append(res)
    doc = {"$schema": "https://json.schemastore.org/sarif-2.1.0.json", "version": "2.1.0",
           "runs": [{"tool": {"driver": {"name": "graphlore", "version": srv.__version__,
                                         "informationUri": _DOCS, "rules": rules}},
                     "results": results}]}
    return json.dumps(doc, indent=2, ensure_ascii=False) + "\n"


def render_codequality(r: dict[str, Any]) -> list[dict[str, Any]]:
    """GitLab's Code Quality report: an array, one object per finding with a
    file (``location.path`` is required there). How many had none is the
    caller's to say."""
    return [{"description": f"{x['title']}: {x['evidence']}",
             "check_name": f"graphlore/{x['kind']}",
             "fingerprint": x["fingerprint"],
             "severity": _CODEQUALITY[x["severity"]],
             "location": {"path": x["file"].removeprefix("./"),
                          "lines": {"begin": max(1, int(x["line"] or 1))}}}
            for x in r["findings"] if x["file"]]


def render(r: dict[str, Any], fmt: str) -> str:
    if fmt == "json":
        return json.dumps(r, indent=2, ensure_ascii=False) + "\n"
    if fmt == "sarif":
        return render_sarif(r)
    if fmt == "codequality":
        return json.dumps(render_codequality(r), indent=2, ensure_ascii=False) + "\n"
    return render_text(r)


def run(*, fail_on: str = DEFAULT_FAIL_ON, baseline: str = BASELINE, fmt: str = "text",
        output: str = "", build: bool = True, scope: str = "",
        update_baseline: bool = False) -> int:
    """The CLI's entry: 0 passed, 1 a new finding of a gated kind, 2 no check
    could be made (or a kind the gate names cannot be checked here)."""
    import sys

    try:
        r = analyze(fail_on=fail_on, baseline="" if update_baseline else baseline,
                    build=build, scope=scope)
    except CheckError as e:
        print(f"graphlore check: {e}", file=sys.stderr)
        return 2
    if update_baseline:
        path = Path(baseline) if Path(baseline).is_absolute() else config.PROJECT_DIR / baseline
        by_kind: dict[str, list[dict[str, Any]]] = {}
        for x in r["findings"]:
            by_kind.setdefault(x["kind"], []).append(x)
        try:
            path.write_text(render_baseline(by_kind), encoding="utf-8")
        except OSError as e:
            print(f"graphlore check: {path} could not be written: {e}", file=sys.stderr)
            return 2
        print(f"baseline written: {path} ({len(r['findings'])} finding(s) of "
              f"{len(by_kind)} kind(s)); commit it", file=sys.stderr)
        return 0
    text = render(r, fmt)
    if fmt == "codequality":
        unplaced = sum(1 for x in r["findings"] if not x["file"])
        if unplaced:
            print(f"graphlore check: {unplaced} finding(s) with no file are not in the Code "
                  "Quality report (it requires one); --format json lists them",
                  file=sys.stderr)
    if output and output != "-":
        try:
            Path(output).parent.mkdir(parents=True, exist_ok=True)
            Path(output).write_text(text, encoding="utf-8")
        except OSError as e:
            print(f"graphlore check: {output} could not be written: {e}", file=sys.stderr)
            return 2
        if fmt != "text":
            sys.stderr.write(render_text(r))
    else:
        sys.stdout.write(text)
    return int(r["exit_code"])
