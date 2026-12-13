# Plan: what Graphify has and graphlore does not

An implementation plan, written to be executed one work package at a time by a
coding agent that has not seen the conversation it came from. Everything it
needs is in this file, in `AGENTS.md`, and in the two repositories.

- **graphlore** as read: `master` at `98ac072` (2026-12-09), with engine 0.5.84
  from PyPI.
- **Graphify** as read: `https://github.com/Graphify-Labs/graphify` at
  `10e7522ede1b4ddd1421bdc6c710988dfe9bc35a` (2026-12-09, `graphifyy` 0.9.129).
  Paths written `graphify:…` below are in that repository at that commit.

## 0. How to work from this plan

1. **One work package (WP) per branch and per pull request.** They are
   independent unless a WP says "needs WP-x". Do not batch them.
2. **Before a WP, read:** `AGENTS.md` whole, the sections of
   `docs/internals.md` for the modules the WP touches, and the Graphify files
   the WP names. Clone Graphify beside the project, never inside it:

   ```bash
   git clone https://github.com/Graphify-Labs/graphify /tmp/graphify
   ```

   ```bash
   git -C /tmp/graphify checkout 10e7522ede1b4ddd1421bdc6c710988dfe9bc35a
   ```

3. **Graphify is a behavioural reference, not a source.** It is Apache-2.0,
   graphlore is MIT. Read what a feature does and write graphlore's own code in
   graphlore's conventions. Copy no code, no prompt text, no skill text.
4. **Re-check "Today in graphlore" before coding.** Each WP states what was
   true at `98ac072`. If master has moved, verify it again with the command the
   WP gives; if the gap has closed, skip the WP and say so.
5. **Stop at an owner decision.** WPs marked **decision** in section 1 have a
   question only the repository owner answers. Each has a default. Ask before
   starting; do not pick silently.
6. **Every WP ends with the same checklist** (section 2). A WP is not done
   until all of it holds.
7. **Order.** Phase A first, in the order listed: small, pure Python, no engine
   release. Phase B next. Phase C is engine work; each WP there is an engine
   release (`engine-vX.Y.Z` tag) before graphlore can use it. Phase D any time.

## 1. The work packages at a glance

| WP | What | Where | Size | Owner decision |
|---|---|---|---|---|
| A1 | A heading's section through `graphlore_fetch` **(done, Unreleased)** | Python | S | no |
| A2 | Read commands on the CLI (`def`, `callers`, …, `build`) **(done, Unreleased)** | Python | M | no |
| A3 | `graphlore git-hooks install` **(done, Unreleased)** | Python | M | no |
| A4 | `graphlore export` (GraphML, Cypher, Mermaid, wiki, Obsidian) **(done, Unreleased)** | Python | M | push to Neo4j: default no |
| A5 | Community resolution as a setting **(done, Unreleased; engine 0.5.87 to publish, then the pin)** | engine + Python | S | no |
| A6 | A project settings file | Python | S | **decision**: do it at all (asked 2026-12-12, not answered) |
| B1 | Open pull requests against the graph (`graphlore prs`) **(done, Unreleased: CLI + tool)** | Python | M | **decided 2026-12-12**: CLI and an MCP tool (`graphlore_prs`, 34 tools) |
| B2 | A graph.json merge driver; several graphs as one **(done, Unreleased)** | Python | S | **decided 2026-12-12**: the merge driver and several graphs read as one |
| B3 | A `project` argument on every tool call | Python | M | **decision**: do it at all (asked 2026-12-12, not answered) |
| B4 | Work memory (`note`, `lessons`) | Python | M | **decision**: do it at all (asked 2026-12-12, not answered) |
| C1 | Package manifests: declared dependencies as nodes **(done, Unreleased; engine 0.5.87, schema 8)** | engine + Python | L | no |
| C2 | Single-file components: Vue, Svelte, Astro **(done, Unreleased; engine 0.5.87)** | engine + Python | L | no |
| C3 | Rationale comments and ADR / RFC citations **(done, Unreleased; engine 0.5.87)** | engine + Python | L | no |
| C4 | SQL schema files joined to the code that reads the tables **(done, Unreleased; engine 0.5.87)** | engine + Python | L | no |
| C5 | More languages, one at a time **(Lua and Elixir phases 1–3 done, Objective-C phases 1–3; Unreleased; engine 0.5.87)** | engine + Python | XL each | **decided 2026-12-12**: Lua, Elixir; **then by enterprise use (owner, 2026-12-12)**: Objective-C, Dart, Groovy, VB.NET, F#, Apex, PowerShell, Bash, Terraform/HCL, T-SQL, R, COBOL |
| C6 | Semantic extraction of documents by MCP sampling | Python | XL | **decision**: do it at all (asked 2026-12-12, not answered) |
| D1 | More clients for `graphlore setup` **(done, Unreleased: 4 of 11; the rest not reachable)** | Python | S each | no |
| D2 | A Dockerfile for the HTTP transport **(done, Unreleased)** | repo | S | no |

Not gaps, checked and left out on purpose (do not implement):

- `graphify diagnose` is `diagnose multigraph`, a diagnostic of Graphify's own
  NetworkX migration. graphlore has no such thing to diagnose.
- `affected` with a relation filter: `graphlore_impact(relations=…)` has it.
- `get_community`, `import_cycles`, `shortest_path`, `god_nodes`, `graph_stats`:
  `graphlore_communities`, `graphlore_cycles`, `graphlore_path`,
  `graphlore_god_nodes`, `graphlore_overview`.
- `graphify check-update`: a network call for a version number. No.
- Audio, video and image inputs, `add <url>`, Google Workspace export, a live
  Postgres connection (`pg_introspect`): each needs a model, the network or a
  database. The native engine never reaches the network (`AGENTS.md`), and
  graphlore ships no model. See C6 for the one part that fits.
- 32 README translations: not a feature.

## 2. The checklist every WP ends with

From `AGENTS.md`; the WP sections name only what is specific to them.

- `ruff check .`, `mypy` and `pytest -q --cov` pass (coverage floor 80%), on
  Python 3.11 syntax. Never run `ruff format .`.
- Tests are in `tests/test_tools.py` (engine end-to-end in
  `tests/test_engine.py`, Rust in `engine/tests/`). No pytest-asyncio.
- `CHANGELOG.md` has an entry under `[Unreleased]`.
- Documentation: the page of `docs/` the feature belongs to; a new
  `docs/*.md` gets a row in `NAV` of `website/build.py`, and
  `python website/build.py --out _site --demo` builds.
- Optional dependencies are imported inside functions and degrade to a hint.
  Nothing raises `ImportError` at module import.
- Anything that can reach the network checks `config.offline()` and has a row
  in "What reaches the network, and when" of `docs/configuration.md`.
- Repository text in a reply or a written file is escaped for the format it
  goes into and, in a tool reply, framed with `_frame_repo_text`.
- A path from the graph or an argument goes through
  `spans._resolve_in_project`.
- `graphlore` with no arguments still runs the server. No new required
  argument on the bare command.
- If a tool was added or its parameters changed: every item of "When adding
  or changing a tool" in `AGENTS.md` (tool count 33 in the test and the docs,
  docstring limits, `skills/graphlore-explore/SKILL.md`, …).
- If `engine/` changed: `cargo fmt --check`, `cargo clippy -- -D warnings`,
  `cargo test`, a golden per rule, `FORMAT` of `src/cache.rs` raised when an
  `Entry` changed, an update still writes the graph a full build writes
  (`benchmarks/incremental_check.py`), `benchmarks/polyglot.py` against its
  baseline, and the engine is published before graphlore's pin moves.

---

# Phase A: small, pure Python first

## A1. A heading's section through `graphlore_fetch`

**Graphify:** `get_section` (MCP) and `graphify section` (CLI):
`graphify:graphify/sections.py`. Given a heading node, it returns the text
from the heading to the line before the next heading of the same or a
shallower level, read from the file as it is now.

**Today in graphlore (verified by running it).** The engine writes heading
nodes with their section end, but `graphlore_fetch` returns only the heading
line. Reproduce:

```bash
mkdir /tmp/a1 && cd /tmp/a1 && printf '# Top\n\nintro\n\n## Install\n\npip install it\n\n### Extras\n\nmore\n\n## Usage\n\nrun\n' > README.md && printf 'def go():\n    return 1\n' > a.py && GRAPHLORE_PROJECT_DIR=$PWD python -c "from graphlore import server; server.graphlore_build(); print(server.graphlore_fetch(['Install']))"
```

