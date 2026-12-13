"""Plugins: third-party Python code that adds to graphlore.

A plugin is a ``register(api)`` function. It is found by an entry point of the
``graphlore.plugins`` group (``myplug = "pkg.mod:register"``), or named directly
as ``myplug=pkg.mod:register`` (or ``pkg.mod:register``, named ``mod``), and it
is loaded **only** when ``GRAPHLORE_PLUGINS`` names it (``myplug,other``, or
``all`` for every installed entry point). Through
``api`` it adds MCP tools, prompts and resources, a section of ``graphlore
report`` or ``graphlore review``, and edges the graph's readers see beside the
engine's (never written to graph.json).

A plugin is loaded whole or not at all: what ``register`` asks for is staged
here, the server registers it, checks every tool against the rules a client
needs (``check_tool``) and takes all of it back when one fails. A plugin that
cannot load is named on stderr with the reason; the server starts without it.

This module holds the parts that need no MCP server: reading the setting,
finding the plugins, staging what they ask for, the rules, and the record of
what loaded. ``server.py`` builds the ``api`` a plugin is given. Imports only
``config``.
"""
from __future__ import annotations

import functools
import importlib
import inspect
import json
import re
from collections.abc import Callable, Iterable
from dataclasses import dataclass, field
from typing import Any

from . import config

# What a plugin's ``register`` is given; a module may say which one it was
# written for with ``GRAPHLORE_PLUGIN_API = 1``, and is skipped on another.
API_VERSION = 1
GROUP = "graphlore.plugins"

# A plugin's name: what GRAPHLORE_PLUGINS calls it, and the prefix of its
# tools and prompts.
_NAME = re.compile(r"[a-z][a-z0-9]*(?:_[a-z0-9]+)*")
_NAME_MAX = 24
_TOOL_NAME = re.compile(r"[a-z][a-z0-9_]*")
# omp names a plugin's tool mcp__graphlore_graphlore_<tool>, at most 64
# characters; Gemini CLI mcp_graphlore_<tool>, at most 63
TOOL_NAME_MAX = 64 - len("mcp__graphlore_graphlore_")
# Claude Code cuts an upfront description at 4,096 characters; graphlore's own
# tools stay at 900, and so does a plugin's
DESCRIPTION_MAX = 900
FIRST_LINE_MAX = 100
# Codex compacts an input schema over 5,000 bytes
SCHEMA_BYTES_MAX = 5000
# what some function-calling API refuses in an input schema
_REJECTED_SCHEMA_KEYS = ("anyOf", "oneOf", "allOf", "additionalProperties", "$ref", "$defs",
                         "not", "if")
SEVERITIES = ("high", "medium", "low")
CONFIDENCES = ("EXTRACTED", "INFERRED", "AMBIGUOUS")
# A report section lists at most this many rows whatever `top` says.
_ROWS_MAX = 500


class PluginError(Exception):
    """Why a plugin was not loaded."""


@dataclass
class ReportSection:
    plugin: str
    title: str
    fn: Callable[..., Any]


@dataclass
class ReviewSection:
    plugin: str
    title: str
    fn: Callable[..., Any]


@dataclass
class EdgeProvider:
    plugin: str
    fn: Callable[..., Any]


@dataclass
class ReportContext:
    """What a report section's ``fn(ctx)`` is given: the graph's ``nodes`` and
    ``edges``, the ones the report's analysis scope keeps (``scoped_nodes``,
    ``scoped_edges``: vendored files, external packages and tests left out by
    default), the ``scope`` string and how many rows a list shows (``top``)."""

    nodes: list[dict]
    edges: list[dict]
    scoped_nodes: list[dict]
    scoped_edges: list[dict]
    scope: str
    top: int


@dataclass
class Staged:
    """What a plugin's ``register`` asked for, before any of it is registered."""

    name: str
    tools: list[tuple[Callable[..., Any], Any]] = field(default_factory=list)
    prompts: list[tuple[Callable[..., Any], dict[str, Any]]] = field(default_factory=list)
    resources: list[tuple[str, Callable[..., Any], dict[str, Any]]] = field(default_factory=list)
    report_sections: list[ReportSection] = field(default_factory=list)
    review_sections: list[ReviewSection] = field(default_factory=list)
    edge_providers: list[EdgeProvider] = field(default_factory=list)


