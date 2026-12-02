# ruff: noqa: E501
"""What a SCIP index holds beyond the occurrences: counted per field.

graphlore reads a SCIP index's occurrences (``src/graphlore/scip.py``). The
format carries more: per symbol its kind, signature, documentation and
relationships (``is_implementation``, ``is_type_definition``, …), the access
an occurrence makes (read, write), the symbols of other packages. Which of
these an indexer fills differs from indexer to indexer, so before a field is
read it is counted here, on a real index of each.

    python benchmarks/scip_fields.py REPO...          # reads REPO/index.scip
    python benchmarks/scip_fields.py REPO --index other.scip --json out.json
    python benchmarks/scip_fields.py REPO... --markdown

The field numbers are ``scip.proto``'s (sourcegraph/scip), read from the file.
"""
from __future__ import annotations

import argparse
import json
import sys
from collections import Counter
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "src"))

from graphlore import scip  # noqa: E402
from graphlore.scip import _fields, _str  # noqa: E402

# Relationship's flags (scip.proto): field number -> name
RELATIONSHIP_FLAGS = {2: "is_reference", 3: "is_implementation", 4: "is_type_definition",
                      5: "is_definition"}
ROLES = (("definition", scip.DEFINITION), ("import", scip.IMPORT), ("write", scip.WRITE),
         ("read", scip.READ), ("generated", scip.GENERATED), ("test", scip.TEST),
         ("forward_definition", scip.FORWARD_DEFINITION))


def _symbol_information(buf: bytes, into: dict[str, Any]) -> None:
    """Count what one ``SymbolInformation`` message fills."""
    into["symbols"] += 1
    seen: set[str] = set()
    symbol = ""
    for num, wire, v in _fields(buf):
        if num == 1 and wire == 2:
            symbol = _str(v)
        elif num == 3 and wire == 2 and _str(v).strip():
            seen.add("documentation")
        elif num == 4 and wire == 2:
            seen.add("relationships")
            into["relationships"] += 1
            flags = [RELATIONSHIP_FLAGS[k] for k, w, x in _fields(v)  # type: ignore[arg-type]
                     if w == 0 and x and k in RELATIONSHIP_FLAGS]
            for flag in flags or ["(no flag)"]:
                into["relationship_flags"][flag] += 1
        elif num == 5 and wire == 0 and v:
            seen.add("kind")
            into["kinds"][int(v)] += 1  # type: ignore[call-overload]
        elif num == 6 and wire == 2 and v:
            seen.add("display_name")
        elif num == 7 and wire == 2:
            if any(k == 5 and w == 2 and x for k, w, x in _fields(v)):  # type: ignore[arg-type]
                seen.add("signature")
        elif num == 8 and wire == 2 and v:
            seen.add("enclosing_symbol")
    if symbol.startswith("local "):
        into["local_symbols"] += 1
    for name in seen:
        into["with"][name] += 1


def _blank() -> dict[str, Any]:
    return {"symbols": 0, "local_symbols": 0, "relationships": 0,
            "relationship_flags": Counter(), "kinds": Counter(), "with": Counter()}


def count(data: bytes) -> dict[str, Any]:
    """What one encoded ``Index`` message fills, field by field."""
    out: dict[str, Any] = {
        "tool": "", "documents": 0, "occurrences": 0, "local_occurrences": 0,
        "roles": Counter(), "enclosing_range": 0, "diagnostics": 0, "syntax_kind": 0,
        "override_documentation": 0, "document_text": 0,
        "document_symbols": _blank(), "external_symbols": _blank(),
    }
    for num, wire, v in _fields(data):
        if num == 1 and wire == 2:
            for m, w, x in _fields(v):  # type: ignore[arg-type]
                if m == 2 and w == 2:
                    parts = {k: _str(y) for k, wy, y in _fields(x) if wy == 2 and k in (1, 2)}  # type: ignore[arg-type]
                    out["tool"] = " ".join(p for p in (parts.get(1), parts.get(2)) if p)
        elif num == 2 and wire == 2:
            out["documents"] += 1
            for d, w, x in _fields(v):  # type: ignore[arg-type]
                if d == 2 and w == 2:
                    _occurrence(x, out)  # type: ignore[arg-type]
                elif d == 3 and w == 2:
                    _symbol_information(x, out["document_symbols"])  # type: ignore[arg-type]
                elif d == 5 and w == 2 and x:
                    out["document_text"] += 1
        elif num == 3 and wire == 2:
            _symbol_information(v, out["external_symbols"])  # type: ignore[arg-type]
    return out


