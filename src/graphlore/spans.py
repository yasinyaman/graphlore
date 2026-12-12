"""Code-analysis engine: per-file symbol spans + chunk→node join + structural diff.

Resolves a search chunk ``(file, line[..end])`` to the graph node whose *real* line
range contains it — Python via the stdlib ``ast`` (decorator-aware), every other
language via an optional tree-sitter backend with automatic language detection. Also
provides the comment-stripped structural comparison behind cosmetic-vs-structural
freshness. Reads the project root from :mod:`graphlore.config`.
"""
from __future__ import annotations

import ast
import os
import re
from collections.abc import Callable
from pathlib import Path
from typing import Any

from . import config, engine
from . import graph as graph_mod
from .graph import _is_test_path, _node_file, _node_line

# Per-file span index, keyed by absolute path -> (mtime, spans). A span is
# ``(region_start, end_line, def_line, qualname)`` for each def/class:
# ``region_start`` absorbs decorator / doc-comment / attribute lines, ``def_line``
# is where the graph node's ``source_location`` points. Used to resolve a search
# chunk to its *containing* symbol by a real line range instead of graphify's single
# point.
_SPAN_CACHE: dict[str, tuple[float, list[tuple[int, int, int, str]]]] = {}
# Bound _SPAN_CACHE: under a long-lived HTTP transport with file churn (branch
# switches, generated files, multiple projects) it would otherwise grow for the
# life of the process, retaining entries for deleted/renamed files. The bound
# of every per-file cache is this or twice the files of the graph loaded last,
# whichever is larger: under a fixed 4,096 a repository of 17,000 files was
# parsed again by every tool that reads them all (each result is small).
_SPAN_CACHE_MAX = 4096


def _resolve_in_project(file_path: object) -> Path | None:
    """Resolve a (possibly hostile) path to an absolute path confined to PROJECT_DIR.

    This is the single security boundary for every per-file analyzer: an empty,
    absolute-outside, or ``..``-escaping path returns None, so no engine ever
    reads a file outside the project — even though most outputs are only
    line/name metadata.
    """
    rel = _norm_relpath(file_path)
    if not rel:
        return None
    base = config.PROJECT_DIR
    other = None
    head, _, rest = rel.partition("/")
    if rest and config.env("GRAPHS"):
        # a file of another graph GRAPHLORE_GRAPHS names: confined to that project
        try:
            other = dict(config.extra_graphs()).get(head)
        except ValueError:
            other = None
        if other is not None and not (Path(base) / head).exists():
            base, rel = other, rest
        else:
            other = None
    try:
        root = (_project_root() if other is None
                else os.path.normcase(os.path.realpath(other)))
        full = os.path.realpath(os.path.join(base, rel))
    except (ValueError, OSError):
        return None
    # what Path.relative_to checked, as strings: every per-file tool asks this
    # of every file, and pathlib's comparison was half of package_apis' time
    inside = os.path.normcase(full)
    if inside != root and not inside.startswith(
            root if root.endswith(os.sep) else root + os.sep):
        return None
    return Path(full)


# config.PROJECT_DIR as it was, resolved: (the value read, its real path).
_PROJECT_ROOT: tuple[str, str] = ("", "")


def _project_root() -> str:
    """``config.PROJECT_DIR``'s real path, case-normalized, resolved once per value."""
    global _PROJECT_ROOT
    key = str(config.PROJECT_DIR)
    if _PROJECT_ROOT[0] != key:
        _PROJECT_ROOT = (key, os.path.normcase(os.path.realpath(key)))
    return _PROJECT_ROOT[1]


def _cached_file_analysis(
    cache: dict[str, tuple[float, Any]],
    file_path: object,
    compute: Callable[[bytes, str], Any],
    empty: Callable[[], Any],
    cache_max: int | None = None,
) -> Any:
    """Shared per-file pipeline behind the span / API / route indexes.

    Confine to PROJECT_DIR, stat the mtime, serve the ``(path, mtime)`` cache,
    else read bytes and call ``compute(src, rel)`` — caching the result (or
    ``empty()`` on a read failure) with bounded-FIFO eviction so a long-lived
    process with file churn doesn't retain entries for deleted files forever.
    The bound grows to twice the loaded graph's files (`graph._LOADED_FILES`).
    ``_file_cache_probe`` and ``_file_cache_store`` are its two halves, for a
    caller that computes the misses elsewhere (``apis._api_uses_for_files``).
    """
    probe = _file_cache_probe(cache, file_path)
    if probe is None:
        return empty()
    key, mtime, full, hit = probe
    if hit is not _MISS:
        return hit
    try:
        src = full.read_bytes()
    except OSError:
        result = empty()
    else:
        result = compute(src, _norm_relpath(file_path))
    _file_cache_store(cache, key, mtime, result, cache_max)
    return result


# What _file_cache_probe answers for a file with no fresh entry.
_MISS: Any = object()


def _file_cache_probe(
    cache: dict[str, tuple[float, Any]], file_path: object
) -> tuple[str, float, Path, Any] | None:
    """``(key, mtime, path, cached result or _MISS)`` of a project file, None for
    a path outside the project or one that cannot be stat'ed."""
    full = _resolve_in_project(file_path)
    if full is None:
        return None
    try:
        mtime = full.stat().st_mtime
    except OSError:
        return None
    key = str(full)
    cached = cache.get(key)
    if cached is not None and cached[0] == mtime:
        return key, mtime, full, cached[1]
    return key, mtime, full, _MISS


def _file_cache_store(
    cache: dict[str, tuple[float, Any]], key: str, mtime: float, result: Any,
    cache_max: int | None = None,
) -> None:
    # Resolved at call time (not a frozen default) so tests can shrink the bound.
    limit = max(_SPAN_CACHE_MAX if cache_max is None else cache_max,
                2 * graph_mod._LOADED_FILES)
    if key not in cache and len(cache) >= limit:
        try:
            cache.pop(next(iter(cache)), None)  # FIFO: drop the oldest entry
        except (StopIteration, RuntimeError):
            pass  # another thread changed the cache meanwhile: it is evicted next time
    cache[key] = (mtime, result)


def _norm_relpath(p: object) -> str:
    s = str(p or "").strip()
    return s[2:] if s.startswith("./") else s


# tree-sitter symbol node-type hints (generic across languages). A node counts as
# a definition only if its type matches one of these AND it names itself — through
# a "name" field, a declarator chain (C/C++) or, in grammars that have neither
# (Kotlin), an identifier child — which filters out look-alikes (function_type,
# class_body, ...).
_TS_SYMBOL_HINTS = (
    "function", "method", "constructor", "class", "struct", "interface",
    "enum", "trait", "module", "object", "type", "subroutine",
    "procedure", "package", "namespace", "record", "protocol",
)
# Hints that must be a whole word of the node type: as a substring "impl" also
# sits in PHP's `simple_parameter` and Kotlin's `simple_identifier`.
_TS_SYMBOL_WORD_HINTS = frozenset({"impl", "mod"})
# NB: no "_expression" (function_expression is a named def) and no "_specifier"
# (C++ class_specifier / struct_specifier / enum_specifier ARE definitions when
# they have a body). The excluded nodes match a hint substring but name a use of a
# symbol, never its definition: a type written in a signature (`React.FC`,
# `io::Result`, Swift `x: Foo`) or a parameter (Scala `class_parameter`).
_TS_NON_SYMBOL_SUFFIXES = (
    "_type", "_body", "_parameters", "_clause",
    "_identifier", "_annotation", "_parameter",
)
# Nodes that match a hint substring ("function"/"type") but are NOT definitions:
# C/C++ calls/sub-declarators (`holds_alternative<T>(x)` -> template_function, a real
# name under a nested function_declarator), and type-level constructs — generic
# parameters (`<T>`, Go `[T any]`), associated-type bindings (`impl Iterator<Item = X>`),
# a Swift tuple member, a TypeScript `x is T` predicate, a Rust struct literal
# (`Foo { a: 1 }`) and a C macro mistaken for a type — that carry a `name` field
# yet name no symbol.
_TS_CALL_TYPES = frozenset({
    "template_function", "template_method", "call_expression", "function_declarator",
    "type_binding", "type_parameter", "constrained_type_parameter",
    "optional_type_parameter", "type_argument", "type_arguments",
    "type_parameter_declaration", "type_predicate", "tuple_type_item",
    "struct_expression", "macro_type_specifier",
})
# Definitions whose grammar gives them a keyword, not a name.
_TS_KEYWORD_NAMES = {
    "init_declaration": "init", "deinit_declaration": "deinit",   # Swift
    "subscript_declaration": "subscript",                          # Swift
    "secondary_constructor": "constructor",                        # Kotlin
    "indexer_declaration": "this[]",                               # C#
}
# C# operators: named by the operator (`operator+`) or the type a conversion
# gives (`operator string`), as C++'s `operator_name` is.
_TS_OPERATOR_TYPES = frozenset({"operator_declaration", "conversion_operator_declaration"})
# Definitions whose name is written with a mark the language calls them by:
# a Rust macro is `name!` (and never answers a lookup of `name`).
_TS_NAME_SUFFIX = {"macro_definition": "!"}
# The child that names a declaration in a grammar without a `name` field (Kotlin:
# `function_declaration > simple_identifier`, `class_declaration > type_identifier`).
_TS_NAME_CHILD_TYPES = frozenset({"simple_identifier", "type_identifier", "identifier"})
# C/C++ declarations with no body of their own: a prototype in a header, a method
# declared in its class. They are spans only when they declare a function.
_TS_PROTOTYPE_TYPES = frozenset({"declaration", "field_declaration"})
# A `.h` file is C to the language pack; with one of these at the start of a line
# it is a C++ header, and the C grammar reads its classes as errors.
_CPP_HEADER_MARK = re.compile(
    rb"^[ \t]*(?:class\s+\w|namespace\b|template\s*<|using\s+namespace\b"
    rb"|(?:public|private|protected)\s*:)", re.M)
# A `.h` file is C to the language pack; with one of these at the start of a
# line it is an Objective-C header (`@interface`, `@protocol`, ...), which the
# C grammar reads as errors. Checked before `_CPP_HEADER_MARK`.
_OBJC_HEADER_MARK = re.compile(
    rb"^[ \t]*@(?:interface|protocol|implementation|class|end|import|property)\b", re.M)
# Parser cache keyed by language name; value is a parser or None (unavailable).
_TS_PARSERS: dict[str, Any] = {}
# The span walk visits every named node, so what it decides per node type is
# cached: whether the type can be a definition (`_ts_is_symbol_type`), and per
# language the ids of the fields it reads (None: the grammar has no such field,
# so the lookup can be skipped).
_TS_SYMBOL_CACHE: dict[str, bool] = {}
_TS_FIELD_NAMES = ("name", "key", "property", "value", "left", "right", "body",
                   "receiver", "type")
_TS_FIELDS: dict[str, dict[str, int | None]] = {}
# The only node types `_ts_anonymous_class` can name.
_TS_ANON_CLASS_TYPES = frozenset({"object_creation_expression", "object_literal", "assignment"})

# --- single-file components: Vue, Svelte, Astro --------------------------------
# The port of the engine's `component.rs`, rule for rule: a component is read
# through its scripts, every other byte blanked to a space (line breaks kept),
# and is itself a definition named after its file, spanning it.
_COMPONENT_EXTS = {".vue": "vue", ".svelte": "svelte", ".astro": "astro"}
_COMPONENT_SCRIPT_TYPES = frozenset({
    "", "module", "text/javascript", "application/javascript", "text/ecmascript",
    "application/ecmascript", "text/typescript", "application/typescript", "ts",
})
_COMPONENT_ATTR = re.compile(
    rb"""([A-Za-z:@][^\s=>/]*)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]*)))?""")


