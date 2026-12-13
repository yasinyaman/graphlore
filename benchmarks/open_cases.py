# ruff: noqa: E501  (the plans are prose, kept one phrase per line)
"""Write docs/open-cases.md: every conformance case that does not hold, by
language and theme, with what the engine must add or drop for it.

    python benchmarks/conformance.py --json /tmp/all.json
    python benchmarks/open_cases.py /tmp/all.json > docs/open-cases.md

The themes and their plans are THEMES below: a case goes to the first theme
whose pattern its id matches, else to "Other".
"""

from __future__ import annotations

import json
import re
import sys
from collections import defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import conformance as C  # noqa: E402

NAMES = {
    "cpp": "C++", "scala": "Scala", "ruby": "Ruby", "php": "PHP", "swift": "Swift",
    "javascript": "JavaScript", "c": "C", "python": "Python", "typescript": "TypeScript",
    "go": "Go", "java": "Java", "kotlin": "Kotlin", "csharp": "C#", "rust": "Rust", "lua": "Lua",
    "elixir": "Elixir", "objc": "Objective-C",
}

# (pattern on the case id, theme, what to do), per language, first match wins
THEMES: dict[str, list[tuple[str, str, str]]] = {
    "cpp": [
        (r"rewritten|reversed|spaceship|inequality|not-equal|eq-reversed",
         "Rewritten comparison operators (C++20)",
         "`a != b` → `operator==`, `a < b` → `operator<=>`, and the reversed candidate (`b == a`). "
         "Add the rewritten and reversed names to the `operator` refs of `binary_expression` "
         "(`refs.rs`) and try them in turn (`python_protocol`'s `|` form) when the plain operator "
         "is missing."),
        (r"adl|hidden-friend|friend",
         "Argument-dependent lookup (ADL) and friends",
         "An unqualified call also looks in the namespaces and classes of its arguments' types. "
         "Needs the argument types (`RefFact::hints`) in `resolve_name_any`: after the ordinary "
         "lookup, collect the namespace of each argument's class and the friend functions defined "
         "in it. A friend defined in a class is a name only through ADL (never `top_in`)."),
        (r"operator|subscript|arrow|increment|indirection|address-of|call-operator|function-call-operator|user-defined-literal|co-await|assignment-by|assignment-operator|compound-assignment",
         "Operators (member and free) and their overloads",
         "Unary, binary, assignment, subscript, `operator->` / `operator*` and `operator()` "
         "expressions are `operator` `Call` refs (`refs::cpp_operator_use`; member, then ADL and "
         "the free functions in sight, `cpp_operator_adl`). Left: a function named by its address "
         "where the target type picks the overload (`&Twice` assigned to or cast to a function "
         "pointer: [over.over]), user-defined literals (`2.5_km` calls `operator\"\"_km`), "
         "`co_await` (the awaiter's `await_ready` / `await_resume`) and `new` / `delete` "
         "(the class's own `operator new` / `operator delete`, `::new` the global one)."),
        (r"^cpp-over-|overload|promotion|conversion|const-reference|derived-pointer|pointer-to-bool|qualification|ellipsis|more-specialized|direct-initialization|copy-initialization|initializer-list-constructor|constness|const-object|ref-qualified|array-parameter",
         "Overload resolution",
         "`fit` ranks C++ implicit conversions by the written types (`ParamFact::cpp_type`, "
         "`Local::cpp_type`, `cpp_conversion_rank`): identity, qualification, promotion, "
         "conversion, derived-to-nearest-base, pointer→`void*`, pointer→bool, ellipsis last, "
         "reference binding by value category, and the object's `const` (`Def::const_method`). "
         "Left: `explicit` constructors out of copy-initialization, `initializer_list` constructors "
         "first for braces, `&` / `&&` qualifiers of member functions, and partial ordering of "
         "function templates."),
        (r"template|specialization|dependent|instantiation|concept|partial-ordering|current-instantiation|empty-template",
         "Templates",
         "Template parameters as names (hiding globals; default arguments), `t.template f<…>()`, "
         "out-of-line members of class templates (`template<class T> void A<T>::f()`), partial and "
         "explicit specializations chosen by arguments, two-phase lookup: an unqualified name is not "
         "looked up in a dependent base (`this->` or `Base<T>::` is needed), a non-dependent name "
         "binds at the definition."),
        (r"namespace|using|inline-namespace|c-linkage",
         "Namespaces and using",
         "Namespace aliases (alias of alias, nested `a::b::c`, `namespace a::b {}`), `using "
         "namespace` in qualified lookup (transitively, mutual), inline namespaces (transitive, "
         "reopened without `inline`), `using X::f` (only the overloads declared so far; enumerators; "
         "base members and constructors), `using enum`. Extend `namespace_members` and "
         "`FileFacts::ns_aliases`."),
        (r"enum",
         "Enumerations",
         "An unscoped enumerator is a name of the enclosing scope (bare `RED`), a scoped one only as "
         "`Color::RED`, an enumerator of a class member enum is a class member; an enumerator's "
         "initializer sees the earlier ones. `CFamily::kind_of` makes C enumerators `EnumMember`; do "
         "the same for C++ and index them in the enclosing scope."),
        (r"initializer|constructor|mem-init|base-initializer|destructor|delete|new",
         "Constructors, initializers, new/delete",
         "Mem-initializers (`: x(v)` writes the member and calls its class's constructor; a base "
         "by name or typedef → its constructor), delegating and inherited constructors chosen by "
         "arguments, `return {…}` / `return x` / a cast calling the converting constructor and "
         "`delete p` the destructor are read (`refs::DESTRUCTOR`, `conversion` refs). Left are "
         "the scopes of other initializers: a range-`for` init-statement, a static data member's "
         "initializer (class scope) and a default member initializer (the members in sight, "
         "attributed to the field)."),
        (r"cast|sizeof|decltype|typeid",
         "Casts and type expressions",
         "`static_cast<T>(x)` / `dynamic_cast` / `reinterpret_cast` / `const_cast` / C-style "
         "casts give T (the path of the type), `sizeof(T)` and `decltype(x)::m` name types; a cast "
         "to a class calls its converting constructor; `operator T()` is a conversion function."),
        (r"lambda|capture|this",
         "Lambdas and this",
         "A lambda's parameters and init-captures hide outer locals; a lambda capturing `this` "
         "sees the class's members bare; `this->f()` / `(*this).f()`."),
        (r".",
         "Scopes and declarations",
         "Point of declaration (a name is visible only after its declarator; a use before a local "
         "is the outer name), `if` / `switch` / `while` / range-`for` init variables and their "
         "scopes, handler parameters, class scope for default arguments, default member "
         "initializers, trailing return types and out-of-line definitions, nested classes, "
         "elaborated type specifiers, the most vexing parse. Mostly `Local::byte` / `until` / "
         "`after` for the C++ statement kinds, and the class scope for out-of-line members."),
    ],
    "scala": [
        (r"implicit|given|using|summon|context-bound|^view-|extension|conversion",
         "Implicits, givens and extension methods",
         "Implicit arguments by type (`using` / `implicit` parameters, `summon[T]`, context bounds), "
         "implicit scope (companions of the argument and of its type constructor, priorities, "
         "nesting), implicit views and `implicit class`, Scala 3 extensions: defined, inherited, "
         "imported (named import before wildcard), inside a given, operators and right-associative "
         "ones. Needs an index of givens / implicits by type and a search in lexical then implicit "
         "scope; extensions go through `extension_method` with the receiver's type."),
        (r"pattern|extractor|unapply|case-class|binds|binder|^for-|generator|placeholder|untupling",
         "Patterns, extractors and for-comprehensions",
         "A pattern's variables are locals typed by what is matched: constructor patterns (case "
         "class fields), tuple patterns, extractors (`unapply` / `unapplySeq`, name-based `get`, "
         "product match), typed patterns, stable identifiers (qualified, backquoted). "
         "`for` desugars to `map` / `flatMap` / `withFilter` / `foreach` calls on the generator, "
         "its variables typed by the element. Extend `bound_by_pattern` for Scala and write "
         "`language_call` refs for the desugared methods."),
        (r"export",
         "Export clauses",
         "`export a.*`, `export a.{x as y}`, `export a.{x => _}`, top-level exports: the forwarder "
         "is a member of the object that writes it (`FileFacts::forwards`): handle wildcards, "
         "renames and omissions."),
        (r"operator|infix|prefix|postfix|unary|assignment|setter|update|apply|named-argument|dynamic",
         "Operators, apply, update and assignment",
         "Infix calls `a op b` (right-associative `::`), prefix `-x` → `unary_-`, postfix, "
         "`x op= y` expanding to `x = x op y` when there is no `op=`, `a(i) = v` → `update`, "
         "`x.f = v` → `f_=`, `f(args)` on a value → `apply` (also `F[T](…)`), named arguments "
         "picking an overload, `selectDynamic`."),
        (r"type|alias|opaque|refine|refinement|intersection|union|singleton|path-dependent|projection|lub|self-type|self-alias|ampersand|match-type|abstract|bound|tuple-component|annotated|parameterized",
         "Types: aliases, refinements, path-dependent types",
         "Members through type aliases (parameterized), abstract type members and their bounds, "
         "opaque types (inside: the alias; outside: the bound), refinements `T { def m }`, "
         "intersections and unions (members of the join), singleton and path-dependent types "
         "(`a.T`, `A#T`), self types (`self: T =>`), match types, type lambdas, tuple components "
         "(`_1`), the LUB of branches. Mostly in `type_of_path_inner` and `member`."),
        (r"enum",
         "Enums",
         "Scala 3 `enum`: cases are values (and `apply` / `new` of a parameterized case), the "
         "enum body and companion see the cases bare."),
        (r"linearization|diamond|super|mixin|trait|override",
         "Linearization and super",
         "Class linearization (the last mixin wins, diamonds), `super.m` along the linearization, "
         "`A.super[T].m`, trait parameters visible in subtraits, override result types."),
        (r".",
         "Scopes and members",
         "Class parameters (`val` / `var` ones are members, plain ones are private fields that "
         "shadow outer names), qualified `this`, class / object namespaces of one name, local "
         "classes, imports from a value, package object members, constructor overloads and "
         "`this(…)` calls, repeated parameters (`T*` is a `Seq[T]`), anonymous class members."),
    ],
    "ruby": [
        (r"refinement|using",
         "Refinements",
         "`refine C do … end` in a module, `using M` activates it from that point to the end of the "
         "file or class body: a call on a C receiver after `using` takes the refinement first "
         "(the last `using` first, a refinement of a superclass, `super` in a refinement). Needs "
         "`FileFacts` for `refine` blocks and `using` positions, and a lookup before the class."),
        (r"prepend|include-of|included-in|module-included|ancestor|reopened|basic-object|singleton|super-from|class-method-is-inherited",
         "Ancestors: include, prepend, superclass",
         "Method lookup follows the ancestor chain: prepended modules before the class, included "
         "modules after it (the last included first, a module already in the superclass's chain "
         "ignored, a module included in a module), class methods inherited, `class << self` "
         "opened outside, a reopened class with no superclass keeps it, `BasicObject` has no "
         "top-level methods."),
        (r"constant|compact|nested-module|toplevel|top-level",
         "Constant lookup",
         "Lexical scope first (`Module.nesting`), not through a compact `A::B` definition, then the "
         "ancestors of the innermost class, then `Object`; `::X` is top-level, `X::Y` through X's "
         "ancestors; `case` / pattern constants are lexical; a top-level `include` makes the "
         "module's methods bare names."),
        (r"operator|unary|element|left-operand|ruby-not-",
         "Operators are methods",
         "`a + b` → `a.+(b)`, `-a` → `-@`, `!a` / `a != b` → `!` / `!=`, `a[i]` / `a[i] = v` → "
         "`[]` / `[]=`: write them as `operator` `Call` refs on the left operand (as Python's "
         "`python_protocol_uses`), resolved only to a method of its class."),
        (r"assign|splat|keyword-shorthand|default-value",
         "Assignment methods, splats and shorthand",
         "`x.y = v` calls `y=`, `x.y += v` calls `y` and `y=`, `self.y = v` (a bare `y = v` is a "
         "local), `||=` declares a local, multiple assignment to attributes, `*a` calls `to_a`, "
         "`**h` calls `to_hash`, `f(x:)` reads `x`, a default value naming a later parameter is a "
         "call."),
        (r"alias|undef|redefined",
         "alias, undef and redefinition",
         "`alias new old` / `alias_method :new, :old` copy the method as it is then (a later "
         "redefinition of old does not change new), `undef` stops the lookup, a redefined method "
         "is the last definition."),
        (r".",
         "Locals, variables and blocks",
         "Block parameters and block-local `;x` variables, a block's new locals do not leak out, "
         "`for` variables leak, `def` is a scope gate, pattern matching binds locals (find "
         "pattern rest, hash pattern keys), instance variables at class level are the class "
         "object's, class variables are shared with subclasses, globals are everywhere."),
    ],
    "php": [
        (r"case-insensitive|function-and-class|function-name|method-name|class-name",
         "Case-insensitive names and separate name spaces",
         "Functions, methods, classes and namespaces match case-insensitively (constants and "
         "variables do not); a function and a class of one name are two different things "
         "(a call is the function, `new` the class). Lowercase the key of those lookups for PHP."),
        (r"namespace|^use-|^use$|constant|global-namespace|braced",
         "Namespaces, use and constants",
         "`use function` / `use const` / `use` are three tables; an unqualified function or "
         "constant falls back to the global one, a class never does; `namespace\\f()` is the "
         "current namespace; braced `namespace { … }` blocks; `define` / `const` constants."),
        (r"global|function-static|closure|byref|local|catch|assignment|coalesce|conditional|match|clone|copies|chain|reassigned",
         "Variables and their types",
         "`global $x` and `$GLOBALS` import file variables, `static $x = new T` typed by its "
         "initializer, closures capture only by `use` (`use (&$x)`), `catch (E $e)` typed, a "
         "reassigned local takes the new type, `$a = $b` / `??` / `?:` / `match` / `clone` keep "
         "the type, `=&` aliases."),
        (r"trait|enum|anonymous|invoke|constructor|new|promoted|self|parent|static-return|nullsafe|array-access|callable|variadic",
         "Classes, traits, enums and calls",
         "Trait `as` aliases (with visibility), a trait's `self` / `parent` (the using class's), "
         "enum cases and enums using traits, anonymous classes extending a base, `__invoke`, "
         "`ArrayAccess` offsets, inherited constructors for `new`, promoted properties, `static` "
         "return types, `?->`, callable strings `'f'` and `[$o, 'm']`, variadic parameter types, "
         "`$this` in a closure."),
        (r".", "Other", "See each case."),
    ],
    "swift": [
        (r"property-wrapper|result-builder|dynamic-member|dynamic-callable|call-as-function|key-path",
         "Attributes that turn into calls",
         "`@propertyWrapper` (`wrappedValue`, `_x` storage, `$x` projected value, the "
         "initializer), `@resultBuilder` (`buildBlock` …), `@dynamicMemberLookup` "
         "(`subscript(dynamicMember:)`), `@dynamicCallable`, `callAsFunction`, key paths `\\.x`."),
        (r"generic|where|constraint|constrained|associated|same-type|protocol|opaque|self-result|swift-self",
         "Generics, protocols and constrained extensions",
         "Protocol extensions (constrained ones by `where`, static defaults, `Self` results), "
         "associated types and their witnesses and bounds, same-type requirements, overloads by "
         "constraint, generic results from arguments, opaque results (`some P`)."),
        (r"tuple|array|dictionary|typealias|variadic",
         "Tuples, collections and type aliases",
         "Tuple labels as members (`t.name`), tuple results, generic and tuple / array type "
         "aliases, nested arrays and dictionaries of arrays, dictionary iteration pairs, "
         "variadic parameters as arrays."),
        (r".",
         "Calls, members and overloads",
         "Static and instance members of one name, inherited initializers, enum cases as "
         "functions, `for in` calling `makeIterator` / `next`, `#if` active branch, `as` / trailing "
         "closures / argument labels picking overloads, unapplied method references, "
         "`switch case let x as T`, typed `catch`, nested types in extensions."),
    ],
    "javascript": [
        (r"cjs|esm|pkg-|export-star|namespace|star",
         "Modules: CommonJS, ESM interop, export *",
         "`module.exports = exports = function make`, a reassigned `module.exports` (the last one), "
         "`require('./m').f()` inline, ESM importing CJS (default = `module.exports`, namespace "
         "members = `exports.x`), `export *` leaving out `default` and ambiguous names, a "
         "namespace import seeing only the module's exports."),
        (r"proto|prototype|object-create",
         "Prototypes",
         "`{ __proto__: base }` and `Object.create(proto)` set the prototype: a member the object "
         "lacks is the prototype's."),
        (r"bind|call|apply|bound",
         "Function.prototype.call / apply / bind",
         "`f.call(o)` / `f.apply(o, xs)` call f, `f.bind(o)` takes f as a value, a variable bound "
         "to `f.bind(…)` calls f."),
        (r".",
         "this, super, accessors and static blocks",
         "`this` in a plain function (no class `this`), an arrow in an object literal keeping the "
         "outer `this`, `super` in an object literal method (its `[[HomeObject]]`'s prototype), "
         "a getter in an object literal, a setter as an assignment target, a class static block "
         "as a scope of its own, default parameters not seeing the body's `var`s, `class extends "
         "mixin(Base)` calling the function."),
    ],
    "c": [
        (r".", "C",
         "Block-scope `extern` declarations (the external object), tag vs typedef of one name "
         "(keep the `struct` keyword on type refs), `_Generic` selections, a member of a call "
         "result (`make()->v`), a function named in an initializer of a function pointer."),
    ],
    "csharp": [
        (r"^deconstruct-", "Deconstruction (Roslyn's Binder_Deconstruct)",
         "Each variable of a deconstruction converts its element to the type written for it "
         "(a user-defined implicit operator is a call); a `_` that lookup finds (a field) is a "
         "target, not a discard; a nested list in a `foreach` is taken apart by its element's "
         "`Deconstruct`; and a deconstruction used as a value is the tuple of the variables' "
         "types, not of the out parameters'."),
        (r"compound", "Compound assignment (Roslyn's Binder_Operators)",
         "Try an instance `operator +=` only when the left operand is a variable (a field, "
         "local or array element); a property or indexer operand gets the static `operator +`."),
    ],
    "lua": [
        (r"metamethod|metatable|index-chain|own-method-hides|__|lt-swapped|callable|operand",
         "Metatables",
         "`setmetatable(t, M)` with `M.__index = M` makes `t:m()` M's method, a chain of `__index` "
         "tables a lookup in turn; `__call` and the operator events call the metamethod of the "
         "operand's metatable. Needs the table a local holds, read from `setmetatable`'s arguments."),
        (r"require|dofile|G-field",
         "Modules and the global table",
         "`local m = require(\"m\")` is the table `m.lua` returns (`return M`): `m.f()` is `M.f` of "
         "that file. `dofile` of a literal path runs that file's global definitions; `_G.f` is the "
         "global `f`."),
        (r"field|colon|dot-|self|method|selector|prefix|string-key|index-expression|constructor",
         "Fields and methods",
         "`M.f()`, `m:f()`, `M[\"f\"]()`, `self:f()`: a call's path is the table and the field, the "
         "table a local or a global of the file (`local M = {}`), and `self` the table of a `:` "
         "method. Lua's references carry their whole path (`refs_of`)."),
        (r".",
         "Locals and blocks",
         "A local (a parameter, a `for` variable, `local x`, a `local function` from its "
         "declaration on, not in its own initializer) hides the global of its name in its block "
         "only; a `function f()` statement is a global (or the visible local of that name)."),
    ],
    "elixir": [
        (r"defimpl|derive|protocol|struct|behaviour|defdelegate|elixir-prefix-is-not|defmodule-name|"
         r"nested-head",
         "Protocols, structs and the names definitions take",
         "`defimpl P, for: T` is the module `P.T` (each of a `for:` list, `for: __MODULE__`, and `P.M` "
         "for a `defimpl` written in `M` with no `for:`) and implements `P`; `%M{}` and `@behaviour M` "
         "name the module `M`, `defdelegate f, to: M, as: :g` calls `M.g`; a `defmodule` name is "
         "expanded by the aliases in force, `Elixir.X` never nested."),
        (r"var|pin|attr|closure|clause-scope|case-|for-|with-|match-|param-|bare-name|field-access",
         "Variables and module attributes",
         "A name bound by a pattern (`=`, a parameter, a `case` / `fn` / `with` / `for` clause) is a "
         "variable of its clause: `x`, `^x` and `x.()` read it and call nothing, and `@attr` is an "
         "attribute; only `f()` (or `f` with no variable of the name) calls the function."),
        (r"alias|nested|module-macro|moved-out|defmodule-root",
         "Aliases and module nesting",
         "A call `A.f()` expands `A` through the alias in force where it is written (`alias`, `as:`, "
         "`require ..., as:`, a module nested in one around it, `__MODULE__`), lexically: from the "
         "directive to the end of its block, never past it; an unaliased dotted name is the module "
         "of that full name."),
        (r".",
         "Local and imported calls by arity",
         "An unqualified call `f(a, b)` is the module's own `f/2`, else the `f/2` an `import` in force "
         "brings in (`only:` / `except:` by name and arity, `:functions` / `:macros`, never a `defp` or "
         "a name starting with `_`); a pipe adds one to the arity, `&f/1` references `f/1`, and a "
         "default argument makes the lower arities. A bare call is never another module's function."),
    ],
    "objc": [
        (r"protocol",
         "Protocols",
         "A protocol is a namespace of its own beside classes: `<Item>`, `id<Item>` and "
         "`@protocol(Item)` name the protocol, `Item *` the class of the same name; and a protocol "
         "a category or an extension adopts is one the class conforms to, whose methods a message "
         "to the class finds."),
        (r"-id-|class-value|class-name-beats|type-param",
         "Receivers of type `id`, `Class` and a type parameter",
         "A message to `id` or to a `Class` value is answered from clang's global method pool (the "
         "class around first for a `Class`, then the first method of the selector the headers "
         "declared), a type parameter's from its bound; a class name is a class receiver even where "
         "an instance variable has its name."),
        (r".",
         "Selectors and boxed expressions",
         "`@selector(ping)` references the method of the selector the pool gives; `@(expr)` calls "
         "the factory the expression's type picks (`stringWithUTF8String:` for a C string, the "
         "enum's underlying type, `valueWithBytes:objCType:` for an `objc_boxable` struct)."),
    ],
}


