# How graphlore works

What graphlore adds on top of the graph it reads, how it checks what it reads,
and how it keeps answers honest when the code moves.

Back to the [README](../README.md) · [Tool reference](tools.md) ·
[Configuration](configuration.md) · [Benchmark](benchmark.md)

## What graphlore adds to the graph it reads

The native engine resolves imports and calls from the source itself, including
calls through an imported module (`from pkg import mod; mod.helper()`) and the
module imports — the graph carries them, nothing is filled in at read time.

A call through an object, a callback or dynamic dispatch can stay invisible,
which is why an empty answer from `graphlore_impact`, `graphlore_neighbors`,
`graphlore_subgraph`, `graphlore_tests_for` and the other edge-reading tools
says "no edge was indexed", not "nothing calls this". graph.json is never
modified.

## A compiler's answer: SCIP indexes

A [SCIP](https://github.com/sourcegraph/scip) index records, for every name in
a repository, the symbol a compiler-grade indexer binds it to: `scip-python`,
`scip-typescript`, `scip-java`, `rust-analyzer scip`, `scip-go`, `scip-clang`,
`scip-dotnet` and others make one. When the project has one, graphlore checks
its graph against it at read time. The server installs and runs nothing for
it: the index is a local file, read with graphlore's own decoder (no
`protobuf` package), and nothing reaches the network.

`graphlore scip` (a command, not a tool: an agent cannot start an indexer)
names the indexer of each build unit it finds in the project, with the exact
command and whether the indexer is on `PATH`; `--run` runs the ones that are
and writes each index to `graphlore-out/scip/<unit>.scip`, where the server
reads it with no setting:

```bash
graphlore scip                   # python, typescript-web, go-worker, java, csharp, ...: indexer, command, index
graphlore scip --run             # run the installed ones
graphlore scip --run --lang java,csharp
```

It finds a unit by its build file: the project root for Python; each topmost
`tsconfig.json` (else `package.json`, with `--infer-tsconfig`); each `go.mod`
(scip-go indexes one module); the topmost `Cargo.toml`; the topmost
`pom.xml`, `build.gradle(.kts)` or `build.sbt` (scip-java; Maven with
`-- test-compile -DskipTests`); the topmost `.sln`/`.slnx`, else each `.csproj`
(scip-dotnet); a `compile_commands.json` at the root or in `build/`
(scip-clang). What has no indexer it can run is said, with the reason:
Kotlin (semanticdb-kotlinc driven through the compiler, below), PHP
(`vendor/bin/scip-php` from the project's own Composer), Ruby and Swift.

Indexers run the project's build (`dotnet restore`, Maven, Gradle, `npm`
resolution), which runs the project's own code and fetches its dependencies:
`--run` is for a checkout you trust, it refuses under `GRAPHLORE_OFFLINE=1`,
and each indexer is stopped after `GRAPHLORE_SCIP_TIMEOUT` seconds (default
1800). An index is written to a temporary file first: one that fails leaves
the previous index in place. Exit codes: 0 done, 1 an indexer failed, 2 nothing
to run or offline. The commands below are what it runs, for a unit by hand:

```bash
npx @sourcegraph/scip-python index . --project-name myproject   # writes index.scip
```

Each use the index records (not a definition, not an import) is given to the
graph node that encloses it, and its symbol to the node its definition is (by
file, name and nearest line). Then, in the edges the navigation tools walk:

- an edge the graph has between the two is **confirmed**: `confidence:
  EXTRACTED`, `scip: "confirmed"`, so `graphlore_impact(strict=True)` walks it;
- a pair the graph lacks is **added**: `calls` when a `(` follows the name,
  else `references`, with `resolved_by: "scip"`;
- a call or reference the graph has at a site where the index names the same
  name as something else (another definition, or a library's symbol) is
  **contradicted**: `confidence: AMBIGUOUS`, `scip: "contradicted"`. It is
  kept, not removed: an indexer has blind spots of its own (a name defined
  under a condition).

The replies say so: `resolved_edges.precision` holds the index files, the
indexer, and how many edges were confirmed, added and contradicted, and a row
carries `scip` where the index said something of its edge. graph.json is never
modified. `GRAPHLORE_SCIP` chooses the files: `auto` (the default) reads
`index.scip` at the project root or in the output directory and every
`graphlore-out/scip/*.scip` (`graphlore scip --run`'s), `off` none, or a
comma-separated list of paths inside the project. An index made in another
directory (a CI container's `/src`) is read by the project's own paths.

An index is checked before it is believed. A use whose source text is not its
symbol's name is left out and counted (`precision.mismatched`): scip-python
binds a name a package re-exports to a neighbour of it (`httpx.Client` to
`AsyncClient`), and an alias (`import numpy as np`) names its module by another
name. A symbol is matched to its definition by its descriptors too, so the
installed copy of a package a test imports (`click 8.5.0`, module
`click.utils`) finds the project's own definition (`src/click/utils.py`, which
the indexer names `src.click.utils`).

On httpx, scip-python's index (60 files) confirms 3,697 edges of the native
graph, adds 333 and contradicts 15, in under a second; 1,002 uses are left out
as mismatched. The 15 are the indexer's own blind spots (a `main` defined under
`try`, `.set()` taken for the builtin `set`), which is why a contradicted edge
is kept and marked, never removed. `benchmarks/oracle_scip.py` compares a whole
graph with an index the way the compiler oracles do: on httpx 99.1% of the
edges the index has an answer for go where it says, and 92.8% of the uses it
binds to a definition of the graph have an edge (click 97.7% / 91.3%,
fastapi-template 100% / 92.4%).

### Beyond the uses: implementations, packages, signatures

An index says more than what each name is bound to, and graphlore reads four
more things of it, again at read time and never into graph.json. Which of them
an indexer writes differs, so each was counted first, on an index of one
repository per indexer (`benchmarks/scip_fields.py`):

| Repository | Indexer | Uses marked read or write | Kind | Signature | Documentation | `is_implementation` | External symbols |
|---|---|---|---:|---:|---:|---:|---:|
| chi | scip-go 0.2.10 | every use a read, no write | 100% | 100% | 6% | 127 | 6 |
| ripgrep | rust-analyzer 1.97 | none | 100% | 100% | 18% | 0 | 0 |
| commander | scip-typescript 0.6.2 | none | 100% | in the documentation | 100% | 13 | 0 |
| httpx | scip-python 0.6.8 | every use a read, no write | 0% | in the documentation | 70% | 131 | 278 |

- **Implementations and overrides.** A symbol's `is_implementation`
  relationships name what it is written for: a method and the declaration it
  implements or overrides are a `dispatches_to` edge from the declaration to
  the implementation, a type and the type it satisfies `implements` (or
  `inherits`, when the index does not call the base an interface, trait or
  protocol). An edge the graph has is confirmed; one it lacks is added
  (`resolved_by: "scip"`). An indexer lists every base of a type and every
  declaration above a method, so a pair a chain of the others already says is
  left out (a Go struct that satisfies an interface through the struct it
  embeds). `resolved_edges.precision.implementations` counts both. This is
  what Go needs most: its interfaces are satisfied without being named, so the
  engine writes no dispatch edge there, and on chi the index adds 34 (`Router.Get`
  to `Mux.Get`) and 5 `implements`; `graphlore_impact` and the call paths of
  shared state walk them. On httpx and commander the engine already has every
  one the index names (107 and 4 confirmed, none added); rust-analyzer writes
  no relationships.
- **Reads and writes.** A use the index marks a write is a `writes` edge.
  A read it marks says nothing: scip-go and scip-python mark every use a read,
  the writes too, so what a use of a field or variable is still comes from the
  source after the name (below). A definition that both reads and writes one
  gets both edges.
- **Packages and versions.** A symbol the index defines nowhere in the project
  belongs to another package, which its name carries with the version (`gomod
  github.com/golang/go/src go1.24`, `python click 8.5.0`, `cargo regex-syntax
  0.8.12`). `graphlore_package_apis` adds them as `precise`: per package and
  version the symbols used, and for one package (named by its name, or by the
  module or import path: `net/http`) each symbol with the definitions that use
  it. Imports and the names of modules themselves are not counted.
- **Signatures and documentation.** `graphlore_node_details` adds `scip`: the
  symbol's kind, the signature the compiler gives it (inferred types included;
  scip-typescript and scip-python write it as a code block of the
  documentation, which is read as the signature), its documentation and what
  it implements.

