# graphlore beside other code-graph tools

Seven tools that build a graph of a codebase for an AI assistant, run on the same 15 repositories, each from its own copy at the same pinned commit, on 2026-12-11. What was measured: indexing time and memory, what each tool tries to reach with no network, how well its call graph matches what the language's own compiler-backed indexer says, whether it links a front end to its back end, and what it answers to "who calls X?". The harness, the pinned versions and every raw result are in [`benchmarks/competitors/`](../benchmarks/competitors/README.md); this page is what it found. [comparison.md](comparison.md) sets the same tools side by side by what each project's own page says.

In short:

- **No network:** all seven build a graph with no network at all. By default graphlore, Graphify, code-review-graph and codebase-memory-mcp try to reach nothing; CodeGraph looks up its telemetry host, GitNexus downloads a database extension, and repowise contacts `api.repowise.dev` and `api.anthropic.com`. Each of those three has a switch that stops it.
- **Speed and memory:** graphlore indexes fastest (median 0.49 s per repository) with the smallest process tree on the two largest repositories (about 150 MB).
- **Call-graph accuracy** (F1 against SCIP): graphlore is best or level on 10 of 12 repositories and on 5 of the 7 that are not in its own audit corpus; the gap on zustand is closed in the next engine release (0.790 → 0.964, [since this measurement](#since-this-measurement)).
- **Front end to back end:** graphlore is the only tool that links a TypeScript client call to the FastAPI handler it reaches. Vue components were not read at the time; the next engine release reads them, and flask-vue-crud's five requests reach their Flask handlers.
- **"Who calls X?":** CodeGraph names the most callers (89% per target) with graphlore close (86%), both in replies of under 100 tokens.

Measured on 2026-12-11. Seven tools build a graph of the same 15 repositories, each from its own copy of the repository at the same commit:

| tool | version | what ran |
|---|---|---|
| graphlore (`graphlore-engine`) | 0.11.0 (engine 0.5.83) | `python -m graphlore_engine build .` |
| [Graphify](https://pypi.org/project/graphifyy/) | 0.9.129 | `graphify update .` |
| [code-review-graph](https://pypi.org/project/code-review-graph/) | 2.4.0 | `code-review-graph build --repo .` |
| [CodeGraph](https://www.npmjs.com/package/@colbymchenry/codegraph) | 1.6.7 | `codegraph init . -y` |
| [GitNexus](https://www.npmjs.com/package/gitnexus) | 1.6.12 | `gitnexus analyze . --skip-agents-md` |
| [codebase-memory-mcp](https://www.npmjs.com/package/codebase-memory-mcp) | 0.13.0 | `codebase-memory-mcp cli index_repository` |
| [repowise](https://pypi.org/project/repowise/) | 0.64.1 | `repowise init . --no-prose -y` |

code-graph-rag was not run: it needs a Memgraph server (Docker), which this machine did not have. GitNexus is under the PolyForm Noncommercial license and was run for evaluation only.

Each tool ran with its own fresh `HOME` / `XDG_*` directories, so no tool read another's cache or a previous run.

The repositories, pinned commits and languages are in [`repos.json`](../benchmarks/competitors/repos.json).

## Read this first: home field

graphlore's own audit corpus ([`benchmarks/polyglot.py`](../benchmarks/polyglot.py), [the audit](benchmark-polyglot.md)) contains httpx, got, cobra, ripgrep, gson and fastapi-template. The engine's rules were tuned on those repositories, and on them graphlore plays at home. The **held-out** repositories (marshmallow, tomlkit, ky, zustand, viper, urfave-cli, fd, nextjs-fastapi-template, flask-vue-crud) appear nowhere in this repository outside this folder; each was checked with grep before it was chosen. Read the two sets apart.

## What was measured

| measure | how | script |
|---|---|---|
| indexing time, memory, store size | a cold full build per repository, under `getrusage(RUSAGE_CHILDREN)` | `index_bench.py timed` |
| memory of the whole process tree | `/proc` sampled every 50 ms for every process whose environment carries the run's `HOME` (finds daemons too) | `index_bench.py tree` |
| does it work, and what does it try to reach, with no network | `unshare -rnm` (no network namespace), `strace -f -e connect`, a logging HTTP(S) proxy and a logging DNS server on loopback | `index_bench.py offline` |
| the same, with each tool's documented opt-out switches | as above | `index_bench.py quiet` |
| call-graph accuracy | each tool's `calls` edges against a SCIP index made by the language's own indexer | `truth.py`, `extract.py`, `score.py` |
| front end ↔ back end links | edges between `.ts` and `.py` files, and route / HTTP relations | `xlang.py` |
| "who calls X?" | each tool's own callers command, 5 targets on each held-out repository | `query_bench.py` |

### Ground truth for accuracy

The truth is a SCIP index made by the language's own compiler-backed indexer, never by graphlore:

| language | indexer | notes |
|---|---|---|
| Python | scip-python | marshmallow needs `pyrightconfig.json` with `extraPaths: ["src"]`, or its `src/` imports stay unresolved |
| TypeScript | scip-typescript | after `npm install` in the repository |
| Go | scip-go | |
| Rust | `rust-analyzer scip` | |
| Java | scip-java 0.12.3 from Maven Central | gson: `-pl gson -am`, with `failOnWarning` off in the truth copy only (its `-Werror` fails under the indexer's compiler plugin) |

A truth edge is (caller file, callee definition): a SCIP reference to a project callable followed by `(` (or a generic argument list), not an import or a definition. Constructors are left out by descriptor (`__init__`, `constructor`, `<init>`), because tools disagree on whether `new C()` calls `C` or its constructor. In TypeScript, `const f = (…) => …` and `const f = function …` count as callables, since SCIP does not mark them so.

A tool's edge is judged only when the truth can judge it: both files are in the index, and its callee names a callable defined in that file (the one definition of that name, or the nearest within ±10 lines when there are several). Every other edge is counted as `unjudged`, never as wrong. code-review-graph also writes calls whose target is a bare name it could not resolve; those are scored on a separate line (`+ name-only targets`), each name matched to every definition of it.

## Results

### Indexing (15 repositories)

Every tool indexed all 15 repositories with exit code 0.

| tool | median wall time | slowest | total | peak RSS, median / max |
|---|--:|--:|--:|--:|
| graphlore | 0.49 s | 2.5 s | 12 s | 64 / 154 MB |
| code-review-graph | 1.63 s | 5.2 s | 31 s | 48 / 85 MB |
| codebase-memory-mcp | 1.82 s | 3.1 s | 29 s | see below |
| CodeGraph | 1.95 s | 4.1 s | 33 s | 263 / 461 MB |
| Graphify | 2.49 s | 4.9 s | 37 s | 89 / 158 MB |
| GitNexus | 10.87 s | 29.6 s | 197 s | 696 / 1054 MB |
| repowise | 17.14 s | 49.6 s | 334 s | 253 / 416 MB |

codebase-memory-mcp hands the work to a background process that `getrusage` of the command does not see (it reads a constant 39 MB). Sampled as a process tree, its peak is 140–203 MB on httpx, got, ripgrep and gson ([`results/index-cbm-daemon.json`](../benchmarks/competitors/results/index-cbm-daemon.json)).

Peak memory of the whole process tree, on the two largest repositories ([`results/index-tree.json`](../benchmarks/competitors/results/index-tree.json)):

| tool | ripgrep | gson |
|---|--:|--:|
| graphlore | 152 MB | 147 MB |
| codebase-memory-mcp | 233 MB | 239 MB |
| code-review-graph | 224 MB | 207 MB |
| Graphify | 304 MB | 293 MB |
| CodeGraph | 493 MB | 526 MB |
| repowise | 701 MB | 800 MB |
| GitNexus | 1177 MB | 1271 MB |

A tree sum overstates a tool that runs several processes sharing memory, so the numbers compare orders of magnitude, not megabytes.

### With no network

All seven tools built a graph of httpx, got, cobra, ripgrep, gson and fastapi-template inside a network namespace with no route out ([`results/index-offline-rc.json`](../benchmarks/competitors/results/index-offline-rc.json)).

What each tried to reach on httpx, cobra and fastapi-template, by default ([`results/index-offline.json`](../benchmarks/competitors/results/index-offline.json)):

| tool | connection attempts | what it is |
|---|---|---|
| graphlore | none | |
| Graphify | none | |
| code-review-graph | none | |
| codebase-memory-mcp | none | |
| CodeGraph | DNS lookup of `telemetry.getcodegraph.com` | usage telemetry, on by default |
| GitNexus | `extension.ladybugdb.com:443` | downloads a database extension; offline, the build takes 23–29 s instead of about 10 s |
| repowise | `api.repowise.dev:443`, `api.anthropic.com:443` | during `init --no-prose`, with no API key set (every ANTHROPIC / OPENAI / GEMINI variable removed) |

With their opt-out switches, CodeGraph (`CODEGRAPH_TELEMETRY=0`), GitNexus (`GITNEXUS_LBUG_EXTENSION_INSTALL=load-only`) and repowise (`REPOWISE_OFFLINE=1`, `REPOWISE_TELEMETRY_DISABLED=1`, `DO_NOT_TRACK=1`) made no attempt on cobra ([`results/index-quiet.json`](../benchmarks/competitors/results/index-quiet.json)). repowise's `context` query also reaches `api.repowise.dev`.

### Call-graph accuracy (F1 against SCIP)

The best F1 per repository is in bold. Precision, recall and their cross-file variants per tool are in [`results/accuracy.json`](../benchmarks/competitors/results/accuracy.json); `python benchmarks/competitors/score.py` prints them.

| repo | set | truth edges | graphlore | codebase-memory-mcp | GitNexus | CodeGraph | code-review-graph | Graphify | repowise |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|
| httpx | corpus | 419 | **0.955** | 0.722 | 0.729 | 0.921 | 0.617 | 0.604 | 0.802 |
| got | corpus | 575 | **0.894** | 0.817 | 0.802 | 0.857 | 0.854 | 0.690 | 0.825 |
| cobra | corpus | 519 | **0.998** | 0.955 | 0.947 | 0.994 | 0.636 | 0.937 | 0.990 |
| ripgrep | corpus | 2037 | **0.942** | 0.741 | 0.658 | 0.745 | 0.633 | 0.539 | 0.777 |
| gson | corpus | 1901 | **0.987** | 0.612 | 0.816 | 0.866 | 0.783 | 0.895 | 0.957 |
| marshmallow | held-out | 166 | **0.963** | 0.940 | 0.880 | **0.963** | 0.727 | 0.722 | 0.871 |
| tomlkit | held-out | 356 | **0.904** | 0.830 | 0.778 | 0.870 | 0.758 | 0.717 | 0.802 |
| ky | held-out | 129 | **0.873** | 0.868 | 0.858 | **0.873** | **0.873** | 0.868 | **0.873** |
| zustand | held-out | 71 | 0.790 | **0.964** | 0.790 | 0.931 | 0.790 | 0.595 | 0.957 |
| viper | held-out | 236 | **0.977** | 0.956 | 0.838 | 0.937 | 0.495 | 0.833 | 0.969 |
| urfave-cli | held-out | 595 | **0.927** | 0.912 | 0.788 | 0.831 | 0.327 | 0.830 | 0.910 |
| fd | held-out | 221 | 0.979 | 0.873 | 0.824 | **0.980** | 0.789 | 0.786 | 0.885 |

On the held-out set graphlore leads or ties on 5 of 7. It is second on fd by 0.001 and behind on zustand. There, `export const createStore = ((createState) => …) as CreateStore` (a parenthesized arrow function under a type cast) is recorded as a constant, not a function. Its imports resolve, but the calls to it are not written as call edges (cross-file recall 0.29). That is a gap in graphlore's engine, not in the truth.

code-review-graph with its name-only targets added reaches recall 0.94–1.00 at a much lower precision (0.33–0.91).

### Front end ↔ back end

[`results/xlang.json`](../benchmarks/competitors/results/xlang.json) counts the edges between `.ts`/`.tsx` and `.py` files in each tool's graph.

- **fastapi-template** (corpus): only graphlore links the two. It writes 23 `http_calls` edges, each from a generated client function to the FastAPI handler of its route (`.loginAccessToken()` → `POST /api/v1/login/access-token` in `login.py`). codebase-memory-mcp records 23 handled routes, but their paths lack the router prefix, and some are wrong (`read_item` as `/{user_id}` where the code says `/{id}`). Of its 55 HTTP call edges, 2 start in TypeScript, and neither reaches a handler. GitNexus records route handlers (46 `HANDLES_ROUTE`), and repowise 23 routes in its `http_routes` table (not as graph edges), both on the server side only.
- **nextjs-fastapi-template** (held-out): graphlore links three client calls to their handlers (`readItem` → `GET /items` → `read_item`, and the `POST` and `DELETE` ones). It leaves the fastapi-users authentication routes unlinked, which is right, since a library defines them. GitNexus and codebase-memory-mcp record the 6 server routes. No other tool links any client call.
- **flask-vue-crud** (held-out, Vue): no tool links client to server. graphlore records the Flask handlers (5 routes) but does not read `.vue` files at all; the others parse them (39–111 edges touching a `.vue` file).

### "Who calls X?"

Five targets on each held-out repository (35 in all): names defined once, called from at least two files, longer than three characters, picked with a fixed seed. Each tool was asked with its own command:

| tool | command |
|---|---|
| graphlore | `graphlore_neighbors` |
| codebase-memory-mcp | `trace_path`, inbound, depth 1 |
| GitNexus | `gitnexus context` |
| CodeGraph | `codegraph callers` |
| code-review-graph | `code-review-graph query callers_of` |
| Graphify | `graphify explain` |
| repowise | `repowise context --include callers` |

A caller counts as named when its enclosing function appears in the reply. The enclosing function is the nearest SCIP callable definition above the call, or the caller's file for a module-level call. Reply size is estimated as characters / 4.

| tool | median reply (≈tokens) | all 35 replies | callers named, mean per target | targets with every caller named | with none |
|---|--:|--:|--:|--:|--:|
| graphlore | 78 | 5,922 | 86% | 23 | 1 |
| CodeGraph | 88 | 4,912 | 89% | 25 | 0 |
| codebase-memory-mcp | 92 | 3,358 | 36% | 3 | 10 |
| Graphify | 138 | 6,020 | 72% | 15 | 2 |
| GitNexus | 319 | 18,064 | 66% | 14 | 4 |
| repowise | 802 | 37,079 | 82% | 19 | 2 |
| code-review-graph | 975 | 83,810 | 77% | 18 | 2 |

codebase-memory-mcp's `trace_path` answered "0 callers" for 8 targets whose calls its graph does hold (its call-graph F1 is 0.83–0.96 on these repositories). The low score is that lookup by bare name, not its index.

## Since this measurement

The tables above are graphlore-engine 0.5.83, as published. The two gaps they show were closed in `engine/` the same day, for graphlore-engine 0.5.84, which is not yet published (CHANGELOG, `[Unreleased]`; [engine rules, section 62](engine-rules.md#s62)). The same harness on a build of `engine/` gives:

- **zustand:** F1 0.790 → **0.964**, cross-file recall 0.29 → 1.00 (precision 0.985, recall 0.944). A function under parentheses and `as T` is now the function it holds. The other eleven repositories score exactly as in the table.
- **flask-vue-crud:** `.vue` files are read as their `<script>` (34 edges touch them), and the five requests of its two components reach their Flask handlers (`.getBooks()` → `GET /books`, `.removeBook()` → `DELETE /books/<book_id>`, …). Two changes made that: the components are read, and a URL held in a local `const` (`const path = 'http://localhost:5001/books'; axios.get(path)`) is followed. The template's own expressions (`@click="…"`) are still not read.
- fastapi-template and nextjs-fastapi-template link as before (23 and 3).

The "who calls X?" run was not repeated.
