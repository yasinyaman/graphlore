# Configuring graphlore

Toolsets, transports, environment variables and network behavior.

Back to the [README](../README.md) · [Tool reference](tools.md) ·
[Concepts](concepts.md) · [Benchmark](benchmark.md)

## Installing

```bash
pip install graphlore
```

graphlore's native engine, which builds the graph, comes with it as a prebuilt
wheel: no Rust toolchain is needed. To run it with nothing installed:
`uvx graphlore`. The plugins install it for you ([clients](clients.md#install-as-a-plugin)).

Optional extras, installed as `graphlore[extra]`: `embed` (static code
embeddings for the built-in search behind `graphlore_locate`), `treesitter`
(spans for non-Python languages; without it the native engine's compiled-in
grammars give them), `tiktoken` (exact token counts), `watch` (re-sync on file
changes), `remote` (OAuth on the HTTP transport).

`graphlore setup <client> --write` writes a client's config
([clients](clients.md)); without `--write` it prints the block and where it
goes. For a client it does not know, the block is:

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

## Running the server

```bash
GRAPHLORE_PROJECT_DIR=/path/to/repo graphlore
# equivalently:
GRAPHLORE_PROJECT_DIR=/path/to/repo python -m graphlore
```

A folder of several git checkouts can be the project too: see
[Workspaces](workspace.md).

The boot banner on stderr
(`graphlore vX.Y.Z | transport=… | toolset=… | egress=… | project=…`) confirms
which server, toolset and project directory you are running. The project was
renamed from `graphify-mcp`: that name collided with the `graphify-mcp` console
script `graphifyy` ships for its own embedded server.

## Claude Code plugin

```
/plugin install graphlore --marketplace yasinyaman/graphlore
```

On Claude Code older than 2.1.275, run `/plugin marketplace add yasinyaman/graphlore`
and then `/plugin install graphlore@graphlore`.

The plugin starts the server with [`uvx`](https://docs.astral.sh/uv/) from its
own copy of this repository, so **`uv` must be installed**. It installs graphlore
with the `treesitter` and `embed` extras into an isolated environment —
graphlore's native engine included, as a prebuilt wheel — and points `GRAPHLORE_PROJECT_DIR` at the project you
opened. The first start downloads the dependencies and can take a while; later
starts come from uv's cache. Without `uv`, use the manual setup below. The plugin
sets `GRAPHLORE_TOOLSET=full`: its skill uses the review and naming tools that the
default `lean` surface leaves out.

**Start a new session after updating the plugin.** A client keeps the tool
schemas it loaded earlier in the session, so after an update mid-session the
server already has the new parameters (results mention them) while tools loaded
before the update still show the old ones — no `scope`, no `verbose`.
`graphlore_project()` and `graphlore_overview()` print the server version, so the
mismatch can be seen: a schema that lacks a parameter the docs describe,
next to a current version number, means the session predates the update.

## Plugins for other clients

The repository root is also an [Agent Plugins 1.0](https://github.com/agentplugins/agent-plugins-spec)
plugin (`plugin.json`, `mcp.json`, `skills/`), which Codex, Copilot CLI and
omp install, and a Gemini CLI extension (`gemini-extension.json`); the commands are
in [clients](clients.md#install-as-a-plugin). Each starts the server as the
Claude Code plugin does, with `uvx` from its own copy and the same extras and
toolset, so the same requirements hold: `uv` installed, a first start that
downloads the dependencies.

An Agent Plugins client starts the server in the plugin's own directory and has
no variable that names the project. `mcp.json` therefore sets
`GRAPHLORE_PROJECT_FROM_CLIENT=1`: graphlore asks the client for its workspace
roots on the first tool call and reads the first directory among them. A client
that gives none gets a `project_unknown` answer that tells the agent to call
`graphlore_project` with the repository's absolute path, once per session. Gemini
CLI names the workspace (`${workspacePath}`), so its extension sets
`GRAPHLORE_PROJECT_DIR` directly.

## Which toolset

The server starts on the **`lean`** surface: 12 tools (11 when
`GRAPHLORE_SEMANTIC_BACKEND` names a backend that is not available, which drops
`graphlore_locate`) — `build`, `overview`, `locate`,
`search`, `neighbors`, `subgraph`, `impact`, `node_details`, `fetch`,
`communities`, `freshness` and `project`. That covers the whole explore loop:
orient → find → traverse → blast radius → read the code. A smaller surface helps
a model pick the right tool, and every tool definition costs context on every
turn. Choose with `GRAPHLORE_TOOLSET`:

| Value | Tools | Use when |
|---|---|---|
| `lean` (default) | 12 | Exploring, debugging, answering "where/how is X" |
| `full` | all 34 | Reviewing structure (cycles, layers, dead or duplicated code), routes and package APIs, naming communities, diffs, `query`, `path` and `explain` |
| `locate` | 5 | One way in (`graphlore_locate`), one way to the code (`graphlore_fetch`), plus `overview` / `build` / `freshness`; falls back to `lean` only when `GRAPHLORE_SEMANTIC_BACKEND` names a backend that is not available |

An unknown value falls back to `lean` with a warning on stderr; the boot banner
prints the toolset and its tool count. The server instructions and prompts are
rendered for the active surface, so they never name a tool that is switched
off. **The Claude Code plugin pins `full`**, since its skill uses the review and
naming tools.

**Next to another code-graph MCP server.** Running two gives the model two
tools for the same verbs (a query, a node lookup, neighbors, communities, a
shortest path), and it picks between them by name. Prefer one server per
project. If you keep both, put graphlore on `lean`, which leaves out its own
`query`, `path` and `explain`, and tell the model which server answers what
([how graphlore compares](comparison.md)).

## How large a reply gets

A tool called with its default arguments answers in at most 35,000 characters
(about 10,000 tokens), JSON or text: under Claude Code's warning (10,000
tokens; it stops at `MAX_MCP_OUTPUT_TOKENS`, 25,000), Codex's usual
`tool_output_token_limit` and Gemini CLI's 40,000-character truncation (see
[clients](clients.md)). A list cut to fit says so (`truncated`, a count of
what was left out, a `hint`), and the arguments that ask for more are the
tool's `limit`, `top_n`, `budget_tokens` or `max_cycles`. JSON replies are
compact (no indentation). `test_default_replies_stay_under_what_clients_keep`
and `benchmarks/polyglot.py` (`MAX_REPLY_CHARS`) hold the budget.

## Transport (stdio default, optional HTTP)

stdio is the default and the right choice for a per-developer local server. To
serve over HTTP instead (e.g. a shared graph for a team or a web MCP client):

```bash
GRAPHLORE_TRANSPORT=streamable-http GRAPHLORE_HOST=127.0.0.1 GRAPHLORE_PORT=8000 \
  GRAPHLORE_PROJECT_DIR=/path/to/repo graphlore
```

Any HTTP transport **force-enables path containment** (`GRAPHLORE_RESTRICT_PATHS`)
so a network client can't drive `graphlore_build` to extract arbitrary filesystem
paths. HTTP binds `127.0.0.1` by default. To expose it beyond localhost, set
`GRAPHLORE_API_KEY` — every request must then send `Authorization: Bearer <key>`
(constant-time checked, 401 otherwise); binding a non-loopback host without a key
prints a warning, or stops the server under  (the
[Docker image](#docker) sets it).

When bound to a loopback host, the MCP SDK auto-enables **DNS-rebinding
protection**: only `Host: 127.0.0.1 / localhost / ::1` requests are accepted. A
reverse proxy in front (nginx/caddy on a public name forwarding to
`127.0.0.1`) must therefore rewrite the `Host` header — or set
`GRAPHLORE_ALLOWED_HOSTS` to the public name(s) (comma-separated, `:*` port
wildcards allowed; `*` disables the protection for a trusted proxy).

**Stateless HTTP.** By default a streamable-HTTP client opens a session
(`Mcp-Session-Id`) and every request of it must reach the same process. Set
`GRAPHLORE_STATELESS_HTTP=1` to answer each request on its own, with no session,
so several replicas behind a load balancer can share the traffic, as the MCP
specification's 2026-07-28 revision assumes; `GRAPHLORE_JSON_RESPONSE=1` answers
with one JSON body instead of an SSE stream. Both are streamable-HTTP options
(ignored, with a warning, for `sse`). A stateless server has no session to ask
the client anything, so it reads no workspace roots and cannot sample the
client's model: `graphlore_label_communities` names communities without it. One
process serves one project, the one `GRAPHLORE_PROJECT_DIR` names:
`graphlore_project` is refused over HTTP, and `GRAPHLORE_PROJECT_FROM_CLIENT`
stops the server at boot.

The CLI is always invoked as an argument list with **no shell** (`subprocess.run`
with `shell=False`), so a build `path` or query string can't inject shell commands.
Per-file analyzers (spans/APIs/routes/fetch) are confined to the project
directory through a single path-resolution boundary, so a hostile path in a
graph or chunk can't read files outside the project. For a shared/network
deployment, also consider lowering `GRAPHLORE_TIMEOUT` (default `600`s) so a
single slow `graphlore_build` can't tie up a worker for ten minutes.

```bash
GRAPHLORE_TRANSPORT=streamable-http GRAPHLORE_HOST=0.0.0.0 GRAPHLORE_API_KEY=$(openssl rand -hex 16) \
  GRAPHLORE_PROJECT_DIR=/path/to/repo graphlore
```

### OAuth for remote clients

Remote MCP clients — claude.ai and ChatGPT connectors, Claude Code or Codex
over HTTP — sign in with OAuth, as the MCP specification describes. graphlore
is the resource server: it checks the tokens your own OAuth / OpenID provider
issues (Auth0, Keycloak, Entra ID, Okta, Google…) and issues none itself; the
clients register with the provider. Install the `remote` extra and set:

```bash
GRAPHLORE_TRANSPORT=streamable-http GRAPHLORE_HOST=0.0.0.0 \
  GRAPHLORE_AUTH_ISSUER=https://your-tenant.example.com \
  GRAPHLORE_AUTH_RESOURCE_URL=https://graphlore.example.com/mcp \
  GRAPHLORE_AUTH_SCOPES=graphlore.read \
  GRAPHLORE_PROJECT_DIR=/path/to/repo graphlore
```

graphlore then publishes `/.well-known/oauth-protected-resource/<path>`
(RFC 9728: the resource and its authorization server), answers a request
without a valid token with 401 and `WWW-Authenticate: Bearer
resource_metadata=…`, and one whose token lacks a required scope with 403. A
token is valid when the provider signed it (keys found by RFC 8414 or OpenID
discovery, asymmetric algorithms only), its `iss` is the issuer, its `aud` is
`GRAPHLORE_AUTH_RESOURCE_URL` exactly and it has not expired. Both URLs must be
`https` (or localhost). OAuth and `GRAPHLORE_API_KEY` exclude each other, and
`GRAPHLORE_OFFLINE` refuses OAuth (the keys come from the provider).

### Docker

The `Dockerfile` at the root serves one project over streamable HTTP. It
installs graphlore from the checkout with the `remote` extra (OAuth; `uvicorn`
comes with `mcp`) and the native engine as its PyPI wheel, so no Rust toolchain
enters the image, plus `git`, which the engine and the freshness tools ask. It
runs as an unprivileged user (uid 10001), listens on `0.0.0.0:8000` and reads
the project at `/project`. No image is published: build it yourself.

```bash
docker build -t graphlore .
```

The project can be mounted read-only: a build writes only `graphlore-out/`,
which is mounted writable over it. Docker cannot create that mount point
inside a read-only mount, so the folder must exist in the project first:

```bash
mkdir -p graphlore-out
```

```bash
docker run -d -p 8000:8000 -e GRAPHLORE_API_KEY="$(openssl rand -hex 16)" \
  -v "$PWD:/project:ro" -v graphlore-out:/project/graphlore-out graphlore
```

`graphlore-out` here is a named volume, which the image's user owns. To keep
the graph in the project's own `graphlore-out/` instead, mount that folder and
run as its owner: `--user "$(id -u):$(id -g)" -v
"$PWD/graphlore-out:/project/graphlore-out"`.

The image sets `GRAPHLORE_REQUIRE_AUTH=1`: on a non-loopback host with neither
`GRAPHLORE_API_KEY` nor OAuth (`GRAPHLORE_AUTH_ISSUER` and
`GRAPHLORE_AUTH_RESOURCE_URL`, above) the server stops at boot with exit code 2
instead of serving anyone who reaches the port. Outside the image that case
only prints a warning. Set `GRAPHLORE_REQUIRE_AUTH=0` only behind a proxy that
authenticates. Every HTTP transport confines paths to `/project`
(`GRAPHLORE_RESTRICT_PATHS`), and the other settings of this page are passed
with `-e` (`GRAPHLORE_TOOLSET=full`, `GRAPHLORE_ALLOWED_HOSTS` behind a proxy,
`GRAPHLORE_OFFLINE=1`). The image leaves out the `treesitter` and `embed`
extras, which download grammars and a model on first use: spans come from the
engine and search from its BM25 tier.

## What reaches the network, and when

The graph.json analysis tools read local files only, and so does the built-in
search index's BM25 tier. These are the exceptions:

| Path | When it goes out | With `GRAPHLORE_OFFLINE=1` |
|---|---|---|
| Built-in search, dense tier (`[embed]`: `graphlore_locate`, `graphlore_query`, `graphlore_duplication_scan`) | First use: model2vec downloads `GRAPHLORE_EMBED_MODEL` (default `minishlab/potion-code-16M-v2`) from the Hugging Face Hub, then caches it. The download runs in a thread of its own: a call waits for it at most `GRAPHLORE_EMBED_LOAD_TIMEOUT` seconds (20), then answers with BM25 alone while it goes on, and a later call uses the model once it is there | `HF_HUB_OFFLINE=1` / `TRANSFORMERS_OFFLINE=1` are set before model2vec is imported, so only a cached model loads; otherwise the index answers with BM25 alone and `backend.dense_unavailable` says why |
| `GRAPHLORE_TOKENIZER=tiktoken` | First use: tiktoken fetches its encoding file unless cached | Not loaded; the chars/3.5 estimate is used |
| tree-sitter grammars (`[treesitter]`) | First use of a language: the grammar is downloaded from GitHub releases and cached | Only grammars already in the cache are used; for the other files the native engine's compiled-in grammars answer instead |
| `graph.html` (written after a build) and the viewer (`viewer.html`, also on GitHub Pages) | Never: the page's code and data are in the file, a graph.json opened in it is read in the browser, and its Content Security Policy allows no request (the Pages copy is fetched once, like any web page, and sends nothing) | Unchanged |
| A SCIP index (`GRAPHLORE_SCIP`) | Never: the server reads a local file an indexer made; it runs no indexer | Unchanged |
| `graphlore scip --run` (a command, never a tool) | Each indexer it starts runs the project's build, which fetches dependencies (`dotnet restore`, Maven, Gradle, npm) and runs the project's own build code | Refused (exit 2); `graphlore scip` without `--run` only prints the commands |
| `graphlore review --post` | One request or a few to the forge's API (GitHub, Gitea, Forgejo, GitLab) named by the CI's variables or `GRAPHLORE_FORGE_API`: read the request's comments, write or update one | Refused: a warning, the review's exit code unchanged |
| Native engine (`graphlore-engine`, `graphlore_build`) | Never: its grammars are compiled into the wheel and a build reads local files only | Unchanged |
| A custom `GRAPHLORE_SEMANTIC_BACKEND` | Whatever that code does | **Not constrained** — graphlore cannot see inside it |
| `graphlore_prs` / `graphlore prs` | Each call: the `gh` CLI asks GitHub's API for the open pull requests (`gh pr list` / `gh pr view`), signed in as `gh` is | Refused with `code: offline`; `gh` is not run |
| A plugin `GRAPHLORE_PLUGINS` enables ([plugins](plugins.md)) | Whatever its code does | **Not constrained** — graphlore cannot see inside it; a plugin is asked to check `api.offline()` |
| HTTP transports | Inbound only (the server listens) | Unchanged |
| OAuth on HTTP (`GRAPHLORE_AUTH_ISSUER`, the `remote` extra) | At the first token: the provider's metadata (RFC 8414 / OpenID discovery) and its signing keys (JWKS), then the keys again when they change (cached an hour) | Refused at start-up: the server exits with the reason |

What graphlore enforces is its own side: it refuses the calls above and sets the
Hugging Face offline flags for itself and its children. What a custom backend
or a plugin does beyond that is its own. For a guarantee, pair the switch with
a network policy (an egress firewall, a container without a route out). The
boot banner on stderr prints `egress=offline` or `egress=on-demand`.

## The native engine

`engine/` in this repository is graphlore's own extractor, written in Rust and
shipped as a separate package, `graphlore-engine`, whose wheels carry the
tree-sitter grammars for Python, JavaScript, TypeScript/TSX, Go, Java, Kotlin,
Scala, C#, Rust, Swift, C, C++, Ruby and PHP. It builds the graph: graphify,
the CLI that built it before, was removed as an extractor in 0.9.0, and a
graph it wrote is no longer read. A native graph
has a node per file, per definition (with its `start..end` span, `kind` and
`qualname`), property, module-level constant and Markdown / reStructuredText
heading (Sphinx `.txt` sources included), with a `documents` edge from a heading
to the definition a name of code under it means; containment; and the imports (with when each runs), calls, bases and
type references it resolves from the source, each `EXTRACTED` or, when found
by name alone, `INFERRED`. It also has shared state: variables, fields and
constants, and environment variables, files, tables, events and cache keys,
linked by `reads` / `writes` to the definitions that touch them
([native-engine.md](native-engine.md#shared-state-and-resources)). Its communities are its own (Leiden on edges weighted
by kind, confidence and directory, see
[native-engine.md](native-engine.md#communities)) and stay put across
rebuilds, so names saved for them stay attached; every build says so.

It is a dependency of graphlore, prebuilt for Linux (glibc and musl, x86-64
and ARM), macOS and Windows, so `pip install graphlore` installs it; no Rust
toolchain is needed. (The `engine` extra is kept, empty, so `graphlore[engine]`
still installs.)

From a checkout, with a Rust toolchain:

```bash
pip install maturin
maturin build -m engine/Cargo.toml --release --out dist-engine
pip install dist-engine/*.whl
```

`graphlore_build`'s `update` parses only the files that
changed since the last native build (a facts cache in
`graphlore-out/cache/graphlore-native.bin`) and resolves again only the files
whose resolution read something that changed (`graphlore-resolved.bin` beside
it); the graph is the one a full build writes, and the nodes of deleted files
go, `cluster_only` detects the communities of the graph
on disk again, `code_only` skips the document headings, and every build writes
`graph.html` beside graph.json unless `viz=False` or `GRAPHLORE_VIZ=0` (its
analysis is most of a large build's time: on nginx 20 of 30 seconds). The build runs in a child process bounded by
`GRAPHLORE_TIMEOUT`.

How far its name resolution goes is written down rule by rule:
[resolution-rules.md](resolution-rules.md) lists each language's rules with
whether the engine follows them (3,189 of 3,598 cases hold),
[open-cases.md](open-cases.md) the ones that do not, and
[native-engine.md](native-engine.md) what it extracts, how its edges are
checked against the compilers, and the roadmap.

## Environment variables

| Variable | Default | Description |
|---|---|---|
| `GRAPHLORE_PROJECT_DIR` | `.` | Project root to extract the graph from |
| `GRAPHLORE_PROJECT_FROM_CLIENT` | off | `1`: the project is not the working directory but the client's: its first workspace root (MCP `roots/list`, asked on the first tool call), else the directory `graphlore_project` is given; until then every other tool answers `code: project_unknown`. Ignored when `GRAPHLORE_PROJECT_DIR` is set. The [plugin](#plugins-for-other-clients) of a client that starts the server in the plugin's own directory sets it |
| `GRAPHLORE_OUT_DIR` | `graphlore-out` | Output folder name |
| `GRAPHLORE_GRAPHS` | _(unset)_ | Other projects' graphs read with this one, `name=DIR` pairs separated by commas; their files are read from `DIR` ([graphs built apart](workspace.md#graphs-built-apart-graphlore_graphs)) |
| `GRAPHLORE_ENGINE` | `auto` | What `graphlore_build` extracts with: `auto` and `native` both mean graphlore's native engine (the `graphlore-engine` package; an error when it is not installed). `graphify` was removed in 0.9.0 and is an error that says so, as is another value. See [The native engine](#the-native-engine) |
| `GRAPHLORE_TIMEOUT` | `600` | Native build timeout (seconds) |
| `GRAPHLORE_COMMUNITY_RESOLUTION` | unset | Leiden's resolution for the communities a build or `cluster_only=True` detects, `0.1` to `10`: above 1 more and smaller ones, below 1 fewer and larger ones. Unset keeps the one the previous graph was detected with (written in its header), else `1`; a value outside the range builds nothing. Needs graphlore-engine 0.5.87 ([Communities](concepts.md#communities)) |
| `GRAPHLORE_VENDOR` | unset | `1` also reads a Go module's `vendor/` directory (one with `vendor/modules.txt` beside a `go.mod`), which a build leaves out: copies of other projects' code, often more than the project's own. The build reply names the directories left out and how many source files they hold; without them, imports of vendored packages are external modules |
| `GRAPHLORE_RESTRICT_PATHS` | `0` | Confine `graphlore_build`'s `path` to the project dir (auto-on for HTTP) |
| `GRAPHLORE_TRANSPORT` | `stdio` | `stdio` \| `streamable-http` \| `sse` |
| `GRAPHLORE_HOST` | `127.0.0.1` | Bind host for HTTP transports |
| `GRAPHLORE_PORT` | `8000` | Bind port for HTTP transports |
| `GRAPHLORE_API_KEY` | _(unset)_ | Require `Authorization: Bearer <key>` on HTTP transports |
| `GRAPHLORE_REQUIRE_AUTH` | _(unset; `1` in the Docker image)_ | Refuse to start an HTTP transport on a non-loopback host with neither `GRAPHLORE_API_KEY` nor OAuth |
| `GRAPHLORE_AUTH_ISSUER` | _(unset)_ | OAuth on HTTP transports: the provider's issuer URL ([OAuth for remote clients](#oauth-for-remote-clients)) |
| `GRAPHLORE_AUTH_RESOURCE_URL` | _(unset)_ | OAuth: this server's public URL, which a token's `aud` must be |
| `GRAPHLORE_AUTH_SCOPES` | _(unset)_ | OAuth: scopes every token must carry, comma-separated |
| `GRAPHLORE_STATELESS_HTTP` | off | `1`: streamable HTTP with no session, each request answered on its own (no roots, no sampling). See [Transport](#transport-stdio-default-optional-http) |
| `GRAPHLORE_JSON_RESPONSE` | off | `1`: streamable HTTP answers with a JSON body instead of an SSE stream |
| `GRAPHLORE_ALLOWED_HOSTS` | _(unset)_ | DNS-rebinding `Host` allowlist for HTTP (comma-separated, `:*` port wildcards; `*` disables). Unset = SDK default: loopback-only when bound to loopback |
| `GRAPHLORE_TOOLSET` | `lean` | `lean` (12 core exploration tools) \| `full` (all 35) \| `locate` (minimal locate-first surface; falls back to `lean` when the configured backend is unavailable). See [Which toolset](#which-toolset) |
| `GRAPHLORE_TOKENIZER` | _(heuristic)_ | `tiktoken` → exact token counts (needs the `[tiktoken]` extra); else chars/3.5 estimate |
| `GRAPHLORE_PLUGINS` | _(none)_ | The [plugins](plugins.md) to load: installed ones by name (entry point group `graphlore.plugins`), `all`, or `name=package.module:register`; comma-separated. Unset, empty or `off` loads none. Read at start-up; `graphlore plugins` says what each adds or why it did not load |
| `GRAPHLORE_SEMANTIC_BACKEND` | _(auto)_ | Search backend of `graphlore_locate` and the duplication scan: unset / `auto` / `builtin` → the built-in index; or `module.path:Factory` implementing `search`/`find_related` (its module is checked at boot, the factory at the first call) |
| `GRAPHLORE_EMBED_MODEL` | `minishlab/potion-code-16M-v2` | The built-in index's dense tier (`[embed]` extra): a Hugging Face model id, a local model directory, or `off` for BM25 only |
| `GRAPHLORE_EMBED_LOAD_TIMEOUT` | `20` | Seconds a search call waits for the embedding model to load (on first use, its download) before it answers with BM25 alone and says so; the load goes on in the background and a later call uses the model. `0` never waits |
| `GRAPHLORE_CACHE_DIR` | `$XDG_CACHE_HOME/graphlore` (`~/.cache/graphlore`) | Where the built-in index keeps chunk vectors between runs, `graphlore hook` its index of the graph's names, and `graphlore_package_apis` and graph.html's packages each source file's package uses by the hash of its bytes (one file per project; never inside the project); `off` keeps them in memory only |
| `GRAPHLORE_HOOKS` | on | `0`: `graphlore hook` (the Claude Code plugin's hooks, `graphlore setup claude-code --with-hooks`) says nothing. A graph.json over 256 MiB is not read by a hook (its notes need the name index built from it). See [Claude Code](clients.md#claude-code) |
| `GRAPHLORE_SEARCH_KERNEL` | _(auto)_ | `python` forces the built-in index's reference kernel and store even when the native engine's are installed (the kernel from graphlore-engine 0.5.80, the store from 0.5.86) |
| `GRAPHLORE_SCIP` | `auto` | SCIP index files to check the graph against ([concepts](concepts.md#a-compilers-answer-scip-indexes)): `auto` reads `index.scip` at the project root or in the output directory and every `graphlore-out/scip/*.scip` (what `graphlore scip --run` writes), `off` none, or a comma-separated list of paths inside the project (one per Go module: [Go and C#](concepts.md#go-and-c)) |
| `GRAPHLORE_SCIP_TIMEOUT` | `1800` | Seconds `graphlore scip --run` lets one indexer run before it stops it |
| `GRAPHLORE_FORGE_TOKEN` | _(unset)_ | `graphlore review --post`: the token that writes the comment (on GitLab, one with the `api` scope; elsewhere `GITHUB_TOKEN` / `GITEA_TOKEN` stand in). Read from the environment only, never printed ([Posting the report](review.md#posting-the-report---post)) |
| `GRAPHLORE_FORGE_API` | _(unset)_ | `graphlore review --post` on a CI that does not say: the forge's API root (`https`) |
| `GRAPHLORE_FORGE_REPO` | _(unset)_ | `graphlore review --post`: the repository (`owner/name`, or GitLab's project id or path) |
| `GRAPHLORE_FORGE_PR` | _(unset)_ | `graphlore review --post`: the pull request's number, or the merge request's iid |
| `GRAPHLORE_VIZ` | on | `0`: no `graph.html` after a build, `cluster_only` or `graphlore_prune` (`graphlore_build(viz=False)` for one build); `graphlore_set_labels(regenerate=True)` still writes the page it is asked to |
| `GRAPHLORE_WATCH` | `0` | Filesystem watcher: auto re-sync on structural changes (`[watch]` extra) |
| `GRAPHLORE_WATCH_DEBOUNCE` | `2.0` | Watcher debounce window (seconds) |
| `GRAPHLORE_OFFLINE` | `0` | Refuse every path graphlore knows reaches the network (see [What reaches the network](#what-reaches-the-network-and-when)) |
| `GRAPHLORE_GC_PAUSE` | on | `0`: leave Python's cyclic garbage collector alone during a tool call. By default it is paused for the call, then one collection runs and what the call kept (its caches) is frozen, which the collector does not walk again: the first calls on a large graph take 20 to 40% less time |
| `GRAPHLORE_STRUCTURED` | `1` | `0` → plain-text tool results, without `structuredContent` / `isError` |

> The pre-rename `GRAPHIFY_*` spellings, and a `graphify-out/` /
> `.graphify_labels.json` a pre-0.9.0 graphify wrote, are no longer read: the
> settings are `GRAPHLORE_*`, the output is `graphlore-out/` and
> `.graphlore_labels.json`. Build the graph again with `graphlore_build`.