def _component_kind(rel: str) -> str | None:
    """"vue", "svelte" or "astro" for a single-file component, by extension."""
    return _COMPONENT_EXTS.get(Path(rel).suffix.lower())


def _component_attr(tag: bytes, name: str) -> str | None:
    for m in _COMPONENT_ATTR.finditer(tag):
        if m.group(1).decode("utf-8", "replace").lower() == name:
            value = m.group(2) if m.group(2) is not None else (
                m.group(3) if m.group(3) is not None else (m.group(4) or b""))
            return value.decode("utf-8", "replace").strip().lower()
    return None


def _component_tag_end(src: bytes, at: int) -> int:
    quote = None
    while at < len(src):
        b = src[at]
        if quote is not None:
            if b == quote:
                quote = None
        elif b in (0x22, 0x27):
            quote = b
        elif b == 0x3E:
            return at + 1
        at += 1
    return len(src)


def _component_front_matter(src: bytes) -> tuple[int, int] | None:
    at = 3 if src.startswith(b"\xef\xbb\xbf") else 0
    while at < len(src) and src[at] in b" \t\r\n":
        at += 1
    if not src.startswith(b"---", at):
        return None
    nl = src.find(b"\n", at)
    first = len(src) if nl < 0 else nl + 1
    if src[at + 3:first].strip(b" \t\r\n"):
        return None
    line = first
    while line < len(src):
        end = src.find(b"\n", line)
        end = len(src) if end < 0 else end
        if src[line:end].rstrip(b"\r").rstrip(b" \t") == b"---":
            return first, line
        line = end + 1
    return first, len(src)


def _component_opens(low: bytes, at: int, word: bytes) -> bool:
    """Whether a tag named ``word`` opens at ``at`` (`component::opens`)."""
    after = at + len(word)
    return low.startswith(word, at) and (after >= len(low) or low[after] in b" \t\r\n>/")


def _component_template_close(src: bytes, low: bytes, at: int) -> int:
    """The end of the ``<template>`` block that opens at ``at``, the ones nested
    in it counted (`component::template_close`)."""
    depth = 0
    i = at
    while True:
        lt = src.find(b"<", i)
        if lt < 0:
            return len(src)
        if _component_opens(low, lt, b"<template"):
            end = _component_tag_end(src, lt + 9)
            if not src[:end].endswith(b"/>"):
                depth += 1
            i = end
        elif _component_opens(low, lt, b"</template"):
            depth = max(depth - 1, 0)
            i = _component_tag_end(src, lt + 10)
            if depth == 0:
                return i
        else:
            i = lt + 1


def _component_regions(kind: str, src: bytes) -> list[tuple[str, int, int, str | None]]:
    """``(what, from, to, lang)``: each kept script ("script") and what the
    template scanner never reads ("opaque"), in order."""
    out: list[tuple[str, int, int, str | None]] = []
    at = 0
    low = src.lower()
    if kind == "astro":
        fm = _component_front_matter(src)
        if fm is not None:
            out.append(("script", fm[0], fm[1], "typescript"))
            at = min(fm[1] + 3, len(src))
    # (Vue: where the top-level ``<template>`` block ends; a ``<script>`` or
    # ``<style>`` inside it is markup, not a block of the component)
    template_end = 0
    while at < len(src):
        lt = src.find(b"<", at)
        if lt < 0:
            break
        if src.startswith(b"<!--", lt):
            e = src.find(b"-->", lt + 4)
            end = len(src) if e < 0 else e + 3
            out.append(("opaque", lt, end, None))
            at = end
            continue
        if lt < template_end:
            at = lt + 1
            continue
        if kind == "vue" and _component_opens(low, lt, b"<template"):
            template_end = _component_template_close(src, low, lt)
            at = lt + 1
            continue
        for word, script in ((b"<script", True), (b"<style", False)):
            if not low.startswith(word, lt):
                continue
            after = lt + len(word)
            if after < len(src) and src[after] not in b" \t\r\n>/":
                continue
            open_end = _component_tag_end(src, after)
            tag = src[after:max(after, open_end - 1)]
            if tag.endswith(b"/"):
                close = open_end
            else:
                c = low.find(b"</script" if script else b"</style", open_end)
                close = len(src) if c < 0 else c
            end = _component_tag_end(src, close) if close < len(src) else len(src)
            ty = _component_attr(tag, "type")
            if script and (ty is None or ty in _COMPONENT_SCRIPT_TYPES):
                if kind == "astro":
                    lang: str | None = "typescript"
                else:
                    lang = {"ts": "typescript", "typescript": "typescript",
                            "tsx": "tsx"}.get(_component_attr(tag, "lang") or "")
                out += [("opaque", lt, open_end, None), ("script", open_end, close, lang),
                        ("opaque", close, end, None)]
            else:
                out.append(("opaque", lt, end, None))
            at = end
            break
        if at <= lt:
            at = lt + 1
    return out


def _component_lang(kind: str, src: bytes | None) -> str:
    """The language a component's scripts are parsed as (`script_lang`)."""
    if kind == "astro":
        return "typescript"
    lang = "javascript"
    for what, _a, _b, given in _component_regions(kind, src or b""):
        if what == "script" and given == "tsx":
            return "tsx"
        if what == "script" and given:
            lang = given
    return lang


def _component_blank(kind: str, src: bytes) -> bytes:
    """The source as the parser is given it: every byte outside a kept script
    a space, line breaks kept."""
    out = bytearray(b if b in (0x0A, 0x0D) else 0x20 for b in src)
    for what, a, b, _lang in _component_regions(kind, src):
        if what == "script":
            out[a:b] = src[a:b]
    return bytes(out)


def _component_name(rel: str) -> str:
    """Its file's stem in PascalCase (`user-card` → `UserCard`, `+page` →
    `Page`), `Component…` when it would start with a digit or be empty."""
    stem = Path(rel).name
    stem = stem.rsplit(".", 1)[0] if "." in stem else stem
    parts = "".join(c if c.isalnum() else " " for c in stem).split()
    name = "".join(p[:1].upper() + p[1:] for p in parts)
    return f"Component{name}" if not name or name[0] in "0123456789" else name


def _component_span(src: bytes, rel: str) -> tuple[int, int, int, str]:
    n = src.count(b"\n")
    lines = n + 1 if (not src or not src.endswith(b"\n")) else max(n, 1)
    return (1, lines, 1, _component_name(rel))


class _ComponentParser:
    """A parser of a component's scripts: the source is blanked first."""

    def __init__(self, parser: Any, kind: str) -> None:
        self._parser = parser
        self._kind = kind
        self.language = parser.language

    def parse(self, src: bytes) -> Any:
        return self._parser.parse(_component_blank(self._kind, src))


def _ts_parser_for(rel: str, src: bytes | None = None) -> tuple[Any, str | None]:
    """(parser, language) for a path via the optional tree-sitter backend.

    Returns (None, None) when tree-sitter / the language pack is not installed or
    the language is unknown (the ``[treesitter]`` extra; without it the native
    engine's grammars give the spans). Cached per language.
    With ``src``, a ``.h`` file that reads as C++ gets the C++ grammar. A
    Vue, Svelte or Astro component gets its scripts' grammar, wrapped so that
    it parses the scripts alone (``_ComponentParser``).
    """
    try:
        # Build a parser from the core API (Parser + Language) rather than the
        # language pack's get_parser() wrapper — the wrapper's parse() signature
        # has churned across pack releases, while Parser(language).parse(bytes) is
        # stable.
        from tree_sitter import Parser
        from tree_sitter_language_pack import detect_language_from_path, get_language
    except Exception:
        return None, None
    component = _component_kind(rel)
    try:
        lang = (_component_lang(component, src) if component
                else detect_language_from_path(rel))
    except Exception:
        lang = None
    if not lang:
        return None, None
    if lang == "c" and src is not None and rel.lower().endswith(".h") \
            and _OBJC_HEADER_MARK.search(src):
        lang = "objc"
    elif lang == "c" and src is not None and _CPP_HEADER_MARK.search(src):
        lang = "cpp"
    if lang not in _TS_PARSERS:
        if config.offline() and not _grammar_cached(lang):
            # get_language downloads an uncached grammar; offline, do without it
            # (not cached as None, so it is tried once the switch is off)
            return None, None
        try:
            # Some pack releases type get_language's argument as a Literal of
            # every grammar name, while detect_language_from_path returns str.
            _TS_PARSERS[lang] = Parser(get_language(lang))  # type: ignore[arg-type]
        except Exception:
            _TS_PARSERS[lang] = None
    parser = _TS_PARSERS[lang]
    if component and parser is not None:
        return _ComponentParser(parser, component), lang
    return parser, lang


def _grammar_cached(lang: str) -> bool:
    """Whether tree-sitter-language-pack has ``lang`` on disk already. A pack too
    old to say (no ``downloaded_languages``) is trusted, since it then bundles its
    grammars rather than downloading them."""
    try:
        from tree_sitter_language_pack import downloaded_languages
    except ImportError:
        return True
    try:
        return lang in set(downloaded_languages())
    except Exception:  # noqa: BLE001 - a cache probe that fails reads as "not cached"
        return False


# Definitions whose node type has no hint word: C++ `using AsyncResponse =
# AsyncWrapper<Response>;` (not every `alias`: Python's `aliased_import` names a
# module it imports).
# C# `delegate void Cb(…);`, Rust `macro_rules! name`, C# operators.
_TS_SYMBOL_TYPES = frozenset({"alias_declaration", "delegate_declaration", "macro_definition",
                              "operator_declaration", "conversion_operator_declaration"})


def _is_ts_symbol(node_type: str) -> bool:
    t = node_type.lower()
    if t in _TS_CALL_TYPES or t.endswith(_TS_NON_SYMBOL_SUFFIXES):
        return False
    if t in _TS_SYMBOL_TYPES:
        return True
    # Calls/invocations expose the callee under a `name` field but define nothing —
    # Java `method_invocation`, C# `invocation_expression`, Ruby `method_call`, PHP
    # `function_call_expression`, etc. Match by substring so we don't have to
    # enumerate every grammar's spelling (`call_expression` is also caught here).
    if "invocation" in t or "call" in t:
        return False
    if any(h in t for h in _TS_SYMBOL_HINTS):
        return True
    return not _TS_SYMBOL_WORD_HINTS.isdisjoint(t.split("_"))


def _ts_is_symbol_type(node_type: str) -> bool:
    """`_is_ts_symbol`, or a keyword-named definition; cached per type."""
    hit = _TS_SYMBOL_CACHE.get(node_type)
    if hit is None:
        hit = _is_ts_symbol(node_type) or node_type in _TS_KEYWORD_NAMES
        _TS_SYMBOL_CACHE[node_type] = hit
    return hit


def _ts_fields(lang: str, language: Any) -> dict[str, int | None]:
    """Field ids of `_TS_FIELD_NAMES` in a grammar, cached per language."""
    fields = _TS_FIELDS.get(lang)
    if fields is None:
        fields = {}
        for name in _TS_FIELD_NAMES:
            try:
                fields[name] = language.field_id_for_name(name)
            except Exception:  # noqa: BLE001 - an unknown field reads as absent
                fields[name] = None
        _TS_FIELDS[lang] = fields
    return fields


def _ts_field(node: Any, name: str, fields: dict[str, int | None] | None) -> Any:
    """``node.child_by_field_name(name)``; with ``fields`` (from `_ts_fields`) by
    id, and None without a lookup when the grammar has no such field."""
    if fields is None:
        return node.child_by_field_name(name)
    fid = fields.get(name)
    return None if fid is None else node.child_by_field_id(fid)


