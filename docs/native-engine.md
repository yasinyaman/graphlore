# The native engine

`engine/` is graphlore's own extractor: a Rust library, shipped as the Python
package `graphlore-engine`, that walks a project, parses each file with a
tree-sitter grammar compiled into the wheel, resolves the names it reads and
writes `graph.json`. It is graphlore's only extractor and a dependency of
graphlore ([configuration](configuration.md#the-native-engine)), so
`pip install graphlore` installs it. graphlore 0.10.0 ships with engine
0.5.83.

Where it stands, in numbers that are measured:

- **14 languages**: Python, JavaScript, TypeScript, Go, Java, Kotlin, Scala,
  C#, Rust, Swift, C, C++, Ruby and PHP, each with definitions and spans,
  resolved imports, calls, bases and type references, shared state, and HTTP
  routes and requests. A Vue, Svelte or Astro component is read through its
  scripts, in JavaScript or TypeScript.
- **3,189 of 3,598 name-resolution cases hold.** Each language's binding rules
  are read out of its specification and its compiler, one small project per
  rule ([resolution-rules.md](resolution-rules.md)); the 409 that do not hold
  are listed with what each needs ([open-cases.md](open-cases.md)).
- **Checked against the compilers.** The engine's edges are compared with what
  the TypeScript, Scala, Kotlin and Swift compilers' own tests bind, and with
  `go/types`, rust-analyzer, Roslyn and SCIP indexes on whole repositories
  ([below](#the-compiler-as-the-judge)). A project that has a
  SCIP index gets the compiler's answer at read time as well
  ([concepts](concepts.md#a-compilers-answer-scip-indexes)).
- **An update writes the graph a full build writes**, byte for byte, parsing
  only the files that changed.

The graphify CLI built the graph before 0.9.0; it is no longer run, and since
0.10.0 a graph it wrote is no longer read. This page says what the engine
does, how it compared with graphify on real code while it replaced it (each
comparison carries its date and versions), and what is left after graphify.
The measurements dated 2026-12-04 name engine 0.5.82: that is the development
version between the published 0.5.81 and 0.5.83, never published itself;
0.5.83 is that tree with the C++ work of graphlore 0.10.0 on top (operators,
constructors, overloads by conversion rank).

## What it extracts

- **Files.** It reads everything under the project root that git would not
  ignore, and what git tracks even where an ignore rule matches its name
  (`.graphifyignore` / `.graphloreignore` are the engine's own and always
  hold), skipping the output
  directory, `node_modules`, virtualenvs and files over 2 MB. Source files with
  an extension no module reads (`.zig`, `.ex`, `.m`, …) are counted in the
  build reply, not dropped silently.
- **Definitions in 14 languages.** Python, JavaScript, TypeScript, TSX, Go,
  Java, Kotlin, Scala, C#, Rust, Swift, C, C++, Ruby and PHP, with tree-sitter
  grammars compiled into the wheel: nothing is downloaded and nothing reaches
  the network. Each definition node carries its span (`region_start` with its
  doc comments and decorators, `end_line`, `source_location` as `L13-L15`),
  `kind`, `qualname` and `language`; Rust `#[cfg(test)]` / `#[test]` items are
  marked `test`, and a C/C++ prototype or a method declared in its class
  `declaration`. Properties (C#, Swift, Kotlin, TS/JS class fields) and
  module-level constants (TS/JS `const`, Rust `const` / `static`) are nodes too,
  with `kind: property` / `constant`.
- **Lua: definitions, imports and calls.** Since 0.5.87 a `.lua` file's
  functions are nodes with their spans, in the order and with the qualnames
  `spans.py` gives: `function f()`, `local function f()`, `local f =
  function()`, and `function M.f()` / `function M:f()`, a method of `M`
  under its bare name (`M:f` is `M.f` with an implicit `self`). A function
  assigned to a field (`M.f = function() … end`) is no definition, as in
  `spans.py`. A `require` of a literal name is an import of the file it
  names on `package.path` (`a.b` is `a/b.lua` or `a/b/init.lua`, from the
  project's root or a root such as `lua/`), or of an external package under
  its first segment. A table a file binds (`local M = {}`) is a `module`
  node with its functions as methods, and `return M` is what `require`
  gives: `m.f()` and `m:f()` on a required module reach that module's
  `M.f`. Locals follow Lua's block scopes: a local function is a name from
  its declaration to the end of its block, and hides a global of its name.
  `_G.f` is the global. Metatables are followed: `setmetatable(t, T)` gives
  `t` `T`'s methods, through an `__index` chain, and an operator or a call
  of a table is its metamethod. `dofile` is not followed yet ([rules, 74](engine-rules.md#s74), [75](engine-rules.md#s75),
  [77](engine-rules.md#s77)).
- **Elixir: definitions, imports and calls.** Since 0.5.87 an `.ex` or `.exs`
  file's modules and functions are nodes with their spans, the same rule in
  `spans.py` and the engine: `defmodule`, `defprotocol` and `defimpl P, for:
  T` (the module `P.T`), and `def`, `defp`, `defmacro`, `defguard`,
  `defdelegate` named by their head, each clause a node of its own. A
  function's region takes in the `@doc`, `@spec` and `@impl` above it.
  `alias`, `import`, `require` and `use` are imports of the module
  `defmodule` defines, wherever it is, the first segment expanded through
  the aliases in force (`alias MyApp.Accounts` then `alias Accounts.User`);
  a module the project does not define is a package under its first
  segment (`Ecto` of `Ecto.Query`). A call is the function of its module,
  name and arity: `Mod.f(x)` through the aliases in force, `f(x)` the
  module's own or an imported one (`only:` / `except:` with their
  arities), a capture `&f/1`, a pipe one argument more, `defdelegate` its
  target; `%Mod{}` and `@derive` reference the module, `defimpl` and
  `@behaviour` implement. Nothing is guessed by name: a variable called
  (`f.(x)`) and an external module name nothing
  ([rules, 76](engine-rules.md#s76), [78](engine-rules.md#s78),
  [79](engine-rules.md#s79)).
- **Objective-C: definitions, imports and messages.** Since 0.5.87 a `.m` file, and a `.h` that
  writes `@interface` or `@protocol`, is read as Objective-C: `@interface`
  and `@implementation` are the class, a category or extension adds to it,
  `@protocol` is an interface, and a method is named by its selector
  (`priceOf:withTax:`), `+` a class method, its doc comment its region.
  Lines that are only a macro (`NS_ASSUME_NONNULL_BEGIN`) are blanked first.
  `#import` finds headers as C does and as Xcode does (`<Fw/X.h>` of the
  project's own framework is its `X.h`); `<UIKit/UIKit.h>` and `@import
  UIKit;` are the framework `UIKit`. A message `[c total]` is a call of the
  receiver's method, a class message of a class method; `@property` declares
  its accessors, which dot syntax calls; literals and subscripts call their
  methods. `.mm` is not
  read ([rules, 80](engine-rules.md#s80), [81](engine-rules.md#s81),
  [82](engine-rules.md#s82)).
- **Vue, Svelte and Astro components.** A `.vue`, `.svelte` or `.astro`
  file is read as JavaScript or TypeScript through its scripts (`<script>`
  blocks, Astro's front matter), every other byte blanked so lines stay the
  file's own. The component is a definition named after its file
  (`user-card.vue` is `UserCard`, `+page.svelte` `Page`) spanning it, and
  its module's default export; a component its template uses
  (`<UserCard>`, `<user-card>` in Vue) is a `calls` edge from it with
  `context: template` when the script imports that name. Expressions inside
  the template are not read, nor aliases only a bundler's configuration
  defines ([rules, 72](engine-rules.md#s72)). On three applications (a Vue
  app, SvelteKit's RealWorld, an Astro site) every component file is read,
  with 4, 17 and 72 template edges; the Vue app's few come from its imports
  through `vite.config.js`'s `@` alias, without the `.vue` extension, which
  the engine does not read.
- **Containment.** `contains` from a file or an enclosing definition, `method`
  from a class-like definition to its callables (including Go receivers, Rust
  `impl` blocks, Swift extensions and C++ `Class::method` defined outside the
  class, when the type is in the same file), `defines` to a type's properties,
  `case_of` to enum members.
- **Imports.** `imports` / `imports_from` from a file to the file its statement
  names, and to each definition it imports by name; `re_exports` for JS/TS
  `export … from`; `dynamic_import` for `import()`. Every import edge carries
  `runs`: `module-level`, `deferred` (inside a function) or `type-checking`
  (`if TYPE_CHECKING:`, `import type`).
- **References.** `calls` (constructions included, JSX components too),
  `indirect_call` (a function or method passed as a value), `inherits` /
  `implements` / `mixes_in` / `embeds`, and `references` for the types a
  signature, a field, a variable or a type argument names, decorators and
  annotations (`context: decorator`) and property reads (`context:
  property_read`). Each carries the `source_file` and `source_location` of its
  site.
- **External names.** A module, package or base the project does not define
  is a node with `type: external`, `source_file: ""` and its `ecosystem`
  (`py`, `npm`, `go`, `jvm`, `dotnet`, `crate`, `php`, `gem`, `swift`, `c`).
- **Package manifests.** `pyproject.toml`, `package.json`, `Cargo.toml`,
  `go.mod`, `pom.xml`, `*.csproj`, `Gemfile`, `*.gemspec`, `composer.json`
  and `build.gradle(.kts)` are each a package node (`type: package`, its
  `ecosystem`, `source_file` the manifest, `source_location` the line of its
  name), with a `depends_on` edge to each dependency it declares
  (`source_location` its line; `context` `runtime`, `dev`, `optional`,
  `peer`, `build`, or `indirect` for Go's `// indirect`) and an `includes`
  edge to the file hub of each file of its language under its directory
  that no nearer manifest of the language holds. The dependency is the
  external node an import of the package makes (`ext_py_yaml` for `PyYAML`,
  by a table of the distributions whose import name differs, with its
  source; a crate's `-` written `_`), or the project's own package node when
  one of its manifests names it. Read line by line, never run: what needs
  running or another file (a `setup.py` with `install_requires`, a Gradle
  `libs.x`, a Maven `${property}`) is counted in the build report's
  `manifests.not_read`. A Maven `dependencyManagement`, `build` or
  `profiles` block and a Cargo `[workspace.dependencies]` table declare no
  dependency of their own. Both relations are derived: no code dependency,
  and community detection does not weigh them (a package joins its files'
  community; a declared package nothing imports joins its manifest's).
  `engine/tests/manifests_golden.rs` holds each format.
- **Comments that state a reason.** A comment, in any of the 14
  languages, whose text starts with `NOTE:`, `WHY:`, `HACK:`, `IMPORTANT:`,
  `RATIONALE:`, `TODO:` or `FIXME:` (as written; `TODO(name):` too) is a
  node with `type: rationale`, its `marker`, `source_location` its lines
  (a note goes on over the comment lines right under it, to an empty line
  or another marker), its first 80 characters cut at a word as its label
  and the whole note in `text` when cut. A `rationale_for` edge goes to the
  definition it is written above (the comments under it and the
  definition's decorators between them), else to the innermost one that
  holds it, else to its file. What looks like a secret is `[redacted]`
  (`rationale::redact`: a `password=` / `token:` value, a key of a known
  shape, a JWT, a long hex or mixed base64 run). `ADR-12`, `ADR 0012`,
  `RFC 42` in a comment or a Python docstring is a `cites` edge from the
  same definition to the one document of the project that is that record
  (`docs/adr/0012-….md`, `rfcs/0042-….md`, `adr-7.md`, or a page whose
  first heading names it); a record no document is (an IETF RFC) or several
  are names nothing, and the build report's `rationale` counts both. A
  comment the engine blanks before parsing (inside a C `#define`, in a
  component's template) is not read. Neither relation is a dependency, and
  community detection does not weigh them: a note joins the community of
  what it is about. `engine/tests/rationale_golden.rs` holds it.
- **SQL schema files.** A table or view a `.sql` file creates is a
  resource node (`resource` and `kind` `table` / `view`) at its `CREATE`,
  with its `columns` (name, type, line) and the statements that create,
  alter, index or drop it (`occurrences`); files are applied in path order,
  so a migration's `ALTER TABLE … ADD COLUMN` adds to it. A foreign key is
  a `references` edge (`context: foreign_key`), a view's tables `reads`
  edges. The table a string of SQL or an ORM model in code names is that
  node, by its last part lower-cased, an edge from every use. Read by a
  statement scanner, not a grammar, so MySQL, Postgres, SQLite and T-SQL
  DDL are all read ([rules, 73](engine-rules.md#s73) has why and what is
  not read). `engine/tests/sql_golden.rs` holds it.
- **Documents.** A page node per Markdown / reStructuredText file and a node per
  heading, nested by level (`code_only` skips them). A `.txt` file is
  reStructuredText under a Sphinx project whose `conf.py` makes `.txt` a
  `source_suffix` (Django's 689 pages), unless its name says otherwise
  (`requirements.txt`). A name of code a document writes — a Markdown code
  span, a reST object role (`:class:`, `:meth:`, `:func:` …), inline literal
  or object directive (`.. class::`, `.. autofunction::`, a method directive
  named under its class, a name under `.. currentmodule::`) — is a `documents`
  edge from the heading it is written under (the page above the first) to the
  one definition the name means: its last segments end the definition's
  qualified name and the ones before them are a run of its module path
  (`httpx.Client`, `django.db.models.Model`). No edge when several definitions
  answer, for test code, for a module or package path (`django.contrib.auth`),
  for a code span of one plain word (`client`), or from a bare code span to a
  variable or field (`update_fields`). A qualified directive is `EXTRACTED`,
  the rest `INFERRED` (`context`: `literal`, `role`, `directive`). The edge is
  no dependency (`_NON_DEPENDENCY_RELATIONS`: cycles, surprises, layers and
  `graphlore_unreferenced` leave it out, the last still counting the name as
  a mention in the text), community detection skips it, and
  `graphlore_impact` walks it: the pages that describe a definition are what
  a change to it may need to update. On Django: 12,278 edges; on httpx: 263.
- **Shared state.** Variables, fields and constants are nodes
  (`kind: variable | property | constant`), and so are the environment
  variables, files, tables, events and cache keys code uses by a literal key
  (`type: resource`); `reads` / `writes` link the definitions that touch them
  ([below](#shared-state-and-resources)).
- **Implicit coupling.** The definitions that share such state are paired on
  its node (`coupling`), each pair with the call path that joins the two or
  none; a pair no path joins is a `couples_with` edge
  ([below](#implicit-coupling)). A method written for a method of a base, an
  interface or a trait is linked from it (`dispatches_to`).
- **Routes and HTTP requests.** A route is a node (`type: route`, its
  method, full path and framework) with a `handles` edge to its handler, the
  path joined across files; a request the code makes to one of the project's
  own routes is an `http_calls` edge from the requesting definition to it
  ([below](#http-routes-and-requests)).
- **Communities.** Every node has a `community` and a `community_name`, from
  Leiden on edges weighted by kind, confidence and directory ([below](#communities));
  the graph header carries their count, modularity and a signature per
  community, which the next build uses to keep ids and saved names.
- **Incremental updates.** `update=True` parses only the files that changed
  since the last build ([below](#incremental-updates)).
- **The graph's shape.** Node ids are path slugs (`core/src/lib.rs` +
  `Fixed.acquire` → `core_src_lib_fixed_acquire`), labels are `name()` /
  `.name()` / bare, and the layout is node-link (the conventions graphify's
  graphs had, kept so that nothing reading a graph.json had to change).
  `built_at_commit` is recorded for freshness. The graph says
  `graph.engine: graphlore` and `schema_version: 8` (7: `documents` edges;
  8: package nodes, `depends_on` and `includes`), and graphlore trusts its
  edges: `ImportChecker` reads `runs` instead of re-checking an import
  against the source, and calls and imports through a module object are
  edges of the graph itself, not added at read time.

### How definitions are found

`engine/src/generic.rs` is a port of the rule in graphlore's `spans.py`: a
node is a definition when its type carries a hint word (`function`, `class`,
`struct`, …) and it names itself — a `name` field, a C/C++ declarator chain, an
identifier child — so a grammar no module knows still yields its definitions.
Each language module in `engine/src/lang/` overrides only what its grammar does
differently: Go struct vs interface types, Kotlin's and Swift's single
`class_declaration`, Rust test regions, the C++ reading of a `.h` file, Python's
decorator-only regions.

Checked against `spans.py` on the files of this machine (Go, JS, TS, Ruby,
Rust, Java, C#, PHP, Kotlin, Swift, Scala, C and C++ from package caches), the
native engine returned the same `(region_start, end_line, def_line, qualname)`
for every one of about 95,000 definitions, except in C/C++ headers (17,830 of
18,280, 97.5%), where the Rust grammar crates and the Python language pack
parse macros and the most vexing parse differently. On 30,522 Python
definitions it returns the same spans as the stdlib `ast`.

### How edges are resolved

The same walk records, per file, the import statements, the uses (calls,
constructions, bases, types in signatures and bodies, decorators, attribute
reads) and the names it can type (typed parameters and fields, `x = Foo()`,
`Foo x = new Foo()`, `let x = Foo::new()`, `x := pkg.New()` through the
function's declared result). Then, for the whole project
(`engine/src/resolve/`):

1. **Modules** are resolved the way each language resolves them
   (`resolve/modules.rs`): Python with graphlore's own root rules (packages,
   `src/` layouts, relative imports); JS/TS by path with extensions and
   `index` files, `tsconfig.json` `paths` / `baseUrl` and workspace packages;
   Go through `go.mod`; Java, Kotlin, Scala, C# and PHP through the packages
   and namespaces files declare; Rust through `Cargo.toml` crates and the module
   tree (`crate::`, `self::`, `super::`); Ruby `require_relative` / `require`;
   Swift through SwiftPM targets; C/C++ `#include` by path, then by unique path
   suffix.
2. **A name** is looked up as the language looks it up: enclosing definitions
   (and the class and its bases where methods see members without `this`), the
   file, its imports (following re-exports), the package / namespace / module it
   shares, its wildcard imports. A receiver is typed through what the walk knows
   of it, and a chain (`builder().a().b()`) through each method's declared
   result. All of that is `EXTRACTED`.
3. **Only then** is a name looked up across the project: a unique function or
   type of the same language, or a method only one type has (not a name every
   type has, and in a file the caller imports, one a module it imports passes
   on, or its directory). That is `INFERRED`. A name with several candidates gets no edge; the build reply
   counts the unresolved uses per language.

An external module's contents are unknown, so a wildcard import of one
(`#include <stdio.h>`, `using System;`) names nothing.

What the lookup takes from each language's own rules:

- **Extension functions and methods** (Kotlin `fun KmProperty.toSpec()`, C#
  `static bool IsBlank(this string s)`) are members to their callers: a call
  whose last name is no member of the receiver's type, or whose receiver the
  walk cannot type, is looked up among the extensions the file can see (its
  own, those it imports, its directory, its package or a namespace it uses) —
  `EXTRACTED` when the receiver's type is the one the extension is written
  for, `INFERRED` when one extension has the name. `self.x()` in a Rust `impl
  Trait for` a type of another crate is the method beside it. The
  receiver's type counts with its bases (`client.BuildUri(r)` on a
  `RestClient`, written for `IRestClient`), and several overloads written
  for it are one extension, chosen among by their arguments. The members of
  a C# 14 `extension(IRestClient client) { … }` block are written for the
  block's parameter (the grammar reads the block as a constructor named
  `extension` and its members as local functions; they stay nodes under
  that name). A field or property of a type the project does not define is
  answered by the extension written for the type it declares
  (`WireMockServer _server` then `_server.ConfigureBodyCapturer(…)`, `string
  Name` then `request.Name.IsNotEmpty()`), and a local by the type its
  value constructs (`var message = new HttpRequestMessage()`). A C#
  namespace sees the extensions of the namespaces around it (`RestSharp.Tests`
  those of `RestSharp`). On a receiver that is no type of the project, a name
  .NET's own strings, lists and types answer to (`ForEach`, `Split`,
  `GetProperties`, `Contains`) is theirs: no edge.
- **C# partial types.** The declarations of a `partial` type (the
  definitions of one fully qualified name with as many type parameters)
  are one type: a member, a field or a base that one declaration writes is
  found from any of them (`class RestClient : IRestClient` in one file,
  `RestClient.Async.cs` in another).
- **The words for the object and its base are each language's own.** `this`,
  `self`, `super`, C# `base`, PHP `parent::` and Python's `cls` mean the
  object a method is called on or its base only in the language that says
  so. Elsewhere they are names: a Go parameter `parent` (`parent.addChild(c)`),
  a Python parameter `base`, a Java parameter `cls`. `self` stays the object
  everywhere: where it is no keyword it is the alias of one (JavaScript
  `var self = this`).
- **A guess never links a definition to itself.** `inner.evaluate()` inside
  `evaluate()`, on a receiver the walk cannot type, is a wrapper handing on
  to what it wraps: that the project has one `evaluate` says the caller is
  it, not the callee. A typed receiver, `self` and a tie between overloads
  are not guesses and keep their edge.
- **Small cases the source states.** A Swift implicit member is typed by
  more places: the closure that initializes a property (its declared
  type), the label of a memberwise initializer (the stored property), a
  library type's static member that a project extension adds, and a
  property extensions add to library types when every such property of the
  name holds one project type (`request.headers` on a `URLRequest`,
  `INFERRED`). An enum case or entry is a value of its enum (`Path.status(…)`,
  `KModifier.EXTERNAL`). Java Lombok: `getX()` / `isX()` / `setX(…)` on a
  type (or a base) annotated `@Data`, `@Value`, `@Getter` or `@Setter`, or
  whose field is, reads or writes the field `x`. Laravel's `auth()->user()`
  is the one PHP class that extends `Authenticatable` (`INFERRED`). A Rust
  pattern binding the walk cannot type (`Err(e)`) is an untyped local, and
  a module star-imported passes on what its `pub use` names (`use
  crate::prelude::*`). A parameter type the project defines is that type
  even when its name is a language one's (`enum Type` is no `Class`). And a
  guess by name never takes a name Rust's or C++'s own types answer to
  (`lock`, `clone`, `c_str`), as for JavaScript's.
- **What the source writes at a declaration's value.** A cast is the type
  it writes, as surely as a declaration (`var a = (Box)o`, `o as Box`,
  TypeScript `<Cup>o`, Kotlin `o as? Jar`). A C# primary constructor's
  parameters are typed names of the class (`class Handler(ConduitContext
  context)`). A name taken out of the object a function returns is the
  function it names: `const { show, hide: close } = useToast()` beside
  `return { show, hide: close }` (`INFERRED`, like a part of a returned
  tuple). A Python `@property` read with more after it is what it returns
  (`self.cookies.extract_cookies(…)`). And in a C# top-level program a
  variable that names nothing in sight, called by the name of an extension
  the file can see, is that extension's receiver (`builder.Services.AddJwt()`,
  `INFERRED`); a capital head is a library's type making a static call
  (`HttpUtility.UrlEncode(s)`), never.
- **The type arguments a call writes** (C#, Java). `client.Get<User>(id)`
  is of a callable that declares as many type parameters; one that
  declares none, or another number, cannot be meant. A call that writes
  none says nothing by that (they may be inferred), but between a callable
  and its generic twin of the very same parameters, as written, the plain
  one is called: that is the languages' own tie-break, and the twin is the
  one called with its argument written. `Send<T>(IRequest<T>)` beside
  `Send(IRequest)` are no twins.
- **The type a declaration writes comes first.** A variable, field or
  property declared with a type is of that type whatever it is assigned:
  Go `var rooms *Manager` set in an `init`, Kotlin `val kind: Kind =
  builder.kind`, C++ `static HttpServer* server = new HttpServer();`. What
  it is assigned types it only where no type is written (`INFERRED`).
- **The overload a chain asks for.** A call in the middle of a chain writes
  no arguments the walk keeps, so of several callables of one name
  (`Result.response()` beside the static `response(Response)`) the one
  whose result has the member asked next is followed, when exactly one
  has it (`INFERRED`: the chain chose, not the arguments).
- **A field before a function of its name**, when a member is asked of it
  and it is not called: Kotlin `constructor(builder: Builder, tags: TagMap
  = builder.buildTagMap())` beside a companion's `fun builder(…)`, Swift
  `eventMonitor?.request(…)` beside `func eventMonitor(…)`.
- **C# names are looked up in every namespace around the file's**:
  `Users.UserHelpers.Create()` from `App.Features.Articles` is
  `App.Features.Users.UserHelpers`, and a base written `:
  Interceptors.Interceptor` is the project's class.
- **Names bound with a type the source states.** A loop variable written
  with its type (Java `for (Pet pet : pets)`, C# `foreach (Pet pet in
  pets)`) and a type pattern (Java `o instanceof Pet p`, C# `o is Pet p`,
  `case Pet p:`) are locals of that type. A name bound to what a wrapper
  holds is a local of the value's path, opened: Rust `if let Some(p) =
  self.pet()`, `while let`, `let Some(p) = e else { … }` and a `match`
  arm's `Some(p)` / `Ok(p)`; the fields of an enum variant an arm takes
  apart (`Slot::Full(inner)`); Swift `if let p = load()` and `guard let q =
  cat`. `Err(e)` holds no type the source names, and a binding that only
  shadows its own name (`if let pet = pet`, `guard let self`) goes on
  meaning what it meant. A local assigned a field or a variable (`let q =
  cat`) is typed by what that holds. A test that writes no name (`x is
  Foo`, Kotlin's smart cast) binds nothing: narrowing by control flow is
  not read.
- **A closure's parameters are names of the closure only**: `r` in
  `func(w http.ResponseWriter, r *http.Request) { … }` is the request there
  and whatever `r` was outside, and an untyped block parameter hides the
  outer name inside the block, not after it.
- **Ruby.** A bare name that is no local is a call (`render json:
  article_params`, `items.each { … }`, the value of a pair), and so is the
  method behind `self.class.from(x)`. A module or class is every file that
  opens it: `Utils::Headers` is found from any `module Faraday`, and `class
  Far::Compact` is `Compact` in `Far`. A method at the top level of another
  file is in scope only for the files that require it (two specs each
  defining `response` are not each other's).
- **Constructions.** `new Foo(…)` (`Foo(…)`, `Foo.new`) is a call of the
  type and of the constructor the type declares (`__init__`, `constructor`,
  `initialize`, `__construct`, a Java / C# / C++ / Swift constructor). Of
  several overloads the one taking as many arguments as the site passes is
  named; when that picks none or several, only the type is. A Kotlin class's
  primary constructor is no definition, so a secondary one that fits is
  `INFERRED`.
- **A construction typed by its declaration**: C# `Box b = new(1, 2)` (a
  local, a field, a property) and C++ `Buf b(3)` / `Buf b{3}` construct the
  type the declaration names.
- **What a call gives.** A function that declares its result gives that type;
  one that declares none gives what its `return`s and expression body
  construct, when they agree (`fun builder(n) = Builder(n)`, `return Conn()`
  beside `return None`, `return self`, the last expression of a Ruby method),
  and what is reached through such a result is `INFERRED`. A closure's `return`
  is the closure's. A local keeps the whole chain it is assigned
  (`val b = builder(x).tag(y)`, `res := c.R().SetBody(b)`) and is typed by
  following each call's result; in Kotlin the value sits beside the
  declaration (`val c = Writer(out)`). Inside its own initializer a name is
  still the outer one (`val builder = builder(x)`, `let tls =
  tls::Config::builder()`). In Ruby a name called without parentheses is
  followed the same way (`stubs.match(env)`, `s = stubs`).
- **Lambdas with a receiver** (Kotlin). Inside `x.apply { … }`, `x.run { … }`,
  `with(x) { … }` and a lambda passed to a parameter typed `T.() -> R`
  (`buildCodeBlock { indent() }`), a bare name is a member of the receiver, or
  an extension written for its type, before it is a name of the class around;
  nested lambdas are looked through from the innermost. When the class around
  has a callable of that name too, the receiver's is taken (`INFERRED`: types
  would decide) unless it takes fewer parameters than the call passes or the
  call hands over `this` (`buildString { emit(this) }` gives the receiver to
  the outer `emit`). `also` and `let` pass the value as `it` and have no
  receiver.
- **A receiver of no known type** — a parameter or a local the source gives no
  type and no typeable value — is an unknown receiver like the result of an
  unknown call: a method only one type of the project has, in a file the
  caller imports or its directory, is `INFERRED`. In Ruby and Swift, where
  every type of the module is in scope and no import says which, only when no
  other type answers to the name at all: no property or field of that name,
  no Ruby attribute declared without a `def` (`attr_reader :status`,
  `Struct.new(:headers)`, `def_delegators`), and not a name the language's own
  strings and collections have (`shift`, `gsub`, `sorted`). Not on a local
  whose type is one the project does not define: there only an extension
  written for that type can be meant (in Rust, a method of an `impl Trait for`
  that type; in Kotlin, of several declarations alike but for their source
  set — `expect` / `actual` — the one nearest the caller).
- **Overloads** (Java, Kotlin, Scala, C#, Swift, C++). Of several callables
  of one name written side by side, the call is of the one that can take it:
  the count of arguments against the parameters (defaults and varargs
  counted), the name an argument is passed under (Kotlin `named(b = "x")`, C#
  `retries: 3`, Swift's labels, which also tell `init(frame:)` from
  `init(name:)`), and the type of each argument the site shows — a literal's
  kind against `String` / `Int` / `Boolean`, a local's or a construction's
  type against a parameter typed by a class of the project (a subclass
  fits), the type the source writes for a name against the parameter's. An
  overload ruled out by any of these is not the one; of those left the best
  match is taken, one not marked `@Deprecated` / `[Obsolete]` before one that
  is, and the one found first when nothing decides. A constructor is named
  only when one is left (a Kotlin class's primary constructor, written in its
  header, competes with the secondary ones and is the class itself). The same
  comparison decides between a receiver's method and the class's around a
  lambda.
- **Arguments the site types.** For the choice among overloads an argument
  is: a literal (string, number, flag), a lambda (against a parameter of a
  function type, `Runnable`, `Action`), a class literal (against `Class` /
  `KClass`), a concatenation with a string, a comparison, `x.toString()`, a
  cast's type; a local, by its type or the type the source writes for it; a
  field, property or constant, by its declared type or its value's. When
  several overloads still fit alike, the one that takes exactly the arguments
  passed comes before one that needs a default or a vararg; overloads a base
  class adds under the name compete; and when nothing decides, **each
  overload that fits is linked and every one of those edges is `INFERRED`**:
  the call is of one of them (at most four are named).
- **Untyped receivers, by what is asked of them.** A parameter or local with
  no type and no typeable value is the one type of the project that answers
  every member used on it in its definition — a method or field of its own or
  of a base, in Ruby an attribute too — when at least two names that are not
  the language's own (`map`, `get`, `to_s`) are used and one type fits (or
  one that all the others derive from). `def call(env)` using `env.status`,
  `env.body` and `env.parallel?` is an `Env`; a name called must be callable
  (not in Ruby, where reading an attribute is a call). `INFERRED`: duck
  typing writes no type, and a library's type could answer too.
- **Elements of typed collections.** A local, parameter or field declared as
  a collection (`List<Foo>`, `Foo[]`, `[]Foo`, `[Foo]`, `list[Foo]`), or a
  function that declares it returns one, gives its element type to the
  variable of a loop over it (`for (x in xs)`, `for x in xs`, `for _, x :=
  range xs`, Java `for (var x : xs)`), to the first parameter of a lambda
  given to an iteration method (`xs.forEach { x -> … }`, `xs.map(x => …)`,
  Kotlin's `it`; `x.let { … }` has `x` itself), to `xs[0]` and to
  `xs.first()` / `xs.get(i)`. Go's `v, err := f()` takes `f`'s first result.
- **Chains of calls on a collection.** The walk along a path knows when what
  it holds is a collection of a type, and the name of the next method says
  what it gives: one that keeps the collection (`filter`, `sortedBy`,
  `toList`, `stream()`, `iter()`, `Where`, `OrderBy`, `ToList`, Ruby
  `select`) leaves it a collection of the same elements, one that takes an
  element (`first()`, `get(i)`, `find { … }`, `FirstOrDefault()`, Swift's
  `xs.first`) gives the element, and what an optional is unwrapped with
  (`unwrap()`, `orElseThrow()`, `.get()` after `findFirst()`) changes
  nothing. A mapping whose function is one expression is the collection of
  what that expression gives for an element: `xs.map { it.owner }`,
  `xs.map(x => x.owner)`, `items.stream().map(i -> i.boss())`,
  `dishes.Select(d => d.Chef)`, `planes.map { $0.pilot }`, Ruby
  `xs.map(&:owner)`, Python `[j.chief for j in jobs]`; `flatMap { it.kids() }`
  is the collection of the elements of what each gives. So
  `xs.filter { it.ok }.map { it.owner }.forEach { it.run() }` calls
  `Owner.run`, `items.stream().filter(…).findFirst().get().end()` calls
  `Item.end`, and a local assigned such a chain (`val owners = xs.map { …
  }`) is a collection to the loop over it. A mapping whose function gives
  something the walk cannot name (`xs.map { it.toString() }`, a block of
  several statements) is a collection of nothing known, never of the same
  elements; `first()` called on a collection is the library's method and no
  edge to the element's type. The element is the first parameter of the
  lambda, the second for Kotlin's `forEachIndexed` / `mapIndexed`; a Swift
  closure's parameters (`{ p in … }`, `$0`) and a C# `d => …` are names of
  the closure like every other language's.
- **What a wrapper holds.** A wrapper that answers for what it holds (`Box`,
  `Arc`, `Rc`, `Readonly`) is read as that type, as before. One that holds
  its value closed — `Option`, `Optional`, `Mutex`, `RwLock`, `RefCell`,
  `Promise`, `Future`, `CompletableFuture`, `Deferred`, and Rust's `Result`
  and C#'s `Task` / `ValueTask` (in those languages only: retrofit has a
  `Result<T>` of its own) — is the wrapper until it is opened: by `await`,
  Rust's `?`, an unwrapper (`unwrap()`, `expect()`, `get()`,
  `orElseThrow()`, `lock()`, `borrow()`, `.Result`, `.Value`), or the
  parameter of a lambda given to it (`opt.ifPresent { it.run() }`, `opt.map
  { it.owner }`). A method that keeps the wrapper (`map_err`, `ok_or`,
  `filter`, `ConfigureAwait`) leaves it closed; anything else called on a
  closed wrapper is the wrapper's own method (`is_some()`, `isPresent()`,
  `then()`, `Wait()`) and no edge. So `self.pool.lock().unwrap().get()` on
  an `Arc<Mutex<Pool>>` calls `Pool.get`, `open()?.stop()` on `fn open() ->
  Result<Conn, E>` calls `Conn.stop`, and `(await fetchDoc()).load()` on a
  `Promise<Doc>` calls `Doc.load`. A function's declared result is read
  through a wrapper too (`-> Option<Foo>` returns a `Foo`, closed), which
  it was not before. A local assigned a call of such a function is closed
  unless the value was opened where it is assigned (`let c = open();` is,
  `let c = open()?;` is not).
- **Maps and pairs.** A map declared as one (`Map<K, V>`, `HashMap`,
  `Dictionary`, `dict[K, V]`, `Record`, Go `map[K]V`, Swift `[K: V]`) has its
  values' type as its element, and records that it is a map: `m[k]`,
  `m.get(k)`, `getValue`, `getOrDefault`, `getOrPut` give a value,
  `m.values` / `.Values` is the collection of them, and `entries`,
  `entrySet`, `items` keep the map. Iterating a map gives its entries (in
  Python its keys), so a single loop variable over one, a lambda's one
  parameter, and `m.first()` are nothing known; a pair taken apart is its
  key and value (`for ((k, v) in m)`, `for k, v in d.items()`, `for (k, v)
  in &m`, `for (const [k, v] of m)`, `foreach (var (k, v) in m)`, `m.forEach
  { (k, v) -> … }`, Java's `m.forEach((k, v) -> …)`), and Go's `range` gives
  the value second. The same pair beside an index gives the element
  (`xs.withIndex()`, `xs.iter().enumerate()`, `xs.enumerated()`). The keys'
  type is recorded too: `m.keys` / `keySet()` is a collection of it, and the
  first of a pair taken apart (`for ((k, v) in m)`, `m.forEach((k, v) ->
  …)`) is a key; the first of a list's pair is the element (`forEach((x,
  i) => …)`), beside an index nothing. `xs.partition { … }` taken apart
  (`val (ok, bad) = …`) gives two collections of the elements, `xs.zip(ys)`
  (and Python's `zip(xs, ys)`) taken apart gives one of each, `xs.fold(init)
  { acc, x -> … }` (`Aggregate(seed, …)`, `inject(init)`, JS `reduce(f,
  init)`) is what `init` is and so is the accumulator, and
  `xs.associateWith { it.owner }` is a map whose values are what the lambda
  gives. A part of a tuple a callable returns as a literal of names (`return
  [copiedText, copy]`) is the definition of that name inside it when its
  type names no class, and a local holding it calls it (`copy(id)`,
  `INFERRED`).
- **What a declaration's type arguments bind.** A local, parameter, field
  or result written with type arguments (`Response<Contact> r`, `b:
  Crate<Owner>`, `fun execute(): Response<T>`) binds the type parameters of
  the generic type it names (`class Response<T>`): `r.body()` with `fun
  body(): T` is a `Contact`, and so is `r.value` with `T value`, an element
  of `r.all()` with `List<T> all()`, and a constructor's `val item: T`. A
  result written with the class's own parameter passes the binding on:
  `call.execute().body().getName()` on a `Call<Contact>` reaches
  `Contact.getName` through `Response<T> execute()`. Only a member of the
  class the bindings are for takes them (a member a base class declares
  does not, nor a method's own type parameter); a wrapper's argument is the
  type itself, as before. A local typed by its value carries the bindings
  its value's walk ends with (`val r = call.execute()` on a `Call<Contact>`:
  `r.body()` is a `Contact`). A type argument that is a collection binds
  its element too (`Call<List<Contributor>>`: `call.execute().body()` is a
  list of `Contributor`, `.get(0).login` reaches it). A member a generic
  base declares takes the bindings the base is written with: `class People :
  Store<Person>` makes `people.find()` (`fun find(): T`) a `Person`, through
  intermediate bases too (`class Crowd : Mid<Person>`, `class Mid<T> :
  Store<T>`), in Java, Kotlin, C#, TypeScript and Swift. And a loop over a
  local assigned a call that returns a collection (`val xs = repo.all();
  for (x in xs)`) has the element: the local's path ends at the callable,
  which the element step did not look through.
- **What a mapping's function gives, and lists of lists.** A lambda of
  several statements gives its last expression where the language makes
  that the value (Kotlin, Ruby, Rust, Swift) or what its `return`s give
  when they agree; a local the lambda declares is what it is assigned
  (`xs.map { x -> val o = x.owner; o }`). A function given by reference maps
  too: `map(Item::owner)`, `map(Item::getBoss)`, `map(::Item)`,
  `map(Item::new)`, Rust `map(Part::head)`, Swift `map(\.pilot)`. The walk
  counts lists of lists: `chunked`, `windowed`, `chunks`, `each_slice` give
  lists of the elements, `groupBy` / `GroupBy` / `group_by` a map of them,
  `flatten` / `SelectMany` takes one level off, so `xs.chunked(2).forEach {
  c -> c.forEach { it.run() } }` and `xs.groupBy { it.id }.values.forEach {
  g -> g.first().run() }` reach the element's `run`. `associateBy` /
  `ToDictionary` / `keyBy` key the elements (a map of them), `reduce` /
  `Aggregate` / `inject` give one. A closure inside another names the outer
  closure's parameter as the outer closure's (the inner parameter's type
  was looked up under the bare name).
- **Swift's implicit members.** `session.request(.status(301))` writes no
  type: `.status` is a static member of whatever the place asks for. The
  place types it: the parameter the argument is for (by label or position,
  on the overload the call is of), the type a declaration writes (`let e:
  Endpoint = .made(1)`), or the result of the function it is returned from.
  No type, no edge. It also says which overload a call is of: an argument
  `.status(…)` fits a parameter whose type has a static `status`, not one
  whose type has none (a protocol may get one from a conforming type, so it
  is neither). For that the overloads of a Swift method include the ones an
  extension of its type adds (`extension Session { func request(_ endpoint:
  Endpoint) }` beside `Session.request(_: any URLConvertible)`), the
  parameter's very type scores over one of its bases, and a trailing
  closure goes to the parameter that asks for no label, of a function type
  or of a type alias, before a labelled one.
- **The arguments of a Rust macro.** The grammar gives what a macro is
  called with as tokens, with no call in them, so `assert_eq!(handle_count(
  &pool), 2)`, `assert!(pool.count() > 0)`, `vec![make_pool(), make_pool()]`
  and `format!("{}", c.name())` named nothing. The arguments in `( … )` or
  `[ … ]` are parsed again as an expression, on their own, and the calls and
  constructions in them are placed where they stand in the file, a macro
  inside a macro too. Arguments that are no expressions (a `{ … }` body,
  `a => b` arms, a pattern) parse with an error and are left out, and so is
  the pattern of `matches!(value, Pattern)`.
- **A CommonJS module is what it assigns to its exports.** `require` gives
  `module.exports`, so `const Foo = require('./foo'); new Foo()` constructs
  the class `foo.js` assigns there, `make()` calls the function, and
  `Foo.create()` is that class's member; `exports = module.exports =
  createApplication` and a named function expression count the same. A
  module that assigns another one (`module.exports = require('./lib/app')`,
  a package's `index.js`) is that module: the import is a `re_exports`
  edge, and its names and what it is are looked up there. `exports.name =
  bound` passes a name on (`exports.authCallback = login`, `exports.response
  = res`). A module that only names its exports is called by none of this.
- **A test file's receivers.** `it('…', function () { app.use(function (req,
  res) { res.sendFile(…) }) })` runs at file level: `res` is a closure's
  parameter and `app` a module variable holding what `express()` returns,
  which no walk can type. Both are receivers the walk cannot name, as an
  untyped local is, and only a distinctive method name says what is called
  (`INFERRED`): the one callable of that name that is a method, or a
  function assigned to an object (`res.sendFile = function sendFile() {}`;
  one assigned to `exports` is the module's function, not a method), in a
  file in sight. In sight now includes what an imported module passes on:
  a test requires the package's entry, the entry re-exports `lib/express.js`,
  and that exports `response.js` under a name. Never on a variable holding a
  library's value (`http.createServer()` then `server.listen()`), and never
  by a name JavaScript's own arrays, strings and promises or Node's and the
  DOM's emitters and streams answer to (`once`, `pipe`, `concat`, `abort`):
  beside a project method of that name they say nothing.
- **Tuples taken apart.** A callable's result that is a tuple — `-> (A, B)`
  (Rust, Swift), `(A, B) Method()` (C#), `[A, B]` (TypeScript), `Pair<A, B>`
  / `Triple` (Kotlin), `tuple[A, B]` (Python), a Go function's results — is
  recorded part by part (`Def::rets`), and a declaration that takes it
  apart gives each name its part: `let (agent, clock) = setup()`, `var
  (client, probe) = Setup()`, `val (l, r) = two()`, `let (t, b) = split()`,
  `const [door, lock] = parts()`, `a, b = two()`, Go `a, b := both()`. A
  tuple is no one type: the result of such a function names nothing by
  itself (it named one of its parts, and the first name of a declaration
  that took it apart was the whole), except in Go, where `v, err := f()`
  takes `f`'s first result as before. A part written as a type alias
  (`type CopyFn = (text: string) => …`) is no class, so its name is a local
  of no type. A numbered field is a part too: a Rust tuple struct's
  (`struct Script(Arc<Mutex<State>>)`: `self.0.lock().unwrap().bump()`,
  `struct Tunnel(Box<dyn Transport>)`: `self.0.buffers()`), and one of the
  tuple a local holds (`let pair = setup(); pair.0.go()`, Swift `both.1`,
  C# `pair.Item2`, Kotlin `p.second` on a `Pair`).
- **Results that are type parameters.** A function that returns its own type
  parameter gives the type of the argument that binds it: `fun <T> pick(x:
  T): T` the argument's, `fun <T> head(xs: List<T>): T` its element's. A method that returns a type
  parameter its type binds to itself (`fun tag(x: Any): T` in `interface
  Taggable<T : Taggable<T>>`, Java `B<T extends B<T>>`) returns the type it
  was called on, so a builder chain keeps its type. A local assigned a call
  that is handed a type — one type argument (`mock<Foo>()`,
  `sp.GetRequiredService<IFoo>()`) or one class literal
  (`retrofit.create(Service::class.java)`, `typeof(Bar)`) — is that type
  (`INFERRED`), when the function called returns its own type parameter, or
  is a library's and is not named like something that wraps what it is given
  (`listOf<Foo>()`, `Task.FromResult<Foo>(x)`).
- **Anonymous classes** (Java `new Callback<T>() { … }`, Kotlin `object :
  Listener { … }`) are definitions that go by the type they implement and
  answer to no name: the method around constructs the type, the class
  `implements` / `inherits` it, and the names inside are looked up through the
  class and method around.

### Communities

`engine/src/community/` runs Leiden (local moving, refinement, aggregation, so
every community is connected) to maximise modularity at a resolution of 1
(`GRAPHLORE_COMMUNITY_RESOLUTION`, `--resolution` of `python -m
graphlore_engine build|cluster`: from 0.1 to 10, kept from the previous graph
when none is given), on a graph of the internal nodes whose edges are weighted:

| | weight |
|---|--:|
| `contains`, `method`, `defines`, `case_of`, `calls` | 1.0 |
| `inherits`, `implements`, `mixes_in`, `embeds` | 1.5 |
| an import of a file / of a definition | 0.7 / 0.4 |
| `references`, `uses`, `indirect_call` and the rest | 0.5 |
| × an `INFERRED` edge | 0.5 |
| × ends in the same directory / in different top-level directories | 1.25 / 0.6 |
| × test code to production code | 0.1 |

plus a tie of total weight 0.1 between each file and the other files of its
directory. External nodes take no part, and join the community most of their
neighbours are in. Then graphify's rules: an isolated node is its own
community, one over a quarter of the graph (at least 10 nodes) or one of 50 and
more with a cohesion under 0.05 is split by a second pass, ids are by size, and
a community is named after its most connected member, prefixed with the
directory when most members share one (`httpx: Response`).

Nodes are visited in the order of a hash of their id, so adding a node does
not reorder the rest, and the same graph gives the same communities on any
machine. A build starts from the previous graph's communities and repeats the
partition until a pass returns its own start (when graphify's splits make two
states alternate, it keeps the one closest to where it began, which a rebuild
from it keeps too); a first build settles the same way. Leiden starts from the
groups the communities were split out of, which graph.json keeps as
`graph.communities.parents`, and a split from the communities themselves.
Started from the split communities, as it was before, Leiden
merged the splits again (on zod 355 of 356), the cohesion rule split them
again a little differently, and settling stopped at its limit of seven
partitions on 11 of the 45 audit repositories and in a cycle on 4; it now
reaches a fixed point on all 45 (4.5 partitions on average, 5.2 before) with
the same communities by every measure below (averages over the 45: modularity
0.562 → 0.560, in the main directory 87.8% → 88.1%, test nodes in production
communities 7.6% → 7.6%, agreement with graphify 0.780 → 0.781; agreement with
the communities before 0.974). On kubernetes an update that changes the graph
settles in two partitions (2.2 s, 8.1 s before), and an update moves fewer
nodes to another community: 71 in all on the 45 (three seeded edits each),
192 before, when 13 of those updates ended in a cycle or at the limit. The previous ids are
kept by overlap, and a saved name stays while its community's members are the
same or a strict majority of both its old and new members; others are dropped
from `.graphlore_labels.json` (graphify's `.graphify_labels.json` is read when it is the only one), and the build says how many.

On the 31 audit repositories, against graphify's communities on its own graphs
(`benchmarks/compare_engines.py REPO --communities`, averages per repository):

| | graphify | native |
|---|--:|--:|
| communities | 90.6 | 94.6 |
| largest, % of the nodes | 10.0 | 11.1 |
| singletons, % of the nodes | 1.1 | 0.1 |
| median size | 8.3 | 11.6 |
| modularity on the plain graph | 0.67 | 0.60 |
| members in the community's main directory | 82.8% | 88.8% |
| test nodes in a mostly-production community | 20.9% | 9.4% |

(Engine 0.4.0, with the shared-state edges; 0.3.0 had 90.5 communities, 87.1%
in the main directory and 8.0% of test nodes mixed in.) The two partitions
agree with a normalised mutual information of 0.78 (0.62 to 1.0). The lower plain modularity is the price of the weights: the native
communities follow directories more closely (in 20 of the 31 repositories) and
keep tests apart from the code they test. The largest communities that the
size rule leaves whole are single files: express's `History.md` (298 headings
under one title) and express-mongoose-demo's minified jQuery (225 functions).

After a one-file change (two functions added) and `update=True`, 99.8–100% of
the nodes keep their community id on eight of the repositories (httpx,
retrofit, alamofire, guzzle, kotlinpoet, got, restsharp, cpr), and 99% to all
of the names saved for every community stay; before the settling above, 86–92%
of the ids stayed. The community step takes at most 173 ms on the audit
repositories, and 3–5 s on the 270,000 nodes of the Rust crates in
`~/.cargo/registry`.

### Incremental updates

Every build writes `<out dir>/cache/graphlore-native.bin`: each file's facts
with its size, modification time and content hash, for this engine version and
these build options. `update=True` reuses the facts of a file whose size and
modification time are unchanged (and older than the cache by two seconds), or
whose content hashes the same, and parses the rest. A cache from another
version or other options, or one that cannot be read, means a full parse.
`verbose=True` shows the time per phase.

Resolution is incremental too (`engine/src/resolve/trace.rs`, `reuse.rs`).
While a file's references are resolved, the engine records what it read: the
files whose facts it looked at, the keys it asked of the project-wide indexes
(a name looked up and not found included) and the import uses it noted. Every
build writes `<out dir>/cache/graphlore-resolved.bin`: each file's edges with
those reads, a print of each file (a hash of its facts, its scope and its node
ids) and a print of each key asked (what the index holds there). An update
takes a file's edges from there when its own print, the prints of the files it
read and the prints of the keys it asked are all unchanged, and resolves the
rest; another set of paths, other manifests or another engine resolves every
file. Communities and the passes over the whole graph (dispatch, HTTP,
resources, coupling) run every time. The caches of resolution are emptied at
each file but the bases of each type, which carry what working them out read,
so a cached answer hides no read from the file that takes it. An update writes
the graph a full build of the same tree writes, byte for byte:
`tests/incremental.rs` holds it on small projects (a file read by others, a
name defined elsewhere later), `benchmarks/incremental_check.py` with seeded
edits on whole repositories.

What a file reads of another is recorded as all of it or as its declarations
only (`trace::part`): the definitions, the references written in declarations
(bases, decorators, a declared result), the locals of classes and namespaces,
the imports and the file's other declaration facts, its scope and node ids
(`engine/src/resolve/decl.rs`). Looking up a type, its members and bases, a
function's signature or a module's names reads the declarations; following a
function body (typing what it returns when no result is written, the members
used on a local) reads all of the file. The declarations' print keeps each
position as its rank among the file's declaration positions: resolution
compares a file's positions only with one another, so a line added to a
function body, or a comment, moves every position after it and leaves the
print as it was. Such an edit resolves the file itself again and the files
that read its bodies; one that changes a declaration (a method added, a
signature, what a body without a written result returns) resolves every file
that read the file. `GRAPHLORE_REUSE_VERIFY=1` resolves every file and says
which of those whose resolution would have been reused came out otherwise:
none on the 45 audit repositories (four seeded edits each) or on kubernetes.
On the 45, the share of files whose resolution an update takes from the last
build went from 84% to 90–93% (`incremental_check.py`, edits of every kind).
With engine 0.5.82 (2026-12-04, `--edits 5`, 225 updates): every update
writes the graph a full build writes on all 45, and an update reuses the
resolution of 91% of the files on average (96% at the median; the least on
sinatra-warden, 40%, requests-scala, 44%, and clikt, 47%).

On kubernetes (13,989 files), after an edit of `pkg/kubelet/kubelet.go`, which
876 other files read:

| edit of `kubelet.go` | files resolved again | update |
|---|--:|--:|
| a line added to a function body | 126 | 24 s |
| a comment line added | 126 | 23 s |
| a method added | 876 | 53–61 s |
| before: any line added | 876 | 74 s |

| | full build | update, nothing changed | update, one file changed |
|---|--:|--:|--:|
| httpx (86 files) | 0.26 s | 0.11 s | 0.10 s |
| kotlinpoet (163) | 0.58 s | 0.34 s | 0.30 s |
| guzzle (168) | 0.86 s | 0.21 s | 0.26 s |
| retrofit (392) | 2.18 s | 0.68 s | 0.69 s |
| `~/.cargo/registry` (2,466 files, 270,000 nodes) | 19.2 s | 8.7 s | – |

What an update still spends is the whole-project part. On the crates that is
assembling and resolving (1.8 s and 1.6 s), communities (3.0 s; 5.0 s on a
first build, which settles from scratch) and writing a 250 MB graph.json
(1.3 s), while parsing drops from 8.5 s to 0.2 s.

### Build time

Files are read in parallel (rayon), and so are their references resolved:
each file's resolution is its own (`resolve_file`: the caches of one file are
emptied at the next, the bases kept across files carry what they read), so
the files are shared out among workers, each with a project of its own,
taking the largest first; the results go back to their files' places and are
put together in file order, so the graph is the same byte for byte with any
number of workers. A worker builds the indexes again before it starts (on
kubernetes 3 s and 0.7 GB each; the calling thread is a worker with the set
built before them), so there is one per thousand files to resolve, and no
more than the memory left holds: the engine measures its own set, reads what
the process can still take (`MemAvailable`, or a control group's limit) and
keeps room for the rest of resolution; the reply says when that took the
number down. An update that resolves a few hundred files has one
(`GRAPHLORE_RESOLVE_THREADS` sets the number, `GRAPHLORE_RESOLVE_TIMES=1`
prints each worker's time and every file over half a second).
A build's reply gives its peak memory (Linux), and with `verbose=True` the
resident and peak memory after each phase; a build the system killed for
memory says so and points here.
What a build holds is mostly each file's facts and the assembled graph: the
facts are cut to their contents and keep their seldom-set fields in a box,
nodes and edges stay typed until they are written, a node's id is kept once,
and free heap is handed back where much was let go. On a 4-core machine with
15 GB, elasticsearch (34,938 Java files, 5.1 million edges) builds in 196 s
at 9.0 GB, vscode in 133 s at 5.5 GB and roslyn in 201 s at 5.3 GB, with four
resolve workers; with one, vscode peaks at 4.2 GB where it took 10.6
([benchmark-polyglot.md](benchmark-polyglot.md#where-a-builds-memory-goes)).
`GRAPHLORE_TRACE_STATS=1` prints the time each step of reading a file took,
summed over the threads; on kubernetes most of it is the walk of the
references (`refs::read`), then the definitions and tree-sitter itself.
Reading a file asks for a node's child by field name and for a node's kind
all the time, and tree-sitter answers both by looking the name up anew at
every call: `parse::Fields::by_field` and `parse::Kinds::kind_str` look each
up once per language and thread, which halved the time spent reading. On
kubernetes a full build takes 67 s (117 s before: [benchmark.md](benchmark.md#scale-kubernetes)).

### Shared state and resources

Two definitions that never call each other still affect each other when one
writes what the other reads. The fact walk records, for every name and member
access, whether it is read or written (`engine/src/state.rs`); each language
says what its state is (`LanguageModule::state_defs`), and resolution keeps the
uses that name it:

| | state nodes |
|---|---|
| module / package level | Python assignments (capitals and literals: constants), JS/TS `let` / `var` / `const` (not `require` bindings), Go `var` / `const`, Rust `static` / `const`, C/C++ globals (not `extern`), Kotlin / Swift / Scala top level, Ruby `$x` and constants, PHP class constants |
| class level | Python class attributes, Java / C# / C++ / PHP static fields, Ruby `@@x`, Scala `object` members, C# / Swift / Kotlin / TS properties |
| instance | Python `self.x` and JS `this.x` first assigned in a method, Ruby `@x`, Java / C# / C++ / PHP / Scala / Rust / Go fields |

A write is an assignment, `+=` and the like, `x[k] = v`, `del x`, `x++`
(`EXTRACTED`), or a call of a mutating method (`append`, `set`, `clear`,
`push_back`, …, through `lock()` / `unwrap()` chains) on a variable that holds
a collection or a builder (`INFERRED`: only the name says so). A local hides a
variable of its name — a parameter, a declared local, and in Python and Ruby any
name assigned without `global` — but `local.field` is the field of the object
the local holds. A constructor setting its own object's fields builds it and is
left out.

Resources (`engine/src/resources.rs`) are what lies outside the program, by a
key written as a string literal: environment variables (`os.getenv`,
`os.environ[…]`, `process.env.X`, `System.getenv`, `env::var`, `ENV[…]`,
`$_ENV`, `getenv`), files (`open(p, mode)`, `fs.writeFileSync`, `os.ReadFile`,
`File.WriteAllText`, `fs::write`, `fopen`, a C++ `std::ifstream` /
`std::ofstream` / `std::fstream` declared with a file name, …), tables in SQL strings (`FROM` /
`JOIN` read; `INSERT INTO`, `UPDATE … SET`, `DELETE FROM` write; names a
`WITH` defines left out), event names (`emit` / `publish` write, `on` /
`subscribe` read; only when the project does both, and not for names every
stream or page emits) and cache keys (`localStorage`, Redis-like stores).
A data model names its table (`__tablename__`, Django `Meta.db_table`, `@Table`
/ `@Entity`, `[Table]`, Laravel `$table`, Rails `table_name`, an ORM base class,
EF `DbSet<T>`, `mongoose.model`, Fluent `schema`, GRDB `databaseTableName`,
Slick `Table[T](tag, "name")`, SeaORM `#[sea_orm(table_name = …)]`, ODB's
`#pragma db object table("people")`, sqlite_orm's `make_table("users", …)`), and a call through it (`User.objects.filter`,
`Post.create`, `user.save()`, `db.Items.Add`, `Todo.query(on:)`, `users +=
u` on a `TableQuery`, `storage.get_all<User>()`, `db->persist(p)`) reads or writes that table (`INFERRED`). GORM names the
model by the argument (`db.Create(&u)`, the `Model(&User{})` of a chain) and
the table by `TableName()` or its snake-case plural; Diesel by the `table!`
module a query starts at (`users::table`, a `dsl::*` import). SeaORM's `Entity` is the
macro's, so `cake::Entity::find()` names the table of its module's `Model`;
Quill's `query[Person]` names the class's. A resource is a node (`res_<kind>_<key>`) only when two
definitions or more touch it; the rest are counted in the build reply.

On the 31 audit repositories:

| | |
|---|--:|
| variables / constants / fields | 492 / 1,798 / 6,478 |
| `reads` (inferred) | 16,555 (691) |
| `writes` (inferred) | 2,333 (459) |
| resources shared by two definitions or more | env 21, table 8, event 10, key 2 |
| state written in one place and read or written in another | 1,095 |
| edges added | +16% |

Read by hand, 30 sampled reads were all right, 24 of 25 writes (the 25th a
C# object initializer setting a property of the class it names), and 29 of 30
edges to instance fields (the miss, a Go struct literal's key, is now left
out). The first samples found the rules above: a method named `delete` on an
HTTP client (`got.delete(url)`) is no write, a chain does not carry a write
past an unrelated call (`req.getHeader(…).replace(…)`), a constructor's own
fields are construction, `_` in Go is no variable, a `"Update own password"`
message is no SQL, and `data` / `close` / `click` are no shared events.

Builds take 15% longer (median of eight repositories against 0.3.0, −1% to
+27%): the walk keeps a stack of ancestors for these rules, as tree-sitter's
`parent()` walks down from the root again and cost twice that.

### Implicit coupling

A variable with a writer and a reader is not yet a finding: most of the time
one calls the other, and the call graph already says they belong together.
What it cannot say is the pair with no path between them. The engine works
that out when it builds (`engine/src/coupling.rs`), from the edges alone and
by the rules graphlore's `_shared_state` had:

- A state node counts when code in two files or more touches it and some
  definition writes it. Test code is left out (a test setting a global is how
  tests work) unless the state is test code itself.
- Each writer is paired with each other definition touching the state.
- A pair is joined when a path leads from one to the other, either way,
  within 6 hops, over `calls`, `indirect_call`, `dispatches_to`, `handles`
  and `http_calls`. A pair nothing joins is hidden.

The node gets `coupling`: `pairs`, `hidden`, and `listed`, rows of
`[writer, other, hops, forward]` with the hidden ones first (`hops` null;
`forward` says the path starts at the writer), at most 200 with the rest in
`left_out`. A hidden pair is also an edge, `couples_with`, from the
definition that sees the state to the one that writes it — the direction of
a call, from what depends to what it depends on — with the state in `via`,
`effect` (`both write it` / `the other reads what it writes`) and the site
where the source touches the state. At most 10 per state node, pairs across
files first; two definitions sharing several pieces of state get one edge
naming all of them. Community detection does not read these edges: they
repeat what `reads` and `writes` already weigh.

Dispatch is part of the path, so it has to be in the graph: a method written
for a method of its base, interface, trait or mixin gets a `dispatches_to`
edge from that method (`context: override`). The nearest base that declares
the name answers; a constructor is nobody's override; where a language tells
methods of one name apart by their parameters, the count has to agree, the
types as written too when either type has several such methods of the name
(`Serialize(object)` beside `Serialize(Parameter)`), and in Swift the labels,
which are part of the name (`request(_:didParseResponse:)` is not
`request(_:didCreateTask:)`). In
Rust the methods are those under each `impl Trait for Type`, whether or not
the project defines the type (`impl AsSendBody for &File`). Go gets none: an
interface is satisfied by shape, and an embedded type's method of the same
name is hidden, not dispatched to. Community detection does not read these
edges either: the type's `inherits` / `implements` edge already weighs them.

A Python `Protocol` is satisfied by shape too (PEP 544), and there the engine
does write the edge, as a guess with its evidence: a class that does not
derive from the Protocol and has **every** member it declares, each method
taking the Protocol's parameters by name and in order (more of them only if
optional), gets a `dispatches_to` edge from each of the Protocol's methods to
its own (`context: protocol`, `INFERRED`). A class with one of two methods, or
without the attribute the Protocol declares, gets none; neither does another
Protocol. Without it a call through a parameter typed with the Protocol ended
at the Protocol's `...` body, and the two classes that answer it had no
caller.

| | ureq | realworld-axum-sqlx | graphlore |
|---|--:|--:|--:|
| `dispatches_to` edges | 136 | 1 | 83 |
| state nodes with pairs | 10 | 4 | 126 |
| pairs / hidden | 68 / 57 | 72 / 69 | 1,232 / 1,081 |
| `couples_with` edges | 41 | 39 | 362 |

Measured 2026-11-22 with engine 0.5.77. The pass takes 7, 1 and 28 ms of
builds of 0.6, 0.1 and 2.3 s (graphlore's `_shared_state` gives the same rows from the engine's pairs and
from its own search, which `tests/test_engine.py` asserts on a small
project). Most pairs in a typed codebase are a struct's field written where
the struct is built and read where it is used; the limit per state node is
what keeps one such field from adding a hundred edges. Without an edge: a
static method that hides rather than overrides (the walk does not know a
method is static), and co-change, which graphlore reads from git
([concepts](concepts.md#files-that-change-together)).

On the 31 audit repositories (engine 0.5.77 against 0.5.76, each built by
both):

| | |
|---|--:|
| `dispatches_to` edges for a base's method | 1,350 |
| … Swift 419, Java 294, JavaScript 151, Rust 139, Kotlin 100, C++ 74, Python 68, C# 55, PHP 24, Scala 22, Ruby 3, TypeScript 1 | |
| state nodes with pairs | 343 |
| pairs / hidden | 3,694 / 3,060 |
| `couples_with` edges | 1,112 |
| edges of 0.5.76 missing or changed | 0 of 202,257 |
| nodes in another community | 0 of 56,623 |
| polyglot audit findings, new / gone | 0 / 0 |
| confirmed edges of graphify's lacking, rows worse than the baseline (`verify_graphify.py`: go/types, rust-analyzer and Roslyn on nine of the repositories) | 0 |

Sixty-five dispatch edges were read against their source, a few per
language. Two rules above came from that reading: Alamofire's `EventMonitor`
has dozens of `request(_:…:)` methods told apart by their second label, and
counting parameters linked each to every implementation (3,300 Swift edges
before the labels were asked, 419 after); RestSharp's test stub has two
`Serialize` methods of one parameter.

Neither kind of edge is given to community detection, and that is measured,
not assumed. With them at the default weight of an edge, over the same 31
repositories (`compare_engines.py --communities`, means per repository):

| edges weighed | communities | modularity | in the main directory | test nodes with production | NMI with graphify |
|---|--:|--:|--:|--:|--:|
| neither (what is built) | 2,844 | 0.585 | 85.9% | 9.5% | 0.768 |
| `couples_with` | 2,821 | 0.586 | 85.9% | 9.6% | 0.767 |
| override `dispatches_to` | 2,806 | 0.586 | 85.6% | 9.7% | 0.768 |
| both | 2,792 | 0.588 | 85.6% | 9.5% | 0.767 |

Nothing a reader would notice improves, and with the dispatch edges alone
26,667 of the 56,623 nodes land in a community of another id, which is what
saved community names are keyed by.

### Concurrency context

A variable written on one thread and read on another is the shared state a
race detector looks for, and Go, Java, C# and Rust write out where that
happens: `go func(){…}()`, `new Thread(…)`, `Task.Run(…)`, `thread::spawn(…)`;
`mu.Lock()`, `synchronized`, `lock`, `let g = m.lock()`; `unsafe { … }`. C and
C++ write it as library calls: `pthread_create(&t, 0, worker, arg)`,
`std::thread t(worker)`; `pthread_mutex_lock(&m)` … `pthread_mutex_unlock(&m)`,
`std::lock_guard<std::mutex> g(m)`, clang's `GUARDED_BY(mu)` ([section
66](engine-rules.md#s66)). The
engine reads those off the syntax (`engine/src/concurrency.rs`, the rules in
[engine-rules.md](engine-rules.md#s63)) and keeps them on the state edges as
extra keys, written only when set:

- `concurrent` (`goroutine` / `thread` / `task`) on a `reads` / `writes` edge
  whose site is written in a closure that runs elsewhere;
- `locked` when every site of the edge holds a lock (the lockset of Eraser,
  kept as one boolean, as RacerD's first abstraction does: some lock, not
  which). A lock taken around a `go func(){…}()` is not held in the
  goroutine;
- `unsafe` when a site is unsafe code (C#, Rust);
- `fresh` on a `writes` edge whose every site writes through a local that
  holds an object made in its function and handed nowhere yet
  (`h := new(Host); h.Port = 1`, `var b = new Box(); b.A = 1`), until the
  local is used as a value or inside a spawn;
- a `spawns` edge (`context` = what runs it) from a definition to the
  function it hands to a spawn or calls in a spawned closure, beside the call
  edge. Community detection does not read it;
- on a state node, `sync` when its declaration's type synchronizes itself
  (`mutex`, `atomic`, `channel`, `concurrent`, `once`, `thread_local`,
  `volatile`) and `guarded_by` for Java's `@GuardedBy("x")`.

`graphlore_race_candidates` reads them: a state written somewhere, touched
from another thread (a site in a spawned closure, or a definition a spawned
function or a web handler reaches within 4 calls) and not always under a
lock, with no `sync` and no `guarded_by`; a `fresh` write does not count.
A field one definition alone
touches is left out unless that definition runs beside itself (a site in a
spawned closure, a request handler): a callback's own flag is not shared. It
answers with leads to confirm, not races found.

| | resty (Go) | retrofit (Java) | RestSharp (C#) | ripgrep (Rust) |
|---|--:|--:|--:|--:|
| state edges | 2,327 | 857 | 2,631 | 2,530 |
| … `locked` | 388 | 16 | 12 | 12 |
| … `concurrent` | 14 | 0 | 4 | 0 |
| `spawns` edges | 79 | 6 | 5 | 1 |
| state nodes with `sync` | 42 | 21 | 5 | 18 |
| `guarded_by` | 0 | 4 | 0 | 0 |
| … `fresh` (writes) | 62 | 2 | 6 | 0 |
| race candidates | 5 | 0 | 0 | 0 |
| … before `fresh` and the one-definition rule | 12 | 2 | 0 | 0 |

Measured 2026-12-12 with engine 0.5.87, on shallow clones of each
repository's default branch; each build took 1.0 to 5.0 s. Twelve `locked`
edges, eight `concurrent` edges, ten `spawns` edges and ten `fresh` edges
were read against their source, a few per repository, and each said what the
code does (a `defer c.lock.RUnlock()` at the top of `Client.R`, RestSharp's
`[MethodImpl(MethodImplOptions.Synchronized)]`, ripgrep's
`self.inner.compiled.write()` guard held to the end of its loop body,
resty's `cc := new(Client); *cc = *c` before `cc.isClosed = false`). Against
engine 0.5.86 no edge or node of the four graphs went missing or changed
(74,783 edges, 19,396 nodes) and no node moved to another community; what is
new is the keys above and the `spawns` edges, and an update still writes the
graph a full build does (`incremental_check.py`, five edits each).

The candidates are leads, and on these four none was a race on reading. The
first reading gave twelve in resty and two in retrofit, and two rules came
from them. Six of resty's were a `Host` that `WeightedRoundRobin.Refresh`
fills in after `hc := new(Host)`, a copy nothing else sees yet, published
under the lock: that is `fresh`. retrofit's two (`CallCallback.terminated`,
written and read by `onResponse` alone) are why a field one definition
touches counts only when that definition runs beside itself. The five left
in resty are `MultipartField`s written before the `go func()` that reads
them, which the `go` statement orders: the engine does not read what happens
before a spawn. Also without an edge: which lock is held, a lock its caller
took, a callback a library runs on another thread without a spawn written in
the code (an executor field named `service`, a `Runnable` class, `extends
Thread`), a fresh local reassigned later and aliases. The other languages
are read since then, below.

resty's `locked` count was 382 before a release on a path that leaves (`if
err != nil { mu.Unlock(); return err }`) stopped ending the lock for the
statements after it: the six edges it added were each read against the
source. In C and C++:

| | nginx (C) | leveldb (C++) | cpr (C++) | hiredis (C) | cJSON (C) |
|---|--:|--:|--:|--:|--:|
| state edges | 40,115 | 3,825 | 4,564 | 1,671 | 1,110 |
| … `locked` | 772 | 176 | 127 | 0 | 0 |
| `spawns` edges | 1 | 2 | 21 | 0 | 0 |
| state nodes with `sync` | 55 | 41 | 15 | 0 | 0 |
| `guarded_by` | 0 | 44 | 0 | 0 | 0 |
| race candidates | 51 | 0 | 41 | 0 | 0 |

Measured 2026-12-13 with engine 0.5.87. nginx's one spawn is its thread
pool (`ngx_thread_pool_init` → `ngx_thread_pool_cycle`); its workers are
processes, and a task's handler, which `ngx_thread_task_post` runs from a
struct field, is not read. Its first reading put `ngx_time_update`'s writes
at the top, unlocked: they are under `if (!ngx_trylock(&ngx_time_lock))
return;`, and the thread pool's queue under `if (ngx_thread_mutex_lock(…) !=
NGX_OK) return NULL;`, which is why such an `if` holds its lock after it.
What is left there is reached through `ngx_notify(ngx_thread_pool_handler)`,
a callback the event loop runs, which the walk of 4 calls follows as if the
thread ran it. leveldb's background work is started through
`env_->Schedule(&DBImpl::BGWork, this)`, a callback the engine does not read
as a spawn, so none of its state is reached from a thread.

The seven other languages ([section 68](engine-rules.md#s68)) start
threads and hold locks with library calls handed a closure: Python
`threading.Thread(target=f)` and `with lock:`, Kotlin `thread { … }` and
`lock.withLock { … }`, Scala `Future { … }` and `synchronized { … }`, Swift
`queue.async { … }`, `Task { … }` and `defer { lock.unlock() }`, Ruby
`Thread.new { … }` and `m.synchronize { … }`. An asyncio task (and a Swoole
coroutine) shares its thread with every other: its context is `coroutine`,
which the race candidates do not count as another thread. A Swift actor's
property is `sync: actor`. JavaScript and PHP threads share no memory, so
their spawns and locks are on the edges and their state is never a candidate:

| | apscheduler (Python) | okhttp (Kotlin) | castor (Scala) | Alamofire (Swift) | puma (Ruby) | piscina (JS/TS) | amphp/parallel (PHP) |
|---|--:|--:|--:|--:|--:|--:|--:|
| state edges | 1,171 | 13,628 | 26 | 3,364 | 2,724 | 560 | 158 |
| … `locked` | 6 | 608 | 9 | 41 | 80 | 0 | 0 |
| … `concurrent` | 3 | 11 | 0 | 55 | 29 | 0 | 1 |
| `spawns` edges | 7 | 27 | 0 | 92 | 88 | 0 | 1 |
| … `fresh` (writes) | 6 | 31 | 0 | 29 | 0 | 1 | 0 |
| state nodes with `sync` | 4 | 112 | 4 | 8 | 15 | 0 | 0 |
| race candidates | 1 | 20 | 0 | 19 | 55 | 0 | 0 |
| left out as `cooperative` / `shared_nothing` | 44 | 0 | 0 | 0 | 0 | 0 | 7 |

Measured 2026-12-13 with engine 0.5.87. Against the build before, only
`spawns` edges were added, and resty, RestSharp and ripgrep did not change.
Read against the source, a few per repository: okhttp's `toEvict.withLock {
… }`, puma's `with_mutex do … end` (its own wrapper of `@mutex.synchronize`),
Alamofire's `lock.around { … }` inside `Protected`, castor's `synchronized`,
apscheduler's `with self._lock:` and `tg.start_soon(…)`, amphp's
`$runtime->run(function (…) { … })`. Alamofire's top candidate, `Request.error`,
is a computed property whose setter writes through `Protected`'s lock: the
engine reads the property, not the store behind it.

A lock taken somewhere other than the site counts too ([section
70](engine-rules.md#s70)): a call made under a lock is `locked`, and what a
function only ever called so touches holds it (`caller_locked`); a function
that runs a closure it takes under its own lock (`Protected.write { … }`,
puma's `with_mutex`, Ruby's `@m.synchronize { yield }`) makes what the
closure touches `locked`. The race candidates go from 19 to 8 on Alamofire
and from 55 to 51 on puma; on the others they do not change.

A method call says what it is called on ([section
71](engine-rules.md#s71)): `receiver: "new"` when the object was made just
before it (`Builder().parse(s)`, a chain on one, a fresh local, what a factory
such as `newBuilder()` makes), `receiver: "self"` when it is the caller's own.
A builder method only ever called so touches a builder no other thread sees,
and its fields' accesses do not count (`confined`). In Kotlin a name written
alone as an argument is now read as the value it is, never a function
(`append(host)` beside `fun host(h)`), and a named argument's label as no value.
On okhttp the candidates go from 20 to 18; the rest of the builders are still
reached through locals assigned from a factory, which the engine does not read.

A write through a local that holds a new object is `fresh` in these
languages too ([section 69](engine-rules.md#s69)): `new T(…)` in JavaScript,
PHP and Scala, a literal, and in Python, Kotlin and Swift a call `T(…)` of a
class of the same file or of a name in CapWords. A local used inside a
closure written after it (in every language) is no longer fresh, since the
closure can run once the object has been handed on. Ruby writes a field
only through its own methods (`b.n = 1` calls `n=`), so nothing there is
fresh. The candidates above did not change: okhttp's `HttpUrl.Builder`
fields are written fresh in `newBuilder()`, and also through `this` in the
builder's own methods, which a local cannot say.

### HTTP routes and requests

A frontend's `fetch('/api/v1/users/42')` and the FastAPI handler it reaches
are joined by nothing in the code: no call, no import. The engine reads both
ends and links them. Each language module reads its frameworks' routes
(`engine/src/http/`), after the rules of graphlore's `routes.py`:

| | routes | requests |
|---|---|---|
| Python | FastAPI, Flask, Sanic, Quart, Litestar, Django, Starlette (`Route` / `Mount` tables) | `requests`, `httpx`, `aiohttp` (and clients with a `base_url`) |
| JS / TS (and Vue `<script>`) | Express, Fastify, Koa, Restify, Polka, NestJS | `fetch`, axios (and `axios.create({ baseURL })`), generated SDKs (`client.get({ url })`), jQuery, Angular `HttpClient`, `EventSource`, supertest |
| Java / Kotlin | Spring, JAX-RS, Ktor | Feign, `@FeignClient` / `@HttpExchange` / `@RegisterRestClient` interfaces, Retrofit, `RestTemplate`, `WebClient` / `RestClient`, MockMvc, RestAssured, the Ktor client |
| C# | ASP.NET Core controllers, minimal APIs | `HttpClient` |
| Go | gin, echo, chi, gorilla, net/http | `http.Get`, `http.NewRequest`, resty |
| Rust | axum, actix-web, Rocket | reqwest, ureq |
| Ruby | Rails `routes.draw`, Sinatra | HTTParty, Faraday, rack-test |
| PHP | Laravel, Symfony | Guzzle, Laravel `Http::`, Laravel test requests |
| Swift | Vapor | Alamofire |
| Scala | cask, http4s | requests-scala |
| C++ | cpp-httplib, Crow, Drogon | a cpp-httplib `Client`, cpr |
| C | CivetWeb, Ulfius, Mongoose, libonion | libcurl |

Unlike `routes.py`, the engine joins a route's path across files. A router has
a prefix of its own (`APIRouter(prefix="/users")`, `Blueprint(url_prefix=…)`,
`express.Router()`), is mounted under another with one (`include_router(r,
prefix=settings.API_V1_STR)`, `app.use('/api', require('./users'))`,
`register_blueprint`, Fastify `register`), or under a global prefix
(`app.setGlobalPrefix('api')`). A prefix written as a name is read through
resolution: `settings.API_V1_STR` is the value of the class attribute of the
`Settings()` that `settings` holds. Routers can also be groups bound in a
function (`v1 := router.Group("/v1")`), a function's parameter that each call
mounts (`addUserRoutes(v1)` with `func addUserRoutes(rg *gin.RouterGroup)`), the
router a function builds (axum `.nest("/api", users::router())`, actix
`.configure(routes)`), or a route file (Laravel's
`Route::prefix('api')->group(base_path('routes/api.php'))`). A prefix whose
value is unknown is written as a parameter (`/{API_PREFIX}/users`) and the
route says `prefix_unresolved`.

Handlers: a decorated function or an annotated method is its own handler; a
name (`users.login`, `[UserController::class, 'store']`, Rails
`"articles#index"`) is resolved, from the scopes only; a lambda that makes one
call (`post { users.register(ctx) }`, `(req, res) => ctrl.show(req, res)`) is the
method it calls; any other inline function is the definition around it.

A request is linked when its URL is the project's own: a path (`/api/users`),
a relative one (`"todos"` through an `HttpClient` whose base address the code
does not say), or `localhost`; an unknown leading part (`${API_URL}/users`) is
taken for the base. A URL a function holds in a local `const`
(`const path = 'http://localhost:5001/books'; axios.get(path)`) is read through
it; a `let` or `var`, and a constant at module level, are not. In a Vue
component the requests of its `<script>` are read, not the template's
expressions. Paths are compared segment by segment, every parameter
form (`{id}`, `:id`, `<int:id>`, `[id]`, `*`) one wildcard. The best candidate
has the most segments that match as text, then parameter against parameter
(a template hole `${id}` counts as a parameter); a tie goes to the route
nearest the request in the tree. An exact match with a known method is
`EXTRACTED`; a value against a parameter (`/users/7`), an unknown method or
base, and several candidates are `INFERRED`. Requests in test code are not
linked, only counted (`report.http.test_calls`), as are those to another host
(`external`) and those whose URL the source does not spell out (`dynamic`).

On the 31 audit repositories:

| | |
|---|--:|
| route nodes | 830 |
| `graphlore_routes` rows found as routes | 2,375 of 2,376 |
| … with a longer path (a prefix from another file or a group) | 69 |
| … with a closure in a variable for a handler (named by the function around it) | 60 |
| production requests / linked | 67 / 37 |
| requests in tests (counted) | 2,797 |

The links, read one by one: fastapi-template's generated SDK, 23 requests to
the 23 handlers; kotlin-spring-realworld's six Feign methods to their Spring
handlers; todoapi's Blazor and BFF `HttpClient`s, 7 of 9 (the other two reach
routes `MapIdentityApi` adds at run time); gin-examples' browser
`EventSource('/stream/' + id)` to the Go handler in the same example. Builds
take 7% longer than with engine 0.4.0 (median of ten repositories, best of
three each; −6% to +30%, the +30% of express not seen again in its per-phase
times). Outside
the engine's sight: prefixes set in configuration (ASP.NET
`ApiRoutePrefixConvention`, Spring `server.servlet.context-path`), routes a
framework adds (`MapIdentityApi`, `devise_for`), named-route helpers (Rails
`*_path`, Symfony `path('name')`), template links (`href`, `action`), and
GraphQL / gRPC.

### Spans alone, and the search kernel

Two calls serve graphlore outside a build (engine 0.5.80):

- **`definition_spans(src, rel)`** is `file_spans` without reading the rest of
  the file's facts (references, requests, test regions): the parse and the
  definition walk only. C++ still reads them all, because whether a
  declaration is a misread variable (`Def::unspanned`) depends on the
  function's locals. On the 5,073 source files of the 45 audit repositories
  the two give the same spans on every file, and `definition_spans` takes
  15.0 s against `file_spans`' 73.9 s. graphlore's span engine uses it where
  Python tree-sitter is missing. Where Python tree-sitter is there,
  `spans.py`'s own reader stays: it took 12.3 s on the same files, faster per
  language than the engine's but for Kotlin (0.77×), C# (0.81×), C, Python
  and Scala (about even); C++ is 2.8× slower on the engine's full path.
  Both spend most of the time in tree-sitter's C parser.

  The two readers disagreed on 45 of those files. Each case was read against
  the source and fixed on the side that was wrong:

  | Files | What | Right | Fix |
  |---|---|---|---|
  | fastapi-template `deps.py` | Python 3.14's `except A, B:` | engine | `spans.py`: source the running `ast` cannot parse takes the engine's spans (its Python rule equals `ast` on all 84 files of httpx and fastapi-template) |
  | cJSON (2), leveldb `db_bench.cc` | `void *(CJSON_CDECL *allocate)(…)`, `void (Bench::*method)(…)` fields | engine | `spans.py`: in a `parenthesized_declarator` a declarator comes before an `ERROR`, the engine's order |
  | leveldb (8), cpr | `Env::~Env() = default;` out of a class | engine | `spans.py`: its grammar reads an assignment there; read as the definition it is |
  | cpr `api.h` | `std::function<R(T)> execFn{[…](T p) { … }};` | engine | both: a `function_definition` with a bare name and one lambda for a body is a variable (`braced_initializer`) |
  | leveldb (2) | `std::thread background_thread(PosixEnv::Entry, this);` | `spans.py` | engine: a `this` among the "parameters" makes a misread variable, the qualified name an `indirect_call` |
  | kotlinpoet `Util.wasmJs.kt` | `internal external interface RegExpMatch { … }` before another `internal external` declaration | `spans.py` | both: `external` among a declaration's modifiers is blanked (`blank_kotlin_external`, `_blank_kotlin_external`) |
  | restsharp (29) | C# 14 `extension(RestRequest request) { … }` | `spans.py` | engine: the block, which its grammar (tree-sitter-c-sharp 0.23) reads as a constructor named `extension`, is a scope only (`Def::block`): no node, its members the class's (`BodyExtensions.HasFiles`), its parameter a local they see |

  The native graphs of 42 of the 45 repositories are unchanged by these
  fixes. kotlinpoet gains `RegExpMatch` and the edge from `RegExp.exec` to
  it; leveldb loses two false `background_thread` definitions for an
  `indirect_call` to the function the thread runs; restsharp loses its 31
  `.extension()` nodes, and the 194 members of the blocks lose the
  `extension` in their ids, with every `calls`, `reads` and `writes` edge
  they had (the block's own reference to its receiver type now leaves from
  the class). One file still differs: in restsharp's
  `ResponseThrowExtension.cs` the engine's grammar cannot read a generic
  block (`extension<T>(RestResponse<T> response)`) and ends the class a
  line early.
- **`SearchKernel`** (`src/search.rs`, `KERNEL_ABI = 1`) is the port of the
  built-in search's kernel, `search.py`'s tokenizer and BM25F loop, which
  graphlore uses in place of its Python reference when the engine is
  installed. `tests/fixtures/search_golden.json` is the contract: the same
  terms, and scores equal to the bit (Python computes every logarithm, the
  loop keeps Python's order of operations). On every file of the 45
  repositories (8,892) the two tokenizers give the same terms, and BM25F
  gives the same scores in the same order on real indexes. Tokenizing is
  about 2.5× faster (4.3 s against 10.5 s with a cold term cache) and
  scoring about 1.4×; a whole index build (0.7–0.9 s) or a query
  (0.3–2.5 ms) does not show it, since reading the definitions dominates the
  build and Python's term cache makes repeated words cheap.

### graph.json and the graph algorithms

The third audit set's large graphs (vscode 503k nodes and 2.4 million edges,
roslyn's graph.json 1.4 GB) moved three more things into the engine, each
measured before it stayed (engine 0.5.86):

- **`load_json(path)`** reads graph.json for `graph._load_graph`. Read as
  one string, a graph with any character outside ASCII is held at four bytes
  a character before its first object exists: roslyn's peaked at 8.2 GB and
  took the audit's container with it. The engine parses through a buffer
  (serde_json's streaming reader building the Python objects as it goes) and
  makes one object of a string met again, ids and relations above all:
  roslyn's graph peaks at 1.35 GB and stays at 1.28 GB (2.9 GB before), in
  13 s (15 s). On the 49 graphs of the audit sets it equals `json.loads`,
  key order and floats included; it reads an integer beyond 64 bits as a
  float, which no graph holds. ijson (4.4 GB at the peak and after) and
  orjson (no room under a 13 GB address limit) were measured too.
- **`pagerank`, `betweenness` and `dominators`** (`src/algo.rs`) are ports
  of `algorithms.py` that keep Python's order of operations, so that their
  answers are equal to the bit (`tests/test_engine.py`, on 30 seeded random
  graphs). On vscode PageRank takes 7.9 s (29.6 s), betweenness 9.4 s
  (57.5 s, its sources walked in parallel and added in order), dominators
  3.5 s (7.3 s). Strongly connected components and the bridges' cut
  structure were ported too and dropped: numbering the nodes for the engine
  is a pass over every edge in Python, and an algorithm of one pass gains
  nothing (5.2 s against 3.4 s, 6.3 s against 6.2 s).
- **Spans** stay where they were. On every file of the 50 audit
  repositories that the engine reads (113,819), `definition_spans` was
  1.1–1.5× faster than `spans.py`'s tree-sitter walk in most languages and
  slower in Rust and C++ (0.6×): both spend most of the time in tree-sitter's
  parse (181 of 245 ms on roslyn's largest C# file). The two disagreed on 92
  files besides Python's, which `spans.py` reads with `ast`: 31 of webpack's
  parser fixtures that are not JavaScript (`function null() { }`), 35 C#
  files of roslyn and restsharp in C# 12–14 syntax that the two grammars
  recover from differently, 24 Rust files with items under
  `#[cfg(feature = …)]`, which the engine reads with every feature off when
  it is given none, and 2 C headers; they were not chased further, since the
  engine's spans do not replace `spans.py`'s. Where a tool spends its time
  on spans on a large repository is the span cache: 4,096 files, so a
  repository of 17,000 parses every file again for each tool.

## Compared with graphify on 31 repositories

`benchmarks/compare_engines.py` builds both graphs of a repository, pairs
graphify's code definitions with the native ones (same file, definition line
and bare name), and compares the edges between paired definitions (imports as
file pairs). The native graph has definitions graphify folds into the one
around them (a function nested in a method, the setter beside a getter of the
same name); an edge from one of those is compared as an edge from the paired
definition it belongs to, as graphify records it. On the 31 repositories of the
[polyglot audit](benchmark-polyglot.md) (graphify 0.9.111, engine 0.5.62,
measured 2026-11-21), as native / graphify edges and the share of graphify's
that the native graph has too:

| Language | same definition | imports (file pairs) | calls | bases | type references |
|---|--:|--:|--:|--:|--:|
| Python | 100% | 212 / 219 (96%) | 2,976 / 834 (94%) | 73 / 62 (100%) | 546 / 494 (93%) |
| JavaScript | 93.5% | 250 / 305 (59%) | 1,047 / 2,058 (37%) | 1 / 1 (100%) | 99 / 0 |
| TypeScript | 99.4% | 527 / 634 (83%) | 793 / 687 (98%) | 25 / 20 (100%) | 1,093 / 156 (94%) |
| TSX | 99.7% | 253 / 316 (80%) | 435 / 456 (95%) | – | 51 / 4 (100%) |
| Go | 100% | 538 / 950 (47%) | 6,769 / 3,167 (100%) | 19 / 14 (100%) | 914 / 355 (100%) |
| Java | 100% | 1,112 / 1,010 (100%) | 5,760 / 5,123 (85%) | 415 / 168 (94%) | 4,245 / 1,930 (98%) |
| Kotlin | 99.4% | 368 / 333 (95%) | 4,616 / 2,108 (68%) | 96 / 56 (93%) | 1,466 / 673 (94%) |
| Scala | 100% | 2 / 0 | 77 / 20 (50%) | 21 / 22 (95%) | 48 / 32 (100%) |
| C# | 92.9% | 338 / 280 (29%) | 3,472 / 2,467 (97%) | 92 / 86 (99%) | 1,667 / 929 (96%) |
| Rust | 93.3% | 314 / 370 (75%) | 2,101 / 853 (86%) | 53 / 41 (93%) | 1,621 / 895 (88%) |
| Swift | 95.9% | 174 / 166 (0%) | 5,615 / 2,141 (83%) | 190 / 164 (100%) | 1,751 / 580 (79%) |
| C | 100% | 89 / 77 (99%) | 864 / 791 (100%) | – | 439 / 130 (100%) |
| C++ | 98.7% | 215 / 228 (93%) | 987 / 281 (57%) | 30 / 5 (100%) | 698 / 234 (93%) |
| C/C++ headers | 91.4% | 164 / 172 (95%) | 426 / 348 (87%) | 12 / 12 (92%) | 816 / 312 (89%) |
| Ruby | 99.7% | 42 / 0 | 455 / 375 (69%) | 47 / 15 (93%) | 71 / 0 |
| PHP | 80.6% | 509 / 505 (100%) | 8,936 / 6,140 (90%) | 65 / 60 (98%) | 1,610 / 213 (100%) |
| **All** | **94.4%** | **5,107 / 5,565 (76%)** | **45,329 / 27,849 (85%)** | **1,139 / 726 (97%)** | **17,135 / 6,937 (94%)** |

⁶ Swift's type references are engine 0.5.44's, which reads the type of a
stored property (62% before; see [the second set](#a-second-set-of-repositories)).

Of the native calls, 13,000 (29%) are `INFERRED`, against 47% of graphify's.
A type reference counts as found when the native graph states it another way:
graphify writes a type a method uses on the method's *class* and a
construction as a `uses` edge, the native graph an edge from the method and a
`calls` edge to the class (the references column was 90% before the
comparison read those as the same statement).
(Engine 0.5.42 had 44,960 calls in this table and the same 85% of graphify's;
the C++ row was 29% before the comparison folded a definition written out of
its class into the declaration graphify hangs its calls on, footnote ⁴.)
(Engine 0.5.37 had 44,556 calls in this table; the 404 more are C# 427,
Rust 49, Kotlin 33, Swift 8 and JavaScript 112 fewer, the last in the
vendored bundles whose one-letter names 0.5.40's scopes no longer take for
file-wide: 41% of graphify's JavaScript calls from 43%.)
That share was 20% before engine 0.5.5: a call of an overloaded name that the
arguments do not decide used to be an `EXTRACTED` edge to the first overload,
and is now an `INFERRED` edge to each overload that fits (999 calls, with
the edges to the other overloads). The share of graphify's calls found has
moved little since 0.5.2 (84.1% to 84.3%) while the native graph gained some
3,700 edges: most of what these versions add — a call through a Kotlin `val`
typed by its value, through a chain's results, through an element of a typed
collection, to the constructor the arguments are for — graphify does not have
either. Nor does this table see a call that moved from one overload to
another of the same name: 0.5.4 moved 1,175 of them (742 in Kotlin, 288 in
Java, 109 in Swift, 33 in C#).
Engine 0.5.6 (chains of calls on a collection, a property typed where it is
declared, closure parameters in Swift and C#) gives the 31 graphs 144 more
calls (most in ktor-realworld's tests, through `appRule.http.createArticle()`,
in kotlinpoet and in alamofire), and 479 more `reads` and 46 more `writes`
of fields reached through an element or a typed property
(`response.error.code`, `x => x.TargetId`); 12 edges are gone. Those were
read: ten named a method or property of alamofire's `Request` where the name
was a closure's parameter (`{ response, completionHandler in
handler(response) }`), two moved to the extension function the call is of.
The chains themselves are a small part of it: these repositories mostly
loop over a collection or call one method on an element, which 0.5.5
already followed.
Engine 0.5.7 (what a wrapper holds) adds 191 edges and drops 2: most are
C#, where `var x = await client.ExecuteAsync(r)` was never typed (a C#
declarator names its value with no field, and only a call was looked for)
and a generic class whose base is the plain one of its name
(`RestResponse<T> : RestResponse`) reached no base at all: 141 more `reads`
in restsharp, 31 more `reads` / `writes` in aspnetcore-realworld. The Rust
unwrap chains of these repositories are mostly on library types
(`uri.authority().unwrap()`, `res.headers().get(…).unwrap()`), so they add
14 calls in all. Of the two edges gone, one was a guess on a name
(`ret.extensions_mut()` on an `http::Response`, linked to ureq's own
`Request`) and one moved to the definition the call is of.
Engine 0.5.8 (maps and pairs) changes 10 edges: kotlinpoet's
`constructorProperties[param.name].emit(…)` calls `PropertySpec.emit`
where a guess by name linked `ParameterSpec`'s, ureq's `proxy.map(|p|
p.username())` moves from a function of `util.rs` to `Proxy.username`, and
two edges of got are gone that named a function defined in another loop
for a destructured loop variable of the same name. The maps of these
repositories that hold project types are mostly looked up by key once, or
not walked at all.
Engine 0.5.42 closes what 0.5.40's scopes left open. The module pattern
`var Dataset = (function () { function Dataset() {} return Dataset })()`:
the function written in the closure is what the declaration names, so the
scope around knows it by that name (`Def::returned_out`) and the
declaration is no local; with it, a function assigned to a function as a
member (`Dataset.extractData = function () {}`, `assigned_member`).
typeahead.js in alamofire's documentation assets has its `new Dataset()` /
`new Input()` and `Input.normalizeQuery()` again, in each of its two
copies, where 0.5.40 had linked one copy to the other. A function declared
with a type (`const firstLookup: LookupFunction = () => {}`) makes no local
that hides the function where it is passed as a value (got, 3 edges). And
RSpec: a bare name in `shared_examples 'a request method' do … end` that no
block around it declares is the `let` of the block that includes the
examples (`it_behaves_like 'a request method'`), when every including place
gives the same `let` — faraday's adapter examples reach `request_stub`,
`conn_options`, `conn` and `remote` (5 edges; 2 guesses by a method's name on
what is now a `let` whose result is not typed are gone). The vendored
bundles gain 423 edges from members assigned to functions.
One change was measured and not kept: when a receiver has a project type
and no member of the name asked, the engine links the one extension of that
name in sight, `INFERRED`, whatever type it is written for. Refusing it
unless the extension's type is the receiver's, a base of it, or a library's
type the receiver could implement removed 207 edges on the audit
repositories, and the sampled ones were all right
(`client.BuildUri(request)` on a `RestClient`, written for `IRestClient`;
`FunSpec.getterBuilder().strictfp()`, written for `FunSpec.Builder`;
`Properties::class.toTypeSpecWithTestHandler()`, written for `KClass<*>`):
the type the walk gives a receiver is the declared or constructed one, not
exact enough to refuse by.
Engine 0.5.41 is Ruby's: a class opened in several files has, in each of
them, what any opening mixes in or extends (`reopened_base_member`), and a
class written as a constant assigned `Struct.new(…) do … end` mixes in what
the block says. faraday gets its eight `Faraday::Request.register_middleware(…)`
/ `Faraday::Response.…` calls (`EXTRACTED`, through `extend
MiddlewareRegistry`) and three `mixes_in` edges; nothing else changes.
Engine 0.5.40 gives a closure no definition holds a scope of its own
(`Def::block`: no node, no name). A test file is mostly such closures —
`test('…', async t => { const request = … })`, `it '…' do conn = … end` —
and a local declared in one was no local at all: the name went on to the
file, the imports and the project, so `request` in one test was a `request`
function of another file, `EXTRACTED`, and `assert.strictEqual(body, 'ok')`
passed another test file's `body`. Each closure is now a definition to the
resolver (its parent the closure around it), its locals are typed like a
function's, and a definition written in it is its child. In the 31
repositories' own code that adds 210 edges (got 96, faraday 59, express 41,
alamofire 13, nestjs-realworld 1) and removes 140 (got 95, express 22,
faraday 13, alamofire 9, express-mongoose-demo 1). Read at their sites, the
removed ones are a local or a callback's parameter taken for a definition of
its name somewhere else, but for two kinds: ten guesses by a method's name
on what is now an untyped local of a block in faraday's specs, four of them
right (`b.adapter :test`, `options.each_key`; an untyped local is asked only
a name no other type answers to), and typeahead.js in alamofire's
documentation assets, a module written `var Dataset = (function () {
function Dataset() {} return Dataset })()`, whose `new Dataset()` outside
that function no longer resolves (5 edges). The vendored and minified bundles (jQuery, Bootstrap,
retrofit's generated Dokka `main.js`), which the analysis scope leaves out,
lose 2,587 edges and gain 1,347: their one-letter names were file-wide.
The 31 builds take as long as before (15.5 s).
Engine 0.5.39 asks one more thing of a call the walk could not follow: the
one extension in sight written for a type the project does not define
(`library_extension_call`, `INFERRED`). The receiver of such a call is a
library's member or a chain of them, which the walk cannot type:
`e.Name.LocalName.RemoveUnderscoresAndDashes()` (an `XElement`'s name, an
extension for `string`), `user.email.isEmailValid()`,
`NotificationCenter.default.postNotification(…)`,
`request.headers().has_content_type()` (`impl HeaderMapExt for HeaderMap`).
It adds 79 calls (kotlinpoet 30, restsharp 23, alamofire 13, ureq 7,
aspnetcore-realworld 3, ktor-realworld 3), each read at its site. The first
version of the rule added 96, and the 17 wrong ones made the rule what it
is: a local whose type the source names was already asked with that type
(`call.is_chunked()` on a `ureq_proto` `Call` is not `HeaderMap`'s), a name
that is also a member of a project type says nothing of an unknown receiver
(`self.0.connect()` beside `impl Connector for ()`), a static call on a
library's type is the library's (`HttpUtility.UrlEncode(s)`), and an
extension that wraps the library's method of its own name does not call
itself (`FileManager.default.createDirectory(…)` inside
`createDirectory`). The same version parses a C# `#if` written inside an
expression once (its first branch): with both branches in the tree the
grammar lost the class around, and RestSharp's `HttpResponseExtensions` was
no node (13 node ids of restsharp change; its three extension methods are
methods again, called `EXTRACTED`).
Engine 0.5.38 fixes one walk: a member read without a call, with more after
it, is the field when the type also has a method of that name. ureq's
`LazyBuffers` holds `input: ConsumeBuf` and implements a trait's `fn
input()`, so `self.input.unconsumed()` took the method and named nothing;
the same for `self.current_time.now()` and `self.der.as_ref()`. ureq gets 42
calls (`EXTRACTED` but one), and no other edge of the 31 graphs changes.
Engine 0.5.36 (JavaScript receivers) reads four things the source states. A
`this` in a function expression no definition holds is what the function
is attached to (`RefFact::this_of`): `app[method] = function () {
this.route() }` calls `app.route`. In an ES5 constructor `function View()
{ this.lookup() }` it is the functions assigned to `View.prototype`. A
callback a Mongoose schema is handed (`UserSchema.path('name').validate(function
() { this.skipValidation() })`) runs on a document, whose methods are the
file's `UserSchema.methods = { … }` (an object literal assigned to a member
is that member's object now, as `obj.name = function` was), `INFERRED`; so
is a local constructing a model (`new Article(…)`, `Article` a
`mongoose.model('Article')`, registered with `mongoose.model('Article',
ArticleSchema)`). And a project that builds a framework's request or
response object itself, as express does (`var req =
Object.create(http.IncomingMessage.prototype)`, `Def::created_from`), types
a handler's untyped `req` / `res` by it and by what an app adds to
`app.response`, `INFERRED`: express's tests and examples get 158 calls
(`res.send` 99, `res.render` 18, `res.json` 17), the Mongoose demo 49. A
project that builds no such object leaves `req` the framework's
(`req.logout()` is passport's). The object-literal rule also makes jQuery's
`jQuery.fn = { ready: function () {…} }` methods to the guess by method
name, so vendored bundles (jQuery, Prism, Epoch, a Dokka `main.js`) get
some 60 calls inside themselves; the analysis scope leaves those files out.
JavaScript's unmarked unresolved rows: 55 → 18.
Engine 0.5.37 reads one more convention, the document a Mongoose model's
static hands its callback (`User.load(options, function (err, user) {
user.authenticate() })`, the second parameter, `FileFacts::callbacks`), and
says why each of the 17 JavaScript rows left is no gap (graph unchanged
otherwise): a call of the caller's own local or parameter, a callback it
was handed (`done(err)`; 42 rows in all languages); the one candidate in
vendored or minified code (`app.param` beside jQuery's); a member that is a
field assigned a value (`this.engine = opts.engines[ext]`); a receiver that
is a property defined at run time (`Object.defineProperty(this, 'router',
…)`, an `Object.create` descriptor, `FileFacts::runtime_props`); a
receiver holding a library's value (`const app = express()`; 36 in all,
most of them got's `server.listen`); a property middleware attaches to a
request (`req.article = …`, `FileFacts::request_props`); and the request
a framework hands a function where the project builds none (passport's
`req.logout()`). JavaScript's unmarked rows: 18 → 0; in all, 926 → 801.
Engine 0.5.35 (C function-pointer slots) reads a struct of function pointers
as an interface and what is put in its slots as the implementations: an
initializer of a variable, by name (`.async_read = redisAsyncRead`) or by
position among the struct's fields, data fields counted (`static dictType
callbackDict = { callbackHash, NULL, callbackValDup, … }`), and an
assignment of a function's bare name to a member (`ac->ev.addRead =
redisLibuvAddRead;`, `c->dataCleanup = asCleanup;`). Each is a
`dispatches_to` edge from the slot to the function (`EXTRACTED`), the
relation graphlore's `impact`, `calls` preset and call paths already follow
from an interface method to its implementations, so `r->fn->createString(…)`
now leads to `createStringObject`. `NULL`, a library's function and a data
field give none. A field of an anonymous struct type (`struct { void *data;
void (*addRead)(void *); } ev;`) answers for the members its body declares,
which the grammar gives to the struct around (`Def::inline_body`): the
adapters' `ac->ev.addRead = …` and reads through `c->tcp.host`. hiredis gets
88 `dispatches_to` edges (62 of them the 11 event-loop adapters filling
`ac->ev`, 10 `redisContextFuncs` for TCP and TLS, 7 reply-object functions,
5 `dictType` callbacks, 4 allocators in the tests) and 81 reads and writes
through anonymous structs. A member of an anonymous struct named like one
of the struct around (`ev.data` beside `data`) is not a definition of its
own, so a use of it names nothing rather than the outer one.
Engine 0.5.34 (C `typedef struct`) reads `typedef struct redisReader { … }
redisReader;` as the struct written inside it: the alias is a definition
whose child is the struct, and its members are the struct's (a local
`redisReader *r` typed by the alias found none, so `r->fn` named nothing).
A bodiless `typedef struct conn conn_t;` names `conn`; the target 0.5.32
wrote for an alias with a body was the first type of the body (`redisReader`
named `redisReplyObjectFunctions`) and named nothing only because it was
an alias in turn. Three gaps behind it went with it: a function returning a
pointer (`void *createStringObject(…)`) had no parameters typed (its
`function_declarator` sits under a `pointer_declarator`); `extern
hiredisAllocFuncs hiredisAllocFns;` declared nothing, so a header's inline
functions had no such name in scope (it is a declaration of the definition
now, `decl_only`, no node, as a prototype is); and a file-level variable
inside an `#if` group or a header's `extern "C" { … }` was none (a
declaration the grammar recovers from macro words, `ffc_internal
ffc_inline` above a function, with no `;` of its own, is still none).
hiredis gets 34 calls (`r->fn->createString(…)`, the slot of the function
pointer, as an interface method is the call's target), 836 reads, 324
writes and 312 uses of the structs passed (`redisContext`, `redisReply`),
and 16 file-level variables (`FFC_POWERS_OF_FIVE`, `ossl_locks`); a
`Q_OBJECT` read as a field `friend` is gone. C's unmarked unresolved rows:
33 → 0.
Engine 0.5.33 (C++ preprocessor branches) gives the parser an `#if … #else
… #endif` once when every branch leaves the same number of braces open
(`if (error_code) {` under `#if` and again under `#else`, closed once after
`#endif`): the other branches and the directive lines are blanked in place,
so bytes and lines keep their places. The parser saw two open braces and
read the rest of the file into the function around: in cpr's
`multiperform.cpp` the 25 methods after `DoMultiPerform` were nested in it.
`spans.py` blanks the same way (`_blank_duplicate_branches`), so the spans
stay equal; of the 187 C and C++ files of the audit repositories, 2 are
blanked (`multiperform.cpp`, hiredis's `adapters/libuv.h`). Calls to those
methods now reach their definitions, not the header's prototypes. The drop
of C++ calls in the table above (801 to 765, 34% to 29%) is graphify's: it
parses the file the old way, and its 24 calls from `DoMultiPerform` pair
with nothing now. 10 calls are lost: `session->PrepareGet()` on the
structured binding `for (const auto& [session, method] : sessions_)`, which
had an edge only because `session` named another method's parameter while
everything was one function; a pair taken apart from a `std::vector` of
`std::pair`s is not read yet.
Engine 0.5.32 (C++ aliases and specializations) reads `using AsyncResponse =
AsyncWrapper<Response>;` as a definition (graphify has these nodes too;
since 0.5.33 it is a span of `spans.py`'s rule as well, by its node type
`alias_declaration`, which has no hint word) and follows an alias or a
`typedef` to the type it names. A specialization (`class AsyncWrapper<T,
true>`) also answers to its template's name, and the arguments an alias
writes pick it: `<Response, true>` fits `<T, true>`, not `<T, false>`. A
bare `AsyncWrapper` (a local `AsyncWrapper w{…}` whose deduction guide picks
the specialization) does not say which one: a member exactly one
specialization answers to is that one's, `INFERRED`, and a name several
declare (`wait`) gets no edge. A deduction guide (`AsyncWrapper(std::future<T>&&)
-> AsyncWrapper<T, false>;`) declares no function: it was the base `AsyncWrapper<T,
true>` resolved to, and calls went to it. C++'s standard sequences and maps
(`std::vector<Foo>`, `std::map<K, V>`) are collections: `events[0].data`
reads the field of the element. cpr: 50 calls, 23 reads and 98 references
(`Header`, `SecureString`, `AsyncResponse`), 34 alias nodes; 5 edges moved
(the guide's).
Engine 0.5.31 (C++ namespaces) looks a namespace's member up in every block
that opens the namespace, not only the one the caller's file opens: a
header's `namespace cpr { struct File … }` and a test's `namespace cpr {
… }` are one namespace, so `cpr::File(…)`, `cpr::Url{…}` and `cpr::Get(…)`
reach their definitions wherever the caller's file opens a block of its
own. A method defined for a type inside such a block (`Response
Session::Get() { … }` in `namespace cpr { }`) is the type's, not a name of
the namespace. A name called is the function of that name and a name with
`::` after it the type (`cpr::async(…)` beside `class async`,
`cpr::async::cleanup()`). cpr gets 273 `EXTRACTED` calls (`cpr::Get` 116,
`cpr::Post` 47, `cpr::ThreadPool` and its constructor 40, `cpr::Url` 21);
nothing is gone.
Engine 0.5.30 (C++ locals) reads `Session session;` as a local of its type
(a declaration without a value had none: only `T x = …`, `T x(1)` and `T
x{…}` were read), and `cpr::ThreadPool pool(context);` as a variable
constructed from the local `context`: the grammar reads a declaration of a
function `pool` taking a `context`, and the language makes it a variable
because the local hides any type of that name. Such a declaration keeps its
span (`spans.py` reads it the same way) and gets no node and answers no name
(`Def::misread`). cpr gets 538 `EXTRACTED` calls and 140 `INFERRED` ones
(`session.SetUrl(…)` 136 times, `multiperform.AddSession(…)` 46; the
`INFERRED` ones are calls of overloads the arguments do not decide, such as
`session.SetPayload(…)`), and 13 nodes of misread declarations are gone
(`std::istringstream stream(headers)` was a function `stream` of
`parseHeader`, with a call to it); hiredis gets 10 reads and writes of a
struct's fields (`redisOptions options; options.push_cb = …`).
Engine 0.5.28 (RSpec) reads `let(:conn) { … }`, `let!`, `subject(:request)
{ … }` and a nameless `subject { … }` as methods of the block they are
written in: a name of that `describe` / `context` only, the innermost of
several of one name around a use, and none outside them (a use in
`shared_examples`, or in an outer `subject` whose `conn` an inner context
declares, names nothing: which one runs is the example's). What the block's
last expression gives is the method's result, so `conn.get(…)` reaches
`Faraday::Connection#get` through `let(:conn) { Faraday::Connection.new }`.
A module `RSpec.configure`'s `config.include M` puts in every example
answers a name a spec calls that nothing else answers to
(`httpbin_connection`, `EXTRACTED`: a spec's bare call runs only if it is
included). In faraday, the one repository of the 31 with RSpec lets, that is
374 new definitions and 484 calls (442 `EXTRACTED`), 68 gone: 52 moved
into the `let` they are written in (`Faraday::Adapter::Test::Stubs.new`
from the file to `stubs()`), and 9 were `INFERRED` guesses on a block
parameter (`Faraday.new { |b| b.adapter(:test) }`) that, inside a `let`, is
an untyped local like any method's, which Ruby's rule types only by a name
no other type answers to (`adapter` is also a delegator of `Connection`).
The table above barely moves (Ruby 442 → 443 calls): graphify has no
definition for a `let`, so its edges pair with nothing.
Engine 0.5.27 (the small cases the diagnostics left: Swift's implicit
members, Lombok, Laravel's user, Rust's `Err(e)`, a type named like a
primitive) adds 264 calls (183 `EXTRACTED`) and 302 reads and writes, and
takes 252 calls away, 227 of them kotlinpoet's moving to another overload. alamofire gets 30 calls of implicit members
whose place gave no type: a `return .userAgent(…)` in the closure that
initializes `static let defaultUserAgent: HTTPHeader`, a static member an
extension of a library type adds (`.streamCompletionQueue(forRequestID:)`
for a `DispatchQueue` parameter), the label of a struct's memberwise
initializer (`Endpoint(path: .delay(…))`, the stored `var path =
Path.method(.get)`) and `request.headers.update(.contentType(…))` through
the `headers` property extensions add to `URLRequest` and
`HTTPURLResponse`. quarkus-realworld gets 301 reads and writes from Lombok
accessors (`filter.getTags()` reads the field `tags` of a `@Data` class);
laravel-realworld 3 calls through `auth()->user()`, the one class that
extends `Authenticatable`; actix-realworld 18 calls of `e.error_response()`
in `Err(e)` arms, `INFERRED`: `e` is a local of no written type, and
`Error` is in sight through `use crate::prelude::*` and the prelude's `pub
use crate::error::Error`. kotlinpoet's 171 `EXTRACTED` calls that moved go
to another overload of the same name: `addModifiers(KModifier.EXTERNAL)`
is `addModifiers(vararg KModifier)` now that an enum entry is a value of
its enum, not the overload taking an `Iterable`. Of the 252 gone, 22 were
`INFERRED` guesses by a name Rust's or C++'s own types answer to
(`state.lock()` on a `Mutex`, `header_string.c_str()` on a `std::string`),
227 kotlinpoet's moved overloads (171 `EXTRACTED`, 56 `INFERRED`), and 3
restsharp's ties now decided; one right guess goes with
the 22 (`key.kind()` on a `PrivateKey` taken out of a tuple). retrofit's
`new PhoneNumber("867-5309", Type.MOBILE)` keeps its constructor: its
`enum Type` is the project's, not a language `Class`.
Engine 0.5.25 (from what the 0.5.24 diagnostics left: C# primary
constructors, a cast, an object a function returns, a Python `@property`,
C#'s top-level programs) adds 83 calls (60 `EXTRACTED`) and 157 reads,
writes, uses and references, turns 11 edges `EXTRACTED` and takes 8 away.
aspnetcore-realworld gets most of it: its handlers take what they use in a
primary constructor (`class QueryHandler(ConduitContext context, …)`), and
`context.SaveChangesAsync()` or `mapper.PersonToUser(person)` had no edge;
its `Program.cs` reaches `builder.Services.AddConduit()` (`INFERRED`: the
receiver is a top-level variable of a library's value). fastapi-template's
components get 13 calls of the functions a hook returns (`const {
showSuccessToast } = useCustomToast()`), httpx 8 through its properties
(`self.cookies.extract_cookies(…)`), and casts type a local in C#, Java,
TypeScript and Kotlin (`var attribute = (DeserializeAsAttribute)…`, `o as
Jar`). Of the 8 gone, 4 were wrong: two `indirect_call`s of alamofire
from `self.didCancelTask(task)` to the method `task()`, where `task` is the
local `guard let task = … as? URLSessionDownloadTask` binds, a call of got's
tests to an unrelated `close()` that a destructured local now holds, and
one inside a minified bundle. kotlinpoet's `memberName.emit(this)` goes to
`MemberName.emit` (`EXTRACTED`) instead of a guess. The other three are
reads of alamofire's example app that a later binding now hides (`guard
let request` beside `if let request = request as? DataRequest` in the same
function): locals are the function's, not the block's.
Engine 0.5.23 (the type arguments a call writes) changes restsharp only,
and only which of several overloads a call is linked to: 81 targets are
gone and 27 calls that are left with one are `EXTRACTED`.
`_client.GetAsync<TestClass>(new RestRequest())` was linked to
`GetAsync(RestRequest, …)` as well as to `GetAsync<T>(RestRequest, …)`,
`client.ExecutePostAsync(request, cancellationToken)` to the generic one
too, and `client.PostJsonAsync<TRequest, TResponse>(resource, request)` to
the overload with one type parameter. The table above
pairs edges by the labels of their ends, which overloads share, so it does
not move. aspnetcore-realworld's `SendAsync<TResponse>(IRequest<TResponse>)`
beside `SendAsync(IRequest)` stays a tie: the two take different things,
and only the argument's type would say which.
Engine 0.5.22 (the type a declaration writes, the overload a chain asks
for, a field before a function of its name, C# namespaces around) adds
249 calls (142 `EXTRACTED`) and 150 reads and writes, turns 513 calls from
`INFERRED` to `EXTRACTED` and takes 9 calls away. 509 of the 513 are
cpr's: its test files declare `static HttpServer* server = new
HttpServer();`, and a call like `server->GetBaseUrl()` was typed by what
the variable is assigned, a guess; its declaration says it, and C++'s `INFERRED` calls
fall from 692 to 189. The same reading types Go's package variables (`var
roomManager *Manager`) and Kotlin's properties (`val kind: Kind =
builder.kind`); kotlinpoet gets 75 new calls from that and from its
constructor parameters. retrofit gets 46 calls, most through
`result.response().isSuccessful()`: `Result` has a static `response(Response)`
beside `response()`, and the walk followed the first; alamofire 51, 48 of
them `eventMonitor?.request(self, didSuspendTask: task)`, where a method
`eventMonitor(…)` hid the property. The 9 gone are kotlinpoet's and were
ties: `WildcardTypeName.producerOf(ANY.copy(nullable = true))` was linked to
three overloads, and now that `ANY` is a `ClassName` by its declaration two
of them cannot take it; `FunSpec.builder("foo").contextReceivers(genericType)`
goes to the `vararg` overload its interface declares, not to the one taking
an `Iterable`. In restsharp and aspnetcore-realworld four bases written
through a namespace (`: Interceptors.Interceptor`) are the project's class
now, where they were an external name.
Engine 0.5.21 (names bound with a type the source states) adds 29 calls
(19 `EXTRACTED`) and 27 reads, uses and writes, and takes 24 edges away.
New are the calls on a loop variable written with its type (Java `for
(RecordingSubscriber<?> subscriber : subscribers) subscriber.assertNoEvents()`
in retrofit, `for (Pet pet : getPets()) pet.getName()` in spring-petclinic),
on what `if let Some(proxy) = details.config.proxy()` binds in ureq, and on
what a C# pattern binds (`response.Request is not RestXmlRequest
xmlRequest`, then `xmlRequest.XmlNamespace.IsNotEmpty()` in restsharp). The 24 gone are alamofire's, and were
wrong: after `guard let task = mutableState.tasks.last`, `task` was the
class's method `task()` handed on as a value (8 `indirect_call`), after
`guard let index = headers.index(of: name)` it was `index()`, and after `if
let request = state.requests.last` a read of the property `request` (11
`reads`). They are locals now; five calls through such a local are
`INFERRED` where the property of the same name had made them `EXTRACTED`.
Engine 0.5.20 (each language's own words for the object and its base,
and no guess from a definition to itself) is a correction more than a
gain: 14 calls, 3 reads and 4 writes are new, 38 calls are gone. New are
the calls on a Go variable named `parent` (`parent.SetProxy(…)`,
`parent.replaceChild(…)` in resty and chi), which was read as a base class
that Go does not have. Gone are 13 `EXTRACTED` calls from a C# method to
itself: `base.SaveChangesAsync(…)`, `base.Dispose(disposing)` were read as
`this.…`; the base is a library's there, and `base.GetValueFromXml(…)`
now reaches the base class of the project. Gone too are 25 `INFERRED`
calls from a definition to itself that a name alone had made:
`evaluator.evaluate(trust, forHost: host)` inside `evaluate`,
`clazz.getDeclaredField(name)`, `declaredType.asElement()` — 18 of them a
call of another object's method of that name, 3 inside a minified bundle,
and 4 a real recursion on another object
(`extendsBound?.recursiveParameterizedTypesTo(types)`), which is what the
rule costs. graphify's graph has some of these loops too, which is why
Kotlin's and Ruby's share drops a point.
Engine 0.5.19 (C# extension blocks, extensions through bases and on
library types, partial types) adds 618 calls (197 `EXTRACTED`, 421
`INFERRED`), turns 51 `INFERRED` ones `EXTRACTED` and takes 7 away.
restsharp gets 570 of them: its extensions are written in more than 30 C#
14 `extension(…)` blocks that named nothing (`client.BuildUri(request)`,
`request.AddHeader(…)`, `new RestRequest().AddObjectStatic(data)`), on an
`IRestClient` that `RestClient` implements in another declaration of the
partial class. Of its 392 new `INFERRED` calls, 290 are a call of an
overloaded extension the arguments do not decide (`client.GetAsync(request)`
beside `GetAsync<T>(…)`: each that fits is linked), and the 22 read of the
other 102 are right, `INFERRED` because the receiver is a local typed by
its value. Unifying partial types also gives it 121 reads, uses and
references of members another declaration holds, and 91 `references` edges
are gone in restsharp and kotlinpoet: they named the type a call started
from when the call itself named nothing (`new RestRequest(…).AddJsonBody(…)`
was a reference to `RestRequest`; the construction still calls it).
kotlinpoet gets 34 new calls, most of extensions on properties of library
types (`parameters.toImmutableList()`, `arguments.joinToCode(…)`), and 27 of its
`INFERRED` calls of overloaded extensions (`annotated`, `parameterizedBy`)
are `EXTRACTED`; aspnetcore-realworld gets `article.Title.GenerateSlug()`
and seven `services.AddJwt(…)`; ureq, actix-realworld and alamofire one to
four each (`details.uri.host_port()`). Gone: three self-loops (a polyfill
`Split` calling `string.Split`, and two tests named like the extension they
call, which now call it), `typeof(T).GetProperties()` (reflection, linked
to the project's `GetProperties(this object)`), and three right ones the
same guard costs (`obj.GetProperties(…)` on a type parameter twice,
`contentHeaders.ForEach(…)`).
Engine 0.5.18 (CommonJS modules as what they export, and the receivers of
a test file) adds 329 calls and takes 12 away. express gets 234: 110
`EXTRACTED` calls of `createApplication` from the tests and examples that
start with `express()` (through `index.js`, which is `lib/express.js`), and
124 `INFERRED` ones from a test or example to the method it exercises
(`app.listen`, `res.status`, `app.enable`, `res.sendFile`, `req.accepts`, …;
the 44 read are right) — before, only `test/utils.js` had an edge into
`lib/`, in either graph. Its `app.use`, `app.set` and `res.set` stay without
one: a name of three letters is no evidence. express-mongoose-demo's five
OAuth routes are handled by `users.login`, the function `exports.authCallback
= login` names, not by the function of the routes file. Of the other 95 new
calls, 94 are inside minified bundles (jQuery, Bootstrap, epoch, a
documentation script), from a function to one assigned to an object in the
same file; the analysis scope leaves those files out by default. got loses 12 `INFERRED` calls of
its own `pipe`, `unpipe` and `abort` on receivers the walk cannot type:
those names are Node's streams' (`body.pipe(request)`). The table above
counts edges between definitions both graphs have, so it shows 26 of these.
Engine 0.5.17 (Swift's implicit members, and the overloads an extension
adds) changes alamofire only: 158 calls of an implicit member it had no
edge for (`.status(401)`, `.endpoints(…)`, `.payloads(2)`, `.retrier { … }`,
all read), and 783 calls that go to another definition of the same name
than before, none to nothing — `session.request(.get)` in a test is the
`request(_ endpoint: Endpoint)` its test helpers add to `Session`, not the
`request(_: any URLConvertible)` of the library, and `self.cURLDescription()`
is the overload with no parameter, not the one it is called from. The
call sites that tie between overloads go from 800 targets to 671.
Engine 0.5.16 (the arguments of Rust macros) adds 171 edges, none gone: 164
calls in ureq (80 `EXTRACTED`, 84 through a local the walk types by its
value or not at all, as outside a macro), 5 in axum-realworld and 2 in
actix-realworld. Nearly all are a test's assertions (`assert_eq!(request(
&agent, a.clone()), "1")`), so what they add is the tests of a function.
The share of graphify's Rust calls the native graph has goes from 81% to
86%.
Engine 0.5.14 (keys, partition, zip, fold, associateWith, returned
functions) adds one edge: `copy(id)` in fastapi-template's columns, the
right guess 0.5.11 had lost, now from what `useCopyToClipboard` returns.
The rest does not occur in these repositories with project types.
Engine 0.5.13 (generics through values, nested arguments, generic bases)
changes three edges: a loop variable over a call's collection is typed in
kotlinpoet, and `addAnnotation(fileAnnotation)` goes to the one overload
that takes an `AnnotationSpec` where it went to three of four, `INFERRED`.
None of the other patterns occurs in these repositories with project types
on both sides (they are held by `tests/edges_golden.rs`).
Engine 0.5.12 (numbered fields) changes 28 of ureq's calls: 14 that were
guesses by name are `EXTRACTED`, and 13 move from a method of that name in
another file (`self.0.lock()` linked to `cookies.rs`) to the trait or type
the field holds (`TunnelTransport(Box<dyn Transport>)`'s `self.0.is_open()`
is `Transport::is_open`). Most of ureq's numbered fields hold library types
(`Receiver`, `Uri`, `HeaderMap`) or a type parameter
(`ChainedConnector<In, First, Second>(First, Second, …)`), which name nothing.
Engine 0.5.11 (tuples taken apart) adds 38 edges and drops 18: restsharp's
interceptor tests (`var (client, interceptor) = SetupClient()`, 25 reads)
and ureq's (`let (agent, state) = setup(config)`, 13 calls). Of the 18
gone, 14 were in minified bootstrap bundles (a destructured name taken
for a function of the bundle), two linked a Go file to a test file's `err`
through `x, err := f()`, one linked React's `setTheme` setter to the
property of that name around it, and one was a right guess by name
(`copy(id)` after `const [copiedText, copy] = useCopyToClipboard()`, whose
part is a type alias).
Engine 0.5.10 (mapping functions, references, groups, lists of lists) adds 5
edges and drops none: a function passed by reference (`filter_map(
NoProxyEntry::try_parse)` in ureq, `compactMap(\.self)` in alamofire) and a
field read through a lambda local. These repositories map almost always
with a one-expression lambda, which 0.5.6 already read.
Engine 0.5.9 (type arguments) adds 19 edges and drops none, and 12 of
retrofit's calls that were guesses by name are now `EXTRACTED`: retrofit's
tests take a `Response<T>` or `Result<T>` out of a recording observer
(`observer.takeValue().code()`, `result.response()`), and its samples call
a service through a `BehaviorDelegate<T>`. A method of a generic Rust impl
or C++ template (`impl<T> Holder<T>`, `CurlContainer<T>::Add`) now finds
its type (the owner was looked up with its parameters in the name): three
more reads and writes of a field in cpr.
Reading a sample of each side's edges the other lacks, per language:

- **What only graphify has** is mostly its own guesses and artefacts.
  ¹ 1,235 of graphify's 2,061 JavaScript calls sit in one generated Dokka
  bundle (`website/…/scripts/main.js` in retrofit) and most of the rest in
  minified jQuery and Bootstrap; without the bundle and the minified files the
  native graph has 97% of them. Its import edges to `package.json` (an `import x from 'pkg'` linked
  to the manifest that declares `pkg`, which graphlore's import check has
  always rejected) are most of the JS/TS import gap. ² A Go import goes to
  every file of the package in graphify's graph, `_test.go` files included;
  the native graph links the files the importer actually uses. ³ C# and
  Swift imports go to namespace and module nodes that graphify pins to an
  arbitrary file of the namespace (`UIKit` lands on `MasterViewController.swift`).
  Name guesses that the source contradicts: `unquote` imported from
  `urllib.parse` linked to a project `unquote`, `toString()` linked to a test
  helper, Ruby's `@article.destroy` linked to the controller's own `destroy`.
  ⁴ C++ calls: graphify links a call to the declaration in the header; the
  native graph to the definition, whose body is what `fetch` and `impact` read.
  The comparison counts an edge of the definition as an edge of the one
  declaration with its qualified name (the row was 29% before it did).
  A call by name alone to a method of the same file is most of the rest:
  `funSpec.toString()` linked to a test's own `toString()` (262 of Kotlin's 716
  in kotlinpoet), `Truth.assertThat()` to a project `assertThat` (653 in
  retrofit), `@handlers.insert(i, h)` to the builder's `insert`, `server.enqueue`,
  `Unirest.delete`. `Article.find_by(…)` is a `calls` edge to the model there,
  a `references` edge here, and a method that builds an anonymous class
  (`new ToStringConverterFactory() { … }`) calls, in graphify's graph, the
  first anonymous class of that name in the file.
- **What the source does not say**, and the native graph therefore leaves
  open rather than lacks: which overload a call is of when the argument that
  would decide is the result of a library call (`baseUrl(server.url("/"))`:
  `String`, `URL` or `HttpUrl`?) — each overload that fits is linked,
  `INFERRED`; and what an untyped parameter is when only one member is asked
  of it and several types have it (Ruby `x.status`), or when two types answer
  everything asked — no edge. Generic results are followed for a type
  parameter bound to the type itself, handed explicitly, or bound by an
  argument or its elements, and through a chain of collection methods
  whose names say what they give (`xs.filter { … }.map { it.owner
  }.first()`, `groupBy`, `chunked`, `associateBy`, `reduce`, `fold`,
  `partition`, `zip`, `associateWith`); not through type arguments nested
  more than one level (`Map<K, List<V>>`'s values are lists of an unknown
  type), a Rust trait's type arguments (`impl Repo<User> for UserRepo`),
  a Python dictionary iterated for its keys (`for k in d`), or a lambda
  given to `zip` that takes the pair apart. Nor does it say what an
  object built at run time is (`var app = express()`, where the
  application is a function that methods are mixed into): a distinctive
  method name is guessed by, a short or common one (`app.use`, `app.set`)
  is left; whether `items.ForEach(…)` is `List<T>`'s own or a project
  extension for `IEnumerable<T>` when `items` is a library type; and which
  of a generic and a plain overload a call without type arguments is when
  the two take different things (`SendAsync(query)` beside
  `SendAsync<T>(IRequest<T>)` and `SendAsync(IRequest)`): each is linked,
  `INFERRED`.
- **What only the native graph has** is mostly what a name lookup by itself
  cannot see: calls through a module object (`httpx.Response(...)`), through a
  typed local or field (`client = httpx.Client(); client.get()`,
  `self.repo.find()`), through builder chains (`new Retrofit.Builder().baseUrl()`)
  and Go functions' declared results, type references in the same file, and
  `this` inside functions assigned to an object (`res.send = function () {
  this.get() }` in express).

**Definitions.** What only graphify has is PHP closures (`{closure#N}()`, 894
of PHP's 895), a node for a Rust `impl` or Swift `extension` target defined in
another file, C/C++ forward declarations and macro-wrapped declarations in
headers, and ⁵ a node for each name bound to an import (`const mongoose =
require('mongoose')`), which the native graph treats as the import it is. What only the native engine has is what `spans.py` treats as
definitions: nested functions, anonymous functions bound to an object key or a
class field, overloads graphify folds into one node, C++ methods declared in
their class.

**Speed.** With resolution, shared state, routes and communities, the native
builds take 13.3 s for the 31 repositories against graphify's 81.3 s
(graphify 0.9.112 `update .`, four cores, starting Python included, the
faster of two clean builds each): 8.7 times faster at the median, from 2.1
(todoapi, whose bundled JavaScript the native engine reads in full) to 17.2
times; retrofit 2.9 s against 13.1 s, guzzle 0.9 s / 6.1 s, alamofire 1.2 s /
5.4 s, got 0.9 s / 4.7 s (engine 0.5.1; with all that 0.5.27 resolves the same
31 builds take 16.3 to 18.9 s through Python, 15.8 to 18.1 s in the engine alone, retrofit 3.7 to 4.1 s). An update after a one-file change takes a third of
a build ([above](#incremental-updates)).

### A second set of repositories

Every number above is of the 31 repositories the resolver was written
against, and by engine 0.5.43 they had 314 calls left that an edge was still
plausible for. `benchmarks/polyglot.py` has a second set (`--set 2`) to say
what that is worth elsewhere: one more repository per language, none of them
an HTTP client or a web application — click, commander.js, zod, cobra, gson,
clikt, scopt, commandline, ripgrep, swift-argument-parser, cJSON, leveldb,
thor, monolog (pinned commits, 2026-11-20). The same engine left 1,387 such
calls in these 14, four times as many in half as many repositories, and the
builds and the comparisons found what the first set had no code to show:

- **`file_spans` returned 0.5.40's block scopes as unnamed spans.** The
  comparison with `spans.py` on a snippet per language passed: no snippet
  had a closure at file level. On these repositories 513 of 2,288 files
  differed (zod 310, commander 128). A block is no span; a snippet with one
  is in `tests/test_engine.py` now.
- **C#, namespaces written as blocks.** `namespace Shop.Core { … }` did not
  see `Shop`'s names (a file-scoped `namespace Shop.Core;` did), and `using
  Shop.Text;` reached the one file a lookup landed on instead of every file
  that opens the namespace. commandline, which writes every namespace as a
  block: 1,295 edges added, 52 removed (a guess by name to a namesake in the
  tests, now the type the source names).
- **C#, one branch of an `#if` inside an expression** (`() =>` / `#if X` /
  `a ? b :` / `#endif` / `c;`): the class around was lost. The two directive
  lines are blanked.
- **Rust, a closure in a macro's arguments.** ripgrep's tests are `rgtest!(name,
  |dir: Dir, mut cmd: TestCommand| { … })`: the typed parameters and the
  `let`s of that closure were dropped with the macro. 69 calls.
- **C++, `Random rnd(test::RandomSeed());`**, which the grammar reads as the
  declaration of a function `rnd`: a call where a parameter's type would be
  is a variable's argument. leveldb: 71 edges added, and the 23 removed left
  from functions that were none.
- **Kotlin regions.** The grammar drops some comments from the tree (a KDoc
  block before a declaration with modifiers), so the region started at the
  declaration; it is read from the source where the tree has no comment.
- **Swift, the type of a stored property** (`var fav: ColorOptions`) was no
  reference: 429 `references` in swift-argument-parser, and 592 in
  alamofire, where the first set's 62% of graphify's type references had
  been put down to the two models.

After these (engine 0.5.44) the 14 repositories have 1,041 such calls —
C# 327, Rust 182, Kotlin 98, Swift 88, Ruby 85, Java 73, C++ 45, Python 41,
PHP 29, Scala 28, Go 23, TypeScript 19, JavaScript 3 — and the first 31
still 314, with no edge of theirs changed but four redundant `using` edges
of todoapi and alamofire's property types. Against graphify 0.9.111, as in
the table above:

| Repository | same definition | imports (file pairs) | calls | bases | type references |
|---|--:|--:|--:|--:|--:|
| click | 100% | 174 / 159 (100%) | 2,924 / 1,473 (74%) | 77 / 30 (100%) | 1,308 / 592 (97%) |
| commander.js | 97% | 264 / 185 (98%) | 349 / 197 (97%) | 17 / 3 (100%) | 74 / 0 |
| zod | 99.1% | 1,001 / 1,008 (73%) | 2,308 / 2,006 (87%) | 684 / 609 (97%) | 5,402 / 122 (99%) |
| cobra | 100% | 159 / 285 (56%) | 1,823 / 1,339 (100%) | – | 467 / 94 (100%) |
| gson | 100% | 1,048 / 1,079 (97%) | 10,102 / 7,293 (97%) | 516 / 199 (95%) | 4,145 / 1,288 (97%) |
| clikt | 99.2% | 597 / 480 (98%) | 1,975 / 1,181 (91%) | 477 / 110 (98%) | 851 / 478 (95%) |
| scopt | 100% | 6 / 8 (0%) | 525 / 213 (83%) | 25 / 25 (100%) | 185 / 87 (92%) |
| commandline | 96.3% | 256 / 148 (8%) | 2,444 / 1,894 (95%) | 49 / 49 (92%) | 1,548 / 823 (88%) |
| ripgrep | 97.2% | 204 / 250 (68%) | 5,535 / 2,952 (82%) | 124 / 117 (98%) | 2,661 / 1,362 (89%) |
| swift-argument-parser | 94.9% | 271 / 212 (0%) | 1,809 / 957 (90%) | 599 / 438 (100%) | 1,077 / 677 (77%) |
| cJSON | 97.3% | 171 / 170 (99%) | 1,241 / 1,228 (99%) | – | 297 / 89 (100%) |
| leveldb | 95.6% | 499 / 499 (100%) | 3,401 / 2,064 (91%) | 70 / 17 (100%) | 2,372 / 748 (93%) |
| thor | 100% | 61 / 0 | 687 / 533 (83%) | 43 / 4 (100%) | 61 / 0 |
| monolog | 93.6% | 438 / 439 (100%) | 3,755 / 2,207 (88%) | 241 / 239 (96%) | 928 / 392 (98%) |
| **All** | **97.7%** | **5,149 / 4,922 (82%)** | **38,878 / 25,537 (91%)** | **2,922 / 1,840 (98%)** | **21,376 / 6,752 (92%)** |

(Engine 0.5.58; with 0.5.44 the table's last row was 95.5% of the definitions
and 67% / 85% / 80% / 80% of the edges.) 20% of the native calls are `INFERRED`. The low cells of the first
measurement were read one by one, and most of them were one rule each:

- **leveldb, 54% of the calls and 49% of the type references.** Its classes
  are written `class LEVELDB_EXPORT Env { … }`: the grammar takes the macro
  for the type's name and `Env { … }` for a function, so the members
  belonged to no class. The macro is blanked before parsing, in the engine
  and in `spans.py` (`blank_class_macros`): 1,173 more calls and 1,128 more
  references on leveldb alone, 91% and 86% now. The rest of the C++ gap was
  the comparison's: graphify hangs the calls of `void DBImpl::Work() { … }`
  on the declaration in the header, the native graph on the definition, and
  the two were counted as different edges (header calls 9% → 93%).
- **click, 53% of the calls.** Of the 693 edges only graphify had, 301 were
  `runner.invoke(…)` on a pytest fixture: a test's parameter is what the
  fixture of its name returns (`conftest.py`), which the engine now reads
  (306 calls, 74%). Another 265 are graphify linking `runner.invoke(cli)`
  to the `cli` nested in *another* test of the file; the engine links the
  one written in the calling test. Those stay "only graphify".
- **zod, 44% of the bases.** `$` was read as PHP's sigil in every language,
  so `interface $ZodULID extends $ZodType` named `ZodType`. Kept as part of
  the name outside PHP, Ruby and Swift: 97% of the bases. A TypeScript name
  that is an interface and a constant at once is the type where a type is
  written and the value elsewhere.
- **commandline, 68% of the calls.** Three rules: `: base(…)` / `: this(…)`
  (and Java's `super(…)` / `this(…)`) call a constructor; `Maybe.Nothing<T>()`
  is a member of the static class `Maybe` beside the generic `Maybe<T>`; and a
  `using N;` of a namespace written as a block did not bring its extension
  methods into sight from another directory. 82% now. Its **imports** are
  graphify's namespace nodes (footnote ³).
- **cJSON, 48.7% of the definitions; zod's workspace imports.** One cause.
  cJSON's `.gitignore` has a line `test` and `tests/unity/test/` is committed
  all the same; zod's `packages/zod/.gitignore` has `**/package.json`, and
  the package's own `package.json` is committed, so the engine never learned
  that the directory is the package `zod`, and every `import … from "zod"`
  in the workspace was an external module. Git ignores only what is
  untracked: the engine now asks git which files it tracks and reads those
  an ignore rule matched (not hidden paths, `node_modules`, or what
  `.graphloreignore` names). cJSON: 97.3% of the definitions; zod: 2,042 more
  calls. A repository that commits its build output (`dist/` in
  nestjs-realworld) gets it read too; the analysis scope leaves it out as
  vendored, as it does for graphify's graph.
- **click's and httpx's type references (57%, 64%)** were the comparison's:
  graphify writes them on the class, the engine on the method (see above).
  96% and 90% once read as the same statement.
- **Not read yet:** cobra's and chi's imports (footnote ²), ripgrep's calls
  (81%: most of the sample is graphify linking `line.is_empty()` to a project
  method of that name), kotlinpoet's (72%, footnote ⁴).

### The rules themselves

Both sets measure the engine on code. [resolution-rules.md](resolution-rules.md)
is the other half: the name-resolution rules each language defines, one
small project a rule (`benchmarks/conformance.py`). A gap found on a
repository becomes a case there first, so that it is found once.

Engine 0.5.45 followed 356 of the first 406 (176 of the 185 about scopes, imports
and member lookup; 180 of the 221 about types written in an expression, a
pattern or an alias). The 50 it did not were few rules in many languages —
a cast used at once, a null-safe call, a binding that opens an optional, a
member of an enum's value, type aliases, a variable typed by its value, a
function named without a call, `self::` / `super::`, a second `let` of a
name — and 0.5.46 closes them all; the page lists them by rule. Each was
written as a change to the reader or the walk, then measured on the 45
repositories by reading the edges it added and removed:

| On the 45 repositories | 0.5.45 | 0.5.46 |
|---|---:|---:|
| `calls` | 121,235 | 121,691 |
| `indirect_call` | 4,137 | 4,229 |
| `references` | 41,711 | 43,396 |
| `uses` | 5,291 | 5,384 |
| `reads` | 32,219 | 32,475 |
| `inherits` | 3,913 | 3,990 |
| unresolved rows left unmarked, first set | 314 | 305 |
| unresolved rows left unmarked, second set | 1,041 | 953 |

`calls` grows by less than was added: about 350 Kotlin class literals
(`Foo::class`) were `calls` edges to the class and are `references` now, and
a callable reference (`::handle`) is an `indirect_call` as in the other
languages. Three things the cases did not ask for came out of reading the
edges. A local hid a call written *above* its declaration (requests-scala's
`stream(…)` above `val stream = response.body()`): a use before a
declaration now keeps the outer name, where a declaration is what makes a
local (not Python, Ruby or PHP, where an assignment can be one of several).
Rust keeps every `let` of a name, so the walk — which has no blocks — falls
back to an earlier declaration it can type when the one in force is made
from it (`let timings = mem::take(timings);`). And a C++ name written with
its namespace is looked up in the asking file first, then in the files it
includes: leveldb's three benchmark files each define `leveldb::Benchmark`,
and `Comparator` was linked to a test's struct of that name.

What passing every case does not say: the list was the rules written so far,
not every rule of each language, and it had no type inference in it then. (It
has since been read out of each language's specification section by section,
inference, narrowing and overload resolution included:
[rule-sources.md](rule-sources.md), and 3,575 cases as of engine 0.5.83, of
which 3,166 hold.)

The comparison with graphify did not move with them: the share of graphify's
calls the native graph has was 84.7% on the first set before 0.5.46 and after
it. Those 50 rules were edges neither engine had. What moved it was reading
the edges only graphify had in the lowest cells of the second set (0.5.47,
[above](#a-second-set-of-repositories)): 84.9% to 90.1% of the calls there,
79.9% to 97.4% of the bases. Each rule found that way became a case of the
list too, which had 414 then.

### One language's rule, read in another

The reader and the resolver are shared by the 14 languages, and their tables
of names — wrappers, methods of collections, unwrappers, core methods,
receiver words — each belong to some of them. Twice a rule of one language
was found applied to the others by accident: `Box`, `Arc` and `Rc` were
wrappers in Java, and a leading `$` was dropped from every name because PHP
writes variables with one (zod's `$ZodType`). Neither was found by looking
for it.

`benchmarks/neutrality.py` looks for it. For every name of every table, and
a list of name shapes (`$x`, `_x`, `Zorp`, `__x__`) and other languages'
keywords, in every language, it builds a small project that *defines* the
name itself — a method on a typed receiver, a method called on `self`, a
bare function, a generic type — beside the same project with a neutral name,
and compares the edges. Whatever a library means by the name, the project's
own definition is what the source names, so a difference is a leak.

| | projects | differ from the control |
|---|---:|---:|
| engine 0.5.48 | 38,317 | 199 (42 names) |
| engine 0.5.49 | 39,657 | 1 |
| engine 0.5.82 (2026-12-04) | 44,074 | 1 |

- **161: the wrapper tables.** A project's own generic class named
  `Optional`, `Future`, `Lazy`, `Promise`, `Provider`, `Mutex`, `Ref`,
  `Result`, `Task` … (23 names) was the library's wrapper in TypeScript, Java,
  Kotlin, Scala, C#, Rust and Swift alike: `run(b: Optional<Item>)` typed `b`
  as an `Item`, and `b.lead()` named nothing. The reader works a file at a
  time and cannot know what the project defines, so the files that see a
  project type of such a name are read a second time with the name as an
  ordinary type. A file sees it when it defines it, shares its directory, or
  imports it from where it is defined: `java.util.Optional` imported in one
  file stays the library's beside a project `Optional` in another package.
- **About 20: `self` and `super`** taken for the receiver where the language
  has no such word (a Java method `self()`, a Go or C function `super()`).
- **The rest** were names the language reserves (`await`, `static`, `default`),
  which the script now skips.
- **No method table leaked.** A typed project receiver's own `map`, `get`,
  `unwrap`, `first` or `toString` was the project's in every language: those
  tables are consulted only where the walk has no project type to ask.

None of the 45 audit repositories has an edge changed by this: none defines
a type named like a wrapper where it matters. The one row left is a Python
function named `super`. What the script does not see: a rule keyed on a
node kind or on a punctuation the fixtures do not write. (Its control
failed for a C++ template's member, `T lead()` of `Zorp<Item>`: the type
parameters sit on the `template <typename T>` around the class, where the
reader did not look. Read since 0.5.51, and the C++ rows are clean too.)

### The compiler as the judge

The rules above were written from the languages' definitions, as remembered.
A compiler knows them exactly, and several keep the answer in their own test
suite. TypeScript's has, for each of its 7,242 compiler tests, a `.symbols`
file the compiler wrote: the program, and under every line each name on it
with the declaration it is bound to (`>x : Symbol(x, Decl(a.ts, 3, 9))`).

`benchmarks/oracle_typescript.py` reads those, rebuilds each program from the
test's own source (the `// @filename:` units, the option lines dropped),
builds the native graph and asks two things:

```bash
git clone --depth 1 --filter=blob:none --sparse https://github.com/microsoft/TypeScript ts
git -C ts sparse-checkout set --no-cone '/tsc/testdata/baselines/reference/compiler/*.symbols' '/tsc/testdata/tests/cases/compiler/*'
python benchmarks/oracle_typescript.py ts/tsc/testdata/baselines/reference/compiler --samples 20
```

(The paths are those of the repository on 2026-11-20, commit `6417c48`; the
tests' sources are looked for beside the baselines, or where `--cases` says.)

| | 0.5.51 | 0.5.52 | 0.5.53 | 0.5.54 | 0.5.55 | 0.5.82 |
|---|---:|---:|---:|---:|---:|---:|
| programs (those with a definition and a use) | 3,169 | 3,169 | 3,169 | 3,169 | 3,169 | 3,169 |
| edges whose site the compiler has an answer for | 7,806 | 7,935 | 8,822 | 9,283 | 9,398 | 9,565 |
| of them, to the declaration the compiler names | 7,721 (98.9%) | 7,864 (99.1%) | 8,747 (99.1%) | 9,240 (99.5%) | 9,347 (99.5%) | 9,516 (99.5%) |
| uses the compiler binds to a definition the graph has | 19,430 | 19,526 | 19,760 | 19,760 | 19,760 | 20,228 |
| of them, with an edge from the definition around | 14,237 (73.3%) | 14,426 (73.9%) | 15,691 (79.4%) | 16,526 (83.6%) | 17,004 (86.1%) | 17,498 (86.5%) |

(The 0.5.82 column was measured on 2026-12-04, on the same commit of the
suite, as were the 0.5.82 columns of the Scala, Kotlin and Swift tables
below.)

The first number is the one that matters: an edge that goes somewhere else
than the compiler says is a wrong edge, and all but two of the 85 were
`EXTRACTED`. Read one by one they were six rules, none TypeScript's alone:
block scopes, a type parameter hiding a type, a typed parameter called, a
namespace's member seen from outside, a parameter property, and, found while
measuring the fix on the 45 repositories, bounds, Scala's generic methods and
a wrapper's first argument ([CHANGELOG](../CHANGELOG.md)). The 71 left are
mostly a `let` in a block at the top of a file (about half: the engine keeps
locals per definition, and a file is none), a class expression's own name, and
names the judge cannot tell apart on one line.

The second number is not a recall of real code. The suite is written to
exercise the checker: ambient declarations, call signatures in interfaces,
values with no written type whose members only inference names (about 1,500
of the 5,100), uses at the top of a file. It is a list to read, not a score:
`--json` writes every row.

0.5.53 read the second list where it named something concrete: the types of
a type alias and of an interface's signatures, `typeof ns.Class`, enum
members.

0.5.54 finished both lists. Block scopes had worked for calls only: the
resolver knew where a use was written just for those, so a read, a write or
a type still got the first local of the name. It knows for every use now,
`state.rs` hides a variable only inside the block that declares a local of
its name, and a block at the top of a file has locals of its own; the 40
rows of that kind are gone. `import x = require()`, `export =`, `import A =
N.M`, a function merged with a namespace and a function named as a value
were the rest of what was missing. Of the 43 edges still called wrong, 8 are
one test whose property, parameter and imported type share a name on one
line, which the judge cannot tell apart; the others are single cases (a
class expression's own name, a class declared in a block, `arguments`). Of
the 3,234 uses with no edge, most are what a test suite writes and a
repository does not: a member of a value with no written type (`var r =
f(); r.then(…)`), a constructor writing its own fields (left out on
purpose), ambient declarations.

**Scala.** No Scala compiler runs where the engine is built, so its rules
had only ever been checked against memory. The Scala 3 compiler's test suite
has 73 programs under `tests/semanticdb/expect`, each with the symbol the
compiler bound after every name (`class Access/*<-example::Access#*/`,
`List/*->scala::package.List#*/`). `benchmarks/oracle_scala.py` takes the
annotations out, builds the directory as one project and compares the same
way:

```bash
git clone --depth 1 --filter=blob:none --sparse https://github.com/scala/scala3
git -C scala3 sparse-checkout set tests/semanticdb/expect
python benchmarks/oracle_scala.py scala3/tests/semanticdb/expect --samples 20
```

| | 0.5.52 | 0.5.53 | 0.5.82 |
|---|---:|---:|---:|
| edges whose site the compiler has an answer for | 262 | 212 | 232 |
| of them, to the declaration the compiler names | 192 (73.3%) | 205 (96.7%) | 226 (97.4%) |
| uses the compiler binds to a definition the graph has, with an edge | 292 of 434 (67.3%) | 313 of 439 (71.3%) | 339 of 439 (77.2%) |

(Commit `1615177` of 2026-11-20. A few of the first 70 wrong rows were the
judge's own: a case class's companion and locals numbered per file.) One in
four edges was wrong, and the largest cause was no rule of Scala's at all: a
type that was the only one of its name in the project was linked from any
file, whatever its package, so `List[Int]` went to a `List` nested in
another program's class. That lookup is shared with Java, Kotlin and PHP,
and the 45 repositories lost about 400 such edges with it. The rest were
Scala's: a named argument read as an assignment, the type parameters of an
`extension`, a type written through its package. The seven left are a
structural type's member, `p.x.type`, and guesses marked `INFERRED`.

**Kotlin.** The Analysis API tests under
`analysis/analysis-api/testData/components/resolver/allByPsi` have a
`.symbol.txt` beside each program: every element of the source with its
character offsets and the symbol the compiler resolved it to
(`KtNameReferenceExpression(142,149): 'Another'` … `/Another`), the
declarations among them, so a symbol's name can be put back on the line that
declares it. `benchmarks/oracle_kotlin.py`:

```bash
git clone --depth 1 --filter=blob:none --no-checkout https://github.com/JetBrains/kotlin
git -C kotlin sparse-checkout set --no-cone '/analysis/analysis-api/testData/components/resolver/allByPsi/*'
git -C kotlin checkout
python benchmarks/oracle_kotlin.py kotlin/analysis/analysis-api/testData/components/resolver/allByPsi --samples 20
```

| | 0.5.54 | 0.5.55 | 0.5.82 |
|---|---:|---:|---:|
| programs (one file, with a use of a definition) | 186 | 186 | 186 |
| edges whose site the compiler has an answer for | 612 | 781 | 782 |
| of them, to the declaration the compiler names | 610 (99.7%) | 776 (99.4%) | 777 (99.4%) |
| uses the compiler binds to a definition the graph has, with an edge | 1,102 of 1,771 (62.2%) | 1,567 of 1,771 (88.5%) | 1,573 of 1,771 (88.8%) |

(Commit `04f3c969` of 2026-11-20. The 0.5.54 column counts an enum entry
named as missed where the edge goes to its enum, as the engine's rule has it:
about 190 of its 669; the 0.5.55 column counts those as found.) Here the first number was never the
problem: two edges in 612 went elsewhere than the compiler says (an
extension that wins over a companion's member, an enum entry resolved by the
expected type). The second was. Read by kind, the 669 uses with no edge were
not resolution at all: the reader never looked at `x is T`, `x as T`, `catch
(e: T)`, at the type of a property or a local (Kotlin's grammar gives it no
field name, so no class had references to the types of its own properties),
at an object named as a value. None of these is Kotlin's alone: `instanceof`,
casts, type assertions and `catch` clauses made no edge in Java, C#, Swift,
TypeScript, Go, PHP or Rust either, and the 45 repositories gained about
4,000 `references` edges with the fix. Of the 204 left, most are a type named
only as the qualifier of something the graph does link (`C.foo()` is an edge
to `foo`), and names Kotlin 2.2 resolves by the expected type (`is Right`
for `MySealed.Right`, `X` for `MyEnum.X`).

**Swift.** The index tests (`test/Index/*.swift`) state, in `CHECK` lines
under a line of a program, each name on it with the compiler's symbol for it
and whether the line declares or uses it. `benchmarks/oracle_swift.py` reads
them (a symbol written as a FileCheck variable is followed to where the test
first names it; one written `{{.*}}` says nothing):

```bash
git clone --depth 1 --filter=blob:none --sparse https://github.com/swiftlang/swift
git -C swift sparse-checkout set test/Index
python benchmarks/oracle_swift.py swift/test/Index --samples 20
```

| | 0.5.54 | 0.5.55 | 0.5.82 |
|---|---:|---:|---:|
| programs with an answer | 16 | 16 | 16 |
| edges whose site the compiler has an answer for | 55 | 63 | 67 |
| of them, to the declaration the compiler names | 51 (92.7%) | 59 (93.7%) | 63 (94.0%) |
| uses the compiler binds to a definition the graph has, with an edge | 84 of 140 (60.0%) | 92 of 140 (65.7%) | 96 of 144 (66.7%) |

(Commit `df95e65` of 2026-11-20; the 0.5.82 column was measured at commit
`d7bfda92`, the head of 2026-12-04, because the earlier one could no longer
be fetched by its short id, so its four more uses may be the suite's.) A small list: the tests assert what their
authors chose to, and most of their symbols are another module's. The four
edges called wrong are a test that imports a module declaring the same names
as the file, an Objective-C protocol's method and a property wrapper's `$y`.
What it added was a type alias's composition (`typealias Both = Base & P1`),
a `where` clause's bounds and, with 0.5.58, `Self()` as a construction (63 of
67 edges, 94.0%). Left: `type(of: x).m()` and an associated type through its
bound (`Bar.Assoc`). SourceKit's own indexing tests are larger but have their
symbols scrubbed (`key.usr: <usr>`), so they say which names are uses, not of
what.

**Go and Rust: the compiler itself, on whole repositories.** Where the
language's own resolver runs as a tool there is no need for its tests.
`benchmarks/oracle_go.py` loads a repository with `go/types` (through
`golang.org/x/tools/go/packages`) and takes, for every identifier, the
position of the object it is bound to; `benchmarks/oracle_rust.py` does the
same with `rust-analyzer lsif`, which resolves a Cargo workspace with macros
expanded and traits solved. Both then compare as above, on the audit's own
repositories:

```bash
python benchmarks/oracle_go.py /tmp/polyglot/cobra /tmp/polyglot/chi /tmp/polyglot/resty /tmp/polyglot/gin-examples
rustup component add rust-analyzer
python benchmarks/oracle_rust.py /tmp/polyglot/ureq /tmp/polyglot/ripgrep /tmp/polyglot/axum-realworld /tmp/polyglot/actix-realworld
```

| | Go, 0.5.55 | Go, 0.5.56 | Go, 0.5.60 | Rust, 0.5.55 | Rust, 0.5.56 | Rust, 0.5.60 |
|---|---:|---:|---:|---:|---:|---:|
| edges whose site the compiler has an answer for | 11,996 | 11,961 | 11,965 | 12,029 | 11,924 | 12,059 |
| of them, to the declaration it names | 11,955 (99.7%) | 11,957 (99.97%) | 11,961 (99.97%) | 11,730 (97.5%) | 11,740 (98.5%) | 11,879 (98.5%) |
| uses it binds to a definition the graph has, with an edge | 82.1% | 82.7% | 82.7% | 78.7% | 78.8% | 78.8% |

Go's 41 wrong edges were three things: a name declared with `:=` or `var`
and assigned a literal was no local to the resolver, so a value passed on
went to a package-level name; a field of an anonymous struct in a test table
was a name of the whole package; and a method called on a library's value
(`jar.SetCookies(…)` on a `*cookiejar.Jar`) was guessed to be the project's
method of that name. The four left are `INFERRED`. Rust's 299 were, in order:
every `Result<…>` of the standard library linked to a `type Result` in
another crate's tests (157 on ripgrep); `self.field` read where a method has
the field's name (43 on ureq, 300 `reads` gained on ripgrep); `->
Result<Self, E>` not giving the type. Of the 184 left, most are one question
the graph cannot settle from the source: a call through a trait object goes
to the trait's method where rust-analyzer names the `impl` for `Box<dyn
Trait>`, or the reverse; then `impl Foo<A>` beside `impl Foo<B>` with a
method of one name, and guesses.

The uses with no edge are mostly positions the engine leaves out on purpose
(a struct literal's field names, a method's own receiver type) and, in Rust,
what only type inference names.

Engine 0.5.80, measured on 2026-11-24 with these same commands, before and
after the rules its wrong rows showed (each a case of `conformance.py`):

| | Rust, before | Rust, after | C#, before | C#, after |
|---|---:|---:|---:|---:|
| edges whose site the compiler has an answer for | 12,271 | 12,727 | 10,961 | 10,956 |
| of them, to the declaration it names | 12,102 (98.6%) | 12,629 (99.2%) | 10,737 (98.0%) | 10,743 (98.1%) |
| wrong | 169 | 98 | 224 | 213 |
| uses with an edge | 83.4% | 83.3% (25,921, from 25,079) | 80.0% | 80.0% |

In Rust the wrong rows were, by size: a variant written `Mode::Count` in a
macro's arguments read as a struct `Count` of the module (48); a guess by a
method's name where the receiver was the standard library's (`as_str`,
`parent`, `is_file`; 49, of which the standard-library names are now never
guessed); a method called on a field typed by a parameter whose bound is
written on the `impl` (`impl<S: Sink> Core<S>`), which went to a blanket
`impl Sink for &mut S` beside it; `Result` linked to another module's `type
Result` in a file that imports none; `len` / `is_empty` on a returned slice
given to the element's method of the name; `usize::from`. Left: guesses by a
name a library method shares (`is_match`, `find_iter` of `regex` beside
ripgrep's own), a turbofish choosing between `impl RequestBuilder<WithBody>`
and `impl RequestBuilder<WithoutBody>`, `#[cfg]` twins, diesel's `table!`
columns, and a trait of the project implemented for a library type and
called through a field of that type (most of the 16 confirmed edges
`verify_graphify.py` still lists for Rust). In C# the overloads that differ
only in a library type's arguments (`Func<object, IEnumerable<IFormattable>>`
against `…<IConvertible>>`) now take the one the argument is declared with;
most of what is left is commandline's `GetTypeInfo` polyfill (a definition
under `#if` for old frameworks that Roslyn, compiling for a current one,
does not see: 21 rows) and ties between generic overloads.

Go, the same day: `oracle_go.py` now counts a method receiver's type
(`func (c *Client) Scheme()`) as the declaration it is, not a use the graph
missed (the method's `Client → method` containment is the edge), and four
rules its missed method calls showed went in: the element of a named slice or
map type and of a slice field, an embedded field read by its type's name, the
named non-struct type a function returns (`Chain(…).Handler(h)`), and the
types of a function-typed field.

| | Go, before | Go, after |
|---|---:|---:|
| edges whose site the compiler has an answer for | 12,284 | 12,317 |
| of them, to the declaration it names | 12,279 (99.96%) | 12,311 (99.95%) |
| uses with an edge | 85.2% (19,860) | 85.4% (19,912) |
| missed method calls | 91 | 53 |

Of the 6 wrong, 4 are `INFERRED` reads of a library value's field that the
project's type also has (`cur.URL` on a `*http.Request`), and one is a call
the oracle places on the first line of a multi-line expression. Most of what
is missed is still a struct literal's field names (`&Command{Use: …}`, left
out on purpose) and the fields of anonymous structs in test tables.

**C#.** Roslyn is asked the same way (`benchmarks/oracle_csharp.py`: one
compilation of every `.cs` file of a repository against the runtime's own
assemblies; a name it cannot bind without the repository's NuGet packages
has no answer and is left out):

```bash
python benchmarks/oracle_csharp.py /tmp/polyglot/todoapi /tmp/polyglot/restsharp /tmp/polyglot/commandline /tmp/polyglot/aspnetcore-realworld
```

| | 0.5.56 | 0.5.57 | 0.5.58 | 0.5.59 |
|---|---:|---:|---:|---:|
| edges whose site the compiler has an answer for | 10,308 | 10,251 | 10,344 | 10,737 |
| of them, to the declaration it names | 9,863 (95.7%) | 9,863 (96.2%) | 10,143 (98.1%) | 10,513 (97.9%) |
| uses it binds to a definition the graph has, with an edge | 77.1% | 77.1% | 78.9% | 79.7% |

The 388 edges 0.5.57 left were not spread evenly, and 0.5.58 took the two
clusters. About 150 were one rule: C# tells `RestResponse` from
`RestResponse<T>` by the number of type arguments written, which the reader
did not keep for a type (`RefFact::arity` now; `List<string>` went to a
project class `List`). 55 were `parser.ParseArguments<A, B>(…)`, where no
method of the type takes two type arguments and an extension does. The 201
left are guesses marked `INFERRED` (115), `ContentType.Xml` read as the
property `ContentType` where the compiler means the type of that name, and
single cases. The uses with no edge are, by count, an object initializer's
property names (left out on purpose, as a Go struct literal's are) and the
types of a lambda's parameters.

0.5.59 added 393 edges the compiler has an answer for (the confirmed edges
of graphify's below), and the edges called wrong went from 201 to 224: 9
gone, 32 new. 21 of the new ones are one call, `type.GetTypeInfo()`, and the
rest overloads of one extension that fit alike, each `INFERRED`. commandline
declares an extension of
that name for `Type` inside `#if NET40`, which a namespace written as a block
now sees. The engine reads every branch of an `#if`; the compiler, given no
symbol, reads none of that one and binds the name to .NET's. Neither is wrong
about the source, and the edge is right for the configuration that defines
the symbol.

**Python.** CPython has no binder to ask, but scip-python (Pyright inside)
writes a SCIP index of a repository, and `benchmarks/oracle_scip.py` reads it
with graphlore's own reader (`src/graphlore/scip.py`) and compares the same
way. The index needs reading with care: a use whose source text is not its
symbol's name is left out (scip-python binds a name a package re-exports to a
neighbour of it, `httpx.Client` to `AsyncClient`), a symbol is matched to its
definition by its descriptors too (a test's `click 8.5.0` `click.utils` is the
project's `src.click.utils`), and the names of an import statement, which
scip-python marks a read, are left to the import edges.

```bash
npx @sourcegraph/scip-python index REPO --project-name x --output REPO/index.scip
python benchmarks/oracle_scip.py /tmp/polyglot/httpx /tmp/polyglot/click /tmp/polyglot/fastapi-template
```

| | before | 0.5.80 |
|---|---:|---:|
| httpx: precision / recall | 99.0% / 88.7% | 99.1% / 92.8% |
| click | 97.3% / 90.5% | 97.7% / 91.3% |
| fastapi-template | 100% / 87.6% | 100% / 92.4% |

Six rules came out of the rows (each a case and a golden): a bare name of
another module that the file does not import is none of its names (`open(p)`
in one example script was a call of another script's `def open`), an
`Enum`'s class attributes are its members, a typed parameter's default value
is read, a module variable assigned a type is a type alias, a field assigned a
parameter has its type (the field and the parameter of one name were one
local), and `Optional[X]` / `X | None` are X while a union picks the member's
type. What the index still calls wrong is mostly its own: a function defined
under `try` it does not see (`httpx.main`), two classes of one name local to
two test functions taken for one symbol, `self.type` read as the builtin
`type`.

Engine 0.5.82, the same commands on the same eight repositories
(2026-12-04, go 1.24 and rust-analyzer 1.97):

| | Go | Rust |
|---|---:|---:|
| edges whose site the compiler has an answer for | 12,435 | 12,470 |
| of them, to the declaration it names | 12,428 (99.9%) | 12,383 (99.3%) |
| wrong | 7 | 87 |
| uses it binds to a definition the graph has, with an edge | 20,055 of 23,318 (86.0%) | 26,189 of 31,124 (84.1%) |

Go's seven are guesses but one (six `INFERRED`, among them `req.URL` and
`req.Query()` of the standard library's request read as resty's). Rust has
257 fewer judged edges than with 0.5.80; one reason is that code under
`#[cfg(feature = "…")]` is no longer read when no feature is enabled, which
[the positions measure](rule-sources.md#where-the-work-stands) shows as
names read less in the files with such a gate.

What this is not: Java, C, C++, Ruby, PHP. javac and clang could be asked the
same way (and scip-java, scip-clang write SCIP indexes `oracle_scip.py`
reads); neither is yet. And a compiler finds a rule read wrong and a position
never read, not a framework's convention.

### graphify's edges, checked before they count

The tables at the top of this comparison take every edge of graphify's as a
fact and ask whether the native graph has it. graphify is no judge: it
resolves by name, and an edge only it has can be a gap of the native graph or
an edge that should not exist. Where a compiler can be asked about a whole
repository the question is settled per edge. `benchmarks/verify_graphify.py`
gives each of graphify's call, base and reference edges to the same bindings
the oracles above read (`go/types`, rust-analyzer, Roslyn): **confirmed** when
the compiler binds the target's name, on a line the edge is seen at, to the
declaration the edge points to (a constructor is confirmed by its class);
**refuted** when it binds that name there to something else; **to an
implementation** when it names a trait's method and the edge points to one
implementation of it, which the call can run and the compiler does not pick;
and **no answer** when it has no binding of that name there (a name only the
repository's packages would bind, a macro's argument). Then the comparison is
made again for each kind:

```bash
python benchmarks/verify_graphify.py /tmp/polyglot/cobra /tmp/polyglot/ripgrep /tmp/polyglot/restsharp   # Go, Rust, C# repositories
```

On the twelve repositories of the three oracles (engine 0.5.60, graphify
0.9.111, measured 2026-11-21), over the edges between definitions both graphs
have:

| Language | edges | graphify's, compared | confirmed | refuted | to an implementation | no answer | native has, of all | of the confirmed | with an enum for its member | of the refuted |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| Go | calls | 4,506 | 4,435 | 0 | 0 | 71 | 4,506 (100%) | 4,435 (100%) | 4,435 (100%) | 0 (–) |
| Go | bases | 14 | 12 | 0 | 0 | 2 | 14 (100%) | 12 (100%) | 12 (100%) | 0 (–) |
| Go | references | 449 | 412 | 0 | 0 | 37 | 449 (100%) | 412 (100%) | 412 (100%) | 0 (–) |
| Rust | calls | 3,804 | 2,609 | 481 | 53 | 661 | 3,148 (83%) | 2,596 (100%) | 2,596 (100%) | 25 (5%) |
| Rust | bases | 158 | 147 | 0 | 0 | 11 | 153 (97%) | 142 (97%) | 145 (99%) | 0 (–) |
| Rust | references | 2,257 | 1,575 | 54 | 0 | 628 | 2,007 (89%) | 1,434 (91%) | 1,574 (100%) | 2 (4%) |
| C# | calls | 4,361 | 3,720 | 111 | 0 | 530 | 4,193 (96%) | 3,692 (99%) | 3,692 (99%) | 29 (26%) |
| C# | bases | 135 | 106 | 3 | 0 | 26 | 130 (96%) | 106 (100%) | 106 (100%) | 2 (67%) |
| C# | references | 1,752 | 1,384 | 109 | 0 | 259 | 1,616 (92%) | 1,383 (100%) | 1,383 (100%) | 16 (15%) |

("With an enum for its member" also counts a base of graphify's that is a
type argument of the trait, `impl From<Config> for Agent`, which the native
graph writes as a reference.)

Read with only the confirmed edges, the picture changes where it looked
worst. Rust calls: the native graph has 83% of graphify's, and all but 13 of
the 2,609 the compiler confirms; of the 656 it lacks, 456 are edges the
compiler refutes (a method of the same name on another type, mostly: a call
of a connection's `is_open()` linked to a test transport's `is_open`) and 49
point to one implementation of a trait's method.

**The confirmed edges are a floor.** graphify's graph is what the native one
replaces, so an edge of graphify's that the compiler confirms is one the
native graph must have. With engine 0.5.58 it lacked 346 of the 14,400
confirmed edges; it lacks 45 with 0.5.60. Each rule that closed some is a
case of the checklist.

0.5.59, from the 260 C# calls:

- what a property's accessor calls is the property's call, not its class's
  (`set => PopsicleSetter.Set(…)`): graphify hangs it on the property, and so
  does the compiler;
- a namespace written as a block (`namespace N { … }`) sees the extensions of
  the namespaces around it, as one written for the whole file already did
  (`text.ToNotEmptyLines().TrimStringArray()` in commandline's tests);
- a brace an `#if` opens and a later `#if` closes (`#if NET` / `if
  (!OperatingSystem.IsBrowser()) {` / `#endif`) no longer hides the members
  after it: every `_client.Dispose()` of RestSharp's tests had no target;
- a local assigned a member read is what the member holds (`var sut =
  Parser.Default;`), which 0.5.56 read in Go and Rust and not in C#;
- `new T { … }` with no argument list calls the constructor that takes none;
- a partial type's constructors are those of every file that declares it.

0.5.60, from the 70 Rust and 7 Go edges:

- the types of a tuple struct's and a tuple variant's fields (`struct
  Override(Gitignore);`, `Loaded(Ignore)`) were never read: 30 references;
- the type a Rust `const` or `static` item is written with is the item's
  use, and so is what its value names (`const FLAGS: &[&dyn Flag] = &[…]`
  left from the file, which no comparison counts);
- `crate::` starts at the file a manifest names (`[[bin]] path =
  "crates/core/main.rs"`): ripgrep's binary crate has no `src`, and none of
  its `crate::flags::…` paths resolved;
- an `impl` is of the type its own file names. Two modules of a crate with a
  private `Config` each had every `Config::default()` linked to the first:
  an `EXTRACTED` edge to the wrong file, which no oracle run had sampled;
- `io::Error::error_message(m)` is the method a trait of the project gives
  the library's type;
- the types a trait is written with in an `impl` (`impl From<Config> for
  Agent`) are uses of the implementing type;
- every result of a Go function names its type, not the first only;
- a Go method value handed to a call (`time.AfterFunc(d, cb.onTimeout)`) is
  an `indirect_call`, as a bare function handed over is.

The 45 left: 13 Rust calls that need what the reader does not have, a
closure parameter's inferred type (`.map(|worker| worker.run())`) or a
binding out of a pattern over an inferred value; 28 C# calls, scattered
(extensions on the member of a lambda's parameter, a property constructing
its own class, an overload calling another overload of its name); and four
single edges, two of which start at the wrong definition in graphify's own
graph and are confirmed by their target alone (`impl SinkError for
io::Error` hung on a project `Error`). Go has none.

`benchmarks/results-verify-graphify.json` holds those counts per repository
and kind of edge, and `verify_graphify.py --baseline` exits 1 when a build
lacks more than it did:

```bash
python benchmarks/verify_graphify.py REPO... --baseline benchmarks/results-verify-graphify.json
```

Roslyn is also asked which constructor a `new Foo(…)` chose, so an edge of
graphify's to a constructor is confirmed only when it names that one. A C#
partial type is compared as one type: graphify has one node for it, the
native graph one per file.

graphify itself, by the same judge: every Go edge the compiler answers is
confirmed; 84% of its Rust calls and 97% of its Rust references; 97% of its
C# calls and 93% of its C# references (most of the 109 refuted are
`RestResponse` linked to `RestResponse<T>`, the namesake 0.5.58 tells
apart). Its `INFERRED` calls are not the weak ones: in Rust 94% of them are
confirmed against 83% of the `EXTRACTED`.

This covers three of the fourteen languages. For the others no compiler is
asked about whole repositories yet, and their rows in the tables above still
count every edge of graphify's.

### What is left without an edge

The comparison above measures the native graph against graphify's. What the
engine itself leaves out is measured by `benchmarks/unresolved.py`: `python -m
graphlore_engine build ROOT --unresolved PATH` writes every call that got no
edge although its name is the one callable of that name in the project, with
the reason the walk stopped (graph.json is the same with or without it). A
name a library also has (`setHeader`, PSR-7's `getHeaderLine`, PHPUnit's
`fail`) is counted too, so the table is an upper bound and its samples
(`--samples N`) say which rows are real (the split below says how many). On the 31 repositories, without
vendored and minified files (engine 0.5.15, 2026-11-18): 6,796 calls.

| Reason the walk stopped | Calls | of them at file level |
|---|--:|--:|
| the head name is nothing the file can see | 1,572 | 579 |
| a field or variable whose type names nothing | 1,332 | 1,071 |
| a closure's parameter outside any definition | 696 | 600 |
| a library's name | 557 | 280 |
| `self`: no such member on the type around | 517 | 17 |
| a local of a library type | 435 | 0 |
| a local the walk cannot type | 376 | 0 |
| a bare name not in scope | 311 | 163 |
| an untyped local or parameter | 218 | 0 |
| a function whose result names nothing | 180 | 65 |
| a typed local, a step of the path names nothing | 174 | 0 |
| a receiver the walk cannot name | 149 | 15 |
| a type with no such member | 122 | 10 |
| a typed local with no such member on its type | 128 | 0 |
| other | 29 | 0 |

By language: JavaScript 1,892, PHP 988, Ruby 726, TypeScript 602, Java 566,
C# 470, Rust 372, Go 345, Kotlin 262, C++ 228, Python 153, Swift 97, Scala
43, C 33, TSX 19. More than a third of the rows (2,515) are at file level,
outside any definition: the callbacks of JavaScript, TypeScript and Ruby
test DSLs (`it('…', function () { app.use(…); res.download(…) })`), where a
variable or a closure's parameter has no definition to be a local of. The
calls inside a Rust macro were not in this table at all (no call was read
there); since 0.5.16 they are read, 171 of them got an edge, and the 52
that did not are counted (6,848 rows, Rust 424). The same goes for Swift's
implicit members since 0.5.17: 39 whose place gives no type are rows now
(6,887). Engine 0.5.18 takes 402 rows off (6,485; JavaScript 1,473): the
closure parameters and variables of express's tests. What is left at file
level there is `app.use` and `app.set` (842 rows of express), names too
short and too common to guess by. Engine 0.5.19 takes 123 more off (6,362;
C# 349 from 470; 6,360 with 0.5.20, 6,348 with 0.5.21, 6,285 with 0.5.22, 6,237 with 0.5.25, 6,206 with 0.5.27, 6,166 with 0.5.28, 6,156 with 0.5.30, 6,140 with 0.5.31, 6,132 with 0.5.32, 6,126 with 0.5.33, 6,093 with 0.5.34, 6,047 with 0.5.36, 6,046 with 0.5.37, 6,012 with 0.5.38, 5,928 with 0.5.39, 5,908 with 0.5.40, 5,898 with 0.5.41, 5,882 with 0.5.42 and 0.5.43). Most of what C# has left is not the project's: `Assert.
NotNull` beside its own `Ensure.NotNull` (77), `WireMockServer.Start` (23).

By then most rows were of that kind: a library's name the project happens
to define once. Since engine 0.5.24 each row says whether it is, and why
(`library_like`), and the script prints both totals (`--real` shows only
the rest). Of the 6,285 rows (engine 0.5.24, 2026-11-18):

| | Calls |
|---|--:|
| a name the language's own types answer to (`each`, `clone`, `once`, `add`, `Split`) | 2,626 |
| the receiver is a library's (`MockResponse().setBody`, a local of a library type) | 1,002 |
| `self` / `super` in a type with a base the project does not define (PHPUnit's `$this->fail()`) | 329 |
| the one definition is test code and the call is not (PSR-7's `getHeaderLine` beside a test double) | 214 |
| **none of these: what an edge is still plausible for** | **2,114** |

(0.5.25 takes 48 of those 2,114 off: C# 196 → 166, TSX 19 → 6, Python 20
→ 17, Kotlin 79 → 77; 2,066 are left. Since 0.5.26 two more kinds are
marked: a capital head that is no name of the project and no local, a
library's type or global (`Date.now()`, `Object.freeze(…)`,
`Assert.NotNull(…)`, 476 rows), and the methods of Rust's and C++'s
standard types (`lock`, `clone`, `kind`, `c_str`): of the 6,237 rows of
0.5.25, 1,610 are left unmarked — PHP 396, TypeScript 315, Ruby 298, Rust
119, Swift 93, C# 79, Kotlin 67, JavaScript 55, C++ 50, Java 44, Go 34, C
33, Python 17, TSX 6, Scala 4. 0.5.27 leaves 1,545: Swift 61 from 93, Java
32 from 44, Rust 101 from 119. 0.5.28 leaves 1,486: Ruby 239 from 298, with
99 fewer "bare name: not in scope" rows — faraday's spec lets. Since 0.5.29
one more kind is marked: the one definition is a member of a type that
implements a library type declaring members (`class UnvalidatedUriRequest
implements RequestInterface`, `class Http2ClientRequest extends Writable`)
and the receiver has no type the source gives (an untyped parameter or
local, a closure's parameter, a `$variable`, a field of no named type), so
it may be any implementation: guzzle's `$request->getHeaderLine()` and got's
`response.setHeader()` in a test server's callback. A marker base
(`Sendable`, `JsonSerializable`, `Closeable`, an exception root) does not
count, nor a Ruby base or mix-in (a class's own methods stay its own), nor a
member extension function. 477 rows: got 191, guzzle 253, the rest JVM and
C# tests; 1,009 are left unmarked — Ruby 239, PHP 137, TypeScript 124, Rust
100, C# 76, Swift 61, JavaScript 55, C++ 50, Kotlin 47, Go 34, C 33, Java 26,
Python 17, TSX 6, Scala 4. The mark does not know which members the library
type declares: symfony-demo's `$user->getFullName()` is marked beside the
`getRoles()` `UserInterface` does declare. 0.5.30 marks the C and C++ calls
on `std` (`std::async(…)`, and a member of a field or local declared with a
`std::` type, as written, `Def::written_head` / `Local::written_head`: the
readers of types drop a C++ namespace), and reads C++ locals; C++ is left
with 28 unmarked rows, from 50, with 12 after 0.5.31's namespaces 6 after 0.5.32's aliases and none after 0.5.33's preprocessor branches.
Engine 0.5.38 marks four more kinds, found by reading the 801 rows 0.5.37
left unmarked: the path reaches a field, variable or function written with a
library's type, or a local constructed from a type the project does not
define (`$easy->response->getHeaderLine()` with `?ResponseInterface
$response`, `self.builder.header()` on an `http::request::Builder`, `new
\ReflectionProperty(…)`; never when the one definition is an extension, which
may be written for that very type); a bare call where a method is not in
scope by its bare name (PHP `\rewind($h)`, `\getenv(…)`); a bare name whose
one definition is an RSpec `let` of another block of the file (`uri =
conn.build_exclusive_url(…)` in an `it` beside a `let(:uri)`); and Ruby's
`dup`. A `let` is no candidate for a member call either. 576 are left
unmarked — Ruby 175, TypeScript 87, C# 75, Rust 64, Swift 61, Kotlin 42, PHP
29, Go 14, Java 12, Python 9, TSX 4, Scala 4. Read by hand, what is left is
mostly four things: extension methods called on a library's type (C#,
Kotlin, Swift), locals of a file-level callback (`test('…', () => { const
request = … })`), the members of a Ruby `Struct`, and a library's generic
holding a project type (`http::Response<Body>`). One of the C# rows is a
parse: an `#if` inside an expression costs
`HttpResponseExtensions` its class. 0.5.39 fixes that parse and links
the extensions for a library's type: 509 are left unmarked — Ruby 175,
TypeScript 87, Rust 64, Swift 49, C# 40, PHP 29, Kotlin 22, Go 14, Java 12,
Python 9, TSX 4, Scala 4. 0.5.40's block scopes leave 501: TypeScript 39
from 87, and Ruby 215 from 175 — a receiver that was no name at all
(`head name not found`) is an untyped local of its block now, and the
members of faraday's `Struct` options asked of it are the rows. 0.5.41
marks those: a member an untyped receiver is asked, of a name a type
declares with no `def` (a `Struct` member, `attr_accessor`,
`def_delegators`), may be that type's as well as the one `def`'s — 131
rows, all Ruby (`adapter` 26, `response_headers` 23, `response_body` 22,
`headers` 15, `status` 14). 383 are left unmarked: Ruby 97, Rust 64, Swift
49, C# 40, TypeScript 39, PHP 29, Kotlin 22, Go 14, Java 12, Python 9, TSX
4, Scala 4. Ruby's largest group left was a `let` shared through
`shared_examples` (`request_stub`, 20 rows of faraday's adapter examples),
which 0.5.42 reads: 367 unmarked, Ruby 81. 0.5.43 marks an attribute's
name on a typed receiver too (one that lacks the `def` has the attribute or
nothing): 314 unmarked — Rust 64, Swift 49, C# 40, TypeScript 39, PHP 29,
Ruby 28, Kotlin 22, Go 14, Java 12, Python 9, TSX 4, Scala 4. No group of
them is larger than 13 rows, and each is its own mechanism in one
repository: what a library's generic holds (`http::Response<Body>`,
`Protected<T>`'s closure parameter), a promise's methods added at run time
(got's `promise.buffer()`), a parameter no source types. Engine 0.5.82
(2026-12-04), on all 45 repositories: 9,993 rows, 1,209 of them unmarked
(1,258 with 0.5.46, 305 on the first set and 953 on the second) —
TypeScript 321, Ruby 229, Rust 128, Swift 127, Kotlin 110, PHP 88, Java 60,
Python 46, C# 37, Scala 32, Go 17, C++ 7, TSX 4, JavaScript 3.) The 2,114 by language: PHP 445, TypeScript 405, Ruby 304, C# 196, Rust 192,
C++ 169, Swift 94, Kotlin 79, JavaScript 71, Java 49, Go 34, C 33, Python
20, TSX 19, Scala 4. They are still an upper bound: the marks are
conservative, and PHP's and TypeScript's rows are mostly PSR-7 and Node
names on parameters the source gives no type (`$request->getUri()`,
`response.setHeader(…)`).

### The polyglot audit on native graphs

`benchmarks/polyglot.py` runs every tool on the native graphs of the audit's
repositories (built into `graphlore-native/`). The current run, on all 45, has
[a page of its own](benchmark-polyglot.md); this is what the audit found in
the engine on the way there. The first run, on the first 31 repositories
(2026-11-16; findings per id, summed over the repositories):

| Finding | native graphs |
|---|--:|
| `FETCH-SHADOW-SPAN` (high: fetch returns another definition's span) | 0 |
| `FETCH-NO-SPAN` (fetch falls back to a line window) | 0 |
| `FETCH-ENCLOSING-SPAN` (fetch returns the definition around the node) | 1 |
| `SLOW` (a call over the time limit) | 0 |
| `SKELETON-EMPTY` (a file with definitions yields no symbols) | 5 |
| `TEST-PATH-MISSED` (a file holding tests is not seen as a test file) | 2 |
| `REPLY-TOO-LARGE` (a reply over 90 KB with default arguments) | 5 |
| `ROUTES-SILENT-EMPTY`, `IMPORTS-UNCLASSIFIED`, `UNREFERENCED-LISTS-A-TEST` | 1 |
| `GRAPH-ORPHAN-NODES` (info) | 20 |

Every tool answers on every native graph, `communities` and
`label_communities` included since the engine detects communities (engine
0.3.0; an `AMBIGUOUS-LABELS` that run found, six `.filter()` object-key
functions in one file listed alike, was a display bug of graphlore's, now
fixed). The run took 134 s of tool time. What the native graphs raised then:

- **`REPLY-TOO-LARGE`** comes from their denser edges, not from wrong ones:
  more edges make other nodes the hubs the audit picks, and those are big.
  guzzle's `CurlFactory` is one class of 3,100 lines that `fetch` returns
  whole (it always returns the first node it is asked for), retrofit's `Call`
  has a 98 KB neighbor list, and cpr's cross-language `same_names` is long.
- **`SKELETON-EMPTY`** is a file that holds only constants
  (`docs/docusaurus.config.ts`): they are nodes, but not spans, so `skeleton`
  lists nothing. `fetch` reads such a node's own lines (`region_start` to
  `end_line`).
- **`TEST-PATH-MISSED`**: ureq's `src/run.rs` and aspnetcore-realworld's
  `build/Program.cs` hold tests that no path rule recognises.

Rerun with engine 0.4.0 and its shared state, the audit raises nothing new
but one convention finding, fixed since: `graphlore_surprises(limit=0)` cut its
`shared_state` list without saying how much (`shared_state_left_out` does now).
`SKELETON-EMPTY` went from 5 to 0, and the tool time stayed at 131 s.

Rerun on graphs built by engine 0.5.3, again by 0.5.4 through 0.5.27
(2026-11-18) and by 0.5.42 (2026-11-20, 279 s for the whole run), the audit
raises nothing on the native graphs but its
`GRAPH-ORPHAN-NODES` note on 19 of them; 115 to 172 s of tool time (on the 0.5.7 run, retrofit's build through `graphlore_build` took 5.1 s and was reported `SLOW` for crossing 5 s). What the table above still listed is
gone:

- **`REPLY-TOO-LARGE`**: `graphlore_neighbors` cuts a hub at `limit` and says
  how its neighbors split by relation, `graphlore_fetch` cuts one definition
  over 8,000 tokens at a line and names the budget that returns all of it,
  and `graphlore_same_names` lists the first 25 definitions of a name
  ([tools](tools.md)). As JSON, the 752 neighbors of retrofit's `Call` went
  from 99 KB to 25 KB, guzzle's 3,100-line `CurlFactory` from 124 KB to 29 KB,
  cpr's 647 definitions named `TEST` from 134 KB to 6 KB.
- **`ROUTES-SILENT-EMPTY`**: express's examples take the framework by
  `require('../../')`; a relative import of the directory whose `package.json`
  names a server framework now counts as importing it (139 route nodes).
- **`TEST-PATH-MISSED`** and a `FETCH-SHADOW-SPAN` this run raised were the
  audit's own: `[Test],` as an element of a list, `#[cfg(test)]` on a `let`,
  and Ruby's `class ActiveSupport::TestCase` compared by its whole name.

Rerun on graphs built by engine 0.5.79 (2026-11-23, 93 s of tool time), with
the audit's reply limit lowered from 90 KB to 35,000 characters (what Claude
Code, Codex and Gemini CLI keep) and `graphlore_bridges` and
`graphlore_god_nodes`' `rank=` modes added to it: no reply over the limit,
and nothing new but retrofit's build through `graphlore_build` (7.9 s,
`SLOW`) and guzzle's `noBodyProvider()`, a PHPUnit data provider listed as
unreferenced. The first run of the day found 112 googletest cases in cpr's
`graphlore_unreferenced`: since engine 0.5.76 names `TEST_F(Fixture, Name)`
`Fixture.Name`, the rule that skipped a test named `TEST` no longer matched.
A test file's definition written as a test macro is skipped now.

An earlier version of this page reported a rerun "with engine 0.5.2" that had
in fact read graphs engine 0.5.1 built: the audit kept a native graph it found
on disk. It now rebuilds one built by another version of the engine and says
so.

The first native run also found three bugs that had nothing to do with the
engine, fixed since. A Go function type in a map type
(`map[string]func() hash.Hash`) was taken for a function named `string`, in
`spans.py` as well as in `generic.rs`. `neighbors` listed one row where two
nodes reference each other. `path` and `explain` read the default output
directory when `GRAPHLORE_OUT_DIR` named another one.

Rerun on graphs built by engine 0.5.82 (2026-12-04, graphlore 0.9.0), on both
sets, 45 repositories: no tool errors, 197 s of tool time, and beside the
`GRAPH-ORPHAN-NODES` note on 32 graphs it raises retrofit's and zod's builds
through `graphlore_build` (8.7 s and 5.1 s, `SLOW`), scopt's four test
objects in `graphlore_unreferenced`, a library of test helpers no rule names
as test code (swift-argument-parser) and one reply over the limit that the
0.5.79 run did not have: `graphlore_package_apis(limit=1)` in zod's own
repository, 47 KB (the list form cuts a row's `qualified_paths` and `symbols`
to the limit since: 24 KB). Each is described on
[the audit's page](benchmark-polyglot.md#findings).

### Before graphify goes: the comparison again

Measured again on 2026-11-25 (graphify 0.9.111, engine 0.5.80 with the C#
and Go sweeps' rules) before the release that drops graphify, with one more
column: of the calls graphify itself marks `EXTRACTED`, the share the native
graph has.

| Language | same definition | imports (file pairs) | calls | of graphify's `EXTRACTED` calls | bases | type references |
|---|--:|--:|--:|--:|--:|--:|
| Python | 100.0% | 212 / 219 (96%) | 2,947 / 830 (95%) | 639 / 647 (99%) | 73 / 62 (100%) | 944 / 494 (97%) |
| JavaScript | 93.5% | 250 / 305 (59%) | 1,050 / 2,057 (38%) | 723 / 1,493 (48%) | 1 / 1 (100%) | 104 / 0 |
| TypeScript | 99.4% | 527 / 634 (83%) | 790 / 687 (98%) | 611 / 623 (98%) | 25 / 20 (100%) | 1,163 / 156 (94%) |
| TSX | 99.7% | 253 / 316 (80%) | 435 / 456 (95%) | 435 / 456 (95%) | – | 51 / 4 (100%) |
| Go | 100.0% | 538 / 950 (47%) | 6,772 / 3,167 (99%) | 390 / 416 (94%) | 19 / 14 (100%) | 960 / 355 (100%) |
| Java | 98.0% | 1,112 / 1,010 (100%) | 6,209 / 5,191 (80%) | 868 / 986 (88%) | 415 / 168 (94%) | 4,293 / 1,962 (98%) |
| Kotlin | 99.5% | 368 / 333 (95%) | 4,696 / 2,228 (76%) | 1,332 / 1,734 (77%) | 96 / 56 (93%) | 1,449 / 674 (94%) |
| Scala | 100.0% | 2 / 0 | 83 / 20 (50%) | 10 / 20 (50%) | 21 / 22 (95%) | 48 / 32 (100%) |
| C# | 93.2% | 337 / 280 (29%) | 3,630 / 2,468 (96%) | 603 / 630 (96%) | 92 / 86 (99%) | 2,357 / 944 (96%) |
| Rust | 93.3% | 314 / 367 (74%) | 2,098 / 853 (86%) | 635 / 744 (85%) | 51 / 38 (95%) | 1,638 / 898 (89%) |
| Swift | 96.6% | 174 / 166 (0%) | 5,616 / 2,142 (83%) | 674 / 708 (95%) | 190 / 164 (100%) | 1,855 / 581 (79%) |
| C | 100.0% | 89 / 76 (100%) | 864 / 791 (100%) | 340 / 340 (100%) | – | 452 / 142 (100%) |
| C++ | 92.2% | 215 / 217 (99%) | 424 / 255 (52%) | 35 / 156 (22%) | 30 / 5 (100%) | 461 / 224 (95%) |
| C/C++ headers | 91.9% | 164 / 168 (97%) | 426 / 348 (87%) | 229 / 273 (84%) | 12 / 12 (92%) | 824 / 314 (90%) |
| Ruby | 99.7% | 42 / 0 | 456 / 375 (69%) | 234 / 330 (71%) | 47 / 15 (93%) | 71 / 0 |
| PHP | 80.6% | 509 / 505 (100%) | 8,900 / 6,362 (90%) | 4,525 / 4,987 (91%) | 65 / 60 (98%) | 1,482 / 213 (100%) |
| **All** | **94.2%** | **5,106 / 5,546 (77%)** | **45,396 / 28,230 (84%)** | **12,283 / 14,543 (84%)** | **1,137 / 723 (97%)** | **18,152 / 6,993 (94%)** |

The totals moved little since 0.5.62 (calls 85% → 84%, imports 76% → 77%):
what the sweeps added are edges graphify does not have either. A call only
graphify has is a gap only when it is right, so the `EXTRACTED` ones the
native graph lacks were read at their sites in the six repositories that hold
most of them:

- **retrofit's JavaScript (725 of the 770 JavaScript ones):** the minified
  bundles of its documentation site (`website/public/…/scripts`, `Ac() ->
  Gn()`), which the analysis scope leaves out as vendored.
- **guzzle (458) and kotlinpoet (384):** names matched to the wrong
  definition. A `$handler->close()` or `$f->create(…)` in one test is linked
  to the method of an anonymous class written in another test; `toString(x)`
  to a local function of another test, `assertThat(ANY.reflectionName())` to
  the test itself, `Character.isJavaIdentifierPart(code)` to the project's
  function of that name, `super.addKdoc(…)` to the method it is written in.
- **retrofit's Java (116), ureq (109):** the same kind: `new
  ToStringConverterFactory()` to a class nested in another test method, `new
  ParameterHandler.PartMap<>(…)` to the annotation `@PartMap`,
  `Request::builder().uri(…)` (the `http` crate's) to ureq's own `uri`.
  (`verify_graphify.py` checks Rust's with rust-analyzer: none is a confirmed
  edge the native graph lacks.)
- **cpr (121 + 44):** the comparison's, not the graph's. `Session::SetOption`
  has 92 overloads written out of the class; graphify hangs the calls on the
  declarations in the header and the pairing lands on another overload. Read
  in the native graph, `SetOption → SetUnixSocket`, `Get → PrepareGet`, `Put →
  makeRequest` and `prepareCommonShared → prepareProxy` are there, `EXTRACTED`.
- **faraday (80):** mostly receivers the engine types and graphify guesses
  (`stack.delete(stub)` on an array, `@names.include?` on a set, `env.body`),
  and one real gap: a bare name as a hash's value (`{ status: status, body:
  body }` in `Response#to_hash`) was read as no call at all. It is a case now
  (`ruby/bare-name-as-a-hash-value`, `found_by("comparison")`) and the engine
  reads it (12 calls more in faraday, 6 in thor).

So no language keeps graphify for its edges, and 0.9.0 drops it (the
roadmap below, release B).

## Roadmap

1. **Phase 1: definitions, spans, containment, headings.** Done.
2. **Phase 2: imports and references in all 14 languages.** Done (this page).
3. **Communities and incremental updates.** Done (this page).
4. **Shared state and resources.** Done (this page): what two definitions
   couple through without a call.
5. **HTTP routes and requests.** Done (this page): route nodes with full
   paths in all 14 languages (Swift, Scala, C and C++ since 0.10.0), and the
   requests that reach them. The call-path
   check of shared-state pairs is the engine's ([above](#implicit-coupling));
   git co-change is read on graphlore's side
   ([concepts](concepts.md#files-that-change-together)).
6. **No CLI behind the CLI tools.** Done for the tools: `query`, `path` and
   `explain` are answered over graph.json in Python, community naming is the
   names derived from the graph (the default), MCP sampling or
   `graphlore_set_labels`, and `graphlore://report` is made
   from graph.json. The package-API extractor is native too: `api.rs` reads the
   same import and reference facts as the code graph, and `apis.py` retains only
   the stdlib-ast Python reader and the public result conversion.
7. **Native by default, in three releases.**
   - **A (done):** the `graphlore-engine` wheels on PyPI
     (`.github/workflows/engine-wheels.yml`: Linux x86-64 and ARM on glibc,
     x86-64 on musl, macOS universal2, Windows x64), an `engine` extra the
     plugin installs, and `auto` the default: native when the engine is
     installed, graphify otherwise. `graphlore_add`, `mode="deep"` and
     `no_viz` say they are going, and graphlore writes its own `graph.html`.
     Each engine release is published by pushing its `engine-vX.Y.Z` tag.
   - **B (done in 0.9.0):** graphify goes: `_run_cli`, the `graphify`
     extra, `graphlore_add`, `mode`, `no_viz` and `GRAPHLORE_BIN`;
     `graphlore-engine` is a dependency of graphlore. Builds write
     `graphlore-out/` and `.graphlore_labels.json`. In 0.9.0 itself a
     `graphify-out/` graph was still read, and the first build moved the
     folder to `graphlore-out/`.
   - **C (done in 0.10.0):** what read graphify's graphs
     went: `resolve.py`'s added edges, `ImportChecker`'s rejection of
     name-resolved imports, the `graphify-out/`, `.graphify_labels.json` and
     `GRAPHIFY_*` fallbacks. Only the engine's `graphlore-out/graph.json` is
     read.

   graphify stays a tool of two benchmarks only (`compare_engines.py`,
   `verify_graphify.py`, which read its graph.json themselves), never a
   dependency; the audit (`polyglot.py`) reads native graphs only.

### After graphify

What graphify does and the engine does not. None of it holds back the switch;
each is a piece of work of its own:

- **Languages:** Zig and Objective-C++ (graphlore's extension tables list
  them; the engine counts their files in `not_read`), Objective-C's global
  method pool for an `id` receiver (since 0.5.87 its definitions, imports
  and messages are read), and Lua's `dofile`
  (since 0.5.87 Lua's and Elixir's definitions, imports and calls are
  read). The next languages go by enterprise use: Objective-C, Dart,
  Groovy, VB.NET, F#, Apex, PowerShell, Bash, Terraform/HCL, T-SQL, R and
  COBOL, then Zig and the rest.
- **What graphify does with an LLM:** semantic extraction of documents, papers
  and images (a native version would ask the host model by MCP sampling),
  `mode="deep"`'s inferred edges, sources added by URL (what `graphlore_add`
  did until 0.9.0), concept nodes. (Rationale comments are read without a
  model since engine 0.5.87, by their markers: "Comments that state a
  reason" above. So are package manifests, Vue / Svelte / Astro components
  and SQL schema files.)
- **Where the engine has less than graphify** (the comparison above, last
  measured with engine 0.5.80; the C++ calls have moved since with 0.5.83's
  operators, constructors and overload ranking, and were not measured again): imports
  in Swift, C#, Go and JavaScript; calls in JavaScript, Scala, C++, Kotlin and
  Ruby; the confirmed edges `verify_graphify.py` still lists; the Python `super`
  row of `results-neutrality.json`; the calls `unresolved.py` leaves on the
  second set of 14 repositories.
