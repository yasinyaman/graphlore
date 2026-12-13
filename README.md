# graphlore: an MCP server for codebase knowledge graphs

<!-- mcp-name: io.github.yasinyaman/graphlore -->

[![CI](https://github.com/yasinyaman/graphlore/actions/workflows/ci.yml/badge.svg)](https://github.com/yasinyaman/graphlore/actions/workflows/ci.yml)
[![PyPI](https://img.shields.io/pypi/v/graphlore.svg)](https://pypi.org/project/graphlore/)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)
[![Python 3.11+](https://img.shields.io/badge/python-3.11%2B-blue.svg)](https://www.python.org/)

**graphlore is a Model Context Protocol (MCP) server that gives AI coding
assistants the knowledge graph of a codebase, for the questions that need the
whole repository at once: what a change breaks, where a behavior lives, which
imports form cycles, which route reaches which handler, which code shares
state without calling each other.** Each answer is one reply under a token
budget, with `file:line` on every row. graphlore builds the graph with its own
extractor (Rust and tree-sitter, 14 languages, no network) and joins every node
to its real source span. It works beside a language server and a client's
built-in code search, which answer one symbol at a time.

[Quick start](#quick-start) · [Tools](#tools) · [Benchmark](#benchmark) ·
[FAQ](#faq) · [Documentation](#documentation) ·
[Website](https://yasinyaman.github.io/graphlore/) ·
[llms.txt](https://yasinyaman.github.io/graphlore/llms.txt)

[![graphlore in Claude Code: three questions about a sample application, answered from its graph](https://raw.githubusercontent.com/yasinyaman/graphlore/master/docs/demo/graphlore-claude-code.gif)](https://github.com/yasinyaman/graphlore/blob/master/docs/demo/graphlore-claude-code.mp4)

*One minute of Claude Code with the graphlore plugin, on the
[sample application](https://github.com/yasinyaman/graphlore/blob/master/examples/storefront/README.md):
the replay of a recorded session
([as a sharper video](https://github.com/yasinyaman/graphlore/blob/master/docs/demo/graphlore-claude-code.mp4)).
The questions, the tool calls and the answers are the session's own; the waits
are shortened, and [`docs/demo`](https://github.com/yasinyaman/graphlore/tree/master/docs/demo)
has the transcript it is drawn from.*

1. **"Use graphlore: if I change `apply_discount`, what breaks outside the
   Python API?"** `graphlore_impact` follows the change out of Python: through
   the route `POST /api/v1/orders/quote` to `requestQuote()` in the TypeScript
   client, and to the documentation that would go stale.
2. **"What is the path from a click on Pay in the browser to a row in the
   orders table?"** `CheckoutPage.submit` → `submitOrder` →
   `POST /api/v1/orders` → `create_order` → `place_order` →
   `OrderRepository.save`, which runs the `INSERT INTO orders`.
3. **"Which code shares state without calling each other?"**
   `graphlore_surprises` names four: the `orders` table the Python API and the
   Go worker both write and read, `Order.status`, the `cart:changed` event and
   `PRICE_CACHE`.

- **Find code by what it does.** `graphlore_locate("where are failed requests retried?")`
  returns the enclosing symbol, its neighborhood and similar-but-unconnected
  code in one call: 244 tokens on httpx, against about 33,700 for a grep that
  reads every file it matches.
- **See the blast radius of a change.** `graphlore_impact("Response")` lists
  what depends on a symbol, production code before tests, each row with
  `file:line`.
- **Read only the code you need.** `graphlore_fetch` returns a symbol's exact
  span under a token budget.
- **Review a pull request without a model.** `graphlore review` and its
  [GitHub Action](https://github.com/yasinyaman/graphlore/blob/master/docs/review.md)
  list what a change touches, what depends on it, the tests that reach it and
  the import cycles it brings in, as one comment on GitHub, Gitea, Forgejo or
  GitLab.
- **Hand over an audit of the whole repository.** `graphlore report` writes
  [one document](https://github.com/yasinyaman/graphlore/blob/master/docs/report.md):
  what the graph's tools found, each with its evidence.
  [`graphlore check`](https://github.com/yasinyaman/graphlore/blob/master/docs/check.md)
  gates CI on the same findings, failing only on new ones.
- **Know how far to trust an answer.** Results say how a name was matched, what
  a budget cut left out, and which files changed since the graph was built.
- **Local by default.** No account and no API key; `GRAPHLORE_OFFLINE=1`
  refuses every network path graphlore knows.

## Quick start

**In a coding agent, as a plugin** (needs [`uv`](https://docs.astral.sh/uv/)):
the server, graphlore's native engine and an exploration skill, with nothing to
configure.

| Client | Install |
|---|---|
| Claude Code | `/plugin install graphlore --marketplace yasinyaman/graphlore` |
| Codex | `codex plugin marketplace add yasinyaman/graphlore && codex plugin add graphlore@graphlore` |
| GitHub Copilot CLI | `copilot plugin marketplace add yasinyaman/graphlore && copilot plugin install graphlore@graphlore` |
| Gemini CLI | `gemini extensions install https://github.com/yasinyaman/graphlore` |
| omp | `omp plugin marketplace add yasinyaman/graphlore && omp plugin install graphlore@graphlore` |

**In any other MCP client** (Cursor, VS Code, Zed, Windsurf, Cline, Claude
Desktop, Kimi Code): install graphlore, then let it write the client's config
and the usage guide its agent reads.

```bash
pip install graphlore
```

```bash
graphlore setup codex --write --with-agents-md
```

`graphlore clients` lists the clients `setup` knows; without `--write` it prints
the block and where it goes.
→ [Each client's file, key and limits](https://github.com/yasinyaman/graphlore/blob/master/docs/clients.md) ·
[extras, `uvx` and a config written by hand](https://github.com/yasinyaman/graphlore/blob/master/docs/configuration.md#installing)

**Then ask**, in your own words. The assistant builds the graph on the first
question and explores from there.

| You ask | The tool behind the answer |
|---|---|
| "What breaks if I change `X`?" | `graphlore_impact` |
| "Where does the value `X` writes end up?" | `graphlore_impact(relations="dataflow")` |
| "Where are failed requests retried?" | `graphlore_locate` |
| "How does a click on Pay reach the database?" | `graphlore_path` |
| "Which endpoints does nothing in this repository call?" | `graphlore_routes` |
| "Which code shares state without calling each other?" | `graphlore_surprises` |
| "Are there import cycles, or dead code?" | `graphlore_cycles`, `graphlore_unreferenced` |
| "Which tests reach this function?" | `graphlore_tests_for` |

What a reply looks like (from the repository's small test fixture):

```text
graphlore_build(".")                 # once; graphlore_build(".", update=True) after changes
graphlore_overview()                 # size, hubs, subsystems, suggested next steps
graphlore_impact("Response", hops=1)

2 node(s) depend on Response (≤1 hops, direction=dependents):
  Client  (distance 1)  [returns]  def: httpx/_client.py:50
  DigestAuth  (distance 1)  [inferred]  def: httpx/_auth.py:120
```

→ [14 such questions about the sample application, each with the tool's own reply](https://github.com/yasinyaman/graphlore/blob/master/examples/storefront/TOUR.md)

**Or look at it.** Every build also writes `graphlore-out/graph.html`, one file
that opens in any browser with no network: the communities, findings, rankings,
cycles, routes and shared state of the whole graph, and each node's
neighbourhood, impact, tests and paths.
→ [The sample application's graph](https://yasinyaman.github.io/graphlore/viewer/demo.html) ·
[open a graph.json of your own](https://yasinyaman.github.io/graphlore/viewer/)
(read in your browser, uploaded nowhere) ·
[what the page holds](https://github.com/yasinyaman/graphlore/blob/master/docs/tools.md#the-graph-in-a-browser)

## While code is being written

[![graphlore in omp: a session that adds order cancellation to the sample application, with the graph asked before and after the change](https://raw.githubusercontent.com/yasinyaman/graphlore/master/docs/demo/graphlore-omp.gif)](https://github.com/yasinyaman/graphlore/blob/master/docs/demo/graphlore-omp.mp4)

*The same plugin in [omp](https://omp.sh/), in a session that lets a customer
cancel an order: also a replay of a recorded session
([as a sharper video](https://github.com/yasinyaman/graphlore/blob/master/docs/demo/graphlore-omp.mp4)),
with the waits shortened.*

1. **Before any code.** Asked what exists already and what a cancellation
   touches, graphlore finds a `cancel_order()` that no route reaches and that
   has no status guard.
2. **The change.** omp writes the guard, the route, the client call, the Cancel
   button and the tests, and runs them.
3. **The check.** The updated graph follows the new button to the `orders`
   table it writes.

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

`GRAPHLORE_TOOLSET=full` exposes all 35: structure review (cycles, layer rules,
bridges, dead-code candidates, same-named symbols, duplication, PageRank),
framework routes and package API usage, tests for a symbol, signatures, git
diffs, community naming, natural-language queries and paths between nodes. The
plugins run on `full`.
→ [Tool reference](https://github.com/yasinyaman/graphlore/blob/master/docs/tools.md) ·
[choosing a toolset](https://github.com/yasinyaman/graphlore/blob/master/docs/configuration.md#which-toolset)

## Architecture

![graphlore's architecture: an MCP client calls server.py, whose analysis modules load graphlore-out/graph.json and read the source; the native engine, in Rust, reads the project and writes that graph](https://raw.githubusercontent.com/yasinyaman/graphlore/master/docs/architecture.svg)

**A build** is the bottom row: the native engine (`graphlore-engine`, Rust, a
prebuilt wheel) parses 14 languages with tree-sitter, resolves calls, imports
and types, and writes `graphlore-out/graph.json`; an update parses only the
files that changed. **A tool call** is the vertical path: `server.py` loads
that graph, joins each node to its real span in the source, and sends one reply
under a token budget, with the engine's search, span and graph kernels called
in process. graphlore itself is pure Python; the engine never reaches the
network.
→ [What each module holds](https://github.com/yasinyaman/graphlore/blob/master/docs/internals.md#architecture) ·
[how graphlore works](https://github.com/yasinyaman/graphlore/blob/master/docs/concepts.md)

## Benchmark

Measured on real code, with graphlore's own engine:

| What was measured | Result |
|---|---|
| `graphlore_locate` on six HTTP-client libraries, one per language family | 81–100% of the hits land inside the real span of their definition; one reply is 231–296 tokens, where a naive grep that opens every file it matches reads 114× to 667× as much (an order of magnitude, not a precise ratio) |
| Every tool on [45 repositories in 14 languages](https://github.com/yasinyaman/graphlore/blob/master/docs/benchmark-polyglot.md) | What works in each language, what does not, and what is still open |
| Beside [six other code-graph tools](https://github.com/yasinyaman/graphlore/blob/master/docs/benchmark-competitors.md) on the same 15 repositories | Fastest index (median 0.49 s), builds with no network, and a call graph that matches the compilers' own SCIP indexes best, or level with the best, on 10 of 12 repositories |
| Name resolution against [each language's own rules](https://github.com/yasinyaman/graphlore/blob/master/docs/resolution-rules.md) | 3,189 of 3,598 small projects hold, one per rule; the 409 [open ones](https://github.com/yasinyaman/graphlore/blob/master/docs/open-cases.md) are listed with what each needs |
| The search behind `locate`, on semble's query set (1,251 queries, 19 languages) | NDCG@10 0.814 with the built-in BM25 index and no extra installed, against semble's 0.852; a median query of 1 ms |
| One large repository: kubernetes (13,989 files, 4.2 million lines of Go) | Builds in about a minute; the node tools answer in well under a second |

→ [Method, per-language results and caveats](https://github.com/yasinyaman/graphlore/blob/master/docs/benchmark.md) ·
[coding agents on 16 questions](https://github.com/yasinyaman/graphlore/blob/master/docs/benchmark-agents.md) ·
[how the engine is checked against the compilers](https://github.com/yasinyaman/graphlore/blob/master/docs/native-engine.md)

## FAQ

The common questions, in short.
[Every question, in full](https://github.com/yasinyaman/graphlore/blob/master/docs/faq.md).

### What is graphlore used for?

Giving an AI coding assistant a cheap, structural view of a repository:
onboarding to unfamiliar code, tracing how a feature works end to end, finding
what a change would break, and reviewing structure (cycles, layering, dead or
duplicated code).

### How do I use graphlore with Claude Code?

Install the plugin with `/plugin install graphlore --marketplace yasinyaman/graphlore`
(it needs [`uv`](https://docs.astral.sh/uv/)), then ask in your own words; the
assistant builds the graph on the first question. For one exact name Claude may
still reach for grep: say "use graphlore" when you want what depends on it
several hops out.
→ [What the plugin adds](https://github.com/yasinyaman/graphlore/blob/master/docs/faq.md#how-do-i-use-graphlore-with-claude-code)

### Which AI coding assistants does graphlore work with?

Any client that speaks the Model Context Protocol. It installs as a plugin in
Claude Code, OpenAI Codex CLI, GitHub Copilot CLI, Google Gemini CLI and omp,
and `graphlore setup` writes the configuration for those and for Claude
Desktop, Cursor, VS Code (GitHub Copilot), Kimi Code CLI, Zed, Windsurf,
Cline, OpenCode, Kilo Code and Factory Droid, and prints it for Hermes Agent.
→ [MCP clients](https://github.com/yasinyaman/graphlore/blob/master/docs/clients.md)

### Is graphlore free and open source?

Yes. It is MIT-licensed, installed from PyPI (`pip install graphlore`) or as a
plugin, and needs no account and no API key.

### Does it replace grep?

No. An exact identifier is found faster with `rg`. graphlore earns its place on
multi-hop questions (who calls this, what breaks if it changes) and on
orientation in unfamiliar code. Every answer carries `file:line`, so it can be
checked with a plain read.

### How is it different from a language server or built-in code search?

A language server answers one symbol at a time, with the compiler's precision;
a client's semantic search finds code by what it says. graphlore answers what
neither gives in one call: everything a change reaches several hops out, the
cycles and layer violations of the whole repository, which route reaches which
handler, which code shares state with no call between them. Its edges come from
name and scope rules, not a compiler, and say so (`confidence`). Use them
together.
→ [How graphlore compares](https://github.com/yasinyaman/graphlore/blob/master/docs/comparison.md)

### Does it need an API key or send my code anywhere?

No key, and the analysis tools read local files only. A build reaches no
network. A few optional paths can: the first embedding search (`[embed]`)
downloads a model, the `[treesitter]` extra downloads a grammar on a language's
first use, and OAuth on the HTTP transport fetches the provider's keys.
`GRAPHLORE_OFFLINE=1` refuses or restricts the ones graphlore controls.
→ [What reaches the network, and when](https://github.com/yasinyaman/graphlore/blob/master/docs/configuration.md#what-reaches-the-network-and-when)

### Which languages are supported?

Python, JavaScript, TypeScript/TSX, Go, Java, Kotlin, Scala, C#, Rust, Swift,
C, C++, Ruby and PHP: the graph, the spans, package-API usage and the routes of
their web frameworks, with no extra to install.
→ [What was measured in each language](https://github.com/yasinyaman/graphlore/blob/master/docs/benchmark-polyglot.md)

### Why do I see only 12 tools?

`lean` is the default surface. Set `GRAPHLORE_TOOLSET=full` for all 35.

### How does the graph stay up to date?

`graphlore_freshness` says whether to update or rebuild, and
`graphlore_build(".", update=True)` re-extracts only the changed files. Answers
also flag their own files that changed since the build; `graphlore git-hooks
install` or the opt-in watcher rebuilds it for you.
→ [Keeping the graph fresh](https://github.com/yasinyaman/graphlore/blob/master/docs/concepts.md#keeping-the-graph-fresh)

## Known limits

- One active project at a time; `graphlore_project` switches it (stdio only).
  A folder of repositories can be that project
  (a [workspace](https://github.com/yasinyaman/graphlore/blob/master/docs/workspace.md)).
- The edges come from name and scope rules applied to the source, not from a
  type checker: a call through an object the engine cannot type, a callback or
  dynamic dispatch can be missing, so an empty answer means "no edge was
  indexed", not "nothing calls this". A project with a
  [SCIP index](https://github.com/yasinyaman/graphlore/blob/master/docs/concepts.md#a-compilers-answer-scip-indexes)
  gets the compiler's answer on top; `graphlore scip --run` makes one with the
  indexers installed.
- The graph is code and its documents' headings. It reads no documents with an
  LLM and adds no external sources.
- It is not an agent memory: it keeps no notes between sessions.
- `graphlore review` reports on a change; it does not read or answer review
  threads.

## Documentation

The same pages as a website, with the sample application's graph to look at:
[yasinyaman.github.io/graphlore](https://yasinyaman.github.io/graphlore/).
**For a language model:** [llms.txt](https://yasinyaman.github.io/graphlore/llms.txt)
lists the pages with their Markdown sources,
[llms-full.txt](https://yasinyaman.github.io/graphlore/llms-full.txt) is their
text in one file, and `graphlore agents-md` prints the usage guide for an
agent's `AGENTS.md`.

| Topic | Pages |
|---|---|
| **Start** | [Sample application](https://github.com/yasinyaman/graphlore/blob/master/examples/storefront/README.md) · [a tour of its answers](https://github.com/yasinyaman/graphlore/blob/master/examples/storefront/TOUR.md) · [MCP clients](https://github.com/yasinyaman/graphlore/blob/master/docs/clients.md) · [Configuration](https://github.com/yasinyaman/graphlore/blob/master/docs/configuration.md) · [FAQ](https://github.com/yasinyaman/graphlore/blob/master/docs/faq.md) |
| **Use** | [Tool reference](https://github.com/yasinyaman/graphlore/blob/master/docs/tools.md) · [How graphlore works](https://github.com/yasinyaman/graphlore/blob/master/docs/concepts.md) · [Reviewing a change](https://github.com/yasinyaman/graphlore/blob/master/docs/review.md) · [The audit report](https://github.com/yasinyaman/graphlore/blob/master/docs/report.md) · [The quality gate](https://github.com/yasinyaman/graphlore/blob/master/docs/check.md) · [Workspaces](https://github.com/yasinyaman/graphlore/blob/master/docs/workspace.md) · [Plugins](https://github.com/yasinyaman/graphlore/blob/master/docs/plugins.md) · [The command line](https://github.com/yasinyaman/graphlore/blob/master/docs/cli.md) |
| **Measured** | [Benchmark](https://github.com/yasinyaman/graphlore/blob/master/docs/benchmark.md) · [45 repositories](https://github.com/yasinyaman/graphlore/blob/master/docs/benchmark-polyglot.md) · [Coding agents](https://github.com/yasinyaman/graphlore/blob/master/docs/benchmark-agents.md) · [Beside other tools](https://github.com/yasinyaman/graphlore/blob/master/docs/benchmark-competitors.md) · [Comparison](https://github.com/yasinyaman/graphlore/blob/master/docs/comparison.md) |
| **Engine** | [Native engine](https://github.com/yasinyaman/graphlore/blob/master/docs/native-engine.md) · [Resolution rules](https://github.com/yasinyaman/graphlore/blob/master/docs/resolution-rules.md) · [Open cases](https://github.com/yasinyaman/graphlore/blob/master/docs/open-cases.md) |
| **Project** | [Changelog](https://github.com/yasinyaman/graphlore/blob/master/CHANGELOG.md) · [Contributing](https://github.com/yasinyaman/graphlore/blob/master/CONTRIBUTING.md) · [Guidance for coding agents](https://github.com/yasinyaman/graphlore/blob/master/AGENTS.md) · [Internals](https://github.com/yasinyaman/graphlore/blob/master/docs/internals.md) |

## Development

```bash
pip install -e ".[dev,treesitter]"
ruff check .
mypy
pytest -q
```

Licensed under [MIT](LICENSE).
