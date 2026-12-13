# AGENTS.md

Guidance for AI coding agents working in this repository. This file is the single source: Codex, Cursor and Copilot's agent features read it directly, and `.claude/CLAUDE.md` and `GEMINI.md` import it. `.github/copilot-instructions.md` is a condensed copy for the Copilot features that read only that file; when a rule changes here, update it there too.

**This file stays under 32 KiB**: Codex reads no further (`test_agents_md_fits_what_codex_reads`). It states each rule in short. Read the long form before changing what it covers, and write new detail there, never here:

- `docs/internals.md` — every section of this file in full, with the function names and the reasons
- `docs/engine-rules.md` — the native engine's resolution rules, language by language

## What this is

graphlore is a Python MCP server that makes a code knowledge graph (`graphlore-out/graph.json`, built by its own native engine) navigable and joins it to real source spans. `src/graphlore/` is graph analysis plus the span engine (stdlib `ast` for Python, tree-sitter for everything else).

`engine/` is graphlore's own extractor, written in Rust: a separate distribution, `graphlore-engine` (import name `graphlore_engine`), built with maturin + PyO3, its tree-sitter grammars compiled in, installed from prebuilt PyPI wheels (`.github/workflows/engine-wheels.yml`). It is the only extractor: for 14 languages it writes files, definitions with their spans, containment, imports, calls, bases and type references, shared state with its `reads` / `writes`, document headings, HTTP routes and communities; `update=True` parses only the files that changed. `graphify`'s graphs and names (before 0.9.0) are no longer read; `GRAPHLORE_ENGINE=graphify` is refused. graphlore itself stays pure Python: the Claude Code plugin builds it from source on the user's machine, so Rust must never enter its own build (`pyproject.toml` excludes `engine/` from the sdist).

It is built on the **MCP Python SDK v2** (`mcp>=2.1,<3.0`): `mcp.server.mcpserver.MCPServer`, not v1's `FastMCP`, and `ToolAnnotations` with snake_case fields (`read_only_hint`, `destructive_hint`).

## Commands

```bash
pip install -e ".[dev,treesitter]"   # or: uv sync --extra dev --extra treesitter, then prefix commands with `uv run`

ruff check .
mypy   # configured in pyproject.toml, checks src/graphlore
pytest -q
pytest -q tests/test_tools.py::test_overview_json   # one test
pytest -q -k freshness   # by keyword
pytest -q --cov --cov-report=term-missing   # what CI runs; coverage floor is 80%

GRAPHLORE_PROJECT_DIR=/path/to/repo python -m graphlore   # run the server (stdio)

# the native engine (engine/), with a Rust toolchain
cargo fmt --manifest-path engine/Cargo.toml --check
cargo clippy --manifest-path engine/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path engine/Cargo.toml
maturin build -m engine/Cargo.toml --release --out dist-engine && pip install dist-engine/*.whl   # or `maturin develop` in a venv

# the audits (every other benchmark, oracle and baseline: docs/internals.md, "Commands")
python benchmarks/polyglot.py --setup --root /tmp/polyglot   # clone 45 repositories in 14 languages, build their graphs
python benchmarks/polyglot.py --root /tmp/polyglot --baseline benchmarks/results-polyglot.json   # every tool on each
python benchmarks/conformance.py --baseline benchmarks/results-conformance.json   # each language's resolution rules
python benchmarks/incremental_check.py /tmp/polyglot/* --edits 5   # an update writes the graph a full build does
python benchmarks/dogfood.py   # this checkout's graphlore asked about itself
```

CI (`.github/workflows/ci.yml`) runs `ruff check .`, `mypy` and pytest with coverage on Python 3.11–3.12, so code must stay 3.11-compatible, with the engine built from `engine/` of the same commit, never the one on PyPI. The default branch is `master`. `engine/` is `cargo fmt`-formatted (`engine/rustfmt.toml`) and CI checks it.

**Don't run `ruff format .` across the repo:** most Python files are not ruff-formatted (CI doesn't check formatting), so it rewrites them wholesale. Match the surrounding style by hand unless a reformat is the task.

