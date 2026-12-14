# Changelog

All notable changes to this project are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/), and this project adheres to
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added
- **graphlore asked about itself: `benchmarks/dogfood.py`.** It runs this
  checkout's graphlore, with the engine built from its own `engine/` (it
  refuses the PyPI wheel, which carries the same version number until a
  release), on this repository: it builds the graph, then asks questions whose
  answers the repository states (the module layering, where a definition span
  is found, what reaches `_resolve_in_project`, which tests exercise
  `_frame_repo_text`, who calls `_load_graph`, a question about the
  incremental resolver), checks each answer and prints its time and tokens.
  `.graphlore-layers.json` writes AGENTS.md's module order down as layer
  rules, so `graphlore_layers` and `graphlore report` check it on this
  repository: 97 imports, no violation. AGENTS.md now says to use graphlore's
  tools on graphlore and to treat a wrong, empty or slow answer as a finding.
- **`graphlore_build` takes `as_json`**, like the other tools: the build's
  report, a re-clustering and every refusal come back as one JSON object.
- **Plugins: third-party code that adds to graphlore** (`docs/plugins.md`). A
  plugin is a `register(api)` function, found by an entry point of the
  `graphlore.plugins` group or named as `name=package.module:register`, and
  loaded only when `GRAPHLORE_PLUGINS` names it (`all` for every installed
  one; unset, nothing loads). Through `api` (`server.PluginAPI`, plugin API 1)
  it adds MCP tools named `<plugin>_...`, which go through graphlore's own
  registration (structuredContent, isError, `project_unknown`) and meet the
  same rules as graphlore's tools, now held in one place (`plugin.check_tool`);
  prompts; resources under `graphlore://plugin/<plugin>/`; a section of
  `graphlore report`, escaped like repository text, whose findings join the
  register as `plugin:<name>:<kind>`; a section of `graphlore review`; and
  edges, which join the resolved edges every node tool walks at read time,
  each with `resolved_by: "plugin:<name>"`, and are never written to
  graph.json. A plugin is loaded whole or not at all: one that breaks a rule
  or raises is named on stderr with the reason and the server starts without
  it. Every toolset keeps a plugin's tools, the server's instructions name
  them, and the boot line names the plugins loaded. `graphlore plugins` lists
  the installed plugins, the enabled ones and what each adds, or why it did
  not load. `examples/plugin-markers` is a complete one: TODO / FIXME comments
  as a tool and a report section, and the dependencies a `graphlore: uses`
  comment declares as edges.
- **`graphlore check`: the repository's quality gate for CI.** It reads the
  whole repository the way `graphlore report` does, with every row of each
  kind of its register (import cycles, layer rules, unreferenced code,
  identical bodies, shared state, …), and exits 1 on a finding of a kind
  `--fail-on` names (default `high`; kinds, severities, `all`, `none`). With
  `.graphlore-baseline.json` (`--update-baseline` writes it) only a finding the
  baseline does not hold fails, so a codebase with old cycles can still stop a
  new one; a finding is keyed by what it is, never by a line, so moving code
  keeps it the same finding, and the file is the same bytes for the same
  findings. A kind named by name that the project gives no way to check (no
  `.graphlore-layers.json`, a history too short) is exit 2, never a silent
  pass. Formats: text, JSON, SARIF 2.1.0 (GitHub code scanning) and GitLab's
  Code Quality report (the merge request widget, no token). `docs/check.md`.
- **`graphlore review --post`: one comment on GitHub, Gitea, Forgejo or
  GitLab**, found again by `<!-- graphlore-review -->` and updated on each
  push. Where to post is read from the CI's own variables (`GITHUB_API_URL`,
  which Gitea's and Forgejo's runners set too; GitLab's `CI_API_V4_URL`,
  `CI_MERGE_REQUEST_IID`), or from `GRAPHLORE_FORGE_API`, `_REPO`, `_PR` on
  another CI. The token comes from the environment only
  (`GRAPHLORE_FORGE_TOKEN`, else `GITHUB_TOKEN` / `GITEA_TOKEN`; on GitLab a
  token with the `api` scope, since the job token cannot write notes) and is
  never printed; the API root must be `https`. A line of a GitLab note that
  starts with `/` is escaped, so nothing the review quotes runs as a quick
  action. A comment that cannot be written (a fork's read-only token) is a
  warning and never changes the exit code; `GRAPHLORE_OFFLINE=1` refuses it.
- **`graphlore review --fail-on unreferenced`**: a definition the change
  writes that nothing refers to fails the gate, and the report lists it under
  "New definitions nothing refers to".
- **`graphlore scip`: the SCIP indexer of each build unit, and `--run` to make
  the index.** It finds the units by their build files (Python at the root,
  each `tsconfig.json` or `package.json`, each `go.mod`, Cargo, Maven, Gradle,
  sbt, `.sln` / `.csproj`, `compile_commands.json`) and prints each one's
  indexer, the exact command, whether it is on `PATH` and whether its index is
  there. `--run` runs the installed ones (an argv list, no shell, a time limit
  of `GRAPHLORE_SCIP_TIMEOUT` seconds) and writes `graphlore-out/scip/<unit>.scip`,
  keeping the last good index when one fails. Kotlin, PHP, Ruby and Swift get
  the reason there is no simple path. It runs the project's build, so it is a
  command and never a tool, and `GRAPHLORE_OFFLINE=1` refuses `--run`.
- **The Action takes `scip`, `check`, `check-fail-on` and `baseline`**, and
  gives `check-exit-code` and `sarif` (for `github/codeql-action/upload-sarif`).
  Its comment is now written by `graphlore review --post`, so the same Action
  runs on Gitea and Forgejo runners.
- **`examples/ci/gitlab-ci.yml` and `examples/ci/gitea-workflow.yml`**: a
  review note and a Code Quality report on GitLab, the Action on Gitea and
  Forgejo.
- **Concurrency context in every language the engine reads** (native engine
  0.5.87): Python, Kotlin, Scala, Swift, Ruby, JavaScript / TypeScript and
  PHP join Go, Java, C#, Rust, C and C++. Threads, tasks and locks written as
  library calls handed a closure (`threading.Thread(target=f)`, `with lock:`,
  `thread { … }`, `lock.withLock { … }`, `Future { … }`, `synchronized { … }`,
  `queue.async { … }`, `Task { … }`, `defer { lock.unlock() }`,
  `Thread.new { … }`, `m.synchronize { … }`, `$runtime->run(fn)`) give
  `spawns` edges and `concurrent` / `locked` keys, and their synchronizing
  types `sync`; a Swift actor's property is `sync: actor`. An asyncio, trio
  or anyio task and a Swoole coroutine are a new context, `coroutine`, which
  `graphlore_race_candidates` does not count as another thread
  (`cooperative`); JavaScript and PHP threads share no memory, so their state
  is never a candidate (`shared_nothing`), and the reply says so. Kotlin and
  Scala `volatile` counts as Java's does. On okhttp, puma and Alamofire, 20,
  55 and 19 candidates; `languages_not_read` is now empty for every language
  the engine parses.
- **Concurrency context on shared state, in Go, Java, C# and Rust (native
  engine 0.5.87, graph schema 8).** The engine reads off the syntax where code
  runs on another goroutine, thread or task (`go func(){…}()`, `go worker()`,
  `new Thread(…)`, an executor's `submit` / `execute`, `CompletableFuture.runAsync`,
  `Task.Run`, `Task.Factory.StartNew`, `Parallel.*`, `ThreadPool.QueueUserWorkItem`,
  `thread::spawn`, `tokio::spawn`, `spawn_blocking`, a scope's `s.spawn`), where
  a lock is held (`mu.Lock()` … `mu.Unlock()` or to the block's end after
  `defer`, `synchronized`, `lock`, `l.lock()` … `l.unlock()` with
  try/finally, `[MethodImpl(MethodImplOptions.Synchronized)]`, a Rust guard
  from `.lock()` / `.write()` / `.read()` to its block's end or `drop`) and
  what is unsafe code (C# and Rust). A `reads` / `writes` edge says so in extra
  keys, only when set: `concurrent` (`goroutine` / `thread` / `task`) when a
  site runs in a spawned closure, `locked` when every site holds a lock (the
  lockset of Eraser, as one boolean), `unsafe` when a site is unsafe code,
  `fresh` when every site writes through a local that holds an object made
  in its function and handed nowhere yet (`h := new(Host); h.Port = 1`). A
  function handed to a spawn, or called in a spawned closure, gets a
  `spawns` edge beside the call
  (`context` = what runs it; community detection does not read it, and
  `graphlore_impact(relations="calls")` walks it). A state node declared with
  a type that synchronizes itself says so in `sync` (`mutex`, `atomic`,
  `channel`, `concurrent`, `once`, `thread_local`, `volatile`), and Java's
  `@GuardedBy("x")` in `guarded_by`. Edges and nodes of code with none of this
  are written byte for byte as before. `engine.SUPPORTED_SCHEMAS` reads 8.
- **`graphlore_race_candidates`**, the 34th tool (in `full`, not `lean`):
  the state of those four languages that is written somewhere, touched from
  another thread (a site in a spawned closure, or a definition that a spawned
  function or a web handler reaches within 4 calls) and not always under a
  lock, with no synchronizing type and no `@GuardedBy`, strongest first. Each
  row gives its writers and readers with `file:line`, which sites are
  concurrent and unlocked, how each was reached (`via`: the entry, what spawns
  it, the hops) and why it ranks where it does; `left_out` counts what was
  skipped and why (`all_locked`, `sync:<kind>`, `guarded_by`, a `volatile`
  state only stored to, a Rust state with no unsafe write, a field touched
  by one definition alone that never runs beside itself: `one_toucher`, one
  written only through fresh objects: `fresh_writes`). Leads to confirm
  with `go test -race`, ThreadSanitizer or by reading, not races found. A graph
  built before schema 8 is answered with `code: rebuild`. `languages_not_read`
  names the languages whose state the graph holds and the tool cannot judge;
  on a graph with none it reads, the reply says it could give no candidate
  and that this is no evidence of no race, rather than "no candidates".
- **`graphlore_impact(relations="dataflow")`: where a written value goes.**
  The walk follows only a definition's writes to the variables, fields,
  files or tables it writes, the code that reads them, what that code
  writes, and on (`direction="dependencies"`: where what it reads came from);
  no caller, other writer or containment comes in between. On resty,
  `WeightedRoundRobin.Feedback` gives 7 rows where `shared_state=True` gave
  16. The reply's header says "take data from" / "give data to", and
  `dataflow_note` says what the walk does not follow (objects of one type
  share a field's node; values passed through parameters, return values and
  locals). Every row of a `reads` / `writes` / `written_by` step, with any
  `relations`, now carries `access` (the edge's context: `assign`,
  `augmented`, `mutate`, `read`, …) and the engine's `concurrent`, `locked`,
  `unsafe` and `fresh` when set.
- **Concurrency context in C and C++ too** (native engine 0.5.87): a
  function handed to `pthread_create`, `thrd_create`, `CreateThread`,
  `_beginthreadex`, `std::thread` / `std::jthread` (called, declared or
  made with `new`) or `std::async` is a `spawns` edge, a lambda there a
  spawned closure; a lock is held between a call whose name ends in `lock`
  and the call that lets the same lock go in the same block
  (`pthread_mutex_lock(&m)` … `pthread_mutex_unlock(&m)`, `ngx_shmtx_lock`,
  `m.lock()` … `m.unlock()`), after an `if` that leaves when the lock, or a
  trylock, fails, and to the block's end after a C++ guard
  (`std::lock_guard`, `std::unique_lock`, `std::scoped_lock`, `MutexLock`).
  `pthread_mutex_t`, `std::mutex`, `std::atomic<…>`, `_Atomic`,
  `ngx_atomic_t`, `thread_local` / `__thread` and `once_flag` give a state
  node its `sync`, and clang's `GUARDED_BY(mu)` its `guarded_by`.
  `graphlore_race_candidates` reads C and C++, and counts `volatile` as
  synchronization only in Java and C#. On nginx: the thread pool's spawn,
  772 locked state edges, 51 candidates; leveldb 44 `guarded_by`; cpr 21
  spawns (`docs/engine-rules.md`, section 66).
- C++: `T x(f);` in a function body, where `f` names a function of the file
  and no type, is a variable of type `T` built with `f`, not the function
  declaration the grammar reads: `std::thread t(worker);` (conformance case
  `cpp/declaration-with-a-function-argument-is-a-variable`).
- **Lua's definitions are in the graph** (native engine 0.5.87; the first
  of the languages to come: Lua and Elixir, then by enterprise use
  Objective-C, Dart, Groovy, VB.NET, F#, Apex, PowerShell, Bash,
  Terraform/HCL, T-SQL, R and COBOL, each read first for its definitions,
  then its imports, then its calls). A `.lua`
  file's functions are nodes with their spans and containment: `function
  f()`, `local function f()`, `local f = function()`, and `function M.f()` /
  `function M:f()` as methods of `M`, named `f` (`M:f` is `M.f` with an
  implicit `self`). The spans are `spans.py`'s, and a test holds them equal.
  Its calls are not read yet; it is no longer counted in `not_read`
  ([docs/engine-rules.md](docs/engine-rules.md#s74)).
- **Elixir's definitions are in the graph** (native engine 0.5.87; the
  second of the four languages, its first phase). An `.ex` or `.exs` file's
  modules and functions are nodes with their spans and containment:
  `defmodule`, `defprotocol`, `defimpl P, for: T` (the module `P.T`), and
  `def`, `defp`, `defmacro`, `defmacrop`, `defguard`, `defguardp`,
  `defdelegate`, each clause its own node, `defp` private. Every Elixir
  definition is a macro call, which no rule read before, in `spans.py`
  either: the same rule is now in both, and a test holds them equal. A
  function's region takes in the `@doc`, `@spec` and `@impl` above it. Its
  calls are not read yet (its `alias` and `import` since the second phase,
  below); it is no longer counted in `not_read`
  ([docs/engine-rules.md](docs/engine-rules.md#s76)).
- **Lua's `require` is an import** (native engine 0.5.87, the second phase).
  `require("a.b")`, `require "a.b"` and `require [[a.b]]` import the file
  `a/b.lua` or `a/b/init.lua`, looked for from the project's root, then as a
  path ending so (Neovim's `lua/`, `src/`); a name the project holds no file
  for is an external package under its first segment (`socket.http` is
  `socket`). `local m = require("m")` binds `m` to the module, `local f =
  require("m").f` its field; a `require` written in a function runs
  `deferred`; a `require` of a computed name is no import.
  `graphlore_package_apis` reads Lua files too (a first segment that is a
  `.lua` file's name or a directory above one is the project's own)
  ([docs/engine-rules.md](docs/engine-rules.md#s75)).
- **Lua's calls are read** (native engine 0.5.87, the third phase, its rules
  read out of the Lua 5.4 manual and its parser by the rule sweep: 87 cases
  in `benchmarks/conformance.py`). A call carries its whole path (`M.f()`,
  `m:f()`, `M["f"]()`), so `m:run()` on a required module reaches that
  module's `M.run`, never another module's `run`: a table a file binds
  (`local M = {}`) is a `module` node with its functions as methods, and
  `return M` is what `require` gives. Locals follow Lua's block scopes: a
  `local function` is a name from its declaration to the end of its block,
  a `local f = function` only past its statement, and a local hides a
  global of its name; a `for`'s variables are names of its body. A
  function handed to a call is an `indirect_call`, one held in a table or
  returned a `references`; `_G.f` is the global and `require("m").f()` the
  module's. Metatables are followed: `setmetatable(t, T)` gives `t` the
  methods of `T` (and of what `T`'s `__index` chains to), so `obj:m()` on an
  object a class's `new` made reaches that class's `m`; an operator is a
  call of its metamethod (`a + b`, `a > b` as `b < a`) and calling a table
  its `__call`, each only where the operand's type is known. `dofile` and
  `package.loaded[…] = M` are not followed yet
  ([docs/engine-rules.md](docs/engine-rules.md#s77)).
- **Objective-C's messages are calls** (native engine 0.5.87, the third
  phase). `[cart total]` calls Cart's `total` and `[Cart shared]` its class
  method, found in the class, its categories and `@implementation`, its
  protocols and its superclass; a class message no class method answers
  names nothing. `@property` declares its accessors, so `cart.level = 2`
  calls `setLevel:` and `cart.on` the `getter=isOn` it names; a bare name in
  an instance method finds the class's instance variables (`_level` too)
  before a file's functions. `@42`, `@[…]` and `@{…}` call their class's
  factory, and `cart[0]` / `cart[key]` the subscript methods. 91 of the 106
  rules read from clang's Objective-C semantic analysis hold; the 15 open
  ones (an `id` receiver, protocols as a namespace of their own, `@selector`)
  are listed in `docs/open-cases.md`
  ([docs/engine-rules.md](docs/engine-rules.md#s82)).
- **Objective-C's `#import` and `@import` are imports** (native engine
  0.5.87, the second phase). A header is found as C finds one, then as
  Xcode does: `#import "Item.h"` by the end of its path, `<Fw/X.h>` of the
  project's own framework (a directory named `Fw`) is its `X.h` wherever
  the sources keep it. Any other framework is an external package named
  after it: `<UIKit/UIKit.h>` and `@import UIKit.UIView;` are both `UIKit`.
  `@import Pay;` is the project's umbrella header `Pay/Pay.h` when it has
  one. `graphlore_package_apis` reads Objective-C files too
  ([docs/engine-rules.md](docs/engine-rules.md#s81)).
- **Objective-C's definitions are in the graph** (native engine 0.5.87; the
  first of the languages ordered by enterprise use, in its first phase). A
  `.m` file, and a `.h` that writes `@interface` or `@protocol`, is read as
  Objective-C: `@interface` and `@implementation` are the class, a category
  (`@interface Cart (Totals)`) or extension (`@interface Cart ()`) adds to it
  with no node of its own, `@protocol` is an interface, and a method is named
  by its selector (`Cart.priceOf:withTax:`), `+` a class method, the doc
  comment above it its region. Forward declarations, properties and
  instance variables are no definitions. A line that is only a macro
  (`NS_ASSUME_NONNULL_BEGIN`) is blanked before parsing. The spans are
  `spans.py`'s, the same on all 343 files of AFNetworking and SDWebImage.
  Imports and messages come next; `.mm` stays in `not_read`. The facts
  cache format is 50 ([docs/engine-rules.md](docs/engine-rules.md#s80)).
- **Elixir's calls are read** (native engine 0.5.87, the third phase; 93 of
  the sweep's 101 cases hold). A function is its module, its name and its
  arity: `Shelf.get()` after `alias Store.Shelf` is `Store.Shelf.get/0`,
  `x |> dup()` is `dup/1`, `f(a, b \\ 1)` is both `f/1` and `f/2`. A local
  call is the module's own function, else one an `import` in force brings
  in (`only:` and `except:` read with their arities, the latest import of a
  module deciding, a `_`-prefixed name only when listed); a `defp` only from
  its own module. A capture `&Mod.f/1` is a `references` edge, `%Mod{}` and
  `@derive` reference the module, `defdelegate … to:` calls its target,
  `~x"…"` calls `sigil_x/2`, `defimpl` and `@behaviour` are `implements`.
  Nothing is guessed by name: a variable called (`f.(x)`), a field read and
  an external module name nothing. The facts cache format is 49 (an
  import's `only:` / `except:`)
  ([docs/engine-rules.md](docs/engine-rules.md#s79)).
- **Elixir's rules, read by the rule sweep**: 101 cases in
  `benchmarks/conformance.py`, each compiled by `elixirc`, from every section
  of the Elixir v1.18.4 guides, `Kernel` and `Kernel.SpecialForms`
  (`python benchmarks/rule_inventory.py --lang elixir --sections` reads none
  as `not read`); 32 rules the engine does not follow are listed with their
  reason ([docs/resolution-rules.md](docs/resolution-rules.md),
  [docs/open-cases.md](docs/open-cases.md)).
- **Elixir's `alias`, `import`, `require` and `use` are imports** (native
  engine 0.5.87, the second phase). Each names a module by its full name,
  and the import edge goes to the module that `defmodule` defines, whatever
  file holds it: `alias MyApp.Accounts`, `alias MyApp.{Repo, Mailer}`,
  `alias __MODULE__.Helpers`, `import MyApp.Util, only: [twice: 1]` (an edge
  to `twice` itself). The first segment is expanded as the compiler expands
  it: `alias MyApp.Accounts` then `alias Accounts.User` is
  `MyApp.Accounts.User`, and a module nested in the one around names its
  own. A module the project does not define is an external package under
  its first segment (`use GenServer`, `import Ecto.Query` is `Ecto`); one
  under a name the project's modules share (`MyApp.Gone`) is no package.
  An alias written in a function is compiled with its module and runs
  `module-level`. `graphlore_package_apis` reads Elixir files too (a first
  segment one of the project's modules has is its own)
  ([docs/engine-rules.md](docs/engine-rules.md#s78)).
- **A merge driver for a committed graph, and graphs built apart read as
  one.** `graphlore git-hooks install --merge-driver` registers `graphlore
  merge-driver` (in the clone's `.git/config`, and a marked block of
  `.gitattributes` naming `graphlore-out/graph.json` and `graph.html`): a
  merge where both sides rebuilt keeps this side, and the `post-merge` hook
  builds the merged tree's own graph, since a union of two graphs is one no
  build writes ([docs/concepts.md](docs/concepts.md#keeping-the-graph-fresh)).
  `GRAPHLORE_GRAPHS=name=DIR,...`, a setting of the server, reads other
  projects' graphs with the project's: their nodes and files lead with the
  name and their source is read from their own folder, confined there; an
  external package the graphs share is one node, and an import of a package
  another graph declares is joined to that package's node (`via_external`).
  `graphlore_overview` lists the graphs and what was joined. Nothing else is
  resolved across them: a workspace built as one still is
  ([docs/workspace.md](docs/workspace.md#graphs-built-apart-graphlore_graphs)).
- **`graphlore prs` and the `graphlore_prs` tool: the open pull requests
  on the graph** ([docs/review.md](docs/review.md#the-open-pull-requests-graphlore-prs);
  34 tools, `full` only). The open PRs of the repository on GitHub, read
  through the `gh` CLI, with their checks and review decision, each one's
  changed files looked up on the graph built here: the definitions in them,
  their communities, and the files that depend on them within two hops.
  The queue is sorted by the columns it names (ready, checks, review,
  dependent files, files), never a score, and no model ranks it;
  `--conflicts` adds the pairs of PRs that change the same file or reach the
  same files, `prs N` shows one PR in full. Titles and branch names are
  framed as repository text. It is the PR's files on the built graph, not
  its diff (`graphlore review` remains the review of a checked-out range).
  It is GitHub only, needs the network (a row in the network table; refused
  under `GRAPHLORE_OFFLINE`), and says so when `gh` is missing or fails; in a
  workspace each repository is asked in turn.
- **A `Dockerfile` for the HTTP transport** ([docs/configuration.md](docs/configuration.md#docker)).
  It serves one project, mounted read-only at `/project` with
  `graphlore-out/` writable over it, on `0.0.0.0:8000` as an unprivileged
  user; graphlore comes from the checkout with the `remote` extra and the
  engine as its wheel, so no Rust enters the image. A new setting,
  `GRAPHLORE_REQUIRE_AUTH`, which the image sets, stops the server at boot
  when it would serve a non-loopback host with neither `GRAPHLORE_API_KEY`
  nor OAuth; without it that case still only warns. CI builds the image and
  checks both refusals; no image is published.
- **`graphlore setup` knows OpenCode, Kilo Code, Factory Droid and Hermes
  Agent** (15 clients). OpenCode's entry is its own shape (`mcp.servers`, a
  `local` server whose `command` is one list, `environment`), Kilo Code's
  the same under `mcp` with `enabled`, Droid's the common `mcpServers` in
  `.factory/mcp.json`. Hermes keeps its servers in YAML, which graphlore
  does not edit: `setup hermes` prints the block and `hermes mcp add`, and
  `--write` refuses. Each format was read from the client's documentation
  at a named commit ([docs/clients.md](docs/clients.md)); Kiro, Trae, Amp,
  Antigravity, CodeBuddy, Devin CLI, Pi and Aider are listed there as not
  written, with why.
- **`graphlore_fetch` of a document heading returns its section.** A
  Markdown or reStructuredText heading came back as its one heading line;
  it is now the section it opens, its subsections included, to the line
  before the next heading of the same or a shallower level (the
  `end_line` the build records), marked `kind: "section"`. In a Markdown
  file edited since the build the section is found again in the file as it
  is now: the heading at the graph's line, or the one of the same text
  nearest to it, with a `#` inside a fenced block, front matter and a rule
  under a list item read as no heading; `span_mismatch` says when neither
  is there. The rule is the engine's, and a test holds the two equal.
- **The graph from a shell: `graphlore build`, `def`, `callers`,
  `callees`, `chain`, `importers`, `tests`, `outline`, `query`, `path`,
  `explain`** (`lookup.py`, [docs/cli.md](docs/cli.md)). A script, a CI job
  or an agent with no MCP client can ask the graph one question and get one
  `file:line` per line on stdout, notes on stderr, `--json` for one JSON
  document, and exit codes to branch on: 0 an answer, 1 no graph, 3 a name
  several definitions share (candidates on stderr, `--first` to take the
  tools' pick), 4 no such node (with the closest names). Each command calls
  the tool functions, so its answer is theirs. `graphlore build` is
  `graphlore_build`, recording the build's working tree as the tool does,
  which a hand-written hook running the engine did not.
- **`graphlore git-hooks install`: the graph rebuilt after every commit,
  branch switch, merge and rebase** (`githooks.py`,
  [concepts](docs/concepts.md#keeping-the-graph-fresh)). It writes a marked
  block into `post-commit`, `post-checkout`, `post-merge` and `post-rewrite`,
  after what each already holds, that starts `graphlore build --update` in
  the background: a branch switch rebuilds and a file checkout does not, a
  rebase rebuilds once at its end, a linked worktree is left alone, one build
  runs at a time and a commit made during one is built after it.
  `GRAPHLORE_SKIP_HOOK=1` skips them, `status` says what is installed and
  whether its interpreter still exists, `uninstall` leaves each file as it
  was. In a workspace every repository gets them. It replaces the
  post-commit script `docs/concepts.md` asked to paste by hand.
- **`graphlore export graphml|cypher|mermaid|wiki|obsidian`: the graph in
  formats other tools read.** GraphML for Gephi, yEd, Cytoscape and
  networkx; `MERGE` statements for Neo4j (`cypher-shell -f`; graphlore
  pushes nothing); `architecture.md`, Mermaid flowcharts of the communities,
  the dependency edges between them and each community's most connected
  nodes; a folder of Markdown pages joined by relative links; the same pages
  as an Obsidian vault. Every format is deterministic, takes `--scope`,
  names communities as the tools do, says what it cut, and escapes
  repository text so a label never becomes markup or Cypher. A wiki or
  vault folder holding files no export wrote is refused unless `--force`.
- **`GRAPHLORE_COMMUNITY_RESOLUTION`: how fine the communities are.**
  Leiden's resolution, from 0.1 to 10 (1 by default): above 1 more and
  smaller communities, below 1 fewer and larger ones, for a build and for
  `cluster_only=True`. The graph keeps the value in its header and a build
  given none keeps the previous graph's, so an update writes what a full
  build does; the build reply names a resolution other than 1. Needs
  graphlore-engine 0.5.87, which takes `--resolution` on `build` and
  `cluster`, records it in `graph.communities.resolution` and the community
  report, and counts it in the input that decides whether the previous
  communities are kept. Graphify's `--exclude-hubs` is not added:
  `graphlore_god_nodes`' `scope` (`!path`) and its `pagerank` and
  `betweenness` rankings cover leaving a utility hub out of the ranking.
- **What the manifests declare is in the graph, beside what the code
  imports.** Engine 0.5.87 (graph schema 8) reads `pyproject.toml` (PEP 621,
  optional dependencies, dependency groups, build requirements, Poetry),
  `package.json`, `Cargo.toml`, `go.mod`, `pom.xml`, `*.csproj`, `Gemfile`,
  `*.gemspec`, `composer.json` and `build.gradle(.kts)`: each is a package
  node (`type: "package"`, its ecosystem, the manifest as its file), with a
  `depends_on` edge to each dependency it declares (its line, and a
  `context` of `runtime`, `dev`, `optional`, `peer`, `build` or `indirect`)
  and an `includes` edge to each file of its language under it. A declared
  package is the same node an import of it makes (`PyYAML` is `yaml`,
  `serde-json` is `serde_json`, by a table with its source), and a
  dependency on a package of the project itself goes to that package. What
  cannot be read without running anything (a `setup.py`, a version catalog's
  `libs.x`, a Maven `${property}`) is counted in the build report's
  `manifests.not_read`, never guessed. `graphlore_package_apis` gives each
  package `declared` (manifest, line, context; `[]` when a manifest of the
  importing file's language was read and names it nowhere) and the reply
  `declared_never_imported`; `graphlore report` lists **packages imported
  and declared in no manifest** and **dependencies no code imports**, both
  low, with what neither can see (a plugin loaded by name, a command-line
  tool, a type stub, an import that comes through another dependency). Both
  are said only for Python, JavaScript/TypeScript, Rust and Go, whose
  manifests name a package by what its imports write; a Maven, NuGet,
  Composer or gem name is never called unused. Neither relation is a
  dependency of the code (`_NON_DEPENDENCY_RELATIONS`: cycles, impact,
  layers and surprises do not walk it), the analysis scope leaves package
  nodes out with the external ones, and community detection does not weigh
  them: a package node joins the community of its files, a declared package
  nothing imports the one of its manifest, and every other node stays where
  it was (on this repository, clustered from nothing with and without them:
  the same partition).
- **Svelte and Astro components are read, and a component is a definition
  with the components its template uses.** Engine 0.5.87 reads a `.svelte`
  or `.astro` file as a `.vue` one has been read since 0.12.0: as
  JavaScript or TypeScript through its scripts (`<script>` blocks,
  `lang="ts"` / `"tsx"`, Astro's front matter), every other byte blanked so
  lines and columns stay the file's own; before, they were counted in
  `not_read`. One rule reads all three (`component.rs`, which replaces
  0.12.0's Vue reader): a `<script>` inside a Vue `<template>` block is
  markup (nested `<template>` tags counted), one in an HTML comment or a
  style sheet none, and a JSON or template `type` is no script. The
  component is a definition
  named after its file (`user-card.vue` is `UserCard`, `+page.svelte` is
  `Page`) spanning it, and the default export of its module, and a component
  its template uses (`<UserCard>`, Vue's `<user-card>`, `<Forms.Input>`) is
  a `calls` edge from it (`context: template`) when the script imports that
  name. `graphlore_package_apis`, the review tools, search and the span
  engine read them too; `spans.py` blanks them the same way, and a test
  holds its spans equal to the engine's. Not read: expressions in the
  template, a component registered without an import, and aliases defined
  only in a bundler's configuration (`vite.config.js`, Vue CLI's `@`,
  SvelteKit's `$lib`).
- **Comments that state a reason, and the decision records code cites.**
  Engine 0.5.87 reads every comment, in all 14 languages, for a marker
  written as is after its opener: `NOTE:`, `WHY:`, `HACK:`, `IMPORTANT:`,
  `RATIONALE:`, `TODO:`, `FIXME:` (`TODO(name):` too). Each is a node
  (`type: "rationale"`, its `marker`, its lines, the first 80 characters as
  its label and the whole note in `text` when cut), going on over the
  comment lines right under it, with a `rationale_for` edge to the
  definition it is written above, else the innermost one that holds it,
  else its file. What looks like a secret (`password=`, `token:` values, an
  AWS, GitHub, Slack or OpenAI key, a private key header, a JWT, a long hex
  or base64 run) is `[redacted]` in both. `ADR-12`, `ADR 0012` or `RFC 42`
  in a comment or a Python docstring is a `cites` edge from that definition
  to the one document of the project that is the record (a file named
  `adr-…` / `rfc-…`, or under an `adr/`, `decisions/` or `rfcs/` directory,
  whose name starts with the number, or whose first heading names it); a
  record no document is, or several are, names nothing and is counted in
  the build report's `rationale`. `graphlore_node_details` lists a
  definition's notes (framed as repository text) under `rationale` and its
  records under `cites`. Neither relation is a dependency: a note joins the
  community of what it is about, and cycles, impact, layers and the rankings
  do not walk them. On axum, gin and log4brains: 7, 1 and 40 notes, each on
  the definition it is written for.
- **The tables a project's `.sql` files define are in the graph, and the
  code's SQL reaches them.** Engine 0.5.87 reads `.sql` files (counted as
  not read before): a table or view a `CREATE` makes is a resource node
  (`resource` / `kind` `table` or `view`) at that statement, with its
  columns and every statement that creates, alters, indexes or drops it;
  migrations apply in path order (`ADD COLUMN`, `DROP COLUMN`, `RENAME
  COLUMN`, a table created again). A foreign key is a `references` edge, a
  view's tables `reads` edges. A table a string of SQL or an ORM model in
  code names (`"INSERT INTO users …"`) is that node, by its last part, so
  `graphlore_impact` of a table lists the code that reads and writes it and
  the tables whose keys reference it, even when one function alone touches
  it. A name two schemas define joins no code and is counted. It is a
  statement scanner, not a grammar: the tree-sitter SQL grammar loses a
  MySQL dump's foreign keys and a T-SQL table, and the scanner reads MySQL,
  Postgres, SQLite and T-SQL DDL. `graphlore_node_details` of a table lists
  its columns and statements, `graphlore_fetch` gives its `CREATE`, and an
  edited `.sql` file makes the graph stale. Not read: a schema written in
  code (ORM migration classes, `schema.rb`, Prisma), `CREATE TABLE … AS
  SELECT`'s columns, procedure and trigger bodies. On realworld-axum-sqlx:
  5 tables, 31 columns, and 46 reads and writes from its handlers.

### Changed
- **`graphlore_neighbors` says where each neighbor is.** A row carries the
  neighbor's `file` and `line` when it has a place in the source, so the next
  step can open it without another lookup (`graphlore_explain`'s connections
  too, which share the rows). Found by `benchmarks/dogfood.py`: on graphlore
  itself a caller came back as a bare label.
- **The README's video, recorded again with 0.13.0 and native engine 0.5.86**,
  and a second one beside it, of code being written: omp 19.5.1 with the
  plugin adds order cancellation to the sample application in three turns
  (what exists and what a cancellation touches, the change with its tests,
  the updated graph followed from the new button to the table;
  `docs/demo/graphlore-omp.mp4`). `docs/demo/session.py --client omp` reads
  omp's `--mode json` transcript, one step per tool command omp runs in its
  shell tool, and its docstring now holds the system prompt the sessions were
  run with; `player.html` takes the client's prompt, install command, captions
  and marked words from the session, shows an answer's `code` as a terminal
  does and gives a turn's tool calls at most twelve seconds; `render.mjs
  --session` renders either session, each with its own views of graph.html.
- **The README is over a third shorter, and shows both recorded sessions.**
  Under the Claude Code animation it now plays the omp one too ("While code is being
  written": `docs/demo/graphlore-omp.gif`, 3.7 MB, which `render.mjs` writes
  smaller and at half the frame rate; both GIFs go through `gifsicle` when it
  is installed, which halves them: the Claude Code one is 2.4 MB where it was
  4.7). The install commands are one table, the questions to ask one table
  with the tool behind each answer, the benchmark one table, and the
  documentation links one table by group, with `llms.txt` named for a language
  model. What it no longer holds is in the pages it links to: the new
  `docs/faq.md` has every question in full (the README keeps ten, in a few
  lines each), `docs/configuration.md` has "Installing" (the extras, `uvx`,
  the config block written by hand, the commands for an older Claude Code) and
  `docs/tools.md` has "The graph in a browser" (what graph.html holds). The
  website's landing page links to the full list of questions.
- **The architecture picture says what the engine does in a tool call**, not
  only in a build: its search, span and graph kernels are called in process
  (`engine.py`'s line and the arrow to `graphlore-engine`). It names omp among
  the clients, and the audit report beside the review a terminal or a CI job
  runs.
- **The SCIP indexes `graphlore scip --run` writes are read with no setting**:
  `GRAPHLORE_SCIP=auto` reads every `graphlore-out/scip/*.scip` beside
  `index.scip`, each by its own root, so a repository of several Go modules or
  languages needs no list.
- **`graphlore_validate` says when no SCIP index was read** and the graph holds
  a language an indexer covers (`scip_hint`: `graphlore scip`), and the
  precision line when one was; `graphlore_freshness` names `graphlore scip
  --run` for an index older than the code, and the report's "no compiler
  index" line names `graphlore scip`.
- **graphify is gone from the package's metadata**: the plugin manifests'
  keyword is `code-graph`, `pyproject.toml` no longer links graphify's
  repository, `graph.html` leaves the engine blank for a graph.json another
  tool wrote instead of naming graphify, and `docs/configuration.md` describes
  graphlore beside any other code-graph MCP server.
- **`docs/comparison.md` read again from each project's own pages
  (2026-12-12)**: codebase-memory-mcp's language count, GitNexus's
  pull-request review offer and graphify's two licences, and graphlore's own
  row with `check`, `--post` and `scip`.
- **A method called on a new object, or on its own** (native engine 0.5.87).
  A `calls` edge to a method says `receiver: "new"` when the object was made
  just before it (`Builder().parse(s)`, a chain on one, a fresh local, what a
  callable that gives back only new objects makes) and `receiver: "self"` for
  a call on the caller's own object. `graphlore_race_candidates` leaves out a
  field touched only by methods of its class that are only ever called so
  (`confined` in `left_out`). A nested class's constructor (`Outer.Inner()`)
  now makes a fresh local, and a Kotlin scope function's closure (`x?.let {
  … }`) no longer ends one. okhttp's candidates go from 20 to 18.
- **Kotlin: a name written alone as an argument is a value** (native engine
  0.5.87): `append(host)` beside `fun host(h)` reads the property and is no
  `indirect_call` (a function value is `::host`), and a named argument's label
  (`HttpUrl(scheme = s)`) is no value. 189 wrong edges go on okhttp.
- **A call inside a spawned closure, inside a closure run under its callee's
  lock** is `locked` on its `calls` edge, not on the `spawns` edge beside it
  (Alamofire: 3 edges).
- **A lock held by the caller, or by the function a closure is handed to**
  (native engine 0.5.87). A `calls` edge is `locked` when every site holds
  a lock (never a function handed to a spawn), and `graphlore_race_candidates`
  counts a definition every caller of which holds one as locked
  (`caller_locked` in `left_out` and on a site). A function that calls a
  closure it takes inside its own lock (`func write(_ c:) { lock.around {
  c(&value) } }`, `@mutex.synchronize { yield }`) makes the accesses in a
  closure handed to it `locked`. Alamofire's candidates go from 19 to 8,
  puma's from 55 to 51; no edge changes.
- **`fresh` writes in Python, Kotlin, Scala, Swift, JavaScript / TypeScript
  and PHP** (native engine 0.5.87), read from the syntax: `new T(…)`, a
  literal, and in Python, Kotlin and Swift a call `T(…)` of a class of the
  same file or of a name in CapWords (`x = Box(); x.n = 1`). A local used
  inside a closure written after its declaration is no longer fresh, in
  every language (Go, Java and C# included): the closure can run after the
  object has been handed on. Ruby is not read: `b.n = 1` is a method call
  there. No edge changes, only the `fresh` key.
- **A lock let go on a path that leaves is still held after it**, in every
  language the engine reads for concurrency: `if err != nil { mu.Unlock();
  return err }` no longer ends the locked range for the statements that
  follow (a release in an `if`'s condition still does). On resty, 6 edges
  more are `locked`, each read against the source; RestSharp, retrofit and
  ripgrep unchanged.
- **A data-flow walk stops at a field most of the project shares.**
  `graphlore_impact(relations="dataflow")` lists a field or variable that
  more than 50 definitions read (toward the writers: write) but does not walk
  past it, and names each in `not_walked_past` with its count and in a line
  under the rows. On nginx, `ngx_str_t.len` (487 readers) and
  `ngx_str_t.data` (580) made every walk from a parser reach most of the
  project at its second hop: `ngx_http_json_insert_path` gave 613 rows at two
  hops, now 21 at three, all of them the JSON module's own data. More than 50
  is past the 99th percentile of readers per state node on ten repositories
  in six languages. Walked from such a field, the walk goes on as before.

### Fixed
- **`graphlore_impact(relations="code")` walks `spawns`**, as `"calls"`
  already did: a function handed to a thread is called there, yet the
  wider preset left it out.
- **`graphlore_impact` and the viewer's impact view no longer walk a
  manifest's package edges** (`depends_on`, `includes`) unless `relations`
  names them: a package that declares a dependency or holds a file is not
  its dependent, yet the walk went from a changed function up to its file's
  package and out to everything else that package holds. `graphlore review`
  and `graphlore_prs` skip them for the same reason.
- **`graphlore_package_apis` and `graphlore_routes` count a file the native
  engine reads as read**, with or without the `[treesitter]` extra: their
  `not_read` asked only whether a tree-sitter grammar parses it, so without
  the extra a Kotlin, Lua, Elixir, Objective-C or Vue file whose packages the
  engine had read was still listed as having no extractor.
- **A build `GRAPHLORE_RESTRICT_PATHS` refuses is an error over MCP.** The
  refusal of a path outside the project came back as plain text, without
  `isError`.
- **graph.html's packages, and `graphlore_package_apis`, no longer read every
  file again in each new process.** Each source file's package uses are kept
  by the hash of its bytes in one file per project under
  `GRAPHLORE_CACHE_DIR` (`~/.cache/graphlore/apis/`, never in the project;
  `off` keeps them in memory only, as before), read only with the reader they
  were written by (graphlore's `apis.py`, the engine's library, the Python
  version). A build's page, `graphlore report` or the next session's server
  parses only the files that changed: on this repository (8,600 nodes, 250
  files) the packages section took 8.8 to 12 s on every new process and now
  takes 0.24 s, or 1.6 s after its largest file changed. Files the engine
  reads no language from (Markdown, configuration) are not handed to it any
  more: it parsed each as a document to find no package in it (0.9 s here).
  Answers are unchanged.
- **The native engine reads a Rust file of large `impl` blocks in linear
  time.** Every tuple-struct pattern (`Step::Def(…)`) walked the whole tree
  to find the enum or struct it names, and every node asked tree-sitter for
  its previous siblings, which walks down from the root again, to read its
  `#[cfg(feature …)]` attributes: `engine/src/resolve/mod.rs` (20,000 lines,
  one `impl` of 15,000) took 6.4 s to read, the longest file of a build and
  of the packages section. The first enum or struct of each name is now found
  once per tree, in the order the walk met them, and the attributes are read
  only in a source that names a `feature`: 1.2 s, and a full build of this
  repository takes 4.8 s instead of 8.7. Same facts on 2,209 Rust files (this
  repository and the crates under `~/.cargo/registry`) and the same graph.json
  byte for byte. It reaches users with the next release of graphlore-engine.
- **The report's "A compiler-grade index (SCIP) … was read as well" line
  listed nothing**: it read the counts one level too high in
  `graphlore_validate`'s `resolved_edges`; it now names what was confirmed,
  added and contradicted.
- **Go, Rust, C#, Swift: writing a member of a field that holds its object by
  value now writes the field too** (native engine 0.5.87), as `.` does in C:
  `o.St.N = 1` with a Go `St Inner`, a Rust owned `st: Inner`, a C# `struct`
  or a Swift `struct` property also writes `St`, and the variable at the root.
  A pointer, reference, slice, map or class-typed member is not written
  (`o.Ptr.N = 1` writes `N` only), nor any member in Java, Kotlin, Python,
  JavaScript, PHP or Ruby, where every object is held by reference. On
  ripgrep, 100 more `writes` edges: its builders' `config` and `opts`.
- **Kotlin: `o.st.n = 1` writes `n` of the type `st` holds** (native engine
  0.5.87). It wrote a member `n` of `o`'s own type; a chain with an index or a
  call in the middle (`o.xs[0].n = 1`) now writes nothing rather than a guess.
- **Python: a class attribute declared with a type alias has the aliased
  class's members** (native engine 0.5.87): `Alias = Inner`,
  `Alias: TypeAlias = Inner` and `type Alias = Inner`. The explicit form had
  kept `TypeAlias` as the attribute's type and the `type` statement none, so
  `o.st.n = 1` through such an attribute had no edge.
- **C, C++: a member read or written through a field declared with the typedef
  of an untagged struct or union now has its edge** (native engine 0.5.87).
  nginx's `r->headers_in.host`, `h2c->state.length -= size` and
  `f->u.stream.offset = 0` gave no `reads` / `writes` edge, so
  `graphlore_impact(relations="dataflow")`, `graphlore_node_details` and the
  shared-state tools could not see the request headers or the HTTP/2 and QUIC
  parser state: the walk took a C alias for no type, and with no tag the alias
  is the only definition that holds the members (ISO C 6.7.8). On nginx
  1,371 writes and 2,930 reads more, the unresolved count down from 14,155 to
  10,019; hiredis, cpr and leveldb unchanged, cJSON 2 reads more
  (`docs/engine-rules.md`, section 64).
- **C, C++: writing a member through `.` now also writes the member or
  variable it is stored in** (native engine 0.5.87). `r->path.data = p`
  gave a `writes` edge to `data` alone, so
  `graphlore_impact("path", relations="dataflow", direction="dependencies")`
  missed every function that set one of the request path's members. Each
  enclosing member is now written too, with `context: "member"`, up to the
  first `->`, `*`, subscript or call, past which the object is reached through
  a pointer (`r->uri->len = 0` still writes `len` alone). On nginx 946 writes
  more, hiredis 62, leveldb 43, cJSON 18, cpr 2 (`docs/engine-rules.md`,
  section 65).
- `benchmarks/polyglot.py` expected 33 tools; it expects 34 and now calls
  `graphlore_race_candidates` on every repository.
- `spans.py` took a C or C++ function-pointer variable (`static int
  (*hook)(int);`) for a function; it now asks the declarator nearest the
  name, as the native engine does, and the two give the same spans.
- `graphlore_build` refusing a path outside the project under
  `GRAPHLORE_RESTRICT_PATHS` now marks its result as an error (`isError`,
  `code: "restricted"`); the refusal was returned as a plain reply.

## [0.13.0] - 2026-12-12

Every tool was run on five large codebases (pandas, webpack, vscode,
elasticsearch, roslyn), a third audit set: what was slow or too large there is
faster and smaller, much of it moved into the native engine (the search index,
reading graph.json, PageRank, betweenness, dominators), and what crashed a
build there no longer does. The engine changes are native engine 0.5.86.
graphlore's pin stays `graphlore-engine>=0.5.83,<0.6`: with an older engine
every tool that 0.5.86 speeds up answers as before through its Python body.

### Added
- **A third set of audit repositories: five large codebases**
  (`benchmarks/polyglot.py --set 3`). One large, popular codebase for each of
  the five most used languages, none of them a framework or its sample
  application: pandas (Python), webpack (JavaScript), vscode (TypeScript),
  elasticsearch (Java) and roslyn (C#), pinned to a commit. A build and a run
  take hours, so a run without `--set` stays the 45 repositories; `--only`
  names one of them as well. Every tool answers on all five; the results are
  `benchmarks/results-polyglot-set3.json`, what they found
  `docs/benchmark-polyglot.md`, "The third set".
- **Measuring a build's memory a step at a time** (native engine). The
  report gives the address space after each phase (`address_mb`, beside the
  resident `memory_mb`) and how many files were read again (`reread`).
  `GRAPHLORE_TRACE_STATS=1` adds the heap in use after each phase and each
  part of the resolver's indexes, what the facts hold per kind and how often
  each field is set, and the resolver's tables and edges.
  `GRAPHLORE_STOP_AFTER=parse|reread|assemble|indexes` ends a build after that
  step with its report and no graph, the facts cache written first, so a
  repository too large to build is measured one step at a time.

### Changed
- **The search index is built in the native engine, in under half the
  time and with a third to 60% less memory**: the first `graphlore_locate` in a process
  builds it in 10.7 s on vscode (was 26.9), 10.8 s on roslyn (30.5) and
  16.3 s on elasticsearch (39.5), and it holds 755 MB on vscode (1,864),
  1,059 MB on roslyn (2,142), 1,309 MB on elasticsearch (2,091). Its 30
  measured queries take 2.7 s on vscode (5.3) and related code 0.18 s for
  20 seeds (1.23). The engine's `SearchStore` reads, cuts and counts the
  files in parallel and holds the postings in flat arrays; Python keeps
  every rule around it (the walk and its skips, the spans, the queries, the
  re-ranking and the logarithms), and the replies are the same: on nine
  repositories every query, related chunk and span answered as before, the
  scores to the bit and related code's to four places. Without the engine
  (or one older than 0.5.86), or under
  `GRAPHLORE_SEARCH_KERNEL=python`, the index is built in Python as before;
  a file name that is not UTF-8 sends it there too. `graphlore_duplication_scan`,
  which searches the index once per seed, gains as much: a first call takes
  16.3 s on vscode (35.9), a second 3.0 s (7.7).
- **First calls on a large graph take 20 to 40% less time**: the cyclic
  garbage collector is paused while a tool runs, then one collection runs
  and what the call kept is frozen (`gc.freeze()`), so later collections no
  longer walk the graph's millions of objects again and again. On vscode the
  first calls of the 16 audited tools take 132 s in all (was 228), the
  second 30 s (was 37); on roslyn 134 s (was 213), on elasticsearch 243 s
  (was 302), and the occasional full collection that made a third call
  slower (roslyn's `duplication_scan` 9.6 to 20.7 s) no longer comes. Memory is unchanged. A new graph or
  project hands the frozen objects back to the collector, and
  `GRAPHLORE_GC_PAUSE=0` leaves the collector alone.
- **A second `graphlore_duplication_scan` is shorter**: its identical-body
  groups and the sizes it seeds with are kept per scope while no file of the
  scope's definitions has changed (vscode 7.7 to 4.0 s, elasticsearch 15 to
  10 s); its searches still run on every call.
- **Second calls of the slow tools reuse what they built**: on vscode a
  second call of `graphlore_validate` takes under 0.1 s (was 4.0),
  `graphlore_bridges` 0.1 s at node level (was 8.0), `graphlore_unreferenced`
  0.3 s (was 9.2), `graphlore_duplication_scan` about 6 s (was 12.8); on
  elasticsearch `graphlore_cycles` 0.5 to 2.2 s (was 9.7). What the source
  says is still asked on every call: the import cycles are reused while each
  import's answer is the same, the bridges add their import edges per call,
  and an unreferenced-code result is reused only while no file it read (the
  text files of its mention count and the graph's own files) has changed.
- **The first calls of the review tools are shorter**: the native engine
  counts the mentions of `graphlore_unreferenced` in parallel
  (`graphlore_engine.count_mentions`, with Python's answers:
  `tests/fixtures/mention_golden.json`; 7.3 s to 1.3 s on vscode), the
  search kernel counts a file's terms (`SearchKernel.file_fields`), and an
  analysis scope and the project's definitions ask what a path says once per
  file. On vscode the first call of `graphlore_unreferenced` takes 18.8 s
  (was 23.8), `graphlore_same_names` 11.8 s (was 18.2),
  `graphlore_duplication_scan` 32.9 s (was 44.9), and `graphlore_locate`,
  the first call of a fresh process, 47 s (was 54). An engine from PyPI,
  without the two functions, counts in Python as before. The replies are the
  same (`docs/benchmark-polyglot.md`, "Slow tools: before and after").
- **The analysis tools build what is the same for every call once per
  graph**: each edge's ends and relation, the adjacencies, the cycles of a
  relation, the import edges between files, the call paths of shared state,
  the project's definitions. On vscode a second call of `graphlore_surprises`
  takes 1.0 s (was 16.6), `graphlore_cycles` 1.9 s (was 12.1),
  `graphlore_same_names` 5.4 s (was 12.1) and `graphlore_unreferenced` 9.1 s
  (was 28.1). What the source says (when an import runs, which file an
  import can mean) is still read on every call; a surprise is reused only
  while the source answers as it did.
- **The first call of a whole-graph tool reads each edge once**: the
  tables of edges, the adjacencies, a scope's edges and the project's
  definitions read an edge's ends and relation in one pass with the usual
  keys inlined (`graph._edge_rows`), and `graphlore_unreferenced` counts a
  name's mentions per file in C (`_count_mentions`, 22 s to 10 s on vscode).
  On vscode, in a fresh process, the first call of `graphlore_surprises`
  takes 18.8 s (was 23.8), `graphlore_unreferenced` 33.9 s (was 43.1),
  `graphlore_same_names` 12.2 s (was 14.2), `graphlore_cycles` 10.3 s (was
  12.1); the replies are the same.
- **A file's definition spans are read from the graph** when the native
  engine's graph names it and it has not changed since the build, instead of
  parsing it again. The engine marks the nodes that are no span (`"span":
  false`) and lists on the file's hub the spans it has no node for
  (`unlisted_spans`: a namespace, a Rust `mod`), so every language is read
  so; a Rust file with a `#[cfg(feature …)]` item is still parsed. Labels of
  shared names, the search index and every tool that reads a definition's
  lines no longer parse thousands of files on a large repository: on vscode
  17,275 of its 17,277 files are read from the graph, in 1.1 s where parsing
  them took 58 s, and the spans are the same, file by file, there and on the
  45 audit repositories. On roslyn 34 of 18,318 C# files (C# 14 extension
  blocks, primary constructors under attributes) now have the engine's spans,
  whose grammar reads them otherwise than tree-sitter-language-pack's. The graph must come from the installed engine's own
  version.
- **`graphlore_duplication_scan` reads the bodies' fingerprints from the
  graph** (native engine): a build writes them on each file's hub (`bodies`,
  the port of graphlore's own rule in `engine/src/bodies.rs`, held to
  `tests/fixtures/body_golden.json`), and a file changed since is read by the
  engine's `body_fingerprints`. Python files are still read with `ast`. The
  engine's grammars replace tree-sitter-language-pack's for this, whose
  JavaScript and C++ grammars are other versions: on vscode a compiled `.js`
  copy of a `.ts` function is now found as one group (8 groups more, none
  lost; the 45 audit repositories: 4 more on nestjs-realworld, the rest the
  same). graph.json grows 1.5 % on vscode and 0.8 % on roslyn; the facts
  cache is written again once (`cache::FORMAT` 46).
- **elasticsearch builds on a 15 GB machine** (native engine), the result
  of the memory entries below: 34,938 Java files, 5.1 million edges, in
  196 s at 9.0 GB with four resolve workers, where it ran out before
  resolution began. vscode and roslyn now build with four workers too, in
  133 s and 201 s at 5.5 and 5.3 GB (273 s at 11.4 GB and 340 s at 12.7 GB
  with three). The audit (`benchmarks/polyglot.py`) reads a graph's engine
  version from the head of the file, which it read whole.
- **A definition's seldom-set fields are kept apart** (native engine), as
  a use's and a local's are: 32 fields of a definition (its owner,
  receiver, type parameters and bounds, returned parts, type arguments and
  others) sit in a box most definitions do not have, and the cache keeps
  its bytes. With one resolve worker vscode's peak goes from 4.6 to 4.2 GB
  and roslyn's from 4.6 to 4.4 GB; the builds took 4-7% longer in that
  measurement (vscode 235 s against 219 s, roslyn 356 s against 347 s).
- **A local's seldom-set fields are kept apart** (native engine), as a
  use's are: ten fields of a local variable (a call's result, a tuple's
  parts, type arguments, a C++ type and others) sit in a box most locals do
  not have, and the cache keeps its bytes. With one resolve worker
  vscode's peak goes from 4.9 to 4.6 GB and roslyn's from 4.7 to 4.6 GB.
- **A use's seldom-set fields are kept apart** (native engine). Six fields
  of every use read from the source (the owner it was reached from, implicit
  receivers, a path's type arguments, delegates) are set on few of them; they
  now sit in a box that most uses do not have. The facts cache, its hashes
  and the Python API's facts keep their bytes. With one resolve worker
  vscode's peak goes from 5.6 to 4.9 GB and roslyn's from 5.3 to 4.7 GB,
  and both build about 8% faster.
- **A node's id is kept once** (native engine). It was copied into the
  node, the table of ids taken and every edge that named it; they now share
  one. With one resolve worker vscode's peak goes from 6.4 to 5.6 GB and
  roslyn's from 6.3 to 5.3 GB.
- **The graph's nodes stay typed until they are written** (native engine).
  A file, a heading and a definition were JSON objects, about 2.5 KB each;
  they are now typed and written with the same keys in the same order
  (external, resource and route nodes stay JSON). With one resolve worker
  vscode's peak goes from 7.4 to 6.4 GB and roslyn's from 7.1 to 6.3 GB,
  and assembling takes a third of the time.
- **The resolver keeps one array of edges** (native engine). Its edges were
  held three times over at its end: every file's, those kept one per
  (source, target, relation), and the typed edges handed to the write. They
  are now gathered into one array, kept one per (source, target, relation)
  in place, in the order they were found, and handed on as they are. The
  peak is unchanged (it is in resolution's main loop), but the memory after
  it is about 0.2 GB lower and vscode and roslyn build 5% faster with one
  resolve worker.
- **Containment edges stay typed until they are written** (native engine).
  The assembler's `contains`, `method`, `case_of` and `defines` edges were
  JSON objects, about 1 KB each; they are now typed, as the resolver's edges
  are, and written with the same keys in the same order. With one resolve
  worker vscode's peak goes from 8.4 to 7.4 GB and roslyn's from 7.8 to
  7.1 GB. A new test holds the bytes of a small graph, key order included.
- **The resolver's table of local names borrows them** (native engine). It
  kept two copies of every local's name and an entry per name for the
  shadowed ones, most of them emptied again; it now keeps, per definition,
  its locals sorted by name, borrowed from the facts, and a shadow list only
  for a name bound twice. A lookup no longer makes a string either.
- **A file's facts are kept at their size** (native engine). A vector of
  facts grows by doubling and was never cut back: 1.3 to 2.7 GB of a large
  build was room no fact used. Each file's facts are cut to their contents on
  the thread that read them. With one resolve worker vscode's peak goes from
  10.1 to 8.6 GB and roslyn's from 9.1 to 8.0 GB; the facts and the graph
  are the same.
- **A large build gives back what it frees** (native engine). glibc keeps
  what a thread freed in that thread's arena, of no use to the threads that
  come after: what the reading threads let go stayed resident to the end of
  the build, and so did the facts once they were let go. A file read again
  with the names other files define now replaces its first facts on the
  reading thread as it is read, not all of them at the end, and the build
  hands the free heap back to the system (`malloc_trim`) after reading,
  after resolution and once the facts are let go. With one resolve worker,
  roslyn's peak goes from 11.9 to 9.1 GB and vscode's from 10.6 to 10.1 GB;
  a process that asked for a build no longer holds its memory after it.
  The graph is the same, byte for byte.
- **A build's reply says how much memory it took.** The engine measured its
  resident and peak memory after every phase and no reply showed it: the
  reply has a `peak memory: N MB` line on Linux, and `verbose=True` the
  memory after each phase beside the time each took. A build the system
  killed with no word of its own (exit -9 or 137, the out-of-memory killer's)
  said only its exit code; it now says it most likely ran out of memory and
  that `GRAPHLORE_RESOLVE_THREADS=1` needs the least.
- **A full build holds a gigabyte less on a large repository** (native
  engine). The resolution cache for the next update was a copy of every
  edge's strings, made at the end of resolution and held until the build
  wrote it: 967 MB of vscode's 11.5 GB peak. The resolver now writes the
  cache itself, from its results as they are, before they are put together;
  the file has the same bytes. Its time is now part of `resolve.main`.
- **A build with several resolve workers builds one set of indexes fewer**
  (native engine). Each worker built the project's indexes again, and the
  set built before them sat idle: the calling thread is now a worker too,
  with that set (0.6 GB on vscode).
- **The resolve workers are no more than the memory left holds** (native
  engine). Their number was the cores, one per thousand files to resolve;
  each builds a set of indexes, and a large repository on a machine of many
  cores and little memory was killed. The engine now measures what its own
  set took and reads what the process can still take (`MemAvailable`, or a
  control group's limit, v2 or v1, less what the group holds besides the page
  cache, which the kernel reclaims first), keeps room for the rest of resolution and
  starts no more workers than fit, never fewer than one. The reply says when
  memory took the number down (`resolve_workers`, `resolve_workers_wanted`);
  `GRAPHLORE_RESOLVE_THREADS` still sets it outright. Linux only; elsewhere
  nothing changes.
- **`graphlore_validate` lists the vendored files up to `vendored_limit`**
  (50), with their count (`vendored_file_count`) and the directories holding
  them (`vendored_dirs`); `truncated` and a `hint` say when the list was cut.
  It was the one reply that listed every vendored file, and a bundled
  dependency tree made it 40 KB on webpack. `vendored_limit` set to the count
  lists them all.
- **graph.json is read by the native engine, a piece at a time** (native
  engine 0.5.86, `graphlore_engine.load_json`). Read whole as one string,
  a graph with a single character outside ASCII is held at four bytes a
  character before its first object is made: roslyn's 1.4 GB graph.json
  peaked at 8.2 GB, and the tool that loaded it took the container with it.
  The engine parses the file through a buffer into the same Python objects
  `json.loads` makes (checked on the 49 graphs of the audit sets), and a
  string met again (an id in every edge that names it, a relation, a path) is
  one object: roslyn's graph now peaks at 1.35 GB and stays at 1.28 GB
  (2.9 GB before), in 13 s (15 s); webpack's loads in 2.0 s (3.7 s). Without
  the engine, or on a file it cannot read, graph.json is read as before, with
  the same errors.

- **PageRank, betweenness and dominators run in the native engine**
  (native engine 0.5.86, `engine/src/algo.rs`). Each is a port of
  `algorithms.py` that keeps Python's order of operations, so the answers are
  the same to the bit: the same keys in the same order, and equal floats
  (held on 30 seeded random graphs). Betweenness counts its sources in
  parallel and adds them in order. `graphlore_god_nodes(rank="pagerank")`
  takes 1.7 s on webpack (6.9 s) and 7.9 s on vscode (29.6 s);
  `rank="betweenness"` 2.1 s (17.1 s) and 9.4 s (57.5 s); the dominators
  behind `graphlore_impact`'s chokepoints 3.5 s on vscode's whole graph
  (7.3 s). Bridges and cycles make one pass over the edges, which handing
  the graph to the engine costs again: they were ported, measured no faster,
  and stay in Python. Without the engine the Python bodies answer, as
  before. PageRank's convergence sum is
  now added left to right on both sides: Python 3.12's `sum` compensates, and
  could stop the walk a round apart from 3.11's.

- **The per-file caches hold every file of a large repository.** The
  spans, package APIs, routes and function bodies of each file were kept for
  4,096 files, first in first out: on vscode's 16,505 a tool that reads them
  all evicted the first before reaching the last, so every tool, and every
  call of one, parsed the repository again. The bound is now twice the files
  of the graph loaded last, or 4,096 if that is more. On vscode,
  `graphlore_package_apis` called a second time takes 10 s (108 s),
  `graphlore_duplication_scan` 126 s (409 s), `graphlore_unreferenced` 95 s
  (175 s), and `graphlore_same_names` after it 33 s (68 s). The process holds
  no more for it: 4.18 GB after three of those tools with either bound.

- **Four whole-graph tools are faster on a large repository, with the same
  answers** (checked byte for byte on vscode, webpack, pandas and eight of the
  45 audit repositories). On vscode, first call / second call:
  `graphlore_surprises` 34 / 28 s (46 / 42 s): its passes over the edges read
  each edge's ends and relation once, and each file's test check and each
  pair of top directories once; `graphlore_unreferenced` 162 / 45 s
  (202 / 116 s): the mention count of the project's text keeps its last
  answer and reads no file again until one is added, removed or changed
  (size and modification time), and each name's mentions outside a file are
  summed once, not per candidate; `graphlore_duplication_scan` 368 / 66 s
  (497 / 152 s): the definitions are indexed once, not twice, and the walk for
  a pair's distance stops once it has reached every candidate.
  `graphlore_package_apis` on webpack 35 / 3 s (55 / 30 s), and on vscode a
  second call 1.1 s (10 s): a file in the
  cache is looked up on the calling thread (on the reading threads each
  lookup's stat queued every thread on the interpreter's lock again), and a
  path is checked to be inside the project by its real path as a string, not
  by `pathlib`'s `resolve()` and `relative_to`, which were a third of the call.

### Fixed
- **`graphlore_package_apis` named every first-party package** (found on
  elasticsearch, the third set's Java codebase): its thousands of own
  packages made a reply asked for one row 318 KB. The list is now cut first
  when the reply does not fit, at least 50 named, and `first_party_left_out`
  counts the rest.
- **Routes registered in a class's method were not read** (native engine
  0.5.86 and the Python reader alike). Both readers skipped every call
  inside a class body, so an Express server wrapped in a class (vscode's
  in-process MCP server: `app.post('/mcp', …)` in `start()`) listed no
  route, and the audit reported its three as an idiom no reader knew. A
  method's body is now read as a function's; the class body outside its
  methods still is not, and a request through a field (`this.client.get(…)`)
  is still no route. Across the 45 audit repositories and vscode, those three
  are the only rows it adds.
- **Test code in four more .NET shapes was read as production code**
  (native engine 0.5.86 for communities). roslyn's second test projects
  (`CSharpTest2`), projects named `Test.*` (`Test.Next`, `Test.Utilities`),
  test utility projects (`CoreTestUtilities`, `Protocol.TestUtilities`) and
  one class's tests split in parts (`ParserTests_RealWorld.cs`): 144 of
  roslyn's files, and no file of the other 48 audit repositories.
- **Four replies and a resource grew without bound on a large repository.**
  The third audit set measured them: `graphlore_cycles` 140 KB on vscode with
  `max_cycles=5` (a cycle's `path` and `hops` were not cut, `self_loops` held
  every recursive function, and `kind="all"` showed up to five times
  `max_cycles` groups); `graphlore_skeleton` 61 KB for one class with
  `budget_tokens=60` (the first file is always shown, and its JSON form wraps
  each symbol in an object the token count did not see);
  `graphlore_duplication_scan` 44 KB (each identical-body group listed every
  copy); `graphlore_validate` 40 KB on webpack (below). Each now measures its
  reply in both forms and cuts until it fits about 30,000 characters (more
  when `max_cycles`, `budget_tokens` or `max_pairs` ask for more), and says
  what it cut: `cycles_left_out`, `self_loops_left_out`, `path_length` and
  `listed_per_cycle`; `symbols_left_out`; `definitions_left_out`; each with
  `truncated` and a `hint`. `graphlore://graph` read graph.json into one
  string whatever its size, and failed with a MemoryError on roslyn's 1.4 GB:
  past 16 MiB it answers with the file's path and size (`code: "too_large"`).
  `graphlore://community/{id}` lists the first 200 members and internal
  edges, each list with its count.
- **A hook read a large graph.json on every tool call it could not use.**
  `graphlore hook post` loaded the graph's name index before looking at the
  call; it now decides from the call first (a git command that moves HEAD, an
  edit of a source file), and a hook does not read a graph.json over 256 MiB
  unless its index is already cached.
- **Two locals that name each other crashed the whole build** (native
  engine 0.5.86). `let a = b; let b = a;` and then `for (const x of a)`:
  following an alias to the collection it names called itself with the
  other name, and back, until the resolving thread's stack ran out, and the
  segfault took the build with it, so no graph was written. Five lines did it
  in Python, JavaScript, TypeScript, Go, Rust, Ruby, Swift and Java; webpack's
  sources did it on a real repository. The alias step now goes through the
  set of locals being typed, as typing a local does: the second time round it
  stops, and the result is marked cut so that it is not kept. An alias that
  ends somewhere (`const ys = xs; for (const x of ys)`) is followed as
  before. Found by the third set of `benchmarks/polyglot.py` (below).
- **A call whose argument is a long chain of one operator took exponential
  time** (native engine 0.5.86). `G(x + x + … + x)`: to say what kind of
  value the argument is (a string, a number), each operand was read again
  for every question asked of it, so a chain of n operands was read 3^n
  times. Eighteen operands in a six-line C# file took 286 seconds, and roslyn
  did not finish in an hour. Each operand is now read once: the same file
  takes 59 ms, and the answers are the same.
- **A long expression crashed the build, and took quadratic time before it
  did** (native engine 0.5.86). `a + b + … + z` is one node per link, nested
  as deep as the chain is long. The reference reader asked each node for
  its parent (which tree-sitter finds by walking down from the root), for the
  nearest block and the nearest C# `checked` among all its ancestors, for the
  function around it (C++), and for what the whole chain below it is (C#'s
  operator uses), and C/C++ copied each left operand's text: 8,000 terms took
  24 s in C# and 16 s in C++. Each answer is now carried down the walk or
  kept for the file, and the same file takes 0.2 s and 0.1 s. Deeper, the
  recursion down the chain overflowed a reading thread's 2 MiB stack from
  about 3,000 terms, and the crash ended the whole build with no graph
  written: files are now read on threads with a 64 MiB stack (only what is
  used is memory), and 50,000 terms read in a second. The answers are the
  same (the 47 audit graphs byte for byte).

## [0.12.0] - 2026-12-12

graphlore beside six other code-graph tools on the same 15 repositories, and
the two gaps that comparison showed in graphlore, closed. The engine changes
are native engine 0.5.85. graphlore's pin stays `graphlore-engine>=0.5.83,<0.6`,
so an install takes 0.5.85 once it is published, with no release of its own;
until then a graph holds no `.vue` file and zustand's casted functions stay
constants.

### Added
- **Vue single-file components are read** (native engine 0.5.85). A `.vue`
  file is its `<script>` blocks, in the language their `lang` names
  (JavaScript, TypeScript or TSX), read at the file's own lines with the
  template and styles blanked: its functions, methods, imports and calls are
  in the graph, `./Alert.vue` imports resolve, and its HTTP requests link to
  the server's handlers. graphlore's own readers (spans, routes, import
  checks, review) parse it the same way. The template's expressions
  (`@click="load"`) are not read.
- **A request URL held in a local `const`** (native engine 0.5.85;
  `const path = '/books'; axios.get(path)`) is followed in JavaScript and TypeScript, so the request
  reaches its handler. A `let`, or a parameter of the same name, is not
  followed.
- `benchmarks/competitors/`: graphlore beside six other code-graph tools on
  the same 15 repositories: indexing time and memory, what each tries to
  reach with no network, call-graph accuracy against SCIP, front-end to
  back-end links and "who calls X?". The results are a page of the docs and
  the website, `docs/benchmark-competitors.md`, linked from the README's
  benchmark section, `docs/benchmark.md` and `docs/comparison.md`.

### Fixed
- **A function under parentheses or a cast is a function**
  (`export const make = ((n) => n + 1) as Make`, `… satisfies T`): it was
  read as a constant, so calls to it had no `calls` edge. On zustand the call
  graph's F1 against scip-typescript goes from 0.790 to 0.964 (native engine
  0.5.85, and the same rule in `spans.py`).
- The website's structured data (JSON-LD) escapes every `<`, so an FAQ answer
  that names `<script>` is never read as a tag.

## [0.11.0] - 2026-12-08

What a real-world run found: every tool on a Python service of 158 files, each
answer checked against the source, and then that engine compared edge by edge
with the published one on the 45 audit repositories. The engine changes are
native engine 0.5.84; graphlore keeps reading 0.5.83 until that one is
published.

### Added
- **graph.html is optional.** `graphlore_build(viz=False)` builds without
  it, and `GRAPHLORE_VIZ=0` turns it off for every build, `cluster_only` run
  and `graphlore_prune` (on by default, as before). The reply says the page
  was not written, and whether the graph.html there shows an earlier build;
  `graphlore_set_labels(regenerate=True)` still writes the page it is asked
  to. On nginx the page's analysis is 20 of a full build's 30 seconds.
- **`graphlore report`: the whole repository as one audit document**
  (`audit_report.py`, [docs/report.md](docs/report.md)). Where `graphlore
  review` reports on a commit range, this reads the codebase: a summary
  (files, definitions, languages, communities, routes), a **risk register**
  of what the graph's tools found (runtime import cycles, layer violations,
  state shared with no call path, cut points, call and deferred cycles,
  identical bodies, unreferenced definitions, same-named symbols, routes
  nothing in the graph requests), then each part in full: architecture,
  cycles, layer rules, hidden coupling, single points of connection, the API
  and package inventory, unreferenced and duplicated code. `--format html`
  (the default, `graphlore-out/report.html`) is one self-contained page with
  no script, a Content Security Policy that allows no request and a print
  style sheet, so the browser's print gives the PDF; `markdown` and `json`
  go to stdout or `--output`. `--top`, `--scope`, `--title`, `--no-build`.
  Each finding is an observation: a count, its first evidence (`file:line`)
  and the tool that gives it again. Its place in the register comes from a
  fixed table by kind, which the report prints; nothing is scored and no
  model is asked. "None found" is said only of what was looked for: with no
  `.graphlore-layers.json`, a history too short to show what changes
  together, or a graph with no client of any route, the kind is listed as
  not checked, with why. The report ends with what a code graph does not
  cover (security, infrastructure, delivery, whether the tests pass, runtime
  behaviour, licences, people), so it is not taken for a full technical
  review. Deterministic: nothing in it is the time it was made. The JSON
  (`schema: 1`) is the contract for what is written on top of it. No new
  dependency, no new tool: the MCP surface stays at 33.
- **The architecture as a picture** (`docs/architecture.svg`, in the README
  and `docs/internals.md`): who calls graphlore, the modules of the Python
  package, the native engine's steps and what a build reads and writes. A
  test holds that it names every module and the tool counts.
- **`graphlore_routes` reads Starlette's route table.** `Route("/v1/search",
  search, methods=["POST"])` in a file that imports `starlette` is a route to
  its endpoint, under the prefix of each `Mount("/api", routes=[…])` it is
  written in. With no `methods` a function answers `GET` and an endpoint class
  `ANY`, as Starlette's own `Route` decides; a path that is not a string
  literal is no route. A service whose nine routes are such a table had none
  listed. The source reader (`routes.py`) and the engine's (`http/python.rs`)
  hold the same rule.
- **`graphlore_freshness` reports `in_graph_changes`**: the uncommitted files
  the graph was built from and that are unchanged since (see Fixed).
- **A Python `Protocol`'s methods lead to the classes that have its shape**
  (native engine 0.5.84). A call through a parameter typed with a Protocol
  ended at the Protocol's `...` body, and the classes that answer it had no
  caller. A class that does not derive from the Protocol and has every member
  it declares, each method taking the Protocol's parameters by name and in
  order, now gets a `dispatches_to` edge from each of the Protocol's methods
  (`context: protocol`, `INFERRED`: PEP 544's structural match, with the whole
  shape as the evidence). A class with some of the members gets none.
  Communities do not read these edges.
- **`graphlore_package_apis` tells the standard library from the
  dependencies.** In a Python project the eight packages most files use were
  `typing`, `os`, `re` and five more of their kind, before any dependency a
  version upgrade is about. A package the language ships with is now listed
  after the others and marked `stdlib: true` (`stdlib_packages` counts them):
  the running Python's standard modules, Node's builtins, a Go import path
  with no dot in its first element, `std` / `core` / `alloc`, the C and C++
  standard headers, `java.*`, `kotlin.*`, the Scala library, the Swift
  toolchain's modules. C#, Ruby and PHP are not marked: there the name does
  not tell the framework's from a package's.
- **A build says what it did not read and what its numbers count.** Tracked
  source files and documents under a hidden path (`.github/…`) were skipped
  without a word: `hidden_skipped` names them. `not_read` counts more
  languages the engine has no grammar for (shell, PowerShell, SQL, Groovy,
  Elm, Nim, Solidity). The `unresolved` count is explained where it is
  printed (calls and type names no definition of the project answers, mostly
  a library's), and `id_collisions`, which read as collisions left in the
  graph while `graphlore_overview` counted none, is `ids_suffixed`: the ids
  that got a suffix to stay unique.
- **`graphlore setup omp`**: [omp](https://omp.sh/) (oh-my-pi) is a client
  `setup` knows. It writes `.omp/mcp.json` in the project (`--user`:
  `~/.omp/agent/mcp.json`), key `mcpServers`, with
  `"GRAPHLORE_PROJECT_DIR": "."`, since omp starts a stdio server in the
  project directory: the file travels with the repository and names no
  absolute path. It prints omp's own `/mcp add graphlore --scope project --
  <command>`, typed inside a session, and `--with-agents-md` writes the guide
  to `AGENTS.md`, which omp reads. The repository installs in omp as a plugin
  as it is (`omp plugin marketplace add yasinyaman/graphlore`, then `omp
  plugin install graphlore@graphlore`): omp reads the Agent Plugins manifest
  Codex and Copilot CLI read. Both ways were run in omp 19.4.9, down to a
  session that builds a graph and reads it; `docs/clients.md` has what omp
  does with tool names, descriptions, prompts and instructions, and what it
  does not run (the plugin's command hooks).

### Changed
- **graph.html costs a build less.** On nginx (15,020 nodes, 100,182 edges)
  the page's analysis took most of a build: a full build is 30 s where it
  was 37 s, and an update that finds nothing changed 3 s where it was 17 s.
  An update whose engine parsed and removed no file
  (`incremental.parsed` / `removed` = 0) keeps the analysis of the build
  before it when the graph's bytes, the history's HEAD and the SCIP files
  are the same too, and asks only its freshness again (`_VIZ_BUILT`,
  `_viz_inputs`). `graphlore_surprises` names only the shared state it lists
  (`_shared_state(named=)`: an ambiguous name is qualified by reading its
  file, and listing 10 rows on nginx asked for 4,365 names); the
  identical-bodies scan reads each file once and asks a node's type once
  (8.4 s to 4.5 s on nginx). Every answer is the same, byte for byte.
- **The first line of every tool description is a whole sentence**, at most
  100 characters. omp lists a tool to its model by that line alone, and the
  lines of `graphlore_explain` and `graphlore_set_labels` broke off in the
  middle of one. A test holds it.
- **`graphlore_impact` no longer lists what only imports the file.** For a
  function, the walk went up to its file and then to every file importing
  that file: 13 of 27 rows for one command handler were importers of its
  module that never name it. With no `relations`, an import edge into what
  holds the start node (its file, its class) is not walked; those importers
  are counted in `holder_importers_skipped`, and `relations="all"` or
  `graphlore_impact` on the holder lists them.
- **An override is neither a cycle nor a surprise.** A `dispatches_to` edge
  from a method to its override is derived from the class's base and points
  from the declaration. `graphlore_cycles` listed every test subclass that
  calls `super()` as a loop of two: such a pair is dropped and counted in
  `overrides_calling_base`. `graphlore_surprises` ranked a base's method "using"
  a test's override first, as production code depending on a test: these
  edges are not scored (`diagnostics.skipped.derived_dispatch`).
- **`graphlore_locate` seeds the code, not the test that names it.** When the
  best hit is test code and the question does not ask for a test, the seed is
  the best hit in the code itself (`seed.hit`, `seed.test_hits_passed`; the
  tests stay under `also_matched`). The subgraph walks what the seed calls
  and what calls it before its file, the file's imports and the documents
  that name it, which used to fill the budget.
- **Community names** (native engine 0.5.84, and the same rule in
  `graphlore_label_communities`). A file is the most connected member of
  whatever imports it and named communities it held 4% of
  (`…/internal/bind: GsonBuilder.java`): a file now names a community only
  when it holds most of it, the most connected definition otherwise. Two
  communities with one name are told apart by the file of the member that
  names each, and by its line when the file is the same
  (`tests/client: Transport (test_auth.py)`). `graphlore_communities` lists a
  community's own members before the external names it uses (`re`, `json`).
- **The built-in search and the scan for mentions follow `.gitignore`.** Both
  walk the tree themselves and read what git ignores (a virtual environment,
  a data directory): the run reported 949 files scanned for mentions in a
  repository of 291 tracked files. What git ignores is left out, as the
  engine's walk leaves it out (one local `git ls-files` per repository).
- **`graphlore_build` writes `graph.html` in about two thirds of the time.**
  The page's package section read every file's package uses one after
  another, and on a first build that was half of what the page cost: ripgrep
  took 10.8 s to build where the engine takes 2.4 s. The engine reads a file
  with the interpreter's lock released, so the files of its languages are
  read several at once now (up to eight, one a core; Python files still by
  `ast`, in turn), for `graphlore_package_apis` too; each answer goes through
  the same per-file cache. Over the 45 repositories of the polyglot audit the
  builds take 114 s, against 153 s at 0.10.1 and 62 s before the page's
  analysis (0.9.0); ripgrep 7.5 s, zod 11.0 s.
- **`benchmarks/results-polyglot.json` measured again** with graphlore 0.10.1,
  this change and the published engine 0.5.83. On an unchanged engine
  `--baseline` reported 8 to 10 new `SLOW` findings (builds over 5 s since
  `graph.html` came) and 2 gone. The tool matrix is the same cell for cell
  (1,430 ok, 55 empty); 35 findings, 32 of them the orphan-node note. A
  `graphlore_build` from nothing now has a limit of its own, 15 s
  (`SLOW_MS_FOR`): it reads every file and runs the whole-graph tools once
  for the page, and the engine alone takes 6.8 s on retrofit; the tools an
  agent asks keep 5 s. A rerun against the new baseline reports 0 new and
  0 gone (`docs/benchmark-polyglot.md`).
- **`benchmarks/results-positions.json` and `results-positions-values.json`
  measured again with the published engine 0.5.83.** `positions.py
  --baseline` listed 2 places of types and 15 of values read less on an
  unchanged engine. The engine the files were measured with (0.5.82, built
  from `a71c88c`) gives both back exactly on today's clones, so the
  repositories had not moved and nothing regressed: six places lost a read,
  each to a rule 0.5.83 follows on purpose, and the measure now follows them
  too. A C struct's tag is its own name (`struct S`), and the comparison
  skips the places of `DECIDED` (the typedef's own name), as the report
  already did; TypeScript `infer A` declares `A`; Python `f(b=2)`'s `b` names
  a parameter (now in `DECIDED`); a C++ destructor's name carries its `~`, a
  `using ns::X;` is an import line, and a name the measure's grammar could
  only recover as `ERROR` has no place. The other eleven places only lost
  names from the count. Types read 99.5% of 31,019 names, values 98.0% of
  158,765; both compare with 0 places read less (`docs/rule-sources.md`).
- **The baselines once more, with native engine 0.5.84** (built from this
  commit, as CI builds it). `results-polyglot.json`: 0 findings new and 0
  gone against the one measured with 0.5.83, the tool matrix the same cell
  for cell; the page's tables of nodes, edges and imports are this run's.
  `results-positions.json` is the same file, number for number.
  `results-positions-values.json` (`--files 600`): 0 places read less; 76
  fewer names of Python are counted (170,894 of 170,970), and the names not
  read are as many as before (13,638).
  `results-conformance.json`: 3182 of 3591.

### Fixed
- **A C prototype with a macro word between its type and its name is a
  prototype, not a call** (native engine 0.5.84 and `spans.py`, the same
  rule). `static void ngx_libc_cdecl ngx_regex_free(void *p, void *data);`
  was read as a declaration missing its `;` and a call of `ngx_regex_free`
  made at file level: no node for the prototype, and a `calls` edge from the
  file. The macro word (`ngx_cdecl`, `ngx_inline`, `WINAPI`, in capitals or
  not) is blanked when the header is words and pointers and its parentheses
  declare parameters before a `;` or `{`, on the name's line as on the line
  above it; the type stays the type. A `/* … */` comment on a line of a
  `#define` that goes on (`+ 1 /* space */ \`) no longer ends the macro and
  lets its body swallow the declaration after it. On nginx the seven
  prototypes this hid are found and their seven file-level calls are gone;
  `spans.py`, which had no twin of the engine's header rule, gives the
  engine's spans on all but 2 of the 419 files of the C / C++ audit
  repositories (23 differed).
- **A C/C++ function with a prototype is its definition, by name and in the
  review tools** (native engine 0.5.84 marks the prototype). On nginx, 3,147
  function names have a prototype (in a header, or `static` at the top of
  their file) and a definition; the prototype's node has no edge but
  `contains`, since a call reaches the definition. For 2,381 of them a bare
  name picked a node with fewer callers than another of its name, mostly the
  prototype: `graphlore_impact("ngx_http_process_request")`
  found 1 dependent instead of 19, and `graphlore_path` from
  `ngx_http_wait_request_handler` took a 4-step walk through shared types where
  two calls join them. The engine now writes `declaration: true` on a
  prototype's node and on a method declared in its class (`Def::decl_only`; an
  extra key, schema unchanged), and graphlore reads it:
  - **Name resolution** (`_pick_node`, every tool that takes a node name)
    puts a declaration after the definitions of its name; the prototype stays
    in `matched.others`. On nginx the picked node now has the most callers of
    its name for all but 25 of the 3,147; those 25 have one definition per
    platform under `#if`, where the engine leaves a call on the prototype.
  - **`graphlore_unreferenced`** no longer lists a prototype whose definition
    is in the graph, nor gives it as an `also_defined` copy: 129 candidates on
    nginx were 70, and `git grep` finds a call or an assignment of none of
    those 70 (it found one for 18 of the 129, each listed by its prototype). A prototype with no
    definition in the project is still judged alone.
  - **`graphlore_same_names`** no longer takes a prototype and its definition
    for two symbols of one name: 1,018 names on nginx were 30 (types written
    once per platform header).
  A graph an earlier engine built has no mark and reads as before.
- **`graphlore_package_apis` no longer lists a project's own Go packages,
  crates and Python packages as external when their manifest is not at the
  root.** On `examples/storefront` the second and third external packages
  were `example.com/storefront/worker/store` and `…/fulfillment`: packages of
  the sample's own Go module, imported by the module path that
  `worker/go.mod` gives. Only a `go.mod` at the project's root was read. The
  `go.mod` of every directory at or above a Go file of the graph is read now,
  and an import is the project's own (`first_party_skipped`) when its path is
  under the module path of a `go.mod` at or above the importing file: each
  file is judged against the module it is in and the ones that module is
  nested in, so each repository of a workspace keeps its own. Another module
  of the project, beside the importer and not above it, is a dependency that
  module requires and stays listed. A `go.mod` under a vendored directory,
  `node_modules` or the output directory is another project's and is not
  read. The same gap in the other languages, on graphlore's own repository
  and on the 45 audit repositories (fourteen of them change, by the
  project's own names and no other):
  - **Rust:** `graphlore_engine`, the crate of `engine/Cargo.toml`, was
    listed for the engine's own tests and examples, and ripgrep's eight
    workspace crates (`grep_regex`, `globset`, `ignore`, …) for each other.
    The `Cargo.toml` at or above every Rust file is read, not the root's
    alone, and only its `[package]` and `[lib]` name a crate: the name of a
    `[[bin]]`, a test, an example or a bench is a target no file imports
    (`[[example]] name = "axum"` no longer hides the `axum` dependency).
  - **Python:** only the packages and modules under the root or `src/` were
    the project's. `api` was listed for `examples/storefront/api/tests/`,
    `app` for fastapi-template's `backend/tests/` and `backend/app/alembic/`,
    and eight scripts of `benchmarks/` for each other (`import conformance`).
    Anywhere else, a module or package of that name in a directory at or
    above the importing file is the project's own, on the evidence that the
    file takes of it a name it has: one the module binds at its top level,
    or for a package a module of it (`from api.models import …` with an
    `api/models.py`). Without that the name stays listed: a bare `import
    api`; `plugins/redis/client.py` or `utils/redis.py` importing `redis`,
    which mean the dependency; a name a module takes by an absolute import of
    its own name (`from redis import Redis` in `redis.py`). A file in a
    vendored directory has no package of its own.
  - **Java, Kotlin, Scala and C#:** an import of a member of the project's
    own type was listed as a package of that type's name: `retrofit2.Utils`
    for `import static retrofit2.Utils.checkNotNull`,
    `com.squareup.kotlinpoet.KModifier` for an enum entry, a nested class, a
    `Companion`'s member, `SpecUtil` for Scala's `import SpecUtil._` (eight
    audit repositories: retrofit, gson, kotlinpoet, clikt, scopt and three
    more). An import is the project's own when it names a type one of its
    files declares in a package it declares, or a member under one; in Scala
    the path may start at the importing file's own package. A package under a
    declared one that no such type opens stays listed, as before.
  - **Ruby:** thor's 34 specs listed `helper` (`require "helper"`, its
    `spec/helper.rb`) and rails-realworld's tests `test_helper`: for a file
    under a `spec/` or `test/` directory, a file or directory of that
    directory is the project's own, as a test run puts it on the load path.
    `thor.gemspec` listed `thor`: a `.gemspec` and a `.rake` file are Ruby
    files of the graph and are judged as one. A vendored gem's gemspec, a
    file of the graph too, no longer makes that gem the project's own.
  - **Ruby and Swift, below the root:** a gem or a Swift package there is
    read as the root's is: the gemspec names and `lib/` entries of each
    directory at or above a Ruby file that has a gemspec, the targets and
    `Sources/` directories of each `Package.swift` at or above a Swift file.
    No audit repository has one; a test holds the rule.

  `graph.html`'s packages read the same rule.
- **`graphlore_package_apis` listed a PHP file path and an empty name as
  packages, and a C++ standard header of a `.h` file as a dependency**
  (the first is native engine 0.5.84). `require __DIR__ .
  '/../vendor/autoload.php'` and `require 'routes/console.php'` were the
  packages `/../vendor/autoload.php` and `routes/console.php` (laravel), and
  a class of the global namespace (`use DateTimeImmutable;`, 42 files of
  monolog) was a package with no name. A `require` or `include` names a file
  and the global namespace is no package: neither is listed, and the import
  edges of the graph are as they were. `<filesystem>` included by a `.h`
  (cpr) was not marked `stdlib`, because a `.h` was read against C's headers
  alone; it is read against C++'s too, whose names no C header has.
- **Freshness is read against what the build read, not against HEAD alone.**
  The engine builds from the working tree, and the graph recorded only its
  commit: right after `graphlore_build(update=True)` on an edited file the
  graph was reported stale, and after the edit was put back (`git checkout --
  file`) it was reported fresh while it still held the removed function.
  `graphlore_build` now writes `graphlore-out/build_state.json`: each file
  that was modified, staged or untracked when it ran, with a hash of its
  content. A pending file that is as the build read it is in the graph
  (`in_graph_changes`, `fresh`); one changed again is a structural change; one
  put back to the commit makes the graph stale with a reason that says so, and
  `build_drift` / `file_changed_since_build` follow the same reading. A graph
  written by anything else is read against its commit, as before. The files of
  an untracked directory are now listed one by one.
- **A qualified name means the definition in that scope.** `Retriever.pick`
  resolved to a script's top-level `pick()` (a definition of the same last
  name, listed first), and `ScoreCache._key`, which does not exist, silently
  to `EmbeddingCache._key`. Every tool that takes a node name now keeps, for a
  dotted name, only the nodes written in that scope (`Retriever.pick`,
  `retriever.Retriever.pick`, `app.retriever.Retriever.pick`). When that scope
  has no such name, the nodes of the last name alone are used and the reply
  always says so: `matched.by: "unqualified"`, "No '_key' is defined in
  'ScoreCache'; matched 1 by the name '_key' alone, using …".
- **A `scope` never leaves out the node asked about.** `graphlore_neighbors`,
  `graphlore_impact`, `graphlore_subgraph`, `graphlore_tests_for` and
  `graphlore_path` with a scope that excludes the file of the node itself
  (`scope="!src/app/retriever.py"` on a class of that file) answered with no
  edge at all. The scope now says which neighbours to show; the node, and for
  the walks of several hops what it contains, stay.
- **`graphlore_unreferenced` read a comment as a class's bases.** `class Far:
  # far from the others` gave the note "method of a subclass of far" on every
  method. The header is read up to its comment.
- **Python calls that had no edge** (native engine 0.5.84; 8 conformance
  cases, 3182 of 3591 hold with the ones below). A field or local assigned `cache or Cache()` or
  `a if c else make()` has the type of the branch that has one, so
  `self.cache.get_many()` is a call of `Cache.get_many` (INFERRED, as every
  type the engine works out from two branches). A result annotated `-> Any`
  is whatever the body returns. A bound method passed as an argument
  (`to_thread(retriever.search, q)`, `runner.invoke(pkg.main)`) is an
  `indirect_call`, as a bare function name is; a `@property` read as an
  argument stays a reference. `check = None` followed by a `def check(…)`
  under an `if` no longer hides the function.
- **A Python type written through its module was read as its argument**
  (native engine 0.5.84; 6 conformance cases). The grammar reads only
  `Name[args]` as a generic type, so `types.ParamType[t.Any]` was typed `Any`,
  `t.Optional[Foo]` worked only by that accident and `xs: t.List[Item]` made
  `xs` an Item. The name subscripted is now the type and the rest its
  arguments, however the name is written. With it: `Annotated[T, …]`,
  `Final[T]`, `ClassVar[T]`, `NotRequired[T]` and `ReadOnly[T]` are T;
  `Union[T, None]` is `Optional[T]`; a member read on a parameter typed
  `Union[A, B]` or `A | B` is the one member type that has it; a pytest
  fixture declared `-> Iterator[T]` or `Generator[T, None, None]` hands the
  test the T it yields; and `self.kind: Kind = pick(x)` declares the attribute
  a Kind for every method (EXTRACTED), where the value's own type had been
  guessed.
- **An annotated local whose value says nothing** (native engine 0.5.84; one
  conformance case). `x: Foo = make()` where `make` is a library's or has no
  annotation left `x` untyped, the annotation unread. The value's type is
  kept when there is one (a checker narrows to it); otherwise the written
  type is the local's.
- **`graphlore_unreferenced` notes a pydantic hook.** A `model_*` method of a
  class deriving from `BaseModel` (`model_json_schema`, `model_post_init`)
  overrides one pydantic calls by name: it gets the note an override of an
  external base gets.
- **The whole change against the published engine, on the 45 audit
  repositories:** 43 graphs have the same nodes and edges, every node in the
  same community (every repository of the 13 other languages, and the FastAPI
  template); what differs in them is the name of 613 of the 5,808
  communities, by the naming rule above. httpx has 127 edges more
  and 12 fewer (11 references that became indirect calls and one wrong
  `uses`); click has 58 more and 17 fewer (eight such references, six false
  file reads, three `uses` of a container's element type). Every added call,
  read and indirect call was checked against its source line.
- **Reads and writes guessed onto a class that only shares attribute names**
  (native engine 0.5.84). `e = build_parser().parse_args()` is an
  `argparse.Namespace`: `e.cache_dir` was read as the field `cache_dir` of a
  project dataclass that has the same names, which then coupled the command
  line to that class (`couples_with`, a surprising link). A value that comes
  out of a call whose written result is a library type is the library's, and
  gets no structural guess.
- **`log.open("w")` recorded a file named `w`** (native engine 0.5.84). The
  builtin `open(path)` was matched by its last name, so the mode of
  `Path.open` became a shared file resource between unrelated functions. In
  Python the builtin is the call written with no receiver. On click, six such
  reads are gone.

### Removed
- **The semble backend and the `[semble]` extra.** graphlore's own index has
  been the default since 0.7 and the plugins stopped installing semble; it was
  reached only with `GRAPHLORE_SEMANTIC_BACKEND=semble`. That setting now
  answers `graphlore_locate` and `graphlore_duplication_scan` with an error
  that says the backend is gone and to unset the variable (or name a
  `module.path:Factory` backend), and the `lean` toolset leaves
  `graphlore_locate` out under it, as for any backend that does not resolve.
  `graphlore[all]` no longer installs semble. `benchmarks/search.py` still
  measures the built-in index against semble, installed on its own.

## [0.10.1] - 2026-12-07

### Added
- **A website: [yasinyaman.github.io/graphlore](https://yasinyaman.github.io/graphlore/).**
  The landing page is the README's own text in a layout (what graphlore is, the
  install command of each client with a copy button, the 12 `lean` tools, the
  benchmark, the FAQ, the known limits) around the sample application's graph,
  open in the viewer with links to its map, surprising links, shared state,
  routes, cycles and PageRank ranking. Every page of `docs/`, the sample
  application's README and its tour are pages of the site, with the
  documentation's navigation and each page's headings beside them.
  `website/build.py` renders them from the repository's Markdown, so the site
  has no text of its own; a link or an anchor between the pages that leads
  nowhere fails the build, and so does a `docs/` page the navigation does not
  list. The pages load nothing from another host, set no cookie and follow the
  system's light or dark theme. `.github/workflows/pages.yml` publishes it with
  the viewer on a push to master that touches the README, `docs/`, `website/`,
  the viewer or the sample application. GitHub redirects that address to the
  account's custom domain when it has one; the pages' canonical links, the
  picture and data a shared link or a search engine reads, `llms.txt` and the
  sitemap name the address the site is served at.

- **A one-minute video at the top of the README**: Claude Code with the plugin
  on the sample application, as the replay of a recorded session. Three
  questions (what a change to `apply_discount` breaks outside the Python API,
  how a click on Pay becomes a row of the orders table, which code shares state
  without calling each other), the tool calls Claude made and its answers, then
  the `graph.html` of the build it ran. `docs/demo/` holds how it is made:
  `session.py` turns the session's transcripts into `session.json`,
  `player.html` draws any moment of the video from it, and `render.mjs`
  (Playwright, ffmpeg) writes the GIF and the MP4. The media files are left out
  of the sdist. Under the video the README says what it asks as text, and the
  website's landing page plays it, with the same text.
- **The website says what it is to search engines and language models.**
  `llms.txt` lists every page with a line on it and its Markdown source, after
  the README's summary and its install commands; `llms-full.txt` is the text of
  the pages in one file (the engine's reference pages, a megabyte, are linked
  and left out). The landing page carries the software and the video as
  schema.org data beside its FAQ, every page a preview picture for a shared
  link (`og:image`, 1200×630) and a link to its Markdown source.
- **Four FAQ entries** in the README, and so on the landing page and in its
  FAQ data: how to use graphlore with Claude Code, what to ask an assistant
  that has it (each question with its tool), which assistants it works with,
  and whether it is free and open source.

### Changed
- The package's `Documentation` link (PyPI's sidebar) is the website; it was
  the repository's `docs/` folder. Its keywords name the clients it plugs into
  (Codex, Cursor, Gemini CLI, GitHub Copilot) and what it is searched for
  (call graph, dependency graph, code review).

- **`AGENTS.md` is under 32 KiB** (it was about 200 KB), so that every agent
  reads all of it: Codex stops at 32 KiB and never saw the sections after
  "Architecture". It keeps its eleven sections, each rule in short, and
  `test_agents_md_fits_what_codex_reads` holds the size. Nothing was removed:
  the native engine's resolution rules, language by language and version by
  version, are in the new `docs/engine-rules.md` with their text unchanged and
  an index by language, and the long form of every section (each module,
  convention, command and engine part) is in the new `docs/internals.md`.
  A new rule is written there, not in `AGENTS.md`. Both are pages of the
  website (left out of `llms-full.txt`, listed as optional in `llms.txt`), and
  the site's build takes an anchor a page writes itself (`<a id="s6"></a>`)
  as a link target, as it takes a heading's.

### Fixed
- **`graphlore_locate` no longer hangs on an embedding model that never
  finishes downloading.** With the `[embed]` extra and no model in the local
  Hugging Face cache, the first search call loads the model, and behind a proxy
  that answers the Hub's API and then stalls the file transfer that load raised
  nothing and never returned: the call ran into the client's timeout (60 s in
  Claude Code) and every other search call waited behind it. The model is now
  loaded in a thread of its own, and a call waits for it at most
  `GRAPHLORE_EMBED_LOAD_TIMEOUT` seconds (20 by default, counted from the start
  of the load; `0` never waits). Past that the reply is the BM25 one,
  `backend.dense_unavailable` says the model is still loading and how to fetch
  it ahead of time, and no later call waits again. The load goes on in the
  background: the first call after it ends is `hybrid`, and a load that fails
  is the reason kept, as before. `graphlore_query`'s seeding and
  `graphlore_duplication_scan` read the same index. Where the download never
  ends, the cause seen so far is a proxy that refuses Hugging Face's xet
  transfer host; `HF_HUB_DISABLE_XET=1` makes it a plain HTTPS download, and
  the reason says so. Nothing changes under `GRAPHLORE_OFFLINE=1`: only a
  cached model loads.

## [0.10.0] - 2026-12-06

### Added
- **A sample application, and a tour of what graphlore answers about it.**
  `examples/storefront` is a small shop in three languages (a FastAPI backend,
  a TypeScript web client, a Go worker) whose programs meet only in an HTTP
  API, a database table, an environment variable and an event bus.
  `examples/storefront/tour.py` copies it to a working directory, builds the
  graph and asks 14 questions (a change followed from Python through a route
  into TypeScript, shared state with no call path, import cycles, layer rules,
  dead code, copies), then writes a pull request that `graphlore review
  --fail-on cycle,layer,untested` refuses. Each reply is the tool's own, with
  its tokens beside those of the files a reader opens for the same answer;
  `TOUR.md` is its output. The script exits 1 when a reply stops containing
  what its step claims, and `tests/test_engine.py` runs it.
- **`docs/open-cases.md`**: every open conformance case (409 of 3575), by
  language and theme, with the edges each one misses or writes wrongly and a
  plan per theme; `benchmarks/open_cases.py` writes it from a
  `conformance.py --json` run.
- **C routes and requests** (native engine and `routes.py`): in a file that
  includes the framework's header, CivetWeb's `mg_set_request_handler(ctx,
  "/x", handler, data)`, Ulfius's `ulfius_add_endpoint_by_val(&i, "GET",
  prefix, "/x/:id", 0, &cb, data)`, Mongoose's `mg_http_match_uri(hm,
  "/x")` / `mg_match(hm->uri, mg_str("/x"), NULL)` (the function testing the
  URI is the handler) and `mg_register_http_endpoint`, and libonion's
  `onion_url_add(urls, "x", handler)` are routes; a path or prefix written as
  a macro `#define`d to a string is that string. On a native graph libcurl's
  `curl_easy_setopt(h, CURLOPT_URL, "http://…")` is a request, its method
  from the other options the function sets on the handle (`CURLOPT_POST`,
  `CURLOPT_CUSTOMREQUEST`, …), linked to the routes. `graphlore_routes` no
  longer counts `.c` / `.h` files in `not_read`.
- **C++ data models** (native engine): ODB's `#pragma db object
  table("people")` names the table of the class under it (`#pragma db
  object` alone: the class's own name), and sqlite_orm's `make_table("users",
  make_column("id", &User::id), …)` makes `User` the table `users`. In a file
  that includes sqlite_orm or ODB (or a header of the project that does),
  `storage.get_all<User>()`, `db->load<person>(id)` read the model's table
  and `storage.insert(u)`, `db->persist(p)` write it. A C++ call written with
  template arguments (`s.get_all<User>()`) is now a call of its name.
- **C's rules read section by section** (`benchmarks/conformance.py`,
  `rule_inventory.py`): C's clauses on scopes, linkage, name spaces, tags,
  members and initialization, read through clang's Sema for C and the C++
  draft's Annex C (58 cases, each one gcc compiles; 120 rules over 44
  sections, every one read). The engine holds 69 of the 75 C cases.
- **C enumerators, linkage, tags and initializer slots** (native engine): an
  enumerator is a constant of the file scope (an `enum_member` node, read
  where it is named, also in a `case` label and the enum of a struct
  member), and a struct, union or enum declared inside another is a tag of
  the file. A `static` function or variable is a name of its file only: an
  outside prototype or `extern` declaration is never its definition, and
  `int f(int);` written in a function declares the file's `f`. A tag is no
  value (`table[0]` beside a block's `struct table` reads the array).
  `.ops.read = f`, an array of structs `{ { f }, { g } }` and a compound
  literal `(struct ops){ .read = f }` fill their slots; `items[i].v` and
  `((struct item *)p)->v` read the member of the element or cast type;
  `(*f)(x)` calls `f`, and `&f`, `fp = f` take it as a value
  (`indirect_call`).
- **C++, Ruby and PHP rules read section by section**
  (`benchmarks/conformance.py`, `rule_inventory.py`): the C++ working draft
  and clang's Sema (283 cases, each one g++ compiles), Ruby's syntax
  documentation and interpreter (112 cases, each one `ruby -c` accepts and
  Ruby loads) and the PHP specification with php-src's compiler and tests
  (165 cases, each one `php -l` accepts); every section of the three read.
  The engine holds 103, 47 and 106 of them; the rest are open cases.
- **Scala imports by scope, selector and value** (native engine): an import
  in a block or a template body is in force from its clause to the end of
  what holds it, and one at the top of a file after a definition from its
  clause on, so an inner import shadows an outer one and a use before an
  import does not see it. `import p.{X as Y, *}` and `import p.{X as _, *}`
  leave X out of the wildcard, a wildcard brings no private member,
  `import p.given` binds no name, `import p.X as Y` renames the class and
  its companion object, `import p as q` names the package, `import r.*`
  of a value brings the members of its type, the qualifier of an import
  resolves through earlier imports, and `_root_.p` is the top-level
  package. A private top-level definition is its package's; a base's
  private member is not inherited; a method that takes nothing, named
  alone, is a call of it.
- **Scala's rules read section by section** (`benchmarks/conformance.py`,
  `rule_inventory.py`): the Scala 3 specification and reference and the
  typer, every section read; a sweep added 241 cases, each one scalac 3.3.6
  compiles and binds as the case says. The engine holds 72 of them; the
  others (nested imports, `export`, givens and extensions, extractors,
  assignment desugaring, path-dependent types) are open cases.
- **A JavaScript local taken from a member is that member** (native
  engine): `const { make } = Repo; make()` and `const m = Repo.make; m()`
  call `Repo.make`.
- **JavaScript's rules read section by section** (`benchmarks/conformance.py`,
  `rule_inventory.py`, `rule_sources.py`): the ECMAScript specification
  (`tc39/ecma262` by section id) and Node's module documentation and loader,
  every section read; a sweep added 165 cases, each one Node accepts
  (`node --check`). Cases that state what Node alone does and bundlers do
  not (a CommonJS path without its extension, an ES module path without its
  extension or to a directory) are rules the engine does not follow, with
  the reason.
- **JavaScript's module resolution, scopes and members** (native engine):
  package.json `exports` and `imports` are resolved as Node resolves them
  (conditions in the order written, `require` or `import` by how the module
  is loaded, `null` targets, the longest pattern, an exact key before any
  pattern), and a package with `exports` is reached only through them. A
  `catch` parameter and the names of a pattern parameter hide outer names
  where they are in force; a function declared in the body replaces a
  parameter of its name; in a module a function, `let` or `const` declared
  in a block is the block's, while a `var` (also in a `for` head) is the
  function's. A file whose only module syntax is `export function` is a
  module, so its unexported functions are no names of other files.
  `o.#secret()` is the private method of the class around it, a private
  method overrides nothing, and `this.find()` beside a `static find()` is the
  instance method. `this.find = function () { … }` in a constructor makes
  `r.find()` a call of that function; `{ helper }` and `{ cb = fallback }`
  are uses of `helper` and `fallback`, and `api.helper()` on `const api = {
  helper }` calls `helper`.
- **Swift's rules read section by section** (`benchmarks/conformance.py`,
  `rule_inventory.py`, `rule_sources.py`): The Swift Programming Language
  (the Language Reference by its headings and the Language Guide by page,
  fetched from `swiftlang/swift-book`) and the compiler's lookup, 210
  sections, every one read; a sweep added 201 cases, each type-checked by
  swiftc 6.1 (`verify_cases.py` gives swiftc a language mode it takes), and
  the inventory has 337 rules. The engine holds 145 of the new cases; the
  other 56 are open defects (`callAsFunction`, property wrappers, tuple
  labels, nested collections, generic `where` bounds and associated types),
  listed in `docs/resolution-rules.md`.
- **Swift's scopes, accessors, subscripts and operators** (native engine):
  a setter's `newValue` (or the name it writes), `willSet`'s and `didSet`'s
  `oldValue` and a bare `catch`'s `error` (an `Error`) are typed names of
  their block; `if let` / `guard let` bind for the branch or the rest of the
  block, `case let` patterns (`if case`, `switch`, `for case let x?`) bind
  an enum case's payload, a tuple's parts or the opened value, a local of a
  block ends with it, a capture list's `[r = Other()]` is the closure's, and
  `var a = Repo(), b = Other()` types each name. `g[0]` calls the
  `subscript` of g's type and is what it returns (`xs[0]`, `d["k"]` an
  element); `c ? a : b`, `if c { a } else { b }`, `[Repo()]`, `[Repo]()`,
  `o!` of an `Optional<Repo>`, `r.self`, `type(of: r)` and `t.init()` are
  values of the type they give; `a + b`, `a +++ b`, `+++a` call the
  operator method of a's type; `f(&x)` writes x; `Repo.self` references
  Repo; `v: A & B` has B's members where A lacks them; a protocol's `var
  name: T { get }` is a property of it, and an extension's computed property
  a member of its type (`Meters.km`). A call misparsed around an operator
  (`n + repo.find()`) is the call on the right.
- **Kotlin's sections for a sweep** (`rule_inventory.py`): the Kotlin
  specification by its headings and the K2 resolver's files, with the
  reasons of those that bind no name; C#'s inventory reads every one of its
  190 sections.
- **Kotlin's rules read section by section** (`benchmarks/conformance.py`,
  `rule_inventory.py`): a sweep of the specification and the K2 resolver
  added 313 cases, each compiled by kotlinc 2.2; the inventory has 497 rules
  and every one of the 219 sections is read. The engine holds 126 of the new
  cases; the other 187 are open defects (operator conventions, smart casts,
  labeled `this`, constructor and delegation scopes, overloads by literal
  kind and lambda arity), listed in `docs/resolution-rules.md`.
- **Kotlin's operator conventions and smart casts** (native engine): `a <
  b`, `==`, `in`, `..`, `++`, `-a`, `!a`, `a[i] = v`, `a += b`
  (`plusAssign`, else `plus`), `for (x in c)` (`iterator`, `hasNext`,
  `next`), destructuring (`componentN`) and a delegated property (`getValue`,
  `setValue`) are calls of the operator function of the operand's type; a
  name `is` checks (`if`, `when`, `&&`, `!is` with an early return), a
  statement `x as T` and an assignment `x = T()` give it that type where the
  check holds. A top-level `var total = Money(0)` is a `Money`, and so is a
  local `val m = Money(0)`. Calling a value, an object, `this` or a call's
  result calls its type's `invoke`; `this@Outer`, `this@ext`, `this@run` /
  a labelled lambda's `this@l` and `super@Outer` name the class, the
  extension's receiver or the lambda's receiver they label. Inside an
  extension function or property a bare name is a member of its receiver
  type first, and in a class an extension written for the class comes
  before a top-level function of the name (a top-level property's `get()`,
  which the grammar writes after it, is the property's own). A class
  header's values (a parameter's default, a superclass constructor's
  arguments, a delegation expression) are read outside the instance, and a
  constructor parameter written without `val` / `var` is a name of the
  header, the property initializers and `init` only, not of the methods.
  `if`, `when` and `try` used as a value are what their branches give (the
  branches' common supertype when they differ), `a ?: b` what `a` holds,
  `x.let { … }` what its lambda gives, `x.also` / `apply` / `takeIf` x, and
  a `catch (e: T)` parameter a T. A `for` loop's variable is what the
  iterated type's `iterator()` / `next()` gives (`E.entries` is a list of
  E), `val (a, b) = p` takes a data class's properties by position, and a
  local `val` names the local only after its declaration: a use before it,
  or in its own initializer (`val base = base + 1`), is the outer name. A
  lambda's parameters, `it` included, are those of the function type it is
  given as (a declaration's, or the parameter of the function it is passed
  to), one taken apart (`{ (a, b) -> }`, `for ((a, b) in xs)`) calls its
  type's `componentN`, and `it` in a nested lambda is the inner one's. A
  setter's parameter and `field` are the property's type and hide the
  names around (the accessors written after a class's property are its
  own), a property with no type is its getter's result or its delegate's
  `getValue`'s, a `vararg` parameter is an array of its type, an anonymous
  function's parameters are its own, and `r.label` reads the extension
  property written for r's type. A base's `private` member is not
  inherited, a nested (not `inner`) class and a companion see no instance
  member of the class around, a member comes before the companion's of its
  name, a `private` top-level declaration is its file's, a local function is
  no name before it is declared and the innermost one comes first, and
  `when (val r = …)` declares r for the `when` only. An import by name
  (an alias too) comes before the package's declarations and an `as`
  import hides the original name; a companion is reached by its name
  (`Repo.Factory.make()`, `Repo.Companion`, `import lib.Repo.Companion.make`);
  a `typealias` called or written as a base is the class it names; a fully
  qualified nested class constructed (`lib.Outer.Inner().find()`) gives its
  members; and of a class and a function of one name the arguments pick.
  A value of a type parameter has the members of every bound (`where T :
  A, T : B`), a literal rules out an overload whose type parameter's bound
  cannot take it, `constructor() : super(…)` / `: this(…)` calls the
  constructor its arguments fit, and an enum entry with arguments calls its
  enum's. Overloads: an integer literal is an `Int` before a `Short`,
  `Byte` or `Long` and a signed type before an unsigned one, `1.5` a
  `Double` (a literal has no implicit conversion), a non-generic candidate
  beats a generic one, `b.get<Int>(…)` takes the generic one, a lambda fits
  a function type of as many parameters, a member the arguments rule out
  (`w("x")`, `w(b = 1)`) gives way to the scope further out, a member not
  declared `operator` / `infix` gives way to such an extension, and a
  reference passed to a call (`bar(::foo)`) is the overload the parameter's
  function type takes. `o::find` as a file's last expression is a
  reference. Smart casts also follow two positive checks of one name joined
  by `&&` (`x is A && x is B`: both types' members), a `require` / `check` /
  `assert` contract, and a branch that ends in a call that cannot return
  (`error`, `TODO`, a function of the file declared `: Nothing`), and so
  does `this is Circle` (a bare call is then Circle's) and a stable `val`
  property (`h.item is Repo`: `h.item.find()` is Repo's; never a `var`).
  A property read beside a function of its name (`r.name`) is the
  property, a call of a name whose property cannot be called (`val size:
  Int`) is the function, here or in a base; a call in a parameter's default
  value is no parameter; a property's written type is its type, never its
  value's (`val x: Any = Repo()`); `a[i]++` also calls `a.set`; and
  `n?.items[0] = 1` reaches `set` through a property the initializer
  constructs. An annotation written as an annotation's argument (`@Uses(
  Inner(1))`) is named, not constructed; a property's annotations (`@Tag
  val item`, `@get:Tag`) are read and are the property's use; a write to a
  delegated `var` calls the delegate's `setValue` (a read its `getValue`);
  a bare `hashCode()` / `toString()` / `equals(…)` in a class is `Any`'s,
  never a top-level function of the name; and calling a property of
  function type (`b.f()`) reads it, before an extension of the name.
  Extensions are chosen by receiver: a class named is its companion
  (`Maker.build()` calls the extension written for `Maker.Companion`, never
  `Maker`'s), a local of extension-function type comes before an extension
  of its name, a literal receiver is its type (`"x".tag()` is `String`'s
  before `Any`'s; `with(2.0) { label }` the `Double` extension property's),
  and an extension property is no redeclaration of a top-level property of
  its name. Type arguments are inferred from the arguments: `listOf(Repo())`
  and `buildList { add(Repo()) }` hold `Repo`s, `id(Repo())` is a `Repo`,
  and a lambda passed to a project function takes its parameter's types. An
  object literal is a class: `object : Base() { … }` is named `Base` as
  `object : Listener { … }` was (the span rule, `spans.py` and the engine
  alike), `object { … }` is named `Any`, and their members come before the
  class around (`this.go()` is the object's). `fun Item.(): Int { … }` sees
  an `Item` as `this`, and `with(x) { y.foo() }` calls the member extension
  `Y.foo` X declares. All 368 Kotlin cases hold.
- **TypeScript's rules read section by section** (`benchmarks/conformance.py`,
  `rule_inventory.py`): a sweep of the compiler's Go port (its name
  resolver, binder, checker and module resolver) and the handbook added 174
  cases, each compiled by tsc and checked against scip-typescript's
  bindings, which `verify_cases.py --binding` now asks for TypeScript; the
  inventory has 400 rules and every one of the 310 sections is read. The
  engine holds 87 of the new cases; the other 87 are open
  (`docs/resolution-rules.md`).
- **Python's rules read section by section** (`benchmarks/conformance.py`,
  `rule_inventory.py`): a sweep of the Language Reference, CPython's
  `symtable.c` and importlib added 125 cases, each compiled, imported and
  checked against scip-python's bindings (CPython's answer where the two
  differ); the inventory has 278 rules and every one of the 148 sections is
  read. The engine holds 60 of the new cases; the other 65 are open
  (`docs/resolution-rules.md`).
- **Java's rules read section by section** (`benchmarks/conformance.py`,
  `rule_inventory.py`): a sweep of the JLS and javac's binder added 180 cases,
  each compiled and checked against javac's bindings; the inventory has 391
  rules and every section of the sources is read. The engine holds 111 of
  the new cases; the other 69 are open (`docs/resolution-rules.md`).
- **`verify_cases.py --binding` answers for Java**: javac's own tree API
  (`benchmarks/oracle_java/JavaBinder.java`, run as a single-file program)
  attributes a case's project and prints what each name, construction and
  method reference is bound to; all 79 Java cases agree with it. Java's
  sections (the JLS by its two-level sections, javac's `Resolve`, `Attr`,
  `TypeEnter`, `MemberEnter`) are in `rule_inventory.py` for a sweep, with
  the reasons of the 50 that bind no name.
- **C++ routes and requests** (native engine and `routes.py`): in a file
  that includes the framework's header, cpp-httplib's `svr.Get("/users/:id",
  handler)` (`Post`, `Put`, `Patch`, `Delete`, `Options`) on a receiver
  declared a `Server` (or handed a lambda by one the file does not declare),
  Crow's `CROW_ROUTE(app, "/x")(handler)` with `.methods("POST"_method)`, and
  Drogon's `app().registerHandler("/x", handler, {Get, Post})` are routes. On
  a native graph a cpp-httplib `Client`'s `cli.Get("/x")` (its constructor's
  URL the base) and cpr's `cpr::Get(cpr::Url{"http://…"})` are requests
  linked to the routes. `graphlore_routes` no longer counts `.cc` / `.cpp` /
  `.cxx` / `.hpp` / `.hxx` files in `not_read`.
- **ORM tables in Go, Rust, Swift and Scala** (native engine): a data
  model's table is read and written through its ORM, as Django, Rails,
  Laravel, JPA, EF and Mongoose models already were. GORM, in a file that
  imports it: the model passed to `db.Create(&u)` / `db.Find(&users)` / `First`
  / `Delete` / `Save`, or to the `Model(&User{})` of a chain, names the
  table its `TableName()` returns, else GORM's snake-case plural
  (`UserProfile` → `user_profiles`). Diesel: a chain that starts at
  `users::table` (or at `posts` under `use …::posts::dsl::*`) read by
  `load` / `first` / `get_result(s)`, and `diesel::insert_into` / `update` /
  `delete` writes. Fluent's `static let schema = "todos"`, GRDB's
  `databaseTableName` or a GRDB record's own name, read by `query(on:)…all()`
  / `fetchAll` and written by `save` / `insert` / `delete`. Slick's
  `Table[User](tag, "users")`, read and written through a `TableQuery` of it
  (`users.result`, `users.filter(…)`, `users += u`, `insertOrUpdate`).
- **SeaORM and Quill tables** (native engine): a SeaORM entity module's
  `#[sea_orm(table_name = "cake")] struct Model` names its table, read by
  `cake::Entity::find()` / `Cake::find()` (under `use …::cake::Entity as
  Cake`) and written by `insert` / `update` / `delete(_by_id)`. Quill's
  `query[Person]` is the class's table and `querySchema[Person]("people")`
  the one written, written when the chain inserts, updates or deletes.
- **C++ file streams are file resources** (native engine): the file a
  `std::ifstream in("config.txt")` / `std::ofstream` / `std::fstream`
  declaration opens, and a temporary `std::ofstream("x")`, are reads or
  writes of that file (an `fstream` writes with an `out` or `app` mode), as
  `fopen` already was.
- **cask and http4s routes** (Scala, native engine and `routes.py`):
  `@cask.get("/hello/:name")` / `@cask.route("/x", methods = Seq("get",
  "post"))` on a method, and in a file that imports http4s `case GET -> Root
  / "users" / IntVar(id) =>` (a name or an extractor is a path parameter;
  the handler is the project function the case calls). On a native graph
  requests-scala's `requests.get(url)` is a request linked to the routes.
  `graphlore_routes` no longer counts `.scala` files in `not_read`.
- **Vapor routes** (Swift, native engine and `routes.py`): in a file that
  imports Vapor, `app.get("hello", ":name")`, `todos.post(use: create)` and
  `app.on(.PATCH, "x", use: h)` are routes, with the path written as the
  literal components; `let api = app.grouped("api")` and a `group("x") { r
  in … }` closure are groups. On a native graph a function's router
  parameter (`func boot(routes: RoutesBuilder)`) is mounted where
  `register(collection: TodoController())` names its type, across files, and
  Alamofire's `AF.request(url)` / a session's `request(url)` is a request
  linked to the routes. `graphlore_routes` no longer counts `.swift` files
  in `not_read`.
- **Rocket routes** (Rust, native engine and `routes.py`): in a file that
  uses `rocket`, `#[get("/users/<id>")]` on a handler is a route, and
  `rocket::build().mount("/api", routes![users::show])` puts the prefix on
  the handlers it lists, in another module too (each handler is a router of
  its own that the mount names).
- **A SCIP index says more than what a name is bound to, and graphlore reads
  it.** Still at read time, never into graph.json, and only when the project
  has an index:
  - *Implementations and overrides.* A symbol's `is_implementation`
    relationships become edges: `dispatches_to` from a declaration to the
    method written for it, `implements` / `inherits` between types, confirmed
    where the graph has them and added where it does not
    (`resolved_edges.precision.implementations`). Go gains the most: its
    interfaces are satisfied without being named, so the engine writes no
    dispatch edge there; on chi scip-go's index adds 34 (`Router.Get` to
    `Mux.Get`) and `graphlore_impact` walks them.
  - *Packages and versions.* `graphlore_package_apis` adds `precise`: each
    package the index names with its version, and for one package its symbols,
    most used first, with the definitions that use each and its signature.
  - *Signatures and documentation.* `graphlore_node_details` adds `scip`: the
    symbol's kind, the signature the compiler gives it, its documentation and
    what it implements.
  - *A stale index is said.* `graphlore_freshness` adds `scip`: the documents
    whose file changed after the index was written.
  `benchmarks/scip_fields.py` counts what each indexer fills; the table is in
  `docs/concepts.md`.
- **Go's conversions, generics and iterators, and Ruby's bare calls**
  (native engine 0.5.81): all 318 Go and 37 Ruby conformance cases hold.
  Go conversion arguments are references, package function values win over
  same-named methods, explicit type arguments and instantiated underlying
  types substitute their result and field types, core collections and pointer
  constraints resolve their members, range-over-function uses the iterator's
  yield type, and local anonymous structs expose their fields and embeddings.
  In Ruby a bare call no longer guesses a module method of the same name.

- **C#'s deconstruction and operator binders, the last two files of the C#
  sweep** (Roslyn's `Binder_Deconstruct.cs` and `Binder_Operators.cs`: all 190
  sections are read, 30 new conformance cases, 25 of them held). A nested
  deconstruction (`var (a, (b, c)) = o`) also calls the `Deconstruct` of the
  nested part; a variable written with a type keeps it whatever the value is
  (`(Base a, int n) = (d, 1)`); a bare name in a deconstruction is assigned,
  not declared (`(Count, var b) = p` writes `Count`). `a && b` takes
  `operator false` / `operator true` from the type that declares the `&` /
  `|` chosen; a C# 14 instance `operator +=` or `operator ++` comes before the
  static operator; `(a, x) == (b, y)` calls the `==` of each element pair; and
  `x is _` names a type `_` the project declares. An operator declared in a
  C# 14 `extension` block is a definition (`VecExt.operator+`) and is what
  `a + b` calls when the operand types declare none, the closest namespace
  first, and also when the type's own operator does not take the operands. A
  second reading of the two files added 16 cases: `var (x, y) = this;` takes
  the object apart, and a nested list against a tuple literal takes apart the
  element it stands against (`(a, (var b, var c)) = (1, o)`); `a ?? b` and
  `c ? a : b` are of the second value's type when only the first converts to
  it (a base of the first's type), so a member read on the result is that
  type's. Five of them are open defects (a conversion operator an element is
  converted by, a field named `_` as a target, the parts of an iterated
  array of tuples, a deconstruction used as a value, an instance compound
  operator on a property).

- **C# property reads and writes Roslyn found missing** (`oracle_csharp.py`
  on restsharp, commandline, aspnetcore-realworld and todoapi: recall 93.9% to
  97.3% of the uses the compiler binds, precision unchanged at 98.5%; seven
  conformance cases). A property named `Value` that a base class declares is
  that property on a derived value, no longer skipped as `Nullable<T>.Value`;
  `x.Member!` is a read (the null-forgiving operator was taken for an update);
  a member read of a call's result is a read of that member
  (`tokens.Last().Text`); a lambda given to a constructor has the parameter
  types of the constructor's delegate (`new Parser(c => c.Help = h)`);
  `new() { X = v }` writes the member of the type its place gives (a
  parameter, a declared type, the result of the member around); the type
  arguments a cast writes type the members read on the value
  (`((Parsed<Opts>)r).Value.Colors`), and `var x = Make()!;` is of the call's
  type.

### Fixed
- **`graphlore_god_nodes` refuses a `top_n` below 1** (`code: bad_argument`).
  Since the rankings were joined into one order, `top_n=-3` listed every node
  but the last three: a reply of up to 205 KB on the audit repositories.
- **A C++ constructor with a lock annotation before its mem-initializers is
  one definition** (`explicit MutexLock(Mutex* mu) EXCLUSIVE_LOCK_FUNCTION(mu)
  : mu_(mu) { … }`): the macro is blanked as it is before `;` or `{`, in the
  native engine and in `spans.py` alike. It was read as a one-line
  declaration and a function named after the macro, so `graphlore_fetch`
  returned the constructor's first line only.
- **C++ constructors and overloads follow the language's rules** (native
  engine 0.5.83; 24 more conformance cases, 3166 of 3575 hold). A
  mem-initializer writes the member and calls its class's constructor (a base
  named directly or through a typedef, its constructor), `delete p` calls the
  destructor, a cast to a class and a `return` of a literal or a braced list
  call the converting constructor, and inherited constructors (`using B::B;`)
  are found. Of several overloads the one whose parameters take the arguments
  best is called: identity before qualification, promotion and conversion, a
  derived pointer to its nearest base before `void*`, a pointer to `bool` and
  an ellipsis last, a `const&` or `&&` by the argument's value category, and a
  const object's `const` member. On cpr, 58 calls that were tied between overloads
  (a `const T&` and a `T&&` one, mostly) now name the one the argument binds.
- **C++ operator expressions are calls of the operator functions they name**
  (native engine 0.5.83; 22 conformance cases, 3142 of 3575 hold). `-a`,
  `!a`, `*p`, `&x`, `++c` / `c++`, `a = b`, `a += b`, `g[i]`, the binary
  operators, `a.operator+(b)` and `f(x)` on an object call the member or free
  `operator…` the operand types pick (members first, then argument-dependent
  lookup and the free functions in sight, with the overload chosen by the
  operands); `[]` on a class is what its `operator[]` returns, and a member
  reached through a smart pointer is looked up on what `operator->` /
  `operator*` returns. An operand that is a pointer, `this`, a null pointer
  or an address is the built-in operator, and a `= delete` function is never
  the target: on leveldb, 99 pointer comparisons that were edges to
  `operator==` / `operator!=` are gone. A definition written out of its class
  (`Status::operator=`) no longer reads its own name as a value: 81 edges from
  a method to itself gone on cpr, 17 on leveldb. Twelve C++ cases named an
  edge to a definition by a bare name their own wrong reading also matched;
  they name it by file now.
- **C# calls Roslyn contradicted** (the same run: 210 wrong edges to 191,
  precision 98.5% to 98.6%; five conformance cases). An override is no
  candidate where its type declares another member of the name, so
  `Equals(other)` written in `override Equals(object)` is `Equals(Token)`,
  no longer the override itself; an argument declared with a predefined type
  (`object obj`) fits no parameter of a project class that declares no
  conversion from it (`base.Equals(obj)`); an extension called as the static
  method it is (`Delim(source, ",")`) takes its receiver as an argument; and
  an extension is no longer guessed by its name for a receiver whose declared
  type cannot be the one it is written for (`value.TrimEnd()` on a `string`
  beside `TrimEnd(this StringBuilder)`) or for arguments it cannot take.
- **A C# name converted or declared is no method group.** `(Parsed<T>)result`
  and the name a `var` declares wrote a `uses` edge to the type of the value;
  a method-group reference is kept only where it names a method.
- **An `UPDATE` or `REPLACE` at the very start of a string is read as SQL**
  (native engine 0.5.83). The reader took a literal's prefix letters off
  (`f"…"`, `rb'…'`) and went on past the quote, so a statement that begins with
  one of `r f b u` lost its first letter: `"UPDATE orders SET status = ?"` and
  `"REPLACE INTO orders …"` were no statement, and their function had no
  `writes` edge to the table. `INSERT`, `SELECT` and `DELETE` were read, and so
  was an `UPDATE` after a space or a newline. Letters are now a prefix only
  before the opening quote. A project that updates its tables gains those
  `writes` edges, and with them the coupling pairs and `couples_with` edges of
  the writers: on Django's sources 4 edges and 2 tables (`schema_node`,
  `sqlite_sequence`), on goose, datasette and sqlite-utils 2, 2 and 1, every
  one a real `UPDATE`. The engine's version keys the facts cache, so the first
  `update=True` after the upgrade reads every file again.
- **`graphlore_package_apis`: a JavaScript / TypeScript workspace's own
  packages are first-party.** The tool had no rule for JS / TS, so a package of
  the repository imported by its published name was listed as external: in
  zod's repository `zod` was the first row, 176 of the 235 importing files
  being under `packages/zod/` itself. The `name` of each `package.json` at or
  above a JS / TS file of the graph (the root's and each workspace package's)
  is now the project's own: an import of that name, of a subpath (`zod/v4/core`)
  or of a scoped name (`@scope/name/sub`) goes to `first_party_skipped`. It
  counts from any package of the workspace, not only from the package itself,
  whatever the dependency is written with (`workspace:*`, a version range): it
  is the project's code either way. One exception keeps a real dependency
  listed: where the nearest `package.json` that lists the name fetches it from
  elsewhere (`"zod": "npm:zod@3"`, a tarball's URL, a git host), the import is
  that package for the files under it; a dependency under another name
  (`zod3: npm:zod@~3.24.0`) was never affected. A manifest under
  `node_modules`, the output directory or a vendored directory is not read,
  and a package with no JS / TS file in the graph is not seen. On zod: `zod`
  and `@zod/mini` are skipped, `vitest` is the first row, `zod3`, `zod4` and
  `zod443` are listed as before, and the reply at `limit=1` (47 KB of `zod`'s
  own names) is 1 KB.
  `package=` with a first-party name says so (`code: "first_party"`) instead
  of "No external package". A JS / TS file no longer takes a Python module of
  the project (a root `utils.py`) as its own `utils`.
- **`graphlore_package_apis` without `package=` fits the 35,000-character
  reply limit.** A row listed its `symbols` and `qualified_paths` whole,
  whatever `limit` said: 47 KB for `limit=1` in zod's own repository, where
  235 files import `zod` by name (44 KB of it the one row's qualified paths),
  and nothing said a list was long. The reply is now measured as the
  `package=` form is and each row's lists are cut until it fits, the paths
  first, keeping the ones most files use: a cut row carries
  `symbols_left_out` and `qualified_paths_left_out`, the reply `packages_cut`,
  `truncated` and a `hint` (pass `package=` for one, or narrow with `scope=`).
  A larger `limit` is a larger budget, and a reply that already fit is
  unchanged. The polyglot audit raised it as `REPLY-TOO-LARGE`.
- **`graphlore review --fail-on cycle` no longer passes a loop closed inside a
  group that was already cyclic.** A cycle group is a strongly connected
  component, and the review asked only whether an import of the one loop it
  names was on a changed line: when the change made the group larger or added
  a second loop to it, that loop was usually the old one, the report said
  "already there" and the gate did not fire. A group is now `introduced` when
  the change wrote an import that lies on one of its loops: an import between
  two of its files, of a kind its tier counts (module-level for `runtime`),
  with every such import from the one file to the other on a changed line.
  The loop shown goes through that import, and the report says where it is
  written (`sites` in the JSON). An import inside a function or under
  `if TYPE_CHECKING:` on a changed line no longer marks a runtime group
  (it did, when it sat on the named loop), nor does a second import of a file
  the importer already imports on an unchanged line; an import that closes a
  runtime loop marks the runtime group, not the deferred group around it.
- **A call the project's method cannot take, in a class with a library
  base, is the library's** (native engine; Java, Kotlin, C#): where the one
  method of the name has another number of parameters than the call writes
  arguments and the class (or a base of it) extends a type the project does
  not define, no edge is written. quarkus-realworld's `count("upper(slug)",
  slug)` beside its own `count(List, List, List)` is Panache's
  `count(String, Object...)`.
- **`benchmarks/oracle_typescript.py` / `oracle_scip.py` leave a read made
  through an accessor call unjudged**: Lombok's `getSlug()` writes a `reads`
  of the field, but the name written is the generated getter's, which no
  source defines; those 41 rows were counted wrong. quarkus-realworld's
  precision reads 99.0%.
- **`graphlore_package_apis` reads a Rust file with its crate's default
  features on**, as a build does. A Rust file's imports under
  `#[cfg(feature = "…")]` counted as absent even when the crate's `default`
  turns the feature on (`use serde_json::Value` under ureq's `json`). The
  engine's Python API takes the features (`file_facts` / `api_uses`
  `features=`, and `default_features(cargo_toml)`), and `apis.py` reads them
  from the nearest `Cargo.toml` with a `[package]`, cached on its
  modification time; an engine older than this one reads every feature as
  off, as before. `benchmarks/positions.py` reads Rust files the same way.
- **A Java overload taken by a variable's primitive type** (native engine).
  A parameter written `long` or `boolean` has no type path, so a variable
  passed for it fit every primitive overload alike and each became an
  `INFERRED` guess (gson's `JsonWriter.value`). Java has no user-defined
  conversions, so a variable's argument is read against the written type
  too, by the phases of JLS 15.12.2: its own type, then the nearest widening
  (`int` to `long` before `float` and `double`), then boxing; a boxed
  `Integer` is a `Number`. A JDK method of one result type called on a value
  the project does not type gives its argument that type (`isPresent` a
  boolean, `length` an int), and `BigDecimal` / `BigInteger` / the atomic
  numbers are `Number`s. scip-java on gson: 44 fewer wrong edges.
- **An annotated definition's line is the one it is written on** (native
  engine and `spans.py`). In Java, Kotlin, Scala, C#, PHP and Swift the
  grammar puts `@Entity` / `[Serializable]` / `#[Attr]` inside the
  definition's node, so `source_location` and every `file:line` named the
  first annotation, where Python's decorated `def` names its own line. The
  definition line is now past them (`region_start` still starts at the first
  annotation). A SCIP index names the class's own line, so a class with four
  annotations or more (Lombok, JPA, Spring) now meets its node:
  scip-java on quarkus-realworld, precision 82.6% -> 93.4%.
- **A C# argument converts to `object` again** (native engine). A rule of the
  unreleased C# work ruled out an overload whose parameter is `object` (or a
  type parameter) for an argument typed `string` or `int`, so `p.M(s, 1)` went
  to the three-parameter `M(string, object, int)` and restsharp's
  `new BodyParameter(body, contentType)` called no constructor. A reference
  conversion or boxing to `object` is applicable (C# §10.2.8–9); the
  conformance cases `overload-reference-conversion-to-object` and
  `constructor-reference-conversion-to-object` hold it.
- **Rust graphs no longer regress against the published engine 0.5.81**
  (native engine 0.5.82). On ripgrep, read against
  rust-analyzer's SCIP index, precision is back to 99.7% (it had fallen to
  96.6%) and recall is 87.3% (73.4%; the published wheel gives 85.9%); on
  ureq recall outside `#[cfg(feature = "…")]` code is level with the wheel.
  A crate that writes `edition.workspace = true` takes the workspace's
  edition instead of being read as edition 2015 (which turned `use globset::Glob`
  into a crate-relative path and sent the name to a namesake in another
  crate); an edition 2015 `use b::X` whose `b` the crate root lacks is the
  crate b; `use super::*` and `use super::Thing` in `mod tests` see the
  parent's items again, private ones included; an enum variant has its
  enum's visibility; each inline module keeps its own `use` of a name the
  file also imports; a method of an inherent `impl T` below an
  `impl Trait for T` is no trait method; a private item is visible in the
  descendant modules of other files; a trait brought by a glob, a prelude
  trait (`From`, `Clone`, `Iterator`, …) and the trait of a `dyn Trait` or a
  bound count as in scope; `dyn Fn(&A) -> B + Send` keeps its types; a module
  path's names are modules before a function of the name (`use
  crate::agent::Agent` beside `pub fn agent()`). An import's position is now
  kept in the facts cache (cache format 12), so an update scopes imports as a
  full build does. Eleven Rust conformance cases hold the rules.
- **A SCIP document of a dotfile keeps its dot.** `.prettierrc.js` was read as
  `prettierrc.js`, a file the project does not have, so its uses were never
  checked against the source.
- **A SCIP member is not a namesake outside its type.** A symbol of a type's
  member with no node of its own (Go's embedded field `util.Base` of `Svc`)
  was matched to a definition of the name a few lines away (`var Base`), and
  its uses became edges to that. A node off the symbol's line is the member
  only when the type holds it.
- **The server's instructions and tool descriptions no longer promise
  read-time call resolution.** They said the node-centric tools also read
  `mod.func()` calls resolved from the source; since that went, they read the
  graph's edges plus what a SCIP index confirms or adds. The instructions,
  the descriptions of `graphlore_neighbors` and `graphlore_tests_for`, the
  skill and the documents (README, concepts, configuration, tools, review)
  say so, and none still says a graph graphify wrote is read.
- **The exploration skill's calls are the tools' own** (`skills/graphlore-explore`,
  shipped by every plugin): `graphlore_fetch(["<node>"])` takes a list and
  `graphlore_skeleton` one of `file=` / `node=` / `community=` (the skill wrote
  both with a bare string, which the schema refuses); `strict` is named for
  `graphlore_impact` and `graphlore_tests_for` only; "165+ languages" is the 14
  the engine builds; the route frameworks are those of all 14. It now says
  what to do on `code: "project_unknown"` (a plugin of Codex or Copilot CLI),
  where a SCIP index goes and what it adds, that `.graphlore-layers.json`
  holds the layer rules for `graphlore_layers`, `graph.html` and `graphlore
  review`, how to run `graphlore review`, and what the hooks' `graphlore:`
  notes mean.
- **`graphlore_routes`' description and the server's module docstring name
  what is read**: the frameworks of all 14 languages (the description listed
  nine), `graphlore_path` as the most certain path, the modules there are.

### Changed
- **graphlore needs graphlore-engine 0.5.83** (`graphlore-engine>=0.5.83,<0.6`;
  the floor was 0.5.79). What this release reads is what that engine writes:
  the definition line past annotations, attributes and decorators, which
  `spans.py` and the engine must agree on for a node to find its span, a
  workspace of several repositories, a Rust crate's default features for
  `graphlore_package_apis`, and the C and C++ work above. An upgrade from
  0.9.0 installs it; with an older engine the annotated definitions of Kotlin,
  Scala, Swift, C#, PHP and Java had one line in the graph and another in the
  span engine.
- **`graph.html` is rebuilt as a workbench that shows every whole-graph answer
  graphlore has.** The page a build writes had the graph, a node's impact and
  five kinds of finding; most of the tools' output was not in it.
  - *Layout.* Sections on the left, a drawing and a table of the same rows in
    the middle, the details of what is selected on the right. A row selected in
    the table is selected in the drawing and the other way round; the table
    sorts, filters and is walked with the arrow keys (`role="grid"`). On a
    phone the sections are a bar at the foot and the table and details a sheet.
  - *Sections.* **Map** (communities, nodes, files), **Findings** (surprising
    links, unreferenced code, files that change together, same names, identical
    bodies), **Rankings** (PageRank, betweenness, degree), **Structure**
    (cycles; bridges and cut points between files, directories or nodes; layer
    violations where the repository has a `.graphlore-layers.json`),
    **HTTP & State** (routes with their callers and handlers, shared state with
    writers, readers and the pairs with no call path, state nodes),
    **Packages** (each package, the files that use it, what they take) and
    **Health** (the lint, freshness as of the build, the build's numbers).
    They come from the tools' own functions, so the page and the tools agree; a
    list that is cut says how many of how many and copies the call for the rest.
  - *A node.* Its neighbourhood (1–3 hops), its impact (`I`), its tests (`T`)
    and a path to another node (`P`) are worked out in the page, as
    `graphlore_neighbors`, `graphlore_impact`, `graphlore_tests_for` and
    `graphlore_path` work them out; tests hold each equal to its tool on every
    node, and on a project with a SCIP index the page walks the edges the index
    confirmed, added and contradicted. The details list every edge with its
    relation, context, line and when an import runs, and the findings the node
    is in.
  - *Getting around.* `/` or Ctrl-K finds a node, a file, a community or a
    command (every match is ranked and counted, the best 40 listed, where the
    search stopped at the first 400 it met); the address
    keeps the section, the selected row, the sort and the filters
    (`#f=<section>.<tab>`, `#t=<id>`, `#p=<id>&to=<id>` beside `#n=`, `#c=`,
    `#i=`; links to the old `#f=cycles` and its like still open); light, dark
    or the system's theme; shapes and line styles repeat what colour says.
  - *Size.* A drawing holds 400, 2,000 or 10,000 nodes (it held 400): the
    layout's repulsion goes through a grid and gives the same positions as pair
    by pair. On Django (77,854 nodes) the page is ready in 0.7 s, a layout step
    of 2,000 nodes takes 5 ms and one of 10,000 nodes 40 ms.
  - *The viewer.* A graph.json opened in the page has no analysis: the map, the
    node views, routes, state nodes, the degree ranking and the lint work there,
    and the other sections say they come with a build.
  - *What it costs a build.* The analysis is worked out at every build, with no
    setting. Measured with `benchmarks/viz_cost.py`, first build of a process
    and then with the per-file caches of a running server warm: httpx (2,148
    nodes) 1.3 s / 0.6 s, graphlore itself (6,229) 15.9 s / 3.2 s, Django
    (77,854) 58 s / 39 s, where the page before took 0.5 s, 3.0 s and 20 s.
    The page grows by its own code (84 KB to 200 KB) and by the analysis (92 KB
    on httpx, about 350 KB on Django, of a 21 MB page).
  `benchmarks/viz_page.mjs` opens a page in Chromium and checks every section,
  the node views, the address on a reload, pointer and keys, the phone sheet,
  the dark theme, and that the page logs no error and makes no request.
- **Java: names of two kinds, `case` labels and annotation elements**
  (native engine): a field beside a method of its name (`int size;` and
  `int size()`) is a node of its own, and a name used as a value or passed
  as an argument is the field, a name called the method; `case RED:` in a
  switch on an enum reads the enum's constant, whatever field of that name
  the class has (a constant expression's bare name is still read); an
  annotation element's type is a use of it (`Mode mode() default …`) and
  the names of an element value are read (`@Ann(MAX)`). The Java cases of
  `benchmarks/conformance.py` hold 180 of 180, every case of every
  language 1997 of 1997.
- **TypeScript's inference, contextual typing and overloads** (native
  engine): an alias of an object type is a type of its own (`type Box<T> =
  { item: T }`: `b.item` of a `Box<Repo>` is a `Repo`), a mapped type or an
  index signature in an alias gives its element (`b["x"]`), a tuple
  parameter's element is the one its index names (`p[1]` of `[Repo,
  Other]`); a callback's untyped parameter takes the type the called
  function declares for it, and an object literal method assigned to a
  declared interface takes the interface member's parameter types; `const
  Maker = class { … }` is the class `Maker` (`new Maker().make()`); a
  generic call's result is the type argument written (`make<Repo>()`) or
  the argument's type (`identity(new Repo())`, `first(repos)`); of
  overload signatures the first the arguments do not rule out gives the
  result (`pick("a")` the `string` overload's); and `export as namespace
  Lib;` makes `Lib.f()` in a script the module's `f`. The TypeScript cases
  of `benchmarks/conformance.py` hold 234 of 234 (from 222).
- **TypeScript's narrowing, unions and structural types** (native engine):
  a member of a union parameter is each type's that has it (`x.find()` of
  `Repo | Other` names both), an intersection's member is the type's that
  declares it; `if (x instanceof Repo)` narrows the branch, a negated test
  whose branch returns narrows the rest of the block, a type predicate
  (`x is Repo`) and an assertion function (`asserts x is Repo`) narrow as
  the compiler does, and an assignment narrows to what is assigned. An
  object literal's properties, shorthands and spreads are members
  (`o.repo.find()`, `{ ...s }`, `this` in a literal's method); a binding
  pattern of a parameter is typed by the type it is written with; a
  parameter's default value types it; `typeof handlers` is the value's
  type and a use of it; `Svc['repo']`, an index signature (`d['x']`),
  `r["find"]()`, an interface's properties (optional ones included), a
  generator's element (`Generator<Repo>`, `Iterable<…>` and the rest), a
  call or construct signature (`m(1)`, `new c()`), an IIFE's parameter
  (its argument) and a type parameter bounded by another (`U extends T`)
  are followed; a decorator factory (`@color("red")`) is called. `infer U`
  and a mapped type's key are no references. 37 more of the open
  TypeScript cases now hold (1981 of 1997 overall).
- **TypeScript's modules, merged declarations and scopes** (native engine):
  a tsconfig's `paths` take the exact pattern, else the longest prefix, and
  are read through what the tsconfig `extends` (`tsconfig.base.json` and
  its kind are read as manifests); package.json `imports` (`#internal/*`)
  of the nearest package above the importer; a directory with a
  package.json is its `types` / `typings` / `module` / `main` before its
  `index`; `./m.mjs` names `m.mts` (`.cjs` `m.cts`, `.js` `m.ts`) before any
  other; `declare module 'x' { … }` written in the project answers an
  import of `x` before any file; `import('./m').Repo` written as a type is
  m's Repo. The global scope is every script's top level and what
  `declare global { … }` declares (`declare var d3: D3.Base` included);
  interfaces merge across script files, a class merges with the interfaces
  of its name, and `declare module './observable' { interface Observable
  … }` adds to that module's class. An instance has no static member
  (`r.find()` of a `Repo` with a `static find` is the base's instance
  method; `this` in a static method or block is the class) and a static
  method overrides nothing; `export { helper as y }` makes the module's y
  helper while the file's own y stays its own; a namespace's `const` is a
  member, no block local; an enum's members are bare names in it; an
  alias of one type (`type R = Repo`, `Animal & { … }`, `new () => Repo`)
  has that type's members; `kind: ShapeKind.Circle` uses the enum;
  `function f(this: Repo)` types `this`; `set(): this` is the type it is
  called on; `super(…)` calls the base's constructor; a `for … of`
  variable is in force in the loop's body. 38 of the open TypeScript cases
  now hold (1944 of 1997 overall).
- **Python bindings and the special methods the language calls** (native
  engine): a walrus (`(h := Maker())`, inside a comprehension too), a `del`
  target, an annotation with no value (`conf: Maker`) and a name a `case`
  pattern captures are locals of the function; a comprehension's target is
  its own name, out of force in its first iterable and gone after it;
  `with M() as r` is what `M.__enter__` returns (`__aenter__` under `async
  with`; the manager itself when its class declares none, and `self: T -> T`
  or `-> typing.Self` the manager's type); `case Circle() as c` is a Circle.
  The special methods Python calls without their names are calls: `a + b`
  is `__add__`, else the right operand's `__radd__`, `a += b` `__iadd__`,
  else `__add__`, comparisons, unary operators, `x in a` `__contains__`,
  else `__iter__`, else `__getitem__`, `a[i]` `__getitem__` /
  `__setitem__` / `__delitem__` (never `Stack[int]`), `for` and a
  comprehension `__iter__` / `__aiter__`, `await x` `__await__`, and a
  typed instance called its class's `__call__`; each only where it is a
  method of the operand's type. What they give types what follows: the
  element an `__iter__` / `__aiter__` declares (`-> Iterator[Repo]`), what
  `__getitem__` or `__add__` returns, an awaited `async def`'s annotation,
  an `AsyncIterator[T]` / `Generator[T, …]`'s `T`, a slice of a list, the
  element of `enumerate(xs)`, `a, b = A(), B()` part by part and the names
  of `first, *rest = xs`. 36 of the 65 open Python cases hold (1790 of 1823
  in all); against scip-python httpx's recall goes from 92.8% to 93.1%,
  click and fastapi-template are unchanged, precision too.
- **Python's class bodies, def headers and `type` statements** (native
  engine): a def's decorators, annotations and default values are read where
  the `def` is written, so in a class body they name the class's own
  attributes, nested classes and functions (a PEP 695 type parameter only in
  the annotations); a lambda's defaults are read outside it; what is written
  directly in a class body sees the class's names once their statement has
  run, a comprehension's first iterable too, while its element, a lambda's
  body and a method's body do not. A class subscripted by its name
  (`Stack[int]()`, `class Sub(Base[int])`) is the class. `type Items[T] =
  …` (3.12) is a type alias definition, and a module's type alias is the
  source of the types its value names.
- **Python's remaining binding rules** (native engine): a string annotation
  (`x: "Later"`) names its class; member lookup follows the C3 order
  (`D(B, C)` with `B(A)`, `C(A)`: C's method before A's) and then the
  metaclass (`class C(metaclass=Meta)`); `__class__` in a method is its
  class; a private `__name` overrides nothing; a `global` in an enclosing
  function makes the name the module's in the functions inside it; a
  package (`pkg/__init__.py`) comes before a module of its name; `pkg.m.x`
  through `import pkg.m` is a read or write of `x`; a keyword argument's
  name is no use of a function of that name; `case consts.LIMIT:` reads the
  constant, `case shapes.Circle():` names the class, and `case Holder(a,
  b):` gives `a` and `b` the attributes `__match_args__` lists. Every one of
  the 177 Python cases holds (1819 of 1823 in all); against scip-python
  click's recall goes from 91.3% to 92.1% and httpx's to 93.3%. click's
  precision reads 97.7% (from 97.8%): its six new "wrong" rows are the
  `click.INT` reads `import click` now gives, the right definition, which
  scip-python names `click.types/INT#` where a test reads it and
  `src.click.types/INT.INT.` where it is defined.
- **Java scopes, arrays, `var` and inheritance from the sweep's cases**
  (native engine): a Java local holds from its declaration to the end of its
  block, a `for` variable in its loop, an enhanced `for` variable in the body
  only, an exception parameter in its catch block and a resource in its try
  block; a pattern variable holds where its match is true (the `if` or `?:`
  branch, the case rule; negated, the `else` branch or after the `if`); `xs[i]`
  and `Item r[]` give an element of the array, `var x = new T<…>()` and
  `try (var r = open())` the type of the value; a subclass inherits no
  `private` member and an implementing class no `static` interface method.
  A lambda's untyped parameter is the parameter of its target's one abstract
  method (a declared local's type, a JDK `Function<A, R>`'s `A`, the
  method's result for a `return`, the parameter of the call it is passed
  to); of two interfaces' default methods the subinterface's is called;
  `Outer.super.m()` is the superclass's and `super.f.m()` a member of the
  base field's type; an enum constant's arguments pick its constructor; a
  multi-catch parameter has its alternatives' shared members. `try (res)`
  reads the variable it names; `(c ? a : b).m()` is the branches' type's
  member; a record's components are its fields and accessors, and
  `o instanceof Holder(var r)` types `r` by the component; a local class is
  a name from its declaration on; a field a local or anonymous class
  inherits hides the method's local around it; `lib.Consts.MAIN.go()` and
  `Outer.Inner.go()` (a field beside a member class) go through the field;
  `outer.new Inner()` is the member class of `outer`'s type;
  `((A & B) o).m()` and `<T extends C & I>` have the members of each type;
  `permits` names types; `new Object() { void hi() {} }.hi()` is the
  anonymous class's method. A variable arity method is a fixed arity method
  of an array before its arguments are taken as elements (`m(null)` is
  `m(Object...)`, `h(x)` is `h(Object)` beside `h(Object...)`, and of
  `f(Base...)` and `f(Sub...)` the subtype's is called); an `Integer` passed
  to `g(long)` and `g(double)` unboxes and takes the nearest widening; a
  method named like its class (`int Box()`) is no constructor of `new Box()`.
  65 of the 69 open Java cases hold (1694 of 1698 in all).
- **Java overloads by typed literals and JDK values** (native engine): a
  floating literal is a `double` (`1.0f` a `float`, `5L` a `long`), a cast to
  a primitive is that primitive, a JDK class's constant or static method has
  its type (`Double.NaN`, `String.valueOf(x)`, `Double.valueOf(x)` a
  `Double`, so a `Number`), and a JDK method on a receiver written as a JDK
  type gives its result (`OptionalLong.orElse`, `AtomicBoolean.get`,
  `Class.getName`): each takes the overload JLS 15.12.2 picks for it, where
  the overloads used to tie. On gson, measured against scip-java, the wrong
  `INFERRED` call edges fell from 262 to 182. A JDK generic's member gives its
  written type argument (`Map<K, String>.get` a `String`, `Map.Entry<String,
  Elem>.getValue` an `Elem`, `Iterator<?>.next` an `Object`), an element of a
  primitive array its primitive, a project method the type it writes as its
  result (`Number`), and another JDK class's static method a value of no type
  of the project (`Calendar.getInstance()` takes `toJson(Object)`, not
  `toJson(JsonElement)`): 117 left, gson's precision 99.0%. A JDK type is a
  value of its supertypes and of no other JDK type (`getClass()` a `Class`, so
  a `Type`, never an `Appendable`; a `StringReader` a `Reader`, never a
  `String`), a `String` method gives a `String`, a signed literal is that
  literal, an array no type of the project, and `null` takes the most
  specific reference parameter (JLS 15.12.2.5): 56 left, 99.5%.
  A lambda fits a functional interface whose one method takes as many
  parameters and gives what its body can (a block with no `return x;` only a
  void one, an expression that is no statement only a value one), and of a
  body that is either, the method that gives a value is the more specific:
  `transaction(() -> em.find(…))` is `transaction(Work<T>)`, not
  `transaction(Runnable)`. quarkus-realworld's precision reads 99.6%. The facts
  cache's format is 13, so an update reads Java files anew.
- **`benchmarks/oracle_scip.py` judges a construction as the graph writes
  it**: at `new X(…)` the index names the constructor, and the graph's call
  of the class `X` there was counted wrong; the class now answers too. gson's
  precision reads 98.6% (93.6% before, of which 637 rows were this).
- **A module of test support is test code** (`graph._is_test_path`, the
  native engine's `is_test_path`, the viewer): a path part or file name that
  ends in `TestHelpers`, `TestHelper`, `TestSupport`, `TestUtils` or
  `TestUtil` after a lowercase letter or a dot (swift-argument-parser's
  `Sources/ArgumentParserTestHelpers`) is test code, as one ending in `Tests`
  already was.
- **Edges a SCIP index adds to a field or variable are one per relation.** A
  definition that both reads and writes it gets a `reads` and a `writes` edge
  (it had only the first use's), and a use the index itself marks a write is a
  `writes` edge. `resolved_edges.precision.added` counts the edges, so it is a
  little higher than before on such projects.
- **The Action's description fits the GitHub Marketplace** (`action.yml`):
  115 characters instead of 219, under the Marketplace's 125. `docs/review.md`
  pins the Action to `v0.10.0`.
- **The benchmarks run on the native engine's graphs only.**
  `benchmarks/polyglot.py` builds and reads `graphlore-native/` in each clone
  (`--engine` takes `native` alone; `--setup` only fetches the pinned
  commits), no longer counts rejected imports or calls the removed
  `graphlore_add`, and `benchmarks/results-polyglot.json` is the baseline of
  both sets, 45 repositories, measured with engine 0.5.82.
  `benchmarks/multilang.py` takes its six libraries from that same corpus
  (`--root`, the audit's pinned commits) and measures `graphlore_locate` on
  the built-in index; it needs neither graphify nor semble.
  `docs/benchmark.md`, `docs/benchmark-polyglot.md` and the README's
  benchmark section are written from these runs.
- **C#'s binding and overload rules are covered end to end** (native engine
  0.5.82): all 397 C# conformance cases hold. Member lookup now respects static
  versus instance receivers, overrides and inaccessible candidates; overloads
  use argument types, passing modes, generic constraints, `params` expanded
  form and null conversion specificity. Generic results are inferred from
  direct, interface and array arguments; deconstruction retains tuple,
  `Deconstruct` and explicitly declared element types. Method groups, `nameof`,
  events, attributes, extension receiver conversions and namespace priority
  resolve to their declared targets.
- **Rust block items keep their lexical scope.** An item declared in an inner
  block is no longer a candidate outside it, and an impl in that block resolves
  its methods against the same-named type declared there rather than the
  module's type. Such an item also shadows the enclosing function's same-named
  generic parameter. Block-local consts and statics shadow module items only in
  their block, and a block used as a value retains its final expression's type.
- **Rust glob imports respect module scope and visibility.** Private items and
  named imports no longer leak through a glob into another module, while
  descendants still inherit them through `use super::*` and public glob
  re-exports continue to resolve. Imports and globs are confined to their
  inline module, and an inaccessible glob name cannot become a project-wide
  name-only guess. A glob in an inner block takes precedence over the module's
  named import without changing resolution outside that block. At module level,
  a named enum-variant import takes precedence over a same-named struct brought
  by a glob. A glob of an enum also binds its unit variants in value and pattern
  positions, using the enum's visibility rather than a default child-private flag.
- **Rust inline modules do not inherit parent items implicitly.** A project type
  that shadows a prelude name resolves in its own module, while an inline child
  without an import retains the prelude meaning. Glob imports and macro-call
  sites keep their existing parent-scope behavior.
- **Rust trait method lookup respects imports and inherent visibility.** Named
  and `as _` trait imports bring only their trait's methods into scope, block
  imports end with their block, and an imported blanket trait's short default
  method is retained. A private inherent method is callable in its own module
  and descendants but no longer hides an accessible trait method elsewhere.
- **Rust qualified paths retain their trait and associated type.** `<Type as
  Trait>::member()` selects that trait's impl rather than an inherent or
  unrelated trait method, and `<Type as Trait>::Out` resolves to the
  associated type named by the selected impl.
- **Rust trait objects keep their principal trait.** Parenthesized `dyn Trait +
  AutoTrait + 'static` types resolve `Trait`'s methods rather than treating an
  auto trait or the lifetime as the value's type.
- **Rust generic defaults bind omitted type arguments.** `Holder<T = Config>`
  used as plain `Holder` gives fields of `T` Config's members, while an explicit
  `Holder<Other>` still selects Other. Cached facts record defaults separately
  from trait bounds (cache format 11).
- **Rust expression values and assignments retain their semantics.** A field of
  a parenthesized struct literal resolves through the constructed type, `?` on
  `Result` calls the `From` impl of the function's declared error type, and
  struct-destructuring assignments write the value places without reading them
  or mistaking field labels for same-named statics.
- **Rust disabled feature items stay out of name resolution.** The features
  on are those a build with no flags turns on: `default` in the crate's
  `Cargo.toml` and every feature a feature on lists (`dep:x` and `x/feat`
  turn on none of the crate's own). A definition under
  `#[cfg(feature = "…")]` of a feature that is off emits no node, import or
  reference, and one under `#[cfg(not(feature = "…"))]` of a feature that is
  on emits none either. A change to the `default` list reads the crate's
  files again on an update. On ureq, read against rust-analyzer, recall goes
  from 76.2% to 78.3% (156 more right edges; precision 98.6%).
- **Rust module aliases keep their target's lexical scope.** `extern crate
  self as demo` and `use super as parent` resolve through the crate root or
  parent module without treating an inline child's items as root items. A tuple
  struct reached through a renamed import also retains its constructor call.
- **Rust associated constants retain their impl owner.** `Self::LIMIT` and
  `Type::CONST`, including path patterns, resolve to that type's constant,
  while a bare `LIMIT` in an impl method remains the module-level constant.
- **Rust function values use the named item.** `Type::method` produces an
  `indirect_call` of that type's function, and a bare module function assigned
  to a local is referenced without guessing a same-named method.
- **Rust type aliases expose their underlying collection and members.** Iterating
  `type Repos = Vec<Repo>` yields `Repo`, and an associated-function path through
  an alias reaches the aliased type. Methods declared by `impl Alias` retain the
  source-written owner while resolving through the alias.
- **Rust closure calls retain their result type.** Calling a local that holds a
  closure resolves members on the value of its expression or block body; the
  local itself remains callable rather than being typed as that result.
- **Rust standard `Box::new` retains the boxed value's type.** Dereferencing its
  result reaches that type's methods; a project's own `Box` keeps its declared
  return type instead.
- **Rust user-defined `Deref` chains expose their targets' members.** Associated
  type aliases are indexed with their impl owner, method and field lookup walk
  repeated targets, and a wrapper's own methods retain priority at each step.
- **Rust impl associated types type expression results.** A method returning
  `Self::Item` resolves the alias in its impl's scope and unwraps its concrete
  type; indexing a project type uses the `Output` alias of its `Index` impl.
- **Rust `where` predicates supply methods beyond bare type parameters.** Bounds
  on `Wrapper<T>` and `T::Item` resolve the bound trait's members, a call result
  typed `Self::Out` inherits the predicate on `S::Out`, and `where Self: Shape`
  exposes the supertrait in a trait's default body.
- **Rust blanket impl methods respect their receiver's bounds.** A method from
  `impl<T: Show> Describe for T` resolves to `Describe` for implementing types,
  while inherent methods keep priority and a receiver that does not satisfy the
  bounds is not linked by a name-only fallback.
- **Rust inherent impls match the receiver's type arguments.** Typed locals and
  parameters select the method of `impl W<String>` or `impl W<i32>` that their
  written instantiation names, using the same candidate choice as turbofish.
- **Rust array values expose their element and slice methods.** List and repeat
  literals type indexed elements without treating the array as one element;
  method lookup's final array-to-slice unsize selects only the matching `[T]`
  trait impl. Constructed impl owners now retain their implements references.
- **Rust parenthesized field calls stay field reads.** `(h.run)()` reads the
  function-pointer field rather than calling a same-named method; `h.run()`
  retains its ordinary method-call behavior.
- **Rust receiver mutability participates in method lookup.** A shared trait
  method taking `&self` is found before an inherent method taking `&mut self`;
  other inherent-method priority remains unchanged.
- **Rust tuple expressions retain their part types.** Tuple literals type local
  fields and destructured bindings by operand position, and a numbered field of
  a returned tuple selects that part of the callable's declared result.
- **Rust self-imports keep value and type namespaces distinct.** After
  `use bar::foo::{self}`, a local `fn foo` answers `foo()` while the imported
  module still answers `foo::g()`; ordinary named-import shadowing is unchanged.
- **Rust 2015 paths start at the crate root.** Plain `use` and glob paths no
  longer prefer an inline module's namesake, and `::foo()` retains its global
  root marker through reference extraction.
- **Rust `#[path]` declarations select their actual module files.** Direct and
  inline-module declarations use the explicit path, including a `cfg_attr`
  whose empty `any()` / `all()` predicate is known without a build configuration;
  a conventional namesake file is no longer selected instead.
- **Package-API extraction uses the native engine.** Non-Python source readers
  in `apis.py` no longer maintain a second tree-sitter backend: `engine/src/api.rs`
  turns the engine's own import and reference facts into package symbols and
  qualified use paths.
- **Native route queries no longer scan source candidates.** On a native graph,
  `graphlore_routes` reads only the graph's route nodes and does not walk the
  project for legacy route-only files.
- **The `trace_bug` prompt starts from `graphlore_locate`.** It named
  `graphlore_search` first wherever both were registered, so on the default
  surface a symptom written in plain words was looked up by node name. The
  prompt now says what the server's instructions and the skill say: locate
  for a behaviour (and read its hidden links), search where locate is not
  registered.
- **The agents guide names `graphlore_routes`** (`graphlore agents-md`, the
  Gemini extension's context file): "which code a URL reaches and who calls
  it", on a toolset that has the tool.
- **The viewer's demo on GitHub Pages is the sample application**
  (`.github/workflows/pages.yml`): `viewer/demo.html` is the `graph.html`
  that `graphlore_build` writes for `examples/storefront`, built at deploy
  time by the native engine, with its findings (cycles, layer violations,
  shared state, routes) and each node linked to its lines on GitHub. It was a
  graph the graphify CLI had built of a test fixture. The site is published
  again when `pyproject.toml` or the sample application changes.
- **`graphlore-engine`'s page on PyPI says what the engine is**
  (`engine/README.md`, the package descriptions): graphlore's extractor, not
  an experiment behind `GRAPHLORE_ENGINE=native`, with what it resolves, the
  3,166 of 3,575 rule cases that hold and the compilers it is checked against.
- **The documentation describes one engine.** The README (routes in all 14
  languages, 45 audit repositories, SCIP, no "without the engine" case, the
  Graphify FAQ), `docs/tools.md`, `configuration.md`, `concepts.md`,
  `comparison.md`, `native-engine.md` (a summary of where the engine stands,
  the route and resource tables with what 0.10.0 reads, the roadmap) and the
  benchmark pages no longer speak of graphs graphify wrote or of import edges
  being rejected, and say which of their numbers were measured before 0.10.0.
  `.github/copilot-instructions.md` carries the rules AGENTS.md gained since
  (C++, the viewer, the hooks, the sample application), and AGENTS.md the
  workspace rule for git calls. `CONTRIBUTING.md` says to publish the engine
  before a graphlore release that needs it.

### Removed
- **Python 3.10 is no longer supported.** graphlore needs Python 3.11 or
  later (`requires-python = ">=3.11"`); 3.10 reached its end of life in
  October 2026 and its dependencies no longer get fixes there: filelock, which
  the `embed` and `semble` extras bring in through huggingface-hub, publishes
  its security fixes (4.2.1 and later, 17 advisories) for Python 3.11 and up
  only, so the lockfile kept the unpatched 4.1.0 for 3.10. `uv.lock` now holds
  the patched 4.2.10 alone, CI runs on 3.11 and 3.12, and `graphlore setup codex`
  always checks that the TOML it writes parses. The `graphlore-engine` wheel
  is unchanged (abi3, Python 3.10+).
- **Roadmap C: graphify compatibility is gone.** Only the native engine's
  `graphlore-out/graph.json` is read; `graphify-out/` and
  `.graphify_labels.json` are no longer discovered or migrated, and the
  legacy `GRAPHIFY_*` environment variables have no effect.
- **Read-time source resolution is gone.** `resolve.py` no longer adds
  `mod.func()` call or import edges while a query runs; the native engine
  resolves these at build time. A project's SCIP index can still confirm,
  add or contradict edges through `GRAPHLORE_SCIP`.
- **Import-edge rejection is gone.** `ImportChecker` still classifies when
  an import runs, but an edge whose source it cannot match is kept as
  `unclassified`; review and layer replies no longer carry rejected-import
  lists. The unused `GRAPH_REPORT.md` resource fallback was removed too.
- **The figures measured on graphify's graphs are gone from the documents**:
  the README's httpx token table, `docs/benchmark.md`'s "Results on httpx"
  and its comparison with running semble and graphify separately, the
  before / after counts of `docs/benchmark-polyglot.md`, and the four
  hand-made report files that carried only those numbers
  (`docs/benchmark.html`, `docs/benchmark.tr.html`, `docs/benchmark.svg`,
  `docs/benchmark-multilang.svg`). `docs/native-engine.md` keeps its dated
  comparison of the two engines.

## [0.9.0] - 2026-11-29

### Added
- **Precise mode in PHP, Scala and Kotlin** (`conformance.py --scip`):
  scip-php (a `composer.json`, a commit and an install per case), Scala 3's
  own SemanticDB and `semanticdb-kotlinc` 0.6.0 run with the embeddable
  2.2.0 compiler (`SEMANTICDB_KOTLINC_DEPS`), both converted by
  `scip-java index-semanticdb`; the 37 PHP, 37 Scala and 55 Kotlin cases
  hold. The reader takes a case class's companion object as the class, a
  symbol with no definition under a project type or object as no answer
  (`Index.synthetic`: a Scala `export` forwarder, never a library's), and a
  use bound to the implementation of the graph's target (`dispatches_to`)
  as a confirmation (rust-analyzer's trait impls: Rust in precise mode 264
  of 285, from 253).
- **Precise mode in Python and C / C++** (`conformance.py --scip`):
  scip-python (npm) on the 52 Python cases and scip-clang on the 63 C and
  C++ cases, each with a compilation database the case gets; all hold. The
  reader takes scip-clang's symbols: a forward definition (a method declared
  in its class) is one of the symbol's definitions (`Index.decls`), a C++
  `using` declaration defines nothing and its symbol's uses are no answer
  (`Index.aliased`), a `typedef struct { … } name;` is defined where the
  typedef begins, and definitions of one qualified name in one file (the
  branches of an `#if`) confirm one another. On cjson and leveldb 97.5% of
  the edges scip-clang has an answer for go where it says.
- **A Rust type alias is the type it names** (three of the sweep's cases):
  `type Cfg = Config;` has `Config` as its declared type, and a value, a
  struct expression or a path through the alias is the type's. On ripgrep
  (`type Range = Match;`) rust-analyzer finds 15 more edges right and no
  more wrong (9,343 of 9,380).
- **Rust operators are calls of their traits' methods** (seven of the
  sweep's cases): `a + b` is `add` of a's type, `a += b` `add_assign`, `-a`
  `neg`, `!a` `not`, `*a` `deref`, `a[i]` `index`, `==` `eq`, `<`
  `partial_cmp`, kept only where it resolves to a method of the project's
  type (`refs::rust_operator`, context `operator`). Never for `*self`, for
  one of several impls of the trait for one type (the operand types pick,
  which the facts do not say) or for an impl written for a library's type.
- **Rust patterns bind the parts they take** (ten of the sweep's cases).
  A parameter written as a pattern (`(c, _o): (Config, Other)`,
  `Pair(a, b): Pair`), a `let`, `if let` / `while let`, a `match` arm and a
  `for` take the value apart by one walk (`refs::rust_pattern_binds`): a
  tuple's part (of the written tuple type when there is one), a slice's
  element, a struct's field (`Cfg { repo, .. }`, `{ 0: first }`), a tuple
  struct's numbered field with `_` keeping its place, `x @ p` and each side
  of `a | b`. The type a tuple-struct pattern names is no local any more.
- **Rust: the impl a turbofish names, and blanket impls kept off library
  values** (two conformance cases, found by rust-analyzer on ureq and
  ripgrep; `oracle_rust.py`). `RequestBuilder::<WithBody>::new()` is the
  `new` of `impl RequestBuilder<WithBody>`, not of another impl of the type
  (`Def::owner_targs`, `RefFact::path_targs`). A method of an impl written
  for the impl's own type parameter (`impl<'a, M: Matcher> Matcher for &'a
  M`) is no method a library's value is asked (`Def::blanket`): ripgrep's
  `self.regex.find(…)` on a `regex_automata` value names nothing of the
  project now, and a `String`, `Vec` or primitive field counts as the
  library's where the project defines no type of the name. On ureq the
  edges rust-analyzer contradicts fall from 40 to 34.
- **The Rust sweep** (`docs/rule-sources.md`, 'Phase 2b: the sweep'): the
  Rust Reference file by file and rustc's resolver and method probe, 121
  sections, read by a smaller model and checked by cargo, rust-analyzer
  (`verify_cases.py --binding`, `oracle_rust.py --dump`) and the engine. 208
  new conformance cases (285 Rust cases; the engine holds 177, precise mode
  253) and 509 rules in the inventory, every section read. The binding check
  counts a use rust-analyzer binds to the function of an `impl Trait for X`
  as the trait's method, which the graph names.
- **`graphlore-out/`: the output directory under graphlore's own name**
  (release B's last step, `docs/native-engine.md`). Builds write
  `graphlore-out/graph.json` and `.graphlore_labels.json`. A graph in the
  `graphify-out/` of graphify or graphlore before 0.9.0 is still read while
  `graphlore-out/` holds none. The first build moves that folder to
  `graphlore-out/` before it runs, so the facts cache, the communities and
  their saved names carry over, and the build says so. A `graphify-out/` that
  git tracks is left in place: its saved names are copied and the build starts
  afresh. Both names are left out of every walk (the engine's too), and
  `.graphify_labels.json` is read when it is the only file of names
  (`graphlore_set_labels` writes the new one and removes it).
  `GRAPHLORE_OUT_DIR` is used as given, with no fallback and no move. A
  `.gitignore` line for `graphify-out/` now wants `graphlore-out/`; the
  build's note on an unignored output folder says so. Needs graphlore-engine
  0.5.80, which reads both names of the labels file.
- **JS / TS and Ruby names read as their languages scope them** (three
  conformance cases, found by scip-typescript on zod and got and by
  scip-ruby on faraday). A declaration of a JS / TS module (a file that
  imports or exports) is no name of another file unless imported: only a
  script's top level is global (`new Error()` is the built-in, not another
  module's unexported `type Error`). A method of an object literal is no
  binding of the module (`z.array(…)` through a namespace import is the
  module's function `array`, not `{ array() { … } }`). A Ruby class or module
  nested in another is no bare name outside its nesting (`Logger.new` in a
  spec is the standard library's). On zod the edges scip-typescript
  contradicts fall from 301 to 33, on got from 161 to 14 (98.5% of the edges
  it has an answer for go where it says, from 95.9%). A module's method
  called bare (`URI(url)`) is still guessed by name: a case, open.
- **Java overloads that differ in a library type** (nine conformance cases,
  found by scip-java on gson; `engine/src/resolve/mod.rs` `arg_fits`,
  `java_library_arg`). A class literal is a `Class`, more specific than
  `Type`; a string literal is a `String` (a final class: no `Character`, no
  `Throwable`) and a character literal (`Arg::Char`) a `char`; a cast, a
  local declared with a primitive (now a local, which hides a field of its
  name), both branches of `?:` and `new StringReader(s)` name their type,
  and an object of a library's class is no instance of a class of the
  project. On gson the edges scip-java contradicts fall from 1,090 to 385
  (93.3% of the edges it has an answer for go where it says, from 89.1%);
  of the 45 audit repositories only gson's and retrofit's graphs change.
- **Precise mode reads scip-java and scip-ruby indexes** (`docs/concepts.md`,
  "Java", "Ruby"): a Java constructor `` `<init>` `` is named as its class; a
  Ruby `X.new` names `initialize`, and a writer `x=` is written `x`. gson
  (15,929 confirmed) shows the engine's Java overload choices the compiler
  settles; 30 of faraday's 51 contradicted edges are RSpec `let`s Sorbet does
  not know. `conformance.py --scip` runs the Java cases through javac with
  the SemanticDB plugin (`SEMANTICDB_JAVAC`) and the Ruby cases through
  scip-ruby's native binary: 62 and 35 hold.
- **Precise mode reads `rust-analyzer scip` indexes** (`docs/concepts.md`,
  "Rust"): a crate (`crate/` under its package) is written by the package's
  name or `crate`. On four Rust repositories rust-analyzer confirms 14,940
  edges; the 75 Rust conformance cases hold in precise mode.
- **Precise mode reads scip-typescript indexes** (`docs/concepts.md`,
  "TypeScript and JavaScript"). An accessor (`` `<get>body` `` /
  `` `<set>body` ``, both written at every use) is one use of the property, a
  `` `<constructor>` `` is the class's `.constructor()` node and a use of the
  class, and a member read by a string or a module named by an import's string
  is its name. On got, uses left out as mismatched fall from 6,501 to 687; on
  six repositories scip-typescript confirms 18,364 edges. A constructor's use
  confirms an edge to its class beside one to the constructor (C# too).
- **Precise mode reads scip-go and scip-dotnet indexes**
  (`docs/concepts.md`, "Go and C#"). The SCIP reader takes the two
  indexers' symbols: a Go package named by its import path is its last
  segment (the one before a major version) and an import writes the path; a
  C# `` `.ctor` `` is named as its type (an implicit one is the type) and an
  attribute without its suffix;
  a first line's byte-order mark is skipped; a symbol defined more than once
  (a partial type, or namesakes scip-dotnet gives one symbol) is every
  definition, so an edge to the second is confirmed, not contradicted. A
  definition's signature naming what holds it (Go's receiver) adds no edge,
  and an edge to a constructor where the index names only its type
  (`new T()`) is not contradicted. On chi, uses left out as mismatched fall
  from 1,762 to 0, and contradicted edges on commandline from 496 to 121.
  On four Go repositories scip-go confirms 13,446 edges, adds 1,442 and
  contradicts 3; on four C# repositories scip-dotnet confirms 11,457.
  An edge added from an index is `calls` after a `(`, and to state a `writes`
  after an assignment (or a Go composite literal's key) and `reads` otherwise:
  the two indexers mark no access.
  `benchmarks/conformance.py --scip` reads the cases in precise mode (it runs
  the indexer on each case's project, `--jobs` at once): of the 715 Go and C#
  cases the engine alone holds 600, precise mode 675 (two the engine holds
  break, both the indexers' errors; `results-conformance-scip.json`), and
  `oracle_scip.py` takes every definition of a symbol.
- **An edit of a function body no longer resolves the files that only read
  the file's declarations** (`docs/native-engine.md`, "Incremental updates";
  `engine/src/resolve/decl.rs`). A read of another file is recorded as a read
  of all of it or of its declarations (definitions, the references written in
  declarations, class and namespace locals, imports, scope), whose print keeps
  each position as its rank: a line added to a body or a comment moves the
  positions after it and keeps their order. On kubernetes a line added to a
  function body of `kubelet.go`, which 876 files read, resolves 126 of them
  again and takes 24 s instead of 74 s; a method added still resolves all 876.
  `GRAPHLORE_REUSE_VERIFY=1` resolves every file and says which reused
  resolution would have come out otherwise (none on the audit repositories or
  kubernetes), `GRAPHLORE_REUSE_WHY=1` why a file is resolved again,
  `GRAPHLORE_TRACE_FILE=path` which sites read a file and how much of it.
  `benchmarks/incremental_check.py` adds comment lines to its edits
  (`--kinds`) and reports the nodes an update moved.
- **An update resolves again only the files whose resolution read something
  that changed** (`docs/native-engine.md`, "Incremental updates";
  `engine/src/resolve/trace.rs`, `reuse.rs`). The engine records what each
  file's resolution reads (other files' facts, the keys it asks of the
  project-wide indexes, a name not found included) and writes it with the
  file's edges to `cache/graphlore-resolved.bin`; an update takes a file's
  edges from there when nothing it read changed. The graph is the one a full
  build writes, byte for byte (`tests/incremental.rs`;
  `benchmarks/incremental_check.py` makes seeded edits to whole repositories
  and compares each update with a full build; all 45 audit repositories
  agree). On kubernetes an update with nothing changed takes 24 s instead of
  67 s, one after a function added to a file no other reads 28 s; one after a
  line added to `kubelet.go`, which 876 files read, 74 s. The full build pays
  for the recording: 127 s and 5.6 GB instead of 118 s and 5.0 GB. The report's `incremental` says how many files'
  resolution was reused (`resolve_reused`), `phases_ms` splits resolution
  (`resolve.index`, `resolve.main`, `resolve.post`).
- **A Go module's `vendor/` is left out of a build** unless `GRAPHLORE_VENDOR=1`
  (the engine's `--vendor`, `read_vendor`): a directory named `vendor` with
  `modules.txt`, beside a `go.mod`, which `go mod vendor` writes. It holds other
  projects' code, often more of it than the project's own (4,394 of
  kubernetes' 18,946 Go files); imports of its packages are external modules,
  as they are without one. The build reply names the directories left out and
  their source files (`vendored_skipped`, `vendored_skipped_count`).
- **The engine's report gives the memory after each phase** (`memory_mb`:
  resident and peak, from `/proc/self/status`, Linux only), and
  `benchmarks/scale.py` prints it.
- **Scale, measured on kubernetes** (`docs/benchmark.md`, "Scale: kubernetes";
  `benchmarks/scale.py`): 4.2 million lines of Go, 263,363 nodes and 1.87
  million edges with `vendor/` left out; the graph read in 6.7 s, and the node
  tools at a p50 of 1–243 ms. With `vendor/` read (508,099 nodes), a full
  build took 167 s and 7.6 GB, from 236 s and 11.4 GB.

### Fixed
- **`tree-sitter-language-pack` stays below 1.27.** Its 1.27 Rust grammar
  reads an item's outer attribute (`#[cfg(test)] mod tests`) another way: the
  definition line of such an item moved, Rust tests inside a source file were
  no longer test code, and the spans no longer matched the native engine's.
  The `treesitter` and `all` extras now ask for `>=1.11,<1.27`.
- **The built-in search takes the engine's kernel only when the engine has
  one.** `SearchKernel` is read with `getattr` like `KERNEL_ABI`, so an engine
  older than the kernel is no type error and falls back to the Python kernel.
- **Native engine: Go scopes and identifiers, as the specification has them.**
  An unexported name of another package is another identifier, so a member
  lookup through embedded types goes on past it (`v.run()` with `util.T` and
  `A` embedded is `A.run`); a parameter's scope is the function body, not
  its signature (`func Use(Config Real) *Config`: the result is the type);
  a local's scope begins after its declaration and the value it is declared
  with is outside it (`step := func() { step() }` calls the package's
  `step`); an `else if` init declares a new variable; and a field of an
  anonymous struct type has the members its body declares (`c.DB.Pool.Close()`,
  cobra's `commandCalledAs.name`). Six conformance cases fixed (1157 of 1272,
  none broken); of the audit repositories only cobra's graph changes (seven
  `reads` / `writes` of `commandCalledAs`'s fields).
- **Native engine: a local's value is read where the local is declared.**
  It was resolved where the use being resolved is written: in a generated Go
  deepcopy function, which shadows `in` and `out` in every block (`in, out :=
  &in.X, &out.X`), the value's `in` was the local being typed, then the one of
  the block before, and so on, the whole chain again at every use (8.6 s for
  one file of kubernetes). Read where it is declared it is the receiver, as
  Go's scopes say, and `(*in).DeepCopyInto(*out)` calls the field type's
  method; kotlinpoet gains 13 edges (parameters with a default value). A
  conformance case (Go), found by profiling, and goldens for the rule and the
  time it takes.
- **Native engine: a field assigned in another file resolves its readers
  again.** A type's fields come from every file that assigns one (a Go method
  in another file of the package), but a lookup recorded only the type's own
  file, so an update could keep a reader's resolution after a field appeared
  elsewhere. The fields are an index key with a print of their own now.
- **Native engine: community detection settles.** Each settling pass started
  from the last pass's communities, after graphify's size and cohesion splits:
  Leiden merged the split parts again (on zod 355 of 356), the cohesion rule
  split them again a little differently, and settling stopped at its limit of
  seven partitions (11 of the 45 audit repositories, and 4 in a cycle; every
  update of kubernetes that changed the graph, 8.1 s). Leiden now starts from
  the groups the communities were split out of, kept in graph.json as
  `graph.communities.parents` (and in the cache's copy), and a split from the
  communities: all 45 reach a fixed point, with the same communities by
  every measure (`docs/native-engine.md`, "Communities": modularity, share in
  the main directory, test mixing, agreement with graphify), and on kubernetes
  such an update settles in two partitions (2.2 s; the update 28 s instead of
  34 s). `GRAPHLORE_SETTLE_TRACE=1` prints what each pass did;
  `benchmarks/incremental_check.py` gives the nodes an update moved to another
  community and how settling ended.
- **Native engine: a build that changed nothing moved communities.**
  Detection started from the previous communities and ran Leiden again, which
  need not return them: on kubernetes every update with nothing changed ran
  seven partitions (11 s) and moved 6,215 of 263,363 nodes to another
  community. Detection now writes a hash of what it reads
  (`graph.communities.input`: the nodes, the edges and their weights, the
  engine's version); a build whose input has that hash keeps the previous
  communities as they are. An external node's tie between neighbouring
  communities goes to the one with the first member (it went to the one Leiden
  found first): on the audit repositories 191 of 4,067 external and resource
  nodes are in another community than before, and no other node is.
- **Native engine: a file read again with names it no longer sees kept them.**
  A file that saw a project type named like a wrapper (`Optional`, `Box`) was
  read a second time with that name as the project's; from the cache on, it
  kept those facts after the project's type was gone. The facts cache now
  records the names each file was read with (`cache::FORMAT` 3), and a file
  whose names changed either way is read again.
- **Native engine: an update resolved C and C++ code otherwise than a full
  build.** A definition's byte range was left out of the facts cache, and
  resolution reads it (a struct's fields in source order for the functions put
  in its slots, the bodies of anonymous structs and inline namespaces): on
  hiredis an update found 27 of the 88 `dispatches_to` slot edges. It is
  cached now (`cache::FORMAT` 2; a cache written before is not read).
  `benchmarks/incremental_check.py` found it.
- **Native engine: the bases of a type are the same whoever asks first.** They
  were worked out with the state of the reference that asked (whether a type
  was being named, where the use was), and kept: the `dispatches_to` edges of
  overriding methods could differ with the order things were asked in. Each
  base is resolved with the state the main loop gives a base reference, and
  the passes after the main loop (dispatch, slots, resources) start from no
  reference's state. A type whose base was resolved with the wrong state had
  none of its inherited members: zod has 826 more calls (to `ZodType.decode`,
  `encode` and the like, some `INFERRED` now `EXTRACTED`), gson two more
  overrides (`NullSafeTypeAdapter.read` / `write`); the 43 other audit graphs
  and the conformance cases are as they were.
- **Native engine: a literal of many elements reads in linear time.** Each
  element asked its ancestors for a declared value and the literal answered
  by reading all of its children, so a 400 KB Go table took 200 s
  (`golang.org/x/text`'s `tables15.0.0.go`: 211 s → 1.4 s). Kubernetes builds
  in 236 s instead of 736 s; a golden holds the linear time.
- **Native engine: the same graph.json on every build.** A C# `using` of a
  namespace listed the files it reached in a set's order, which changed from
  run to run; they are in file order now (all 45 audit repositories build to
  the same bytes twice).

### Changed
- **Native engine: a full build of kubernetes takes 67 s instead of 117 s**
  (`docs/native-engine.md`, "Build time"). The files' references are resolved
  by several workers, one per thousand files to resolve, each with a project
  of its own, the largest files first; the graph is the same byte for byte
  with any number (`GRAPHLORE_RESOLVE_THREADS`; `GRAPHLORE_RESOLVE_TIMES=1`
  prints each worker's time and every slow file). Reading a file looks a
  field's id and a kind's name up once per language and thread instead of by
  string at every call (`parse::Fields`, `parse::Kinds`: kubernetes' `pkg/`,
  3,424 files, reads in 10.3 s instead of 15.8 s). `GRAPHLORE_TRACE_STATS=1`
  prints the time each step of reading a file took. The workers' indexes
  cost 0.7 GB at the peak (6.3 GB; 5.5 GB with one worker).
- **An update costs less where nothing it must redo changed** (kubernetes:
  see `docs/benchmark.md`). The facts cache hands each file's facts over
  instead of copying them, keeps the hash of each file's facts and the names
  it was read with, so an unchanged file is neither hashed nor read again,
  and is not written again when nothing was parsed, read again or removed
  (`incremental.cache_kept`); the resolution cache is not written again when
  every file's resolution was reused (`incremental.resolve_cache_kept`).
  Community detection builds each group's subgraph once and with a map for a
  small group, computes the node strengths once per level, starts from the
  graph without copying it and splits groups in parallel; the value filter
  and the dedup after resolution copy no strings. The report's `phases_ms`
  has `cache_load`, `reread`, `resolve_cache_load`, `facts_hash` and
  `resolve_cache_store`, and `communities` its own `phases_ms`,
  `settle_passes` and `settle_end`. The previous graph's communities are
  kept beside it in `cache/graphlore-communities.bin` with the size and
  modification time of the graph.json they came from, and read from there
  while that graph.json is the one this engine wrote
  (`incremental.previous_cached`; 2.4 s on kubernetes, now milliseconds).
- **Native engine: less memory per build, the same graph.json.** The resolved
  edges stay in their compact form until the files' facts are let go (the
  facts cache is written right after resolution), they are kept typed through
  coupling, communities and the write (`graph::links`: a JSON object per edge
  cost about ten times the edge), and the previous graph is read from the file
  as a stream instead of whole. On kubernetes with `vendor/` read, the peak
  went from 11.4 to 7.6 GB.
- **The node tools keep their indexes per graph** instead of rebuilding them on
  every call: the test nodes (`_test_node_ids`, for the production-first order
  of `graphlore_neighbors`, `graphlore_subgraph` and `graphlore_impact`), the
  importers of each file (`graphlore_tests_for`) and the HTTP and state indexes
  (`graphlore_node_details`), each on the identity of its list as the adjacency
  already was. On kubernetes, p50 per call: `neighbors` 1,671 → 2 ms,
  `subgraph` 1,621 → 5 ms, `node_details` 2,139 → 4 ms, `tests_for` 5,239 →
  818 ms.

### Removed
- **graphify as graphlore's extractor** (`docs/native-engine.md`, roadmap
  release B). The native engine builds every graph: `graphlore-engine` is a
  dependency of graphlore now (`pip install graphlore` / `uvx graphlore` is
  enough; the `engine` extra is kept empty so `graphlore[engine]` still
  installs), and the `graphify` extra and `graphifyy` are gone.
  `GRAPHLORE_ENGINE` takes `auto` or `native`; `graphify` is refused with a
  reason (`code: engine`), as is a build where the engine is not installed.
  Gone with it: the `graphlore_add` tool (it only ran the graphify CLI; 33
  tools now), `graphlore_build`'s `mode` (graphify's LLM extraction) and
  `no_viz` (graph.html is always written), `GRAPHLORE_BIN`, and the graphify
  CLI's subprocess, log condensing and offline key stripping. A graph graphify
  wrote is still read, and `update=True` or `cluster_only=True` on one now runs
  the native engine. The plugins install `graphlore[treesitter,embed]`. The
  numbers that decided it are in `docs/native-engine.md` ("Before graphify
  goes"). The output directory keeps its name in this release.

## [0.8.0] - 2026-11-24

### Added
- **The native engine against graphify, before graphify goes**
  (`docs/native-engine.md`, "Before graphify goes"): the 31 repositories
  compared again, with the share of graphify's `EXTRACTED` calls the native
  graph has (84%), and the ones it lacks read at their sites: minified
  bundles, names matched to the wrong definition, a comparison artifact of
  overloads written out of their class, and one real gap, closed below.
- **The sweep: a language's name-binding rules read section by section**
  (`docs/rule-sources.md`, "Phase 2b"; `AGENTS.md`). A smaller model reads
  the specification and the compiler's binder group by group
  (`.claude/workflows/rule-sweep.js`) and returns rules, cases and reasons;
  the strongest model checks every case before it is kept
  (`benchmarks/sweep_check.py`) and fixes the engine.
  `benchmarks/rule_inventory.py --sections` says which sections are read, and
  `benchmarks/verify_cases.py --binding` asks go/types what each case's names
  are bound to. Go first: all 156 sections read, 241 new cases (927 in all),
  of which the engine held 153; a third round of gap hunting added 18 (317
  Go cases), and the fixes they led to bring the engine to 299 of 317: Go's
  comma-ok forms, `<-ch` and `chan` elements, `new(T)`, `&xs[i]`, `make` and
  `append`, slices, composite literals in a chain, conversions (a reference
  to the type, a value of it), aliases (`type A = T`) and defined types
  (`type Copy Base`: its fields, promotions and an interface's methods), a
  type switch's variable per clause, `range`'s key, `select` bindings,
  explicit instantiation (`Map[int](x)`, `NewStack[int]()`), constants of
  defined types and repeated specs, package variables in a path, bounds with
  type arguments, a receiver's type parameters, a statement's init ending
  with the statement, array lengths and map keys as reads. Against
  `go/types` on cobra, chi, resty and gin-examples: 12,419 of 12,426 judged
  edges right (12,311 of 12,317 before), recall 86.0% (85.4%).
  C# second: 190 clauses of the standard and Roslyn's binder, 325 new cases
  (397 in all, every one asked of Roslyn through `verify_cases.py
  --binding`), of which the engine held 207 and now 294: block scopes,
  attribute names (`[Cache]` is `CacheAttribute`), user-defined operators,
  object initializers writing the created type's members, the class a
  static member is reached through, indexers (`g[1]` reads or writes the
  `this[]` its arguments pick, `base[i]`, `s?[0].M()`, `new Bag { ["k"] = 1
  }`), and the calls the language makes by name: `foreach`'s
  `GetEnumerator` (its variable typed by the enumerator's `Current`, or the
  `T` of `IEnumerable<T>`), `Deconstruct` (by the number of names, an
  extension when the type's own does not take them, each name typed by its
  out parameter), `await`'s `GetAwaiter` (the value typed by `GetResult`),
  a collection initializer's `Add`, `with` writing the copy's members, a
  lambda's parameters typed by the delegate it is given as (a declared
  `Func<…>` / `Action<…>`, or the callee's delegate parameter; an overload
  taken by the lambda's parameter count), `out var r` typed by the out
  parameter, and user-defined operators found through either operand's type
  and picked by the operand types, the checked operator in a `checked`
  context, `a && b` as `operator false` and `operator &`, a condition as
  `operator true`, a cast or a typed declaration as a conversion
  operator, and query expressions (range variables ranging over the source
  and hiding a field of their name up to an `into`, `let`, a second `from`,
  `join`, `group … into`, and each clause a call of the source's `Where`,
  `Select`, `OrderBy`, `ThenBy`, `Join`, `GroupBy` or `SelectMany`).
  Against Roslyn on four repositories: 12,355 of 12,575 judged edges right
  (10,731 of 10,944 before), recall 80.0% -> 89.9%.
- **SCIP precision mode** (`GRAPHLORE_SCIP`, `src/graphlore/scip.py`). When
  the project has a SCIP index (`index.scip`, made by `scip-python`,
  `scip-typescript`, `rust-analyzer scip` and others), the edges the
  navigation tools walk are checked against it at read time: an edge the index
  agrees with is confirmed (`confidence: EXTRACTED`, `scip: "confirmed"`), a
  pair the graph lacks is added (`calls` or `references`, `resolved_by:
  "scip"`), and a call or reference it binds elsewhere is marked
  `AMBIGUOUS` (`scip: "contradicted"`), never removed. The index is decoded
  with the standard library (no `protobuf` package), cached on the file, and
  nothing is run or fetched; an index made in another directory is read by
  the project's own paths. Replies carry `resolved_edges.precision` and a
  row's `scip`. On httpx: 3,697 edges confirmed, 333 added, 15 contradicted
  (all 15 the indexer's own slips), under a second. A use whose source text is not its symbol's name (an indexer's slip,
  an alias) is left out and counted (`mismatched`), and a symbol is matched to
  its definition by its descriptors too, so the installed copy of a package
  (`click 8.5.0`, module `click.utils`) finds the project's own (`src/click`).
  `benchmarks/oracle_scip.py` compares a whole native graph with an index as
  the compiler oracles do.
- **Workspaces: several repositories as one graph** (`docs/workspace.md`).
  A project folder that is no git repository and holds repositories one or two
  levels down (or a `.graphlore-workspace.json` naming them) is built as one
  graph by the native engine: each repository's own tracked files, its commit
  in the header (`graph.repos`), imports resolved to the importer's own
  repository first (Python, Java and Kotlin, C#, PHP, Rust crates, JavaScript
  and TypeScript package names, Go module paths, Ruby), route ids led by their
  repository, and a request to a host the workspace file gives a repository
  linked to that repository's routes. `graphlore_freshness`, the graph age,
  the changed-file notes, co-change and the watcher read each repository
  against its own commit; `graphlore_diff` takes `repo`, `graphlore review`
  takes `--repo`, `graphlore_overview` counts each repository and the edges
  between them, and `graphlore_search` / `graphlore_locate` take a `scope`
  (`scope="api"`). The post hook names the repository whose HEAD moved. A
  project that is one repository is built and read as before.
- **Claude Code and Codex hooks** (`graphlore hook pre|post`). Before a
  `Grep` or `Glob`, or a shell search (`rg`, `grep`, `git grep`; Codex has
  no Grep tool), for one identifier the graph defines, a line of context names where
  it is defined and that `graphlore_neighbors` / `graphlore_impact` answer
  the question such a search usually leads to; after a git command that moves
  HEAD past the graph's build commit, or an edit of a source file, a line says
  the graph is behind, once per state. The hook never blocks or changes a
  call, imports none of the server (about 50 ms a call), keeps an index of the
  graph's names under `GRAPHLORE_CACHE_DIR`, passes on only plain paths and is
  silent on any error. The plugin ships them in `hooks/hooks.json`, the
  default place of Claude Code and Codex alike; `graphlore setup
  claude-code|codex --with-hooks` merges them into `.claude/settings.json` or
  `.codex/hooks.json`, keeping every other hook (Codex runs a hook once it is
  trusted in `/hooks`). Codex's file edits (`apply_patch`) are read for the
  files they name. `GRAPHLORE_HOOKS=0` turns them off.
- **A GitHub Action for `graphlore review`** (`action.yml` at the root,
  `uses: yasinyaman/graphlore@<tag>`): it installs graphlore with the native
  engine from its own copy, reviews the pull request against its base commit,
  writes the report to the job summary and posts it as one comment it updates
  on each push (a fork's read-only token: the summary only); `graphlore-version`
  installs a release from PyPI instead of its own copy. `fail-on` fails
  the step on a gate. graphlore's own pull requests run it
  (`.github/workflows/review.yml`). `docs/review.md` covers the command, the
  Action and a GitLab CI job.
- **`graphlore review`: what a commit range changes, read off the code
  graph.** `graphlore review --base origin/main` (or `--base HEAD~1`, the
  default) compares the checked-out commit with its merge base and reports
  the definitions the change touches (each changed line of a source file
  given to the innermost definition around it, a line no definition holds to
  the file's top level), what depends on any of them within `--hops` (one
  walk, nearest first, production before tests, cut at 60 rows with the rest
  counted), the tests that reach the changed definitions (direct or through
  one caller) and the ones no test reaches, the import cycles through changed
  files and the `.graphlore-layers.json` violations in them, each marked
  `introduced` when the import is written on a changed line. Cosmetic-only
  files and blank lines are left out; a heading that names the code and the
  file or class that holds it are not listed as dependents (the files that
  import it still are), and a changed variable, constant or field is never
  "untested". Definitions the change deletes or renames, and those of a
  removed file, are named under "Removed" from the two commits' sources. It
  builds the graph at the head commit with the native
  engine when it is missing or older (`--no-build` refuses instead), writes
  Markdown for a pull-request comment (repository names as code spans, at
  most 20,000 characters) or `--format json`, and exits 1 when a
  `--fail-on cycle,layer,untested` gate fails, 2 when no review can be made
  (an unknown ref, a shallow clone, another commit checked out). No model and
  no network.
- **The agent evaluation has a baseline and repeats** (`benchmarks/agents`).
  `--variants baseline` runs each agent with no graphlore, in a copy of the
  repository without `graphify-out/`; `--repeat N` asks each task N times (no
  agent CLI takes a seed). Every arm keeps the agent's own read and search
  tools: the Claude Code adapter allowed only `mcp__graphlore` before, so its
  `-p` runs had no Read or Grep. Rows record every tool called (`calls`),
  and `score.py` reports solved per repetition as mean ± standard deviation,
  tokens ± their deviation, and each graphlore arm's difference from the same
  agent's baseline. Still not run: it needs each agent's own login.
- **Stateless streamable HTTP** (`GRAPHLORE_STATELESS_HTTP=1`): each request
  is answered on its own, with no `Mcp-Session-Id`, so replicas behind a load
  balancer can share the traffic; `GRAPHLORE_JSON_RESPONSE=1` answers with a
  JSON body instead of an SSE stream. Both are passed to the SDK's
  streamable-HTTP app on every HTTP path (plain, API key, OAuth) and ignored,
  with a warning, for `sse`. Over HTTP, `GRAPHLORE_PROJECT_FROM_CLIENT` now
  stops the server at boot with exit code 2: `graphlore_project` is refused
  there, so no project could ever be set.
- **The built-in search's kernel runs in the native engine** (graphlore-engine
  0.5.80, not yet published: `SearchKernel`, `KERNEL_ABI = 1`). When the
  engine is installed, its port of `search.py`'s tokenizer and BM25F loop
  replaces the Python reference (`GRAPHLORE_SEARCH_KERNEL=python` forces the
  reference); `tests/fixtures/search_golden.json` holds both to the same terms
  and bit-identical scores, with new cases for non-ASCII capitals, `İ`, `ß`,
  final sigma and Unicode digits. On every file of the 45 audit repositories
  the two agree. Tokenizing is about 2.5× faster and scoring about 1.4×; a
  whole index build or query is not measurably faster, since reading the
  definitions dominates.
- **`graphlore_engine.definition_spans`** (engine 0.5.80): `file_spans`
  without the rest of the file's facts, the same spans on all 5,073 source
  files of the audit repositories in a fifth of the time. graphlore's span
  engine uses it where Python tree-sitter is missing. With Python tree-sitter
  installed `spans.py` keeps its own reader, which is as fast or faster in
  most languages.
- **`publish.yml` can be run by hand** (`workflow_dispatch`): it uploads the
  `pyproject.toml` version to PyPI, then creates the `v<version>` tag and
  release. A published release still starts it as before.

### Changed
- **`graphlore_label_communities` is marked read-only** (`read_only_hint`):
  it returns names and saves none (`graphlore_set_labels` does), and the
  server instructions no longer list it among the tools that write under
  `graphify-out/`.
- **The README says what graphlore is for beside a language server and
  built-in code search**: the questions that need the whole repository at once
  (what a change breaks, cycles, layers, routes, shared state), one budgeted
  reply each. A new FAQ entry and `docs/comparison.md` place it beside Claude
  Code's LSP tool, code search and other code-graph MCP servers, each claim
  from the project's own page, dated. Graphify is linked at its source
  repository (`Graphify-Labs/graphify`, which its PyPI page names as the
  official one) instead of graphify.net, in the README, `pyproject.toml` and
  the server's docstring; the plugin descriptions no longer say "instead of
  grepping".
- **`import graphlore` no longer loads the server.** The package's exports
  (`main`, `mcp`, `__version__`, `api_uses_for_source`, `routes_for_source`)
  load on first use, so `graphlore setup`, `clients` and `agents-md` start in
  about 25 ms instead of 0.6 s (the MCP SDK and the 34 tools were imported
  first).
- **Communities are named from the graph by default, with no model.**
  `graphlore_label_communities(method="auto")` now returns derived names
  (`method="derived"`): the build's own `community_name` on a native graph,
  else the engine's rule applied in Python (the member with the most edges,
  internal before external, after the directory more than 60% of the members
  share), which `tests/test_engine.py` holds to the engine's names. `auto`
  used to sample the client's model when it could and fall back to bare
  `Community N` otherwise; MCP's 2026-07-28 revision deprecates sampling
  (SEP-2577) and a stateless server has no session to sample through, so
  `method="sampling"` is now only used when asked for.
  `graphlore_sampling_status` reports `preferred_method: "derived"`.
- **Every `lean` tool's description says what it is for and what it is not
  for** ("Use for: … Not for: … (use X)"). Claude Code defers MCP tools behind
  its tool search, where a tool is picked by its name and description alone;
  the guidance was only in the server instructions. `graphlore_impact`'s and
  `graphlore_locate`'s descriptions are shorter to make room. `docs/clients.md`
  says how to load graphlore's tools up front (`"alwaysLoad": true`).
- **The built-in search index is the default, semble is opt-in.**
  `GRAPHLORE_SEMANTIC_BACKEND` unset (or `auto`) now means graphlore's own
  index whether or not semble is installed; semble answers only with
  `GRAPHLORE_SEMANTIC_BACKEND=semble`, and the plugins (Claude Code, Agent
  Plugins, Gemini CLI) no longer install the `semble` extra (`[semble]` stays
  for those who set it). The built-in index joins every hit to its definition
  and needs no network for BM25; semble downloaded its model on the first call
  whenever it was installed, and a blocked download held every call that
  tried it. The cost is ranking: on semble's own query set the built-in index
  scores NDCG@10 0.814 (BM25) / 0.809 (with `[embed]`) against semble's
  0.852. With `[embed]`, which the plugins still install, the dense tier
  downloads `minishlab/potion-code-16M-v2` on first use as before, and falls
  back to BM25 once when it cannot.

### Fixed
- **Ruby: a bare name as a hash's value is a method call**
  (`{ status: status }`); the key names nothing. faraday's `Response#to_hash`
  had no edge at all (12 calls more in faraday, 6 in thor).
- **Seven name-resolution rules read off the compilers' answers on whole
  repositories** (engine 0.5.80, `benchmarks/oracle_rust.py`,
  `oracle_csharp.py`; each a case in `benchmarks/conformance.py` and a golden
  in `engine/tests/edges_golden.rs`). Rust:
  - a name after `::` or `.` in a macro's arguments is the end of a path or a
    member, never a bare name (`assert!(f(Mode::Count))` read a struct
    `Count` of the module);
  - the bound of `impl<S: Sink> Core<S>` bounds `Core`'s parameter, and an
    impl's own parameters are its methods': a method called on a field
    typed `S`, and `S::Error` in a signature, are the trait's, not a blanket
    `impl Sink for &mut S`'s;
  - an item of another module is in scope only through a `use`: `Result` in
    a file that imports none is the prelude's, not a module's `type Result`;
  - `len` / `is_empty` after a call that returns a slice ask the slice, not
    an element's method of the name;
  - a path that starts at a primitive type (`usize::from`) is the
    language's, and `as_str`, `parent`, `is_file`, `peek` and the like are
    standard-library names no guess goes to.

  C#: an argument that is the caller's parameter, declared with exactly the
  type an overload's parameter is written with, picks that overload (an
  identity conversion is the better one). Against rust-analyzer on ureq,
  ripgrep, axum-realworld and actix-realworld the wrong edges go from 169 to
  98 (precision 98.6% to 99.2%), against Roslyn on restsharp, commandline,
  aspnetcore-realworld and todoapi from 224 to 213; no edge the compilers
  confirm is lost, and the neutrality check finds no new leak.
- **Six Python name-resolution rules read off scip-python's answers** on
  httpx, click and fastapi-template (engine 0.5.80, `benchmarks/oracle_scip.py`;
  each a case in `benchmarks/conformance.py` and a golden in
  `engine/tests/edges_golden.rs`):
  - a bare name a module neither defines nor imports is a builtin or
    nothing: `open(p)` in one example script was a call of another script's
    `def open`, `EXTRACTED` (a qualname holds no module path, so the bare
    lookup matched every module's; Rust had the same filter already);
  - the class attributes of an `enum.Enum` / `IntEnum` / `StrEnum` / `Flag`
    subclass are its members, and `State.CLOSED` is a reference to the enum;
  - a typed parameter's default value (`timeout: float | UseDefault =
    USE_CLIENT_DEFAULT`) is read by the function: the node's kind
    (`typed_default_parameter`) was taken for a type position;
  - a module variable assigned a type (`TimeoutTypes = Union[…]`,
    `Scope = MutableMapping[…]`, `T = TypeVar("T")`, `X: TypeAlias = …`) is a
    type alias, and an annotation that writes it references it;
  - a field assigned a parameter in `__init__` (`self.request = request`,
    `request: Request`) has the parameter's type: the field and the
    parameter of one name were made one local and the parameter dropped;
  - `Optional[X]` and `X | None` are X, no closed wrapper; a field assigned a
    union-typed parameter (`stream: SyncByteStream | AsyncByteStream | None`)
    answers a member with the one type of the union that has it, `INFERRED`
    (`self.stream.close()` inside `Response.close` was a guess of
    `Response.close` itself).

  Against scip-python, with the same oracle before and after: httpx 99.0% →
  99.1% precision, 88.7% → 92.8% recall; click 97.3% → 97.7%, 90.5% →
  91.3%; fastapi-template 100% → 100%, 87.6% → 92.4%. What remains wrong is
  mostly the indexer's own (a function defined under `try`, two local classes
  of one name taken for one symbol).
- **Go and Kotlin name-resolution rules read off `go/types` and the
  unresolved calls** (engine 0.5.80; each a case in
  `benchmarks/conformance.py` and a golden in `engine/tests/edges_golden.rs`).
  Go:
  - an element of a named slice or map type (`type byName []*Command`,
    `c[i].Name()`, a `range` over it) and of a slice field
    (`n.children[i].Sort()`) is the element type's;
  - an embedded field read by its type's name (`f.basicWriter.flush()`) is
    the embedded type, and a bare read of it writes no edge to the struct;
  - a function that returns a named non-struct type (`func Chain(…)
    Middlewares`) gives that type to a chain (`Chain(…).Handler(h)`);
  - the parameter and result types of a function-typed struct field
    (`RunE func(cmd *Command, args []string) error`) are references.

  Kotlin and C#: an extension's result in the middle of a chain
  (`x.ext().member()`, also through a `typealias`) is its declared type,
  `EXTRACTED`. Against `go/types` on chi, cobra, gin-examples and resty, with
  `benchmarks/oracle_go.py` now counting a method receiver's type as the
  declaration it is: recall 85.2% → 85.4%, missed method calls 91 → 53,
  12,311 of 12,317 judged edges right. Kotlin's real unresolved calls
  (`benchmarks/unresolved.py --real`, kotlinpoet, clikt and two realworld
  apps) 129 → 110.
- **`spans.py` and the native engine read the same definitions on 44 more
  files of the audit repositories** (engine 0.5.80). Compared on all 5,073
  source files of the 45, they disagreed on 45; each case was read against the
  source and the wrong side fixed. `spans.py`: a Python file its `ast` cannot
  parse (3.14's `except A, B:` in fastapi-template, which lost all three of
  its functions) takes the engine's spans; `void *(CJSON_CDECL *f)(…)` and
  `void (Bench::*m)(…)` fields keep their names (a declarator before an
  `ERROR` in the parentheses, the engine's order); `Env::~Env() = default;`
  out of a class is a definition (its grammar reads an assignment). Both:
  `std::function<R(T)> f{[…](T x) { … }};` is a variable, not a function
  (cpr). The engine: `std::thread t(Env::Entry, this);` is a variable, not a
  function declaration, and `Env::Entry` an `indirect_call` (leveldb); Kotlin
  is parsed with `external` among a declaration's modifiers blanked, so
  `internal external interface RegExpMatch { … }` is no longer lost
  (kotlinpoet); and a C# 14 `extension(RestRequest request) { … }` block,
  which its grammar reads as a constructor named `extension`, is a scope
  only: restsharp loses 31 `.extension()` nodes, and the 194 members of the
  blocks are the class's (`BodyExtensions.HasFiles`, not
  `BodyExtensions.extension.HasFiles`) with every call, read and write they
  had, the block's parameter still typing their bodies. On the other 42
  repositories the native graph is unchanged. One file still differs: a
  generic block (`extension<T>(…)`, restsharp's `ResponseThrowExtension.cs`)
  the engine's grammar cannot read ends its class a line early.
- **`graphlore_package_apis(package=…)` fits the 35,000-character reply
  budget.** It cut each symbol's file list (down to three files) but not the
  number of symbols, so a package used for hundreds of names was still over:
  on native graphs (engine 0.5.79) zod's own name in its repository was 44,600
  characters as JSON (29,700 as text, 211 symbols), gson's `java.util` 36,500.
  The reply is now measured in both forms and cut further until it fits
  30,000 characters at the default `limit` (a larger `limit` is a
  proportionally larger budget): the file lists first, then which symbols have
  one (the most used keep theirs; `symbol_files_left_out` counts the rest,
  whose names stay in `symbols` and in the text), then the `files` and
  `qualified_paths` lists, the symbol names last (`symbols_left_out`). zod is
  now 25,100 characters (52 of 211 symbols with their files), gson 29,600,
  and `benchmarks/polyglot.py --engine native --set 2` no longer reports
  `REPLY-TOO-LARGE` for either.
- **`benchmarks/polyglot.py` no longer reports three artefacts of its own
  checks.** `BUILD-SMALL-GRAPH` compared every node of the graph
  `graphify update` built, external names and the `.json`, `.yml` and
  `.csproj` files graphify counts as code included, with the native build
  `graphlore_build(code_only=True)` writes now that `GRAPHLORE_ENGINE=auto`
  picks the engine (aspnetcore-realworld 1,652 against 598, symfony-demo 937
  against 375); both counts now take only the nodes of source files of the
  14 languages the audit reads, none external (637 against 598, 338 against
  375). `FETCH-SHADOW-SPAN` read
  a googletest `TEST(Suite, Name)` span named `Suite.Name` (engine 0.5.76) as
  another symbol's on graphify's `TEST()` node (cpr, 29 rows); a C / C++ test
  macro's span named so is the node's own, by the rule
  `graphlore_unreferenced` skips such tests by. `SKELETON-HEADER-NO-NAME`
  looked for a Rust macro's name with its `!` (engine 0.5.75's `debug!`) in
  `macro_rules! debug {` (ripgrep); the `!` is stripped first.

## [0.7.0] - 2026-11-23

### Fixed
- **`graphlore_unreferenced` no longer lists googletest cases as dead code
  on native graphs.** Since engine 0.5.76 a `TEST(Suite, Name)` /
  `TEST_F(Fixture, Name)` is the method `Suite.Name`, not a function called
  `TEST`, so the rule that skipped tests by name stopped matching: on cpr
  112 of its 220 rows were tests. A C / C++ definition in a test file whose
  line is a test macro (a name in capitals given two bare names, the
  engine's own rule) is skipped. `benchmarks/polyglot.py` now expects 34
  tools, knows the `documents` relation and runs `graphlore_bridges` and
  `graphlore_god_nodes`' `rank=` modes.
- **`benchmarks/polyglot.py --setup --engine native` no longer needs
  graphify.** Setup ran `graphify update .` whatever the engine and stopped
  at the first repository without the deprecated CLI; with `--engine native`
  it now only clones and the native engine builds the graphs.
- **A reply with default arguments stays under 35,000 characters (~10k
  tokens)**, what Claude Code, Codex and Gemini CLI all keep; the result's
  `structuredContent` carries the same payload, so a large JSON payload was a
  large reply even for a text call. Measured on graphlore, httpx, nginx and
  Django, every read-only tool now fits in both forms (it was 522,600
  characters for `graphlore_surprises` on nginx, 75,000 on Django, 47,000 for
  `graphlore_cycles` on Django):
  - JSON replies are compact (no indentation: a third fewer characters);
  - `graphlore_surprises` lists 10 writers, 10 readers and 5 pairs per shared
    state (`writers_total`, `readers_total`, `pairs_left_out` count the rest)
    and its `limit` defaults to 10 instead of 20;
  - `graphlore_cycles` lists at most 50 members per group (`size` counts them
    all; `path` is still the whole loop);
  - `graphlore_skeleton` cuts its first file by symbol past
    `max(budget_tokens, 6000)` tokens and says how many it left out
    (`symbols_left_out`), where a module of thousands of lines came whole.
  `benchmarks/polyglot.py`'s `MAX_REPLY_CHARS` goes from 90,000 to 35,000, and
  a test holds the budget on the polyglot fixture.
- **Every tool parameter has a description, and the tool definitions fit
  every client.** All 141 parameters had none: each tool's whole docstring,
  `Args:` block included, went out as its description, and function-calling
  APIs (Codex, Kimi and other OpenAI-style clients) read a parameter's own
  `description`. `_tool` now moves the `Args:` block onto the input schema
  (`_doc_args`, `_describe_parameters`). The 16 descriptions over 900
  characters were cut to what a model needs to pick and call the tool (the
  detail is in `docs/tools.md`): `graphlore_impact`'s was 4,151 characters,
  past the 4,096 at which Claude Code cuts one. What a client loads: `full`
  60,400 → 48,400 characters (~15k → ~12k tokens), `lean` 20,400 → 16,200,
  `locate` 6,900. The schemas take only plain types now: `graphlore_layers`'
  `rules` and `graphlore_set_labels`' `names` are published as JSON strings
  (an object still works; `_json_object`), `graphlore_duplication_scan`'s
  `min_score` defaults to `-1` (the backend's floor) instead of `null` — no
  `anyOf`, free-key object or `null` left, which strict function-calling
  modes and Gemini's function declarations reject. Tests hold each limit
  (900 characters, a schema under Codex's 5,000 bytes, a tool name Gemini CLI
  keeps, instructions under 4,000 characters).
- **graph.html's Show filters left test code on screen.** Unticking *tests*
  (and likewise *external packages*, *vendored files*) filtered the node views
  but not the overview, the page's first screen: its community bubbles were
  sized and linked over every node, and communities of test code only stayed
  drawn — 1,661 of Django's 3,444. The overview now counts, sizes and links
  each community by what the filters leave (`visibleCommunities`, the page's
  `overview:begin` block, checked under node against `page_data`), leaves out
  the empty ones and says how many (with tests off on Django: 1,893 of test,
  external or vendored code only). The panel's lists follow the filters too —
  a community's members, a node's edges, the impact rows and the findings —
  each with a line counting what it hid. Since external packages are off by
  default, the overview's sizes now leave them out from the start, as the
  community views always did. Search still finds a hidden node by name.
- **graph.html printed "null" under a node's name** in its details panel, for
  every node without a finding badge: the panel handed the missing badge row to
  `append()`, which writes `null` as text. Parts left out are dropped now.
- **`graphlore_unreferenced` no longer grows faster than the graph.** On
  Django's graph (70,195 nodes) it ran for over 15 minutes and did not finish;
  it now answers in 9 s (`limit=200`, spans parsed cold), and in 1.2 s instead
  of 4.3 s on graphlore's own graph (4,630 nodes). The hook check
  (`_hook_base`) re-read and re-tokenized a base class's whole body for every
  method of every subclass, and walked the base chain again for each class of
  the same name: Django's `SimpleTestCase(unittest.TestCase)` leads back to
  its own `TestCase`, so each helper of each test class scanned the test
  case bodies four times over. Its answers are now kept per call, and a
  file's spans (indexed by definition line), a span's identifiers, a class's
  members, a name's other definitions and a class's referencing files are
  each worked out once per call. The answers are unchanged (the same JSON on
  graphlore, httpx and nginx before and after). With that, `graph.html`'s
  findings carry unreferenced code whatever the graph's size:
  `VIZ_UNREFERENCED_MAX` (20,000 nodes) is gone.
- **Native engine: a build no longer panics on a multibyte character**
  (engine 0.5.78). `state.rs`'s `holds_container` and `resources.rs`'s data-model
  detection capped how much of a value they scanned by slicing it at a byte
  index (`&t[..t.len().min(200)]`), which panics when that index lands inside a
  UTF-8 character — a curly quote, an emoji. Found by building the graph of
  Django, where it killed the whole build (`src/state.rs:269 ... is not a char
  boundary; it is inside '”'`). A new `generic::prefix` cuts back to a char
  boundary; both sites use it. The engine release to publish is **0.5.79**
  (this fix and the `documents` edges under Added), not 0.5.77.

### Deprecated
- **graphify as graphlore's extractor**, going in the next release with what
  only it does: `graphlore_add` (a source by URL), `graphlore_build`'s `mode`
  (`"deep"`), `GRAPHLORE_ENGINE=graphify`,
  `GRAPHLORE_BIN` and the `graphify` extra. A build graphify answers says so.
  What graphify does that the engine does not yet is listed in
  `docs/native-engine.md` ("After graphify").

### Fixed
- **Java: a method called `self` on a typed receiver is that method.** The
  rule for `Outer.this` took any `x.self` whose `x` has a class for its type,
  so `r.self()` on a `Repo r` became a call of `Repo` itself. It holds only
  where the path names the class. Found by `benchmarks/neutrality.py`, which
  failed on it before this change too.

### Changed
- **The `engine` extra needs `graphlore-engine` 0.5.79** (`>=0.5.79,<0.6`), the
  first engine release on PyPI: graph.json schema 7, with `documents` edges.
- **The documentation describes the native engine as the default.** The
  agent instructions, the exploration skill, `docs/concepts.md`,
  `docs/native-engine.md` (its introduction and the roadmap's release A, now
  done), the README and CONTRIBUTING no longer speak of a "Graphify-built"
  graph or of an experimental, opt-in engine; graphify is described as the
  deprecated fallback. The post-commit hook example runs the native engine
  (`python -m graphlore_engine build . --incremental`), whose update also drops
  the nodes of deleted files.
- **The native engine builds the graph by default.** `GRAPHLORE_ENGINE`
  defaults to `auto`: graphlore's own extractor when it is installed, graphify
  only when it is not (and for `mode`, and for `update` / `cluster_only` of a
  graph graphify built). The engine is the new `engine` extra
  (`graphlore-engine`, prebuilt wheels: no Rust toolchain), part of `all`;
  the Claude Code plugin installs it, and `server.json` runs the server with
  `--with graphlore-engine` instead of `--with graphifyy`. With neither
  extractor installed, a build says how to install the engine; an unknown
  `GRAPHLORE_ENGINE` is now an error instead of a graphify build. Without
  Python tree-sitter, spans come from the engine's compiled-in grammars unless
  `GRAPHLORE_ENGINE=graphify`.
- **`graphlore_query`, `graphlore_path` and `graphlore_explain` no longer run
  graphify**: they read graph.json like every other analysis tool, so they
  work on a native graph with no `graphify` binary, and take `as_json`.
  - `graphlore_query` searches the question in the code (the `locate` index;
    without one, the nodes whose names share its words), takes up to 3 hits as
    `seeds` and walks the graph out from them until `budget` (2000 tokens) is
    spent: breadth-first 3 hops, or `dfs=True` depth-first 6 hops. It takes
    `scope`, and a cut says so (`truncated`, `hint`).
  - `graphlore_path` is the shortest path along the edges' direction
    (`direction: forward`), else from the second node to the first
    (`backward`), else either way (`undirected`); each step says which way its
    edge points, and `couples_with` is not walked. It takes `scope`.
  - `graphlore_explain` is `graphlore_node_details` plus the node's
    connections, tallied by relation and direction (`counts`) and listed up
    to `limit` (30).
  - The audit's `CLI-*` checks are replaced by `QUERY-NO-SEED`,
    `PATH-MISSED` and `EXPLAIN-BARE-NAME`.
- **Communities are named by MCP sampling only.**
  `graphlore_label_communities(method="cli")` (`graphify label` with a backend
  API key) is refused (`code: "removed"`), and `method="auto"` goes from
  sampling straight to placeholders; `graphlore_set_labels` takes names the
  assistant writes. `graphlore_sampling_status` drops `backend_key_detected`
  and `graphify_cli_available`.
- **`graphlore://report` is made from graph.json** (`graphlore_overview` and
  `graphlore_surprises`) when graphify wrote no `GRAPH_REPORT.md`, or the graph
  is native and that file is a leftover of an earlier build.
- **Shared state leaves out the test code the engine marks**, not only test
  files: a writer inside a Rust `#[cfg(test)]` module of a source file no
  longer pairs with production code (`test` on a native node). ureq: 112
  pairs to 68.

### Added
- **graphlore installs as a plugin in Codex, GitHub Copilot CLI and Gemini CLI**,
  as it does in Claude Code: the repository root is also an
  [Agent Plugins 1.0](https://github.com/agentplugins/agent-plugins-spec) plugin
  (`plugin.json`, `mcp.json`, `skills/`), which Codex and Copilot CLI read
  through the existing `.claude-plugin/marketplace.json`, and a Gemini CLI
  extension (`gemini-extension.json`, with `.gemini-extension/GRAPHLORE.md` as
  its context file). Each starts the same server with `uvx` from its own copy and
  ships the `graphlore-explore` skill, which moved to `skills/` (the fixed place
  the standard reads; Claude Code's manifest points there too). Checked with
  Codex 0.171, Copilot CLI 1.0.114 and Gemini CLI 0.70. The root `mcp.json`, an
  example config, is now the plugin's server.
- **`GRAPHLORE_PROJECT_FROM_CLIENT=1`: the project comes from the client.** An
  Agent Plugins client starts the server in the plugin's own directory and names
  no project. With this set (and no `GRAPHLORE_PROJECT_DIR`), graphlore asks the
  client for its workspace roots on the first tool call and reads the first
  directory; a client that gives none gets `code: project_unknown` from every
  tool but `graphlore_project` and `graphlore_sampling_status`, with the call
  that names the project. The server instructions say so, the `locate` and
  `lean` surfaces keep `graphlore_project`, and the watcher does not start.
- **OAuth for the HTTP transport**, for remote clients (claude.ai and ChatGPT
  connectors, Claude Code or Codex over HTTP): graphlore as a resource server
  (`oauth.py`, the new `remote` extra: pyjwt). `GRAPHLORE_AUTH_ISSUER` and
  `GRAPHLORE_AUTH_RESOURCE_URL` (and `GRAPHLORE_AUTH_SCOPES`) turn it on:
  tokens your OAuth / OpenID provider signs are checked against its keys
  (RFC 8414 / OpenID discovery, asymmetric algorithms only) and for their
  issuer, audience (the resource URL exactly) and expiry; the MCP SDK's
  middleware answers 401 with `WWW-Authenticate: Bearer resource_metadata=…`,
  403 for a missing scope, and serves the RFC 9728 Protected Resource
  Metadata. graphlore issues no token. It excludes `GRAPHLORE_API_KEY`, and
  `GRAPHLORE_OFFLINE` refuses it (the keys come from the provider: a row in
  the network table). Tested end to end over the streamable-HTTP app with a
  locally generated key.
- **A cross-model evaluation** (`benchmarks/agents/`, `docs/benchmark-agents.md`):
  16 questions about httpx at a pinned commit, each answer checked in its
  source, asked headless of Claude Code, Codex CLI, Gemini CLI, Kimi Code CLI
  and Cursor's agent with graphlore set up as `graphlore setup` writes it,
  with and without the `agents-md` guide; `score.py` gives per agent the
  tasks solved, graphlore calls, runs that used none of the task's suited
  tools, tokens and time. Each agent needs its own login, so it is run by
  hand, not in CI; a `fake` client replays a transcript of real tool calls
  over stdio, and the tests run the whole pipeline with it. Not run on the
  real agents yet.
- **`graphlore setup <client>`, `graphlore clients` and `graphlore agents-md`.**
  graphlore's setup docs were Claude's only. `graphlore setup` prints, or with
  `--write` merges, the block that starts graphlore in Claude Code, Claude
  Desktop, OpenAI Codex CLI (TOML), Google Gemini CLI, Cursor, VS Code with
  GitHub Copilot (`.mcp.json`, the current format), Kimi Code CLI, Zed,
  Windsurf or Cline. A merge keeps the file's other servers, saves the old
  file as `<name>.graphlore.bak` and refuses a file it cannot parse (Zed's
  settings with comments). A project file names no absolute path where the
  client can say "here" (`${workspaceFolder}`, `${CLAUDE_PROJECT_DIR:-.}`).
  `graphlore agents-md` writes the usage guide for agents that read a project
  file rather than MCP prompts or server instructions (Codex and Copilot show
  no prompts): between `<!-- graphlore:begin -->` markers in `AGENTS.md`,
  `GEMINI.md` or Copilot's instructions, naming only the toolset's tools;
  `setup --with-agents-md` writes it into the file that client reads. The
  console script is now `graphlore.cli:main`: with no arguments it runs the
  server as before. New page `docs/clients.md`: each client's files, key, add
  command and limits (tool caps, output truncation, prompts, instructions),
  each read from the client's own documentation (Codex's from its source,
  its documentation site being unreachable here).
- **Graph algorithms beyond the breadth-first walk** (`src/graphlore/algorithms.py`,
  checked against networkx on 300 random graphs; on Django's 77,766 nodes each
  answers in seconds):
  - **`graphlore_path` takes the most certain path**: the fewest edges inferred
    by name (`INFERRED` / `AMBIGUOUS`), then the fewest steps (Dijkstra on that
    pair of costs). Each such step carries `confidence`, `inferred_steps`
    counts them, and `shortest` gives the length of a shorter but less certain
    path when one exists. On a graph with no inferred edge the answer is the
    breadth-first one it was. It no longer walks a document's `documents`
    edges unless one end is a document: of 150 random pairs of Django
    functions, 26 had been "joined" only by a page naming both.
  - **`graphlore_god_nodes(rank="pagerank" | "betweenness")`**: PageRank over
    the dependency edges (a utility everything leans on outranks a big module
    few use: on Django, `Model`, `gettext_lazy`, `SimpleTestCase`, `Field`,
    `AltersData`), and Brandes' betweenness, estimated from `samples` (64)
    hash-picked sources and saying so, exact with `samples=0` (on Django, app
    loading and connection setup: `Apps.populate()`, `ensure_connection()`).
    `rank="degree"` stays the default and its answer is unchanged. 2.5 s and
    1.3 s on Django.
  - **`graphlore_impact` names its `chokepoints`**: from the dominator tree of
    the walked nodes (Cooper, Harvey and Kennedy), the nodes every path to the
    start runs through for many of the others, with how many each `shields`.
    `QuerySet`'s 2,024 dependents within 3 hops: 354 reach it only through
    `django/db/models/__init__.py`, 116 only through `Manager`. 0.07 s.
  - **New tool `graphlore_bridges`** (34 tools): the scope's dependency edges as
    an undirected graph of files, directories or nodes; the bridges (the only
    link between two parts) and cut points (what one side goes through), each
    with what it cuts off, by Tarjan's low-link in one pass. Import edges go
    through the import checks. In the `review` prompt after the layer rules.
- **graph.html opens a node's lines on GitHub.** A node's panel has an
  *On GitHub ↗* link (GitLab and Bitbucket alike) to its `start..end` lines at
  the commit the graph was built from (HEAD when the graph names none), in a
  new tab: GitHub refuses to sit in a frame (`X-Frame-Options: deny`), and the
  page keeps making no request of its own. The repository comes from the
  folder's `git remote` (`origin`, else `upstream`, else the first), read
  locally; only the host and the repository's path reach the page, never a
  user name, token or port, and a host it has no link form for gets no link.
  A Markdown or reST page opens with `?plain=1`, so its line anchors work.
- **Documents link to the code they name** (native engine 0.5.79, schema 7).
  A name of code a document writes — a Markdown code span, a reStructuredText
  object role (`:class:`, `:meth:`, `:func:` …), inline literal or object
  directive (`.. class::`, `.. autofunction::`; a method directive is named
  under its class, a name under `.. currentmodule::` is tried in that module
  first) — is a `documents` edge from the heading it is written under to the
  one definition the name means: its last segments end the definition's
  qualified name and the ones before them are a run of its module path. No
  edge when several definitions answer, for test code, for a module or package
  path, for a code span of one plain word, or from a bare code span to a
  variable or field. 12,278 edges on Django, 263 on httpx; a sample of 30 of
  Django's read right but for one, which the variable rule then removed.
  Before, a document's only edges were the `contains` between its headings.
  - `documents` is in the new `graph._DOCUMENT_RELATIONS`, part of
    `_NON_DEPENDENCY_RELATIONS`: cycles, surprises, layers and
    `graphlore_unreferenced` (same answers on httpx and Django) leave it out,
    and the engine's community detection skips it, so communities stay where
    they were. `graphlore_impact` walks it: the pages that describe a
    definition are what a change to it may need to update.
  - The build reply says `documents: N headings, M links …`.
- **Sphinx documentation written in `.txt` files is read.** A `.txt` file is
  reStructuredText under a `conf.py` whose `source_suffix` names `.txt`
  (`requirements*.txt`, `robots.txt` aside). Django's graph went from 8
  documents to 689, and 14 headings to 6,904.
- **graph.html: a `documents` relation group, and document outlines always
  drawn.** The group has its own colour and filter. A document's page and
  headings are joined by `contains`, which is in the structure group that is
  off by default (it would draw a star around every source file): a community
  of headings read "42 nodes · 0 links". Containment between two document
  nodes (flag 8 in the page data, `file_type: document`) is now drawn whatever
  the structure filter says.
- **`graph.html` shows what graphlore's tools find, not only the graph.**
  - *Findings* (`G`, `#f=`): the cycles `graphlore_cycles` reports (runtime
    import cycles first), the shared state and surprising links of
    `graphlore_surprises`, files that change together, and the candidates of
    `graphlore_unreferenced`. Each row opens its nodes, with the cycle's path
    drawn, and each node carries badges for the findings it is in.
  - The server works them out for the active project's graph, from the tools'
    own JSON, so the page and the tools agree; once per graph.json (path,
    mtime). A tool that fails costs its finding, never the page.
  - A page written for another path than the active project has no findings
    and says why.
  - *Impact* (`I`, `#i=`): what depends on a node, by hop (1–3), in columns,
    with test code counted apart, walked as `graphlore_impact` walks by default
    (the page's `impact:begin` block; a test checks the two on every node).
  - *Details*: a node's span, qualified name, language, route method and
    pattern, and a state node's coupling pairs (hidden ones first); each edge
    row says when an import runs, the edge's context and the line it is
    written at.
  - On a graphify graph: the calls and imports graphlore resolves from the
    source are drawn dotted, and vendored or minified files are hidden behind
    a "vendored files" filter.
  - A resource node (an environment variable, a table) is no longer drawn as an
    external package.
  - Django's page grows from 14.3 to 19.3 MB, and its build from 0 to 15 s of
    analysis.
- **`graph.html`, graphlore's own view of the graph.** Every build writes it
  beside graph.json, whichever engine built the graph (`no_viz=True` skips
  it; graphify is always run with `--no-viz` now), and `cluster_only`,
  `graphlore_set_labels` and `graphlore_prune` write it again. One file that
  needs no network (the drawing code is graphlore's, on a canvas, and a
  Content Security Policy forbids every request), made for large codebases:
  it opens on the communities, one bubble each with the strongest links
  between them, and goes down to one community or one node's 1- or 2-hop
  neighbourhood (400 nodes at most, production code first). Search by name
  or file, a details panel (kind, `file:line`, id, community, connections by
  relation and direction, each a link), filters for relation groups, tests
  and external packages, colouring by community or kind, a back button.
  Names, labels and paths from the repository are embedded escaped and shown
  as text only. A graph over 150,000 nodes is not drawn, and the build says so.
- **A graph viewer of its own, for any graph.json.** The page
  (`src/graphlore/viewer.html`) opens a graph.json the reader picks or drops
  on it, graphlore's or graphify's, with its `.graphify_labels.json` for the
  names, read in the browser: nothing is uploaded and the page still makes
  no request. Every `graph.html` has the "Open graph.json…" button, and the
  page with no graph in it is a standalone viewer, published to GitHub Pages
  by `.github/workflows/pages.yml` (`viewer/`, and `viewer/demo.html` with the
  polyglot fixture). Its `compact()` is the JavaScript twin of
  `viz.page_data`; a test runs it under node on graphify's shapes and the
  native engine's and checks the two agree.
- **The viewer is easier to read and to use.**
  - A node's neighbourhood is drawn in columns instead of a star: what uses
    it on the left, what it uses on the right, the second hop a column
    further out, production code first and grouped by file under the file's
    name. It is never fitted too small to read; the columns that do not fit
    are panned to.
  - Labels never overlap one another or a dot: they are placed by importance
    where they fit, so zooming in shows more.
  - The address bar keeps the view (`#n=<id>&h=2`, `#c=<community>`): a link
    opens it again, and the browser's Back and Forward move between views.
  - Keys: `/` find (`↑` `↓` `Enter` to pick), `Esc` back, `F` fit, `+` / `−`
    zoom, `1` / `2` depth, `?` the list. Zoom and fit buttons too.
  - "Copy for the assistant": a node's panel copies `graphlore_explain`,
    `graphlore_fetch` and `graphlore_impact` calls, its id and `file:line`; a
    community's copies `graphlore_skeleton(community=…)`.
  - On a phone: touch, pinch to zoom, long press for what a node is, and the
    panel as a sheet over the foot of the screen.
- **Prebuilt `graphlore-engine` wheels** (`.github/workflows/engine-wheels.yml`):
  abi3 wheels for Linux (x86-64 and ARM on glibc, x86-64 on musl), macOS
  (universal2) and Windows x64, plus an sdist, each wheel installed and run
  on the polyglot fixture before anything is uploaded. An `engine-vX.Y.Z` tag
  publishes them to PyPI by Trusted Publishing; a pull request touching
  `engine/` builds them without uploading. This is the first step of
  replacing graphify: the plugin can take the engine only as a prebuilt
  wheel, never through a Rust toolchain. The release steps are under
  "Releasing" in `CONTRIBUTING.md`.
- **Implicit coupling is worked out by the native engine** (engine 0.5.77,
  `schema_version` 6, `engine/src/coupling.rs`). The pairing of the
  definitions that share state, which `graph._shared_state` did on every
  call, runs at build time by the same rules: for state that code in two
  files or more touches, each writer with each other definition touching it,
  and the call path that joins the two (calls, dispatch and HTTP, 6 hops) or
  none. A state node carries its pairs in `coupling` (`pairs`, `hidden`,
  `listed` as `[writer, other, hops, forward]`, at most 200, the hidden ones
  first), and a hidden pair is a `couples_with` edge from the definition that
  sees the state to the one that writes it, naming the state in `via` (at
  most 10 per state node; the rest stay on the node and are counted in the
  build reply). `_shared_state` takes the engine's answer where a node has
  one and looks for the path itself otherwise (graphify graphs, older
  schemas, a pair past the limit), so `graphlore_surprises` and
  `graphlore_node_details` say the same either way. `couples_with` is no
  dependency of its own: not a reference for `graphlore_unreferenced`, not an
  edge of a cycle or a surprise, not a step of `graphlore_impact` unless
  `shared_state=True` or `relations="state"`; `graphlore_neighbors` and
  `graphlore_subgraph` show it. Community detection leaves it out. On ureq
  68 pairs, 57 hidden; on this repository 1,232 and 1,081; on the 31 audit
  repositories 3,694 and 3,060, with 1,112 edges. Against engine 0.5.76 on
  those repositories every earlier edge and every community is unchanged,
  and the polyglot audit on native graphs has no finding new or gone. Co-change stays on
  graphlore's side: it is read from git, not from the source.
- **A base's method reaches the methods written for it, in every language
  but Go** (`dispatches_to`, `context: override`, `EXTRACTED`; it was written
  for C / C++ function slots only). A method of a type whose name a method of
  its base, interface, trait or mixin has — the nearest base that declares
  it, constructors left out; where the language has overloads, by
  parameter count, by the types as written when either type has several
  such methods of the name, and in Swift by the labels, which are part of
  the name; in Rust the methods under each `impl Trait for Type`, whether
  or not the type is the project's. `x.connect()` on a trait object now has
  a path to each `connect` written for the trait: 136 edges on ureq (110 of
  the methods no call named before), 83 on this repository (all 83), 1,350 on
  the 31 audit repositories. Community detection leaves these edges out: the
  type's `inherits` / `implements` edge already weighs them, and weighing
  them moves half the nodes to a community of another id for a modularity of
  0.586 against 0.585 (`docs/native-engine.md`). Go is left out:
  an interface is satisfied by shape and no type says which it implements.
- **`benchmarks/inference_gaps.py`**: the uses the compilers bind that the
  native graph lacks (every oracle's `--json` rows), sorted by what stands
  before the name: a closure's parameter, a call's result, an untyped name,
  an initializer's member, a type a member is reached through, a type, a
  bare name, an import. Phase 3 of `docs/rule-sources.md` reads it: a
  closure parameter typed by its call is at most 1.3% of the uses, so that
  inference is not built.
- **The TypeScript compiler as the judge of the native engine's edges**
  (`benchmarks/oracle_typescript.py`). The compiler's own test suite keeps,
  for 7,242 programs, a file the compiler wrote: every name of the program
  and the declaration it is bound to. The script builds the native graph of
  each program and compares: of the edges whose site the compiler has an
  answer for, 98.9% went where it says with engine 0.5.51 and 99.1% with
  0.5.52; what was wrong is the list under Fixed. No rule in it was written
  from memory of the language.
- **The Scala compiler as a second judge** (`benchmarks/oracle_scala.py`):
  the Scala 3 compiler's SemanticDB expect files carry, after every name of
  73 programs, the symbol the compiler bound it to. No Scala compiler runs
  here, so this is the first check of the Scala rules by Scala itself: 73.3%
  of the edges it has an answer for were right with engine 0.5.52, 96.7% with
  0.5.53.
- **The Kotlin and Swift compilers as judges**
  (`benchmarks/oracle_kotlin.py`, `benchmarks/oracle_swift.py`). Kotlin's
  Analysis API tests state, for every element of 186 programs, the symbol
  the compiler resolved it to; Swift's index tests state it for the lines
  their authors chose (16 programs with an answer). Neither compiler runs
  here. Of the edges each has an answer for, 99.7% (Kotlin, 612 edges) and
  92.7% (Swift, 55) were right with engine 0.5.54: the resolver's rules for
  both held. What the lists showed was what the reader never read, below.
- **The Go type checker and rust-analyzer as judges, on whole repositories**
  (`benchmarks/oracle_go.py`, `benchmarks/oracle_rust.py`). Not a test
  suite this time: `go/types` and `rust-analyzer lsif` resolve every name of
  a real repository, and the scripts compare the native graph of the same
  repository with them. On cobra, chi, resty and gin-examples the type
  checker has an answer for 11,961 edges; 99.7% went where it says with
  engine 0.5.55 and all but 4 with 0.5.56. On ureq, ripgrep, axum-realworld
  and actix-realworld rust-analyzer has one for 11,924; 97.5% before, 98.5%
  now.
- **`benchmarks/positions.py`: the places a type can be written, per
  grammar, and whether the reader reads them** (phase 1 of that plan). It
  parses a corpus with each tree-sitter grammar, names every place a name of
  the repository's own types is written by the node that holds it, and asks
  the engine (`file_facts`) whether a use was read there. On the audit's
  repositories: 49,097 names in 13 languages, 88.9% read, and 55 places read
  less than nine times in ten, listed with an example each
  (`benchmarks/results-positions.json` is the baseline). Nothing is fixed by
  this change: it is the list.
- **Language versions, phase 0 of that plan** (engine 0.5.61; no edge
  changes):
  - The native graph's header has `graph.language_versions`: the version
    each file's project states, per language (`engine/src/versions.rs`
    reads `go.mod`, `Cargo.toml`, `.csproj`, `Directory.Build.props`,
    `pyproject.toml`, `package.json`, `pom.xml`, Gradle builds and version
    catalogs, `Package.swift`, `build.sbt`, `composer.json`, Gemfiles and
    gemspecs, `CMakeLists.txt`). No rule depends on it yet.
  - `benchmarks/versions.py` reads each compiler's own table of versions
    and features into `benchmarks/versions/<language>.json` (C#, Java,
    Kotlin, Swift, Rust, Go, C/C++, Scala), with the places its name
    resolver asks for the version.
  - `benchmarks/verify_cases.py --min-version` asks each compiler for the
    oldest version that accepts each case of the checklist
    (`benchmarks/results-case-versions.json`); a case can state `since` /
    `until` and is then compiled in that version. Scala's cases are
    compiled too: 510 of 510 are accepted by their languages.
  - A case of `benchmarks/conformance.py` records how it was found and can
    cite where the rule was read (`source`); `docs/resolution-rules.md`
    shows the versions and the counts.
- **The plan for reading the rules out of the languages' own tools**
  (`docs/rule-sources.md`), and `benchmarks/rule_sources.py`, which fetches
  what it names: per language the compiler's or interpreter's name binder,
  its member and overload lookup, its table of language versions and their
  features, and the specification, as sparse checkouts of 17 repositories
  (300 MB, under a minute) with the commits recorded. The plan covers
  language versions (the engine reads none today), a `source` and `since` /
  `until` on each case of the checklist, languages with no open compiler,
  and the phases: positions from the grammars, binding rules from the
  binders, inference by the numbers.
- **graphify's edges are checked before they count, and the confirmed ones
  are a floor** (`benchmarks/verify_graphify.py`). The comparison with
  graphify took each of its edges as a fact. For Go, Rust and C#
  repositories the compiler is now asked about each one first (confirmed,
  refuted, one implementation of a trait's method, no answer), and the share
  the native graph has is given per kind. On twelve repositories the native
  graph has 82% of graphify's Rust calls and 99% of the ones rust-analyzer
  confirms; 481 of graphify's are refuted. `--baseline
  benchmarks/results-verify-graphify.json` exits 1 when a build lacks more
  of the confirmed edges, per repository and kind, than the baseline: 45 of
  14,400 with engine 0.5.60, 115 with 0.5.59, 346 with 0.5.58.
  `compare_engines.compare_edges(..., pairs=True)` returns every pair only
  graphify has; `oracle_go.py` and `oracle_csharp.py` expose their bindings
  (`uses_of`, `setup`), and Roslyn also says which constructor a `new`
  chose.
- **Roslyn as the judge of the C# edges** (`benchmarks/oracle_csharp.py`):
  the C# compiler's semantic model, on one compilation of every source of
  a repository. On todoapi, RestSharp, commandline and aspnetcore-realworld
  it has an answer for 10,251 edges, and 96.2% go where it says with engine
  0.5.57. The two clusters left are named in `docs/native-engine.md`: a
  type and its generic namesake (`RestResponse`, `RestResponse<T>`), and an
  extension overload chosen over an instance method.
- **`benchmarks/verify_cases.py` checks Kotlin, Swift and C# too** (kotlinc,
  swiftc, `dotnet build`): every case of the checklist but Scala's has now
  been compiled by its own language, and all are accepted.
- **`benchmarks/verify_cases.py`** gives each case of the rule checklist to
  the language's own compiler or interpreter (10 of the 14 languages have
  one here): a case the language rejects says nothing about the rule.
- **The name-resolution rules of each language as a list**
  (`docs/resolution-rules.md`, `benchmarks/conformance.py`): 406 rules in 14
  languages, each a small project with the edge the rule says is there and
  the edge that must not be. The first 185 are scopes and shadowing, imports,
  member lookup through bases, mix-ins and extensions, and overloads by
  arity; the other 221 are the places a type is written outside a
  declaration (a cast, a pattern, a loop variable, an alias, a wrapper, a
  declared result) and what each language has of its own. Engine 0.5.45
  followed 356 of them; 0.5.46 follows all 406 (see Fixed), and the list has
  414 with the rules 0.5.47 found on repositories.
  `--baseline benchmarks/results-conformance.json` says what a change fixed
  and exits 1 on what it broke.
- **A built-in code search index**, so `graphlore_locate` and the duplication
  scan's similarity tier work without the `[semble]` extra (`search.py`). Chunks
  are the span engine's definitions (a class holds only its own lines), so every
  hit joins to its graph node exactly; module code between definitions becomes
  low-weight chunks, and files the span engine cannot read are cut into windows
  and counted. Ranking is identifier-aware BM25F over the definition's name, its
  path and its body (`getUserName`, `get_user_name` and their parts share terms),
  an overlay from the graph (a node's docstring and the names of its callers and
  callees), an exact-name boost for symbol queries, and a prior that ranks test
  code, examples and type stubs below the implementation and spreads a ranking
  over files. The index is built once per project and refreshed per call by file
  (mtime, size); hidden, dependency, vendored, minified, oversized and binary
  files are skipped and counted, and a cap says what it left out.
- **An optional dense tier** for it, the `[embed]` extra (model2vec, numpy):
  static code embeddings (`minishlab/potion-code-16M-v2`, or
  `GRAPHLORE_EMBED_MODEL`) fused with BM25 by weighted reciprocal rank.
  Vectors are cached by text hash under `GRAPHLORE_CACHE_DIR` (default
  `~/.cache/graphlore`, never in the project), so an edit re-embeds only the
  definitions it changed. Without the extra, or offline with no cached model,
  the index answers with BM25 and the reply says why. The plugin installs it.
- `backend` in `graphlore_locate` and `graphlore_duplication_scan` replies:
  which backend answered (`builtin` / `semble` / `custom`) and, for the built-in
  index, `mode` (`hybrid` / `bm25`), its tiers, what it indexed and skipped, and
  `dense_unavailable`. The text reply ends with a `Search:` line.
- `score_kind` in `graphlore_duplication_scan`, and a default floor per backend:
  0.7 on embedding scores (semble, built-in hybrid), 0.5 on the built-in
  BM25-only index's tf-idf cosine. On the built-in index each seed is anchored
  on its own definition's chunk instead of a search for its first lines.
- `benchmarks/search.py`: the built-in index (BM25 and hybrid) against semble on
  the query set semble publishes for its own benchmark, scored the way semble
  scores it (NDCG@10, recall@10, cold index time, warm query p50), plus the
  calibration behind the duplication floors. On that set (1,251 queries, 63
  repositories, 19 languages) the built-in index scores NDCG@10 0.814 with BM25
  alone and 0.809 hybrid, against semble's 0.852; on the 44 repositories not
  used to choose its constants, 0.799 and 0.797 against 0.842. The dense tier
  helps semantic queries and some languages and costs others, so on this set it
  does not raise the mean. Results in `docs/benchmark.md` and
  `benchmarks/results-search.json`.
- A kernel seam for an accelerator: the tokenizer and the BM25F loop sit behind
  `_Kernel`, a `graphlore_accel` module with `KERNEL_ABI == 1` replaces the
  Python reference when installed (`GRAPHLORE_SEARCH_KERNEL=python` forces the
  reference), and `tests/fixtures/search_golden.json` holds the terms and
  bit-exact scores it must reproduce.
- **What the native engine leaves without an edge, by reason.** `python -m
  graphlore_engine build ROOT --unresolved PATH` (engine 0.5.15) also writes
  every call that got no edge although its name is the one callable of that
  name in the project, with the reason the walk stopped (`untyped local or
  parameter`, `closure parameter outside any definition`, `type: no such
  member`, …); graph.json is the same with or without it.
  `benchmarks/unresolved.py` counts them by reason and language for one
  repository or a directory of them, leaves vendored and minified files out,
  prints samples and compares with an earlier run. On the 31 audit
  repositories: 6,796 calls, more than a third of them in the file-level
  callbacks of JavaScript, TypeScript and Ruby test DSLs
  ([native-engine.md](docs/native-engine.md#what-is-left-without-an-edge)).
- **Files that change together.** graphlore reads the project's git history
  (one local `git log`: the last 1000 commits that are not merges, renames
  followed, commits of more than 30 files skipped) and measures, per pair of
  files, code-maat's degree of change coupling; cached on `HEAD`, for graphify
  and native graphs alike, nothing written to `graph.json`.
  `graphlore_surprises` lists in `co_change` the source files that change
  together with no edge of the graph between them (tests left out), and
  `graphlore_node_details` the files a node's file changes with most and
  whether the graph joins them (`linked`). Both say how much history was read
  (`history`), and a shallow clone or a history under 10 commits is named
  rather than shown as an empty list. On nine audit repositories deepened to
  their last 1000 commits, 239 such pairs, read by hand all real: a websocket
  client and its server, Rails routes and models with `schema.rb`, parallel
  implementations kept in step; `git log` took at most 230 ms.
- **Shared state, pair by pair.** Each `shared_state` row of
  `graphlore_surprises` lists its `pairs` (a writer and another definition
  touching the state), whether a call path joins them (`call_path`, either
  way, over calls, dispatch and HTTP, within 6 hops) and whether their files
  change together (`co_change`). The score counts hidden pairs (no call path)
  instead of files that import neither the other, and a hidden pair whose
  files change together raises it again; a row whose pairs are all joined by
  calls says so (`every pair is joined by a call path as well`).
- **Routes and HTTP requests in the native engine** (graph schema 5, engine
  0.5.0), in Python, JS/TS, Java, Kotlin, C#, Go, Rust, Ruby and PHP: every
  route is a `type: route` node with its
  `method`, its full `pattern` and a normalized `key` (`GET /api/v1/users/{}`),
  joined to its handler by a `handles` edge. The full path is composed across
  files, which `graphlore_routes` cannot do: FastAPI `APIRouter(prefix=…)` and
  `include_router(…, prefix=settings.API_V1_STR)` (a constant's value is
  read), Flask blueprints, Express `app.use('/api', router)` and
  `app.use('/x', require('./x'))`, Fastify `register(…, { prefix })`, NestJS
  `setGlobalPrefix`; within a file, Spring and JAX-RS class prefixes, Ktor's
  nested `route("p") { … }` and ASP.NET `[Route]` controllers and `MapGroup`
  groups (kept per method, so two `var group = …` do not mix), chi `Route`
  lambdas, actix scopes, the Rails `routes.draw` DSL (`resources`,
  `namespace`, `scope`) and Laravel `prefix()->group()`; across files, gin /
  echo groups (`v1 := router.Group("/v1")`) and the router passed to a
  function (`addUserRoutes(v1)`), axum `.nest("/api", users::router())` /
  `.merge(…)` and actix `.configure(routes)`, and Laravel's route-file prefix
  (`Route::prefix('api')->group(base_path('routes/api.php'))`, Laravel 11's
  `withRouting(api: …)`). A Rails `"articles#index"` or Laravel
  `[UserController::class, 'store']` handler is the controller's method (a
  singular `resource :user` is `UsersController`'s). A handler
  written as a lambda that makes one call (`post { users.register(ctx) }`,
  `(req, res) => ctrl.show(req, res)`) is the method it calls. A prefix whose value is unknown is written as a parameter
  (`/{API_PREFIX}/users`) and the node says `prefix_unresolved`. Requests the
  code makes (`fetch`, `axios` and clients made by `axios.create({ baseURL })`,
  generated SDKs such as `client.get({ url: '/api/v1/items/' })`, jQuery,
  Angular `HttpClient`, `EventSource`, `requests`, `httpx`, `aiohttp`, Feign
  `@RequestLine`, the mappings of a `@FeignClient` / `@HttpExchange` /
  `@RegisterRestClient` interface and Retrofit's `@GET` (requests, not
  routes, unlike `graphlore_routes`), `RestTemplate`, `WebClient` /
  `RestClient`, MockMvc, RestAssured, the Ktor client, C# `HttpClient` with
  a relative URL such as `$"todos/{id}"`, Go `http.Get` / `http.NewRequest`,
  reqwest / ureq, HTTParty / Faraday, Guzzle and Laravel `Http::`, and in
  tests rack-test and Laravel's `$this->getJson(…)`) are
  linked to the route they reach by `http_calls`: `EXTRACTED` when the method
  is known and every segment matches (a parameter or a template hole against
  a parameter), `INFERRED` for a value against a parameter, an unknown method
  or base, or several candidates. A path several routes take goes to the
  nearest. Only production code is linked: requests in tests are counted
  (`report.http.test_calls`), as are those to another host and those whose URL
  the source does not spell out. `graphlore_impact` follows both relations, so
  a handler's dependents reach the client code that requests it, and
  `relations="http"` names them. In fastapi-template all 23 requests of the
  generated SDK reach their 23 handlers, in kotlin-spring-realworld the 6
  Feign requests theirs, and in todoapi 7 of the 9 `HttpClient` requests (the
  other two go to routes `MapIdentityApi` adds at run time), and in
  gin-examples a browser `EventSource('/stream/' + id)` the Go handler of
  `GET /stream/:roomid`. Across the 31 audit repositories, 2375 of
  `graphlore_routes`' 2376 rows are routes of the native graph (69 with a
  longer path; 60 with a closure kept in a variable for a handler, which the
  native graph names by the function around it). Builds take 7% longer
  (median of ten repositories against engine 0.4.0).
- On a native graph (schema 5), `graphlore_routes` lists the graph's route
  nodes (`source: "graph"`): the full path, the handler, and `called_by` /
  `callers`, the code whose requests reach the route; on a graphify graph it
  reads the source as before (`source: "source"`). `graphlore_node_details`
  has an `http` section: the routes a handler serves and who requests them,
  the routes a client definition requests, or a route's handlers and callers.
- **Shared state in the native engine**: variables, constants and class-level
  fields are nodes in all 14 languages (`kind: variable | constant |
  property`), and the definitions that read or write them are linked by
  `reads` / `writes` edges: assignments, `+=`, `x[k] = v`, `del`, `++`, and a
  mutating method (`append`, `set`, `clear`, …) on a collection or a builder,
  `INFERRED` since only its name says so. Locals, parameters and Python names
  assigned without `global` are left out; a constructor setting its own
  object's fields builds it and couples nothing. Two definitions touching one
  such node affect each other without either calling the other. Member reads
  of a property or constant that were `references` are `reads` now. Fields of
  instances count too (`self.x`, `this.x`, `@x`, declared fields), and so do
  **resources**, by a literal key: environment variables (`os.getenv`,
  `process.env.X`, `ENV[...]`, …), files (`open(p, "w")`, `fs.writeFileSync`,
  …), tables named in SQL strings or reached through an ORM model
  (`User.objects.filter`, `Post.create`, `db.Items.Add`; the model's table
  from `__tablename__`, `Meta.db_table`, `@Table`, `$table`, `DbSet<T>`, …),
  events a project both emits and listens for, and cache keys
  (`localStorage`, Redis-like stores). A resource is a `type: resource` node
  only when two definitions touch it. On the 31 audit repositories this adds
  16% edges; builds take 15% longer (median). Schema 4, engine 0.4.0.
- **`graphlore_impact(shared_state=True)`** walks shared state: the
  dependents of a writer include the code that reads what it writes, the
  dependencies of a reader the code that writes what it reads (a `written_by`
  step). By default reads and writes are not walked and are counted in
  `state_nodes_skipped`; `relations="state"` names them.
- **`graphlore_surprises` lists shared state** (`shared_state`): variables,
  fields and resources written in one file and read or written in another,
  scored by whether the files import each other, their top-level directories
  and their communities.
- **`graphlore_node_details` says what a definition reads and writes**, and
  which other definitions share that state with it, and how.
- **A native extraction engine, `engine/`** (experimental, opt-in): graphlore's
  own extractor, written in Rust and built with maturin + PyO3 into a separate
  package, `graphlore-engine`, with tree-sitter grammars for Python,
  JavaScript, TypeScript, TSX, Go, Java, Kotlin, Scala, C#, Rust, Swift, C, C++,
  Ruby and PHP compiled in — nothing is downloaded and nothing reaches the
  network. It writes a graphify-compatible `graph.json` with a node per file,
  per definition and per Markdown / reStructuredText heading, and the
  `contains` / `method` / `case_of` edges between them. Each definition node
  carries its real span (`region_start`, `end_line`, `source_location` as
  `L13-L15`), `kind`, `qualname` and `language`; Rust `#[cfg(test)]` and
  `#[test]` items are marked `test`. Ids and labels follow graphify's scheme
  (25 of the 26 code definitions in the polyglot fixture get the same id and
  parent from both engines). The definition rule is a port of `spans.py`'s: on
  ~95,000 definitions in real Go, JS, TS, Rust, Ruby, Java, C#, PHP, Kotlin,
  Swift, Scala and C/C++ files it returns the same spans as `spans.py`, apart
  from 2.5% of C/C++ headers where the grammar versions differ, and on 30,000
  Python definitions the same spans as the stdlib `ast`. Per language, a module
  overrides only what its grammar does differently. No communities yet; every
  native build says so.
- **Imports, calls, bases and type references in the native engine**, in all
  14 languages. The engine reads import statements, calls and constructions,
  base lists, types in signatures, fields, variables and type arguments,
  decorators and attribute reads, and resolves them the way each language
  does: module paths per language (Python's root rules, JS/TS relative paths
  with `tsconfig.json` paths and workspace packages, `go.mod`, JVM / C# / PHP
  packages and namespaces, Cargo crates and the module tree, Ruby
  `require_relative`, SwiftPM targets, C/C++ includes), names through the
  enclosing scopes, the file, its imports and re-exports, its package or
  namespace, and receivers through typed parameters, fields, assigned
  constructions and declared return types (builder chains included). What that
  finds is `EXTRACTED`; a unique name across the project, with import
  evidence for a method, is `INFERRED`; anything else gets no edge and is
  counted in the build reply. Import edges carry `runs` (module-level,
  deferred, type-checking); external modules and bases are `type: external`
  nodes with an `ecosystem`. Properties (C#, Swift, Kotlin, TS/JS class
  fields) and module-level constants are nodes. graph.json schema 2. Compared
  with graphify on the 31 audit repositories, the native graph has 77% of
  graphify's call edges, 75% of its file-level imports, 96% of its bases and
  85% of its type references, while 15% of its calls are inferred against
  47% of graphify's; most of the rest is graphify's name guesses and artefacts
  (`docs/native-engine.md` has the per-language table and samples). Builds stay
  3–6 times faster than graphify's.
- **Communities in the native engine** (`engine/src/community/`): Leiden on the
  internal nodes, with edges weighted by what they say (containment and calls
  1.0, bases 1.5, imports 0.7 / 0.4, type references 0.5), by confidence
  (`INFERRED` × 0.5) and by where their ends live (same directory × 1.25, other
  top-level directory × 0.6, test to production × 0.1), plus a weak tie between
  the files of a directory; external nodes join their neighbours' community.
  Then graphify's rules (isolated nodes alone, oversized and sparse
  communities split, ids by size) and names after the most connected member,
  prefixed with the directory most members share. Nodes are visited in the
  order of a hash of their id and a build starts from the previous graph's
  communities and settles, so after a one-file change 99.8–100% of nodes keep
  their community; ids are kept by overlap, and a name saved for a community
  stays while its members mostly do (stale ones are dropped from
  `.graphify_labels.json`, and the build says how many). On the 31 audit
  repositories there are as many communities as graphify finds (90.5 against
  90.6 per repository), with 87% of a community's members in one directory
  (graphify: 83%) and 8% of test nodes in a production community (21%).
  graph.json schema 3: `community` / `community_name` on every node and
  `graph.communities` in the header. `python -m graphlore_engine cluster GRAPH`
  detects them again.
- **Incremental native updates**: every native build writes a facts cache
  (`graphify-out/cache/graphlore-native.bin`), and `graphlore_build(update=True)`
  reuses the facts of the files whose size and modification time, or content,
  are unchanged, and parses the rest; resolution and communities run over the
  whole project, so an update writes the graph a full build writes. retrofit:
  2.6 s for a full build, 1.0 s for an update after one file changed. The build
  reply says how many files were parsed and reused; `verbose=True` adds the
  time per phase.
- **`benchmarks/compare_engines.py --communities`** compares the two engines'
  communities: count, sizes, modularity, directory purity, test mixing and
  their agreement (NMI).
- **`graphlore_build` on a native graph trusts its edges**: `ImportChecker`
  takes an edge's `runs` as when the import runs and rejects nothing, and the
  calls and imports `resolve.py` adds to graphify's graphs are not added to a
  native schema-2 graph (`graph._engine_resolved`).
- **`benchmarks/compare_engines.py` compares edges** (imports as file pairs;
  calls, bases and type references over the definitions both engines have),
  and **`benchmarks/polyglot.py --engine native`** runs the whole audit on
  native graphs (built into `graphlore-native/`). On the 31 repositories it
  raises no high finding (7 on graphify's graphs) and no `FETCH-NO-SPAN` (94),
  and every tool but the community ones answers as on graphify's graphs.
- **`GRAPHLORE_ENGINE`** picks the extractor `graphlore_build` uses: `graphify`
  (the default, unchanged), `native` (an error naming the install command when
  the engine is missing; `mode` and `cluster_only` refused; `update` rebuilds
  the whole graph) or `auto` (native when installed, graphify for what native
  cannot do and for updates of a graph graphify built). The native build runs
  in a child process bounded by `GRAPHLORE_TIMEOUT`, and records
  `built_at_commit` for freshness. With the native engine chosen, a file whose
  Python tree-sitter grammar is missing (no `[treesitter]` extra, or offline)
  gets its spans from the engine's compiled-in grammars.
- **`benchmarks/compare_engines.py`**: the native graph of a repository against
  graphify's, per language — exact, near and same-file matches, what only one
  engine has, and whether matched definitions share a parent and relation.

### Changed
- **The tree-sitter span walk is 3–5× faster, with the same spans.** It caches
  the per-type definition check, looks fields up by id (skipping fields the
  grammar does not have), does not descend into leaves, and tries a bound
  anonymous function only on a node with a `value` or `left` field. On
  abseil-cpp the walk went from 4.6 s to 1.0 s, and on guava from 14.7 s to
  4.4 s. Parsing is unchanged. The spans are identical on all 5,511 files of the
  polyglot clones plus abseil-cpp and guava.
- `GRAPHLORE_SEMANTIC_BACKEND` unset (or `auto`) means semble when it is
  installed and builds its index, else the built-in index; when semble is
  installed but fails, the reply's `backend.note` says so. `builtin` and
  `semble` pin one; a custom spec that fails is still an error.
- `graphlore_locate` stays on the `lean` surface and `GRAPHLORE_TOOLSET=locate`
  no longer falls back to `lean` in a default install; both now happen only when
  `GRAPHLORE_SEMANTIC_BACKEND` names a backend that is not available.
- The Hugging Face offline flags are set by `config.export_offline_env()`, shared
  by semble and the built-in dense tier.
- **Three replies that could run past 90 KB are cut, and say what they left
  out** (the polyglot audit's `REPLY-TOO-LARGE` on native graphs, five to
  none). `graphlore_neighbors` takes `limit` (200): past it the result carries
  `total`, `truncated` and `counts` by relation and direction (retrofit's
  `Call`, 752 neighbors: 99 KB to 25 KB as JSON). `graphlore_fetch` returns one
  definition whole up to 8,000 tokens or `budget_tokens`, whichever is larger;
  a longer one is cut at a line with `cut` (`lines_shown`, `lines_total`,
  `tokens_total`), `lines_left_out` and a hint naming `graphlore_skeleton` and the budget that
  returns all of it (guzzle's 3,100-line `CurlFactory`: 124 KB to 29 KB).
  `graphlore_same_names` lists the first 25 definitions of a name and counts
  them all in `definitions_total` (cpr's 647 definitions named `TEST`: 134 KB to 6 KB).
- With the native engine, `graphlore_build(cluster_only=True)` detects the
  communities of the graph on disk again (it was refused), and `update=True`
  is incremental (it rebuilt everything); under `GRAPHLORE_ENGINE=auto` both
  still go to graphify when the graph on disk is graphify's.
- On a native graph built before the engine detected communities,
  `graphlore_communities` says so and names `graphlore_build(cluster_only=True)`.
- `graphlore_fetch` returns the lines a native property or constant node
  carries (`region_start`..`end_line`) when the span engine has no span for it
  and the file is unchanged since the build, instead of a line window.
- **A call of an overloaded name that the arguments do not decide is an
  `INFERRED` edge to each overload that fits** (native engine 0.5.5; Java,
  Kotlin, Scala, C#, Swift, C++), where it was an `EXTRACTED` edge to the
  first. `baseUrl(server.url("/"))` may be `baseUrl(String)`, `baseUrl(URL)`
  or `baseUrl(HttpUrl)`: all three are callers' targets now, so
  `graphlore_impact` on any of them lists the call, and `strict=True` (only
  extracted edges) leaves it out. 999 calls of the 31 audit repositories
  changed this way; the share of `INFERRED` calls goes from 20% to 29%.

### Fixed
- **Macros that made up definitions, a gtest test's name and a C++ class
  before its constructor** (`spans.py` and the native engine 0.5.76). A
  C++ `TEST(Suite, Name) { … }` / `TEST_F(Fixture, Name) { … }` (a function
  with no return type, named in capitals, given two bare names) is
  `Suite.Name`, not a function called `TEST` 810 times over; a `TEST_F`
  test is a method of its fixture, so the fixture's fields type what it
  calls (leveldb: 333 more calls, 104 reads). C and C++ sources are parsed
  with a macro alone on an indented line before a call blanked (Unity's
  `EXPECT_ABORT_BEGIN` / `TEST_ASSERT(0);`): the parser read the pair as a
  declaration and lost the functions after it (118 made-up definitions in
  one cJSON test file, none now). A TypeScript `const` or variable directly
  in a `namespace` is a definition, as a module's is. In a member of
  `Status`, `Status::OK()` names the class before `::`, not the
  constructor of its name the member lookup found first ([class.qual];
  conformance case `cpp/class-before-its-constructor`).
- **Definitions graphify finds that the span rule missed, checked against
  the source** (`spans.py` and the native engine 0.5.75, the same rule).
  Of the 2,020 definitions only graphify had on the 45 audit repositories,
  1,619 are none (PHP closures, Rust `impl` and Swift `extension` blocks of
  a type defined elsewhere, names bound to an import, forward declarations);
  of the rest, these were missing and are now read: a C# `delegate`, a
  conversion or arithmetic `operator` (`operator string`, `operator+`) and an
  indexer (`this[]`); a Rust `macro_rules!` macro, named `name!` so that it
  never answers a lookup of the function `name`; a Swift `subscript` (its
  `name` field is its result type, so a keyword-named definition now takes
  its keyword first) and every name of a `case a, b, c` line, not only the
  first; a C `typedef void (Cb)(int);`, whose name is in parentheses (also
  `TEST_SETUP(Group) {`, named `Group`). C and C++ sources are parsed with a
  capitals-only macro after a declarator or a parameter list blanked
  (`int count GUARDED_BY(mu);`, `void f() REQUIRES(mu);`, on its line or the
  next): the parser took the macro for the declarator, which lost the field
  and made up a method `GUARDED_BY` (leveldb: 41 fields, their reads and
  writes, and calls of `Mutex::Lock` now going to the class that defines
  it).
- **Native engine 0.5.74: Scala's rules, read from the Scala 3 typer**
  (phase 2 of `docs/rule-sources.md`, which every language of the plan has
  now been through; 292 rules in `benchmarks/rule_inventory.py`, 245 held by a
  case): a wildcard import beats a member of the package another compilation
  unit defines, and `export p.m` makes m a member of the object that writes
  it.
- **Native engine 0.5.73: Python's, PHP's and Ruby's rules, read from their
  references** (phase 2 of `docs/rule-sources.md`; 19 cases): Python
  `global` / `nonlocal` make an assignment bind the outer name, and PEP 695
  type parameters hide a class of their name; Ruby looks members up in the
  class, its modules from the last included, then the superclass, a local
  only exists from its first assignment, and a constant is looked up
  lexically before the ancestors; a PHP trait's methods come before the
  parent's, a class name does not fall back to the global namespace, and
  `\Name` is the global one (128 of guzzle's `\InvalidArgumentException`
  references no longer name its own class of that name).
  `benchmarks/rule_inventory.py` covers Python (15 rules, 14 held), PHP
  (12, 10) and Ruby (10, 9).
- **Native engine 0.5.71: Swift's, C's and C++'s rules, read from their
  compilers** (phase 2 of `docs/rule-sources.md`; 19 cases): overloads are
  of one scope (a local function's are its own; `::f` and `ns::f` are not
  overloads of each other); a C struct tag is its own name space and a C++
  function hides the class of its name; `::f()` is the global one; an
  inline namespace's members are the enclosing namespace's; `a + b` calls a
  C++ member `operator+`; an integer literal prefers an `int` parameter and
  a string literal a `const char*`; a non-template (C++) or non-generic
  (Swift) overload wins a tie when every argument is a literal; `p + 1` in C
  and C++ is of unknown kind. `benchmarks/rule_inventory.py` covers Swift
  (16 rules, 13 held) and C / C++ (21 rules, 17 held).
- **Native engine 0.5.69: Kotlin's rules, read from the Kotlin
  specification** (phase 2 of `docs/rule-sources.md`; 13 cases): `a + b`,
  `a[i]` and `a foo b` call the operator or infix function of a's type;
  `super<A>.f()` is A's member; extensions are chosen in the specification's
  order (local, imported by name, same package, star-imported).
  `benchmarks/rule_inventory.py` covers Kotlin (24 rules, 20 held).
- **Native engine 0.5.68: Java's rules, read from the JLS and javac**
  (phase 2 of `docs/rule-sources.md`; 14 cases): `Outer.this.m()` is the
  outer class's method; a field an interface declares is a constant of it
  (read in implementing classes); a number literal picks a primitive overload
  before a boxed one, and an integer literal the narrowest primitive.
  `benchmarks/rule_inventory.py` covers Java (30 rules, 26 held).
- **Native engine 0.5.67: TypeScript's rules, read from the compiler's name
  resolver** (phase 2 of `docs/rule-sources.md`; 10 cases): where a type is
  written, a value of the name does not hide the type (`const Repo = 1`
  beside `interface Repo`); `typeof x` keeps its value meaning; interfaces of
  one name merge. `benchmarks/rule_inventory.py` covers TypeScript and
  JavaScript (31 rules, 26 held), and `verify_cases.py` compiles a case that
  writes its own `tsconfig.json` with `tsc -p`.
- **Native engine 0.5.66: Go's rules, read from the Go specification and
  go/types** (phase 2 of `docs/rule-sources.md`; 15 cases): a selector is the
  field or method at the shallowest depth of embedding, and each clause of a
  `switch` / `select` is a block of its own. `benchmarks/rule_inventory.py`
  covers Go (29 rules, 23 held).
- **Native engine 0.5.65: Rust's rules, read from the Rust Reference and
  rustc** (phase 2 of `docs/rule-sources.md`; 15 cases citing the
  Reference's rule identifiers):
  - a `match` arm's binding is a name of that arm only;
  - `Self` in a struct's own fields is the struct;
  - a module and a function of one name are told apart (`log::write()`,
    `log()`);
  - a `use` written in a block holds in the block and shadows the module's;
  - a glob import's names are kept for resolution, and an item of the module
    shadows them;
  - `use m::f;` in an inline module starts at that module's `m` (2018), and an
    inline module's items are no names outside it;
  - a name in `#[derive(…)]` is no value read.
- **`benchmarks/rule_inventory.py`** covers Rust (38 rules, 31 held).
- **Native engine 0.5.64: C#'s binding rules, read from the C# standard and
  Roslyn's binder** (phase 2 of `docs/rule-sources.md`). 18 cases written
  from the reading, each citing the section and the binder function:
  - an overload is chosen by a parameter written as a predefined type
    (`Write(string)` over `Write(object)` for `Write("x")`), where every
    overload was an `INFERRED` edge before;
  - a `params` / `vararg` candidate that needs its expanded form ranks below
    one that does not (C#, Java, Kotlin);
  - of extensions in sight, those of the closest namespace around the use;
  - a type of another namespace block of the same file is not in sight.
- **`benchmarks/rule_inventory.py`**: every rule a language's specification
  and binder state, with the case that holds it or why the engine does not
  follow it (C# first: 54 rules, 47 held).
- **Native engine 0.5.63: places a value is written that were not
  recorded**, listed by `benchmarks/positions.py --values` (541 cases in the
  checklist, all hold). 97.7% of 162,839 names of the audit
  repositories' own values are read now:
  - Python, JavaScript, TypeScript, Rust: a member read or written through a
    local or a parameter (`ctx.headers`, `request._noPipe = true`). The state
    reader dropped any use whose head the file neither declares nor imports,
    a local included. About 1,900 `reads`, 1,100 `references` and 220
    `writes` more on the audit repositories; many are `INFERRED`.
  - Swift `.case` beside a value whose type gives it (`h.section == .header`,
    an assignment, `case .body:`) is a reference to that type's case.
  - A Rust macro's arguments are read for member reads and writes as well as
    calls (`assert_eq!(false, args.crlf)`).
  - `opt[URI]("x")` (Scala) and `parse::<T>()` (Rust) are calls.
  - A local assigned a bare name holds what the name does (`const request =
    first;`); a member set in a C# initializer (`new Article { Author = author
    }`) declares no local.
- **`benchmarks/positions.py --values`**: the places a name of the project's
  own functions and values is written, with the share the engine records
  (`benchmarks/results-positions-values.json`); the type measure leaves out
  documentation, `dist` and minified files now.
- **Native engine 0.5.62: places a type is written that were never read**,
  listed from the grammars by `benchmarks/positions.py` (536 cases in the
  checklist, all hold). The share of the repositories' own type names the
  reader records went from 88.9% to 99.6%; 4,300 reference edges and
  950 calls more on the 45 audit repositories, with the compilers'
  agreement unchanged (Go 12,273 of 12,278).
  - Every language: a closure's own parameters and result.
  - Go: what a defined type is defined as (`type Key Opt`), a constant's
    type, the types of a slice or map literal, the type handed to `make`; a
    package's `const` / `var` is the source of its own uses.
  - C, C++: the type of a declaration and what a `typedef` names.
  - Java: `throws`, `T.class`, the types of a for-each variable, a varargs
    parameter and an interface's constant.
  - Swift: `throws(E)`, a protocol property's type, `(any P).self`;
    `Box<T>(…)` is a construction of `Box`.
  - C# `new T[n]`; Scala a `val`'s declared type, `new Outer.Inner(…)` and
    `new p.T[A](…)`; Rust the struct a pattern takes apart.
  - C++: `T{…}` is a construction of `T`; the result type of a member
    function declared in its class, explicit template arguments of a call,
    a trailing result type and a `friend` are references.
  - TypeScript: a function type's parameters name their types; their names
    were read as types (`(err: Err) => void` gave a reference to a value
    `err`).
- **Native engine 0.5.60: the rest of graphify's confirmed edges, in Rust
  and Go** (510 cases in the checklist, all hold). Of the 115 confirmed
  edges the native graph lacked 45 are left, none in Go:
  - **Rust: the types of a tuple struct's and a tuple variant's fields**
    (`struct Override(Gitignore);`, `Loaded(Ignore)`) are references; they
    were never read.
  - **Rust: a `const` / `static` item is the source of its own uses**, its
    type and what its value names (they left from the file).
  - **Rust: `crate::` starts at the file a manifest names** (`[[bin]] path =
    "crates/core/main.rs"`). A crate with no `src` directory resolved none
    of its `crate::…` paths: 88 imports and 57 calls on ripgrep.
  - **Rust: an `impl` is of the type its own file names.** Where two
    modules of a crate each declare a private type of one name, a member of
    one was taken from the other's `impl` (`Config::default()` in
    `standard.rs` linked to `json.rs`, `EXTRACTED`).
  - **Rust: `io::Error::error_message(m)`** is the method a trait of the
    project gives the library's type, and the types a trait is written with
    in an `impl` (`impl From<Config> for Agent`) are the implementing
    type's references.
  - **Go: every result of a function names its type** (`([]Completion,
    ShellCompDirective)`: only the first was read), and a method value
    handed to a call (`time.AfterFunc(d, cb.onTimeout)`,
    `r.Use(middleware.Logger)`) is an `indirect_call`, as a bare function
    handed over already was (it was a `references` edge).
- **`compare_engines.py` gives the same numbers on every run.** Of two
  native definitions with one name in a file, which one stood for both
  depended on the order of a set: the C/C++ header references of cpr came
  out as 88% or 91%. A C# partial type is compared as one type.
- **Native engine 0.5.59: the confirmed edges of graphify's the native graph
  lacked** (502 cases in the checklist, all hold). All C#, from
  `verify_graphify.py`; 260 confirmed calls were missing, 28 are:
  - **What a property's accessor calls is the property's call.** The uses in
    `get { … }`, `set => …` and `=> expr` left from the class around; they
    leave from the property now (`Def::computed`), as a method's do from the
    method.
  - **A namespace written as a block sees the extensions of the namespaces
    around it** (`namespace N.Tests.Unit { … }` and an extension class in
    `N.Tests`), as one written for the whole file did.
  - **A brace an `#if` opens and a later `#if` closes** (`#if NET` / `if
    (…) {` / `#endif`) no longer hides the members after it. The parser
    paired the brace inside the group and lost the rest of the class: every
    call of `RestClient.Dispose()` had no target. The directive lines of
    such a group are blanked before parsing (`parse::blank_expression_branches`,
    and `spans._blank_expression_branches` for the span engine).
  - **A local assigned a member read is what the member holds** (`var sut =
    Parser.Default;`): read in Go and Rust since 0.5.56, never in C#.
  - **`new T { … }` with no argument list calls the constructor that takes
    none**, and a partial type's constructors are those of every file that
    declares it.
  - `using RestSharp.Serializers;` beside a property `RestClient.Serializers`
    is the namespace again (the misparsed class had made the property a
    top-level name).
- **Native engine 0.5.58: the gaps the compilers had left open** (496 cases
  in the checklist, all hold):
  - **C#: a type is told from its generic namesake by the type arguments
    written** (`RefFact::arity`): `RestResponse` beside `RestResponse<T>`
    each get their own references and constructions, and `List<string>` is
    never a project class `List` that takes none. A call written with more
    type arguments than any method of the type takes is the extension's
    (`parser.ParseArguments<A, B>(args)`). The type a local is declared
    with and `typeof(T)` are references. With Roslyn as the judge, 98.1% of
    10,344 edges go where it says (96.2% with 0.5.57).
  - **Kotlin: a constructor parameter written `val` / `var` is a property
    of the class**, a node like any other: reads and writes of it had no
    edge at all (586 `reads` and 551 `defines` gained on the audit's
    Kotlin sources). The name of an argument given by name reads nothing.
  - **Swift: `Self()` constructs the type around.**
  - A name read where a type is built (`new Foo { … }`) or inside a
    `generic_name` is no value: C# properties named like their type
    (`HttpClient HttpClient`) were read by every `new HttpClient()`.
- **The comparison with graphify is measured again** on engine 0.5.58
  (`docs/native-engine.md`): the shares of graphify's edges the native graph
  has are what they were (calls 85% and 90% on the two sets), with 16,288
  and 20,030 type references where 0.5.50 had 14,114 and 15,974.
- **Native engine 0.5.57**: a type named as a value through something is a
  reference only when that something is what declares it (or a module):
  C# `Maybe.Nothing<T>()` beside a class `Nothing<T>` was a reference to the
  class, 55 times in commandline. The name of a generic member or callee
  (`generic_name`) is no value read.
- **Native engine 0.5.56: what the Go type checker and rust-analyzer showed
  on whole repositories** (489 cases in the checklist, all hold):
  - **Every declaration is a local**, whatever it is assigned. `endpoint :=
    "/secure"`, `let hostname = 3`, `var body, expected string` were known
    only to the state reader: a call, a value passed on or a type named
    `endpoint` still went to the package's `endpoint`. A local assigned a
    member read (`req := dl.Request`) is typed by what the member holds.
  - **A method on a receiver the source types as a library's is the
    library's**: `jar := newJar()` with `func newJar() *cookiejar.Jar`, `var
    buf bytes.Buffer`, `value.toUpperCase()` on a `String`. The guess by a
    method's name linked them to a project method of that name (`INFERRED`).
    An extension, or a method a project trait gives a library type, still
    answers.
  - **Go**: a field of a struct was a package-level name (the fields of an
    anonymous struct a test table is made of, from any file of the package).
  - **Rust**: `self.proxy` with no call is the field beside a method of its
    name (300 `reads` on ripgrep that were `references` to a method); `->
    Result<Self, E>` gives the type the method is declared for; a name of
    another crate is in reach only through a `use` (every std `Result<…>`
    of ripgrep went to a `type Result` in another crate's tests).
  - **JS / TS**: every name a closure's parameter pattern binds is the
    closure's (`([key, value]) => …`); a block scope ended at the parameter
    list (`formal_parameters` was read as a `for`).
- **Native engine 0.5.55: a type named to test, convert or catch a value is
  a use of it**, in every language. The Kotlin compiler binds 1,771 names of
  its own tests to definitions the graph has; 62% had an edge, 88.5% now
  (Swift: 60% to 65.7%; TypeScript: 83.6% to 86.1%). 479 cases in the
  checklist, all hold. No edge came of:
  - `x is T`, `x as T`, `(T) x`, `x instanceof T`, `x.(T)`, a type switch's
    `case T`, `catch (e: T)` / `catch (T e)`, a pattern's type (`s is Qux
    q`), in Kotlin, Java, C#, Swift, TypeScript, Go, PHP and Rust;
  - the type of a Kotlin property or local (`val engine: Engine`): its
    grammar gives it no field name, so every Kotlin class lacked the
    references to the types of its properties;
  - what a type alias names (Kotlin, Swift, Rust, C++) and what a `where`
    clause bounds a type parameter by (Swift, Kotlin, Rust, C#);
  - a class or object named as a value (`take(Base.Nested)`, `k = Foo`,
    `raise Faraday::Error`), unless the same definition already calls,
    builds or extends it.
  Also: the type an `impl` gives its trait (`type Output = …`) is no name of
  the file (in actix-realworld every `Result<T>` beside an `impl Handler`
  went to another handler's `type Result`); a C# LINQ `where` is no bound.
  On the 45 audit repositories: about 4,000 new `references` edges.
- **Native engine 0.5.54: the rest of the TypeScript compiler's list.**
  99.5% of the 9,283 edges the compiler has an answer for now go where it
  says (98.9% of 7,806 with 0.5.51), and 83.6% of the uses it binds to a
  definition of the graph have an edge (73.3%). 464 cases in the checklist,
  all hold.
  - **Block scopes hold for every kind of use**, not only calls: the place
    a use is written (`Project::site`) decides which local of a name is
    meant for a read, a write, a type or a value passed too, and `state.rs`
    hides a variable only inside the block that declares a local of its
    name. A `let` in a block at the top of a file is that block's. A local
    declared after an inner block no longer hides the field the code before
    it reads (C++, Java, Kotlin, Go: about 50 `reads` / `writes` edges on the 45
    repositories), and a redeclared parameter is the new value after its
    declaration (`let timeout = timeout.for_write()`).
  - **`import x = require("./m")`, `export = E`, `import A = N.M`** are read:
    the module under that name, the module's own value, a name for a path.
  - **A function, class or enum merged with a `namespace` of its name** has
    what the namespace declares (`Cf.foo()`).
  - **A function named as a value is a `references` edge** where a bare
    function name is one (JS / TS, Python, Go): `const q = helper`, `cb =
    helper`, `Run: emptyRun`, `key=sort_key`. About 1,600 edges on the 45
    repositories.
  - JS `for ([a, b] of rows)` with no `let` assigns names declared elsewhere.
- **Native engine 0.5.53: what the Scala compiler showed, and the rest of
  TypeScript's list** (456 cases in the checklist, all hold):
  - **A name of another package is not in reach without an import** (JVM
    languages and PHP). A type or function that was the only one of its name
    in the project was linked from any file, as `EXTRACTED` when it sat at
    the top of its file and as an `INFERRED` guess otherwise: `List[Int]` to
    a `List` nested in an unrelated class, PHP `\DateTimeImmutable` to a
    test's own class, Kotlin `apply { }` to a test rule's `apply`. Now only
    one of the file's own package. C# keeps the guess: a project file can
    import a namespace for every source (`<Using Include="…"/>`), which the
    engine does not read.
  - **An enum member named as a value is a use of its enum**: `return
    Color.Red`, `Mode::Fast`, `Kind.A`, `Level::Debug`. It was an edge only
    where the member was called. TypeScript's enum members were no
    definitions at all.
  - **TypeScript**: the types a type alias is written with, those of an
    interface's property, call, construct and index signatures, and `typeof
    ns.Class` are references; a type alias's own parameters and an `infer`
    name are not.
  - **The types a type parameter is bound by** are references in every
    language (`[In <: Txn[In]]`, `<T extends Foo>`, `<S: Sink>`).
  - **Scala**: `Local(a = 1)` is an argument given by name, not a write of a
    variable `a`; `pkg.Type` is one type path; `case Succ(p)` and `case o:
    Obj` name their types; the type parameters of an `extension` are its
    methods'.
  On the 45 audit repositories: about 4,200 new `references` edges and about
  460 wrong edges gone.
- **Native engine 0.5.52: the rules the TypeScript compiler showed missing**,
  each also where the other languages have it (440 cases in the checklist,
  all hold):
  - **Block scopes.** A name declared in a block is a local of that block
    (`Local::until`): `if (a) { const x = new A() } else { const x = new B() }`
    is two variables, a use beside the block has the outer one, and inside
    the value a declaration is written with the name is still the outer one
    (`let convertible = Wrap(convertible)`). The engine had one local of a
    name per function, the first declared type winning. Not Python, Ruby,
    PHP or a JS `var`, which have no such scope.
  - **A type parameter hides a type of its name** (`interface Box<T>` beside
    a `type T`), and a member asked of it, or of a value typed by it, is a
    member of the type that bounds it: `fn run<S: Sink>(s: S) { s.begin() }`,
    `where T: Sink`, `<T extends Foo>`, `[B <: Base]`, `[T Runner]`,
    `where A: Parsable`. A bound that is not one named type (`FnMut(Match)
    -> bool`, `keyof T`, a Scala context bound) says nothing.
  - **A call of a typed parameter or local is no call of an outer function of
    its name** (`cb('hi')` with `cb: (x: string) => number`), except in Java
    and Kotlin, where a variable and a function are names of two kinds.
  - **TypeScript**: `constructor(public greeting: string)` declares the
    property (it was a node only where a method assigned it); what a
    `namespace` declares is no name beside one the file declares.
  - **Scala**: a generic method's parameters were not read at all (the
    grammar gives its type parameters the same field name), so nothing in
    `def opt[B <: Base](b: B)` knew `b`.
  - **A wrapper holds its first type argument**: `Option<Space<M>>` was read
    as holding `M`.
  On the 45 audit repositories: 501 edges gone (a type parameter or a
  callback parameter linked to an unrelated definition of its name), 675
  new (calls through bounds, parameter properties, the right overload where
  a redeclared local decides it).
- **Native engine 0.5.51: a C++ template's member is typed by the argument
  written.** The type parameters of `template <typename T> class Page` sit on
  the declaration around the class, where the reader did not look, so
  `Page<Item>& p; p.lead().size()` stopped at `lead`.
- **`graphlore_package_apis(package=…)` cut nothing**: a package used in
  hundreds of files (zod's own name across its workspace) returned every
  file under every symbol, 136 KB. Each symbol's list is now cut at `limit`
  and the file list at ten times that, with `symbol_file_counts`,
  `file_count`, `files_left_out`, `truncated` and a `hint`.
- **Native engine 0.5.50: a file git tracks is read whatever an ignore rule
  says of its name.** The engine honoured `.gitignore` for every file; git
  itself ignores only what is untracked. cJSON commits `tests/unity/test/`
  under a rule `test` (581 definitions were not read), and zod commits each
  package's `package.json` under `**/package.json`, so the engine never
  learned that `packages/zod` is the package `zod` and every workspace import
  of it was an external module (2,042 calls). The engine now asks git
  (`git ls-files`; nothing changes without git or outside a repository) and
  reads the tracked files an ignore rule matched — not hidden paths,
  `node_modules`, or what `.graphloreignore` / `.graphifyignore` name. A
  repository that commits its build output gets it read as well; the analysis
  scope leaves it out as vendored. Also: C# / Java / JS / PHP / C++ `new
  Name(…)` names the type, never a method of the class around called `Name`
  (commandline: 22 edges from a factory method to itself).
  `compare_engines.py` counts a type reference as found when the native graph
  states it from the method (graphify writes it on the class) or as a `calls`
  edge to the class (graphify: `uses`): type references 91% → 94% on the first
  set, 85% → 90% on the second.
- **Native engine 0.5.49: a language's names are read only where the language
  means them.** The reader and the resolver are shared by the 14 languages,
  and two rules of one language had been found applied to the others by
  accident (`Box` a wrapper in Java, `$` a sigil in TypeScript).
  `benchmarks/neutrality.py` looks for the rest by differential testing: for
  every name of every table in `engine/src/` (wrappers, collection methods,
  unwrappers, core methods, receiver words, built-ins) and a list of name
  shapes and other languages' keywords, in every language, it builds a small
  project that *defines* the name itself, beside the same project with a
  neutral name, and compares the edges. 39,657 projects; 199 differed:
  **161 were the wrapper tables** — a project's own generic class named
  `Optional`, `Future`, `Lazy`, `Promise`, `Provider`, `Mutex`, `Ref`,
  `Result`, `Task`, … (23 names, in TypeScript, Java, Kotlin, Scala, C#, Rust
  and Swift) was the library's wrapper, so its members named nothing. A file
  that sees a project type of such a name (it defines it, shares its
  directory, or imports it from where it is defined) is now read with the
  name as an ordinary type; `java.util.Optional` imported beside a project
  `Optional` elsewhere stays the library's. **About 20 were `self` / `super`**
  taken for the receiver in languages that have no such word (a Java method
  `self()`, a Go function `super()`): a name like any other there when the
  scope has one. The rest were names the language reserves. No method table
  leaked: a typed project receiver's own `map`, `get`, `unwrap` or `first`
  was already the project's. One row is left (a Python function named
  `super`, which shadows the built-in), in `benchmarks/results-neutrality.json`.
  No edge of the 45 audit repositories changed.
- **Native engine 0.5.47: the lowest cells of the comparison with graphify,
  read.** 0.5.46's 50 rules did not move the share of graphify's calls the
  native graph has (84.7% on the first set, before and after): they were edges
  neither engine had. Reading the edges only graphify had on the second set
  did — calls 84.9% → 90.1%, bases 79.9% → 97.4%, type references 80.3% →
  84.5% — and each was one rule:
  **`class EXPORT_MACRO Name {`** is a function to the C++ grammar, so the
  members belonged to no class; the macro is blanked before parsing, in the
  engine and in `spans.py` (leveldb: 1,173 more calls, 1,128 more references).
  A test's untyped parameter is what the **pytest fixture** of its name returns
  (click: 306 calls, `INFERRED`). C# **`: base(…)` / `: this(…)`** and Java
  **`super(…)` / `this(…)`** are constructor calls (no edge before). C#
  `Maybe.Nothing<T>()` is a member of the static class beside the generic
  `Maybe<T>`, and a **`using N;` of a namespace written as a block** brings its
  extension methods into sight from another directory (commandline: 82% of
  graphify's calls from 68%). **`$` is a sigil only in PHP and Ruby** (and
  Swift's `$0`): it was stripped from JS / TS names, so zod's `$ZodType`
  family named something else (bases 44% → 97%); a TypeScript name that is an
  interface and a constant is the type where a type is written, the value
  elsewhere.
  `benchmarks/compare_engines.py` now counts an edge of a C++ definition
  written out of its class as an edge of the declaration graphify hangs it
  on (C++ header calls on leveldb read 9% for that reason alone).
  Not all of what only graphify has is a gap: 265 of click's are
  `runner.invoke(cli)` linked to the `cli` nested in another test.
- **Native engine 0.5.48: six more rules from the same reading.** A Java
  import of `p.C` named nothing when `module-info.java` declared a module
  `p` (gson: its imports of `com.google.gson.*` had no edge at all). Python
  `except E as e:` / `except (A, B):` are references to the types caught.
  Swift: the types an enum case carries (`case option(ParsedArgument)`), a
  metatype (`Command.Type`), and a case built with what it carries
  (`throw ParserError.noValue("x")`: a reference to the enum, no edge
  before). Kotlin `x.apply { … }` / `x.also { … }` give the receiver back in a
  chain (`CodeBlock.builder().apply(action).build()`).
- **Native engine 0.5.46: the 50 name-resolution rules the checklist found
  missing.** `benchmarks/conformance.py` had 356 of its 406 cases passing;
  all pass now, and each change was read on the 45 audit repositories (edges
  added and removed, at their source lines). By rule:
  a **cast used where it is written** is a value of its type (Java, C#,
  TypeScript, Kotlin, Swift `as!`, Go `x.(*T)`); C# **`a?.b`** and a Kotlin
  parameter typed **`T?`** keep the type; **`if let Some(r) = opt`** /
  Swift `if let` / `guard let` on a parameter, Scala `case r: T`, a Java
  resource variable and the `it` of Kotlin `r.let { … }` are typed; a member
  asked of an **enum's value** is the enum's; a Kotlin / Swift
  **`typealias`**, a Ruby constant assigned a class and C++
  `namespace u = util;` name what they alias; a Go `var`, a Kotlin top-level
  `val` and a Ruby `@field` are **typed by their value**, and a Scala `val`
  in a method is a local; Java `this::m`, Kotlin `::f` and PHP
  `[$this, 'm']` are an **`indirect_call`**, Kotlin and PHP `Foo::class` a
  `references` edge (Kotlin's two were `calls` before); Rust **`self::f`**
  and `super::f` in an inline module, a C# **`global using`**, a TypeScript
  type through `import * as m`, optional parameter and getter, a JavaScript
  object literal's method, `F.prototype.m` and `await import()` resolve;
  Ruby **`super`**, bare or with arguments, calls the method further up; of
  several Rust `let`s of one name **the last before a use** is meant; a C
  variable hides a function of its name; a use above a local's declaration
  keeps the outer name; C++ range-`for`, `Outer::Inner` and `ns::Type` are
  read with their qualifier, the asking file's own definition first; `Box`,
  `Arc`, `Rc`, `Cell`, `RefCell`, `Pin`, `Cow` are wrappers only in Rust.
  On the 45 repositories: `calls` 121,235 → 121,691, `references` 41,711 →
  43,396, `indirect_call` 4,137 → 4,229, `reads` 32,219 → 32,475; unresolved
  rows left unmarked 314 → 305 on the first set, 1,041 → 953 on the second.
  Edges that went away were read too: Kotlin class literals that were
  `calls`, a function linked through a parameter or a later local of its
  name, leveldb's `Comparator` and `log::Writer` linked to a namesake in
  another file. A local's and a reference's position are now kept in the
  facts cache (`update=True` read them as 0).
- **Native engine 0.5.44: fourteen more repositories, and what they found.**
  `benchmarks/polyglot.py` has a second set (`--set 2`): one more repository
  per language, none an HTTP client or a web application — click,
  commander.js, zod, cobra, gson, clikt, scopt, commandline, ripgrep,
  swift-argument-parser, cJSON, leveldb, thor, monolog. The first 31 had
  314 unresolved rows left unmarked; these 14 had 1,387 on the same engine,
  and reading them found what the first set could not:
  - `file_spans` (the span fallback when Python tree-sitter is missing)
    returned 0.5.40's block scopes as unnamed spans; they are no spans. The
    parity snippets had no closure at file level, so nothing compared them.
  - C#: `namespace Shop.Core { … }` written as a block did not see `Shop`'s
    names (only a file-scoped `namespace Shop.Core;` did), and `using
    Shop.Text;` reached one of the files that open the namespace, not all of
    them. commandline: 1,295 edges added, 52 removed (guesses by name to a
    namesake in the tests, now the type the source names).
  - C#: one branch of an `#if` in the middle of an expression (`() =>` /
    `#if X` / `a ? b :` / `#endif` / `c;`) cost the class around; the two
    directive lines are blanked, in the engine and in `spans.py`.
  - Rust: a closure in a macro's arguments has its typed parameters and its
    `let`s (`rgtest!(name, |dir: Dir, mut cmd: TestCommand| { cmd.arg(…) })`),
    and a macro outside any definition is a scope. ripgrep: 69 calls.
  - C++: `Random rnd(test::RandomSeed());` is a variable, not the declaration
    of a function `rnd` (a call where a parameter's type would be). leveldb:
    71 edges added, 23 removed, the removed ones from the functions that were
    none.
  - Kotlin: the grammar drops some comments from the tree (a KDoc block before
    a declaration with modifiers); a definition's region is read from the
    source where the tree has no comment. clikt: 8 files' spans now equal
    `spans.py`'s.
  - Swift: the type of a stored property (`var fav: ColorOptions`, with or
    without a property wrapper) was no reference at all: the annotation is a
    child with no field name. swift-argument-parser: 429 `references`;
    alamofire, of the first set: 592.
  On the first 31 repositories nothing else changes but four redundant
  `using` edges of todoapi. Unmarked rows on the second set: 1,387 → 1,041.
  The audit of every tool on the 14 (`docs/benchmark-polyglot.md`): no tool
  crashes; 38 findings on graphify's graphs and 17 on the native ones, 14 and
  12 of them the orphan-node note.
- **A Rust function under `#[cfg(test)]` is test code**, as a module under it
  was (`spans._test_regions` and the engine's `test_regions`, engine 0.5.45): ripgrep's
  `#[cfg(test)] pub(crate) fn get_limited(&self)` in a source file was listed
  as production code by `graphlore_tests_for`.
- **`graphlore_skeleton` finds a name under more attributes.** It looked
  twelve lines below the first line of a definition for its name, and showed
  `[Theory]` as the header of a C# test under twenty `[InlineData(…)]` lines;
  it looks forty.
- **Native engine 0.5.43: the comparison with graphify measured again, and
  attribute names marked on any receiver.** The diagnostics mark a member of a
  name a type declares with no `def` whatever the receiver (0.5.41 did on an
  untyped one): a typed receiver that lacks the `def` has the attribute or
  nothing. Graph unchanged; unmarked unresolved rows 367 → 314 (Ruby 81 → 28).
  `docs/native-engine.md`'s table against graphify 0.9.111 is measured on
  engine 0.5.42: 44,960 native calls for graphify's 27,842, 85% of them found
  as before (JavaScript 41% from 43%: the vendored bundles), and the polyglot
  audit on native graphs raises nothing but its orphan-node note.
- **Native engine 0.5.42: module patterns, typed function declarations, RSpec
  shared examples.** Three things 0.5.40's scopes left open. A JavaScript
  module written `var Dataset = (function () { function Dataset() {} return
  Dataset })()` names, outside that function, the function written in it
  (`Def::returned_out`; the declaration is no local), and a function assigned
  to a function as its member (`Dataset.extractData = function () {}`) is
  found through it. A function declared with a type (`const first: Lookup =
  () => {}`) is no local that hides itself where it is passed as a value. A
  bare name in RSpec `shared_examples 'x' do … end` that no block around it
  declares is the `let` of the block that says `it_behaves_like 'x'`, when
  every place that includes the examples gives the same one. On the 31 audit
  repositories' own code: 15 edges added, 7 removed (5 of them a call linked
  to the other copy of a file, 2 a guess by name on what is now a `let`); 423
  added in vendored and minified bundles, members assigned to functions.
  Unmarked unresolved rows: 383 → 367. Tried and not kept: refusing the one
  extension in sight on a receiver of a project type it is not written for;
  on the audit repositories it removed 207 edges, the sampled ones all right
  (`client.BuildUri(request)`, `FunSpec.getterBuilder().strictfp()`), because
  the walk's type for a receiver is not exact enough to refuse by.
- **Native engine 0.5.41: what a reopened Ruby class extends, and attributes
  in the diagnostics.** A member a Ruby class has through what another opening
  of it mixes in or extends is found from every opening
  (`Faraday::Response.register_middleware(…)` in a file that opens `class
  Response` again, `extend MiddlewareRegistry` where it is declared), and a
  class written `Request = Struct.new(…) do extend Registry … end` mixes in
  what its block says: faraday's eight `register_middleware` calls,
  `EXTRACTED`, and three `mixes_in` edges. The diagnostics mark a member an
  untyped receiver is asked when a type declares that name with no `def` (a
  `Struct` member, `attr_accessor`, `def_delegators`: `env.status` beside
  `Env = Options.new(:status, …)`): the one `def` of the name is one of
  several things the receiver may be. Unmarked unresolved rows: 501 → 383
  (Ruby 215 → 97).
- **Native engine 0.5.40: a closure no definition holds is a scope.** The
  callback of `test('…', () => { … })`, an RSpec `it '…' do … end`, a module
  wrapped in a function: each is a definition with no node and no name
  (`Def::block`) whose locals are its own, as a function's are, and one inside
  another sees the outer one's. Until now a local declared there was no local
  at all: `const request = …` in one test was the `request` function of
  another file (`EXTRACTED`), and the same name in the next test was the same
  thing. A definition written in such a closure is a name of it and of the
  closures inside, not of the file. On the 31 audit repositories, in the
  projects' own code: 210 edges added (got 96, faraday 59, express 41, most of
  them a test's call through its own local or to its own helper) and 140
  removed, nearly all a local or a callback parameter linked to a definition
  of its name elsewhere (`assert.strictEqual(body, 'ok')` to another file's
  `body`, `.expect(200, cb)` to another test's `cb`). In vendored and minified
  bundles, which the analysis scope leaves out, 1,347 added and 2,587 removed
  (retrofit's generated Dokka bundle). Unmarked unresolved rows: TypeScript 87
  → 39; Ruby 175 → 215, where a receiver that was no name at all is now an
  untyped local of its block and is reported as one. Known cost: an older
  JavaScript module written `var Dataset = (function () { function Dataset()
  {} return Dataset })()` no longer answers to `new Dataset()` outside that
  function (the variable holds what a call returns).
- **Native engine 0.5.39: extensions for a library's type on a receiver the
  walk cannot type, and a C# `#if` inside an expression.** A call the walk
  could not follow, whose name is the one extension in sight written for a
  type the project does not define, is that extension's (`INFERRED`):
  `e.Name.LocalName.RemoveUnderscoresAndDashes()` beside an extension for
  `string`, Kotlin `user.email.isEmailValid()` beside `fun
  String.isEmailValid()`, Swift `NotificationCenter.default.postNotification(…)`,
  Rust `request.headers().has_content_type()` beside `impl HeaderMapExt for
  HeaderMap`. Never when the receiver is a local whose type the source names
  (that type was already asked), when the walk gives the receiver a project
  type, when the name is also a member of a type of the project, for a static
  call on a library's type (`HttpUtility.UrlEncode(s)`), or from the extension
  to itself. 79 calls on the 31 audit repositories, each read at its site
  (kotlinpoet 30, restsharp 23, alamofire 13, ureq 7). A C# `#if` … `#else` …
  `#endif` that opens in the middle of an expression or declaration is parsed
  with its first branch only (`parse::blank_expression_branches`, and
  `spans._blank_expression_branches` for the Python span engine): seeing both
  branches the parser lost the class around, so RestSharp's
  `HttpResponseExtensions` had no node and its extension methods were local
  functions. Unmarked unresolved rows: 576 → 509 (C# 75 → 40, Kotlin 42 → 22,
  Swift 61 → 49).
- **Native engine 0.5.38: a field beside a method of its name, and more of
  the unresolved rows say why they are no gap.** A member read without a call,
  with more after it, is the field when its type has a method of the same name
  (Rust `input: ConsumeBuf` beside a trait's `fn input()`, `self.input.fill()`):
  the walk took the method and stopped. ureq gets 42 calls, nothing else in the
  31 audit graphs changes. The diagnostics (graph unchanged) mark four more
  kinds of row: a receiver whose path reaches a field, variable or function
  written with a library's type (`$this->request->getBody()` with
  `RequestInterface $request`, Rust `self.builder.header()` on an
  `http::request::Builder`) or a local constructed from a type the project does
  not define (`new \ReflectionProperty(…)`), unless the one definition is an
  extension; a bare call where a method is not in scope by its bare name (PHP
  `\rewind($h)` beside a `rewind()` method, a Go closure `h` beside a method
  `h`); and a bare name whose one definition is an RSpec `let` of another block
  of the file. An RSpec `let` is no candidate for a member call
  (`conn.ssl` beside `let(:ssl)`), a PHP `$x` is looked up as the local it is,
  and Ruby's `dup` / `clone` are core names. Unmarked rows on the 31
  repositories: 801 → 576 (PHP 137 → 29, Ruby 239 → 175, Rust 96 → 64).
- **Native engine 0.5.37: JavaScript's unresolved rows say why they are no
  gap.** New marks: a call of the caller's own local or parameter (a
  callback it was handed), a candidate in vendored or minified code, a
  member that is a field assigned a value, a property defined at run time
  (`Object.defineProperty`), a receiver holding a library's value (`const
  app = express()`), a property middleware attaches to a request, the
  request a framework hands a function. The document a Mongoose model's
  static hands its callback is typed (`INFERRED`). JavaScript's unmarked
  rows 18 → 0; all languages 926 → 801.
- **Native engine 0.5.36: JavaScript receivers the source states.** `this`
  in a function expression is what it is attached to (`app[method] =
  function`, a callback a Mongoose schema is handed); in an ES5 constructor,
  its prototype's functions; a Mongoose document has its schema's
  `methods`; express's own `req` / `res` objects
  (`Object.create(http.IncomingMessage.prototype)`) type a handler's untyped
  `req` / `res`. express: 158 calls, the Mongoose demo 49 (`INFERRED` where
  a convention, not the source, says what the receiver is). JavaScript's
  unmarked unresolved rows 55 → 18. The facts cache is rebuilt once.
- **Native engine 0.5.35: C function-pointer slots dispatch to the functions
  put in them.** An initializer (`.close = redisNetClose`, or by position)
  or an assignment (`ac->ev.addRead = redisLibuvAddRead;`) gives a
  `dispatches_to` edge from the slot to the function, so `impact` and call
  paths go from `r->fn->createString(…)` on to `createStringObject`. A field
  of an anonymous struct type answers for its body's members. hiredis: 88
  `dispatches_to` edges, 81 reads and writes. The facts cache is rebuilt
  once (`FileFacts::slots`, `Def::inline_body`).
- **Native engine 0.5.34: a C `typedef struct X { … } X;` is its struct.**
  A local typed by such an alias reaches the struct's members (the target
  0.5.32 wrote for it was the first type in the body, now the struct's own
  name). A function returning a pointer types its parameters; `extern T x;`
  declares the variable defined elsewhere (no node); a file-level variable
  inside an `#if` group or `extern "C" { … }` is a variable. hiredis: 34
  calls through function-pointer fields (`r->fn->createString(…)`), 836
  reads, 324 writes, 312 uses; C's unmarked unresolved rows 33 → 0. The
  facts cache is rebuilt once.
- **Native engine 0.5.33 and `spans.py`: a C/C++ `#if` written once per
  configuration is parsed once.** When every branch of an `#if … #else …
  #endif` leaves the same number of braces open, the parser is given the
  first branch (the rest and the directives are blanked in place); it used
  to read the rest of the file into the function around (cpr's
  `multiperform.cpp`: 25 methods nested in `DoMultiPerform`). C++ `using X
  = …;` is a span of `spans.py`'s rule too (`fetch` on an alias returned the
  namespace around it). C++'s unmarked unresolved rows 6 → 0. 10 calls on a
  structured binding (`for (auto& [session, method] : sessions_)`) had an
  edge only by accident and are gone.
- **Native engine 0.5.32: C++ type aliases and template specializations.**
  `using X = T<…>;` is a definition (graphify has these nodes too) and an
  alias or `typedef` is followed to the type it names; its arguments pick a
  template's specialization (`<Response, true>` fits `<T, true>`). A bare
  template name with several specializations is `INFERRED`, and a member
  several of them declare gets no edge. Deduction guides declare no
  function. `std::vector`, `std::map` and the other standard containers
  are collections. cpr: 50 calls, 23 reads, 98 references, 34 alias nodes;
  C++ definitions shared with graphify 97.8% → 98.7%; C++'s unmarked
  unresolved rows 12 → 6. The facts cache is rebuilt once
  (`Def::alias_args`).
- **Native engine 0.5.31: a C++ namespace is every block that opens it.**
  `cpr::File(…)` is looked up in each `namespace cpr { }` of the project,
  not only in the block the caller's file opens; a method defined for a
  type inside such a block is the type's, not the namespace's; a name called
  is the function of that name and a name with `::` after it the class
  (`cpr::async(…)` beside `class async`). cpr: 273 `EXTRACTED` calls, none
  gone; C++'s unmarked unresolved rows 28 → 12.
- **Native engine 0.5.30: C++ locals declared without a value, and the
  constructions the grammar reads as declarations.** `Session session;` is a
  local of its type, and `cpr::ThreadPool pool(context);` beside a local
  `context` a variable constructed from it (not a function `pool`: it keeps
  its span, gets no node and answers no name). cpr: 538 `EXTRACTED` and 140
  `INFERRED` calls (overloads the arguments do not decide), 13 nodes of
  misread declarations gone; hiredis: 10 reads and writes of struct fields.
  The unresolved rows mark calls on `std` (`std::async`, a member of a
  field or local declared with a `std::` type), even where the project
  opens `namespace std`. C++'s unmarked rows: 50 → 28. The facts cache is
  rebuilt once (`Def::misread`, `Def::written_head`, `Local::written_head`).
- **Native engine 0.5.29: a library interface's one implementation is
  marked in the unresolved rows.** A call left without an edge whose one
  candidate is a member of a type implementing a library type
  (`implements RequestInterface`, `extends Writable`), on a receiver the
  source gives no type, is `library_like` ("the one definition implements a
  library type's member"): the receiver may be any implementation. Marker
  bases (`Sendable`, `JsonSerializable`, `Closeable`, exception roots), Ruby
  and member extension functions are left out. 477 of the 31 repositories'
  6,166 rows (got 191, guzzle 253); 1,009 are left unmarked, from 1,486
  (PHP 393 → 137, TypeScript 315 → 124). graph.json is unchanged.
- **Native engine 0.5.28: RSpec `let` and `subject` are definitions.**
  `let(:conn) { … }`, `let!`, `subject(:request) { … }` and a nameless
  `subject { … }` are methods of the `describe` / `context` block they are
  written in: the innermost of several of one name answers a use, and a use
  outside every such block names nothing. What the block's last expression
  gives is the method's result (`conn.get` reaches `Faraday::Connection#get`
  through `let(:conn) { Faraday::Connection.new }`). A module that
  `RSpec.configure`'s `config.include M` puts in every example answers a
  bare name a spec calls that nothing else answers to. faraday: 374 new
  definitions, 484 calls (442 `EXTRACTED`); 9 `INFERRED` guesses on a block
  parameter inside a `let` are gone. Calls left without an edge: 6,206 →
  6,166, Ruby's unmarked rows 298 → 239. The facts cache is rebuilt once
  (new `Def::scope_lines`, `FileFacts::spec_includes`).
- Native engine 0.5.27, the small cases the diagnostics left. On the 31
  audit repositories: 264 calls (183 `EXTRACTED`) and 302 reads and writes
  gained, 252 calls gone (227 of them kotlinpoet's, moved to another
  overload).
  - **Swift implicit members are typed by more places**: a property's
    initializing closure, a memberwise initializer's label, a library
    type's static member a project extension adds, and the `headers`
    extensions add to `URLRequest` (alamofire: 30 calls, the untyped ones
    from 39 to 7).
  - **Lombok accessors read and write their fields** (`filter.getTags()` on
    a `@Data` class; quarkus-realworld: 301 reads and writes).
  - **Laravel's `auth()->user()` is the class that extends
    `Authenticatable`** (`INFERRED`).
  - **A Rust `Err(e)` binds an untyped local**, and a star-imported module
    passes on what its `pub use` names (actix-realworld: 18 calls of
    `e.error_response()`, `INFERRED`).
  - **An enum case is a value of its enum**: kotlinpoet's
    `addModifiers(KModifier.EXTERNAL)` goes to the `vararg` overload.
  - **A project type named like a language one is the project's** (`enum
    Type`): retrofit's `new PhoneNumber(…, Type.MOBILE)` keeps its
    constructor.
  - **A guess by name never takes Rust's or C++'s own method names**
    (`lock`, `c_str`): 22 wrong `INFERRED` calls gone.
- Native engine 0.5.26, two more kinds of library names in the
  diagnostics (graph.json is unchanged): a capital head that names nothing
  of the project and no local (`Date.now()`, `Assert.NotNull(…)`), and the
  methods of Rust's and C++'s standard types (`lock`, `clone`, `c_str`).
  Of 6,237 unresolved rows, 1,610 are left unmarked (2,066 before).
- Native engine 0.5.25, five readings the 0.5.24 diagnostics pointed to.
  On the 31 audit repositories: 83 calls (60 `EXTRACTED`) and 157 reads,
  writes, uses and references gained, 8 edges gone.
  - **C# primary constructor parameters are typed names of the class**
    (`class QueryHandler(ConduitContext context)`, then
    `context.SaveChangesAsync()`): aspnetcore-realworld's handlers had no
    edge for what they use.
  - **A cast types a local** (C# / Java `(Box)o`, `o as Box`, TypeScript
    `<Cup>o`, Kotlin `o as? Jar`), `EXTRACTED`.
  - **A name taken out of the object a function returns is the function it
    names** (`const { showSuccessToast } = useCustomToast()` beside `return
    { showSuccessToast, … }`), `INFERRED`.
  - **A Python `@property` with more read after it is what it returns**
    (`self.cookies.extract_cookies(…)`).
  - **A C# top-level variable that names nothing in sight, called by an
    extension's name, is its receiver** (`builder.Services.AddJwt()` in
    `Program.cs`), `INFERRED`; never for a capital head, which is a
    library's static call.
- Native engine 0.5.24, the diagnostics tell a library's name from a
  missing edge (graph.json is unchanged). Each row of `build --unresolved`
  carries `library_like`: why it is most likely a library's name the
  project happens to define once (a name the language's own types answer
  to, a library's receiver, `self` in a type with a base the project does
  not define, a definition that is test code for a call that is not), or
  null. `benchmarks/unresolved.py` prints both totals and takes `--real`:
  of 6,285 rows on the 31 audit repositories, 2,114 are not marked.
- Native engine 0.5.23, **the type arguments a call writes say which
  overload it is of** (C#, Java): `client.Get<User>(id)` is the callable
  that declares one type parameter, and a call that writes none, between a
  callable and its generic twin of the same parameters, is the plain one.
  In restsharp 81 tied targets are gone and 27 calls left with one target
  are `EXTRACTED`; overloads that take different things stay tied.
- Native engine 0.5.22, declared types and three lookups. On the 31 audit
  repositories: 249 calls and 150 reads and writes gained, 513 calls
  `INFERRED` → `EXTRACTED`, 9 calls gone; the share of `INFERRED` calls
  goes from 30% to 28%.
  - **The type a declaration writes comes before what is assigned**: Go
    `var rooms *Manager`, Kotlin `val kind: Kind = builder.kind` (no type at
    all before), and C++ `static HttpServer* server = new HttpServer();`,
    whose 509 calls in cpr's tests were a guess by its value.
  - **Of several callables of one name in the middle of a chain, the one
    whose result has what is asked next**: `result.response().isSuccessful()`
    beside a static `response(Response)` (46 calls in retrofit).
  - **A field before a function of its name when a member is asked of it**
    (Kotlin constructor parameters beside `fun builder(…)`, Swift
    `eventMonitor?.request(…)`).
  - **C# names are looked up in every namespace around the file's**; four
    bases written `: Interceptors.Interceptor` are the project's class,
    where they were an external name.
  - With more arguments typed, 9 calls that tied between overloads are one
    (`producerOf(ANY.copy(…))`).
- Native engine 0.5.21, **names bound with a type the source states are
  locals**: a loop variable written with its type (Java `for (Pet pet :
  pets)`, C# `foreach (Pet pet in pets)`), a type pattern (`o instanceof
  Pet p`, `o is Pet p`), and what a wrapper holds (Rust `if let Some(p) =
  e`, `while let`, a `match` arm's `Some(p)` / `Ok(p)` or the fields of an
  enum variant; Swift `if let p = e`, `guard let q = e`). A local assigned a
  field or a variable is typed by what that holds. On the 31 audit
  repositories: 29 calls and 27 reads, uses and writes gained; 24 edges of
  alamofire gone that read such a name as the class's method or property
  of the same name (`task` after `guard let task = …`).
- Native engine 0.5.20, two wrong readings. On the 31 audit repositories:
  21 edges gained, 38 calls gone.
  - **`parent`, `base` and `cls` are the object's base or class only in the
    language that says so**. A Go variable named `parent` was read as a
    base class (`parent.SetProxy(…)` had no edge), and so were a Python
    parameter `base` and a Java parameter `cls`.
  - **C# `base.X()` is the base class's `X`**, where it was read as
    `this.X()`: 13 `EXTRACTED` calls from an override to itself are gone
    (`base.Dispose(disposing)`), and a base the project defines is reached.
  - **A guess by name alone never links a definition to itself**:
    `inner.evaluate()` inside `evaluate()` is a wrapper handing on to what
    it wraps. 25 `INFERRED` self-calls are gone, 4 of them a real recursion
    on another object.
- Native engine 0.5.19, C# extensions and partial types. On the 31 audit
  repositories: 618 calls gained (197 `EXTRACTED`), 51 `INFERRED` ones now
  `EXTRACTED`, 7 gone; restsharp, whose extensions are C# 14 blocks, gets
  570.
  - **The members of an `extension(T x) { … }` block are extensions written
    for `T`**: `client.BuildUri(request)`, `request.AddHeader(…)`. They had
    no edge.
  - **A receiver has the extensions of its bases** (`RestClient` those
    written for `IRestClient`), `EXTRACTED`; several overloads written for
    the receiver's type are one extension, chosen by their arguments.
  - **A C# partial type is all its declarations**: a member, field or base
    one of them writes is found from any (restsharp: 121 more reads, uses
    and references).
  - **A field or property of a library type is answered by the extension
    written for that type** (`string Name` then `request.Name.IsNotEmpty()`,
    `WireMockServer _server`), a local by the type its value constructs,
    and a C# namespace sees the extensions of the namespaces around it.
  - **A name .NET's own strings, lists and types answer to is no evidence**
    on a receiver that is no type of the project (`ForEach`, `Split`,
    `GetProperties`): two wrong edges gone, three right ones with them.
  - A call that names nothing no longer leaves a `references` edge to the
    type it started from when it now resolves (91 in restsharp and
    kotlinpoet).
- Native engine 0.5.18, CommonJS modules and the receivers of a test file.
  On the 31 audit repositories: 329 calls gained, 12 gone; a test of express
  now reaches the method of `lib/` it exercises (`graphlore_tests_for`).
  - **A CommonJS module is what it assigns to `module.exports`**: `const Foo
    = require('./foo'); new Foo()`, `make()` and `Foo.create()` resolve to the
    class or function `foo.js` assigns there (`exports = module.exports =
    createApplication` too). They had no edge.
  - **`module.exports = require('./lib/app')` is that module** (a
    `re_exports` edge), and `exports.name = bound` passes a name on: in
    express-mongoose-demo the OAuth routes are handled by `users.login`
    (`exports.authCallback = login`), not by the routes file's function.
  - **A closure's parameter and a module variable at file level are unknown
    receivers**, as an untyped local is: `res.sendFile(…)` in an `it(…)`
    callback and `app.listen()` after `var app = express()` get an
    `INFERRED` edge by a distinctive method name. A function assigned to an
    object (`res.sendFile = function sendFile() {}`) counts as its method;
    never on a variable holding a library's value, and a name of three
    letters (`app.use`) is still no evidence.
  - **In sight includes what an imported module passes on**: a file that
    requires a package's entry has the files that entry re-exports.
  - **Names JavaScript's own types and Node's emitters and streams answer to
    are no evidence** (`once`, `pipe`, `concat`, `abort`): 12 `INFERRED`
    calls of got's own `pipe` / `unpipe` / `abort` on untyped receivers are
    gone.
- Native engine 0.5.17, Swift's implicit members and the overloads an
  extension adds. In alamofire: 158 calls that had no edge, and 783 that go
  to another definition of the same name than before (none to nothing).
  - **`.status(301)` is typed by its place**: the parameter the argument is
    for, the type a declaration writes (`let e: Endpoint = .made(1)`), or the
    result of the function it is returned from. No type, no edge.
  - **It says which overload a call is of**: an argument `.status(…)` fits a
    parameter whose type has a static `status` and not one whose type has
    none.
  - **A Swift method's overloads include the ones an extension of its type
    adds**: `session.request(.get)` in alamofire's tests is the
    `request(_ endpoint: Endpoint)` the test helpers add to `Session`, where
    it was the library's `request(_: any URLConvertible)`.
  - The parameter's very type scores over one of its bases, and a trailing
    closure goes to the parameter that asks for no label (a function type,
    or a type alias) before a labelled one.
- Native engine 0.5.16: **the calls in a Rust macro's arguments are read**.
  The grammar gives them as tokens, so `assert_eq!(handle_count(&pool), 2)`,
  `assert!(pool.count() > 0)`, `vec![make_pool()]` and `format!("{}",
  c.name())` named nothing; the arguments are parsed again as an expression
  and their calls placed where they stand, a macro inside a macro too. What
  is no expression (a `{ … }` body, `a => b` arms, the pattern of
  `matches!`) is left out. 171 more edges on the 31 audit repositories, none
  gone, nearly all a test's assertions: the share of graphify's Rust calls
  the native graph has goes from 81% to 86%.
- Native engine 0.5.15: the import edges a Swift file gets from the files it
  uses were written in an order that differed from run to run (the same
  edges; a set's own order). They are in file order now.
- Native engine 0.5.14, the rest of collections and tuples. On the 31 audit
  repositories one edge comes back (`copy(id)` in fastapi-template, lost in
  0.5.11); the rest does not occur there with project types:
  - **A map's keys**: `m.keys` / `keySet()` is a collection of the key type,
    and the first of a pair taken apart is a key (`for ((k, v) in m)`,
    `m.forEach((k, v) -> …)`); of a list's pair, the element.
  - **`partition`** taken apart gives two collections of the elements,
    **`zip`** taken apart one of each (`for ((x, y) in xs.zip(ys))`, Python
    `zip(xs, ys)`), **`fold(init)`** / `Aggregate(seed, …)` / `inject(init)`
    / JS `reduce(f, init)` is what `init` is (the accumulator too), and
    **`associateWith`** is a map whose values are what its lambda gives.
  - **A part a callable returns as a literal of names** (`return
    [copiedText, copy]`) is the definition of that name inside it when its
    type names no class; a local holding it calls it (`INFERRED`).
- Native engine 0.5.13, generics through values, nested arguments and
  generic bases. On the 31 audit repositories three undecided overload edges
  become the one overload that fits; the other patterns do not occur there
  with project types on both sides:
  - **A local typed by its value keeps the value's bindings**: `val r =
    call.execute()` on a `Call<Contact>` makes `r.body()` a `Contact`.
  - **A collection type argument binds its element**: `Call<List<Contributor>>`
    makes `call.execute().body().get(0)` a `Contributor`.
  - **A member a generic base declares takes the base's type arguments**:
    `class People : Store<Person>` makes `people.find()` a `Person`, through
    intermediate bases too (Java, Kotlin, C#, TypeScript, Swift).
  - **A loop over a local assigned a call that returns a collection** (`val
    xs = repo.all(); for (x in xs)`) has the element; the element step did
    not look through the callable the local's path ends at.
- Native engine 0.5.12, numbered fields. On the 31 audit repositories 28 of
  ureq's calls change, none is lost: 14 guesses by name are `EXTRACTED`, 13
  move to the trait or type the field holds.
  - **A Rust tuple struct's fields** (`struct Script(Arc<Mutex<State>>)`,
    `struct Tunnel(Box<dyn Transport>)`) are its numbered parts:
    `self.0.lock().unwrap().bump()` calls `State.bump`, `self.0.buffers()`
    calls `Transport::buffers`. `self.0.lock()` named a `lock` of another
    file by its name.
  - **A part of the tuple a local holds**: `let pair = setup(); pair.0.go()`,
    Swift `both.1`, C# `pair.Item2`, Kotlin `p.second` on a `Pair`.
- Native engine 0.5.11, tuples taken apart. On the 31 audit repositories 38
  more edges and 18 gone (14 of them in minified bootstrap bundles):
  - **A declaration that takes a tuple apart types each name by its part**:
    `let (agent, clock) = setup()`, `var (client, probe) = Setup()`, `val
    (l, r) = two()`, `let (t, b) = split()`, `const [door, lock] = parts()`,
    `a, b = two()`, Go `a, b := both()`, for results written as `(A, B)`,
    `[A, B]`, `Pair<A, B>`, `Triple`, `tuple[A, B]` or Go's result list.
  - **The first name of such a declaration was the whole result**, and a
    tuple-returning function's result was one of its parts; a tuple now names
    no one type (Go's `v, err := f()` still takes `f`'s first result).
  - Kotlin and Python declarations that take a value apart are locals: they
    hid nothing, and the names fell through to outer ones.
- Native engine 0.5.10, what a mapping's function gives, and lists of lists.
  On the 31 audit repositories 5 more edges, none gone:
  - **A lambda of several statements** gives its last expression (Kotlin,
    Ruby, Rust, Swift) or what its `return`s give when they agree, and a local
    it declares is what it is assigned (`xs.map { x -> val o = x.owner; o }`).
  - **A function given by reference maps**: `map(Item::owner)`,
    `map(Item::getBoss)`, `map(::Item)`, `map(Item::new)`, Rust
    `map(Part::head)`, Swift `map(\.pilot)`.
  - **Lists of lists and groups**: `chunked`, `windowed`, `chunks`,
    `each_slice` give lists of the elements, `groupBy` a map of them,
    `flatten` / `SelectMany` takes one level off; `associateBy` /
    `ToDictionary` key the elements, `reduce` / `Aggregate` give one.
  - **A closure inside another** names the outer closure's parameter as the
    outer closure's: the inner parameter's type, and a local assigned inside
    a closure from its parameter, were looked up under the bare name.
- Native engine 0.5.9, what a declaration's type arguments bind. On the 31
  audit repositories 19 more edges, none gone, and 12 of retrofit's calls
  that were guesses by name are `EXTRACTED`:
  - **`Response<Contact> r` makes `Response`'s `T` a `Contact`**: `r.body()`
    with `fun body(): T`, `r.value` with `T value`, an element of `r.all()`
    with `List<T> all()` and a constructor's `val item: T` are `Contact`s.
    A result written with the class's own parameter passes it on:
    `call.execute().body().getName()` on a `Call<Contact>` reaches
    `Contact.getName` through `Response<T> execute()`. Locals, parameters,
    fields and declared results all carry their type arguments (`targs`).
  - **A parameter's own declaration** is read for what it holds, whether it
    is a map and its type arguments (`Optional<User> u`, `Map<K, V> m`):
    parameters missed what 0.5.7 and 0.5.8 read for other locals.
  - **A method of a generic Rust impl or C++ template** (`impl<T>
    Holder<T>`, `CurlContainer<T>::Add`) finds its type; the owner was
    looked up with its type parameters in the name.
- Native engine 0.5.8, maps and pairs. On the 31 audit repositories 10 edges
  change, most to the definition the call is of:
  - **A map's values.** `Map<K, V>`, `HashMap`, `Dictionary`, `dict[K, V]`,
    `Record`, Go `map[K]V` and Swift `[K: V]` have their values' type as
    their element: `m[k]`, `m.get(k)`, `getValue`, `getOrDefault`,
    `getOrPut` give a value, `m.values` is a collection of them. Kotlinpoet's
    `constructorProperties[param.name].emit(…)` calls `PropertySpec.emit`
    (a guess by name had linked `ParameterSpec`'s).
  - **Iterating a map gives entries, not values** (Python: keys): one loop
    variable over a map, a lambda's one parameter and `m.first()` name
    nothing; a pair taken apart is its key and value (`for ((k, v) in m)`,
    `for k, v in d.items()`, `for (k, v) in &m`, `for (const [k, v] of m)`,
    `foreach (var (k, v) in m)`, `m.forEach { (k, v) -> … }`), and beside an
    index it is the element (`withIndex()`, `enumerate()`, `enumerated()`).
  - **A loop variable taken apart is a local** (it was not recorded, and the
    name fell through to an outer one: two edges of got named a function of
    another loop).
  - Rust `for x in &xs` reads `xs` (a reference was no path).
  - A local assigned an opened wrapper (`let pool =
    self.pool.lock().unwrap();`) is typed by what it holds; the library's
    method at the end of the value stopped it.
- Native engine 0.5.7, what a wrapper holds. On the 31 audit repositories:
  191 more edges, 2 gone (one a guess by name, one moved to the definition
  the call is of):
  - **A closed wrapper is opened before it is used.** `Option`, `Optional`,
    `Mutex`, `RwLock`, `RefCell`, `Promise`, `Future`, `CompletableFuture`,
    `Deferred`, Rust `Result` and C# `Task` / `ValueTask` are the wrapper
    until `await`, `?`, an unwrapper (`unwrap()`, `get()`, `orElseThrow()`,
    `lock()`, `borrow()`, `.Result`, `.Value`) or a lambda given to them
    (`opt.ifPresent { it.run() }`) opens them: `self.pool.lock().unwrap()
    .get()` on an `Arc<Mutex<Pool>>` calls `Pool.get`, `open()?.stop()`
    calls `Conn.stop`, `(await fetchDoc()).load()` calls `Doc.load`. What
    is called on a closed wrapper (`is_some()`, `isPresent()`, `then()`,
    `Wait()`) is the wrapper's own method: no edge to the type it holds.
  - **A declared result is read through a wrapper**: `-> Option<Foo>`,
    `Promise<Foo>`, `Task<Foo>`, `Box<dyn Foo>` return a `Foo` (they returned
    nothing the walk could use).
  - **C# `var x = await f()` is typed** (a C# declarator names its value with
    no field, and only a plain call was looked for): 141 more `reads` in
    restsharp's tests.
  - **A generic class whose base is the plain class of its name**
    (`RestResponse<T> : RestResponse`) has that class as its base; the base
    resolved to the class itself and was dropped, so no member of the
    hierarchy was found from it.
- Native engine 0.5.6, chains of calls on a collection. On the 31 audit
  repositories: 144 more calls, 479 more `reads` and 46 more `writes`, and 12
  edges gone (ten of them a closure's parameter taken for a method or
  property of its name):
  - **A chain keeps what it is a collection of.** After a name declared as a
    collection, a method that keeps it (`filter`, `sortedBy`, `toList`,
    `stream()`, `iter()`, `Where`, `ToList`) leaves a collection of the same
    elements, one that takes an element (`first()`, `get(i)`, `find`,
    `FirstOrDefault()`, Swift `xs.first`) gives the element, and unwrapping
    an optional (`unwrap()`, `orElseThrow()`, `.get()` after `findFirst()`)
    changes nothing: `xs.filter { it.ok }.first().a()` calls `Foo.a`.
  - **A mapping is the collection of what its function gives**, when that is
    one expression: `xs.map { it.owner }`, `xs.map(x => x.owner)`,
    `items.stream().map(i -> i.boss())`, `dishes.Select(d => d.Chef)`,
    `planes.map { $0.pilot }`, Ruby `xs.map(&:owner)`, Python
    `[j.chief for j in jobs]`; `flatMap { it.kids() }` the elements of what
    each gives. A local assigned such a chain is a collection to the loop
    over it. A mapping the walk cannot name is a collection of nothing known,
    never of the same elements.
  - **Closure parameters in Swift and C#** (`{ p in … }`, `$0`, `d => …`) are
    names of the closure, as in the other languages: they no longer resolve to
    an outer method or property of the same name, and an iteration method
    types them. The element is the second parameter of Kotlin's
    `forEachIndexed` / `mapIndexed`.
  - **Lambda parameters were read in reverse**: with two or more,
    `tasks.forEach((t, i) => t.exec())` typed `i` as the element and left `t`
    untyped (since 0.5.5).
  - A property with more after it is typed where it is declared when its
    class says nothing more (`chief: Chief` in a Python class body, a C++
    member, `appRule.http.createArticle()`).
  - C# `List<Dish>` and the like give their element type (the grammar's
    `type_argument_list` was not read).
  - The overloads of one extension function (`asAFError(or:)` /
    `asAFError(orFailWith:)`, Kotlin `Collection<CodeBlock>.joinToCode`) are
    told apart by the arguments instead of resolving to nothing; a method of
    a Swift `extension` of a type the project does not define answers an
    untyped receiver as a Rust `impl Trait for` one does. A Kotlin extension
    is never the target of a Java `x.name()` (`latch.await()` named
    retrofit's `Call<T>.await()` while this was being written).
  - `xs.first()` as the thing called is the library's method: no edge to the
    element's type.

  The audit on graphs rebuilt by 0.5.6 raises nothing but its note on orphan
  nodes; the 31 builds take 16.8 to 17.8 s (16.1 to 16.6 s with 0.5.5). A
  first version read the callee of every call twice and took minutes on a
  long builder chain (ureq); the timing run caught it.
- Native engine 0.5.5, what 0.5.4 could not decide. 759 more edges on the 31
  audit repositories and 32 gone (most of those a loop variable taken for a
  function of its name: `for (const hook of hooks) hook(x)`):
  - **Untyped receivers, by what is asked of them.** A parameter or local
    with no type is the one type of the project that answers every member
    used on it in its definition, when two names or more that are not the
    language's own are used: Ruby `def call(env)` with `env.status`,
    `env.body` and `env.parallel?` is an `Env`, where `env.status` alone named
    a struct and a class. Python, JavaScript and PHP parameters, and locals
    the walk cannot type in any language, are typed the same way.
  - **More arguments typed for the choice among overloads**: a field,
    property or constant by its declared type or its value's; a lambda
    against a function-typed parameter; a class literal against `Class` /
    `KClass`; a concatenation, a comparison, `x.toString()`, a cast. An
    overload that takes exactly the arguments passed comes before one that
    needs a default; overloads a base class adds compete.
  - **Elements of typed collections.** The variable of a loop over a
    `List<Foo>`, `Foo[]`, `[]Foo` or `list[Foo]` (or over a call that
    declares it returns one), the parameter of a lambda given to `forEach` /
    `map` / `filter` (Kotlin's `it`), `xs[0]` and `xs.first()` are `Foo`.
  - **Type parameters bound by an argument**: `fun <T> pick(x: T): T` gives
    the argument's type, `fun <T> head(xs: List<T>): T` its element's.
  - Go `resp, err := client.Get(url)` takes the first of the function's
    results (it took the last, `error`): 235 calls in resty. Java `var x =
    …` and `for (var x : xs)` are typed by the value; `var` was read as the
    name of a type.
  - A local that holds a value and is called (`handler(x)`, `builder::add`)
    is no longer a construction of its type.
  - A local assigned a call of its own name whose arguments name another
    local (`let session = session(using: c)`) no longer sends the resolver
    round in circles (a crash on four files of alamofire while this was
    being written, caught by the comparison run; a golden holds it).

  The audit on graphs rebuilt by 0.5.5 raises nothing but its note on orphan
  nodes; the 31 builds take 16.1 to 16.6 s (14.6 to 15 s with 0.5.4).
- Native engine 0.5.4, the three things 0.5.3 still named as missing. 1,088
  more edges on the 31 audit repositories and 71 gone, and 1,175 calls moved
  from one overload to another of the same name:
  - **Overloads** (Java, Kotlin, Scala, C#, Swift, C++). A call was linked to
    the first definition of a name; it is now the one that can take the call:
    by the count of arguments (defaults and varargs counted), the name an
    argument is passed under (`named(b = "x")`, `retries: 3`, Swift's labels),
    and the type of each argument the site shows — a literal against `String`
    / `Int` / `Boolean`, a typed local or a construction against a parameter
    typed by a class of the project. `addParameter("value", String::class)`
    no longer lands on `addParameter(parameterSpec)`. Constructors are chosen
    the same way: Swift `View(frame: f)` and `View(name: "x")` are two
    constructors (462 calls in alamofire, where the site decided nothing
    before); a Kotlin primary constructor competes with the secondary ones;
    an overload marked `@Deprecated` / `[Obsolete]` gives way to one that is
    not. Kotlin annotations with arguments (`@Deprecated("old")`) are read as
    the decorators they are (303 references).
  - **The receiver or the class around.** Where a lambda's receiver and the
    class around both have a method of the name, the arguments' types decide
    (`buildCodeString { emit(this) }` passes a `CodeWriter`, which only the
    outer `emit` takes); the guess remains for the calls they do not.
  - **Results that are type parameters.** A method returning the type
    parameter its type binds to itself (`tag(x): T` in `Taggable<T :
    Taggable<T>>`) returns the type it was called on. A local assigned a call
    handed a type (`retrofit.create(Service::class.java)`, `mock<Foo>()`,
    `sp.GetRequiredService<IFoo>()`) is that type, when the function returns
    its own type parameter or is a library's and not named like a wrapper
    (`listOf<Foo>()`).
  - **Kotlin `expect` / `actual`**: of the declarations of one extension, one
    per source set, the nearest to the caller, where several candidates used
    to mean none.
  - **Untyped receivers in Ruby and Swift.** A method named on a parameter or
    untyped local is linked (`INFERRED`) when no other type answers to the
    name: no property or field of it, no `attr_reader` / `Struct.new` member /
    delegator, and not a name of the core library (`shift`, `gsub`,
    `sorted`). `env.needs_body?` is found; `env.status`, which a struct and a
    class both answer, is not guessed.

  The audit on graphs rebuilt by 0.5.4 raises nothing but its note on orphan
  nodes; the 31 builds take 14.6 to 15 s (14.2 s with 0.5.3).
- Native engine 0.5.3, what 0.5.2 still lacked. 1,859 more edges on the 31
  audit repositories (calls 41,063 to 42,408), 121 gone, most of those a
  local taken for a function of its name:
  - **Kotlin locals were typed only when the declaration wrote a type.** In
    `val c = Writer(out)` the value sits beside the declaration, where the
    walk did not look: `c.close()` reached nothing, or a method of that name
    elsewhere. kotlinpoet gains 747 calls, such as `spec.toString()` to the
    right class's `toString`.
  - **A local keeps the chain it is assigned** (`val b = builder(x).tag(y)`,
    Go `res := c.R().SetBody(b)`): it was dropped as untypeable, and is now
    typed by following what each call returns (528 calls in resty). Inside
    its own initializer a name is still the outer one (`val builder =
    builder(x)`, Rust `let tls = tls::Config::builder()`).
  - **Results read from the body.** A function that declares no result
    returns what its `return`s and expression body construct, when they agree
    (`fun builder(n) = Builder(n)`, Python `return Conn()` beside `return
    None`, `return self`, the last expression of a Ruby method); a closure's
    `return` is not the function's. Calls through such a result are
    `INFERRED`. In Ruby a name called without parentheses is followed the same
    way (`stubs.match(env)`, `s = stubs; s.match(env)`), and a local, typed or
    not, is no longer read as a call of the type it holds.
  - **Kotlin lambdas with a receiver.** In `x.apply { … }`, `x.run { … }`,
    `with(x) { … }` and a lambda passed to a parameter typed `T.() -> R`
    (`buildCodeBlock { indent() }`), a bare name is the receiver's member
    before it is the class's around. `out.apply { emit("x") }` inside an
    `emit` was a call of itself. Where both have the name the receiver's is
    taken as a guess, unless it takes fewer parameters than the call passes or
    the call hands over `this` (`buildCodeString { emit(this) }`).
  - **Constructions typed by their declaration**: C# `Box b = new(1, 2)` and
    C++ `Buf b(3)` / `Buf b{3}` call the type and its constructor (98 calls in
    cpr, 28 in the C# repositories).
  - **A parameter or local of no known type is an unknown receiver**: a method
    only one type of the project has, near the caller, is `INFERRED` (as it
    already was on the result of an unknown call). Not in Ruby and Swift,
    which have no import to say which type is meant. In Rust, a method of an
    `impl Trait for` a type of another crate is found on a local of that type
    (38 calls in ureq).
  - **Routes in a framework's own repository.** A file that takes the
    framework by a relative path (`require('../../')` in express's examples)
    imports it: the directory's `package.json` names it. Both `graphlore_routes`
    and the native engine read such files now (express: no route to 53, and
    139 route nodes with its tests' in the native graph).
- `benchmarks/polyglot.py --engine native` read whatever native graph was on
  disk: after an engine change it audited the previous engine's graphs, and
  the rerun reported for engine 0.5.2 had read 0.5.1's. It now rebuilds a
  graph built by another version of the engine and says so. It also no longer
  reports `[Test],` (an element of a list) or `#[cfg(test)]` on a `let` as a
  test the path rules miss, nor Ruby's `class ActiveSupport::TestCase` as a
  span of another symbol. On graphs built by 0.5.3 the audit raises nothing
  but its note on orphan nodes.
- Native engine 0.5.2, the gaps the 0.5.1 comparison left (`calls` recall
  against graphify 82% to 84% on the 31 audit repositories; C# 80% to 93%,
  Ruby 60% to 66%, Kotlin 64% to 70%, Java 81% to 85%):
  - **Extension functions and methods** are members to their callers: Kotlin
    `property.toPropertySpec()` (`fun KmProperty.toPropertySpec()`), C#
    `realm.IsBlank()` (`static bool IsBlank(this string s)`, from a file that
    uses its namespace), and `self.userinfo()` in a Rust `impl Trait for` a
    type of another crate. `EXTRACTED` when the receiver's type is the one the
    extension is written for, `INFERRED` when one visible extension has the
    name.
  - **A closure's parameters are scoped to the closure.** They were locals of
    the whole function: in Go, `r` of `func(w http.ResponseWriter, r
    *http.Request)` hid the `r := chi.NewRouter()` around it, and an untyped
    block parameter could name a function elsewhere (`done` in a test, linked
    to a library's `done()`).
  - **Ruby.** A bare name passed as an argument or as a pair's value
    (`Article.new(article_params)`, `status: status_code`) and the receiver of
    a call (`current_user.follow(@user)`) are calls of the method, no longer an
    `indirect_call` or nothing; `self.class.from(x)` is the class's method. A
    module or class reopened in another file is one scope
    (`Utils::Headers.new`, `Faraday::ParsingError.new` and `class Far::Compact`
    resolve). A method at the top level of a file the caller does not require
    is no longer in scope, and the name in `def headers=(hash)` is no call.
  - **Anonymous classes.** `new Callback<String>() { … }` (Java) and `object :
    Listener<T> { … }` (Kotlin): the method around constructs the type, the
    anonymous class `implements` / `inherits` it (also when the type is
    external), and no name lookup lands on the anonymous class itself.
  - **Constructors.** A construction is a call of the constructor the type
    declares as well as of the type (`new RestRequest(url)` → `RestRequest`
    and its `.RestRequest()`; Python `__init__`, JS/TS `constructor`, Ruby
    `initialize`, PHP `__construct`, Swift `init`), so `graphlore_impact` on a
    constructor lists the code that builds the type. Of several overloads the
    one taking as many arguments as the site passes is named; when that picks
    none or several, only the type is.
- Native engine 0.5.1, from comparing its graphs with graphify's edge by
  edge on the 31 audit repositories:
  - A call in a field assignment inside a method (`self._uri = urlparse(url)`
    in `__init__`, `this.x = make()` in a constructor) was recorded as the
    class's call, not the method's, so `graphlore_impact` on the method missed
    it. Python's `calls` recall against graphify goes from 92% to 94%.
  - PHP variables were never typed: `$factory = new CurlFactory();
    $factory->create()` and a typed parameter's `$given->release()` now reach
    the class's method (PHP 81% to 90%; `$x` stays a variable and is never
    resolved as a function or class named `x`).
  - A name bound to a required module or one of its members (`var parse =
    require('./utils').parse`, `const mongoose = require('mongoose')`) is an
    import, not a variable or constant node: `parse(v)` is a call of the
    function again, and the binding is no longer listed as state.
  - A local whose value the walk cannot type hid nothing: `let mut pool =
    self.pool.lock().unwrap(); pool.get(…)` was an `EXTRACTED` call of an
    unrelated top-level `get`, and a parameter named like a function elsewhere
    (`token_headers: dict`, a minified bundle's `t`) was that function passed
    as a value. Such a local now hides the outer name (1,079 `indirect_call`
    edges gone, nearly all in minified bundles); a bare call beside a typed
    local (`baseUrl(…)` beside `String baseUrl`), a local assigned from the
    function of its own name (`let agent = agent();`) and a field assigned in
    a method keep the outer meaning.
  - In Rust, `use super::*` inside `mod tests { … }` was read as an import of
    the parent module's file, which put that file's names in scope and added
    an import edge to it.
  - In Swift, an `extension Session { … }` in a module that only extends the
    type hid the type it imports: `Session()` and everything typed through it
    was unresolved in such a module (666 calls gained in alamofire's tests).
- `benchmarks/compare_engines.py` compares an edge from a definition only the
  native graph has (a function nested in a method, the setter beside a
  getter) as an edge from the paired definition it belongs to; TypeScript's
  `calls` recall read 78% where 96% of graphify's calls were in the graph.
- `graphlore_unreferenced` and `graphlore_same_names` no longer take a native
  module-level constant for a class (it hangs off its file by `contains`, as a
  class does); the native `kind` decides.
- `graphlore_neighbors` lists both directions when two nodes link each other
  by the same relation (A references B and B references A); it dropped one.
- `graphlore_path` and `graphlore_explain` pass `--graph` to the CLI, as
  `graphlore_query` did, so with `GRAPHLORE_OUT_DIR` set they read the graph
  the other tools read instead of the CLI's default `graphify-out/`.
- Ambiguous `.name()` labels of functions bound to an object key
  (`{ filter: () => … }` in six test callbacks) are qualified by `file:line`
  in member and neighbor lists; the bare `filter()` they got from their span
  told them apart no better than the label did.
- A Go function type written inside a map type (`map[string]func() hash.Hash`)
  is no longer taken for a function named `string`, in `spans.py` and in the
  native engine.

## [0.6.0] - 2026-11-15

Every tool was run on 31 real repositories in 14 languages
(`benchmarks/polyglot.py`, `docs/benchmark-polyglot.md`). The changes below are
what that turned up: package APIs read in all fourteen languages, routes in
nine, a span engine checked on real code in each, and the conventions applied
everywhere. What is still missing is listed at the end of the report.

### Added
- **Package APIs for Kotlin, Scala, C#, Rust, Swift, C / C++, Ruby and PHP**,
  read from each file's imports (`import a.b.C`, `using A.B;`, `use a::b::{c}`,
  `#include <curl/curl.h>`, `require 'faraday/utils'`, `use A\B\C;`). The
  project's own packages are left out per language: the packages and namespaces
  its JVM, .NET and PHP files declare (an exact match, so guzzle's
  `GuzzleHttp\Promise` dependency is not mistaken for guzzle), its crates
  (`Cargo.toml`, plus `crate::` / `self::` / `super::` and modules declared in
  the same file), gems, Swift targets and header directories. Java gained the
  same rule: retrofit's own `retrofit2.*` packages were listed as external.
- **Routes for Kotlin, C#, Rust, Ruby and PHP, and JAX-RS for Java**: Spring
  and Ktor in Kotlin; ASP.NET Core controllers (`[Route("api/[controller]")]`,
  `[HttpGet("{id}")]`) and minimal APIs (`app.MapGet`, prefixes through
  `var g = app.MapGroup("/api")`); axum (`.route("/x", get(h).post(h2))`,
  `.nest`) and actix-web (`#[get("/x")]`, `web::scope` / `resource`); Sinatra
  and the Rails `routes.draw` DSL (`resources` with `only:` / `except:` /
  `param:` and nesting, `namespace`, `scope`, `root`); Laravel `Route::` chains
  (`prefix`, `group`, `resource`, `apiResource`) and Symfony `#[Route]`. Each
  is gated on its framework, and Java's JAX-RS on a `javax.ws.rs` /
  `jakarta.ws.rs` import so Retrofit's client `@GET` stays out. On eleven
  RealWorld-style sample applications every route of the spec is found
  (`docs/benchmark-polyglot.md`). `config/routes.rb` and `routes/*.php` are
  read even when the graph holds no symbol of them.
- `scope` on `graphlore_routes`, `graphlore_package_apis`, `graphlore_layers`
  and `graphlore_tests_for`, the four tools that read the whole graph without
  one. Their results carry the `scope` payload and say what was left out.
- `tests/fixtures/polyglot/`: five languages and the graph graphify 0.9 built of
  them, so the suite runs on `file_type`, `community_name`, `case_of`,
  closures, a Rust test module and a JS barrel — what the 5-node fixture
  cannot show.
- `benchmarks/polyglot.py`: runs all 33 tools, the resources and the prompts on
  pinned commits of real repositories in Python, JavaScript, TypeScript/TSX, Go,
  Java, Kotlin, Scala, C#, Rust, Swift, C, C++, Ruby and PHP, and reports what
  breaks an invariant (parseable JSON on every path, a cut that says what it
  left out, a `file:line` that exists), what two tools disagree on, and where a
  language gets an empty answer its source contradicts. `--baseline` marks
  findings new or gone against an earlier run. Results:
  `benchmarks/results-polyglot.json`; report: `docs/benchmark-polyglot.md`.
- Every result that reports `truncated` now carries a `hint` naming the
  argument to raise or the filter to add. Fifteen tools reported the cut and a
  count but not how to get the rest: `god_nodes`, `surprises`, `search`,
  `subgraph`, `tests_for`, `locate`, `duplication_scan`, `freshness`, `diff`,
  `cycles`, `unreferenced`, `layers`, `same_names`, `package_apis`, `routes`.
- `graphlore_package_apis` and `graphlore_routes` count the source files they
  have no extractor for in `not_read` (`{".rs": 48}`) and say so in the text.
  A Rust or Kotlin project used to get "no routes" in the same words as a
  project that has none.
- `graphlore_communities` shows each community's `name`: the one set with
  `graphlore_set_labels` / `graphlore_label_communities`, else the one graphify
  wrote on the nodes. A name written by `graphlore_set_labels` was visible in
  no tool. Members that share a label are qualified.
- `graphlore_communities(limit=30, members=15)`: the largest communities, each
  with its most connected members first, `size` and `members_left_out`. It
  used to list every member of every community — a 280 KB reply on guzzle, in
  the second step of the onboarding flow.
- `server.json`, the manifest for the official MCP Registry
  (`io.github.yasinyaman/graphlore`, PyPI package, stdio, run as
  `uvx --with graphifyy graphlore`), and the `mcp-name:` line in the README
  that the registry uses to verify PyPI ownership. Publishing there is a manual
  step after the first PyPI release; `CONTRIBUTING.md` has the commands.

### Changed
- `graphlore_routes` leaves test code out by default: got's tests register
  1,354 routes on throwaway servers. `scope="+tests"` brings them back.
- An Express-style row is labelled by the framework the file imports
  (`fastify`, `koa`, `restify`, `polka`), not always `express`.
- `graphlore_build()` with no LLM key on a folder that holds docs: graphify 0.9
  refuses it, so it runs again with `--code-only` and says the docs were
  skipped. A build with `mode=` asked for is not turned into another one.
- `graphlore_explain` and `graphlore_path` resolve a name before graphify sees
  it, and pass graphify the node id. graphify refuses a name several nodes
  share ("Ambiguous: matches 3 nodes"); the reply now says which node was used.
- Dependencies upgraded. `uv.lock` moves to graphifyy 0.9.109 (from 0.8.39:
  what plugin users already got through `uvx`), mcp 2.3, semble 0.7,
  tree-sitter-language-pack 1.25, ruff 0.17, mypy 2.4 and pytest 9.2. The
  floors in `pyproject.toml` are now the oldest versions the suite passes with
  on Python 3.10: `tree-sitter>=0.23` and `tree-sitter-language-pack>=1.11`
  (1.9 and 1.10 return a `Language` that `tree_sitter.Parser` rejects, so the
  span engine had no grammar with them), and `mypy>=1.12` for development (1.11
  crashes on mcp's sources). CI uses `actions/checkout@v7`,
  `actions/setup-python@v7`, `actions/upload-artifact@v7` and
  `actions/download-artifact@v8` (node 24).
- The README is a short landing page: what graphlore is, quick start, the 12
  `lean` tools, the benchmark headline and an FAQ. The detail moved, unchanged,
  to `docs/tools.md` (all 33 tools, resources, prompts), `docs/concepts.md`,
  `docs/configuration.md` (toolsets, transports, the network table,
  environment variables) and `docs/benchmark.md`. README links into the
  repository are absolute, so they work on PyPI.
- Package and plugin metadata describe what the server is for and carry more
  search keywords (`mcp-server`, `model-context-protocol`, `code-navigation`,
  `impact-analysis`, ...); `pyproject.toml` gains Documentation and Changelog
  URLs.
- The server instructions, the docs and the shipped skill no longer name a
  `hidden_links` key (removed in 0.5.1), and the docs describe the fields
  0.5.0 added (`not_fetched`, `did_you_mean`, `complete` / `beyond_hops`,
  `vendored_dirs`).
- `CONTRIBUTING.md` no longer recommends `ruff format .` (CI does not check
  formatting and most files are not ruff-formatted), and its project layout
  lists every module.

### Fixed
- **Express routes in a file that imports no framework.** An Express app's
  `config/routes.js` (`module.exports = function (app) { app.get(...) }`)
  imports nothing, so none of express-mongoose-demo's 26 routes were found;
  all are now. Without a framework import in the file, a call counts when its
  receiver is named like a router or is a parameter of the function around it,
  it has a handler argument, and some file of the project imports a server
  framework — `axios.get('/x', {…})` still does not. `router.route('/x')
  .get(h).post(h2)` chains are read too.
- **Rust tests inside a source file are tests.** `#[cfg(test)] mod tests` and
  `#[test]` functions (26 of ureq's 48 source files hold them) were production
  code to `tests_for`, the production-before-tests order, `-tests` scopes and
  `unreferenced`'s `count_test_references`. A Rust `mod { … }` is a span, so a
  test's qualname reads `tests.it_works`.
- PHP imports are module-level instead of `unclassified` (a `use` cannot be
  deferred).
- Spans for a JS function wrapped in one call (`exports.create = async(function*
  …)`, `const f = wrap(async () => …)`; 44 definitions in
  express-mongoose-demo), for anonymous Java and Kotlin classes
  (`new Callback<Void>() { … }`, `object : Callback<T> { … }`) and Ruby
  `Request = Struct.new(…) do … end`. The skeleton of a C
  `typedef struct { … } name;` shows the closing line with the name.
- `graphlore_unreferenced` does not read a doc comment's `@default` / `@example`
  as a decorator, and counts a class as used when one of its members is called
  elsewhere: C# extension classes are never named at the call site
  (`client.BuildUri(…)`), so RestSharp's were all listed. The row says
  `used_through_members`.
- **Kotlin had no spans at all.** Its grammar names a declaration through an
  identifier child, not a `name` field, so none of kotlinpoet's 2,009
  definitions had a span: `graphlore_fetch` returned one line,
  `graphlore_skeleton` nothing, and annotations were never read. Now 1,997 do.
- **A type written in a signature is no longer a definition.** The span engine
  took any node with a hint word in its type and a `name` field: TypeScript
  `React.ComponentProps`, Rust `io::Result` and struct literals, Swift type
  annotations, Scala constructor parameters, a C `struct config cfg` parameter
  — and every PHP `$parameter`, because `simple_parameter` contains "impl".
  Such a one-line span sat on the definition's own line and won:
  `graphlore_fetch` returned the first line of a function, and qualified names
  read `FormMessage.ComponentProps`.
- A `.h` file that reads as C++ is parsed as C++ (the C grammar turned cpr's
  classes into errors: 146 of 558 definitions had a span, now 532). Function
  prototypes, methods declared in their class, typedefs, operators and
  functions behind a reference return type are spans.
- C# and Java `record`s, Swift `protocol`s, `init` and `deinit`, and a JS
  function assigned to a member (`res.send = function () {…}`,
  `exports.x = …`) are spans.
- `graphlore_fetch`, `graphlore_skeleton(node=)` and qualified labels take the
  span that starts on the node's line under the node's name, not the innermost
  one: `enum Color { RED, GREEN }` no longer answers a request for `Color` with
  one of its cases.
- `graphlore_skeleton` headers run on to the line that names the symbol. A
  Java, C# or Swift declaration starts at its first annotation, and GNU-style C
  puts the return type on a line of its own, so the header of 925 symbols was
  `@Override`, `[Fact]` or `static int` and nothing else.
- Names scoped with `::` (Ruby `Faraday::Utils::Headers`, C++ and PHP
  `Session::SetOption()`) resolve by their last part and as a qualified key,
  instead of falling through to the substring match.
- **JS/TS imports through a barrel are no longer rejected.** graphify links
  `import { X } from './dto'` to the file that defines `X`; the import check
  compared the specifier with that file, found `dto/index.ts` instead and
  dropped the edge as contradicted by the source — 113 of got's 797 import
  edges, so `graphlore_cycles`, `graphlore_layers` and `graphlore_surprises`
  worked on a thinner graph. Re-exports (`export … from`,
  `module.exports = require(…)`) are followed through up to three files; a file
  the entry merely imports is still not accepted. `require('../..')` names the
  root `index.js`.
- A C, C++ or Objective-C `#include` is module-level, like the imports of the
  other compiled languages; those edges were `unclassified`.
- Test files of more layouts are recognised: Gradle source sets (`jvmTest`,
  `androidTest`), .NET test projects (`Foo.Tests/`), `FooTests.java` /
  `FooTest.php` / `FooTestCase.swift`, Ruby `foo_spec.rb`, `*_tests.cpp`.
  `graphlore_tests_for` and the production-before-tests order depend on it.
- `graphlore_unreferenced` no longer lists collected tests as dead code: Go
  `Benchmark…` / `Example…` / `Fuzz…` functions, googletest `TEST`, `…Tests` /
  `…TestCase` classes and `setUp` / `tearDown` fixtures are tests by name, and annotations that start the declaration itself
  (Java and Kotlin `@Test`, C# `[Fact]`) or use another syntax (Rust
  `#[test]`) are read as decorators. Compiler and lint attributes
  (`#[must_use]`, `#[derive]`, `[Obsolete]`, `@JvmStatic`) do not count as a
  registration.
- `graphlore_unreferenced` no longer examines what no caller names: anonymous
  functions (`{closure#3}` — 866 of guzzle's roughly 900 rows), operators (C++
  `operator[]`, Ruby `[]=`), constructors and destructors, and PHP magic
  methods (`__invoke`). Ruby `success?` / `body=` are looked up in the text as
  `success` / `body`, the way a caller writes them.
- A node with no span of its own (a closure, a member declared without a body)
  is qualified by where it lives: `sendDigest.{closure#3}()`. Three closures in
  one method were all rendered `AuthMiddleware.sendDigest()`, the name of the
  method around them.
- Relations graphify 0.9 writes are known: `defines` (a class's field) and
  `case_of` (an enum's case) are containment, so they form no cycle and are no
  reference; `dispatches_to`, `references_constant` and `uses_static_prop` are
  code relations, so `graphlore_impact(relations="code")` walks them.
- `.mts` / `.cts` files count as source in every table; `.swift`, `.kts` and
  `.hxx` have a language family, so `graphlore_same_names` no longer compares a
  Swift class with every other language that had none.
- `type` in `graphlore_god_nodes`, `graphlore_search` and
  `graphlore_node_details` falls back to graphify 0.9's `file_type`; it was
  `""` on every row.
- `graphlore_neighbors` listed a self-loop twice.
- A negative `limit` lists nothing. It was used as a slice end, so `limit=-1`
  meant "all rows but the last": 471 KB from `graphlore_search` on guzzle
  (`search`, `surprises`, `validate`, `package_apis`, `routes`,
  `duplication_scan`).
- `graphlore_locate(top_k=0)` raised `ValueError` from the semantic backend
  instead of answering.
- When semble is installed but cannot build its index (the embedding model
  could not be downloaded), the error says so and quotes the reason, instead
  of "needs the optional 'semble' extra".
- `graphlore_build` adds `code_only=True` to the error graphify 0.9 gives for a
  default build of a repository with docs and no LLM key, which names only the
  CLI flag.

## [0.5.1] - 2026-11-14

Fifth round of feedback: 0.5.0 re-run on the same three repositories.

### Changed
- Scoped results summarize the vendored/minified files they left out instead
  of listing twenty paths on every call: `scope.left_out` keeps
  `vendored_nodes` and `vendored_file_count`, gives three example paths in
  `vendored_files` and the directories holding most of them in
  `vendored_dirs`. `graphlore_validate` returns the full list
  (`vendored_files`) and counts it in its text.
- `graphlore_impact`'s `complete` is false only when the budget dropped rows
  within the hops asked for. A walk that listed everything within `hops` is
  complete even when nodes lie further out; `beyond_hops` and the hint say
  separately what `hops + 1` would add.
- `graphlore_locate` lists each semantic cousin once, in `semantic_cousins`
  with `linked`: hidden links (`linked: false`) first, nearest first, then
  the connected ones. The `hidden_links` list, which repeated the same
  entries, is replaced by `hidden_link_count`. Header chunks the answer
  skips are marked `header: true` in `semantic_hits`.

### Fixed
- `graphlore_surprises` ranked a guessed edge from a file that imports nothing
  of the project at the top: an `indirect_call` from a module importing only
  the standard library, into an unrelated class in another layer. The graph
  records no import edge for such a file, and the name-guess rule only judged
  files it had import edges for. A file without recorded imports is now
  judged from its own import statements (`ImportChecker.reaches`: Python via
  `ast`, JS/TS via tree-sitter); when none can mean the target the edge is
  dropped and counted under `inferred_unimported`. A file whose source cannot
  be read is still not judged.

## [0.5.0] - 2026-11-14

An agent's-eye review: results that say how they were reached, what they
left out and whether their files changed; real MCP structured results; an
offline switch; and a smaller default tool surface.

### Added
- Tool results carry MCP `structuredContent` and `isError`. The payload a tool
  builds for `as_json=True` is now sent as `structuredContent` on every call,
  text or JSON, and errors (node not found, missing graph, a failed CLI call,
  `graphlore_fetch` with every name missing, a failed `git status` in
  `graphlore_freshness`) set `isError: true`. Tool functions still return a
  string; `GRAPHLORE_STRUCTURED=0` restores plain-text results.
- A name that matches nothing comes back with `did_you_mean`: the closest
  node names (stdlib `difflib`, pool bounded on large graphs), in the text and
  in JSON next to `code: "not_found"`. `graphlore_fetch` lists them per
  missing name.
- Every budget or limit cut says what it left out. `graphlore_fetch` names the
  requested nodes it did not fetch (`not_fetched`); `graphlore_skeleton` names
  the files left out; `graphlore_locate` counts the seed's direct neighbors left
  out of the structure and the callees past the five in `calls_into`;
  `graphlore_search`, `graphlore_god_nodes`, `graphlore_surprises` and
  `graphlore_package_apis` report `total` and `truncated`;
  `graphlore_freshness` reports the real length of each capped list in
  `counts`; the `graphlore://community/{id}` resource says when it shows 50 of
  more boundary edges. Each adds a one-line `hint`.
- `graphlore_impact` reports `beyond_hops` (nodes one hop past `hops`) and
  `complete`, false whenever the budget or the hop limit cut the answer.
- Answers say which of their files changed since the graph was built.
  `graphlore_fetch` entries carry `file_changed_since_build` (true / false /
  null) and `span_mismatch` when the graph's line in a changed file now lands
  in a different symbol — before, fetch silently returned that other symbol.
  `graphlore_locate`, `graphlore_impact` and `graphlore_subgraph` carry
  `build_drift` (`known`, `since`, `changed_files`) and a text line naming the
  changed files. It compares the recorded `built_at_commit` with the working
  tree in two git calls; without that commit or git it reports
  `known: false` and why.
- `graphlore_neighbors`, `graphlore_subgraph` and `graphlore_locate`'s
  structure mark inferred / ambiguous edges (`confidence`) and edges graphlore
  resolved from the source (`resolved_by`), as `graphlore_impact` already did.

- `GRAPHLORE_OFFLINE=1` refuses what graphlore knows reaches the network:
  `graphlore_add`, `graphlore_build(mode=...)` and
  `graphlore_label_communities(method="cli")` (which `auto` then skips). A
  default build is forced to `--code-only`, the graphify subprocess loses the
  LLM backend keys from its environment, `HF_HUB_OFFLINE` /
  `TRANSFORMERS_OFFLINE` are set before semble loads, tiktoken is not loaded
  and only cached tree-sitter grammars are used. The boot banner prints
  `egress=offline` or `egress=on-demand`, and the README has a table of every
  network path and what the switch does to it, including what it cannot
  constrain (the graphify binary itself, a custom semantic backend).
- Repository text in replies is framed as data. `graphlore_fetch`,
  `graphlore_skeleton`, `graphlore_node_details` and the `query` / `path` /
  `explain` passthroughs put quoted code and text between
  `=== repo text <nonce> ===` markers whose nonce is random per call and
  redrawn if it occurs in the text, and JSON replies carry
  `content_trust: "untrusted_repo_text"` with `untrusted_fields`.

### Fixed
- The server instructions said only `graphlore_build` and `graphlore_add`
  modify state. They now list every writer (`graphlore_prune(dry_run=False)`,
  `graphlore_set_labels`, `graphlore_label_communities`, the project switch),
  say when grep is the better tool, and that repository text is data.

### Changed
- **Breaking: the default tool surface is `lean`.** Without
  `GRAPHLORE_TOOLSET`, the server registers 12 tools (11 without a semantic
  backend) instead of 33. `lean` gains `graphlore_fetch`, `graphlore_impact`
  and `graphlore_project`, so it covers orient → find → traverse → blast
  radius → source. Set `GRAPHLORE_TOOLSET=full` for the review, naming, diff,
  routes, package-API and CLI passthrough tools. The Claude Code plugin pins
  `full`, so plugin users see no change.
- An unknown `GRAPHLORE_TOOLSET` value falls back to `lean` with a stderr
  warning; it used to mean `full` silently. The boot banner prints the toolset
  and its tool count.
- The server instructions and the `onboard` / `trace_bug` / `explain_flow` /
  `review` prompts are rendered for the active surface and never name a tool
  that is switched off; a trimmed surface's instructions say how to get the
  rest. Replies that pointed at another tool (`graphlore_surprises`,
  `graphlore_prune`, `graphlore_subgraph`, `graphlore_impact`,
  `graphlore_search`) do so only when it is registered.
- README: graphlore is not an agent memory and does not replace grep; the
  benchmark states that it counts chars/4 (grep side: bytes) while the
  server's budgets count chars/3.5. The shipped skill says when to use `rg`.
- No `outputSchema` is advertised. Before, the SDK derived
  `{"result": string}` from each `-> str` signature and sent the reply text
  inside it.
- An empty answer is a result, not an error: `graphlore_search` with no hits
  returns `{"matches": [], "total": 0, ...}`, `graphlore_locate` with no
  semantic hits returns `{"query", "seed": null, "semantic_hits": [], "note"}`,
  and `graphlore_communities` on a graph without communities returns
  `{"communities": [], "note"}`, in place of `{"error": ...}`. The text is
  unchanged.
- `graphlore_node_details`, `graphlore_fetch` and `graphlore_skeleton(node=)`
  resolve names like the node-centric tools: a code definition before a doc
  heading of the same name, and a `matched` block naming the other candidates.
  They used to take the first exact or substring match silently, so the node
  they pick for an ambiguous name can change.
- A substring fallback is reported everywhere (`matched.by: "substring"`);
  before, `'async'` resolving to `AsyncClient` looked like an exact hit.
  `matched` gains `by` (`label`, `name`, `path` or `substring`).

## [0.4.1] - 2026-11-14

Fourth round of feedback: 0.4.0 re-run on the three repositories of the earlier
rounds.

### Added
- `graphlore_project` and `graphlore_overview` print the server version. A
  client keeps the tool schemas it loaded before a plugin update; a schema
  without `scope` next to a current version number now reads as "start a new
  session", not as "the parameter does not exist".
- `graphlore_locate` returns `calls_into`: what the seed calls in other files,
  most specific callee first. The tool that exposes a behavior is often a thin
  wrapper over the module that implements it, and the graph knows that.

### Changed
- `graphlore_locate`'s `also_matched` no longer lists hits on a file's header
  (its docstring and imports, before the first definition) — they are counted
  in `header_hits_skipped` — and names the definition each hit falls in
  (`qualname`).
- `graphlore_surprises` scores an inferred edge into a module the source file
  imports like an extracted one (the import resolves it; nobody guessed), and
  withholds the structural bonuses from a pair of directories that ten or more
  edges already join: an inbound adapter using the application layer is the
  architecture, not a finding.

### Fixed
- **Regression in 0.4.0: `graphlore_unreferenced` listed methods that a
  same-named caller calls.** A route handler `remove_example()` calling
  `review.remove_example(...)` lives in a file that defines its own
  `remove_example`, and 0.4.0 dropped every occurrence of a name in such a file.
  Only what can refer to the file's own symbol is dropped now — its `def` line
  and bare uses; an attribute access (`obj.name`, `mod.name`) still counts as a
  mention.
- An import edge graphlore resolved from the source carried no line, so
  `graphlore_impact` reported it at the importing file's line 1 as a
  definition. It now carries the line of the import statement and is reported
  as a reference site.

## [0.4.0] - 2026-11-14

Second and third rounds of feedback: the 0.3.0 review recipe run on the same
774-file repository through the MCP tools, then a side-by-side run with the
hosted Graphify connector on this repository.

### Added
- **Calls through an imported module are resolved from the source.** graphify's
  local extractor records `from pkg import f; f()` but not
  `from pkg import mod; mod.f()`, nor often the import of `mod` — so a tool that
  four tests call as `server.graphlore_unreferenced(...)` had no caller and no
  test in the graph. New `resolve.py` adds those call edges (following
  re-exports) and the missing module imports at read time, marked
  `resolved_by: "graphlore"`; graph.json is never modified. `graphlore_impact`,
  `graphlore_neighbors`, `graphlore_subgraph`, `graphlore_tests_for`,
  `graphlore_unreferenced`, `graphlore_cycles` and `graphlore_layers` read them,
  and `graphlore_validate` reports how many there are. Per language it adds
  what the extractor is seen to leave out: in Python every call through a
  module object; in JS/TS calls through a default import and through a
  dynamically imported module (namespace imports and `require` are already
  linked); in Go and Java nothing, graphify links those itself. One parse per
  Python and JS/TS file, once per process; `GRAPHLORE_RESOLVE=0` turns it off.
- **`graphlore_tests_for`** — the tests that exercise a symbol: `direct` (they
  call it, with the call line), `through_one_caller` (a production function or
  a test helper in between), and `weak` matches kept apart (a test file that
  imports its module, a test named after it).
- `graphlore_impact`, `graphlore_subgraph` and `graphlore_neighbors` take the
  `scope` argument (`-tests`, a path prefix, ...). Unlike the audit tools they
  leave nothing out by default.
- `graphlore_impact(strict=True)` walks only edges the extractor resolved; every
  row carries its edge's `confidence` (and `resolved_by` when graphlore added
  the edge), and inferred rows are marked in the text.
- `graphlore_locate` lists the other top hits under the seed (`also_matched`,
  production code before tests).
- **`graphlore_cycles` classifies import cycles by when their imports run.**
  Each import edge is read back from the importing file (new `imports.py`):
  `runtime` cycles — a loop of module-level imports, the ones that can fail at
  start-up — come first, then `deferred` (the loop needs an import inside a
  function) and `type-only` (it needs one under `if TYPE_CHECKING:`). Each cycle
  carries `import_kind` and `hops` (the kind of every import on its loop), the
  payload adds `runtime_` / `deferred_` / `type_only_import_cycle_count`, and a
  repository without a runtime cycle says so in one line. Python is read with
  `ast`; JS/TS with tree-sitter (`import()` or `require` inside a function is
  deferred, `import type` is type-only); Go, Java, Kotlin, Scala, C#, Rust and
  Swift import at compile time and are always module-level. An import in any
  other language counts as module-level — unless the graph recorded it on a
  function, which makes it deferred — and the result says so when a reported
  runtime cycle rests on one.
- **`graphlore_duplication_scan` has an exact tier, `identical_bodies`.** Every
  function and method body is hashed after normalizing whitespace, comments and
  the docstring (Python via `ast`, other languages via tree-sitter), and bodies
  that occur more than once are reported as groups with `file:line` for each
  copy. No model, and it covers the small helpers that the semantic tier's
  largest-first seeding never reaches. Without the `[semble]` extra the tool now
  returns this tier instead of an error.
- `graphlore_same_names` reports `used_in_own_file` for each copy and takes
  `across_languages`.
- `graphlore_layers` violations carry `import` (module-level / type-checking /
  deferred), and the result lists `rejected_imports`.
- `graphlore_unreferenced` rows carry `also_defined` when another definition
  shares the name.
- README: start a new session after updating the plugin — a client keeps the
  tool schemas it loaded before the update.

### Changed
- **`graphlore_impact` and `graphlore_subgraph` put production code before
  tests.** Rows at one distance were alphabetical, so a hub function's budget
  went to test helpers named `_build` and `_graph` and no production caller was
  shown. They are now ordered non-test first, then most connected, and a
  truncated result says how many rows (or direct neighbors) were dropped and how
  many of them were tests. `graphlore_neighbors` is ordered the same way.
- **An ambiguous name is no longer resolved silently** in `graphlore_impact`,
  `graphlore_subgraph`, `graphlore_neighbors` and `graphlore_tests_for`. A name
  shared by several nodes — a function and a README heading, two `Settings`
  classes — resolves to a source definition first, and the result says "Matched
  N nodes ...; using X" with the others' ids (`matched` in JSON). A bare name
  matches its callable (`graphlore_locate` finds `graphlore_locate()`), a path
  names its file's node, and `Client.send` prefers the method of that class.
- An empty answer from those tools says that no edge was indexed — not that
  the code has none — and what kinds of call the index cannot see.
- `graphlore_duplication_scan` leaves out semantic pairs scoring under 0.7 on
  the semble backend (`min_score=0` lists them) and says what the score is. On
  the reporting repository every pair between 0.49 and 0.64 was two classes
  with the same role, not copied code. A custom backend gets no default floor.
- `graphlore_same_names` compares names within one language family, and reads
  nesting from the source: a closure that graphify hangs directly on its file
  is no longer compared with top-level functions.
- `graphlore_surprises`: a *script* nothing depends on counts as a consumer even
  when its directory is depended upon (`docker/smoke/make_catalog.py`), consumer
  detection ignores resolver guesses, and anything test code uses — shared test
  fakes in another test directory included — is routine coupling. Non-test code
  that depends on test code keeps its bonuses.
- `graphlore_unreferenced` names the base in its hook note ("method of a
  subclass of NodeVisitor") and gives it only when that base can call the
  method: a base outside the project, or a project base that defines or mentions
  a method of that name.

### Fixed
- "Nothing depend on ..." now reads "Nothing depends on ...".
- **A third-party import linked to a first-party module of the same name** —
  `import yaml` (PyYAML) recorded by graphify as an import of
  `pkg/.../export/yaml.py`, or `import mcp` as an import of `mcp.json` — was
  reported as a layer violation and could close an import cycle. Import edges
  are now checked against the importing file's own statements before they are
  lifted to file level: an absolute import can only mean a module whose dotted
  path starts in a directory that is not itself a package, and a bare one-word
  import only one that starts at the project root, a source root, a
  distribution root or a directory above the importing file. The JS/TS
  equivalent: a relative specifier is resolved to its file, a bare one-word
  specifier is an npm package, and a path alias is kept. Rejected edges are
  counted and shown, in `graphlore_cycles`, `graphlore_layers` and
  `graphlore_surprises`.
- **`graphlore_unreferenced` missed a dead class when another class had its
  name.** The text cross-check counted the other class and its uses as
  mentions. A file that defines its own symbol of that name is now left out of
  the count.
- `graphlore_unreferenced` marked methods of a class whose only base is `ABC`
  as possible hook overrides. Marker and data bases (`ABC`, `Protocol`,
  `BaseModel`, exceptions) no longer trigger the note.
- A label that already carried its location was printed with it twice in
  `graphlore_duplication_scan` and `graphlore_unreferenced` rows
  (`Settings (a.py:L35) (a.py:35)`).
- An ambiguous top-level function label lost its `()` when qualified and was
  left ambiguous (`run` for both `run()`); it is now shown as
  `run() (file:Lline)`.

## [0.3.0] - 2026-11-14

Feedback from a review session on a 774-file Python + JS repository (graphify
0.9.108, 13,159 nodes): the analysis tools were dominated by code that was not
the project's own, a graph built by path could not be read, and reviewing a
codebase took hand-written scripts over `graph.json`.

### Added
- **`graphlore_project`** — shows the directory the server reads and switches it
  to another one. A second repository (or one just built with
  `graphlore_build("/abs/path")`) no longer needs a second server. Changes no
  file; refused under `GRAPHLORE_RESTRICT_PATHS`, so never available over HTTP.
- **Analysis scope.** `graphlore_god_nodes`, `graphlore_validate`,
  `graphlore_cycles`, `graphlore_surprises` and `graphlore_duplication_scan` take
  one `scope` string: path prefixes or globs to keep, `!pattern` to drop,
  `-tests`, `+external`, `+vendored`, `all`. Every result carries a `scope`
  object and a closing line saying what was left out.
- **`graphlore_unreferenced`** — dead-code candidates: definitions with no
  incoming graph reference, not registered by a decorator (routes, click/typer
  commands, validators, fixtures — read from the graph's decorator edges and
  from the source lines above the definition, in any language the span engine
  reads), and not mentioned anywhere else in the repository's text. Each with
  `file:line` and a mention count; public methods of classes other files use
  are marked "may be API".
- **`graphlore_layers`** — checks import edges against layer rules
  (`{"layer prefix": ["prefixes it may import"]}`, inline or from a JSON file in
  the repository, `.graphlore-layers.json` by default) and returns the
  violations grouped by layer with `file:line`. `strict=True` also objects to
  imports into files outside every declared layer.
- **`graphlore_same_names`** — classes and top-level functions that share a name
  across modules, with how many modules import and reference each copy. Exact,
  no embedding model.
- A **`review` prompt** and a "Reviewing a codebase" recipe in the
  `graphlore-explore` skill: validate → import cycles → layer rules →
  unreferenced code → same-named symbols → hotspots → surprises.
- `graphlore_build(verbose=True)` returns the full CLI log.
- `graphlore_duplication_scan` gains `include_tests` and `min_score`.

### Changed
- **Vendored, minified and external code is left out of the analysis tools by
  default.** Files under `vendor/` / `node_modules/` / `third_party/`, files
  named `*.min.js` or carrying a build hash (`decorate-BgofJUJ5.js`), JS/CSS whose
  lines are too long to be hand-written, and nodes standing for external
  packages or unresolved names (`typing`, `pytest`, `_`) no longer rank as god
  nodes or show up as cycles and self-loops. `graphlore_overview` ranks its god
  nodes the same way. `scope="all"` restores the old behaviour.
- **`graphlore_cycles` reports by relation kind**: import cycles between modules
  first (import edges lifted to file level; a module's import of its own package
  `__init__` is ignored), call cycles after, then cycles that only close through
  another relation. `kind="imports" | "calls" | "other"` asks for one. Each group
  now carries one concrete loop (`path`) and its `kind`; the payload adds
  `import_cycle_count` / `call_cycle_count` / `other_cycle_count`. A repository
  with no import cycle says so in one line. Previously every relation was mixed
  into one list of node groups.
- **`graphlore_build` returns the build's counts and warnings** instead of the
  raw CLI log (progress ticks and stage banners are counted, not printed). It
  also reports when the graph was written somewhere this server does not read —
  graphify writes `graphify-out/` inside the folder it is given, so a sibling
  repository *or a subfolder* leaves the read tools on the old graph or on none
  — and names the `graphlore_project` call that switches to it. Two more notes
  appear when they apply: vendored/minified files found in the graph (with the
  `.graphifyignore` hint), and a `graphify-out/` that git neither ignores nor
  tracks. It writes no `.gitignore` itself: graphify supports a committed graph,
  so whether to ignore the directory stays the repository's decision.
- **`graphlore_duplication_scan` compares definition with definition.** Seeds
  are functions, methods and classes (largest bodies first) instead of the most
  connected nodes, each anchored to the chunk holding its own source rather
  than to whatever chunk mentions its label. A neighbour is kept only if it is
  a definition of the same kind and a similar size and structurally distant.
  Pairs carry the similarity `score` and `a_site` / `b_site` (`file:line`), best
  score first; test ↔ source pairs are left out unless `include_tests=True`.
- **`graphlore_surprises`** scores a directory nothing depends on (`bench/`,
  `demo/`, `examples/`) using a package that several directories depend on as
  expected coupling, and drops an inferred edge whose source file imports neither
  the target's module nor its package (the resolver matched a name).
- **`graphlore_impact`** leaves docstring/rationale nodes (`rationale_for`) out
  of the blast radius and counts them in `rationale_nodes_skipped`; name the
  relation in `relations` to walk them.
- **`graphlore_validate`** counts a function calling itself as `recursive_calls`,
  not as a `self_loops` issue.
- The descriptions of `graphlore_locate` and `graphlore_duplication_scan`, the
  README and the semble-missing error now say that the first semantic call
  downloads semble's embedding model from the Hugging Face Hub, and give the
  command that fetches it ahead of time. The source no longer calls that path
  "offline".

### Fixed
- `graphlore_build` announced `graph.json ready` for the project's own, older
  graph after building a different folder, and said nothing at all when the
  project had no graph.
- A package entry file labelled with part of its path (`pkg/__init__.py`, as
  graphify >= 0.9 writes it) was not recognized as a whole-file node, so
  `graphlore_surprises` scored edges it should have skipped.
- README told users to `pip install graphlore`, but the package has never been
  released on PyPI, so the command failed. Installation now shows the GitHub
  form that works today
  (`pip install "graphlore @ git+https://github.com/yasinyaman/graphlore"`).
- `mypy` failed inside the `uv.lock` environment (`uv run mypy`): the pinned
  `tree-sitter-language-pack` types `get_language`'s argument as a `Literal` of
  grammar names while `detect_language_from_path` returns `str`. The one call
  site carries a targeted ignore. CI, which installs unlocked, stayed green.
- **`graphlore_surprises` was effectively dead on every AST-built graph.** It
  keyed on a `surprise`/`is_surprise` flag no graphify writer emits, and its
  only fallback needed community info those graphs also lack — so it printed an
  empty list under a header that read as "this codebase has no surprising
  couplings". It now scores cross-file edges itself (confidence, file-type /
  directory / community crossing, peripheral→hub), suppressing resolver noise
  and routine test↔source coupling, and reports a `basis` of `flagged` /
  `computed` / `none` — the last naming exactly which signals are missing
  instead of implying a clean codebase. `graphlore_overview` no longer asserts
  "0 surprise edges" when the graph simply carries no flags.
- **`graphlore_impact` walked every edge type and reported no reference site.**
  It gains `relations=` (presets `all`/`code`/`calls`/`imports`/`types`, or
  literal relation names, orthogonal to `direction`; an unmatched filter names
  the graph's actual vocabulary instead of returning nothing) and each row now
  carries the traversed edge's recorded position, marked `site_kind=reference`
  or `definition` so a definition line is never misread as a call site. When a
  filter excludes containment, the node's own members are seeded so a class's
  methods stay reachable.
- Docs corrected against an audit of the wrapped CLI: token budgeting, HTTP
  auth, multi-project serving and general graph navigation exist in Graphify's
  own embedded MCP server and are no longer presented as things graphlore adds.
  The README now states the real differentiator (the span engine and what it
  makes possible) and the honest limits (no extractor, one project per process,
  no PR tooling).
- `graphlore_package_apis` (JS/TS): clearly-internal import sources are no
  longer counted as npm packages — absolute paths (`/lib/x`, whose "package"
  was the empty string), package.json `#` subpath imports, and the common
  bundler aliases `~/x` and `@/x`. A scoped `@app/utils` is still counted:
  without reading tsconfig it is indistinguishable from a real scoped npm
  package (documented over-approximation).
- `benchmarks/multilang.py` no longer aborts the whole run (discarding every
  measured repo) when a REPOS entry's graph is missing — the row is skipped
  with a stderr note, since the documented setup only builds a subset. The
  freshness table also stops claiming "expect False" for the token-change
  fallback edit, which is a comment in the C-family (expectation unreliable)
  — the row is flagged instead.
- The CLI-backed tools (`graphlore_query`/`path`/`explain`) and `_run_cli`'s
  plumbing (arg wiring incl. `--graph`, missing-binary message, timeout,
  exit-code formatting, exec-OSError) are now covered by tests — previously
  three registered tools had zero coverage.
- Rename leftovers in the docs artifacts: `docs/benchmark.html`,
  `docs/benchmark.tr.html` and `docs/benchmark.svg` still titled/labelled the
  project `graphify-mcp`; they now say `graphlore` (matching the final rename —
  the intermediate `codegraph-mcp` title never shipped).

### Changed
- **README rewritten for the graphlore surface** — restructured around the
  locate-first workflow, tools/tables refreshed for all 28 `graphlore_*` names
  and the newer behaviors (junk-file-tolerant freshness, qualified ambiguous
  labels, pluggable semantic backend, watcher), project-layout/dev sections
  updated (mypy in CI), and the "Comparison — when to use which" section
  removed. `docs/benchmark*.html`/`.svg` retitled from `codegraph-mcp` to
  `graphlore` (measurement numbers untouched).
- **Internals: one confinement boundary, indexed lookups.** The PROJECT_DIR
  confinement check that five per-file analyzers hand-copied is now a single
  `spans._resolve_in_project()`, and the span/API/route per-file caches share
  one `_cached_file_analysis()` pipeline (same mtime-keyed, bounded-FIFO
  semantics). `_resolve_node`'s exact id/label pass and `_node_for_location`'s
  same-file lookup are served from indexes cached on the nodes-list identity
  (the `_ADJ_CACHE` scheme) instead of rescanning all N nodes per call — the
  latter ran once per semantic hit / route row / duplication pair.
- **Ambiguous node labels are qualified at render time.** graphify labels
  methods bare (`.auth_flow()`), so distinct nodes across classes/files used to
  render identically in subgraph arrows and node lists. Wherever a label is
  shared by more than one node, tools now show the span-recovered FQN
  (`DigestAuth.auth_flow()`), falling back to `label (file:Lline)` when no span
  is available; unique labels are untouched. Lazy + memoized (only ambiguous
  ids that actually render pay the parse cost) and cached per loaded graph —
  this also collapses the eleven per-tool `{id: label}` rebuilds into one
  shared `_display_labels()` helper.
- **Tool surface renamed: `graphify_*` → `graphlore_*`** (and the resources
  `graphify://…` → `graphlore://…`), completing the package rename below so
  the commands an assistant sees carry the product's own name. All 28 tools
  are affected (`graphlore_locate`, `graphlore_build`, …); the bundled
  explore skill moved to `graphlore-explore` accordingly. The `graphify-out/`
  output directory and `.graphify_labels.json` keep their names — they are
  artifacts of the wrapped Graphify CLI (`graphifyy`), not this package.
- **Environment variables renamed to `GRAPHLORE_*`, with `GRAPHIFY_*` as a
  legacy fallback.** All settings (`GRAPHLORE_PROJECT_DIR`,
  `GRAPHLORE_TOOLSET`, `GRAPHLORE_TRANSPORT`, …) now read the new spelling
  first via one `config.env()` accessor and fall back to the pre-rename
  `GRAPHIFY_*` names, so existing configs keep working; when both are set,
  `GRAPHLORE_*` wins. Server messages/docs lead with the new names; the
  bundled `mcp.json` / `claude_desktop_config.json` templates are updated.
- **Project renamed: `graphify-mcp` → `graphlore`** (before any PyPI release,
  so no published users are affected). The Python module is now `graphlore`,
  the MCP server announces itself as `graphlore`, and the console script is
  the bare `graphlore` — the collision with the `graphify-mcp` script that
  `graphifyy` ships (which forced the old `graphify-mcp-server` entry point)
  is gone. The repository moved to `github.com/yasinyaman/graphlore`; old
  GitHub URLs redirect. (An intermediate rename to `codegraph-mcp` lived for
  a day and was dropped: "codegraph" is already crowded in the MCP niche —
  codegraph-ai/CodeGraph, two GitHub repos literally named codegraph-mcp,
  plus codegraph and codegraph-mcp-server on PyPI.)
- **Upgraded to MCP Python SDK v2** (`mcp>=2.1,<3.0`, was `>=1.26,<2.0`). The
  server now builds on `mcp.server.mcpserver.MCPServer` (v1's `FastMCP`); tool
  and prompt surfaces are unchanged. Notable internals:
  - Server version is passed as `MCPServer(..., version=...)` instead of the old
    private `_mcp_server.version` override.
  - `ToolAnnotations` hints use the v2 snake_case field names
    (`read_only_hint`, `destructive_hint`).
  - HTTP transports take host/port per call (`mcp.run(transport=..., host=...,
    port=...)`, `streamable_http_app(host=...)`) — v2 removed
    `settings.host/port`. The `host=` passed to the app factories also feeds the
    SDK's DNS-rebinding protection, which auto-enables on loopback hosts.
  - Host-LLM sampling (`graphlore_label_communities`, `graphlore_sampling_status`)
    now names all communities in **one batched** `sampling/createMessage`
    request (a JSON name map) instead of one request per community, and picks
    its transport per protocol: on 2026-07-28+ (no in-call back-channel) a v2
    `Resolve`/`Sample` resolver carries the request as input-required rounds;
    on older protocols the tool body samples directly over the back-channel,
    preserving the pre-v2 graceful degradation — a failing host model yields
    placeholder names plus a note instead of erroring the call. (On the
    resolver path that degradation is impossible: `Sample` has no error arm,
    so a host-model failure surfaces as a tool error there.) Unusable or
    partial replies degrade to placeholder names with an explanatory note,
    and an empty naming batch (`limit=0`) no longer sends a request at all.
  - The test suite drives tools through the v2 in-process `Client` (the v1
    `create_connected_server_and_client_session` helper is gone).

### Added
- **Claude Code plugin + marketplace.** The repository root is now a Claude
  Code plugin (`.claude-plugin/plugin.json`) listed by its own marketplace
  (`.claude-plugin/marketplace.json`), so
  `/plugin install graphlore --marketplace yasinyaman/graphlore` adds the MCP
  server and the `graphlore-explore` skill in one step. The server is launched
  with `uvx` from the plugin's own copy of the source (extras `graphify`,
  `treesitter`, `semble`; `uv` required), so the server always matches the
  installed plugin version, and `GRAPHLORE_PROJECT_DIR` is set to the opened
  project. A test keeps the manifest version equal to `server.__version__`.
- **PyPI publish workflow** (`.github/workflows/publish.yml`): publishing a
  GitHub release builds the sdist and wheel and uploads them with PyPI Trusted
  Publishing (no stored token), refusing when the release tag and the
  `pyproject.toml` version differ. The one-time PyPI setup and the release
  steps are in CONTRIBUTING.md under "Releasing".
- `code_only` flag on `graphlore_build` — appends the CLI's `--code-only`, so a
  repo containing doc/paper/image files can be indexed via local AST with no
  LLM API key (those files otherwise demand semantic extraction and the build
  errors without a key).
- README **"Comparison — when to use which"** section: an honest side-by-side
  with [colbymchenry/codegraph](https://github.com/colbymchenry/codegraph)
  (same goal, different trade-offs: verbatim-code mega-tool vs token-budgeted
  map, structural-only vs semantic hidden_links, watcher vs git-aware
  freshness), plus one-liners on Graphify's embedded MCP server and semble's
  own MCP server as complements.
- **Benchmark call/read metrics + `--json`** — `benchmarks/multilang.py` now
  also measures the agent-efficiency axis: locate = 1 tool call / 0 file reads
  vs the naive baseline's 1 grep + N file-read calls (N = the files the same
  grep matches, so both metrics share one baseline), and `--json PATH`
  persists the full result set. The 2026-08 re-run (semble 0.5.5) is committed
  as `benchmarks/results-multilang.json` — the first persisted benchmark
  artifact — and the README / `docs/benchmark*.html` cross-language tables now
  carry a "Calls (locate vs naive)" column (89–95% fewer calls; span-join
  percentages follow the overload-family re-count above).
- **`graphlore_routes`** — framework route → handler table: which URL patterns
  hit which code, each row joined back to its graph node and qualified name
  (`GET /items/{id} -> read_item (app.py:5)`). Recognizes the common
  registration idioms per language — Python: Flask `@app.route` /
  Flask-FastAPI verb decorators (labelled by the file's imports) / Django
  `path()`-family (gated on a django import, so a local `path()` never
  registers); JS/TS: Express-style verb calls (plain-identifier receiver +
  leading-`/` literal, which keeps `map.get('key')` out) and NestJS
  `@Controller`+`@Get`; Go: gin/echo/chi verb methods, `Handle`/`HandleFunc`
  with Go 1.22 `"GET /x"` patterns split into method + path, and chi
  `Route(...)` closure nesting with prefix propagation; Java: Spring
  `@GetMapping`-family and `@RequestMapping` (class prefix joined). Scans the
  files the graph knows plus any `urls.py` the graph missed (capped, pruned
  walk). An honest lower bound: dynamic registration, chained builders
  (`router.route().get()`, gorilla `.Methods()`) and variable-bound group
  prefixes are invisible. Python via stdlib `ast`; JS/TS, Go and Java via the
  optional `[treesitter]` extra. New `routes.py` engine module with a bounded
  per-(path, mtime) cache and a public `routes_for_source(src, rel)` seam,
  mirroring `apis.py`.
- **`GRAPHIFY_TOOLSET=locate`** — a minimal, mega-tool-style surface of five
  tools: `graphlore_locate` (the one-call orient), `graphlore_fetch` (map → code),
  plus `graphlore_overview` / `graphlore_build` / `graphlore_freshness` to stay
  oriented and in sync. Inspired by single-tool code-graph servers where a
  smaller surface measurably improves tool selection. Needs a semantic backend
  (the `[semble]` extra or `GRAPHIFY_SEMANTIC_BACKEND`); without one the server
  falls back to the lean surface with a stderr warning instead of advertising a
  locate tool that can only return an install hint. `graphlore_overview` now
  suggests `graphlore_locate(...)` first whenever it is on the active surface, so
  the trimmed mode keeps a non-empty `suggested_next`.
- `GRAPHIFY_ALLOWED_HOSTS` — Host-header allowlist for the HTTP transports'
  DNS-rebinding protection (comma-separated, `:*` port wildcards; `*` disables
  it). The MCP v2 SDK auto-enables that protection with a loopback-only
  allowlist when the server binds a loopback host, which rejects
  reverse-proxied requests whose `Host` wasn't rewritten; this variable is the
  escape hatch (v1 enforced no Host check).
- `graphlore_package_apis` — symbol-level external API surface: which names each
  external package is actually used for ("uses `Depends`, `APIRouter` from
  fastapi", not just "imports fastapi"), the input a version-upgrade audit needs.
  Captures from-imports and attribute access through import aliases
  (`np.array(...)` → `numpy: array`) plus qualified paths (`numpy.linalg.norm`)
  from real use sites; an honest lower bound (dynamic import / `getattr` /
  `import *` / wrapper indirection are invisible). First-party packages are
  detected and excluded. Python via stdlib `ast`; JS/TS, Go and Java via the
  optional `[treesitter]` extra. New `apis.py` engine module with a bounded
  per-(path, mtime) cache like the span index.
- `api_uses_for_source(src, rel)` — public, stable entry point for external
  consumers (importable from the package root): the same extraction on a source
  blob you already hold, with no file IO / caching / project-dir confinement.
  The underscore-prefixed extractors behind it remain internal.
- Seven new analysis tools: `graphlore_impact` (reverse-dependency blast radius,
  ordered by hop distance), `graphlore_duplication_scan` (repo-wide hidden-link
  audit — semantically similar but structurally distant pairs),
  `graphlore_fetch` (hydrate a node's source, token-capped), `graphlore_skeleton`
  (def/class signatures with bodies stripped), `graphlore_diff` (file-level
  structural changeset between two git refs, cosmetic-only changes separated),
  `graphlore_prune` (drop phantom nodes for deleted/renamed files — the surgical
  alternative to a rebuild, `dry_run` preview), and `graphlore_cycles`
  (Tarjan-SCC dependency cycles).
- Pluggable semantic backend: `GRAPHIFY_SEMANTIC_BACKEND` selects `semble`
  (offline default) or any `module.path:Factory` implementing the
  `SemanticIndex` protocol (`search`/`find_related`); `graphlore_locate` and
  `graphlore_duplication_scan` dispatch through it.
- Opt-in filesystem watcher: `GRAPHIFY_WATCH=1` re-syncs the graph on
  structural source changes (cosmetic edits ignored), debounced via
  `GRAPHIFY_WATCH_DEBOUNCE`; ships as the optional `[watch]` extra (watchdog).

## [0.2.0] - 2026-06-22

### Added
- `graphify-mcp-server` console script and `python -m graphify_mcp` entry point,
  both collision-free with the `graphify-mcp` script that `graphifyy` also ships.
- Boot banner on stderr at startup — `graphify-mcp vX.Y.Z | transport=… |
  toolset=… | project=…` — so it's immediately clear which server (and project
  dir) a client connected to, even when `graphifyy`'s same-named script is around.
- Lightweight `graph_age` field on `graphify_overview` and `graphify_subgraph`
  (e.g. "built 3 commits ago" / "built at HEAD" / "built at an unreachable
  commit") so staleness is visible without a separate `graphify_freshness` call.
  Git-only and cheap; `null` when there's no recorded build commit or no git repo.
  README now documents a first-class **post-commit-hook auto-update** flow to keep
  the graph fresh automatically.
- `graphify_label_communities` — names Leiden communities via **host-LLM MCP
  sampling** (no server API key), a backend key (`method="cli"`), or placeholders.
- `graphify_sampling_status` — capability test reporting whether the client
  supports sampling, whether a backend key is set, and the preferred method.

### Removed
- The bare `graphify-mcp` console script (shipped in 0.1.0). `graphifyy` ships a
  script of the same name, so a bare `graphify-mcp` resolved to whichever package
  installed last and could silently launch the wrong server. **Breaking:** invoke
  the server via `graphify-mcp-server` or `python -m graphify_mcp` instead.

### Fixed
- `graphify_node_details` now reads the source line from graphify's real
  `source_location` field (e.g. `"L295"`), not just `line`/`lineno`/`start_line`,
  so `file:line` references resolve against actual graph output.
- Server now reports its own version over MCP instead of the `mcp` library's.
- `graphify_subgraph` no longer re-serializes the whole edge list on every edge
  during the budget check — a running counter replaces the O(n²) `json.dumps`.
- `graphify_freshness` now detects newly-added **untracked** files (via
  `git status --porcelain`), compares against graphify's `built_at_commit`
  (robust across checkouts where mtime resets), and ignores its own
  `graphify-out/` output.
- `graphify_overview` and `graphify_surprises` now share one surprise-edge
  definition (`_is_surprise_edge`); an INFERRED *confidence* is no longer
  miscounted as a surprise, and the two tools agree.
- Span extraction no longer mistakes a **call/invocation** for a definition. A
  Java `method_invocation` (and C# `invocation_expression`, Ruby `method_call`,
  PHP `function_call_expression`, …) exposes the callee under a `name` field, so a
  call like `get(u)` inside a method body used to leak in as a phantom symbol
  (`Class.method.get`) and pull chunk resolution to it. Caught by the new Java
  golden span test.

### Changed
- Internal refactor (no behaviour change): the 2,000-line `server.py` is split into
  layered modules — `config.py` (shared `PROJECT_DIR`), `graph.py` (graph.json load +
  node/edge/traversal helpers), `spans.py` (the tree-sitter/ast span + structural-diff
  engine) — leaving `server.py` as the MCP surface (tools/resources/prompts). Same
  108 tests, same benchmark numbers.
- `_load_graph` caches the parsed graph by path + mtime, so a multi-MB
  `graph.json` isn't re-parsed on every tool call.
- Community-naming sampling `max_tokens` raised 16 → 24 to avoid clipped names.
- Token budgeting is now conservative: `~3.5` chars/token (vs the old `4.0`) plus
  a JSON-envelope allowance, so `approx_tokens` and `budget_tokens` reflect the
  whole returned payload and stop systematically under-reporting. Documented as an
  estimate (±~20%). Optional **exact** counting via the `[tiktoken]` extra +
  `GRAPHIFY_TOKENIZER=tiktoken` (the budget cap stays heuristic, so it's fast
  either way; the reported `approx_tokens` becomes exact).
- Tightened the `mcp` dependency bound from `>=1.2.0` to `>=1.26,<2.0`. The server
  uses streamable-HTTP, tool annotations and host-LLM sampling, which the old floor
  didn't have (it installed but failed at runtime); the upper bound guards against a
  breaking 2.0 SDK. Tested against mcp 1.26–1.27.
- Docs: the benchmark numbers now carry an explicit **sample-bias** note (every repo
  measured is an HTTP-client library, so results may differ on other architectures),
  and the HTTP hardening section documents the no-shell subprocess invocation and the
  `GRAPHIFY_TIMEOUT` knob for shared deployments.
- Pinned the optional tree-sitter extras: `tree-sitter>=0.22,<1.0` (the stable
  `Parser(Language)` core API) and `tree-sitter-language-pack>=1.6,<2.0` (the
  bundled grammars churn, so the 1.x cap keeps golden span tests from silently
  regressing on a grammar update). Added per-language golden span tests for Java
  and TypeScript (Python · JS · Go · Rust · C++ already covered).
- CI now runs **mypy** (non-strict baseline over the package) and **pytest with
  coverage** (term + XML report, floored at 80% via `--cov`); push-CI also fixed to
  trigger on `master`, the actual default branch. Tool `annotations=` now use typed
  `ToolAnnotations` objects instead of plain dicts, so the type checker validates the
  tool metadata FastMCP turns into each tool's schema. Added a corrupt-`graph.json`
  test alongside the existing missing-graph / unreachable-`built_at` ones.

### Added (transport & hardening)
- Optional HTTP transport: `GRAPHIFY_TRANSPORT=streamable-http|sse` serves over
  `GRAPHIFY_HOST:GRAPHIFY_PORT` (stdio stays the default).
- Opt-in build-path containment via `GRAPHIFY_RESTRICT_PATHS`; **auto-enabled**
  whenever an HTTP transport is selected, so a network client can't drive
  `graphify_build` to extract arbitrary paths.
- `graphify_overview` now reports `id_collisions` and warns when distinct nodes
  collapse to one id (degrees/neighbors would otherwise be silently understated).
- `graphify_validate` — read-only graph linter: dangling edges (endpoint not in
  the node set), duplicate edges, self-loops, and orphan (degree-0) nodes.
- `graphify_freshness` now returns a `recommended_action` (fresh / update /
  rebuild) with a `reason`: deletions, renames, or a large change set steer to a
  full rebuild, since incremental `update` can't drop nodes for removed code.
- `graphify_freshness` now verifies that the recorded `built_at_commit` is
  actually reachable in the clone (`git cat-file -e`). When it isn't (shallow
  clone, gc, rebase or squash), it reports `built_commit_reachable: false` and
  recommends a full rebuild — incremental update can't trust an unknown base —
  instead of mislabeling it "an older commit" and offering an update.
- Fixed a latent bug in `graphify_freshness`'s changed-file list: `_git` stripped
  the leading status column, mangling the first file name for unstaged
  modifications/deletions (` M`/` D`). `_git` now `rstrip`s only.
- `graphify_locate` (optional `[semble]` extra) — joins
  [semble](https://github.com/MinishLab/semble) semantic search to the graph:
  NL query → enclosing node → token-budgeted subgraph, plus `hidden_links`
  (semantically similar but structurally disconnected code, with hop distance).
  Refactored the subgraph BFS into a shared `_bfs_subgraph` helper. The
  chunk→node join prefers `file_type == "code"` symbols over docstring
  (`rationale`) / `document` nodes and uses the chunk's full line range, so a
  seed resolves to the enclosing function/class, not a docstring node.
- `graphify_set_labels` — assistant-driven community naming: the calling
  assistant pushes `{id: name}` (no key, no sampling — works in clients like
  Claude Code that lack sampling), persisted to `.graphify_labels.json` and
  patched into `graph.html`. Surfaced as the fallback in `graphify_label_communities`
  and `graphify_sampling_status` when sampling/keys are unavailable.

### Added (canonical span join)
- `graphify_locate`'s chunk→node join is now span-based, not single-point. Graph
  nodes carry only one `source_location` line (no end-line), so the old
  "greatest line ≤ chunk-start" heuristic could attribute a chunk to a function
  that had already ended, or fall back to the whole-file node. `_node_for_location`
  now resolves a semble chunk to the def/class whose **real line range** encloses
  it — via a decorator-aware AST span pass (stdlib `ast`, Python files; zero new
  deps) — then maps that symbol to its graph node, walking outward to the nearest
  enclosing symbol that has a node. The point heuristic remains the fallback for
  non-Python files or when no source is on disk. Measured on httpx: true
  containment rose from ~86/108 to 101/108 sampled chunks; the rest are
  module-level-start chunks resolved to the first symbol they introduce.
- `graphify_locate` seeds now include a span-recovered `qualname` (FQN, e.g.
  `AsyncClient._send_single_request`), disambiguating same-named symbols.
- The AST span pass is confined to `PROJECT_DIR` (the only code path that reads a
  source file from a chunk-supplied path) and cached per file by mtime.

### Added (multi-language span/structure backend)
- The span/structure extraction behind `graphify_locate` and `graphify_freshness`
  is no longer Python-only. Python keeps the stdlib `ast` fast path (zero deps,
  decorator-aware); every other language is handled by an optional **tree-sitter**
  backend (`[treesitter]` extra — also ships with graphify) with automatic
  language detection from the file path. So the chunk→symbol span join and the
  cosmetic-vs-structural freshness check now work for JS/TS, Go, Rust, Java, Ruby,
  C/C++, and the ~165 other languages the grammar pack covers.
- Symbol detection is generic (a named def/class/method/struct/… node), so no
  per-language table is maintained; qualnames chain enclosing symbols
  (`Service.fetch`). The tree-sitter parser is built from the stable core
  `Parser(Language)` API (not the pack's churning `get_parser` wrapper).
- Cosmetic detection for non-Python compares a comment-stripped tree-sitter
  skeleton over **all** tokens — operators and keywords included — so any semantic
  edit (an operator flip `+`→`-`, `==`→`!=`, a `sync`→`async` or `let`→`const`
  change, a rename or value change) is structural, while only comment/whitespace
  edits compare equal. When the backend or a language is unavailable, both
  features degrade to the prior behaviour (point heuristic / treat-as-structural)
  — never an error.
- tree-sitter spans now absorb a symbol's leading **doc-comment / decorator /
  annotation** lines into `region_start` (mirroring the Python decorator path), so
  a chunk that starts on the doc comment above a Go/Java/JS method resolves to that
  method. Measured on real repos this lifted Go span-join precision from 48%→80%.
- Broader tree-sitter symbol/qualname coverage: an anonymous function bound to a
  name (`const f = () => …`, object property `{ foo: () => … }`, class field
  `handler = (r) => …`, `var h = func(){}`) takes the binding name; a method
  receiver is type-qualified (Go `func (c *Client) Get()` → `Client.Get`); C/C++
  function names are read from the declarator chain (`Session::Get` → `Session.Get`)
  and template calls / sub-declarators no longer leak in as bogus symbols; `region_start`
  also absorbs Rust `#[attribute]` lines. C++ `class_specifier`/`struct_specifier` are
  recognized as definitions.
- **Multi-language validation benchmark** (`benchmarks/multilang.py` + the
  "Across languages" section in `docs/benchmark*.html`): on real HTTP-client repos
  in five more languages (`got` JS/TS, `resty` Go, `retrofit` Java, `ureq` Rust,
  `cpr` C++) span-join precision is 69–91% (vs 91% for Python/httpx), qualname
  recovery 50–100%, locate 200–748× cheaper than grep+read, and the
  cosmetic-vs-structural freshness check is correct in every language.

### Added (Phase 3 hardening)
- Optional **bearer auth** for the HTTP transports: set `GRAPHIFY_API_KEY` and
  every HTTP/WebSocket request must carry `Authorization: Bearer <key>`
  (constant-time compared; 401 otherwise). Unset = prior behaviour (rely on
  loopback binding / a fronting proxy); a stderr warning now fires if an HTTP
  transport binds a non-loopback host without a key.
- `graphify_freshness` now separates **cosmetic from structural** changes: each
  changed `.py` file is AST-diffed against its HEAD version (`ast.dump` equality),
  so a comment/whitespace/formatting-only edit no longer pushes the graph toward
  `update`/`rebuild`. Docstring edits still count as structural. The payload gains
  `structural_changes` / `cosmetic_changes`; the AST diff is skipped for change
  sets > 25 files (which already route to a full rebuild).
- Optional **lean tool surface**: `GRAPHIFY_TOOLSET=lean` exposes a coherent,
  mostly dependency-free core that still supports the whole flow — build, orient
  (`graphify_overview`), find (`graphify_search`), traverse (`graphify_subgraph`,
  `graphify_neighbors`), jump to source (`graphify_node_details`), plus
  `graphify_communities` and `graphify_freshness`. `graphify_locate` is included
  only when the `[semble]` extra is installed (otherwise it would just error), and
  `graphify_overview` filters its suggested next steps to the active surface so it
  never points at a trimmed tool. Default `full` is unchanged.

## [0.1.0] - 2026-06-13

### Added
- Initial release.
- CLI-backed tools: `graphify_build`, `graphify_query`, `graphify_path`,
  `graphify_explain`, `graphify_add`.
- graph.json analysis tools (no CLI required): `graphify_overview`,
  `graphify_god_nodes`, `graphify_communities`, `graphify_surprises`,
  `graphify_search`, `graphify_neighbors`, `graphify_subgraph`,
  `graphify_node_details`, `graphify_freshness`.
- Resources: `graphify://report`, `graphify://graph`, `graphify://community/{id}`.
- Prompts: `onboard`, `trace_bug`, `explain_flow`.
- LLM-friendliness: tool annotations, server instructions, `as_json` structured
  output, and token-budgeted subgraph extraction.
- Packaging (`graphify-mcp` console script), pytest suite, ruff config and CI.