def _spans_python(src: bytes) -> list[tuple[int, int, int, str]]:
    """Decorator-aware def/class spans from Python source (stdlib ast).

    ``region_start`` includes decorator lines; ``def_line`` is the ``def``/``class``
    line a graph node's ``source_location`` points at.
    """
    spans: list[tuple[int, int, int, str]] = []
    try:
        tree = ast.parse(src)
    except Exception:
        # Source this Python cannot parse (a newer one's syntax: 3.14's
        # `except A, B:`): the native engine's reading of Python, which is the
        # same rule on tree-sitter, rather than no definition at all
        return engine.file_spans(src, "module.py") or spans

    def walk(node: ast.AST, prefix: str) -> None:
        for child in ast.iter_child_nodes(node):
            if isinstance(child, ast.FunctionDef | ast.AsyncFunctionDef | ast.ClassDef):
                qual = f"{prefix}{child.name}"
                def_line = child.lineno
                decos = [d.lineno for d in getattr(child, "decorator_list", [])]
                region_start = min([def_line, *decos])
                end = getattr(child, "end_lineno", def_line) or def_line
                spans.append((region_start, end, def_line, qual))
                walk(child, qual + ".")
            else:
                walk(child, prefix)

    try:
        walk(tree, "")
    except RecursionError:
        pass
    return spans


def _ts_def_line(node: Any) -> int:
    """The line a definition is written on, past the annotations, attributes
    and decorators its grammar puts inside its node (Java, Kotlin, Scala, C#,
    PHP, Swift: ``@Entity`` / ``[Serializable]`` / ``#[Attr]`` above
    ``class X``), as a compiler and Python's ``def`` line give it. A
    ``modifiers`` group of annotations only is passed over too; one with a
    word in it (``public``) is where the definition starts. The region still
    starts at the first annotation. The engine's ``generic::def_line``."""
    def annotation(kind: str) -> bool:
        kind = kind.lower()
        return any(h in kind for h in ("comment", "decorator", "annotation", "attribute"))
    for c in node.children:
        if annotation(c.type):
            continue
        if "modifier" in c.type.lower() and c.child_count > 0:
            first = next((g for g in c.children if not annotation(g.type)), None)
            if first is None:
                continue
            return first.start_point[0] + 1
        return c.start_point[0] + 1
    return node.start_point[0] + 1


def _ts_region_start(child: Any, def_line: int) -> int:
    """Extend a symbol's region upward over its leading doc-comment / decorator /
    annotation / attribute siblings (Go/Java/JS/Rust doc style), mirroring Python's
    decorator-aware region — so a chunk that starts on the doc comment still resolves
    to the symbol it documents (instead of falling outside the span)."""
    start = def_line
    prev = child.prev_named_sibling
    while prev is not None:
        ptype = prev.type.lower()
        if not any(h in ptype for h in ("comment", "decorator", "annotation", "attribute")):
            break
        prev_end = prev.end_point[0] + 1
        if prev_end < start - 1:  # a blank-line gap -> detached, not a doc comment
            break
        start = prev.start_point[0] + 1
        prev = prev.prev_named_sibling
    return start


def _ts_receiver_type(recv: Any) -> str | None:
    """The receiver's type name in a method receiver, e.g. Go ``(c *Client)`` -> ``Client``."""
    stack = list(recv.named_children)
    while stack:
        n = stack.pop(0)
        if n.type == "type_identifier":
            return n.text.decode("utf-8", "replace")
        stack.extend(n.named_children)
    return None


# Expressions whose value is the value they hold: `(f)`, `f as T`, `f satisfies T`, `f!`.
_TS_TRANSPARENT_VALUES = frozenset({
    "parenthesized_expression", "as_expression", "satisfies_expression", "non_null_expression",
})


def _ts_transparent_value(value: Any) -> Any:
    """The value an expression holds when its own value is that value:
    ``((s) => …) as Make`` is the arrow function."""
    while value.type in _TS_TRANSPARENT_VALUES:
        inner = next((c for c in value.named_children if c.type != "comment"), None)
        if inner is None:
            break
        value = inner
    return value


def _ts_bound_function(node: Any,
                       fields: dict[str, int | None] | None = None) -> tuple[str, Any] | None:
    """An *anonymous* function bound to a name, so the binding name becomes the
    qualname (the arrow/closure carries no ``name`` field of its own). Covers
    ``const f = () => …`` / ``var h = func(){}`` (name+value), object properties
    ``{ foo: () => … }`` (key+value), class fields ``handler = (r) => …``
    (property+value) and assignments ``exports.send = function () {…}`` /
    ``res.send = …`` (left+right, named by the member assigned to). ``None`` for
    non-function bindings or a function that already has its own name (handled by
    the normal path). ``fields`` (from `_ts_fields`) only speeds up the lookups."""
    value = _ts_field(node, "value", fields)
    if value is None and _ts_field(node, "right", fields) is None:
        return None  # (no value is bound: most nodes, asked first)
    name = (_ts_field(node, "name", fields)
            or _ts_field(node, "key", fields)
            or _ts_field(node, "property", fields))
    if name is None and value is None:
        left = _ts_field(node, "left", fields)
        if left is not None and left.type == "member_expression":
            left = _ts_field(left, "property", fields)
        name, value = left, _ts_field(node, "right", fields)
    if name is None or value is None or not name.type.endswith("identifier"):
        return None
    value = _ts_transparent_value(value)
    if value.type == "call_expression":
        value = _ts_wrapped_function(value)
        if value is None:
            return None
    vt = value.type.lower()
    # (JS / TS `const Maker = class { … }`: a class expression is bound the same way,
    # by a declaration, unless it writes its type: `let c: I = class { … }` is a value of
    # `I`; an object's property is no name of the module)
    if vt == "class" and (node.type != "variable_declarator"
                          or _ts_field(node, "type", fields) is not None):
        return None
    if vt != "class" and not any(
            h in vt for h in ("function", "arrow", "lambda", "closure", "func")):
        return None
    if vt.endswith("_type"):
        return None  # a type written out (Go `map[string]func() int`), not a function
    if _ts_field(value, "name", fields) is not None:
        return None
    return name.text.decode("utf-8", "replace"), value


# Callees that take a function to run later, not to return a wrapped version of it.
_TS_SCHEDULERS = frozenset({"setTimeout", "setInterval", "setImmediate", "queueMicrotask"})
_TS_FUNCTION_VALUES = frozenset({
    "arrow_function", "function_expression", "function", "generator_function",
})


def _ts_wrapped_function(call: Any) -> Any | None:
    """The function in a one-call wrapper: ``async(function* () {…})``,
    ``wrap(async (req, res) => {…})`` — a plain-named callee given exactly one
    anonymous function. ``users.map(u => …)`` and ``setTimeout(() => …)`` are
    not wrappers."""
    fn = call.child_by_field_name("function")
    args = call.child_by_field_name("arguments")
    if fn is None or args is None or fn.type != "identifier":
        return None
    if fn.text.decode("utf-8", "replace") in _TS_SCHEDULERS:
        return None
    found = [a for a in args.named_children if a.type in _TS_FUNCTION_VALUES]
    if len(found) != 1 or found[0].child_by_field_name("name") is not None:
        return None
    return found[0]


def _ts_anonymous_class(node: Any) -> str | None:
    """The name a class with no name of its own goes by: Java
    ``new Callback<Void>() { … }`` and Kotlin ``object : Callback<T> { … }`` by
    the type they implement (``object : Base() { … }`` too; ``object { … }`` by
    ``Any``), Ruby ``Request = Struct.new(:a) do … end`` by the
    constant it is assigned to."""
    t = node.type
    if t == "object_creation_expression":
        if not any(c.type == "class_body" for c in node.named_children):
            return None
        typ = node.child_by_field_name("type")
        return typ.text.decode("utf-8", "replace") if typ is not None else None
    if t == "object_literal":
        if not any(c.type == "class_body" for c in node.named_children):
            return None
        spec = next((c for c in node.named_children if c.type == "delegation_specifier"), None)
        if spec is None:
            # ``object { … }``: no supertype written, the one it has is ``Any``
            return "Any"
        user = None
        for c in ([] if spec is None else spec.named_children):
            if c.type == "user_type":
                user = c
            elif c.type == "constructor_invocation":
                # ``object : Base() { … }``: the type is in the constructor call
                user = next((u for u in c.named_children if u.type == "user_type"), None)
            if user is not None:
                break
        if user is None or not any(c.type == "class_body" for c in node.named_children):
            return None
        return user.text.decode("utf-8", "replace").split("<", 1)[0]
    if t == "assignment":
        left, right = node.child_by_field_name("left"), node.child_by_field_name("right")
        if (left is not None and left.type == "constant" and right is not None
                and right.type == "call" and right.child_by_field_name("block") is not None):
            return left.text.decode("utf-8", "replace")
    return None


def _ts_declarator_name(node: Any) -> str | None:
    """C/C++ function name, which lives in a declarator chain rather than a ``name``
    field: ``function_definition > function_declarator > identifier /
    qualified_identifier / field_identifier``. ``Session::Get`` -> ``Session.Get``.
    The chain is followed through the wrappers that carry no ``declarator`` field
    (``const T& f()`` is a reference_declarator around the function_declarator)."""
    decl = node.child_by_field_name("declarator")
    for _ in range(8):  # bounded unwrap
        if decl is None:
            return None
        if decl.type in ("identifier", "field_identifier", "destructor_name",
                         "type_identifier", "operator_name"):
            return decl.text.decode("utf-8", "replace")
        if decl.type == "qualified_identifier":
            return decl.text.decode("utf-8", "replace").replace("::", ".")
        kids = decl.named_children
        parenthesized = decl.type == "parenthesized_declarator"
        decl = decl.child_by_field_name("declarator") or next(
            (c for c in kids
             if c.type.endswith("declarator") or c.type == "qualified_identifier"), None)
        if decl is None and parenthesized and kids:
            # (`typedef void (Cb)(int);`: the name in parentheses. A declarator
            # comes first, so `void (CDECL *f)(int)`, whose macro the parser
            # could not read, is still `f`: the engine's order)
            decl = kids[0]
    return None


def _ts_declares_function(node: Any) -> bool:
    """Whether a C/C++ ``declaration`` / ``field_declaration`` declares a function
    (``int f(void);``) rather than a variable or a field."""
    decl = node.child_by_field_name("declarator")
    if node.type == "field_declaration":
        # a function-pointer field is the struct's callable slot
        for _ in range(8):
            if decl is None:
                return False
            if decl.type == "function_declarator":
                return True
            decl = decl.child_by_field_name("declarator") or next(
                (c for c in decl.named_children if c.type.endswith("declarator")), None)
        return False
    # the declarator nearest the name decides: `int *f(void)` declares a
    # function, `int (*g)(int)` a pointer variable (the engine's
    # `generic::declares_function`, which climbs from the name)
    nearest = None
    for _ in range(16):
        if decl is None:
            break
        if decl.type in ("function_declarator", "pointer_declarator",
                         "reference_declarator", "array_declarator"):
            nearest = decl.type
        decl = decl.child_by_field_name("declarator") or next(
            (c for c in decl.named_children if c.type.endswith("declarator")), None)
    return nearest == "function_declarator"


