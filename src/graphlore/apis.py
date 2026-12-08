"""External-package API-surface extraction: which names a file actually USES.

The difference between "this module imports fastapi" (package level) and "this
module uses Depends, APIRouter, CORSMiddleware from fastapi" (symbol level). A
version upgrade is audited at the symbol level: a breaking change in a release
note only matters if it touches a symbol you use.

Two capture paths per file:
  * **from-imports** record the imported symbol directly; wildcards and relative
    imports are left out where what was taken cannot be known.
  * **attribute access through an alias** records real use sites, including the
    qualified path (``np.linalg.norm`` -> ``numpy.linalg.norm``).

Honest limits: dynamic import, ``getattr(pkg, name)``, ``import *``, indirect use
through a wrapper function and names inside strings are invisible. The symbol
list is therefore a LOWER BOUND — it says "at least these must be audited", never
"only these"; zero visible symbols reads as "no visibility", not "no usage".

Python uses the stdlib ``ast``. Every other supported language is read by the
native engine from the same import and reference facts as its code graph; there
is no second tree-sitter backend here. Results are cached per (path, mtime).
"""
from __future__ import annotations

import ast
import json
import os
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from .spans import _cached_file_analysis, _resolve_in_project

# (packages, symbols, paths): every absolutely-imported package (even with no
# visible symbol), package -> short symbols used, package -> qualified use paths.
ApiUses = tuple[set[str], dict[str, set[str]], dict[str, set[str]]]

_API_CACHE: dict[str, tuple[float, ApiUses]] = {}
_API_CACHE_MAX = 4096
# (a Rust file's uses read with its crate's Cargo features on, per feature set)
_API_CACHE_FEATURES: dict[tuple[str, ...], dict[str, tuple[float, ApiUses]]] = {}
# Files of the engine's languages read at once (`_api_uses_for_files`), at most.
_API_READERS = 8
# Cargo.toml path -> (mtime, the features a plain build turns on)
_CARGO_FEATURES: dict[str, tuple[float, bool, tuple[str, ...]]] = {}


def _empty() -> ApiUses:
    return set(), {}, {}


def _record(
    uses: ApiUses, pkg: str, module: str, chain: list[str], sep: str = "."
) -> None:
    """Record one use site under its package and its fully qualified path."""
    packages, symbols, paths = uses
    packages.add(pkg)
    if not chain:
        return
    symbols.setdefault(pkg, set()).add(chain[0])
    paths.setdefault(pkg, set()).add(sep.join([module, *chain]))


def _strip_quotes(text: str) -> str:
    """Shared by the route reader, whose framework strings use the same form."""
    return text.strip().strip("'\"`")


def _js_internal_source(source: str) -> bool:
    """Whether an ECMAScript import names project code rather than a package."""
    return not source or source.startswith((".", "/", "#", "~", "@/"))


def _api_uses_python(src: bytes) -> ApiUses:
    uses = _empty()
    packages, _symbols, _paths = uses
    try:
        tree = ast.parse(src)
    except Exception:
        return uses

    aliases: dict[str, str] = {}
    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            for a in node.names:
                if a.asname:
                    aliases[a.asname] = a.name
                else:
                    # `import a.b.c` binds only the top name `a`
                    top = a.name.split(".")[0]
                    aliases[top] = top
                packages.add(a.name.split(".")[0])
        elif isinstance(node, ast.ImportFrom):
            if node.level or not node.module:
                continue
            pkg = node.module.split(".")[0]
            packages.add(pkg)
            for a in node.names:
                if a.name == "*":
                    continue
                _record(uses, pkg, node.module, [a.name])

    class _AttrVisitor(ast.NodeVisitor):
        def visit_Attribute(self, node: ast.Attribute) -> None:
            chain: list[str] = []
            cur: ast.expr = node
            while isinstance(cur, ast.Attribute):
                chain.append(cur.attr)
                cur = cur.value
            if isinstance(cur, ast.Name) and cur.id in aliases:
                module = aliases[cur.id]
                chain.reverse()
                _record(uses, module.split(".")[0], module, chain)
                return
            self.generic_visit(node)

    try:
        _AttrVisitor().visit(tree)
    except RecursionError:
        pass
    return uses