It prints `# Install  (README.md:5-5)` and the one line `## Install`. The node
in graph.json is `{"kind": "heading", "level": 2, "source_location": "L5-L12",
"end_line": 12}`: the span is there, and unused. The cause is in
`graphlore_fetch` (`src/graphlore/server.py`): a heading has no definition span
(`_span_of_definition` returns nothing for a `.md` file) and `_carried_span`
wants `region_start`, which a heading does not carry.

**Design.** No new tool; the count stays 33.

1. In `server.py`, a helper `_heading_span(n, line) -> tuple[int, int] | None`:
   for a node whose `n.get("kind") == "heading"` and whose `end_line` is an
   `int >= line`, the span `(line, end_line)`.
2. `graphlore_fetch` uses it after `_span_of_definition` and `_carried_span`
   find nothing. The entry says `"kind": "section"` so a reader knows it is
   prose, not code.
3. **A file edited since the build.** The stored `end_line` is then wrong. Do
   what Graphify does: find the boundary in the live file. Write
   `_live_section(file, line, level)` that reads the file through
   `_read_source_lines` and scans forward for the next heading of the same or a
   shallower level. It must know a `#` inside a fenced code block is not a
   heading (track ``` and `~~~` fences) and must read setext headings
   (`===` / `---` underlines). Use it only when `_file_changed(drift, f)` is
   true, and keep `file_changed_since_build: true` in the entry. reStructuredText
   files: use the carried span and the warning only; say so in the docstring.
4. If the line the graph names no longer holds a heading with the node's
   label, report `span_mismatch` as the code path does.
5. The same for `graphlore_node_details` if it prints source for a node
   (check; it shares the span logic or it does not).

**Tests.** A Markdown project in `tmp_path` built with the engine
(`tests/test_engine.py`, skipped without `graphlore_engine`): the section with
its subsection; the last section of the file; a `#` inside a fence; the file
edited after the build (a paragraph added above, a paragraph added inside);
`as_json=True`; the budget cut.

**Docs.** `docs/tools.md` (`graphlore_fetch`), the tool's docstring (≤ 900
characters), `skills/graphlore-explore/SKILL.md` (a line: fetch a heading to
read its section), `docs/comparison.md` if it has a row this changes.

**Done when** the command above prints lines 5-12.

## A2. Read commands on the CLI

**Graphify:** `graphify def|callers|callees|chain|importers|tests|outline`
(`graphify:graphify/terse.py`) and `graphify query|path|explain`. Output is in
the shape `rg` prints: `file:line  source line`, one answer per line, no
banner. Exit codes: `0` an answer, `3` an ambiguous name, `4` no such node.
`callers` also runs `rg` and lists call lines the graph has no edge for.

**Today in graphlore.** `src/graphlore/cli.py` has `setup`, `clients`,
`agents-md`, `review`, `report`, `hook`. The graph is readable only over MCP.
A shell script, a CI job, or an agent with no MCP cannot ask it anything, and
nothing on the CLI builds a graph (`python -m graphlore_engine build` does, but
it does not write `build_state.json`, so freshness reads it against HEAD
alone; `docs/concepts.md`, "post-commit hook").

**Design.** A new module `src/graphlore/lookup.py`, on top of the stack like
`change_review.py` (it may import `server`; `cli.py` imports it inside the
command function). Each command calls the tool functions or their helpers and
prints lines; it holds no analysis of its own.

| Command | Reads | Prints |
|---|---|---|
| `graphlore build [PATH] [--update] [--code-only]` | `server.graphlore_build` | the build report |
| `graphlore def NAME` | `_pick_node` and the name index | every definition of the name, `file:line  text` |
| `graphlore callers NAME [--hops N]` | the edges `graphlore_impact(direction="dependents", relations=calls)` reads | `file:line  caller` per call site |
| `graphlore callees NAME` | the same, `direction="dependencies"` | `file:line  callee` |
| `graphlore chain FROM TO` | `graphlore_path` restricted to call relations | one hop per line |
| `graphlore importers FILE_OR_MODULE` | file-level import edges through `ImportChecker().kind` | `file:line  kind` |
| `graphlore tests NAME` | `graphlore_tests_for` | `file:line  test` |
| `graphlore outline FILE` | `graphlore_skeleton(file=…)` | `line  kind  name`, in line order |
| `graphlore query "…"`, `path A B`, `explain NAME` | the tools of those names | their text reply |

Rules:

- Shared flags: `--project DIR` (`cli._use_project`), `--json` (the tool's
  `as_json=True` payload, one JSON document), `--scope`.
- Exit codes: `0` an answer (an empty but valid answer included, as in
  `_fmt`), `1` no graph or an engine refusal, `2` usage, `3` the name matched
  several definitions, `4` the name matched nothing. On `3` print the
  candidates as `file:line  label` on stderr; `--first` takes `_pick_node`'s
  pick instead and says which on stderr. On `4` print `did_you_mean` on stderr.
  `def` lists every match and exits `0`: several definitions are its answer.
- Relation names come from the sets in `graph.py`, never a literal.
- Labels through `_display_labels`; rows production before tests.
- A cut is stated on stderr (`truncated`, the count), never silent.
- stdout carries only the answer. Notes, scope notes and warnings go to stderr.
- `callers --verify`: when `rg` is on `PATH`, run `rg -n -w -- NAME` as an argv
  list with no shell, in the repository of the definition (`_repo_dir`), and
  print the lines that are a call by text and have no edge, under a
  `not in the graph:` line on stderr. Without `rg`, say so and continue. This
  is local; it is not network egress.

**Tests.** Each command on the `project` fixture through `cli.main([...])`
with `capsys`: the answer, each exit code, `--json` parses, an ambiguous name,
a miss with a suggestion, no graph.

**Docs.** A new `docs/cli.md` (a row in `NAV`) with one example per command
and the exit codes; a short pointer from the README's quick start;
`agents_md.py` gains a line for agents with no MCP only if the owner wants it
(ask in the pull request, do not add it unasked: `.gemini-extension/GRAPHLORE.md`
is `agents_md.render` of the full toolset and has to be regenerated with it).

## A3. `graphlore git-hooks install`

**Graphify:** `graphify hook install|uninstall|status`
(`graphify:graphify/hooks.py`): post-commit, post-checkout, post-merge and
post-rewrite hooks that rebuild in the background, written as a marked block
appended to whatever hook is already there.

**Today in graphlore.** `docs/concepts.md` shows a post-commit script to paste
by hand. `graphlore hook pre|post` is something else (the agents' command
hooks, `hooks.py`); do not reuse that name or that module.

**Needs A2** (`graphlore build --update`, so the hook's build writes
`build_state.json`).

**Design.** A new module `src/graphlore/githooks.py` importing only `config`
and the standard library, and a subcommand `graphlore git-hooks
install|uninstall|status [--project DIR]`.

- **Which hooks.** `post-commit`, `post-checkout` (only when the third
  argument is `1`, a branch switch), `post-merge`, `post-rewrite` (only for
  `rebase`; an amend already ran post-commit).
- **Where.** `git rev-parse --git-path hooks` in each repository, which
  honours `core.hooksPath` and linked worktrees. If `core.hooksPath` points
  outside the repository (a shared hooks directory), refuse and say why.
- **A workspace** (`config.workspace_repos`): install in every repository of
  the workspace; each hook rebuilds the workspace's project directory, written
  into the script as an absolute path.
- **The block.** Between `# >>> graphlore >>>` and `# <<< graphlore <<<`.
  Install replaces the block if present and appends it otherwise, creating the
  file with `#!/bin/sh` and mode `0755` when there is none. Uninstall removes
  the block and deletes the file only if nothing else is left but the shebang.
  Never touch a line outside the markers.
- **What the block runs.** `"<sys.executable>" -m graphlore build --update
  --project "<dir>" >/dev/null 2>&1 &`, with the interpreter that ran
  `install` (the hook must work when `graphlore` is not on `PATH`). Quote both
  paths; refuse a path holding a quote, `$`, a backtick or a newline.
- **When it does nothing.** `GRAPHLORE_SKIP_HOOK=1`; a rebase, merge or
  cherry-pick in progress during post-commit (`rebase-merge/`,
  `rebase-apply/` in the git directory); a build already running (a lock file
  under `graphlore-out/`, with a stale-lock age).
- **`status`** prints per repository and per hook: installed, absent, or
  installed by another interpreter.
- POSIX `sh` only. On Windows git runs hooks through its own `sh`; write the
  interpreter path with forward slashes and test the quoting.