def _ts_braced_initializer(node: Any) -> bool:
    """C++ ``std::function<R(T)> f{[…](T x) { … }};`` as this grammar reads it:
    a ``function_definition`` whose declarator is a bare name (no parameter
    list) and whose "body" is one function, the lambda. A variable with a brace
    initializer, not a function. A real function the parser misread keeps its
    body of statements, and its span. The engine's ``braced_initializer`` is
    the same rule."""
    decl = node.child_by_field_name("declarator")
    body = node.child_by_field_name("body")
    if decl is None or body is None or decl.type != "identifier":
        return False
    stmts = [c for c in body.named_children if "comment" not in c.type]
    return len(stmts) == 1 and stmts[0].type in ("function_definition", "lambda_expression")


def _ts_defaulted_member(node: Any) -> str | None:
    """C++ ``Env::~Env() = default;`` (or ``= delete``) outside a class: an
    out-of-line definition, which this grammar reads as an expression statement
    assigning ``default`` to a call. Its name (``Env.~Env``), else None. The
    native engine's grammar (tree-sitter-cpp 0.23) reads it as the
    ``function_definition`` it is, so `generic.rs` needs no such rule."""
    parent = node.parent
    if parent is None or parent.type not in ("translation_unit", "declaration_list") \
            or node.named_child_count != 1:
        return None
    assign = node.named_children[0]
    if assign.type != "assignment_expression":
        return None
    left, right = assign.child_by_field_name("left"), assign.child_by_field_name("right")
    if left is None or right is None or left.type != "call_expression" \
            or right.type != "identifier" or right.text not in (b"default", b"delete"):
        return None
    callee = left.child_by_field_name("function")
    if callee is None or callee.type != "qualified_identifier":
        return None
    name = callee.child_by_field_name("name")
    while name is not None and name.type == "qualified_identifier":  # `Reader::Reporter::~Reporter`
        name = name.child_by_field_name("name")
    if name is None or name.type not in ("identifier", "destructor_name"):
        return None
    return callee.text.decode("utf-8", "replace").replace("::", ".")


def _ts_macro_statement(node: Any) -> bool:
    """A ``declaration`` whose type is a macro call the parser could not read
    (``TEST_ASSERT_EQUAL(p0, p1, 4);`` followed by another, in a function the
    parser lost): two statements, no declaration."""
    typ = node.child_by_field_name("type")
    return typ is not None and typ.type == "macro_type_specifier" and typ.has_error


_CAPITALS = re.compile(r"[A-Z][A-Z0-9_]{2,}")


def _ts_test_macro_name(node: Any) -> str | None:
    """C++ ``TEST(Suite, Name) { … }``, ``TEST_F(Fixture, Name) { … }``: a
    function with no return type, named in capitals, given two bare names. The
    test is ``Suite.Name``, a method of the fixture when the file defines one."""
    if node.type != "function_definition" or node.child_by_field_name("type") is not None:
        return None
    decl = node.child_by_field_name("declarator")
    if decl is None or decl.type != "function_declarator":
        return None
    name = decl.child_by_field_name("declarator")
    params = decl.child_by_field_name("parameters")
    if name is None or name.type != "identifier" or params is None \
            or not _CAPITALS.fullmatch(name.text.decode("utf-8", "replace")):
        return None
    parts = []
    for p in params.named_children:
        inner = p.named_children
        if p.type != "parameter_declaration" or len(inner) != 1 \
                or inner[0].type != "type_identifier":
            return None
        parts.append(inner[0].text.decode("utf-8", "replace"))
    return ".".join(parts) if len(parts) == 2 else None


def _ts_child_name(node: Any) -> str | None:
    """The name of a declaration whose grammar has no ``name`` field: its keyword
    (Swift ``init``), or its first identifier child (Kotlin)."""
    fixed = _TS_KEYWORD_NAMES.get(node.type)
    if fixed is not None:
        return fixed
    if node.type in _TS_OPERATOR_TYPES:
        return _ts_operator_name(node)
    t = node.type.lower()
    if not t.endswith(("_declaration", "_entry", "type_alias")) or "package" in t:
        return None
    for c in node.named_children:
        if c.type in _TS_NAME_CHILD_TYPES:
            return c.text.decode("utf-8", "replace")
    return None


def _ts_operator_name(node: Any) -> str | None:
    """C# `operator +` -> ``operator+``; `implicit operator string(…)` ->
    ``operator string``."""
    if node.type == "conversion_operator_declaration":
        typ = node.child_by_field_name("type")
        return None if typ is None else "operator " + typ.text.decode("utf-8", "replace")
    # (a word after `operator` keeps its space, and what follows it:
    # `operator true`, `operator checked +`)
    after: list[str] = []
    kinds: list[str] = []
    seen = False
    for c in node.children:
        if seen:
            if c.type == "parameter_list":
                break
            after.append(c.text.decode("utf-8", "replace"))
            kinds.append(c.type)
        seen = seen or c.type == "operator"
    if not after:
        return None
    if not after[0][:1].isascii() or not after[0][:1].isalpha():
        # (C# 14 `void operator +=(T x)`: the grammar reads `+` and leaves the
        # `=` as an error)
        assigning = len(after) > 1 and kinds[1] == "ERROR" and after[1].strip() == "="
        return "operator" + after[0] + ("=" if assigning else "")
    return "operator " + " ".join(after)


_PP_SPACE = b" \t\n\x0c\r"  # what Rust's `is_ascii_whitespace` strips
_PP_ENDS = b";{}],)"  # what ends a statement, a block, an attribute or an item of a list


def _blank_expression_branches(src: bytes) -> bytes:
    """C#: an ``#if`` … ``#else`` … ``#endif`` that opens in the middle of an
    expression or a declaration (the code line before it ends none: ``? null``
    before ``#if NET`` / ``: new A(x)`` / ``#else`` / ``: new A()``) is one
    piece of code written once per configuration; the parser, seeing every
    branch, loses the type around. The source with the directive lines and
    every branch but the first blanked (each byte but a newline or carriage
    return a space), else ``src``. Of a group with one branch only the two
    directive lines go: its lines are part of the expression. A group whose
    first branch leaves a brace open, or closes one it did not open (``#if
    NET`` / ``if (!OperatingSystem.IsBrowser()) {`` / ``#endif``, closed by a
    ``}`` in a later group), is treated the same: the parser, pairing the
    brace inside the group, loses the members after it.

    The native engine's ``parse::blank_expression_branches`` is the same rule.
    """
    if b"#if" not in src:
        return src
    lines = src.split(b"\n")
    blank: list[tuple[int, int]] = []
    # (opened inside an expression, its directive lines, the braces its first
    # branch leaves open)
    stack: list[list[Any]] = []
    last = b""  # the last line of code, without its comment
    for li, line in enumerate(lines):
        t = line.strip(_PP_SPACE)
        if t.startswith(b"#"):
            word = t[1:].lstrip(_PP_SPACE)
            n = 0
            while n < len(word) and word[n:n + 1].isalpha():
                n += 1
            word = word[:n]
            if word == b"if":
                inside = bool(last) and last[-1:] not in _PP_ENDS
                stack.append([inside, [li], 0])
            elif word in (b"elif", b"else"):
                if stack:
                    stack[-1][1].append(li)
            elif word == b"endif":
                if stack:
                    inside, directives, opened = stack.pop()
                    if inside or opened:
                        blank.append((directives[0], directives[0]))
                        blank.append((directives[1] if len(directives) >= 2 else li, li))
            continue
        cut = t.find(b"//")
        code = (t if cut < 0 else t[:cut]).rstrip(_PP_SPACE)
        if code:
            last = code
            opened = code.count(b"{") - code.count(b"}")
            for g in stack:
                if len(g[1]) == 1:
                    g[2] += opened
    if not blank:
        return src
    for lo, hi in blank:
        for i in range(lo, hi + 1):
            lines[i] = bytes(c if c == 0x0D else 0x20 for c in lines[i])
    return b"\n".join(lines)



# Kotlin's modifiers, which may stand before and after `external`.
_KOTLIN_MODIFIERS = (
    rb"public|private|internal|protected|abstract|open|final|sealed|data|inline|value|"
    rb"expect|actual|annotation|enum|inner|override|lateinit|const|suspend|operator|"
    rb"infix|tailrec|companion")
_KOTLIN_EXTERNAL = re.compile(
    rb"(?m)^[ \t]*(?:@[A-Za-z_][A-Za-z0-9_.]*(?:\([^()\n]*\))?[ \t]+)*"
    rb"(?:(?:" + _KOTLIN_MODIFIERS + rb")[ \t]+)*(external)[ \t]+"
    rb"(?:(?:" + _KOTLIN_MODIFIERS + rb"|fun)[ \t]+)*"
    rb"(?:class|interface|object|fun|val|var|typealias)\b")


def _blank_kotlin_external(src: bytes) -> bytes:
    """Kotlin: `internal external interface RegExpMatch { … }` with `external` blanked.

    `external` says a declaration is implemented outside Kotlin and nothing
    about its name or members, but the native engine's Kotlin grammar reads
    `internal external interface A { … }` followed by another such declaration
    as infix expressions and loses the type. Each `external` among a
    declaration's modifiers becomes spaces (bytes and lines stay where they
    were). The engine's `parse::blank_kotlin_external` is the same rule.
    """
    if b"external" not in src:
        return src
    out: bytearray | None = None
    for m in _KOTLIN_EXTERNAL.finditer(src):
        if out is None:
            out = bytearray(src)
        out[m.start(1):m.end(1)] = b" " * (m.end(1) - m.start(1))
    return bytes(out) if out is not None else src


_CLASS_MACRO = re.compile(
    rb"\b(?:class|struct|union)[ \t]+([A-Z][A-Z0-9_]{2,})[ \t]+[A-Za-z_][A-Za-z0-9_]*"
    rb"[ \t\r\n]*(?:\{|:[^:]|final\b)")


def _blank_class_macros(src: bytes) -> bytes:
    """C, C++: `class LEVELDB_EXPORT Env {` with the macro blanked.

    A macro between the keyword and the name is nothing to the language once
    expanded, but the parser takes it for the type's name and the rest for a
    function, so the members belong to no class. Each byte of the macro becomes
    a space (bytes and lines stay where they were). The engine's
    `parse::blank_class_macros` is the same rule.
    """
    out: bytearray | None = None
    for m in _CLASS_MACRO.finditer(src):
        if out is None:
            out = bytearray(src)
        out[m.start(1):m.end(1)] = b" " * (m.end(1) - m.start(1))
    return bytes(out) if out is not None else src


_ANNOTATION_MACRO = re.compile(
    rb"(?m)^([^#\n]*?)([A-Za-z_][A-Za-z0-9_]*|\)|\])(?:[ \t]+|[ \t]*\r?\n[ \t]*)"
    rb"([A-Z][A-Z0-9_]{2,}[ \t]*\(([^()\n]*)\))[ \t]*(?:;|\{|=|,|(:)(?:[^:]|$))")
# Words a declarator name is never: what stands before a call statement
# (`return FOO(x);`) and the words of a type (`static int ADD(int a);`).
_NOT_DECLARATOR = frozenset(
    b"return case throw else do goto co_return co_yield co_await sizeof alignof new delete "
    b"typedef using namespace struct class union enum if while for switch catch int char void "
    b"long short unsigned signed float double bool auto static inline extern volatile constexpr "
    b"consteval constinit virtual explicit register mutable thread_local friend operator "
    b"template typename public private protected const override final noexcept".split())
# Of those, the words that end a function's declarator (`void g() const LOCKS_EXCLUDED(mu)`).
_AFTER_PARAMS = frozenset((b"const", b"override", b"final", b"noexcept"))
_LOOKBACK = 2000  # how far back the `(` a parameter list opens with is looked for
_CONTROL = frozenset(
    b"if while for switch catch return sizeof alignof decltype typeof defined".split())
