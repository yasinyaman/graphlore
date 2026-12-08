# graphlore on 14 languages: every tool, on real repositories

[`benchmark.md`](benchmark.md) measures one tool, `graphlore_locate`, on six
HTTP-client libraries. This is the other half: **all 33 tools, the resources
and the prompts**, run on 45 real repositories in 14 languages, on the graphs
graphlore's [native engine](native-engine.md) builds, to find what breaks,
what answers wrongly and what stays silent.

Back to the [README](../README.md) · [Benchmark](benchmark.md) ·
[Tool reference](tools.md) · [Concepts](concepts.md)

Measured 2026-12-08 with graphlore 0.10.1 and the cheaper `graph.html`
analysis that follows it (the changelog's `[Unreleased]`), graphlore-engine
0.5.83 as published, tree-sitter-language-pack 1.25.0 and Python 3.13.18,
with the search a default install has (the built-in index, no `[embed]`
extra, no semble). Results:
[`benchmarks/results-polyglot.json`](../benchmarks/results-polyglot.json).
The tool matrix is the same, cell for cell, as the first run on the native
engine's graphs (2026-12-04, graphlore 0.9.0, engine 0.5.82); the span and
skeleton counts below are that run's, and what changed since is said where
it applies.

## In short

- **No tool crashes and none answers with an error** on any of the 45
  repositories: 1,430 tool results with something in them, 55 valid
  and empty (`routes` on a library, `layers` on a project with no layers to
  break, `impact` on a node nothing depends on).
- **Every definition fetched has its own span** (3,701 of 3,701, up to 60
  per language and repository), every skeleton header carries its symbol's
  name (19,498 symbols), and freshness and diff tell a comment from a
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
| Python | [encode/httpx](https://github.com/encode/httpx) | `b5addb64f0` | 2,149 | 8,504 | 1,280 |
| Python + TSX | [fastapi/full-stack-fastapi-template](https://github.com/fastapi/full-stack-fastapi-template) | `aabb901269` | 1,423 | 4,883 | 777 |
| JavaScript | [expressjs/express](https://github.com/expressjs/express) | `43fca52d28` | 1,091 | 2,304 | 343 |
| JavaScript | [madhums/node-express-mongoose-demo](https://github.com/madhums/node-express-mongoose-demo) | `8a134ab5de` | 822 | 1,395 | 662 |
| TypeScript | [sindresorhus/got](https://github.com/sindresorhus/got) | `6b5aafc1cd` | 3,026 | 8,223 | 1,785 |
| TypeScript | [lujakob/nestjs-realworld-example-app](https://github.com/lujakob/nestjs-realworld-example-app) | `c1c2cc4e44` | 518 | 1,459 | 247 |
| Go | [go-resty/resty](https://github.com/go-resty/resty) | `716987e2b6` | 2,158 | 12,620 | 1,378 |
| Go | [go-chi/chi](https://github.com/go-chi/chi) | `c64ed7d663` | 1,210 | 4,378 | 526 |
| Go | [gin-gonic/examples](https://github.com/gin-gonic/examples) | `2661f002ee` | 861 | 1,788 | 419 |
| Java | [square/retrofit](https://github.com/square/retrofit) | `7b6300dda7` | 8,112 | 29,675 | 6,383 |
| Java | [spring-projects/spring-petclinic](https://github.com/spring-projects/spring-petclinic) | `500158f732` | 645 | 1,955 | 248 |
| Kotlin | [square/kotlinpoet](https://github.com/square/kotlinpoet) | `5a120729f7` | 4,040 | 20,826 | 2,419 |
| Scala | [com-lihaoyi/requests-scala](https://github.com/com-lihaoyi/requests-scala) | `e3619c19ef` | 318 | 599 | 161 |
| C# | [restsharp/RestSharp](https://github.com/restsharp/RestSharp) | `466e5f8782` | 4,080 | 13,445 | 1,827 |
| Rust | [algesten/ureq](https://github.com/algesten/ureq) | `51bb001154` | 1,808 | 6,579 | 1,187 |
| Swift | [Alamofire/Alamofire](https://github.com/Alamofire/Alamofire) | `dea4bab917` | 6,034 | 23,308 | 3,984 |
| C | [redis/hiredis](https://github.com/redis/hiredis) | `5bb7f030f6` | 1,589 | 6,520 | 1,121 |
| C++ | [libcpr/cpr](https://github.com/libcpr/cpr) | `34e18e3f70` | 3,038 | 15,807 | 2,435 |
| Ruby | [lostisland/faraday](https://github.com/lostisland/faraday) | `565a149d40` | 1,420 | 3,006 | 930 |
| PHP | [guzzle/guzzle](https://github.com/guzzle/guzzle) | `f8aca40edf` | 4,430 | 18,696 | 3,291 |
| Kotlin | [gothinkster/kotlin-spring-realworld-example-app](https://github.com/gothinkster/kotlin-spring-realworld-example-app) | `848c29e3ab` | 395 | 991 | 121 |
| Kotlin | [Rudge/kotlin-ktor-realworld-example-app](https://github.com/Rudge/kotlin-ktor-realworld-example-app) | `b9e9dec0ec` | 391 | 1,060 | 133 |
| Java | [diegocamara/realworld-api-quarkus](https://github.com/diegocamara/realworld-api-quarkus) | `d4fe769be9` | 1,251 | 4,646 | 587 |
| C# | [gothinkster/aspnetcore-realworld-example-app](https://github.com/gothinkster/aspnetcore-realworld-example-app) | `6fe67a5389` | 734 | 2,918 | 357 |
| C# | [davidfowl/TodoApi](https://github.com/davidfowl/TodoApi) | `307a1eadbb` | 3,179 | 9,379 | 2,091 |
| Rust | [launchbadge/realworld-axum-sqlx](https://github.com/launchbadge/realworld-axum-sqlx) | `f1b2565477` | 254 | 685 | 84 |
| Rust | [fairingrey/actix-realworld-example-app](https://github.com/fairingrey/actix-realworld-example-app) | `8348aedd51` | 432 | 1,215 | 178 |
| Ruby | [sklise/sinatra-warden-example](https://github.com/sklise/sinatra-warden-example) | `f38454974f` | 33 | 36 | 5 |
| Ruby | [gothinkster/rails-realworld-example-app](https://github.com/gothinkster/rails-realworld-example-app) | `a2ae4fff78` | 186 | 211 | 83 |
| PHP | [alexeymezenin/laravel-realworld-example-app](https://github.com/alexeymezenin/laravel-realworld-example-app) | `1f482bfe92` | 375 | 636 | 162 |
| PHP | [symfony/demo](https://github.com/symfony/demo) | `f42980c690` | 539 | 1,110 | 270 |

The second set (`--set 2`; `--set 1` is the first) says what holds elsewhere:
one more repository per language, none of them an HTTP client or a web
application, at commits pinned on 2026-11-20.

| Language | Repository | Commit | Nodes | Edges | Definitions |
|---|---|---|--:|--:|--:|
| Python | [pallets/click](https://github.com/pallets/click) | `08b803cf32` | 3,218 | 11,661 | 2,116 |
| JavaScript | [tj/commander.js](https://github.com/tj/commander.js) | `a5a7dc084d` | 1,381 | 4,475 | 600 |
| TypeScript | [colinhacks/zod](https://github.com/colinhacks/zod) | `e32e08836e` | 8,492 | 28,481 | 5,317 |
| Go | [spf13/cobra](https://github.com/spf13/cobra) | `adbc881390` | 1,054 | 4,819 | 621 |
| Java | [google/gson](https://github.com/google/gson) | `e5f02ab6c2` | 6,635 | 33,141 | 4,720 |
| Kotlin | [ajalt/clikt](https://github.com/ajalt/clikt) | `2abee8970c` | 3,506 | 11,481 | 1,880 |
| Scala | [scopt/scopt](https://github.com/scopt/scopt) | `270222e9ba` | 717 | 1,795 | 472 |
| C# | [commandlineparser/commandline](https://github.com/commandlineparser/commandline) | `1e3607b97a` | 2,350 | 10,601 | 1,270 |
| Rust | [BurntSushi/ripgrep](https://github.com/BurntSushi/ripgrep) | `48242a714b` | 4,795 | 17,737 | 3,398 |
| Swift | [apple/swift-argument-parser](https://github.com/apple/swift-argument-parser) | `d7b6cebecb` | 4,740 | 11,936 | 2,131 |
| C | [DaveGamble/cJSON](https://github.com/DaveGamble/cJSON) | `6d9f2443ab` | 3,134 | 8,195 | 2,347 |
| C++ | [google/leveldb](https://github.com/google/leveldb) | `29465588d3` | 3,717 | 16,321 | 2,683 |
| Ruby | [rails/thor](https://github.com/rails/thor) | `cb11e8e87b` | 968 | 2,177 | 696 |
| PHP | [Seldaek/monolog](https://github.com/Seldaek/monolog) | `6d4cf3a119` | 2,814 | 9,687 | 1,929 |

104,062 nodes, 381,364 edges and 65,654 definitions in all.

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
| Kotlin | 302 / 302 (100%) | 1,220 | correct (7 files edited) |
| Scala | 120 / 120 (100%) | 384 | correct (2 files edited) |
| C# | 240 / 240 (100%) | 561 | correct (4 files edited) |
| Rust | 240 / 240 (100%) | 1,945 | correct (4 files edited) |
| Swift | 120 / 120 (100%) | 1,087 | correct (2 files edited) |
| C | 137 / 137 (100%) | 975 | correct (2 files edited) |
| C++ | 125 / 125 (100%) | 936 | correct (3 files edited) |
| C / C++ headers | 300 / 300 (100%) | 2,017 | correct (4 files edited) |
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
| TypeScript | 2,718 | 2,042 module-level, 676 type-checking | 454 of 655 files | read |
| TSX | 646 | 632 module-level, 14 type-checking | 94 of 106 files | read |
| Go | 697 | 697 module-level | 222 of 225 files | read |
| Java | 2,236 | 2,236 module-level | 730 of 799 files | read |
| Kotlin | 1,290 | 1,290 module-level | 317 of 369 files | read |
| Scala | 8 | 8 module-level | 32 of 43 files | not read, and says so |
| C# | 611 | 611 module-level | 421 of 593 files | read |
| Rust | 929 | 913 module-level, 16 deferred | 158 of 190 files | read |
| Swift | 446 | 446 module-level | 210 of 272 files | not read, and says so |
| C | 250 | 250 module-level | 76 of 102 files | not read, and says so |
| C++ | 612 | 612 module-level | 114 of 151 files | not read, and says so |
| C / C++ headers | 276 | 276 module-level | 119 of 166 files | not read, and says so |
| Ruby | 103 | 102 module-level, 1 deferred | 96 of 230 files | read |
| PHP | 952 | 948 module-level, 4 deferred | 440 of 511 files | read |

(The routes column is this run's. Since 0.10.0 Scala, Swift, C and C++ files
are read for routes as well and are no longer counted in `not_read`.)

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
| Swift | 94 | 92 | 2 |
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
1,430 ok, 55 empty, 0 errors, 0 crashes. The run takes 229 s of tool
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
  at once now, as `graphlore_package_apis` reads them (114 s over the 45; zod
  11.0 s, retrofit 10.2 s, of which the engine takes 6.8 s). What is left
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
(`[embed]`) and semble download a model from Hugging Face on first use;
behind a proxy that allows only `huggingface.co`, `HF_HUB_DISABLE_XET=1` falls
back to a plain download (served from `us.aws.cdn.hf.co`).