def _occurrence(buf: bytes, out: dict[str, Any]) -> None:
    out["occurrences"] += 1
    roles = 0
    seen: set[str] = set()
    for num, wire, v in _fields(buf):
        if num == 2 and wire == 2 and _str(v).startswith("local "):
            out["local_occurrences"] += 1
        elif num == 3 and wire == 0:
            roles = int(v)  # type: ignore[call-overload]
        elif num == 4 and wire == 2:
            seen.add("override_documentation")
        elif num == 5 and wire == 0 and v:
            seen.add("syntax_kind")
        elif num == 6 and wire == 2:
            seen.add("diagnostics")
        elif num in (7, 10, 11) and (wire == 2 or v):
            seen.add("enclosing_range")
    for name in seen:
        out[name] += 1
    if not roles:
        out["roles"]["(none)"] += 1
    for name, bit in ROLES:
        if roles & bit:
            out["roles"][name] += 1


def _plain(o: Any) -> Any:
    if isinstance(o, Counter):
        return {str(k): v for k, v in sorted(o.items(), key=lambda kv: (-kv[1], str(kv[0])))}
    if isinstance(o, dict):
        return {k: _plain(v) for k, v in o.items()}
    return o


def _share(n: int, of: int) -> str:
    return f"{n:,} ({100 * n / of:.0f}%)" if of else "0"


def _text(name: str, c: dict[str, Any]) -> str:
    occ, ds, es = c["occurrences"], c["document_symbols"], c["external_symbols"]
    uses = occ - c["roles"]["definition"]
    lines = [
        f"{name}: {c['tool'] or 'unknown indexer'}, {c['documents']:,} documents, {occ:,} occurrences",
        f"  occurrences of local symbols   {_share(c['local_occurrences'], occ)}",
        "  roles                          " + ", ".join(
            f"{k} {v:,}" for k, v in _plain(c["roles"]).items()),
        f"  read or write, of the uses     {_share(c['roles']['read'] + c['roles']['write'], uses)}",
        f"  enclosing range                {_share(c['enclosing_range'], occ)}",
        f"  diagnostics / syntax kind      {c['diagnostics']:,} / {c['syntax_kind']:,}",
    ]
    for title, s in (("symbols of the documents", ds), ("external symbols", es)):
        n = s["symbols"]
        lines.append(f"  {title}: {n:,} ({s['local_symbols']:,} local)")
        if not n:
            continue
        for field in ("kind", "display_name", "signature", "documentation", "enclosing_symbol",
                      "relationships"):
            lines.append(f"    {field:<28} {_share(s['with'][field], n)}")
        if s["relationships"]:
            lines.append("    relationship flags           " + ", ".join(
                f"{k} {v:,}" for k, v in _plain(s["relationship_flags"]).items()))
    return "\n".join(lines)


def _markdown(rows: list[tuple[str, dict[str, Any]]]) -> str:
    head = ("| Repository | Indexer | Read / write on uses | Symbols | Kind | Signature | "
            "Documentation | Enclosing symbol | `is_implementation` | `is_type_definition` | "
            "`is_reference` | External symbols |")
    out = [head, "|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|"]
    for name, c in rows:
        s = c["document_symbols"]
        n = s["symbols"]
        uses = c["occurrences"] - c["roles"]["definition"]

        def pct(k: str, s: dict[str, Any] = s, n: int = n) -> str:
            return f"{100 * s['with'][k] / n:.0f}%" if n else "—"

        flags = s["relationship_flags"]
        out.append(
            f"| {name} | {c['tool']} | "
            f"{100 * (c['roles']['read'] + c['roles']['write']) / uses if uses else 0:.0f}% | "
            f"{n:,} | {pct('kind')} | {pct('signature')} | {pct('documentation')} | "
            f"{pct('enclosing_symbol')} | {flags['is_implementation']:,} | "
            f"{flags['is_type_definition']:,} | {flags['is_reference']:,} | "
            f"{c['external_symbols']['symbols']:,} |")
    return "\n".join(out)


def main() -> int:
    ap = argparse.ArgumentParser(description=(__doc__ or "").split("\n\n")[0])
    ap.add_argument("repos", nargs="+", help="repositories, each with its SCIP index")
    ap.add_argument("--index", help="the index file (default: REPO/index.scip); one repository only")
    ap.add_argument("--json", help="write the counts here")
    ap.add_argument("--markdown", action="store_true", help="one table row per repository")
    args = ap.parse_args()
    if args.index and len(args.repos) > 1:
        ap.error("--index names the index of one repository")
    rows: list[tuple[str, dict[str, Any]]] = []
    for repo in args.repos:
        root = Path(repo).resolve()
        path = Path(args.index).resolve() if args.index else root / scip.DEFAULT_NAME
        if not path.is_file():
            print(f"{root.name}: no index at {path}", file=sys.stderr)
            continue
        try:
            rows.append((root.name, count(path.read_bytes())))
        except (ValueError, IndexError) as exc:
            print(f"{root.name}: {path.name} is not a SCIP index ({exc})", file=sys.stderr)
    if args.markdown:
        print(_markdown(rows))
    else:
        print("\n\n".join(_text(name, c) for name, c in rows))
    if args.json:
        Path(args.json).write_text(
            json.dumps({name: _plain(c) for name, c in rows}, indent=2) + "\n", encoding="utf-8")
    return 0 if rows else 1


if __name__ == "__main__":
    sys.exit(main())