def _edge(e) -> str:
    s, rel, t = e
    return f"`{s}` —{rel}→ `{t}`"


def main() -> None:
    result = json.load(open(sys.argv[1]))
    by_id = {c["id"]: c for c in C.CASES}
    open_cases = [x for x in result["cases"] if not x["ok"]]
    per_lang: dict[str, list] = defaultdict(list)
    for x in open_cases:
        per_lang[x["id"].split("/", 1)[0]].append(x)
    out = []
    w = out.append
    w("# Open conformance cases")
    w("")
    w(f"Generated by `benchmarks/open_cases.py` from a run of `benchmarks/conformance.py`: "
      f"**{result['passed']} of {result['total']} cases hold, {len(open_cases)} are open.** "
      "A case is one name-resolution rule of a language, a small project with the edges the "
      "rule says are there (*missing* below: the engine does not write them) and the edges a "
      "wrong reading gives (*unwanted*: the engine writes them). Each language's cases are "
      "grouped by theme; a theme says what the engine needs for its cases. The way to close "
      "one is the usual one (AGENTS.md): the code, a golden in `engine/tests/`, every "
      "baseline, then `docs/resolution-rules.md` regenerated.")
    w("")
    langs = sorted(per_lang, key=lambda lng: -len(per_lang[lng]))
    w("| Language | Open | Themes |")
    w("|---|---:|---|")
    grouped: dict[str, dict[str, list]] = {}
    for lang in langs:
        themes = THEMES.get(lang, [(r".", "Other", "See each case.")])
        g: dict[str, list] = {t[1]: [] for t in themes}
        for x in per_lang[lang]:
            cid = x["id"].split("/", 1)[1]
            for pat, name, _ in themes:
                if re.search(pat, cid):
                    g[name].append(x)
                    break
        grouped[lang] = g
        summary = ", ".join(f"{n} ({len(v)})" for n, v in g.items() if v)
        w(f"| {NAMES.get(lang, lang)} | {len(per_lang[lang])} | {summary} |")
    w("")
    for lang in langs:
        w(f"## {NAMES.get(lang, lang)} ({len(per_lang[lang])} open)")
        w("")
        plans = {t[1]: t[2] for t in THEMES.get(lang, [(r".", "Other", "See each case.")])}
        for theme, xs in grouped[lang].items():
            if not xs:
                continue
            w(f"### {theme} ({len(xs)})")
            w("")
            w(f"**To do:** {plans[theme]}")
            w("")
            for x in xs:
                c = by_id.get(x["id"], {})
                w(f"- **`{x['id']}`**: {c.get('rule', '').strip()}")
                where = c.get("source") or c.get("where")
                if where:
                    w(f"  - Source: {where}")
                if c.get("since"):
                    w(f"  - Since: {c['since']}")
                for e in x["missing"]:
                    w(f"  - Missing: {_edge(e)}")
                for e in x["unwanted"]:
                    w(f"  - Unwanted: {_edge(e)}")
            w("")
    sys.stdout.write("\n".join(out) + "\n")


if __name__ == "__main__":
    main()