@dataclass
class Loaded:
    """A plugin that loaded, and what it registered."""

    name: str
    origin: str
    tools: list[str] = field(default_factory=list)
    prompts: list[str] = field(default_factory=list)
    resources: list[str] = field(default_factory=list)
    report_sections: list[ReportSection] = field(default_factory=list)
    review_sections: list[ReviewSection] = field(default_factory=list)
    edge_providers: list[EdgeProvider] = field(default_factory=list)

    def summary(self) -> dict[str, Any]:
        return {
            "origin": self.origin, "tools": list(self.tools), "prompts": list(self.prompts),
            "resources": list(self.resources),
            "report_sections": [s.title for s in self.report_sections],
            "review_sections": [s.title for s in self.review_sections],
            "edge_providers": len(self.edge_providers),
        }


# name -> what it registered; name -> why it was not loaded. Filled by the
# server's loader, emptied by its unloader.
LOADED: dict[str, Loaded] = {}
SKIPPED: dict[str, str] = {}
# Raised on every load and unload: what caches the plugins' edges keys on it.
GENERATION = 0


def bump() -> None:
    global GENERATION
    GENERATION += 1


# --- finding them ---------------------------------------------------------------


def requested(value: str | None = None) -> tuple[bool, list[str]]:
    """(every installed plugin, the names and specs asked for) from
    ``GRAPHLORE_PLUGINS``: empty, ``off``, ``0``, ``none`` -> nothing."""
    raw = config.env("PLUGINS", "") if value is None else value
    items = [x.strip() for x in (raw or "").split(",") if x.strip()]
    if len(items) == 1 and items[0].lower() in ("off", "0", "none", "false", "no"):
        return False, []
    wants_all = any(x.lower() == "all" for x in items)
    return wants_all, [x for x in items if x.lower() != "all"]


def entry_points() -> dict[str, Any]:
    """The installed plugins: entry point name -> its ``EntryPoint``."""
    from importlib.metadata import entry_points as _eps

    try:
        found = _eps(group=GROUP)
    except Exception:  # noqa: BLE001 - a broken distribution's metadata finds nothing
        return {}
    return {ep.name: ep for ep in found}


def check_name(name: str) -> str | None:
    """Why ``name`` cannot name a plugin, or None."""
    if len(name) > _NAME_MAX or not _NAME.fullmatch(name):
        return (f"plugin name {name!r} must be lower-case letters, digits and single "
                f"underscores, starting with a letter, at most {_NAME_MAX} characters")
    if name == "graphlore":
        return "plugin name 'graphlore' is graphlore's own"
    return None


def wanted() -> tuple[list[tuple[str, str, Callable[[], Any]]], dict[str, str]]:
    """The plugins ``GRAPHLORE_PLUGINS`` asks for, in its order: (name, origin,
    loader of ``register``), and what it names that is no plugin, with why."""
    every, items = requested()
    eps = entry_points() if (every or any(":" not in x for x in items)) else {}
    out: list[tuple[str, str, Callable[[], Any]]] = []
    missing: dict[str, str] = {}
    seen: set[str] = set()

    def add(name: str, origin: str, loader: Callable[[], Any]) -> None:
        if name in seen:
            return
        seen.add(name)
        out.append((name, origin, loader))

    for item in items:
        if ":" in item:
            # `name=package.module:register`, or the spec alone, named for its module
            name, eq, spec = item.partition("=")
            if not eq:
                name, spec = item.partition(":")[0].rsplit(".", 1)[-1], item
            add(name.strip(), spec.strip(), functools.partial(load_spec, spec.strip()))
        elif item in eps:
            add(item, f"entry point {item} ({eps[item].value})", eps[item].load)
        else:
            known = ", ".join(sorted(eps)) or "none"
            missing[item] = (f"GRAPHLORE_PLUGINS names {item!r}, which no installed plugin "
                             f"is (installed: {known}); a module's plugin is named "
                             "'package.module:register'")
    if every:
        for name in sorted(eps):
            add(name, f"entry point {name} ({eps[name].value})", eps[name].load)
    return out, missing


