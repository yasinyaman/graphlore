# graphlore on 14 languages: every tool, on real repositories

[`benchmark.md`](benchmark.md) measures one tool, `graphlore_locate`, on six
HTTP-client libraries. This is the other half: **all 33 tools, the resources
and the prompts**, run on 45 real repositories in 14 languages, on the graphs
graphlore's [native engine](native-engine.md) builds, to find what breaks,
what answers wrongly and what stays silent.

Back to the [README](../README.md) · [Benchmark](benchmark.md) ·
[Tool reference](tools.md) · [Concepts](concepts.md)

Measured 2026-12-08 with graphlore 0.10.1 and what follows it (the
changelog's `[Unreleased]`), graphlore-engine 0.5.84 built from the same
commit, tree-sitter-language-pack 1.25.2 and Python 3.13.18, with the search
a default install has (the built-in index, no `[embed]` extra).
Results:
[`benchmarks/results-polyglot.json`](../benchmarks/results-polyglot.json).
The tool matrix is the same, cell for cell, as the first run on the native
engine's graphs (2026-12-04, graphlore 0.9.0, engine 0.5.82) and as the run
with the published engine 0.5.83; what changed since the first run is said
where it applies.

## In short

- **No tool crashes and none answers with an error** on any of the 45
  repositories: 1,430 tool results with something in them, 55 valid
  and empty (`routes` on a library, `layers` on a project with no layers to
  break, `impact` on a node nothing depends on).
- **Every definition fetched has its own span** (3,701 of 3,701, up to 60
  per language and repository), every skeleton header carries its symbol's
  name (19,499 symbols), and freshness and diff tell a comment from a
  rename in every language.
- **35 findings are left** (a finding is one problem in one repository,
  tool and language), 32 of them the note that a graph has nodes with no
  edge. The others are [listed below](#findings): four test objects listed
  as unreferenced code and two mistakes of the audit itself. A reply over the
  size limit, a library of test helpers no rule named as test code and two
  slow builds of the first run are gone.
- Package APIs are read in all fourteen languages; routes in eleven in the
  first run, covering the common frameworks of each, with `graphlore_routes` saying
  so where it read none (Scala, Swift, C, C++). Since 0.10.0 those four are
  read too (cask and http4s, Vapor, CivetWeb, Ulfius, Mongoose and libonion,
  cpp-httplib, Crow and Drogon): routes in all fourteen.
- Five large codebases (pandas, webpack, vscode, roslyn and elasticsearch)
  are [a third set](#the-third-set-five-large-codebases): every tool answers
  on all five, and what they found is fixed or listed.
- What is not done is [at the end](#what-is-still-missing).

## What was run

`benchmarks/polyglot.py` needs no ground truth per repository. Every check is
one of three kinds:

1. **An invariant the tools promise**: `as_json=True` parses on every path,
   hostile arguments included (`limit=-1`, `hops=0`, `../../etc/passwd`); a
   result that reports `truncated` carries a count and a `hint`; a reported
   `file:line` exists; a miss answers `code: "not_found"` with a suggestion;
   nothing is written to stdout; the read-only tools leave `graph.json` and the
   working tree untouched; no reply with default-sized arguments is over
   35,000 characters (what Claude Code, Codex and Gemini CLI keep).
2. **Agreement between two tools**: `neighbors` against the edges, `subgraph`
   against `neighbors`, `fetch`'s code against the file slice it names, the
   skeleton header against the symbol's name, `impact`'s counts against its
   rows, a layer rule against the import edges that break it.
3. **A crude per-language oracle** — a regex that knows what a test, an import
   or a route looks like in that language — which turns a silently empty answer
   into a finding.

Everything that writes runs on a throwaway copy: a comment and a rename are
applied to one file per language and `graphlore_freshness` / `graphlore_diff`
must call the first cosmetic and the second structural; a file is deleted and
`graphlore_prune` must remove its nodes and leave no dangling edge;
`graphlore_build`, `graphlore_set_labels` and `graphlore_label_communities` are
run there too. The protocol surface (structured results, `isError`, resources,
prompts) is driven over an in-memory MCP session.

```bash
python benchmarks/polyglot.py --setup --root /tmp/polyglot      # fetch the pinned commits, build the graphs
python benchmarks/polyglot.py --root /tmp/polyglot --json out.json --baseline benchmarks/results-polyglot.json
```

The graphs are the native engine's, built into `graphlore-native/` in each
clone (a graph another version of the engine built is rebuilt; `--rebuild`
builds them all again). Nothing else is needed: no other extractor, no API
key, no network once the commits are fetched.

The first 31 repositories are the ones the span rules, the import checker and
the engine were corrected against: twenty picked to give every extractor a
positive case (a FastAPI, an Express, a NestJS, a gin, a chi and a Spring
application) and every language its usual test layout (`src/test/java`,
`jvmTest`, `Foo.Tests/`, `spec/`, Rust's inline `#[cfg(test)]`), and eleven
applications chosen for their routes, most of them implementations of the
[RealWorld](https://github.com/gothinkster/realworld) API, which has 19
endpoints.

| Language | Repository | Commit | Nodes | Edges | Definitions |
|---|---|---|--:|--:|--:|
| Python | [encode/httpx](https://github.com/encode/httpx) | `b5addb64f0` | 2,149 | 8,636 | 1,280 |
| Python + TSX | [fastapi/full-stack-fastapi-template](https://github.com/fastapi/full-stack-fastapi-template) | `aabb901269` | 1,424 | 4,923 | 777 |
| JavaScript | [expressjs/express](https://github.com/expressjs/express) | `43fca52d28` | 1,091 | 2,304 | 343 |
| JavaScript | [madhums/node-express-mongoose-demo](https://github.com/madhums/node-express-mongoose-demo) | `8a134ab5de` | 822 | 1,404 | 662 |
| TypeScript | [sindresorhus/got](https://github.com/sindresorhus/got) | `6b5aafc1cd` | 3,025 | 8,269 | 1,785 |
| TypeScript | [lujakob/nestjs-realworld-example-app](https://github.com/lujakob/nestjs-realworld-example-app) | `c1c2cc4e44` | 518 | 1,448 | 247 |
| Go | [go-resty/resty](https://github.com/go-resty/resty) | `716987e2b6` | 2,158 | 12,620 | 1,378 |
| Go | [go-chi/chi](https://github.com/go-chi/chi) | `c64ed7d663` | 1,210 | 4,378 | 526 |
| Go | [gin-gonic/examples](https://github.com/gin-gonic/examples) | `2661f002ee` | 861 | 1,789 | 419 |
| Java | [square/retrofit](https://github.com/square/retrofit) | `7b6300dda7` | 8,164 | 29,967 | 6,384 |
| Java | [spring-projects/spring-petclinic](https://github.com/spring-projects/spring-petclinic) | `500158f732` | 645 | 1,954 | 248 |
| Kotlin | [square/kotlinpoet](https://github.com/square/kotlinpoet) | `5a120729f7` | 4,043 | 21,230 | 2,426 |
| Scala | [com-lihaoyi/requests-scala](https://github.com/com-lihaoyi/requests-scala) | `e3619c19ef` | 318 | 633 | 161 |
| C# | [restsharp/RestSharp](https://github.com/restsharp/RestSharp) | `466e5f8782` | 4,080 | 13,591 | 1,827 |
| Rust | [algesten/ureq](https://github.com/algesten/ureq) | `51bb001154` | 1,838 | 6,784 | 1,209 |
| Swift | [Alamofire/Alamofire](https://github.com/Alamofire/Alamofire) | `dea4bab917` | 6,034 | 24,023 | 3,972 |
| C | [redis/hiredis](https://github.com/redis/hiredis) | `5bb7f030f6` | 1,589 | 6,759 | 1,067 |
| C++ | [libcpr/cpr](https://github.com/libcpr/cpr) | `34e18e3f70` | 3,039 | 17,744 | 2,304 |
| Ruby | [lostisland/faraday](https://github.com/lostisland/faraday) | `565a149d40` | 1,420 | 3,006 | 930 |
| PHP | [guzzle/guzzle](https://github.com/guzzle/guzzle) | `f8aca40edf` | 4,430 | 18,696 | 3,291 |
| Kotlin | [gothinkster/kotlin-spring-realworld-example-app](https://github.com/gothinkster/kotlin-spring-realworld-example-app) | `848c29e3ab` | 395 | 1,014 | 121 |
| Kotlin | [Rudge/kotlin-ktor-realworld-example-app](https://github.com/Rudge/kotlin-ktor-realworld-example-app) | `b9e9dec0ec` | 392 | 1,085 | 133 |
| Java | [diegocamara/realworld-api-quarkus](https://github.com/diegocamara/realworld-api-quarkus) | `d4fe769be9` | 1,257 | 4,661 | 587 |
| C# | [gothinkster/aspnetcore-realworld-example-app](https://github.com/gothinkster/aspnetcore-realworld-example-app) | `6fe67a5389` | 734 | 2,916 | 357 |
| C# | [davidfowl/TodoApi](https://github.com/davidfowl/TodoApi) | `307a1eadbb` | 3,179 | 9,433 | 2,091 |
| Rust | [launchbadge/realworld-axum-sqlx](https://github.com/launchbadge/realworld-axum-sqlx) | `f1b2565477` | 254 | 685 | 84 |
| Rust | [fairingrey/actix-realworld-example-app](https://github.com/fairingrey/actix-realworld-example-app) | `8348aedd51` | 438 | 1,290 | 178 |
| Ruby | [sklise/sinatra-warden-example](https://github.com/sklise/sinatra-warden-example) | `f38454974f` | 33 | 36 | 5 |
| Ruby | [gothinkster/rails-realworld-example-app](https://github.com/gothinkster/rails-realworld-example-app) | `a2ae4fff78` | 186 | 211 | 83 |
| PHP | [alexeymezenin/laravel-realworld-example-app](https://github.com/alexeymezenin/laravel-realworld-example-app) | `1f482bfe92` | 375 | 636 | 162 |
| PHP | [symfony/demo](https://github.com/symfony/demo) | `f42980c690` | 539 | 1,110 | 270 |

The second set (`--set 2`; `--set 1` is the first) says what holds elsewhere:
one more repository per language, none of them an HTTP client or a web
application, at commits pinned on 2026-11-20.

| Language | Repository | Commit | Nodes | Edges | Definitions |
|---|---|---|--:|--:|--:|
| Python | [pallets/click](https://github.com/pallets/click) | `08b803cf32` | 3,212 | 11,767 | 2,116 |
| JavaScript | [tj/commander.js](https://github.com/tj/commander.js) | `a5a7dc084d` | 1,381 | 4,488 | 600 |
| TypeScript | [colinhacks/zod](https://github.com/colinhacks/zod) | `e32e08836e` | 8,500 | 24,586 | 5,317 |
| Go | [spf13/cobra](https://github.com/spf13/cobra) | `adbc881390` | 1,054 | 4,819 | 621 |
| Java | [google/gson](https://github.com/google/gson) | `e5f02ab6c2` | 6,654 | 33,082 | 4,720 |
| Kotlin | [ajalt/clikt](https://github.com/ajalt/clikt) | `2abee8970c` | 3,516 | 12,298 | 1,886 |
| Scala | [scopt/scopt](https://github.com/scopt/scopt) | `270222e9ba` | 717 | 1,882 | 472 |
| C# | [commandlineparser/commandline](https://github.com/commandlineparser/commandline) | `1e3607b97a` | 2,350 | 10,638 | 1,270 |
| Rust | [BurntSushi/ripgrep](https://github.com/BurntSushi/ripgrep) | `48242a714b` | 4,797 | 17,756 | 3,400 |
| Swift | [apple/swift-argument-parser](https://github.com/apple/swift-argument-parser) | `d7b6cebecb` | 4,739 | 12,568 | 2,104 |
| C | [DaveGamble/cJSON](https://github.com/DaveGamble/cJSON) | `6d9f2443ab` | 3,135 | 8,282 | 2,309 |
| C++ | [google/leveldb](https://github.com/google/leveldb) | `29465588d3` | 3,715 | 17,737 | 2,609 |
| Ruby | [rails/thor](https://github.com/rails/thor) | `cb11e8e87b` | 968 | 2,177 | 696 |
| PHP | [Seldaek/monolog](https://github.com/Seldaek/monolog) | `6d4cf3a119` | 2,814 | 9,687 | 1,929 |

104,192 nodes, 385,002 edges and 65,356 definitions in all.

## What works in each language

A definition "has its own span" when the span picked for its graph node starts
on the node's line and carries its name; up to 60 definitions per language and
repository were fetched. A skeleton symbol counts when its header shows its
name.

| Language | Own span | Skeleton symbols, all with their name | Freshness / diff |
|---|--:|--:|---|
| Python | 194 / 194 (100%) | 1,099 | correct (3 files edited) |
| JavaScript | 503 / 503 (100%) | 1,599 | correct (13 files edited) |
| TypeScript | 302 / 302 (100%) | 2,837 | correct (6 files edited) |
| TSX | 125 / 125 (100%) | 103 | correct (3 files edited) |
| Go | 240 / 240 (100%) | 1,090 | correct (4 files edited) |
| Java | 266 / 266 (100%) | 1,619 | correct (4 files edited) |
| Kotlin | 302 / 302 (100%) | 1,228 | correct (7 files edited) |
| Scala | 120 / 120 (100%) | 384 | correct (2 files edited) |
| C# | 240 / 240 (100%) | 561 | correct (4 files edited) |
| Rust | 240 / 240 (100%) | 1,945 | correct (4 files edited) |
| Swift | 120 / 120 (100%) | 1,087 | correct (2 files edited) |
| C | 137 / 137 (100%) | 975 | correct (2 files edited) |
| C++ | 125 / 125 (100%) | 936 | correct (3 files edited) |
| C / C++ headers | 300 / 300 (100%) | 2,010 | correct (4 files edited) |
| Ruby | 247 / 247 (100%) | 324 | correct (5 files edited) |
| PHP | 240 / 240 (100%) | 1,702 | correct (4 files edited) |

"Correct" means a trailing comment was reported as a cosmetic change and a
renamed definition as a structural one, by both `graphlore_freshness` (working
tree) and `graphlore_diff` (two commits).

What the import-reading tools (`cycles`, `layers`, `surprises`) and the
extractors make of each language. The engine resolves an import by path when
it reads the statement and records when it runs; "packages found" is the files
`graphlore_package_apis` finds an external package in, of the language's
source files:

| Language | Import edges | When they run | `package_apis`: packages found in | `routes` |
|---|--:|---|---|---|
| Python | 944 | 880 module-level, 34 type-checking, 30 deferred | 175 of 196 files | read |
| JavaScript | 578 | 578 module-level | 340 of 441 files | read |
| TypeScript | 2,401 | 1,733 module-level, 668 type-checking | 454 of 655 files | read |
| TSX | 646 | 632 module-level, 14 type-checking | 94 of 106 files | read |
| Go | 697 | 697 module-level | 222 of 225 files | read |
| Java | 2,236 | 2,236 module-level | 730 of 799 files | read |
| Kotlin | 1,325 | 1,325 module-level | 317 of 369 files | read |
| Scala | 8 | 8 module-level | 32 of 43 files | read |
| C# | 611 | 611 module-level | 421 of 593 files | read |
| Rust | 944 | 919 module-level, 25 deferred | 158 of 190 files | read |
| Swift | 445 | 445 module-level | 210 of 272 files | read |
| C | 250 | 250 module-level | 76 of 102 files | read |
| C++ | 612 | 612 module-level | 114 of 151 files | read |
| C / C++ headers | 276 | 276 module-level | 119 of 166 files | read |
| Ruby | 103 | 102 module-level, 1 deferred | 96 of 230 files | read |
| PHP | 952 | 948 module-level, 4 deferred | 440 of 511 files | read |

(Scala, Swift, C and C++ files are read for routes since 0.10.0; the run
before this one counted them in `not_read`.)

Routes, on the applications picked for them. "Idiom hits" is the oracle's count
of route registrations in non-test source — a regex, which counts a Rails
`resources` line once although it declares several routes, and knows neither
Ktor's slash-less patterns, JAX-RS nor actix builders (0 there); "rows" is what
`graphlore_routes` returns, the route nodes of the graph, each with its full
path (a prefix applied in another file included) and its handler:

| Repository | Framework | Idiom hits | Rows | Found as |
|---|---|--:|--:|---|
| fastapi-template | FastAPI | 23 | 23 | fastapi 23 |
| express | Express (its own examples) | 61 | 53 | express 53 |
| express-mongoose-demo | Express | 26 | 26 | express 26 |
| nestjs-realworld | NestJS | 21 | 21 | nestjs 21 |
| chi | chi | 60 | 58 | chi 58 |
| gin-examples | gin | 65 | 73 | gin 73 |
| spring-petclinic | Spring | 19 | 17 | spring 17 |
| kotlin-spring-realworld | Spring (Kotlin) | 19 | 19 | spring 19 |
| ktor-realworld | Ktor | 0 | 19 | ktor 19 |
| quarkus-realworld | JAX-RS | 0 | 19 | jax-rs 19 |
| aspnetcore-realworld | ASP.NET Core controllers | 19 | 19 | aspnet 19 |
| todoapi | ASP.NET Core minimal APIs | 11 | 12 | aspnet 12 |
| axum-realworld | axum | 12 | 19 | axum 19 |
| actix-realworld | actix-web | 0 | 20 | actix-web 20 |
| sinatra-warden | Sinatra | 6 | 6 | sinatra 6 |
| rails-realworld | Rails | 8 | 19 | rails 19 |
| laravel-realworld | Laravel | 20 | 20 | laravel 20 |
| symfony-demo | Symfony | 18 | 18 | symfony 18 |

Rows are of production code: routes a test registers on a throwaway server are
left out unless `scope="+tests"`. The nine RealWorld implementations list 19
to 21 rows for the API's 19 endpoints.

Test files, as `graphlore_tests_for` and the production-before-tests ordering
see them. A file "holds tests" when it contains the language's test marker
(`@Test`, `[Fact]`, `#[test]`, `func Test…`, `RSpec.describe`, `import XCTest`…):

| Language | Files that hold tests | Recognised as test code | Not recognised |
|---|--:|--:|--:|
| Python | 63 | 63 | 0 |
| JavaScript | 195 | 195 | 0 |
| TypeScript | 255 | 253 | 2 |
| Go | 76 | 76 | 0 |
| Java | 262 | 262 | 0 |
| Kotlin | 74 | 74 | 0 |
| Scala | 14 | 14 | 0 |
| C# | 127 | 127 | 0 |
| Rust | 76 | 76 | 0 |
| Swift | 94 | 94 | 0 |
| C++ | 36 | 36 | 0 |
| Ruby | 73 | 73 | 0 |
| PHP | 89 | 89 | 0 |

Rust's tests live in the source file, inside `#[cfg(test)] mod tests`: those
regions are test code to every tool, whatever the file's path.

## Findings

Everything the audit raised, on all 45 repositories. A count is the number of
times the check fired.

| Finding | Severity / kind | Count | Where |
|---|---|--:|---|
| `TEST-PATH-MISSED` — files that contain tests are not recognised as test files | medium / gap | 1 | zod |
| `UNREFERENCED-LISTS-A-TEST` — lists a test the runner collects as dead code | medium / bug | 5 | guzzle, scopt |
| `GRAPH-ORPHAN-NODES` — the graph the extractor built has orphan_nodes | info / upstream | 32 | 32 repositories |

21 findings are in the first set (20 of them the orphan-node note) and
14 in the second (12). Tool status over the 45 repositories × 33 tools:
1,430 ok, 55 empty, 0 errors, 0 crashes. The run takes 235 s of tool
time (197 s on 2026-12-04: the difference is the `graph.html` analysis a
build has written since 0.10.0, below).

Gone since the first run: `REPLY-TOO-LARGE` on zod's `graphlore_package_apis`,
`TEST-PATH-MISSED` on swift-argument-parser, and `SLOW` on retrofit's and
zod's builds, whose limit is now the build's own (below).

- **`REPLY-TOO-LARGE`**: `graphlore_package_apis(limit=1)` in zod's own
  repository was 47 KB. The one package it lists is `zod` itself, which 235 of
  the repository's files import by name, and the package's
  `qualified_paths` were listed whole (44 KB of the reply). Fixed since the
  run: without `package=` the reply is measured as the `package=` form is,
  and a row's lists are cut to what most files use until it fits, the row
  saying how many it left out (`qualified_paths_left_out`,
  `symbols_left_out`; `packages_cut`, `truncated` and a `hint` on the reply).
  It is 24 KB as JSON for `limit=1`, 872 of the 1,744 paths listed, and 20 KB
  at the default `limit`. And `zod` is no external package there any more: the
  `name` of a workspace's `package.json` is first-party, so the tool leaves it
  out.
- **`TEST-PATH-MISSED`**: swift-argument-parser's
  `Sources/ArgumentParserTestHelpers/`, a library of test helpers no path rule
  names; and zod's `packages/bench/memory/`, where `.describe()` is zod's own
  method and the audit's marker for a test (the audit's mistake). The first is
  fixed (0.10.0): a path part or file name ending in `TestHelpers`,
  `TestHelper`, `TestSupport`, `TestUtils` or `TestUtil` is test code, and
  the 2026-12-08 run no longer reports swift-argument-parser.
- **`UNREFERENCED-LISTS-A-TEST`**: scopt's four test objects
  (`MonadicParserSpecJVM`, `ImmutableParserSpec`, …), which the test framework
  finds by their base type (`extends verify.BasicTestSuite`). The fifth is
  the audit's mistake: guzzle's `UtilsTest.noBodyProvider()` is a static
  method nothing in the repository names, and the audit takes every method
  of a test class for a collected test.
- **`SLOW`**: a call over 5 s, or a `graphlore_build` from nothing over
  15 s. Since 0.10.0 a build also writes `graph.html`, whose analysis runs
  the whole-graph tools once (`benchmarks/viz_cost.py` times it per section):
  at 0.10.1 that made builds 2.5× the time of 2026-12-04 (153 s against 62 s
  over the 45, zod 18.8 s, ripgrep 12.2 s where the engine alone takes
  2.4 s), and ten builds crossed 5 s. Half of it was the page's package
  section reading every file's package uses one after another; the engine
  reads a file with the interpreter's lock released, so they are read several
  at once now, as `graphlore_package_apis` reads them (104 s over the 45 in
  this run; zod 10.6 s, retrofit 7.6 s, ripgrep 7.2 s). What is left
  warms the per-file caches the tools read next, and a build from nothing
  scales with the repository, so the build is held to 15 s and the tools an
  agent asks to 5 s (`SLOW_MS_FOR` in the script).
- **`GRAPH-ORPHAN-NODES`** is a note, not a defect: a definition nothing uses
  and that uses nothing has no edge.

## What the audit found, and is fixed

The audit was first run in November 2026 and found problems in most tools.
Each was fixed with a regression test in `tests/test_tools.py`, the case cut
down to a few lines, and the [changelog](../CHANGELOG.md) has them one by one.
By kind:

- **Spans.** Kotlin had none: its grammar names a declaration through an
  identifier child, not a `name` field. A type merely written in a signature
  was taken for a definition and, being the innermost span on its line, won
  (TypeScript `React.ComponentProps`, Rust `io::Result`, Swift type
  annotations, every PHP `$parameter`). A `.h` file was always parsed as C
  (cpr's headers are C++). C# and Java `record`s, Swift `protocol`s, `init`
  and `deinit`, and a JS function assigned to a member (`res.send = function
  () {…}`, how all of express is written) had no span. A skeleton header
  stopped at `@Override`, `[Fact]` or `static int`, before the name. Of
  several spans that start on one line (`enum Color { RED, GREEN }`) the
  wrong one was taken, and a closure took the name of the function around
  it. Names scoped with `::` (Ruby, C++, PHP) fell through to the substring
  match.
- **Imports.** C, C++ and Objective-C `#include`s were `unclassified`;
  `.mts` / `.cts`, `.swift`, `.kts` and `.hxx` were missing from one or
  another of the extension tables.
- **Tests and dead code.** Gradle source sets (`jvmTest`, `androidTest`),
  .NET test projects (`Foo.Tests/`), `FooTests.java`, `foo_spec.rb` and
  `*_tests.cpp` were production code to `graphlore_tests_for`.
  `graphlore_unreferenced` listed tests their runner collects (Go
  `Benchmark…`, googletest `TEST`, xUnit classes, `@Test`, `[Fact]` and
  `#[test]` functions) and what no caller can name (closures, operators,
  constructors, Ruby's `success?` and `body=`).
- **Conventions and replies.** Fifteen tools cut a list with `truncated` and
  a count but without the `hint` on how to get the rest.
  `graphlore_package_apis` and `graphlore_routes` answered a language they
  do not read like a project with nothing to find (they count those files in
  `not_read`). A negative `limit` was used as a slice end.
  `graphlore_communities` listed every member of every community.
  `graphlore_neighbors` listed a self-loop twice, and
  `graphlore_locate(top_k=0)` raised.

Later rounds closed what the first report left open: package APIs in all
fourteen languages (the project's own packages recognised per language:
declared packages and namespaces, crates, gems, Swift targets, header
directories); routes in Kotlin (Spring, Ktor), Java JAX-RS, C# (ASP.NET Core
controllers and minimal APIs), Rust (axum, actix-web), Ruby (Rails, Sinatra)
and PHP (Laravel, Symfony) beside Python, JS/TS, Go and Java Spring; `scope`
on `routes`, `package_apis`, `layers` and `tests_for`; Rust `#[cfg(test)]`
modules and functions and `#[test]` functions as test regions of a source
file; spans for JS functions wrapped in one call, anonymous Java and Kotlin
classes and Ruby `X = Struct.new(…) do`; and, from the second set, a skeleton
header that looks forty lines below a definition's first line for its name
(commandline: a test method under twenty `[InlineData(…)]` lines).

What the audit found in the native engine itself — its spans, its namespaces,
its macros — is in
[native-engine.md](native-engine.md#the-polyglot-audit-on-native-graphs).

## The third set: five large codebases

The 45 repositories are small to medium. The third set
(`benchmarks/polyglot.py --set 3`) is one large, popular codebase for each
of the five most used languages, none a framework: pandas (Python), webpack
(JavaScript), vscode (TypeScript), elasticsearch (Java) and roslyn (C#),
each pinned to a commit. Measured 2026-12-10 on a 4-core machine with
15 GB of memory, graphlore 0.11.0 and what follows it, graphlore-engine
0.5.85 built from the same commit: the first run, then again with what it
found fixed (below); elasticsearch on 2026-12-11, once its build fitted in
the machine. Results of the second:
[`benchmarks/results-polyglot-set3.json`](../benchmarks/results-polyglot-set3.json).

| Repository | Nodes | Edges | graph.json | Build | Tools' own time |
|---|---:|---:|---:|---:|---:|
| pandas | 52,118 | 266,946 | 105 MB | 29 s | 130 s → 133 s |
| webpack | 243,890 | 294,133 | 230 MB | 32 s | 393 s → 286 s |
| vscode | 502,705 | 2,442,009 | 1.23 GB | 233 s with one resolve worker → 251 s with three → 133 s with four | 1,288 s → 566 s |
| roslyn | 386,613 | 2,440,000 | 1.39 GB | 597 s with one → 373 s with three → 201 s with four | 1,067 s → 533 s |
| elasticsearch | 713,479 | 5,102,178 | 3.07 GB | out of memory → 196 s with four | 447 s |

**No tool fails**: every one of the 33 answers on each of the five, the
only empty answers `routes` (none serves HTTP through a framework graphlore
reads) and one sampled `impact`. vscode, roslyn and elasticsearch were
audited with `--skip-mutating`
(no second build), under a 12 GB address limit in the first run and 14 GB in
the second, and built in a process of their own first: `--rebuild` builds in
the audit's process, which keeps the build's memory after it (as the
allocator does), and the audit that follows ran out (`graphlore_build` runs
the engine in a child process, and is not affected). elasticsearch was
audited under a watch on its resident memory instead (13.3 GB); the audit's
process peaked at 12.0 GB, its 3 GB graph.json loaded in 2.7 GB.

**What the set found in the engine, fixed before the run** (engine 0.5.85,
the changelog has both): two locals naming each other
(`let a = b; let b = a;`) sent the resolver round the pair until its stack
ran out, and webpack's build died of it; and an argument that is a long
chain of one operator was read 3^n times, so roslyn's build did not finish
in an hour (18 operands: 286 s, now 59 ms).

**What it found in graphlore, fixed:**

- graph.json was read as one string: roslyn's peaked at 8.2 GB and took
  the audit's container with it. The engine now reads it a piece at a time
  (1.35 GB at the peak, 1.28 GB held).
- PageRank, betweenness and dominators run in the engine, equal to the bit:
  on vscode `god_nodes` went from 52.9 s to 11.4 s in the audit.
- The per-file caches (spans, package APIs, routes, function bodies) held
  4,096 files, so on vscode's 16,505 every tool that reads all of them
  parsed them all again. Their bound is now twice the graph's files. The
  same four tools, each called twice: unreferenced 167 / 175 s → 172 / 95 s,
  same_names 68 / 66 s → 33 / 22 s, duplication_scan 491 / 409 s →
  316 / 126 s, package_apis 110 / 108 s → 100 / 10 s, and the process holds
  no more for it (4.18 GB after three of them, with either bound).
- **Building took the memory**: vscode and roslyn built only with one
  resolve worker (four ran out). The engine's reply now gives its peak, and
  each phase's with `verbose=True`; measured with one worker and no cache
  (resident MB after each phase, vscode's resolution from
  `GRAPHLORE_TRACE_STATS=1`):

  | Phase | webpack | vscode | roslyn |
  |---|---:|---:|---:|
  | parse | 818 | 5,386 | 4,263 |
  | assemble | 1,834 | 8,224 | 9,175 |
  | resolve: its indexes | | 8,838 | 9,655 |
  | resolve: the main loop | | 10,127 | |
  | resolve: the cache's copy of every edge | | 11,094 | |
  | peak, before | 2,209 | 11,522 | over 12 GB of address space |
  | peak, after | | 10,554 | 11,911 |

  Most of it is what parsing and assembling hold (the facts, and the nodes as
  JSON values), taken in its own round (the elasticsearch bullet below). Three cheaper ones
  are made: the resolution cache is written from the resolver's results
  instead of a copy of them (967 MB of vscode's peak); the calling thread is
  a resolve worker with the indexes it built, so W workers build W − 1 sets
  more (0.6 GB each on vscode); and the engine starts no more workers than
  the memory left holds, measured on its own set and read from the system
  and the control group, with the page cache taken out. With the default
  workers it now chooses three of four on both: vscode 273 s at 11.4 GB
  (330 s with one), roslyn 340 s at 12.7 GB (504 s with one), in a container
  limited to 14.3 GB. A long expression no longer crashes a build (engine
  0.5.85's reader recursed on its own stack): 50,000 terms in one C#
  expression are read in 1.2 s.

- **elasticsearch did not build**: 12.8 GB held before resolution began.
  The engine's memory was then taken a step at a time
  ([below](#where-a-builds-memory-goes)): it builds in 196 s, four resolve
  workers peaking at 9.0 GB, and vscode and roslyn now build with four
  workers in 133 s and 201 s, at 5.5 and 5.3 GB (273 s at 11.4 GB and
  340 s at 12.7 GB with three before). The audit then ran out of memory on
  its own: it read the whole graph.json with `json.loads` to learn which
  engine built it (13 GB for 3 GB), and now reads the first 4 KB.
- **`package_apis` named every first-party package**: elasticsearch's
  5,488 made a reply asked for one row 318 KB. The list is now cut first
  when the reply does not fit (`first_party_left_out`); 21 to 29 KB.
- **Replies over the size limit** (REPLY-TOO-LARGE): `cycles` with
  `max_cycles=5` was 111 KB on vscode and 140 KB on roslyn, `skeleton` of
  roslyn's `ErrorCode` enum 61 KB, `duplication_scan` with `node_budget=0`
  44 KB, `validate`'s list of vendored files 40 KB on webpack. Each now fits
  its reply to 30,000 characters and says what it left out (`truncated`, the
  counts, a `hint`); `validate` lists up to `vendored_limit` (50) files with
  their directories. No reply of the second run is over the audit's 35 KB.
- **The `graphlore://graph` resource** read graph.json whole (1.4 GB of
  text, the CRASH of roslyn's protocol check): over 16 MiB it now answers
  `code: too_large` with the file's path and the tools to read it with, and
  a community's resource lists its members and edges up to a bound. A hook
  no longer loads a graph.json over 256 MiB when it has no index on disk.
- **Slow tools**: `surprises`, `unreferenced`, `duplication_scan` and
  `package_apis` did the same work again per call or per row. On vscode in
  the audit: unreferenced 201 s → 70 s, duplication_scan 409 s → 175 s,
  package_apis 98 s → under the 5 s limit, surprises 47 s → 27 s, impact
  84 s → 19 s; on roslyn same_names 143 s → 25 s. The tools' replies are the
  same as before, compared on webpack and vscode.
- **Test files no rule named**: roslyn's `CSharpTest2/`, `….Test.Next/`,
  `*Tests_RealWorld.cs` and `DiagnosticsTestUtilities/` (a `Test` or `Tests`
  part followed by digits, a `.Next`-style suffix or an `_Suffix`, and
  `TestUtilities`), in graphlore and in the engine's communities alike;
  vscode's 27 and webpack's 8 were the audit's own markers
  (`regex.test(…)`, zod's `.describe(…)`), now read only at the start of a
  line.
- **vscode's routes**: three Express routes registered in a class's method
  (`app.post('/mcp', …)` in `InProcHttpServer.start()`) were not read, by
  the engine or by `graphlore_routes`; they are now, and a call on `this.x`
  in a class body is still no route.

**Still open**, reported and not fixed:

- **Slow tools**, after the work below ("Slow tools: before and after"): a
  second call is under 5 s for every measured tool on vscode, and under 8 s
  on roslyn (`duplication_scan` 7.4 s: one search of the index per seed); a
  first call stays over 10 s for `impact` (11 s on vscode: the directed
  adjacency of 2.4 million edges, built in Python), `surprises` (13 s),
  `unreferenced` (16 s) and `duplication_scan` (36 s). Each is Python
  building tables of millions of entries; what is left would take the
  tables themselves into the engine, as the search index now is (below:
  `locate` in a fresh process, 47 s in round 2, builds it in 11 s).
  Warming the shared tables in a thread after the graph loads
  (`GRAPHLORE_WARM`) was weighed and not added: the work is a minute of
  Python on vscode, a thread holds the GIL while it runs, and an agent's
  first call, seconds after the server starts, would wait on it. Saving the
  search index to disk was measured and not added either
  (`docs/internals.md`).
- **Test files no path names**: roslyn's six `RoslynSdk/Samples/` files,
  tests only by their `.csproj`, and pandas'
  `pandas/util/_test_decorators.py`, a helper the library ships.
- Run-to-run noise on vscode is 20–30% per tool on this machine: of two
  audits with the same code paths, one was that much slower throughout (the
  same tools measured back to back, with either graph.json reader, agree to
  a few seconds).

### Slow tools: before and after

Each of the eight repositories in its own process, the graph loaded, each
call twice (first / second, seconds). "Before" is `c80bec4`; "round 1" the
three steps of the first round (spans and body fingerprints read from the
graph, whole-graph tables built once per graph, each edge read once);
"round 2" the second: what a call builds and no source decides kept for
the next (validate, bridges, the import cycles, unreferenced code's whole
result while no file it read has changed), a path's answers asked once per
file, and the native engine counting unreferenced code's mentions and the
search index's terms. The replies are the same in both rounds, but for
roslyn's search index after round 1 (34 C# files whose spans are now the
engine's: 63 chunks more of 200,145) and `duplication_scan` finding a
compiled `.js` copy of a `.ts` function as one group.

| Call | vscode before | round 1 | round 2 | roslyn before | round 1 | round 2 |
|---|---:|---:|---:|---:|---:|---:|
| overview | 3.6 / 1.6 | 4.8 / 1.8 | 4.9 / 1.7 | 3.8 / 1.4 | 3.7 / 1.6 | 3.5 / 1.4 |
| validate | 10.8 / 3.4 | 4.2 / 4.0 | 2.6 / 0.0 | 19.7 / 2.8 | 3.6 / 3.2 | 2.2 / 0.0 |
| neighbors | 30.7 / 0.1 | 3.5 / 0.2 | 3.7 / 0.2 | 24.7 / 0.2 | 2.8 / 0.2 | 2.9 / 0.2 |
| impact | 31.6 / 3.9 | 16.5 / 3.7 | 16.1 / 3.6 | 24.3 / 1.3 | 13.8 / 1.3 | 13.1 / 1.3 |
| tests_for | 5.8 / 1.0 | 4.7 / 0.6 | 4.6 / 0.6 | 1.9 / 0.7 | 1.1 / 0.6 | 1.1 / 0.6 |
| god_nodes | 4.8 / 2.0 | 8.3 / 2.1 | 8.7 / 2.1 | 6.9 / 1.6 | 6.5 / 1.6 | 6.9 / 1.6 |
| cycles (all) | 12.8 / 12.1 | 9.2 / 1.0 | 8.9 / 0.3 | 7.6 / 10.8 | 3.9 / 0.4 | 3.9 / 0.1 |
| bridges (file) | 4.9 / 8.9 | 2.8 / 2.8 | 2.0 / 0.7 | 4.5 / 4.5 | 2.6 / 2.8 | 1.5 / 0.3 |
| bridges (node) | 14.7 / 12.9 | 12.5 / 8.0 | 10.9 / 0.1 | 15.9 / 7.2 | 11.2 / 7.0 | 9.7 / 0.0 |
| surprises | 17.8 / 16.6 | 14.5 / 1.0 | 15.2 / 1.0 | 23.0 / 27.4 | 22.1 / 3.1 | 22.2 / 3.1 |
| same_names | 23.0 / 12.1 | 18.2 / 3.2 | 11.8 / 3.2 | 22.2 / 9.3 | 14.2 / 2.3 | 10.0 / 2.3 |
| unreferenced | 52.7 / 28.1 | 23.8 / 9.2 | 18.8 / 0.3 | 53.3 / 25.8 | 20.2 / 7.0 | 15.3 / 0.3 |
| duplication_scan | 111.6 / 20.6 | 44.9 / 12.8 | 32.9 / 6.6 | 101.4 / 26.2 | 50.4 / 17.6 | 35.5 / 7.9 |

In a fresh process, as the first call, `graphlore_locate` builds the search
index: 54 s on vscode after round 1, 47 s after round 2 (tokenizing and
counting a file's terms in the kernel took 19 s of it, 7 now).

elasticsearch (34,938 Java files, 713,479 nodes, 5.1 million edges; built
again in 188 s at 9.1 GB), first / second, after round 1 → after round 2:
overview 7.3 / 3.0 → 7.2 / 3.1, validate 6.5 / 6.2 → 4.6 / 0.0, neighbors
5.9 / 0.3 → 5.7 / 0.3, impact 30.9 / 3.0 → 31.9 / 3.2, tests_for 2.4 / 1.1
→ 2.5 / 1.3, god_nodes 13.8 / 3.5 → 15.1 / 3.4, cycles 9.0 / 9.7 → 9.9 /
0.5, bridges (file) 5.9 / 5.9 → 14.2 / 1.5, bridges (node) 14.9 / 14.1 →
16.9 / 0.1, surprises 39.5 / 1.4 → 42.3 / 1.3, same_names 17.8 / 1.8 →
18.3 / 1.9, unreferenced 46.2 / 10.7 → 29.6 / 1.1, duplication_scan 56.0 /
24.2 → 40.0 / 32.6, locate 3.4 / 3.3 → 3.6 / 3.4. The tools' process peaked
at 10.4 GB after round 1 and 10.9 GB after round 2. Its `cycles` asks when
each of its 367,033 import edges runs on every call, and builds the cycles
again only when an answer differs. Late in the sequence, with the process
near 11 GB on a 15 GB machine, a call's time swings with what else is held:
`bridges (file)` builds its graph in 4.1–4.4 s where round 1's code takes
6.4–6.5 s, side by side in one process, yet took 14.2 s here; the second
`duplication_scan` takes 12.3–18.6 s after only the review tools (8.5 GB),
12.3 s of it with the collector off.

**Round 3**, the collector: Python's cyclic garbage collector is paused
while a tool runs, then one collection runs and what the call kept is frozen
(`gc.freeze()`), so later collections stop walking the graph's millions of
objects. Measured on the same day with and without it (`GRAPHLORE_GC_PAUSE=0`),
each repository in its own process, each call three times (first / second /
third, seconds), the replies the same on all eight:

| Call | vscode without | with | roslyn without | with |
|---|---:|---:|---:|---:|
| overview | 9.2 / 3.5 / 3.0 | 7.8 / 2.8 / 2.6 | 6.3 / 2.3 / 2.3 | 6.4 / 2.2 / 2.2 |
| validate | 4.3 / 0.0 / 0.0 | 3.0 / 0.0 / 0.0 | 4.4 / 0.0 / 0.0 | 2.6 / 0.0 / 0.0 |
| neighbors | 7.3 / 0.2 / 0.2 | 5.9 / 0.2 / 0.2 | 6.5 / 0.3 / 0.3 | 4.8 / 0.2 / 0.2 |
| impact | 23.6 / 5.8 / 7.4 | 11.0 / 4.9 / 4.2 | 20.3 / 1.8 / 1.7 | 7.1 / 1.6 / 1.5 |
| tests_for | 2.6 / 1.1 / 0.7 | 2.2 / 0.7 / 0.9 | 1.6 / 1.4 / 1.3 | 1.3 / 0.8 / 0.9 |
| node_details | 7.8 / 0.0 / 0.0 | 2.4 / 0.0 / 0.0 | 5.8 / 0.0 / 0.0 | 2.4 / 0.0 / 0.0 |
| god_nodes | 8.1 / 3.4 / 3.6 | 5.9 / 3.5 / 2.9 | 10.4 / 3.0 / 3.1 | 5.4 / 3.0 / 3.1 |
| cycles (all) | 12.7 / 0.6 / 0.3 | 5.9 / 0.3 / 0.4 | 6.0 / 0.1 / 0.1 | 5.2 / 0.1 / 0.1 |
| bridges (file) | 8.5 / 1.4 / 1.2 | 2.5 / 0.9 / 0.9 | 7.9 / 0.6 / 0.7 | 2.1 / 0.4 / 0.4 |
| bridges (node) | 11.2 / 0.1 / 0.1 | 7.7 / 0.1 / 0.1 | 11.3 / 0.0 / 0.0 | 7.8 / 0.0 / 0.0 |
| surprises | 28.3 / 1.6 / 1.8 | 12.9 / 1.4 / 1.4 | 33.8 / 4.6 / 9.7 | 23.2 / 5.1 / 4.3 |
| same_names | 16.8 / 5.7 / 4.5 | 9.9 / 4.0 / 4.6 | 14.9 / 3.4 / 3.2 | 8.5 / 3.1 / 3.3 |
| unreferenced | 30.8 / 0.5 / 0.4 | 16.1 / 0.4 / 0.4 | 32.7 / 0.5 / 0.6 | 13.4 / 0.5 / 0.4 |
| duplication_scan | 53.9 / 10.0 / 9.5 | 35.9 / 7.7 / 8.0 | 48.4 / 10.2 / 20.7 | 41.3 / 9.6 / 9.8 |
| **all 16 calls** | **228.0 / 36.8 / 35.6** | **131.6 / 29.6 / 28.9** | **212.9 / 30.9 / 46.2** | **134.0 / 28.7 / 28.5** |

The full collection that came now and then without it (roslyn's third
`duplication_scan`, 20.7 s; `surprises`, 9.7 s) does not come. Over 60 mixed
calls on vscode the process held 6,394 to 6,401 MB, and its peak after a new
graph was the same with and without the pause (8,369 MB: the old graph is
held by the identity-keyed caches until they let it go, either way). On
elasticsearch the first calls took 243 s in all (302 without), the second
42 s (43), the third 41 s (62: `duplication_scan` 35.8 s without), at the
same peak of 10.9 GB; `overview`, `neighbors` and `node_details` were 2 to
4 s slower there, the first collection walking the whole graph once.

`duplication_scan` then keeps its identical-body groups and each
definition's size per scope while no file of the scope's definitions has
changed: its second call is 4.0 s on vscode (7.7), 7.4 s on roslyn (9.6)
and 10 s on elasticsearch (15 to 17), where what is left is one search of
the index per seed.

**Round 4**, the search index in the engine: the index's term statistics
(postings, each chunk's terms, lengths, the graph overlay) are held by the
engine's `SearchStore`, which reads, cuts and counts the files in parallel;
Python keeps the walk, the spans, the queries, the re-ranking and the
logarithms. Each repository in a fresh process, the graph and its edge table
loaded, the index built under the collector pause, then 30 queries (ten in
plain words, ten symbol names, ten pieces of code) and the related code of
20 seeds; "index" is the resident memory the build added:

| | build before → after (s) | index before → after (MB) | 30 queries (s) | related, 20 seeds (s) |
|---|---:|---:|---:|---:|
| vscode | 26.9 → 10.7 | 1,864 → 755 | 5.3 → 2.7 | 1.23 → 0.18 |
| roslyn | 30.5 → 10.8 | 2,142 → 1,059 | 6.4 → 3.5 | 2.31 → 0.42 |
| elasticsearch | 39.5 → 16.3 | 2,091 → 1,309 | 7.9 → 4.8 | 1.47 → 0.28 |
| zod | 0.65 → 0.23 | 57 → 51 | 0.09 → 0.05 | 0.21 → 0.03 |
| retrofit | 0.47 → 0.18 | 33 → 29 | 0.08 → 0.05 | 0.08 → 0.01 |

On all nine (httpx, express, gin-examples and guzzle too) every query, span
and related chunk answered as before, the scores to the bit and related
code's to four places. What is left of the build on elasticsearch is Python's:
each file's spans from the graph (7 s under the profiler, a table the tools
share) and the overlay's pass over 713,479 nodes. A first draft of the
engine's overlay found a key's earlier postings by a scan, and took 29 s
there; it keeps their places now (2.6 s).

In the sequence of 16 calls the replies are the same on all nine.
`duplication_scan`, which builds the index when no call before it has, now
takes 16.3 s on vscode (35.9 in round 3), 15.8 s on roslyn (41.3) and 24.8 s
on elasticsearch (61.9) as a first call, and 3.0, 3.7 and 5.9 s as a second
(7.7, 9.6 and 16.9 on the round-3 run): its searches of the index per seed
are the engine's now.

A call's first time depends on what the calls before it built (`god_nodes`
after `tests_for` builds a scope view the earlier ones did not). The six
small repositories (httpx, express, gin-examples, retrofit, guzzle, zod)
were under 2.5 s a call before and are under 1.2 s now. The cost: graph.json
grows 1.5 % on vscode and 0.8 % on roslyn, and a vscode build took 135 s
(133 s before), within run-to-run noise.

### Where a build's memory goes

Measured with one resolve worker, no cache and `GRAPHLORE_TRACE_STATS=1`
(`docs/internals.md`, "Measuring a build's memory"), MB; "heap" is what glibc
has handed out and not had back, "resident" what the process holds.
elasticsearch was taken one step at a time with `GRAPHLORE_STOP_AFTER`: to
`assemble`, then from the facts cache it left to `indexes`.

| | vscode | roslyn | elasticsearch |
|---|---:|---:|---:|
| files | 17,277 | 18,683 | 38,665 |
| the facts, serialized (the cache's bytes) | 1,019 | 863 | 1,572 |
| the facts read back from the cache, resident | 3,730 | 3,005 | 5,638 |
| after parsing: heap | 5,518 | 4,454 | 8,761 |
| … of it, the facts' vectors' spare room | 1,583 | 1,345 | 2,744 |
| after reading files again: resident | 5,744 | 7,199 | 9,118 |
| … of it, free in the reading threads' arenas | 227 | 2,744 | 357 |
| references (`RefFact`, 256 B in place) | 5.06 M, 1,237 | 4.77 M, 1,163 | 8.84 M, 2,159 |
| definitions (`Def`, 1,032 B in place) | 0.63 M, 620 | 0.38 M, 376 | 0.66 M, 648 |
| locals (`Local`, 368 B in place) | 1.31 M, 459 | 0.75 M, 262 | 1.49 M, 522 |
| argument hints (`ArgFact`, 80 B in place) | 2.69 M, 205 | 2.44 M, 186 | 4.45 M, 340 |
| assembling: heap added (nodes and containment links as JSON) | 2,501 | 1,997 | 3,747 |
| the resolver's indexes: heap added | 594 | 449 | 987 |
| its main loop: heap added | 1,350 | 1,823 | |
| its edges, given → one per (source, target, relation) | 3.18 M → 1.95 M | 3.26 M → 2.05 M | |
| peak | 10,555 | 11,816 | over 12,871 |
| once the facts are let go: resident, heap | 10,116, 3,119 | 11,423, 2,755 | |

Two things stand out. The facts take a third more than their contents: a
vector grows by doubling and is never cut back (1.3 to 2.7 GB of spare
room), and every fact carries the fields one language uses (of `RefFact`'s
18 fields, 8 to 10 are set in under 1% of references, of `Def`'s 76, 46 to
49). And glibc keeps what a thread freed in that thread's arena: on roslyn,
whose files are read again by the thousand, 2.7 GB the reading threads let go
stays resident to the end, as do 7 GB once the facts are gone. The same
builds with another allocator, nothing else changed:

| | vscode: peak, time | roslyn: peak, time |
|---|---:|---:|
| glibc | 10,561 MB, 310 s | 11,914 MB, 481 s |
| `MALLOC_ARENA_MAX=1` | 10,006 MB, 476 s | 8,923 MB, 737 s |
| jemalloc (`LD_PRELOAD`) | 9,760 MB, 284 s | 8,969 MB, 480 s |

One arena saves what jemalloc does on roslyn and costs parsing 2.7 times
its time (the threads queue on its lock). The engine now hands the free heap
back itself (`malloc_trim` where it has let go of much, and the facts a file
read again replaced on the thread that read it): with glibc, vscode peaks at
10,063 MB and roslyn at 9,098 MB, within 0.3 GB of jemalloc, which is
therefore not taken as a dependency.

The rest was taken a step at a time, each step checked to write every audit
graph byte for byte as before (one resolve worker, peak MB, and vscode's
build time):

| After | vscode | roslyn | vscode, time |
|---|---:|---:|---:|
| the measurements above (glibc) | 10,561 | 11,914 | 310 s |
| handing back free heap, the facts read again replaced in place | 10,063 | 9,098 | |
| the facts' vectors cut to their contents | 8,593 | 7,950 | |
| the resolver's locals borrowing their names | 8,393 | 7,837 | |
| containment edges typed until written | 7,439 | 7,115 | 298 s |
| the resolver's edges in one array | 7,431 | 7,144 | 280 s |
| the nodes typed until written | 6,411 | 6,287 | 251 s |
| a node's id kept once (`Arc<str>`) | 5,607 | 5,346 | 242 s |
| a use's seldom-set fields in a box | 4,919 | 4,743 | 220 s |
| a local's | 4,642 | 4,612 | 219 s |
| a definition's | 4,218 | 4,362 | 235 s |

The facts cache keeps its format and its bytes throughout. Left as they
are: the parameters' facts (`ParamFact`, 59 MB on vscode, too little for
the change), a node's index in place of its id (about 80 MB more than the
shared ids give, for a change through every edge), and interning names and
paths (a much larger change).

## What is still missing

1. **Routes in Play and Akka HTTP** (Scala) and in the Kotlin `router { }`
   DSL: no reader. (http4s, cask and Vapor are read since 0.10.0, as are the
   C and C++ frameworks named above.)
2. **Rust test helpers.** Everything inside a `#[cfg(test)]` module is test code,
   so a helper there is listed among a function's direct tests, as in the other
   languages without a naming rule.
3. **Test code no path or marker names.** A library of test helpers under
   `Sources/` (swift-argument-parser's `ArgumentParserTestHelpers`) is named
   by a rule since 0.10.0; one whose name says nothing of tests still is not.
4. **A test its framework finds by base type** is listed as unreferenced
   (scopt's `object … extends verify.BasicTestSuite`).

### About the environment the audit ran in

The audit ran with the built-in search's BM25 tier. Its dense tier
(`[embed]`) downloads a model from Hugging Face on first use;
behind a proxy that allows only `huggingface.co`, `HF_HUB_DISABLE_XET=1` falls
back to a plain download (served from `us.aws.cdn.hf.co`).