# A macro alone on an indented line, before a line that starts with a call.
_STATEMENT_MACRO = re.compile(
    rb"(?m)^[ \t]+([A-Z][A-Z0-9_]{2,})[ \t]*\r?\n[ \t]*[A-Za-z_][A-Za-z0-9_]*[ \t]*\(")
_PARAM_DECL = re.compile(rb"[A-Za-z_][A-Za-z0-9_]*[ \t*&]+[A-Za-z_]")


def _blank_annotation_macros(src: bytes) -> bytes:
    """C, C++: `int count GUARDED_BY(mu);` and `void f() REQUIRES(mu);` with the
    macro blanked.

    An all-capital macro written after a declaration's name or parameters
    (clang's thread-safety annotations, `ABSL_GUARDED_BY`) expands to an
    attribute, but the parser takes it for the declarator: the field is lost
    and a function named after the macro is made up. A macro counts when what
    stands before it is a declarator name (an identifier after a type, not a
    keyword) or a parameter list (`)` not closing an `if`, a `while`, …),
    optionally followed by `const` / `override` / `noexcept`, on its line or
    at the start of the next, and when its
    arguments declare no parameter (`ADD(int a)` is a function). Each byte of
    the macro becomes a space. So does a macro alone on an indented line
    before a line that starts with a call (Unity's `EXPECT_ABORT_BEGIN` /
    `TEST_ASSERT(0);`, Qt's `Q_OBJECT` / `Window(int w);`): a statement or
    nothing once expanded, which the parser takes for the type of a
    declaration the next line would be. The engine's
    `parse::blank_annotation_macros` is the same rule.
    """
    if b"(" not in src:
        return src
    out: bytearray | None = None
    for m in _STATEMENT_MACRO.finditer(src):
        if out is None:
            out = bytearray(src)
        out[m.start(1):m.end(1)] = b" " * (m.end(1) - m.start(1))
    for m in _ANNOTATION_MACRO.finditer(src):
        before, word, args = m.group(1).rstrip(b" \t"), m.group(2), m.group(4)
        close = m.start(2)  # where the `)` of a parameter list is
        if _PARAM_DECL.search(args):
            continue
        if word in _AFTER_PARAMS:
            if not before.endswith(b")"):
                continue
            word, close = b")", m.start(1) + len(before) - 1
        elif word not in (b")", b"]"):
            # (`]`: an array's declarator, `int stats_[4] GUARDED_BY(mu);`)
            if word in _NOT_DECLARATOR or not before or before[-1:] not in \
                    b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_*&>":
                continue
        # (`:` only after a parameter list: a constructor's mem-initializers,
        # `explicit MutexLock(Mutex* mu) EXCLUSIVE_LOCK_FUNCTION(mu) : mu_(mu)`)
        if m.group(5) and word != b")":
            continue
        if word == b")":
            # the word before the `(` this closes, on this line or one above
            # (`Status Recover(VersionEdit* edit,` / `bool* save)` / `REQUIRES(mu);`)
            before = src[max(0, close - _LOOKBACK):close]
            depth, i = 1, len(before) - 1
            while i >= 0 and depth:
                if before[i:i + 1] == b")":
                    depth += 1
                elif before[i:i + 1] == b"(":
                    depth -= 1
                i -= 1
            if depth:
                continue
            head = before[:i + 1].rstrip(b" \t")
            k = len(head)
            while k > 0 and (head[k - 1:k].isalnum() or head[k - 1:k] in (b"_", b":", b"~")):
                k -= 1
            callee = head[k:].rsplit(b":", 1)[-1]
            if not callee or callee in _CONTROL:
                continue
        if out is None:
            out = bytearray(src)
        out[m.start(3):m.end(3)] = b" " * (m.end(3) - m.start(3))
    return bytes(out) if out is not None else src


# A declaration's header (words and pointers only) and the name after it, on
# its line or at the start of the next: `static void ngx_libc_cdecl f(`,
# `u_char * ngx_cdecl` / `ngx_sprintf(`.
_DECLARATOR_HEADER = re.compile(
    rb"(?m)^([ \t]*[A-Za-z_][A-Za-z0-9_ \t*]*?)(?:[ \t*]|\r?\n)([A-Za-z_][A-Za-z0-9_]*)[ \t]*\(")
# Words of a declaration's header that are no type.
_DECL_QUALIFIERS = frozenset(
    b"static extern inline const volatile register restrict _Noreturn __inline __inline__ "
    b"__forceinline _Thread_local thread_local constexpr consteval constinit virtual "
    b"explicit friend mutable".split())
_DECL_PRIMITIVES = frozenset(
    b"void char short int long float double signed unsigned bool _Bool wchar_t char8_t "
    b"char16_t char32_t".split())
_DECL_TAGS = frozenset((b"struct", b"union", b"enum", b"class"))
_DECL_WORD = re.compile(rb"[A-Za-z_][A-Za-z0-9_]*|\*")


def _declarator_junk(header: bytes) -> list[tuple[int, int]] | None:
    """The words of a declaration's header that are neither its type nor a
    qualifier, as (start, end) in `header`; None when it is no declaration."""
    words = [(m.group(), m.start(), m.end()) for m in _DECL_WORD.finditer(header)]
    typed = False      # a primitive or a `struct X` is the type
    candidates: list[tuple[int, int, bool]] = []  # (start, end, after a pointer)
    star = False
    i = 0
    while i < len(words):
        w, a, b = words[i]
        if w == b"*":
            if not (typed or candidates):
                return None
            star = True
        elif w in _DECL_TAGS:
            if i + 1 == len(words) or words[i + 1][0] == b"*":
                return None
            typed, i = True, i + 1
        elif w in _DECL_PRIMITIVES:
            typed = True
        elif w in _NOT_DECLARATOR and w not in _DECL_QUALIFIERS:
            return None
        elif w not in _DECL_QUALIFIERS:
            candidates.append((a, b, star))
        i += 1
    if typed:
        junk = [(a, b) for a, b, _ in candidates]
    else:
        # the type is the last word no pointer comes before
        before = [c for c in candidates if not c[2]]
        if not before:
            return None
        junk = [(a, b) for a, b, _ in candidates if (a, b, False) != before[-1]]
    return junk if 0 < len(junk) <= 2 else None


def _declares_parameters(src: bytes, open_at: int) -> bool:
    """Whether the `(` at `open_at` opens a parameter list: its arguments are
    none, `void`, `...` or declare a name, and a `;` or `{` comes after."""
    depth, i, end = 0, open_at, min(len(src), open_at + _LOOKBACK)
    while i < end:
        c = src[i:i + 1]
        if c == b"(":
            depth += 1
        elif c == b")":
            depth -= 1
            if not depth:
                break
        elif c in b";{}":
            return False
        i += 1
    else:
        return False
    args = src[open_at + 1:i].strip()
    if args not in (b"", b"void") and b"..." not in args and not _PARAM_DECL.search(args):
        return False
    rest = src[i + 1:i + 1 + _LOOKBACK].lstrip()
    return rest[:1] in (b";", b"{")


def _blank_declarator_macros(src: bytes) -> bytes:
    """C, C++: `static void ngx_libc_cdecl f(void *p);` and `u_char * ngx_cdecl`
    above `ngx_sprintf(…) {` with the macro word blanked.

    A calling-convention, export or inline macro between a declaration's type
    and its name (nginx's `ngx_cdecl`, `ngx_inline`; `WINAPI`) is not always
    in capitals, and before preprocessing the grammar cannot read it: the
    header becomes a declaration of its own and a prototype a call, or its
    error recovery swallows the functions after it. A header counts when it
    is words and pointers only, on the name's line or the line above, not a
    preprocessor line or its continuation, and its parentheses declare
    parameters (none, `void`, `...` or a typed name) before a `;` or `{`.
    Its type is its primitive words or `struct X`, else the last word no
    pointer comes before; the qualifiers (`static`, `const`, …) stay; each
    other word, at most two, becomes spaces. The engine's
    `parse::blank_declarator_macros` is the same rule.
    """
    if b"(" not in src:
        return src
    out: bytearray | None = None
    for m in _DECLARATOR_HEADER.finditer(src):
        name = m.group(2)
        if name in _NOT_DECLARATOR or name in _DECL_PRIMITIVES:
            continue
        start = m.start(1)
        prev = src[max(0, start - 3):start]
        prev = prev[:-2] if prev.endswith(b"\r\n") else prev[:-1]
        if prev.endswith(b"\\"):
            continue  # (a line of a `#define`)
        header = src[start:m.start(2)]
        junk = _declarator_junk(header)
        if not junk or not _declares_parameters(src, m.end() - 1):
            continue
        if out is None:
            out = bytearray(src)
        for a, b in junk:
            out[start + a:start + b] = b" " * (b - a)
    return bytes(out) if out is not None else src


def _blank_define_comments(src: bytes) -> bytes:
    """C, C++: a `/* … */` comment on a line of a `#define` that goes on (ends
    with `\\`) blanked: the grammar ends the macro at the comment, and the rest
    of its body is read as code that swallows the declaration after it
    (nginx's `+ 1 /* space */ \\`). Each byte of the comment becomes a space;
    a comment that spans lines, or a line with a quote, is left as it is.
    The engine's `parse::blank_define_comments` is the same rule.
    """
    if b"/*" not in src or b"#" not in src:
        return src
    out: bytearray | None = None
    directive = False
    pos = 0
    for line in src.splitlines(keepends=True):
        body = line.rstrip(b"\r\n")
        if not directive and body.lstrip(b" \t").startswith(b"#"):
            directive = True
        goes_on = directive and body.endswith(b"\\")
        if goes_on and b"/*" in body and b'"' not in body and b"'" not in body:
            i = body.find(b"/*")
            while i >= 0:
                j = body.find(b"*/", i + 2)
                if j < 0:
                    break
                if out is None:
                    out = bytearray(src)
                out[pos + i:pos + j + 2] = b" " * (j + 2 - i)
                i = body.find(b"/*", j + 2)
        directive = goes_on
        pos += len(line)
    return bytes(out) if out is not None else src


