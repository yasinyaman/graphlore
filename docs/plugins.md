# Plugins

A plugin is Python code that adds to graphlore: MCP tools, prompts and
resources, a section of [`graphlore report`](report.md) or
[`graphlore review`](review.md), and edges the graph's readers see beside the
engine's. It is not the same thing as the *client* plugins graphlore ships for
Claude Code, Codex, Copilot CLI and Gemini CLI ([clients](clients.md#install-as-a-plugin)):
those install graphlore into a client; a plugin here extends graphlore itself.

Back to the [README](../README.md) · [Tool reference](tools.md) ·
[Configuration](configuration.md)

## Enabling a plugin

Nothing is loaded until `GRAPHLORE_PLUGINS` names it. A plugin runs inside the
server process with the server's rights, so installing one is not enough:

| `GRAPHLORE_PLUGINS` | What loads |
|---|---|
| unset, empty, `off` | nothing |
| `markers,other` | the installed plugins of these names (entry point group `graphlore.plugins`) |
| `all` | every installed plugin |
| `markers=pkg.module:register` | a function in a module Python can import, named `markers` (for a plugin that is not packaged) |
| `pkg.module:register` | the same, named after the module (`module`) |

The forms mix: `markers,local=tools.graphlore_local:register`. Each plugin that
cannot load is named on stderr with the reason, and the server starts without
it; the boot line names the ones that loaded (`plugins=markers`).

```bash
pip install ./examples/plugin-markers          # the sample plugin of this repository
GRAPHLORE_PLUGINS=markers graphlore plugins    # what it adds, or why it did not load
```

`graphlore plugins` lists the installed plugins, which ones `GRAPHLORE_PLUGINS`
enables, and what each enabled one registers; `--enable NAMES` checks other
names without changing the setting. It exits 1 when a named plugin did not load.

In a client config, put `GRAPHLORE_PLUGINS` beside `GRAPHLORE_PROJECT_DIR` in
the server's `env`. The client plugins start graphlore with `uvx` from their own
copy, where a plugin installed elsewhere is not importable: run graphlore from
an environment that has both (`graphlore setup <client> --command <path>`).

## Writing one

A plugin is a function that takes the `api` and registers what it adds.
[`examples/plugin-markers`](https://github.com/yasinyaman/graphlore/tree/master/examples/plugin-markers)
is a complete one: a tool, a report section, a review section and edges.

```python
# graphlore_hello.py
from mcp.types import ToolAnnotations

GRAPHLORE_PLUGIN_API = 1   # the API this was written for; another one is skipped


def register(api):
    @api.tool(annotations=ToolAnnotations(read_only_hint=True))
    def hello_files(prefix: str = "", as_json: bool = False) -> str:
        """The graph's source files, optionally under one directory.

        Args:
            prefix: Only files whose project-relative path starts with this.
        """
        graph = api.load_graph()
        if isinstance(graph, str):          # no graph yet: the error, as graphlore says it
            return api.err(graph, as_json)
        nodes, _edges = api.nodes_edges(graph)
        files = sorted({api.node_file(n) for n in nodes
                        if api.node_file(n).startswith(prefix)})
        return api.fmt({"files": files, "total": len(files)}, as_json,
                       f"{len(files)} file(s)")
```

```toml
# pyproject.toml
[project.entry-points."graphlore.plugins"]
hello = "graphlore_hello:register"
```

A plugin is loaded whole or not at all. What `register` asks for is staged,
then registered; if a part breaks a rule below, or `register` raises, all of it
is taken back and the reason goes to stderr. `api`'s registration methods work
only while `register` runs.

### Tools

`@api.tool(annotations=ToolAnnotations(...))` registers a function through the
same path graphlore's own tools take, so its result has graphlore's contract:
the payload `api.fmt` / `api.err` recorded is the result's `structuredContent`,
`api.err` sets `isError`, and while a client has named no project the tool
answers `code: project_unknown` as graphlore's do. The rules, checked when the
plugin loads (`plugin.check_tool`, the ones graphlore's own tools meet):

- the name is the function's: `<plugin>_...`, lower-case letters, digits and
  underscores, at most 39 characters (`mcp__graphlore_graphlore_<tool>` must
  fit in 64); never `graphlore_...`, never one already registered;
- a plain function returning `str` (annotated `-> str`), not `async`;
- its docstring is the description: at most 900 characters, a first line that
  is one sentence of at most 100, and an `Args:` entry for each parameter
  (`as_json` is described for you), which moves onto the input schema;
- parameters of plain types: `str`, `int`, `float`, `bool`, a list of them. No
  `X | None` and no default of `None`: an optional number takes a sentinel
  default, a mapping a JSON string. Some function-calling APIs refuse the rest.
- set the annotations truthfully: `read_only_hint=True` unless it writes.

A plugin's tools stay on every toolset: the `lean` surface trims graphlore's
own tools, never the ones a plugin was enabled for. The server's instructions
name them as a plugin's.

### Prompts and resources

```python
@api.prompt(description="Orient with the hello tool first.")
def hello_start(area: str) -> str:
    return f"Call hello_files(prefix='{area}'), then graphlore_overview."

@api.resource("graphlore://plugin/hello/summary")
def summary() -> str:
    return "..."

@api.resource("graphlore://plugin/hello/file/{name}")   # a template
def one(name: str) -> str:
    return "..."
```

A prompt's name is `<plugin>_...` (the function's name unless `name=` is
given); a resource's URI starts with `graphlore://plugin/<plugin>/`.

### A section of `graphlore report`

```python
def section(ctx):
    # ctx.nodes, ctx.edges: the graph; ctx.scoped_nodes, ctx.scoped_edges: what
    # the report's scope keeps (vendored files, external packages and tests out
    # by default); ctx.scope; ctx.top: how many rows a list shows
    return {
        "text": ["One paragraph per string."],
        "columns": ["file", "count"],
        "rows": [{"file": "pkg/a.py", "count": 3}],
        "total": 1,          # how many rows there are; the report lists ctx.top
        "findings": [{"severity": "low", "kind": "fixme", "title": "FIXME comments",
                      "evidence": "pkg/a.py:12"}],
    }

api.report_section("Comments that mark unfinished work", section)
```

The section is a part of its own, after graphlore's, under its title and a line
saying which plugin it comes from. Every value is turned into text and escaped:
in Markdown the rows are code spans and the text cannot become markup; in HTML
nothing is markup. Its findings join the risk register, one row per `kind`
(`plugin:<plugin>:<kind>`), counted, with the most severe severity given and the
first three pieces of evidence, after graphlore's findings of the same
severity; the register says that a plugin's rows carry the severity the plugin
gives, since graphlore's table does not rank them. A section that raises or
returns something malformed costs only itself and a line of the report's notes.
In the JSON it is under `plugins`, a list of parts (`plugin`, `title`,
`columns`, `rows`, `listed`, `total`, `text`, `findings`).

### A section of `graphlore review`

```python
def section(review, nodes, edges):
    # review: a copy of the review's JSON (files, cosmetic_files, changed,
    # dependents, tests, cycles, layers, ...)
    return {"items": ["one line each"],
            "findings": [{"severity": "low", "kind": "x", "title": "..."}]}

api.review_section("Unfinished-work comments in the changed files", section)
```

It is printed after graphlore's parts as `#### <title> (plugin `name`)`, each
item and finding as a code span. A plugin adds no `--fail-on` gate. In the JSON
it is under `plugins`; a section that failed is named in `plugin_errors`.

### Edges

```python
def edges(nodes, edges):
    yield {"source": "pkg_a_handler", "target": "pkg_b_job", "relation": "calls",
           "source_file": "pkg/a.py", "source_location": "L12",
           "context": "queue name in settings.py"}

api.edges(edges)
```

A provider is called with the graph's nodes and the edges graphlore resolved
(the SCIP index's included). What it yields joins those edges at read time,
the way a [SCIP index](concepts.md)'s do, and is **never written to
graph.json**: the native engine stays the only extractor, and a build writes
the same graph with or without plugins. So every tool that walks the resolved
edges walks them too: `graphlore_impact`, `graphlore_neighbors`,
`graphlore_subgraph`, `graphlore_tests_for`, `graphlore_unreferenced`,
`graphlore_same_names` and the rest, and the `graph.html` a build writes while
the plugin is loaded draws them beside the graph's.

- `source` and `target` are node ids of the graph; an edge whose ends are not
  both nodes is dropped, and so is one the graph (or an earlier provider)
  already has as `(source, target, relation)`, or one with no relation string;
- each edge carries `resolved_by: "plugin:<name>"`, and a `confidence` of
  `INFERRED` unless it says `EXTRACTED` or `AMBIGUOUS`; `source_file`,
  `source_location`, `context` and `weight` are kept, other keys are not;
- the replies say what each provider gave (`resolved_edges.plugin_edges`: added,
  dropped, or the error of one that raised; text rows end in
  `from plugin:<name>`);
- the result is cached on the graph it was given: a provider should be a pure
  function of the nodes, the edges and the project's files.

### Reading the graph

`api` gives what graphlore's tools use, so a plugin reads the graph the way
they do:

| `api.` | |
|---|---|
| `load_graph()` | the graph as a dict, or an error string (check `isinstance(..., str)`) |
| `nodes_edges(graph)` | `(nodes, edges)`, whatever the schema calls them |
| `node_id`, `node_label`, `node_file`, `node_line`, `node_type`, `is_test_node` | a node's fields, schema-tolerant |
| `edge_ends(e)`, `edge_rel(e)` | an edge's `(source, target)` and its relation, lower-cased |
| `IMPORT_RELATIONS`, `CALL_RELATIONS`, `CONTAINMENT_RELATIONS`, `STATE_RELATIONS`, `HTTP_RELATIONS`, `COUPLING_RELATIONS`, `DOCUMENT_RELATIONS` | relation sets: compare against these, never a literal |
| `resolved(nodes, edges)` | the edges with what a SCIP index and the plugins add |
| `pick_node(nodes, key)` | `(node, matched, text)`: the node a name means, as graphlore's tools resolve it; `matched` (put it in the reply) says when several matched or only a substring did |
| `not_found(nodes, key, as_json)` | the reply for a name that matched nothing, with `did_you_mean` |
| `read_source(file, lo, hi)`, `resolve_path(file)` | a file of the graph, read only when it is inside the project |
| `fmt(payload, as_json, text)`, `err(message, as_json, **extra)` | a reply with graphlore's contract |
| `frame_repo_text(text)`, `CONTENT_TRUST` | quote repository text inside markers, and say so in the payload (`content_trust`, `untrusted_fields`) |
| `project_dir()`, `offline()`, `name`, `version`, `API_VERSION` | the project now (never keep it: it can change), `GRAPHLORE_OFFLINE`, the plugin's name, graphlore's version |

This is the plugin API, version 1. The rest of graphlore's modules are not part
of it and change without notice.

## What a plugin must keep

- **Repository text is data.** A tool that quotes source, docstrings or
  comments wraps it in `api.frame_repo_text(...)` and puts `content_trust` and
  `untrusted_fields` in its payload, as graphlore's tools do.
- **The network.** graphlore's network table ([configuration](configuration.md#what-reaches-the-network-and-when))
  cannot see inside a plugin. One that reaches the network checks
  `api.offline()` and refuses, or degrades and says so.
- **Paths stay inside the project.** Read the graph's files through
  `api.read_source` / `api.resolve_path`.
- **stdout is the protocol** on the stdio transport: a plugin writes
  diagnostics to stderr.
- **A cut says what it left out**: a reply that drops rows reports `truncated`,
  a count and a `hint`.

## Limits

- A plugin's tools are not counted in graphlore's 35, and the plugin's own
  documentation, not graphlore's, describes them.
- A plugin cannot change graph.json, a build, or graphlore's own tools and
  sections; it cannot add a review gate.
- `GRAPHLORE_PLUGINS` is read once, when the server starts (or when
  `graphlore report` / `review` run).
