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
is no second tree-sitter backend here. Results are cached per (path, mtime), and
between processes by content under graphlore's cache directory.
"""
from __future__ import annotations

import ast
import hashlib
import json
import os
import sys
import threading
from collections.abc import Iterable
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from . import config
from .spans import (
    _MISS,
    _file_cache_probe,
    _file_cache_store,
    _norm_relpath,
    _resolve_in_project,
)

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


# The extensions the native engine reads as code (`_native.languages()`, and the
# components it reads through their scripts: `component::EXTENSIONS`); empty
# when the engine is not installed.
_ENGINE_EXTS: frozenset[str] | None = None
_COMPONENT_EXTS = ("vue", "svelte", "astro")


def _engine_exts() -> frozenset[str]:
    global _ENGINE_EXTS
    if _ENGINE_EXTS is None:
        try:
            from graphlore_engine import _native

            _ENGINE_EXTS = frozenset(
                [e.lower() for _name, exts in _native.languages()  # type: ignore[attr-defined]
                 for e in exts] + list(_COMPONENT_EXTS))
        except Exception:
            _ENGINE_EXTS = frozenset()
    return _ENGINE_EXTS


def _extension(rel: str) -> str:
    """The extension as the engine's ``lang::extension`` takes it: after the
    last dot of the base name, not a leading one, lower-cased."""
    base = rel.rsplit("/", 1)[-1]
    dot = base.rfind(".")
    return base[dot + 1:].lower() if dot > 0 else ""


def engine_reads(rel: str) -> bool:
    """Whether the installed native engine reads ``rel`` as code (one of a
    language's extensions, or a component's: ``.vue``, ``.svelte``,
    ``.astro``, read through their scripts). False without the engine."""
    ext = _extension(rel)
    return bool(ext) and ext in _engine_exts()


def _engine_reads(rel: str) -> bool:
    """Whether to give ``rel`` to the engine for its package uses: any other
    file (a Markdown page, a config file) has no language and so no package
    use, and the engine would parse it as a document for nothing. Without the
    engine every file passes (its call answers, as before)."""
    return engine_reads(rel) if _engine_exts() else True


def _api_uses_native(src: bytes, rel: str, features: tuple[str, ...] = ()) -> ApiUses:
    """The native engine's import/use facts, converted to the public contract."""
    if not _engine_reads(rel):
        return _empty()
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
    Rust file with its crate's Cargo features, cached apart per feature set)
    and, between processes, by its content (``_api_uses_for_files``)."""
    return _api_uses_for_files([file_path])[0]


# One file per project under graphlore's cache directory (`config.cache_root`,
# never in the project): each source file's uses by the hash of its bytes, so a
# new process (a build's page, `graphlore report`, the next session's server)
# reads again only the files that changed. Raise `_DISK_FORMAT` when what an
# entry holds changes.
_DISK_FORMAT = 1
# cache file -> (its (size, mtime_ns) when read or written, stamp, entries)
_DISK: dict[str, tuple[tuple[int, int], list, dict[str, list]]] = {}
_DISK_LOCK = threading.Lock()


def _disk_path() -> Path | None:
    root = config.cache_root()
    if root is None:
        return None
    project = os.path.realpath(str(config.PROJECT_DIR))
    key = hashlib.blake2b(project.encode("utf-8", "replace"), digest_size=8).hexdigest()
    return root / "apis" / f"{key}.json"


def _file_stamp(path: str | None) -> list | None:
    try:
        st = os.stat(path) if path else None
    except OSError:
        return None
    return [st.st_size, st.st_mtime_ns] if st else None


def _disk_stamp() -> list:
    """What every entry was read with besides its file: this module (its
    Python reader), the interpreter's ``ast``, and the engine's library."""
    try:
        from graphlore_engine import _native

        native: str | None = _native.__file__
    except Exception:
        native = None
    return [_DISK_FORMAT, list(sys.version_info[:2]), _file_stamp(__file__), _file_stamp(native)]


def _disk_load(path: Path, stamp: list) -> dict[str, list]:
    """The entries of the cache file at ``path`` (none when it is missing,
    unreadable, or read with another stamp), read again only when it
    changed on disk."""
    on_disk = _file_stamp(str(path))
    held = _DISK.get(str(path))
    if held is not None and on_disk is not None and tuple(on_disk) == held[0] and held[1] == stamp:
        return held[2]
    entries: dict[str, list] = {}
    if on_disk is not None:
        try:
            data = json.loads(path.read_text(encoding="utf-8"))
            files = data.get("files") if isinstance(data, dict) else None
            if isinstance(files, dict) and data.get("stamp") == stamp:
                entries = files
        except (OSError, ValueError):
            pass
    _DISK[str(path)] = ((tuple(on_disk) if on_disk else (0, 0)), stamp, entries)  # type: ignore[arg-type]
    return entries


def _disk_save(path: Path, stamp: list, entries: dict[str, list]) -> None:
    """Write the entries (those of files that are gone left out), atomically;
    a failure only costs the next process the time."""
    root = Path(config.PROJECT_DIR)
    live = {k: v for k, v in entries.items() if (root / k.split("\n", 1)[0]).is_file()}
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        tmp = path.with_name(f"{path.name}.tmp{os.getpid()}.{threading.get_ident()}")
        tmp.write_text(json.dumps({"stamp": stamp, "files": live}, separators=(",", ":")),
                       encoding="utf-8")
        os.replace(tmp, path)
    except OSError:
        return
    on_disk = _file_stamp(str(path))
    _DISK[str(path)] = ((tuple(on_disk) if on_disk else (0, 0)), stamp, live)  # type: ignore[arg-type]


def _encode(uses: ApiUses) -> list:
    packages, symbols, paths = uses
    return [sorted(packages), {k: sorted(v) for k, v in symbols.items()},
            {k: sorted(v) for k, v in paths.items()}]


def _decode(entry: list) -> ApiUses:
    packages, symbols, paths = entry
    return (set(packages), {k: set(v) for k, v in symbols.items()},
            {k: set(v) for k, v in paths.items()})


def _api_uses_for_files(files: list[str]) -> list[ApiUses]:
    """``_api_uses_for_file`` of each file, in the order given.

    The engine reads a file with the interpreter's lock released, so the files
    of its languages that are not cached yet are read several at once
    (``_API_READERS``, at most one a core): on a first read that is most of what
    graphlore_package_apis and graph.html's packages take. Everything else runs
    on the calling thread: the cache lookups (a stat each, which in a pool
    queued every thread on the lock again: 18 s against 2 s for webpack's 70,000
    files) and the Python files, read by ``ast``, which holds the lock.
    Each result goes through the same per-file cache either way. A file that
    is not in it (by path and mtime) is looked up by the hash of its bytes in
    the project's file under ``config.cache_root()`` first (``_DISK``), which
    keeps what earlier processes read: a new process reads only the files
    that changed. ``GRAPHLORE_CACHE_DIR=off`` keeps it in memory only."""
    out: list[ApiUses | None] = [None] * len(files)
    # (index, cache, key, mtime, path, relative path, features) of each miss
    misses: list[tuple[int, dict, str, float, Path, str, tuple[str, ...]]] = []
    for i, f in enumerate(files):
        features = _rust_features(f)
        cache = _API_CACHE_FEATURES.setdefault(features, {}) if features else _API_CACHE
        probe = _file_cache_probe(cache, f)
        if probe is None:
            out[i] = _empty()
            continue
        key, mtime, full, hit = probe
        if hit is not _MISS:
            out[i] = hit
            continue
        misses.append((i, cache, key, mtime, full, _norm_relpath(f), features))
    if not misses:
        return [u if u is not None else _empty() for u in out]

    disk_path = _disk_path()
    stamp = _disk_stamp() if disk_path is not None else []
    with _DISK_LOCK:
        disk = _disk_load(disk_path, stamp) if disk_path is not None else {}
    fresh: dict[str, list] = {}

    def entry_key(miss: tuple[int, dict, str, float, Path, str, tuple[str, ...]]) -> str:
        return miss[5] + ("\n" + ",".join(miss[6]) if miss[6] else "")

    def read(miss: tuple[int, dict, str, float, Path, str, tuple[str, ...]]) -> ApiUses:
        if not miss[5].lower().endswith(".py") and not _engine_reads(miss[5]):
            return _empty()  # (what `api_uses_for_source` says of it, unread)
        try:
            src = miss[4].read_bytes()
        except OSError:
            return _empty()
        if disk_path is None:
            return api_uses_for_source(src, miss[5], miss[6])
        digest = hashlib.blake2b(src, digest_size=16).hexdigest()
        held = disk.get(entry_key(miss))
        if held is not None and held[0] == digest:
            try:
                return _decode(held[1])
            except (TypeError, ValueError):
                pass
        uses = api_uses_for_source(src, miss[5], miss[6])
        fresh[entry_key(miss)] = [digest, _encode(uses)]
        return uses

    native = [m for m in misses if not m[5].lower().endswith(".py") and _engine_reads(m[5])]
    workers = min(len(native), os.cpu_count() or 1, _API_READERS)
    done: dict[int, ApiUses] = {}
    if workers >= 2:
        with ThreadPoolExecutor(max_workers=workers, thread_name_prefix="graphlore-apis") as pool:
            done = dict(zip((m[0] for m in native), pool.map(read, native), strict=True))
    for m in misses:
        uses = done[m[0]] if m[0] in done else read(m)
        _file_cache_store(m[1], m[2], m[3], uses, _API_CACHE_MAX)
        out[m[0]] = uses
    if fresh and disk_path is not None:
        with _DISK_LOCK:
            entries = dict(_disk_load(disk_path, stamp))
            entries.update(fresh)
            _disk_save(disk_path, stamp, entries)
    return [u if u is not None else _empty() for u in out]


# What a language ships with, told by the package's name: a rule per language,
# each from the language's own definition of its standard library. The tool that
# lists packages is read before a dependency upgrade, and these are upgraded
# with the toolchain, not with a manifest.
_NODE_BUILTINS = frozenset(
    "assert async_hooks buffer child_process cluster console constants crypto dgram "
    "diagnostics_channel dns domain events fs http http2 https inspector module net os "
    "path perf_hooks process punycode querystring readline repl stream string_decoder "
    "sys timers tls trace_events tty url util v8 vm wasi worker_threads zlib".split())
_RUST_STD = frozenset({"std", "core", "alloc", "proc_macro", "test"})
_C_HEADERS = frozenset(
    "assert.h complex.h ctype.h errno.h fenv.h float.h inttypes.h iso646.h limits.h "
    "locale.h math.h setjmp.h signal.h stdalign.h stdarg.h stdatomic.h stdbit.h stdbool.h "
    "stdckdint.h stddef.h stdint.h stdio.h stdlib.h stdnoreturn.h string.h tgmath.h "
    "threads.h time.h uchar.h wchar.h wctype.h".split())
_CPP_HEADERS = frozenset(
    "algorithm any array atomic barrier bit bitset charconv chrono codecvt compare complex "
    "concepts condition_variable coroutine deque exception execution expected filesystem "
    "flat_map flat_set format forward_list fstream functional future generator "
    "initializer_list iomanip ios iosfwd iostream istream iterator latch limits list locale "
    "map mdspan memory memory_resource mutex new numbers numeric optional ostream print "
    "queue random ranges ratio regex scoped_allocator semaphore set shared_mutex "
    "source_location span spanstream sstream stack stacktrace stdexcept stdfloat stop_token "
    "streambuf string string_view strstream syncstream system_error thread tuple "
    "type_traits typeindex typeinfo unordered_map unordered_set utility valarray variant "
    "vector version cassert cctype cerrno cfenv cfloat cinttypes climits clocale cmath "
    "csetjmp csignal cstdarg cstddef cstdint cstdio cstdlib cstring ctime cuchar cwchar "
    "cwctype".split())
_SWIFT_TOOLCHAIN = frozenset({
    "Swift", "Foundation", "FoundationNetworking", "FoundationXML", "FoundationEssentials",
    "Dispatch", "XCTest", "Darwin", "Glibc", "Musl", "WinSDK", "CRT", "ucrt", "Android",
    "Bionic"})
_SCALA_LIBRARY = ("scala.collection", "scala.concurrent", "scala.math", "scala.io",
                  "scala.sys", "scala.annotation")


def _under(package: str, *roots: str) -> bool:
    return any(package == r or package.startswith(r + ".") for r in roots)


def _stdlib_in(package: str, ext: str) -> bool:
    """Whether ``package``, imported by a file of this extension, is part of
    what the file's language ships with."""
    if ext in (".py", ".pyi"):
        # the modules of the Python that runs graphlore: one removed or added
        # between versions is read as that interpreter has it
        return package.split(".")[0] in sys.stdlib_module_names
    if ext in (".js", ".jsx", ".mjs", ".cjs", ".ts", ".tsx", ".mts", ".cts",
               ".vue", ".svelte", ".astro"):
        return package.startswith("node:") or package in _NODE_BUILTINS
    if ext == ".go":
        # go/build: an import path whose first element has no dot is the
        # standard library's (a module path is a host name first)
        return "." not in package.split("/")[0]
    if ext == ".rs":
        return package in _RUST_STD
    if ext == ".c":
        return package in _C_HEADERS
    if ext in (".h", ".cc", ".cpp", ".cxx", ".hpp", ".hh", ".hxx"):
        # a `.h` is a C++ header as often as a C one, and no C header has a
        # C++ one's name: those have no extension
        return package in _C_HEADERS or package in _CPP_HEADERS
    if ext == ".java":
        return _under(package, "java")
    if ext in (".kt", ".kts"):
        # kotlin.test is a dependency of its own
        return _under(package, "java") or (
            _under(package, "kotlin") and not _under(package, "kotlin.test"))
    if ext == ".scala":
        # scala.xml, scala.util.parsing and scala.swing left the library
        return package == "scala" or _under(package, "java", *_SCALA_LIBRARY) or (
            _under(package, "scala.util") and not _under(package, "scala.util.parsing"))
    if ext == ".swift":
        return package in _SWIFT_TOOLCHAIN
    # C#: the System namespaces are the framework's and NuGet packages' alike,
    # and the name does not tell them apart. Ruby: what ships with it moves
    # between default and bundled gems from one release to the next. PHP: what it
    # ships with is in the global namespace, which is no package. None is marked.
    return False


def _stdlib_package(package: str, files: Iterable[str]) -> bool:
    """Whether every file that uses ``package`` gets it from its language's
    standard library (``json`` of a Python file, ``net/http`` of a Go file)."""
    exts = {os.path.splitext(f)[1].lower() for f in files}
    return bool(exts) and all(_stdlib_in(package, e) for e in exts)