def _blank_duplicate_branches(src: bytes) -> bytes:
    """C, C++: an ``#if`` … ``#elif``/``#else`` … ``#endif`` whose every branch
    leaves the same number of braces open (not none) is one piece of code
    written once per configuration (``if (error_code) {`` under ``#if`` and
    again under ``#else``, closed once after ``#endif``); the parser, seeing every
    branch, would swallow the rest of the file into the function around. The
    source with the directive lines and every branch but the first blanked
    (each byte but a newline or carriage return a space), else ``src``.

    The native engine's ``parse::blank_duplicate_branches`` is the same rule.
    """
    if b"#" not in src:
        return src
    lines: list[tuple[int, int]] = []
    start = 0
    for i, b in enumerate(src):
        if b == 0x0A:
            lines.append((start, i))
            start = i + 1
    if start < len(src):
        lines.append((start, len(src)))
    stack: list[tuple[list[int], list[list[int]]]] = []  # (directives, [[first, delta]])
    blank: list[tuple[int, int]] = []
    in_comment = False
    continued = False
    for li, (lo, hi) in enumerate(lines):
        line = src[lo:hi]
        was_continued = continued
        continued = line.endswith(b"\\") or line.endswith(b"\\\r")
        if was_continued:
            continue
        trimmed = line.lstrip(_PP_SPACE)
        if not in_comment and trimmed[:1] == b"#":
            rest = trimmed[1:].lstrip(_PP_SPACE)
            n = 0
            while n < len(rest) and (65 <= rest[n] <= 90 or 97 <= rest[n] <= 122):
                n += 1
            word = rest[:n]
            if word in (b"if", b"ifdef", b"ifndef"):
                stack.append(([li], [[li + 1, 0]]))
            elif word in (b"elif", b"else", b"elifdef", b"elifndef"):
                if stack:
                    stack[-1][0].append(li)
                    stack[-1][1].append([li + 1, 0])
            elif word == b"endif":
                if stack:
                    directives, branches = stack.pop()
                    first = branches[0][1]
                    if len(branches) >= 2 and first != 0 and all(b[1] == first for b in branches):
                        blank.extend((d, d) for d in directives)
                        blank.append((li, li))
                        for a, b in zip(directives[1:], directives[2:], strict=False):
                            blank.append((a + 1, b - 1))
                        if len(directives) >= 2:
                            blank.append((directives[-1] + 1, li - 1))
                    if stack:
                        stack[-1][1][-1][1] += first
            continue
        delta = 0
        i = 0
        while i < len(line):
            c = line[i]
            if in_comment:
                if c == 0x2A and line[i + 1:i + 2] == b"/":
                    in_comment = False
                    i += 1
            elif c == 0x2F and line[i + 1:i + 2] == b"/":
                break
            elif c == 0x2F and line[i + 1:i + 2] == b"*":
                in_comment = True
                i += 1
            elif c in (0x22, 0x27):
                i += 1
                while i < len(line) and line[i] != c:
                    if line[i] == 0x5C:
                        i += 1
                    i += 1
            elif c == 0x7B:
                delta += 1
            elif c == 0x7D:
                delta -= 1
            i += 1
        if stack:
            stack[-1][1][-1][1] += delta
    if not blank:
        return src
    out = bytearray(src)
    last = len(lines) - 1
    for a, b in blank:
        for lo, hi in lines[a:min(b, last) + 1]:
            for k in range(lo, hi):
                if out[k] != 0x0D:
                    out[k] = 0x20
    return bytes(out)


# Objective-C: a line that is only a macro in capitals (`NS_ASSUME_NONNULL_BEGIN`,
# `NS_HEADER_AUDIT_BEGIN(nullability)`, `API_AVAILABLE(ios(13.0))` above an
# `@interface`) expands to attributes or to nothing, and before preprocessing
# the grammar reads it as the type of a declaration that swallows what follows
# (the engine's `parse::blank_objc_macro_lines`, the same rule).
_OBJC_MACRO_LINE = re.compile(
    rb"^[ \t]*[A-Z][A-Z0-9]*_[A-Z0-9_]*(?:[ \t]*\((?:[^()\n]|\([^()\n]*\))*\))?[ \t]*\r?$",
    re.M)


def _blank_objc_macro_lines(src: bytes) -> bytes:
    """Each line `_OBJC_MACRO_LINE` matches, as spaces (its length kept)."""
    return _OBJC_MACRO_LINE.sub(lambda m: re.sub(rb"[^\r]", b" ", m.group(0)), src)


# Objective-C: the definitions its grammar gives no `name` field (the engine's
# `lang/objc.rs`, the same rule). A class's `@interface` and `@implementation`
# are the class (its declaration and its definition, as a C prototype and its
# function are); a category (`@interface Cart (Totals)`) or an extension
# (`@interface Cart ()`) adds to the class and is named by it; a `@protocol`
# by its name; a method by its selector (`priceOf:withTax:`). A forward
# declaration (`@class A;`, `@protocol P;`), a `@property` and the instance
# variables define no span.
_OBJC_CLASSES = frozenset({"class_interface", "class_implementation"})
_OBJC_METHODS = frozenset({"method_declaration", "method_definition"})
_OBJC_NODES = _OBJC_CLASSES | _OBJC_METHODS | frozenset({"implementation_definition",
    "protocol_declaration", "class_declaration", "protocol_forward_declaration",
    "property_declaration", "instance_variables"})


def _objc_selector(node: Any) -> str | None:
    """A method's selector: each keyword with a colon per parameter
    (`priceOf:withTax:`, `foo::`), or its one word (`total`). A word after the
    first that takes no parameter is a macro (`init NS_DESIGNATED_INITIALIZER`)."""
    parts: list[str] = []
    named = node.named_children
    for i, c in enumerate(named):
        if c.type == "identifier":
            takes = i + 1 < len(named) and named[i + 1].type == "method_parameter"
            if not parts or takes:
                parts.append(c.text.decode("utf-8", "replace"))
        elif c.type == "method_parameter":
            if not parts:
                return None
            parts.append(":")
    return "".join(parts) or None


def _objc_definition(node: Any) -> str | None:
    """The name an Objective-C definition of `_OBJC_NODES` defines, or None."""
    t = node.type
    if t == "implementation_definition":
        # (a method of an `@implementation` is wrapped in one: the wrapper,
        # whose siblings are the comments above, is the definition's node)
        method = next((c for c in node.named_children if c.type == "method_definition"), None)
        return _objc_selector(method) if method is not None else None
    if t in _OBJC_METHODS:
        return _objc_selector(node)
    if t in _OBJC_CLASSES or t == "protocol_declaration":
        first = next((c for c in node.named_children if c.type == "identifier"), None)
        return first.text.decode("utf-8", "replace") if first is not None else None
    return None


# Elixir: a definition is a macro call whose `target` is its definer (the
# engine's `lang/elixir.rs`, the same rule): a module named by its alias
# (`defimpl P, for: T` is `P.T`), a function by its head.
_EX_MODULES = frozenset({"defmodule", "defprotocol", "defimpl"})
_EX_FUNCTIONS = frozenset({"def", "defp", "defmacro", "defmacrop", "defguard", "defguardp",
                           "defdelegate"})


# The module attributes that say something of the definition below them: its
# region starts at them, as at a doc comment (the engine's
# `elixir::region_start_in`).
_EX_DEF_ATTRIBUTES = frozenset({"doc", "spec", "impl", "deprecated", "since"})


def _ex_region_start(child: Any, def_line: int) -> int:
    """`_ts_region_start`, with `@doc` / `@spec` / `@impl` above a definition
    read as its own, as a doc comment is."""
    start = def_line
    prev = child.prev_named_sibling
    while prev is not None:
        own = "comment" in prev.type
        if prev.type == "unary_operator":
            op, operand = prev.child_by_field_name("operator"), prev.child_by_field_name("operand")
            target = operand.child_by_field_name("target") \
                if operand is not None and operand.type == "call" else operand
            own = (op is not None and op.text == b"@" and target is not None
                   and target.type == "identifier"
                   and target.text.decode("utf-8", "replace") in _EX_DEF_ATTRIBUTES)
        if not own or prev.end_point[0] + 1 < start - 1:
            break
        start = prev.start_point[0] + 1
        prev = prev.prev_named_sibling
    return start


def _ex_head_name(head: Any) -> str | None:
    """The name of an Elixir function head: `f(x)`, `f`, `f(x) when g(x)`."""
    if head.type == "identifier":
        return head.text.decode("utf-8", "replace")
    if head.type == "call":
        target = head.child_by_field_name("target")
        if target is not None and target.type == "identifier":
            return target.text.decode("utf-8", "replace")
        return None
    if head.type == "binary_operator":
        op = head.child_by_field_name("operator")
        left = head.child_by_field_name("left")
        if op is not None and op.text == b"when" and left is not None:
            return _ex_head_name(left)
    return None


def _ex_definition(node: Any) -> str | None:
    """The name an Elixir definer's call defines, or None for any other call."""
    target = node.child_by_field_name("target")
    if target is None or target.type != "identifier":
        return None
    word = target.text.decode("utf-8", "replace")
    if word not in _EX_MODULES and word not in _EX_FUNCTIONS:
        return None
    args_node = next((c for c in node.named_children if c.type == "arguments"), None)
    args = args_node.named_children if args_node is not None else []
    if not args:
        return None
    first = args[0]
    if word not in _EX_MODULES:
        return _ex_head_name(first)
    if first.type != "alias":
        return None
    name = first.text.decode("utf-8", "replace")
    if word == "defimpl":
        # `defimpl Size, for: Map`: the module `Size.Map`
        for kw in (a for a in args if a.type == "keywords"):
            for pair in kw.named_children:
                key, value = pair.child_by_field_name("key"), pair.child_by_field_name("value")
                if key is not None and value is not None and value.type == "alias" \
                        and key.text.decode("utf-8", "replace").strip().rstrip(":") == "for":
                    return f"{name}.{value.text.decode('utf-8', 'replace')}"
    return name


