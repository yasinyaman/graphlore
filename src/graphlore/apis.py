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

from .spans import _cached_file_analysis

# (packages, symbols, paths): every absolutely-imported package (even with no
# visible symbol), package -> short symbols used, package -> qualified use paths.
ApiUses = tuple[set[str], dict[str, set[str]], dict[str, set[str]]]

_API_CACHE: dict[str, tuple[float, ApiUses]] = {}
_API_CACHE_MAX = 4096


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


def _api_uses_native(src: bytes, rel: str) -> ApiUses:
    """The native engine's import/use facts, converted to the public contract."""
    try:
        from graphlore_engine import _native

        data = json.loads(_native.api_uses(src, rel))  # type: ignore[attr-defined]
        return (
            set(data["packages"]),
            {pkg: set(names) for pkg, names in data["symbols"].items()},
            {pkg: set(paths) for pkg, paths in data["paths"].items()},
        )
    except Exception:
        # An unavailable engine or a grammar failure means no visibility, not no
        # usage; the tool's note carries that lower-bound contract.
        return _empty()


def api_uses_for_source(src: bytes | str, rel: str) -> ApiUses:
    """Return ``(packages, symbols, paths)`` for one source blob.

    This is the stable public seam (also exported from ``graphlore``). ``rel``
    only selects the language; the caller owns the bytes and no file IO occurs.
    All three results are lower bounds, as described in the module docstring.
    """
    data = src if isinstance(src, bytes) else src.encode("utf-8", "replace")
    if str(rel).lower().endswith(".py"):
        return _api_uses_python(data)
    return _api_uses_native(data, str(rel))


def _api_uses_for_file(file_path: str) -> ApiUses:
    """Read one project-confined source file, cached by path and mtime."""
    return _cached_file_analysis(
        _API_CACHE, file_path, api_uses_for_source, _empty, _API_CACHE_MAX
    )
