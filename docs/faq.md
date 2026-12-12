# Questions and answers

Every question the README answers in short, in full, and the ones it leaves to
this page: what graphlore is for, what it is not, how it differs from the tools
beside it, and what it sends anywhere.

Back to the [README](../README.md) · [Tool reference](tools.md) ·
[Concepts](concepts.md) · [Configuration](configuration.md)

## What it is

### What is graphlore used for?

Giving an AI coding assistant a cheap, structural view of a repository:
onboarding to unfamiliar code, tracing how a feature works end to end, finding
what a change would break, and reviewing structure (cycles, layering, dead or
duplicated code).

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
→ [A tour of such questions, with each reply](../examples/storefront/TOUR.md)

### Is graphlore free and open source?

Yes. It is MIT-licensed, installed from PyPI (`pip install graphlore`) or as a
plugin, and needs no account and no API key. Its engine, in Rust, is in the
same repository and comes as a prebuilt wheel.

### Which languages are supported?

The native engine builds the graph for Python, JavaScript, TypeScript/TSX, Go,
Java, Kotlin, Scala, C#, Rust, Swift, C, C++, Ruby and PHP, and gives their
spans from its compiled-in grammars; the engine is installed with graphlore
(prebuilt wheels for Linux, macOS and Windows), so no extra is needed for any
of them. Package-API extraction reads all 14. Route extraction reads web
frameworks in all 14 as well: FastAPI, Flask and Django, Express and NestJS,
Gin and chi, Spring, ASP.NET, axum, actix-web and Rocket, Rails, Laravel,
Vapor, http4s and cask, Crow, Drogon and cpp-httplib, CivetWeb and Mongoose
among them ([tool reference](tools.md)). Both say which files they did not
read. Vue single-file components (`.vue`) are read as the JavaScript or
TypeScript of their `<script>`.
[What was measured in each language](benchmark-polyglot.md), on 45 real
repositories.

## Using it

### How do I use graphlore with Claude Code?

Install the plugin with `/plugin install graphlore --marketplace yasinyaman/graphlore`
(it needs [`uv`](https://docs.astral.sh/uv/)). It adds the MCP server with all
34 tools, graphlore's native engine, an exploration skill
(`/graphlore:graphlore-explore`) and hooks that say when a search has its
answer in the graph or the graph is behind the code. Then ask in your own
words; the assistant builds the graph on the first question. For one exact
name Claude may still reach for grep, which finds the name and not what
depends on it several hops out: say "use graphlore" when you want that answer.
The video at the top of the [README](../README.md) is such a session.

### Which AI coding assistants does graphlore work with?

Any client that speaks the Model Context Protocol. It installs as a plugin in
Claude Code, OpenAI Codex CLI, GitHub Copilot CLI, Google Gemini CLI and omp, and
`graphlore setup` writes the configuration for Claude Code, Claude Desktop,
Codex CLI, Gemini CLI, Cursor, VS Code (GitHub Copilot), Kimi Code CLI, Zed,
Windsurf, Cline, omp, OpenCode, Kilo Code and Factory Droid, and prints it
for Hermes Agent.
→ [MCP clients](clients.md)

### Why do I see only 12 tools?

`lean` is the default surface. Set `GRAPHLORE_TOOLSET=full` for all 34.
→ [Which toolset](configuration.md#which-toolset)

### Does graphlore_locate need an embedding model?

No. graphlore has its own search index: one chunk per function, method or
class, ranked with identifier-aware BM25, so `graphlore_locate` works in a
default install and every hit lands on its graph node. The `[embed]` extra adds
static code embeddings, which match a question to code that uses other words.
Each reply's `backend` field says which search answered.
→ [The search bridge](concepts.md#search-bridge)

### What happens when I misspell a name?

A misspelled name gets a suggestion, not a guess:
`No node matching 'Clinet'. Did you mean: Client (httpx/_client.py:50)?`
Every tool that takes a node name also says how it matched it, when several
nodes share the name or only a part of it matched.

### How does the graph stay up to date?

`graphlore_freshness` says whether to update or rebuild, and
`graphlore_build(".", update=True)` re-extracts changed files. Answers also flag
their own files that changed since the build. `graphlore git-hooks install` or the
opt-in watcher automates it, and in Claude Code the plugin's hooks say when a
commit or an edit leaves the graph behind.
→ [Keeping the graph fresh](concepts.md#keeping-the-graph-fresh)

### Can it read several repositories at once?

Yes. Point it at a folder of git checkouts and build: the native engine builds
them as one graph, resolves each import in its own repository, links requests
to another repository's routes (a `.graphlore-workspace.json` names the hosts
each one serves), and freshness, diffs and reviews work per repository.
`scope="api"` narrows a tool to one of them.
→ [Workspaces](workspace.md)

## Beside other tools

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
→ [How graphlore compares](comparison.md)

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
→ [How graphlore works](concepts.md)

### Is it an agent memory?

No. It has no remember or recall tools and keeps no notes between sessions. It
is a read-mostly view of a code graph; the only thing it persists is community
names.

### Was this project called graphify-mcp?

Yes. It was renamed because `graphifyy` ships a `graphify-mcp` command of its
own. The old `GRAPHIFY_*` environment variables are no longer read.

## Privacy and the network

### Does it need an API key or send my code anywhere?

The analysis tools read local files and need no key. A few paths can reach the
network: the first embedding search (`[embed]`) downloads a model, the first use
of a language downloads its tree-sitter grammar (the native engine's grammars
are compiled in and download nothing, and a build reads local files only), and
OAuth on the HTTP transport fetches the provider's keys. A build was run with
no network beside six other tools and tried to reach nothing
([the comparison](benchmark-competitors.md#with-no-network)).
`GRAPHLORE_OFFLINE=1` refuses or restricts the ones graphlore controls; the
table linked below also lists what it cannot constrain.
→ [What reaches the network, and when](configuration.md#what-reaches-the-network-and-when)