def _spans_treesitter(src: bytes, rel: str) -> list[tuple[int, int, int, str]]:
    """def/class/etc. spans for any tree-sitter-supported language (optional dep).

    Generic: a named node whose type hints at a definition and that exposes a
    ``name`` field becomes a span ``(region_start, end, def_line, qualname)``,
    where ``region_start`` absorbs leading doc-comment/decorator/annotation lines
    and the qualname chains enclosing named symbols. Empty when the tree-sitter
    backend or the language is unavailable (caller then uses the point heuristic).
    """
    parser, lang = _ts_parser_for(rel, src)
    if parser is None:
        # No Python tree-sitter (or no grammar, offline): the native engine's
        # compiled-in grammars answer with the same rule (none when it is missing).
        return engine.file_spans(src, rel) or []
    try:
        # (C, C++: an `#if` written once per configuration is parsed once)
        parsed = src
        if lang in ("c", "cpp"):
            # (and `class EXPORT_MACRO Name {` without the macro)
            # (and `int n GUARDED_BY(mu);` without the macro)
            # (and `static void ngx_libc_cdecl f(void *p);` without the macro word,
            # and a `#define` with a comment inside read to its end)
            parsed = _blank_duplicate_branches(_blank_declarator_macros(
                _blank_annotation_macros(_blank_class_macros(_blank_define_comments(src)))))
        elif lang == "csharp":
            # (C#: an `#if` in the middle of an expression is parsed once)
            parsed = _blank_expression_branches(src)
        elif lang == "kotlin":
            # (Kotlin: `internal external interface A { … }` without `external`)
            parsed = _blank_kotlin_external(src)
        elif lang == "objc":
            # (Objective-C: `NS_ASSUME_NONNULL_BEGIN` on its own line without it)
            parsed = _blank_objc_macro_lines(src)
        root = parser.parse(parsed).root_node
    except Exception:
        return []
    spans: list[tuple[int, int, int, str]] = []
    fields = _ts_fields(lang or "", parser.language)
    f_name, f_body, f_recv, f_type = (fields["name"], fields["body"],
                                      fields["receiver"], fields["type"])
    f_value, f_left = fields["value"], fields["left"]
    symbol_cache = _TS_SYMBOL_CACHE

    def add(child: Any, qual: str) -> None:
        def_line = _ts_def_line(child)
        end = child.end_point[0] + 1
        spans.append((_ts_region_start(child, child.start_point[0] + 1), end, def_line, qual))

    # Every check below is the one the generic rules make; they are only ordered
    # so that a node pays for the lookups that can still change the answer.
    def walk(node: Any, prefix: str) -> None:
        for child in node.named_children:
            t = child.type
            if not child.child_count:
                # a leaf has no fields and no children: only a keyword-named
                # definition can come of it
                kname = _TS_KEYWORD_NAMES.get(t)
                if kname is not None:
                    add(child, f"{prefix}{kname}")
                continue
            if t == "call" and lang == "elixir" \
                    and (ex_name := _ex_definition(child)) is not None:
                qual = f"{prefix}{ex_name}"
                def_line = _ts_def_line(child)
                spans.append((_ex_region_start(child, def_line), child.end_point[0] + 1,
                              def_line, qual))
                walk(child, qual + ".")
                continue
            if lang == "objc" and t in _OBJC_NODES:
                objc_name = _objc_definition(child)
                if objc_name is not None:
                    qual = f"{prefix}{objc_name}"
                    add(child, qual)
                    # (into the method a wrapper holds, not the wrapper again)
                    inner = child if t != "implementation_definition" else next(
                        c for c in child.named_children if c.type == "method_definition")
                    walk(inner, qual + ".")
                elif t == "implementation_definition":
                    walk(child, prefix)
                continue
            is_sym = symbol_cache.get(t)
            if is_sym is None:
                is_sym = _ts_is_symbol_type(t)
            kname = _TS_KEYWORD_NAMES.get(t)
            if kname is not None:
                # a keyword-named definition (Swift `subscript`, whose `name`
                # field is its result type)
                qual = f"{prefix}{kname}"
                add(child, qual)
                walk(child, qual + ".")
                continue
            name_node = child.child_by_field_id(f_name) \
                if is_sym and f_name is not None else None
            if name_node is not None and t.endswith("_specifier") \
                    and (f_body is None or child.child_by_field_id(f_body) is None):
                # C/C++ `struct config cfg` in a signature, or a forward
                # declaration: the type is named here, not defined
                walk(child, prefix)
            elif name_node is not None and t == "mod_item" \
                    and (f_body is None or child.child_by_field_id(f_body) is None):
                pass  # Rust `mod foo;` names a file, it defines nothing here
            elif name_node is not None:
                base = name_node.text.decode("utf-8", "replace")
                if lang == "cpp" and t == "namespace_definition":
                    # `namespace A::inline B`: inline is not part of B's name.
                    base = base.replace("::inline ", ".").replace("::", ".")
                # (C# 14: an operator in an `extension` block is read as a local
                # function named `operator`, its symbol left as an error)
                symbol = name_node.next_sibling
                if (t == "local_function_statement" and base == "operator"
                        and symbol is not None and symbol.type == "ERROR"):
                    base += symbol.text.decode("utf-8", "replace").strip()
                base += _TS_NAME_SUFFIX.get(t, "")
                # Go method: prefix the receiver's type
                recv = child.child_by_field_id(f_recv) if f_recv is not None else None
                if recv is not None and (rt := _ts_receiver_type(recv)):
                    base = f"{rt}.{base}"
                qual = f"{prefix}{base}"
                add(child, qual)
                if "enum" in t:
                    # Swift `case a, b, c`: one definition per name
                    for other in child.children_by_field_name("name")[1:]:
                        add(child, prefix + other.text.decode("utf-8", "replace"))
                walk(child, qual + ".")
            elif is_sym and f_type is not None and "impl" in t.lower() \
                    and (type_node := child.child_by_field_id(f_type)) is not None:
                # Rust `impl Pool { ... }`: no `name` field, but the `type` field
                # contributes to the qualname chain (so methods read `Pool.acquire`)
                # without a span. Restricted to impl-like nodes so a C++
                # function_definition's `type` (its return type) isn't mistaken for one.
                # Strip generics: `impl ConfigBuilder<X>` -> `ConfigBuilder.`, not the
                # full `ConfigBuilder<X>.`.
                base = type_node.child_by_field_id(f_type) or type_node
                walk(child, f"{prefix}{base.text.decode('utf-8', 'replace')}.")
            elif t == "function_definition" and lang in ("c", "cpp") \
                    and _ts_braced_initializer(child):
                # `std::function<R(T)> f{[…](T x) { … }};`: a variable whose
                # value is a lambda, which this grammar reads as a definition
                walk(child, prefix)
            elif (is_sym or (t in _TS_PROTOTYPE_TYPES
                             and _ts_declares_function(child)
                             and not _ts_macro_statement(child))) \
                    and (dname := (_ts_test_macro_name(child)
                                   or _ts_declarator_name(child))) is not None:
                # C/C++ function/method: the name lives in the declarator chain
                qual = f"{prefix}{dname}"
                add(child, qual)
                walk(child, qual + ".")
            elif is_sym and (kname := _ts_child_name(child)) is not None:
                # no `name` field in this grammar (Kotlin), or a keyword-named
                # definition (Swift `init`)
                qual = f"{prefix}{kname}"
                add(child, qual)
                walk(child, qual + ".")
            elif t == "expression_statement" and lang == "cpp" \
                    and (dname := _ts_defaulted_member(child)) is not None:
                # `Env::~Env() = default;`, which this grammar reads as an assignment
                add(child, f"{prefix}{dname}")
            elif t in _TS_ANON_CLASS_TYPES and (anon := _ts_anonymous_class(child)) is not None:
                # a class with no name of its own: named by what it implements
                qual = f"{prefix}{anon}"
                add(child, qual)
                walk(child, qual + ".")
            elif child.child_count >= 2 and (
                    (f_value is not None and child.child_by_field_id(f_value) is not None)
                    or (f_left is not None and child.child_by_field_id(f_left) is not None)) \
                    and (bound := _ts_bound_function(child, fields)) is not None:
                # anonymous function bound to a name: `const f = () => …`. It takes
                # two children, one of them a `value` or a `left`.
                bname, fn = bound
                qual = f"{prefix}{bname}"
                def_line = fn.start_point[0] + 1
                end = fn.end_point[0] + 1
                spans.append((def_line, end, def_line, qual))
                walk(fn, qual + ".")
            else:
                walk(child, prefix)

    try:
        walk(root, "")
    except RecursionError:
        pass
    if _component_kind(rel):
        # (the component itself, named after its file and spanning it)
        spans.append(_component_span(src, rel))
    return spans


# --- test code that lives in a source file ------------------------------------
# Rust keeps unit tests next to the code: `#[cfg(test)] mod tests { … }` and
# `#[test] fn …`. No path rule can tell those from production code, so the span
# engine marks their line ranges. Per file, (path, mtime)-cached like the spans.
_TEST_REGION_CACHE: dict[str, tuple[float, list[tuple[int, int]]]] = {}


def _rust_attributes(node: Any) -> list[str]:
    """Texts of the `#[...]` attributes stacked right above ``node``."""
    out: list[str] = []
    prev = node.prev_named_sibling
    while prev is not None and (prev.type == "attribute_item" or "comment" in prev.type):
        if prev.type == "attribute_item":
            out.append(prev.text.decode("utf-8", "replace"))
        prev = prev.prev_named_sibling
    return out


_RUST_CFG_TEST = re.compile(r"\bcfg\s*\((?:[^()]|\([^()]*\))*\btest\b")
_RUST_CFG_NOT_TEST = re.compile(r"\bnot\s*\(\s*test\s*\)")
_RUST_TEST_ATTR = re.compile(r"^#\s*\[\s*(?:[\w:]+::)?test\s*(?:\(|\])")


def _is_cfg_test(attr: str) -> bool:
    return bool(_RUST_CFG_TEST.search(attr)) and not _RUST_CFG_NOT_TEST.search(attr)


def _test_regions_rust(src: bytes, rel: str) -> list[tuple[int, int]]:
    parser, _lang = _ts_parser_for(rel, src)
    if parser is None:
        return []
    try:
        root = parser.parse(src).root_node
    except Exception:
        return []
    if any(c.type == "inner_attribute_item" and _is_cfg_test(c.text.decode("utf-8", "replace"))
           for c in root.named_children):
        return [(1, root.end_point[0] + 1)]  # `#![cfg(test)]`: the whole file
    regions: list[tuple[int, int]] = []

    def walk(node: Any) -> None:
        for child in node.named_children:
            span = (child.start_point[0] + 1, child.end_point[0] + 1)
            if child.type == "mod_item":
                body = child.child_by_field_name("body")
                inner = body is not None and any(
                    c.type == "inner_attribute_item"
                    and _is_cfg_test(c.text.decode("utf-8", "replace"))
                    for c in body.named_children)
                if inner or any(_is_cfg_test(a) for a in _rust_attributes(child)):
                    regions.append(span)
                    continue
            elif child.type == "function_item" and any(
                    # (`#[cfg(test)] fn helper()`: compiled only with the tests)
                    _RUST_TEST_ATTR.match(a) or _is_cfg_test(a)
                    for a in _rust_attributes(child)):
                regions.append(span)
                continue
            walk(child)

    try:
        walk(root)
    except RecursionError:
        pass
    return regions


def _test_regions(file_path: str) -> list[tuple[int, int]]:
    """Line ranges of a source file that are test code although the file is not a
    test file. Rust only: other languages keep tests in test files, which
    `_is_test_path` recognises."""
    if not str(file_path).lower().endswith(".rs"):
        return []
    return _cached_file_analysis(_TEST_REGION_CACHE, file_path, _test_regions_rust, list)


def _is_test_node(n: dict, file: str | None = None) -> bool:
    """A node that is test code: in a test file, or inside a test region of a
    source file (a Rust `#[cfg(test)]` module or `#[test]` function).
    ``file`` is its `_node_file`, for a caller that has read it."""
    if file is None:
        file = _node_file(n)
    if not file:
        return False
    if _is_test_path(file):
        return True
    regions = _test_regions(file)
    if not regions:
        return False
    try:
        line = int(_node_line(n))
    except (TypeError, ValueError):
        return False
    return any(lo <= line <= hi for lo, hi in regions)


def _spans_for_file(file_path: str) -> list[tuple[int, int, int, str]]:
    """def/class/etc. spans for a source file under PROJECT_DIR, across languages.

    Returns ``[(region_start, end_line, def_line, qualname), ...]`` sorted by
    ``region_start``. Python uses stdlib ``ast`` (decorator-aware, zero deps); any
    other language uses the optional tree-sitter backend when present. Empty for
    unsupported / missing / unparseable files (cached either way so a broken file
    isn't re-parsed). Cached by (path, mtime).
    """
    # Read bytes so a BOM / coding cookie is honored. Span extraction is
    # best-effort: any failure degrades to [] so the caller falls back to the
    # point heuristic rather than breaking the whole locate.
    def compute(src: bytes, rel: str) -> list[tuple[int, int, int, str]]:
        spans = _spans_python(src) if rel.lower().endswith(".py") else _spans_treesitter(src, rel)
        spans.sort(key=lambda s: s[0])
        return spans

    probe = _file_cache_probe(_SPAN_CACHE, file_path)
    if probe is None:
        return []
    key, mtime, full, hit = probe
    if hit is not _MISS:
        return hit
    rel = _norm_relpath(file_path)
    src: bytes | None = None
    if rel.lower().endswith(".rs"):
        # the build reads a Rust file with its crate's default features on and
        # leaves out an item they turn off; the parse here keeps every one
        try:
            src = full.read_bytes()
        except OSError:
            src = b""
    spans = None if src is not None and _RUST_CFG_FEATURE.search(src) \
        else _graph_spans(rel, mtime)
    if spans is None:
        try:
            spans = compute(src if src is not None else full.read_bytes(), rel)
        except OSError:
            spans = []
    _file_cache_store(_SPAN_CACHE, key, mtime, spans)
    return spans


# `#[cfg(feature = …)]` / `#[cfg(not(feature = …))]`, however written
_RUST_CFG_FEATURE = re.compile(rb"#\s*\[\s*cfg\s*\(\s*(?:not\s*\(\s*)?feature\b")
# id(nodes) -> (nodes, {relpath: spans}), identity-guarded like graph._ADJ_CACHE
_GRAPH_SPANS: dict[int, tuple[list, dict[str, list[tuple[int, int, int, str]]]]] = {}
_GRAPH_SPANS_MAX = 4