**Tests.** A real git repository in `tmp_path` (as the freshness tests do):
install twice is one block; an existing hook keeps its lines; uninstall
restores the file byte for byte; `core.hooksPath`; a workspace of two
repositories; a commit actually runs the hook (make the block's command a
`touch` through a test seam, or wait on the lock with a timeout).

**Docs.** Replace the hand-pasted script in `docs/concepts.md` with the
command; `docs/cli.md`; `docs/workspace.md`.

## A4. `graphlore export`

**Graphify:** `graphify export html|callflow-html|obsidian|wiki|svg|graphml|neo4j|falkordb`
(`graphify:graphify/export.py`, `wiki.py`, `callflow_html.py`,
`exporters/graphdb.py`).

**Today in graphlore.** `viz.py` writes `graph.html`; `audit_report.py` writes
the report. No other format.

**Design.** A new module `src/graphlore/export.py` that, like `viz.py`,
imports only `graph` and the standard library, and a subcommand `graphlore
export FORMAT [--project DIR] [--output PATH] [--scope SCOPE]`. Default output
is under `graphlore-out/`. Each writer is a function `to_x(nodes, edges, …) ->
str` (or a dict of file name → text for a folder), deterministic: nodes and
edges sorted by id, no timestamp in the content.

In this order, each its own commit:

1. **`graphml`** → `graphlore-out/graph.graphml`. Keys for label, file, line,
   kind, community, relation, confidence. Escape with
   `xml.sax.saxutils.escape` / `quoteattr`; drop characters XML 1.0 forbids.
2. **`cypher`** → `graphlore-out/graph.cypher`. `MERGE` statements a user
   pipes into `cypher-shell`. Labels and relation types are sanitized to
   `[A-Za-z0-9_]`; every string is a quoted literal with `\` and `'` escaped.
3. **`mermaid`** → `graphlore-out/architecture.md`: a Markdown file with
   ```` ```mermaid ```` blocks, one `flowchart LR` of the communities (an edge
   per pair of communities, labelled with the count of edges between them) and
   one flowchart per community of its most connected nodes, capped, with the
   cut stated in the text. Not an HTML page: a page would need Mermaid's
   script, and graphlore's pages allow no library and no request. GitHub and
   most editors render the Markdown. Node text goes in `["…"]` with `"`
   written as `#quot;`.
4. **`wiki`** → `graphlore-out/wiki/`: `index.md`, a page per community (its
   name, files, most connected nodes, the communities it has edges to), a page
   per god node. Relative Markdown links. Community names come from
   `.graphlore_labels.json` when present.
5. **`obsidian`** → the same content with `[[wikilinks]]` and YAML front
   matter. Refuse to write into a directory that has files this export did not
   write (keep a manifest of written files there, as Graphify does) unless
   `--force`.

Not in this WP: `svg` (graph.html covers looking at the graph; a layout
engine is not worth carrying), the D3 tree (that would be a route and a screen
in `viewer.html`; a separate proposal), and **pushing to Neo4j or FalkorDB**.
A push is network egress with credentials. Default: do not build it; the
Cypher file is the hand-off. If the owner asks for it: an optional extra, the
driver imported inside the function, the password read from an environment
variable only, refused under `config.offline()`, a row in the network table.

**Tests.** Per format: the fixture graph exports; the output parses
(`xml.etree` for GraphML); a label holding `<`, `"`, `]`, a backtick and a
newline survives as text; two runs are byte-identical; `--scope` leaves out
what it says.

**Docs.** `docs/cli.md`, `docs/tools.md` or a short `docs/export.md`.

## A5. Community resolution as a setting

**Graphify:** `--resolution 1.5` (more, smaller communities) and
`--exclude-hubs 99` (`graphify:graphify/cluster.py`, `analyze.py`).

**Today in graphlore.** `engine/src/community/mod.rs` has a constant
`RESOLUTION`, written into the graph's header (`"resolution": RESOLUTION`).
Neither `engine.cluster` nor `graphlore_build` takes one.

**Design.**

- Engine: `build` and `cluster` in `src/py.rs` take an optional
  `resolution: f64`; `community::detect` uses it; the header records the value
  used. **An update reads the value from the previous graph's header** when
  none is given, so an update and a full build with the same setting still
  write the same bytes (`tests/incremental.rs`: add a case with a
  non-default value). Reject values outside a sane range (say 0.1–10).
- Python: `GRAPHLORE_COMMUNITY_RESOLUTION` read at call time through
  `config.env`, passed by `engine.build` / `engine.cluster`. No tool
  parameter (the build tool's surface stays as it is).
- A changed resolution renames communities: `.graphlore_labels.json` names
  then belong to other groups. Check what the labels file is keyed on and make
  the build say how many names it dropped, as it already does on a re-cluster.
- `--exclude-hubs`: `graphlore_god_nodes` already takes `scope` and `rank`.
  Read Graphify's flag, decide whether `scope` covers the case (leaving
  utility hubs out of the ranking); only if it does not, add a
  `min_percentile`-style argument. Likely nothing to do: write the finding in
  the pull request.

**Finding (`--exclude-hubs`).** Graphify's `exclude_hubs_percentile` (its
`cluster.py` and `analyze.god_nodes`, issue #919) drops the nodes above a
degree percentile from the partition, reattaches them by their neighbours'
vote, and leaves them out of the god-node ranking. graphlore's ranking already
has what that case asks for: `scope="!path"` leaves a named utility module
out, and `rank="pagerank"` / `"betweenness"` do not reward a node for being
called by everything. The partition has its own guard (graphify's size and
cohesion splits, the weights, externals outside the partition). No argument
was added; `docs/concepts.md`, "Communities", says so.

**Order of release:** engine first (`engine-vX.Y.Z`), then the pin and
`uv lock`.

## A6. A project settings file (decision)

**Graphify:** `.graphifyrc` (`graphify:graphify/rcfile.py`): `key=value`
defaults for the query budget, depth and viewer limit.

**Today in graphlore.** Settings are `GRAPHLORE_*` environment variables.
Two project files already exist as precedent: `.graphlore-layers.json` and
`.graphlore-workspace.json`.

**Decision for the owner:** is a third project file wanted? Default: only if
A5 or another WP produces a setting a team wants to share through the
repository. If yes:

- `.graphlore.json` at the project root, read by `config.env` as a fallback
  **after** the environment variable.
- **An allowlist of keys**, and nothing else is read from it: the file comes
  from the repository, which is untrusted. Never `API_KEY`, `RESTRICT_PATHS`,
  `TRANSPORT`, `OFFLINE`, the OAuth settings, `PROJECT_DIR`,
  `PROJECT_FROM_CLIENT`, `HOOKS`, or anything that names a command or a host.
  Start with `COMMUNITY_RESOLUTION` and the default budgets.
- The cache of the parsed file is keyed on `config.PROJECT_DIR` and the file's
  mtime (`graphlore_project` reassigns the directory at run time).
- Settings captured once at import in `server.py` cannot come from it; say so
  in `docs/configuration.md`.

---

# Phase B: medium, Python

## B1. Open pull requests against the graph (decision)

**Graphify:** `graphify prs`, `prs N`, `prs --conflicts`, `prs --triage`, and
the MCP tools `list_prs`, `get_pr_impact`, `triage_prs`
(`graphify:graphify/prs.py`). It lists open PRs through the `gh` CLI with CI
and review state, maps each PR's changed files to graph communities, pairs
PRs that touch the same communities, and asks a model to rank the queue.

**Today in graphlore.** `change_review.py` reviews one commit range that is
checked out locally (`graphlore review`, the GitHub Action). Nothing lists
open PRs or compares them with each other.

**Design.** A new module `src/graphlore/prs.py` on top of the stack, and
`graphlore prs [N] [--conflicts] [--base BRANCH] [--format markdown|json]`.

- **The PR list** comes from `gh pr list --json
  number,title,headRefName,baseRefName,isDraft,reviewDecision,statusCheckRollup,files,updatedAt`
  as an argv list, no shell, with a timeout. This is network egress: refuse
  under `config.offline()` with a message, add the row to the network table,
  and say plainly when `gh` is missing or not signed in. GitHub only; say so.
- **Impact without a checkout.** For each PR, its changed files are looked up
  in the graph that is on disk: the communities they are in, the definitions
  in them, and the dependents of those files (`change_review._dependents`).
  This is the PR's files on the base's graph, not a review of its diff: the
  reply says so in one line and points to `graphlore review` for the real one.