An index is of the source it was made from. `graphlore_freshness` reports, as
`scip`, the documents whose file changed after the index file was written
(modification times, no git), and `graphlore_node_details` marks such a node's
answer `stale`: its uses that no longer stand where the index says are left
out as mismatched, silently otherwise.

### Go and C#

```bash
go install github.com/scip-code/scip-go/cmd/scip-go@latest   # Go 1.26 builds it; any go on PATH loads the packages
scip-go --output index.scip                                  # at a module's root
dotnet tool install --global scip-dotnet
scip-dotnet index --output index.scip                        # at the solution's directory (it runs dotnet restore)
```

scip-go indexes one module: in a repository of several, `graphlore scip --run`
runs it in each module's directory; by hand, run it there and list the files,
`GRAPHLORE_SCIP=index.scip,grpc/index.scip,…` (each index is read by its own
root). scip-dotnet loads the projects the
solution names and needs the SDK they target: a project it cannot load (a
`net48` target on Linux, a package of a newer runtime, a package with a
security advisory where warnings are errors: `NuGetAudit=false`) is left out
of the index, and a source written in a newer C# than the SDK's compiler is
bound by guesswork, so its answers are not to be believed there.

The two indexers write symbols differently from scip-python, and the reader
takes both:

- a Go package is named by its import path (`` `net/http`/ ``): its name is
  the last segment, the one before a major version
  (`github.com/go-chi/chi/v5` is `chi`), and an import writes the whole path;
- a C# constructor is `` `.ctor` ``: it is named as its type, as the source
  writes it and the graph names it, an attribute without its `Attribute`
  suffix; one the source does not declare (the implicit one) is its type, and
  a `new T()` the index names only as `T` does not contradict an edge to T's
  constructor;
- scip-dotnet gives namesakes one symbol (`Maybe<T>` and `Maybe` are both
  `` Maybe# ``; a namespace is written by its last part): a symbol defined
  more than once is every one of its definitions, an edge to any of them is
  confirmed, and a use of one adds no edge, since which one is not said;
- a definition's own signature naming what holds it (Go's receiver, `func
  (mx *Mux) Route(`) adds nothing: the containment edge already says it;
- a byte-order mark is no character of the first line.

Neither indexer tells a read from a write (scip-go marks every use a read),
so an added edge takes its relation from the source after the name: `calls` after a `(`; to a field,
property or variable, `writes` after an assignment (`=`, `+=`, `++`) or as a
Go composite literal's key, else `reads`; else `references`.

What the two give, on the audit repositories (the graph of engine 0.5.80):

| Repository | Indexer | Confirmed | Added | Contradicted |
|---|---|---:|---:|---:|
| chi | scip-go | 1,547 | 96 | 0 |
| cobra | scip-go | 3,031 | 730 | 0 |
| resty | scip-go | 8,617 | 589 | 2 |
| gin-examples (8 modules) | scip-go | 251 | 27 | 1 |
| commandline | scip-dotnet | 4,083 | 1,546 | 121 |
| restsharp | scip-dotnet | 5,885 | 1,331 | 119 |
| aspnetcore-realworld | scip-dotnet | 1,237 | 163 | 30 |
| todoapi | scip-dotnet | 252 | 28 | 16 |