def _api_uses_native(src: bytes, rel: str, features: tuple[str, ...] = ()) -> ApiUses:
    """The native engine's import/use facts, converted to the public contract."""
    try:
        from graphlore_engine import _native

        read = _native.api_uses  # type: ignore[attr-defined]
        try:
            data = json.loads(read(src, rel, features=list(features)) if features
                              else read(src, rel))
        except TypeError:
            # (an engine older than 0.5.82 reads every Cargo feature as off)
            data = json.loads(read(src, rel))
        return (
            set(data["packages"]),
            {pkg: set(names) for pkg, names in data["symbols"].items()},
            {pkg: set(paths) for pkg, paths in data["paths"].items()},
        )
    except Exception:
        # An unavailable engine or a grammar failure means no visibility, not no
        # usage; the tool's note carries that lower-bound contract.
        return _empty()


def api_uses_for_source(src: bytes | str, rel: str, features: tuple[str, ...] = ()) -> ApiUses:
    """Return ``(packages, symbols, paths)`` for one source blob.

    This is the stable public seam (also exported from ``graphlore``). ``rel``
    only selects the language; the caller owns the bytes and no file IO occurs.
    ``features``: for a Rust file, the Cargo features of its crate that are on
    (none: every feature off, as for a file with no crate at hand).
    All three results are lower bounds, as described in the module docstring.
    """
    data = src if isinstance(src, bytes) else src.encode("utf-8", "replace")
    if str(rel).lower().endswith(".py"):
        return _api_uses_python(data)
    return _api_uses_native(data, str(rel), tuple(features))


def _rust_features(file_path: str) -> tuple[str, ...]:
    """The Cargo features a plain build of a Rust file's crate turns on: the
    nearest ``Cargo.toml`` with a ``[package]`` at or above the file, within
    the project, read by the engine (``default_features``), cached on its
    modification time. None for another file, or with an engine that cannot
    read them (older than 0.5.82)."""
    if not str(file_path).lower().endswith(".rs"):
        return ()
    full = _resolve_in_project(file_path)
    root = _resolve_in_project(".")
    if full is None or root is None:
        return ()
    d = full.parent
    while True:
        manifest = d / "Cargo.toml"
        try:
            mtime = manifest.stat().st_mtime
        except OSError:
            mtime = None
        if mtime is not None:
            key = str(manifest)
            cached = _CARGO_FEATURES.get(key)
            if cached is None or cached[0] != mtime:
                cached = (mtime, *_read_cargo(manifest))
                _CARGO_FEATURES[key] = cached
            if cached[1]:
                return cached[2]
        if d == root or d.parent == d:
            return ()
        d = d.parent


def _read_cargo(manifest: Path) -> tuple[bool, tuple[str, ...]]:
    """Whether a ``Cargo.toml`` is a crate's (a ``[package]``), and the
    features a plain build of it turns on."""
    try:
        text = manifest.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return False, ()
    if not any(line.strip() == "[package]" for line in text.splitlines()):
        return False, ()
    try:
        from graphlore_engine import _native

        return True, tuple(_native.default_features(text))  # type: ignore[attr-defined]
    except Exception:
        return True, ()


def _api_uses_for_file(file_path: str) -> ApiUses:
    """Read one project-confined source file, cached by path and mtime (a
    Rust file with its crate's Cargo features, cached apart per feature set)."""
    features = _rust_features(file_path)
    if not features:
        return _cached_file_analysis(
            _API_CACHE, file_path, api_uses_for_source, _empty, _API_CACHE_MAX
        )
    return _cached_file_analysis(
        _API_CACHE_FEATURES.setdefault(features, {}), file_path,
        lambda src, rel: api_uses_for_source(src, rel, features), _empty, _API_CACHE_MAX,
    )


def _api_uses_for_files(files: list[str]) -> list[ApiUses]:
    """``_api_uses_for_file`` of each file, in the order given.

    The engine reads a file with the interpreter's lock released, so the files
    of its languages are read several at once (``_API_READERS``, at most one a
    core): on a first read that is most of what graphlore_package_apis and
    graph.html's packages take. Python files are read here by ``ast``, which
    holds the lock, one after another. Each result goes through the same
    per-file cache either way."""
    native = [f for f in files if not str(f).lower().endswith(".py")]
    workers = min(len(native), os.cpu_count() or 1, _API_READERS)
    if workers < 2:
        return [_api_uses_for_file(f) for f in files]
    with ThreadPoolExecutor(max_workers=workers, thread_name_prefix="graphlore-apis") as pool:
        read = dict(zip(native, pool.map(_api_uses_for_file, native), strict=True))
    return [read[f] if f in read else _api_uses_for_file(f) for f in files]