- **Conflicts.** Pairs of PRs that share a file, or whose files' dependents
  overlap, most overlap first, with what they share named.
- **No model and no score.** `change_review` and `audit_report` are
  "deterministic, offline, no model, no score" and this keeps to the first,
  third and fourth. The queue is a table sorted by stated columns (checks
  passing, approved, files, dependents), not a ranking by a number graphlore
  invents. Do not port `triage_with_opus`.
- A workspace: per repository (`_graph_repos`).
- PR titles and branch names are untrusted text: escaped in Markdown, framed
  in a tool reply.

**Decision for the owner:** also an MCP tool (`graphlore_prs`, read-only,
`full` toolset only)? It makes 34 tools and is the first tool whose answer
depends on the network. Default: CLI only in this WP; the tool as a follow-up
if wanted.

**Tests.** `gh` replaced by a fake executable on `PATH` in `tmp_path` that
prints recorded JSON: the table, one PR, conflicts, offline refusal, `gh`
missing, `gh` failing.

**Docs.** `docs/review.md` (a section), the network table.

**Done, as CLI and MCP tool (the owner's choice).** `graphlore_prs` in
`server.py` (full toolset, 34 tools) and `graphlore prs`, which calls it as the
read commands call their tools (`lookup.cmd_tool`), so the module layering
stays as it was: no `prs.py` on top of `server`. Findings:

- Dependents are one reverse walk per PR from every node of its changed files
  (2 hops, the skip set of `change_review._dependents`), counted by file.
- "Overlap" is a shared changed file, or a file both PRs reach (changed or
  dependent); shared communities are listed with each pair, not used to pair.
- Checks are counted from `statusCheckRollup`: a check run by its conclusion
  (or as pending while it runs), a commit status by its state.
- A project that is a folder of its repository strips `git rev-parse
  --show-prefix` from gh's paths and counts the files outside it apart.
- On this repository's last six PRs (read over REST, fed through a fake `gh`;
  this environment refuses `gh`'s GraphQL), a PR touching `server.py` sat in
  30 to 180 communities: the communities are ranked by how many of the PR's
  nodes each holds, 10 in the payload (`community_count` the total) and 3 in
  the table. A hub file's 2-hop reach is wide (most of `benchmarks/`), so
  pairs order shared files before shared reach.
- Tested with a fake `gh` on `PATH` that records its argv and prints recorded
  JSON: the queue, conflicts, one PR, offline, `gh` missing, `gh` failing, an
  empty queue and the CLI.

## B2. A graph.json merge driver; several graphs as one (decision)

**Graphify:** `graphify merge-driver %O %A %B` unions two sides of a
conflicted `graph.json` (`graphify:graphify/cli.py`, `merge-driver`);
`merge-graphs a.json b.json` joins graphs built separately and
`cross_repo_calls.py` / `cross_repo_types.py` link them; `graphify global add`
keeps a registry of projects.

**Today in graphlore.** Several repositories are one graph when they sit in
one folder (`docs/workspace.md`, `.graphlore-workspace.json`), built together,
with cross-repository edges resolved by the engine. Nothing merges two
graph.json files.

**Design and decisions.**

- **The merge driver, if teams commit `graphlore-out/graph.json`.** A union of
  two graphs is the wrong answer for graphlore: a build is deterministic and
  takes seconds, and a union is a graph no build would write. So the driver is
  `graphlore merge-driver %O %A %B`: keep `%A`, exit `0`, and let the
  post-merge hook of A3 rebuild. `git-hooks install` registers it
  (`git config merge.graphlore.driver …`, and a `graphlore-out/graph.json
  merge=graphlore` line in `.gitattributes`, added only with `--merge-driver`
  because it edits a tracked file). First ask the owner whether committing
  graph.json is a workflow graphlore recommends at all; if not, write that in
  `docs/concepts.md` instead and skip the driver.
- **`merge-graphs` and `global`:** do not port. The workspace is graphlore's
  answer and gives better edges than a join after the fact. The one case it
  misses is repositories that cannot sit under one folder. If the owner wants
  that covered, the smaller change is to let `.graphlore-workspace.json` name
  directories outside the project, which widens path confinement and needs its
  own design. Record the choice in `docs/comparison.md`.

**Done, both parts (the owner chose the driver and several graphs read as
one).** Findings:

- The driver is a no-op that keeps `%A`: tested on a real merge where both
  branches changed graph.json (no conflict, this side kept, git ran the
  driver, `post-merge` started the build). Registering it is per clone
  (`.git/config`), the `.gitattributes` block is a tracked file; `status`
  says when one is there without the other. A workspace is refused: its graph
  is in no repository.
- "Several graphs as one" is `GRAPHLORE_GRAPHS`, a server setting rather than
  a file of the repository, because it widens what the tools read: a file of
  another graph is resolved in its own folder by `_resolve_in_project`,
  confined there. The union is at read time (`graph._combined`, cached on
  every file's mtime), not a `merge-graphs` file: nothing to keep in step.
- The one link made across graphs is exact: an external import whose
  ecosystem and slugged name (or leading module path) is a package another
  graph declares, which is the engine's own rule for one of a project's own
  packages (`manifests.rs`). Graphify's name-matched cross-repository calls
  are not ported: they guess. `graphlore_impact` from the library reaches the
  application through the package node.

## B3. A `project` argument on every tool call (decision)

**Graphify:** every MCP tool takes an optional `project_path`
(`graphify:graphify/serve.py`, where it is injected into each schema).

**Today in graphlore.** One project at a time; `graphlore_project` switches
it for the whole server.

**Why this is a decision.** `config.PROJECT_DIR` is read by attribute
everywhere and many caches hang off it. A per-call project means the `_tool`
wrapper swaps it for the length of one call. Over stdio (one call at a time)
that is safe; over HTTP, calls run concurrently and a swap is a race. Default:
do not build it; agents switch with `graphlore_project`. If the owner wants
it:

- In `_tool`'s wrapper only: an injected optional `project: str = ""` on every
  schema but `_PROJECT_FREE_TOOLS`, resolved and checked exactly as
  `graphlore_project` does, refused under `RESTRICT_PATHS`.
- The swap holds a process-wide lock for the call and restores the previous
  directory in a `finally`. Document that calls with `project` run one at a
  time.
- A test that two interleaved calls on two projects never see each other's
  graph.

## B4. Work memory (decision)

**Graphify:** `graphify save-result` files a question, its answer, the nodes
it used and an outcome (`useful`, `dead_end`, `corrected`) under
`graphify-out/memory/`; `graphify reflect` turns them into `LESSONS.md` with a
time decay (`graphify:graphify/reflect.py`, `ingest.py: save_query_result`);
`querylog.py` appends every query to a JSONL file.

**Today in graphlore.** Nothing remembers a session.

**Why this is a decision.** Agents' hosts have their own memory
(`CLAUDE.md`, memory folders), and a memory file is text an agent reads as
instruction: a committed note is a prompt-injection surface. Default: do not
build it. If the owner wants it, the smallest honest version:

- `graphlore note add --question … --answer … --nodes … --outcome …` writes
  one Markdown file per note under `graphlore-out/notes/`.
- `graphlore lessons` writes `graphlore-out/LESSONS.md`: deterministic, no
  model, nodes that no longer exist dropped, a half-life on old notes.
- A resource `graphlore://lessons`, framed as repository text with
  `content_trust`, never placed in `_instructions`.
- No query log by default; if added, opt-in by a setting and local only.

---

# Phase C: the native engine

Each WP here follows "The native engine" in `AGENTS.md` and the long form in
`docs/internals.md`: a rule is a case before it is code; goldens in
`engine/tests/`; `FORMAT` in `src/cache.rs`; an update equals a full build byte
for byte; nothing reaches the network; every read of another file's data goes
through the tracing wrappers (`src/resolve/trace.rs`). The engine is released
first, then graphlore's pin.

## C1. Package manifests: declared dependencies as nodes

**Graphify:** `graphify:graphify/manifest_ingest.py` (and
`cargo_introspect.py`): `pyproject.toml`, `Cargo.toml`, `go.mod`, `pom.xml`,
`package.json` give one node per package and `depends_on` edges, so a package
named by several manifests is one hub.

**Today in graphlore.** The engine reads manifests only for the language
version (`engine/src/versions.rs`) and module paths (`resolve/modules.rs`).
External packages are nodes only when code imports them (`type: "external"`).
What a project *declares* is not in the graph.

**Design.**

- A new `engine/src/manifests.rs`, reusing the manifest finder of
  `versions.rs`. Formats, in this order: `pyproject.toml` (PEP 621
  `dependencies`, `optional-dependencies`, Poetry's table), `package.json`
  (`dependencies`, `devDependencies`, `peerDependencies`, `workspaces`),
  `Cargo.toml` (with workspace members), `go.mod` (`require`), `pom.xml`,
  `*.csproj` (`PackageReference`, `ProjectReference`), `Gemfile`,
  `composer.json`, `build.gradle(.kts)` only where a dependency is a string
  literal. A format that cannot be read deterministically is counted in the
  build report, never guessed.
- **One node per package, the same node an import of it makes.** Find how
  `graph/assemble.rs` ids external nodes and use that id, so a declared and
  imported package is one node. A package the project itself defines (a
  workspace member) is a node of `kind: "package"` that `contains` its files.
- A new relation `depends_on` from the manifest's package (or its file hub) to
  each dependency, with `source_file` / `source_location` of the line and a
  `context` of `runtime`, `dev`, `optional` or `peer`.
- `community::detect` must not move: decide whether `depends_on` is a derived
  relation it skips (`AGENTS.md`, "State and documents") and check on the
  audit repositories that communities stay where they were.
- Python: a set `_DEPENDENCY_DECL_RELATIONS` in `graph.py`; add it to
  `_NON_DEPENDENCY_RELATIONS` if impact and cycles must not walk it (they must
  not: a manifest line is not a code dependency edge between definitions).
- **What it buys, in the tools:** `graphlore_package_apis` gains `declared`
  per package; `graphlore report` gains two lists, *declared and never
  imported* and *imported and never declared*, each with the caveats stated
  (a plugin loaded by name, a transitive import, a name that differs from its
  import name: PyYAML / `yaml`). The name mapping is a table with a source,
  and what it cannot map is reported as unmapped, not as unused.
- Goldens: `engine/tests/manifests_golden.rs`, one per format.

**Done.** As designed, with these findings:

- `includes` from the nearest package of a file's ecosystem to its file hub,
  not `contains`: containment is walked by every node tool, and a manifest
  holding its files is no definition holding its members.
- "Declared and never imported" only for Python, npm, crates and Go, whose
  manifests name what an import writes; a Maven / NuGet / Composer / gem
  name is matched by no import and is never called unused.
- Communities: with the two relations unweighed, the code's partition is
  the same with and without them (this repository, clustered from nothing);
  the 22 declared packages nothing imports, singletons otherwise, join their
  manifest's community.
- Not read, counted: `setup.py` / `setup.cfg` with `install_requires`, a
  Gradle version catalog's `libs.x`, a Maven `${property}`.

## C2. Single-file components: Vue, Svelte, Astro

**Graphify:** reads `.vue`, `.svelte`, `.astro` (`CODE_EXTENSIONS` in
`graphify:graphify/detect.py`).

**Today in graphlore.** JavaScript and TypeScript are read; a component file
is not, so in a Vue or Svelte project most of the application is counted in
`not_read`. This is the largest gap for a language graphlore already supports,
which is why it comes before any new language.

**Design.** No new resolver: the script of a component is ECMAScript.

- In `engine/src/lang/`, a component reader that finds the `<script>` blocks
  (and Astro's `---` front matter), and gives their text to the `ecma` module
  **with every other byte blanked to spaces**, the way `parse.rs` blanks
  source, so lines and columns stay those of the file. `lang="ts"` selects
  TypeScript.
- The component itself is a definition (its name from the file name), imports
  of a `.vue` / `.svelte` / `.astro` file resolve to it
  (`resolve/modules.rs`), and a component used in a template
  (`<UserCard …>`) is a reference to what the script imported under that
  name: read tags from the template with a small scanner, only names the
  script imports or registers, `EXTRACTED` when the import is in the same
  file.
- Python parity: `spans.py` must give the same spans
  (`tests/test_engine.py` compares `file_spans` with `_spans_treesitter` per
  language). The same blanking, in the same order.
- `_SOURCE_EXTS` in `server.py`, the extension table in `graph.py`, the
  `not_read` counts, `docs/engine-rules.md` (a new section), and three
  repositories added to `benchmarks/polyglot.py` (one per framework).

**Done.** As designed, with these findings:

- A default import of a component is an edge to the file, as every JS
  default import's is; the component is the binding, so the template's
  tags reach it.
- Two edges to one component from one template are one edge (one per
  source, target, relation), at the first tag's line.
- Checked on three applications instead of being added to
  `benchmarks/polyglot.py`: adding them changes its 45-repository baseline,
  which a full audit run must write again. `gothinkster/vue-realworld-example-app`
  (d4610644), `sveltejs/realworld` (df796708) and `satnaing/astro-paper`
  (217c4e33): every component file read, 4 / 17 / 72 template edges, and an
  update the same graph as a full build after 8 seeded edits each.
- Left for a resolution change of its own (a conformance case first):
  aliases a bundler's configuration defines (the Vue app imports
  `@/components/ArticleList` through `vite.config.js`, extension left out),
  Vue CLI's built-in `@` and SvelteKit's `$lib`, whose `tsconfig.json` is
  generated and not in the repository.

## C3. Rationale comments and ADR / RFC citations

**Graphify:** comments that start `# NOTE:`, `# WHY:`, `# HACK:`,
`# IMPORTANT:`, `# RATIONALE:`, `# TODO:`, `# FIXME:` become nodes
(`file_type: "rationale"`) joined to the code they sit in
(`graphify:graphify/extract.py`, `_RATIONALE_PREFIXES`,
`_extract_python_rationale`), with credential shapes redacted from the label;
ADR and RFC citations link code to documents.

**Today in graphlore.** Comments are blanked before the walk
(`engine/src/parse.rs`, `spans.py` `_blank_*`). Documents are joined to code
one way: a name of code written in a document (`engine/src/docs/link.rs`).

**Design.**

- Read comments **before** blanking, in all 14 languages (a new source reader
  covers every language or says per language why not; `engine/src/api.rs` is
  the model). Markers: the list above, case-sensitive, after the comment
  token. A table of markers per comment syntax, run through
  `benchmarks/neutrality.py --tables`.
- A node of `kind: "rationale"` per marked comment: label the first 80
  characters cut at a word, `source_location` the comment's lines, the marker
  in a `marker` key. A relation `explains` to the innermost enclosing
  definition, or to the file hub. It is a derived relation: skipped by
  `community::detect`, in `_NON_DEPENDENCY_RELATIONS`, never a reference for
  `graphlore_unreferenced`.
- Redaction: a label never carries what looks like a secret. Write the shapes
  as a table with tests (key prefixes, long base64 or hex runs, `password=`).
- **Citations.** A comment or docstring that names `ADR-12`, `ADR 0012`,
  `RFC 1234` gets a `cites` edge to a document heading or file of the project
  whose name or first heading carries that number (`docs/adr/0012-*.md`).
  Only inside the project; an RFC that is not a file of the project names
  nothing and is counted.
- Python side: `graphlore_search` / `graphlore_locate` rank these nodes as
  documents, not code (`_is_code_node`-style checks must say no);
  `graphlore_node_details` of a definition lists its rationale;
  `graph.html` shows them under documents. Their text is repository text:
  framed.
- Goldens: `engine/tests/docs_golden.rs` or a new `rationale_golden.rs`.

**Done.** As designed (`engine/src/rationale.rs`, `rationale_golden.rs`), with
these findings:

- Comments are not blanked before the walk in the engine (only a comment
  inside a C `#define`, and a component's template): they are read from the
  parsed tree, any node whose kind contains `comment`, with a table of
  openers per language. All 14 languages are held by one golden.
- The relation is graphify's `rationale_for`, not `explains`: graphlore's
  readers already knew it (`_NON_DEPENDENCY_RELATIONS`, impact's skip set,
  the viewer's docstring group), so no reader needed a new name.
- "The innermost enclosing definition" sends a Python comment written above
  a method to its class: Python's span does not start at the comments
  above a `def`. A note or a citation goes to the definition it is written
  above (when the comment opens its line), else the innermost holder.
- `neutrality.py --tables` is not for this: it tests names a project could
  define, and a marker is comment text that resolves nothing.
- `cites` is in `_DOCUMENT_RELATIONS`, so `graphlore_path`, surprises and
  the change review treat it as they treat `documents`; search and locate
  never pick a note (its `file_type` is `rationale`, not code).
- Schema stays 8: engine 0.5.85 is not published, and C1's schema 8 carries
  both.
- On axum, gin and log4brains: 7, 1 and 40 notes, each on the definition it
  is written for; 17 citations, all of IETF RFCs or of ADRs no document of
  those projects is, so none is linked. `incremental_check.py --edits 6`:
  every update the same as a full build.

## C4. SQL schema files joined to the code that reads the tables

**Graphify:** a SQL extractor (`graphify:graphify/extractors/sql.py`) and a
live Postgres reader (`pg_introspect.py`).

**Today in graphlore.** `engine/src/resources.rs` already makes a resource of
a table named in a SQL string literal in code (`"SELECT … FROM users"`), so
two functions that touch one table are coupled. The table's own definition in
a `.sql` file or a migration is not read, so the resource has no home.

**Design.** Only files, never a database connection.

- Read `.sql` files with a tree-sitter SQL grammar whose crate depends only on
  `tree-sitter-language` (check the wheel size before and after; if no such
  grammar is acceptable, a statement-level scanner for `CREATE TABLE|VIEW|
  INDEX`, `ALTER TABLE`, and foreign keys, and say what it does not read).
- A node per table and view (`kind: "table"`), columns as members, a
  `references` edge per foreign key.
- **The join:** the resource key `resources.rs` already makes for a table name
  resolves to that table node, so `graphlore_impact` of a table lists the code
  that reads and writes it. Names match case-insensitively and
  schema-qualified names by their last part, with the ambiguity counted when
  two schemas have one table name.
- Migrations: several files alter one table; the node is the table, each
  statement an occurrence with its `source_location`.
- SQL is the 15th `Lang` only if it goes through the language machinery
  (`SPECS`, goldens, `grammars_load.rs`); otherwise it is a reader beside
  `docs/` and `resources.rs`. Decide after reading both; write the reason in
  `docs/engine-rules.md`.

**Done.** As designed (`engine/src/sql.rs`, `sql_golden.rs`; why a scanner:
`docs/engine-rules.md` section 72), with these findings:

- A grammar was tried first: `tree-sitter-sequel` 0.3 depends only on
  `tree-sitter-language` and costs about 0.3 MB compressed, so size was no
  obstacle; it lost a MySQL dump's foreign key, did not see a T-SQL table
  and errored on SQLite's `WITHOUT ROWID`. A statement scanner reads all
  four dialects.
- A table is a `type: resource` node (`resource` / `kind` `table` or
  `view`), not a new type: coupling, `_state_of`, impact and the viewer
  already read resources, so they read the schema's tables with no change.
- Columns are a `columns` list on the table, not member nodes: no edge can
  reach a column (the code's SQL is read for tables only), so a column node
  would be a node nothing points to, thousands of them in a large schema.
  `graphlore_node_details` lists them.
- A table the schema defines is joined to every use, even one definition's
  (a table no `.sql` file defines still needs two touchers, as before).
- `.sql` files are read every build like the manifests: an update that
  parses nothing still reads an edited migration (checked by hand: the
  update and a full build wrote the same bytes).
- On realworld-axum-sqlx 5 tables, 31 columns, 46 code reads and writes;
  on test_db 25 tables, 10 views; on sqlc's 2,334 `.sql` files 216 tables,
  5 names two schemas share (counted, not joined). `incremental_check.py`
  on realworld-axum-sqlx and gin: every update the same as a full build.

## C5. More languages, one at a time (decision: the order)

**Graphify:** about 40 (`CODE_EXTENSIONS` in `graphify:graphify/detect.py`;
one extractor each under `graphify:graphify/extractors/`).

**Today in graphlore.** 14: Python, JavaScript, TypeScript (and TSX), Go,
Java, Kotlin, Scala, C#, Rust, Swift, C, C++, Ruby, PHP. The roadmap
(`docs/native-engine.md`, "After graphify") names Objective-C, Lua, Zig and
Elixir.

**Proposed order** (the owner may change it): Lua, Elixir, Zig, Objective-C
(the four the roadmap names), then Dart, Bash, PowerShell, Groovy, Julia, R,
OCaml, Erlang, Solidity, Terraform/HCL, Verilog, Fortran, Pascal, VB.NET,
COBOL, Common Lisp. Template languages (Razor, Blade, Liquid) are C2's
technique applied again, not new languages.

**The order after Elixir: by enterprise use** (the owner's decision,
2026-12-12). Application languages first, then scripts, infrastructure and
legacy. Each grammar was checked on both sides before it was listed:
`tree-sitter-language-pack` has it for `spans.py`, and a crate that depends
only on `tree-sitter-language` has it for the engine.

| # | Language | Where enterprises have it | Python pack | Crate |
|---|---|---|---|---|
| 1 | Objective-C | iOS / macOS apps beside Swift | `objc` | `tree-sitter-objc` 3.0.2 |
| 2 | Dart | Flutter mobile and web apps | `dart` | `tree-sitter-dart` 0.3.0 |
| 3 | Groovy | Gradle builds, Jenkins pipelines, Grails | `groovy` | `tree-sitter-groovy` 0.1.2 |
| 4 | VB.NET | legacy .NET line-of-business code | `vb` (parses VB.NET; that it is the crate's grammar is checked in phase 1) | `tree-sitter-vb-dotnet` 0.1.0 |
| 5 | F# | .NET, finance | `fsharp` | `tree-sitter-fsharp` 0.3.13 |
| 6 | Apex | Salesforce | `apex` | `tree-sitter-sfapex` 3.0.2 |
| 7 | PowerShell | Windows and Azure automation | `powershell` | `tree-sitter-powershell` 0.26.6 |
| 8 | Bash | CI and operations scripts | `bash` | `tree-sitter-bash` 0.25.1 |
| 9 | Terraform / HCL | infrastructure as code | `hcl`, `terraform` | `tree-sitter-hcl` 1.1.0 |
| 10 | T-SQL | stored procedures (after the SQL schema files of section 64) | `tsql` | `tree-sitter-tsql` 0.1.0 |
| 11 | R | pharma and finance analytics | `r` | `tree-sitter-r` 1.3.0 |
| 12 | COBOL | mainframe | `cobol` | `tree-sitter-cobol` 0.1.0, which names no repository and no dependency: read it before phase 1, else stop and report |

After them: Zig, Julia, OCaml, Erlang, Solidity, Verilog, Fortran, Pascal,
Common Lisp. **Blocked:** Perl (`tree-sitter-perl` 1.1.2 depends on
`tree-sitter` itself, which the engine's rule forbids), ABAP and PL/SQL
(no grammar in `tree-sitter-language-pack`).

**Per language, in three releases, the way the engine itself was built:**

1. *Definitions, spans, containment.* A `Lang` variant, a row in `SPECS`
   (`src/lang/mod.rs`), a `LanguageModule` whose methods default to the
   generic rule, a sample in `tests/grammars_load.rs`, goldens in
   `tests/spans_golden.rs`. The grammar crate depends only on
   `tree-sitter-language`. `spans.py` gives the same spans
   (`tree-sitter-language-pack` must have the grammar; if it does not, stop
   and report).
2. *Imports.* A resolver for its module paths in `src/resolve/modules.rs`,
   `ImportChecker` knows when its imports run, goldens in
   `tests/edges_golden.rs`.
3. *Calls, bases, type references.* Read the rules out of the language's own
   specification by the sweep (`AGENTS.md`, "Reading a language's rules: the
   sweep"; `docs/rule-sources.md`), cases in `benchmarks/conformance.py`
   first, then code, then every baseline. Three repositories in
   `benchmarks/polyglot.py`.

Each release updates `_SOURCE_EXTS`, the extension table in `graph.py`, the
`not_read` counts, `docs/engine-rules.md`, `docs/native-engine.md` and the
language count wherever it is written ("14" in `AGENTS.md`, the README, the
docs: grep for it).

**Before C5: master merged in (0.12.0, 0.13.0, engine 0.5.86).** Master read
Vue on its own in 0.12.0; `component.rs` replaces that reader, keeping its
rule that a `<script>` inside the Vue template is markup (nested templates
now counted). The engine's nodes are typed on master (`AnyNode`,
`NodeView`): the manifests, notes and tables read them through `NodeView`.
Every engine change of this branch is therefore 0.5.87, not 0.5.85 (which
master released without them).

**Lua, phase 1: done** (engine 0.5.87, `docs/engine-rules.md` section 74).
Findings:

- tree-sitter-lua 0.5 depends only on `tree-sitter-language`, and
  tree-sitter-language-pack has `lua`: `spans.py` already read Lua by the
  generic rule, so phase 1 is the engine matching it. `file_spans` equals
  `_spans_treesitter` on the parity snippet with nothing Lua-specific in
  either.
- One rule was needed, in the engine only: `function M:method()` gave a node
  named `M:method` (id `mod_m_method`) where `M.add` gave `add` owned by `M`.
  `split_qualified` reads `:` as `.` for Lua; the qualname keeps the `:`, so
  the spans stay `spans.py`'s.
- `M.f = function() … end` is no definition in either, as for any language's
  field assignment. Worth revisiting with phase 3: it is a common way to
  write a module's functions.
- Not done here: `require` (phase 2) and calls (phase 3). The language
  count stays 14 wherever it states imports, calls and routes; the docs say
  Lua's definitions are read beside it. A `.lua` file is no longer in
  `not_read`, which is right only for definitions: the build report says
  `languages.lua`.

**Lua, phase 2: done** (engine 0.5.87, `docs/engine-rules.md` section 75).
Findings:

- `require` is read at the `assignment_statement`, not by climbing from the
  call: names and values pair by position (`local a, b = require("a"),
  require("b")`), and a statement with any other value leaves each call to
  be met alone, so nothing else in it goes unread. `parent()` is not used.
- Resolution follows `package.searchpath` (§6.3): `a.b` is `a/b.lua` or
  `a/b/init.lua`. `package.path` is the host's setting, not the language's,
  so the root is the project's first, then any path ending so (`by_suffix`,
  the Ruby rule), which covers Neovim's `lua/` and `src/` layouts.
- `runs` needed nothing: the shared `inside_callable` makes a `require` in a
  function `deferred`, and graphlore's `ImportChecker` takes the engine's
  `runs` as it is.
- `graphlore_package_apis` read Lua files through `api.rs`'s default arm,
  which would have listed every local module as a package: Lua has its own
  arm (the first segment) and `_FirstParty.lua` (a `.lua` file's name or a
  directory above one), and `.lua` joins `_API_EXTS`.
- Bound-name uses (`http.request(…)`) are not read: Lua's references carry
  no member paths until phase 3. The alias table is filled already, so phase
  3 gives them to `package_apis` with no further change there.
- Phase 3 (calls, `self`, `return M` as the module's table) needs the rule
  sweep (the Workflow tool), which waits for the owner's opt-in.

**Lua, phase 3: done** (engine 0.5.87, `docs/engine-rules.md` section 77).
The sweep (`.claude/workflows/rule-sweep.js`, run on the owner's word) read
the 5.4 manual, `lparser.c` and `loadlib.c` section by section: 146 rows,
87 cases checked with `lua` 5.4.7 built from source (`sweep_check.py`, no
apt package here), the rows in `rule_inventory.py`. Before the engine work
28 of the 87 held; after it, 84 of 87. Findings:

- Ten cases named a global `helper` bare, which `conformance._matches`
  also reads as any nested `X.helper`: they name `a.lua:helper` now. One
  (`lua-param-upvalue-in-nested`) expected an edge to a parameter, no
  definition: it expects none to the global. Two expected `references` for
  a function handed to a call, which every language gives as
  `indirect_call`: they expect that.
- A table a chunk binds had no node, so `function M.f()` was owned by a
  name nothing defined: `state_defs` gives it one (kind `module`), and
  `return M` is the module's `default`, as `module.exports` is in JS.
  `assemble` named an owner after its members (an extra definition is
  found after the walk): `parents_first` fixes it, for Go's types written
  below their methods too.
- Lua's block scopes needed bytes, not lines: `local f = function() f()
  end` is on one line, and its `f` is the outer one. `DefRare::scope_bytes`
  (facts `FORMAT` 48), read in `best` and once more after `resolve_path`
  (a name guess found a local out of scope).
- `setmetatable({}, T)` is Lua's construction: a local given one has its
  type written (`declared`); without it the member was `INFERRED`, and an
  operator, which takes only what is found without a guess, named nothing.
- The full run before the metatables: 47 fixed, 0 broken in every
  language. Open: a metamethod of a value a function returns, `dofile`,
  `package.loaded[…] = M`.

**Elixir, phase 1: done** (engine 0.5.87, `docs/engine-rules.md` section 76).
Lua's phase 3 waits for the sweep (the Workflow tool, which needs the
owner's opt-in), so Elixir came next. Findings:

- tree-sitter-elixir 0.3.5 depends only on `tree-sitter-language`; the
  language pack has `elixir`. `.ex` and `.exs` leave `KNOWN_UNREAD`.
- Unlike Lua, `spans.py` read nothing of Elixir: every definition is a
  macro call (`call` with a `target`), with no `name` field. The rule is
  new on both sides, written once in `spans._ex_definition` and once in
  `Elixir::classify`; the parity snippet (`accounts.ex`) holds them equal.
- The region needed a rule of its own on both sides: `@doc` / `@spec` /
  `@impl` above a function are `unary_operator` nodes, which the generic
  region (comments, decorators, annotations, attributes) passes over.
- The generic reference reader took every macro call for a call: each
  function called itself (`def get(id)`'s head) and `@spec get(…)` was a
  call of the module. `refs_of` gives every node none until phase 3, so a
  file has containment only, as Lua had after its phase 1.
- A dotted module name is split as in every language (`MyApp.Accounts` is
  `Accounts` owned by `MyApp`); a `defimpl`'s `P.T` is contained in `P`
  when the file defines `P`. Phase 2 (`alias`, `import`, `require`, `use`)
  and phase 3 (calls, which in Elixir include the pipe `|>` and local calls
  of the module's own functions) follow.

**Elixir, phase 2: done** (engine 0.5.87, `docs/engine-rules.md` section 78).
Findings:

- Elixir's modules are named, not found by path: `resolve_import` looks the
  full name up among the definitions (`by_qual`), and the edge goes to the
  module node, as a Java import of a class does, not to a file.
- The first segment of a directive is expanded as `Macro.expand` does, by
  the alias in force before it or a module nested around it; without that
  `alias Accounts.User` after `alias MyApp.Accounts` named an external
  `Accounts`.
- A name the project defines no module of is external under its first
  segment, unless the project's modules share it (`MyApp.Gone`): every
  prefix of an Elixir module's name goes into `namespaces`.
- The shared rule that a directive in a function runs `deferred` does not
  hold here: an alias is expanded at compile time, so Elixir's stay
  `module-level`.
- Each directive carries its block's byte range (`scope`), so phase 3 can
  bind its names only where Elixir's lexical scope has them.
- Phase 3 (calls) needs the rule sweep (the Workflow tool, the owner's
  opt-in), as Lua's did.

**Elixir, the sweep: done.** `rule_inventory.py` lists 71 sections of the
Elixir v1.18.4 guides, `Kernel` and `Kernel.SpecialForms` in three groups;
the rule-sweep Workflow read them all. 142 rules: 101 new cases in
`conformance.py`, each compiled by `elixirc --warnings-as-errors` and agreeing
with it (`sweep_check.py`), 32 not followed (macro expansion, run-time
dispatch, compile errors) and 18 sections with no binding rule. The engine
holds 1 of the 101 before phase 3; six cases whose bare-name edge also matched
a longer name were pinned to their file. Some expected nodes are not made yet
(a `defmodule` named through an alias or `Elixir.`, `defimpl` with no `for:`
or a list, operator definitions): phase-1 naming defects, open cases.

**Elixir, phase 3: done** (engine 0.5.87, `docs/engine-rules.md` section 79;
93 of the sweep's 101 cases hold, every other language's unchanged).
Findings:

- Elixir needs no scope walk for calls: a function is (module, name,
  arity), so `elixir_ref` answers every Elixir reference ahead of
  `resolve_path` and never reaches its guess by name.
- The alias expansion of phase 2 became `modules::elixir_expand`, shared by
  imports and calls; it now expands an alias's own module where that alias
  is written (`alias Models.User` after `alias Shop.Models`) and takes a
  nested module as an alias only from its `defmodule` on and only in the
  module that holds it.
- `ImportFact` gained `only` / `except` with arities (facts cache 49): the
  names alone could not split `f/1` from `f/2`.
- A capture's `references` edge is kept beside a call of the same function
  (the shared rule drops a `value` reference there; a capture is context
  `capture`).
- Open, each small: operators, `only: :macros`, and five phase-1 naming
  defects (`defmodule Elixir.X` nested, a `defmodule` named through an
  alias, `defimpl` without `for:` / with a list / with `__MODULE__`, and
  `f = fn … end` made a definition).

Next in C5: Objective-C, then the enterprise order below, three phases each.

**Objective-C, phase 1: done** (engine 0.5.87, `docs/engine-rules.md`
section 71). Findings:

- `spans.py` read Objective-C through the generic rule, badly: no class, no
  `@implementation` method, a protocol method by its first keyword, a
  `@property` named by its type. The rule is new on both sides
  (`_objc_definition`, `ObjC::classify`); a method is its selector.
- `Family::C`: Objective-C's headers are C's, so phase 2's `#import` can
  take C's include resolution.
- Nearly every modern header writes `NS_ASSUME_NONNULL_BEGIN` on a line of
  its own, which the grammar reads as a declaration's type that swallows the
  `@interface`: such macro lines are blanked first, on both sides.
- A `.h` with `@interface` / `@protocol` is Objective-C, asked before the
  C++ mark.
- Parity on AFNetworking and SDWebImage (343 files) found one divergence of
  C's own, fixed: `spans.py` took a function-pointer variable for a
  function.
- Not read yet: `NS_ENUM` (the grammar errs on it), `@property` accessors,
  `.mm`.

**Objective-C, phase 2: done** (engine 0.5.87, section 72). `#import` is
C's include, resolved by C's rule first; what Objective-C adds is the
framework: `<Fw/X.h>` of the project's own framework (a directory `Fw`) is
its `X.h` (SDWebImage's headers sit in `Core/`, reached through symlinks the
walk does not follow), any other framework an external package named after
it, and `@import Fw;` the umbrella `Fw/Fw.h`.

**Objective-C, phase 3: done** (engine 0.5.87, section 73). The sweep read
51 sections of clang's Objective-C semantic analysis (llvmorg-20.1.8) into
148 rules: 106 cases, each compiled by clang with Apple's runtime
(`-fobjc-runtime=macosx`: subscripting and class-extension ivars need it),
and 35 not followed. 91 cases hold. Found on the way:
- A class message must find a class method: without the side, `[Cart total]`
  reached an instance method; a root class's instance methods answer both.
- The interface, categories and `@implementation` are one class only among
  the files that see each other (`objc_sight`), as C# partials are.
- `@property` had to become its accessors before dot syntax could call
  anything: `getter=` / `setter=` rename them, and an accessor answers to its
  property's name (`DefRare::property`).
- A subscript's selector depends on the index's type, read from the locals.
Open (15): the global method pool for `id` and `Class` receivers, protocols
as a namespace of their own, `@selector`, boxed expressions typed by their
expression. Next in C5: Dart.

## C6. Semantic extraction of documents by MCP sampling (decision)

**Graphify:** with a model backend it reads documents, papers and images into
concept nodes and inferred edges (`graphify:graphify/llm.py`, `extract.py`,
`dedup.py`).

**Today in graphlore.** No model. Documents give headings and the names of
code they write. The roadmap says a native version "would ask the host model
by MCP sampling", which is how `graphlore_label_communities` already names
communities.

**Why this is a decision.** Few clients support sampling
(`graphlore_sampling_status`), the result is not reproducible, and it is the
one feature here that makes the graph depend on a model. Default: do not
build it now. If the owner wants a first step:

- Text documents of the project only (Markdown, reStructuredText, plain
  text). No PDF, office file, image, audio, video or URL.
- An async tool beside `graphlore_label_communities` (the same `Context` and
  `Resolve` pattern, blocking work through `anyio.to_thread.run_sync`), asking
  the host model, section by section, for the concepts a section states and
  the definitions it is about, **only among candidates the search already
  found**, so a reply can be checked against the graph.
- Its output is a sidecar, `graphlore-out/semantic.json`, never written into
  graph.json (the engine's graph stays what a build writes, byte for byte),
  joined at read time the way `_resolved` joins a SCIP index, every edge
  `INFERRED` with the section as evidence.
- A fallback like `graphlore_set_labels` for clients with no sampling: the
  agent supplies the concepts itself.

---

# Phase D: reach

## D1. More clients for `graphlore setup`

**Graphify:** installs into 16 assistants (`graphify:graphify/install.py`,
`graphify/skills/`, `graphify/always_on/`).

**Today in graphlore.** `clients.py` knows 11: claude-code, claude-desktop,
codex, gemini, cursor, vscode, kimi, zed, windsurf, cline, omp.

**Candidates:** OpenCode, Kilo Code, Kiro, Trae, Factory Droid, Devin CLI,
Google Antigravity, Amp, Pi, CodeBuddy, Hermes. Aider has no MCP client of its
own: at most a guide file through `graphlore agents-md`.

**The rule (from `AGENTS.md`): a client's format is written only from its own
documentation page, read at the time, and `docs/clients.md` cites the page.**
For each candidate: read its MCP configuration page; if the page cannot be
reached from where you work, leave the client out and list it as not done. Do
not write a format from memory or from Graphify's installer. Then a row in
`CLIENTS` (`Client(name, title, fmt, key, project_file, user_file,
guide_file, …)`), a row in `docs/clients.md` with the page and the date, and
a test of `render` and `write` for it.

Guide files that are not `AGENTS.md` (Kiro's steering files, Antigravity's
rules, VS Code's instruction files) go in `guide_file`, again from the
client's page.

**Done, in part.** OpenCode, Kilo Code, Factory Droid and Hermes Agent, each
from its documentation's source in its own repository (the documentation
sites could not be reached from here; `docs/clients.md` cites each file at the
commit read). Findings:

- OpenCode's current configuration nests servers under `mcp.servers` (1.x put
  them under `mcp`), a local server's command is one list, its variables are
  `environment`, and it turns a server off with `disabled`; Kilo Code keeps
  OpenCode's shape under `mcp` with an `enabled` field. `Client` gained
  `entry_style="local"`, `enabled_field` and a dotted `key`;
  `clients.standard` reads either shape back.
- Hermes keeps its servers in YAML (`~/.hermes/config.yaml`). graphlore has
  no YAML writer and adds no dependency for one: `setup hermes` prints the
  block and `hermes mcp add … --args …` (its `--args` must be last), and
  `--write` refuses.
- Not done: Kiro, Trae, Amp, Google Antigravity, CodeBuddy and Devin CLI (no
  page reachable, no documentation source found); Pi (no MCP client in its
  README or documentation); Aider (no MCP in its README, site unreachable).
  `docs/clients.md` lists them under "Clients not yet written".

## D2. A Dockerfile for the HTTP transport

**Graphify:** a root `Dockerfile`.

**Today in graphlore.** None.

A small image: a slim Python base, `pip install` of graphlore with the extras
the HTTP transport needs (read `pyproject.toml`: `remote` is OAuth; find where
`uvicorn` comes from before writing the line; the engine comes as its wheel,
so Rust never enters the build), a non-root
user, the project mounted read-only at a fixed path with `graphlore-out/`
writable, `GRAPHLORE_TRANSPORT` set to the HTTP transport, which forces
`RESTRICT_PATHS`. `docs/configuration.md` gets the run command, with the
authentication settings it must be run with; an image that listens with no
`GRAPHLORE_API_KEY` or OAuth must refuse to start on a public interface if the
server does not already (check, and say what you found). A CI job that builds
it is optional; do not publish an image without the owner asking.

**Done.** `Dockerfile`, `.dockerignore`, a `docker` job in CI, and the
"Docker" section of `docs/configuration.md`. Findings:

- `uvicorn` is a dependency of `mcp` itself; the image adds only `remote`.
- The server did **not** refuse a public interface without a key: it printed
  a warning. Making it refuse everywhere would break a deployment behind an
  authenticating proxy, so the refusal is a setting, `GRAPHLORE_REQUIRE_AUTH`,
  that the image sets (exit code 2).
- Docker cannot create the `graphlore-out` mount point inside a read-only
  project mount: the folder must exist in the project first. A named volume
  there starts out owned by the image's user (the image creates the folder);
  a host folder needs `--user` of its owner.
- Checked here with the image built without its `apt-get` step (Debian's
  mirror is outside this environment's network): no key → exit 2; with a key,
  401 without it, `graphlore_build` and `graphlore_overview` over HTTP, a
  build `path` of `/etc` refused; both mount variants. The CI job builds the
  Dockerfile as written.

---

## 3. After each WP

- Update `docs/native-engine.md`, "After graphify": move what was done out of
  the list of what Graphify has and graphlore does not.
- Update `docs/comparison.md` only with claims read from Graphify's own page
  at the time, dated, as that page's rule says.
- Tick the WP in section 1 of this file (add a "done in X.Y.Z" column value)
  or delete this file when the last one is done.