def _fresh_graph_nodes(mtime: float, mark: str) -> list | None:
    """The loaded graph's nodes, when what they say of a file whose ``mtime``
    is given is what reading the file says: a graph that carries ``mark`` in
    its header, written by the installed native engine's own version (the
    rule the reading here runs), already loaded for the current project and
    unchanged on disk since, and the file no newer than graph.json. Else None,
    and the file is read."""
    gp = graph_mod._graph_path()
    cached = graph_mod._GRAPH_CACHE.get(str(gp))
    if cached is None:
        return None
    gmtime, data = cached
    if mtime > gmtime:
        return None
    meta = data.get("graph")
    if not isinstance(meta, dict) or meta.get("engine") != "graphlore" \
            or meta.get(mark) is not True:
        return None
    try:
        if gp.stat().st_mtime != gmtime:
            return None  # rebuilt since it was loaded
    except OSError:
        return None
    try:
        import graphlore_engine
    except ImportError:
        return None
    if meta.get("engine_version") != getattr(graphlore_engine, "__version__", None):
        return None
    nodes = data.get("nodes") or data.get("vertices")
    return nodes if isinstance(nodes, list) else None


def _graph_spans(rel: str, mtime: float) -> list[tuple[int, int, int, str]] | None:
    """A file's spans as the loaded graph holds them, or None to parse it.

    From a graph that marks its spans (`span_marks`: a definition node that is
    no span says `span: false`, a file's hub lists the spans that are no node
    in `unlisted_spans`) and is fresh for the file (`_fresh_graph_nodes`). The
    answer is the parse's; only no file is parsed.
    """
    nodes = _fresh_graph_nodes(mtime, "span_marks")
    return None if nodes is None else _graph_span_table(nodes).get(rel)


def _graph_span_table(nodes: list) -> dict[str, list[tuple[int, int, int, str]]]:
    """``{relpath: spans}`` of every file the graph names: its definition
    nodes that are spans, in the graph's order (the source's), with the
    spans its hub lists put in their places, sorted as the parse sorts them."""
    entry = _GRAPH_SPANS.get(id(nodes))
    if entry is not None and entry[0] is nodes:
        return entry[1]
    table: dict[str, list[tuple[int, int, int, str]]] = {}
    unlisted: dict[str, list] = {}
    unreadable: set[str] = set()
    for n in nodes:
        if not isinstance(n, dict):
            continue
        f = _norm_relpath(_node_file(n))
        if not f:
            continue
        spans = table.setdefault(f, [])
        extra = n.get("unlisted_spans")
        if extra is not None:
            unlisted[f] = extra
        rs, end = n.get("region_start"), n.get("end_line")
        if rs is None or end is None or n.get("span") is False:
            continue
        try:
            spans.append((int(rs), int(end), int(_node_line(n)), str(n.get("qualname") or "")))
        except (TypeError, ValueError):
            unreadable.add(f)  # never half a file's spans: it is parsed
    for f, extra in unlisted.items():
        spans = table[f]
        try:
            for at, rs, end, line, qual in sorted(extra, key=lambda u: int(u[0])):
                spans.insert(int(at), (int(rs), int(end), int(line), str(qual)))
        except (TypeError, ValueError):
            unreadable.add(f)
    for f in unreadable:
        table.pop(f, None)
    for spans in table.values():
        spans.sort(key=lambda s: s[0])
    if id(nodes) not in _GRAPH_SPANS and len(_GRAPH_SPANS) >= _GRAPH_SPANS_MAX:
        _GRAPH_SPANS.pop(next(iter(_GRAPH_SPANS)), None)
    _GRAPH_SPANS[id(nodes)] = (nodes, table)
    return table


def _enclosing_spans(
    file_path: str, line: int, end_line: int
) -> list[tuple[int, int, int, str]]:
    """Spans enclosing a search chunk, most-specific first.

    If a symbol's real range contains the chunk *start*, return those
    innermost-first (decorator-aware true containment). Otherwise the chunk
    starts in module-level code spanning several defs — return the symbols whose
    definitions begin inside the chunk, earliest first (the first symbol the
    chunk introduces), never a tiny method that only the chunk's tail grazes.
    """
    spans = _spans_for_file(file_path)
    if not spans:
        return []
    containing = [s for s in spans if s[0] <= line <= s[1]]
    if containing:
        # innermost = smallest region; tie-break the later (more specific) def
        containing.sort(key=lambda s: (s[1] - s[0], -s[2]))
        return containing
    in_chunk = [s for s in spans if line < s[2] <= end_line]
    in_chunk.sort(key=lambda s: s[2])  # earliest definition first
    return in_chunk


def _span_of_definition(
    file_path: str, line: int, name: str
) -> tuple[int, int, int, str] | None:
    """The span of the definition a graph node stands for.

    Several spans can start on one line (``enum Color { RED, GREEN }``, a class and
    its one-line member), and the innermost is then not the node's own: the span
    that starts on the node's line under the node's name wins, else the innermost
    enclosing one.
    """
    spans = _enclosing_spans(file_path, line, line)
    if not spans:
        return None
    for s in spans:
        if s[2] == line and s[3].rsplit(".", 1)[-1] == name:
            return s
    return spans[0]


def _span_qualname(file_path: str, line: int, end_line: int | None = None) -> str | None:
    """Fully-qualified name of the most specific symbol enclosing a chunk, if any."""
    hi = end_line if end_line is not None else line
    spans = _enclosing_spans(file_path, line, hi)
    return spans[0][3] if spans else None


# file (normalized relpath) -> nodes index, keyed by id(nodes) with an identity
# guard — the same scheme as graph._ADJ_CACHE. _node_for_location is called in
# loops (per semantic hit in locate, per seed/related pair in duplication_scan,
# per route row), so the full-node scan it replaced was O(calls x N).
_FILE_NODES_CACHE: dict[int, tuple[list[dict], dict[str, list[dict]]]] = {}
_FILE_NODES_CACHE_MAX = 8


def _nodes_by_file(nodes: list[dict]) -> dict[str, list[dict]]:
    """Normalized-relpath -> nodes map for `nodes`, cached on list identity."""
    cached = _FILE_NODES_CACHE.get(id(nodes))
    if cached is not None and cached[0] is nodes:
        return cached[1]
    by_file: dict[str, list[dict]] = {}
    for n in nodes:
        rel = _norm_relpath(_node_file(n))
        if rel:
            by_file.setdefault(rel, []).append(n)
    if id(nodes) not in _FILE_NODES_CACHE and len(_FILE_NODES_CACHE) >= _FILE_NODES_CACHE_MAX:
        _FILE_NODES_CACHE.pop(next(iter(_FILE_NODES_CACHE)), None)  # FIFO
    _FILE_NODES_CACHE[id(nodes)] = (nodes, by_file)
    return by_file


def _node_for_location(
    nodes: list[dict], file_path: str, line: int, end_line: int | None = None
) -> dict | None:
    """Map a search chunk ``(file_path, line[..end_line])`` to its graph node.

    Resolution order:
      1. **Span containment** (source available): find the most specific def/class
         whose real line range encloses the chunk, then the code node that *owns*
         that symbol; walk outward to the next enclosing symbol that has a node (so
         a chunk inside a nested closure with no node resolves to the enclosing
         function that does). A node owns the span that most tightly encloses its
         *own* line, so a node whose ``source_location`` points into a body
         (LLM-origin nodes) still binds to its real symbol. Using real end-lines,
         this never misattributes a chunk to a previous function that already
         ended — graphify nodes carry only a single ``source_location`` point.
      2. **Point heuristic** (fallback: no source on disk / no enclosing span
         carried a node): prefer a ``file_type == "code"`` node, pick the enclosing
         definition (greatest line <= start), else a def starting inside the chunk,
         else the closest. ``None`` only if the file has no nodes.
    """
    target = _norm_relpath(file_path)
    if not target:
        return None
    same_file = _nodes_by_file(nodes).get(target, [])
    if not same_file:
        return None
    hi = end_line if end_line is not None else line
    code = [n for n in same_file if str(n.get("file_type", "")).lower() == "code"]

    # 1. canonical span join: a node belongs to the span most tightly enclosing its
    #    own line; resolve to the node owned by the most specific span enclosing the
    #    chunk, walking outward to the nearest enclosing symbol that owns a node.
    spans = _spans_for_file(file_path)
    if spans and code:
        def _owning_def(ln: int) -> int | None:
            here = [s for s in spans if s[0] <= ln <= s[1]]
            return min(here, key=lambda s: (s[1] - s[0], -s[2]))[2] if here else None

        owner: dict[int, int | None] = {}
        for n in code:
            try:
                owner[id(n)] = _owning_def(int(_node_line(n)))
            except (TypeError, ValueError):
                owner[id(n)] = None
        for _rs, _end, def_line, _qual in _enclosing_spans(file_path, line, hi):
            owned = [n for n in code if owner.get(id(n)) == def_line]
            if owned:
                return min(owned, key=lambda n: abs(int(_node_line(n)) - def_line))
        # spans exist but none own a code node -> fall through to point heuristic

    def _pick(cands: list[dict]) -> dict | None:
        lined: list[tuple[dict, int]] = []
        for n in cands:
            try:
                lined.append((n, int(_node_line(n))))
            except (TypeError, ValueError):
                pass
        if not lined:
            return cands[0] if cands else None
        encl = [(n, ln) for n, ln in lined if ln <= line]
        if encl:
            return max(encl, key=lambda x: x[1])[0]
        in_chunk = [(n, ln) for n, ln in lined if line < ln <= hi]
        if in_chunk:
            return min(in_chunk, key=lambda x: x[1])[0]
        return min(lined, key=lambda x: abs(x[1] - line))[0]

    return _pick(code) or _pick(same_file)


def _ts_skeleton(root: Any) -> tuple | None:
    """A structural fingerprint of a tree-sitter tree that ignores comments (and,
    since whitespace isn't a token, formatting).

    Walks ALL children — anonymous operator/keyword/punctuation tokens included —
    so that an operator flip (``+``→``-``, ``==``→``!=``, ``&&``→``||``), a
    ``sync``→``async`` or ``let``→``const`` change, and any rename/value edit are
    all structural; only comment and whitespace edits compare equal. ``None`` on
    overflow."""
    parts: list = []

    def walk(n: Any) -> None:
        if "comment" in n.type:  # comments are cosmetic in every grammar
            return
        if n.child_count == 0:
            parts.append((n.type, bytes(n.text)))  # leaf (named OR anonymous token)
        else:
            parts.append((n.type,))
            for c in n.children:
                walk(c)

    try:
        walk(root)
    except RecursionError:
        return None
    return tuple(parts)


def _structurally_equal(rel: str, old_src: Any, new_src: Any) -> bool | None:
    """True if two source versions differ only cosmetically.

    Python uses ``ast.dump`` equality; any other language uses a comment-stripped
    tree-sitter skeleton. ``None`` when it can't be determined (unparseable, or no
    backend for the language).
    """
    if rel.lower().endswith(".py"):
        try:
            return ast.dump(ast.parse(old_src)) == ast.dump(ast.parse(new_src))
        except (SyntaxError, ValueError, RecursionError):
            return None
    def _b(s: Any) -> bytes:
        return bytes(s) if isinstance(s, bytes | bytearray) else str(s).encode("utf-8", "replace")

    parser, _lang = _ts_parser_for(rel, _b(new_src))
    if parser is None:
        return None

    try:
        a = _ts_skeleton(parser.parse(_b(old_src)).root_node)
        b = _ts_skeleton(parser.parse(_b(new_src)).root_node)
    except Exception:
        return None
    if a is None or b is None:
        return None
    return a == b