`oracle_scip.py` over the four Go repositories: 99.9% of the edges scip-go
has an answer for go where it says, 89.9% of the uses it binds to a definition
of the graph have an edge (`go/types` itself, `oracle_go.py`: 99.9% / 86.0%,
which counts a method's receiver as a use). Most
of what scip-go adds are keys of composite literals (`Command{Use: "c"}`: the
field, which the engine does not record) and fields read through a named
slice type; resty's two contradicted edges are the engine's errors
(`url.URL.Query` taken for `Request.Query`). Over the four C# repositories
97.4% / 83.9% (Roslyn on the sources alone, `oracle_csharp.py`, 98.3% on
commandline and restsharp); of the 240 edges scip-dotnet contradicts there,
123 Roslyn calls wrong too, and the rest are mostly overload choices the
engine made, and definitions written twice under `#if` (restsharp's
`[GeneratedRegex]` methods under `NET7_0_OR_GREATER`, plain ones under
`#else`): the index is of one target framework, the engine linked the other
branch, and both are right for some target. Measured with the SDKs the
repositories name (.NET 9 and 10; `NuGetAudit=false` in the environment, so
that a package's security advisory does not stop a project from loading).

`benchmarks/conformance.py --scip` reads each conformance case in precise
mode (it runs the indexer on the case's project), which says which of the
rules the engine does not follow a compiler's index settles. Of the 715 Go
and C# cases, the engine alone holds 600; in precise mode 675 hold (Go 314
of 318, C# 361 of 397): 77 of the 115 the engine leaves open, most of them
the ones that need types (generic instantiation, a type parameter's core
type, overloads by argument type, delegates, nullable access, patterns).
Two cases the engine holds break, both the indexer's errors: scip-go binds
the `E` of `[S ~[]E, E any]` to the package's type `E`, not to the type
parameter declared after it, and scip-dotnet takes `Take<T>(T)` where C#
picks the more specific `Take<T>(List<T>)` (Roslyn agrees with the engine);
the engine's edge is kept, marked contradicted. `benchmarks/results-conformance-scip.json`
holds the state.

### TypeScript and JavaScript

```bash
npm install -g @sourcegraph/scip-typescript
scip-typescript index --output index.scip                   # where tsconfig.json is
scip-typescript index --infer-tsconfig --output index.scip  # a JavaScript project with none
```

It needs no `node_modules` for the project's own names (a library's are then
unbound, which only leaves them out), but a `tsconfig.json` that `extends` a
package must find it. The reader takes its forms:

- an accessor is `` `<get>body` `` / `` `<set>body` ``, written `body`, and
  scip-typescript writes both at every use of the property: occurrences of one
  name at one range are one use, of whichever their symbols are;
- a constructor is `` `<constructor>` ``: written as its class (`new
  Options()`), it is the graph's `.constructor()` node, and a use of the class
  too;
- a member read by a string (`x["_zod"]`) and a module named by what an
  import writes (`from "./util.js"`) are their names.

A namespace import (`import * as z from "zod"`) names the module by an alias;
its uses are left out as mismatched (19,303 on zod), as an aliased import is
in Python.

| Repository | Confirmed | Added | Contradicted |
|---|---:|---:|---:|
| zod | 14,472 | 3,263 | 33 |
| got | 3,177 | 597 | 14 |
| commander | 515 | 117 | 0 |
| nestjs-realworld | 242 | 59 | 0 |
| express | 174 | 104 | 0 |
| express-mongoose-demo | 41 | 8 | 1 |

Over the six, 98.5% of the edges the index has an answer for go where it says
(`oracle_scip.py`). It was 95.9%: zod's contradicted edges were 301 and got's
161, the engine's errors of two kinds, which are conformance cases now and
which it follows. On zod a call through a namespace import (`z.array(…)`)
went to a method of an object literal named like the module's function
`array` (a property, no binding of the module); on got `new Error(…)` went to
a `type Error` that another module declares and does not export (a module's
declarations are its own: only a script's top level is global). The 91
TypeScript and JavaScript conformance cases hold in precise mode too.

### Rust

```bash
rustup component add rust-analyzer
rust-analyzer scip . --output index.scip                      # at the workspace root (it loads Cargo)
```

A crate is `` crate/ `` under its package (`rust-analyzer cargo grep-regex
0.1.14 crate/`), written by the package's name with `_` for `-`, or `crate`
inside it; a crate renamed in `Cargo.toml` (`printer` for `grep-printer`) is
an alias, left out as mismatched. Most of what is left out are operators:
`?`, `!`, `==` and `[]` are occurrences of the standard library's trait
methods (`branch`, `not`, `eq`, `index`), at a range that writes no name.

| Repository | Confirmed | Added | Contradicted |
|---|---:|---:|---:|
| ripgrep | 10,897 | 3,510 | 25 |
| ureq | 3,173 | 1,433 | 37 |
| actix-realworld | 588 | 252 | 0 |
| axum-realworld | 282 | 162 | 3 |

99.3% of the edges the index has an answer for go where it says
(`oracle_scip.py`). The contradictions read are the engine's: on ureq
`RequestBuilder::<WithBody>::new` is the `new` of the `impl` for `WithBody`,
not another `impl`'s, and on ripgrep `self.regex.find(…)` is regex-automata's
`find`, not the project's (both followed now). rust-analyzer names the function of the `impl Trait for X` a trait method call runs, where the graph names the trait's method: a use bound to a method the graph's target dispatches to (`dispatches_to`) confirms the edge.

### Java

```bash
scip-java index --output index.scip -- test-compile -DskipTests   # Maven; Gradle and sbt likewise
```

scip-java runs the build with a compiler plugin (SemanticDB), so the build
has to work: a Gradle build whose plugins it cannot fetch, or a Maven build
that fails on a warning of a newer JDK (`-Werror`, `failOnWarning`), gives no
index. Without a build tool, `javac -Xplugin:semanticdb …` with the
`semanticdb-javac` jar and then `scip-java index-semanticdb` make one (what
`conformance.py --scip` does). A constructor is `` `<init>` ``, named as its
class.

| Repository | Confirmed | Added | Contradicted |
|---|---:|---:|---:|
| gson | 16,002 | 3,001 | 385 |
| spring-petclinic | 655 | 157 | 1 |

93.3% of the edges the index has an answer for go where it says. The index
first contradicted 1,090 of gson's edges, most of them the engine's choice
between overloads that differ in a library type: `fromJson("{}",
Foo.class)` is `fromJson(String, Class)`, not `(String, Type)`;
`addProperty("x", "1")` is the `String` one, not the `Character` one;
`value(o == null ? null : o.toString())` is `value(String)`. Those became
conformance cases and the engine follows them (engine 0.5.80: a class
literal, a string and a character literal, a cast, a primitive local, both
branches of `?:` and an object of a library's class each name their type);
what is left are mostly results of library methods (`value(x.getName())`),
whose types only the platform's own classes say. The 71 Java conformance
cases hold in precise mode.

### Ruby

```bash
gem install scip-ruby
"$(gem contents scip-ruby | grep /native/scip-ruby)" --index-file index.scip --gem-metadata myproject@1 .
```

The gem's `scip-ruby` runs only under `bundle exec`; its native binary runs
anywhere. scip-ruby is Sorbet: `X.new(…)` names `initialize`, a writer
`timeout=` is written `x.timeout = v`, and the reader takes both.

| Repository | Confirmed | Added | Contradicted |
|---|---:|---:|---:|
| thor | 977 | 160 | 3 |
| faraday | 881 | 243 | 46 |
| rails-realworld | 42 | 15 | 0 |
| sinatra-warden | 4 | 0 | 0 |

96.7% of the edges the index has an answer for go where it says. Sorbet does
not know RSpec: 30 of faraday's 46 contradicted edges are a `let` the engine
scopes to its `describe` and the index binds to a method of the name in
another spec. Of the engine's own, `Logger.new` in a spec (the standard
library's, not `Faraday::Response::Logger`: a nested constant is no bare name
outside its nesting) is a conformance case it follows now; `URI(url)`
(`Kernel#URI`, not `Faraday::Utils.URI`) is a case it does not, because a
top-level `include M` makes M's methods bare names everywhere and the facts
hold no such include. The 37 Ruby conformance cases hold in precise mode.

### Python (the conformance cases)

scip-python is Pyright's fork, written in TypeScript and published on npm
(`npm install -g @sourcegraph/scip-python`; there is no PyPI release), and
it reads the project's dependencies from the environment it runs in. On the
52 Python conformance cases (none has a dependency) it settles nothing the
engine does not already hold: 52 of 52 in precise mode, as with the engine
alone; httpx, click and fastapi-template above are the repositories.

### C and C++

```bash
cmake -S . -B build -DCMAKE_EXPORT_COMPILE_COMMANDS=ON          # or any build that writes compile_commands.json
scip-clang --compdb-path=build/compile_commands.json --index-output-path=index.scip
```

scip-clang (a release binary of sourcegraph/scip-clang, 0.3.2 here) reads a
compilation database; `conformance.py --scip` writes one per case (`clang
-std=c11` or `clang++ -std=c++17`, `-I.`). The reader takes three things of
its symbols: a method declared in its class and defined in a `.cc` file is a
definition (the `.cc`) and a forward definition (the header), and the graph's
node may be either (`Index.decls`); a C++ `using leveldb::Status;` is no
definition, and a symbol only such a declaration defines says nothing, so its
uses are left out (`Index.aliased`); and a `typedef struct { … } name;`
is defined where the `typedef` begins (scip-clang writes the name's line, the
`}`). Of one name in one file, definitions with one qualified name are the
branches of an `#if`, which the engine and the indexer may read apart: any of
them confirms (`resolve`'s `node_of`). Macros are symbols named by their
place (`cJSON.h:75:9`) and the uses inside an expansion stand at the macro's
name: both are left out as mismatched.

| Repository | Confirmed | Added | Contradicted |
|---|---:|---:|---:|
| cjson | 1,594 | 200 | 0 |
| leveldb | 5,303 | 1,524 | 97 |

97.5% of the edges the index has an answer for go where it says
(`oracle_scip.py`, 6,510 of 6,680). Most of leveldb's contradicted edges are
the engine's: a call on an `Iterator*` (`leveldb::Iterator`) taken for the
nested `SkipList<…>::Iterator` of the name, `port::Mutex` for the class of
`port_example.h` (a documentation file) where the build compiles
`port_stdcxx.h`'s, a `Write(…)` in `DB::Put` for `DBImpl::Write`, and the
nested `struct Writer;` of `DBImpl` for `log::Writer`. The 63 C and C++
conformance cases hold in precise mode.

### PHP

```bash
composer require --dev davidrjenni/scip-php && vendor/bin/scip-php      # in the project, after `composer install`
```

scip-php reads the project's `composer.json`, its `vendor/autoload.php` and
`vendor/composer/installed.php`, and names the package by the root's git
commit: `conformance.py --scip` gives each case a `composer.json` (a
classmap of its directory), one commit and a `composer install` with nothing
to install. Installed globally, scip-php looks for its own dependencies in
the package's `vendor/`, which a global install does not make: a link from
`davidrjenni/scip-php/vendor` to Composer's global `vendor/` (or a project
install, as its README says) is what it needs. The 37 PHP conformance cases
hold in precise mode; no audit repository could be indexed here (see below).

### Scala and Kotlin

```bash
scalac -Xsemanticdb -semanticdb-target out -sourceroot . $(find . -name '*.scala')   # Scala 3
java -cp "$EMBEDDABLE/*" org.jetbrains.kotlin.cli.jvm.K2JVMCompiler -no-stdlib -cp kotlin-stdlib.jar \
  -Xplugin=semanticdb-kotlinc-0.6.0.jar -P plugin:semanticdb-kotlinc:sourceroot=. \
  -P plugin:semanticdb-kotlinc:targetroot=out $(find . -name '*.kt')
scip-java index-semanticdb --output index.scip out
```

Scala 3 writes SemanticDB itself. `semanticdb-kotlinc` 0.6.0 is a K2 plugin
built against `kotlin-compiler-embeddable` (its shaded IntelliJ classes): it
does not load into the `kotlinc` command, and it crashes the 2.1 compiler's
checkers, but it runs with `K2JVMCompiler` of the embeddable 2.2.0 jars
(`SEMANTICDB_KOTLINC_DEPS` is their directory for `conformance.py --scip`).
The reader takes what the Scala compiler writes and no source defines: a
case class's companion object (`case Succ(p)` names `app/Succ.`) is the
class, and a symbol with no definition under a type or object of the project
(an `export` forwarder, `Facade.print()`) is no answer rather than a
library's (`Index.synthetic`). The 37 Scala and 55 Kotlin conformance cases
hold in precise mode; the audit repositories build with sbt and Gradle, whose
dependencies were not fetched here.

### What could not be measured here

- **A PHP repository**: Composer downloads each dependency's archive through
  the GitHub API, which this session's GitHub access refuses for other
  repositories ("Could not authenticate against github.com").
- **Swift**: there is no SCIP indexer of the Swift compiler's.

## Import edges, checked against the source

`graphlore_cycles`, `graphlore_layers` and `graphlore_surprises` ask of each
import edge when its import runs. The native engine resolves each import by
path when it reads the statement and records the answer on the edge (`runs`),
which is taken as given; for an edge without it the importing file is read:

| Language | How | What is told apart |
|---|---|---|
| Python | stdlib `ast` | module-level · inside a function (deferred) · under `if TYPE_CHECKING:` |
| JS / TS | `[treesitter]` | top-level `import` / `export … from` / `require` · `import()` or `require` inside a function (deferred) · `import type` |
| Go, Java, Kotlin, Scala, C#, Rust, Swift, C, C++, Objective-C | — | imports are resolved at compile time (a `#include` by the preprocessor): always module-level |
| PHP | — | a `use` only aliases a name (the file loads on first use, by autoload): always module-level |
| Ruby | — | the engine records no file-level import edge for `require`: nothing to read |
| anything else | — | kept as it is and counted as module-level; the result says so |

No edge is rejected: what the check cannot judge is kept as `unclassified`,
counted as module-level, and the result says how many there were.

An import through a re-exporting entry file is followed when the statement is
read: `import { CreateDto } from './dto'` linked to the file that defines
`CreateDto`, not to `dto/index.ts`, still loads that file, so the edge holds.
Only re-exports are followed (`export … from`, `module.exports = require(…)`),
through at most three files: a file the entry merely imports is not what the
importer asked for.

## Analysis scope

`graphlore_god_nodes`, `graphlore_validate`, `graphlore_cycles`,
`graphlore_surprises`, `graphlore_duplication_scan`, `graphlore_unreferenced` and
`graphlore_same_names` take one `scope` string. By default it leaves out what is
not the project's own code, and each result says how many nodes that was:

- **vendored and minified files** — under `vendor/`, `node_modules/`,
  `third_party/`; named `*.min.js` or with a build hash (`decorate-BgofJUJ5.js`);
  or JS/CSS whose lines are far too long to be hand-written;
- **external nodes** — imported packages (`typing`, `pytest`) and names the
  engine could not resolve to a file.

| Token | Effect |
|---|---|
| `src/pkg`, `**/*.py` | keep only files under this prefix / matching this glob |
| `!docs` | leave these files out |
| `-tests` / `+tests` | leave out / include test code |
| `+external`, `+vendored` | bring those back |
| `all` | the whole graph |

What was left out comes back in every result as `scope.left_out`: node counts,
`vendored_file_count`, three example paths (`vendored_files`) and the directories
holding most of them (`vendored_dirs`), plus a one-line note in the text.
`graphlore_validate` lists the vendored files: the directories holding them and
the first 50 files, `vendored_limit` more.

`graphlore_impact`, `graphlore_subgraph` and `graphlore_neighbors` take the same
`scope` string but leave nothing out by default: they walk out from a node you
named, and `scope="-tests"` or `scope="src"` is how to narrow the walk. The
node you named is never left out by its own scope: `scope="!src/app/retriever.py"`
on a class of that file shows its neighbours in every other file, not nothing.

Tokens are separated by commas or spaces: `scope="src/pkg -tests"`. To keep
vendored files out of the graph itself, list them in `.graphloreignore` —
`graphlore_build` names them when it finds any.

## Keeping the graph fresh

The analysis tools surface staleness for you: `graphlore_overview` and
`graphlore_subgraph` carry a lightweight `graph_age` ("built 3 commits ago"), and
`graphlore_freshness` gives a full `recommended_action` (fresh / update / rebuild).
The answers themselves say which of *their* files changed: when the graph records
the commit it was built from, `graphlore_fetch` flags each entry
(`file_changed_since_build`, plus `span_mismatch` when the graph's line now lands
in a different symbol), and `graphlore_locate`, `graphlore_impact` and
`graphlore_subgraph` carry a `build_drift` block listing the changed files the
answer rests on. The comparison is the build commit against the working tree
(committed, staged and unstaged changes and untracked files, two git calls per
answer). A build reads the working tree, not the commit: `graphlore_build`
records beside the graph (`graphlore-out/build_state.json`) each file that was
modified, staged or untracked when it ran, with a hash of what it held. With
that record a pending file that is as the build read it is in the graph:
`graphlore_freshness` lists it under `in_graph_changes` and stays `fresh`, and
`build_drift` does not flag it. One that changed again is a structural change,
and so is one put back to the commit (`git checkout -- file`): the tree is
clean then and the graph still holds what was removed, which freshness reports
as stale with the reason. The record is of one build: a graph written by
something else since (the engine run from a hook, another commit) is read
against its commit alone, as before, and a file that was already dirty when
the graph was built then reads as changed. More than 2,000 pending files are
not recorded. Without a recorded build commit or git, `build_drift.known` is
false and says why. To stop thinking about it, let **git hooks** rebuild the graph:

```bash
graphlore git-hooks install
```

It writes a marked block into the repository's `post-commit`, `post-checkout`,
`post-merge` and `post-rewrite` hooks, after whatever they already hold, and
each block starts `graphlore build --update` in the background with the
interpreter that installed it, so a commit returns at once. A branch switch
rebuilds, a file checkout does not; a rebase rebuilds once when it ends, not
per replayed commit; an amend rebuilds through `post-commit`. A linked worktree
shares the hooks of its checkout and does not rebuild that checkout's graph.
One build runs at a time (a lock in `graphlore-out/`), and a commit made during
a build is built after it; the last build's output is in
`graphlore-out/hook-build.log`. The build is `graphlore_build`'s, so it records
the working tree it read and freshness reads it as the tool's own.
`GRAPHLORE_SKIP_HOOK=1` skips the hooks for one command, `graphlore git-hooks
status` says what is installed (and whether the interpreter is still there: a
`uvx` environment can go, then install again), and `graphlore git-hooks
uninstall` takes the blocks out and leaves the rest of each file as it was. In a
workspace every repository gets the hooks and each rebuilds the workspace.
Where `core.hooksPath` points outside the repository (hooks shared with other
repositories) nothing is written, and the command says so.

**Committing the graph.** A graph is built from the source in seconds and the
same tree always gives the same graph.json, so the usual answer is to ignore
`graphlore-out/` and let each clone build its own. A team that commits it
anyway (to read it in CI without building, or in a viewer) meets a conflict in
graph.json whenever two branches both rebuilt. Joining the two sides would
give a graph no build writes, so graphlore's merge driver keeps this side and
lets the hook build the merged tree's own:

```bash
graphlore git-hooks install --merge-driver
```

It installs the hooks above, registers `graphlore merge-driver` in the
repository's `.git/config` (`merge.graphlore`; git keeps it per clone, so each
clone runs the command once) and adds a marked block to `.gitattributes`
naming `graphlore-out/graph.json` and `graph.html` (`merge=graphlore`), which
is a tracked file to commit. A merge then never stops on the graph: it keeps
this side and `post-merge` rebuilds. A merge that stops on another file runs
no `post-merge`; the commit that ends it rebuilds through `post-commit`.
`graphlore git-hooks status` says whether the clone has registered what
`.gitattributes` names, and `uninstall` takes out the driver and the block
with the hooks. A workspace's graph is in no repository, so the option is
refused there.

The native update drops the nodes of deleted files itself. For a graph that
was not updated since files went (a deleted or renamed file whose nodes are
still there), `graphlore_prune` closes the gap: it surgically
removes the phantom nodes (and their edges) for source files that are gone from the
working tree, so after a delete/rename you can `graphlore_prune` (preview with
`dry_run=True`) + `graphlore_build(update=True)` instead of a full rebuild.
`graphlore_freshness` knows about this — it only steers to a rebuild while phantom
nodes for the removed files still linger, and reports them in `phantom_files`. An
agent can also just call `graphlore_build(update=True)` when `graph_age` /
`graphlore_freshness` says the graph drifted.

There's also an opt-in filesystem watcher (`GRAPHLORE_WATCH=1`, the `[watch]`
extra): it re-syncs the graph on structural source changes, ignores cosmetic
edits and non-source churn (VCS internals, virtualenvs, its own output), and
debounces via `GRAPHLORE_WATCH_DEBOUNCE`.

## Search bridge

`graphlore_locate` joins code search to the graph in one call. The graph gives
**structure** (how code connects); search gives **retrieval** (which code is
relevant to a question) — they're complementary.

`graphlore_locate("how does retry backoff work")`:
1. the search finds the most relevant code and resolves the top hit to its
   enclosing graph node (better than label matching).
2. returns the token-budgeted subgraph around it (**structure**).
3. runs `find_related` on the top hit and cross-checks: a cousin that is similar
   but **not** within the seed's structural neighborhood is flagged as a
   `hidden_link` (with its hop distance) — a duplication / missing-abstraction /
   implicit-coupling candidate that neither tool surfaces alone.

**Which search answers** is `GRAPHLORE_SEMANTIC_BACKEND`, and `backend` in every
reply says what did:

| Setting | Backend |
|---|---|
| unset / `auto` (default), `builtin` | the built-in index |
| `module.path:Factory` | your own backend implementing `search` / `find_related`; a failure is an error, never answered by another backend |

### The built-in index

graphlore's own index (`search.py`) needs no extra, so `graphlore_locate` works
in a default install. It is built on what graphlore already has and a
general-purpose search does not:

- **One chunk per definition.** Chunks are the span engine's functions, methods
  and classes (a class holds only its own lines, not its methods'), so every hit
  joins to its graph node exactly. Module-level code between definitions is a
  low-weight `module` chunk; a file the span engine cannot read (a language
  neither the native engine nor tree-sitter has a grammar for) is cut into
  40-line windows, counted in
  `window_chunked_files`.
- **Identifier-aware BM25F.** `getUserName`, `get_user_name` and `GetUserName`
  share a term, and so do their parts (`user`, `name`); the definition's name and
  qualified name, the file path and the body are scored as separate fields, with
  the name weighted highest. A query that is a symbol (`Client._send`) gets an
  exact-name boost; a question loses its stopwords.
- **A graph overlay.** A node's docstring and the names of what it calls and what
  calls it are a second, small index, so a definition can be found by the words
  its neighbours use.
- **A prior on where code lives.** Test code, examples and type stubs rank below
  the implementation unless the query asks for tests, and each further chunk of
  one file counts for less, so a question with two homes shows both.
- **Static embeddings, optional.** With the `[embed]` extra
  (`pip install "graphlore[embed]"`), each chunk also gets a
  [model2vec](https://github.com/MinishLab/model2vec) static embedding
  (`minishlab/potion-code-16M-v2` by default, `GRAPHLORE_EMBED_MODEL`), and the
  two rankings are fused by weighted reciprocal rank: names lean on BM25,
  questions on the embedding. `mode` in the reply is `hybrid`; without the extra
  it is `bm25`, and `dense_unavailable` says why. A BM25 index matches the code's
  own words: "where are failed requests retried" finds `retry`, not code that
  says `attempt` and `backoff`; that is what the embedding adds.
  The model is loaded in the background (on first use, downloaded), and a call
  waits for it at most `GRAPHLORE_EMBED_LOAD_TIMEOUT` seconds (20 by default):
  a download that stalls behind a proxy raises nothing and never returns, and
  an MCP client gives a tool call about a minute. Past the limit the reply is
  the BM25 one, `dense_unavailable` says the model is still loading, no later
  call waits again, and the first call after the load ends is `hybrid`. Where
  the download never ends, the cause seen so far is a proxy that refuses
  Hugging Face's xet transfer host; `HF_HUB_DISABLE_XET=1` makes it a plain
  HTTPS download.

The index is built on the first call and kept for the session, one per project:
every later call stats the project's files and re-reads only those whose
modification time or size changed. Embedding vectors are kept on disk by text
hash under `GRAPHLORE_CACHE_DIR` (default `~/.cache/graphlore`, never inside the
project), so a restart or an edit re-embeds only the definitions whose text
changed. Hidden directories, dependency and build trees, vendored or minified
files, files over 1 MB and binaries are skipped, and `backend.skipped` counts
them; past 20,000 files or 200,000 chunks the index stops and says so. What
git ignores is not searched either (one local `git ls-files` per repository):
the graph was not built from it, and a virtual environment or a data
directory beside the code would otherwise answer first. The same holds for
the text `graphlore_unreferenced` reads for mentions.

How it compares with semble, on semble's own query set (NDCG@10, index time,
query latency): [benchmark](benchmark.md#search-quality-built-in-index-and-semble).

The tokenizer and the BM25F loop sit behind a small kernel interface with a
pure-Python reference. With the native engine installed (graphlore-engine
0.5.80 or later), its port of the two (`engine/src/search.rs`) answers instead;
`tests/fixtures/search_golden.json` holds the terms and bit-exact scores both
must give, and on the 45 audit repositories the two agree on every file. The
port tokenizes about 2.5× and scores about 1.4× faster, which a whole index
build or query does not show: reading definitions dominates the build, and a
query takes 0.3–2.5 ms either way. Spans stay with `spans.py`'s reader, which
on those repositories is as fast as the engine's.

### The first call downloads a model

With `[embed]`, the dense tier fetches `minishlab/potion-code-16M-v2` from the
Hugging Face Hub on first use and caches it; later calls need no network. To
fetch it ahead of time:

```bash
python -c "from model2vec import StaticModel; StaticModel.from_pretrained('minishlab/potion-code-16M-v2')"
```

For a machine without network access, copy `~/.cache/huggingface` over from one
that has run the command, or point `GRAPHLORE_EMBED_MODEL` at a local copy of
the model. With `GRAPHLORE_OFFLINE=1` and no cached model, the built-in index
answers with BM25 alone.

graphlore had a semble backend (`GRAPHLORE_SEMANTIC_BACKEND=semble` and the
`[semble]` extra) until it was removed; the setting now answers with an error
that says so. semble's own MCP server can still run alongside graphlore.

The chunk→node join and the freshness cosmetic-vs-structural check work
**across languages**: Python uses the stdlib `ast`, and every other language
the engine builds (JS/TS, Go, Rust, Java, Kotlin, Scala, C#, Swift, Ruby, PHP,
C/C++) gets its spans from the native engine's compiled-in grammars, so a
default install needs nothing more. The optional **tree-sitter** backend
(`pip install "graphlore[treesitter]"`) is used first where it is installed;
the two follow the same rule and give the same spans. A file in a language
neither reads falls back to nearest-line matching. A `.h` file that reads as
C++ (a `class`, a `namespace`, a `template<`) is parsed as C++.
[What was measured per language](benchmark-polyglot.md), on real repositories.

## Shared state and resources

Two functions can affect each other without either calling the other: one
writes a module variable, a field, an environment variable, a file or a table
row, and the other reads it. A call graph does not show that. On a native
graph each such piece of state is a node — a variable, field or constant
(`kind: variable | property | constant`), or a resource outside the program
(`type: resource`, `resource: env | file | table | event | key`) — and the
definitions that touch it are linked to it by `reads` / `writes`. Writing is
read from the syntax (an assignment, `+=`, `x[k] = v`, `del`, `++`) and is
`EXTRACTED`; a mutating method on a collection (`cache.clear()`) or a call
through an ORM (`User.objects.create()`) is `INFERRED`, since only a name says
so. A resource becomes a node only when two definitions touch it.

The tools use it in four places:
- `graphlore_neighbors` and `graphlore_subgraph` show the edges as they are:
  a variable's neighbours are its readers and writers.
- `graphlore_impact` leaves them out by default, so a blast radius stays a
  call and import graph, and counts what it passed by in
  `state_nodes_skipped`; `shared_state=True` follows them from a writer through
  what it writes to its readers. `relations="dataflow"` walks only that: what
  a definition writes, the code that reads it, what that code writes, and on
  (`direction="dependencies"` the other way: where what it reads came from),
  with no caller, other writer or containment in between. Each row says how
  the state is touched (`access`) and, on a native graph, whether it happens
  on another thread, under a lock, in unsafe code or through a fresh object.
  It is a walk by field and variable: two objects of one type share a field's
  node, and a value handed on through parameters or return values is not
  followed. A field or variable that more than 50 definitions read (toward
  the writers: write), such as C's `ngx_str_t.len` or a logger, is listed
  but not walked past, since one hop more would be most of the project; the
  reply names each in `not_walked_past`, and the walk started from it goes on.
- `graphlore_surprises` lists, beside the edges, the state written in one file
  and read or written in another (`shared_state`), strongest first. Each row's
  `pairs` say, per writer and other definition touching the state, whether a
  call path joins them (`call_path`: either way, over calls, dispatch and HTTP,
  within 6 hops) and whether their files change together (`co_change`, below).
  A hidden pair, one with no call path, is what a call graph cannot show; it
  raises the score, and more when the two files also change together. The
  native engine works the pairs out when it builds and writes them on the
  state node (`coupling`); for a pair the node does not list (it lists the
  first of them) graphlore looks for the path itself, by the same rules.
- `graphlore_node_details` says what a definition reads and writes and which
  other definitions share that state with it.

A hidden pair is also an edge of a native graph: `couples_with`, from the
definition that sees the state to the one that writes it, with the state in
`via` (at most 10 per piece of state). `graphlore_neighbors` and
`graphlore_subgraph` show it; it is never counted as a dependency of its own
(no reference, no surprise, no cycle), and `graphlore_impact` follows it only
with `shared_state=True` or `relations="state"`. Test code is left out of the
pairs: test files, and what the engine marks as test code inside a source
file (a Rust `#[cfg(test)]` module).

`graphlore_cycles` ignores reads and writes: two functions sharing a counter
do not depend on each other in a cycle.

## Files that change together

Two files that keep changing in the same commits are coupled whether or not the
code says so: a websocket client and its server, a model and the schema it
maps to, two implementations of one interface kept in step. graphlore reads
this from the project's git history when a tool asks, with one local
`git log` (no network): the last 1000 commits that are not merges, renames
followed to the file's current name, and no commit of more than 30 files (a
reformat or a mass rename says nothing about which files belong together).
The measure is code-maat's: a pair's `degree` is the commits it shares over the
mean of the two files' commits, and a pair counts from 3 shared commits and a
degree of 0.3. The result is cached on `HEAD`, and nothing is written to
`graph.json`.

- `graphlore_surprises` lists in `co_change` the source files that change
  together with no edge of the graph between them (tests left out: a test
  changes with the code it tests by design), and raises the score of a
  shared-state pair whose files change together.
- `graphlore_node_details` names the files a node's file changes with most,
  and whether the graph joins them (`linked`).

`history` in the reply says how much was read. A shallow clone (CI checkouts
often are: `git fetch --deepen=1000` fetches more) or fewer than 10 commits is
named as such, so an empty list is never taken for "nothing changes together".

## HTTP routes and requests

A browser's `fetch('/api/v1/users/42')` and the handler that serves it are in
one repository but joined by nothing a parser sees. On a native graph every
route is a node (`type: route`, with its `method`, its full `pattern` and a
normalized `key` such as `GET /api/v1/users/{}`), a `handles` edge leads from
it to its handler, and an `http_calls` edge leads to it from each definition
whose request reaches it. The full pattern is joined across files: a FastAPI
router's prefix and the `include_router` prefix above it, an Express
`app.use('/api', …)`, a gin group passed to a function, Laravel's
`routes/api.php` prefix. Requests are matched segment by segment, parameters of
every syntax (`{id}`, `:id`, `<int:id>`, `${id}`) as one wildcard; an exact
match with a known method is `EXTRACTED`, a value against a parameter or a
guess between candidates `INFERRED`. A URL held in a local `const` is read
through it, and a Vue component's requests are read from its `<script>`.
Requests in test code are counted in the
build report, never linked: a test's client calls the routes it sets up
itself. [What is read, per language](native-engine.md#http-routes-and-requests).

The tools use it in three places:
- `graphlore_routes` lists the route nodes, with each route's handler and the
  code that requests it (`called_by`, `callers`).
- `graphlore_impact` walks both relations like calls, so a handler's
  dependents reach the client code that requests it, across languages;
  `relations="http"` keeps only them.
- `graphlore_node_details` says which routes a handler serves and who requests
  them, which routes a client definition requests, and a route's handlers and
  callers.

## Communities

A community is a group of nodes that belong together: `graphlore_communities`
lists them, `graphlore_skeleton(community=…)` shows one's code, and
`graphlore_surprises` counts an edge between two of them as a reason to look.
The native engine finds them with Leiden, on edges weighted by what they say
(a containment or a call binds tighter than a type named in passing, a base
class tighter still), by how sure they are (a guess by name counts half) and
by where their ends live (the same directory binds tighter, other top-level
directories and test-to-production edges looser), plus a weak tie between the
files of a directory. So its communities sit mostly in one directory and keep
tests apart from the code they test;
[native-engine.md](native-engine.md#communities) has the rules and the
measurements. A rebuild starts from the previous graph's communities:
a one-file change leaves almost every node where it was, the ids stay, and so
do the names saved for them, which are dropped only when their community
changed beyond recognition (the build says how many).

`GRAPHLORE_COMMUNITY_RESOLUTION` sets how fine they are: Leiden's resolution,
from `0.1` to `10`, `1` by default. Above 1 the communities are more and
smaller, below 1 fewer and larger. The value is the graph's own: the build
writes it in the graph's header (`graph.communities.resolution`), and a build
or `cluster_only=True` given none keeps the previous graph's, so an update
started by a git hook writes what a full build does. Set `1` to go back. A
new resolution regroups the nodes, so most saved names are dropped with their
community; the build says how many. To leave a utility module that everything
calls out of the god-node ranking, which Graphify's `--exclude-hubs` does by a
degree percentile, give `graphlore_god_nodes` a `scope` of `!its/path`, or rank
by `pagerank` or `betweenness`, which do not reward being called by everything.

## Naming communities without an API key

The Leiden clustering is keyless, and so is naming what it found.
`graphlore_label_communities` has three ways:

1. **Derived** (`auto`, the default, or `derived`) — no model anywhere. A
   native graph carries the engine's own name on every node
   (`community_name`): the member with the most edges, after the directory
   most members share (`httpx/_transports: HTTPTransport`). A file is the
   most connected member of whatever imports it, so it names a community
   only when it holds most of it (more than 60% of the members with a
   file); otherwise the most connected definition does. Two communities
   that would share a name are told apart by where the member that names
   each is written: a file by its whole path, a definition by its file's
   name, and by its line too when the file is the same
   (`tests/client: Transport (test_auth.py)`). For a graph
   whose nodes carry no such name graphlore applies the same rule itself;
   `tests/test_engine.py` holds the two to the same names. Free, the same on every call, and it needs no
   session, so it works over stateless HTTP too.
2. **Host-LLM sampling** (`sampling`) — the server asks the *connected client*
   to run the completion via MCP `sampling/createMessage`; **the server holds
   no API key**. All communities are named in one batched request, carried
   over whichever transport the negotiated protocol allows (the legacy
   back-channel, or input-required rounds on MCP 2026-07-28+). The 2026-07-28
   revision deprecates sampling (SEP-2577), so it is asked for, never chosen
   by `auto`; `graphlore_sampling_status` says whether the client supports it.
3. **Placeholders** (`placeholder`) — `Community N`.

graphlore no longer runs graphify's own naming (`method="cli"`, a backend API
key): it is refused.

None of these saves anything. For names a reader would choose, the assistant
in the loop reads `graphlore_communities` and pushes names back via
**`graphlore_set_labels({"0": "Authentication", ...})`** — no key, no
sampling, works in any client. The names persist to
`.graphlore_labels.json` and go into `graph.html`.