def load_spec(spec: str) -> Any:
    """The object a ``module.path:attr`` spec names."""
    module, _, attr = spec.partition(":")
    if not module or not attr:
        raise PluginError(f"{spec!r} is no 'package.module:register' spec")
    obj: Any = importlib.import_module(module)
    for part in attr.split("."):
        obj = getattr(obj, part)
    return obj


def api_version_of(register: Callable[..., Any]) -> int | None:
    """The ``GRAPHLORE_PLUGIN_API`` the module of ``register`` declares, if any."""
    module = inspect.getmodule(register)
    value = getattr(module, "GRAPHLORE_PLUGIN_API", None) if module is not None else None
    return value if isinstance(value, int) else None


# --- the rules ------------------------------------------------------------------


def check_tool(name: str, description: str | None, input_schema: dict[str, Any]) -> list[str]:
    """What keeps a registered tool from being served to every client: the name,
    the description (``Args:`` moved onto the parameters, its length, a first line
    that is a whole sentence) and an input schema each function-calling API takes.
    graphlore's own tools meet the same rules (tests)."""
    problems: list[str] = []
    if not _TOOL_NAME.fullmatch(name) or len(name) > TOOL_NAME_MAX:
        problems.append(f"name {name!r}: lower-case letters, digits and underscores, "
                        f"at most {TOOL_NAME_MAX} characters")
    text = description or ""
    if not text.strip():
        problems.append("no description (the function's docstring)")
    if "Args:" in text:
        problems.append("the docstring's Args: block was not read (indent it under 'Args:')")
    if len(text) > DESCRIPTION_MAX:
        problems.append(f"description of {len(text)} characters (at most {DESCRIPTION_MAX})")
    first = text.splitlines()[0].rstrip() if text.strip() else ""
    if text.strip() and (not first.endswith((".", "?", ")")) or len(first) > FIRST_LINE_MAX):
        problems.append(f"the description's first line must be one sentence of at most "
                        f"{FIRST_LINE_MAX} characters: {first[:60]!r}")
    for pname, prop in (input_schema.get("properties") or {}).items():
        if not (isinstance(prop, dict) and prop.get("description")):
            problems.append(f"parameter {pname!r} has no description (an Args: entry)")
    if len(json.dumps(input_schema).encode()) >= SCHEMA_BYTES_MAX:
        problems.append(f"input schema of {SCHEMA_BYTES_MAX} bytes or more")
    problems += _schema_problems(input_schema, "inputSchema")
    return problems


def _schema_problems(x: Any, where: str) -> list[str]:
    out: list[str] = []
    if isinstance(x, dict):
        for k in _REJECTED_SCHEMA_KEYS:
            if k in x:
                out.append(f"{where}: {k} (use plain types: a str, int, bool or float "
                           "parameter, a list of them, a sentinel default for 'none')")
        if isinstance(x.get("type"), list) or x.get("type") == "null":
            out.append(f"{where}: a null or union type")
        if "default" in x and x["default"] is None:
            out.append(f"{where}: a default of None")
        for k, v in x.items():
            if k not in _REJECTED_SCHEMA_KEYS:
                out += _schema_problems(v, f"{where}/{k}")
    elif isinstance(x, list):
        for v in x:
            out += _schema_problems(v, where)
    return out


def check_tool_function(fn: Callable[..., Any], plugin: str) -> str | None:
    """Why ``fn`` cannot be a plugin's tool before it is registered, or None."""
    name = getattr(fn, "__name__", "")
    if not name.startswith(plugin + "_"):
        return f"tool {name!r}: a plugin's tool name starts with '{plugin}_'"
    if name.startswith("graphlore_"):
        return f"tool {name!r}: 'graphlore_' names graphlore's own tools"
    if inspect.iscoroutinefunction(fn):
        return f"tool {name!r}: a plugin's tool is a plain (sync) function returning str"
    ret = inspect.signature(fn).return_annotation
    if ret not in (str, "str"):
        return f"tool {name!r}: a plugin's tool returns str (annotate it '-> str')"
    return None


def check_prompt_name(name: str, plugin: str) -> str | None:
    if not name.startswith(plugin + "_"):
        return f"prompt {name!r}: a plugin's prompt name starts with '{plugin}_'"
    return None


