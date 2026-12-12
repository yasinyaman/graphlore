# graphlore: an MCP server for codebase knowledge graphs

<!-- mcp-name: io.github.yasinyaman/graphlore -->

[![CI](https://github.com/yasinyaman/graphlore/actions/workflows/ci.yml/badge.svg)](https://github.com/yasinyaman/graphlore/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)
[![Python 3.11+](https://img.shields.io/badge/python-3.11%2B-blue.svg)](https://www.python.org/)

**graphlore is a Model Context Protocol (MCP) server that gives AI coding
assistants the knowledge graph of a codebase, for the questions that need the
whole repository at once: what a change breaks, where a behavior lives, which
imports form cycles, which route reaches which handler, which code shares
state without calling each other.** Each answer is one reply under a token
budget, with `file:line` on every row. It complements a language server and a
client's built-in code search, which answer one symbol at a time. graphlore
builds the graph with its own extractor (Rust and tree-sitter, 14 languages)
and joins every node to its real `start..end` source span (Python via `ast`,
other languages via tree-sitter).

[![graphlore in Claude Code: three questions about a sample application, answered from its graph](https://raw.githubusercontent.com/yasinyaman/graphlore/master/docs/demo/graphlore-claude-code.gif)](https://github.com/yasinyaman/graphlore/blob/master/docs/demo/graphlore-claude-code.mp4)

*One minute of Claude Code with the graphlore plugin, on the
[sample application](https://github.com/yasinyaman/graphlore/blob/master/examples/storefront/README.md):
the replay of a recorded session
([as a sharper video](https://github.com/yasinyaman/graphlore/blob/master/docs/demo/graphlore-claude-code.mp4)).
The questions, the tool calls and the answers are the session's own; the waits
are shortened, and [`docs/demo`](https://github.com/yasinyaman/graphlore/tree/master/docs/demo)
has the transcript it is drawn from.*

1. **"Use graphlore: if I change `apply_discount`, what breaks outside the
   Python API?"** Claude builds the graph, calls `graphlore_impact` and follows
   the change out of Python: through the route `POST /api/v1/orders/quote` to
   `requestQuote()` in the TypeScript client, and to the sections of the
   documentation that would go stale.
2. **"What is the path from a click on Pay in the browser to a row in the
   orders table?"** `graphlore_locate` and `graphlore_impact` give the chain:
   `CheckoutPage.submit` → `submitOrder` → `POST /api/v1/orders` →
   `create_order` → `place_order` → `OrderRepository.save`.
3. **"Which code shares state without calling each other?"**
   `graphlore_surprises` names four: the `orders` table the Python API writes
   and the Go worker reads, the `cart:changed` event, `PRICE_CACHE` and
   `Order.status`.

- **Find code by what it does.** `graphlore_locate("where are failed requests retried?")`
  returns the enclosing symbol, its neighborhood and similar-but-unconnected
  code in one call: 244 tokens for one question on httpx, against about
  33,700 for a grep that reads every file it matches ([benchmark](#benchmark)).
- **See the blast radius of a change.** `graphlore_impact("Response")` lists
  what depends on a symbol, production code before tests, each row with
  `file:line`.
- **Read only the code you need.** `graphlore_fetch` returns a symbol's exact
  span under a token budget.
- **Review a pull request without a model.** `graphlore review` (and its
  [GitHub Action](https://github.com/yasinyaman/graphlore/blob/master/docs/review.md))
  lists the definitions a change touches, what depends on them, the tests that
  reach them and the import cycles it brings in.
- **Hand over an audit of the whole repository.** `graphlore report` writes
  [one document](https://github.com/yasinyaman/graphlore/blob/master/docs/report.md)
  (HTML that prints to PDF, Markdown or JSON): a register of what the graph's
  tools found, each with its evidence and the tool that gives it again, and
  what a code graph does not cover.
- **Know how far to trust an answer.** Results say how a name was matched, what
  a budget cut left out, and which files changed since the graph was built.
- **Local by default.** The analysis tools read local files and need no API
  key; `GRAPHLORE_OFFLINE=1` refuses every network path graphlore knows.

It works with any MCP client. Setup for Claude Code and Claude Desktop is below.

**See it on a sample application.** [`examples/storefront`](https://github.com/yasinyaman/graphlore/blob/master/examples/storefront/README.md)
is a small shop in Python, TypeScript and Go whose three programs meet only in
an HTTP API, a database table, an environment variable and an event bus.
[Its tour](https://github.com/yasinyaman/graphlore/blob/master/examples/storefront/TOUR.md) is graphlore's answers about it,
each a real tool reply: a change in Python followed through an HTTP route into
TypeScript, a table one program writes and another reads, and a pull request
that `graphlore review` refuses.

## Quick start

**Claude Code plugin** (needs [`uv`](https://docs.astral.sh/uv/)): installs the
server, graphlore's native engine and an exploration skill, with nothing to configure.

```
/plugin install graphlore --marketplace yasinyaman/graphlore
```

On Claude Code older than 2.1.275, run `/plugin marketplace add yasinyaman/graphlore`
and then `/plugin install graphlore@graphlore`.

**Codex, GitHub Copilot CLI, Gemini CLI and omp plugins** (also need `uv`): the
same repository installs there as a plugin, with the server and the skill.

```bash
codex plugin marketplace add yasinyaman/graphlore && codex plugin add graphlore@graphlore
```

```bash
copilot plugin marketplace add yasinyaman/graphlore && copilot plugin install graphlore@graphlore
```

```bash
gemini extensions install https://github.com/yasinyaman/graphlore
```

```bash
omp plugin marketplace add yasinyaman/graphlore && omp plugin install graphlore@graphlore
```

The other clients and what each plugin carries are in
[clients](https://github.com/yasinyaman/graphlore/blob/master/docs/clients.md#install-as-a-plugin).

**Any other MCP client**: install graphlore (its native engine, which builds the
graph, comes with it as a prebuilt wheel, no Rust toolchain), then register the
server.

```bash
pip install graphlore
```

or run it with nothing installed: `uvx graphlore`.

Then let graphlore write your client's config, and the usage guide its agent
reads (`AGENTS.md`, `GEMINI.md`, Copilot's instructions):

```bash
graphlore setup codex --write --with-agents-md
```

`graphlore clients` lists the clients it knows: Claude Code, Claude Desktop,
OpenAI Codex CLI, Google Gemini CLI, Cursor, VS Code (GitHub Copilot), Kimi
Code CLI, Zed, Windsurf, Cline, omp, OpenCode, Kilo Code, Factory Droid and
Hermes Agent (printed only: its file is YAML). Without `--write` it prints the
block and where it goes. For any other MCP client the block is:

```json
{
  "mcpServers": {
    "graphlore": {
      "command": "graphlore",
      "env": { "GRAPHLORE_PROJECT_DIR": "/absolute/path/to/your/project" }
    }
  }
}
```

Each client's file, key and limits (tool caps, output truncation, prompts):
[docs/clients.md](https://github.com/yasinyaman/graphlore/blob/master/docs/clients.md).

Optional extras, installed as `graphlore[extra]`: `embed` (static code
embeddings for the built-in search behind `graphlore_locate`), `treesitter` (spans for non-Python
languages; without it the native engine's compiled-in grammars give them), `tiktoken` (exact token
counts), `watch` (re-sync on file changes).

**Then ask.** The assistant builds the graph once and explores from there
(output from the repository's small test fixture):

```text
graphlore_build(".")                 # once; graphlore_build(".", update=True) after changes
graphlore_overview()                 # size, hubs, subsystems, suggested next steps
graphlore_impact("Response", hops=1)

2 node(s) depend on Response (≤1 hops, direction=dependents):
  Client  (distance 1)  [returns]  def: httpx/_client.py:50
  DigestAuth  (distance 1)  [inferred]  def: httpx/_auth.py:120
```

A misspelled name gets a suggestion, not a guess:
`No node matching 'Clinet'. Did you mean: Client (httpx/_client.py:50)?`

**Or look at it.** Every build also writes `graphlore-out/graph.html`, one file
that opens in any browser with no network. It is a workbench: sections on the
left, a drawing and a sortable table of the same rows in the middle, the details
of what you select on the right. The sections hold what graphlore's tools find,
for the whole graph: the communities, surprising links, unreferenced code,
same-named and identical definitions, the PageRank / betweenness / degree
rankings, cycles, bridges and cut points, layer violations, routes, shared
state, package usage and the graph's health. A node opens as its neighbourhood,
its impact (`I`), its tests (`T`) or a path to another node (`P`), worked out in
the page as `graphlore_impact`, `graphlore_tests_for` and `graphlore_path` work
them out. `/` finds anything, the address bar keeps the view so a link opens it
again, and every view has a button that copies the matching tool call for the
assistant. The same page opens any graph.json graphlore built, without
graphlore installed: [the viewer on GitHub Pages](https://yasinyaman.github.io/graphlore/viewer/)
reads the file you drop in your browser and uploads nothing
([demo](https://yasinyaman.github.io/graphlore/viewer/demo.html): the sample
application's graph, with what graphlore finds in it).

**Or ask from a shell.** With no MCP client, `graphlore build` builds the graph
and `graphlore def`, `callers`, `callees`, `chain`, `importers`, `tests` and
`outline` answer one question each, one `file:line` per line with exit codes
for scripts → [the command line](https://github.com/yasinyaman/graphlore/blob/master/docs/cli.md).

## Tools

The server starts on the `lean` surface, 12 tools that cover the whole explore
loop (orient, find, traverse, blast radius, read the code). A small surface
helps a model pick the right tool.

| Tool | What it answers |
|---|---|
| `graphlore_overview` | Call first: size, most connected nodes, communities, suggested next steps |
| `graphlore_locate` | A question or a name → the enclosing symbol, its subgraph and hidden links (built-in search; better with `[embed]`) |
| `graphlore_search` | Which nodes match this name or id |
| `graphlore_neighbors` | The direct neighbors of a node |
| `graphlore_subgraph` | The neighborhood around a node, under a token budget |
| `graphlore_impact` | Blast radius: what depends on a node, or what it depends on, and the chokepoints it funnels through |
| `graphlore_node_details` | A node's type, `file:line`, docstring and community |
| `graphlore_fetch` | A node's source code: the exact span, under a token budget |
| `graphlore_communities` | The subsystems (Leiden communities) of the codebase |
| `graphlore_freshness` | Is the graph stale against git: fresh, update or rebuild |
| `graphlore_build` | Build or update the graph with graphlore's native engine |
| `graphlore_project` | Show or switch the project directory the server reads |

`GRAPHLORE_TOOLSET=full` exposes all 34: structure review (import and call
cycles, layer rules, bridges and cut points, dead-code candidates, same-named
symbols, duplication, PageRank and betweenness),
framework routes and package API usage, tests for a symbol, signatures, git
diffs, community naming, natural-language queries and paths between nodes. The Claude Code
plugin runs on `full`.

→ [Tool reference](https://github.com/yasinyaman/graphlore/blob/master/docs/tools.md)
(all 34 tools, resources, prompts) ·
[choosing a toolset](https://github.com/yasinyaman/graphlore/blob/master/docs/configuration.md#which-toolset)

## Architecture

![graphlore's architecture: an MCP client calls server.py, whose analysis modules load graphlore-out/graph.json and read the source; the native engine, in Rust, reads the project and writes that graph](https://raw.githubusercontent.com/yasinyaman/graphlore/master/docs/architecture.svg)

Two paths. **A build** is the bottom row: the native engine (`graphlore-engine`,
Rust, a wheel of its own) walks the project, parses 14 languages with
tree-sitter, resolves calls, imports and types, and writes
`graphlore-out/graph.json`. graphlore starts it in a child process, and an
update parses only the files that changed. **A tool call** is the vertical
path: `server.py` loads that graph, the analysis modules work on it, each node
is joined to its real span in the source, and one reply goes back under a token
budget. graphlore itself is pure Python; the engine never reaches the network.
[`docs/internals.md`](https://github.com/yasinyaman/graphlore/blob/master/docs/internals.md#architecture)
says what each module holds.

## Benchmark

What is measured, on real code and with graphlore's own engine:

- **`graphlore_locate` on six HTTP-client libraries**, one per language family
  (Python, JS/TS, Go, Java, Rust, C++), six questions each: 81–100% of the
  search hits land inside the real span of the definition they are joined to,
  and one reply is 231–296 tokens, a map (`file:line` plus neighbourhood), not
  the code. A naive grep that opens every file it matches reads 114× to 667×
  as much; treat that as an order of magnitude, since the baseline is naive
  and every repository is an HTTP client.
- **Every tool on 45 repositories in 14 languages**
  ([the audit](https://github.com/yasinyaman/graphlore/blob/master/docs/benchmark-polyglot.md)):
  what works in each language, what does not, and what is still open.
- **Beside six other code-graph tools on the same 15 repositories**
  ([the comparison](https://github.com/yasinyaman/graphlore/blob/master/docs/benchmark-competitors.md)):
  graphlore indexes fastest (median 0.49 s), builds with no network and tries
  to reach nothing, and its call graph matches the compilers' own SCIP
  indexes best, or level with the best, on 10 of 12 repositories, 5 of them
  among the 7 its rules were never tuned on.
- **The engine's name resolution against each language's own rules**: 3,598
  small projects, one per rule of scoping, imports, member lookup and
  overloads, read out of each language's specification and compiler; 3,189
  hold
  ([the checklist](https://github.com/yasinyaman/graphlore/blob/master/docs/resolution-rules.md)),
  and the 409 open ones are listed with what each needs
  ([open cases](https://github.com/yasinyaman/graphlore/blob/master/docs/open-cases.md)).
  Its edges are also checked against what the compilers themselves bind
  ([the engine page](https://github.com/yasinyaman/graphlore/blob/master/docs/native-engine.md)).
- **One large repository**: kubernetes (13,989 files, 4.2 million lines of Go)
  builds in about a minute, and the node tools answer in well under a second.

The search behind `locate` was measured on its own on semble's published query
set (1,251 queries, 63 repositories, 19 languages, semble's scoring): the
built-in BM25 index, with no extra installed, reaches NDCG@10 0.814 against
semble's 0.852, with a median cold index of 0.6 s and a median query of 1 ms.
→ [Method, per-language results and caveats](https://github.com/yasinyaman/graphlore/blob/master/docs/benchmark.md)

## FAQ

### What is graphlore used for?

Giving an AI coding assistant a cheap, structural view of a repository:
onboarding to unfamiliar code, tracing how a feature works end to end, finding
what a change would break, and reviewing structure (cycles, layering, dead or
duplicated code).

### How do I use graphlore with Claude Code?

Install the plugin with `/plugin install graphlore --marketplace yasinyaman/graphlore`
(it needs [`uv`](https://docs.astral.sh/uv/)). It adds the MCP server with all
34 tools, graphlore's native engine, an exploration skill
(`/graphlore:graphlore-explore`) and hooks that say when a search has its
answer in the graph or the graph is behind the code. Then ask in your own
words; the assistant builds the graph on the first question. For one exact
name Claude may still reach for grep, which finds the name and not what
depends on it several hops out: say "use graphlore" when you want that answer.
The video at the top of this page is such a session.

### What can I ask an assistant that has graphlore?

Questions that need the whole repository at once:

- "What breaks if I change `X`?": `graphlore_impact`
- "Where are failed requests retried?": `graphlore_locate`
- "How does a click on Pay reach the database?": `graphlore_path`
- "Which endpoints does nothing in this repository call?": `graphlore_routes`
- "Which code shares state without calling each other?": `graphlore_surprises`
- "Are there import cycles, or dead code?": `graphlore_cycles`,
  `graphlore_unreferenced`
- "Which tests reach this function?": `graphlore_tests_for`

The last five are in the `full` toolset, which the plugins set.
→ [A tour of such questions, with each reply](https://github.com/yasinyaman/graphlore/blob/master/examples/storefront/TOUR.md)

### Which AI coding assistants does graphlore work with?

Any client that speaks the Model Context Protocol. It installs as a plugin in
Claude Code, OpenAI Codex CLI, GitHub Copilot CLI, Google Gemini CLI and omp, and
`graphlore setup` writes the configuration for Claude Code, Claude Desktop,
Codex CLI, Gemini CLI, Cursor, VS Code (GitHub Copilot), Kimi Code CLI, Zed,
Windsurf, Cline, omp, OpenCode, Kilo Code and Factory Droid, and prints it for
Hermes Agent.
→ [MCP clients](https://github.com/yasinyaman/graphlore/blob/master/docs/clients.md)

### Is graphlore free and open source?

Yes. It is MIT-licensed, installed from PyPI (`pip install graphlore`) or as a
plugin, and needs no account and no API key. Its engine, in Rust, is in the
same repository and comes as a prebuilt wheel.

### How is it different from Graphify's own MCP server?

graphlore began as an MCP server over the graph the
[Graphify](https://github.com/Graphify-Labs/graphify) CLI wrote. Since 0.9.0 it
builds its own graph with its native engine, in Rust: it does not need Graphify
installed, and since 0.10.0 it does not read a graph Graphify built. The two
are separate projects now, each with its own graph and its own MCP server.
What graphlore's graph carries that its tools are built on: every definition's
real span (so `locate`, `fetch` and `skeleton` hand back the right lines),
edges that say whether the source states them or graphlore inferred them,
shared state and HTTP routes joined across languages, and a freshness check
that tells a cosmetic edit from a structural one. Prefer one server per
project.
→ [How graphlore works](https://github.com/yasinyaman/graphlore/blob/master/docs/concepts.md)

### Does it replace grep?

No. An exact identifier is found faster with `rg`. graphlore earns its place on
multi-hop questions (who calls this, what breaks if it changes) and on
orientation in unfamiliar code. Every answer carries `file:line`, so it can be
checked with a plain read.

### How is it different from a language server or built-in code search?

A language server (Claude Code's LSP tool, an editor's "find references")
answers one symbol at a time, with the compiler's precision: go to this
definition, list these references. A client's semantic search finds code by
what it says. graphlore answers what neither gives in one call: everything a
change reaches several hops out, the import cycles and layer violations of the
whole repository, which HTTP route reaches which handler and which code calls
it, which definitions share state with no call between them, and a pull
request's change set (`graphlore review`). Its edges are resolved from the
source by name and scope rules, not by a compiler, and say so
(`confidence`). Use them together.
→ [How graphlore compares](https://github.com/yasinyaman/graphlore/blob/master/docs/comparison.md)

### Is it an agent memory?

No. It has no remember or recall tools and keeps no notes between sessions. It
is a read-mostly view of a code graph; the only thing it persists is community
names.

### Does it need an API key or send my code anywhere?

The analysis tools read local files and need no key. A few paths can reach the
network: the first embedding search (`[embed]`) downloads a model, the first use
of a language downloads its tree-sitter grammar (the native engine's grammars
are compiled in and download nothing, and a build reads local files only), and
OAuth on the HTTP transport fetches the provider's keys. A build was run with
no network beside six other tools and tried to reach nothing
([the comparison](https://github.com/yasinyaman/graphlore/blob/master/docs/benchmark-competitors.md#with-no-network)).
`GRAPHLORE_OFFLINE=1` refuses or restricts the ones graphlore controls; the
table linked below also lists what it cannot constrain.
→ [What reaches the network, and when](https://github.com/yasinyaman/graphlore/blob/master/docs/configuration.md#what-reaches-the-network-and-when)

### Which languages are supported?

The native engine builds the graph for Python, JavaScript, TypeScript/TSX, Go,
Java, Kotlin, Scala, C#, Rust, Swift, C, C++, Ruby and PHP, and gives their
spans from its compiled-in grammars; the engine is installed with graphlore
(prebuilt wheels for Linux, macOS and Windows), so no extra is needed for any
of them. Package-API extraction reads all 14. Route extraction reads web
frameworks in all 14 as well: FastAPI, Flask and Django, Express and NestJS,
Gin and chi, Spring, ASP.NET, axum, actix-web and Rocket, Rails, Laravel,
Vapor, http4s and cask, Crow, Drogon and cpp-httplib, CivetWeb and Mongoose
among them
([tool reference](https://github.com/yasinyaman/graphlore/blob/master/docs/tools.md)).
Both say which files they did not read. Vue single-file components (`.vue`)
are read as the JavaScript or TypeScript of their `<script>`.
[What was measured in each language](https://github.com/yasinyaman/graphlore/blob/master/docs/benchmark-polyglot.md),
on 45 real repositories.

### Does graphlore_locate need an embedding model?

No. graphlore has its own search index: one chunk per function, method or
class, ranked with identifier-aware BM25, so `graphlore_locate` works in a
default install and every hit lands on its graph node. The `[embed]` extra adds
static code embeddings, which match a question to code that uses other words.
Each reply's `backend` field says which search answered.
→ [The search bridge](https://github.com/yasinyaman/graphlore/blob/master/docs/concepts.md#search-bridge)

### Why do I see only 12 tools?

`lean` is the default surface. Set `GRAPHLORE_TOOLSET=full` for all 34.

### How does the graph stay up to date?

`graphlore_freshness` says whether to update or rebuild, and
`graphlore_build(".", update=True)` re-extracts changed files. Answers also flag
their own files that changed since the build. `graphlore git-hooks install` or the
opt-in watcher automates it, and in Claude Code the plugin's hooks say when a
commit or an edit leaves the graph behind.
→ [Keeping the graph fresh](https://github.com/yasinyaman/graphlore/blob/master/docs/concepts.md#keeping-the-graph-fresh)

### Can it read several repositories at once?

Yes. Point it at a folder of git checkouts and build: the native engine builds
them as one graph, resolves each import in its own repository, links requests
to another repository's routes (a `.graphlore-workspace.json` names the hosts
each one serves), and freshness, diffs and reviews work per repository.
`scope="api"` narrows a tool to one of them.
→ [Workspaces](https://github.com/yasinyaman/graphlore/blob/master/docs/workspace.md)

### Was this project called graphify-mcp?

Yes. It was renamed because `graphifyy` ships a `graphify-mcp` command of its
own. The old `GRAPHIFY_*` environment variables are no longer read.

## Known limits

- One active project at a time; `graphlore_project` switches it (stdio only).
  A folder of repositories can be that project (a workspace).
- graphlore's own extractor (`engine/`, Rust, the `graphlore-engine` package it
  depends on) builds the graph: definitions, spans, imports, calls, bases and
  type references in 14 languages, resolved from the source, with its own
  communities and incremental updates. It reads no documents with an LLM and
  adds no external sources (papers, tweets) to the graph.
- `graphlore review` reports on a change; it does not read or answer review
  threads.
- The edges come from name and scope rules applied to the source, not from a
  type checker: a call through an object the engine cannot type, a callback or
  dynamic dispatch can be missing, so an empty answer means "no edge was
  indexed", not "nothing calls this". A project with a
  [SCIP index](https://github.com/yasinyaman/graphlore/blob/master/docs/concepts.md#a-compilers-answer-scip-indexes)
  (`index.scip`, from `scip-python`, `scip-typescript`, `rust-analyzer scip`
  and others) gets the compiler's answer on top: edges confirmed, added or
  contradicted, implementations, signatures and package versions.

## Documentation

These pages are also a website, with the sample application's graph to look at:
[yasinyaman.github.io/graphlore](https://yasinyaman.github.io/graphlore/). For
a language model, [llms.txt](https://yasinyaman.github.io/graphlore/llms.txt)
lists the pages with their Markdown sources and
[llms-full.txt](https://yasinyaman.github.io/graphlore/llms-full.txt) is their
text in one file.

- [Sample application](https://github.com/yasinyaman/graphlore/blob/master/examples/storefront/README.md): a shop in three languages and a [tour](https://github.com/yasinyaman/graphlore/blob/master/examples/storefront/TOUR.md) of what graphlore answers about it
- [Tool reference](https://github.com/yasinyaman/graphlore/blob/master/docs/tools.md): all 34 tools, resources, prompts, what a result carries
- [MCP clients](https://github.com/yasinyaman/graphlore/blob/master/docs/clients.md): setting up Codex, Gemini CLI, Cursor, Copilot, Kimi, Zed, Windsurf, Cline, omp, OpenCode, Kilo Code, Factory Droid, Hermes and Claude, and what each one shows the model
- [How graphlore works](https://github.com/yasinyaman/graphlore/blob/master/docs/concepts.md): resolved edges, import checks, analysis scope, freshness, the search bridge, naming communities
- [The command line](https://github.com/yasinyaman/graphlore/blob/master/docs/cli.md): `graphlore build`, and `def`, `callers`, `callees`, `chain`, `importers`, `tests`, `outline` for scripts and CI; `graphlore export` to GraphML, Cypher, Mermaid, a wiki or an Obsidian vault
- [Configuration](https://github.com/yasinyaman/graphlore/blob/master/docs/configuration.md): toolsets, HTTP transport and security, offline mode, environment variables
- [Reviewing a change](https://github.com/yasinyaman/graphlore/blob/master/docs/review.md): `graphlore review` and the GitHub Action, what the report holds
- [The audit report](https://github.com/yasinyaman/graphlore/blob/master/docs/report.md): `graphlore report`, the whole repository as one document; how its register is ordered, its JSON
- [Workspaces](https://github.com/yasinyaman/graphlore/blob/master/docs/workspace.md): several repositories built and read as one graph
- [Benchmark](https://github.com/yasinyaman/graphlore/blob/master/docs/benchmark.md): method, cross-language results, caveats
- [Beside other tools](https://github.com/yasinyaman/graphlore/blob/master/docs/benchmark-competitors.md): graphlore and six other code-graph tools on the same 15 repositories: indexing time and memory, what each reaches with no network, call-graph accuracy against SCIP, front end to back end links
- [Comparison](https://github.com/yasinyaman/graphlore/blob/master/docs/comparison.md): graphlore beside language servers, code search and other code-graph MCP servers, with sources
- [Native engine](https://github.com/yasinyaman/graphlore/blob/master/docs/native-engine.md): graphlore's own extractor in Rust: what it reads and resolves in 14 languages, how it is checked against the compilers, and the roadmap
- [Changelog](https://github.com/yasinyaman/graphlore/blob/master/CHANGELOG.md) · [Contributing](https://github.com/yasinyaman/graphlore/blob/master/CONTRIBUTING.md) · [Guidance for coding agents](https://github.com/yasinyaman/graphlore/blob/master/AGENTS.md)

## Development

```bash
pip install -e ".[dev,treesitter]"
ruff check .
mypy
pytest -q
```

Licensed under [MIT](LICENSE).