Without the `[treesitter]` extra the multi-language tests skip; with it, a failed grammar download makes them **fail**, not skip. Run `python -c "from tree_sitter_language_pack import get_language; get_language('javascript')"`: a `LanguageNotFoundError: Download error` means the failures are environmental.

**graphlore is used on itself:** ask its tools before grep for who-calls, what-breaks, where-is questions here, on a graph this checkout's engine built (`benchmarks/dogfood.py`); a wrong, empty or slow answer is a finding. `.graphlore-layers.json` is the Architecture order.

## Architecture

`src/graphlore/` is layered bottom → top; each module imports only from earlier entries in this list (plus one sideways import: `routes.py` uses `_strip_quotes` from `apis.py`). A line each here; `docs/internals.md` has what each holds and why.

- `agents_md.py` — the usage guide for agents that read a project file (`render(tools)`; `merge` between its markers). Imports nothing from graphlore.
- `clients.py` — the MCP clients `graphlore setup` knows. Imports nothing from graphlore. A client format changes only with its page re-read (`docs/clients.md` cites them).
- `cli.py` — the `graphlore` console script: no arguments runs `server.main()` (the plugins start it so; never add a required argument), `setup`, `clients`, `agents-md`, `plugins`, `review`, `report`, `check`, `scip`, `hook`.
- `hooks.py` — `graphlore hook pre|post`, Claude Code's and Codex's command hooks. It runs on every tool call of an agent: it imports only `config` and the standard library (never `server`), exits 0, and is silent on any error and under `GRAPHLORE_HOOKS=0`.
- `oauth.py` — OAuth for the HTTP transport, graphlore as a resource server. pyjwt is the `remote` extra; the key fetch is network egress. Imports only `config`.
- `config.py` — `env(name)` reads `GRAPHLORE_<name>`; holds `PROJECT_DIR` and `OUT_DIR_NAME`.
- `plugin.py` — `GRAPHLORE_PLUGINS` (`docs/plugins.md`): finding them; `check_tool`, every tool's rules. Imports only `config`.
- `engine.py` — the native engine from the Python side: `refusal()`, `build()` / `cluster()` in a child process, `file_spans()`, `load_json()`. It never imports `graphlore_engine` at module import.
- `graph.py` — loads `graph.json`, schema-tolerant accessors, adjacency, BFS, cycles, the relation sets, shared state, routes, token estimation. No MCP dependency.
- `algorithms.py` — graph algorithms over plain adjacency maps (routes, PageRank, betweenness, dominators, bridges). Deterministic. Imports nothing from graphlore.
- `history.py` — files that change together, from one local `git log`. A shallow or short history is reported, never read as "nothing changes together".
- `spans.py` — the span engine: per-file definition spans, `_node_for_location`, `_structurally_equal`, and the shared per-file pipeline `_cached_file_analysis`.
- `scope.py` — the analysis scope: parses the `scope` string, detects vendored/minified files, hands back a cached `ScopeView`.
- `apis.py`, `routes.py` — per-file external package API usage and framework route → handler extraction (Python by `ast`, the other languages from the engine's facts).
- `imports.py` — `ImportChecker.kind`: when the import behind a file-level import edge runs. What it cannot judge is kept as `unclassified`, never dropped.
- `scip.py` — a SCIP index read with the standard library, only from files inside the project; `scip.proto`'s field numbers are read from the file, never from memory. Imports only `config`. It holds a rule per indexer: read its entry in `docs/internals.md` before changing it.
- `resolve.py` — `_resolved(nodes, edges)`: the graph's edges confirmed / added / contradicted by the project's SCIP index, as one cached list, never written back. Nothing changes without an index.
- `review.py` — the review analyses with no MCP dependency: unreferenced code, same-named symbols, identical bodies, layer rules.
- `viz.py` — `graph.html`, the offline view of the graph (`viewer.html`: no library, a CSP that allows no request). Repository text is escaped and shown as text, never as markup. What the page works out itself is a marked block with a Python twin that a test holds; a new view is a route and a screen. Read its entry in `docs/internals.md` before changing the page or its analysis; run `benchmarks/viz_cost.py` and `benchmarks/viz_page.mjs` after. Imports only `graph`.
- `embed.py` — the optional dense tier of the built-in search (model2vec, the `[embed]` extra), its model loaded in a thread with a time limit (`GRAPHLORE_EMBED_LOAD_TIMEOUT`), never under `_MODEL_LOCK`. Imports only `config`.
- `search.py` — graphlore's own code search, behind `graphlore_locate` and the duplication scan. Its kernel has a native port; `tests/fixtures/search_golden.json` is the contract both meet bit for bit.
- `server.py` — the whole MCP surface: the `mcp` instance, 33 tools, resources, prompts, toolset trimming, `PluginAPI`, the watcher, HTTP auth, `main()`.
- `change_review.py`, `audit_report.py`, `gate.py` — `graphlore review`, `report` and `check` (the CI gate), on top of the stack: the tools' own functions joined into one report. Deterministic, offline, no model, no score.
- `forge.py`, `scip_index.py` — `review --post` and `graphlore scip` (`--run` runs indexers; never a tool). Both refuse under `config.offline()`; import only `config`.

`graphlore_build` runs the native engine in a child process (`engine.build` / `engine.cluster`, an argv list with no shell), after `engine.refusal` says it can. `query`, `path` and `explain` are graph.json tools, and community naming is sampling or `graphlore_set_labels` only. **graph.json analysis** tools read the graph directly and must keep working with no optional extras installed.

Optional dependencies (`model2vec`/`numpy` for `[embed]`, `tree-sitter`, `tiktoken`, `watchdog`, `uvicorn`, `graphlore_engine`) are imported lazily inside functions and degrade to a fallback or an install hint; nothing may raise `ImportError` at module import.

## Conventions that span files

- **A project folder can be a workspace of several git repositories** (`docs/workspace.md`): a git call runs in the repository of the file it is about (`_repo_dir`, `_workspace`, `_graph_repos`), never in `config.PROJECT_DIR` alone, and paths lead with the repository.
- **Read `config.PROJECT_DIR` by attribute**, never `from .config import PROJECT_DIR`: tests repoint it and `graphlore_project` reassigns it at runtime, so nothing may cache a value derived from it without keying on it. Under `GRAPHLORE_PROJECT_FROM_CLIENT`, `config.project_pending` is True until the client's roots or `graphlore_project` name the project, and `_tool`'s wrapper answers every tool but `_PROJECT_FREE_TOOLS` with `code: project_unknown` meanwhile.
- **Settings go through `config.env("NAME")`** (the `GRAPHLORE_*` spelling only). Several are captured once at import as `server.py` constants (`TOOLSET`, `TRANSPORT`, `RESTRICT_PATHS`, `API_KEY`, …) and tests patch the attribute; others (`SEMANTIC_BACKEND`, `WATCH`, `OFFLINE` via `config.offline()`, `ENGINE` via `engine.requested()`) are read at call time.
- **Network egress:** every path that can reach the network checks `config.offline()` (refuse, or degrade to a local-only variant and say so) and has a row in the "What reaches the network, and when" table of `docs/configuration.md`. The native engine never reaches the network; keep it that way.
- **Repository text is framed:** a tool whose text reply quotes source, docstrings or CLI output wraps it in `_frame_repo_text(...)` and puts `content_trust: _CONTENT_TRUST` and `untrusted_fields` in the payload. graphlore's own notes go outside the frame; errors are never framed.
- **Tool shape:** a plain sync function returning `str`, registered with `@_tool(annotations=...)`, never `@mcp.tool`. `_load_graph()` returns either the graph dict or an error *string*; check `isinstance(graph, str)` and return `_err(msg, as_json)`. Success returns `_fmt(payload, as_json, text)`. With `as_json=True` every path, including errors and no-match, must return parseable JSON.
- **MCP results:** `_tool` registers a wrapper and leaves the module attribute the plain function, so direct calls and tests get the string. The payload `_fmt` / `_err` recorded becomes the result's `structuredContent`. `_err` sets `isError`, and so does `_fmt(..., is_error=True)`. An empty but valid answer (no search hits) is `_fmt`, not `_err`. `_err(msg, as_json, **extra)` keeps `error` a string and adds sibling keys (`code`, `did_you_mean`).
- **The one async tool** is `graphlore_label_communities` (`ctx: Context` and a keyword-only `Resolve` parameter with no default). Blocking work there goes through `anyio.to_thread.run_sync`, and tests drive it over an in-memory session (`_run_in_memory`).
- **Schema tolerance:** read id, label, file, line, type, edge endpoints and relation through the accessors (`_nodes_edges`, `_node_id`, `_node_label`, `_node_file`, `_node_line`, `_node_type`, `_edge_ends`, `_edge_rel`), other fields with `.get()` and a fallback, never `[]`; community is `n.get("community", n.get("cluster"))`. Relation names are compared against the sets in `graph.py` (`_IMPORT_RELATIONS`, `_CALL_RELATIONS`, `_CONTAINMENT_RELATIONS`, …), never against a literal.
- **Labels:** nodes named in edge, neighbor and list rows use `_display_labels(nodes)`; a row that prints its own `file:line` column uses `labels.name(id)`; the resolved subject of a call (`center`, `node`, `seed`) keeps its bare `_node_label`.
- **Import edges go through `ImportChecker`:** a tool that lifts import edges to file level passes `ImportChecker().kind`, one instance per call, so each edge says when its import runs; no edge is rejected. A new source reader covers every language the project already parses or says per language why there is nothing to read (`engine/src/api.rs` is the model).
- **Identity-keyed caches** (`_adjacency`, `_edge_set`, `_name_index`, `_display_labels`, `_edge_index`, …) are keyed on `id()` of the nodes/edges list `_load_graph` hands back: pass those lists through unchanged. The sanctioned derived lists are `_resolved(...)`'s and a `ScopeView`'s.
- **Implicit coupling is stated per pair:** `_shared_state` gives each writer × other toucher its `call_path` and `co_change`; `engine/src/coupling.rs` is its port and the two keep the same rules. A `couples_with` edge is in `_COUPLING_RELATIONS`, never a reference, a cycle or a surprise of its own. Co-change is read through `History.coupled` / `partners` / `coupled_pairs`, and a reply that uses it carries `history`.
- **Name resolution:** every tool that takes a node name resolves it with `_pick_node`, reports `_matched(key, picked)` (several matches, or a substring fallback, which is never silent) and answers a miss with `_not_found(nodes, key, as_json)`, which adds `code: "not_found"` and `did_you_mean`. Don't call `_resolve_node` from a tool.
- **A cut says what it left out:** a budget or limit that drops rows reports `truncated` plus a count or the names left out and a one-line `hint` (`_cut_hint`). Never cut silently. `graphlore_package_apis` and `graphlore_routes` count the source files they have no extractor for in `not_read` (`_not_read(files)`).
- **Spans are generic, and checked on real code:** a node's own span is `_span_of_definition(file, line, bare name)`, not the innermost one; whether a node is test code is `_is_test_node(n)`, not `_is_test_path` of its file. A rule change gets the same change in `engine/src/generic.rs`, then `benchmarks/polyglot.py`.
- **Node-centric tools** (impact, subgraph, neighbors, tests_for) resolve their node as above; they read `_nav_view(nodes, edges, scope, as_json)`, the resolved edge list under a scope that leaves nothing out by default; they order rows production-before-tests; and an empty result carries `_EMPTY_NOTE`. `_resolved` edges are never written back.
- **Analysis scope:** a tool that ranks or audits the graph takes `scope: str = ""` and goes through `_scope_view(nodes, edges, scope, as_json)`. Compute on `view.nodes` / `view.edges`, label with `_display_labels(all_nodes)`, put `view.payload()` under `"scope"` and wrap the text in `_with_note(text, view)` so what was left out is always stated.
- **Path confinement:** every path from the graph, a semantic chunk or a file/node argument is resolved through `spans._resolve_in_project`, usually via `_cached_file_analysis` or `_read_source_lines`; don't open such paths directly. Outside it on purpose: `graphlore_build`'s `path` (the opt-in `RESTRICT_PATHS`, forced on for HTTP transports), `graphlore_project` (refused under `RESTRICT_PATHS`) and the git-reported paths of freshness/diff/watch.
- **`server.py` re-exports private helpers** from the lower modules (`# noqa: F401`) because tests reach them as `server._x`; a new one tests reach so joins the re-export block.
- **stdout is the protocol on stdio transport**; diagnostics (boot banner, warnings, watcher logs) go to stderr.
- **Naming:** `graphlore_*` tools and `GRAPHLORE_*` variables belong to this project. A build writes `graphlore-out/` (`config.OUT_DIR_NAME`) and `.graphlore_labels.json` (`config.LABELS_FILE`); a walk leaves out only the output name (`config.out_dir_names()`, `server._in_out_dir`).

## When adding or changing a tool

A tool is registered with `@_tool(annotations=ToolAnnotations(...))` in `server.py`; keep it read-only unless it genuinely mutates state and set the matching hint. The change also touches:

- the tool list in the `server.py` module docstring, and `LEAN_TOOLS` / `LOCATE_TOOLS` if it belongs in a trimmed surface. `lean` is the default surface, so a tool outside it is invisible to most users unless they set `GRAPHLORE_TOOLSET=full` (the plugin does)
- `_instructions(active)` and the prompts (`_render_prompt` steps) if the tool belongs in the recommended flow: they name a tool only when it is registered. A reply that points to another tool wraps the pointer in `_tool_hint(name, text)`
- `test_tool_and_prompt_registration` in `tests/test_tools.py`, which asserts the exact tool count (33)
- the tool tables in `docs/tools.md`, the README's table of the 12 `lean` tools if the tool is in that set, and the "33" / "12" counts in both
- its docstring: a description of at most 900 characters (what it is for, what the reply carries) and an `Args:` entry for every parameter, which `_describe_parameters` moves onto the input schema; parameters stay plain types (a mapping is a JSON string with `_JSON_OBJECT_ARG` and `_json_object`, an optional number a sentinel default, never `X | None`). `test_every_parameter_has_a_description_and_descriptions_stay_short` and `test_input_schemas_use_what_every_function_calling_api_takes` hold the limits
- `skills/graphlore-explore/SKILL.md` (shipped to users by every plugin; `.claude/skills/graphlore-explore` links to it)
- `CHANGELOG.md` under `[Unreleased]` — every behavior change gets an entry there (Keep a Changelog format)

The version is duplicated in `pyproject.toml`, `server.__version__`, `.claude-plugin/plugin.json`, `plugin.json`, `gemini-extension.json` and `server.json` (twice there; tests compare all but the first), and recorded in `uv.lock`; run `uv lock` after a bump. The release steps, including the PyPI publish workflow, are under "Releasing" in `CONTRIBUTING.md`.

## Documentation layout

`README.md` is the landing page and PyPI's long description: what graphlore is, quick start, the 12 `lean` tools, the benchmark headline, a short FAQ (full: `docs/faq.md`). Keep it short; detail goes to `docs/`:

- `docs/tools.md` — all 33 tools, resources, prompts, what a result carries
- `docs/concepts.md` — resolved edges, import checks, analysis scope, freshness, the search bridge, naming communities
- `docs/review.md`, `docs/report.md`, `docs/check.md` — `graphlore review`, the root `action.yml`, GitLab and Gitea (`examples/ci/`); `report`; `check`
- `docs/workspace.md` — a folder of several repositories built and read as one graph
- `docs/plugins.md` — writing, enabling a plugin
- `docs/configuration.md` — running, the plugins, toolsets, transports, the network table, environment variables
- `docs/clients.md` — each MCP client's config file, key, add command and limits, with the page each was read from; `graphlore setup`, `graphlore agents-md`
- `docs/demo/` — the README's two videos, replays of recorded sessions (`session.py`, `player.html`, `render.mjs`). Nothing is written by hand: record again, never edit `session*.json`, and keep the README's list under each in step. No Markdown goes there
- `docs/benchmark.md`, `docs/benchmark-{polyglot,agents,competitors}.md` — the span join, scale and search; every tool on 45 repositories (baseline `benchmarks/results-polyglot.json`); coding agents on 16 questions; six other tools on 15 repositories (by hand, not in CI)
- `examples/storefront/` — a sample application in three languages and `tour.py`, which writes `TOUR.md`. A changed reply fails `test_the_storefront_tour_finds_what_it_says`; regenerate with `python examples/storefront/tour.py --markdown examples/storefront/TOUR.md`
- `docs/resolution-rules.md`, `docs/open-cases.md` — generated: the name-resolution rules as a checklist (`benchmarks/conformance.py --markdown`) and the cases that do not hold (`benchmarks/open_cases.py`)
- `docs/rule-sources.md` — where each language's rules are read from, and the phases of that work
- `docs/comparison.md` — graphlore beside other tools: each claim from the project's own page, dated, left out when it could not be read there. Keep it so
- `docs/native-engine.md` — the native engine for users: what it extracts, beside graphify, the roadmap
- `docs/engine-rules.md` — the engine's resolution rules by language and version; a new rule goes there
- `docs/internals.md` — the long form of this file

`website/` is the site GitHub Pages serves, with no text of its own: `website/build.py` renders `README.md` and every page of `docs/` (a new `docs/*.md` gets a row in its `NAV`), writes `llms.txt`, `llms-full.txt` and the schema.org data, and fails on a link or anchor that leads nowhere (`test_the_website_builds_from_the_readme_and_the_docs`). The install commands of `website/index.html` are the README's word for word. The pages allow no inline style or script and no other host; `--url` is the address the site is served at. Check a change by building (`python website/build.py --out _site --demo`) and opening it. It deploys from master.

Links from the README into the repository are absolute (`https://github.com/yasinyaman/graphlore/blob/master/...`) because relative links break on PyPI; links between the `docs/` files are relative. The README's first paragraph and its FAQ headings are written to be quoted by search engines and AI assistants: keep them plain, literal and true to the code.

## MCP Registry entry

`server.json` at the root is the manifest for the official MCP Registry (schema `2025-12-11`). Its `name` (`io.github.yasinyaman/graphlore`) must also appear as `mcp-name: ...` in `README.md`: the registry finds it in the PyPI README to verify ownership, so the HTML comment under the README title is load-bearing. The description is limited to 100 characters, the environment variables it lists must be ones the server reads, and its toolset choices must match `TOOLSETS`; `test_mcp_registry_manifest_stays_in_sync` checks all of this. Publishing is manual, after a PyPI release ("Releasing" in `CONTRIBUTING.md`).

## Plugins

The repository root is itself a plugin, in three formats, and its own marketplace:

- **Claude Code:** `.claude-plugin/plugin.json` and `.claude-plugin/marketplace.json` (`"source": "./"`; Codex and Copilot CLI read that marketplace file too). Its hooks are `hooks/hooks.json`; the manifest has no `hooks` key, which would run each hook twice. They run `python3 -m graphlore.hooks` with `PYTHONPATH=${CLAUDE_PLUGIN_ROOT}/src`.
- **Agent Plugins 1.0** (Codex, Copilot CLI, Cursor): `plugin.json` at the root (a closed schema), `mcp.json` and `skills/`.
- **Gemini CLI:** `gemini-extension.json` with `.gemini-extension/GRAPHLORE.md` as its context file (`agents_md.render` of the full toolset). Without `contextFileName` Gemini would load the root `GEMINI.md`, this repository's own guide, into every user's session.

Consequences:

- `skills/` is what every plugin ships to users. Anything added there is installed for everyone.
- Every manifest's MCP server runs `uvx --from "graphlore[treesitter,embed] @ <its own copy>" graphlore`: renaming the console script, the package or those extras breaks the plugins. `test_plugin_manifests_stay_in_sync` holds the manifests together.
- An Agent Plugins client names no project: `mcp.json` sets `GRAPHLORE_PROJECT_FROM_CLIENT=1` and never `GRAPHLORE_PROJECT_DIR`.
- Users stay on a manifest's `version`: a fix reaches plugin users only with a version bump.
- Check manifest changes with `claude plugin validate --strict .`.
- Claude Code's project instructions live in `.claude/CLAUDE.md`, not at the root: a `CLAUDE.md` at a plugin root is not loaded as plugin context and makes the validator warn.

## The native engine (`engine/`)

The general rules; `docs/internals.md` has each in full. **Before changing resolution for a language, read the sections the index of `docs/engine-rules.md` lists for it, and write the new rule there**, not here.

- **Spans:** `src/generic.rs` is the port of `spans.py`'s definition rule, in the same order, and `src/parse.rs` of its source blanking (`_blank_*`): a change in one is the same change in the other. `tests/test_engine.py` asserts that `graphlore_engine.file_spans` equals `spans._spans_treesitter` per language.
- **A language** is a `Lang` variant, a row in `SPECS` (`src/lang/mod.rs`) and a module implementing `LanguageModule`, whose methods default to the generic rule; with it a sample in `tests/grammars_load.rs`, goldens in `tests/spans_golden.rs` and `tests/edges_golden.rs`, and a resolver for its module paths in `src/resolve/modules.rs`.
- **Resolution:** `src/refs.rs` reads the uses and typed names, `src/resolve/` turns them into edges, in the order documented at the top of `resolve/mod.rs`. Scope lookups are `EXTRACTED`; a project-wide guess by name alone is `INFERRED` and needs evidence. Never add a lookup that guesses before the scopes are exhausted; an external module's contents name nothing; what the facts do not say is never a mismatch (`fit`); a path resolved while typing another goes through `local_type` or `type_of_path`'s depth guard.
- **A rule that is one language's asks which language it is reading** (`parse::current()`, `Family`, `FileFacts::lang`): the reader and the resolver are shared by the 14 languages. A new name table or spelling rule is run through `benchmarks/neutrality.py --tables NAME`.
- **A rule is a case before it is code:** read it out of the language's own tools (`docs/rule-sources.md`), add the case to `benchmarks/conformance.py`, then the code, a golden in `engine/tests/` and every baseline (`conformance.py`, `positions.py`, `unresolved.py`, `verify_graphify.py`); the compilers' oracles (`benchmarks/oracle_*.py`) judge a change to the shared resolver. A failing case is an open defect, not a failing test.
- **Edges:** one per `(source, target, relation)`, both ends real nodes (external names get `type: "external"` nodes), with `source_file` / `source_location`, `confidence` and `context`; import edges carry `runs`. The resolver's edges stay `TypedEdge`s to the write: `build` never makes them JSON objects.
- **Determinism:** communities (`src/community/`) visit nodes by a hash of their id, start from the previous graph's and stay put across rebuilds; their weights change only with numbers. An update and a full build write the same graph.json byte for byte (`tests/incremental.rs`, `benchmarks/incremental_check.py`), with one resolve worker or several: nothing a file's resolution gives may depend on which files its worker resolved before it.
- **Incremental resolution** (`src/resolve/trace.rs`, `reuse.rs`): every read of another file's data goes through what records it (`Traced`, `FileKeyed`, `Named`); `.raw()` is for building the indexes and the passes after the main loop; a scan of every file is a table built in `index_scans`; a new cache is emptied per file or kept with its frame. Read the long form first; run `GRAPHLORE_REUSE_VERIFY=1` on the audit repositories after.
- **The facts cache** (`src/cache.rs`): raise `FORMAT` when what an `Entry` holds changes; a new field of `FileFacts` must deserialize.
- **Ports kept in step with Python**, a rule changed in one changed in the other: `src/coupling.rs` and `graph._shared_state`; `src/http/` and `routes.py` (`tests/http_golden.rs`); `src/search.rs` and `search.py`'s kernel (`tests/fixtures/search_golden.json`); `walk::workspace_repos` and `config.workspace_repos`; `src/algo.rs` and `algorithms.py` (`tests/test_engine.py`).
- **State and documents:** `src/state.rs`, `src/resources.rs` and `src/docs/` have a golden per rule (`tests/state_golden.rs`, `resources_golden.rs`, `docs_golden.rs`). `community::detect` skips the derived relations (`couples_with`, `documents`, override `dispatches_to`): when adding one, check that communities stay where they were.
- **Walking:** `src/walk.rs` honours `.gitignore` for what git does not track and reads what it does. In a workspace each repository is asked for its own files (`docs/workspace.md`).
- **Tree-sitter:** read a node's child with `parse::Fields::by_field` and its kind with `parse::Kinds::kind_str`, never `child_by_field_name` / `kind`; never climb with `parent()` in a per-node visitor (the walk passes `anc`). Grammar crates depend only on `tree-sitter-language`; Kotlin is `tree-sitter-kotlin-sg`.
- **graph.json keeps graphify's shape:** node-link top level, path-slug ids, labels `name()` / `.name()` / bare, a file hub per file, `source_location` leading with the definition line. Additions are extra keys; never write `type` or `line` on code nodes, which the accessors prefer.
- **Versions:** the engine's version lives only in `engine/Cargo.toml`. `SCHEMA_VERSION` (`src/lib.rs`) changes when readers must know; `engine.SUPPORTED_SCHEMAS` lists the ones graphlore reads. graphlore pins `graphlore-engine` to its minor (`>=0.5.83,<0.6`; the `engine` extra is kept empty): the engine is published first (an `engine-vX.Y.Z` tag), then the pin and `uv lock` follow.

## Reading a language's rules: the sweep

A language's name-binding rules are read out of its specification and its compiler's binder section by section, to the end, not found one at a time on repositories (`docs/rule-sources.md`, "Phase 2b: the sweep"). The work is split by model on purpose:

- **A smaller model extracts** (Claude Code: `.claude/workflows/rule-sweep.js`, Sonnet): per group of sections, every rule with its section, the source's own words, and the case of `benchmarks/conformance.py` that holds it, a new case, or why the engine does not follow it. A second reader looks for what the first missed, until a round finds nothing. The readers write no file of the repository and never touch the engine.
- **The strongest model verifies and fixes:** it runs `benchmarks/sweep_check.py` on the result (each new case given to the compiler, to the type checker where one answers, and to the engine), reads every case and every "not followed" reason before merging, writes the ones that pass under `found_by("sweep")` and the rows into `benchmarks/rule_inventory.py`, then fixes the engine the usual way (case, code, golden, every baseline).
- **Done** when `python benchmarks/rule_inventory.py --lang L --sections` reads no section as `not read`.

## Tests

Everything is in `tests/test_tools.py`, except the native engine's end-to-end tests (`tests/test_engine.py`, skipped without `graphlore_engine`); its Rust tests are in `engine/tests/`. An autouse fixture clears `GRAPHLORE_ENGINE` for every test. `tests/conftest.py` pins `server.TOOLSET = "full"` for every test: `server.main()` trims the shared `server.mcp` for real, and the default is `lean`. Tests call tool functions directly (`server.graphlore_overview(as_json=True)`) and parse the result. The `project` fixture gives a temp project with the 5-node fixture graph; `empty_project` has no graph. Tests needing a specific shape write their own `graphlore-out/graph.json` into `tmp_path` and repoint `PROJECT_DIR`. Protocol-level behavior (schemas, sampling) uses the SDK's in-memory `Client(server.mcp)` driven by `asyncio.run`; there is no pytest-asyncio. Freshness/diff tests build a real git repo in `tmp_path`.
