# The name-resolution rules, language by language

What a name means is not a property of a repository: each language defines
it, in a finite list of rules — where a name is in scope, what an import
binds, where a member is looked up, which overload is called. The native
engine's resolver was written the other way round, from the edges real
repositories showed missing, and every new repository showed some more
([native-engine.md](native-engine.md#a-second-set-of-repositories)). This
page is the list itself: one rule a line, with the place the language
defines it, a few lines of source that exercise it and whether the engine
follows it.

Back to the [README](../README.md) · [Native engine](native-engine.md) ·
[Polyglot audit](benchmark-polyglot.md)

`benchmarks/conformance.py` holds the cases and reruns them; a case is a
small project, the edge the rule says is there and, where the rule is about
one name hiding another, the edge that must not be:

```bash
python benchmarks/conformance.py                 # every case
python benchmarks/conformance.py --only rust     # one language
python benchmarks/conformance.py --failed        # what is left
python benchmarks/conformance.py --baseline benchmarks/results-conformance.json   # fixed / broken since
python benchmarks/conformance.py --markdown      # the tables below
```

Measured 2026-12-13 with graphlore-engine 0.5.87: **3472 of 3907 rules hold**
(356 of the first 406 with 0.5.45); the 435 that do not are the open cases of
nine sweeps (a language's specification and its compiler read section by
section): 152 of Scala's, 65 of Ruby's, 59 of PHP's, 56 of Swift's, 54 of
C++'s, 23 of JavaScript's, 15 of Objective-C's, 8 of Elixir's and 3 of Lua's. Ten came from the
Go type checker and rust-analyzer run on whole repositories; fifteen from the Kotlin and Swift
compilers' tests (type checks, casts, `catch`, aliases); thirty-nine from two
compilers' own test suites ([native-engine.md](native-engine.md#the-compiler-as-the-judge)):
TypeScript's (block scopes, type parameters and their bounds, parameter
properties, enum members, the types of aliases and signatures) and Scala's
(packages, named arguments, extensions, patterns).

## What this list is, and is not

- **It is the scoping rules**: scopes and shadowing, imports and their
  forms, member lookup through bases, mix-ins and extensions, overloads by
  the number of arguments, and the types the source writes (a parameter, a
  field, a local assigned a construction, a declared result, one type
  argument). These are decidable from the text of a project, and a rule the
  engine does not follow here is a defect with a name.
- **It is not type inference.** What Kotlin, Swift, Rust or TypeScript infer
  for an expression is the compiler's work and is not a line of this page;
  where the source writes no type the engine says `INFERRED` or nothing.
- **It is not complete.** A language's definition has more rules than its
  table has rows (C++ templates and overloads by conversion, Scala
  implicits, Python metaclasses, Ruby `method_missing` are not here). A rule missing from the
  table is not known to hold: add the case, then look.
- **The places named** (a specification's section, by its title) were
  written from memory of those documents, not checked against a copy.

A case that fails is the engine's open defect of this kind. None does now;
with 0.5.45, 50 of the first 406 did, and they were few rules written in many
languages. What 0.5.46 closed, by rule:

- **A type written in an expression.** A cast used at once: Java and C#
  `((Repo) o).find()`, C# / TypeScript / Kotlin `x as Repo`, Swift
  `x as! Repo`, Go `x.(*Repo)`.
- **A null-safe call.** C# `r?.Find()`; a Kotlin parameter typed `Repo?`
  (the `?.` was read, the type was not).
- **A binding that takes an optional apart.** Rust `if let Some(r) = opt`
  and Swift `if let r = opt` / `guard let r = opt` on a parameter; Scala
  `case r: Repo =>`; Java's resource variable in `try (Repo r = open())`;
  the `it` of Kotlin `r.let { … }`.
- **A member of an enum's value.** `Color.RED.label()` in Java, Kotlin,
  Swift and PHP.
- **A type alias.** Kotlin and Swift `typealias Store = Repo`, a Ruby
  constant assigned a class, C++ `namespace u = util;`.
- **A variable outside a function, typed by its value.** Go
  `var store = &Repo{}`, a Kotlin top-level `val store = Repo()`, a Ruby
  instance variable (`@repo.find`); and a Scala `val` in a method, which
  was no local at all.
- **A function named, not called.** Java `this::helper`, PHP
  `[$this, 'handle']`, Kotlin `::handle` (it was a `calls` edge), Scala's
  `r.size` on a method that takes nothing (it was `references`).
- **Paths through the module itself.** Rust `self::f()`, and `super::f()`
  in an inline module; a C# `global using`; `m.Repo` as a type through a
  TypeScript `import * as m`; the names bound by a JavaScript
  `await import('./m.js')`.
- **Objects.** A method of a JavaScript object literal called through the
  constant holding it, a method assigned to `F.prototype` on a local
  assigned `new F()`, a TypeScript getter read as a value, a TypeScript
  optional parameter `r?: T`.
- **Shadowing.** A second Rust `let` of a name is the name from there on;
  a C parameter hides a function of its name; a use written before a local
  is declared is no use of it.
- **`super`.** Ruby's bare `super` and `super(x)`.
- **The rest.** A C++ range-`for` over `std::vector<T>` with `auto&`, a
  C++ nested class written `Outer::Inner&`, PHP `C::class` and
  `new static()`, and a generic Java class the project names `Box`.

Eight cases were added with 0.5.47, each a rule found by reading the edges
only graphify had on a repository: a pytest fixture as the type of a test's
parameter, `super(…)` / `this(…)` and `: base(…)` / `: this(…)` as constructor
calls, a C# static class beside its generic namesake, a `using` of a
namespace written as a block, `$` as part of a TypeScript name, a TypeScript
name that is a type and a value, and a C++ class written with an export macro
(`class API Env {`).

Each change was measured on the 45 audit repositories as well, by reading
the edges it added and removed at their source lines; the page on the
[native engine](native-engine.md#the-rules-themselves) has the numbers.
Every case has been compiled by its own language
(`benchmarks/verify_cases.py`; run again on 2026-12-04, 1,057 of 1,057
accepted in the twelve languages whose compiler was at hand, and the 397 C#
and 52 Swift cases not compiled again for want of `dotnet` and `swiftc`). The Versions column is
the oldest version of the language whose compiler accepts the case, where the
compiler can be asked (`verify_cases.py --min-version`: Java, Kotlin, Scala,
C#, Swift, C, C++); `all` is the oldest version asked, `–` a language with no
such flag. Each language's header says how its cases were found and how many
cite the place the rule was read in the language's own tools
([rule-sources.md](rule-sources.md)).

Passing every case says the engine follows the rules written here, not
every rule of each language: see the limits above.

Four cases failed for the cases' own sake and were corrected: a decorator
is a `references` edge, not `uses`; a C local declared as a function
pointer is a definition of its own that the call reaches; generic cases
named `Box` / `value` / `get` ran into the wrapper names, which is now a
case of its own; and an object literal's method named `get` is a library's
name to the engine, so the case names it `fetchAll`.

## In precise mode

Where a compiler-grade SCIP index is at hand, graphlore checks the graph
against it at read time ([concepts](concepts.md#a-compilers-answer-scip-indexes)):
the rules this list holds that need what only a type checker knows are the
indexer's to settle. `--scip` reads the cases that way, with the language's
indexer run on each case's project (scip-go, scip-dotnet, scip-typescript,
rust-analyzer, scip-java through javac and scip-ruby):

```bash
python benchmarks/conformance.py --only go,csharp --scip --jobs 4 --baseline benchmarks/results-conformance.json
```

Measured 2026-11-27 (engine 0.5.80, scip-go 0.2.10, scip-dotnet 0.2.16, the
same with the .NET 8 and the .NET 10 SDK), and not measured again since: the
engine alone held 600 of the 715 Go and C# cases then (all 715 with 0.5.82,
the tables below), precise mode 675 — Go 314 of 318, C# 361 of 397. Two the engine holds break, both the
indexer's errors (a type parameter's constraint naming one declared after
it, in scip-go; the more specific of two generic overloads, in scip-dotnet).
What stays open is mostly what an index does not say: a relation it marks
no access for (an `indirect_call` of a method group, a `dispatches_to`), an
implicit call it records no occurrence of (a base constructor, `GetAwaiter`
of an extension, an indexer's `Count` for `l[^1]`), and a name a property
pattern or attribute argument writes.

The other five languages with an indexer here lose nothing: TypeScript 60 of
60, JavaScript 31 of 31, Java 71 of 71, Ruby 37 of 37 in precise mode. Rust
was 75 of 75 before its sweep; of the 285 cases after it, precise mode held
264 and the engine alone 197 (rust-analyzer settled the ones that need a
type: patterns, operators, `Deref`, aliases; with 0.5.82 the engine alone
holds all 296 Rust cases). Python holds 52 of 52 with
scip-python, C 17 of 17 and C++ 46 of 46 with scip-clang, PHP 37 of 37 with
scip-php, Scala 37 of 37 and Kotlin 55 of 55 through SemanticDB and
scip-java — 1382 of the 1443 cases the thirteen languages had then (the
list has 3907 now). Ruby's `module-method-is-no-bare-call` held only there at the time;
since engine 0.5.81 a bare Ruby call never guesses a module's method, and the
engine holds it alone.
Nine of the Java cases came from what scip-java contradicted on gson
(overloads told apart by a library type), and the engine follows them.
`results-conformance-scip.json` holds the state. Swift has no indexer
([concepts](concepts.md#what-could-not-be-measured-here)).

## The rules

### python (196 of 196)

The Python Language Reference, 'Naming and binding' (4.2) and 'The import system'.

Found by: the specification 36, a compiler 23, comparison 0, the grammar 4, the language's own tools 8, a sweep of them 125. With the place it was read in the language's own tools: 158.

| Rule | Case | Versions | Engine |
|---|---|---|---|
| a module-level function is in scope in every function of the module | `module-function` | – | yes |
| a nested function sees the names of the function around it | `enclosing-scope` | – | yes |
| a name bound in a function is local to it and hides the module's | `local-hides-global` | – | yes |
| `from m import f` binds f to m's definition | `from-import` | – | yes |
| `from m import f as g` binds g | `import-alias` | – | yes |
| `import pkg.m` then `pkg.m.f()` is m's f | `module-attribute` | – | yes |
| `from .m import f` is relative to the package of the importer | `relative-import` | – | yes |
| `from m import *` binds m's public names | `star-import` | – | yes |
| `self.m()` is the class's method | `self-method` | – | yes |
| an attribute not on the class is looked up on its bases (the MRO) | `inherited-method` | – | yes |
| `super().m()` is the next class's m | `super` | – | yes |
| calling a class constructs it | `class-call` | – | yes |
| a parameter annotated with a class has that class's methods | `annotated-parameter` | – | yes |
| `self.repo = Repo()` in __init__ types self.repo | `attribute-assigned-in-init` | – | yes |
| `Cls.create()` is the class's own method | `classmethod-via-class` | – | yes |
| a local assigned a construction has that class's methods | `local-typed-by-value` | – | yes |
| a decorator is a use of the name it is written with | `decorator` | – | yes |
| a call's annotated result gives the methods of what it returns | `return-annotation` | – | yes |
| an attribute annotated in the class body has that type | `class-attribute-annotation` | – | yes |
| a property read is what its getter returns | `property` | – | yes |
| `with f() as x` binds x to what f returns | `with-as` | – | yes |
| a loop variable over `list[T]` is a T | `for-over-annotated-list` | – | yes |
| a comprehension's variable over `list[T]` is a T | `comprehension` | – | yes |
| `import pkg.m as mm` binds mm to the module | `module-alias` | – | yes |
| `from pkg import m` binds the submodule m | `submodule-import` | – | yes |
| a name the package's __init__ imports is a name of the package | `package-reexport` | – | yes |
| an import inside a function binds the name in that function | `function-local-import` | – | yes |
| pytest hands a test the result of the fixture its parameter names (conftest.py) | `pytest-fixture` | – | yes |
| `except E as e:` and `except (A, B):` name the types caught | `except-clause` | – | yes |
| of two bases with the method, the first listed wins | `mro-first-base` | – | yes |
| a method only the second base has is found there | `mro-second-base` | – | yes |
| a class nested in a class is reached through it | `nested-class` | – | yes |
| a static method is found on the instance too | `staticmethod-via-self` | – | yes |
| a call in a class body is the class's | `class-body-call` | – | yes |
| a function passed by name is a use of it | `function-as-value` | – | yes |
| a base imported under another name is still the base | `inherited-from-aliased-import` | – | yes |
| a function named as a value is a use of it | `function-named-as-value` | – | yes |
| a member read through a typed parameter is the member of its type | `member-of-a-parameter` | – | yes |
| a name bound in a class body is no name of its methods: a bare call is the module's | `class-scope-not-in-methods` | – | yes |
| a name bound anywhere in a function is local to all of it, before the binding too | `bound-later-is-local` | – | yes |
| `global x` makes an assignment in a function write the module's variable | `global-statement` | – | yes |
| `from m import *` binds only the names of m's `__all__` | `star-import-respects-all` | – | yes |
| `from m import *` without `__all__` binds no name that starts with `_` | `star-import-skips-underscore` | – | yes |
| a lambda's parameter is a name of the lambda: it hides a function of its name there | `lambda-parameter-hides` | – | yes |
| a type parameter (`def f[T](x: T)`) hides a class of its name in the function | `pep695-type-parameter` | 3.12– | yes |
| `self.x` of a class attribute is the class's attribute | `class-attribute-through-self` | – | yes |
| a bare name a module neither defines nor imports is a builtin or nothing: never a definition of another module | `name-of-another-module-needs-import` | – | yes |
| `State.CLOSED` of an `enum.Enum` subclass is a member of the enum: a reference to the enum | `enum-member-names-its-enum` | – | yes |
| a parameter's default value is read where the function is defined: a module variable written there is read by the method | `default-value-reads-the-name` | – | yes |
| a module variable assigned a type (`Number = Union[int, float]`) written as an annotation is a reference to the alias | `type-alias-in-annotation` | – | yes |
| a member of a field annotated `A \| B \| None` is the one type of the union that has it; never the class's own method of the name | `union-annotated-field-member` | – | yes |
| `self.request = request` in `__init__` with `request: Request` types the field, also in a class with a library base | `field-typed-by-its-parameter` | – | yes |
| `self.cache = cache or Cache()`: the value is one of the two operands; the one nothing types rules nothing out | `or-value-is-either-operand` | – | yes |
| `a if c else make()`: the value is one of the two branches | `conditional-value-is-either-branch` | – | yes |
| a result annotated `-> Any` is whatever the body returns: the annotation names no type | `any-return-says-nothing` | – | yes |
| `cache.get_many` passed as an argument is the bound method, handed over to be called: an indirect call, as a function's name is | `bound-method-handed-over` | – | yes |
| `merge(self.items, other)` where `items` is a `@property` passes what the property gives: a reference, never an indirect call | `property-read-is-not-handed-over` | – | yes |
| `check = None` and then `def check(...)` under an `if`: the name is the function wherever the `def` ran, never unknown for the `None` | `def-beside-a-local-of-its-name` | – | yes |
| what a library gives (`parser.parse_args()`) is the library's: a project class that happens to have the attributes read from it is not its type | `library-value-is-not-guessed-by-its-attributes` | – | yes |
| `log.open("w")` is the method of whatever `log` is: its first argument is not a path, and no file is touched by that name | `method-named-open-is-not-the-builtin` | – | yes |
| `models.Box[int]` is the class Box of the module, as `Box[int]` is: the name subscripted is the type and the rest its arguments, for a parameter, a field and a result | `generic-type-through-its-module` | – | yes |
| `xs: t.List[Item]` is a list: what is called on `xs` is the list's, and an element of it is an Item, as with `List[Item]` | `container-through-typing-module-is-not-its-element` | – | yes |
| `Annotated[Foo, ...]` is Foo with notes, and `Final[Foo]` says how the name is bound: the type is the first argument, with the names imported or through `typing` | `typing-qualifiers-are-their-argument` | – | yes |
| `Union[Foo, None]` is `Optional[Foo]`: a Foo for a parameter, a field and a result; of `Union[A, B]` a member is the one type that has it | `union-with-none-is-optional` | – | yes |
| a fixture written as a generator is declared by what it iterates (`-> Iterator[Server]`): the test's parameter is the Server it yields, not the iterator | `yield-fixture-gives-what-it-yields` | – | yes |
| `self.kind: Kind = pick(x)` declares the attribute a Kind for every method of the class: a member read on it is Kind's, whatever the value's own type has of that name | `attribute-declared-with-a-value` | – | yes |
| `k: Kind = raw.pick()` declares the local a Kind: where nothing types the value, a member called on it is Kind's | `annotated-local-where-the-value-says-nothing` | – | yes |
| a class that has every member of a `Protocol`, each method with its parameters, is one without naming it: a call through the Protocol reaches its method; a class that lacks a member or takes other parameters is none | `protocol-is-satisfied-by-shape` | – | yes |
| a function or class definition binds its name in the block it is written in, hiding an outer one | `nested-function-hides-module-function` | – | yes |
| with `nonlocal helper` an assignment in the inner function rebinds the outer function's name, so a call of helper there is the outer one; without it the assignment makes helper local | `nonlocal-keeps-the-outer-name` | – | yes |
| a `global` in the nearest enclosing scope that binds the name makes the inner function's free name the module's, not an outer function's | `global-in-middle-scope-makes-free-names-global` | – | yes |
| a default value and a decorator written on a method are evaluated in the class body, where a class attribute / function of that name hides the module's | `python-method-default-and-decorator-read-class-scope` | – | yes |
| pkg/__init__.py wins over pkg.py for `import pkg` in the same directory | `package-beats-module-of-same-name` | – | yes |
| `import ns` is ns.py when ns/ is a directory with no __init__.py | `module-beats-namespace-directory` | 3.3– | yes |
| an assignment expression `(h := Maker())` binds h in the current block, so it hides a function of its name there | `walrus-binds-a-local` | 3.8– | yes |
| a `for` loop target binds the name in the block: it hides a function of its name in the whole function | `for-target-hides-function` | – | yes |
| the names after `as` in `with` and `except` bind in the block and hide a function of their name there | `as-target-hides-function` | – | yes |
| a capture pattern of a `match` case binds its name in the block, hiding a function of its name | `match-capture-hides-function` | 3.10– | yes |
| a `type X = ...` statement binds X in its block: it is a definition other code names | `type-statement-binds-its-name` | 3.12– | yes |
| a name that is the target of a `del` is bound in the block, so it is local to all of it | `del-target-is-local` | – | yes |
| a comprehension's iteration variable is a name of the comprehension only: after it the name is the enclosing scope's | `comprehension-variable-does-not-leak` | – | yes |
| a module-level definition is found before the builtins namespace | `module-function-shadows-builtin` | – | yes |
| `nonlocal x` names the binding of the nearest enclosing function that has one | `nonlocal-nearest-binding` | – | yes |
| in a class body a comprehension's outermost iterable is read in the class scope, its element expression is not: there a name is the global one | `class-comprehension-skips-class-scope` | – | yes |
| in a class body a name assigned there is still the global one on the right of its own first assignment | `class-body-name-falls-back-to-global` | – | yes |
| a class defined in a function reads that function's locals from its body (the class scope is skipped only for methods) | `class-body-sees-enclosing-function-local` | – | yes |
| a method's annotation is read in the class scope: it names a class nested in the class before a module-level one | `annotation-in-class-sees-class-names` | – | yes |
| an annotation scope directly in a class sees the class's names: the value of a `type` alias in a class body is looked up in the class first | `type-statement-in-class-sees-class-names` | 3.12– | yes |
| a generic function's default values are evaluated outside its annotation scope: a type parameter hides a class only in annotations | `type-parameter-not-in-default` | 3.12– | yes |
| a generic function's decorators are evaluated outside its annotation scope: `@T` is the class T, not the type parameter | `decorator-not-in-type-parameter-scope` | 3.12– | yes |
| a type parameter's bound is the class it names and types the parameter's members | `type-parameter-bound-names-a-class` | 3.12– | yes |
| the type parameter of a generic class is a name of its methods (the annotation scope is not the class scope) | `type-parameter-visible-in-method-body` | 3.12– | yes |
| the value of a `type` alias is looked up lazily: it names a class defined after it | `type-statement-forward-reference` | 3.12– | yes |
| a free name resolves at run time: a function reads the module variable whatever is assigned to it later | `free-variable-of-a-later-global` | – | yes |
| each identifier of a target list is bound, to its item of the value | `tuple-unpacking-binds-each-target` | – | yes |
| `a = b = value` binds the value to every target | `chained-assignment-binds-every-target` | – | yes |
| an augmented assignment target is a binding: `counter += 1` in a function with no `global` makes counter local | `augmented-assignment-makes-a-local` | – | yes |
| a name annotated in a function (`conf: Maker`, no value) is local to it and has the annotated type | `annotation-alone-makes-a-local` | – | yes |
| an assignment expression inside a comprehension binds its target in the containing function, not in the comprehension | `walrus-in-comprehension-binds-outside` | 3.8– | yes |
| a `__name` written in a class body is the private name of that class, so a call in A reaches A's method, not the same-spelled one of a subclass | `python-private-name-mangling` | – | yes |
| a type parameter's bound names a class defined after the function (lazy evaluation) | `python-type-param-bound-lazy` | 3.12– | yes |
| a function defined in a package's `__init__.py` is a name of the package: `from pkg import helper` and `pkg.helper()` are that definition | `package-init-definition` | – | yes |
| a directory with no `__init__.py` inside a regular package is a namespace subpackage: `from pkg.sub.m import f` is pkg/sub/m.py's f | `namespace-subpackage-in-regular-package` | 3.3– | yes |
| a top-level directory with no `__init__.py` is a namespace package: `from ns.sub.m import f` is ns/sub/m.py's f | `namespace-package` | 3.3– | yes |
| `import pkg.m` binds `pkg`, not `m`: a bare `m.f()` is no call of pkg/m.py's f nor of a root module m's | `import-binds-top-level-name-only` | – | yes |
| a package whose `__init__` imports from `.foo` has the submodule `foo` as an attribute: `import spam; spam.foo.make()` is spam/foo.py's make | `submodule-is-attribute-of-parent` | – | yes |
| `from ..m import f` imports from the parent package of the importer, not from its own package | `relative-import-parent-package` | – | yes |
| `from . import m` binds the submodule m of the importer's own package, so `m.f()` is that module's f | `relative-import-dot-module` | – | yes |
| `from pkg import m` is the attribute `m` of pkg when its `__init__` defines one, not the submodule pkg/m.py | `from-import-attribute-before-submodule` | – | yes |
| each comma-separated clause of an import statement binds its own name, with its own `as`; a parenthesised from-list too | `import-several-clauses` | – | yes |
| an import after `global f` binds the module-level name f, which another function then calls | `import-follows-global-statement` | – | yes |
| `from pkg.m import f` written in a class body binds a class attribute; a method's bare `f()` is the module-level f | `import-in-class-body-not-in-methods` | – | yes |
| a star import binds the names the module itself imported (no `__all__`, no underscore): g, imported by m from n, is a name of m | `star-import-includes-imported-names` | – | yes |
| `__all__ = ["m"]` in a package's `__init__` makes `from pkg import *` bind the submodule m | `star-import-all-names-submodule` | – | yes |
| with `from __future__ import annotations` a parameter annotated with a class defined further down is typed by it: `r.find()` is Repo.find | `future-annotations-forward-reference` | 3.7– | yes |
| `pkg.m.counter` written or read through the module is a write or read of the module variable counter of m | `module-attribute-variable` | – | yes |
| `m.f()` where m defines both f and a module `__getattr__` is m's f | `module-getattr-only-when-missing` | 3.7– | yes |
| an absolute `import util` in pkg/a.py is the top-level util.py, not the sibling pkg/util.py | `absolute-import-ignores-sibling` | – | yes |
| in a diamond `D(B, C)` with `B(A)` and `C(A)` the MRO is D, B, C, A: `D().m()` is C.m, not the A.m that B inherits | `c3-diamond-takes-the-subclass-before-the-shared-base` | – | yes |
| `Config.limit = 3` assigns the class attribute of Config, not another class's `limit` | `class-attribute-assigned-through-the-class` | – | yes |
| `m.size` where `size = Field()` in the class (a descriptor) is a read of that class attribute, not of another class's `size` | `descriptor-attribute-is-read-as-the-class-attribute` | – | yes |
| `class C(metaclass=Meta)` names the class Meta: a use of it from C | `metaclass-keyword-is-a-use` | – | yes |
| `C.create()` where C does not define `create` and its metaclass does: the metaclass's method is the one called | `attribute-of-a-class-falls-back-to-its-metaclass` | – | yes |
| a class body defined in a function sees the function's locals (a nested def) before the module's names | `class-body-sees-enclosing-function` | – | yes |
| `__class__` in a method is the implicit closure cell of the class being defined: `__class__.helper(self)` is that class's helper | `dunder-class-names-the-class` | – | yes |
| a base written `Base[int]` is a use of the class Base: the subscript only parameterizes it, so the subclass inherits Base's methods | `generic-base-subscript-is-the-base` | – | yes |
| a string annotation (a forward reference) `"Later"` is a use of the class of that name | `string-annotation-names-the-class` | – | yes |
| a decorator is evaluated in the scope that contains the definition: in a class body a name bound there is the one meant, not the module's | `decorator-in-class-body-is-the-class-scope-name` | – | yes |
| a parameter or return annotation is evaluated where the def is written: in a method, a class named in the class body is the one meant | `annotation-in-method-sees-class-scope` | – | yes |
| the inheritance list is evaluated in the scope that holds the class statement: inside a class body a base named there is the class-scope one | `base-written-in-class-body` | – | yes |
| a class defined in a function takes a base written there from the function's locals, not the module's class of that name | `base-written-in-function` | – | yes |
| a parameter's default value is evaluated outside the annotation scope of `def f[T]`: `T` there is the module's class, while `T` in an annotation is the type parameter | `pep695-default-is-outside-the-type-parameters` | 3.12– | yes |
| `class Bag[T](Base[T])`: the base is the class Base subscripted, written in the type scope where T is the type parameter, never the module's class T; a method's annotation `T` is the type parameter too | `pep695-generic-class-base-sees-the-type-parameter` | 3.12– | yes |
| a `type` statement's value is read in its own annotation scope: `Item` in `type Items[T] = list[T] \| Item` is the module class, `T` is the alias's type parameter, not the module class T | `type-statement-names-its-value` | 3.12– | yes |
| a method's default value is evaluated in the class body: `n=LIMIT` is the class attribute A.LIMIT, not the module's LIMIT | `method-default-reads-class-attribute` | – | yes |
| a private name (`__helper`) is mangled with its class: Base's and Derived's are two attributes, so the base's does not dispatch to the derived one | `private-name-is-not-overridden` | – | yes |
| a comprehension's target hides a parameter of its name inside the comprehension only: after it the parameter's own type is the receiver | `comprehension-target-hides-outer-local` | – | yes |
| `[helper for helper in xs]` binds helper in the comprehension only: a later `helper()` is the module's function | `comprehension-target-does-not-leak` | – | yes |
| in a class body the leftmost iterable of a comprehension is read in the class scope: `helper()` there is the class's helper, not the module's | `comprehension-iterable-in-enclosing-scope` | – | yes |
| the element of a comprehension in a class body does not see the class's names: `tag()` there is the module's | `comprehension-body-skips-class-scope` | – | yes |
| in `[leaf.find() for g in groups for leaf in g.leaves]` the second iterable is typed by the first target | `comprehension-later-clause-sees-target` | – | yes |
| `(last := x)` in a comprehension binds `last` in the enclosing function: `last()` there is no call of the module's `last` | `assignment-expression-binds-enclosing-function` | 3.8– | yes |
| a generator expression's variable over `list[T]` is a T | `generator-expression-variable` | – | yes |
| `handler = Repo.find` refers to Repo's method | `method-named-as-value` | – | yes |
| `repos[0]` over `list[Repo]` and `byname['a']` over `dict[str, Repo]` are Repos | `subscript-of-annotated-collection` | – | yes |
| `Stack[int]()` constructs Stack, and its result has Stack's methods | `subscripted-class-call` | – | yes |
| a subscription of a typed value calls its class's __getitem__ | `subscription-is-__getitem__` | – | yes |
| `a[0] = 1` on a typed value calls its class's __setitem__ | `subscript-assignment-is-__setitem__` | – | yes |
| the `b` of `f(a=1, b=2)` names a parameter: it is no reference to a module function `b` | `keyword-argument-name-is-no-use` | – | yes |
| a binary operator on a typed value calls its class's method (`a + a` is Money.__add__) | `binary-operator-is-__add__` | – | yes |
| an order comparison of a typed value calls its class's __lt__ | `comparison-is-__lt__` | – | yes |
| `1 in a` on a typed value calls its class's __contains__ | `in-operator-is-__contains__` | – | yes |
| a class with __iter__ and __getitem__ but no __contains__: `in` iterates through __iter__, not __getitem__ | `in-operator-falls-back-to-__iter__` | – | yes |
| the default `size()` of `lambda size=size(): ...` is the module's function, read outside the lambda where the parameter is not yet a name | `lambda-default-in-enclosing-scope` | – | yes |
| `lambda: repo.find()` reads the enclosing function's local `repo`, a Repo | `lambda-sees-enclosing-local` | – | yes |
| `key = lambda self: helper()` in a class body calls the module's helper, not the class's method of the name | `lambda-in-class-skips-class-scope` | – | yes |
| a name bound by unpacking a tuple of constructions has the type of its own element | `tuple-unpacking-names-each-value` | – | yes |
| the unstarred name of `first, *rest = repos` is an element of `list[Repo]` | `starred-unpacking-element` | – | yes |
| calling a typed instance calls its class's __call__ | `instance-call-is-__call__` | – | yes |
| a `for` over a typed value calls its class's __iter__ | `for-loop-is-__iter__` | – | yes |
| `p + m` where Plain has no __add__ calls Money.__radd__ | `reflected-operator-is-__radd__` | – | yes |
| `m += n` calls Money.__iadd__, not __add__, when both exist | `augmented-assignment-is-__iadd__` | – | yes |
| awaiting a typed value calls its class's __await__ | `await-is-__await__` | 3.5– | yes |
| an `async for` over a typed value calls its class's __aiter__ | `async-for-is-__aiter__` | 3.5– | yes |
| `await load()` of `async def load() -> Repo` is a Repo | `await-gives-the-annotated-result` | – | yes |
| `async for r in repos()` over an `AsyncIterator[Repo]` generator types r as Repo | `async-generator-element-type` | – | yes |
| `for r in box` where `Box.__iter__ -> Iterator[Repo]` types r as Repo | `iter-annotation-gives-the-element` | – | yes |
| `b[0].find()` with `Box.__getitem__ -> Repo` is Repo.find | `getitem-annotation-gives-the-result` | – | yes |
| `(b + b).find()` with `Box.__add__ -> Repo` is Repo.find | `operator-result-is-the-annotated-result` | – | yes |
| `for i, r in enumerate(repos)` types r by the element of repos | `enumerate-pair-unpacking` | – | yes |
| `for r in repos[1:]` over `list[Repo]` types r as Repo | `slice-keeps-the-element-type` | – | yes |
| a module-level `def filter` hides the builtin `filter` in its module; another module's `filter` call is the builtin | `module-definition-hides-a-builtin` | – | yes |
| `tool()` in a class body inside `make` is make's local `tool`, not the module's | `class-body-sees-the-enclosing-function` | – | yes |
| in `[repo for repo in repo.find()]` the iterable's `repo` is the enclosing parameter | `comprehension-iterable-before-its-own-target` | – | yes |
| a name a `for` target binds is local to the function: calling it is no call of the module's function of that name | `for-target-hides` | – | yes |
| `except Failure as e:` binds e to a Failure: `e.describe()` is Failure's method | `except-target-is-the-caught-type` | – | yes |
| `except* E as eg:` and `except* (A, B):` name the types matched | `except-star-clause` | 3.11– | yes |
| `with Manager() as r:` binds r to what `Manager.__enter__` returns, so `r.find()` is that type's method, never the manager's own `find` | `with-target-is-the-enter-result` | – | yes |
| `with A() as a, B() as b:` binds a and b each to its own manager's __enter__ result | `with-items-bind-each-target` | – | yes |
| a name a `case` pattern captures is local to the function: calling it is no call of the module's function of that name | `match-capture-hides` | 3.10– | yes |
| an `as` pattern binds the subject, narrowed by the class pattern, and the guard and the block use it | `match-as-pattern-and-guard` | 3.10– | yes |
| `case Circle(radius=r):` is a reference to the class Circle | `match-class-pattern-names-the-class` | 3.10– | yes |
| `case Mode.FAST:` is a use of Mode, not of another enum with a member of that name | `match-value-pattern-names-the-enum` | 3.10– | yes |
| `case Holder(a, b):` binds a and b to the attributes `__match_args__` lists, so `a.find()` is the first attribute's type's method | `match-args-types-positional-captures` | 3.10– | yes |
| `async with Manager() as r:` binds r to what `Manager.__aenter__` returns, so `r.find()` is that type's method, never the manager's own | `async-with-target-is-the-aenter-result` | – | yes |
| `await fetch()` is a call of the `async def fetch` | `await-calls-the-coroutine-function` | – | yes |
| a loop variable of `async for` over `AsyncIterator[T]` is a T | `async-for-over-annotated-iterator` | – | yes |
| `make()` of a function whose `return` constructs a Repo has Repo's methods, with no annotation | `unannotated-return-types-the-call` | – | yes |
| a loop variable over the call of a generator function annotated `Iterator[T]` is a T | `for-over-a-generator-call` | – | yes |
| `raise NotFound from Original` is a reference to NotFound and to Original | `raise-from-names-both` | – | yes |
| in a match statement a bare name pattern binds a local (it does not read the imported constant of that name), while a dotted name pattern reads the attribute | `python-match-bare-name-captures-dotted-name-reads` | 3.10– | yes |
| the class named by a dotted class pattern is the class of the imported module, not a same-named class elsewhere | `python-class-pattern-dotted-class` | 3.10– | yes |
| the call after `yield from` is bound by the ordinary name resolution: the imported function | `python-yield-from-call-binds-import` | – | yes |
| `Alias = Inner` at module level is an alias: a field annotated `Alias` holds an Inner | `field-declared-with-an-implicit-alias` | – | yes |
| `Alias: TypeAlias = Inner` is Inner, not the TypeAlias annotation | `field-declared-with-an-explicit-alias` | – | yes |
| `type Alias = Inner` names Inner | `field-declared-with-a-type-statement-alias` | 3.12– | yes |

### javascript (176 of 199)

ECMAScript Language Specification, 'Executable Code and Execution Contexts' (scopes), 'Modules'.

Found by: the specification 29, a compiler 1, comparison 2, the grammar 0, the language's own tools 2, a sweep of them 165. With the place it was read in the language's own tools: 170.

| Rule | Case | Versions | Engine |
|---|---|---|---|
| a function declaration is in scope in its whole enclosing scope | `hoisting` | – | yes |
| a `const` of a block hides an outer function of its name | `block-const-hides` | – | yes |
| an inner function sees the functions of the one around it | `closure` | – | yes |
| `import { f } from './m.js'` binds m's export | `named-import` | – | yes |
| `import { f as g }` binds g | `import-alias` | – | yes |
| a default import is the module's default export | `default-import` | – | yes |
| `import * as m` then `m.f()` | `namespace-import` | – | yes |
| `export { f } from './m.js'` passes m's f on | `re-export` | – | yes |
| `const { f } = require('./m')` binds what m exports as f | `commonjs-destructure` | – | yes |
| `this.m()` in a class method is the class's m | `this-method` | – | yes |
| a method not on the class is looked up on what it extends | `inherited-method` | – | yes |
| `super.m()` is the base class's m | `super` | – | yes |
| a local assigned `new C()` has C's methods | `new-then-method` | – | yes |
| a function assigned to `F.prototype` is a method of F's instances | `prototype-method` | – | yes |
| a `const` assigned an arrow function is a function of its scope | `arrow-const` | – | yes |
| a `const` assigned a function expression is a function | `function-expression` | – | yes |
| a method of an object literal is called through the object | `object-literal-method` | – | yes |
| `this` in an object literal's method is the object | `object-literal-this` | – | yes |
| `module.exports = f` is what `require` gives | `commonjs-default` | – | yes |
| `exports.f = …` is a member of what `require` gives | `commonjs-member` | – | yes |
| `C.m()` is C's static method | `static-method` | – | yes |
| a default-exported class is what a default import names | `default-export-class` | – | yes |
| an exported `const` arrow function is importable by its name | `exported-arrow` | – | yes |
| a function passed by name is a use of it | `function-as-value` | – | yes |
| a parameter hides an import of its name | `parameter-hides-import` | – | yes |
| `var X = (function () { function X() {} return X })()` names the function written in it | `module-pattern` | – | yes |
| `await import('./m.js')` is the module | `dynamic-import` | – | yes |
| an arrow function in a class field sees the class's `this` | `class-field-arrow` | – | yes |
| a local assigned `new C()` keeps its type in a nested callback | `for-of-new` | – | yes |
| a `var` declared in a block is a name of the whole function | `var-is-the-functions` | – | yes |
| the name of a function expression is a name of its own body only | `named-function-expression` | – | yes |
| a `var` in a for-of head is a name of the whole function | `var-in-for-head` | – | yes |
| `const { make: helper } = f` binds helper (hiding an outer helper) and not make | `pattern-binds-the-target` | – | yes |
| a destructured parameter hides an outer function of its name | `destructured-parameter-hides` | – | yes |
| a class declared in a block hides an outer class of its name | `block-class-hides` | – | yes |
| a function declared inside a function hides a module function of its name | `inner-function-hides-outer` | – | yes |
| `this` in an arrow function is the method's, in a nested plain function it is not the class | `this-in-plain-function` | – | **no**: has Repo.other.inner -calls-> Repo.helper |
| a top-level function or const of a script (no import / export) is a name in every other script; a module's export is not | `script-top-level-is-global` | – | yes |
| a module's top-level function is no name of a module that does not import it | `module-top-level-is-private` | – | yes |
| a function declaration in the body is the name of a parameter of the same name | `body-function-hides-parameter` | – | yes |
| a default value is resolved before the body's declarations: it sees the outer function, not the body's | `parameter-default-skips-body` | – | **no**: no run -calls-> a.js:helper has run -calls-> run.helper |
| a top-level class of a script is a name in another script, a module's class is not | `script-class-is-global` | – | yes |
| in strict code (a module) a function declared in a block is not a name after the block | `strict-block-function-is-block-scoped` | – | yes |
| a const of a block is no name after the block | `block-lexical-ends-with-block` | – | yes |
| a call before a `const` of its name in the same block is the const, not the outer function | `let-binds-from-block-start` | – | yes |
| a catch parameter hides an outer function inside the catch block only | `catch-parameter-scope` | – | yes |
| a `let` of a for head hides an outer function in the loop only | `for-let-scope-is-the-loop` | – | yes |
| a `const` of a for-of head hides an outer function in the loop only | `for-of-let-scope-is-the-loop` | – | yes |
| a `const` in one case clause is a name of another clause and hides an outer function there | `switch-case-block-is-one-scope` | – | yes |
| a label named like a function does not hide it | `label-is-no-value-name` | – | yes |
| in sloppy code a function declared in a block is a name of the whole function (Annex B) | `sloppy-block-function-is-var-too` | – | yes |
| in sloppy code `if (c) function f() {}` declares f for the code after it | `if-function-declaration` | – | yes |
| `tag: function f() {}` declares f in the enclosing function (sloppy code) | `labelled-function-declaration` | – | yes |
| a method's name is no binding in scope: a bare call of that name in its body is the outer function | `method-name-binds-nothing` | – | yes |
| a var of a class static block is a name of the block only, a method beside it calls the outer function | `static-block-var-is-its-own` | – | yes |
| a default value of a parameter means an earlier parameter, which hides the outer function of its name | `default-sees-earlier-parameter` | – | yes |
| a call before a block's function declaration means that function | `block-function-hoisted-in-block` | – | yes |
| `this` in an arrow function written in a method is the class's, not another class's | `arrow-this-is-the-enclosing-methods` | – | yes |
| `super.m()` in an arrow function inside a method is the base class's m | `arrow-super-is-the-enclosing-methods` | – | yes |
| an arrow function's parameter hides an outer function of its name | `arrow-parameter-hides-function` | – | yes |
| `super.make()` in a static method is the base class's static method | `static-super-is-the-base-static` | – | yes |
| a read of a property is a use of the class's getter of that name | `getter-is-what-a-read-names` | – | yes |
| a generator method and an async method called through `this` are the class's methods | `generator-and-async-methods-are-methods` | – | yes |
| an anonymous function assigned to an existing variable is a function of that name | `function-assigned-to-a-variable-is-named` | – | yes |
| `this.load()` in a function assigned to F.prototype is F's load | `this-in-a-prototype-method` | – | yes |
| `this.m.bind(this)` passed as a value is a use of m, and a call of a variable assigned `f.bind(..)` is a call of f | `bind-keeps-the-target` | – | **no**: no A.run -indirect_call-> A.m |
| calling `g` where `g = helper.bind(...)` is a call of helper | `bound-variable-is-the-target` | – | **no**: no run -calls-> helper |
| `helper.call(obj)` / `helper.apply(obj, [..])` are calls of helper, `Parent.call(this)` a call of Parent | `call-and-apply-call-the-function` | – | **no**: no run -calls-> helper; Child -calls-> Parent |
| A default parameter expression does not see a var declared in the function body: helper() there is the outer function. | `js-default-parameter-skips-body-var` | – | yes |
| { run: () => this.run() } written in a class method: this is the class instance, so this.run() is Widget.run, not the literal's run. | `js-arrow-in-object-literal-keeps-outer-this` | – | **no**: no Widget.build -calls-> Widget.run |
| const h = function inner(n){ inner(n-1) } recurses into itself; g() outside a function expression named g is the outer g. | `js-function-expression-name-is-itself` | – | yes |
| Base.prototype.init.call(this) inside Child.prototype.init is a call of Base.init. | `js-prototype-method-call-calls-base-method` | – | **no**: no Child.init -calls-> Base.init |
| this.name = v in a class with set name writes through that class's setter, not the same-named setter of another class. | `js-setter-is-assignment-target` | – | **no**: no A.rename -writes-> A.name |
| the name of a class expression is a name of its own body only: inside it `Repo` is that class, not the imported one | `class-expression-inner-name` | – | yes |
| `class A extends lib.Base` (a namespace import's member) makes Base the base class: `this.m()` is Base's m | `heritage-member-expression` | – | yes |
| `this.#count = 1` writes the private field `#count`, not the public field `count` beside it | `private-name-not-public` | – | yes |
| a static method is not a member of the class's instances: `r.find()` on `new Repo()` is no call of `static find` | `static-not-on-instance` | – | yes |
| `this.#secret()` is the `#secret` of the class whose body it is written in | `private-method-lexical` | – | yes |
| `o.#secret()` in a class nested in Outer is Outer's `#secret`, a private name of an enclosing class body | `private-name-in-nested-class` | – | yes |
| a subclass's `#hook` does not override the base's: the base's `this.#hook()` is the base's method | `private-name-not-inherited` | – | yes |
| a static method not on the class is looked up on its base class: `Derived.make()` is Base's static make | `static-inherited` | – | yes |
| `super.make()` in a static method is the base class's static make | `super-in-static-method` | – | yes |
| `this.init()` in an instance field initializer is the class's init, not the module function init | `instance-field-this` | – | yes |
| `this.make()` in a static field initializer is the class's static make, not the module function make | `static-field-this` | – | yes |
| `super.m()` in a field initializer is the base class's m | `super-in-field-initializer` | – | yes |
| a `const` declared in a static block is local to it: the block's `helper()` is that const, and a method's `helper()` is the module function | `static-block-const-not-leaking` | – | **no**: has Cfg -calls-> helper |
| a function declared in a static block is the block's own: `loc()` there is not the module's loc | `static-block-function-local` | – | **no**: has Cfg -calls-> a.js:loc |
| `this.#value` reads the `#value` accessor of its own class, not another class's same-named one | `private-accessor` | – | yes |
| `super.m()` is looked up on the base chain: the grandparent's m when the direct base has none | `super-through-chain` | – | yes |
| `super(1)` in a derived constructor calls the base class's constructor | `super-call-constructor` | – | yes |
| `super.m()` in an arrow function inside a method is the base class's m (GetThisEnvironment skips arrows) | `super-in-arrow` | – | yes |
| `super.greet()` in an object literal method is the greet of the object its `__proto__` names | `super-in-object-literal` | – | **no**: no a.js:greet -calls-> base.js:greet |
| A static and an instance method of one name are different members; `this.find()` is the instance one, `Repo.find()` the static one | `static-and-instance-method-same-name` | – | yes |
| `Box.#make()` is the private static method of Box, not the module function `make` | `private-static-method-via-class` | – | yes |
| `this.go()` in Leaf finds Mid.go, the nearest definition up the chain, not Base.go | `inherited-nearest-override-wins` | – | yes |
| `class Leaf extends mixin(Base)` calls `mixin` (the function in scope), not another function | `extends-call-expression-calls-the-function` | – | **no**: no main.js -calls-> mixin |
| `r['find']()` is Repo.find, the same member `r.find()` names | `bracket-literal-key` | – | yes |
| `this.#m()` is the `#m` of the class that writes it, not another class's `#m` | `private-name-is-the-class-own` | – | yes |
| `this.size` where the class declares `get size()` is a use of that accessor, not of another class's | `getter-through-this` | – | yes |
| `this.m()` in a subclass that overrides m is the subclass's m, not the base's | `own-method-before-inherited` | – | yes |
| `r.find()` on `new Repo()` whose constructor assigns `this.find = function` is that function | `constructor-assigned-method` | – | yes |
| `Child.make()` with no static make on Child is Base.make | `static-inherited-from-base-constructor` | – | yes |
| `this.helper()` in a static method is the class's static helper, not the module function helper | `static-this-is-the-class` | – | yes |
| `{ helper }` in an object literal is a use of the function helper, not of another function | `shorthand-property-is-a-use` | – | yes |
| `api.helper()` for `const api = { helper }` calls the function helper | `shorthand-member-call` | – | yes |
| `this.size` in a literal's method reads the literal's `get size()` | `object-literal-getter-this` | – | **no**: no api.run -references-> api.size |
| `child.find()` for `{ __proto__: base }` is base's find, not another object's find | `proto-key-sets-prototype` | – | **no**: no run -calls-> base.js:find |
| `new m.Repo()` constructs the Repo exported by m | `new-through-namespace` | – | yes |
| `super()` in a derived constructor is the base class's constructor, not another class's | `super-call-is-base-constructor` | – | yes |
| tag`x` calls the function tag | `tagged-template-calls-the-tag` | – | yes |
| `helper?.()` is a call of helper; `x?.find()` is the typed local's find | `optional-call-of-a-function` | – | yes |
| `count = ...` writes the module variable; a local `let count` in another function is its own | `assignment-writes-the-bound-variable` | – | yes |
| `api.load()` calls the function assigned to `api.load` | `member-assigned-function` | – | yes |
| `[first] = xs` writes the module variable first; a local `first` in another function is its own | `destructuring-assignment-writes` | – | yes |
| `const { helper } = make()` makes helper a local: `helper()` is not the module function | `destructured-name-hides-outer` | – | yes |
| `const { other: helper } = make()` declares helper (not other) | `destructured-rename-hides-outer` | – | yes |
| `const { cb = fallback } = opts` is a use of the function fallback | `pattern-default-is-a-use` | – | yes |
| `const { make } = Repo; make()` calls Repo.make, not Other.make | `destructured-static-member` | – | yes |
| `const { find } = new Repo(); find()` calls Repo.find, not Other.find | `destructured-instance-member` | – | yes |
| `count++` reads and writes the module variable; a local count in another function is its own | `update-reads-and-writes` | – | yes |
| `typeof helper` is a use of the function helper in scope | `typeof-is-a-use` | – | yes |
| `o.find()` for `o = Object.create(proto)` is proto's find, not another object's find | `object-create-prototype` | – | **no**: no run -calls-> proto.js:find |
| A computed key in a destructuring declaration is an expression whose calls are uses | `js-pattern-computed-key-is-a-use` | – | yes |
| a top-level function of a module (a file that exports) is no global: a bare `log()` in a script is the script's global `log` | `module-top-level-is-not-global` | – | yes |
| an import written after a function still binds the name that function uses | `imports-are-hoisted` | – | yes |
| a non-exported function of one module is not what another module's imported name of the same spelling means | `non-exported-function-is-no-name-elsewhere` | – | yes |
| a default import is the default export (`export default make`), not m's named export spelled like the local name | `export-default-names-a-binding` | – | yes |
| `import { default as build }` is the default export (here written `export { make as default }`), not another export of m | `import-default-by-name` | – | yes |
| `export { internal as f }` makes the importers' f the function `internal`, not the module's own non-exported `f` | `export-renames-a-local` | – | yes |
| `export default make` is the function make; the importer's local name is its own | `export-default-identifier` | – | yes |
| an imported binding exported with `export { inner as f }` is the original module's function | `import-then-export-passes-on` | – | yes |
| a namespace import re-exported by name keeps being that module's namespace | `export-a-namespace-import` | – | yes |
| a read of an imported `count` is a read of the exporting module's variable | `live-binding-read` | – | yes |
| `export * from './m.js'` brings m's named exports but not m's default; the default is the one the index exports explicitly | `export-star-leaves-default-out` | – | **no**: no run -calls-> b.js:make has run -calls-> m.js:make |
| two modules that `export *` each other still give an importer the function one of them declares | `export-star-cycle` | – | yes |
| a name that two `export *` both bring from the same module resolves to that module's binding | `export-star-same-binding-twice` | – | yes |
| `ns.f` of a namespace import is the f the module star-exports, not the module's own non-exported f | `namespace-sees-star-not-local` | – | **no**: no run -calls-> x.js:f has run -calls-> index.js:f |
| `ns.f` where two `export *` give different f is no use of either f | `ambiguous-star-name-is-not-in-the-namespace` | – | **no**: has probe -references-> x.js:f |
| `const { f } = ns` of `import * as ns from './m.js'` binds f to m's f | `destructure-namespace` | – | yes |
| `const { f } = await import('./m.js')` binds f to m's f | `destructure-dynamic-import` | – | yes |
| `ns.default` of `import * as ns` is the module's default export | `namespace-default-property` | – | yes |
| `export { inner as default }` makes a default import mean inner | `export-as-default` | – | yes |
| `import d, { f as h }` binds d to the default and h to the export f, not to m's own export h | `import-default-and-named-alias` | – | yes |
| a default-exported function is a local name of its own module too | `default-export-local-binding` | – | yes |
| `require('m')` is no relative path: it does not name the sibling file m.js | `cjs-bare-is-not-relative` | – | yes |
| `require('./m')` is m.js when both m.js and m/index.js exist | `cjs-file-before-directory` | – | yes |
| `require('./m/')` is the directory m/index.js, not the file m.js | `cjs-trailing-slash-directory` | – | yes |
| `require('#dep')` takes the `require` condition of package.json `imports`, not `import` | `cjs-package-imports-conditions` | – | yes |
| `require('app')` inside package app is the `require` condition of its exports, not `import` | `cjs-exports-require-condition` | – | yes |
| `import 'app'` inside package app is the `import` condition of its exports, not `require` | `esm-exports-import-condition` | – | yes |
| of the conditions of an exports object the first that matches wins: `default` before `node` is `default` | `cjs-exports-condition-order` | – | yes |
| a package's `exports` beats its `main` | `cjs-exports-over-main` | – | yes |
| `require('app/src/internal.js')` is no file when exports lists only `./util` | `cjs-exports-encapsulate` | – | yes |
| `app/features/x.js` through the exports key `./features/*.js` is src/features/x.js, not features/x.js | `cjs-exports-pattern` | – | yes |
| `app/features/x` matches `./*` and `./features/*`: the longer base wins | `cjs-exports-longest-pattern` | – | yes |
| `require('./lib')` is lib/index.js | `cjs-directory-index` | – | yes |
| `require('./pkg')` is the file package.json `main` names, not pkg/index.js | `cjs-package-main-over-index` | – | yes |
| a `main` of `./lib` is lib/index.js, not the package's own index.js | `cjs-package-main-directory` | – | yes |
| a bare `helper()` in a CommonJS file is not the top-level function of another file | `cjs-top-level-is-module-scoped` | – | yes |
| `this.f = function` at the top of a CommonJS file is an export of that file | `cjs-this-is-exports` | – | yes |
| after `exports = { hello: bad }` the module still exports `module.exports.hello` | `cjs-exports-reassign-not-exported` | – | yes |
| `module.exports = exports = function make() {}` is what `require` gives | `cjs-module-exports-exports` | – | **no**: no run -calls-> m.js:make |
| after `module.exports = { hello: late }` the earlier `exports.hello = early` is gone | `cjs-module-exports-replaced` | – | **no**: no run -calls-> late has run -calls-> early |
| `const Store = require('./repo'); new Store().find()` is Repo.find | `cjs-module-exports-class` | – | yes |
| `require('./m').f()` is m's f | `cjs-require-inline` | – | **no**: no run -calls-> m.js:f |
| `const m = require('./m.mjs'); m.f()` is the export f of m.mjs | `cjs-require-esm-namespace` | 22.12– | yes |
| `require('./p.mjs')` is the class exported as 'module.exports', so `new Point().dist()` is Point.dist, not the named export dist | `cjs-require-esm-module-exports-name` | 22.12– | yes |
| a default import of a CommonJS module is its `module.exports` | `esm-import-cjs-default` | – | yes |
| `import m from './m.cjs'; m.f()` is exports.f of m.cjs | `esm-import-cjs-namespace-default` | – | **no**: no run -calls-> f |
| `module.exports.f = f` is a member of what require gives | `commonjs-module-exports-member` | – | yes |
| an object literal assigned to module.exports gives its members to the requirer | `commonjs-module-exports-object-literal` | – | yes |
| package.json main './entry' is entry.js (extensions tried), before index.js | `commonjs-main-extensionless` | – | yes |
| require('..') is the parent directory's index.js | `commonjs-require-parent-directory` | – | yes |
| a null exports target blocks the subpath a broader pattern would map | `exports-null-target-excludes-subpath` | – | yes |
| an exact exports key is taken before a pattern key | `exports-exact-key-beats-pattern` | – | yes |
| a require made by createRequire binds a CommonJS module relative to the ES module | `esm-createrequire-local` | – | yes |
| `require('./util')` is util.js when both util.js and util/index.js exist | `pkg-cjs-file-before-directory` | – | yes |
| `require('./lib')` of a directory is its index.js | `pkg-cjs-folder-index` | – | yes |
| `import { f } from './m.cjs'` binds the `exports.f` of the CommonJS module | `pkg-esm-import-cjs-named` | – | yes |
| `import m from './m.cjs'` is `module.exports`: `m.f()` is its f | `pkg-esm-import-cjs-default` | – | **no**: no run -calls-> m.cjs:f |
| `require('./m.mjs')` is the ES module's namespace | `pkg-cjs-require-esm` | – | yes |
| `import 'pkg'` inside package pkg follows `exports`, not `main` | `pkg-exports-before-main` | – | yes |
| `#util` is read in the nearest package.json above the importer | `pkg-imports-nearest-package` | – | yes |
| `#dep` takes the target of the first matching condition (`node` before `default`) | `pkg-imports-conditions` | – | yes |
| `#internal/*.js` maps by replacement to `./src/internal/*.js` | `pkg-imports-pattern-trailer` | – | yes |
| `import 'pkg'` is the `import` target and `require('pkg')` the `require` target | `pkg-exports-conditions-import-require` | – | yes |
| the first matching condition of `exports` is the target (`node` before `default`) | `pkg-exports-condition-order` | – | yes |
| nested conditions: `node` then `import` / `require`, else the parent's `default` | `pkg-exports-nested-conditions` | – | yes |
| a nested conditions object with no match gives way to the parent's `default` | `pkg-exports-nested-fallthrough` | – | yes |
| `exports` array: `./feature` is the first target | `pkg-exports-fallback-array` | – | yes |
| an invalid first target (`../outside.js`) of an array is skipped for the next | `pkg-exports-fallback-array-invalid` | – | yes |
| `require('a-package')` and `require('a-package/foo.js')` inside the package follow its exports | `pkg-self-reference-require` | – | yes |
| `require('@my/package')` inside package `@my/package` is its exports target | `pkg-self-reference-scoped` | – | yes |
| `require('./lib')` is the file lib/package.json `main` names, not lib/index.js | `pkg-cjs-package-main` | – | yes |
| `main: "src/entry"` is src/entry.js | `pkg-cjs-package-main-no-extension` | – | yes |
| a directory's missing `main` file falls back to its own index.js | `js-main-missing-falls-back-to-index` | – | yes |
| a `const` assigned a parenthesized arrow function is that function | `parenthesized-arrow-const` | – | yes |
| a Vue component's `<script>` is a module: its methods call what it imports | `vue-script-module` | – | yes |
| an import of a `.vue` file names that component's module | `vue-component-import` | – | yes |

### typescript (238 of 238)

TypeScript Handbook, 'Modules', 'Classes', 'Generics' (types are the compiler's, tsc).

Found by: the specification 30, a compiler 24, comparison 1, the grammar 2, the language's own tools 7, a sweep of them 174. With the place it was read in the language's own tools: 187.

| Rule | Case | Versions | Engine |
|---|---|---|---|
| a parameter's declared type gives its members | `typed-parameter` | – | yes |
| a call through an interface type is the interface's method | `interface-typed` | – | yes |
| `constructor(private repo: Repo)` declares a typed field | `parameter-property` | – | yes |
| a field's declared type gives its members | `typed-field` | – | yes |
| `Page<Item>`'s `head: T` is an Item | `generic-argument` | – | yes |
| a call's declared return type gives the members of its result | `return-type` | – | yes |
| `import type { T }` is a reference to T | `import-type` | – | yes |
| an import through `index.ts` reaches the file that defines the name | `barrel` | – | yes |
| `a?.m()` is a's m | `optional-chaining` | – | yes |
| an optional parameter `r?: T` has type T | `optional-parameter` | – | yes |
| an enum member is a member of its enum | `enum-member` | – | yes |
| `Cls.make()` is the class's static method | `static-method` | – | yes |
| `import * as m` then `m.Repo` as a type | `namespace-import-type` | – | yes |
| `$` is part of a name (`$Base`), not a sigil | `dollar-name` | – | yes |
| a name declared as a type and as a value is the value where a value is used | `type-and-value` | – | yes |
| an element of `T[]` is a T | `array-element` | – | yes |
| a `for … of` variable over `T[]` is a T | `for-of` | – | yes |
| `await` of a `Promise<T>` is a T | `await-promise` | – | yes |
| a getter's declared type gives the members of what is read | `getter` | – | yes |
| `x as T` is a T | `as-cast` | – | yes |
| `x!` keeps x's type | `non-null` | – | yes |
| a `readonly` field's declared type gives its members | `readonly-field` | – | yes |
| an interface that extends another is its subtype | `interface-extends` | – | yes |
| a class that implements an interface names it | `implements` | – | yes |
| a call through an abstract class is the abstract class's method | `abstract-base` | – | yes |
| a type alias is a type of its own, referenced where it is written | `type-alias` | – | yes |
| `N.f()` is a function a namespace exports | `namespace` | – | yes |
| `export { default as X } from './x'` passes the default on | `default-reexport` | – | yes |
| `const r: T = …` is a T whatever it is assigned | `local-typed-by-declaration` | – | yes |
| a value of `Map<K, V>` is a V | `map-value` | – | yes |
| a `const` of a block is a name of that block: beside it the outer one stands | `block-scope` | – | yes |
| the same name declared in two branches is two variables | `block-scope-branches` | – | yes |
| a type parameter hides a type of its name declared outside | `type-parameter-hides` | – | yes |
| a value typed by a type parameter has the members of its constraint | `type-parameter-bound` | – | yes |
| what a namespace declares is a name inside it, not beside it | `namespace-member-inside` | – | yes |
| a constructor parameter with a modifier declares a property of the class | `parameter-property-read` | – | yes |
| a call of a parameter is no call of a function of its name outside | `parameter-called` | – | yes |
| an enum member named as a value is a use of its enum | `enum-member-value` | – | yes |
| the types a type alias is written with are uses of them | `type-alias-body` | – | yes |
| the types of an interface's property, call, construct and index signatures are uses of them | `interface-signatures` | – | yes |
| `typeof ns.Class` in a type position is a use of the class | `typeof-type` | – | yes |
| `import x = require('./m')` binds the module under that name | `import-equals-require` | – | yes |
| `export = E` is what `import x = require()` of the module names | `export-assignment` | – | yes |
| `import A = N.M` names what the path names | `import-alias` | – | yes |
| a function merged with a namespace of its name has what the namespace declares | `function-namespace-merge` | – | yes |
| a function named as a value is a use of it | `function-as-value` | – | yes |
| a `let` in a block at the top of a file is the block's, beside a variable of the file | `block-scope-file-level` | – | yes |
| `x as T` and `x instanceof T` are uses of T | `as-and-instanceof` | – | yes |
| every name a closure's parameter pattern binds is the closure's | `destructured-closure-parameter` | – | yes |
| the parameters of a function type name their types, not their names | `function-type-parameter-types` | – | yes |
| a member read or written through a local or a parameter is the member of the object it holds | `member-of-a-local` | – | yes |
| a class's members are no names inside its methods: a bare call is the module's function | `class-members-are-not-names` | – | yes |
| a decorator is resolved where the class is declared, not among the method's parameters | `decorator-resolved-at-the-class` | – | yes |
| a `catch` binding is a name of the catch block only | `catch-binding-is-the-blocks` | – | yes |
| two `interface` declarations of one name are one interface: a member of either | `declaration-merging` | – | yes |
| an import through a `paths` mapping of `tsconfig.json` is the file it maps to | `tsconfig-paths` | – | yes |
| an import of a directory is the file its `package.json` names | `package-json-types-entry` | – | yes |
| where a type is written, a value of the name does not hide the type around it | `type-meaning-skips-values` | – | yes |
| a declaration of a module that does not export it (`type Error = …` in errors.ts) is no name of another file: `new Error()` there is the global `Error` | `module-declaration-is-no-global` | – | yes |
| a method of an object literal (`{ array() { return array(this); } }`) is no name of the module: `array(…)` and `z.array(…)` through a namespace import are the module's function `array` | `object-literal-method-is-no-module-name` | – | yes |
| a function declared in a block is a name of that block: after the block the module's function of the name is meant | `function-in-block-is-block-scoped` | – | yes |
| a type alias declared in a function body is no name of its parameter list or return type: there the outer type of the name is meant | `local-type-is-no-name-of-the-parameter-list` | – | yes |
| a function a namespace exports in one block is a name in another block of the same namespace | `namespace-blocks-merge` | – | yes |
| a function a namespace exports is a name in the namespaces nested in it | `nested-namespace-sees-enclosing-exports` | – | yes |
| the local name of an `export default function exec` is a name inside its file, not another file's `exec` | `export-default-local-name` | – | yes |
| the name of a class expression is a name of its body only: inside it hides an import of the name, outside the import is meant | `class-expression-name-hides-import` | – | yes |
| a method's type parameter hides the class's type parameter of its name: the method's constraint gives the members | `method-type-parameter-hides-the-classs` | – | yes |
| the expression after `extends` is a value: a type parameter of the class with its name does not hide the class meant | `heritage-expression-skips-type-parameter` | – | yes |
| a parameter's default value names the parameters before it, not an outer variable of the name | `parameter-default-sees-earlier-parameter` | – | yes |
| a type written in a class decorator is the outer type, not a type parameter of the class | `class-decorator-skips-class-type-parameters` | – | yes |
| a default value in a parameter's destructuring pattern names what the pattern bound before it | `binding-element-default-sees-earlier-name` | – | yes |
| `infer T` is a name of the true branch only: in the false branch the outer type T is meant | `infer-is-visible-in-the-true-branch` | – | yes |
| a call looks for a value: a type parameter of its name does not hide the function | `value-skips-type-parameter` | – | yes |
| a function declared in a script file (no import or export) is a global name of every file; a module's non-exported function is not | `script-file-declarations-are-global` | – | yes |
| a `for … of` variable hides a parameter of its name only inside the loop | `for-binding-is-the-loops` | – | yes |
| a `const` in a case clause is a name of the switch block: after the switch the parameter of its name is meant | `case-clause-declaration-is-the-switchs` | – | yes |
| a name a destructured parameter binds hides a module variable of its name in the body | `destructured-parameter-shadows-outer` | – | yes |
| `const { a: b } = o` binds b to o's property a, not to o's property b | `destructuring-rename` | – | yes |
| `const [x, y] = pair` of a `[A, B]` binds y to the B | `tuple-destructuring-positions` | – | yes |
| inside an enum, a bare name is a member of the enum before a variable of the file; `Base.P` names another enum's member | `enum-member-initializer` | – | yes |
| a namespace merged with an enum does not see the enum's members as bare names: there the outer name is meant | `enum-namespace-merge` | – | yes |
| an export specifier puts its name among the exports, not in scope: `y()` in the file is the local `y`, `import { y }` elsewhere is `helper` | `export-specifier-not-in-scope` | – | yes |
| `export { x as y } from './m'` is m's x even where the file has an x of its own | `reexport-specifier-from-module` | – | yes |
| an interface merged with a class of its name has the members of both | `interface-class-merge` | – | yes |
| an interface reopened in another script file adds its members to the one interface | `interface-merge-across-files` | – | yes |
| inside a second block of a namespace, an exported class of the first block is a bare name, ahead of a class of the file | `ns-merge-exported-visible` | – | yes |
| `export default class Foo` is Foo in its own file and the importer's own name for it elsewhere | `default-export-local-name` | – | yes |
| a non-exported member of one block of a namespace is invisible to another block: the name there is the file's | `ns-merge-nonexported` | – | yes |
| a namespace's own `const` is a name of the namespace's body, the file's of the same name stays the file's | `namespace-private` | – | yes |
| `declare module 'legacy' { … }` is the module an `import … from 'legacy'` names | `ambient-external-module` | – | yes |
| a static method is looked up on the class, an instance method on a value: the two tables are apart | `static-not-instance` | – | yes |
| a module augmentation adds members to the interface of the module it names | `module-augmentation` | – | yes |
| the name of a class expression is a name inside the class, hiding an import of the same name | `class-expression-name` | – | yes |
| `declare global { var shared: Store }` in a module declares a global every file of the program can name | `global-augmentation` | – | yes |
| a function of a script file (no import or export) is a global name of every other script file | `script-files-share-globals` | – | yes |
| an export of the module itself wins over a name `export *` passes on | `local-export-beats-star` | – | yes |
| `ShapeKind.Circle` in a type position is a use of the enum, not of the interface `Circle` | `enum-member-type` | – | yes |
| a namespace merged with a class holds the class's inner classes: `Album.AlbumLabel` is a type of the namespace | `class-namespace-merge` | – | yes |
| `namespace Validation` in several script files is one namespace | `multi-file-namespace` | – | yes |
| a global declared with `declare var` has the members of its declared type, through what the type extends | `ambient-namespace` | – | yes |
| an enum named as a value (passed on, indexed) is a use of the enum | `enum-as-value` | – | yes |
| a value typed by an alias has the members of the type the alias names | `type-alias-names-type` | – | yes |
| a value of an alias that intersects an interface has the interface's members | `intersection-alias` | – | yes |
| overload signatures and the implementation of a function are one symbol; a call to it is not a call of a same-named method elsewhere | `ts-function-overloads-are-one-symbol` | – | yes |
| `import { f } from './m.js'` is the file m.ts, not another f | `js-extension-names-ts-file` | – | yes |
| `./m` is m.ts when both m.ts and m/index.ts exist | `file-before-directory-index` | – | yes |
| `import 'lib/util'` with `baseUrl: ./src` is src/lib/util.ts | `tsconfig-baseurl` | – | yes |
| `import 'app'` and `'app/extra'` inside package `app` follow its `exports` map | `package-json-self-name` | – | yes |
| `import '#internal/util'` is the file package.json `imports` maps it to | `package-json-imports` | – | yes |
| `import 'app'` inside package app is its exports target | `package-json-self-name-only` | – | yes |
| `./gen` from src/ is generated/gen.ts when rootDirs holds both | `tsconfig-rootdirs` | – | yes |
| `import { f } from 'virtual'` is the f of `declare module 'virtual'` | `ambient-module-declaration` | – | yes |
| `import whatever from './m'` is m's default function, not a function called whatever elsewhere | `default-import-any-name` | – | yes |
| `import R from './e'` of `export = Repo` is Repo | `export-assignment-default-import` | – | yes |
| `api()` imported from m is m's impl | `export-specifier-renames-local` | – | yes |
| `import h from './m'` of `export default handler` is the Repo held by handler | `default-export-identifier` | – | yes |
| `f` imported from outer is outer's own f, not inner's re-exported by `export *` | `export-star-own-export-wins` | – | yes |
| `util.f()` after `import { util }` of `export * as util from './m'` is m's f | `export-star-as-namespace` | – | yes |
| `Lib.f()` in a script is the f of the module declaring `export as namespace Lib` | `umd-global-namespace` | – | yes |
| of several `paths` patterns that match an import, the one with the longest prefix is used | `paths-longest-prefix` | – | yes |
| a `paths` substitution list is tried in order: a missing first file falls to the second | `paths-fallback-list` | – | yes |
| `paths` written in a base tsconfig reached by `extends` map an import of the extending project | `tsconfig-extends-paths` | – | yes |
| `./m.mjs` is `m.mts`, not `m.ts` | `mjs-names-mts` | – | yes |
| `import('./m').Repo` as a type is m's Repo | `import-type-expression` | – | yes |
| an imported name exported by `export { f }` is the import's target for the next importer | `import-then-export-list` | – | yes |
| a parameter named like an import hides the import: `find.find()` is the parameter's method | `import-shadowed-by-parameter` | – | yes |
| an inline `type` specifier in a named import binds the type of the module, beside the value imported by the same statement | `inline-type-specifier` | 4.5– | yes |
| `export type { C }` of an imported name passes the original declaration on to the importers of the re-exporting file | `export-type-reexport` | – | yes |
| an `import('./m').NS.Repo` type names the exported declaration of that module, and its members are the members of a value typed by it | `import-type-qualified` | – | yes |
| a default import of a module that writes `export = f` is f | `export-equals-default-import` | – | yes |
| an import of a module name an ambient `declare module 'x'` declares is a use of that declaration's members | `ambient-module` | – | yes |
| `./mod.js` in an import is the TypeScript file mod.ts beside it | `extension-substitution` | – | yes |
| an import of `./m.mjs` is the file m.mts, not m.ts | `mts-extension-substitution` | – | yes |
| an import of `./m` is m.ts when m.d.ts is beside it | `ts-before-dts` | – | yes |
| `./x` is the file x.ts when a directory x/ with an index.ts is beside it | `file-before-directory` | – | yes |
| an import of a directory whose package.json names a `main` is that file, not the directory's index.ts | `directory-package-main` | – | yes |
| of the targets a `paths` mapping lists, the first that exists is the module | `paths-first-wins` | – | yes |
| a bare specifier resolves from `baseUrl`, not from the importing file's directory | `base-url` | – | yes |
| `import … from '#utils'` is the file the nearest package.json `imports` maps `#utils` to | `package-imports` | – | yes |
| a function declared in a file with `export {}` is no global name; the global one of a script file is what a bare call means | `export-empty-makes-module` | – | yes |
| `new shapes.Triangle()` through `import * as shapes` is the exported class of that module and its members are that class's | `namespace-import-value` | – | yes |
| `export * as ns from './m'` is a namespace of the exports of m, named ns by the importers | `export-star-as` | – | yes |
| a name inside `namespace Util` is an export of the merged namespace, declared in another file, before a global of the name | `namespace-across-files` | – | yes |
| `shapes.Shapes.Triangle` through a module that wraps its class in a namespace is the nested class, not another module's Triangle | `needless-namespace` | – | yes |
| a static member is inherited by the derived class's constructor object: `Derived.getGreeting()` is Base's | `static-inherited` | – | yes |
| a derived class's own member is the one found first: `this.greet()` and `d.greet()` are Derived's, not Base's | `override-hides-base` | – | yes |
| `interface Sprite extends A, B {}` beside `class Sprite` gives a Sprite the members of A and B | `class-interface-merge-mixin` | – | yes |
| `class A extends m.Base`: `this.f()` is Base's f, not a function of the file | `extends-qualified` | – | yes |
| `class RepoPage extends Page<Repo>`: the inherited `head: T` is a Repo | `generic-base-binds` | – | yes |
| an interface that extends several interfaces has the members of each | `interface-extends-several` | – | yes |
| `interface Handle extends Repo`: a Handle's `find()` is Repo's | `interface-extends-class` | – | yes |
| `interface Handle extends Shape` with `type Shape = { find(): number }`: a Handle's `find()` is the alias's member | `interface-extends-alias` | – | yes |
| a property of `{ [K in 'a' \| 'b']: Repo }` is a Repo | `mapped-type-member` | – | yes |
| `p: Named & Aged`: `p.name()` is Named's, `p.age()` is Aged's | `intersection-members` | – | yes |
| `x: Repo \| Other`: `x.find()` is both Repo's and Other's find | `union-member` | – | yes |
| `d['x']` on a type with `[key: string]: Repo` is a Repo | `index-signature-element` | – | yes |
| an arrow function in a method sees the method's `this` | `this-in-arrow` | – | yes |
| `function run(this: Repo)`: `this.find()` is Repo's | `this-parameter` | – | yes |
| `this.repo` in a method of an object literal is the literal's `repo` property | `this-in-object-literal` | – | yes |
| `this.b()` in a static method is the class's static b, not a function of the module | `this-in-static-method` | – | yes |
| `this.setup()` in a static block is the class's static setup | `static-block-this` | – | yes |
| `super.greet()` is Base's greet, not the method it is written in | `super-method-call` | – | yes |
| `super(1)` calls the base class's constructor | `super-constructor-call` | – | yes |
| `super.make()` in a static method is Base's static make | `super-static-method` | – | yes |
| `this.#x` is the private field `#x`, not the property `x` | `private-name-is-not-property` | – | yes |
| an optional property's declared type gives the members of what is read through `!` | `optional-property` | – | yes |
| `b.set().clear()` where `set(): this` is inherited: the result is the derived class | `this-type-chain` | – | yes |
| `Svc.repo.find()` through a static field's declared type | `static-field-type` | – | yes |
| `new Maker().make()` of `const Maker = class {…}` has the declared result type of make | `class-expression` | – | yes |
| `new c()` with `c: new () => Repo` is a Repo | `construct-signature` | – | yes |
| `b: Box<Repo>`: `b.contents` is a Repo | `generic-interface-member` | – | yes |
| `Holder['repo']` written as a type is the type of Holder's property repo | `indexed-access-type` | – | yes |
| r["find"]() is Repo.find, not Cache.find or a function find | `element-access-literal-key` | – | yes |
| a member added to an imported class by a module augmentation is found through its instances | `module-augmentation-member` | – | yes |
| inside `if (isDog(a))` the union member access a.bark() is the Dog member, not another class's bark | `type-guard-narrows-member` | – | yes |
| a value typed `typeof obj` has the methods of the object literal, not those of a class of the same name | `typeof-object-literal-member` | – | yes |
| a `const` with no annotation has the type of its initializer | `inferred-initializer` | – | yes |
| a parameter with no annotation and a default value has the type of the default | `parameter-default-type` | – | yes |
| `const { repo } = s` is the type of the property `repo` of s | `binding-element-property` | – | yes |
| `const [a, b] = xs` over a tuple type: a is the first element's type | `binding-element-tuple` | – | yes |
| a parameter `{ repo }: Svc` binds `repo` with the type of Svc's property | `binding-parameter-pattern` | – | yes |
| a call of a function with no declared result is the type its body returns | `inferred-return-type` | – | yes |
| `await load()` of an async function with no declared result is the type its body returns | `async-inferred-await` | – | yes |
| a `for … of` variable over a `Generator<T>` is a T | `for-of-generator` | – | yes |
| `t[0]` of a tuple type is the first element's type | `tuple-index` | – | yes |
| a parameter typed by an alias `type R = Repo` has Repo's members | `alias-of-class-type` | – | yes |
| a parameter typed `typeof base` has the members of base's type | `typeof-local-value` | – | yes |
| `Box<Repo>` of `type Box<T> = { value: T }`: value is a Repo | `generic-alias-argument` | – | yes |
| `identity(new Repo())` of `identity<T>(x: T): T` is a Repo | `generic-call-inference` | – | yes |
| `if (s.kind === 'circle')` narrows `Circle \| Square` to Circle: `s.radius` is Circle's | `narrow-discriminant` | – | yes |
| `{ ...s }` has the properties of s with their types | `spread-object-members` | – | yes |
| `{ ...s, repo: new Repo() }`: repo is the later property's type, not the spread's | `spread-then-override` | – | yes |
| `o.repo` of an object literal is the type of the value written for repo | `object-literal-property-type` | – | yes |
| `{ repo }` has a property repo typed as the local repo | `object-shorthand-property-type` | – | yes |
| `for (const [k, r] of m)` over a `Map<string, Repo>`: r is a Repo | `for-of-map-entries` | – | yes |
| after `typeof x !== 'string'`, `x: Repo \| string` is a Repo | `narrow-typeof-leaves-class` | – | yes |
| inside `if (x)` a `Repo \| null` is a Repo | `narrow-truthiness` | – | yes |
| inside `x === y`, `x: Repo \| null` is a Repo as y is | `narrow-equality` | – | yes |
| `'swim' in x` narrows `Repo \| Other` to Repo: `x.swim()` is Repo's, `x.fly()` after it Other's | `narrow-in-operator` | – | yes |
| inside `x instanceof Repo`, `x: Repo \| Other` is a Repo: `x.find()` is Repo.find | `narrow-instanceof-member` | – | yes |
| `let x: Repo \| Other = new Other(); x = new Repo();` then `x.find()` is Repo.find | `narrow-by-assignment` | – | yes |
| after `if (!(x instanceof Repo)) return`, `x` is a Repo | `narrow-early-return` | – | yes |
| `if (isRepo(x))` with `isRepo(x): x is Repo` makes x a Repo | `narrow-type-predicate` | – | yes |
| after `assertFoo(x)` (asserts x is Foo) a member called on x is Foo's, not the other union member's | `assertion-function-narrows` | – | yes |
| in a generic class `Box<T extends Foo>` a field typed T has the members of Foo | `class-type-parameter-bound` | – | yes |
| `U extends T` with `T extends Foo`: a value typed U has Foo's members | `type-parameter-bound-chain` | – | yes |
| the default of a type parameter `T = Foo` names the class Foo | `type-parameter-default-is-a-use` | – | yes |
| in `if (isFoo(x))` a member called on x is Foo's, not the other union member's | `type-guard-narrows` | – | yes |
| `T extends Foo ? Bar : Baz` uses Foo, Bar and Baz | `conditional-type-uses` | – | yes |
| `infer U` is a name of the true branch: the U there is not the class U declared in the file | `infer-declares-a-name` | – | yes |
| in `{ [K in keyof Src]: Val }` K is declared by the mapped type, not the class K of the file | `mapped-type-key-is-local` | – | yes |
| `typeof config` in a type is a use of the variable config, not of a type | `typeof-value-is-a-use` | – | yes |
| the object type of an indexed access type, and a `typeof` variable inside it, are uses | `indexed-access-type-uses` | – | yes |
| `(<Foo>x).run()` calls Foo.run and uses Foo | `angle-bracket-assertion` | – | yes |
| the overload a call's arguments select gives its result type: pick(1) is an Other, pick('a') a Repo | `overload-result-by-argument` | – | yes |
| a generic call's result is its type parameter instantiated: by explicit type arguments or inferred from the arguments | `generic-call-result` | – | yes |
| of several overloads the first whose parameters accept the argument is the one chosen: a literal 'a' matches the string overload before the general one | `overload-first-applicable` | – | yes |
| a tagged template calls its tag, the module's function and not a member of a class of its name | `tagged-template-calls-the-tag` | – | yes |
| `new C(...)` calls C's constructor and constructs C, not another class's constructor | `new-calls-the-constructor` | – | yes |
| `new c()` through a value typed by a construct signature is an instance of the signature's result type | `construct-signature-result` | – | yes |
| `@color('red')` calls the module's factory `color`, not a method of the class of that name (a class's members are no names in its decorators) | `decorator-factory-is-called` | – | yes |
| calling a value typed by an interface with a call signature gives that signature's result type | `call-signature-result` | – | yes |
| a callback's untyped parameter takes the type the called function declares for that callback's parameter | `contextual-callback-parameter` | – | yes |
| a method of an object literal assigned to a declared interface type has its untyped parameters typed by the interface's member | `contextual-object-literal-method` | – | yes |
| an untyped parameter of an immediately invoked function is typed by the argument passed | `iife-parameter-is-its-argument` | – | yes |
| a rest parameter is an array of its element type: rs[0] is an element | `rest-parameter-elements` | – | yes |
| a name bound by an object pattern parameter typed by an interface has that interface's property type | `destructured-parameter-by-declared-type` | – | yes |
| `<Button />` uses the component Button; `<button />` is intrinsic and does not use a function named button | `jsx-value-element-is-a-use` | – | yes |
| super.m() resolves to the base class's m | `ts-super-method-call-is-base-member` | – | yes |
| a method of a generic class returns the type argument the instance is written with | `ts-generic-class-method-result-binds-type-argument` | – | yes |
| a method returning `this` yields the receiver's type for the next call in the chain | `ts-this-return-type-is-receiver` | – | yes |
| a?.m() calls the member m of the type of a with undefined removed | `ts-optional-chain-call-resolves-member` | – | yes |
| NS.f() is the namespace's f, not the top-level f of the same name | `ts-namespace-qualified-call-is-member-not-global` | – | yes |
| `g()` after `import { f as g }` is the module's f, never the file's own f | `import-specifier-alias` | – | yes |
| a `const` assigned an arrow function under `as T` is that function, and importable by its name | `cast-arrow-const` | – | yes |
| a `const` assigned an arrow function under `satisfies T` is that function | `satisfies-arrow-const` | – | yes |
| a parenthesized generic arrow function under `as T` is that function, and its body's calls are its own | `cast-generic-arrow-const` | – | yes |
| a `<script setup lang="ts">` is read as TypeScript | `vue-script-setup-lang-ts` | – | yes |

### go (319 of 319)

The Go Programming Language Specification, 'Declarations and scope', 'Selectors', 'Method sets'.

Found by: the specification 23, a compiler 13, comparison 2, the grammar 6, the language's own tools 15, a sweep of them 259, profiling the engine 1. With the place it was read in the language's own tools: 281.

| Rule | Case | Versions | Engine |
|---|---|---|---|
| a package-level function is in scope in every file of the package | `package-scope` | – | yes |
| `pkg.F()` is F of the imported package | `imported-package` | – | yes |
| an import can be renamed | `import-alias` | – | yes |
| a method call on a typed local is the type's method | `method-on-local` | – | yes |
| the methods of an embedded type are promoted | `embedded-struct` | – | yes |
| a call through an interface type is the interface's method | `interface-method` | – | yes |
| the declared result of a call gives the methods of the result | `result-type` | – | yes |
| a local declared in a function hides a package function of its name | `local-hides-function` | – | yes |
| a method of a struct field's type | `field-method` | – | yes |
| `x, err := f()` types x by f's first result | `multiple-results` | – | yes |
| a `range` value over `[]*T` is a *T | `range-slice` | – | yes |
| an element of `[]*T` is a *T | `slice-index` | – | yes |
| a value of `map[K]*T` is a *T | `map-value` | – | yes |
| a package-level variable's value gives its type | `package-variable` | – | yes |
| `x.(*T)` is a *T | `type-assertion` | – | yes |
| `go f()` and `defer g()` are calls | `go-and-defer` | – | yes |
| a function passed by name is a use of it | `function-as-value` | – | yes |
| a method declared on a named slice type | `named-slice-type` | – | yes |
| the methods of an interface embedded in an interface are its own | `embedded-interface` | – | yes |
| a method call on a value of an imported package's type | `imported-type` | – | yes |
| a test file of the package sees the package's functions | `test-file` | – | yes |
| a method with a value receiver is called on a value | `value-receiver` | – | yes |
| a function literal sees the functions of the package | `closure` | – | yes |
| a value of a type parameter has the methods of its constraint | `generic-constraint` | – | yes |
| a function named as a value is a use of it | `function-named-as-value` | – | yes |
| `x.(T)` and a type switch's `case T` are uses of T | `type-assertion-and-switch` | – | yes |
| a name declared with `:=` is a local, whatever it is assigned | `short-var-hides-package-name` | – | yes |
| `var a, b T` declares every name | `multi-name-var` | – | yes |
| a field of a struct, named or not, is no name of the package | `struct-field-is-no-package-name` | – | yes |
| a local assigned a field is of the field's type | `member-read-types-a-local` | – | yes |
| a method called on a value the source types as a library's is the library's | `library-receiver-is-no-guess` | – | yes |
| each result of a function names its type | `every-result-type` | – | yes |
| a method value handed to a call is a function handed over | `method-value-argument` | – | yes |
| what a defined type is defined as is a use of it | `defined-type-names-its-type` | – | yes |
| the type a constant is declared with is a use of it | `constant-type` | – | yes |
| a function literal's parameters and result name their types | `function-literal-signature` | – | yes |
| a slice or map literal names the types it is made of | `literal-element-types` | – | yes |
| the type handed to `make` is a use of it | `make-type-argument` | – | yes |
| `import . "p"` declares p's exported names in the file block: they are used bare | `dot-import` | – | yes |
| an import is named by the imported package's clause, not by its directory | `package-name-from-the-clause` | – | yes |
| a selector is the field or method at the shallowest depth: a type's own method before an embedded type's | `shallowest-depth` | – | yes |
| of two embedded types, the method found at the lesser depth | `shallower-embedding-wins` | – | yes |
| a field of an embedded struct is a field of the outer one | `promoted-field` | – | yes |
| a name declared in a block hides a package name only inside that block | `block-redeclaration-ends-with-the-block` | – | yes |
| each clause of a `switch` is a block of its own: a name of one clause is none of the next | `switch-clause-is-a-block` | – | yes |
| a name declared by `:=` is in scope after the declaration: its own value names the outer one | `short-var-scope-starts-after` | – | yes |
| a parameter is a name of the function body: it hides a package function of its name | `parameter-hides-a-function` | – | yes |
| a type declared in a function hides a package type of its name inside the function | `local-type-hides-a-type` | – | yes |
| a method is no name of the package block: a bare call in a method is the package function | `method-is-no-package-name` | – | yes |
| a type parameter of a function hides a package type of its name in the function | `type-parameter-hides-a-type` | – | yes |
| `T.M` is a method expression: a use of T's method | `method-expression` | – | yes |
| `x.M` without a call is a method value: a use of the method | `method-value` | – | yes |
| a method of `*T` is called on an addressable `T` | `pointer-method-on-a-value` | – | yes |
| an element of a named slice type (`type byName []*Command`) is of the element type: `c[i].Name()` is Command's | `element-of-a-named-slice-type` | – | yes |
| an element of a field declared as a slice of a named type is of that type: `w.values[i].inverse()` | `element-of-a-slice-field` | – | yes |
| an embedded field is named by its type: `f.basicWriter.flush()` is basicWriter's method | `embedded-field-by-its-type-name` | – | yes |
| a call's result typed by a named type answers its method: `Chain(m).Handler(h)` is Middlewares.Handler | `named-result-type-method` | – | yes |
| the parameter and result types of a struct field's function type are references of the struct | `function-typed-field-types` | – | yes |
| a name declared in an `if` statement's init is a name of that statement only, else-branch included | `if-init-is-scoped-to-the-if` | – | yes |
| a name declared in a `for` statement's init is a name of that statement only | `for-init-is-scoped-to-the-for` | – | yes |
| each clause of a `select` is a block of its own: a name its case declares is none after the statement | `select-clause-is-a-block` | – | yes |
| the name of an import is a name of its file only: two files may bind one name to two packages | `import-name-is-a-name-of-its-file` | – | yes |
| a receiver is a name of the method body: it hides a package function of its name | `receiver-hides-a-function` | – | yes |
| a named result is a name of the function body: it hides a package function of its name | `result-variable-hides-a-function` | – | yes |
| a type parameter declared by a receiver hides a package type of its name in the method | `receiver-type-parameter-hides-a-type` | 1.18– | yes |
| a type parameter of a type is a name from the type's name to the end of its declaration: it hides a package type there | `type-parameter-of-a-type-hides-a-type` | 1.18– | yes |
| a variable declared with `var` in a function is in scope after its VarSpec: its own value names the outer one | `var-spec-scope-starts-after` | – | yes |
| a name used before a local of its name is declared means the outer one | `use-before-a-local-declaration-names-the-outer` | – | yes |
| a label conflicts with no identifier: a call of a function named like a label is the function | `label-is-no-identifier` | – | yes |
| a function of the package named like a predeclared one hides it: `max(a, b)` is the package function | `predeclared-name-redeclared-in-the-package` | – | yes |
| a dot-import declares only the exported names of the package: an unexported name of its own is the file's own | `dot-import-takes-only-exported-names` | – | yes |
| an unexported name of another package is a different identifier: a selector finds the one of its own package at the same depth | `unexported-names-of-two-packages-differ` | – | yes |
| a constant declared without a type takes the type of its expression | `constant-takes-the-type-of-its-value` | – | yes |
| a constant whose expression list is omitted repeats the previous list and its type: it has the type of the first | `implicitly-repeated-constant-has-the-type` | – | yes |
| a variable declared with a type has that type, whatever its value: a method called on it is the declared type's | `declared-type-wins-over-the-value` | – | yes |
| `var a, b = f()` gives each name its result's type | `var-multiple-results` | – | yes |
| `var t, ok = x.(T)` gives t the type T | `var-comma-ok-assertion` | – | yes |
| a short variable declaration redeclaring a variable of the block assigns it: the variable keeps its declared type | `short-var-redeclaration-keeps-the-variable` | – | yes |
| a generic function written with type arguments, `Map[int](x)`, is a call of that function | `generic-function-instantiation` | 1.18– | yes |
| a method is bound to its receiver base type wherever in the package it is declared | `method-in-another-file` | – | yes |
| a method declared for a generic type `S[T]` is a method of S on every instantiation | `method-of-a-generic-type` | 1.18– | yes |
| a method declared on an alias's name is a method of the aliased defined type | `method-on-an-alias-receiver` | 1.9– | yes |
| `r, n := open()` in the function body redeclares the parameter r: it keeps the type Reader, so `r.Read()` is Reader's method | `short-var-redeclares-a-parameter` | – | yes |
| in `func use(conf conf)` and `func (conf conf) Other()` the type is the package type conf and `conf.Run()` in the body is conf's method, not the package function Run | `parameter-named-like-its-type` | – | yes |
| `err.Error()` on a parameter of type error is the universe interface's method: no project type's Error method is meant | `predeclared-error-method` | – | yes |
| in `func (b Box[U]) Go(u U)` U is the receiver's own name for T: `u.Run()` is the method of T's constraint Runner | `receiver-type-parameter-renamed` | 1.18– | yes |
| `type A = B; type B = *T; func (a A) Go()` binds Go to T: `t.Go()` on a *T is T's method, not another type's Go | `receiver-alias-chain-and-pointer` | – | yes |
| in `v, ok := m[k]` and `w, ok := <-ch` the first name has the value / element type | `comma-ok-map-and-receive` | – | yes |
| `type S struct{ conf conf }`: the field's type is the package type conf, and `s.conf.Run()` is conf's method | `field-named-like-its-type` | – | yes |
| a variable or parameter of a function hides an imported package's name inside the function: the selector is the value's method | `local-hides-an-imported-package` | – | yes |
| a variable declared in a function hides a package type of its name: a selector on it is a method of the value's type | `local-hides-a-type-name` | – | yes |
| a parameter of a function literal hides a package function of its name inside the literal | `function-literal-parameter-hides-a-function` | – | yes |
| with as many values as names each name takes the type of the value at its position | `short-var-pairs-values-by-position` | – | yes |
| an embedded `Base[int]` promotes the methods the receiver `Base[T]` declared | `embedded-generic-instantiation` | – | yes |
| an alias declaration is a use of the type it names | `alias-names-its-type` | – | yes |
| a method declared on an alias is a method of the aliased type: it is found on a value written with either name | `alias-method-call` | – | yes |
| an alias of an instantiated generic type has that instance's methods | `alias-of-instance` | – | yes |
| a generic alias, instantiated, is the type it stands for: its methods are that type's | `generic-alias` | 1.24– | yes |
| a defined type does not inherit the methods of the type it is defined from: its own method of the name is the one called | `defined-type-does-not-inherit` | – | yes |
| the method set of an interface type is unchanged by a type definition from it: its methods are the interface's | `defined-interface-keeps-methods` | – | yes |
| a method called on a value of an instantiated generic type is the generic type's method | `instance-local-method` | – | yes |
| a method of a generic type does not see the type declaration's type parameters: a name its receiver does not declare is the package's | `receiver-redeclares-type-parameters` | – | yes |
| a type parameter of a type declaration hides a package type of its name in the declaration | `type-declaration-parameter-hides` | – | yes |
| a type parameter declared by a method's receiver hides a package type of its name in the method only: the method's other uses of the name are the package's | `receiver-type-parameter-hides` | – | yes |
| the type parameters of one list are all in scope in each constraint of it, including those declared after | `constraint-forward-reference` | – | yes |
| a value of a type parameter constrained by an instantiated generic interface has that interface's methods | `instantiated-constraint` | – | yes |
| the interface a type parameter is constrained by, and the types of the union such an interface lists, are uses of those names | `constraint-names-are-uses` | – | yes |
| a value of a type parameter has the methods of the interfaces its constraint embeds | `constraint-embeds-interface` | – | yes |
| a generic type written with type arguments is a use of the generic type and of each argument | `generic-type-instance-is-a-use` | – | yes |
| instantiating substitutes the type arguments: a field or result typed by the type parameter is the argument's type | `instance-field-and-result-substituted` | – | yes |
| a call of a generic function with an explicit type argument gives the argument's type as result | `explicit-instantiation-result` | – | yes |
| a generic function of another package called with explicit type arguments is that function, not the same-named one of the importing package | `explicit-function-instantiation` | – | yes |
| `Box[T].M` is a method expression of the generic type's method | `method-expression-on-instance` | – | yes |
| a generic function handed over uninstantiated is a use of that function | `generic-function-as-argument` | – | yes |
| a generic type of another package, instantiated, gives that type's methods: not those of the importing package's same-named type | `imported-generic-type-instance` | – | yes |
| an embedded instance of a generic type is a field named by the type's name; its methods are promoted | `embedded-instance` | – | yes |
| an array length written as a name is a use of the constant of that name in scope: a constant of the function hides the package's | `array-length-names-a-constant` | – | yes |
| a field of a struct is a field of a type defined from it | `defined-type-keeps-the-fields` | – | yes |
| a type defined from a struct with an embedded field has the embedded type's promoted methods | `defined-type-keeps-the-embedding` | – | yes |
| a value of an alias of pkg.T answers T's methods | `alias-of-an-imported-type` | – | yes |
| a value of a type parameter constrained by pkg.I has I's methods | `constraint-of-an-imported-package` | – | yes |
| ranging over a value of S ~[]E gives E, whose constraint's methods are called on it | `core-type-element-of-a-type-parameter` | – | yes |
| the type argument written in `Conv[Celsius](1)` is a use of Celsius, the call is of Conv | `explicit-type-argument-of-a-call` | – | yes |
| `f := Conv[int]` names Conv: a use of it, and `f(1)` is a call of Conv | `instantiated-function-value` | – | yes |
| `func (b Box[_]) Size()` is Box's method, found on a Box[int] value | `blank-receiver-type-parameter` | – | yes |
| `l.Next().Len()` where Next returns `*List[T]` is List.Len | `generic-method-result-chain` | – | yes |
| a struct embedding `Alias` (type Alias = Base) has a field Alias, and Base's methods | `embedded-alias-field` | – | yes |
| `s.Conn.Close()` for an embedded `*util.Conn` is Conn's method | `embedded-imported-type-field` | – | yes |
| a type parameter of a function hides a package function of its name: `Size(v)` in the function is a conversion, no call | `type-parameter-hides-a-function` | 1.18– | yes |
| a field typed by the type parameter of a generic type, read in a method of it, has the methods of the parameter's constraint | `field-of-a-type-parameter-type` | 1.18– | yes |
| a recursive generic type's field typed `*Node[T]` has the type's methods | `recursive-generic-type` | 1.18– | yes |
| an alias of an alias names the final type, whatever the order of the declarations: its methods are the type's | `alias-chain` | – | yes |
| a range over an alias of `[]*T`, and a value of an alias of `*T`, have T's methods | `alias-of-composite-type` | – | yes |
| a field read on a value of a defined pointer type is the struct's field | `defined-pointer-type-field` | – | yes |
| a call on a conversion to a type parameter constrained by `interface{ *T; Set() }` is the constraint's method | `pointer-constraint-method` | 1.18– | yes |
| the methods of an interface embedding an instantiated generic interface are the generic interface's | `embedded-generic-interface` | 1.18– | yes |
| `b.Get` without a call, b of type `Box[int]`, is a use of Box's method | `method-value-of-an-instance` | 1.18– | yes |
| `m[k].Get()` with m of type `map[string]Box[int]` calls the generic type's method | `map-value-of-an-instance` | 1.18– | yes |
| a generic type's name and each of its type arguments are uses | `type-arguments-are-uses` | 1.18– | yes |
| `b.Get()` on a `*Box[Item]` is an Item, so `.Run()` is Item.Run | `generic-result-is-the-argument` | 1.18– | yes |
| a value of an alias type (also an alias of an alias) has the methods of the type the alias names | `alias-has-the-methods-of-its-type` | – | yes |
| `HandlerFunc(plain).Serve(1)` is the method of the converted-to type, and `plain` is a use | `conversion-gives-its-type` | – | yes |
| an element of `[3]*Cell`, of `[2][2]*Cell` and of a pointer to an array is a *Cell | `array-element-type` | – | yes |
| `grid[0][1]` of `[][]*Cell` is a *Cell | `slice-of-slices` | – | yes |
| a field of a local declared with an unnamed struct type is of its declared type | `anonymous-struct-field` | – | yes |
| `*util.Tool` embedded is the field Tool, and `o.Tool.Run()` is util's Tool.Run | `embedded-pointer-and-qualified-field` | – | yes |
| a method of an interface embedded in a struct is promoted: `c.Get()` is the interface's Get | `embedded-interface-in-a-struct` | – | yes |
| `Box[int]` embedded is the field Box: `h.Get()` is Box.Get | `embedded-generic-type` | 1.18– | yes |
| a local assigned `new(Repo)` or `*r` is of type Repo | `new-and-dereference` | – | yes |
| `open().Find()` and `make2(1)().Find()` on parameters of function type are the result type's method | `function-typed-value-result` | – | yes |
| `repos ...*Repo` is a []*Repo: `repos[0]` is a *Repo | `variadic-parameter-is-a-slice` | – | yes |
| a parameter or receiver named like a type hides it in the body only, not in the signature | `parameter-hides-a-type` | – | yes |
| `util.Reader` embedded gives util's Reader.Read, not a local Reader's | `qualified-embedded-interface` | – | yes |
| a value of type parameter T with constraint `Number` (embedding Labeled and `~int \| ~int64`) has Labeled.Label | `constraint-embeds-an-interface` | 1.18– | yes |
| `for k := range m` over `map[Key]int` makes k a Key | `range-map-key` | – | yes |
| `<-jobs` and `range jobs` over a `<-chan *Job` give a *Job | `channel-element-type` | – | yes |
| `type Source Reader` (Reader an interface): `s.Read()` is Reader.Read | `defined-interface-keeps-the-interface-methods` | – | yes |
| an element of `S ~[]*Repo` is a *Repo | `core-type-of-a-type-parameter` | 1.18– | yes |
| `type Derived Base` does not inherit Base's methods: `d.Name()` is Derived.Name | `defined-type-has-only-its-own-methods` | – | yes |
| a struct type defined from another struct type has its embedded fields, so a promoted method is called on it: `c.Close()` on a `Copy` is Base's | `defined-struct-keeps-promoted-methods` | – | yes |
| an interface embedding an instantiated generic interface has its methods: `r.Get()` is the generic interface's | `embedded-instantiated-interface` | – | yes |
| a pointer method called on `&x` or `&T{}` is T's | `address-of-a-value-is-a-pointer` | – | yes |
| the names inside map, channel and array type literals of a field are references | `type-literal-component-types` | – | yes |
| a method whose receiver is written with an alias is a method of the aliased type: `t.Bump()` on a T is that method | `method-declared-on-an-alias` | – | yes |
| an embedded alias is a field named by the alias; the aliased type's methods are promoted: `f.Alias.Close()` and `f.Close()` are Base's | `embedded-alias` | – | yes |
| an embedded `*T` field promotes the methods of T and *T | `embedded-pointer-field-promotes` | – | yes |
| the value variable of `for _, v := range m` is the map's element type, not its key type | `range-map-value` | – | yes |
| a method declared on a defined function type is called on a value of that type | `method-of-a-defined-function-type` | – | yes |
| `b.V` and `b.Vs[0]` of a `Box[Item]` are Items | `generic-field-has-the-type-argument` | 1.18– | yes |
| `c.DB.Pool.Close()` goes through a field of anonymous struct type to Pool's method | `nested-anonymous-struct-field` | – | yes |
| a defined type of a defined slice type is indexed to the element type | `underlying-through-a-chain` | – | yes |
| `util.Map[int, string](…)` and `Map[int, int](…)` are calls of the function written, qualified or not | `instantiated-generic-function` | – | yes |
| `(helper)()` is a call of helper and `((r)).Find()` a call on r | `parenthesized-operand` | – | yes |
| `util.Config` is the imported package's type; a bare `Config` is the importing package's | `qualified-type-is-the-packages` | – | yes |
| `apply(util.Handler)` hands over the imported package's Handler, not the importing package's | `qualified-function-value` | – | yes |
| `util.Limit` and `util.Max` are the imported package's variable and constant, not the importing package's of the same names | `qualified-variable-and-constant` | – | yes |
| `Config{helper: 1}` names the field helper, not the function helper in scope | `struct-literal-key-is-a-field` | – | yes |
| in `map[int]string{Key: "k"}` Key is the constant; in `Config{Key: 2}` it is the field | `literal-key-field-or-value` | – | yes |
| a local assigned `&Repo{}` or `new(Repo)`, or the literal called directly, answers Repo's methods | `address-of-literal-types-the-value` | – | yes |
| in `[]*Pair{{Key: 1}}` the key is Pair's field, not the function Key in scope | `elided-element-type-keys` | – | yes |
| `helper()` in a literal is the local helper of the surrounding function, not the package function | `closure-sees-the-enclosing-local` | – | yes |
| `helper()` in a literal written before `helper := 2` is the package function | `closure-sees-only-earlier-locals` | – | yes |
| in `func(helper func() int) int { return helper() }` helper is the parameter | `closure-parameter-hides-a-function` | – | yes |
| a call inside `go func() { helper() }()` is a call of helper made by Run | `literal-invoked-in-place` | – | yes |
| `repos()[0].Find()` is Repo's method: the call's result is a slice of *Repo | `index-of-a-call-result` | – | yes |
| through `*T0` and `T1` embedded in T2, p.M0(), p.M1(), p.x and p.y are T0's and T1's | `embedded-pointer-is-promoted` | – | yes |
| `s.Log()` on a struct embedding Logger is Logger's method | `struct-embeds-interface` | – | yes |
| `o.Name()` on a struct with a func-typed field Name that embeds a type with method Name is the field | `field-at-a-shallower-depth-hides-a-method` | – | yes |
| `util.Sin()` where util is a parameter is the parameter type's method, not the package's function | `local-hides-the-package-name` | – | yes |
| `type Copy Base`: c.ID is Base's field; `type Wrapped Wrapper` (Wrapper embeds Base): w.Show() is Base's method | `defined-type-keeps-fields-and-promotions` | – | yes |
| `type Alias = Repo`: a.Find() is Repo's method | `alias-has-the-methods` | – | yes |
| V embeds util.T (unexported method run) and A (method run): `v.run()` is A's | `unexported-names-of-another-package` | – | yes |
| `Counter.Value(c)`, `(Counter).Value(c)` and `(*Counter).Inc(&c)` are calls of the methods | `method-expression-called` | – | yes |
| `(*Counter).Inc` and `(*Counter).Get` (Get has a value receiver) are uses of the methods | `pointer-method-expression` | – | yes |
| `Wrapper.Value` with Counter embedded in Wrapper is Counter.Value | `method-expression-promoted` | – | yes |
| `Reader.Read` is Reader's method, not another interface's of the same name | `interface-method-expression` | – | yes |
| `(*util.Repo).Find` is util's method, not the importing package's Repo.Find | `imported-method-expression` | – | yes |
| `s.M` with *T embedded in S is T.M | `method-value-through-embedding` | – | yes |
| `r.Read` on an interface and `c.Inc` on an addressable Counter are uses of Reader.Read and Counter.Inc | `method-value-of-interface-and-pointer` | – | yes |
| `a[0]` of `[3]*Repo` is a *Repo | `array-element` | – | yes |
| `p[0]` of `*[3]*Repo` is a *Repo | `pointer-to-array-element` | – | yes |
| `grid[0][1]` of `[][]*Repo` is a *Repo | `index-of-index` | – | yes |
| `r, ok := m["a"]` types r as the map's *Repo | `map-comma-ok` | – | yes |
| `repos[1:][0]` and `a[:2][0]` are *Repo | `slice-expression-keeps-the-type` | – | yes |
| `n[1:].Count()` on `type Names []string` is Names.Count | `slice-of-a-named-slice-keeps-its-type` | – | yes |
| `r, ok := x.(*Repo)` types r as *Repo | `type-assertion-comma-ok` | – | yes |
| `x.(Finder).Find()` is Finder's method | `type-assertion-to-an-interface` | – | yes |
| in `case *Repo:` of `switch v := x.(type)`, v is a *Repo | `type-switch-binding` | – | yes |
| `Celsius(f).String()` is Celsius's method and a reference to the type, never a call of it | `conversion-types-the-value` | – | yes |
| `(*Repo)(m).Find()` on a *Mid is Repo's method | `parenthesized-pointer-conversion` | – | yes |
| `(*pp).Norm()` with pp **Point and `(&v).Norm()` are Point's method | `indirection-and-address-of` | – | yes |
| `r := <-ch`, `v, ok := <-ch` and `(<-ch).Find()` on `chan *Repo` give a *Repo | `receive-element-type` | – | yes |
| `for r := range ch` and `case s := <-ch:` on `<-chan *Repo` give *Repo | `channel-range-and-select` | – | yes |
| in a type switch clause listing several types, the variable has the switched expression's type: v.M() is the interface's method | `type-switch-multi-type-clause` | – | yes |
| x.Get() on a value of Box[int] is the method of the generic type Box | `instantiated-generic-method` | – | yes |
| a named result is a typed local of the function body | `named-result-local` | – | yes |
| util.F() with import "example.com/app/tools" (package util) is tools' F, not the importing package's F; an alias names the same package | `package-name-is-not-directory` | – | yes |
| x := B{} inside a function literal hides the surrounding function's x, typed A | `closure-local-shadows-outer-local` | – | yes |
| in `var v, ok = m[k]` v is the map's element type: `v.Find()` is Repo's, never Other's | `var-declaration-comma-ok-map` | – | yes |
| in `var v, ok = x.(*T)` v is a *T: `v.Find()` is Repo's, never Other's | `var-declaration-comma-ok-assertion` | – | yes |
| in `var v, ok = <-ch` v is the channel's element type: `v.Find()` is Repo's, never Other's | `var-declaration-comma-ok-receive` | – | yes |
| `p[1:3]` of a `*[4]*Repo` is a []*Repo: `s[0].Find()` is Repo's, never Other's | `slice-of-a-pointer-to-an-array` | – | yes |
| `a[1:2:3]` of a `[]*Repo` is a []*Repo: `a[1:2:3][0].Find()` is Repo's, never Other's | `full-slice-expression` | – | yes |
| `p := &items[0]` is a *Repo: `p.Find()` is Repo's, never Other's | `address-of-an-element` | – | yes |
| in `[]*Point{{x: 1}}` the key `x` is a field of Point: it reads no package variable `x` | `elided-pointer-element-literal` | – | yes |
| in `map[Point]string{{x: 1}: "a"}` the inner `x` is a field of Point, the map's key type: it reads no package variable `x` | `elided-map-key-literal` | – | yes |
| `(Repo).Find(r)` is a use of Repo's method, never of Other's | `parenthesized-method-expression` | – | yes |
| `s.Find()` on a struct embedding `store.Base` is Base's method, never the other type's of the same name | `embedded-imported-type-promotes` | – | yes |
| `store.Default.Find()` is the method of the type of the imported variable `Default`, never another type's method of that name | `imported-variable-member` | – | yes |
| the call inside `var handler = func() int { return helper() }` is made by `handler` | `package-level-function-literal` | – | yes |
| a call whose function expression is a type is a conversion: a use of the type, not a call of a function of the same name | `conversion-is-a-use-of-the-type` | – | yes |
| `Ident[int](1)` calls the generic function Ident; a method Ident of a type is not that function | `instantiated-generic-call` | – | yes |
| a call that is the only argument of another call binds like any call: a package-qualified name is the imported package's, not a same-named function of this package | `call-as-the-only-argument` | – | yes |
| a package-level function named like a built-in (`min`) hides the universe's: the bare call is the project's function, not a method of that name | `package-function-hides-a-builtin` | – | yes |
| `new(T)` is a use of the type T | `new-type-argument` | – | yes |
| duplicate of conversion-is-a-use-of-the-type and instantiated-generic-call | `conversion-is-a-use-of-the-type-2` | – | yes |
| `new(pkg.T)` is a use of the imported package's type, not of a same-named type of this package | `new-type-argument-of-another-package` | – | yes |
| the result of a conversion `T(x)` is of type T: `Celsius(x).String()` and `HandlerFunc(f).Serve()` are those types' methods | `conversion-result-is-the-type` | – | yes |
| a local assigned `new(T)` is a *T: `p.Run()` is T's method, not another type's of the same name | `new-gives-a-pointer-local` | – | yes |
| a local made by `make([]*T, n)` or `append(s, x)` is a slice of *T: its elements' methods are T's | `make-and-append-keep-the-slice-type` | – | yes |
| `NewStack[int]()` gives a *Stack[int] and `var q Queue[string]` a Queue: `Push` is the method of the generic type of the value | `generic-type-instance-method` | – | yes |
| `s.run()` where run is a field of function type selects the field, not the package function run | `func-field-call-is-no-function` | – | yes |
| the type of a composite literal is the type written, so a method called on it is that type's method | `composite-literal-receiver` | – | yes |
| `err.Error()` on a value typed by the predeclared `error` is no call of a project type's Error method | `error-value-is-no-project-type` | – | yes |
| calls written inside a built-in's arguments are calls, bound like any other | `call-inside-builtin-argument` | – | yes |
| `who ...util.Person` names util's Person, a use of that type by the function | `variadic-parameter-type-use` | – | yes |
| a `var` declaration statement declares its name after its spec: `var helper = helper()` calls the package function, and a later use is the local | `var-declaration-scope-starts-after` | – | yes |
| a label named like a package function is no use of it and hides nothing: `helper:` with `break helper` and `continue helper`, and `helper()` is the function | `label-is-no-name-of-the-block` | – | yes |
| `h.out <- 1` reads the field `out` of Hub (the channel is an operand, the send changes the channel, not the field) | `send-evaluates-the-channel-field` | – | yes |
| `r.n++` and `r.n += 2` use the field n of r's type, written (and read, as `x = x op 1` does) | `incdec-reads-and-writes-the-field` | – | yes |
| `r.n = 1` writes the field n of r's type, `return r.n` reads it | `assignment-writes-the-field` | – | yes |
| `var f Finder; f = &Repo{}; f.Find()` is the interface's method: the variable's type is the declared one | `assignment-keeps-the-declared-type` | – | yes |
| a name declared by an `if`'s init statement hides a package function in the `if` and its `else`, and no longer after the statement | `if-init-var-is-seen-by-else` | – | yes |
| `if r := load(); r == nil {...} else if r.Find() > 0` types r by load's result | `else-if-sees-the-init-var-of-the-if` | – | yes |
| a name declared in a `switch` init statement hides a package function in the switch only | `switch-init-var-scope` | – | yes |
| `case limit:` reads the constant and `case helper():` calls the function | `expression-switch-case-is-a-use` | – | yes |
| in `switch v := f.(type)`, v is *Repo in `case *Repo` and the interface Finder in a clause with two types | `type-switch-binding-is-typed-by-its-clause` | – | yes |
| `switch helper := helper().(type)` calls the package function in the guard and names the variable in the clauses | `type-switch-binding-hides-a-function` | – | yes |
| `for helper := 0; ...` hides a package function in the loop and `helper()` after the loop is the function | `for-clause-var-scope` | – | yes |
| the variable of `for r := range ch` over `chan *Repo` is a *Repo | `range-over-channel` | – | yes |
| in `for k, v := range m` over `map[Key]*Val`, k is a Key and v a *Val | `range-over-map-key-and-value` | – | yes |
| the value of `for _, r := range a` with `a *[2]*Repo` is a *Repo | `range-over-array-pointer` | – | yes |
| `for r := range t.All` where All takes `yield func(*Repo) bool`: r is a *Repo, and t.All is a method value | `range-over-function-yield-type` | 1.23– | yes |
| `for _, current = range repos` writes the package variable current and keeps its type | `range-assignment-declares-nothing` | – | yes |
| `defer r.Find()`, `go r.Find()` and the calls in a `defer func() {...}()` are calls of the enclosing function | `defer-and-go-methods-and-closures` | – | yes |
| `case r := <-ch:` over `chan *Repo` declares r as a *Repo | `select-receive-binding` | – | yes |
| a result named like a package function hides it in the function body | `named-result-is-a-local` | – | yes |
| `func Run() (r *Repo) { r.Find() }`: r.Find is Repo's method | `named-result-is-typed` | – | yes |
| `goto helper` and a `helper:` label beside a package function `helper`: `helper()` is the function and the label is no reference to it | `goto-label-is-no-name-of-the-block` | – | yes |
| `for _, helper := range helper()` calls the package function, and the body's `helper` is the variable | `range-expression-is-outside-its-variables` | – | yes |
| `for i := range n` with `n Count` makes i a Count: i.Next() is Count's method | `range-over-integer-has-its-type` | 1.22– | yes |
| a plain assignment writes a variable without reading it; `x += y` reads and writes it; a local of that name is its own variable | `plain-assignment-is-no-read` | – | yes |
| the blank identifier binds no name: `var _ I = T{}`, `_, v := f()` and `_ = g` are uses of I, T, f and g | `blank-identifier-declares-nothing` | – | yes |
| assigning to an element `s.items[k] = v` writes the field `items` of s's type; reading `s.items[k]` reads it | `element-assignment-writes-the-field` | – | yes |
| `p.hits++` through an embedded struct is a read and a write of the embedded type's field `hits` | `promoted-field-incdec` | – | yes |
| a receive case written with `=` assigns an existing operand (a field is written) and declares nothing | `select-receive-assigns-a-field` | – | yes |
| in `case nil` and `default` clauses the type switch variable has the guard expression's type (the interface), not the type of another clause | `type-switch-nil-and-default-keep-the-guard-type` | – | yes |
| a name redeclared by an `else if` init statement is a new variable there, with its own type | `else-if-redeclares-a-name` | – | yes |
| the scope of a type declared in a function starts at its identifier: `next *node` inside the local `node` is the local type | `local-type-scope-starts-at-its-name` | – | yes |
| a range value over `[3]*T` or over a named `map[K]*T` type is a *T | `range-over-an-array-and-a-named-map` | – | yes |
| `range t.children` and `range t.Kids()` iterate the field's and the declared result's element type | `range-over-a-field-and-a-call-result` | – | yes |
| `v, ok := f()` in the scope that declared `v` assigns it (v keeps its declared interface type); in a nested block it declares a new `v` of the value's type | `short-var-redeclaration-keeps-the-type` | – | yes |
| in `case *Sq:` of a type switch the guard variable is a `*Sq`, so `v.Area()` is Sq.Area | `type-switch-pointer-clause-type` | – | yes |
| an import's name is declared in the file block: two files of one package may import different packages under the same name | `import-name-is-file-scoped` | – | yes |
| of two packages with the same clause name, `util.F()` is the F of the one whose path the file imports | `import-path-picks-the-package` | – | yes |
| a local declared with the name of an imported package hides it inside its block only | `local-hides-an-import` | – | yes |
| several `init` functions are declared in a package yet none is a name: `t.init()` is the method | `init-is-not-a-name` | – | yes |
| a package variable's initializer is a use made by the variable: its calls and reads of other package variables | `package-variable-initializer-uses` | – | yes |
| `import "unsafe"` names the built-in package: a project directory called unsafe is only reached by its full path | `unsafe-is-the-builtin-package` | – | yes |
| files of one directory whose package clauses differ form two packages: a_test.go (package app_test) calls its own helper, and reaches app only through its import | `external-test-package-is-another-package` | – | yes |
| a method is declared in any file of the package: s.Count() in a.go is the method written in b.go, not the package function Count | `method-declared-in-another-file` | – | yes |
| a package-level max hides the builtin max of Go 1.21: the call binds to the package function | `package-function-hides-a-new-builtin` | 1.21– | yes |
| a parameter named like an import hides the package only in the function body: its type in the signature still names the package | `go-parameter-named-like-import` | – | yes |
| a field named like an imported package is no name of the file block: h.util.Run() is the field type's method | `go-field-named-like-import` | – | yes |
| a local declared in a function hides a dot-imported name inside that function | `go-local-hides-dot-import` | – | yes |
| a local named init is called as a local: the package init functions are no names | `go-local-named-init` | – | yes |
| the calls inside a function literal assigned to a package-level variable belong to that variable | `go-func-literal-in-package-var` | – | yes |
| a method called on a value of a generic alias is the aliased generic type's method | `go-generic-alias-method` | 1.24– | yes |
| in package app_test, app.Run is the package under test and a bare Run is app_test's own function | `go-external-test-package-qualifier` | – | yes |
| a blank variable declares no name, yet the types written in its declaration are uses of the project's types | `blank-var-type-uses` | – | yes |
| a method called on a value of an alias type is a method of the aliased type | `alias-typed-value-call` | – | yes |
| a struct literal type that embeds a type promotes its methods: x.Hello() on a variable of it is Base.Hello, not another type's | `anonymous-struct-embeds-a-type` | – | yes |
| type ItemBox Box[Item]: the field v of an ItemBox is an Item, so b.v.Size() is Item.Size | `defined-from-an-instance-has-its-fields` | – | yes |
| for it := range All() with All returning func(yield func(Item) bool): it is an Item, so it.Size() is Item.Size | `range-over-a-function-iterator` | 1.23– | yes |
| the embedded field of `util.Base` is named Base: `Svc{Base: b}` and `s.Base.Touch()` are the type's, not the importing package's variable Base | `embedded-field-named-by-its-type` | – | yes |
| h.run() on a field of function type reads the field Hook.run; a method run of another type is not called | `function-typed-field-called` | – | yes |
| a literal assigned with := does not see the variable it initializes: its own name inside the body is the outer (package) one | `short-var-literal-sees-outer-name` | – | yes |
| `Box[int].Get` is a use of Box.Get, not of Other.Get | `method-expression-on-an-instance` | – | yes |
| an import name is a name of its file block: the same name in two files of a package means two packages | `go-import-name-is-per-file` | – | yes |
| a call of a method promoted from an interface embedded in a struct is the interface's method | `go-embedded-interface-in-struct` | – | yes |
| a parameter hides an imported package's name in the function body only | `go-parameter-hides-an-import-name` | – | yes |
| a call through a package variable of function type is a use of the variable; a multi-value call forwarded as arguments is a call | `go-call-of-function-typed-variable` | – | yes |
| a function literal run by a defer statement sees the enclosing function's named result as the local it is: a method call on it is its type's method, not that of a package variable of the same name | `go-defer-closure-sees-named-result` | – | yes |
| a parameter of a function literal hides a local of the enclosing function with the same name and has its own declared type | `go-func-literal-param-hides-outer-local` | – | yes |
| two directories whose files share a package clause name are two packages: a bare helper() is the one of its own directory's package block | `same-clause-name-in-two-directories-is-two-packages` | – | yes |
| a dot-imported function's declared result gives the local its type: r.Find() is the imported type's method | `dot-imported-function-result-types-a-local` | – | yes |
| a package type named any hides the universe's any: x.Run() on a parameter of type any is the package interface's method | `package-type-hides-the-predeclared-any` | 1.18– | yes |
| a local's value names what is in scope where the local is declared: `in := in.B` in a later block is the receiver's field, not the earlier block's `in` | `local-value-is-read-where-it-is-declared` | – | yes |
| `o.St.N = 1` with `St Inner` writes St; with `Ptr *Inner` it does not write Ptr | `member-of-a-value-field-writes-the-field` | – | yes |

### java (260 of 260)

The Java Language Specification, 6.4 'Shadowing and Obscuring', 15.12 'Method Invocation Expressions'.

Found by: the specification 42, a compiler 20, comparison 0, the grammar 4, the language's own tools 14, a sweep of them 180. With the place it was read in the language's own tools: 212.

| Rule | Case | Versions | Engine |
|---|---|---|---|
| an unqualified method name is a method of the class | `implicit-this` | all | yes |
| an unqualified method name is also searched in the superclasses | `inherited` | all | yes |
| `super.m()` is the superclass's m | `super` | all | yes |
| a class of the same package needs no import | `same-package` | all | yes |
| `import p.C;` binds C | `single-type-import` | all | yes |
| `import p.*;` makes p's types available | `on-demand-import` | all | yes |
| `import static p.C.m;` binds m | `static-import` | all | yes |
| `C.m()` is C's static method | `static-via-class` | all | yes |
| a field's declared type gives its members | `field-type` | all | yes |
| a local variable shadows a field of its name | `local-hides-field` | all | yes |
| overloads are told apart by the number of arguments | `overload-arity` | all | yes |
| `new C(…)` calls C's constructor | `constructor` | all | yes |
| a default method of an implemented interface is inherited | `interface-default` | all | yes |
| an inner class sees the methods of the class around it | `outer-method` | all | yes |
| a method's declared return type gives the members of its result | `chained-result` | all | yes |
| `Page<Item>`'s `T lead()` gives an Item | `generic-argument` | all | yes |
| a project type's own `get()` is its method, whatever libraries name so | `own-accessor-name` | all | yes |
| a generic class the project names `Box` is the project's class | `class-named-like-a-wrapper` | all | yes |
| an enhanced `for` variable is declared with its type | `for-each` | all | yes |
| `List<T>.get(i)` is a T | `list-element` | all | yes |
| `var r = new C();` has type C | `var` | 10+ | yes |
| `(T) x` is a T | `cast` | all | yes |
| `o instanceof T r` binds r as a T | `instanceof-pattern` | 16+ | yes |
| a resource variable is declared with its type | `try-with-resources` | all | yes |
| `this.f.m()` is a member of the field's type | `this-field` | all | yes |
| a static field's declared type gives its members | `static-field` | all | yes |
| a call in a lambda's body is the enclosing method's | `lambda-body` | all | yes |
| `this::m` and `C::m` are uses of m | `method-reference` | all | yes |
| a name written alone as an argument is a variable, never a method (a method value is `this::m`) | `name-argument-is-a-variable` | – | yes |
| overloads of one arity are told apart by the argument's type | `overload-by-type` | all | yes |
| `super(…)` / `this(…)` in a constructor call the constructor of the base, or another of the class | `explicit-constructor-call` | all | yes |
| an import of `p.C` names the class of package p, whatever module-info.java declares a module `p` | `module-info` | 9+ | yes |
| a generic class the project names `Optional` is the project's class where it is in scope | `own-optional` | all | yes |
| `java.util.Optional` imported by a file stays the library's beside a project class of that name elsewhere | `library-optional-beside-own` | all | yes |
| `self` is a name like any other where the language has no such word | `method-named-self` | all | yes |
| a nested class is named through the class around it | `nested-static-class` | all | yes |
| an enum constant has the enum's methods | `enum-method` | all | yes |
| a call through an interface type is the interface's method | `interface-typed` | all | yes |
| `p.C.m()` names C by its package | `fully-qualified` | all | yes |
| `I.m()` is a static method of the interface | `interface-static` | all | yes |
| `new R(…)` constructs a record | `record` | 16+ | yes |
| a method of an anonymous class sees the methods of the class around it | `anonymous-class` | all | yes |
| an enum constant named as a value is a use of its enum | `enum-constant-value` | all | yes |
| a class of another package is not in reach without an import | `other-package-not-in-reach` | 9+ | yes |
| `instanceof T`, `(T) x` and `catch (T e)` are uses of T | `instanceof-cast-catch` | all | yes |
| the exceptions a method declares it throws are uses of them | `throws-clause` | – | yes |
| `T.class` is a use of T | `class-literal` | – | yes |
| the type of a for-each variable and of a varargs parameter are uses of it | `for-each-and-varargs-types` | – | yes |
| the type of a constant an interface declares is a use of it | `interface-constant-type` | – | yes |
| a method a class inherits comes before one of the class around it (the innermost class with a method of the name) | `inherited-before-enclosing` | – | yes |
| a field a class inherits comes before a field of the class around it | `inherited-field-before-enclosing` | – | yes |
| a method of the class shadows a method a static import brings | `own-method-before-static-import` | – | yes |
| a single-type import shadows a type of the same package | `single-type-import-before-package` | – | yes |
| a type of the same package shadows one an on-demand import brings | `package-before-on-demand-import` | – | yes |
| a member type of the class shadows an imported type of its name | `member-type-before-import` | – | yes |
| a member type a class inherits is in scope in it | `inherited-member-type` | – | yes |
| `Outer.this.m()` is the method of the class around | `qualified-this` | – | yes |
| a generic method's type parameter hides a class of its name | `method-type-parameter-hides-a-class` | – | yes |
| a constant of an implemented interface is a name in the class | `inherited-interface-constant` | – | yes |
| of two applicable overloads, the one whose parameter type is a subtype is more specific | `most-specific-reference-type` | – | yes |
| an overload applicable without variable arity is chosen before a varargs one | `fixed-arity-before-varargs` | – | yes |
| an overload applicable without boxing is chosen before one that needs it | `no-boxing-before-boxing` | – | yes |
| a class declared in a block is a name of the block | `local-class` | – | yes |
| a class literal `Foo.class` is a `Class`: of `from(String, Class<T>)` and `from(String, Type)` it is the first, the more specific | `class-literal-picks-class` | – | yes |
| a string literal is a `String`, never a `char` or a `Character`; a character literal is a `char`, boxed to `Character` | `string-literal-is-no-char` | – | yes |
| `(String) null` is a `String`: of `add(String)`, `add(Number)` and `add(Character)` the first | `cast-to-a-library-type` | – | yes |
| an object of a library's class (`new StringReader(s)`) is no instance of a class of the project: of `parse(Reader)` and `parse(JsonReader)` it is the first | `library-object-is-no-project-type` | – | yes |
| a local declared with a primitive type (`boolean b`, `int i`) is that type as an argument: `add(b)` is `add(Boolean)`, `add(i)` is `add(Number)`, never `add(Character)` | `primitive-local-argument` | – | yes |
| `c ? null : s.toString()` is a `String`: `null` takes the type of the other branch | `conditional-argument` | – | yes |
| a local declared with a primitive type hides the field of its name: `count++` after `int count = 0;` writes no field | `primitive-local-hides-field` | – | yes |
| a string literal is a `String`, a final class: no `Throwable` parameter takes it, so `error(m, "x", arg)` is `error(Method, String, Object...)`, not `error(Method, Throwable, String, Object...)` | `string-literal-is-no-other-class` | – | yes |
| a field declared with a primitive type, passed by name, is the field, not a reference to a method of its name | `primitive-field-argument` | – | yes |
| a variable of a primitive type takes the overload of its own type, else the nearest widening (int to long before float and double), never boolean or a boxed type; a boxed Integer is a Number | `overload-primitive-variable-widens` | – | yes |
| a JDK method of a fixed result type gives its argument that type (isPresent a boolean, longValue a long, length an int, toString a String), and a BigDecimal is a Number | `overload-by-a-library-result` | – | yes |
| a floating literal is a double, one with `f` a float, an integer literal with `L` a long, and a cast to a primitive is that primitive: each takes its own overload | `overload-by-a-floating-or-long-literal` | – | yes |
| a JDK class's constant or static method (Double.NaN a double, String.valueOf a String, Double.valueOf a Double, which is a Number) and a JDK method whose receiver's written type fixes its result (OptionalLong.orElse a long, AtomicBoolean.get a boolean) give the argument that type | `overload-by-a-jdk-constant-or-member` | – | yes |
| a JDK generic's member gives its type argument (Map<K, String>.get a String, Map.Entry<String, Elem>.getValue an Elem, Iterator<?>.next an Object), an element of a primitive array is that primitive, a project method declared to give a JDK type gives it (getAsNumber a Number), and any other JDK value is no type of the project (Calendar.getInstance() takes toJson(Object), not toJson(Elem)) | `overload-by-a-library-generic-or-result` | – | yes |
| a JDK type is a value of its supertypes and of no other JDK type (getClass() a Class, so a Type and never an Appendable; a StringReader a Reader, never a String; a StringWriter an Appendable), a String method gives a String, a signed literal is its literal, an array no type of the project, and null takes the most specific reference parameter (a type of the project over Object, never a primitive) | `overload-by-a-jdk-supertype-or-null` | – | yes |
| a call the project's one method of the name cannot take (one argument, two parameters) in a class with a library's base is the library's overload: no edge to the project's method; a call it can take keeps the edge | `overload-the-arguments-rule-out-is-the-library-base-s` | – | yes |
| a lambda fits a functional interface whose one method takes as many parameters and gives what its body can: a call written as the body fits both a void and a value method and the one that gives a value is the more specific; a block with no return of a value fits only the void one; a block that returns a value only the other; one parameter only the one-parameter interface | `overload-by-a-lambda-s-shape` | – | yes |
| a pattern variable introduced when false by an `if` that cannot complete normally is in scope for the rest of the block, hiding a field of its name | `pattern-variable-after-a-negated-if` | – | yes |
| a pattern variable is in scope in the then-branch only: in the else branch its name is the field's | `pattern-variable-not-in-the-else-branch` | – | yes |
| a pattern variable introduced by `a` when true is in scope in `b` of `a && b`, hiding a field | `pattern-variable-in-a-conjunction` | – | yes |
| a pattern variable introduced by `a` when false is in scope in `b` of `a \|\| b`, hiding a field | `pattern-variable-in-a-disjunction` | – | yes |
| a pattern variable introduced by the condition when true is in scope in the second operand of `c ? x : y`, and not in the third | `pattern-variable-in-a-conditional` | – | yes |
| a type pattern in a `case` label declares a variable of the case's rule, hiding a field | `pattern-variable-in-a-case-label` | 21– | yes |
| a local variable's scope starts at its declaration: a use of the name before it is the field | `field-before-the-local-declaration` | – | yes |
| a variable declared in a `for` header is in scope in the loop only: after it the name is the field again | `for-variable-ends-with-the-loop` | – | yes |
| an exception parameter is in scope in the catch block only: after it the name is the field | `catch-parameter-ends-with-the-block` | – | yes |
| two `for` loops that do not contain each other each declare their own variable of one name, of different types | `sibling-loops-redeclare-a-name` | – | yes |
| a lambda's parameter shadows a field of its name in the lambda's body | `lambda-parameter-hides-a-field` | – | yes |
| a local of an enclosing method may be redeclared inside an anonymous class's method, whose own declaration then shadows it | `local-redeclared-in-a-nested-class` | – | yes |
| `import static p.C.*;` makes every static member of C available by its simple name | `static-import-on-demand` | – | yes |
| a single-static import shadows a static-on-demand import of the same name and signature | `single-static-import-before-on-demand` | – | yes |
| a single-static import of a field shadows a static-on-demand import of a field of its name | `single-static-import-of-a-field-before-on-demand` | – | yes |
| a field of the class shadows a field a static import brings | `own-field-before-static-import` | – | yes |
| a static import names a member the class inherits: the declaration is the superclass's | `static-import-of-an-inherited-member` | – | yes |
| `import static p.C.Node;` brings the static member class Node by its simple name | `static-import-of-a-member-class` | – | yes |
| `import p.Outer.Inner;` binds Inner by its canonical name, and shadows an on-demand import of the name | `single-type-import-of-a-member-class` | – | yes |
| `import p.Outer.*;` brings the member classes of Outer | `type-import-on-demand-of-a-class` | – | yes |
| a type of the package shadows one of java.lang, which is imported on demand | `package-type-before-java-lang` | – | yes |
| a generic class's type parameter hides a class of its name in the class's body, and its bound gives the members | `class-type-parameter-hides-a-class` | – | yes |
| a field and a method of one name are told apart by the context: `n()` is the method, `n.go()` the field's | `field-and-method-of-one-name` | – | yes |
| a simple name that could be a variable or a type is the variable: `Util.go()` is the call on the field `Util` | `variable-obscures-a-type` | – | yes |
| in `Q.Id` where Q names a class, a field Id of the class is chosen before a member class Id | `field-before-member-type-in-a-qualified-name` | – | yes |
| `p.C.F.m()` is the field F of the class C of the package p | `package-qualified-field` | – | yes |
| `Sub.Node` names the member class Node that Sub inherits from Base | `qualified-member-type-inherited` | – | yes |
| `Sub.F` is the static field F that Sub inherits from Base | `static-field-through-a-subclass` | – | yes |
| the extends clause of a nested class is resolved in the class around, whose member type hides a top-level class of its name | `extends-names-a-member-type-of-the-class-around` | – | yes |
| the extends clause of a class does not see the class's own member types: `class Sub extends Item` is the package's Item even when Sub declares a member Item | `extends-does-not-see-the-class-s-own-members` | – | yes |
| a private method of a base is no member of a subclass: an unqualified call finds the method of the class around instead | `private-method-is-not-inherited` | – | yes |
| an inner class's simple name is a field of the class around when it has none of its own | `outer-field` | – | yes |
| a simple name in a `case` label of a switch on an enum is the enum's constant, whatever a field of that name is | `enum-constant-in-a-case-label` | – | yes |
| `@Name` is a use of the annotation interface Name | `annotation-is-a-use-of-its-type` | – | yes |
| the bound of a type parameter (`<T extends Base>`) is a use of Base | `type-parameter-bound` | – | yes |
| the element type of `new T[n]` and a wildcard bound `List<? extends T>` are uses of T | `array-creation-and-wildcard-bound` | – | yes |
| `C::new` is a use of C's constructor | `constructor-reference` | – | yes |
| a local class hides a top-level class of its name for the rest of its block only | `local-class-hides-a-package-class` | – | yes |
| a local declared in one case group of a switch block is in scope in the later groups, and hides the field of its name there | `switch-group-local-scope` | – | yes |
| a pattern variable introduced when true by a while condition is in scope in the body and hides the field of its name there; after the loop the name is the field | `while-pattern-variable-body-only` | 16– | yes |
| in the body of an anonymous class, a field inherited from its supertype hides both the enclosing method's local of that name and the outer class's field | `anonymous-inherited-field-over-local` | – | yes |
| a member class inherited from an implemented interface shadows a member class of the same name of the class around | `inherited-interface-member-class-over-outer` | – | yes |
| the name in a class's `extends` clause is looked up outside the class's body: a member type of the class itself does not hide the package's type | `extends-clause-does-not-see-own-member-types` | – | yes |
| a value typed by a type parameter has the members of the parameter's bound, whether the parameter is the class's or the method's | `type-parameter-bound-gives-members` | – | yes |
| `o.new Inner()` names the member class Inner of the type of `o` | `qualified-inner-class-creation` | – | yes |
| the names in a `permits` clause are type names: a type of the package before one an on-demand import brings | `permits-clause-names-types` | 17– | yes |
| a private method of the superclass is not a member of the subclass: the call is the method of the class around | `private-method-not-inherited` | – | yes |
| a field hides the field of its name in the superclass: the simple name is the own one, `super.f` and a cast to the superclass reach the hidden one | `field-hides-inherited-field` | – | yes |
| a private field of the superclass is not a member of the subclass: the name is the field of the class around | `private-field-not-inherited` | – | yes |
| a field inherited from one interface by two paths is one field: its simple name is no ambiguity | `constant-inherited-by-two-paths` | – | yes |
| a formal parameter hides the field of its name in the body of the method | `parameter-hides-field` | – | yes |
| a static method is chosen by the declared type of the receiver or the class named, never by the object: `Super s; s.greeting()` is Super's | `static-method-hiding-by-declared-type` | – | yes |
| a subclass that overrides one overload still inherits the others: `s.f("x")` is the inherited f(String), `s.f(1)` the overriding f(int) | `override-one-overload-inherit-the-other` | – | yes |
| a concrete method a class inherits from its superclass is the member; it overrides the interface's abstract method of the same signature | `concrete-superclass-method-before-abstract-interface-method` | – | yes |
| an abstract class that does not declare the method inherits the abstract method of its interface: a call on it is the interface's | `abstract-class-inherits-interface-method` | – | yes |
| the result of a call is the declared result of the method found in the receiver's class: an override with a covariant return gives the narrower type | `covariant-return-of-an-override` | – | yes |
| a member class a class declares hides the member class of its name in the superclass | `member-type-hides-inherited-member-type` | – | yes |
| a member class of an implemented interface is a type name in the class, before a type of the package | `interface-member-type-inherited` | – | yes |
| which constructor `new P(…)` calls is chosen by overload resolution, as a method is | `constructor-overload-by-arity` | – | yes |
| `this(…)` calls the constructor of the class that takes its arguments, and a bare name in them is a static field of the class | `alternate-constructor-call-by-arguments` | – | yes |
| a method may be named like its class: `Box()` is the method, `new Box()` the constructor (constructors are never invoked by method invocation expressions) | `method-named-like-its-class` | – | yes |
| an enum constant's arguments are given to the constructor chosen by overload resolution | `enum-constant-argument-picks-constructor` | – | yes |
| the class body of an enum constant is a subclass of the enum: its bare method name is the enum's, before the class around the enum | `enum-constant-body-inherits-the-enum-members` | – | yes |
| a case label of a switch over an enum names the enum's constant, whatever a field of that name the class has | `switch-case-label-is-an-enum-constant` | – | yes |
| a record component is a private field in the record's body and a public accessor outside: both have the component's type | `record-component-field-and-accessor` | – | yes |
| a local variable of the name of a method does not hide the method: `int gcd = gcd(a, b)` calls it | `local-variable-does-not-hide-a-method` | – | yes |
| a static method of an interface is not inherited by an implementing class: a bare call is the method of the class around | `interface-static-method-not-inherited` | – | yes |
| a field an interface declares hides the field of its name in a superinterface: a class implementing the subinterface sees the subinterface's | `interface-field-hides-superinterface-field` | – | yes |
| `I.super.m()` calls the default method of the superinterface I, not another superinterface's | `interface-qualified-super-call` | – | yes |
| of two inherited paths, a default method that overrides another is the one a subinterface inherits: `Bottom.name()` is Left's, not Top's | `overriding-default-method-wins-over-its-overridden` | – | yes |
| the result type of an annotation element and the enum constant of its default value are uses of the enum | `annotation-element-type-and-default` | – | yes |
| `@Marker` names an annotation interface by the type-name rules: a single-type import before a type of the package | `annotation-names-a-type` | – | yes |
| an element value is an expression: `Limits.MAX` is the constant of Limits, a bare `MAX` the field of the class around | `annotation-element-value-names-a-constant` | – | yes |
| a lambda's untyped parameter has the type the function type of its target interface gives | `lambda-parameter-typed-by-function-type` | – | yes |
| an array's members are `length` and `clone`: `rs.length` and `rs.clone()` on an array are no use of a field or method of a project class of that name | `array-members-are-no-project-members` | – | yes |
| a member class a class inherits is named through the subclass: `Sub.Node` is the `Node` Base declares | `inherited-member-type-by-subclass-name` | – | yes |
| a static method a class inherits is called through the subclass name or by its bare name inside the subclass, and is the superclass's method | `inherited-static-method-by-subclass-name` | – | yes |
| `T.id` as a type names a member type of T, an inherited one included, never a top-level type of that name | `qualified-type-is-an-inherited-member-type` | – | yes |
| the members of a type variable are the members of its bound, an additional bound's included | `type-variable-members-are-its-bound-s` | – | yes |
| a class's type parameter hides a member type the class inherits under its name | `class-type-parameter-hides-an-inherited-member-type` | – | yes |
| a member of `Box<? extends Item>` has the wildcard's bound as the type argument (capture conversion) | `wildcard-upper-bound-gives-the-members` | – | yes |
| a member a class inherits from `Base<Item>` has the type of the base's parameter substituted: `T get()` is an Item | `supertype-arguments-bind-an-inherited-member` | – | yes |
| a member of a raw type has the erasure of its type: a type variable becomes its bound | `raw-type-member-is-erased-to-the-bound` | – | yes |
| the members of an intersection type `(A & B) x` are those of A and of B | `intersection-cast-has-the-members-of-each-type` | – | yes |
| `Sub[]` is a subtype of `Base[]`, which is a subtype of `Object`: of the applicable overloads the array of the supertype is the most specific | `array-of-a-subtype-is-an-array-of-the-supertype` | – | yes |
| of two variable arity methods applicable to the call, the one whose element type is the subtype is the most specific | `variable-arity-most-specific-by-element-type` | – | yes |
| the supertype chain of the primitive types is byte, short, int: of `f(short)` and `f(int)` a byte takes the nearer | `byte-widens-to-short-before-int` | – | yes |
| `int >1 char`: a char argument takes `f(int)` before `f(long)` | `char-widens-to-int-before-long` | – | yes |
| the supertypes are the closure of the direct supertypes: a method of an interface two levels up is a member | `superinterface-of-a-superinterface-is-a-supertype` | – | yes |
| a variable has its declared type, not the class of the object it holds: `Base b = new Sub()` searches Base | `variable-is-searched-by-its-declared-type` | – | yes |
| a static method called through an expression is that of the expression's declared type: a static method is not overridden | `static-method-through-a-variable-is-its-declared-type-s` | – | yes |
| an array component is a variable of the array's component type: `xs[0]` of an `Item[]` is an Item | `array-component-is-the-element-type` | – | yes |
| an exception parameter is a variable of the type the catch clause declares | `exception-parameter-is-its-declared-type` | – | yes |
| a lambda parameter written with a type is a variable of that type | `lambda-parameter-is-its-declared-type` | – | yes |
| a lambda parameter written without a type is a variable of the parameter type of the functional interface the lambda is returned as | `lambda-parameter-is-the-function-type-s` | – | yes |
| an `Integer` argument is applicable to `f(Object)` by strict invocation (a widening reference conversion), so `f(int)`, which needs unboxing, is not looked at | `boxed-argument-takes-subtyping-before-unboxing` | – | yes |
| an `int` argument boxes to Integer, which is a subtype of Object: both are applicable by loose invocation and `f(Integer)` is the more specific | `boxing-then-widening-picks-the-most-specific-box` | – | yes |
| an invocation context has no implicit narrowing of a constant: `f(37)` is `f(int)`, never `f(byte)` | `no-implicit-narrowing-of-a-constant-in-a-call` | – | yes |
| `super.m()` searches the direct superclass and what it inherits: a method of the grandparent | `super-method-is-found-up-the-superclasses` | – | yes |
| `I.super.m()` is the default method of the direct superinterface I, not the class's own override | `interface-super-call-is-the-default-method` | – | yes |
| `C.super.m()` in a class inside C is the superclass of C | `qualified-super-call-is-the-enclosing-class-s-superclass` | – | yes |
| the comb rule is by name: a method of the inner class named m hides the outer class's m, even where the outer one fits the arguments better | `enclosing-class-is-not-searched-when-the-inner-class-has-the-name` | – | yes |
| a private method is not inherited: the class around, which has a member of the name, is the one searched | `private-method-of-the-base-is-not-a-member` | – | yes |
| a private method of the superclass is not a candidate: `two(3)` in the subclass is its own `two(long)` | `private-method-is-no-candidate-of-the-subclass` | – | yes |
| a private field is not inherited: the bare name is the field of the class around | `private-field-of-the-base-is-not-a-member` | – | yes |
| a generic method is potentially applicable to a call with explicit type arguments only when their number is its number of type parameters | `explicit-type-arguments-count-selects-the-generic-method` | – | yes |
| a method a single-static-import brings is searched before the on-demand imports, even where one of them fits the arguments better | `single-static-import-hides-the-on-demand-ones-of-its-name` | – | yes |
| the candidates of a name are the class's own methods and the inherited ones together: a subclass's `m(String)` does not hide the base's `m(int)` | `overloads-are-of-the-class-and-what-it-inherits` | – | yes |
| an overridden method is not a candidate beside its overrider: `s.m()` on a Sub is Sub.m | `override-is-the-method-found` | – | yes |
| a method is more specific than another when each of its parameter types is: of three overloads the one more specific in both parameters | `most-specific-needs-every-parameter-no-less-specific` | – | yes |
| in the first phase a variable arity method is a fixed arity method of an array: `m(Object...)` is more specific than `m(Object)` for `m(null)` | `variable-arity-method-is-fixed-arity-in-the-first-phase` | – | yes |
| of override-equivalent methods exactly one is concrete: the superclass's method, not the interface's abstract declaration | `class-method-is-chosen-over-an-abstract-interface-method` | – | yes |
| of two default methods of one signature the one of the subinterface overrides: `c.name()` is J.name | `default-method-of-the-subinterface-overrides` | – | yes |
| a private method is not overridden: a call of it in the base is the base's, whatever a subclass declares under the name | `private-method-is-not-overridden` | – | yes |
| a field a local class inherits is a name of its body before the local variable of the method around | `member-of-a-local-class-hides-the-enclosing-local` | – | yes |
| a constructor is chosen among the class's constructors by the arguments, as a method is | `constructor-overloads-by-argument-type` | – | yes |
| a static method of an interface is not a member of the class implementing it, so the comb rule passes on to the enclosing class | `interface-static-not-inherited` | 8– | yes |
| of a superclass's concrete method and an interface's default method with one signature, the call is the superclass's | `class-method-before-interface-default` | 8– | yes |
| `new Object() { void hi() {} }.hi()` calls the anonymous class's own method, not another class's hi | `call-on-anonymous-class-creation` | – | yes |
| an int argument to f(Number) and f(Object) takes the more specific f(Number) (boxing then widening reference) | `boxing-then-widening-reference` | – | yes |
| an Integer argument to g(long) and g(double) takes g(long) (unboxing then the nearer widening) | `unboxing-then-widening-primitive` | – | yes |
| `this` passed as an argument has the type of the class around it, which picks the overload | `this-is-a-value-of-the-class-around` | – | yes |
| `(x).m()` is the method of the type of x: a parenthesized expression has the type of what it holds | `parenthesized-receiver` | – | yes |
| an anonymous class's bare method name is a member it inherits from the class it instantiates, before the method of the class around | `anonymous-class-inherited-method-before-enclosing` | – | yes |
| of the constructors of a class one arity, `new C(x)` calls the one the argument's type fits | `constructor-overload-by-argument-type` | – | yes |
| in `outer.new Inner()` the class is the member named Inner of the type of `outer`, not a class of that name elsewhere in the package | `qualified-instance-creation-names-a-member-of-the-outer-type` | – | yes |
| the element type of `new Item[n]` is a use of Item | `array-creation-element-type` | – | yes |
| `xs[i].m()` is a member of the element type of `xs`, an array of Item | `array-access-gives-the-element-type` | – | yes |
| `s.x` is the field x of the declared type of `s`, though a subclass of that type declares a field x of its own | `field-access-uses-the-static-type` | – | yes |
| `super.x` is the field x of the superclass, though the class declares a field x that hides it | `super-field-is-the-superclass-field-the-class-hides` | – | yes |
| `this.x = x` writes the field x, the bare `x` is the parameter that hides it | `this-selects-the-field-over-the-parameter` | – | yes |
| `super::m` is the method m of the superclass, the class's own override of it is not meant | `method-reference-super` | – | yes |
| `holder::m` is the method m of the declared type of the variable `holder` | `method-reference-on-a-variable` | – | yes |
| `count++` on a field reads and writes that field | `increment-writes-and-reads-the-field` | – | yes |
| `(A & B) x` is a use of each of the types it lists | `intersection-cast-names-both-types` | – | yes |
| `(c ? a : b).m()` is a member of the common type of both branches | `conditional-of-one-type-gives-its-members` | – | yes |
| `holder.value = 1` writes the field value of the declared type of `holder` | `assignment-to-a-field-of-a-variable` | – | yes |
| `total += n` writes the field `total` of the class (an inherited one too) and not an outer class's field of that name | `compound-assignment-writes-a-field-of-the-class` | – | yes |
| a lambda parameter written with a type is a variable of that type in the body | `lambda-declared-parameter-type` | – | yes |
| the body of a lambda has the names of the surrounding context: a bare call is the method of the class around, not a method of the functional interface the lambda implements | `lambda-body-does-not-see-the-functional-interface` | – | yes |
| `t.m()` on a variable typed by a type parameter is a member of the parameter's bound | `type-variable-member-is-the-bound-s` | – | yes |
| a static method called through an expression is the static method of the expression's declared type | `static-method-through-an-instance` | – | yes |
| in `!(o instanceof Item i) ? 0 : i.size()` the binding i is in scope in the false branch and hides a field i | `pattern-binding-in-the-false-branch-of-a-conditional` | 16– | yes |
| a name followed by `(` is looked up among methods and a name used as a value among variables: a field and a method of one name are each their own | `a-name-written-as-a-call-is-a-method-whatever-field-it-shares` | – | yes |
| Type.member where Type inherits a static member is the superclass's member | `static-member-through-subclass-name` | – | yes |
| a.b.c = v writes c of the type of a.b and reads b of the type of a | `chained-field-assignment-writes-the-last` | – | yes |
| this.ping() inside a lambda is U.ping | `this-in-a-lambda-is-the-enclosing-instance` | – | yes |
| size in the anonymous subclass's method is Base.size, not the enclosing method's local size | `anonymous-class-inherited-field-hides-a-local` | – | yes |
| Greeter.super::hi names Greeter.hi, though U overrides hi | `interface-super-method-reference` | – | yes |
| i.size() in a case with pattern Item i is Item.size and i is the binding, not field U.i | `switch-pattern-binding-hides-a-field` | 21– | yes |
| item.size() after `instanceof Box(Item item)` is the binding's method, not the field U.item | `record-pattern-binding-hides-a-field` | 21– | yes |
| `for (var x : xs)` has the element type of xs: the component type of an array, X of an Iterable<X> | `for-each-var` | – | yes |
| `try (var r = open())` declares r with the type of its initializer | `try-resource-var` | – | yes |
| `var r = make();` has the declared result type of the method called | `var-method-result` | – | yes |
| `var xs = new ArrayList<Repo>();` has type ArrayList<Repo>: its get gives a Repo | `var-generic-initializer` | – | yes |
| `Repo r[]` and `Repo[] a` are arrays of Repo: an element of one is a Repo | `declarator-brackets` | – | yes |
| each declarator of `Repo a = x, b = y;` declares a variable of the type Repo | `multiple-declarators` | – | yes |
| a local variable's scope starts at its declaration: before it, the name is the field's | `local-scope-starts-at-declaration` | – | yes |
| a local declared in an inner block is out of scope after the block: the name is the field's again | `block-ends-scope` | – | yes |
| a variable declared in the for header is a name of the loop only: after it, the field's | `for-init-scope` | – | yes |
| an enhanced for variable is a name of the loop body only: after it, the field's | `for-each-scope` | – | yes |
| a local declared in one switch labeled statement group is a name in the groups after it | `switch-group-scope` | – | yes |
| a local declared in a switch group hides the field of its name in the later groups | `switch-group-scope-hides-field` | – | yes |
| an exception parameter hides the field of its name in the catch block only | `catch-parameter-scope` | – | yes |
| the exception parameter of a multi-catch has the lub of the alternatives: a member of the common superclass | `multi-catch-members` | – | yes |
| a resource variable is a name of the try block only: in a catch block the name is the field's | `try-resource-scope` | – | yes |
| `try (res)` names an existing variable: a use (read) of that field | `try-resource-existing-variable` | – | yes |
| a `case` constant that is the name of an enum constant is a constant of the selector's enum, whatever a field of that name the class has | `switch-enum-constant-label` | – | yes |
| a switch case pattern declares a variable of its type for the rule's body and guard | `switch-pattern-variable` | 21– | yes |
| in `o instanceof Holder(var r)` r has the type of the record component | `record-pattern-nested-var` | 21– | yes |
| the type of a record pattern is a use of that record: the one the name means in scope | `record-pattern-type-use` | 21– | yes |
| a pattern variable is in scope only where the match succeeded: in the branch of a failed match the name is the field's | `pattern-variable-scope-negation` | – | yes |
| a name written before a local class's declaration is the outer meaning, after it the local class | `local-before-declaration` | – | yes |
| a local record is a name of the rest of its block and hides a class of its name | `local-record` | 16– | yes |
| a local interface is a name of the rest of its block and hides a type of its name | `local-interface` | 16– | yes |
| the iterated expression of an enhanced for is not in the loop variable's scope: the name is the field's there | `java-enhanced-for-expression-outside-variable` | – | yes |
| a for-init variable is the name in the loop's condition and update, hiding the field of its name | `java-for-init-variable-in-condition-and-update` | – | yes |
| a local of a switch rule's block is not visible in the other rules: the name there is the field | `java-switch-rule-block-local-not-shared` | 14– | yes |
| after `if (!(o instanceof T v)) return;` the name v is the pattern variable for the rest of the block | `java-pattern-variable-after-negated-if` | 16– | yes |
| a later resource's initializer sees the earlier resource variable, hiding a field of its name | `java-resource-seen-by-later-resource` | – | yes |

### kotlin (370 of 370)

Kotlin Language Specification, 'Scopes and identifiers', 'Overload resolution' (receivers).

Found by: the specification 32, a compiler 11, comparison 0, the grammar 1, the language's own tools 13, a sweep of them 313. With the place it was read in the language's own tools: 330.

| Rule | Case | Versions | Engine |
|---|---|---|---|
| a top-level function of the same package needs no import | `same-package` | all | yes |
| an import binds a top-level function of another package | `import` | all | yes |
| `import a.b as c` binds c | `import-alias` | all | yes |
| a method call on a typed value is the type's member | `member` | all | yes |
| an extension function is called like a member of its receiver type | `extension` | all | yes |
| a member wins over an extension of the same name | `member-wins` | all | yes |
| `C.make()` is a member of C's companion object | `companion` | all | yes |
| an `object` declaration's members are called through its name | `object` | all | yes |
| a `val` of the primary constructor is a typed property | `constructor-property` | all | yes |
| inside `x.apply { … }` an unqualified name is x's member | `receiver-lambda` | all | yes |
| `it` in a lambda given to a collection's method is an element | `it` | all | yes |
| an unqualified name in a class is also searched in its supertypes | `inherited` | all | yes |
| a `val` assigned a construction has that type | `local-typed-by-value` | all | yes |
| `Page<Item>`'s `val head: T` is an Item | `generic-argument` | all | yes |
| `r?.m()` is r's m | `safe-call` | all | yes |
| inside `with(x) { … }` an unqualified name is x's member | `with` | all | yes |
| `x.let { it.m() }`: `it` is x | `let` | all | yes |
| a top-level `val` assigned a construction has that type | `top-level-property` | all | yes |
| a `lateinit var`'s declared type gives its members | `lateinit` | all | yes |
| a `for` variable over `List<T>` is a T | `for-loop` | all | yes |
| `x as T` is a T | `cast` | all | yes |
| a function's declared result gives the members of what it returns | `return-type` | all | yes |
| a typealias names the type it is written for | `typealias` | all | yes |
| `x.apply { … }` and `x.also { … }` give x back | `apply-also` | all | yes |
| `C(…)` calls C's constructor | `constructor` | all | yes |
| `super.m()` is the supertype's m | `super` | all | yes |
| a method an interface defines is inherited | `interface-default` | all | yes |
| a call through an interface type is the interface's member | `interface-typed` | all | yes |
| `::f` is a use of f | `function-reference` | all | yes |
| a name written alone as an argument is a property or a variable, never a function (a function value is `::f`) | `name-argument-is-a-property` | – | yes |
| a nested class is named through the class around it | `nested-class` | all | yes |
| an enum entry has the enum's members | `enum-entry` | all | yes |
| a call names the function beside a parameter of its name that cannot be called | `function-beside-parameter` | all | yes |
| the type a property is declared with is a use of it | `property-type` | all | yes |
| `x is T` and `x as T` are uses of T | `is-and-as` | all | yes |
| `is T ->` in a `when` is a use of T, written through its outer type too | `when-is` | all | yes |
| the type a `catch` names is a use of it | `catch-type` | all | yes |
| an object named as a value is a use of it | `object-as-value` | all | yes |
| the type a typealias names is a use of it | `typealias-body` | all | yes |
| a constructor parameter written `val` is a property of the class | `constructor-property-read` | all | yes |
| the name of an argument given by name reads no property of that name | `named-argument-label` | all | yes |
| a local function comes before a member of the implicit receiver | `local-function-before-member` | – | yes |
| a member of the implicit receiver comes before a top-level function | `member-before-top-level` | – | yes |
| a top-level function imported by name comes before one of the same package | `explicit-import-before-package` | – | yes |
| a top-level function of the same package comes before a star-imported one | `package-before-star-import` | – | yes |
| an extension declared in the function comes before a top-level one | `local-extension-first` | – | yes |
| an extension imported by name comes before one of the same package | `imported-extension-before-package` | – | yes |
| `super<A>.f()` is A's member | `super-of-a-named-supertype` | – | yes |
| `a + b` calls the `operator fun plus` of a's type | `operator-call` | – | yes |
| `a[i]` calls the `operator fun get` of a's type | `index-operator` | – | yes |
| `a foo b` calls the `infix fun foo` of a's type | `infix-call` | – | yes |
| of two applicable overloads, the one with the more specific parameter type | `most-specific-type` | – | yes |
| a candidate that needs no `vararg` expansion is more specific | `non-vararg-before-vararg` | – | yes |
| a property of a function type called is the property, not a function of its name | `property-invoke` | – | yes |
| an extension called in the middle of a chain gives its declared result, which the next call is made on: `c.argument().optional()` | `extension-result-in-a-chain` | – | yes |
| an extension whose result is written as a type alias gives the aliased type to the next call | `extension-result-through-typealias` | – | yes |
| a class member declared after the use still hides a top-level property of the same name | `member-declared-later-in-class` | – | yes |
| a local val declared after a use does not bind that use: the use is the top-level property | `local-declared-later-is-not-seen` | – | yes |
| in `val base = base + 1` the initializer names the top-level base, not the local being declared | `local-initializer-sees-outer` | – | yes |
| an inner class's bare call is the outer class's method, ahead of a top-level function of the name | `inner-class-sees-outer-instance` | – | yes |
| a nested class's and a companion's bare call of a name the outer class has as an instance method is the top-level function | `nested-class-skips-outer-instance` | – | yes |
| a nested class's bare call is the outer class's companion function, ahead of a top-level function | `nested-class-sees-outer-companion` | – | yes |
| a bare call in a subclass is the superclass's companion function, ahead of a top-level function | `superclass-companion-in-scope` | – | yes |
| a plain constructor parameter is seen by property initializers, a method's same name is the top-level property | `constructor-parameter-in-initializer-only` | – | yes |
| a parameter named like a member property is the parameter inside the function | `parameter-hides-property` | – | yes |
| `other.helper()` is the function of package other, not the same-package helper | `qualified-package-path` | – | yes |
| `this@Outer.name()` inside an inner class is Outer's name, not the inner class's own | `this-label-outer-receiver` | – | yes |
| `class Wrap(g: Greeter) : Greeter by g` delegates to the parameter, not to the top-level g | `delegation-expression-sees-constructor-parameter` | – | yes |
| `class Wrap : Greeter by g { val g = ... }` delegates to the top-level g, not the member | `delegation-expression-skips-members` | – | yes |
| `Item()` after a local `class Item` is the local class, not the top-level one | `local-class-before-top-level` | – | yes |
| a captured local's type decides the call inside the local class | `local-class-captures` | – | yes |
| a call written before a local function of the same name is the top-level function; the local one binds only after | `local-function-declared-later` | – | yes |
| each name of a destructuring declaration is a call of the operator componentN of the value's type | `destructuring-component` | – | yes |
| a subclass's bare call of a name the superclass only has private is the top-level function | `private-member-not-inherited` | – | yes |
| each file's call of its own private top-level function, not the other file's of the same name | `private-top-level-per-file` | – | yes |
| in a nested class `Item` is the top-level class despite the parent's type parameter Item; in an inner class it is the type parameter | `nested-type-parameter-not-in-scope` | – | yes |
| a delegated property's reads call the getValue of the delegate expression's type | `kotlin-local-delegated-property-getvalue` | – | yes |
| a default value sees the parameters of its function before a top-level property | `kotlin-default-value-sees-parameter` | – | yes |
| the setter parameter hides a top-level property of its name | `kotlin-setter-parameter-hides-top-level` | – | yes |
| this@f is the extension receiver, ahead of the innermost lambda receiver | `kotlin-this-at-extension-name` | – | yes |
| this@label names the receiver of the lambda that carries the label | `kotlin-this-at-lambda-label` | – | yes |
| super@Outer in an inner class is Outer's supertype | `kotlin-super-at-outer-label` | – | yes |
| an inner class's own member comes before the parent classifier's member | `kotlin-inner-member-before-outer-member` | – | yes |
| a type parameter named like a top-level class is the parameter, whose bound gives the members | `kotlin-type-parameter-hides-class` | – | yes |
| a local function sees its own name inside its body | `kotlin-local-function-recursion` | – | yes |
| a file is in the package its header names, not the package of its folder | `kotlin-package-by-header-not-directory` | – | yes |
| files with no package header share the root package | `kotlin-root-package` | – | yes |
| a subpackage does not see the names of the package above it | `kotlin-subpackage-does-not-see-parent` | – | yes |
| an import binds a class of another package, for a type written in the file | `kotlin-import-class` | – | yes |
| a class imported by name comes before a class of the same package | `kotlin-explicit-import-class-before-package` | – | yes |
| a class of the same package comes before a star-imported one | `kotlin-package-class-before-star-import` | – | yes |
| a function imported by name comes before a star-imported one | `kotlin-explicit-import-before-star-import` | – | yes |
| `import lib.*` binds the top-level functions of lib | `kotlin-star-import` | – | yes |
| `import lib.Color.*` binds the enum's entries, which carry its members | `kotlin-star-import-enum-entries` | – | yes |
| `import lib.Outer.*` binds Outer's nested class Inner | `kotlin-star-import-nested-classes` | – | yes |
| `import lib.Repo as R`: `R()` constructs lib.Repo, not a class named R elsewhere | `kotlin-import-alias-class` | – | yes |
| the original name of a renamed entity is gone: `helper()` is the star-imported one when app.helper is imported as h | `kotlin-import-alias-hides-original` | – | yes |
| `app.helper()` names app's helper although it is imported as h and lib.* is imported | `kotlin-qualified-access-ignores-alias` | – | yes |
| an object's member imported by name is called bare | `kotlin-import-object-member` | – | yes |
| a companion object's member imported by name is called bare | `kotlin-import-companion-member` | – | yes |
| `import lib.Outer.Inner` binds the nested class before the package's own Inner | `kotlin-import-nested-class` | – | yes |
| an imported top-level `val` is read before the package's own of that name | `kotlin-import-top-level-property` | – | yes |
| each file has its own imports | `kotlin-imports-are-per-file` | – | yes |
| a top-level private function of another file of the package is no candidate, but is one in its own file | `kotlin-private-top-level` | – | yes |
| a package name renamed by an `as` import is excluded from the package scope, even when used for a type | `kotlin-import-alias-excludes-package-name` | – | yes |
| in `lib.helper()` an `object lib` in scope is the qualifier, not the package lib | `kotlin-qualifier-class-before-package` | – | yes |
| `lib.helper()` is lib's helper with no import | `kotlin-qualified-call-no-import` | – | yes |
| `lib.Outer.Inner()` is lib's nested class, not an Inner of the package | `kotlin-qualified-nested-through-package` | – | yes |
| `lib.Repo.make()` is lib's Repo companion member, not the package's own Repo | `kotlin-qualified-class-call` | – | yes |
| `r: lib.Repo` is lib's class, not the package's own Repo | `kotlin-qualified-type-name` | – | yes |
| a member of the class around a call comes before a top-level function imported by name | `member-before-explicit-import` | – | yes |
| an enum entry imported by name comes before a same-named property of the file's package | `import-enum-entry-before-package-property` | – | yes |
| An import by name brings an extension function; the call on a receiver binds it, not another package's extension of the same name. | `kotlin-import-extension-by-name` | – | yes |
| a companion's members are reached through the class, through `C.CO` and through `C.Companion` | `named-companion` | – | yes |
| inside a class, a nested class's bare name means the nested class, not a top-level class of that name | `nested-class-shadows-top-level` | – | yes |
| a nested class's supertype written by a bare name is the sibling nested class, not a top-level class of that name | `supertype-sees-nested` | – | yes |
| `constructor() : super(1)` calls the superclass's constructor, not a top-level function named like it | `secondary-constructor-super` | – | yes |
| an unqualified call in an inner class is the outer class's member, before a top-level function | `inner-sees-outer-member` | – | yes |
| a nested class's unqualified call finds the outer class's companion member before a top-level function | `nested-sees-outer-companion` | – | yes |
| a class that inherits an interface `by` a value has the interface's members | `inheritance-delegation-member` | – | yes |
| `I by pick()` calls the top-level `pick`, not the class's own member `pick` | `delegation-expression-scope` | – | yes |
| a call in an `init` block is the class's member, before a top-level function | `init-block-sees-members` | – | yes |
| a constructor parameter without `val` is seen by property initializers, not by methods (where the top-level `repo` is meant) | `plain-constructor-parameter-scope` | – | yes |
| `Motor.make()` through an alias is the aliased class's companion member, not a top-level function | `typealias-companion` | – | yes |
| a parameterized alias passes its type argument on to the aliased generic type | `typealias-generic` | – | yes |
| `fun <Item : Repo> f(i: Item)`: `Item` is the type parameter, so `i.find()` is Repo's | `type-parameter-shadows-class` | – | yes |
| a value of a type parameter bounded by two types in a `where` clause has both types' members | `where-bounds` | – | yes |
| `write(b = 1)` is the overload with a parameter `b` | `named-arguments-pick-overload` | – | yes |
| `write("x")` is the overload with no parameter to default, not the one with a default | `non-default-before-default` | – | yes |
| the elements of a vararg parameter have the declared element type | `vararg-is-an-array` | – | yes |
| in `fun Repo.run()` declared in Svc, a bare `find()` is Repo's, not Svc's | `extension-receiver-before-dispatch` | – | yes |
| a bare call in `fun Repo.twice()` is Repo's member, not a top-level function | `extension-implicit-receiver` | – | yes |
| `a then b` calls the infix extension written for a's type | `infix-extension` | – | yes |
| a property with no written type has the type its getter returns | `getter-gives-the-type` | – | yes |
| an assignment through a typed value writes that type's property, not another class's property of the name | `property-assignment` | – | yes |
| in `set(repo)` the name `repo` is the setter's parameter, not the class's property `repo` | `setter-parameter-hides-member` | – | yes |
| `field` in a getter or setter is the backing field, not a top-level property named `field` | `backing-field` | – | yes |
| `val repo by Provider()` is typed by `Provider.getValue`'s result | `delegated-property-type` | – | yes |
| `var count by Provider()` uses Provider's getValue and setValue | `delegated-property-accessors` | – | yes |
| `r.label` reads the extension property written for r's type | `extension-property` | – | yes |
| `r.label` is the member property when an extension property has the same name | `member-property-wins-over-extension` | – | yes |
| `Repo.MAX` reads the companion's constant, not the top-level `MAX` | `companion-constant` | – | yes |
| a default value naming an earlier parameter does not read the top-level property of that name | `default-value-is-an-earlier-parameter` | – | yes |
| a call in a method's default value is the class's member, before a top-level function | `default-value-call-is-a-member` | – | yes |
| a primary constructor's default value calls the top-level function, not a member of the class being built | `constructor-default-is-outside-the-instance` | – | yes |
| an enum entry with arguments is a construction of the enum, not a call of a top-level function of its name | `enum-entry-calls-the-constructor` | – | yes |
| a bare call in an enum entry's body is a member of the enum class, before a top-level function | `enum-entry-body-sees-the-enum-member` | – | yes |
| a member the companion object inherits is called through the class's name | `companion-inherited-member-through-class-name` | – | yes |
| `Alias(args)` constructs the aliased class | `typealias-constructor-call` | – | yes |
| a class that extends a type alias inherits from the aliased class | `typealias-as-supertype` | – | yes |
| a bare call in an inner class is its own member before the outer class's and a top-level one | `inner-member-before-outer-member` | – | yes |
| inside an extension property's getter a bare call is the receiver's member, before a top-level function | `extension-property-getter-implicit-receiver` | – | yes |
| a bare call in a supertype constructor's arguments is a top-level function, never the class's own member | `supertype-argument-sees-no-member` | – | yes |
| a member the class overrides is called as the class's own, not as the delegated interface's | `delegation-overridden-member` | – | yes |
| a supertype named in a class header is the imported one, not a namesake of another package | `kotlin-supertype-by-import` | – | yes |
| a member of an interface is a member of the interfaces derived from it | `kotlin-inherited-through-interface-chain` | – | yes |
| a call of an abstract member from a subclass that implements it is the implementation | `kotlin-abstract-member-implemented` | – | yes |
| a same-named member with another signature does not hide the base's: the call chooses by its arguments | `kotlin-different-signature-is-no-override` | – | yes |
| overriding one overload leaves the base's other overload inherited | `kotlin-override-keeps-other-overload` | – | yes |
| a private member of the superclass is not inherited: the name in the subclass means the top-level function | `kotlin-private-member-not-inherited` | – | yes |
| a base member the derived class does not override is still the base's, reached through the derived type | `kotlin-inherited-member-not-overridden` | – | yes |
| the superclass's member, not the superinterface's abstract one, is what the subclass inherits | `kotlin-class-member-over-interface-abstract` | – | yes |
| an unqualified call in a subclass that overrides m is the override | `kotlin-override-wins-over-base` | – | yes |
| d.m() with d: D is D's override | `kotlin-override-through-derived-type` | – | yes |
| d.size of an overriding property is D.size | `kotlin-overridden-property` | – | yes |
| unqualified super.f() among two supertypes is the one with a concrete f | `kotlin-super-of-class-over-abstract-interface` | – | yes |
| a member inherited from Holder<Item> has type Item | `kotlin-generic-supertype-argument` | – | yes |
| outside class Box<T>, the name T is the top-level class T | `kotlin-type-parameter-only-in-its-declaration` | – | yes |
| inside Box<Item : Other> the type Item is the parameter, bounded by Other | `kotlin-class-type-parameter-bound` | – | yes |
| a value of type T with two bounds has both bounds' members | `kotlin-bounds-in-where-clause` | – | yes |
| for <T : Item, U : T> a U value has Item's members | `kotlin-bound-is-another-type-parameter` | – | yes |
| in fun <T : Item> run(t: T), t.size() is Item's, not the class T's | `kotlin-function-type-parameter-bound` | – | yes |
| Helper() in a subclass is the nested Base.Helper, not the top-level Helper | `kotlin-inherited-nested-class` | – | yes |
| A class's implicit superclass kotlin.Any gives it hashCode(); an unqualified hashCode() in the class is that member, not the project's top-level hashCode. | `kotlin-implicit-any-member-beats-top-level` | – | yes |
| A primary-constructor `override val size` replaces Base.size for a value typed by the derived class. | `kotlin-override-constructor-property` | – | yes |
| A property and a function of one name are different kinds: the call means the inherited function and the plain name the property, never the top-level function. | `kotlin-property-and-function-of-one-name-dont-match` | – | yes |
| a name called in an inner class is its own member before the outer class's | `inner-receiver-first` | – | yes |
| an inner class calls the outer class's member before a top-level function of the name | `outer-receiver-before-top-level` | – | yes |
| a bare call in an extension function is a member of its receiver type before a top-level function | `extension-receiver-is-this` | – | yes |
| in nested with blocks a bare call is the innermost receiver's member | `nested-with-innermost` | – | yes |
| a member of the class is called before a companion member of the same name | `this-before-companion` | – | yes |
| a companion member of the class is called before the superclass's companion member | `companion-before-superclass-companion` | – | yes |
| this@Outer.f() is the outer class's f, not the inner class's | `labeled-this` | – | yes |
| y.foo() inside with(x) is the member extension of x's class, not another class's | `member-extension-through-with` | – | yes |
| util.f() is package util's f, not the caller's package f | `qualified-package-call` | – | yes |
| a member taking Any is called before a top-level function taking String | `scope-before-specificity` | – | yes |
| a member that does not accept the arguments is passed over for the top-level function | `inapplicable-member-falls-through` | – | yes |
| Cfg("abc") is the factory function and Cfg(1) the constructor | `factory-function-named-as-class` | – | yes |
| import box.Crate as Cr makes Cr(1) the constructor, ahead of a same-package function Cr | `import-alias-constructor` | – | yes |
| Maker(1) of an object is Maker's operator invoke | `object-invoke` | – | yes |
| Shape(3) of an interface is its companion's operator invoke, not a constructor | `companion-invoke` | – | yes |
| g(1) on a typed value is its class's invoke | `invoke-on-value` | – | yes |
| this() in a class with operator invoke calls it | `this-invoke` | – | yes |
| b.f() on a member property of function type is the property, not an extension function f | `member-property-invoke-before-extension` | – | yes |
| h() with a member function h and a constructor property h of function type is the function | `member-function-before-property-invoke` | – | yes |
| handler() with a top-level function and a top-level function-typed val of that name is the function | `function-before-property-invoke` | – | yes |
| y.foo() in a class that declares a member extension foo is that, not the package's extension foo | `member-extension-before-package-extension` | – | yes |
| r.size() is the package's extension, not the star-imported one | `package-extension-before-star-extension` | – | yes |
| xs.sum() with a package extension of the name is the project's, not the library's | `package-extension-before-default-import` | – | yes |
| d.name() on a Dog is the extension of Dog, not of Animal | `most-specific-extension-receiver` | – | yes |
| Maker.build() on the type is the companion's extension, not an extension of Maker's instances | `companion-extension` | – | yes |
| super.f() with an abstract f in an interface and a concrete f in the class is the concrete one | `abstract-not-super-candidate` | – | yes |
| j.double() with a local val of extension function type is that val, not the package extension function | `local-extension-lambda-property` | – | yes |
| a.f() where the parameter a shadows an object a is the parameter's type's f | `local-value-before-object` | – | yes |
| r upTo 10 is the infix extension when the member upTo is not infix | `infix-filter-before-member` | – | yes |
| a + b is the operator extension when the member plus is not an operator | `operator-filter-before-member` | – | yes |
| 1 in b calls contains of b's type | `contains-operator` | – | yes |
| a < b calls compareTo of a's type | `compare-operator` | – | yes |
| a += 1 calls plusAssign of a's type | `plus-assign-operator` | – | yes |
| for (x in b) calls iterator of b's type | `for-loop-iterator` | – | yes |
| val x by Slot() calls Slot.getValue | `delegated-property` | – | yes |
| make()(1) calls make, then the invoke of what it returns | `invoke-on-call-result` | – | yes |
| f() in a nested block is the inner block's local function | `inner-local-function-first` | – | yes |
| f() in a local class's method is the enclosing function's local f before the class's own member f | `local-function-before-local-class-member` | – | yes |
| f() with a local val f of function type is the local, not the method f | `local-lambda-before-member` | – | yes |
| f() in a method with an extension Job.f is the extension, not the top-level f | `extension-on-implicit-receiver-before-top-level` | – | yes |
| Crate() with an imported class Crate and a package function Crate is the constructor | `imported-class-before-package-function` | – | yes |
| w(b = 1) skips the member w(a) for the top-level w(b) | `named-argument-filters-scope` | – | yes |
| l.w(1) { 2 } is the overload with a function as last parameter | `trailing-lambda-picks-overload` | – | yes |
| b.get<Int>("x") is the generic get, not the more specific non-generic one | `type-arguments-pick-generic` | – | yes |
| constructor() : super("abc") calls Base's secondary constructor | `delegating-constructor` | – | yes |
| Box(1) inside Outer is the nested class's constructor, not the top-level class's | `nested-class-before-top-level-constructor` | – | yes |
| Box(1) after a local class Box is the local class's constructor | `local-class-constructor` | – | yes |
| o.In(1) is the inner class of o's type, not a top-level class In | `inner-constructor-through-receiver` | – | yes |
| a call Outer.Box(1) with a type as its explicit receiver is the constructor of the nested class Box, not a top-level function Box | `kotlin-qualified-nested-constructor` | – | yes |
| a for loop calls hasNext() and next() of the iterator's type | `kotlin-for-loop-has-next-and-next` | – | yes |
| assigning a delegated var calls setValue of its delegate | `kotlin-delegated-var-set-value` | – | yes |
| val (x, y) = p calls p's operator component1 and component2 | `kotlin-destructuring-component-n` | – | yes |
| super.g() with two supertypes is the one that declares g | `kotlin-super-picks-the-one-supertype-with-the-member` | – | yes |
| only the overload whose parameters the arguments fill is applicable | `overload-by-argument-count` | – | yes |
| only the overload whose parameter type the argument fits is applicable | `overload-by-argument-type` | – | yes |
| a candidate whose type parameter's bound the argument does not satisfy is not applicable | `type-parameter-bound-filters-candidates` | – | yes |
| a trailing lambda is the last parameter, so a candidate whose last parameter is not a function is not applicable | `trailing-lambda-is-the-last-parameter` | – | yes |
| the candidate that could forward its arguments to the other, and not conversely, is the more specific | `most-specific-forwards-all-parameters` | – | yes |
| an integer literal given to overloads on built-in integer types picks Int | `integer-literal-prefers-int` | – | yes |
| a floating literal given to overloads on Float and Double picks Double | `floating-literal-prefers-double` | – | yes |
| of two extensions the one whose receiver type is the more specific wins | `extension-receiver-specificity` | – | yes |
| of two equally applicable candidates, the one with no type parameters wins | `non-generic-before-generic` | – | yes |
| of equally specific candidates, the one that uses fewer default values wins | `fewer-defaults-used-wins` | – | yes |
| a method and the method it overrides are one candidate: the overrider | `overrider-before-overridden` | – | yes |
| a property named without a receiver is the extension property of an implicit receiver before a top-level property | `extension-property-of-implicit-receiver` | – | yes |
| `x = v` names the property a read of `x` names: the member before a top-level property | `assignment-resolves-like-read` | – | yes |
| `::f` names the overload that fits the type it is expected to have | `callable-reference-expected-type` | – | yes |
| `T::f` is a member of T before a member of T's companion object | `callable-reference-member-before-companion` | – | yes |
| `r::f` is a use of the member f of r's type | `bound-callable-reference` | – | yes |
| `::f` given as an argument names the overload that fits the parameter's function type | `callable-reference-argument-type` | – | yes |
| an argument given by name is applicable only to a candidate with a parameter of that name | `overload-by-argument-name` | – | yes |
| `a[i] = v` is a call of the `set` operator of a's type | `index-assignment-is-set` | – | yes |
| an extension whose receiver type does not fit the call's receiver is no candidate | `extension-receiver-applicability` | – | yes |
| a lambda with one declared parameter picks the overload taking a one-parameter function type | `lambda-arity-selects-overload` | – | yes |
| a member property wins over an extension property of the same name | `property-member-before-extension` | – | yes |
| `::foo` with an expected function type names the function, not the same-named property that does not fit | `callable-reference-applicability-before-sets` | – | yes |
| `::helper` names the local function before the top-level one | `callable-reference-local-before-top-level` | – | yes |
| `Repo::count` is the member property of Repo, not the top-level `count` | `property-reference-member` | – | yes |
| an integer literal given to Byte and Short overloads picks Short | `integer-literal-prefers-short-over-byte` | – | yes |
| an integer literal given to Int and UInt overloads picks Int | `integer-literal-prefers-signed-over-unsigned` | – | yes |
| `d.draw(Circle())` picks the base's `draw(Circle)` over the subclass's `draw(Shape)` | `inherited-overload-competes` | – | yes |
| `Repo("abc")` calls the String constructor, not the Int one | `constructor-overload-by-argument-type` | – | yes |
| `in h ->` in a `when (n)` calls h's `contains`, not n's | `when-in-contains` | – | yes |
| `when (val r = make())` declares r for the when only; after it r is the top-level r | `when-subject-property-scope` | – | yes |
| a call on a `when` whose branches are Left() and Right() is the common supertype Shape's member | `when-expression-type` | – | yes |
| in `if (x is Repo) x.find()` and after `if (x !is Other) return`, x is that type | `smart-cast-after-is` | – | yes |
| `(r ?: make()).find()` and `val x = r ?: return 0; x.find()` are Repo's find | `elvis-type` | – | yes |
| `p..a` calls Pos.rangeTo and `p..<a` Pos.rangeUntil, not the right operand's | `range-operators` | – | yes |
| `v - s`, `v * s`, `v / s`, `v % s` call Vec's minus/times/div/rem, not Scale's | `arithmetic-operators` | – | yes |
| `(x as? Repo)?.find()` is Repo's find | `checked-cast` | – | yes |
| `m < f`, `m > f`, `m >= f` all call Meters.compareTo | `comparison-operators` | – | yes |
| `++level` calls Level.inc and writes level, `--level` calls Level.dec | `prefix-increment-operators` | – | yes |
| `-f` calls Flag.unaryMinus, not Flag.not or another type's | `unary-minus-operator` | – | yes |
| `!f` calls Flag.not, not Flag.unaryMinus or another type's | `logical-not-operator` | – | yes |
| `level++` calls Level.inc and writes level, `level--` calls Level.dec | `postfix-increment-operators` | – | yes |
| `r!!.find()` is Repo's find | `not-null-assertion` | – | yes |
| `(try { Repo() } catch (e: Exception) { Repo() }).find()` is Repo's find | `try-expression-value` | – | yes |
| `catch (e: Fault) { e.describe() }` is Fault's describe | `catch-parameter-member` | – | yes |
| `(if (c) Left() else Right()).area()` is Shape's area | `if-expression-type` | – | yes |
| `a + b` on a Money calls the extension plus written for Money, not the one for Coin | `operator-extension` | – | yes |
| `a + b` calls the member plus, not the top-level extension | `operator-member-before-extension` | – | yes |
| inside Ctx, `a + b` calls Ctx's member extension plus, not the top-level extension plus | `operator-member-extension` | – | yes |
| `a + b` (Money) and `a + 1` (Int) call different overloads of plus | `operator-overload-by-argument` | – | yes |
| `C[0][0]++` calls C.get, B.get, B.set and A.inc | `index-chain-increment` | – | yes |
| `val (a, _, c) = t` calls Trio.component1 and component3, never component2 | `destructuring-component-calls` | – | yes |
| in `val (_, b) = p`, b is component2's result (Other) | `destructuring-variable-type` | – | yes |
| `for ((x, _) in ps)` and `{ (_, y) -> }` call the componentK of their positions | `destructuring-for-and-lambda` | – | yes |
| `l += "x"` on a val with plusAssign and plus calls plusAssign | `assign-operator-before-plus` | – | yes |
| `total += m` on a var calls Money.plus and writes total, not an unrelated plusAssign | `assign-operator-falls-back-to-plus` | – | yes |
| `a -= 1`, `*=`, `/=`, `%=` call Acc's minusAssign, timesAssign, divAssign, remAssign | `assign-operators-each` | – | yes |
| `n?.value = 1` writes Node.value; `n?.items[0] = 1` calls Grid.set | `safe-assignment` | – | yes |
| `for (r in rs)` calls Rows.iterator, RowIter.hasNext and RowIter.next | `for-loop-iterator-operators` | – | yes |
| in `for (r in rs)` over a user type, r.find() is the type next() returns | `for-loop-variable-is-next` | – | yes |
| `g[0] += 1` calls Grid.get, Box.plus and Grid.set (the indexed operand's type), not another class's get/set | `kotlin-indexed-compound-assignment-get-plus-set` | – | yes |
| inside `for (item in xs)` the name item is the loop variable (Item.go); after the loop it is the top-level property (Outer.go) | `kotlin-for-loop-variable-scope-is-the-body` | – | yes |
| a(2) on a value of a class with operator fun invoke calls Adder.invoke, not a top-level invoke nor Other.invoke | `kotlin-invoke-convention-operator` | – | yes |
| for (x in Bag(..)) calls the extension operator fun Bag.iterator(), not the unrelated top-level iterator() | `kotlin-for-extension-iterator` | – | yes |
| after `is Circle ->` in a when over s, s.radius() in that branch means Circle.radius, not Square.radius | `kotlin-when-is-smart-cast-branch` | – | yes |
| `r.name` reads the property, `r.name(x)` calls the function of the same name | `property-and-function-of-one-name` | – | yes |
| `Repo::find` is a use of Repo's find, not Other's or a top-level find | `type-function-reference` | – | yes |
| `repo::find` is a use of the find of repo's type | `value-function-reference` | – | yes |
| `Registry::add` of an object is a use of the object's add | `object-function-reference` | – | yes |
| `Repo::class` is a use of Repo; `r::class` of a value is a use of its type | `class-literal` | – | yes |
| inside `fun Item.(): Int { return go() }` an unqualified `go()` is Item's member | `anonymous-extension-function` | – | yes |
| a lambda's explicit parameter `x` hides the class's property `x` inside the lambda | `lambda-parameter-hides-member` | – | yes |
| in `{ (x, y) -> x.go() }` x is the result of component1 | `lambda-destructuring-parameter` | – | yes |
| `it` in a lambda nested in another is the inner lambda's parameter | `nested-lambda-it-innermost` | – | yes |
| in `object : Base() { val v = ping() }` ping is Base's member, not the enclosing class's | `object-literal-sees-supertype-first` | – | yes |
| `Handler { it + 1 }` names the fun interface Handler of the package, not another package's Handler | `fun-interface-lambda` | – | yes |
| `this@Host.ping()` is Host's ping inside `Item().run { }`, while `this.ping()` is Item's | `this-labeled-class` | – | yes |
| `this@a` is the Item receiver of `Item.a`, `this@run` the Cfg of `c.run { }` | `this-labeled-extension-function` | – | yes |
| `this@outer` of `c.run outer@{ }` is the Cfg, not the extension receiver Item | `this-lambda-label` | – | yes |
| `super<B>@D.foo()` in D's inner class is B's foo, not C's, A's or D's | `super-qualified-by-outer` | – | yes |
| a `val box` of an `if` block hides the property `box` only inside the block | `block-local-ends-with-its-block` | – | yes |
| `e.info()` in `catch (e: Boom)` is Boom's, not that of the property `e` | `catch-parameter-members` | – | yes |
| `this@run` in nested `run` lambdas is the receiver of the nearest `run` | `kotlin-this-at-nearest-label` | – | yes |
| the parameter names given at the call choose the overload that has them | `kotlin-named-argument-picks-overload` | – | yes |
| `super.size` reads the base class's property, not the overriding one or a top-level one | `kotlin-super-property` | – | yes |
| a parameter of an anonymous function hides a property of the same name; its type decides the member | `kotlin-anonymous-function-parameter-hides-property` | – | yes |
| `Cfg.size` is the property in Cfg's scope, not a top-level `size` | `kotlin-qualified-object-property` | – | yes |
| `One().Cell()` is One's inner class Cell; its member is One.Cell's | `kotlin-inner-class-through-instance` | – | yes |
| a call qualified by a package name means that package's function, not the same-named function of the caller's package | `kotlin-package-qualified-call` | – | yes |
| a nested class reached through its outer class name is that class, not a top-level class of the same name | `kotlin-qualified-nested-class` | – | yes |
| a call with a trailing lambda means the overload whose last parameter has a function type | `kotlin-trailing-lambda-overload` | – | yes |
| `this` in an object literal's member is the anonymous object, whose members come before the enclosing class's | `kotlin-this-in-object-literal` | – | yes |
| after `if (x is T)`, x is a T in the branch (a smart cast), so its members are T's | `smart-cast-if-is` | – | yes |
| in a `when (x)` branch `is T ->`, x is a T | `smart-cast-when-subject` | – | yes |
| in `x is T && …` the right operand sees x as a T | `smart-cast-conjunction` | – | yes |
| after `if (x !is T) return`, x is a T for the rest of the block | `smart-cast-negated-return` | – | yes |
| after a statement `x as T`, x is a T | `smart-cast-after-as` | – | yes |
| after a simple assignment `a = T()`, a local `var a: Any` is a T (the assigned value, not the earlier one) | `smart-cast-assignment` | – | yes |
| `x as? T ?: return` is a T: the local it initializes has T's members | `smart-cast-elvis-cast` | – | yes |
| the smart cast type, not the declared one, is the type of x for overload resolution: `x.m("s")` after `x is Derived` is Derived's more specific overload | `smart-cast-overload` | – | yes |
| a value known to be an A and a B has the members of both (an intersection type) | `smart-cast-two-types` | – | yes |
| a mutable property of a class is not a stable smart cast sink: after `h.item is Derived` the call is still resolved on the declared type | `unstable-sink-no-smart-cast` | – | yes |
| a generic function's result is its type argument, inferred from the argument: `id(Repo())` is a Repo | `generic-result-from-argument` | – | yes |
| a function with an expression body and no written result has the type of its expression: its callers use that type's members | `expression-body-result` | – | yes |
| a lambda's `it` has the parameter type of the function type the lambda is given as | `lambda-parameter-from-expected-type` | – | yes |
| a named lambda parameter is the type the callee's function type gives it, with T inferred from another argument | `lambda-named-parameter-of-user-function` | – | yes |
| `it` of the inner lambda hides the `it` of the outer one | `nested-it-is-the-innermost` | – | yes |
| `x.let { … }` is the value of its lambda: the next call is on the lambda's result, not on x | `let-result-type` | – | yes |
| `buildList { add(Repo()) }` is a list of Repo, inferred from the builder lambda's body | `builder-inference` | – | yes |
| in a lambda given as `Repo.() -> Unit`, an unqualified name is a member of the Repo receiver | `lambda-receiver-of-user-function` | – | yes |
| `Type::member` and `value::member` name the member of that type | `member-reference` | – | yes |
| `x ?: default` of a `T?` and a T is a T | `elvis-value` | – | yes |
| a type parameter with several bounds has the members of every bound | `multiple-bounds-members` | – | yes |
| `E.entries` is a collection of E: a loop variable over it has the enum's members | `enum-entries-element` | – | yes |
| `for (x in c)` takes the elements from the `iterator()` the type of c declares: x is its element type | `for-iterator-convention` | – | yes |
| `for` calls the `hasNext` and `next` of the iterator type `iterator()` gives | `for-custom-iterator-members` | – | yes |
| a class that does not declare `toString` has kotlin.Any's: the call is no other class's `toString` | `any-member-not-guessed` | – | yes |
| `a == b` calls `equals` of a's type | `equality-calls-equals` | – | yes |
| an annotation's argument is an expression of the scope the annotated declaration is written in: an explicit import beats the same package | `annotation-argument-scope` | – | yes |
| an annotation's arguments name types: a class literal and a nested annotation are uses of them | `annotation-argument-types` | – | yes |
| `@get:Tag` names the annotation class Tag as `@Tag` does, imported by name over the package's own | `annotation-use-site-target` | – | yes |
| `x.run { find() }`: the lambda's receiver is x | `run-extension-receiver` | – | yes |
| `x.takeIf { … }` is an x or null: a safe call on it is on x's type | `takeif-result` | – | yes |
| inside `x.apply { find() }` the lambda's receiver is nearer than the class around: `find` is x's, not the class's own | `receiver-lambda-before-outer-class` | – | yes |
| of nested `with` blocks the innermost receiver's member is found first | `nested-with-innermost-receiver` | – | yes |
| a smart cast of `this` makes a bare name a member of the cast type (before a top-level function) | `kotlin-smart-cast-implicit-this` | – | yes |
| after `require(x is T)` x is a T and its member call is T's | `kotlin-smart-cast-require-contract` | – | yes |
| calling an object with `h(3)` calls its type's operator invoke | `kotlin-invoke-on-object` | – | yes |
| in a subjectless `when` branch `x is T ->` x is a T | `smart-cast-when-without-subject` | – | yes |
| a call of a function returning Nothing ends the branch, so x is a T afterwards | `smart-cast-after-nothing-call` | – | yes |
| a `val` member property read through a stable receiver is smart cast like a local | `smart-cast-stable-val-property` | – | yes |
| a `when` subject variable declared with `val v = e` is a T in an `is T` branch | `smart-cast-when-subject-variable` | – | yes |
| `this` inside a lambda with receiver is the receiver, nearer than the class around | `this-in-receiver-lambda` | – | yes |
| `this@Label` names the enclosing class's receiver even inside a lambda with receiver | `labeled-this-in-receiver-lambda` | – | yes |
| a variable of a destructuring declaration over a data class has the type of the property at its position | `data-class-component` | – | yes |
| j.double() with a local val of extension function type is that val, not the package extension function | `local-extension-lambda-property-invoke` | – | yes |
| `n in h` calls h's `contains`, not n's | `in-and-not-in-call-contains` | – | yes |
| `c.count = 0` and `c.count += 1` write Counter.count (the second also reads it), not Tally.count | `assignment-writes-and-reads-property` | – | yes |
| `g[0] = 1` calls Grid.set only; `g[0] += 1` calls get and set | `index-assignment-get-and-set` | – | yes |
| `x!!` of a `T?` is a T | `not-null-assertion-nullable-type` | – | yes |
| `o.st.n = 1` writes `n` of the type `st` holds, not a member `n` of `o`'s type | `member-written-through-a-chain-of-properties` | – | yes |

### scala (126 of 278)

Scala Language Specification, chapter 2 'Identifiers, Names and Scopes', 4.7 'Import Clauses'.

Found by: the specification 20, a compiler 8, comparison 0, the grammar 4, the language's own tools 5, a sweep of them 241. With the place it was read in the language's own tools: 246.

| Rule | Case | Versions | Engine |
|---|---|---|---|
| `Obj.f()` is a member of the object | `object-method` | all | yes |
| a method call on a typed value is the type's member | `typed-parameter` | all | yes |
| a method of a mixed-in trait is inherited | `trait-method` | all | yes |
| `import p._` makes p's members available | `wildcard-import` | all | yes |
| `import p.{A => B}` binds B | `import-rename` | all | yes |
| an unqualified name in a class is a member of it | `implicit-this` | all | yes |
| `C(…)` constructs a case class | `case-class` | all | yes |
| a `val` assigned `new C` has that type | `local-typed-by-value` | all | yes |
| a `val` assigned `new C()` has that type | `new-with-parentheses` | all | yes |
| a `val` with a declared type has that type | `typed-val` | all | yes |
| a method's declared result gives the members of what it returns | `return-type` | all | yes |
| `case r: T` binds r as a T | `pattern-typed` | all | yes |
| a method called without parentheses is still called | `no-parentheses` | all | yes |
| a call through a trait type is the trait's member | `trait-typed` | all | yes |
| `import p.Obj.f` binds f | `member-import` | all | yes |
| `super.m()` is the parent's m | `super` | all | yes |
| `C(…)` is the companion object's `apply` | `companion-apply` | all | yes |
| `Page[Item]`'s `head: T` is an Item | `generic-argument` | all | yes |
| `class A extends B` names its parent | `extends` | all | yes |
| a class of the same package in another file needs no import | `same-package` | all | yes |
| a generic method's parameters are its names, typed through an upper bound | `generic-method-parameters` | all | yes |
| a type of another package is not in reach without an import | `other-package-not-in-reach` | all | yes |
| a type nested in a class of another file is no bare name elsewhere | `nested-type-not-in-reach` | all | yes |
| an argument given by name writes no variable of that name | `named-argument` | all | yes |
| the type parameters of an `extension` are those of its methods | `extension-type-parameters` | all | yes |
| `pkg.Type` in a type position is that package's type | `type-through-package` | all | yes |
| a constructor pattern and a typed pattern are uses of the type they name | `pattern-types` | all | yes |
| the types a type parameter is bound by are uses of them | `bound-types` | all | yes |
| the type a `val` or `var` is declared with is a use of it | `declared-value-type` | – | yes |
| `new Outer.Inner(…)` constructs Inner | `new-through-its-holder` | – | yes |
| `new p.T[A](…)` constructs T | `new-generic-through-package` | – | yes |
| `f[T](…)` calls f | `generic-call` | – | yes |
| a name imported by name beats one a wildcard import brings | `named-import-before-wildcard` | – | yes |
| a definition of the compilation unit beats an imported name | `definition-before-import` | – | yes |
| a wildcard import beats a member of the package that another compilation unit defines | `wildcard-import-before-other-unit` | – | yes |
| a member of the receiver's type comes before an extension method of the name | `member-before-extension` | – | yes |
| `export inner.f` makes f a member of the object that writes it | `export-clause` | – | yes |
| a named import in an inner scope shadows a named import of the same name in an outer scope | `inner-import-shadows-outer-import` | – | yes |
| a wildcard import in an inner scope shadows a wildcard import of the same name in an outer scope | `inner-wildcard-shadows-outer-wildcard` | – | yes |
| the qualifier of an import is a name resolved like any other, through an earlier import | `import-qualifier-through-import` | – | yes |
| a member of an inner class shadows a member of the same name of the class around | `inner-member-shadows-outer-member` | – | yes |
| a def local to a method shadows a member of the class around | `local-def-shadows-member` | – | yes |
| a term and a type of one name are bound independently | `terms-and-types-are-separate-namespaces` | – | yes |
| a member of the package defined in another unit beats the compiler's root imports | `package-member-before-root-import` | – | yes |
| a top-level class of the same unit beats a wildcard import of the name | `same-unit-package-member-before-import` | – | yes |
| a member inherited by the class around beats an import outside it | `inherited-member-before-import` | – | yes |
| `val a, b = e` is `val a = e; val b = e`: each is typed by the value | `multiple-val-ids` | – | **no**: no Main.run -calls-> Repo.find; Main.run -reads-> Main.b |
| `val (a, b) = e` defines a and b as members | `pattern-val-binds-names` | – | **no**: no Main.run -reads-> Cfg.repo |
| `o.x = v` calls the setter method `x_=` the class defines | `setter-method-assignment` | – | **no**: no Main.run -calls-> Hours.hours_= |
| `c.n = v` assigns the variable n of c's type | `var-assignment-writes-member` | – | yes |
| a parameter hides a field of its name; `this.x` selects the field | `parameter-hides-field` | – | yes |
| an import clause with several import expressions is a sequence of import clauses | `import-comma-list` | – | yes |
| `import p.{a, b as c}` binds each selector's name | `import-selector-list` | – | yes |
| `import r.*` of a stable value makes the members of r's type available | `import-from-value` | 3.0– | **no**: has Main.run -calls-> find |
| `import p.{X as _, *}` hides X: the name falls to a binding of lower precedence | `import-hides-with-underscore` | – | yes |
| `import p.{X as Y}` binds Y only: the name X is not bound by it | `renamed-import-hides-original-name` | – | yes |
| a name renamed in an import clause is left out of that clause's wildcard | `renamed-import-excluded-from-wildcard` | – | yes |
| `import p.x as y` renames the type name and the term name of x alike | `import-renames-type-and-term` | – | yes |
| the scope of an import starts immediately after the clause: a use before it does not see it | `import-scope-starts-after-clause` | – | yes |
| the scope of an import ends with the enclosing block | `import-scope-ends-with-block` | – | yes |
| a wildcard import brings only the importable (accessible) members | `wildcard-import-skips-private-member` | 3.0– | yes |
| a `given` selector brings the givens only, never a plain member of its name | `given-import-brings-no-names` | 3.0– | yes |
| after `package a` then `package b` the members of a are visible | `chained-package-clauses-see-enclosing` | – | yes |
| `package a.b` makes the members of b visible, not those of a | `dotted-package-clause-hides-enclosing` | – | yes |
| inside a braced packaging the members of the packages around it are visible | `braced-packaging-sees-enclosing` | – | yes |
| top-level definitions outside any packaging are visible to each other without qualification | `empty-package` | – | yes |
| a private top-level definition is visible from everywhere in its package | `private-top-level-visible-in-package` | 3.0– | yes |
| `p.f()` is a top-level def f of package p | `top-level-def-qualified` | 3.0– | yes |
| a member of a package object is a member of its package, visible in the package's other files | `package-object-member` | – | yes |
| a package object extending a template adds the template's members to the package | `package-object-inherited-member` | – | **no**: no Main.run -calls-> src/app/Support.scala:Support.helper |
| a member of a package object is imported as a member of the package | `package-object-import` | – | yes |
| `_root_.b.B` is the top-level package b, though a package a.b shadows the name | `root-package-prefix` | – | yes |
| `import p as q` binds q to the package p | `import-package-as` | – | yes |
| a top-level def is visible by its simple name in the package's other files | `top-level-def-same-package` | 3.0– | yes |
| a top-level def is imported like a member of its package | `top-level-def-import` | 3.0– | yes |
| a top-level val is a member of its package, read by its simple name | `top-level-val-read` | 3.0– | yes |
| `export p.*` makes every member of p a member of the object | `export-wildcard` | 3.0– | **no**: no Main.run -calls-> Printer.print |
| `export p.{x as _, *}` leaves x out: the exporting class's own x is the one | `export-omitted-member` | 3.0– | **no**: no Main.printed -calls-> Printer.print |
| `export p.{x as y}` makes x a member named y | `export-renamed-member` | 3.0– | **no**: no Main.run -calls-> Printer.print |
| two export clauses give the object the members each path selects | `export-from-two-paths` | 3.0– | yes |
| an export aliases a type member too: the alias names the exported type | `export-type-member` | 3.0– | yes |
| a top-level export makes the members of its path members of the package | `top-level-export` | 3.0– | **no**: no Main.run -calls-> Util.helper |
| a `*` wildcard brings no given: the name is another binding's | `wildcard-import-excludes-given` | 3.0– | yes |
| a type parameter of a method hides a class of the same name in its signature | `type-parameter-shadows-class` | – | yes |
| a class defined inside a method is what its name means in that method | `local-class-shadows` | – | **no**: no Main.run -calls-> Main.run.Repo.find |
| `o.Inner` in a type position is the Inner member of o's class | `path-dependent-type` | – | **no**: no Main.run -calls-> Outer.Inner.go |
| `Reg.Inner` in a type position is the class nested in object Reg | `object-prefix-type` | – | yes |
| `r.type` names the term r, not a class r | `singleton-type-term` | – | **no**: no Main.run -calls-> Repo.find |
| a value of an abstract type member has the members of the member's upper bound | `abstract-type-bound` | – | **no**: no Holder.run -calls-> Base.id |
| `Page[Item]` and `Page[? <: Spare]` use Page, Item and Spare | `parameterized-type-arguments` | – | yes |
| `Id[Item]` for `type Id[A] = Page[A]` is a Page of Item | `parameterized-alias` | – | **no**: no Main.run -calls-> Item.size |
| `Outer.this.m()` inside a nested class calls the outer class's m | `qualified-this` | – | **no**: no Outer.Inner.run -calls-> Outer.m |
| `super[L].m()` calls the parent L's m | `super-qualified` | – | yes |
| a `x: => Repo` parameter is a Repo | `by-name-type` | – | yes |
| `Repo @Marker` is a Repo and uses Marker | `annotated-type` | – | **no**: no Main.run -calls-> Repo.find |
| `Base { type Elem = Item; ... }` uses Item and has Base's members | `refined-type-members` | – | **no**: no Main.run -calls-> Base.id |
| a value of `HasA & HasB` has the members of both | `intersection-type-members` | – | **no**: no Main.run -calls-> HasA.a |
| a call on `A \| B` is the method both inherit from their common parent | `union-type-join` | – | yes |
| a lowercase name inside a match type pattern is a capture, not a class | `match-type-capture` | – | **no**: no Elem -references-> Page; Elem -references-> Repo; Elem -references-> Item has Elem -references-> t |
| the parameter of `[T] =>> Page[T]` is not the class T | `type-lambda-parameter` | – | **no**: no L -references-> Page |
| `Lft Pair Rgt` uses Pair, Lft and Rgt | `infix-type-operator` | – | yes |
| a package's own type `\|` shadows scala.\| | `infix-union-shadowed` | – | **no**: no Main.run -references-> src/app/A.scala:\| |
| `(Repo, => Item) => Item` and `(r: Repo) => Item` use Repo and Item, not a class r | `function-type-parameters` | – | **no**: has Main.run -references-> r |
| `(Repo, Item)` uses Repo and Item | `tuple-type` | – | yes |
| a name in a refinement is the parent's member type before an outer class | `refinement-sees-parent-members` | – | **no**: no Main.run -references-> Base.Elem has Main.run -references-> src/app/A.scala:Elem |
| `Util.c(1)("a")` is a call of the method c | `curried-method` | – | yes |
| `xs.map(Util.twice)` refers to the method twice | `method-as-value` | – | yes |
| `head` of a class extending `Page[Item]` is an Item | `base-type-inherited-member` | – | **no**: no Main.run -calls-> Item.size |
| a member typed by a parameter two parents up is the argument written at the class | `base-type-chain` | – | **no**: no Main.run -calls-> Item.size |
| `new o.Inner` for o: Outer[Item] has get: Item | `as-seen-from-outer-parameter` | – | **no**: no Main.run -calls-> Item.size |
| a call on a value of `type R = Repo` is Repo's member | `type-alias-member` | – | **no**: no Main.run -calls-> Repo.find |
| inside the object that defines it, an opaque type has the members of its definition | `opaque-type-inside` | – | **no**: no Meters.use -calls-> Repo.find |
| `val x = if (c) new A else new B; x.id()` is the common parent's id | `lub-of-branches` | – | **no**: no Main.run -calls-> Base.id |
| `put(1)` with put(Long) and put(Double) calls the Long one | `weak-conformance-overload` | – | **no**: has Main.run -calls-> src/app/A.scala:Log.put@8 |
| a self type makes the members of its type visible through this | `scala-self-type-members` | – | **no**: no Service.run -calls-> Logger.log has Service.run -calls-> log |
| a `this.type` result is the type of the receiver for the next call of a chain | `scala-this-type-result-chain` | – | yes |
| `_1` of a tuple type is its first component type | `scala-tuple-component-selector` | – | **no**: no Use.f -calls-> Item.go |
| a member the refinement adds is typed by the refinement's declaration | `scala-refinement-own-member-type` | – | **no**: no Use.f -calls-> Item.go |
| a backticked lowercase type name in a match type pattern is the class, not a capture | `scala-match-type-backtick-not-capture` | – | **no**: no Pick -references-> widget; Pick -references-> Hit |
| `new Alias()` constructs the aliased class (type namespace); `Alias()` is the same-named object's apply (term namespace) | `alias-constructor-and-term-namespaces` | – | **no**: no Main.made -calls-> Repo; Main.made -calls-> Repo.find; Main.called -calls-> Handle.apply; Main.called -calls-> Other.find |
| a value of abstract type `T <: Base` has Base's members; in a class that defines `type T = Repo` it has Repo's | `abstract-type-member-bound` | – | **no**: no Holder.use -calls-> Base.id; RepoHolder.useRepo -calls-> Repo.find |
| the `T` in `type T <: Base[T]` is the member being defined, not a top-level class T | `type-member-in-own-bound` | – | **no**: no Holder.T -references-> Base |
| `i.find` on an opaque `Id = Repo` is Repo's member inside the object and the extension method outside it | `opaque-alias-dual-view` | – | **no**: no Ids.inside -calls-> Repo.find; Main.outside -calls-> Ids.find |
| outside, `i.name()` on `opaque type Id <: Named = Repo` is Named's member, never Repo's override | `opaque-alias-upper-bound-members` | – | **no**: no Main.run -calls-> Named.name |
| `A` in `type Two[A] = Box[A]` is the alias's parameter, not the class A beside it | `alias-type-parameter-hides-class` | – | **no**: no Use.Two -references-> Box |
| `A` in the bound of `type F[A] <: Box[A]` is its own parameter, not the class A | `abstract-type-parameter-hides-class` | – | **no**: no Holder.F -references-> Box |
| `B` in `[A <: Box[B], B]` is the later parameter, not the class B | `type-parameter-clause-scope` | – | yes |
| `X` in `[M[X] <: Coll[X]]` is M's own parameter, not the class X | `higher-order-parameter-scope` | – | yes |
| `Left & Right` with a project type `&[L, R]` is that type, so `x.only` is its member, not Left's | `ampersand-type-shadowed` | – | **no**: no Main.run -references-> &; Main.run -calls-> &.only |
| `x.hello` on `x: A \| B` is C.hello (the join), not A.hello or B.hello | `union-type-members-of-join` | – | **no**: no Main.run -calls-> C.hello has Main.run -calls-> B.hello |
| `e` in `case Box[e] => e` is the pattern's variable, not the class `e` | `match-type-pattern-variable` | – | **no**: no Of -references-> Box; Of -references-> Repo; Of -references-> Item has Of -references-> e |
| `x.M` in `type DF = (x: C) => x.M` is C's member M through the parameter, not object x's M | `dependent-function-parameter` | – | **no**: no DF -references-> C |
| `B` in `f: [B] => Box[B] => Box[B]` is the type's parameter, not the class B; a use of B outside is the class | `polymorphic-function-type-parameter` | – | **no**: has Use.each -references-> B |
| `Outer#Inner` is Outer's nested class, not another class's Inner | `type-projection-concrete` | – | **no**: no Use.f -references-> Outer.Inner |
| a class type parameter named like a project class hides it in the body: members come from its bound | `scala-class-type-parameter-hides-class` | – | yes |
| a parameter typed `o.Inner` (o another parameter) resolves members through the Inner of o's class | `scala-path-dependent-type-member` | – | **no**: no Use.run -calls-> Outer.Inner.go |
| `self: Logging =>` makes `log()` and `self.log()` the members of Logging | `scala-self-type` | – | **no**: no Service.run -calls-> Logging.log; Service.again -calls-> Logging.log |
| `this: Logging =>` makes `log()` and `this.log()` the members of Logging | `scala-self-type-this` | – | **no**: no Service.run -calls-> Logging.log; Service.again -calls-> Logging.log |
| `self.a()` inside an inner class is the outer object's `a`, not the inner class's | `scala-self-alias-inner` | – | **no**: no Outer.In.b -calls-> Outer.a has Outer.In.b -calls-> Outer.In.a |
| an object extending a trait that extends a class has that class's members | `scala-object-inherits-through-trait` | – | yes |
| `class Sub extends lib.Base("x")` inherits lib's Base, not the package's own | `scala-extends-qualified-constructor` | – | **no**: no Sub -inherits-> src/lib/Base.scala:Base |
| `new Repo("a")` is the auxiliary constructor taking a String, `new Repo(1)` the primary one | `scala-constructor-overload` | – | **no**: no Main.run -calls-> src/app/A.scala:Repo.this@4 has Main.run -calls-> Repo |
| of `Left` and `Right` both overriding `m`, `class Iter extends Left with Right` has Right's | `scala-linearization-last-mixin` | – | **no**: no Main.run -calls-> Right.m; Iter.own -calls-> Right.m has Main.run -calls-> Left.m; Iter.own -calls-> Left.m |
| `f` is C's (it precedes B in the linearization) and `g` is B's (concrete beats C's abstract) | `scala-diamond-members` | – | **no**: no E.run -calls-> C.f has E.run -calls-> B.f |
| `s.m()` on a `Sub` that overrides `m` is Sub's | `scala-override-typed` | – | yes |
| in `Sub extends Base`, `f` is the enclosing object's `f`, never Base's private `f` | `scala-private-not-inherited` | – | yes |
| `super.get` in a trait with an `abstract override` get is the parent's get, not a concrete class's | `scala-super-abstract-override` | – | yes |
| `r.data` of a lazy val is a read of the receiver type's `data` | `scala-lazy-val` | – | yes |
| `r find 1` calls Repo's infix `find` | `scala-infix-method` | – | **no**: no Main.run -calls-> Repo.find |
| `count` in `class C(count: String)` is the parameter, not the outer object's `count` | `scala-class-param-shadows-outer` | – | **no**: has O.C.f -reads-> O.count |
| `A` in `class Box[A]` is the type parameter, never the project's class A | `scala-class-type-parameter` | – | yes |
| `c.y` of `class C(val y: Int)` reads C's y | `scala-val-parameter-member` | – | **no**: no Main.run -reads-> C.y |
| `c.z = 1` of `class C(var z: Int)` writes C's z | `scala-var-parameter-write` | – | **no**: no Main.run -writes-> C.z |
| `this(s)` with a String is the preceding auxiliary constructor, `this(s.length)` the primary one | `scala-self-constructor-invocation` | – | **no**: no src/app/A.scala:Repo.this@4 -calls-> Repo; src/app/A.scala:Repo.this@5 -calls-> src/app/A.scala:Repo.this@4 |
| `p.x` of `case class Point(x: Int, y: Int)` reads Point's x | `scala-case-class-element` | – | **no**: no Main.run -reads-> Point.x |
| `this < that` in a trait calls the trait's own abstract `<` | `scala-operator-through-this` | – | **no**: no Cmp.<= -calls-> Cmp.< |
| `name` in a trait extending `Greeting(val name)` is Greeting's | `scala-trait-parameter-in-subtrait` | – | **no**: no Formal.msg -reads-> Greeting.name |
| `r.find()` on a Repo is the class's find, `Repo.find()` the object's | `scala-class-and-object-namespaces` | – | **no**: no Main.run2 -calls-> src/app/A.scala:Repo.find@8 has Main.run2 -calls-> src/app/A.scala:Repo.find@4 |
| `Color.Red` reads Color's case Red, not Other's | `scala-enum-case-value` | – | **no**: no Main.pick -reads-> Color.Red |
| `case Earth extends Planet(5)` inherits Planet | `scala-enum-case-extends` | – | yes |
| `Red` in the body of `enum Color` is the case Color.Red, not an object Red of another file of the package | `scala-enum-body-sees-cases` | – | **no**: no Color.mine -reads-> Color.Red |
| `Red` inside `object Color` is Color's case, not Other's | `scala-enum-companion-sees-cases` | – | **no**: no Color.mk -reads-> Color.Red |
| `A` in `def id[A](x: A): A` is the type parameter, not the project's class A | `scala-method-type-parameter-shadows` | – | yes |
| `a` in `def f(a: String): String = a` is the parameter, not the object's `a` | `scala-value-parameter-shadows` | – | yes |
| `-r` calls Repo's `unary_-` | `scala-unary-operator` | – | **no**: no Main.run -calls-> Repo.unary_- |
| `a` in the default of `b` is the first clause's parameter, not the object's `a` | `scala-default-sees-earlier-clause` | – | yes |
| the default `base()` of Svc.f is Svc's, whichever object calls `f()` | `scala-default-in-definition-scope` | – | yes |
| `r.find()` on `r: => Repo` is Repo's find | `scala-by-name-parameter` | – | yes |
| `rs.head.find()` on `rs: Repo*` is Repo's find | `scala-repeated-parameter` | – | **no**: no Main.run -calls-> Repo.find |
| `c.make().find()` where C.make has no written result type is Repo's find, the type I.make declares | `scala-override-result-inferred` | – | **no**: no Main.run -calls-> Repo.find |
| `Planet.Earth.gravity` calls the enum's gravity | `scala-enum-member-method` | – | yes |
| `Shape.Circle(1)` constructs the enum case Shape.Circle, not the class Circle | `scala-enum-class-case-apply` | – | **no**: no Main.run -calls-> Shape.Circle |
| `new Shape.Circle(1)` constructs the enum case, not the class Circle | `scala-enum-case-new` | – | **no**: no Main.run -calls-> Shape.Circle |
| `Repo(1)` and `Box(2)` construct the classes of the package, not lib's Repo | `scala-constructor-proxy` | – | yes |
| `Repo(1)` beside `class Repo` and `def Repo` is the method | `scala-proxy-gives-way-to-method` | – | **no**: no O.run -calls-> src/app/A.scala:O.Repo@6 has O.run -calls-> src/app/A.scala:O.Repo@4 |
| `c.name` reads Greeting's name, whatever other class has a `name` | `scala-trait-parameter-member` | – | **no**: no Main.run -reads-> Greeting.name; Greeting.msg -reads-> Greeting.name |
| `plus(1)` is the method plus, not the method append that plus is compiled as | `scala-target-name-is-not-a-name` | – | yes |
| a class parameter hides an inherited member of its name in the class body | `scala-class-param-over-inherited-member` | – | yes |
| a simple name bound in an enclosing class is that class's member (`C.this.x`), before another unit's top-level name | `enclosing-class-member` | – | yes |
| `super.x` refers to the next class in the linearization: a trait mixed in after the class, not the class's own parent | `super-linearization` | – | **no**: no C.superC -calls-> B.x has C.superC -calls-> Root.x |
| `C.super[T].x` is the member x of the parent trait named T | `static-super-trait` | – | yes |
| `C.super.m` is the parent's m of the enclosing class C, from an inner class | `qualified-super` | – | **no**: no Outer.Inner.run -calls-> Base.m |
| `v(args)` on a value that is no method is `v.apply(args)` | `application-apply` | – | **no**: no Main.run -calls-> Table.apply |
| an argument given by name binds the parameter of that name whatever its position, selecting the overload that has it | `named-argument-reorder` | – | **no**: has Main.run -calls-> src/app/A.scala:Log.write@5 |
| `f _` is the method f made a function: a use of f | `method-value-underscore` | – | yes |
| `e[T](…)` on a value is `e.apply[T](…)` | `type-application-apply` | – | **no**: no Main.run -calls-> Maker.apply |
| inside `new T { … }` a bare name is a member the anonymous class inherits from T | `anonymous-class-member` | – | **no**: no Main.make -calls-> Task.log |
| a definition in a block hides a member of the enclosing class for the rest of the block | `block-local-def` | – | yes |
| `-e` is `e.unary_-` | `prefix-operator` | – | **no**: no Main.run -calls-> Money.unary_- |
| `e op` is `e.op` | `postfix-operator` | – | **no**: no Main.run -calls-> Repo.size |
| `a op b` calls the method op of a | `infix-method-call` | – | **no**: no Main.run -calls-> Vec.add |
| an operator ending in a colon is a method of its right operand | `right-associative-operator` | – | **no**: no Main.run -calls-> Stack.+: |
| `l += r` calls the member `+=` of l when it has one | `assignment-operator-member` | – | **no**: no Main.run -calls-> Bag.+= |
| `l += r` with no member `+=` is `l = l + r`: a call of `+` and a write of l | `assignment-operator-expansion` | – | **no**: no Main.run -calls-> Count.+ |
| `(e: T).m` is a member of T, the ascribed type, not of e's own | `typed-expression-ascription` | – | yes |
| `x.f = e` on a parameterless method f with a setter `f_=` is a call of `f_=` | `setter-assignment` | – | **no**: no Main.run -calls-> Cell.value_= |
| `f(i) = e` is `f.update(i, e)` | `update-assignment` | – | **no**: no Main.run -calls-> Grid.update |
| a `for` over a value calls its `map` / `flatMap` / `withFilter` / `foreach` | `for-comprehension-methods` | – | **no**: no Main.run -calls-> Box.map; Main.run -calls-> Box.withFilter; Main.each -calls-> Box.foreach |
| a name bound by a generator hides a member of the same name in the body of the for | `for-generator-binding` | – | **no**: has Main.total -reads-> Main.item |
| the parameter of an anonymous function hides a member of its name in the body | `lambda-parameter-scope` | – | yes |
| `(_: T).m` is an anonymous function whose parameter is a T: m is T's member | `typed-placeholder` | – | **no**: no Main.run -calls-> Repo.size |
| of several members of one name, overloading resolution picks the one applicable to the arguments' types | `overload-by-argument-type` | – | yes |
| overloading resolution takes the alternative whose parameter count the application fits | `overload-by-arity` | – | yes |
| in a function literal converted to a SAM type, the SAM's members are not in scope in the body | `sam-lambda-scope` | – | yes |
| a member not found on a value is looked up on its implicit view | `view-application` | – | **no**: no Main.run -calls-> Feet.toMeters |
| a selection on a `Dynamic` that does not type check is a call of `applyDynamic` / `selectDynamic` | `dynamic-selection` | – | **no**: no Main.call -calls-> Dyn.applyDynamic; Main.read -calls-> Dyn.selectDynamic |
| a method passed where a function is expected is eta-expanded: a use of that method | `eta-expansion-reference` | – | yes |
| a constructor pattern `case E(x)` on an object E that is no case class calls E's `unapply` | `extractor-unapply` | – | **no**: no Main.run -calls-> Email.unapply |
| `C(args)` on a class with no companion `apply` constructs C | `scala-creator-application` | – | yes |
| a default argument's expression sees the parameters of the earlier parameter lists, which hide a member of that name | `scala-default-argument-sees-earlier-parameters` | – | yes |
| `val (x, _) = pair` binds a local x typed by the tuple's part, hiding a member x | `scala-pattern-definition-binds-locals` | – | **no**: no Use.run -calls-> Repo.go has Use.run -calls-> Other.go |
| in `for (r <- repos) r.go()` r is an element of repos, not the member r | `scala-generator-variable-element-type` | – | **no**: no Use.run -calls-> Repo.go has Use.run -calls-> Other.go |
| `new R()` with `type R = Repo` is a construction of Repo | `scala-new-through-type-alias` | – | **no**: no Use.make -calls-> Repo |
| a lowercase variable pattern binds a new name hiding an outer val of that name, typed by the scrutinee | `pattern-variable-hides-outer` | – | **no**: no Main.run -calls-> Other.find has Main.run -calls-> Repo.find; Main.run -reads-> Main.count |
| `r @ Repo(_)` binds r as a Repo, so r.find() is Repo's, not the scrutinee type Base's | `pattern-binder-implied-type` | – | **no**: no Main.run -calls-> Repo.find |
| `case Limits.Max` reads Limits.Max, never Main.Max | `stable-identifier-pattern-qualified` | – | **no**: no Main.run -reads-> Limits.Max has Main.run -reads-> Main.Max |
| `case `limit`` and `case c.limit` read the vals instead of binding variables | `stable-identifier-pattern-backquoted` | – | **no**: no Main.run -reads-> Cfg.limit |
| `case Shapes.Circle(r)` references Shapes.Circle, not the top-level Circle | `constructor-pattern-qualified` | – | yes |
| `case Box(r)` with Box(item: Repo) binds r as a Repo | `constructor-pattern-element-types` | – | **no**: no Main.run -calls-> Repo.find |
| `case Box(r)` on a Box[Repo] binds r as a Repo | `constructor-pattern-generic-element` | – | **no**: no Main.run -calls-> Repo.find |
| `case (r, o)` on a (Repo, Other) binds r as a Repo | `tuple-pattern-element-types` | – | **no**: no Main.run -calls-> Repo.find |
| `case Even()` calls Even.unapply | `extractor-pattern-calls-unapply` | – | **no**: no Main.run -calls-> Even.unapply |
| `case Parse(r)` with unapply returning Option[Repo] binds r as a Repo | `extractor-pattern-element-types` | – | **no**: no Main.run -calls-> Repo.find; Main.run -calls-> Parse.unapply |
| `case Grab(r)` with unapply returning a Found whose get is a Repo binds r as a Repo | `extractor-name-based-get-types` | – | **no**: no Main.run -calls-> Repo.find; Main.run -calls-> Grab.unapply |
| `case Grab(r, o)` with unapply returning a Product with _1: Repo binds r as a Repo | `extractor-product-match-types` | – | **no**: no Main.run -calls-> Repo.find; Main.run -calls-> Grab.unapply |
| `case Words(first, rest*)` calls Words.unapplySeq and rest is a new variable, not Main.rest | `extractor-sequence-pattern` | – | **no**: no Main.run -calls-> Words.unapplySeq has Main.run -reads-> Main.rest |
| `case Both(n)` calls Both.unapply, not Both.unapplySeq (checked at run time: unapply wins) | `extractor-unapply-before-unapplyseq` | – | **no**: no Main.run -calls-> Both.unapply |
| `case a Sep b` calls Sep.unapply | `infix-pattern-is-extractor` | – | **no**: no Main.run -calls-> Sep.unapply |
| `case h Cons t` references the top-level case class Cons, not Other.Cons | `infix-pattern-is-case-class` | – | yes |
| `case _: Repo \| _: Other` references both types and no third | `pattern-alternatives-types` | – | yes |
| `case r: Inner.Repo` binds r as Inner.Repo | `typed-pattern-qualified-type` | – | yes |
| `case _: Defaults.Empty.type` references Defaults.Empty, not Main.Empty | `singleton-type-pattern` | – | **no**: no Main.run -references-> Defaults.Empty has Main.run -references-> Main.Empty |
| `case xs: List[t]` binds t as a type variable: no reference to the project's class t | `type-variable-pattern` | – | **no**: has Main.run -references-> t |
| `Log.f(3)("")` picks the overload by its second parameter list | `overload-later-argument-list` | – | **no**: has Main.run -calls-> src/app/A.scala:Log.f@5 |
| `Log.f("a", _.toUpperCase)` is the String overload | `overload-function-value-missing-parameter-types` | – | yes |
| `val (item, n) = p` binds item as an Other, hiding Main.item | `val-pattern-definition-binds` | – | **no**: no Main.run -calls-> Other.find |
| `for case (item, n) <- xs` binds item as an Other, hiding Main.item | `for-case-generator-binds` | – | **no**: no Main.run -calls-> Other.find has Main.run -calls-> Repo.find |
| `for (item <- xs)` binds item as an Other, hiding Main.item | `for-pattern-generator-binds` | – | **no**: no Main.run -calls-> Other.find has Main.run -calls-> Repo.find |
| `xs.map(double)` uses the method double as a value (indirect call) | `eta-expansion-method-value` | – | yes |
| `-v` calls Vec.unary_- | `unary-operator-call` | – | **no**: no Main.run -calls-> Vec.unary_- |
| `xs.map { (x, y) => … }` over pairs binds x as an Other, hiding Main.x | `untupling-parameters-are-lambda-names` | – | **no**: no Main.run -calls-> Other.find |
| `xs.map { case item => … }` binds item as an Other, hiding Main.item | `pattern-matching-closure-binds` | – | **no**: no Main.run -calls-> Other.find has Main.run -calls-> Repo.find; Main.run -reads-> Main.item |
| an interpolated string pattern `kv"$k"` calls the extension `kv` of StringContext and the unapply of the object it returns | `scala-interpolated-pattern-extractor` | – | **no**: no Use.run -calls-> KvMatch.unapply |
| a case class companion's own unapply is what `Pt(a)` calls | `scala-companion-unapply-over-constructor-pattern` | – | **no**: no Use.run -calls-> Pt.unapply |
| an implicit parameter is filled by the implicit definition in scope whose type matches, not by another one | `implicit-argument-by-type` | – | **no**: no Main.run -calls-> Monoids.intMonoid |
| the implicit argument of an implicit method is searched in turn: a call of render(List(1)) uses listShow and intShow | `implicit-argument-chain` | – | **no**: no Main.run -calls-> Instances.listShow; Main.run -calls-> Instances.intShow |
| an implicit argument written out is the name written, not the implicit in scope | `explicit-implicit-argument` | – | yes |
| the implicit scope of Show[Box] holds the companion of Box: its implicit is passed, not one of an object nobody imports | `implicit-in-companion-of-argument` | – | **no**: no Main.run -calls-> Box.boxShow |
| the implicit scope of Show[Int] holds the companion of Show | `implicit-in-companion-of-type-constructor` | – | **no**: no Main.run -calls-> Show.intShow |
| `r.pretty` where Raw has no `pretty` is `enrich(r).pretty`, the imported view's result | `view-in-selection` | – | **no**: no Main.run -calls-> Rich.pretty; Main.run -calls-> Conv.enrich |
| an argument that does not conform to the parameter type is converted by the view whose result conforms, not another view | `view-by-expected-type` | – | **no**: no Main.run -calls-> Conv.enrich |
| `r.put(1)` where Raw.put takes a String is the view result's `put(Int)` | `view-when-member-not-applicable` | – | **no**: no Main.run -calls-> Rich.put; Main.run -calls-> Conv.enrich has Main.run -calls-> Raw.put |
| `a.show` with `A: Show` is the extension of Show, which the evidence brings into scope, not of an unrelated trait with the same extension | `context-bound-extension` | – | **no**: no Main.render -calls-> Show.show |
| `summon[Ord[T]].compare` is Ord's compare (summon gives its type argument), not a same-named method of another trait | `context-bound-summon` | – | **no**: no Main.maximum -calls-> Ord.compare |
| a context parameter is filled by the imported given of its type, not by the other given | `using-argument-by-type` | – | **no**: no Main.run -reads-> Instances.intOrd |
| a `(using name)` argument is a use of that name, never of the given in scope | `explicit-using-argument` | – | yes |
| `summon[Ord[Int]].compare` and `implicitly[Ord[Int]].compare` are Ord's compare | `summon-gives-its-type` | – | **no**: no Main.run -calls-> Ord.compare; Main.old -calls-> Ord.compare |
| `b.n` of `class Box(using val n: Int)` is Box's member, not another class's `n` | `class-using-val` | – | **no**: no Main.run -reads-> Box.n |
| `c.circumference` with the extension defined in the enclosing object is that one | `extension-defined-in-scope` | – | **no**: no Main.run -calls-> Main.circumference |
| `r.name` in an object extending the trait that defines the extension is that extension | `extension-inherited` | – | **no**: no Main.run -calls-> RepoOps.name |
| `r.describe` is the extension of the imported object, not of another object with the same extension | `extension-imported` | – | **no**: no Main.run -calls-> Ops.describe |
| of two imports of an extension `tag`, the named one wins over the wildcard one | `extension-named-import-over-wildcard` | – | **no**: no Main.run -calls-> Named.tag |
| `1.safeMod(2)` is the extension of the given instance in scope, not of an unrelated object | `extension-in-given-in-scope` | – | **no**: no Main.run -calls-> IntOps.safeMod |
| `r.label` is the extension of the companion of Repo, never of an object not in reach | `extension-in-implicit-scope` | – | yes |
| `r.title` is the extension of the given in Repo's companion | `extension-in-given-in-implicit-scope` | – | **no**: no Main.run -calls-> Labels.title |
| `area(c)` with c a Circle is the extension written for Circle, not the one for Square | `extension-called-as-method` | – | yes |
| `a < b` on Versions is the imported extension `<`, not that of an unrelated type's object | `extension-operator` | – | **no**: no Main.run -calls-> Ops.< |
| a bare `longest` inside a collective extension is the sibling extension method, not a package-level def of the name | `extension-sibling-call` | – | **no**: no Ops.longestUpper -calls-> Ops.longest |
| `position(ch, n + 1)` inside the extension `position` is the extension itself | `extension-recursive-call` | – | **no**: has Ops.position -calls-> position |
| `e +: b` with b a Box is the `+:` extension whose right parameter is a Box | `extension-right-associative` | – | **no**: no Main.run -calls-> Ops.+: |
| `r.pretty` through an imported `given Conversion[Raw, Rich]` is Rich's pretty, not another class's | `conversion-given` | – | **no**: no Main.run -calls-> Rich.pretty |
| `"a".combine("b")` is the extension of the given for String, not of the given for Int | `extension-in-given-chosen-by-receiver` | – | **no**: no Main.run -calls-> src/app/A.scala:Instances.combine@9 |
| an implicit member of the inner class is passed, not the outer object's implicit of the same type | `implicit-inner-nesting-wins` | – | **no**: no Outer.Inner.run -calls-> Outer.Inner.mine |
| a local named like an outer implicit does not hide it from the implicit search | `implicit-not-hidden-by-nested-name` | – | **no**: no Outer.run -calls-> Outer.tag |
| of two implicits of one type, the one in `object Fmt` wins over the one in its base trait `LowPriority` | `implicit-subclass-priority` | – | **no**: no Main.run -calls-> Fmt.high |
| of two imports of an implicit of one name, the named import's is passed, not the wildcard's | `implicit-named-import-before-wildcard` | – | **no**: no Main.run -calls-> Named.inst |
| A selection of a member Repo lacks is the member of the imported implicit class, not of another implicit class that is not in scope | `scala-implicit-class-view-member` | – | **no**: no Main.run -calls-> Views.RichRepo.pretty |
| `7.safeMod(3)` is the extension member of the given instance imported with `import Givens.given`, not the same-named extension of another class's given in an object not imported | `scala-extension-in-imported-given` | – | **no**: no Main.run -calls-> IntOps.safeMod |

### csharp (442 of 442)

C# Language Specification, 'Namespace and type names', 'Member lookup', 'Extension method invocations'.

Found by: the specification 39, a compiler 22, comparison 6, the grammar 2, the language's own tools 18, a sweep of them 355. With the place it was read in the language's own tools: 390.

| Rule | Case | Versions | Engine |
|---|---|---|---|
| a name is looked up in every namespace around the use | `enclosing-namespace` | all | yes |
| `using N;` makes N's types available | `using` | all | yes |
| `namespace N;` holds the whole file | `file-scoped-namespace` | 10.0+ | yes |
| `using R = N.C;` binds R | `using-alias` | all | yes |
| `using static N.C;` makes C's static members available | `using-static` | all | yes |
| an unqualified name in a class is a member of it | `implicit-this` | all | yes |
| `base.M()` is the base class's M | `base` | all | yes |
| an extension method is called like a member of its `this` parameter's type | `extension` | all | yes |
| the members of a partial type are those of all its parts | `partial` | all | yes |
| `var x = new C();` has type C | `var-new` | all | yes |
| a property's declared type gives its members | `property-type` | all | yes |
| overloads are told apart by the number of arguments | `overload-arity` | all | yes |
| `C.M()` is C's static method | `static-via-class` | all | yes |
| a call through an interface type is the interface's member | `interface-typed` | all | yes |
| a nested type is a member of the type around it | `nested-type` | all | yes |
| `Page<Item>`'s `T Head` is an Item | `generic-argument` | all | yes |
| a `foreach` variable declared with a type has it | `foreach-typed` | all | yes |
| a `foreach (var r in xs)` variable over `List<T>` is a T | `foreach-var` | all | yes |
| `o is T r` binds r as a T | `is-pattern` | all | yes |
| `(T)x` is a T | `cast` | all | yes |
| `x as T` is a T | `as-cast` | all | yes |
| `r?.M()` is r's M | `null-conditional` | all | yes |
| `T r = new();` constructs a T | `target-typed-new` | 9.0+ | yes |
| `await` of a `Task<T>` is a T | `await-task` | all | yes |
| a static property's declared type gives its members | `static-property` | all | yes |
| a call in a lambda's body is the enclosing method's | `lambda-body` | all | yes |
| a method passed by name is a use of it | `method-group` | all | yes |
| a local function is called by its name in the method | `local-function` | all | yes |
| `this.M()` is the class's M | `this` | all | yes |
| an unqualified name in a class is also searched in its base | `inherited` | all | yes |
| `: base(…)` / `: this(…)` call the constructor of the base, or another of the class | `constructor-initializer` | all | yes |
| `using N;` brings the extensions of a namespace written as a block in another directory into sight | `using-block-namespace` | all | yes |
| `new Name(…)` names the type, whatever method of the class around is called `Name` | `new-names-a-type` | all | yes |
| `Maybe.Nothing<T>()` is a member of the static class `Maybe` beside the generic `Maybe<T>` | `generic-namesake` | all | yes |
| a class's primary constructor parameter is a typed name of the class | `primary-constructor` | 12.0+ | yes |
| `global using N;` in one file holds for every file | `global-using` | 10.0+ | yes |
| an extension written for an interface is a member of the classes that implement it | `extension-on-interface` | all | yes |
| an enum member is a member of its enum | `enum-member` | all | yes |
| `new R(…)` constructs a record, which has methods like a class | `record` | 9.0+ | yes |
| an enum member named as a value is a use of its enum | `enum-member-value` | all | yes |
| `x is T`, `x as T` and `catch (T e)` are uses of T | `is-as-catch` | all | yes |
| a type is told from its generic namesake by the type arguments written | `type-by-arity` | all | yes |
| `List<string>` is never a project class `List` that takes no type argument | `generic-use-is-no-plain-type` | all | yes |
| a call written with more type arguments than any method of the type takes is the extension's | `extension-by-type-arguments` | all | yes |
| the type a local is declared with, and `typeof(T)`, are uses of the type | `local-declared-type` | all | yes |
| what a property's accessor calls is the property's call, not its class's | `property-body-is-the-property` | all | yes |
| a namespace written as a block sees the extensions of the namespaces around it | `block-namespace-sees-outer-extension` | all | yes |
| a brace an `#if` opens and a later `#if` closes hides no member after it | `brace-opened-in-a-directive` | 10.0+ | yes |
| a local assigned a member read is what the member holds | `local-from-member-read` | all | yes |
| `new T { … }` with no argument list calls the constructor that takes none | `initializer-without-arguments` | all | yes |
| a partial type's constructors are those of every file that declares it | `partial-type-constructor` | all | yes |
| `new T[n]` is a use of T | `array-creation-type` | – | yes |
| in a generic method a name of its type parameters is that parameter, not a type of the namespace | `method-type-parameter-first` | – | yes |
| a nested type of a base class is named without its outer type in the derived class | `nested-type-of-a-base` | – | yes |
| a type of the namespace the use is in comes before one a `using` imports | `namespace-type-before-using` | – | yes |
| an alias a `using` declares comes before a type of the same name another `using` imports | `using-alias-before-using-namespace` | – | yes |
| a `using` written inside a namespace block holds only inside it | `using-inside-a-namespace-block` | – | yes |
| a local or a parameter of a name hides the member of that name | `local-hides-member` | – | yes |
| a member of the derived class hides one of its name in the base | `derived-member-hides-base` | – | yes |
| `Color.White` where a property `Color Color` is in scope is the type's static member | `color-color` | – | yes |
| an instance method that fits comes before an extension method of its name | `instance-method-before-extension` | – | yes |
| of extensions in sight, those of the closest enclosing namespace are the candidates | `closest-extension-namespace` | – | yes |
| an extension of a namespace neither around the use nor imported is not in sight | `extension-needs-its-namespace` | – | yes |
| of two overloads that take the argument, the one whose parameter is its type is called | `overload-exact-type` | – | yes |
| an overload all of whose parameters have arguments is better than one that needs a default | `overload-without-defaults` | – | yes |
| an overload applicable in its normal form is better than a `params` one in its expanded form | `overload-normal-before-params` | – | yes |
| a named argument picks the overload that has a parameter of that name | `overload-by-argument-name` | – | yes |
| of two candidates with the same parameter types, the one that is not generic is better | `overload-non-generic-first` | – | yes |
| a member of a base of the base class is a member of the class | `inherited-from-a-grandparent` | – | yes |
| `Outer.Inner` names the nested type | `qualified-nested-type` | – | yes |
| an argument declared with exactly a parameter's type picks that overload over one taking another constructed type | `identity-conversion-overload` | – | yes |
| an extension method called in the middle of a chain gives its result, which the next extension is called on | `extension-result-in-a-chain` | – | yes |
| a namespace and a generic type share a name: `Result.Item` goes through the namespace, `Result<int>` is the type | `namespace-and-generic-type-of-one-name` | – | yes |
| a lambda parameter of a name hides a local of the method around, inside the lambda | `lambda-parameter-hides-local` | – | yes |
| a local declared in one switch section is in scope in a later section, and hides a field of its name | `switch-section-local-scope` | – | yes |
| a private member of a base is not accessible in a derived class outside it, so a bare name is the member of the class around | `inaccessible-base-member-skipped` | – | yes |
| a private member that hides an inherited one hides it only inside its own class: a further derived class names the base's | `inaccessible-hider-hides-nothing` | – | yes |
| a private nested type of a base class is not a meaning of a type name in the derived class: the namespace's type is | `inaccessible-nested-type-of-a-base` | – | yes |
| a derived method hides base methods of the same signature only: a base overload of another signature is still called | `derived-overload-of-another-signature` | – | yes |
| a class's type parameter hides a namespace type of its name in the class, and only there | `class-type-parameter-hides-type` | – | yes |
| a base class's type parameter is no name in a derived class: `T` there is the namespace's type | `type-parameter-scope-ends-with-its-class` | – | yes |
| a local's scope ends with its block or its `for`: after it the name is the field again | `local-scope-ends-with-its-block` | – | yes |
| a local of a name hides the field of that name in its whole block, its own declarator included | `local-hides-field-in-its-block` | – | yes |
| where a type is written, a field of the same name is ignored | `field-named-like-a-type-is-no-type` | – | yes |
| a member of a nested type hides every overload of the outer type's of its name: `F(1)` is the inner `F(long)`, not the outer `F(int)` | `inner-member-hides-outer-overloads` | – | yes |
| an interface's `new` member hides the base interface's of its signature for a value typed by the derived interface | `interface-member-hides-base-interface-member` | – | yes |
| inside a namespace, `Sub` is its nested namespace, not a global type of that name | `namespace-before-outer-type` | – | yes |
| `global::Item` is the global namespace's type, `Item` the one of the namespace around | `global-alias-qualifier` | – | yes |
| `using L = Lib;` makes `L.Repo` the type of Lib, though `using Other;` imports another Repo | `using-alias-of-a-namespace` | – | yes |
| `G<int>.H` is the type nested in G, not the namespace's `H` | `nested-type-of-a-constructed-type` | – | yes |
| a name in a type's base list is looked up outside the type: an inherited nested type is not a meaning | `base-list-ignores-inherited-nested-types` | – | yes |
| a member of a value typed by a type parameter is a member of its constraint (interface or base class) | `type-parameter-constraint-member` | – | yes |
| `[Cache]` names the attribute class `CacheAttribute`, not a class `Cache` that is no attribute | `attribute-suffix` | – | yes |
| a local declared in a local function hides a local of the method around, inside the function only | `local-function-local-hides-outer-local` | – | yes |
| in a `set` accessor `value` is the property's implicit parameter, not a field of that name | `setter-value-hides-field` | – | yes |
| a `using static N.Outer;` makes the nested type Inner a name of the file | `using-static-nested-type` | – | yes |
| an explicit interface implementation `void I.M()` is no member of its class by name: `M()` in the class means the inherited `B.M` | `explicit-interface-impl-not-found-by-name` | – | yes |
| a local function hides a method of its name throughout its block, including a call written before its declaration | `local-function-hides-method-in-whole-block` | – | yes |
| `if (o is Box x)` declares x for the if statement only: inside it x is the local, after it x is the field | `csharp-pattern-variable-if-scope` | – | yes |
| `Make(out var x);` declares x in the enclosing block: a later `x.Open()` is the local, not the field x | `csharp-out-variable-block-scope` | – | yes |
| a type of the global namespace is visible from every namespace | `global-namespace-type` | – | yes |
| the usings of a compilation unit have no effect on another | `using-is-per-file` | – | yes |
| a namespace declared in several files is one: its types are visible before a `using`'s | `namespace-open-ended` | – | yes |
| a `using` alias names a namespace, and `R.Repo` is that namespace's type | `alias-to-namespace` | – | yes |
| a using alias is hidden by a type of the same name in a nested namespace | `alias-hidden-by-namespace-member` | – | yes |
| an alias of an inner namespace body hides one of the same name of the file, which holds elsewhere | `alias-innermost-first` | – | yes |
| each part of a partial type sees the aliases of its own namespace body | `alias-per-partial-part` | – | yes |
| a using alias of a closed constructed type is that type | `alias-closed-generic` | – | yes |
| `using N;` imports no namespace of N: `Inner.Part` is the global Inner | `using-does-not-import-namespaces` | – | yes |
| a using of the inner namespace body comes before a type of the namespace around | `inner-using-before-outer-type` | – | yes |
| `using static C;` makes C's extension methods callable as extensions | `using-static-extension` | – | yes |
| `using static T;` imports what T declares, not what its bases declare | `using-static-not-inherited` | – | yes |
| `global::Repo` is the type of the global namespace, not the one of the namespace around | `global-qualifier` | – | yes |
| `S::Repo` looks S up only as an alias, never as the type S of the namespace | `alias-qualifier` | – | yes |
| `global.Tool` is the alias named global; `global::Tool` is still the global namespace's | `alias-named-global` | – | yes |
| a `using` after a file-scoped `namespace App.Sub;` is read before a type of the namespace App around it | `file-scoped-using-before-outer-namespace` | 10– | yes |
| an alias is the type it names as the qualifier of a static call and in `new` | `using-alias-as-qualifier` | – | yes |
| `using static T;` imports T's static fields and properties as simple names | `using-static-fields-and-properties` | 6– | yes |
| a member of the enclosing class comes before a name imported by `using static` | `using-static-hidden-by-own-member` | 6– | yes |
| `using static Lib.Mode;` makes Mode's members simple names: `Fast` is Mode.Fast, not Other.Fast | `using-static-enum-members` | – | yes |
| the keyword `string` is System.String whatever a project type is named `String`; the name `String` is the project's | `keyword-alias-is-system-type` | – | yes |
| a tuple's element is its field by element name or by ItemN, each with its own type | `tuple-element-names` | – | yes |
| `S?` is Nullable<S>: its `.Value` and the `?.` operand are S, whose members are the ones used | `nullable-value-type-members` | – | yes |
| a nested type named inside a generic class is that class's, written without type arguments | `generic-outer-nested-type` | – | yes |
| `Box<int>.Make()` is the static member of the generic Box, `Box.Make()` of the non-generic one: the type arguments tell them apart in an expression too | `static-member-of-a-constructed-type` | – | yes |
| `typeof(Pair<,>)` names the unbound generic type with as many type parameters as there are commas plus one | `typeof-unbound-generic-arity` | – | yes |
| the types a `where` clause names are uses of those types | `constraint-names-are-uses` | – | yes |
| in a generic class a name of its type parameters is that parameter, not a type of the namespace | `class-type-parameter-first` | – | yes |
| a value of a type parameter has the members of the type its constraint names | `type-parameter-constraint-members` | – | yes |
| `T?` on a reference type is the type T: the annotation changes no meaning | `nullable-reference-annotation` | – | yes |
| an argument converts implicitly to a base class: only the overload taking it applies | `overload-base-conversion` | – | yes |
| an argument converts implicitly to an interface its class implements | `overload-interface-conversion` | – | yes |
| of two parameter types the argument converts to, the more derived one is better | `overload-more-derived-parameter` | – | yes |
| an int variable or constant converts implicitly to long, never to string | `overload-numeric-conversion` | – | yes |
| an int constant in range converts implicitly to byte | `overload-constant-conversion` | – | yes |
| the literal null converts to a reference type, never to a non-nullable value type | `overload-null-literal` | – | yes |
| a value of a type parameter converts implicitly to its effective base class | `overload-type-parameter-bound` | – | yes |
| a lambda's untyped parameter has the type of the declared delegate it is assigned to | `lambda-parameter-from-declared-delegate` | – | yes |
| a lambda passed as an argument takes its parameter types from the delegate type of the parameter | `lambda-parameter-from-method-parameter` | – | yes |
| a lambda is compatible only with a delegate with as many parameters as it | `overload-by-lambda-arity` | – | yes |
| a method group converted to a delegate is the overload applicable to the delegate's parameter types | `method-group-picks-overload-by-delegate` | – | yes |
| an extension method named through an instance is a method group that converts to a delegate | `method-group-extension` | – | yes |
| a method group converted to a delegate is the overload applicable to the delegate's parameter types (passed as an argument) | `method-group-overload-by-delegate-roslyn` | – | yes |
| the types a generic method's `where` clause names are uses of those types | `generic-method-constraint-is-a-use` | – | yes |
| an extension method written for a base class is called on a value of a derived class; one written for a sibling class is not | `extension-on-base-class` | – | yes |
| an extension written for `this string` is called on a string, one written for `this int` on an int | `extension-on-predefined-type` | – | yes |
| calling a parameter of a declared delegate type gives the delegate's return type | `delegate-invocation-result` | – | yes |
| `xs[0].M()` on an `Item[]` is Item's M | `array-element-type` | – | yes |
| `new Handler(OnData)` is a use of the OnData overload that takes the delegate's parameter type | `delegate-creation-method-group` | – | yes |
| `Func<Item,int> f = x => x.Weigh();` has x of type Item | `lambda-parameter-from-generic-delegate` | – | yes |
| `(Op)Inc` is a use of the Inc overload that takes Op's parameter type | `cast-method-group-to-delegate` | – | yes |
| members of `t` typed `T : IShape, ISized`, `T : Node` (member of its base) and `T : U` with `U : IShape` are the constraints' members | `type-parameter-several-constraints` | – | yes |
| `Write(i)` with an int variable is the overload taking `int?`, not the one taking string | `overload-nullable-conversion` | – | yes |
| `Write(0)` is the overload taking the enum, not the one taking string | `overload-enum-zero-literal` | – | yes |
| `Write(s)` with a struct is the overload taking the interface the struct implements, not the one taking string | `overload-boxing-conversion` | – | yes |
| `Write(ds)` with a `Dog[]` is the overload taking `Animal[]`, not the one taking string | `overload-array-covariance` | – | yes |
| `Write(b)` with an IBar (IBar : IFoo) is the overload taking IFoo, not the one taking string | `overload-base-interface-conversion` | – | yes |
| a base class written with type arguments gives its members, with each type parameter replaced by the argument written | `generic-base-substitution` | – | yes |
| the interfaces of a partial type are the union of those each part names | `partial-interface-lists-union` | – | yes |
| of the methods applicable to a call, those declared in a base type of another candidate's type are dropped, even a better fit | `applicable-derived-method-hides-base` | – | yes |
| a nested type declared with `new` hides a member of a base class of its outer type, for `Derived.M.F()` | `nested-type-hides-base-member` | – | yes |
| a bare name in a nested class is a member of the nested class, with its bases, before a member of the class around it | `nested-bare-name-outer-then-inherited` | – | yes |
| inside a generic class its generic nested type is named without the outer's type arguments, before a type of the namespace of that name | `nested-generic-type-unqualified` | – | yes |
| the value of a constant is read by a simple name or a member access, in another constant's expression too | `constant-reads-constant` | – | yes |
| one declaration of several fields declares each as its own member | `multi-declarator-field` | – | yes |
| a variable initializer is bound in the class: its names are members of the class before a `using static` import | `field-initializer-uses` | – | yes |
| the expanded form of a params method is not considered when a method of that very signature is declared | `params-expanded-form-yields-to-declared` | – | yes |
| a default argument is an expression of the method's own scope | `default-argument-constant` | – | yes |
| an `out` argument given as `out var x` is a local of the parameter's type | `out-variable-type` | – | yes |
| a non-virtual method is the one of the static type of the receiver, hiding or not | `static-type-picks-hidden-method` | – | yes |
| a call of a virtual method is bound to the declaration of the receiver's static type, an override or a hiding `new virtual` | `override-call-binds-to-override` | – | yes |
| a call of a partial method is a use of the one method its two parts declare | `partial-method-call` | – | yes |
| an extension method is the same method called as `Ext.M(x)`, and its first parameter may be an array type | `extension-static-and-array-receiver` | – | yes |
| a method written `IFoo.Bar` is not the class's member `Bar`: `c.Bar()` is the public one, `((IFoo)c).Bar()` the interface's | `explicit-interface-member-is-no-class-member` | – | yes |
| a property of the derived class hides the base's for reading and writing alike; a cast reaches the base's | `cast-reaches-hidden-property` | – | yes |
| `base.X` and `base.X = v` in an overriding property are the base property's reads and writes | `base-property-access` | – | yes |
| an auto-property is written in the constructor and read by its name; its initializer is bound in the class | `auto-property-use` | – | yes |
| a method group attached to an event with `+=` or `new Handler(m)` is a use of the method | `method-group-event-subscription` | – | yes |
| an element access is a use of the indexer picked by the arguments, for reading or writing | `indexer-use` | – | yes |
| `base[i]` in an overriding indexer is the inherited indexer | `base-indexer-access` | – | yes |
| an operator expression is a use of the user-defined operator of its operand types, also one a base class declares | `user-defined-operator` | – | yes |
| an implicit or explicit conversion between a class and another type is a use of the conversion operator | `conversion-operator` | – | yes |
| a constructor with no initializer calls the base class's parameterless constructor | `implicit-base-constructor` | – | yes |
| the parameters of a constructor are names of its initializer, before the fields | `constructor-initializer-parameter-hides-field` | – | yes |
| the variable of a `foreach` over an iterator method is the iterator's yield type | `foreach-over-iterator` | – | yes |
| an `override` method is excluded from member lookup, so `d.M(1)` picks the derived class's own applicable `M(double)` over its override `M(int)` | `override-is-no-candidate` | – | yes |
| `Put(ref x)` is the overload whose parameter is a reference parameter, not the value one | `overload-by-ref-kind` | – | yes |
| `t.Foo()` with `T : U` and `U : IFoo` is IFoo's member | `constraint-through-type-parameter` | – | yes |
| `t.Describe()` with `T : IFoo` is the extension written for IFoo | `extension-on-constrained-type-parameter` | – | yes |
| a bare name in a part that names no base is a member of the base another part names, before a type's member of that name elsewhere | `partial-base-in-other-part` | – | yes |
| `a += b`, `a++`, `-a` and `a && b` call the operator methods of the operand's class | `operator-forms-use-the-operator` | – | yes |
| `o.secret` and `Shared()` in a nested class are the containing class's private field and static method, not a same-named member of another class | `nested-type-reaches-private-of-container` | – | yes |
| `await j` where j's type declares GetAwaiter is a call of that type's GetAwaiter, not another type's | `await-getawaiter-pattern` | – | yes |
| `foreach (var i in b)` over a type with a GetEnumerator method calls it, and `i.V` is the field of the type of Cursor.Current | `foreach-getenumerator-pattern` | – | yes |
| inside a set accessor `value` is the implicit parameter of the property's type, not a field of that name | `setter-value-parameter` | – | yes |
| a nested generic class's type parameter named like the outer's is the nested one: members asked of it are those of its own constraint | `nested-type-parameter-hides-outer` | – | yes |
| M(1, 2) calls M(int, int) rather than the expanded form of M(params int[]) | `params-normal-form-before-expanded` | – | yes |
| a field named like a base method, invoked, is no candidate: the call is the base class's method | `non-invocable-member-does-not-hide-method` | – | yes |
| `await foreach (var x in b)` calls the GetAsyncEnumerator the type of b declares, and x has the Current type of what it returns | `await-foreach-pattern` | – | yes |
| `checked(a + b)` uses `operator checked +`, `unchecked(a + b)` the plain `operator +` | `checked-operator` | 11– | yes |
| `l[^1]` is a use of the int indexer of l's type and of its Count | `implicit-index-support` | 8– | yes |
| `new C { X = …, N = 1 }` writes C.X and C.N, the members of C, not names of the surrounding scope | `object-initializer-member` | – | yes |
| the members of a partial struct are those of all its parts | `partial-struct` | – | yes |
| a base list names a class (inherits) and interfaces (implements); a struct names only interfaces | `class-and-interfaces-in-a-base-list` | – | yes |
| a struct's own override of ToString is what `s.ToString()` means | `struct-overrides-a-valuetype-member` | – | yes |
| `new S()` of a struct without a parameterless constructor is the implicit one; a constructor with parameters is not called | `struct-default-constructor` | – | yes |
| a member asked of a type parameter is a member of its interface constraint | `constraint-interface-member` | – | yes |
| the initializer of a static field of a struct names the struct's members | `struct-static-field-initializer` | – | yes |
| an element of an array is of the array's element type, whatever the rank and nesting | `array-element-access` | – | yes |
| an extension written for an array type applies to values of that array type | `extension-on-array-type` | – | yes |
| `new T[n]` is an array of T; its elements are T | `array-creation-element` | – | yes |
| a range index on an array gives an array of the same element type | `array-slice-keeps-the-array-type` | 8.0– | yes |
| a `foreach` over an array of T gives T | `array-foreach-element` | – | yes |
| a member of a base interface is a member of the derived interface | `interface-inherited-member` | – | yes |
| a member inherited from a constructed interface has its type parameters replaced by the type arguments | `interface-inherited-generic-member` | – | yes |
| an extension written for an interface applies to values of the interfaces derived from it | `extension-on-base-interface` | – | yes |
| an explicit implementation of an inherited member is qualified by the interface that declares it, not the derived one | `explicit-implementation-names-the-declaring-interface` | – | yes |
| a member a derived interface declares hides the base interface's member of its name | `interface-member-hides-base` | – | yes |
| a member hidden on any access path is hidden on all of them | `interface-hidden-on-every-path` | – | yes |
| the members of unrelated base interfaces are all candidates of an invocation | `interface-overloads-of-two-bases` | – | yes |
| a default method of an interface names the members of its base interfaces by their simple names | `interface-default-method-names-base-member` | 8.0– | yes |
| the members of a partial interface are those of all its parts | `partial-interface` | – | yes |
| a static member of an interface is named through the interface | `interface-static-member` | 8.0– | yes |
| a type nested in an interface is a member of the interface, named through it | `interface-nested-type` | 8.0– | yes |
| `base.M()` binds to the member of the base class, never to the interface member it implements | `base-call-reaches-the-class-member` | – | yes |
| the interface in an explicit implementation's qualified name is the one the name means in that scope | `explicit-implementation-names-its-interface` | – | yes |
| an explicit interface member implementation is reached through the interface, never the class | `explicit-implementation-through-the-interface` | – | yes |
| the body of an explicit interface member implementation sees the members of its class by their simple names | `explicit-implementation-body` | – | yes |
| a public member of a base class implements an interface the derived class lists; a derived `new` member does not take its place | `interface-mapping-through-a-base-class` | – | yes |
| a member declared `new` hides the base member: calls through the base do not reach it | `new-member-overrides-nothing` | – | yes |
| one public member implements the same-named members of every interface the class lists | `interface-mapping-one-member-for-two-interfaces` | – | yes |
| a class that lists an inherited interface again maps it afresh: onto its own public member | `interface-reimplementation` | – | yes |
| the integral type name of an enum is a type name, looked up like any other | `enum-underlying-type-name` | – | yes |
| an enum member's initializer names the other members of its enum by their simple names, before a type of the same name around | `enum-member-initializer` | – | yes |
| an enum member has the type of its enum: an extension of the enum applies to it | `extension-on-enum-value` | – | yes |
| a generic delegate type is named by its arity; type arguments give its parameter types | `generic-delegate-type` | – | yes |
| `d.Invoke(…)` is the delegate type's Invoke, not a method of another type | `delegate-invoke-member` | – | yes |
| `new D(x.M)` names the method M of x's type | `delegate-creation-names-a-method` | – | yes |
| a parameter of delegate type named like a method is what `name(args)` invokes | `delegate-local-hides-method` | – | yes |
| invoking a field of delegate type is not a call of a method of its name | `delegate-field-invocation` | – | yes |
| a delegate declaration's parameter and return types are uses of the types they name, the enclosing class's nested type before a namespace type | `delegate-signature-types` | – | yes |
| an extension written for a delegate type applies to a value of that delegate type | `extension-on-delegate` | – | yes |
| `Op o = Target;` names the method Target; it is an indirect use | `method-group-to-delegate` | – | yes |
| `b.Current` on an IBox is IBox.Current, and the call on its result is the interface property's type's | `interface-property-access` | – | yes |
| `var xs = new[] { new Seen() }; xs[0].Mark()` is Seen.Mark | `implicit-array-element` | – | yes |
| `c.Bump()` on a Counter variable is the extension written `this ref Counter` | `extension-on-ref-struct-receiver` | 7.2– | yes |
| T.Create() with T : IMake binds to IMake.Create, not Maker.Create or Other.Create | `csharp-interface-static-abstract-through-type-parameter` | 11– | yes |
| g.Hi() on an IGreet-typed local binds to IGreet.Hi (the default body), not to Plain2.Hi | `csharp-interface-default-method-via-interface` | 8– | yes |
| b.Get() on IBox<int> binds to the interface member IBox.Get, not to the class's explicit implementations | `csharp-interface-two-closed-generic-implementations` | – | yes |
| when a name is invoked, a member of the derived type that is not invocable does not hide the base's method of that name | `invoked-name-skips-non-invocable` | – | yes |
| a name written with K type arguments names only the methods with K type parameters | `generic-method-by-type-arguments` | – | yes |
| from a nested type a bare name is looked up in each enclosing type in turn, so an outer type's static member is in sight | `nested-type-sees-outer-static` | – | yes |
| a parenthesized expression has the meaning of the expression inside | `parenthesized-receiver` | – | yes |
| `T.M()` with a type parameter constrained by an interface with a static abstract member names that interface's member | `static-abstract-through-type-parameter` | 11– | yes |
| after `a?.b` the dependent accesses `.c()` are members of the type of `a.b` | `null-conditional-dependent-access` | – | yes |
| an indexer access picks, among the indexers of the type, the one applicable to the arguments | `indexer-by-argument` | – | yes |
| `a?[i]` is an indexer access on a, and what follows it is a member of the indexer's type | `null-conditional-element-access` | – | yes |
| `base[i]` is an indexer access on the base class | `base-indexer` | – | yes |
| an object initializer's member name is a member of the created type, written | `object-initializer-targets` | – | yes |
| a nested object initializer's names are members of the type of the field or property it initializes | `nested-object-initializer` | – | yes |
| each element of a collection initializer calls the Add method of the collection | `collection-initializer-add` | – | yes |
| `typeof(T)` names the type the type-name lookup finds | `typeof-names-a-type` | – | yes |
| `default(T)` names the type the type-name lookup finds | `default-expression-names-a-type` | – | yes |
| `nameof(T.M)` binds its named entity by the rules of simple names and member access | `nameof-names-its-target` | – | yes |
| `v++` calls the user-defined operator ++ of the operand's type | `increment-calls-operator` | – | yes |
| `await t` is `t.GetAwaiter().GetResult()`: a member of the awaited value is a member of GetResult's type | `await-custom-awaitable` | – | yes |
| a switch expression arm's declaration pattern binds a variable of the type it names | `switch-expression-type-pattern` | – | yes |
| among the operators of one name, the one whose parameters fit the operand types is called | `operator-by-operand-types` | – | yes |
| `-a` calls the user-defined unary operator of its operand's type | `unary-operator` | – | yes |
| `a ?? b` has the type of a (its underlying type when nullable), so a member of it is a member of that type | `coalesce-type` | – | yes |
| an `out var` declared in an argument list has the declared type of the parameter | `out-variable-declaration` | – | yes |
| a variable declared by `var (a, b) = ...` has the type of its tuple element | `deconstruction-variable-types` | – | yes |
| `c ? x : y` has the type of its arms, so a member of it is a member of that type | `conditional-type` | – | yes |
| `x.P = v` assigns the property or field the member lookup finds | `simple-assignment-writes-member` | – | yes |
| `a += b` is `a = a + b`: it calls the user-defined operator + | `compound-assignment-uses-operator` | – | yes |
| `e += h` adds to the event the lookup finds and `h` is the method its group names | `event-assignment` | – | yes |
| a deconstructing assignment calls the Deconstruct method of the right side's type | `deconstruction-calls-deconstruct` | – | yes |
| the Deconstruct overload is the one with as many out parameters as the left side has variables | `deconstruct-overload-by-count` | – | yes |
| a type with no Deconstruct member is deconstructed by an extension method | `deconstruct-extension` | – | yes |
| a member named in a `with` initializer is a member of the type of the copied value, and the result has that type | `with-expression-members` | 9– | yes |
| a lambda parameter may shadow a local of the enclosing method: inside the lambda the name is the parameter, typed as written | `lambda-parameter-shadows-enclosing-local` | 8– | yes |
| alias::Type.Member: the alias names a namespace, so Type is that namespace's, not another namespace's type of the same name | `qualified-alias-member-access` | – | yes |
| await of a value whose GetAwaiter is an extension method: the call is a use of the extension and the result has the type GetResult returns | `await-extension-get-awaiter` | – | yes |
| a cast (T)s with a user-defined explicit conversion operator in T calls that operator, not that of another type | `cast-calls-explicit-conversion` | – | yes |
| a + b on Money? operands calls Money's operator+ (lifted), not another struct's | `lifted-user-operator` | – | yes |
| an indexer initializer `new Bag { ["x"] = 1 }` names the indexer of the created type | `object-initializer-indexer` | – | yes |
| an operator is found in the base class of the operand's type | `operator-of-base-class` | – | yes |
| `a && b` on a type with operator true/false and & calls operator false and operator &, not operator \| | `conditional-logical-operator` | – | yes |
| `var (a, b) = p;` calls Deconstruct of the type of p | `deconstruction-declaration` | – | yes |
| if (f) with a struct declaring operator true calls it | `cs-operator-true-condition` | – | yes |
| a != b calls operator != of the operand type | `cs-operator-not-equals` | – | yes |
| b << 2 calls operator << not >> | `cs-operator-shift` | – | yes |
| checked(a + b) calls operator checked +, unchecked(a + b) the plain operator + | `cs-checked-operator` | 11– | yes |
| a + b on T : IAdd<T> calls IAdd.operator +, not the implementation | `cs-static-abstract-operator-typeparam` | 11– | yes |
| s?.Value() / s?.P with S? s are members of S | `cs-null-conditional-nullable-struct` | – | yes |
| b[^1] reads Bag.Count and the int indexer; b[1..] calls Bag.Slice | `cs-implicit-index-range-support` | – | yes |
| p switch { { X: 0 } => ... } reads Pt.X | `cs-property-pattern-member` | – | yes |
| the deconstruction variable of foreach calls the element type's Deconstruct | `cs-foreach-deconstruct` | – | yes |
| `a + b` with a user-defined operator is a call of that operator declaration of the operand's type, not another type's | `operator-use-is-a-call` | – | yes |
| `a += b` is an overload use of operator `+` of a's type | `operator-compound-assignment` | – | yes |
| `-x` is a call of the unary operator of x's type | `operator-unary` | – | yes |
| a binary operator is also looked for in the type of the right operand | `operator-from-the-second-operand` | – | yes |
| an operator declared in a base class is a candidate for the derived type | `operator-of-a-base-class` | – | yes |
| if an operator of T is applicable, those of its base classes are not candidates | `operator-of-the-derived-type-first` | – | yes |
| `a == b` and `a != b` are calls of the type's own `==` and `!=` | `operator-equality` | – | yes |
| a cast `(T)x` is a use of the user-defined conversion operator that converts to T | `conversion-operator-cast` | – | yes |
| a method of the most derived type that is applicable removes the base's methods from the candidates, even when a base method is the better match | `derived-applicable-method-hides-base` | – | yes |
| a call through a receiver of the derived type is the override, and its result has the override's (covariant) return type | `override-called-through-its-type` | 9– | yes |
| an instance method of the name that does not take the arguments does not stop the search: the extension that does is called | `extension-when-the-instance-method-is-inapplicable` | – | yes |
| of the extensions of one namespace, overload resolution chooses by the type of the first parameter: the one written for the more derived type | `extension-better-this-type` | – | yes |
| an extension declared in a namespace comes before one the namespace imports with `using`, which comes before the enclosing namespace's | `extension-declared-before-imported` | – | yes |
| an extension is eligible only if an identity, reference or boxing conversion leads from the receiver to its first parameter: an `int` receiver does not reach a `long` one | `extension-receiver-conversion` | – | yes |
| a call written with type arguments takes only generic methods with that many type parameters; one written without them prefers the non-generic | `type-argument-list-picks-the-generic` | – | yes |
| the type arguments of a generic method are inferred from the arguments: the result is the argument's type | `inferred-generic-result` | – | yes |
| a call through a value does not consider static overloads and one through a type does not consider instance ones, even when they fit better | `receiver-decides-static-or-instance` | – | yes |
| a generic method whose inferred type arguments do not satisfy their constraints is not applicable | `generic-constraint-excludes-candidate` | – | yes |
| a value argument takes the value parameter where an `in` one fits too; an `in` argument only the `in` parameter | `overload-value-over-in` | – | yes |
| of two `params` candidates applicable only in the expanded form with the same parameter types, the one with more declared parameters (fewer elements in the array) is better | `overload-params-more-declared-parameters` | – | yes |
| of generic candidates with the same parameter types after inference, the one declared with the more specific parameter type is better | `overload-more-specific-generic` | – | yes |
| a `null` argument picks the parameter whose type converts to the other's | `overload-null-takes-the-more-specific` | – | yes |
| when substituting the type arguments of a generic class makes two overloads identical, the one declared with the more specific parameter type is chosen | `generic-class-overload-original-signature` | – | yes |
| an element access selects among the indexers of the receiver's type by overload resolution | `indexer-overload` | – | yes |
| calling a value of a delegate type invokes that delegate type | `delegate-invocation` | – | yes |
| where a method named `nameof` is in scope the call is a call of it, otherwise `nameof(X)` names X | `nameof-method-in-scope` | – | yes |
| a deconstruction calls the `Deconstruct` method of the type, and each new variable has the type of its out parameter | `deconstruct-method-and-element-types` | – | yes |
| a type with no `Deconstruct` method is deconstructed by an extension method of that name | `deconstruct-extension-method` | – | yes |
| a tuple deconstructs into its elements, each with its element type | `deconstruct-tuple-types` | – | yes |
| in `a?.b?.M()` and `a?.F().M()` each member is looked up in the type of the part before it | `null-conditional-chain` | – | yes |
| a parameter of an anonymous function written with its type has that type in the body | `lambda-explicit-parameter-type` | – | yes |
| the parameter of an anonymous function hides a field of its name in the body only | `lambda-parameter-hides-member` | – | yes |
| a name in the body of an anonymous function that is no parameter of it is looked up outward: an outer local hides a field | `lambda-uses-outer-local` | – | yes |
| two or more parameters named `_` are discards that name nothing; a single `_` is a parameter | `lambda-discard-parameters` | 9– | yes |
| the range variable of a `from` clause has the element type of the source and hides a field of its name in the whole query | `query-range-variable` | – | yes |
| `from T x in e` gives the range variable the type T | `query-explicit-range-type` | – | yes |
| a `let` variable has the type of its expression, a second `from` ranges over the elements of its expression, and earlier range variables stay in scope | `query-let-and-second-from` | – | yes |
| `join` ranges over its source and compares keys of the two range variables; a continuation `into g` ranges over the groups | `query-join-and-continuation` | – | yes |
| a query clause is a call of the source's method of that name (`where` is `Where`, `select` is `Select`), found as any method, an instance one before an extension; its lambdas take their parameter types from it | `query-pattern-methods` | – | yes |
| a private method of the derived type is not a candidate from outside it; the accessible base method is called | `inaccessible-method-not-candidate` | – | yes |
| t.Draw() with T : IShape is IShape.Draw | `type-parameter-receiver-constraint` | – | yes |
| a + b on T : IAdd<T> is a use of IAdd.operator+, not of the implementing class's operator | `static-abstract-operator-via-constraint` | 11– | yes |
| `if (s.TryGet(out var n)) n.Show();` is Num.Show | `out-var-has-parameter-type` | – | yes |
| `from x in s where .. orderby a, b select x` calls Where, OrderBy and ThenBy, and no Select | `query-trivial-select-omitted` | – | yes |
| x + y inside checked(...) is the `operator checked +`, inside unchecked(...) the plain `operator +` | `checked-operator-by-context` | 11– | yes |
| `T.Create()` with `where T : IMake<T>` binds to IMake.Create, never to the Create of an implementing class | `static-abstract-call-on-type-parameter` | 11– | yes |
| in `x => x.Hit()` the `x` is the lambda's parameter (type B), not the enclosing method's local `x` (type A) | `lambda-parameter-hides-outer-local` | 8– | yes |
| a derived class's method of the name that does not take the arguments does not hide the base's that does | `derived-method-not-applicable-base-used` | – | yes |
| a field that is not of a delegate type does not hide a base method of its name when the name is invoked | `non-invocable-member-skipped` | – | yes |
| `var (x, y) = p` is a call of the two-out-parameter Deconstruct, not the three-out one | `deconstruct-by-arity` | – | yes |
| `b?[0].Weight()` calls Weight of the indexer's type | `null-conditional-element-access-member` | – | yes |
| `delegate (Foo f) { f.Go(); }` calls Foo.Go, not the Go of the field f's type | `anonymous-method-parameter-type` | – | yes |
| `c++` is a call of `operator ++` of c's type | `increment-operator-call` | – | yes |
| `x` after `into y` is the field x, not the range variable | `query-continuation-ends-range-variables` | – | yes |
| `First(list).Go()` and `Head(array).Go()` call Foo.Go | `inference-through-interface-and-array` | – | yes |
| `new T("a")` constructs with T(string), not T(int) | `constructor-overload-by-type` | – | yes |
| `a` in the inner lambda is the outer lambda's `Foo a`, not the field a | `nested-lambda-outer-parameter` | – | yes |
| `Step(1)` beside a local function Step is the local function, not the method Step | `local-function-hides-method` | – | yes |
| `Helper()` in a nested class is the enclosing class's static; `Count()` is the nested class's own, not the enclosing one's | `nested-class-calls-enclosing-static` | – | yes |
| the name left of the colon in a property pattern is a field or property of the input type, not of the enclosing class | `property-pattern-member` | 9.0– | yes |
| in `{ Home.City: ... }` Home is a member of the input type and City a member of Home's type | `extended-property-pattern` | 10.0– | yes |
| `p is (var a, var b)` calls the instance Deconstruct of that arity; three subpatterns call the extension Deconstruct | `positional-pattern-deconstruct` | 8.0– | yes |
| `x is B` where B names a type of the namespace and a constant of the class: the type pattern (Roslyn binds the type) | `constant-pattern-before-type` | – | yes |
| `case Limits.Max:` and `case Zero:` read the constants they name | `constant-pattern-case-label` | – | yes |
| `c is var d` gives d the type of c | `var-pattern-input-type` | – | yes |
| `o is Circle or Square` and `o is not Tri` are uses of the three types | `pattern-combinators` | 9.0– | yes |
| a local declared in an inner block hides the field only inside that block | `block-local-scope` | – | yes |
| a `for` variable hides the field of its name only inside the loop | `for-variable-scope` | – | yes |
| a call written before a local function's declaration still means the local function, not the method of the class | `local-function-before-declaration` | – | yes |
| with a class named `var` in scope, `var v = new var();` declares a local of that class | `type-named-var` | – | yes |
| a local declared in one switch section is the name in the other sections too | `switch-block-local-scope` | – | yes |
| `case Circle c when c.R > 0:` binds c in its section only; elsewhere c is the field | `switch-section-pattern-scope` | – | yes |
| after `if (!(o is Foo s)) return;` s is the Foo local; after `while (o is Foo s)` s is the field again | `pattern-variable-leaks-from-if` | – | yes |
| `foreach (var it in bag)` where Bag : IEnumerable<Item> makes it an Item | `foreach-project-ienumerable` | – | yes |
| foreach over a type whose only GetEnumerator is an extension method types the variable by that enumerator's Current | `foreach-extension-getenumerator` | 9.0– | yes |
| the variables of a deconstructing foreach have the types of Deconstruct's out parameters | `foreach-deconstruct` | 7.0– | yes |
| `catch (AppError e) when (e.Code > 0) { e.Log(); }`: e is an AppError in the filter and block, the field e after them | `catch-variable-type` | – | yes |
| `using (var r = new Res())` and `using var r = new Res();` declare r as a Res, hiding the field r | `using-resource-variable` | 8.0– | yes |
| the iteration variable of a foreach is a name of the loop only; after it the name is the member again | `foreach-variable-scope` | – | yes |
| a public GetEnumerator method of the collection type wins over its IEnumerable<T> implementation: the iteration variable is the pattern enumerator's Current | `foreach-pattern-before-interface` | – | yes |
| the iteration variable of an `await foreach` over IAsyncEnumerable<T> is a T | `await-foreach-variable` | – | yes |
| in `var (a, b) = p;` a and b are typed by the out parameters of p's Deconstruct method | `deconstruction-declaration-types` | – | yes |
| `s.TryGet(out var r)` declares r, typed by the out parameter, in the enclosing block; a later `r.Find()` is on that local, not on the field r | `out-var-types-and-hides` | – | yes |
| `if (o is not Repo r) return;` leaves r, a Repo, in scope after the statement, hiding a field r | `is-not-pattern-variable` | – | yes |
| `[Mark]` means `MarkAttribute`, not a non-attribute class `Mark` | `attribute-suffix-omitted` | – | yes |
| `[Help(Topic = ..., Level = ...)]`: the names are members of the attribute class (own or inherited), not of the decorated type | `attribute-named-argument-member` | – | yes |
| `[@Example]` is the class `Example`, `[ExampleAttribute]` is `ExampleAttribute`, though both exist | `attribute-verbatim-name` | – | yes |
| `[Mark]` means the `MarkAttribute` of the namespace its own file imports | `attribute-name-per-file-usings` | – | yes |
| each part of a partial type decorates the type, its attribute name resolved by that part's usings | `attribute-partial-parts-own-usings` | – | yes |
| `[assembly: Stamp]` means the `StampAttribute` of the namespace the file imports (the file is its source) | `assembly-attribute` | – | yes |
| `[return: Mark]`, `[type: Mark]`, `[field: Mark]` and a parameter attribute name the same attribute class, on the declaration they are written on | `attribute-target-specifier` | – | yes |
| `[Limit(Limit)]` on a method or on the class itself: the argument is the class's own constant, not one a `using static` brings | `attribute-argument-scope-member` | – | yes |
| `[Help("x")]` calls `HelpAttribute`'s constructor, not its base attribute's | `attribute-constructor` | – | yes |
| a class `Mark` that is no attribute is not what `[Mark]` means when `MarkAttribute` is declared in an outer namespace | `attribute-lookup-skips-non-attribute` | – | yes |
| typeof(T) and a constant named in an attribute's arguments are uses, from the decorated method, of that type and constant | `csharp-attribute-argument-uses` | – | yes |
| an attribute on a type is looked up in the scope of that type: its nested attribute class hides the outer one of the same name | `attribute-nested-class-shadows-outer` | – | yes |
| an attribute written with a using alias name means the aliased attribute class | `attribute-using-alias` | – | yes |
| a namespace-qualified attribute name finds the suffixed class in that namespace only | `attribute-qualified-name` | – | yes |
| a generic attribute's type arguments choose the class of that arity, not the non-generic class of the same name | `attribute-generic-arity` | 11– | yes |
| a nested deconstruction var (a, (b, c)) = o calls Deconstruct of the type of the outer out parameter, as well as the outer one | `deconstruct-nested` | – | yes |
| (Base a, int n) = (d, 1) gives a the written type Base: a.Go() is Base.Go, not the hiding Derived.Go | `deconstruct-declared-type-wins` | – | yes |
| var (a, b) = p with p a Pair<Item> whose Deconstruct(out T a, out T b) gives a the type Item | `deconstruct-generic-out-types` | – | yes |
| var (_, b) = p picks the two-out Deconstruct and b is typed by its second out parameter | `deconstruct-discard-counts-in-arity` | – | yes |
| (Count, var b) = p writes the field Count of the class and types b by the second out parameter | `deconstruct-mixed-assigns-member` | 10– | yes |
| var (x, y) = d with d : Derived, Derived : Base, calls Base.Deconstruct | `deconstruct-inherited` | – | yes |
| the operator true/false that `a && b` calls are looked up in the type that declares the selected `&`, not in the operand's own type | `operator-true-false-of-the-declaring-type` | – | yes |
| a C# 14 instance compound operator `void operator +=(T)` of the left operand's type is what `a += b` calls, before any static `operator +` (also an inherited one) | `instance-compound-assignment-operator` | 14– | yes |
| a C# 14 instance increment operator `void operator ++()` of the operand's type is what `c++;` calls, before an inherited static `operator ++` | `instance-increment-operator` | 14– | yes |
| an operator declared in an `extension(T)` block is a candidate for `a + b` when the operand types declare none of their own | `extension-block-operator` | 14– | yes |
| an extension operator is tried only after the operand types' own operators found nothing: the type's own `operator +` wins over an extension block's | `own-operator-before-extension-operator` | 14– | yes |
| extension operators are searched scope by scope, the closest namespace first, and the first scope with an applicable one decides | `extension-operator-closest-scope` | 14– | yes |
| `(a, x) == (b, y)` compares element by element: each pair is `==` on the element types, a call of a user-defined `operator ==` of that type | `tuple-equality-calls-element-operator` | – | yes |
| `x is _` binds `_` as a type first: where a type named `_` is in scope it is a type test and a use of that type | `is-underscore-type` | – | yes |
| each element of a deconstruction converts to the written type of its variable, and a user-defined implicit conversion operator is a call: (Target t, int n) = p with Deconstruct(out Item, out int) calls Target.operator Target, not another type's | `deconstruct-element-implicit-conversion` | – | yes |
| a nested variable list against a tuple literal element deconstructs that element's type: (a, (var b, var c)) = (1, o) calls Inner.Deconstruct | `deconstruct-tuple-literal-nested-deconstruct` | 10– | yes |
| Deconstruct is looked up as an instance member of the right side's type: an interface-typed value or a type parameter constrained by the interface calls the interface's Deconstruct | `deconstruct-interface-and-constraint` | – | yes |
| an extension Deconstruct written for a base class applies to a derived value; one written for an unrelated type does not | `deconstruct-extension-on-base-class` | – | yes |
| var (x, y) = this; calls the Deconstruct of the enclosing class and types x by its out parameter | `deconstruct-this-receiver` | – | yes |
| (box.A, box.B) = p writes the fields of box's type, not those of a same-named other type | `deconstruct-assigns-members-of-another-object` | – | yes |
| a name `_` that lookup finds (a field named `_`) is an assignment target, not a discard: (_, var b) = p writes the field | `deconstruct-underscore-field-is-not-a-discard` | 10– | yes |
| foreach (var (n, (i, t)) in xs) over (int, Pair) calls Pair.Deconstruct for the nested list and types t by its out parameter | `deconstruct-foreach-nested` | 10– | yes |
| when the type has an instance Deconstruct of the arity, an extension Deconstruct of the same arity is not chosen: a is typed by the instance's out parameter | `deconstruct-instance-beats-extension` | – | yes |
| a deconstruction used as a value is the tuple of the variables' types, not of the Deconstruct's out types: ((x, n) = p) with Base x gives Item1 of type Base | `deconstruct-expression-value-is-lhs-tuple` | 7– | yes |
| an instance compound operator `void operator +=(T)` is tried only when the left operand is an assignable variable (a field, local, array element); a property or indexer operand is no location, so the static `operator +` is what `p += b` calls | `instance-compound-needs-a-variable` | 14– | yes |
| extension operators are tried whenever the operand types' own operators leave no best candidate, also when they declare operators of that name that are not applicable: `a + b` with only `operator +(Vec, int)` in Vec is the extension `operator +(Vec, Vec)` | `extension-operator-when-own-inapplicable` | 14– | yes |
| a unary operator declared in an `extension(T)` block is a candidate for `-a` when the operand type declares none of its own | `extension-block-unary-operator` | 14– | yes |
| an instance operator `void operator +=(T)` declared in an `extension(T v)` block is what `a += b` calls, before a static extension `operator +` of the same scope | `extension-instance-compound-operator` | 14– | yes |
| the type of `a ?? b` is A when b converts to A, else B when only a converts to B: with a Derived and b a Base the result is a Base, so a member read on it is Base's (not the hiding Derived's) | `coalesce-type-b-when-only-a-converts` | – | yes |
| the type of `c ? x : y` is the best common type of the arms: one arm Derived and the other Base is a Base, so a member read on it is Base's | `conditional-type-best-common-base` | – | yes |
| a property named Value that a base class declares is that property on a derived value, not Nullable<T>.Value | `inherited-value-property` | – | yes |
| x.Member! reads the member: the null-forgiving operator changes neither the binding nor the value | `null-forgiving-member-read` | 8– | yes |
| a member read of what a call gives is a read of that member of the result's type: tokens.Last().Text | `member-read-of-a-call-result` | – | yes |
| a lambda passed to a constructor has the parameter types of the delegate the constructor's parameter is written as | `lambda-parameter-from-constructor-delegate` | – | yes |
| new() { X = v } builds the type its place gives (a parameter, a declared type, the result), and its initializer writes that type's member | `target-typed-new-initializer` | 9– | yes |
| the type arguments a cast writes type the members read on the value: ((Parsed<Opts>)r).Value.Colors is Opts.Colors | `cast-type-arguments-type-members` | – | yes |
| var x = Make<T>()!; is of the type the call gives: the operator changes no type | `null-forgiving-call-result` | 8– | yes |
| an override is no candidate where the type declares another member of the name: Equals(other) written in override Equals(object) is Equals(Token) | `override-is-no-candidate-beside-another` | – | yes |
| an argument declared object converts to no class parameter without a cast: base.Same(obj) is Same(object), not Same(Base) | `object-argument-is-no-project-class` | – | yes |
| an extension method called as the static method it is takes its receiver as the first argument | `extension-called-as-static-method` | – | yes |
| an extension written for another type is no member of a value whose declared type cannot be it | `extension-not-for-the-declared-receiver-type` | – | yes |
| an extension that cannot take the arguments written is not what a call of its name means | `extension-guess-takes-the-arguments` | – | yes |
| a string parameter passed on converts to `object` (a reference conversion), an int one by boxing: `l.Put(s, 1)` is Put(object, int), never the three-parameter Put; `l.Show(n)` is Show(object), never Show(string) | `overload-reference-conversion-to-object` | – | yes |
| `new Body(s, 1)` with a string parameter constructs with Body(object, int): restsharp's `new BodyParameter(body, contentType)` | `constructor-reference-conversion-to-object` | – | yes |
| `o.St.N = 1` with a struct `St` writes St; with a class it does not | `member-of-a-struct-field-writes-the-field` | – | yes |

### rust (299 of 299)

The Rust Reference, 'Names' (name resolution, scopes, paths), 'Method call expressions', 'Field access expressions'.

Found by: the specification 37, a compiler 30, comparison 6, the grammar 3, the language's own tools 15, a sweep of them 208. With the place it was read in the language's own tools: 244.

| Rule | Case | Versions | Engine |
|---|---|---|---|
| `use crate::m::f;` binds f | `use-path` | – | yes |
| `use m::f as g;` binds g | `use-alias` | – | yes |
| `use m::*;` binds m's public names | `glob-import` | – | yes |
| `crate::m::f()` names f by its path | `qualified-path` | – | yes |
| `super::f()` is f of the parent module | `super` | – | yes |
| `pub use a::T;` makes T a name of the re-exporting module | `re-export` | – | yes |
| `T::f()` is an associated function of T | `associated-function` | – | yes |
| a method call on a local is a method of its type | `method-on-local` | – | yes |
| `Self::f()` is the type the impl is for | `self-type` | – | yes |
| `x.f` with no call is the field f, whatever methods are named f | `field-not-method` | – | yes |
| a trait's method is a method of the types that implement it | `trait-method` | – | yes |
| an impl block can be written in another module than the type | `impl-in-another-file` | – | yes |
| a later `let` of the same name is the name from there on | `shadowing` | – | yes |
| the arguments of a macro are expressions like any other | `macro-arguments` | – | yes |
| `E::V(…)` constructs a variant of E | `enum-variant` | – | yes |
| a field's declared type gives its methods | `field-type` | – | yes |
| `f()?` of a `Result<T, E>` is a T | `question-mark` | – | yes |
| `opt.unwrap()` of an `Option<T>` is a T | `option-unwrap` | – | yes |
| `if let Some(r) = opt` binds r as the option's T | `if-let-some` | – | yes |
| a method call goes through `Arc<T>` / `Box<T>` to T | `smart-pointer` | – | yes |
| a `for` variable over `&Vec<T>` is a T | `vec-iteration` | – | yes |
| `w.0` of `struct W(T)` is a T | `tuple-struct-field` | – | yes |
| a `static`'s declared type gives its methods | `static-item` | – | yes |
| a `&T` / `&mut T` parameter is a T | `reference-parameter` | – | yes |
| a call through `&dyn Trait` is the trait's method | `dyn-trait` | – | yes |
| a call on a `T: Trait` value is the trait's method | `generic-bound` | – | yes |
| a trait's default method is a method of every implementor | `trait-default-method` | – | yes |
| `a::b::f()` walks nested modules | `nested-module-path` | – | yes |
| `self::f()` is f of the current module | `self-path` | – | yes |
| `use super::*;` in a test module binds the parent's names | `use-super-glob` | – | yes |
| `mod x;` can be the file `x/mod.rs` | `mod-rs` | – | yes |
| `use a::{self, f};` binds the module and the name | `use-self-in-braces` | – | yes |
| a function passed by name is a use of it | `function-as-value` | – | yes |
| a call in a closure's body is the enclosing function's | `closure-body` | – | yes |
| a method returning `Self` keeps the type through a chain | `builder-chain` | – | yes |
| a method of an enum's impl is called on its values | `enum-method` | – | yes |
| `T { … }` constructs a T | `struct-literal` | – | yes |
| a `let` in a block ends with the block | `block-scope` | – | yes |
| a value of a type parameter has the methods of the trait that bounds it | `generic-bound-where` | – | yes |
| `Option<Space<M>>` holds a `Space`, whatever `M` is bound by | `wrapper-holds-first-argument` | – | yes |
| an enum variant named as a value or a pattern is a use of its enum | `enum-variant-value` | – | yes |
| the type an `impl` gives its trait is no name of the file | `associated-type-is-no-file-name` | – | yes |
| what a type alias names and what a `where` clause bounds by are uses of those types | `alias-and-where` | – | yes |
| `self.x` with no call is the field, beside a method of its name | `field-beside-a-method` | – | yes |
| `-> Result<Self, E>` gives the type the method is declared for | `result-of-self` | – | yes |
| a `let` of any value is a local where it is passed on | `untyped-let-hides-a-function` | – | yes |
| a name of another crate is in reach only through a `use` | `another-crates-name` | – | yes |
| the types of a tuple struct's and a tuple variant's fields are uses of them | `tuple-field-types` | – | yes |
| the type a `const` or `static` item is written with is the item's use | `item-type-is-the-items` | – | yes |
| `crate::` starts at the file a `[[bin]] path` names | `crate-root-named-by-the-manifest` | – | yes |
| an `impl` is of the type its own file names, where two modules each have a type of the name | `impl-of-the-files-own-type` | – | yes |
| `io::Error::message(m)` is the method a trait of the project gives the library's type | `trait-method-through-a-library-type` | – | yes |
| the types a trait is written with in an `impl` are uses of the implementing type | `impl-trait-type-arguments` | – | yes |
| the struct a pattern takes apart is a use of it | `struct-pattern-type` | – | yes |
| a field read in a macro's arguments is a read of the field | `macro-argument-member-read` | – | yes |
| a function declared in a block is a name of that block, before the module's of its name | `item-in-a-block` | – | yes |
| the items of a module around are no names of a nested module: only its own and what it imports are | `outer-module-items-not-in-scope` | – | yes |
| a `let` binding shadows a function of its name only after it: a call before it is the function | `let-shadows-from-where-it-is` | – | yes |
| in an `impl`, a bare name is never an associated function of the type: that takes `Self::` | `associated-items-are-not-scoped` | – | yes |
| a generic type parameter is the name in the item it is declared on, before a type of the module | `generic-parameter-hides-a-type` | – | yes |
| a name the module declares shadows the one a glob import brings; the glob still brings the others | `glob-shadowed-by-an-item` | – | yes |
| a name imported by name shadows the one a glob import brings | `named-import-shadows-a-glob` | – | yes |
| a `use` in a block shadows a `use` of the module of the same name | `inner-use-shadows-outer` | – | yes |
| a module and a function of one name live in different namespaces: `log::f()` is the module's, `log()` the function | `module-and-function-namespaces` | – | yes |
| since 2018 a `use` path starts at a name in scope: a child module of the module that writes it before one of the crate root | `uniform-paths` | 2018– | yes |
| a method of the type's own `impl` is found before a trait's method of the name | `inherent-method-first` | – | yes |
| `Self::f()` in a trait's default method is the trait's associated function | `self-in-a-trait` | – | yes |
| `Self` in a struct's own fields is the struct | `self-type-in-a-struct` | – | yes |
| a tuple struct's name called is its constructor, in the value namespace | `tuple-struct-constructor` | – | yes |
| a binding of a `match` arm is a name of the arm: it hides a function of its name there only | `match-arm-binding` | – | yes |
| a macro's argument `E::V` is a path: its last name is the variant, never a bare name of the module | `path-in-macro-argument` | – | yes |
| in `impl<S: Sink> Core<S>`, a field typed `S` is a `Sink`: a method called on it is the trait's, never a blanket impl's | `impl-generics-bound-the-struct-parameter` | – | yes |
| an item of another module is in scope only through a `use`: `Result` in the crate root is the prelude's, not `http::Result` | `item-of-another-module-needs-use` | – | yes |
| `xs().is_empty()` where `xs` returns `&[T]` is the slice's method; `xs()[0].is_empty()` is the element's | `size-of-a-returned-slice` | – | yes |
| `usize::from(b)` is the primitive's associated function: no guess goes to a project method of the name | `primitive-type-path` | – | yes |
| `Type::<A>::f()` is the `f` of the `impl Type<A>` block, of several impls of one generic type each with an `f` | `turbofish-picks-the-impl` | – | yes |
| a method of an impl for the impl's own type parameter (`impl<M: Finder> Finder for &M`) is no method a value of a library's type is asked: `self.s.find('a')` on a `String` field is `str::find` | `blanket-impl-is-no-method-of-a-library-type` | – | yes |
| a function declared in a block is a name of the block from its start: a call written before the declaration is the block's function, not the module's | `item-before-its-declaration` | – | yes |
| a project type named like a prelude type is the name in its own module; a module that does not import it still has the prelude's | `module-shadows-the-prelude` | – | yes |
| a `mod std` of the project is what `std::helper()` means in its parent module, before the extern prelude's std | `module-shadows-the-extern-prelude` | – | yes |
| a parameter, a closure parameter, a `for` variable and an `if let` binding of the name of a function hide it in their body: the call is of the binding, and the function is still the name elsewhere | `binding-hides-a-function` | – | yes |
| a nested function's call of `foo` is the module's function, whatever local `foo` the enclosing function declares (after the item); the enclosing function's own `foo()` is the local | `local-declared-after-the-item` | – | yes |
| a struct declared in a generic function named like the function's type parameter (and like a module type) is the name in the body: `Item::show()` is the local struct's method | `generic-fn-item-shadows-param` | – | yes |
| one `use m::foo;` binds the module foo (type namespace) and the function foo (value namespace): `foo()` and `foo::g()` are each the one of their namespace | `use-imports-every-namespace` | – | yes |
| a `use` written in a nested block binds its name in that block only; a call after the block is the module's import | `use-in-an-inner-block` | – | yes |
| `use m1::*; use m2::*;` where m2 re-exports m1's Thing: `Thing` is that one type | `glob-same-item-twice` | – | yes |
| in a block, `use glob::*;` brings a name that is closer than the module's `use outer::amb;`: `amb()` there is the glob's, and outside the block the outer import | `glob-in-a-block-beats-an-outer-use` | – | yes |
| edition 2015: `::foo()` in a module is the crate root's foo, never the module's own foo | `edition-2015-global-path` | – | yes |
| `self::make()` inside an impl is the module's function make, not the associated function `S::make` of the impl's type | `self-path-in-a-method` | – | yes |
| `super::super::foo()` and `self::super::super::foo()` from a module two levels down are the foo of the grandparent module, not the parent's or the root's | `super-twice` | – | yes |
| `Buf::<u8>::make()` is the associated function of Buf, not the module's `make` | `turbofish-type-path` | – | yes |
| `<S as T1>::f()` is the function of `impl T1 for S`; `S::f()` is the inherent one; `<S as T2>::f` would be the other trait's | `qualified-trait-path` | – | yes |
| `use a::*;` does not bring a's private `Thing`: with `use b::*;` bringing a public `Thing`, the name is b's | `glob-skips-private` | – | yes |
| `r#foo()` is a call of the function named `foo` (the `r#` is no part of the name) | `raw-identifier` | – | yes |
| `ZERO =>` in a match arm, where ZERO is a constant in scope, is a read of that constant and not a binding; a constant of another module of the name is not in scope | `pattern-constant` | – | yes |
| a struct with named fields has no constructor in the value namespace: `Shape()` is the function of that name | `named-struct-has-no-constructor` | – | yes |
| a const generic parameter hides a constant of its name in the item it is declared on | `const-generic-parameter-hides-a-constant` | – | yes |
| a closure that calls a captured local calls the local, not the function of its name | `captured-local-hides-a-function` | – | yes |
| `Self::LIMIT` is the associated const of the impl, a bare `LIMIT` in its methods the module's constant | `associated-const-is-not-scoped` | – | yes |
| `use a::Shape::*;` makes the variants of that enum names of the module | `glob-import-of-an-enums-variants` | – | yes |
| `Alias::Circle(1)` with `type Alias = Shape;` is a variant of Shape | `variant-through-a-type-alias` | – | yes |
| `extern crate self as demo;` names the crate root: `demo::f()` is the root's `f` | `extern-crate-self-alias` | – | yes |
| `super::helper()` in a module written inside a function is the enclosing module's `helper`, not an item of the block | `super-from-a-module-in-a-block` | – | yes |
| `let Cfg { helper } = c;` binds the local `helper`: calling it is not a call of the function `helper` | `struct-pattern-shorthand-binds-a-local` | – | yes |
| `mod config;` written in util.rs is the file util/config.rs, not src/config.rs | `rust-nested-file-module-is-in-the-parents-directory` | – | yes |
| `#[path = "other.rs"] mod c;` is the file src/other.rs, never src/c.rs | `rust-path-attribute-names-the-module-file` | – | yes |
| `mod inline { #[path = "other.rs"] mod inner; }` in lib.rs is src/inline/other.rs | `rust-path-attribute-in-an-inline-module` | – | yes |
| `use a::{b::{self, f}, g};` binds b (module), f of b and g of a, not the f of a | `rust-nested-use-groups` | – | yes |
| `use a::deep as d;` makes `d::f()` the f of a::deep, not of the other module named deep | `rust-use-alias-of-a-module` | – | yes |
| `use a::*;` does not bring a's private `helper`: with `use b::*;` beside it, `helper()` is b's | `rust-glob-skips-private-names` | – | yes |
| `use shapes::*;` with a project `Vec` makes `Vec::new()` the project's, not std's | `rust-glob-import-shadows-the-prelude` | – | yes |
| `use a::*;` where a has `pub use crate::b::*;` brings b's f, not the other module's f | `rust-glob-of-a-glob-re-export` | – | yes |
| edition 2015: `use foo::f;` in `mod bar` is the f of the crate-root `foo`, not of `bar::foo` | `rust-2015-use-paths-start-at-the-crate-root` | – | yes |
| `use Example::*;` in a function makes `V1` / `V2` variants of Example, not of Other | `rust-glob-of-an-enum-binds-its-variants` | – | yes |
| `use inner::helper;` in a function body makes `helper()` there inner's, before the module's own `helper` | `rust-block-use-shadows-a-module-item` | – | yes |
| after `use bar::foo::{self};` and a local `fn foo`, `foo()` is the local function and `foo::g()` the module's | `rust-self-import-is-the-type-namespace` | – | yes |
| `use foo::Zoo as _;` puts Zoo's methods in scope: `z.zoo()` is foo::Zoo::zoo, not the method of another trait of the project that is not imported | `rust-use-as-underscore-brings-a-traits-methods` | – | yes |
| `use crate as root;` makes `root::f()` the crate root's f, not the f of the module around | `rust-use-crate-as-alias` | – | yes |
| `use super as parent;` makes `parent::f()` the f of the parent module, not the module's own f | `rust-use-super-as-alias` | – | yes |
| `extern crate self as demo;` makes `demo::f()` the crate root's f from any module, not the f of the module around | `rust-extern-crate-self-as` | – | yes |
| with no feature set, `pick()` is the `#[cfg(not(feature = "fast"))]` definition, never the `#[cfg(feature = "fast")]` one | `rust-cfg-removes-the-disabled-item` | – | yes |
| `#[cfg_attr(not(any()), path = "first.rs")] #[cfg_attr(any(), path = "second.rs")] mod os;` is src/first.rs | `rust-cfg-attr-path-selects-the-module-file` | – | yes |
| a glob brings only what the importing module can see: a sibling module's private function is no name of `use sibling::*;` | `rust-glob-import-filters-by-visibility` | – | yes |
| `use foo::Zoo as _;` does not define the name `Zoo`: the project's own `struct Zoo` stays the only `Zoo` of the module | `rust-underscore-import-defines-no-name` | – | yes |
| edition 2015: `use foo::*;` in `mod bar` is a glob of the crate-root foo, not of `bar::foo` | `rust-2015-glob-import-is-crate-relative` | – | yes |
| a function declared in an extern block is a name of its module and the call binds to it | `extern-block-function` | – | yes |
| a private `use` of a module is no name a glob of the module brings elsewhere | `glob-skips-a-private-import` | – | yes |
| `use super::*;` in a child module binds what the parent imports privately | `super-glob-brings-the-parents-imports` | – | yes |
| `super::super::f()` is f of the module two levels up | `super-repeated` | – | yes |
| a `use` under a false `#[cfg]` binds no name | `cfg-on-a-use` | – | yes |
| a parameter written as a tuple pattern binds each name to the matching part of its type | `tuple-pattern-parameter` | – | yes |
| a parameter written as `Wrapper(inner): Wrapper` binds inner to the field's type | `tuple-struct-pattern-parameter` | – | yes |
| `size::<Config>()` calls size and names Config | `turbofish-type-argument` | – | yes |
| `Cookie` and `Cookie {}` written as values are uses of the unit struct | `unit-struct-value` | – | yes |
| a unit variant named bare after a glob import of its enum is a use of the enum | `glob-variant-value` | – | yes |
| a field read on a union value is the union's field | `union-field` | – | yes |
| a parameter typed by an alias calls the aliased type's methods | `type-alias-is-its-type` | – | yes |
| `Cfg { .. }` builds a Config, so its methods are Config's | `struct-expression-through-an-alias` | – | yes |
| a tuple struct re-exported under another name by `use ... as` is called as its constructor | `alias-by-use-constructor` | – | yes |
| a const or static declared in a function is that function's name; the module's is read only outside | `const-in-a-block` | – | yes |
| an `extern` block inside a function declares a name of that block, hiding the module's function | `extern-fn-in-a-block` | – | yes |
| an inherent impl written inside a function gives its type a method everywhere | `impl-in-a-block-is-visible-outside` | – | yes |
| a name bound by `let Some(c) = x else { .. };` is a Config in the following statements | `let-else-binding` | – | yes |
| a function whose first parameter is `self: &Rc<Self>` is a method of Self, found by a call on an `Rc<Self>` value | `typed-self-parameter-is-a-method` | – | yes |
| a `mut` parameter is a parameter of its declared type: a method called on it is that type's | `mut-parameter-is-typed` | – | yes |
| `let f = helper;` and `let g: fn() -> i32 = other;` are uses of the module's functions, never of a method named alike | `function-item-bound-to-a-local` | – | yes |
| `Self::Fast` / `Self::Slow(1)` in `impl Mode` name the variants of Mode, not those of Other | `self-variant-is-the-impls-enum` | – | yes |
| `use super::*;` brings the struct Circle, `use crate::Shape::Circle;` the variant: the named import wins, so `Circle(1)` is the variant | `named-variant-import-shadows-a-glob-struct` | – | yes |
| `Low = BASE` reads the constant BASE (the variant is where it is written), not another constant | `discriminant-reads-a-constant` | – | yes |
| `Bits { i: 1 }` is a use of the union Bits, never of the struct Plain that also has a field i | `union-expression-is-a-use-of-the-union` | – | yes |
| a method written in `impl Id` (an alias of Wide) is a method of Wide, found by a call on a Wide value | `impl-for-a-type-alias` | – | yes |
| `for r in rs` with `rs: Repos` and `type Repos = Vec<Repo>` makes r a Repo | `alias-of-a-collection` | – | yes |
| `d.item()` returns `Self::Item`, which `impl Source for Db` binds to Repo: `.find()` on it is Repo's | `associated-type-of-an-impl` | – | yes |
| `const BITS = [BIT1]` reads BIT1 from BITS, and BIT2, which it does not name, is not read | `constant-initializer-reads-constants` | – | yes |
| `static LIMIT: u32 = twice(BASE);` calls twice and reads BASE from LIMIT | `static-initializer-uses` | – | yes |
| `c_sqrt` is the extern declaration; the Rust function `sqrt` is not what it calls | `link-name-is-no-rust-name` | 2024– | yes |
| a read of an extern block's static is a read of that declaration, and a module static of another name is not read | `extern-static-is-read` | 2024– | yes |
| `go()` written before `fn go` in the same block is the block's go, not the module's go or a method | `block-item-is-visible-before-its-declaration` | – | yes |
| `let r: Repo = make();` makes r a Repo although make is generic | `let-annotation-types-the-variable` | – | yes |
| an associated function called by a path that starts at a type alias is the aliased type's function | `alias-path-associated-function` | – | yes |
| a value typed by a generic alias has the aliased generic type's fields typed by the alias's arguments | `generic-alias-keeps-its-arguments` | – | yes |
| a variant written through a type alias of its enum is a use of that enum | `alias-path-enum-variant` | – | yes |
| a `use` in a block binds in the block only and shadows an item of the module there | `use-declaration-in-a-block` | – | yes |
| a struct (and its impl) written in a block is the type named there, hiding the module's struct of that name | `struct-in-a-block-hides-the-modules` | – | yes |
| a closure's parameter is a local of the closure and hides an item of its name there | `closure-parameter-hides-a-function` | – | yes |
| an assignment to a static is a write of the static the name means | `static-mut-write` | – | yes |
| `f().await` of an async function is a value of its declared result type | `await-gives-the-declared-result` | 2018– | yes |
| qualifiers (`const`, `unsafe`) do not change where a function's name is visible | `qualified-fn-in-a-block-hides-the-modules` | – | yes |
| `w.0` is the first field of a tuple struct and has its declared type | `tuple-struct-field-by-index` | – | yes |
| a struct expression naming a variant by a path from its enum is a use of that enum | `struct-like-variant-expression` | – | yes |
| `self.f()` in a trait's default method is the trait's own declaration f | `default-method-calls-a-required-method` | – | yes |
| a method of a generic trait `Seq<T>` is the implementing type's method on a value of that type | `trait-method-of-a-generic-trait` | – | yes |
| a `C: Circle` value has the methods of Circle's supertrait Shape | `supertrait-method-on-a-bound` | – | yes |
| a `&dyn Circle` has the methods of Circle's supertrait Shape | `supertrait-method-on-a-trait-object` | – | yes |
| in a trait's default method, `self.f()` is a method of a supertrait declared by `where Self: Shape` | `supertrait-method-in-a-default-body` | – | yes |
| `Trait::f(x)` and `<T as Trait>::f(x)` name the trait's own function, whichever other trait has an f | `trait-path-and-qualified-path` | – | yes |
| a method a blanket `impl<T: Show> Describe for T` gives is a method of every type that is Show, not another type's method of the name | `blanket-impl-method` | – | yes |
| `<Foo as Maker>::Out` is the type Foo's impl gives `Out`: a method called on a value of it is that type's | `associated-type-projection` | – | yes |
| `T::NAME` of `T: Named` is the trait's constant, not a constant of the same name another trait has | `associated-constant-on-a-bound` | – | yes |
| a method with `self: Box<Self>` is called on a `Box<Foo>`: it is Foo's method, not another type's of the name | `box-self-receiver` | – | yes |
| a method the type lacks is looked up on the target of its `Deref` impl; the type's own method comes first | `deref-impl-method` | – | yes |
| a method called on a `T: Tr` value is the trait's, whichever unrelated type has an inherent method of the name | `method-of-a-bound-not-a-guess-by-name` | – | yes |
| a trait's method is a candidate only where the trait is in scope: of two traits with the method, the one the file imports | `trait-in-scope` | – | yes |
| of two trait methods that fit a receiver, the one whose `self` type is the receiver's type is found before one that needs an autoref | `by-value-before-autoref` | – | yes |
| `T::make()` of `T: Maker` is the trait's function, not another type's `make` | `associated-function-on-a-type-parameter` | – | yes |
| a parameter written `impl Trait` has the methods of the trait, not a same-named method of an unrelated type | `impl-trait-argument` | – | yes |
| A private inherent method of another module is no candidate: the trait method of the name is picked | `rust-private-inherent-skipped-for-trait` | – | yes |
| A where clause on an associated type gives a value of it the bound trait's methods | `rust-where-bound-on-projection` | – | yes |
| A call on the result of `-> impl Trait` binds the trait's method, not the concrete type's inherent one | `rust-opaque-return-has-trait-methods-only` | – | yes |
| A method of `impl W<String>` is called on a W<String>, not the same-named method of `impl W<i32>` | `rust-inherent-impl-per-instantiation` | – | yes |
| `S::make()` names the inherent associated function, not the trait's of the same name | `rust-path-inherent-before-trait-assoc-fn` | – | yes |
| A method call binds the method, not the same-named function-typed field | `rust-method-call-ignores-field-of-same-name` | – | yes |
| a trait imported with `as _` brings its methods into scope for a method call; the other trait's method of the name, not in scope, is no candidate | `rust-trait-imported-as-underscore` | – | yes |
| `impl dyn Trait { fn f }` gives f to values of type dyn Trait (through Box or a reference); an implementor's own inherent f is not the callee | `rust-inherent-impl-on-dyn-trait` | – | yes |
| a method called on an array finds the trait impl written for the slice type (the unsize step of the receiver) | `rust-array-unsizes-to-slice-for-methods` | – | yes |
| `impl Alias { fn make }` is Foo's associated function and `Alias::make()` calls it | `rust-inherent-impl-through-type-alias` | – | yes |
| a const generic parameter `N` is a value name of the item and hides the module's `const N` | `const-parameter-hides-a-const` | – | yes |
| a value of a type bounded by a where clause has the bound trait's methods | `where-bound-on-a-concrete-type` | – | yes |
| `&(dyn Show + Send + 'static)` is a trait object of `Show`: a call on it is Show's method | `parenthesized-dyn-with-auto-traits` | – | yes |
| a parameter written `impl Show` has Show's methods, not a same-named method of an unrelated type | `impl-trait-argument-is-a-bound` | – | yes |
| a call on the result of `-> impl Show` is `Show.show`, not the hidden type's inherent `show` | `impl-trait-return-is-the-trait` | – | yes |
| a value of `&dyn Child` has the methods of Child's supertrait Base | `trait-object-has-its-supertraits-methods` | – | yes |
| a closure parameter written with a type is a value of that type inside the closure body | `typed-closure-parameter` | – | yes |
| calling a parameter of type `fn() -> i32` is the parameter's call, not the module function of its name | `fn-pointer-parameter-hides-a-function` | – | yes |
| `(h.run)()` reads the field `run` (of function pointer type); `h.run()` would be the method | `fn-pointer-field-call-is-the-field` | – | yes |
| a name bound by a tuple pattern has the type at its position in the tuple's type | `tuple-pattern-types` | – | yes |
| `use Mode::*;` makes `Fast` the variant of Mode, not the variant of another enum of that name | `enum-variants-through-a-glob` | – | yes |
| `b.int` on a `Bits` union is the field `Bits.int` | `union-field-read` | – | yes |
| `(*p).find()` on a `*const Repo` is `Repo.find` | `raw-pointer-deref-method` | – | yes |
| an element of `[Repo; 2]` or `&[Repo]` has Repo's methods | `array-and-slice-element-type` | – | yes |
| a method call on a value of a type with a `Deref` impl finds the type's own method first and the target's after | `deref-target-method-after-own` | – | yes |
| a value typed `T::Item` has the methods of the trait a where clause bounds `T::Item` by, not a same-named inherent method of an unrelated type | `where-bound-on-an-associated-type` | – | yes |
| a name written inside a fn pointer, tuple, array or raw pointer type is a use of that type, and only of the one written | `types-inside-builtin-generic-types` | – | yes |
| A generic parameter's default is the type a bare use of the generic stands for: h.v of `Holder` (= Holder<Config>) has Config's methods, not another type's same-named method | `rust-generic-param-default-type` | – | yes |
| an operator written on values of a project type is a call of the method its `std::ops` trait impl gives that type (`a & b` is `BitAnd::bitand` of a's type) | `bitwise-operator-calls-the-trait-impl` | – | yes |
| `m::STATIC` names the static item of module m, and reading it is a read of that item | `static-through-a-module-path` | – | yes |
| `Type::CONST` names the associated constant of that type, not the same-named constant of another type | `associated-const-path` | – | yes |
| a path to an associated function or method used as a value (`Type::method`, no call) is a use of that function | `path-to-a-method-as-a-value` | – | yes |
| a receiver is dereferenced through a user's `Deref` impl (`type Target`): the target's methods are found, but the wrapper's own method of the name comes first | `user-deref-target` | – | yes |
| an array receiver is finally unsized to a slice: a method of a trait implemented for `[T]` is found on an array | `array-coerces-to-a-slice-receiver` | – | yes |
| candidates are tried type by type in the receiver list (`T`, `&T`, `&mut T`): a trait method taking `&self` is found before an inherent one taking `&mut self` | `trait-method-before-inherent-mut-self` | – | yes |
| `x.f()` calls the method f, `(x.f)()` reads the field f and calls its value | `parenthesized-field-call` | – | yes |
| the container operand is any expression: `foo().x`, `(Struct { a: 10 }).a`, a `Box<Struct>` | `field-of-a-call-result` | – | yes |
| the container operand is dereferenced through `Deref` as many times as needed to find the field | `user-deref-field` | – | yes |
| a call of a non-function value (a parameter, a local) is a call of that value, never of an outer function of its name | `parameter-called-hides-a-function` | – | yes |
| `Type::method(&x)` is the method of the trait impl for Type (`Foo::print(&f)`), not the same-named method of another type | `trait-method-by-type-path` | – | yes |
| `<Type as Trait>::f(x)` is the impl of that very trait, whatever other traits of Type have an `f` | `qualified-path-picks-the-trait` | – | yes |
| the type written after a closure parameter is the parameter's type | `closure-annotated-parameter` | – | yes |
| a closure's body sees the locals around it: a name it does not declare is the enclosing function's | `closure-captures-a-local` | – | yes |
| calling a local that holds a closure gives a value of the closure body's type | `closure-result-type` | – | yes |
| a tuple struct, a unit struct and a tuple variant named as a value (`let c = Position;`) are uses of their type | `constructor-as-a-value` | – | yes |
| a field label (and the shorthand `Point { x, y: 0 }`) names the struct's field, never a function or variable of that name, whose value only the shorthand reads | `struct-expression-labels-are-fields` | – | yes |
| the base after `..` is an expression like any other | `struct-update-base-is-an-expression` | – | yes |
| `x.await` is the output of the future: `load().await.show()` is a method of load's declared result | `await-gives-the-output` | – | yes |
| the first operand of a tuple expression is field 0, so a local `(B, A)` has `.1` of type A and `let (x, _) = (B, A)` binds x to a B | `tuple-expression-fields` | – | yes |
| `pair().1.go()` and `p.0.go()` of a returned `(A, B)` are the methods of the part's type | `tuple-index-of-a-returned-tuple` | – | yes |
| an array expression `[A, A]` has elements of the type of its operands, so `xs[0].go()` is A's | `array-list-element-type` | – | yes |
| `[B; 3]` is an array of B | `array-repeat-element-type` | – | yes |
| the length operand and a constant repeat operand are paths to constant items, which the expression reads | `array-length-and-repeat-operand-read-constants` | – | yes |
| an index expression on another type is a call of its `Index::index` | `index-expression-calls-index` | – | yes |
| the element of an indexed value is the impl's `type Output`: `g[0].val()` is the Output's method | `index-output-type` | – | yes |
| a parenthesized expression is its operand: `(a).go()`, `(helper)()` bind as without parentheses | `grouped-expression-is-its-operand` | – | yes |
| `_` in a destructuring assignment names nothing, and the other names are the existing places assigned: `(_, TOTAL) = p` writes TOTAL | `tuple-destructuring-assignment-writes` | – | yes |
| `&x` is a reference to x's type: a method on `r = &c` is c's type's | `borrow-and-dereference-keep-the-type` | – | yes |
| on non-pointer types `*x` is `*Deref::deref(&x)`: a call of the type's `deref` | `explicit-deref-calls-deref` | – | yes |
| `Err(e)` returns `Err(From::from(e))`: `?` calls the `From` impl of the function's error type | `try-converts-with-from` | – | yes |
| unary `-` and `!` on a project type are calls of its `Neg::neg` / `Not::not` | `unary-operator-calls-the-trait-impl` | – | yes |
| `a + b` of a project type is a call of `Add::add` of a's type | `binary-operator-calls-the-trait-impl` | – | yes |
| `a == b` of a project type is a call of its `PartialEq::eq` | `comparison-calls-eq` | – | yes |
| the type after `as` is in the type namespace: `x as Meters` is the alias, not a function `Meters` | `cast-type-is-in-the-type-namespace` | – | yes |
| the assignee operand `c.n` is a place: `c.n = 1` and `c.items[0] = 1` write the field, `c.n` read reads it | `field-assignment-writes-the-field` | – | yes |
| a struct pattern as the assignee names its type; its field labels are fields and the values are existing places: `Position { x: LAST, y: _ } = p` writes LAST | `struct-destructuring-assignment-writes` | – | yes |
| `x += y` of a project type is a call of `AddAssign::add_assign` of x's type | `compound-assignment-calls-the-trait-impl` | – | yes |
| a method call finds a trait's method only when that trait is in scope: `use a::Run;` makes `s.go()` Run's, never b::Walk's of the same name | `method-trait-in-scope` | – | yes |
| `Show::show(c)` is a call of the trait's method `Show.show`, not of `Dog.show`, another type's impl | `call-trait-path-method` | – | yes |
| a type written as a generic argument of an expression path (`make::<Widget>()`) is a use of that type | `turbofish-argument-names-a-type` | – | yes |
| an item of a block is in scope in the whole block, also before its declaration; a `let` only after its statement | `item-before-its-declaration-in-a-block` | – | yes |
| an item declared in an inner block is no name outside that block | `inner-block-item-is-local` | – | yes |
| a local assigned a block takes the type of the block's final operand | `block-value-local` | – | yes |
| a `while let` binding is a name of the loop body only: it hides a function of its name there, not after the loop | `while-let-binding-scope` | – | yes |
| a `while let` binding is typed by the pattern over the scrutinee's type | `while-let-binding-type` | – | yes |
| a `for` binding is a name of the body only: it hides a function of its name there, not after the loop | `for-binding-scope` | – | yes |
| a pattern of a `for` binds the parts of each item, typed by the item | `for-pattern-binding` | – | yes |
| the bindings of an `if let` are not names of its `else` block: a function of the name is the one called there | `if-let-else-block-has-no-binding` | – | yes |
| a binding of a `let` in a condition chain is a name of the operands after it and of the block | `if-let-chain-binding` | 2024– | yes |
| matching a reference with a non-reference pattern binds references to the parts: typed by the part | `default-binding-mode-type` | – | yes |
| a name bound in every alternative of an or-pattern is a name of the arm, typed by the alternatives | `or-pattern-binding-type` | – | yes |
| a guard is in the scope of the arm's bindings: a name in it is the binding, before a function of its name | `match-guard-sees-the-arm-binding` | – | yes |
| a pattern in a parameter binds names of the body, typed by the parameter's type | `parameter-pattern-binding` | – | yes |
| `name @ pattern` binds name as the matched value | `ident-pattern-at-subpattern` | – | yes |
| a `ref` binding is a reference to the matched value: typed by it | `ref-binding-type` | – | yes |
| a single identifier in a pattern is the constant, struct or variant of that name when one is in scope, never a new binding | `const-pattern-is-a-path` | – | yes |
| an associated constant written as a path pattern is a use of that constant of that type | `associated-const-pattern` | – | yes |
| a shorthand field of a struct pattern binds a local of the field's name, typed by the field | `struct-pattern-shorthand-binding` | – | yes |
| `field: name` in a struct pattern binds name typed by that field, not by a field of another name | `struct-pattern-renamed-field` | – | yes |
| a binding in a tuple struct pattern is typed by the field at its position | `tuple-struct-pattern-binding` | – | yes |
| a binding in a tuple pattern is typed by the element at its position | `tuple-pattern-binding` | – | yes |
| a path written as a bound of a range pattern is a read of the constant it names | `range-pattern-bound-is-a-constant` | – | yes |
| `Pair { 0: first, .. }` binds first as the type of field 0 | `tuple-index-field-pattern` | – | yes |
| `[first, ..]` over `&[T]` binds first as a T | `slice-pattern-element` | – | yes |
| `let &inner = r;` with `r: &Repo` binds inner as a Repo | `reference-pattern-binding` | – | yes |
| a binding of a `let` in a `while` condition chain is a name of the operands after it and of the loop body, typed by the pattern | `while-let-chain-binding` | 2024– | yes |
| a name bound in a struct pattern nested in a struct pattern is typed by the field it sits at | `nested-struct-pattern-binding-type` | – | yes |
| names of a tuple pattern matched against a tuple expression of locals are typed by the operand at their position | `match-on-a-tuple-expression` | – | yes |
| a function named in a macro's arguments is looked up at the invocation site: the nested `helper` beats the top-level one | `macro-argument-sees-invocation-site` | – | yes |
| `edition.workspace = true` takes `[workspace.package] edition`: `use b::Glob;` is crate b's Glob, not a crate-relative path of edition 2015 | `edition-inherited-from-the-workspace` | – | yes |
| edition 2015: `use b::Glob;` whose `b` the crate root does not have is the crate b | `edition-2015-use-of-a-dependency-crate` | –2015 | yes |
| `use super::*;` in `mod tests` of a file module binds that file's items, private ones too | `super-glob-in-a-file-module` | – | yes |
| `use super::{helper, Stepper};` in `mod tests` binds the parent's items, an inline module inheriting nothing else | `super-name-in-a-file-module` | – | yes |
| an enum variant written with no visibility is as visible as its enum: `CaseMode::Smart` from another module | `variant-has-its-enums-visibility` | – | yes |
| two inline modules of a file each `use` a name the file also imports: each module's own import is the one | `inline-modules-each-import-a-name` | – | yes |
| a method of `impl Type` written below an `impl Trait for Type` is inherent, callable without the trait in scope | `inherent-impl-below-a-trait-impl` | – | yes |
| a private item of `flags/mod.rs` is visible in `flags/defs.rs`, a descendant module | `private-item-of-a-parent-file-module` | – | yes |
| `Error::from(e)` with `impl From<io::Error> for Error`: From is in the prelude, its impl's method is the call | `prelude-trait-method-needs-no-use` | – | yes |
| `dyn Fn(&DirEntry) -> bool + Send` writes DirEntry and the result type | `trait-object-function-type` | – | yes |
| `use crate::agent::Agent;` beside `pub fn agent()` in the crate root: a module path's names are modules | `module-path-beside-a-function` | – | yes |
| a feature `default` lists is on in a build: `pick()` is the `#[cfg(feature = "fast")]` definition, never the `#[cfg(not(feature = "fast"))]` one | `cfg-default-feature-is-on` | – | yes |
| a feature a default feature lists is on too, one no default reaches stays off: `pick()` is `#[cfg(feature = "fast")]`'s, `other()` `#[cfg(not(feature = "slow"))]`'s | `cfg-feature-a-default-feature-enables` | – | yes |
| `o.st.n = 1` with an owned `st: Inner` writes st; through `r: &mut Inner` it does not write r | `member-of-an-owned-field-writes-the-field` | – | yes |

### swift (198 of 254)

The Swift Programming Language, 'Declarations', 'Extensions', 'Protocols' (member lookup is the compiler's).

Found by: the specification 33, a compiler 5, comparison 0, the grammar 6, the language's own tools 9, a sweep of them 201. With the place it was read in the language's own tools: 211.

| Rule | Case | Versions | Engine |
|---|---|---|---|
| a method call on a typed value is the type's method | `method-on-parameter` | all | yes |
| an unqualified name in a type is a member of it | `implicit-self` | all | yes |
| an extension's methods are members of the extended type | `extension` | all | yes |
| `T.make()` is T's static method | `static` | all | yes |
| `T(…)` calls T's initializer | `initializer` | all | yes |
| `super.m()` is the superclass's m | `super` | all | yes |
| a member not on the class is looked up on its superclass | `inherited` | all | yes |
| a call through a protocol type is the protocol's requirement | `protocol-typed` | all | yes |
| a protocol extension's method is a member of every conforming type | `protocol-extension` | all | yes |
| a stored property's declared type is a use of that type, and gives its members | `property-type` | all | yes |
| `.name` where a type is expected is a static member of that type | `implicit-member` | all | yes |
| a `let` assigned an initializer call has that type | `local-typed-by-value` | all | yes |
| a nested type is a member of the type around it | `nested-type` | all | yes |
| `r?.m()` is r's m | `optional-chaining` | all | yes |
| `if let r = opt` binds r as the optional's type | `if-let` | all | yes |
| `guard let r = opt` binds r for the rest of the scope | `guard-let` | all | yes |
| a `for` variable over `[T]` is a T | `for-in` | all | yes |
| an element of `[T]` is a T | `subscript` | all | yes |
| `x as! T` is a T | `as-cast` | all | yes |
| a function's declared result gives the members of what it returns | `return-type` | all | yes |
| a computed property's declared type gives its members | `computed-property` | all | yes |
| `T.shared.m()` goes through a static property's type | `static-property` | up to 5 | yes |
| the types an enum case carries are types the enum names | `enum-payload` | all | yes |
| building a case with what it carries (`E.c(x)`) is a use of the enum | `enum-case-built` | all | yes |
| `T.Type` names T | `metatype` | all | yes |
| a typealias names the type it is written for | `typealias` | all | yes |
| `Page<Item>`'s `head: T` is an Item | `generic-argument` | all | yes |
| a method an extension adds with a conformance is a member of the type | `conformance-in-extension` | all | yes |
| an enum case has the enum's methods | `enum-method` | all | yes |
| `T.make()` is a `class func` of T | `class-func` | all | yes |
| a function nested in a function is called by its name there | `nested-function` | all | yes |
| a call in a closure's body is the enclosing function's | `closure-body` | all | yes |
| a function passed by name is a use of it | `function-as-value` | all | yes |
| a member asked of a type parameter is a member of the protocol that constrains it | `generic-bound` | all | yes |
| inside the value a `let` is declared with, its name is still the outer one | `own-value-is-outer` | all | yes |
| `x is T`, `x as? T` and `catch let e as T` are uses of T | `is-and-as` | all | yes |
| what a typealias composes and what a `where` clause bounds by are uses of those types | `typealias-and-where` | all | yes |
| `Self()` constructs the type around | `self-constructs` | all | yes |
| `throws(E)` is a use of E | `typed-throws` | – | yes |
| the type of a property a protocol requires is a use of it | `protocol-property-type` | – | yes |
| `(any P).self` is a use of P | `metatype-of-existential` | – | yes |
| `Box<T>(…)` constructs Box | `generic-construction` | – | yes |
| `.case` compared with, assigned to or switched on a value is a case of that value's type | `implicit-member-beside-a-value` | – | yes |
| a function declared in a method comes before a method of the type | `local-function-before-member` | – | yes |
| a member of the type around comes before a function of the module | `member-before-global` | – | yes |
| a type's own method comes before a protocol extension's default of its name | `concrete-before-protocol-extension` | – | yes |
| argument labels choose among overloads of one base name | `overload-by-label` | – | yes |
| of two applicable overloads, the one whose parameter type is not `Any` | `overload-specific-type` | – | yes |
| a non-generic overload is more specialized than a generic one | `non-generic-before-generic` | – | yes |
| a non-variadic overload is preferred to a variadic one | `non-variadic-before-variadic` | – | yes |
| of overloads that fit, the one that fills no default argument | `fewer-defaults` | – | yes |
| a closure's parameter is a name of the closure: it hides a function of its name | `closure-parameter-hides-a-function` | – | yes |
| a top-level `let` of main.swift is a global the other files of the module use, and gives its type's members | `main-top-level-variable-is-global` | – | yes |
| a `let` declared in an `if` body hides a property of its name only inside the body | `block-local-ends-with-the-block` | – | yes |
| `let (a, b) = (Repo(), Other())` binds a to a Repo and b to an Other | `tuple-pattern-by-constructors` | – | yes |
| `let r: Repo` assigned later gives r's members of Repo | `local-declared-type-without-value` | – | yes |
| a call on a subclass value is the subclass's override, not the base's method | `override-wins-over-base` | – | yes |
| `set(fresh)` makes fresh a local of the property's type inside the setter | `setter-parameter-is-a-local` | – | yes |
| `newValue` in a setter has the property's type | `computed-setter-new-value` | – | yes |
| `oldValue` and `newValue` in observers have the observed property's type | `new-value-is-the-property-type` | – | yes |
| `t: Table<Repo>` with `typealias Table<V> = Cache<String, V>` makes `t.value` a Repo | `generic-typealias` | – | **no**: no run -calls-> Repo.find |
| `typealias Store = Other` inside Svc is the Other of Svc's methods | `typealias-in-type` | – | yes |
| `Repo.make()` is the static method, `r.make()` the instance method of the same name | `static-and-instance-of-one-name` | – | **no**: has viaType -calls-> a.swift:Repo.make@6; viaValue -calls-> a.swift:Repo.make@2 |
| a lazy property's initializer calls the type's own method before a global of its name | `lazy-initializer-sees-self` | – | yes |
| each file's call of `helper()` is its own file's private function | `private-top-level-is-per-file` | – | yes |
| a loop variable hides a property of its name in the body, not after the loop | `for-variable-ends-with-the-loop` | – | yes |
| `for x in Countdown()` calls Countdown's next, not another type's | `for-in-calls-next` | – | **no**: no run -calls-> Countdown.next |
| `if let repo = make()` hides a property in the body; after the if the property is meant | `if-let-binding-is-the-then-branch` | – | yes |
| `if let repo {` binds repo as the unwrapped Repo | `shorthand-let-binding` | 5.7– | yes |
| in `guard let repo = make() else { … }` the else body sees the property, the code after sees the binding | `guard-else-sees-outer` | – | yes |
| `case .first(let item)` and `case .second(let item)` bind item with each payload's type | `case-binding-is-its-own-case` | – | yes |
| `continue outer` with `outer:` a label is no use of the function `outer` | `label-is-no-name` | – | yes |
| a `let` in a do block hides a property of its name only inside the block | `do-block-local-ends-with-the-block` | – | yes |
| `error.describe()` in a bare catch is the Error extension's method, not the property `error`'s type's | `catch-binds-error` | – | yes |
| with `#if false … #else … #endif`, a call is the else branch's definition | `conditional-compilation-active-branch` | – | **no**: has run -calls-> a.swift:pick@2 |
| in `let (_, b) = pair()` b is the second part | `tuple-pattern-wildcard-keeps-position` | – | yes |
| `case let (a, b)` binds a and b to the parts of the switched tuple | `case-let-distributes-over-a-tuple` | – | yes |
| `let (a, b) = pair()` binds a to the first, b to the second part of the result | `tuple-pattern-binds-each-part` | – | yes |
| `case .header` over a `Section?` is Section's case | `enum-case-pattern-through-an-optional` | – | yes |
| `if case .second(let item) = b` binds item as the payload type | `if-case-binds-the-payload` | – | yes |
| `for case let item? in items` binds item as the wrapped Repo | `optional-pattern-binds-the-wrapped-type` | – | yes |
| `case let r as Repo` binds r as a Repo | `case-let-as-binds-the-cast-type` | – | yes |
| `case is Repo:` names Repo | `is-pattern-in-switch` | – | yes |
| `i: Item` inside Outer is Outer.Item, not the top-level Item | `nested-type-before-global` | – | yes |
| inside Outer.B, `a: A` is Outer.A, not the top-level A | `sibling-nested-type` | – | yes |
| `Inner()` in a method of Outer is Outer.Inner's initializer, not the top-level Inner's | `nested-type-constructed-by-its-short-name` | – | yes |
| a parameter `repo: Other` hides the property `repo: Repo` | `parameter-hides-property` | – | yes |
| in run, `helper` is the local closure; other's `helper()` is the method | `local-hides-member` | – | yes |
| `make()` in Outer.Inner is Outer's static make, not the global make | `nested-type-sees-outer-static` | – | yes |
| `find()` in an extension of Repo is Repo.find, not the global find | `extension-method-sees-the-types-members` | – | yes |
| `g()` in `extension P where Self: Q` is Q's requirement, not the global g | `constrained-protocol-extension-sees-the-bound` | – | **no**: no P.f -calls-> Q.g has P.f -calls-> a.swift:g@1 |
| `max(1, 2)` is the project's max, not the standard library's | `own-function-shadows-a-library-name` | – | yes |
| in `run<Item: Sized>`, `x: Item` is the type parameter, not the struct Item | `type-parameter-hides-a-type` | – | yes |
| `size()` before `let size = 5` is the function | `local-var-after-declaration` | – | yes |
| `h()` before the local `func h` is the local function, not the method h | `local-function-used-before-its-declaration` | – | yes |
| `{ [repo = Other()] in repo.find() }` uses the capture, not the property repo | `capture-list-entry-is-a-local` | – | yes |
| `xs.map { $0.find() }` over `[Repo]` calls Repo.find | `closure-shorthand-argument` | – | yes |
| the item of a for-in is a name of its where clause | `swift-for-in-where-clause-sees-item` | – | yes |
| a case's bound name is seen by its where clause, and by its body when several patterns bind it | `swift-case-where-and-multi-pattern-binding` | – | yes |
| a binding inside a nested enumeration case pattern has the type of the inner payload | `swift-nested-enum-case-pattern-binds-payload` | – | yes |
| each variable of `var a = A(), b = B()` has the type of its own initializer | `swift-multiple-declarators-each-typed` | – | yes |
| `Number.integer` named without a call (passed to `map`) is a use of that case, not of another enum's case of the same name | `enum-case-as-function` | – | **no**: no run -reads-> Number.integer |
| `t.makeNoise()` on a `Train` is Train's override, not Vehicle's method | `override-before-inherited` | – | yes |
| a call through a protocol that inherits another is the inherited protocol's requirement | `protocol-inheritance-requirement` | – | yes |
| a member asked of `A & B` is a member of A or of B | `composition-member` | – | yes |
| `n.name` on a protocol-typed value reads the protocol's property requirement | `protocol-requirement-read` | – | yes |
| `S.x` is the protocol extension's default when S declares none, S's own `x` when it does | `protocol-static-extension-default` | – | **no**: no run -reads-> P.x |
| `c.first()` gives the associated type `Item: Shape`, so `.area()` on it is Shape's | `associated-type-bound` | – | **no**: no run -calls-> Shape.area |
| `m.km` is the computed property an extension adds to Meters, not Feet's | `extension-computed-property` | – | yes |
| a nested type an extension adds is `Shape.Kind`, not another type's `Kind` | `extension-nested-type` | – | **no**: no run -references-> Shape.Kind; run -calls-> Shape.Kind.name |
| `p.total()` is the `where Self: Priced` extension's when the type is Priced, the plain one's when it is not | `constrained-protocol-extension` | – | **no**: no run -calls-> a.swift:Item.total@16; runFree -calls-> a.swift:Item.total@6 |
| `p.log()` on a concrete type conforming to the refining protocol is the refining protocol's default | `refined-protocol-extension` | – | yes |
| `x.log()` with `T: Loggable` is Loggable's requirement, never Titled's extension | `generic-context-uses-minimum-requirement` | – | yes |
| `xs.serialize()` on `[Int]` is the method of the `Array` extension, not the protocol requirement | `array-conditional-extension` | – | yes |
| `Self.logTitle` in an extension of Titled is Titled's static requirement, not another protocol's | `self-static-requirement` | – | yes |
| `super.description` in an overriding property reads the superclass's property | `super-property` | – | yes |
| `v.makeNoise()` on a `Vehicle`-typed value is Vehicle's method, not the subclass's override | `call-through-base-type` | – | yes |
| a method an extension adds to the superclass is found from a subclass before a module function of its name | `inherited-extension-member` | – | yes |
| inside a subclass, `Kind` is its own nested type, not the superclass's | `member-type-shadows-superclass` | – | yes |
| in a nested type, an unqualified `helper()` is the outer type's static method, not a module function | `nested-sees-outer-static` | – | yes |
| `Self.make()` in Repo is Repo's static method, not another type's | `self-type-static-member` | – | yes |
| in `class A: Base, Named` Base is the superclass (inherits) and Named a protocol (implements) | `swift-class-base-and-protocol` | – | yes |
| `extension Repo: Named` is an implements edge from Repo to Named | `swift-extension-adopts-protocol` | – | yes |
| `Repo.make()` is the static make, a bare `make()` in an instance method the instance make | `swift-static-and-instance-of-one-name` | – | **no**: has Repo.run -calls-> a.swift:Repo.make@6; Repo.other -calls-> a.swift:Repo.make@2 |
| a parameter named like a property hides the property | `swift-parameter-hides-property` | – | yes |
| a generic parameter named like a project type is not that type | `swift-generic-parameter-hides-type` | – | yes |
| inside Svc, `Repo` is Svc.Repo, not the top-level Repo | `swift-nested-type-hides-module-type` | – | yes |
| `case .found(let r)` binds r as the Repo the case carries | `swift-enum-payload-binding` | – | yes |
| `super.init(x:)` is Base's init; a convenience `self.init(x:)` is the class's own designated init | `swift-initializer-delegation` | – | yes |
| `extension A.Item` adds size to A.Item, not B.Item | `swift-extension-of-qualified-nested-type` | – | yes |
| `r.copy()` where copy returns Self is a Repo, so `.find()` is Repo.find | `swift-self-result-of-protocol-extension` | – | **no**: no run -calls-> copy; run -calls-> Repo.find |
| `s.find()` on `some Store` / `any Store` is Store's requirement, not another protocol's | `swift-opaque-and-existential-parameter` | – | yes |
| an argument label is no name in the body: only the parameter name is | `argument-label-is-no-name` | – | yes |
| a parameter is a name of the function body: it hides a global function of its name | `parameter-hides-global-function` | – | yes |
| a variadic parameter `T...` is a `[T]` in the body | `variadic-parameter-is-array` | – | **no**: no run -calls-> Repo.find |
| a call on the subclass is the override, not the superclass's method it replaces | `override-before-base` | – | yes |
| `x(args)` on a value is a call of its type's `callAsFunction` | `call-as-function` | – | **no**: no run -calls-> Scale.callAsFunction |
| a member the type does not declare is a call of its `subscript(dynamicMember:)` | `dynamic-member-lookup` | – | **no**: no run -calls-> Bag.subscript |
| the argument labels of an initializer choose among its overloads | `initializer-by-label` | – | yes |
| `self.init(…)` calls the initializer of the same type the labels name | `self-init-delegation` | – | yes |
| `super.init(…)` is the superclass's designated initializer | `super-init` | – | yes |
| a subclass with no designated initializer of its own is built by its superclass's | `inherited-initializer` | – | **no**: no run -calls-> Base.init |
| `S(a: 1, b: 2)` of a struct with no initializer calls the memberwise initializer of S | `memberwise-initializer` | – | yes |
| a value bound from a failable initializer's result is of the type | `failable-initializer` | – | yes |
| `E(rawValue:)` constructs the enum, whose methods the bound value has | `enum-raw-value-initializer` | – | yes |
| `x[i]` on a type with a declared subscript is of the type that subscript returns | `user-subscript` | – | yes |
| subscripts of one type are overloaded by their parameters | `subscript-overload-by-type` | – | yes |
| `T[i]` is a `static subscript` of T | `type-subscript` | – | yes |
| `a op b` is the static method named `op` of the operand's type | `infix-operator-method` | – | yes |
| `op x` is the `static prefix func` named `op` of the operand's type | `prefix-operator-method` | – | yes |
| `x(args)` on a `@dynamicCallable` value is a call of its `dynamicallyCall` | `dynamic-callable` | – | **no**: no run -calls-> Exchange.dynamicallyCall |
| a declared member is found before the dynamic-member subscript | `dynamic-member-declared-first` | – | yes |
| `@W` on a property names the wrapper type W | `property-wrapper-attribute` | – | **no**: no Form.age -references-> Clamped |
| `_x` is the synthesized storage: an instance of the wrapper type | `property-wrapper-storage` | – | **no**: no Form.run -calls-> Clamped.limit |
| `$x` is the wrapper's `projectedValue`, whose type has the members | `property-wrapper-projected-value` | – | **no**: no Form.run -calls-> Proj.check |
| the attribute's arguments and an assigned value choose the wrapper's initializer | `property-wrapper-initializer` | – | **no**: no Form.age -calls-> a.swift:Clamped.init@9 |
| `@B` on a function names the result builder type B | `result-builder-attribute` | – | yes |
| a function built by a result builder calls the builder's static `buildBlock` | `result-builder-methods` | – | **no**: no numbers -calls-> ArrayBuilder.buildBlock |
| `self.x` is the property even when a parameter has the name x | `self-qualifies-property` | – | yes |
| an unqualified name in a type method is a type-level member, not the instance one of its name | `static-method-body-sees-type-members` | – | **no**: has Tracker.go -calls-> a.swift:Tracker.unlock@6 |
| `Self.m()` is a static method of the type around | `self-type-static` | – | yes |
| a stored property with no written type has the type of its initial value | `property-typed-by-value` | – | yes |
| `oldValue` in `didSet` is the property's type | `observer-old-value` | – | yes |
| `newValue` in a setter is the property's type | `setter-new-value` | – | yes |
| a type name is looked up without the protocol extensions' members first: the module's type wins over a typealias an extension adds | `type-before-protocol-extension-type` | – | yes |
| `T.Item` is the typealias a type declares to satisfy an associated type | `member-typealias-type` | – | yes |
| `T.Item` of a conforming type with no typealias is the type its witness gives | `associated-type-witness` | – | **no**: no run -calls-> Repo.find |
| a requirement a protocol restates is found on the protocol, not on the one it inherits | `subprotocol-restated-requirement` | – | yes |
| `&x` passes the variable itself: the call writes it | `inout-argument-writes` | – | yes |
| an infix operator is the operator function declared for the operand types | `infix-operator-declared` | – | yes |
| assigning to a tuple of names sets each part: every name is written | `tuple-assignment-writes` | – | yes |
| `c ? A() : B()` is a value of the branches' type | `ternary-branch-type` | – | yes |
| `(x as? T)?.m()` is T's m: `as?` gives an optional of the type | `as-optional-chain` | – | yes |
| `f(x as Any)` selects the overload for the type written after `as` | `as-picks-overload` | – | **no**: has run -calls-> a.swift:Log.write@6 |
| `self.name` is the member where a parameter of that name hides it | `self-disambiguates-parameter` | – | yes |
| `self.init(…)` calls the initializer whose labels the arguments match | `delegating-initializer` | – | yes |
| `super.init(…)` calls the superclass initializer whose labels match | `super-initializer` | – | yes |
| an `if` expression's value has the type of its branches | `if-expression-value` | 5.9– | yes |
| `[r = e]` in a capture list makes a constant r of the type of e, hiding the outer r | `capture-list-binding` | – | yes |
| where an optional is expected, `.name` is a member of the wrapped type | `implicit-member-optional` | – | yes |
| `.shared.make()` chains from the static member of the type the context implies | `implicit-member-chained` | 5.4– | **no**: no run -calls-> Repo.make; run -reads-> Repo.shared |
| `\T.prop` refers to T's property | `key-path-property` | – | **no**: no run -references-> Repo.size |
| a trailing closure matches only a parameter that structurally resembles a function type | `trailing-closure-picks-overload` | – | **no**: no run -calls-> a.swift:Job.make@6 has run -calls-> a.swift:Job.make@2 |
| a labeled trailing closure matches the parameter of its label | `labeled-trailing-closure` | 5.3– | **no**: no run -calls-> a.swift:Job.start@6 has run -calls-> a.swift:Job.start@2 |
| `T.m` used as a value is T's method | `unapplied-method-reference` | – | **no**: no run -indirect_call-> Repo.find |
| `T.init` used as a value is the initializer its type context selects | `initializer-as-value` | – | **no**: no run -indirect_call-> a.swift:Repo.init@5 |
| `type(of: x).make()` calls the static make of x's type | `type-of-static` | – | yes |
| `t.0` is the first element of a tuple | `tuple-member` | – | yes |
| `m.move(by:)` names the overload whose argument names are written | `member-with-argument-names` | – | **no**: no run -indirect_call-> a.swift:Mover.move@6 |
| `x.self` is x | `postfix-self-value` | – | yes |
| `T.self` is a use of the type T | `type-self` | – | yes |
| `g[0]` is the result of the subscript its type declares | `subscript-of-a-type` | – | yes |
| `opt!.m()` is the wrapped type's m | `forced-value` | – | yes |
| `[self]` in a capture list lets the closure call the type's methods unqualified | `escaping-capture-self` | 5.3– | yes |
| a chain of optional properties `a.b?.c?.m()` types each link by the property's wrapped type | `optional-chain-levels` | – | yes |
| `a?.make()?.m()` continues from what an optional-returning method returns | `optional-method-chain` | – | yes |
| a dictionary subscript is an optional of the value type: `d[k]?.m()` | `dictionary-subscript-optional` | – | yes |
| `if let r = x as? T` binds r as a T | `if-let-as` | – | yes |
| `case let r as T:` binds r as a T in the case body | `switch-case-let-as` | – | **no**: no run -references-> Repo |
| `catch E.case` names the enum E | `catch-enum-pattern` | – | yes |
| with `throws(E)`, the implicit `error` of a bare `catch` is an E | `catch-error-typed` | 6.0– | **no**: no run -calls-> Failure.describe |
| `throw .case` names a case of the function's error type | `typed-throw-implicit-member` | 6.0– | yes |
| `await a.m()` is the actor type's method | `actor-method` | 5.5– | yes |
| `async let r = f()` binds r as the type f returns | `async-let-binding` | 5.5– | yes |
| `super[i]` is the superclass's subscript | `super-subscript` | – | yes |
| an assignment through optional chaining writes the last property of the chain's wrapped type | `optional-chain-assignment` | – | yes |
| `init` called on a metatype value is the held type's initializer, giving that type | `metatype-value-init` | – | yes |
| `t.label` is the tuple element of that label, typed by its declared type | `tuple-label-member` | – | **no**: no run -calls-> Repo.find |
| `self.m()` in a static method is the static m of the type | `self-in-static-method` | – | yes |
| a typealias of a tuple type: `p.0` is the tuple's first element type | `swift-tuple-typealias` | – | **no**: no run -calls-> Repo.find |
| a typealias of `[T]`: `rs[0]` is a T | `swift-array-typealias` | – | **no**: no run -calls-> Repo.find |
| a type declared in an extension is a nested type: `Outer.Inner` is it | `swift-extension-nested-type` | – | **no**: no run -calls-> Outer.Inner.find |
| `t.0` on a parameter typed `(Repo, Int)` is a Repo | `swift-tuple-index` | – | yes |
| `t.top` on `(top: Repo, n: Int)` is a Repo | `swift-tuple-label` | – | **no**: no run -calls-> Repo.find |
| `make().r` on a function returning `(r: Repo, n: Int)` is a Repo | `swift-tuple-result` | – | **no**: no run -calls-> Repo.find |
| calling a `() -> Repo` parameter gives a Repo | `swift-function-type-result` | – | yes |
| `a[0][1]` on `[[Repo]]` is a Repo | `swift-nested-array` | – | **no**: no run -calls-> Repo.find |
| `Array<Repo>` is `[Repo]`: its `first` is an optional Repo | `swift-array-written-long` | – | yes |
| `d["a"]!` on `Dictionary<String, Repo>` is a Repo | `swift-dictionary-written-long` | – | yes |
| `if let v = d["x"]` on `[String: Repo]` binds a Repo | `swift-dictionary-subscript-bound` | – | yes |
| `d["a"]![0]` on `[String: [Repo]]` is a Repo | `swift-dictionary-of-arrays` | – | **no**: no run -calls-> Repo.find |
| `o!` on `Optional<Repo>` is a Repo | `swift-optional-written-long` | – | yes |
| a `Repo!` parameter's `.find()` is Repo's | `swift-implicitly-unwrapped` | – | yes |
| a call through `P & Q` is the requirement of whichever protocol declares it | `swift-protocol-composition` | – | yes |
| `make().ping()` where `make() -> some P` is P's requirement | `swift-opaque-result` | 5.1– | **no**: no run -calls-> P.ping has run -calls-> Both.ping |
| a `let` assigned a `some P` call is a P | `swift-opaque-result-local` | 5.1– | **no**: no run -calls-> P.ping has run -calls-> Both.ping |
| `x: some P`, `x.ping()` is P's requirement | `swift-opaque-parameter` | 5.7– | yes |
| a call on `any P` (and on `[any P]`'s element) is P's requirement | `swift-boxed-protocol` | 5.6– | yes |
| `type(of: b).shared()` is the static method of b's type | `swift-type-of-metatype` | – | yes |
| `t.init().find()` on `t: Repo.Type` is Repo's find | `swift-metatype-initializer` | – | yes |
| a `-> Self` method called on a Sub gives a Sub | `swift-self-result-subclass` | – | **no**: no run -calls-> Sub.go |
| `Self.shared()` in a subclass is the superclass's static method | `swift-self-static-member` | – | yes |
| `Self.make().ping()` in a protocol extension is the protocol's requirements | `swift-protocol-extension-self` | – | **no**: no Maker.run -calls-> Maker.ping |
| `x: R` where `R: P`, `x.ping()` is P's requirement | `swift-protocol-inherited-requirement` | – | yes |
| inside `Box<Item: Sizable>` the name `Item` is the type parameter, not the project's struct `Item` | `swift-type-parameter-hides-type` | – | yes |
| `first(xs)` with `xs: [Repo]` and `first<T>(_ xs: [T]) -> T` is a Repo | `swift-generic-result-by-argument` | – | **no**: no run -calls-> Repo.find |
| in `extension Stack where Element: Sizable`, `items[0].size()` is Sizable's | `swift-extension-where-bound` | – | **no**: no Stack.run -calls-> Sizable.size |
| `func run() -> Int where T: Sizable` makes `v.size()` Sizable's | `swift-method-where-bound` | – | **no**: no Wrapper.run -calls-> Sizable.size |
| `where A == Tag`: `a.size()` is Tag's | `swift-same-type-requirement` | – | **no**: no run -calls-> Tag.size |
| `where C.Element == Thing`: `c.get()` gives a Thing | `swift-associated-same-type` | – | **no**: no run -calls-> Thing.ping |
| `use(a)` with `a: A` where `A: P` is `use<T: P>`, not `use<T: Q>` | `swift-generic-overload-by-constraint` | – | **no**: has run -calls-> a.swift:use@25 |
| `s.name()` on `Stack<A>` with `A: P` is the `where Element: P` extension's | `swift-extension-overload-by-where` | – | **no**: has run -calls-> a.swift:Stack.name@23 |
| `b[0].v` on `[Box<Repo>]` is a Repo | `swift-generic-argument-in-array` | – | **no**: no run -calls-> Repo.find |
| `let x = b.v` on `Box<Repo>` is a Repo | `swift-generic-member-local` | – | **no**: no run -calls-> Repo.find |
| `s.twice()` on `Stack<Repo>`, `twice() -> Element` from an extension, is a Repo | `swift-generic-extension-element` | – | yes |
| `C.Element` names `Container.Element`, never a struct `Element` | `swift-dependent-member-type` | – | yes |
| `s[0]` on a type with `subscript(i: Int) -> Thing` is a Thing | `swift-subscript-declared-result` | – | yes |
| a `for` variable over `Set<Repo>` is a Repo | `swift-set-for-in` | – | yes |
| `for (_, v) in d` over `[String: Repo]` binds v as a Repo | `swift-dictionary-for-pairs` | – | **no**: no run -calls-> Repo.find |
| `var xs = [Repo]()`: `xs[0]` is a Repo | `swift-empty-array-initializer` | – | yes |
| `let xs = [Repo()]`: `xs[0]` is a Repo | `swift-array-literal-element` | – | yes |
| a type nested in `Svc` hides the module's `Repo` inside `Svc` | `swift-nested-type-hides-global` | – | yes |
| a type written in a subclass can be a type nested in its superclass, ahead of a top-level type of the same name | `inherited-nested-type` | – | yes |
| `o.st.n = 1` with a struct `st` writes st (its setter runs); with a class it does not | `member-of-a-struct-property-writes-the-property` | – | yes |

### c (78 of 78)

ISO C, 6.2.1 'Scopes of identifiers', 6.2.2 'Linkages of identifiers'.

Found by: the specification 14, a compiler 0, comparison 0, the grammar 5, the language's own tools 1, a sweep of them 58. With the place it was read in the language's own tools: 62.

| Rule | Case | Versions | Engine |
|---|---|---|---|
| a function is in scope after its declaration in the file | `same-file` | all | yes |
| a function declared in an included header is the one another file defines | `external-linkage` | all | yes |
| a `static` function of the file wins over an external one of its name | `static-wins` | all | yes |
| a local variable hides a function of its name | `local-hides-function` | all | yes |
| a function put in a struct's slot is what a call through the slot reaches | `function-pointer-slot` | all | yes |
| a `typedef struct` names the struct written in it | `typedef-struct` | all | yes |
| a call before the definition, after a prototype, is of the definition | `forward-declaration` | all | yes |
| a function passed by name is a use of it | `callback-argument` | all | yes |
| `x.f = func;` puts func in the slot f | `slot-assignment` | all | yes |
| a file-level variable is read and written by the functions that name it | `global-variable` | all | yes |
| `extern T x;` is the variable another file defines | `extern-variable` | all | yes |
| a `static inline` function of an included header is called | `header-inline` | 99+ | yes |
| `a->b->c` reads the field of the struct the field points to | `struct-field-chain` | all | yes |
| a call through a parameter is no call of a function of its name | `typedef-function-pointer` | all | yes |
| the type a local is declared with is a use of it | `local-declaration-type` | – | yes |
| a `typedef` of a named type is a use of that type | `typedef-names-its-type` | – | yes |
| a struct tag and a function of one name are in different name spaces | `tag-name-space` | – | yes |
| a local variable hides a file-level variable of its name, for its block only | `local-hides-variable` | – | yes |
| a name declared in an inner block is out of sight after the block: the file-level one is meant again | `block-scope-ends` | – | yes |
| the scope of a name begins just after its declarator: the name in its own initializer is the new one | `own-initializer` | – | yes |
| a function's name is in scope in its own body (the declarator is complete) | `recursive-call` | – | yes |
| a label is in a name space of its own: `goto done` names no variable `done` | `label-name-space` | – | yes |
| a `static` function of another file is no candidate: a declared external function is the one meant | `internal-linkage-invisible` | – | yes |
| a later declaration without `static` keeps the internal linkage of the earlier `static` one: the file's own function | `static-then-plain-redeclaration` | – | yes |
| `extern T x;` in a block names the object of external linkage another file defines | `block-scope-extern` | – | yes |
| a function declared in a block is the external function another file defines | `block-scope-function-declaration` | – | yes |
| a file-level `const` object has external linkage in C (not internal as in C++): another file's `extern const` is it | `const-has-external-linkage` | – | yes |
| a `static` local is a name of its function only: it hides the file-level variable of its name | `local-static` | – | yes |
| a member name is in the name space of its struct: `r->pos` is the field, never the variable or function of that name | `member-name-space` | – | yes |
| each struct has its own members: `a->pos` is the field of a's struct, though another struct has one of that name | `members-of-two-structs` | – | yes |
| a tag and a typedef name of one spelling are different names: `struct item` is the tag, `item` the typedef | `tag-and-typedef` | – | yes |
| an enumerator is an ordinary identifier of the file: a use is the enumerator of the file's enum, not another file's of that name | `enumerator` | – | yes |
| a local variable hides a typedef name of its spelling in its block; the typedef is used outside | `typedef-hidden-by-local` | – | yes |
| a designator names a member of the type initialized, not a variable of that name | `designated-initializer` | – | yes |
| the members of an anonymous union are members of the struct around it | `anonymous-union-member` | 11– | yes |
| a struct declared incomplete and defined later is one type: its members are read through the earlier name | `forward-declared-tag` | – | yes |
| a struct defined in a block hides the file-level tag of its name there | `local-tag-hides` | – | yes |
| a struct defined inside another struct is a type of the enclosing scope, not of the outer struct (unlike C++) | `nested-struct-file-scope` | – | yes |
| a typedef of a typedef is the struct it names: `p->pos` is the struct's field | `typedef-chain` | – | yes |
| a `case` label names an enumerator of the enum | `enumerator-in-case` | – | yes |
| a variable declared in a `for` head is a name of the loop only | `for-declaration-scope` | – | yes |
| a parameter hides a file-level variable of its name in the function's body | `parameter-hides-global` | – | yes |
| a parameter of an old-style (K&R) definition hides a file-level variable of its name | `old-style-parameter` | – | yes |
| a tentative definition and the definition after it are one object | `tentative-definition` | – | yes |
| o->read(1) calls through the member of struct ops, not the file-level static function read | `c-call-through-member-not-function` | – | yes |
| a static local named like a file-level variable is its own object; only the function without it touches the file-level one | `c-static-local-hides-file-variable` | – | yes |
| a parameter named like an enumerator hides it in the function; another function reads the enumerator | `c-local-hides-enumerator` | – | yes |
| a local variable hides a file-level variable of its name | `local-hides-file-variable` | – | yes |
| `(f)(x)` is a call of f | `parenthesized-callee` | – | yes |
| an enumerator named in an expression is a use of that enumerator | `enumerator-use` | – | yes |
| a function named in a `_Generic` association is a use of it | `generic-selection-names-are-uses` | 11– | yes |
| `o->read()` calls the member read, not a function named read | `call-through-slot` | – | yes |
| `(*f)(x)` calls f and `&f` is a use of f | `function-designator-dereferenced` | – | yes |
| a member selected from a call's result or a cast is the member of that type | `member-of-call-result` | – | yes |
| `items[i].v` reads the member of the element type | `member-of-array-element` | – | yes |
| `n->next->v` through a typedef'd pointer reads the struct's members | `typedef-pointer-member` | – | yes |
| a struct tag declared inside a struct is a tag of the enclosing scope | `nested-struct-tag-file-scope` | – | yes |
| a member whose name is a typedef's does not hide the typedef | `member-named-like-typedef` | – | yes |
| a typedef of an incomplete struct is the struct defined later | `typedef-before-definition` | – | yes |
| an enumerator of an enum written in a struct is a name of the file scope | `enumerator-of-struct-member-enum` | – | yes |
| a local variable hides an enumerator of its name | `local-hides-enumerator` | – | yes |
| an enumerator used in the initializer of a later one is that enumerator | `enumerator-in-later-initializer` | – | yes |
| a parameter hides a file-level variable of its name | `parameter-hides-file-variable` | – | yes |
| a parameter declared in a K&R declaration list hides a file-level variable | `old-style-parameter-hides-file-variable` | – | yes |
| a function in a positional initializer goes to the member at its position | `positional-initializer` | – | yes |
| `.write = f, .read = g` puts f in write and g in read, out of declaration order | `designator-by-name-not-position` | – | yes |
| `.ops.read = f` puts f in the read slot of the struct type of the member ops | `nested-designator` | – | yes |
| `{ {f}, {g} }` puts both f and g in the slot of the element type | `initializer-table` | – | yes |
| a compound literal's designated initializer puts a function in the slot | `compound-literal-slot` | – | yes |
| `static int (*fp)(void) = helper;` is a use of helper | `initializer-names-function` | – | yes |
| a local's initializer names the local itself | `local-initializer-sees-its-own-name` | – | yes |
| a function declared in a header included through another header is the one the other file defines | `transitive-include` | – | yes |
| a written macro call is a use of the macro's definition | `macro-invocation-names-the-macro` | – | yes |
| a typedef and a struct tag of one name name different types | `typedef-and-tag-of-one-name` | – | yes |
| a struct tag declared in a block does not hide a file-level object of its name | `block-tag-beside-object` | – | yes |
| `o->st.len` is the member of the untagged struct a typedef names, read and written through a field of it | `untagged-typedef-struct-member` | – | yes |
| a member of an untagged union a typedef names is written through a struct value holding it | `untagged-typedef-union-member` | – | yes |
| writing a member through `.` writes the member or variable it is stored in, up to the first `->` | `dot-member-write-writes-the-member-around-it` | – | yes |

### cpp (277 of 331)

ISO C++, [basic.lookup] (unqualified, qualified and argument-dependent lookup), [class.member.lookup], [dcl.ambig.res].

Found by: the specification 32, a compiler 0, comparison 0, the grammar 6, the language's own tools 10, a sweep of them 283. With the place it was read in the language's own tools: 295.

| Rule | Case | Versions | Engine |
|---|---|---|---|
| a call on an object is the member the class declares, defined in another file | `member-declared-in-header` | all | yes |
| `ns::f()` is f of the namespace | `namespace-qualified` | all | yes |
| `using namespace ns;` makes its names available unqualified | `using-namespace` | all | yes |
| a name is looked up in the namespaces around the use | `enclosing-namespace` | all | yes |
| an unqualified name in a member function is a member of the class | `implicit-this` | all | yes |
| a member not in the class is looked up in its bases | `inherited` | all | yes |
| `C::f()` is C's static member | `static-member` | all | yes |
| `T x;` then `x.m()` is T's member | `local-object` | all | yes |
| `T x(f());` declares a variable when f() is no type | `vexing-parse` | all | yes |
| overloads are told apart by the number of arguments | `overload-arity` | all | yes |
| `p->m()` is the member of the pointed-to class | `pointer-member` | all | yes |
| `using R = Repo;` names Repo | `type-alias` | 11+ | yes |
| a data member's declared type gives its members | `field-type` | all | yes |
| `auto r = T();` is a T | `auto-from-construction` | 11+ | yes |
| `auto r = f();` has f's declared result type | `auto-from-result` | 11+ | yes |
| `p->m()` goes through `std::unique_ptr<T>` to T | `unique-ptr` | 11+ | yes |
| `new T()` constructs a T | `new-expression` | all | yes |
| a `const T&` parameter is a T | `const-reference` | all | yes |
| a range-`for` variable over `std::vector<T>` is a T | `range-for` | 11+ | yes |
| `this->f_.m()` is a member of the data member's type | `this-member` | all | yes |
| a call through a base pointer is the base's member | `virtual-base` | all | yes |
| `namespace u = util;` names util | `namespace-alias` | all | yes |
| `using ns::f;` makes f available unqualified | `using-declaration` | all | yes |
| a nested class is a member of the class around it | `nested-class` | all | yes |
| a function of the file's unnamed namespace wins over another file's | `anonymous-namespace` | all | yes |
| an unqualified call finds a function in the namespace of its argument's type | `argument-dependent-lookup` | all | yes |
| a call in a lambda's body is the enclosing function's | `lambda-body` | 11+ | yes |
| a function passed by name is a use of it | `function-as-value` | all | yes |
| a static member defined out of its class is the class's | `out-of-class-static` | all | yes |
| `Page<Item>`'s member typed `T` is an Item | `template-argument` | all | yes |
| a macro between `class` and the name (`class API Env {`) leaves the class a class | `export-macro` | all | yes |
| `T x(1);` constructs a T | `constructor-arguments` | all | yes |
| `T{…}` constructs T | `brace-construction` | – | yes |
| the result type of a member function declared in its class is a use of it | `member-declaration-result` | – | yes |
| a type written as a template argument of a call is a use of it | `explicit-template-argument` | – | yes |
| a trailing result type and a `friend` name their types | `trailing-result-and-friend` | – | yes |
| a member of a derived class hides every member of its name in the base | `derived-member-hides-base` | – | yes |
| `using Base::Get;` brings the base's overloads into the derived class | `using-declaration-of-a-base-member` | – | yes |
| a member of the class comes before a function of the namespace around | `member-before-namespace` | – | yes |
| a member function's body sees members declared after it | `member-declared-later` | – | yes |
| `::f()` is the function of the global namespace, not the namespace around | `global-scope-operator` | – | yes |
| an overload whose parameter type is the argument's exactly wins over one that converts it | `exact-match-before-conversion` | – | yes |
| a function that is no template wins over a template specialization equally good | `non-template-before-template` | – | yes |
| `a + b` calls the `operator+` of a's class | `operator-call` | – | yes |
| a member of an inline namespace is a member of the namespace around | `inline-namespace` | – | yes |
| `T::f()` in a member of T: the name before `::` is the class, not the constructor of its name | `class-before-its-constructor` | – | yes |
| a bare name in a function is the unscoped enumerator of an enum of the namespace | `unscoped-enumerator-bare-name` | – | yes |
| the members of an anonymous union are bound in the union's parent scope: a bare name in a member function is the class's | `anonymous-union-member-is-the-parent-scopes` | – | yes |
| of two member functions that differ in the const of the object, a const object calls the const one | `overload-by-the-constness-of-the-object` | – | yes |
| a friend function defined in a class is found by argument-dependent lookup only, through an argument of that class | `adl-friend-function-defined-in-the-class` | – | yes |
| a function declared extern in a block is the namespace's external one, not another file's static function | `block-scope-extern-names-the-external-function` | – | yes |
| a function of the scope's name hides a class of the same name: the bare name is the function | `function-hides-class-of-its-name` | – | yes |
| the locus of a variable is after its declarator, before its initializer: in `Repo x(x.Find());` x is the new variable, not the outer one | `local-initializer-sees-the-new-variable` | – | yes |
| a name in the declarator before the locus is still the outer one: in `int N[N];` the bound is the outer N | `array-bound-sees-the-outer-name` | – | yes |
| the locus of an enumerator is after its definition: `kStep = kStep` in an enum initializes with the outer kStep | `enumerator-initializer-names-the-outer-variable` | – | yes |
| after a member's declaration its name is found in the class scope though the class is incomplete: `int b[X::z];` in X | `member-found-in-an-incomplete-class` | – | **no**: no X.b -references-> X.E.z |
| the range-declaration's locus is after the initializer: in `for (Repo r : r.Items())` the initializer's r is the outer one | `range-for-initializer-sees-the-outer-name` | – | **no**: no run -calls-> Repo.Find |
| a variable declared in a `for` init-statement is out of scope after the loop: the name is the outer one again | `for-init-variable-ends-with-the-loop` | – | yes |
| a variable declared in an inner block hides the outer one up to the block's end, after which the outer name resumes | `inner-block-hides-and-ends` | – | yes |
| the exception-declaration of a handler is in scope in its block only | `handler-parameter-scope` | – | yes |
| a function parameter hides a variable of the namespace around | `parameter-hides-global` | – | yes |
| a parameter of a member function hides a data member of the class | `parameter-hides-member` | – | yes |
| a lambda's parameter hides a local of the function around, in the lambda's body | `lambda-parameter-hides-enclosing-local` | – | yes |
| the body of a function defined out of its namespace is in the namespace's scope: its names come before the global ones | `out-of-line-namespace-member-sees-namespace` | – | yes |
| the body of a member function defined out of its class sees the class's members before the namespace's | `out-of-class-member-sees-class` | – | yes |
| a type named in the parameter list of a member function defined out of its class is looked up in the class first | `out-of-class-parameter-type-is-the-classs` | – | yes |
| a member function body sees a nested class declared after it in the class, before a global class of the name | `body-sees-later-nested-type` | – | yes |
| an enumerator's initializer sees the enumerators before it in its enum, before a variable of the name outside | `enumerator-initializer-sees-earlier-enumerator` | – | yes |
| the name of a scoped enumerator is bound in its enumeration scope only: a bare name outside is the namespace's variable | `scoped-enumerator-is-not-bound-outside` | – | yes |
| a template parameter hides a class of the namespace of its name in the template | `template-parameter-hides-outer-class` | – | yes |
| a variable and a class of one name in a scope: the bare name is the variable, so `x.f()` is a member of the variable's type | `variable-hides-class-in-expressions` | – | yes |
| a function of the inner namespace declared after the use is not found: the outer one is | `declaration-after-the-use-is-not-visible` | – | yes |
| `struct T x;` looks T up type-only: a variable or function of the name hiding the class is skipped | `elaborated-specifier-skips-the-hiding-variable` | – | yes |
| a member of a class hides the one of a virtual base reached along another path (dominance: not an ambiguity) | `virtual-base-member-is-dominated` | – | yes |
| a member found in a nearer base ends the search: the farther base's member of the name is hidden | `intermediate-base-hides-grandbase` | – | yes |
| an unqualified name in a class template with a dependent base is not looked up in that base: it is the namespace's | `dependent-base-is-not-searched` | – | **no**: no Derived.run -calls-> a.cc:helper has Derived.run -calls-> Base.helper |
| a static member of a base found through two base subobjects is one entity: the call is not ambiguous | `static-member-through-two-bases` | – | yes |
| a name a using-directive nominates is found only after the namespaces around it: an inner namespace's own function wins | `using-directive-names-rank-as-the-outer-namespace` | – | yes |
| argument-dependent lookup is not done when unqualified lookup finds a class member: the member is called | `adl-skipped-when-a-class-member-is-found` | – | yes |
| the namespaces of an argument's base classes are associated: a function there is found | `adl-through-a-base-class` | – | yes |
| the namespaces of a class template specialization's type arguments are associated | `adl-through-a-template-argument` | – | yes |
| the associated namespace of a class in an inline namespace is the enclosing non-inline namespace: a function declared there is found | `adl-inline-namespace-set` | – | yes |
| a name before `::` is looked up among namespaces, types and templates only: a variable of the same name does not hide the class | `name-before-scope-operator-ignores-variables` | – | yes |
| `d.B::f()` where B is an alias of a base class names that base's member | `qualified-member-call-through-an-alias` | – | yes |
| `Derived::Base x;` names the base class Base through the injected-class-name found in the derived class | `injected-base-name-through-derived` | – | yes |
| `B::f` finds a name that namespace B only nominates by a using-directive, transitively | `qualified-lookup-through-using-directives` | – | yes |
| a using-directive of a namespace is ignored when the namespace directly declares the name | `qualified-lookup-stops-at-the-declaring-namespace` | – | yes |
| each namespace is searched at most once, so two namespaces that nominate each other still give the names of both | `qualified-lookup-through-mutual-using-directives` | – | yes |
| the name in a namespace-alias-definition is looked up among namespace names only: a local class of the name is skipped | `namespace-alias-looks-for-namespaces-only` | – | yes |
| a function declared static is internal to its file: another file's call of the name is the external one | `static-function-is-the-files-own` | – | yes |
| a const variable of namespace scope has internal linkage: each file's own is the one it reads | `const-variable-has-internal-linkage` | – | yes |
| a substatement of an `if` is a block scope even without braces: a variable declared in it is out of scope after the statement | `selection-substatement-is-a-block-scope` | – | yes |
| a variable declared in an `if` condition is in scope in both substatements and not after the statement | `if-init-variable-in-else-not-after` | 17– | yes |
| a variable declared in a `switch` init-statement is in scope in its body and not after the statement | `switch-init-variable-scope` | 17– | yes |
| the substatement of a loop is a block scope: a variable declared in it is out of scope after the loop | `loop-body-is-a-block-scope` | – | yes |
| the condition and the step of a `for` are in the scope of its init-statement variable | `for-condition-sees-the-init-variable` | – | yes |
| a range-for over a class with no begin/end member calls the free begin/end found by argument-dependent lookup | `range-for-begin-by-argument-dependent-lookup` | – | **no**: no run -calls-> lib.begin; run -calls-> lib.end |
| a range-for over a class that has member begin and end calls them | `range-for-members-begin-and-end` | – | **no**: no run -calls-> Bag.begin; run -calls-> Bag.end |
| a name from an outer scope stays visible up to the locus of the declaration that hides it | `use-before-local-declaration-is-outer` | – | yes |
| `T(x);` is a declaration of x (a parenthesized declarator), hiding a variable x of the namespace | `declaration-ambiguity-is-a-declaration` | – | yes |
| `d.Base::f()` is the member of Base, not the derived class's one of the name | `qualified-member-call-names-the-base` | – | yes |
| ADL ignores using-directives of the associated namespace | `adl-ignores-using-directives` | – | yes |
| default argument names are looked up in the class first | `default-argument-sees-class` | – | **no**: no R.total -calls-> R.limit |
| mem-initializer-id names the member, the argument the parameter, not the global of the name | `mem-initializer-member-and-parameter` | – | yes |
| while condition declaration is visible in the body only | `while-condition-variable-scope` | – | yes |
| nested class member body looks in the enclosing class before the namespace | `nested-class-sees-enclosing-static` | – | yes |
| a namespace definition extends the namespace of its name: a second block sees what the first declared, before the global name | `namespace-reopened-in-another-file` | – | yes |
| `namespace A::B { }` is `namespace A { namespace B { } }`: the body sees the names of A | `nested-namespace-definition` | – | yes |
| `namespace A::inline B { }` makes B an inline namespace of A | `nested-inline-namespace-definition` | – | yes |
| a member of an inline namespace is found by unqualified lookup in the namespace around it | `inline-namespace-member-seen-unqualified-from-the-namespace-around` | – | yes |
| the members of an inline namespace of an inline namespace are members of the outer namespace | `inline-namespace-members-are-transitive` | – | yes |
| a namespace definition without `inline` that extends an inline namespace adds to the same inline namespace | `inline-namespace-reopened-without-inline` | – | yes |
| a name of an unnamed namespace inside A is found as A's own (`A::helper`) | `unnamed-namespace-member-is-a-member-of-the-namespace-around` | – | yes |
| a namespace alias names the namespace it is bound to, also when that was named through another alias or a nested path | `namespace-alias-of-alias-and-nested` | – | yes |
| a namespace-name in a namespace alias or using-directive is looked up among namespace names only: a variable of that name does not hide it | `namespace-name-lookup-ignores-other-names` | – | yes |
| a using-directive's names appear in the nearest namespace holding both it and the nominated one: a name of an inner namespace hides them | `using-directive-names-appear-in-the-nearest-common-namespace` | – | yes |
| a using-directive also makes the names of the namespaces the nominated one nominates | `using-directive-is-transitive` | – | yes |
| a using-directive in a function body makes the names of the namespace usable there | `using-directive-in-a-block` | – | yes |
| names added to a namespace after a using-directive for it can be found through the directive | `using-directive-sees-later-additions` | – | yes |
| a using-declaration names the overloads found where it is written: one added to the namespace afterwards is not called through it, one added before a block's own using-declaration is | `using-declaration-ignores-later-overloads` | – | yes |
| a derived function of the signature of a using-declared base member hides it; one of another signature does not | `derived-declaration-hides-the-using-declared-base-member` | – | yes |
| a using-declaration in a class can name an enumerator: the bare name is then the enumerator | `using-declaration-of-an-enumerator-in-a-class` | – | yes |
| `ns::f` finds a function the namespace brings in with a using-declaration | `using-declaration-in-a-namespace-is-found-by-qualified-name` | – | yes |
| a using-declaration in a block declares the name there, so the function of the name outside is not considered | `block-using-declaration-hides-the-outer-function` | – | yes |
| `using Base::Base;` makes Base's constructors the derived class's: `Derived d(1)` runs Base's constructor taking an int, not the other base's | `inherited-constructor-is-selected-by-the-using-declaration` | – | yes |
| the name an alias-declaration introduces hides the outer class of that name in its block | `alias-declaration-in-a-block-hides-the-class` | – | yes |
| a typedef or alias declared in a class names its type for the members and, qualified, outside | `member-type-alias` | – | yes |
| `typedef struct { ... } Name;` makes Name the type: its fields have the types written | `typedef-of-an-unnamed-struct` | – | yes |
| `ns::T x;` is the class T of that namespace, not the one of another namespace or the global one | `qualified-type-name` | – | yes |
| `class T x;` names the class T even where a variable of the name T hides it | `elaborated-specifier-sees-the-class-behind-a-variable` | – | **no**: no run -calls-> Repo.Find |
| `decltype(x) y;` declares y with x's type | `decltype-of-a-variable` | – | yes |
| `decltype(f())` is the declared result type of f | `decltype-of-a-call` | – | yes |
| a function declared `auto` has the type of what it returns | `deduced-return-type` | – | yes |
| every declarator of an `auto` declaration has the type its own initializer gives | `auto-with-several-declarators` | – | yes |
| `auto s = r;` gives s the type of r | `auto-copies-a-variables-type` | – | yes |
| `T x(U());` where U is a class declares a function x, so U is not constructed there | `vexing-parse-with-a-type-declares-a-function` | – | **no**: no run -references-> Seed has run -calls-> Seed; run -calls-> Random |
| in the body of `T::f` the class T is searched before the namespace the definition is in | `out-of-class-body-sees-the-class-before-the-namespace` | – | yes |
| after the `A::` of a declarator-id, names in the parameters are looked up in A first | `out-of-class-parameter-type-is-the-classs` | – | yes |
| `void V::f()` written in the namespace around V defines V::f: calls of V::f reach that definition, not the f of an unrelated global V | `namespace-member-defined-in-an-enclosing-namespace` | – | yes |
| a function declared in a block is a member of the innermost enclosing namespace: the call reaches it, not the global function of the name | `block-scope-declaration-names-the-namespace-member` | – | **no**: no app.run -calls-> app.helper has app.run -calls-> a.cc:helper |
| a friend function defined in a class binds no name in the namespace: it is found by argument-dependent lookup, beside a function of the same name taking another type | `friend-defined-in-a-class-is-found-through-its-argument` | – | yes |
| a definition `int A::f()` outside its class does not introduce f into the namespace: a bare f there is still the namespace's own | `out-of-line-member-definition-introduces-no-name` | – | yes |
| `f(const char*)` and `f(char*)` are two functions: an argument of type const char* picks the first | `overload-by-pointee-constness` | – | yes |
| `f(char p[])` declares the function `f(char*)`: a later definition written with the array form defines the declared function, beside an overload on const char* | `array-parameter-is-the-pointer-parameter` | – | yes |
| a function with defaults takes the calls that leave them out | `default-arguments-make-fewer-arguments-viable` | – | yes |
| defaults added by a later declaration of the function count for calls after it | `default-argument-added-by-a-later-declaration` | – | yes |
| the names in a default argument are looked up where it is written, not at the call | `default-argument-names-are-the-declarations` | – | yes |
| a default argument is a complete-class context: it sees every member of the class | `default-argument-sees-members-declared-later` | – | yes |
| a parameter or local of the name of a field hides the field in the body | `parameter-hides-the-field` | – | yes |
| the names of a structured binding are the members of the struct in order, with their types | `structured-binding-of-a-struct` | – | **no**: no run -calls-> Repo.Find; run -calls-> Other.Find |
| an unscoped enumerator's name is bound in the scope around the enum; a scoped one's is not | `unscoped-enumerator-is-in-the-enclosing-scope` | – | yes |
| `E::x` is the enumerator x of E, not that of another enum | `scoped-enumerator-by-qualified-name` | – | yes |
| an enumerator of an enum written in a class is a member: a member function and `A::x` find it before a global of the name | `enumerator-of-a-class-member-enum` | – | yes |
| `using enum E;` makes E's enumerators usable unqualified in its scope, before a global of the name | `using-enum-declaration` | 20– | **no**: no run -reads-> Fruit.Orange has run -reads-> a.cc:Orange |
| the declarations of an `extern "C" { }` block belong to the namespace around it | `linkage-specification-establishes-no-scope` | – | yes |
| two declarations of a C-linkage function of one name declare the same function whatever their namespaces | `c-linkage-functions-of-different-namespaces-are-one` | – | **no**: no run -calls-> A.f |
| `extern int x;` declares the variable defined with external linkage elsewhere, not another file's static variable of the name | `extern-variable-names-the-external-definition` | – | yes |
| a class declared in a function hides a class of its name outside it, for the rest of the block | `local-class-hides-the-global-class` | – | yes |
| the members of an anonymous union are members of the class around it | `anonymous-union-member-is-the-classs` | – | yes |
| a trailing return type after `A::f` is looked up in A first | `cpp-trailing-return-type-sees-class-scope` | – | yes |
| `using Base::x;` in a derived class: x in its member is Base's field, not the global x | `cpp-using-declaration-base-data-member` | – | yes |
| an elaborated-type-specifier looks up only types: a function of the same name does not hide the class, and a plain call stat() is the function | `cpp-elaborated-type-ignores-function-of-name` | – | yes |
| `struct Item*` names the class where a function Item hides it; `Item(p)` calls the function | `elaborated-type-specifier-names-the-class` | – | yes |
| an enumerator of an enum declared in a class is found as the class's member before a global enumerator of the name | `class-enumerator-is-a-member` | – | yes |
| a default member initializer names a member function declared later in the class, not the namespace's function of that name | `default-member-initializer-sees-later-member` | – | yes |
| a nested class's function body finds a static member of the enclosing class declared after the nested class, before a namespace function | `nested-class-body-sees-later-enclosing-member` | – | yes |
| in `int X::f(int t = count)` the default argument is X::count, not the global count | `out-of-class-default-argument-is-in-class-scope` | – | yes |
| in `int X::f(T t)` the type T is X::T | `out-of-class-parameter-type-is-the-member-type` | – | yes |
| `a.operator int()` calls the conversion function of a's class, not another class's | `conversion-function-named-explicitly` | – | **no**: no Run -calls-> X.operator int |
| `g().reschedule()` calls g and the static member of g's result type, not a function reschedule of the namespace | `static-member-called-through-an-expression` | – | yes |
| the initializer of `process::run_chain` reads process::running, not the global running | `static-data-initializer-is-in-class-scope` | – | **no**: has a.cc -reads-> a.cc:running |
| in `void Outer::Inner::f` defined outside, `s` is Outer::s, not the global s | `nested-class-out-of-class-body-sees-enclosing-static` | – | **no**: no Outer.Inner.f -writes-> Outer.s has Outer.Inner.f -writes-> a.cc:s |
| a nested class defined as `class E::I2` has the qualified name E.I2 and its member is found through `E::I2 i; i.m()` | `nested-class-defined-outside-its-class` | – | **no**: no E.run -calls-> E.I2.m |
| `i` in a member of a class with an anonymous union holding `int i` is the class's i, not the global i | `anonymous-union-member-is-the-classs` | – | yes |
| a member of a local class calls the namespace's function and its `s` is the function's static local, not the global s | `local-class-body-sees-namespace-names-through-its-function` | – | yes |
| `R r; r.g()` in a function that declares its own struct R is the local class's g | `local-class-hides-global-class` | – | yes |
| `struct D : Base` in a namespace that has a function Base inherits the global class Base | `base-name-lookup-is-type-only` | – | yes |
| `B::f()` in `D::f` calls B's f, not D's own | `qualified-call-bypasses-override` | – | yes |
| `A::val = B::val` writes A's val and reads B's val | `qualified-member-picks-the-subobject` | – | yes |
| `n = 1` in a class derived twice from L is L::n, not the global n | `static-through-two-bases` | – | yes |
| D2::f() overrides B::f(); D::f(int), which hides it, does not | `override-matches-the-signature-not-the-visible-name` | – | yes |
| `peek(x)` with a class X that defines `friend int peek(X)` calls the friend, not the global `peek(long)` | `hidden-friend-found-by-adl` | – | yes |
| `Box() : count(1)` initializes Box::count, not the global count | `mem-initializer-names-the-member` | – | yes |
| `C() : GlobalA()` calls the constructor of A, the class the typedef names, not of C's other base | `mem-initializer-base-by-typedef` | – | yes |
| `Derived() : Base(1)` constructs the base class Base | `base-initializer-calls-base-constructor` | – | yes |
| `X() : v_(Make())` calls X::Make, not the namespace's Make | `mem-initializer-argument-is-in-class-scope` | – | yes |
| `D d("x")` with `using B::B;` calls B(const char*), not B(int) | `inherited-constructor` | – | yes |
| `a != b` on a class with only operator== calls that class's operator== | `rewritten-inequality-is-equality` | 20– | yes |
| `a < b` on a class with a (defaulted) operator<=> calls it, not another class's operator< | `rewritten-relational-is-spaceship` | 20– | yes |
| the injected-class-name found first in a member of the class hides a function of the same name in an outer scope: `Node(1)` inside ns::Node constructs the class, not the global function Node | `injected-class-name-hides-outer-function` | – | yes |
| the expression of a mem-initializer is looked up in the scope of the constructor, so a constructor parameter hides a data member of the same name there: `v(m.read())` uses the parameter m | `mem-initializer-expression-sees-parameter` | – | yes |
| the trailing return type of a member function defined outside its class is in the scope of the class: `auto Box::get() -> Id` is Box::Id, not the global Id | `out-of-class-trailing-result-in-class-scope` | – | yes |
| in a class template with a dependent base, an unqualified `helper()` binds to the namespace function where the template is defined, not to the member of the instantiated base | `dependent-base-not-searched` | – | yes |
| on a const object `t.Get()` is the const overload, not the non-const one | `const-object-const-overload` | – | yes |
| `u.Make(1)` on an object picks the static `Make(int)` by its arguments, not the non-static overload | `static-member-through-object` | – | yes |
| `Buf().Take()` on a temporary is the `&&` overload, not the `&` one | `ref-qualified-member` | – | **no**: has Run -calls-> a.cc:Buf.Take@3 |
| `f(1, 2)` on an object is the `operator()` of its class taking two arguments | `function-call-operator` | – | yes |
| `a + b` on class objects calls a free `operator+(const Money&, const Money&)` | `free-operator-function` | – | yes |
| `a + b` on `shop::Money` calls `shop::operator+` by argument-dependent lookup, not the same-looking `other::operator+` | `operator-found-by-adl` | – | yes |
| inside `B::f`, `a + a` on two `A` objects is the global `operator+`, not B's member `operator+` | `expression-operator-ignores-member-functions` | – | yes |
| `a != b` calls the class's `operator==` (C++20 rewritten candidate) | `not-equal-rewritten-to-equal` | 20– | yes |
| `5 == a` calls the member `Id::operator==(int)` as its reversed form | `reversed-equality-candidate` | 20– | yes |
| `a < b` calls the class's `operator<=>` (C++20 rewritten candidate) | `relational-rewritten-to-spaceship` | 20– | yes |
| with both `operator<=>` and `operator<` declared, `a < b` is `operator<` | `relational-before-rewritten` | 20– | yes |
| `a \| b` on enum values calls the free `operator\|` declared for the enum | `enumeration-operator` | – | yes |
| `Box b("x")` calls the constructor taking a `const char*`, not the one taking an `int` | `direct-initialization-picks-by-argument` | – | yes |
| `Box b = 1;` calls the non-explicit `Box(double)`, never `explicit Box(int)` | `copy-initialization-skips-explicit-constructors` | – | **no**: no Make -calls-> a.cc:Box.Box@5 |
| `Seq s{1, 2}` calls the `std::initializer_list<int>` constructor, not `Seq(int, int)` | `initializer-list-constructor-first` | – | **no**: no Make -calls-> a.cc:Seq.Seq@7 has Make -calls-> a.cc:Seq.Seq@5 |
| `Pad(1)` calls `Pad(int, int = 4)`, not the overload with three parameters and no defaults | `default-argument-viable` | – | yes |
| `Log(1, 2, 3)` calls `Log(int, ...)`; `Log(int)` has too few parameters | `ellipsis-viable` | – | yes |
| `Show(p)` with an `int*` calls `Show(T*)`, not `Show(T)` | `function-template-more-specialized` | – | **no**: no Run -calls-> a.cc:Show@6 has Run -calls-> a.cc:Show@2 |
| `Put(s)` with a `short` calls `Put(int)` (promotion), not `Put(long)` (conversion) | `promotion-before-conversion` | – | yes |
| `Show(3)` calls `Show(double)` (standard conversion), not `Show(Name)` through `Name(int)` | `standard-before-user-conversion` | – | yes |
| `F(b)` with `B b` calls `F(B&)`, not `F(A&)` of its base | `derived-to-base-reference` | – | yes |
| `Use(7)` calls `Use(const int&)`; `Use(int&)` cannot bind the literal | `const-reference-takes-rvalue` | – | yes |
| `F(pc)` with a `C*` calls `F(B*)`, the nearest base, not `F(A*)` | `derived-pointer-to-nearest-base` | – | yes |
| `F(pb)` with a `B*` calls `F(A*)`, not `F(void*)` | `pointer-to-base-before-void-pointer` | – | yes |
| `Show(p)` with an `int*` calls `Show(const void*)`, not `Show(bool)` | `pointer-to-bool-is-worse` | – | yes |
| `F(p)` with an `int*` calls `F(int*)`, not `F(const int*)` | `qualification-conversion-better` | – | yes |
| `int (*p)(int) = &Twice;` names `Twice(int)`, not `Twice(double)` | `address-of-overload-by-target` | – | **no**: no Run -references-> a.cc:Twice@5 |
| `d + 1` on a `Derived` calls `Base::operator+` | `inherited-operator` | – | yes |
| `a.operator+(b)` calls the class's `operator+` | `explicit-operator-call` | – | yes |
| `-a` calls `operator-()`, not `operator-(const V&)` | `unary-and-binary-operator-of-one-name` | – | yes |
| `b = 5` calls `Box::operator=(int)`, not `operator=(const Box&)` through the converting constructor | `assignment-by-operand-type` | – | yes |
| `add_(1)` on a data member of class type calls that class's `operator()` | `call-operator-on-member-object` | – | yes |
| `g[1][2]` calls `Grid::operator[]` and then `Row::operator[]` | `subscript-operator-chain` | – | yes |
| `h->Run()` calls `Handle::operator->` and then `Target::Run` | `arrow-operator` | – | yes |
| `c++` calls `operator++(int)`, not the prefix `operator++()` | `prefix-and-postfix-increment` | – | yes |
| `2.5_km` calls `operator""_km` | `user-defined-literal` | – | **no**: no Dist -calls-> operator""_km |
| A hidden friend operator is a candidate of an operator expression through ADL on its class's namespace. | `cpp-over-hidden-friend-operator-by-adl` | – | yes |
| Derived d(3) with using Base::Base calls the Base constructor that takes int. | `cpp-over-inherited-constructor-picked-by-argument` | – | yes |
| A mem-initializer naming the class itself calls the sibling constructor whose parameters fit the arguments. | `cpp-over-delegating-constructor-by-arity` | – | yes |
| Load(c) on a non-const lvalue picks Load(Cfg&) over Load(const Cfg&). | `cpp-over-less-cv-qualified-reference-wins` | – | yes |
| Log('a') calls Log(int) (promotion), not Log(...). | `cpp-over-ellipsis-is-worst-conversion` | – | yes |
| Pick(Red) calls Pick(int), not Pick(long). | `cpp-over-enum-promotes-to-int` | – | yes |
| static_cast<double(*)(double)>(&Twice) names Twice(double). | `cpp-over-address-of-overload-in-cast` | – | **no**: no run -references-> a.cc:Twice@2 |
| inside a template, a type or constant template parameter hides the global class or variable of its name | `template-parameter-hides-global` | – | **no**: has pick -reads-> i |
| the type named by a default template argument is the one visible in the template's own scope, not the user's | `default-template-argument-in-template-scope` | – | **no**: no n.Box -references-> a.cc:n.Item@5 |
| a type-constraint or requires-clause names a concept: a use of that concept | `concept-in-type-constraint` | 20– | **no**: no shrink -references-> Small; grow -references-> Large |
| `r.template find<Item>(1)` calls the member template find of r's class, and Item is a use | `template-keyword-member-template-call` | – | **no**: no run -calls-> Repo.find |
| a constant written as a template argument is the one lookup finds from the use (the class's own member before a global) | `template-argument-expression-is-looked-up` | – | **no**: no Buf.run -reads-> Buf.N |
| of two function templates of one name, a type argument calls the one with a type parameter and a constant argument the one with a constant parameter | `template-argument-kind-selects-overload` | – | **no**: no type_arg -calls-> a.cc:make@2 has type_arg -calls-> a.cc:make@7 |
| `pick<int>(1)` calls the function template, never the non-template of the same name | `template-id-ignores-non-template-functions` | – | **no**: no run -calls-> a.cc:pick@6 has run -calls-> a.cc:pick@1 |
| a class template written as the argument of a template template parameter is a use of that template (the qualified one, not a namesake) | `template-template-argument` | – | yes |
| `template<class T> int Box<T>::size()` is Box's member: its body calls Box's own twice, and a call on a Box<int> reaches it | `out-of-line-member-of-class-template` | – | **no**: no Box.size -calls-> Box.twice |
| a deduction guide `S(U) -> S<...>;` declares no callable named S; `S x{A()}` constructs the class S | `deduction-guide-is-no-function` | 17– | yes |
| `A<int>::B b; b.get()` calls the get of A's member class B defined outside A, not the global B's | `out-of-line-member-class-of-class-template` | – | **no**: no run -calls-> A.B.get has run -calls-> a.cc:B.get@2 |
| `X<int>::s` and a bare `s` in a member of X read X's static member, not a global s | `out-of-line-static-member-of-class-template` | – | **no**: no X.read -reads-> X.s |
| a call of a member template defined out of line reaches the class's member, not a namesake function | `out-of-line-member-template` | – | yes |
| `ac.f(1)` is the non-template member, `ac.f<>(1)` the member template | `non-template-member-before-member-template` | – | **no**: no generic -calls-> a.cc:A.f@6 has generic -calls-> a.cc:A.f@3 |
| `f<>(i)` inside D::f(int) calls D's member template, not the base's virtual f nor D::f(int) itself | `member-template-calls-by-empty-argument-list` | – | **no**: no a.cc:D.f@12 -calls-> a.cc:D.f@10 has a.cc:D.f@12 -calls-> a.cc:D.f@12 |
| a function parameter pack hides a global of its name in the body of the function | `function-parameter-pack-hides-global` | – | yes |
| every argument of a template parameter pack's argument list names its type | `variadic-template-arguments` | – | yes |
| the names an init-capture pack introduces are the lambda's captures, not a global of the name | `init-capture-pack-hides-global` | 20– | yes |
| a friend function template defined in a class is called as a namespace function, never as a member of the class or of another class's function of the name | `friend-function-template-defined-in-class` | – | yes |
| `Box<int*> b; b.get()` is the partial specialization's get, `Box<int> b; b.get()` the primary template's | `partial-specialization-chosen-by-arguments` | – | **no**: no pointer -calls-> a.cc:Box.get@10 has pointer -calls-> a.cc:Box.get@3 |
| `A<char, 2>::g` is the member the partial specialization declares and defines out of line; `A<char, 0>::f` is the primary's | `partial-specialization-members-are-its-own` | – | **no**: no special -calls-> A.g |
| `conv(p)` is the function template declared in the header the calling file includes, not the same-named template of another file's header | `function-template-of-the-included-header` | – | yes |
| in `template<class Item, class U = Item>` the default names the template parameter Item, not the global class Item | `cpp-default-template-argument-names-earlier-parameter` | – | yes |
| `f<int>(s)` with no visible f: ADL on s's type finds ns::f, never other::f | `cpp-adl-finds-template-id-name` | 20– | yes |
| `Runner<&cb>` names the cb whose type is `void(int)`, not the other overload | `cpp-template-argument-picks-overload-by-parameter-type` | – | **no**: no start -references-> a.cc:cb@1 |
| `template<class U> friend class Peer;` in namespace b is b::Peer, not the global Peer | `cpp-friend-template-innermost-namespace` | – | yes |
| of two function templates both deducible, the more specialized (f(T*)) is the one a pointer call means | `partial-ordering-function-templates` | – | **no**: has run -calls-> a.cc:f@1 |
| `Leaf<Item>` with `template<class T> using Leaf = Page<T>;` is `Page<Item>`: its members are Page's, typed by Item | `alias-template-specialization` | – | yes |
| a non-dependent call in a template binds at the definition: a better overload declared after the template is not considered | `non-dependent-name-bound-at-definition` | – | **no**: no g -calls-> a.cc:f@1 has g -calls-> a.cc:f@5 |
| an unqualified call in a class template whose base is `Base<T>` is not a member of that base: it is the function of the namespace around | `dependent-base-not-searched-unqualified` | – | **no**: has D.f -calls-> Base.g |
| `this->g()` in a class template with base `Base<T>` is Base's member, not the function of the namespace around | `this-arrow-searches-dependent-base` | – | yes |
| `Box* next;` in `template<class T> struct Box` is a Box<T>: `next->get()` is Box's member | `injected-class-name-is-the-class` | – | yes |
| in `template<class T> struct X`, a member `T t;` is of the parameter T, not of a global `struct T`: `t.go()` binds no `T.go` | `template-parameter-hides-outer-type` | – | yes |
| in an out-of-class member of `template<class T> struct A : B`, a name `B` is the base class B before the template parameter named B | `base-class-before-template-parameter` | – | **no**: no a.cc:A.f@6 -calls-> B.ping |
| `A<T>::g()` inside `template<class T> struct A` is A's own member g, not the function g of the namespace around | `current-instantiation-qualified-member` | – | yes |
| in `template<class T> struct C : A, T`, an unqualified `m` is A's member (the non-dependent base), not the global m | `non-dependent-base-found-beside-dependent-base` | – | yes |
| `x.size()` on a parameter of type T names no project member in the template, even when one class has a `size` | `dependent-receiver-member-binds-nothing` | – | yes |
| a call on `Stream<char>` is a member of `template<> struct Stream<char>`, not of the primary template | `explicit-class-specialization-members` | – | **no**: no run -calls-> Stream<char>.put has run -calls-> Stream.put |
| `f<>(1)` is the function template f, not the non-template `int f(int)` | `empty-template-argument-list` | – | **no**: no run -calls-> a.cc:f@1 has run -calls-> a.cc:f@2 |
| In `template<class V> void N::A<V>::f()` defined out of class, `V` is the template parameter and not the `N::V` of the class's namespace | `template-parameter-hides-namespace-name-out-of-class` | – | **no**: no N.A.f -calls-> N.A.touch |
| A nested class of a class template that derives from the enclosing template's own A<T> finds the base's member `M` before the enclosing class B's `M` | `current-instantiation-base-of-nested-class` | – | **no**: no A.B.C.use -calls-> A.M.go |
| `this->Find()` is the member of the current class, not the free function of the same name | `this-pointer-call` | – | yes |
| a lambda in a member function sees the members of the class around it, before the namespace's functions | `lambda-in-member-sees-class` | – | yes |
| a call in a default member initializer is the class's member, not the namespace's function of the name | `default-member-initializer-sees-members` | – | **no**: no A.n -calls-> A.Helper |
| a member of an anonymous union is a member of the enclosing class | `anonymous-union-member` | – | yes |
| `r->~Repo()` calls the destructor of Repo | `explicit-destructor-call` | – | yes |
| `R::Make()` where R aliases Repo is Repo's member | `alias-qualified-static` | – | yes |
| `decltype(r)::Make()` is the static member of r's class | `decltype-qualifier` | – | **no**: no run -calls-> Repo.Make |
| a local closure variable named like a free function is what a call of that name means | `lambda-variable-hides-function` | – | yes |
| `[r = Other()]` makes r in the body an Other, not the outer Repo r | `init-capture-hides-outer` | – | yes |
| a lambda's parameter `Other r` hides the enclosing `Repo r` | `lambda-parameter-hides-local` | – | yes |
| `t[0].Find()` goes through Table::operator[] to Repo::Find | `subscript-operator` | – | yes |
| an element of a C array or a pointer is of the element type | `builtin-subscript-element` | – | yes |
| `add(1)` on a local object `add` calls Adder::operator(), not the free function `add` | `call-operator-of-object` | – | yes |
| `d.Base::Get()` is Base's Get though Derived declares one | `qualified-member-call` | – | yes |
| `Repo(1).Find()` is a call of Repo's constructor and of Repo::Find | `functional-cast-result` | – | yes |
| `r.Find()` and `r.Make()` (static, through an object) are Repo's, not the free functions of those names | `member-access-ignores-free-function` | – | yes |
| `d.Helper()` and `p->Helper()` on a Derived are Base::Helper, not the free Helper | `member-access-finds-base-member` | – | yes |
| `c++` calls the postfix operator++ (with the int dummy parameter), not the prefix one | `postfix-increment-operator` | – | yes |
| `dynamic_cast<Derived*>(b)->Run()` is Derived::Run and references Derived | `dynamic-cast-result` | – | yes |
| `typeid(Repo)` is a use of the class Repo | `typeid-type-operand` | – | yes |
| `static_cast<Derived*>(b)->Run()` is Derived::Run and references Derived | `static-cast-result` | – | yes |
| `reinterpret_cast<Derived*>(b)->Run()` is Derived::Run and references Derived | `reinterpret-cast-result` | – | yes |
| Base::Get() in a member function calls Base's Get, not the derived override | `cpp-qualified-base-member-call-in-member` | – | yes |
| unqualified call finds the function of the argument type's namespace by ADL | `cpp-adl-finds-argument-namespace-function` | – | yes |
| the type written in const_cast<T> is looked up in the scopes around the cast | `const-cast-type` | – | yes |
| `-m` calls the unary operator- of m's class | `unary-operator-call` | – | yes |
| `*h` calls operator* of h's class | `indirection-operator-call` | – | yes |
| `&g` calls operator& of g's class when it declares one | `address-of-operator-call` | – | yes |
| `&Derived::Get` names the Base::Get that qualified lookup in Derived finds | `pointer-to-member-names-base-member` | – | yes |
| `double (*f)(double) = &twice;` is the double overload | `address-of-overload-by-target-type` | – | **no**: no run -references-> a.cc:twice@5 |
| `++c` calls operator++ of c's class | `prefix-increment-operator` | – | yes |
| `co_await r;` calls Ready's await_resume | `co-await-calls-awaiter-members` | – | **no**: no Run -calls-> Ready.await_resume; Run -calls-> Ready.await_ready |
| `sizeof(Item)` names the Item of the namespace around | `sizeof-type-id` | – | yes |
| `new Node` calls Node's own operator new, hiding the global one | `class-operator-new` | – | **no**: no Make -calls-> Node.operator new |
| `::new (3) Node` calls the global operator new, not Node's | `scope-operator-new` | – | **no**: no Make -calls-> operator new |
| `delete n` calls Node's own operator delete | `class-operator-delete` | – | **no**: no Drop -calls-> Node.operator delete |
| `delete r` calls Repo's destructor | `delete-calls-destructor` | – | yes |
| `(Item*)p` names the Item of the namespace around | `c-style-cast-type` | – | yes |
| `(int)m` calls Money's operator int | `conversion-function-call` | – | **no**: no Total -calls-> Money.operator int |
| `a < b` calls the operator< of a's class | `relational-operator-call` | – | yes |
| `a != b` calls the operator== of a's class | `inequality-rewritten-to-equality` | – | yes |
| `a = b` calls the operator= of a's class | `assignment-operator-call` | – | yes |
| `a += b` calls operator+= of a's class and not its operator+ | `compound-assignment-operator-call` | – | yes |
| `return 5;` in a function returning Wrapper calls Wrapper's converting constructor | `return-converting-constructor` | – | yes |
| `util::total(o)` is util's total, never the function of the argument's namespace | `adl-not-for-qualified-name` | – | yes |
| a class member found by ordinary lookup turns argument-dependent lookup off: the member wins even when a namespace function fits better | `adl-not-when-a-member-is-found` | – | yes |
| a bare call in Outer::Inner is Outer's static member, not the global function of its name | `nested-class-sees-outer-static` | – | yes |
| `Find()` in a lambda in Repo::Run is Repo::Find | `lambda-implicit-this-member` | – | yes |
| a == b with only B::operator==(A) is the reversed candidate b == a: a call of B's operator== | `cpp-eq-reversed-candidate` | 20– | yes |
| a cast to a class type calls the class's constructor, not another class's | `cpp-cast-to-class-calls-constructor` | – | yes |
| return {a, b} is a call of the return type's constructor | `cpp-return-braced-list-calls-constructor` | – | yes |
| a non-member operator+ in the operand class's namespace is the one called | `cpp-operator-plus-found-by-adl` | – | yes |
| writing a member through `.` writes the member it is stored in; through `->` it does not | `dot-member-write-writes-the-member-around-it` | – | yes |
| `T x(f);` where `f` names a function of the file and no type declares a variable `x` of type T, constructed with `f` | `declaration-with-a-function-argument-is-a-variable` | – | yes |

### ruby (84 of 149)

Ruby documentation, 'Calling Methods' and Module#ancestors (method lookup), 'Modules and Classes' (constant lookup).

Found by: the specification 29, a compiler 2, comparison 1, the grammar 0, the language's own tools 5, a sweep of them 112. With the place it was read in the language's own tools: 120.

| Rule | Case | Versions | Engine |
|---|---|---|---|
| a bare name that is no local is a method of self | `implicit-self` | – | yes |
| a local variable hides a method of its name | `local-hides-method` | – | yes |
| a method not in the class is looked up in its superclass | `superclass` | – | yes |
| the methods of an included module are instance methods | `include` | – | yes |
| the methods of an extended module are methods of the class itself | `extend` | – | yes |
| `def self.m` is called through the class | `class-method` | – | yes |
| `C.new.m` is C's instance method | `new-then-method` | – | yes |
| a local assigned `C.new` has C's methods | `local-typed-by-value` | – | yes |
| `super` is the method of the same name further up | `super` | – | yes |
| `A::B` is the constant B of A | `nested-constant` | – | yes |
| a constant is looked up in the modules written around the use | `lexical-constant` | – | yes |
| a class opened again in another file is the same class | `reopened-class` | – | yes |
| an instance variable assigned `C.new` in initialize has C's methods | `instance-variable-typed` | – | yes |
| the methods of a prepended module come before the class's | `prepend` | – | yes |
| `def self.f` in a module is called through the module | `module-function` | – | yes |
| a method under `class << self` is a class method | `singleton-class` | – | yes |
| an `attr_reader` gives what its instance variable holds | `attr-reader-typed` | – | yes |
| a class written `X = Struct.new(…) do … end` has the methods of its block | `struct-with-block` | – | yes |
| a constant assigned a class names that class | `constant-alias` | – | yes |
| `self.class.m` is a class method | `self-class` | – | yes |
| `super(x)` is the method of the same name further up | `super-with-arguments` | – | yes |
| `r&.m` is r's m | `safe-navigation` | – | yes |
| a method named with `?` is called like any other | `predicate-name` | – | yes |
| `class A < Shop::Base` inherits from the namespaced class | `namespaced-superclass` | – | yes |
| a module of a required file can be included | `include-across-files` | – | yes |
| `C.new(…)` constructs C | `new-with-arguments` | – | yes |
| a top-level method of a required file is in scope | `top-level-method` | – | yes |
| a call in a block is the enclosing method's | `block-body` | – | yes |
| a private method is called with an implicit receiver | `private-method` | – | yes |
| of two included modules with a method of one name, the one included last is found first | `last-include-first` | – | yes |
| a method of the class comes before an included module's | `class-before-included-module` | – | yes |
| a constant of a module around the use comes before one of the class's ancestors | `lexical-constant-before-ancestor` | – | yes |
| a block's parameter is a name of the block: it hides a method of its name there | `block-parameter-hides-a-method` | – | yes |
| a name is a local only after the assignment that makes it one: before it, it is a method call | `local-only-after-assignment` | – | yes |
| a bare name that is no local is a method call as a hash's value too (`{ status: status }`); the key names nothing | `bare-name-as-a-hash-value` | – | yes |
| a constant nested in a module (`Faraday::Response::Logger`) is no bare name outside it: in a block at the top level `Logger` is the top level's (the standard library's) | `nested-constant-is-no-bare-name` | – | yes |
| a bare call is a method of `self`: `URI(url)` in a spec is `Kernel#URI`, not `Faraday::Utils.URI`, a method of a module the spec neither is in nor includes (a top-level `include M` would make it M's) | `module-method-is-no-bare-call` | – | yes |
| a local assigned inside a block is no local after it: the bare name is a method call | `block-assignment-does-not-leak` | – | **no**: no C.run -calls-> C.helper |
| a local of the enclosing scope is the name inside a block: no method call | `outer-local-visible-in-block` | – | yes |
| a name after `;` in a block's parameters is a local of the block: inside it hides a method, after the block it is a method call again | `block-local-parameter` | – | **no**: no C.run -calls-> C.helper |
| a `for` variable is a local of the method (no new scope), inside the loop and after it | `for-variable-is-a-local` | – | **no**: has C.run -calls-> C.helper |
| an assignment that never runs (`x = 2 if false`) still makes the name a local for the rest of the scope | `local-made-by-the-parser` | – | yes |
| `helper()` and `self.helper` call the method although a local `helper` exists | `parens-or-self-call-a-method-beside-a-local` | – | yes |
| an instance variable assigned `C.new` in a superclass's initialize has C's methods in a subclass's method | `instance-variable-shared-with-subclass` | – | yes |
| `@repo` assigned in the class body belongs to the class object, not to the instances whose methods read `@repo` | `instance-variable-class-level-is-separate` | – | **no**: no Svc.run -calls-> Repo.find has Svc.run -calls-> Other.find |
| `@@repo` assigned `C.new` in a superclass body has C's methods in a subclass's method | `class-variable-shared-with-subclass` | – | **no**: no Sub.run -calls-> Repo.find |
| `$repo` assigned `C.new` at the top level has C's methods in a method of another class | `global-variable-everywhere` | – | **no**: no Svc.run -calls-> Repo.find |
| `self.value = 1` calls `value=`; `value = 1` is a local assignment | `assignment-method-needs-a-receiver` | – | **no**: no C.writer -calls-> C.value= |
| `c.total += 1` calls both `total` and `total=` of c's class | `abbreviated-assignment-calls-reader-and-writer` | – | **no**: no run -calls-> C.total= |
| `helper \|\|= 1` makes `helper` a local: the bare name after it is no call | `or-assign-makes-a-local` | – | **no**: has C.run -calls-> C.helper |
| names on the left of a multiple assignment (nested, splat) are locals: a later bare use is no call | `multiple-assignment-declares-locals` | – | **no**: has C.run -calls-> C.helper |
| `self.value, other = 1, 2` calls `value=` | `multiple-assignment-attribute-target` | – | **no**: no C.run -calls-> C.value= |
| a local of the class body is no local inside a `def`: the bare name there is a call of the method | `def-is-a-scope-gate` | – | **no**: no C.run -calls-> C.helper |
| a name in a decomposed parameter `def run((helper, x))` is a local of that method, not a call | `method-argument-decomposition-is-local` | – | yes |
| `def run(&helper)` makes `helper` a local that hides a method of its name | `block-argument-is-a-local` | – | yes |
| `when Repo` inside a module names the module's Repo, not the top-level one | `case-when-constant-lexical` | – | **no**: has Shop.Svc.run -references-> Repo |
| `in Repo` inside a module names the module's Repo, not the top-level one | `pattern-constant-lexical` | – | **no**: no Shop.Svc.run -references-> Shop.Repo |
| `in [*, Integer, *helper]` binds `helper` as a local: the bare name in the body is no call | `find-pattern-rest-binds` | – | **no**: has C.run -calls-> C.helper |
| `in [first, Integer => helper, *rest]` binds `helper` as a local: the bare name in the body is no call | `pattern-binds-locals` | – | **no**: has C.run -calls-> C.helper |
| `in {helper:} if helper` binds `helper` as a local: no call in the guard or the body | `hash-pattern-key-binds-a-local` | – | **no**: has C.run -calls-> C.helper |
| `^helper` reads the local; `^(helper)` with no local calls the method | `pin-uses-local-or-expression` | – | yes |
| A bare name in a default value is an earlier parameter, not a call of the method of that name. | `ruby-default-argument-sees-earlier-parameter` | – | yes |
| A keyword parameter is a local of the method: the bare name is no method call. | `ruby-keyword-parameter-is-local` | – | yes |
| a module opened again in the same file is one module: its methods see each other | `module-reopened-in-one-file` | – | yes |
| a method defined twice in a class is the later definition: the first is replaced | `redefined-method-last-wins` | – | **no**: no A.run -calls-> a.rb:A.hello@6 has A.run -calls-> a.rb:A.hello@2 |
| `module Outer::Inner::Leaf` defines Leaf inside Outer::Inner: `Outer::Inner::Leaf.make` is its method | `compact-module-definition` | – | **no**: no run -calls-> Outer.Inner.Leaf.make |
| a module defined as `module A::B` has A out of its nesting: a constant of A is not seen bare there, the top level's is | `compact-nesting-has-no-outer-constants` | – | **no**: no A.B.run -calls-> Limit.max |
| a module written inside another has the outer one in its nesting: the outer's constant comes before the top level's | `nested-module-sees-outer-constants` | – | **no**: has A.B.run -calls-> Limit.max |
| `self.m` in a class method is the class's own method `def self.m`, never the instance method of that name | `self-in-a-class-method-is-the-class` | – | **no**: no A.build -calls-> a.rb:A.make@6 has A.build -calls-> a.rb:A.make@2 |
| `::Name` is the top level's constant even where a module around has one of that name | `top-level-constant-prefix` | – | **no**: no A.B.run -calls-> Limit.max |
| `A::Name` is looked up in A and its ancestors only: a top-level constant of that name is not what it means | `scoped-constant-is-not-the-top-level-one` | – | yes |
| `include M` at the top level makes M's instance methods bare names of the file's code | `toplevel-include-makes-bare-names` | – | **no**: no run -calls-> Util.twice |
| a constant in a method of a module is looked up where the method is written, not in the class that includes the module | `module-method-constant-is-lexical` | – | yes |
| a constant of an included module is found through the ancestors, before the top level's | `constant-of-an-included-module` | – | **no**: has Box.run -calls-> Limit.max |
| a method made a module function (`module_function` after `def`) is called through the module | `module-function-declaration` | – | yes |
| a module that extends itself is called through the module: `Util.twice` is its instance method | `extend-self` | – | yes |
| `self.m` finds the same method as the bare `m`: the class's own before a superclass's | `self-receiver-is-the-same-method` | – | yes |
| a call of an `alias`ed name is a call of the method it was aliased to, not of a superclass's method of the alias's name | `alias-names-the-original` | – | **no**: no A.run -calls-> A.current has A.run -calls-> Base.legacy |
| a method `undef`ed in a class is not found: the lookup does not go on to the superclass's | `undef-stops-the-lookup` | – | **no**: has A.run -calls-> Base.hello |
| a class opened again without its superclass still has the one it was first written with | `reopened-class-omits-superclass` | – | **no**: no A.run -calls-> Base.helper has A.run -calls-> b.rb:helper |
| a class inheriting from BasicObject has no Object in its ancestors: a bare name does not mean a top-level method | `basic-object-has-no-top-level-methods` | – | **no**: has Blank.run -calls-> helper |
| a method the subclass redefines is the one a bare call in the subclass means, not the superclass's | `subclass-method-overrides` | – | yes |
| a constant not in the nesting is looked up in the ancestors of the class around: a superclass's comes before the top level's | `constant-of-the-superclass` | – | **no**: has Child.run -calls-> Limit.max |
| a class method of a superclass is called through the subclass; the subclass's instance method of that name is not it | `class-method-is-inherited` | – | **no**: no run -calls-> A.build has run -calls-> a.rb:B.build@8 |
| after `using M`, a call on C is the refined method of M, before it the method of C | `refinement-active-after-using` | – | **no**: no after -calls-> M.foo has after -calls-> C.foo |
| a method written outside the scope of `using` calls the original, even when called from within it | `refined-method-called-from-outside-the-scope` | – | yes |
| `using M` inside a class is active in the rest of that class body only, not in a reopening of the class | `using-ends-with-the-class-body` | – | **no**: no Foo.during -calls-> M.foo |
| a refinement of the receiver's class is looked at before the class's own method of that name | `refinement-before-the-class-own-method` | – | **no**: no run -calls-> M.foo has run -calls-> Child.foo |
| a method of the class earlier in the ancestor chain wins over a refinement of a later ancestor | `earlier-ancestor-beats-a-later-refinement` | – | yes |
| when no earlier ancestor has the method, a refinement of a later ancestor gives it | `refinement-of-a-superclass-method` | – | **no**: no run -calls-> M.foo |
| of two refinements of one class that both define the method, the one activated later wins | `later-using-is-looked-at-first` | – | **no**: no run -calls-> M2.foo |
| of two prepended modules with a method of one name, the one prepended last is found first | `last-prepend-first` | – | yes |
| `super` in a refined method is the method of the refined class | `super-in-a-refinement-is-the-refined-class` | – | **no**: no M.foo -calls-> C.foo |
| `super` in a prepended module's method is the method of the class it is prepended to | `super-from-a-prepended-module` | – | **no**: no Traced.run -calls-> A.run |
| `using C` where module C includes modules that refine a class activates their refinements | `using-a-module-that-includes-refinements` | – | **no**: no run -calls-> A.foo has run -calls-> K.foo |
| `alias :new :old` and `alias_method :new, :old` alias in the same way | `alias-with-symbols` | – | **no**: no A.run -calls-> A.current has A.run -calls-> Base.other |
| a method of an included module comes before the superclass's | `included-module-before-superclass` | – | yes |
| a module included in a module is an ancestor of every class that includes the outer one | `module-included-in-a-module` | – | **no**: has A.run -calls-> hello |
| a class method of an extended module comes before the one the superclass has | `extended-module-before-superclass-class-method` | – | yes |
| a `def self.m` of the class comes before an extended module's m | `class-method-before-extended-module` | – | yes |
| a prepended module's method comes before a method of the class itself | `prepend-before-the-class-own-method` | – | **no**: no A.run -calls-> Traced.label has A.run -calls-> A.label |
| including a module that is already an ancestor through the superclass changes nothing: a module included between wins | `include-of-a-module-the-superclass-has-is-ignored` | – | **no**: no Sub.run -calls-> B.hello has Sub.run -calls-> A.hello |
| the lexical scopes are asked for their own constants only: a superclass of an outer class does not give its constants to a class written inside | `outer-class-ancestors-are-not-searched` | – | yes |
| `Child::Name` finds Name in a superclass of Child | `scoped-constant-through-ancestors` | – | **no**: has run -calls-> Order.total |
| `require_relative 'util'` is the util.rb beside the requiring file, not another util.rb of the project | `require-relative-is-relative-to-the-file` | – | yes |
| a top-level method of a file the caller requires is in scope, one of a file nothing requires from it is not | `a-file-sees-only-what-it-requires` | – | yes |
| an alias is the method found when it was written: a later redefinition of the original does not change it | `alias-keeps-the-method-it-copied` | – | **no**: no A.run -calls-> Base.current |
| a method written after `using M` calls the refined method wherever it is called from | `ruby-refinement-active-where-method-written` | – | **no**: no MUser.call_foo -calls-> m.rb:M.foo has MUser.call_foo -calls-> c.rb:C.foo |
| using a module activates every one of its refine blocks, so a call on the second refined class means that block's method, not the class's own | `ruby-refinements-of-one-module-all-active` | – | **no**: no use_arr -calls-> a.rb:ToS.to_s2@18 has use_arr -calls-> a.rb:Arr.to_s2 |
| of the refinements of one class in D and in a module D includes, the one written in D is looked at first | `ruby-refinement-descendant-before-included` | – | **no**: no run -calls-> a.rb:D.foo has run -calls-> a.rb:X.foo |
| super in a refinement's method with another refinement of the class active at the super is that refinement's method, not the class's | `ruby-super-in-refinement-next-refinement` | – | **no**: no run -calls-> a.rb:B.foo; B.foo -calls-> a.rb:A.foo |
| a method defined under `class << Repo` at the top level is Repo's class method, overriding the superclass's | `ruby-singleton-class-opened-outside` | – | **no**: no run -calls-> a.rb:Repo.find has run -calls-> a.rb:Base.find |
| A call with an explicit receiver `x.m` is a method of the receiver's class, not of the self around it, even when self has a method of that name | `explicit-receiver-is-not-self` | – | yes |
| `R::m` with a lowercase name designates a receiver: it is a call of R's method m | `double-colon-receiver` | – | yes |
| In `a.f.g` g is looked up in the class of what f returns: the class its last expression constructs | `chain-through-last-expression` | – | yes |
| `&.` skips one call only: each link of `a&.b&.c` is a call, resolved on the type of the one before | `safe-navigation-chain` | – | yes |
| A keyword argument written without a value (`m(helper:)`) reads the name from the context: the local of that name, else a call of the method of self | `keyword-shorthand-reads-the-name` | 3.1– | **no**: no C.from_method -calls-> C.helper |
| The label of a keyword argument (`m(helper: 1)`) names a parameter, never a call of a method of that name | `keyword-argument-name-is-no-call` | – | yes |
| A block-local parameter (`\|x; name\|`) is a local of the block: it hides a method of its name there, and a plain name in another block is still the method | `block-local-variable-hides-a-method` | – | yes |
| `m(*x)` calls `to_a` of x's class | `splat-unpacks-through-to_a` | – | **no**: no run -calls-> Name.to_a |
| `m(**x)` calls `to_hash` of x's class | `double-splat-unpacks-through-to_hash` | – | **no**: no run -calls-> Name.to_hash |
| The operand of `&` is an expression: a bare name that is no local is a call of a method of self | `block-conversion-operand-is-a-call` | – | yes |
| Of several prepended modules the last prepended is searched first | `last-prepended-first` | – | yes |
| Prepended modules come before the class's own method | `prepended-before-the-class-own-method` | – | **no**: no A.run -calls-> Traced.hello has A.run -calls-> A.hello |
| The modules a module includes are among its ancestors: a class that includes M finds N's methods | `module-included-in-module` | – | yes |
| `obj.attr = v` calls the method `attr=` (not `attr`) | `assignment-method-call` | – | **no**: no run -calls-> C.attr= has run -calls-> C.attr |
| A bare `attr = v` is a local assignment, never a call of `attr=`; `self.attr = v` is | `bare-assignment-is-a-local-not-an-assignment-method` | – | **no**: no C.other -calls-> C.attr= |
| A method name ends with `!` or `?` as part of the name: `save!` and `save` are two methods | `method-name-with-bang-and-predicate-distinct` | – | yes |
| An operator expression `a + b` is a call of `+` on the left operand's class | `operator-is-the-left-operands-method` | – | **no**: no run -calls-> Money.+ |
| `-obj` is a call of `-@` | `unary-operator-method` | – | **no**: no run -calls-> C.-@ |
| `obj[a, b]` calls `[]` and `obj[a, b] = c` calls `[]=` | `element-reference-and-assignment-methods` | – | **no**: no read -calls-> C.[]; write -calls-> C.[]= |
| The class of a call's result is the class its method's `return` or last expression constructs | `chain-through-explicit-return` | – | yes |
| A `def` of an existing method replaces it: of two definitions of one method in a class, a call means the later | `later-definition-overrides` | – | yes |
| A class of the core library reopened by the project has the methods the project adds: a literal's method is looked up in it | `reopened-core-class-method` | – | **no**: no run -calls-> String.shout |
| A positional parameter is a local of the method: it hides a method of its name in the body | `parameter-hides-a-method` | – | yes |
| A rest (`*x`), keyword-rest (`**x`) or block (`&x`) parameter is a local of the method too | `rest-and-block-parameters-hide-a-method` | – | yes |
| A default value sees the parameters before it as locals: `b = a` reads the parameter, and a parameter named like a method hides it | `default-value-sees-earlier-parameter` | – | yes |
| A default value naming a parameter that comes later is no local yet: the name is a call of the method | `default-value-before-its-parameter-is-a-call` | – | **no**: no C.run -calls-> C.b |
| An optional parameter is a local of the method: it hides a method of its name | `optional-parameter-hides-a-method` | – | yes |
| A keyword parameter is a local of the method: it hides a method of its name | `keyword-parameter-hides-a-method` | – | yes |
| `f(...)` forwarding is a call of f whose arguments name nothing; with leading arguments too | `argument-forwarding-call` | 2.7– | yes |
| Anonymous `*`, `**` and `&` forwarded in a call are no names: the call is still a call of its method | `anonymous-argument-forwarding-call` | 3.2– | yes |
| Of `a << b` the method is the one of a's class, not b's | `left-operand-decides-the-method` | – | **no**: no run -calls-> Log.<< |
| Names inside a parenthesised parameter are locals of the method and hide a method of the same name | `ruby-decomposed-parameter-is-local` | – | yes |
| An operator assignment on an attribute calls the receiver class's reader and writer, not another class's | `ruby-op-assign-calls-reader-and-writer` | – | **no**: no Runner.go -calls-> Counter.total= |
| The result of `x.a = v` is v, so a call chained on it is a method of v's class, whatever a= returns | `ruby-assignment-expression-value-is-argument` | – | **no**: no Box.run -calls-> Seed.grow; Box.run -calls-> Box.value= |
| `m 1, key:` followed by an expression: the label is a parameter name and the next expression is its value | `ruby-omitted-keyword-value-parsed-as-next-expression` | – | yes |
| The unary `!` and the binary `!=` are methods looked up in the operand's class | `ruby-not-and-not-equal-are-methods` | – | **no**: no Check.run -calls-> Flag.!; Check.differ -calls-> Flag.!= |
| A splat of an object whose class defines no to_a is no call of a to_a of another class | `ruby-splat-without-to-a-calls-nothing` | – | yes |

### php (143 of 202)

PHP Manual, 'Namespaces: Name resolution rules', 'Classes and Objects' (inheritance, traits, static).

Found by: the specification 31, a compiler 2, comparison 0, the grammar 1, the language's own tools 3, a sweep of them 165. With the place it was read in the language's own tools: 168.

| Rule | Case | Versions | Engine |
|---|---|---|---|
| `use N\C;` binds C | `use` | – | yes |
| `use N\C as D;` binds D | `use-alias` | – | yes |
| `\N\C` names C whatever the current namespace | `fully-qualified` | – | yes |
| `Sub\C` is relative to the current namespace | `qualified-relative` | – | yes |
| an unqualified class name is of the current namespace | `same-namespace` | – | yes |
| `$this->m()` is the class's method | `this` | – | yes |
| a method not in the class is looked up in its parent | `inherited` | – | yes |
| `parent::m()` is the parent class's m | `parent` | – | yes |
| `self::m()` and `static::m()` are the class's own | `self-static` | – | yes |
| the methods of a used trait are methods of the class | `trait` | – | yes |
| a property's declared type gives its members | `typed-property` | – | yes |
| a variable assigned `new C()` has C's methods | `new-then-method` | – | yes |
| an unqualified function call falls back to the global function | `function-fallback` | – | yes |
| `use function N\f;` binds f | `use-function` | – | yes |
| a promoted constructor parameter is a typed property | `constructor-promotion` | – | yes |
| a method's declared result gives the members of what it returns | `return-type` | – | yes |
| a `?T` parameter is a T | `nullable-parameter` | – | yes |
| `$r?->m()` is $r's m | `nullsafe` | – | yes |
| a closure's `use ($x)` variable keeps its type | `closure-use` | – | yes |
| an arrow function's typed parameter has that type | `arrow-function-parameter` | – | yes |
| a call through an interface type is the interface's method | `interface-typed` | – | yes |
| `use N\{A, B};` binds both | `group-use` | – | yes |
| `C::class` is a reference to C | `class-constant-fetch` | – | yes |
| `new C(…)` constructs C | `new` | – | yes |
| `parent::__construct()` is the parent's constructor | `parent-constructor` | – | yes |
| an unqualified function call is first a function of the current namespace | `namespaced-function` | – | yes |
| an enum case has the enum's methods | `enum-method` | – | yes |
| `new static()` / `new self()` construct the class | `static-return` | – | yes |
| a call of an abstract method through `$this` is the declaring class's | `abstract-method` | – | yes |
| `C::m()` is C's static method | `static-method-via-class` | – | yes |
| a method passed as `[$this, 'm']` is a use of m | `callable-string` | – | yes |
| `\Name` is the global class, never one a namespace of the project declares | `global-class-is-not-a-namespaced-one` | – | yes |
| `$x instanceof T` and `catch (T $e)` are uses of T | `instanceof-and-catch` | – | yes |
| an anonymous function's parameters and result name their types | `closure-signature` | – | yes |
| an unqualified class name is of the current namespace only: unlike a function, it does not fall back to the global one | `class-name-has-no-global-fallback` | – | yes |
| `A::hello insteadof B` picks A's method of two used traits | `trait-insteadof` | – | yes |
| a method a trait brings comes before an inherited one, and the class's own before both | `trait-before-inherited` | – | yes |
| an anonymous function does not see the variables of the function around it: `$r` is untyped inside it | `closure-no-implicit-capture` | – | **no**: has run -calls-> Repo.find |
| a function does not see a variable assigned at file level | `function-scope-not-global` | – | yes |
| `global $r;` in a function makes `$r` the file-level variable, typed by its `new Repo()` | `global-imports-file-variable` | – | **no**: no run -calls-> Repo.find |
| `self::make()` written in a base class's method is the base's make, not the one a derived class redeclares | `self-in-parent-method` | – | yes |
| `$this->helper()` inside a closure written in a method is the class's helper | `closure-this` | – | yes |
| a base's `$this->m()` on a private m is the base's m, not a derived class's m | `private-method-not-overridden` | – | yes |
| a file-level `const LIMIT` read by name inside a function is a read of that constant | `constant-read-in-function` | – | **no**: no run -reads-> LIMIT |
| a function static initialised with `new Repo()` has Repo's methods | `function-static-typed-by-initializer` | 8.3– | **no**: no run -calls-> Repo.find |
| after `global $r;` the function's `$r` is the file-level variable (same case as the scope rule) | `global-declaration-imports` | – | **no**: no run -calls-> Repo.find |
| `$this->items()` is the method items, not a read of the property items | `property-and-method-of-one-name` | – | yes |
| `self::$count` is the property of the class it is written in, not the base's of the same name | `static-property-redeclared` | – | yes |
| `self::$count` with no own declaration is the parent's property, never another class's | `static-property-inherited` | – | yes |
| `self::MAX` with no own MAX is the parent's constant, not another class's | `class-constant-inherited` | – | yes |
| `Impl::MAX` names the constant its interface declares | `interface-constant-via-class` | – | yes |
| an unqualified constant in a namespace is the namespace's, before the global one of the same name | `constant-namespaced` | – | **no**: no run -reads-> b.php:LIMIT |
| an unqualified constant in a namespace with no constant of that name is the global one | `constant-global-fallback` | – | **no**: no run -reads-> LIMIT |
| the variable of a catch clause is typed by its class | `catch-variable-typed` | – | **no**: no run -calls-> AppError.code2 |
| both classes of `catch (A \| B $e)` are referenced | `catch-union-types` | – | yes |
| `self::helper()` inside a static closure written in a method is the class's helper | `static-closure-class-scope` | – | yes |
| `$b = &$a` where `$a = new Repo()`: `$b->find()` is Repo's find | `byref-assignment-alias` | – | **no**: no run -calls-> Repo.find |
| `fn() => $r->find()` uses the enclosing function's typed `$r` | `arrow-function-captures-outer` | 7.4– | yes |
| `fn(Other $r) => $r->find()` uses its own parameter, not the outer `$r` | `arrow-function-parameter-shadows-outer` | 7.4– | yes |
| A local reassigned with another class is that class's for later member calls | `php-local-reassigned-takes-new-type` | – | **no**: no f -calls-> Repo.find has f -calls-> Other.find |
| Inside a closure a use variable reassigned with another class is that class's | `php-closure-use-variable-reassigned` | – | **no**: no f -calls-> Other.find has f -calls-> Repo.find |
| A local copied from a typed local keeps its type | `php-local-copied-from-local` | – | **no**: no f -calls-> Repo.make |
| a file with several `namespace X { }` blocks gives each block's names their own namespace: the unqualified `Repo` in block `B` is `B\Repo`, not `A\Repo` declared earlier in the file | `several-namespace-blocks-in-one-file` | – | yes |
| code in `namespace { }` is the global namespace: its unqualified function is the global one, not the function of a named block's namespace | `global-namespace-block` | – | **no**: no run -calls-> a.php:twice@10 |
| class, namespace and alias names are case-insensitive: `use LIB\repo as store;` and a parameter typed `STORE` are `Lib\Repo` | `namespace-names-are-case-insensitive` | – | **no**: no A.run -calls-> lib/Repo.php:Repo.find |
| the imports of a namespace block end with it: a `use` in one `namespace X { }` of a file does not apply in the next block, whose unqualified name is its own namespace's | `use-does-not-reach-the-next-namespace-block` | – | yes |
| a namespace and its sub-namespaces have no special relationship: an unqualified `Check` in `App` is not `App\Handler\Check` | `sub-namespace-is-not-searched` | – | yes |
| `use Lib\Sub;` imports the namespace under its last segment, so `Sub\Check` is `Lib\Sub\Check`, not a sub-namespace of the current one | `namespace-use-implied-alias-is-last-segment` | – | yes |
| `use \Repo as Store;` in a namespace imports the global class `Repo`: `Store` is the global one and not `App\Repo` | `use-of-a-global-class-in-a-namespace` | – | **no**: no A.run -calls-> g.php:Repo.find |
| a `use` in code outside any namespace binds the name too: `use Lib\Repo;` makes `Repo` Lib's, not the global `Repo` of the same name | `import-in-global-code-beats-global-class` | – | yes |
| a class import and a function import of the same name live apart: `new Thing` is the class, `Thing()` the function | `use-function-and-use-class-are-separate-spaces` | – | **no**: no A.run -calls-> other/thing.php:Thing@4 |
| an imported constant wins over a global one of the same name: `use const Lib\MAX;` then `MAX` is Lib's, never the global `MAX` | `use-const-shadows-the-global-constant` | – | **no**: no run -reads-> lib/c.php:MAX |
| a group `use Lib\{Repo, function twice, const MAX};` imports each member by its own kind: the class, the function | `group-use-mixed-kinds` | – | yes |
| a group member may itself be qualified, and the prefix may start with a backslash: `use \Lib\{Sub\Check};` binds `Check` to `Lib\Sub\Check` | `group-use-prefix-and-sub-namespace` | – | yes |
| a qualified function name is relative to the current namespace only: `Util\twice()` in `App` is `App\Util\twice`, never the global `twice` (only an unqualified name falls back) | `qualified-function-has-no-global-fallback` | – | yes |
| `namespace\f()` and `new namespace\C` name the current namespace's function and class, never the global one of the same name | `namespace-keyword-is-the-current-namespace` | – | **no**: no A.run -calls-> app/util.php:twice; A.run -calls-> app/util.php:Repo.find |
| an imported class name wins over a class of the current namespace of that name: with `use Lib\Repo;`, `Repo` is Lib's even where `App\Repo` exists in another file | `import-beats-current-namespace` | – | yes |
| an imported name is resolved wherever a class is named: `extends`, `implements` and a trait `use T;` inside the class take the import, not the current namespace's class of that name | `use-applies-to-extends-implements-and-traits` | – | yes |
| an imported function wins over a global one of the same name: `use function Lib\twice;` then `twice()` is Lib's | `use-function-shadows-the-global-function` | – | yes |
| a function imported by `use function` that is not defined is not looked up in the global table: `twice()` stays unresolved | `use-function-has-no-global-fallback` | – | yes |
| the first segment of a qualified function name is replaced by the namespace alias a `use` gives, and a qualified function name never falls back to the global one | `namespace-alias-prefix-of-function` | – | yes |
| a call `Bar()` is a function lookup and `new Bar` a class lookup: a function and a class of one name in a namespace do not interfere | `function-and-class-of-one-name` | – | **no**: no run -calls-> a.php:Bar@11 |
| a fully qualified function call is the global function, not the namespace's function of the same name | `php-fq-function-absolute` | – | yes |
| the class names inside a nullable or union parameter or return type are resolved by the use imports, not as the current namespace's class | `php-union-type-members-use-import` | – | yes |
| `extends Base` with `use Lib\Base;` is Lib's Base, and its methods are the class's | `extends-by-import` | – | yes |
| `extends Base` names the current namespace's Base | `extends-same-namespace` | – | yes |
| `extends \Lib\Base` is Lib's Base though the namespace has its own Base | `extends-fully-qualified` | – | yes |
| `implements Repository` with `use Lib\Store as Repository;` is Lib's Store | `implements-by-import-alias` | – | yes |
| `new REPO()` constructs the class Repo, and `$r->find()` is its method | `class-name-case-insensitive` | – | **no**: no run -calls-> Repo; run -calls-> Repo.find |
| `$this->find()` in an abstract class that does not declare find is the interface's find | `abstract-class-implements-interface-method` | – | yes |
| `Child::make()` is the static method Base declares, inherited | `static-method-on-subclass-name` | – | yes |
| `$p->x` reads the declared property x, and calls no `__get` | `visible-property-before-get` | – | yes |
| `$w->iMethod(1)` calls the declared iMethod, not `__call` | `visible-method-before-call` | – | yes |
| `Child::MAX` is Child's own MAX, not Base's | `class-constant-redeclared` | – | yes |
| `parent::MAX` reads Base.MAX, not Child.MAX | `parent-constant` | – | yes |
| `$r::MAX` of a Repo is Repo's MAX | `class-constant-via-object` | – | yes |
| `Suit::Hearts` reads the case Hearts of Suit, not Other's | `enum-case-access` | – | **no**: no run -reads-> Suit.Hearts |
| `self::Default` in an enum method is the enum's constant | `enum-constant` | – | yes |
| `$this->size` in a subclass is the parent's property | `property-inherited` | – | yes |
| `$this->size = 4` writes Base.size | `property-write` | – | yes |
| `$this->size` of a class that redeclares size is its own | `property-redeclared` | – | yes |
| `parent::$count` reads Base.count, not Child.count | `parent-static-property` | – | yes |
| `$this->repo->find()` with repo declared in the parent is Repo's find | `inherited-typed-property` | – | yes |
| `$this->items()` calls the method, no read of the property | `property-and-method-same-name` | – | yes |
| `$this->size` reads the property a promoted parameter declares | `promoted-property-read` | – | **no**: no A.run -reads-> A.size |
| `$this->GETNAME()` calls getName | `method-name-case-insensitive` | – | **no**: no A.run -calls-> A.getName |
| `$c->m()` of a Child that overrides m is Child.m | `override-by-static-type` | – | yes |
| `$c->n()` of a Child that does not declare n is Base.n | `override-not-redeclared-is-parents` | – | yes |
| `$this->helper()` is the class's own static helper | `static-via-this` | – | yes |
| `$c->fluent()->only()` of a Child is Child's only | `static-return-type-fluent` | – | **no**: no run -calls-> Child.only |
| `new Child(1)` calls Base.__construct when Child declares none | `constructor-inherited` | – | **no**: no run -calls-> Base.__construct |
| `parent::__construct()` of Child, whose parent Mid has none, is Grand's constructor | `constructor-nearest-ancestor` | – | yes |
| `new Child()` calls Child.__construct, not Base's | `constructor-own-not-parents` | – | yes |
| `parent::__destruct()` is the parent's destructor | `destructor-parent` | – | yes |
| `$this->m()` where Child overrides m is Child.m | `parent-property-hidden-by-redeclaration` | – | yes |
| `Widget::sMethod(1)` calls the declared static method, not `__callStatic` | `visible-static-before-callstatic` | – | yes |
| `$c(123)` where `$c = new Adder()` calls Adder.__invoke | `invoke-on-new-object` | – | **no**: no run -calls-> Adder.__invoke |
| an explicit `$p->__toString()` is Point's | `explicit-tostring` | – | yes |
| `$s->read()` on a Stream that extends Readable is Readable.read, and Stream inherits Readable | `interface-extends` | – | yes |
| `Stream extends Readable, Writable` gives both read and write | `interface-extends-several` | – | yes |
| `self::MAX` and `Impl::MAX` of a class implementing HasMax read HasMax.MAX | `interface-constant-via-implementer` | – | yes |
| `B::X` where B extends A is A.X | `interface-constant-through-extends` | – | yes |
| `$this->sort()` in a class using Tools, which uses Sorting, is Sorting.sort | `trait-uses-trait` | – | yes |
| `$this->count` in a class using Counts reads Counts.count | `trait-property` | – | yes |
| `$this->hello()` of a class that declares hello and uses a trait that also has it is the class's | `class-before-trait` | – | yes |
| `A::make()` of A using Maker is Maker.make | `trait-static-method-via-class` | – | yes |
| `A::$total` of A using Counts reads Counts.total | `trait-static-property-via-class` | – | yes |
| `$this->hook()` in a trait method is the trait's abstract hook | `trait-abstract-method` | – | yes |
| `self::MAX` in a class using Limits is Limits.MAX | `trait-constant` | 8.2– | yes |
| `use T;` with `use Lib\T;` is Lib's T | `trait-use-is-resolved-by-import` | – | yes |
| `$this->greet()` is the trait's hello | `trait-alias` | – | **no**: no C.run -calls-> T.hello |
| `$this->hello()` after `hello as protected` is still the trait's hello | `trait-alias-visibility-only` | – | yes |
| `$this->sorter()` is T3.sort | `trait-alias-with-visibility` | – | **no**: no C.run -calls-> T3.sort |
| `T::foo()` is the trait's foo | `trait-direct-static-call` | – | yes |
| `Suit implements HasLabel` and `$l->label()` is HasLabel.label | `enum-implements-interface` | – | yes |
| `$this->describe()` in an enum using a trait is the trait's | `enum-uses-trait` | – | **no**: no Suit.run -calls-> Describes.describe |
| `self::fromChar()` in an enum is its own static method | `enum-static-method` | – | yes |
| `$this->repo->find()` in a subclass of a class with a promoted `protected Repo $repo` is Repo.find | `promoted-property-inherited` | – | yes |
| `$o->helper()` of an anonymous class extending Base is Base.helper | `anonymous-class-extends` | – | **no**: no run -calls-> Base.helper |
| `make()->find()` through the interface type is Store.find | `anonymous-class-implements` | – | yes |
| a parameter typed `self` or `?Repo` gives the members of that class | `php-self-and-nullable-parameter-types` | – | **no**: no Svc.run -calls-> Svc.go |
| `$s->me()->go()` with `me(): self` is Svc.go | `php-return-self-chain` | – | yes |
| parent:: in a trait method means the using class's parent | `php-trait-parent-call-is-the-users-parent` | – | **no**: no Greets.hello -calls-> Base.hello |
| self::A in a const or property initializer is this class's A | `php-self-constant-in-constant-expression` | – | yes |
| each class's `$this->secret` is its own private property | `php-private-property-not-inherited` | – | yes |
| `?->` and `(new Repo)->` resolve like `->` | `php-nullsafe-and-new-expression-call` | – | yes |
| an unqualified constant is first a constant of the current namespace | `constant-access-namespace-first` | – | **no**: no A.run -reads-> app/c.php:LIMIT |
| an unqualified constant the namespace does not define is the global one | `constant-access-global-fallback` | – | **no**: no A.run -reads-> LIMIT |
| `use const N\C;` binds the constant C | `use-const` | – | **no**: no A.run -reads-> lib/c.php:LIMIT |
| `new C` with no constructor of its own calls the one C inherits | `new-inherited-constructor` | – | **no**: no run -calls-> Base.__construct |
| `new C()` names the class a `use` imported, not another namespace's | `new-imported-class` | – | yes |
| `new parent()` constructs the parent class | `new-parent` | – | **no**: no Child.copy -calls-> Base |
| a method of `new class extends Base` finds Base's methods through `$this` | `anonymous-class-base` | – | **no**: no run.go -calls-> Base.helper |
| `$obj[k]` calls offsetGet and `$obj[k] = v` offsetSet of the object's ArrayAccess class | `array-access-offset` | – | **no**: no run -calls-> Bag.offsetGet; run -calls-> Bag.offsetSet |
| a qualified function name `Util\f()` is relative to the current namespace and never falls back | `qualified-function-relative` | – | yes |
| `namespace\f()` is the current namespace's function, not the global one | `namespace-keyword-function` | – | **no**: no A.run -calls-> app/f.php:twice |
| calling an object typed by a class that has `__invoke` calls that class's __invoke | `invoke-object-call` | – | **no**: no run -calls-> Repo.__invoke |
| `$r->p` is the property of the class $r is typed by | `property-read-by-type` | – | yes |
| `C::X` reads the constant X of C | `class-constant-read` | – | yes |
| `C::$p` reads the static property p of C | `static-property-read` | – | yes |
| `Child::m()` and `Child::X` find the static method and the constant Child inherits | `static-through-subclass` | – | yes |
| `parent::X` is the parent's constant and `self::X` the class's own, when both declare X | `relative-scope-constant` | – | yes |
| `$obj::m()` and `$obj::X` take the class of the object $obj is typed by | `object-as-scope-qualifier` | – | yes |
| `Suit::Hearts` reads the case Hearts of the enum Suit | `enum-case-read` | – | **no**: no run -reads-> Suit.Hearts |
| `clone $r` calls the `__clone` of $r's class | `clone-calls-__clone` | – | **no**: no run -calls-> Repo.__clone |
| a variable assigned `clone $r` has the class of $r | `clone-keeps-type` | – | **no**: no run -calls-> Repo.find |
| `$x instanceof C` names the class a `use` imported | `instanceof-imported-class` | – | yes |
| `$r ?? new Repo()` has the class of its operands | `coalesce-keeps-type` | – | **no**: no run -calls-> Repo.find |
| `$c ? new Repo() : new Repo()` has the class of its branches | `conditional-keeps-type` | – | **no**: no run -calls-> Repo.find |
| after `$a = $r;` the variable $a has the type of $r | `assignment-copies-type` | – | **no**: no run -calls-> Repo.find |
| `$a = $b = $r` gives both variables the type of $r | `assignment-chain` | – | **no**: no run -calls-> Repo.find |
| `$r->p = v` writes the property p of the class $r is typed by | `assignment-writes-property` | – | yes |
| `$this->n += 1` both reads and writes n | `compound-assignment-reads-and-writes` | – | yes |
| function names are not case-sensitive: `TWICE()` calls `twice` | `function-name-case-insensitive` | – | **no**: no run -calls-> twice |
| a function defined inside another function's body is a global function once defined | `nested-function-definition` | – | yes |
| a function named by a string argument is a use of that function | `callable-string-function` | – | **no**: no run -indirect_call-> twice |
| a typed variadic parameter's elements have that type | `variadic-parameter-type` | – | **no**: no run -calls-> Repo.find |
| a parameter's default value `C::X` reads the constant of C | `default-value-constant` | – | yes |
| a parameter's default `new C()` (8.1) constructs C | `default-value-new` | 8.1– | yes |
| a parameter typed `self` has the class the method is in | `self-type-parameter` | – | **no**: no Repo.same -calls-> Repo.find |
| a parameter typed `parent` has the class the current class extends | `parent-type-parameter` | – | **no**: no Child.run -calls-> Base.base |
| `$a?->m()?->n()` types each link by the declared result of the one before | `nullsafe-chain` | – | yes |
| `$r?->p` reads the property of $r's class | `nullsafe-property-read` | – | **no**: no run -reads-> Repo.count |
| `f(...)` is a use of the function f | `first-class-callable-function` | 8.1– | yes |
| `$r->m(...)` is a use of the method m of the class $r is typed by | `first-class-callable-method` | 8.1– | yes |
| `C::m(...)` is a use of the static method m of C | `first-class-callable-static` | 8.1– | yes |
| a `match` whose arms are all `new C()` has the class C | `match-keeps-type` | 8.0– | **no**: no run -calls-> Repo.find |
| an attribute name is resolved like a class name: through `use` | `attribute-imported-class` | 8.0– | yes |
| `#[\N\C]` is the class C of N, not a global class of that name | `attribute-fully-qualified-class` | 8.0– | yes |
| `self::X` in an attribute's argument is the constant of the class the attribute is written in | `attribute-argument-self` | 8.0– | yes |
| a method declared `: self` gives the members of its own class | `self-return-type` | – | yes |
| `self` in a trait method is the class that uses the trait | `trait-self-type` | – | **no**: no run -calls-> A.own |
| a method that overrides with a narrower result type gives the members of that type | `override-narrows-return-type` | – | yes |
| `?\N\C` is a nullable C of namespace N whatever the current namespace | `nullable-fully-qualified-type` | – | yes |
| `C\|null` is a nullable C | `union-with-null-type` | 8.0– | yes |
| classes, functions and constants have separate name spaces: a call `Repo()` is the function, never the class | `php-function-and-class-of-one-name` | – | **no**: no direct -calls-> a.php:Repo@4 has direct -calls-> a.php:Repo@3 |
| a member call names the method, never a property of the same name | `php-method-beside-property-of-one-name` | – | yes |
| a closure written in a method is bound to the method's $this, so `$this->work()` finds the class's member before any other class's or a global function | `php-this-in-closure` | – | **no**: has Svc.go -calls-> work |
| an arrow function uses the outer typed parameter without `use` | `php-arrow-function-captures-typed-variable` | 7.4– | yes |
| a class constant of an interface is inherited by the implementing class and its subclasses | `php-interface-constant-through-subclass` | – | yes |
| `static::X` inside A reads A's constant X; a subclass that redefines X is not the static reading | `php-static-constant-in-declaring-class` | – | yes |
| braced namespace blocks in one file are separate namespaces for class and function lookup | `php-braced-namespace-blocks` | – | **no**: no a.php:make@8 -calls-> a.php:Repo@7; run -calls-> a.php:make@8; run -calls-> a.php:Repo.find@7 |

### lua (84 of 87)

Lua 5.4 Reference Manual and its implementation (lua/lua@v5.4.7: manual/manual.of, lparser.c, loadlib.c).

Found by: the specification 0, a compiler 0, comparison 0, the grammar 0, the language's own tools 0, a sweep of them 87. With the place it was read in the language's own tools: 87.

| Rule | Case | Versions | Engine |
|---|---|---|---|
| a name no local declares is a global, shared by every chunk: a call to it reaches the global function of another file, not a local of a third file | `lua-free-name-is-the-global` | – | yes |
| a function declared local at the top of a chunk is the one meant by the file's own functions, not a global of that name defined in another file | `lua-chunk-local-hides-global-of-other-chunk` | – | yes |
| a function sees the local of the function around it, which hides the global of that name | `lua-upvalue-of-enclosing-function` | – | yes |
| a formal parameter is a local variable: calling it does not call the global of its name | `lua-parameter-is-local` | – | yes |
| the first name of `Util.go()` is resolved as any variable: the file's local Util hides another file's global Util | `lua-selector-head-is-a-name` | – | yes |
| a local declared in a do-block is out of scope after its end: the call reaches the global | `lua-do-block-scope-ends` | – | yes |
| the condition of repeat-until is inside the loop block: a local declared in the body hides the global in it | `lua-repeat-until-sees-block-locals` | – | yes |
| the control variable of a numeric for is local to the loop body: the limit expressions and the code after the loop see the global of that name | `lua-numeric-for-variable-scope` | – | yes |
| the variables of a generic for are locals of the loop body and hide a global of that name | `lua-generic-for-variable-is-local` | – | yes |
| the expression list of a generic for is evaluated before its variables exist: `for helper in helper()` calls the global | `lua-generic-for-explist-outside-its-variables` | – | yes |
| a name used before the local statement that declares it is the outer one: a scope begins at the first statement after the declaration | `lua-use-before-local-declaration` | – | yes |
| a local with the const attribute is an ordinary local for scope: it hides the global | `lua-attribute-keeps-local-scope` | – | yes |
| a local of an inner block hides a local of the same name of the enclosing scope, for that block only | `lua-inner-local-hides-outer-local` | – | yes |
| in `local f = function() f() end` the inner f is the outer one: the new local is not yet in scope in its own initializer | `lua-local-initializer-is-outside-the-new-name` | – | yes |
| with locals of the same name in two enclosing functions, a nested function reaches the nearer one | `lua-innermost-enclosing-function-wins` | – | yes |
| `local function f` is in scope in its own body (adjustlocalvars before the body), so the recursive call is to f itself, not a global | `lua-local-function-sees-itself` | – | yes |
| `local function f` brings f into scope before its body, so a recursive call inside is the local f, not another file's global f | `lua-local-function-sees-itself-across-files` | – | yes |
| a use after a second `local` of the same name in one block reaches the second; a function defined between the two keeps the first | `lua-redeclared-local-latest-wins` | – | yes |
| `function setup()` after `local setup` defines the local, so a call written earlier reaches that definition and not another file's global setup | `lua-function-statement-defines-visible-local` | – | yes |
| in `obj.helper()` the name after the dot is a field key, so a global function helper elsewhere is not the callee | `lua-field-name-is-not-a-variable` | – | yes |
| a local declared in the then-block of an if is out of scope after the if, where the name is the global of another file | `lua-if-branch-local-does-not-leak` | – | yes |
| in `local f, g = f, 1` the right-hand f is the outer f, not the f being declared | `lua-local-list-names-not-in-own-initializer` | – | yes |
| A local declared after a function in the same block does not hide the global inside that function: the call reaches the global, even when made after the local exists. | `lua-local-declared-after-closure-not-visible` | – | yes |
| a function named as an argument and not called is referenced by the caller, never called by it | `function-passed-as-argument-is-referenced` | – | yes |
| a call through a local that holds a function reaches that function | `function-stored-in-local-alias-is-called-through-it` | – | yes |
| `m["helper"]()` is the field `helper` of m, as `m.helper()` is | `string-key-index-is-the-field-selector` | – | yes |
| `ops.add()` is the field add of the local table, not the global function add | `function-field-of-a-local-table-is-called-through-it` | – | yes |
| a method called on a value made with `setmetatable({}, Account)` and `Account.__index = Account` is Account's, not another class's of that name | `index-metamethod-table-gives-the-methods` | – | yes |
| `c:greet()` on a Child whose metatable chains by `__index` to Base reaches Base:greet | `index-chain-reaches-the-base-method` | – | yes |
| a function stored as the `__index` metavalue is referenced where the metatable is written, not any other function | `index-function-metamethod-is-called-on-a-missing-key` | – | yes |
| calling a table whose metatable is Counter calls Counter.__call, not another metatable's | `call-metamethod-makes-a-table-callable` | – | yes |
| `x + x` on a value of metatable V calls V.__add, not the __add of another metatable | `operator-metamethod-is-called-by-the-operator` | – | yes |
| a field name in a constructor reads no variable of that name, and its value expression is read | `constructor-field-name-is-not-a-variable` | – | yes |
| names in a bracket key and in a positional item are the local ones, hiding a global of the same name | `constructor-bracket-key-and-positional-item-are-expressions` | – | yes |
| `m:run()` reaches M.run, defined with a dot and an explicit self parameter, not another module's run | `colon-call-reaches-dot-defined-function` | – | yes |
| `f{1}`, `f"s"` and `f[[s]]` call the f of the scope, the local hiding a global | `call-with-table-or-string-argument` | – | yes |
| `log(compute())` calls log and compute, the local compute hiding a global of that name | `call-in-an-argument-is-a-call` | – | yes |
| `return g(x)` calls the g of the scope | `tail-call-is-a-call` | – | yes |
| a `function f()` after `local f` defines the local, and a call of f reaches it, not the global f of another file | `function-statement-assigns-the-visible-local` | – | yes |
| the f in the body of a `local function f` is that function, not a global f | `local-function-sees-itself` | – | yes |
| the f in the body of `local f = function` is the global one; the local is not in scope until the statement ends | `local-variable-function-does-not-see-itself` | – | yes |
| `helper()` calls the local `helper = function`, hiding a global helper | `function-expression-bound-to-a-local-is-that-local` | – | yes |
| `helper()` in a function with a parameter `helper` calls the parameter, not the function helper | `parameter-hides-function` | – | yes |
| `m.run(m)` reaches M:run, defined with a colon, not another module's run | `dot-call-reaches-colon-defined-method` | – | yes |
| `M.f()` reaches the f of the file's local M, not the f of a global M set in another file | `function-name-prefix-is-a-scoped-variable` | – | yes |
| `M.helper()` reaches the field defined by `function M.helper()`, not a local function helper of the file | `function-name-field-is-a-field-not-a-variable` | – | yes |
| a call written inside `function A.first()` is the global of its name, not A's own method, since no self or table name is implied | `dot-defined-function-has-no-self` | – | yes |
| a function written before `local function f` calls the global f, one written after calls the local | `local-function-scope-starts-at-declaration` | – | yes |
| `self:second()` in a colon method of A calls A:second, not another table's second | `self-is-the-implicit-parameter-of-a-colon-method` | – | yes |
| `inner()` inside outer is outer's local inner, and the same call in another function is the global inner | `nested-function-is-local-to-its-body` | – | yes |
| `step()` in a nested function is the file's local step, hiding a global step | `closure-sees-enclosing-local-function` | – | yes |
| `later()` in a function written before `local function later` is the global later | `local-declared-after-closure-is-not-seen` | – | yes |
| `step()` in `function A:run()` is the local function inside run, not the global step | `function-nested-in-method-is-owned-by-it` | – | yes |
| `(helper)()` calls the local helper, hiding a global helper | `parenthesized-callee-is-the-same-name` | – | yes |
| `m.helper()` calls the helper of the required module, not the file's local helper | `field-name-after-dot-is-not-a-variable` | – | yes |
| `m:start()` reaches M:start of the required module, not another module's start | `method-call-on-a-module-table-from-require` | – | yes |
| `handlers[helper]` reads the local helper, hiding a global helper | `index-expression-name-is-a-variable` | – | yes |
| `return M.helper` references M.helper, not the file's local function helper | `field-selector-without-a-call-is-a-reference-to-the-field` | – | yes |
| `x + y` with two values whose metatables both define __add calls the first operand's metamethod, not the second's | `lua-left-operand-metamethod-wins` | – | **no**: no run -calls-> V1.__add |
| a method Child defines itself is the one `obj:greet()` reaches; Base's same-named method behind Child's __index is not consulted | `lua-own-method-hides-index-chain` | – | yes |
| `setmetatable({}, { __index = Base })` gives the object Base's methods: `obj:hello()` reaches Base:hello, not another class's hello | `lua-inline-metatable-index-table` | – | yes |
| the name after `:` in a method call is a field key: `M:go()` reaches M's go, not the local function go of the calling file | `lua-method-name-after-colon-is-no-variable` | – | yes |
| `M:send{1}` and `M:say"hi"` are method calls of M's send and say, not of another module's same-named methods | `lua-method-call-with-table-or-string-argument` | – | yes |
| a call inside `return (f())`, `return 2 * f()` or `return x or f()` reaches the file's local f, not another file's global f | `lua-calls-in-non-tail-return-forms` | – | yes |
| a free name called in main.lua is the global function another loaded file defined with `function shared()`, not a local function `shared` of a file that is never loaded | `lua-global-function-defined-in-another-file` | – | yes |
| `function inner()` written inside `function outer()` defines the global inner: a bare `inner()` elsewhere reaches outer.inner, not a local function inner of an unrelated file | `lua-function-statement-in-body-is-a-global` | – | yes |
| `local function h` inside a `do` block is called there; the same name after the block is the global h of another file | `lua-block-local-function-ends-with-block` | – | yes |
| inside `function A:first()`, `self:second()` reaches A:second even when an enclosing local named self holds another table | `lua-method-self-hides-outer-local-self` | – | yes |
| `a > b` is `b < a`: the __lt tried first is that of b's metatable | `lua-lt-swapped-operands` | – | yes |
| a parameter of the enclosing function is visible in a nested function and hides a global of its name | `lua-param-upvalue-in-nested` | – | yes |
| a name bound to require("util") is the table util.lua returns: tools.run() is util.lua's run, not other.lua's | `lua-require-binds-the-returned-module-file` | – | yes |
| require("a.b") loads a/b.lua; a file named a.b.lua at the root is not the module | `lua-require-dotted-name-is-a-directory-path` | – | yes |
| with both a/b.lua and a/b/init.lua present, require("a.b") is a/b.lua (the earlier template of package.path) | `lua-require-first-path-template-wins` | – | yes |
| require("pkg") with only pkg/init.lua loads that file; its function is the one called | `lua-require-directory-init` | – | yes |
| m.lua defines two tables with an f; m.f() is the f of the one the chunk returns | `lua-require-result-is-the-returned-table` | – | yes |
| after require("lib"), the global helper() is lib.lua's, not unused.lua's (never required) | `lua-require-runs-module-global-defined-for-caller` | – | yes |
| m.lua's helper() is the global of g.lua; the local helper of main.lua (which requires m) is not in scope there | `lua-required-chunk-does-not-see-requirers-locals` | – | yes |
| dofile("lib/util.lua") defines the global util_run of lib/util.lua, not that of util.lua | `lua-dofile-path-as-written` | – | yes |
| helper() in a is the file's local; _G.helper() in b is the global defined in g.lua | `lua-G-field-is-the-global-not-the-local` | – | yes |
| pcall(risky) names the local risky of main.lua, not the global risky of other.lua | `lua-pcall-argument-is-a-reference-to-the-local` | – | yes |
| require searches package.path's ./?.lua from the working directory, so a module name from a file in sub/ reaches the root file, not the sibling of the requirer | `lua-require-path-is-cwd-relative` | – | yes |
| require returns what the module chunk returns; when that is a local function, calling the bound name reaches it | `lua-require-returns-function` | – | yes |
| a table the module stores in package.loaded[modname] is what require returns when the chunk returns nothing | `lua-require-package-loaded-assigned` | – | **no**: no main.lua:run -calls-> m.lua:M.f |
| a global function defined by a dofile'd file is reached by the bare call that follows, not an unrelated file's global of the same name | `lua-dofile-defines-global` | – | **no**: no main.lua:run -calls-> lib/util.lua:helper has main.lua:run -calls-> helper.lua:helper |
| the call form require "m" without parentheses loads m.lua like require("m") | `lua-require-string-call-form` | – | yes |
| a method call on the value bound to require("m") reaches M:greet of m.lua, not N:greet of n.lua | `lua-require-result-method-call` | – | yes |
| require("m").run() with no local between reaches M.run of m.lua, not N.run of n.lua | `lua-require-chained-call` | – | yes |

### elixir (93 of 101)

Elixir v1.18.4: the guides of lib/elixir/pages, Kernel and Kernel.SpecialForms, and the compiler (elixir_expand.erl, elixir_dispatch.erl, elixir_aliases.erl, elixir_import.erl).

Found by: the specification 0, a compiler 0, comparison 0, the grammar 0, the language's own tools 0, a sweep of them 101. With the place it was read in the language's own tools: 101.

| Rule | Case | Versions | Engine |
|---|---|---|---|
| `alias A.B` without :as binds the last part of the name: `Shelf` is then Store.Shelf, not a top-level Shelf | `alias-last-segment` | – | yes |
| `alias A.B, as: C` makes C mean A.B and hides a module that is really called C | `alias-as` | – | yes |
| an alias set inside a function is valid in that function only | `alias-in-function-is-lexical` | – | yes |
| an alias holds from where it is written: a function above it names the module the name meant before | `alias-applies-after-its-line` | – | yes |
| an alias set inside a block (`if`) ends with the block: after it the name is the module it was before | `alias-in-block-ends-with-block` | – | yes |
| an alias written in one clause of a function is no alias of its other clauses | `alias-in-clause-not-in-other-clause` | – | yes |
| `require` is lexically scoped: its `as:` alias is valid in that function only | `require-in-function-is-lexical` | – | yes |
| `import Mod` makes the public functions of Mod callable without the `Mod.` prefix | `import-makes-names-local` | – | yes |
| `import` is lexical: two functions importing different modules both call their own foo() | `import-in-function-is-lexical` | – | yes |
| only public functions can be imported: a name that is a `defp` of the module is not what `import` brings in | `import-skips-private-functions` | – | yes |
| `except: [b: 0]` imports everything but b/0: b() is then the module's own | `import-except-leaves-a-name-local` | – | yes |
| `only: [f: 1]` imports f of arity 1 only: f/2 is another function, here the module's own | `import-only-selects-by-arity` | – | yes |
| an import is lexical: a module defined inside the scope sees it | `import-is-seen-by-nested-modules` | – | yes |
| an alias is lexical: a module defined inside the scope sees it | `alias-is-seen-by-nested-modules` | – | yes |
| a module defined inside another is reached by its short name there, ahead of a top-level module of that name | `nested-module-is-an-alias-in-its-parent` | – | yes |
| the alias a nested module makes holds from its `defmodule`: a function above it names the top-level module | `nested-module-alias-starts-at-its-definition` | – | yes |
| the short name of a nested module means it only inside its parent: elsewhere Shelf is the top-level module | `nested-module-is-no-alias-outside-its-parent` | – | yes |
| `defmodule Inner.Deep` inside Main is Main.Inner.Deep and aliases Inner to Main.Inner: Inner.Deep there is the nested one | `nested-dotted-name-aliases-its-first-segment` | – | yes |
| a module nested in Main is reached by its short name from the other modules nested in Main too | `nested-module-is-seen-by-its-siblings` | – | yes |
| aliasing a nested module does not bring its parents into scope: after `alias Foo.Bar.Baz`, Bar is not Foo.Bar | `alias-nested-does-not-bring-parents-into-scope` | – | yes |
| a module defined outside its parent is no short name there until `alias Foo.Bar`: before it, Bar is the top-level module | `moved-out-module-needs-an-alias` | – | yes |
| `alias MyApp.{Foo, Bar, Baz.Deep}` aliases each name under MyApp: Foo, Bar and Deep | `multi-alias` | – | yes |
| `import Lib.{A, B}` imports each module under Lib | `multi-import` | – | yes |
| an alias expands the first segment of a dotted name only: `C.Item` is Shop.Cart.Item, and `Cart.Item` is not changed by an alias of Shop.Cart | `alias-expands-first-segment-only` | – | yes |
| a captured remote function `&Shelf.get/0` names the aliased module | `alias-in-a-capture` | – | yes |
| a piped remote call `x \|> Shelf.put()` names the aliased module | `alias-in-a-pipe` | – | yes |
| `require Mod, as: Name` also sets up the alias, as `alias` does | `require-as-binds-an-alias` | – | yes |
| a macro called as `Name.mac(...)` through a required (aliased) module is that module's macro | `require-lets-a-macro-be-called` | – | yes |
| `only: :macros` imports the macros of the module and no function: f() is the module's own | `import-only-macros` | – | yes |
| `only: :functions` imports the functions of the module and no macro: m() is the module's own macro | `import-only-functions` | – | yes |
| `import Kernel, except: [max: 2]` makes room for another module's max/2, which the next `import` brings in | `import-except-kernel-name` | – | yes |
| `__MODULE__.f()` is a call of the enclosing module's own f, whatever is imported | `module-macro-is-the-enclosing-module` | – | yes |
| `__MODULE__.Child` is the enclosing module's Child (Main.Child), not a top-level Child | `module-macro-joins-with-a-segment` | – | yes |
| inside a nested module `__MODULE__` is the nested module, not the one around it | `module-macro-in-nested-module-is-the-nested-one` | – | yes |
| `alias __MODULE__` aliases the enclosing module by its last segment: Cart in Shop.Cart is itself | `alias-module-macro-binds-last-segment` | – | yes |
| a module `Foo.Bar` defined at the file's root nests nothing and aliases nothing: Bar inside it is the top-level Bar | `defmodule-root-dotted-name-makes-no-alias` | – | yes |
| `defmodule Elixir.Shelf` inside Main defines the top-level Shelf, not Main.Shelf, and makes no alias | `defmodule-elixir-prefix-is-not-nested` | – | **no**: no Main.run -calls-> main.ex:Shelf.get |
| the name of a `defmodule` at the root is expanded by the aliases in force: `defmodule M.Extra` after `alias Shop.Models, as: M` defines Shop.Models.Extra | `defmodule-name-expands-an-alias` | – | **no**: no Main.run -calls-> Shop.Models.Extra.f |
| the original of an aliased name is still reached by `Elixir.Name` | `alias-elixir-prefix` | – | yes |
| a second alias of the same name replaces the first from there on | `alias-later-replaces-earlier` | – | yes |
| `alias Elixir.Name` (an alias of the name to itself) removes the alias of Name | `alias-of-itself-removes-the-alias` | – | yes |
| importing the same module again erases the previous import: only the names of the last `only:` are imported | `import-again-replaces-the-previous-import` | – | yes |
| `except:` after an import of the module is exclusive on it: with only [a, b] before, `except: [a: 0]` leaves b alone imported | `import-except-narrows-the-previous-import` | – | yes |
| functions starting with `_` are not imported unless `only:` lists them | `import-skips-underscored-names` | – | yes |
| `only: :sigils` imports the sigil functions of the module: `~x"a"` calls its sigil_x/2 | `import-only-sigils` | – | yes |
| `import Mod` also requires Mod: the macro of Tools.Util is callable by its full name, not the top-level Util's | `import-also-requires` | – | yes |
| the module an alias names is itself expanded by the aliases in force, so `alias Models.User` after `alias Shop.Models` is Shop.Models.User | `alias-of-an-alias` | – | yes |
| the module of an import is expanded by the aliases in force: `import Util` after `alias Tools.Util` is Tools.Util | `import-expands-an-alias` | – | yes |
| a nested defmodule M.Extra is Main.M.Extra even when M is aliased to another module, and M then means Main.M | `elixir-defmodule-nested-head-ignores-alias` | – | yes |
| an alias at the file root is in force in the modules that follow it | `elixir-alias-file-root-holds-for-later-modules` | – | yes |
| an alias inside a module body does not reach the next module of the file | `elixir-alias-in-module-does-not-leak-to-next-module` | – | yes |
| %Item{} through `alias Store.Item` is the struct of Store.Item | `elixir-alias-applies-to-struct-literal` | – | yes |
| @behaviour Shelf through `alias Store.Shelf` implements Store.Shelf | `elixir-alias-applies-to-behaviour` | – | yes |
| defdelegate get(id), to: Shelf through `alias Store.Shelf` calls Store.Shelf.get | `elixir-alias-applies-to-defdelegate-target` | – | yes |
| two imports each give the arity they list: the call's arity picks the module | `elixir-imports-resolve-by-name-and-arity` | – | yes |
| &helper/1 after `import Lib, only: [helper: 1]` references Lib.helper | `elixir-capture-of-imported-function` | – | yes |
| a local call in Main.Inner is Main.Inner's function, not Main's of the same name | `elixir-nested-module-bare-call-is-its-own` | – | yes |
| a defp is visible only inside its own module: an unqualified call binds to the module's own function, never to another module's private function of the same name | `private-function-is-module-local` | – | yes |
| f(a, b, c \\ d) is also f/2: a call with two arguments binds to it (and with one argument to the imported f/1), with a function head declaring the defaults over several clauses | `default-arguments-make-lower-arities` | – | yes |
| &f/1 is the module's own f, &Other.f/1 is Other's, &g/1 of an imported g is the importing module's source of g: each is a reference to that definition | `capture-name-arity-binds-like-a-call` | – | yes |
| &double(&1) calls the module's own double/1 and &Other.triple(&1) calls Other's: the body of the capture binds as an ordinary call | `capture-placeholder-body-is-a-call` | – | yes |
| &+/2 captures the + that the module imports (Vec.+), not Kernel's | `capture-of-imported-operator` | – | **no**: no App.cap -references-> Vec.+ |
| %User{} with alias Shop.User is the struct of Shop.User, %__MODULE__{} is the enclosing module's, never another module's User | `struct-literal-names-its-module` | – | yes |
| defimpl Shop.Size, for: Shop.User implements Shop.Size, not the Other.Size of the same name; Size.size(x) with alias Shop.Size calls the protocol function | `defimpl-implements-the-protocol-it-names` | – | yes |
| @derive [Shop.Size] in a struct module refers to protocol Shop.Size (whose Any implementation it uses), not to Other.Size | `derive-names-the-protocol` | – | yes |
| total() calls the function total/0; `total` after total = 5 is the variable, and helper.(1) calls the anonymous function in the variable helper, not def helper | `bare-name-is-a-variable-not-a-call` | – | yes |
| user.name is the field of the value in the variable user, never a call of Accounts.name; Accounts.name(user) is the call | `dot-without-parens-is-field-access` | – | yes |
| with import Kernel, except: [+: 2] and import Vec, only: [+: 2], a + b calls Vec.+, while a - b is still Kernel's and not Vec.- | `imported-operator-replaces-the-kernel-one` | – | **no**: no App.sum -calls-> Vec.+ |
| dbl(2) binds to the module's own macro dbl/1 and dbl(2, 3) to the imported function dbl/2 of Plain | `local-macro-and-imported-function-by-arity` | – | yes |
| defdelegate other(x), to: Core, as: :compute delegates to Engine.Core.compute (alias Engine.Core), not to Engine.Core.other of the delegating name | `defdelegate-targets-to-module-and-as-name` | – | yes |
| 5 \|> add(1) is add/2 (the module's own) and 5 \|> add() is add/1 (the imported Helpers.add) | `pipe-adds-one-to-the-arity` | – | yes |
| a defimpl Other.Size without for: inside defmodule Shop.Item is the implementation of Other.Size for Shop.Item (module Other.Size.Shop.Item), not for Any | `defimpl-inside-a-module-is-for-that-module` | – | **no**: no Other.Size.Shop.Item -implements-> Other.Size; Other.Size.Shop.Item -references-> Shop.Item |
| with import Helpers (f/1) and a local def f/2, f(1) calls Helpers.f and f(1, 2) calls the local App.f | `import-and-local-of-one-name-split-by-arity` | – | yes |
| after require Macros, Macros.twice(:ok) calls Macros.twice, not the Plain.twice function of the same name | `remote-call-of-a-required-macro` | – | yes |
| in Billing.Invoice, Invoice.total(1) with alias Shop.Invoice is Shop.Invoice.total while __MODULE__.total(1) is Billing.Invoice.total | `remote-receiver-expands-alias-and-module` | – | yes |
| import Mod, except: [f: 1] excludes f/1 from the imports, so f(x) calls the local definition | `elixir-import-except-local-wins` | – | yes |
| import Mod, only: [...] imports just those functions; a call of an unlisted name binds to the local definition | `elixir-import-only-local-wins` | – | yes |
| a nested module's local call binds to its own function, not to a same-named function of the enclosing module | `elixir-nested-module-own-local` | – | yes |
| defimpl with for: a list implements the protocol for every listed type; Protocol.fun calls the protocol's function | `elixir-defimpl-for-list` | – | **no**: no Shape.Sq -implements-> Shape; Shape.Ci -implements-> Shape |
| A nested module is aliased by its short name in the outer module; __MODULE__ is the innermost enclosing module | `elixir-nested-module-auto-alias-and-module` | – | yes |
| A call written in a default argument belongs to the function and binds by the local call rules | `elixir-default-argument-expression-call` | – | yes |
| defimpl inside a module with for: __MODULE__ names its module Protocol.Module and implements the protocol for the enclosing module | `elixir-defimpl-for-module-name` | – | **no**: no Describe.User -implements-> Describe |
| Captures bind through aliases and __MODULE__ like the calls they stand for | `elixir-capture-through-alias-and-module` | – | yes |
| a variable bound by `=` is called with `.()`, not the same-named function of the module | `match-var-call` | – | yes |
| a variable bound by a case clause's tuple pattern is called with `.()`, not the same-named function | `case-clause-var-call` | – | yes |
| `^total` in a case pattern is the variable total, not a call of the function total/0 | `pin-not-call` | – | yes |
| a variable closed over by an fn is called with `.()`, not the same-named function of the module | `closure-var-call` | – | yes |
| a name bound in one clause is a variable there; `total()` in another clause is a call | `case-clause-var-scope` | – | yes |
| a variable bound by a comprehension filter is called with `.()`, not the same-named function | `for-var-call` | – | yes |
| `@limit` and `@tz` (in a pattern) read module attributes; they are not calls of the functions limit/0 and tz/0 | `attr-not-call` | – | yes |
| `@limit 11` sets an attribute and is not a call of limit/1; each read is the attribute | `attr-set-not-call` | – | yes |
| `^helper` in a `for` generator pattern is the variable helper, not a call of helper/1 | `pin-generator-not-call` | – | yes |
| a name read after a case is the outer variable, not a call of the same-named function | `case-outer-var` | – | yes |
| a variable bound by a `with` clause is called with `.()`, not the same-named function | `with-var-call` | – | yes |
| a function parameter is called with `.()`, not the same-named function of the module | `param-var-call` | – | yes |
| `@limit` is the attribute, not a call of the imported Other.limit/0 | `attr-import-not-call` | – | yes |
| a bound name read without parentheses is the variable, while `total()` is a call of total/0 | `var-read-not-call` | – | yes |
| A variable bound in the case head stays bound after the case; h.(1) is a call of the variable, not of Main.h | `elixir-case-head-binding-is-a-variable` | – | yes |
| A variable bound in one fn clause does not reach the next clause; h(other) there calls Main.h while h.(1) in the first clause calls the variable | `elixir-fn-clause-scope` | – | **no**: no Main.multi -calls-> Main.h |
| `^limit` in a case clause reads the variable limit, not the module's function limit/0 | `pin-in-case-clause` | – | yes |
| in a reduce comprehension `f.(acc)` calls the variable f, not the module's function f/1; `&step/1` references step | `for-reduce-variable-call` | – | yes |

### objc (91 of 106)

clang (llvm/llvm-project@llvmorg-20.1.8): Objective-C semantic analysis (SemaDeclObjC.cpp, SemaExprObjC.cpp, SemaObjCProperty.cpp, DeclObjC.cpp) and docs/ObjectiveCLiterals.rst.

Found by: the specification 0, a compiler 0, comparison 0, the grammar 0, the language's own tools 0, a sweep of them 106. With the place it was read in the language's own tools: 106.

| Rule | Case | Versions | Engine |
|---|---|---|---|
| a method not declared by the class is found in a protocol the @interface lists, whether the receiver is typed by the class or by id<P> | `protocol-method-lookup` | – | yes |
| @interface Sub : Base inherits the Base its imports make visible, never another Base of the project | `superclass-by-name` | – | yes |
| @interface Sub : Alias, with typedef Base Alias, inherits Base | `superclass-typedef` | – | yes |
| @interface Crate : Box<Item *> inherits Box; the type argument is a type reference, not a superclass | `superclass-generic` | – | yes |
| the result of a method declared to return the type parameter T : Base * is a Base, so a message to it finds Base's method | `type-param-bound` | – | **no**: no run -calls-> Base.ping |
| a method declared in a category is a method of the class (and its subclasses) | `category-method` | – | yes |
| a method declared only in a class extension is a method of the class | `class-extension` | – | yes |
| @interface Cart (Billing) <Payable> makes Cart implement Payable, and [c pay] finds Payable.pay | `category-protocol` | – | **no**: no run -calls-> Payable.pay |
| @interface Cart () <Payable> makes Cart implement Payable | `extension-protocol` | – | **no**: no run -calls-> Payable.pay |
| two classes named Cart in different files: a method sent from each @implementation is the method of the Cart its file imports (each Cart's @implementation defines it) | `impl-same-class-as-interface` | – | yes |
| a class that exists only as an @implementation has its methods callable from the same file | `impl-without-interface` | – | yes |
| @implementation Solo : Base with no @interface: Solo inherits Base and a self send finds Base's method | `impl-superclass` | – | yes |
| @implementation Cart (Hidden) with no declared category: its method is Cart's and a self send finds it | `category-impl-only` | – | yes |
| a message to id<Sub> finds the method of the protocol Sub adopts | `protocol-inherited-method` | – | yes |
| class Payable and protocol Payable coexist: `: Payable` is the class, `<Payable>` the protocol | `protocol-namespace` | – | **no**: no Cart -implements-> proto.h:Payable has Cart -implements-> class.h:Payable |
| @protocol Payable; in a header, defined in another file: <Payable> is the protocol | `protocol-forward` | – | yes |
| a parameter typed by a @class forward declaration is the class defined in the file that is imported later | `class-forward` | – | yes |
| typedef Base Alias; @class Alias; a value typed Alias is a Base | `typedef-receiver` | – | yes |
| [Old make] with @compatibility_alias Old Cart calls Cart.make | `compat-alias` | – | yes |
| typedef Base T; @compatibility_alias Old T; [Old make] calls Base.make | `compat-alias-typedef` | – | yes |
| [Sub make] and [self make] in a class method call the inherited class method, not Sub's instance method of that selector | `class-vs-instance-method` | – | yes |
| [self baseM] and [self helper] in Sub's method are Sub's (or inherited Base's), not another class's method | `implicit-self` | – | yes |
| [s name] with name declared in Sub and Base calls Sub.name; baseOnly is the inherited Base.baseOnly | `method-override-wins` | – | yes |
| [s m] with m in a category of Sub and in Base calls the category's (Sub.m) | `lookup-category-before-super` | – | yes |
| [s m] with Sub : Base <P>, m declared in P and Base, calls P.m | `lookup-protocol-before-super` | – | yes |
| c.on with getter=isOn is Cart.isOn, c.on = 1 with setter=turn: is Cart.turn:, c.count is Cart.count and setCount: | `property-accessor-names` | – | yes |
| self.total = 3 in the class calls Cart.setTotal:, self.total reads Cart.total | `property-class-extension` | – | yes |
| s.label on a Sub calls Base.label | `property-inherited` | – | yes |
| n.name on an id<Named> calls Named.name | `property-protocol` | – | yes |
| Cart.shared is the class method +shared of Cart | `class-property` | – | yes |
| An alias of an alias is another name of the real class: a message to it is a message to that class | `objc-compat-alias-chain` | – | yes |
| [[Sub alloc] init] has type Sub *: a message to it finds Sub's own method before the superclass's same-selector method | `objc-related-result-type-chain` | – | yes |
| A message to self finds a private method defined later in the same @implementation | `objc-private-method-defined-later` | – | yes |
| [Kid helper] with no class method helper finds the root class's instance method helper, not Kid's instance method | `objc-class-message-root-instance-fallback` | – | yes |
| An @optional protocol method is found by a message to id<P> | `objc-optional-protocol-method` | – | yes |
| A category's property read through dot syntax calls the getter, a method of the class | `objc-category-property-getter` | – | yes |
| A message to the getter/setter a @property implies finds the property's class, not another class with the same selector | `objc-property-implicit-accessor-send` | – | yes |
| [Cart shared] is a class message: the selector is looked up in the class named by the receiver, not in another class with the same selector. | `objc-msg-class-receiver` | – | yes |
| [Basket shared] where Basket is a typedef of a class is a class message to that class. | `objc-msg-typedef-receiver` | – | yes |
| A parameter named Cart shadows the class Cart as a receiver: [Cart total] is an instance message to the parameter, whose type decides the method. | `objc-msg-variable-shadows-class` | – | yes |
| The receiver Cart is the class even though the enclosing class has an ivar named Cart: the ivar is consulted only when lookup finds nothing. | `objc-msg-class-name-beats-ivar` | – | **no**: no Shop.open -calls-> Cart.shared has Shop.open -calls-> Other.shared |
| [_cart total] sends to the ivar _cart of type Cart *, so the method is Cart's, not that of an unrelated class with the same selector. | `objc-msg-ivar-receiver` | – | yes |
| super.title inside B reads the superclass A's title accessor, not B's own override. | `objc-msg-super-dot` | – | yes |
| [super run] in B's instance method binds A.run (the superclass), and [super make] in B's class method binds A's class method make; B's own override and an unrelated class are not the target. | `objc-msg-super` | – | yes |
| [B make] binds A's class method make (inherited), not an unrelated class's make. | `objc-msg-class-inherited` | – | yes |
| A method defined only in the @implementation (instance or class) is the target of a message to self, to a typed variable of the class and to the class name, not a same-named method of an unrelated class. | `objc-msg-private-method` | – | yes |
| [b extra] with b of type B * binds the method declared in a category of the superclass A, not a same-named method of an unrelated class. | `objc-msg-category-method` | – | yes |
| [o ping] with o of type id binds the instance method B.ping, not the class method A.ping, when both are declared. | `objc-msg-id-instance-before-class` | – | **no**: no run -calls-> B.ping |
| [o ping] with o of type id<P> binds P's ping, not an unrelated class's ping. | `objc-msg-qualified-id` | – | yes |
| [k create] with k of type Class inside Cart binds Cart's class method create even though Other, imported first, declares +create too. | `objc-msg-class-value-current-class` | – | **no**: no Cart.go -calls-> Cart.create |
| [self make] in A's class method go binds A.make, not the override B.make of a subclass. | `objc-msg-self-class-method` | – | yes |
| [b foo] binds the method foo declared in B's category (under B), before the superclass A's foo. | `objc-msg-category-before-super` | – | yes |
| [o base] with o of type id<P>, where P inherits Q, binds Q's base, not a class's base. | `objc-msg-protocol-inherited` | – | yes |
| [b foo] with B : A <P> binds P's foo (the adopted protocol) before A's own foo. | `objc-msg-protocol-before-super` | – | yes |
| [b foo] with B (Extra) <P> binds P's foo before the superclass A's foo. | `objc-msg-category-protocol-before-super` | – | yes |
| [K ping] with no class method ping binds the root class's instance method Root.ping, not the instance methods of K or A. | `objc-msg-root-instance-for-class-message` | – | yes |
| [o base] with o of type id<P>, P inheriting Q, binds Q.base. | `objc-msg-protocol-inherited-lookup` | – | yes |
| b.size with B : A binds A's property size (its getter), not Z's property size. | `objc-prop-declared-inherited` | – | yes |
| o.name with o of type id<P> binds P's property name, not an unrelated class's name. | `objc-prop-qualified-protocol` | – | yes |
| c.level = 3 calls Cart's setLevel: and c.level reads Cart's level; another class's accessors of the same names are not called. | `objc-prop-implicit-accessors` | – | yes |
| c.level, with @property (getter=fetchLevel) level, calls Cart.fetchLevel, not another class's fetchLevel. | `objc-prop-custom-getter` | – | yes |
| Cart.shared calls Cart's class method shared, not Other's. | `objc-prop-class-dot` | – | yes |
| super.count in B's class method calls A's class method count, not B's own. | `objc-prop-super-class-dot` | – | yes |
| a.badge binds the property declared in a category of A, not Z's same-named property. | `objc-prop-category` | – | yes |
| @selector(ping) refers to the instance method A.ping, not the class method B.ping, when both are declared. | `objc-selector-expr` | – | **no**: no run -references-> A.ping |
| @protocol(Item) refers to the protocol Item, not the class Item of the same name. | `objc-protocol-expr` | – | **no**: no run -references-> item_protocol.h:Item |
| A class message binds a class method; an instance method of the same selector on the receiver class is not a candidate | `objc-class-message-skips-instance-method` | – | yes |
| An implicit property reference with only a setX: method in the receiver's class assigns through that setter | `objc-implicit-property-setter-only` | – | yes |
| A category method of the receiver's class is found before the superclass's method; [super m] inside a category method binds the superclass of the extended class | `objc-category-beats-superclass-and-super-in-category` | – | yes |
| [k make] with k of type Class<Maker> binds Maker's class method make, not an adopting class's or an unrelated class's | `objc-qualified-class-receiver-protocol-class-method` | – | yes |
| [engine start] in a subclass method, with engine an ivar of the superclass typed Engine *, binds Engine.start | `objc-superclass-ivar-as-receiver` | – | yes |
| instancetype return makes the next send's receiver the class the first message was sent to | `objc-instancetype-chain-receiver` | – | yes |
| property assignment binds the setter= method | `objc-property-custom-setter` | – | yes |
| an @-prefixed numeric, boolean or character literal calls the NSNumber factory its type selects, never numberWithInt: by default | `literal-number-factory-by-type` | – | yes |
| @(char-pointer expression) calls NSString's +stringWithUTF8String:, and the class of that name is the one meant, not another class with the same selector | `boxed-cstring-factory` | – | **no**: no Shop.title -calls-> NSString.stringWithUTF8String: |
| @(enum value) calls the NSNumber factory of the enum's underlying type, not the int one | `boxed-enum-underlying-type` | – | **no**: no Shop.tint: -calls-> NSNumber.numberWithUnsignedChar: |
| @(boxable struct value) calls NSValue's +valueWithBytes:objCType: | `boxed-struct-nsvalue` | – | **no**: no Shop.at: -calls-> NSValue.valueWithBytes:objCType: |
| @[...] calls NSArray's +arrayWithObjects:count:, not another class's method of that selector | `array-literal-factory` | – | yes |
| @{...} calls NSDictionary's +dictionaryWithObjects:forKeys:count:, not another class's method of that selector | `dictionary-literal-factory` | – | yes |
| obj[i] reads with objectAtIndexedSubscript: and obj[i] = v writes with setObject:atIndexedSubscript: of the receiver's class | `subscript-array-style` | – | yes |
| obj[key] reads with objectForKeyedSubscript: and obj[key] = v writes with setObject:forKeyedSubscript: of the receiver's class | `subscript-dictionary-style` | – | yes |
| on one class, m[2] calls objectAtIndexedSubscript: and m[key] calls objectForKeyedSubscript:, chosen by the subscript's type | `subscript-style-by-index-type` | – | yes |
| s[1] on a subclass that declares only the setter reads with the superclass's objectAtIndexedSubscript: | `subscript-getter-inherited` | – | yes |
| any[0] on an id receiver is the first-seen objectAtIndexedSubscript: of the project, not a later class's | `subscript-id-first-declaration` | – | **no**: no Shop.first: -calls-> Shelf.objectAtIndexedSubscript: |
| the factory a literal sends is found through the class's categories (lookupClassMethod), and is a member of the class | `literal-factory-from-category` | – | yes |
| @[...] on a project whose NSArray inherits +arrayWithObjects:count: calls the superclass's declaration | `literal-factory-inherited` | – | yes |
| b[0] on a Box calls the objectAtIndexedSubscript: that a category of Box declares, not the same-named method of an unrelated class | `objc-subscript-category-getter` | – | yes |
| p[0] on a Root<Indexed> * calls Indexed.objectAtIndexedSubscript:, not Other's method of the same selector | `objc-subscript-protocol-receiver` | – | yes |
| self[i] inside a method reads through the enclosing class's objectAtIndexedSubscript: (compile with -fobjc-runtime=macosx: the default GNU runtime on Linux does not support subscripting) | `objc-subscript-on-self` | – | yes |
| self in a class method is the class: [self create] reaches the inherited class method, not an unrelated class's method of that selector | `objc-self-in-class-method-is-the-class` | – | yes |
| [self run] in Base's method binds Base.run, never the override in a subclass | `objc-self-has-the-static-class-of-the-implementation` | – | yes |
| a method parameter named like an ivar and a function hides both: calling it is not a call of the function | `objc-parameter-hides-ivar-and-function` | – | yes |
| an ivar hides a file-level function of the same name in an instance method; a class method still sees the function | `objc-ivar-hides-file-function` | – | yes |
| in a class method the file-level function wins over an ivar of the same name | `objc-class-method-does-not-see-ivars` | – | yes |
| a local variable named like an ivar and a function hides both in an instance method; outside the method the function is meant | `objc-local-variable-hides-ivar-and-function` | – | yes |
| an inherited ivar hides a file-level function in a subclass's instance method | `objc-superclass-ivar-hides-function` | – | yes |
| an ivar declared in a class extension hides a file-level function in the class's methods (clang -fobjc-runtime=macosx) | `objc-class-extension-ivar-hides-function` | – | yes |
| an ivar declared in the @implementation block hides a file-level function in the class's methods (clang -fobjc-runtime=macosx) | `objc-implementation-ivar-hides-function` | – | yes |
| a protocol and a class of one name: <Item> means the protocol, Item * the class | `objc-protocol-name-is-its-own-namespace` | – | **no**: no Cart.take: -calls-> itemclass.h:Item.price has Cart.take: -calls-> item.h:Item.price |
| a category's <Item> is the protocol Item, not the class of that name | `objc-protocol-conformance-of-category-resolves-protocol` | – | yes |
| A block parameter inside a method body hides a file-level function of the same name | `objc-block-param-hides-function` | – | yes |
| A synthesized property ivar hides a file-level function of the same name in the class's instance methods | `objc-synthesized-ivar-hides-function` | – | yes |
| A forward-declared protocol named in an interface's protocol list is the protocol defined elsewhere | `objc-forward-protocol-is-the-definition` | – | yes |
| In a method of a category implementation an instance variable of the class replaces a file-level function of the same name. | `objc-category-method-finds-class-ivar` | – | yes |
| Inside a block written in an instance method an ivar replaces a file-level function of the same name. | `objc-ivar-found-inside-block-of-method` | – | yes |
| id<Item> names the protocol Item, never a class Item of the same name; a message to it calls the protocol's method. | `objc-protocol-in-id-type-not-class` | – | **no**: no run -references-> b.h:Item |

3472 of 3907 rules hold