def resource_prefix(plugin: str) -> str:
    return f"graphlore://plugin/{plugin}/"


def check_resource_uri(uri: str, plugin: str) -> str | None:
    if not uri.startswith(resource_prefix(plugin)) or len(uri) == len(resource_prefix(plugin)):
        return (f"resource {uri!r}: a plugin's resource URI starts with "
                f"'{resource_prefix(plugin)}'")
    return None


def check_title(title: Any, what: str) -> str | None:
    if not isinstance(title, str) or not title.strip() or len(title) > 80:
        return f"{what}: a title of 1 to 80 characters"
    return None


# --- what a section returns -----------------------------------------------------


def _text(x: Any) -> str:
    return str(x).replace("\r", " ").replace("\n", " ")


def findings(plugin: str, raw: Any) -> list[dict[str, Any]]:
    """A section's ``findings``, each with a known severity and a kind named for
    its plugin (``plugin:<name>:<kind>``); a malformed one raises."""
    out: list[dict[str, Any]] = []
    for f in raw or []:
        if not isinstance(f, dict):
            raise PluginError("a finding is a dict")
        sev = f.get("severity")
        if sev not in SEVERITIES:
            raise PluginError(f"a finding's severity is one of {', '.join(SEVERITIES)}, "
                              f"not {sev!r}")
        kind = _text(f.get("kind") or "finding")
        out.append({"kind": f"plugin:{plugin}:{kind}", "severity": sev,
                    "title": _text(f.get("title") or kind),
                    "evidence": _text(f.get("evidence") or "")})
    return out


def report_part(plugin: str, title: str, raw: Any, top: int) -> dict[str, Any]:
    """A report section's return value as the report holds it: ``columns``,
    ``rows`` (cut at ``top``), ``total``, ``text``, ``findings``. Every value is
    turned into text; a malformed return raises."""
    if not isinstance(raw, dict):
        raise PluginError("a report section returns a dict")
    rows = raw.get("rows") or []
    if not isinstance(rows, list) or not all(isinstance(r, dict) for r in rows):
        raise PluginError("a report section's rows are a list of dicts")
    columns = raw.get("columns")
    if columns is None:
        columns = list(dict.fromkeys(k for r in rows for k in r))
    if not isinstance(columns, list):
        raise PluginError("a report section's columns are a list of names")
    columns = [_text(c) for c in columns]
    total = raw.get("total", len(rows))
    if not isinstance(total, int) or total < len(rows):
        total = len(rows)
    listed = rows[:max(1, min(top, _ROWS_MAX))]
    text = raw.get("text") or []
    if isinstance(text, str):
        text = [text]
    return {
        "plugin": plugin, "title": _text(title), "columns": columns,
        "rows": [{c: _text(r.get(c, "")) for c in columns} for r in listed],
        "listed": len(listed), "total": total,
        "text": [_text(t) for t in text],
        "findings": findings(plugin, raw.get("findings")),
    }


def review_part(plugin: str, title: str, raw: Any) -> dict[str, Any]:
    """A review section's return value: ``items`` (lines of text) and ``findings``."""
    if not isinstance(raw, dict):
        raise PluginError("a review section returns a dict")
    items = raw.get("items") or []
    if isinstance(items, str) or not isinstance(items, list):
        raise PluginError("a review section's items are a list of strings")
    return {"plugin": plugin, "title": _text(title),
            "items": [_text(i) for i in items[:_ROWS_MAX]], "total": len(items),
            "findings": findings(plugin, raw.get("findings"))}


def report_sections() -> list[ReportSection]:
    return [s for p in LOADED.values() for s in p.report_sections]


def review_sections() -> list[ReviewSection]:
    return [s for p in LOADED.values() for s in p.review_sections]


def edge_providers() -> list[EdgeProvider]:
    return [s for p in LOADED.values() for s in p.edge_providers]


def tool_names() -> set[str]:
    return {t for p in LOADED.values() for t in p.tools}


def iterate(raw: Any) -> Iterable[Any]:
    """A provider's return value as an iterable (None is no edge)."""
    if raw is None:
        return ()
    if isinstance(raw, (str, bytes, dict)):
        raise PluginError("an edge provider returns an iterable of edge dicts")
    return raw
