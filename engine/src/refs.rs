//! References and imports, read in one walk after the definitions.
//!
//! The generic part — what a call, a construction, a type in a signature or a
//! decorator looks like — works across grammars the way the definition rule
//! does: by node types that carry a hint word and by the field names grammars
//! share (`function`, `object`/`property`, `operand`/`field`, `scope`/`name`,
//! …). Import statements, base lists and package declarations differ too much
//! between languages for that, so each language module reads its own
//! (`LanguageModule::imports_of`, `heritage_of`, `package_of`).

use crate::parse::Fields;
use crate::parse::Kinds;
use std::collections::HashMap;

use tree_sitter::Node;

use crate::facts::{
    Def, DefRare, FileFacts, Implicit, ImportFact, ImportForm, Local, LocalRare, RefFact, RefKind,
    Runs,
};
use crate::generic::{kids, line, text};
use crate::lang::LanguageModule;

/// Node types that name something in a path.
const NAME_KINDS: &[&str] = &[
    "identifier",
    "simple_identifier",
    "type_identifier",
    "field_identifier",
    "property_identifier",
    "private_property_identifier",
    "shorthand_property_identifier",
    "constant",
    "name",
    "namespace_identifier",
    "package_identifier",
    "statement_identifier",
    "primitive_type",
    "predefined_type",
    "bound_identifier",
];
/// Receivers that mean the enclosing type.
const SELF_KINDS: &[&str] = &["this", "self", "self_expression", "this_expression", "crate"];
/// (`base` is C#'s: `base.Run()` is the base class's `Run`)
const SUPER_KINDS: &[&str] = &["super", "super_expression", "base_expression", "base"];
/// `(object, member)` field pairs of member-access shapes.
pub const MEMBER_FIELDS: &[(&str, &str)] = &[
    ("object", "property"),
    ("object", "attribute"),
    ("object", "name"),
    ("object", "field"),
    ("operand", "field"),
    ("value", "field"),
    ("argument", "field"),
    ("expression", "name"),
    ("receiver", "method"),
    ("scope", "name"),
    ("path", "name"),
    ("qualifier", "name"),
    ("package", "name"),
    ("target", "suffix"),
    ("namespace", "name"),
];
/// The head of a TypeScript type written `import('./m').X`: `import:` and the
/// module path (the resolver resolves the module, then walks the rest).
pub const IMPORT_TYPE: &str = "import:";
/// The `::` of a C++ member-qualified call (`d.Base::f()`), kept apart from
/// an ordinary run of member accesses so the qualifier names the class.
pub const CPP_QUALIFIED_MEMBER: &str = "[cpp::]";

/// `import('./m').NS.Repo` in a TypeScript type: `["import:./m", "NS", "Repo"]`.
fn ts_import_type(n: Node, src: &[u8]) -> Option<Vec<String>> {
    match n.kind_str() {
        "member_expression" => {
            // (in a type the grammar's `member_expression` hands its object's
            // fields on: `by_field("property")` is the innermost one; the
            // object is the first child and the property the last)
            let parts = kids(n);
            let mut p = ts_import_type(*parts.first()?, src)?;
            p.push(text(*parts.last()?, src));
            Some(p)
        }
        "call_expression" => {
            n.by_field("function").filter(|f| f.kind_str() == "import")?;
            let arg =
                kids(n.by_field("arguments")?).into_iter().find(|a| a.kind_str() == "string")?;
            let spec = text(arg, src);
            let spec = spec.trim_matches(|c| c == '\'' || c == '"' || c == '`');
            Some(vec![format!("{IMPORT_TYPE}{spec}")])
        }
        _ => None,
    }
}

/// Type nodes whose name is the type referred to.
const TYPE_KINDS: &[&str] = &[
    "type_identifier",
    "scoped_type_identifier",
    "qualified_type",
    "generic_type",
    "user_type",
    "named_type",
    "nested_type_identifier",
    "generic_name",
    "qualified_name",
    "alias_qualified_name",
    "scoped_identifier",
    "class_type",
];
/// Fields whose subtree is a value, not a type.
const VALUE_FIELDS: &[&str] = &["value", "default_value", "default", "body", "initializer"];
/// Decorators, annotations, attributes.
const DECORATOR_KINDS: &[&str] =
    &["decorator", "marker_annotation", "annotation", "attribute", "attribute_item"];

/// C++ `delete r`: a path's last name for the destructor of the class the
/// path before it holds (`member` answers it with `~Name`).
pub const DESTRUCTOR: &str = "[~]";
pub const UNKNOWN: &str = "()";
/// The head of a C# member binding (`?.b`) until the access around it puts
/// the object in its place.
const BOUND: &str = "[?.]";

/// Python `typing.Self`, `t.Self`, `typing_extensions.Self`: `Self` read
/// through the module that defines it.
fn python_self_type(n: Node, src: &[u8]) -> bool {
    crate::parse::current() == Some(crate::lang::Lang::Python)
        && n.by_field("attribute").is_some_and(|a| text(a, src) == "Self")
        && n.by_field("object").is_some_and(|o| {
            o.kind_str() == "identifier"
                && matches!(text(o, src).as_str(), "typing" | "typing_extensions" | "t")
        })
}

/// The dotted path a node names, as far as the walk can tell.
/// Whether a plain name is the language's word for the object a method is
/// called on (`self`) or for its base (`super`): `this`, `self`, `cls`,
/// `Self`, `super`, `base`, `parent`, each only where the language means it.
/// Elsewhere it is a name like any other (Go `parent.addChild(c)`, a Python
/// parameter `base`, a Java parameter `cls`).
fn receiver_word(t: &str) -> Option<&'static str> {
    use crate::lang::Lang as L;
    if !matches!(t, "this" | "self" | "cls" | "Self" | "super" | "base" | "parent" | "__class__") {
        return None;
    }
    let word = if matches!(t, "super" | "base" | "parent") { "super" } else { "self" };
    // a tree parsed outside the build (no language on record) keeps every word
    let Some(lang) = crate::parse::current() else { return Some(word) };
    let means = match t {
        "this" => !matches!(lang, L::Python | L::Go | L::Rust | L::Ruby | L::Swift | L::C),
        // (`self` stays the object everywhere: where it is no keyword it is
        // the alias of one, JavaScript `var self = this`)
        "self" | "Self" => true,
        // (`__class__` in a method: the class being defined, 3.3.3.6)
        "cls" | "__class__" => lang == L::Python,
        "super" => !matches!(lang, L::Go | L::C | L::Cpp | L::CSharp | L::Php),
        "base" => lang == L::CSharp,
        _ => lang == L::Php, // `parent`
    };
    means.then_some(word)
}

/// Kotlin: a literal as a receiver (`"x".tag()`, `2.0.half()`), as the
/// marker `[lit:String]`: the type an extension is asked for.
pub fn kotlin_literal(n: Node, src: &[u8]) -> Option<Vec<String>> {
    if crate::parse::current() != Some(crate::lang::Lang::Kotlin) {
        return None;
    }
    let ty = match n.kind_str() {
        "string_literal" => "String",
        "character_literal" => "Char",
        "boolean_literal" => "Boolean",
        "integer_literal" | "hex_literal" | "bin_literal" => "Int",
        "long_literal" => "Long",
        "real_literal" => {
            let t = text(n, src);
            if t.ends_with(['f', 'F']) {
                "Float"
            } else {
                "Double"
            }
        }
        _ => return None,
    };
    Some(vec![format!("{LITERAL}{ty}]")])
}

/// The head of a Kotlin literal receiver's path (`kotlin_literal`).
pub const LITERAL: &str = "[lit:";

/// C keeps tag names and ordinary identifiers in different name spaces
/// (C 6.2.3). Preserve the written `struct` / `union` / `enum` in a type path
/// so a typedef of the same spelling cannot capture it.
fn c_tag_path(t: Node, src: &[u8]) -> Option<Vec<String>> {
    if crate::parse::current() != Some(crate::lang::Lang::C) {
        return None;
    }
    let tag = match t.kind_str() {
        "struct_specifier" => "struct",
        "union_specifier" => "union",
        "enum_specifier" => "enum",
        _ => return None,
    };
    Some(vec![format!("{tag} {}", text(t.by_field("name")?, src))])
}

pub fn path_of(n: Node, src: &[u8]) -> Option<Vec<String>> {
    let k = n.kind_str();
    // Python `-> typing.Self` / `t.Self`: the class the method is declared in
    if k == "attribute" && python_self_type(n, src) {
        return Some(vec!["self".into()]);
    }
    // Python `(a + b).m()`: what the left operand's `__add__` returns
    if k == "binary_operator" && crate::parse::current() == Some(crate::lang::Lang::Python) {
        let uses = python_protocol_uses(n, src, None);
        let (mut p, method, _) = uses.into_iter().find(|(_, _, reflected)| !reflected)?;
        p.push(method);
        p.push(UNKNOWN.into());
        return Some(p);
    }
    // C# `((Base)value).Member`: the cast, not the value converted,
    // selects the member's declaring type. Handle it before the expression
    // wrappers and call-shaped paths below.
    if k == "cast_expression" && crate::parse::current() == Some(crate::lang::Lang::CSharp) {
        let ty = n.by_field("type")?;
        let mut p = path_of(ty, src)?;
        // (`((Parsed<Opts>)r).Value.Colors`: the type arguments the cast
        // writes, for the members its parameters type)
        let args = targs_of(ty, src);
        if !args.is_empty() && args.iter().all(|a| !a.is_empty()) {
            p.push(cast_targs(&args));
        }
        return Some(p);
    }
    // C++ `(*h).Id()`: the object `h` points at, a value of its class (its
    // `operator*` is followed where the class has one and lacks the member)
    if crate::parse::current() == Some(crate::lang::Lang::Cpp) {
        match k {
            "pointer_expression" if n.by_field("operator").is_some_and(|o| text(o, src) == "*") => {
                return path_of(n.by_field("argument")?, src);
            }
            "parenthesized_expression" => {
                let inner = kids(n).into_iter().find(|c| c.is_named() && !is_comment(c));
                if let Some(p) = inner.and_then(|c| path_of(c, src)) {
                    return Some(p);
                }
            }
            _ => {}
        }
    }
    // C `(*f)(x)`, `&f`, `(*p).v`: a function designator, or the object a
    // pointer points at, named through `*` / `&` and parentheses; C
    // `((struct node *)p)->value`: the type the cast gives
    if crate::parse::current() == Some(crate::lang::Lang::C) {
        match k {
            "pointer_expression" => return path_of(n.by_field("argument")?, src),
            "parenthesized_expression" => {
                return path_of(kids(n).into_iter().find(|c| c.is_named())?, src)
            }
            "cast_expression" => {
                let t = n.by_field("type")?;
                let t = if t.kind_str() == "type_descriptor" { t.by_field("type")? } else { t };
                return match t.kind_str() {
                    "struct_specifier" | "union_specifier" | "enum_specifier" => c_tag_path(t, src),
                    "type_identifier" => Some(vec![text(t, src)]),
                    _ => None,
                };
            }
            _ => {}
        }
    }
    // Objective-C `[[Item alloc] init]`: what the message returns
    if k == "message_expression" && crate::parse::current() == Some(crate::lang::Lang::ObjC) {
        let mut p = crate::lang::objc::message_path(n, src)?;
        p.push("()".into());
        return Some(p);
    }
    if SELF_KINDS.contains(&k) {
        if let Some(p) = kotlin_labeled(n, src, "self") {
            return Some(p);
        }
        return Some(vec![if k == "crate" { "crate".into() } else { "self".into() }]);
    }
    if SUPER_KINDS.contains(&k) {
        // Kotlin `super<A>`: the supertype named (overload-resolution.md,
        // 'Call with an explicit super-form receiver'), whatever label
        // follows it
        if k == "super_expression" {
            if let Some(t) = kids(n).into_iter().find(|c| c.kind_str() == "user_type") {
                if let Some(p) = path_of(t, src) {
                    return Some(p);
                }
            }
        }
        if let Some(p) = kotlin_labeled(n, src, "super") {
            return Some(p);
        }
        return Some(vec!["super".into()]);
    }
    if k == "variable_name" {
        // PHP `$this`, and `$x` kept with its `$`: a variable, which only a
        // local of that name can type (never a function or class named `x`)
        let t = text(n, src);
        return Some(vec![if t == "$this" || t == "this" { "self".into() } else { t }]);
    }
    // Scala `opt[URI]`, Rust `parse::<T>`: the function, its type arguments
    // aside
    if k == "generic_function" {
        return path_of(n.by_field("function")?, src);
    }
    // C++ `s.get_all<User>()`, `make<T>()`: the name, its template arguments
    // aside (`cpp_path_targs` keeps the first)
    if matches!(k, "template_method" | "template_function") {
        return path_of(n.by_field("name")?, src);
    }
    if k == "instance_variable" {
        // Ruby `@repo`: a field of the object
        return Some(vec!["self".into(), text(n, src).trim_start_matches('@').to_string()]);
    }
    if k == "relative_scope" {
        // PHP `self::`, `static::`, `parent::`
        let t = text(n, src);
        return Some(vec![if t == "parent" { "super".into() } else { "self".into() }]);
    }
    // C++ `a.operator+(b)`, `r->~Repo()`: the member named as its definition
    // is (`generic::declarator_name`: the text written)
    if matches!(k, "operator_name" | "destructor_name")
        && crate::parse::current() == Some(crate::lang::Lang::Cpp)
    {
        return Some(vec![text(n, src)]);
    }
    if NAME_KINDS.contains(&k) {
        let t = text(n, src);
        if crate::parse::current() == Some(crate::lang::Lang::Rust) && t.starts_with("r#") {
            // A raw identifier's spelling is not part of its name.
            return Some(vec![t[2..].to_string()]);
        }
        // PHP `new static()`, `static::make()`: the class around
        if t == "static" && crate::parse::current() == Some(crate::lang::Lang::Php) {
            return Some(vec!["self".into()]);
        }
        return match receiver_word(&t) {
            Some(word) => Some(vec![word.into()]),
            // (`$` is a sigil in PHP and Ruby, and Swift's `$0` / `$wrapped`
            // name `0` / `wrapped`: JS / TS `$ZodType`, `$scope` are names
            // like any other)
            None if matches!(
                crate::parse::current(),
                Some(crate::lang::Lang::Php | crate::lang::Lang::Ruby | crate::lang::Lang::Swift)
            ) =>
            {
                Some(vec![t.trim_start_matches('$').to_string()])
            }
            None => Some(vec![t]),
        };
    }
    // `x!`, `x!!`: the value itself
    if k == "postfix_expression" {
        let mut cursor = n.walk();
        if n.children(&mut cursor).any(|c| c.kind_str() == "bang" || c.kind_str() == "!!") {
            let p = path_of(n.by_field("target").or_else(|| kids(n).into_iter().next())?, src);
            // (Swift `o!` of an `Optional<Repo>`: what it holds)
            if crate::parse::current() == Some(crate::lang::Lang::Swift) {
                return p.map(|mut p| {
                    if p.last().is_some_and(|s| s != OPENED) {
                        p.push(OPENED.into());
                    }
                    p
                });
            }
            return p;
        }
    }
    // `xs[0]`: an element of `xs`
    if matches!(
        k,
        "subscript_expression"
            | "index_expression"
            | "element_access_expression"
            | "indexing_expression"
            | "subscript"
            | "element_reference"
            | "array_access"
    ) {
        let object = ["object", "operand", "value", "expression", "array"]
            .iter()
            .find_map(|f| n.by_field(f))
            .or_else(|| kids(n).into_iter().next())?;
        // Go `NewStack[int]()`, `Box[Item].Get`: an instantiation, the
        // generic thing itself
        if k == "index_expression" && go_instantiation(n, object, src) {
            return path_of(object, src);
        }
        // C `items[i]`, `p[i]`: an element of an array of T, or what a
        // pointer to T points at, is a T (no operator to overload)
        if k == "subscript_expression" && crate::parse::current() == Some(crate::lang::Lang::C) {
            return path_of(object, src);
        }
        // Python `xs[1:]`: a slice is a collection of the same kind
        if k == "subscript"
            && n.by_field("subscript").is_some_and(|s| s.kind_str() == "slice")
            && crate::parse::current() == Some(crate::lang::Lang::Python)
        {
            return path_of(object, src);
        }
        let mut p = path_of(object, src).filter(|p| p[0] != UNKNOWN)?;
        // JS / TS `r["find"]`: the member of that name, if the value has one
        // (else what an index signature gives: the resolver tries both)
        if k == "subscript_expression"
            && matches!(
                crate::parse::current(),
                Some(
                    crate::lang::Lang::JavaScript
                        | crate::lang::Lang::TypeScript
                        | crate::lang::Lang::Tsx
                )
            )
        {
            let key = n.by_field("index").filter(|i| i.kind_str() == "string").and_then(|i| {
                let parts = kids(i);
                match parts.as_slice() {
                    [one] if one.kind_str() == "string_fragment" => Some(text(*one, src)),
                    _ => None,
                }
            });
            if let Some(key) = key.filter(|k| {
                k.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$')
                    && k.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$')
            }) {
                p.push(keyed_member(&key));
                return Some(p);
            }
        }
        // Go and C# record the innermost array element type, so a second
        // index (`grid[i][j]`, a slice followed by an index) adds no marker.
        let repeated = p.last().is_some_and(|s| s == ELEMENT)
            && ((k == "index_expression"
                && crate::parse::current() == Some(crate::lang::Lang::Go))
                || (k == "element_access_expression"
                    && crate::parse::current() == Some(crate::lang::Lang::CSharp)));
        if !repeated {
            p.push(ELEMENT.into());
        }
        return Some(p);
    }
    // Go `xs[1:]`, `a[1:2:3]`: a slice keeps what it slices (of an array,
    // or a pointer to one, a slice of its elements: the walk does not tell
    // the two apart)
    if k == "slice_expression" && crate::parse::current() == Some(crate::lang::Lang::Go) {
        return path_of(n.by_field("operand")?, src);
    }
    // Go `Point{1, 2}.Norm()`, `(&Point{}).Scale()`: a value of the type
    // written, as a construction is
    if k == "composite_literal" && crate::parse::current() == Some(crate::lang::Lang::Go) {
        let (_, mut p) = callee(n, src)?;
        p.push("()".into());
        return Some(p);
    }
    // Rust `(Holder { inner: A }).inner.go()`: the literal is a value of the
    // type it constructs, including when parentheses put a field after it.
    if k == "struct_expression" && crate::parse::current() == Some(crate::lang::Lang::Rust) {
        let (_, mut p) = callee(n, src)?;
        p.push(UNKNOWN.into());
        return Some(p);
    }
    // `[x.owner for x in xs]`: a collection of what each element gives
    if matches!(k, "list_comprehension" | "set_comprehension" | "generator_expression") {
        let clause = kids(n).into_iter().find(|c| c.kind_str() == "for_in_clause")?;
        let var = bound_name(clause.by_field("left")?, src)?;
        let of = path_of(clause.by_field("right")?, src)?;
        let each = path_of(n.by_field("body")?, src)?;
        return mapped(&of, &var, each);
    }
    // Java `new Object() { … }.hi()`: the anonymous class, by where it is
    // made
    if k == "object_creation_expression"
        && crate::parse::current() == Some(crate::lang::Lang::Java)
        && kids(n).iter().any(|c| c.kind_str() == "class_body")
    {
        return Some(vec![format!("[new@{}]", n.start_byte())]);
    }
    if crate::parse::current() == Some(crate::lang::Lang::Swift) {
        // Swift `r.self`, `Repo.self`: the value or type itself
        if k == "navigation_expression"
            && n.by_field("suffix")
                .and_then(|s| s.by_field("suffix"))
                .is_some_and(|s| text(s, src) == "self")
        {
            return path_of(n.by_field("target")?, src);
        }
        // `type(of: r)`: r's type, which the walk does not tell from r
        if let Some(of) = swift_type_of(n, src) {
            return path_of(of, src);
        }
        // `t.init()`: a value of the type t is, as `T()` is
        if let Some(p) = swift_init_call(n, src) {
            return Some(p);
        }
        // Swift `xs[0]`, `d["a"]`: a call whose arguments are in brackets
        // is a subscript, an element of what it is written on
        if k == "call_expression" && swift_subscript(n, src) {
            let object = swift_call_target(kids(n).into_iter().next()?);
            let mut p = path_of(object, src).filter(|p| p[0] != UNKNOWN)?;
            p.push(ELEMENT.into());
            return Some(p);
        }
        // `[Repo()]`: a collection of its first element; `[Repo]()`: an
        // empty one of the type written
        if k == "array_literal" {
            let mut p = path_of(n.by_field("element")?, src).filter(|p| p[0] != UNKNOWN)?;
            p.push(MANY.into());
            return Some(p);
        }
        if k == "call_expression" {
            if let Some(t) = kids(n).into_iter().next().filter(|c| c.kind_str() == "array_literal")
            {
                let mut p = path_of(t.by_field("element")?, src).filter(|p| p[0] != UNKNOWN)?;
                p.push(UNKNOWN.into());
                p.push(MANY.into());
                return Some(p);
            }
        }
    }
    if is_call_kind(k) || matches!(k, "new_expression" | "object_creation_expression") {
        // the callee is read once: a chain of calls is as deep as it is long
        let called = callee(n, src);
        // C++ `dynamic_cast<Derived*>(b)->Run()`: the named cast yields the
        // type its template argument names; it is not a call of `dynamic_cast`.
        if k == "call_expression"
            && crate::parse::current() == Some(crate::lang::Lang::Cpp)
            && called.as_ref().is_some_and(|(_, p)| {
                p.len() == 1
                    && matches!(
                        p[0].as_str(),
                        "dynamic_cast" | "static_cast" | "reinterpret_cast" | "const_cast"
                    )
            })
        {
            let mut p = cpp_path_targs(n, src);
            if !p.is_empty() {
                p.push(UNKNOWN.into());
                return Some(p);
            }
        }
        // `xs.map { it.owner }`: a collection of what the lambda gives
        if let Some(p) = called.as_ref().and_then(|(_, p)| mapped_call(n, src, p)) {
            return Some(p);
        }
        // `f().m`: the result of a call, marked `()` after the callee (before
        // the member shapes: Java / Ruby / PHP calls carry `object` and `name`
        // fields)
        return match called {
            Some((_, mut p)) if p.last().is_some_and(|s| s != UNKNOWN) => {
                p.push(UNKNOWN.into());
                Some(p)
            }
            _ => Some(vec![UNKNOWN.into()]),
        };
    }
    // Rust `<Type as Trait>::member`: preserve both sides of the qualified
    // path. `as` cannot be an ordinary path segment, so the resolver can
    // distinguish this from `Type::member` without losing the chosen trait.
    if k == "bracketed_type" && crate::parse::current() == Some(crate::lang::Lang::Rust) {
        return kids(n)
            .into_iter()
            .find(|c| c.kind_str() == "qualified_type")
            .and_then(|c| path_of(c, src));
    }
    if k == "qualified_type" && crate::parse::current() == Some(crate::lang::Lang::Rust) {
        let mut p = path_of(n.by_field("type")?, src)?;
        p.push("as".into());
        p.extend(path_of(n.by_field("alias")?, src)?);
        return Some(p);
    }
    for (obj, member) in MEMBER_FIELDS {
        if let (Some(o), Some(m)) = (n.by_field(obj), n.by_field(member)) {
            // Rust `self::f`: `f` of the module the path is written in
            if k == "scoped_identifier" && o.kind_str() == "self" {
                return member_path(m, src);
            }
            let mut p = path_of(o, src).unwrap_or_else(|| vec![UNKNOWN.into()]);
            if k == "field_expression"
                && m.kind_str() == "qualified_identifier"
                && crate::parse::current() == Some(crate::lang::Lang::Cpp)
            {
                p.push(CPP_QUALIFIED_MEMBER.into());
            }
            p.extend(member_path(m, src)?);
            if k == "scoped_identifier"
                && crate::parse::current() == Some(crate::lang::Lang::Rust)
                && text(n, src).starts_with("::")
            {
                p.insert(0, "::".into());
            }
            return Some(p);
        }
    }
    // a cast used where it is written (`((Foo) x).m()`, `(x as Foo).m()`, Go
    // `x.(*Foo).m()`): a value of the type it names
    if is_cast(n) {
        let mut p = value_type(n, src).filter(|p| !p.is_empty())?;
        // Java `(Alpha & Beta) o`: the members of each (JLS 4.9), the
        // others after the first as `[&Beta]`
        if n.kind_str() == "cast_expression"
            && crate::parse::current() == Some(crate::lang::Lang::Java)
        {
            let mut cursor = n.walk();
            let types: Vec<Node> = n.children_by_field_name("type", &mut cursor).collect();
            for t in types.iter().skip(1) {
                if let Some(q) = first_type(*t, src).filter(|q| !q.is_empty()) {
                    p.push(intersected(&q.join(".")));
                }
            }
        }
        p.push(UNKNOWN.into());
        // (C# `((Parsed<Opts>)r).Value.Colors`: the type arguments the cast
        // writes, for the members its parameters type)
        if crate::parse::current() == Some(crate::lang::Lang::CSharp) {
            let ty = match n.kind_str() {
                "cast_expression" => n.by_field("type"),
                "as_expression" => n.by_field("right"),
                _ => None,
            };
            let args = ty.map(|t| targs_of(t, src)).unwrap_or_default();
            if !args.is_empty() && args.iter().all(|a| !a.is_empty()) {
                p.push(cast_targs(&args));
            }
        }
        return Some(p);
    }
    match k {
        // C# `a?.b`: `b` of `a` (the member is a `member_binding_expression`,
        // and what follows it hangs off that)
        "conditional_access_expression" => {
            let ks = kids(n);
            let mut p = path_of(*ks.first()?, src)?;
            let rest = path_of(*ks.get(1)?, src)?;
            if rest.first().is_some_and(|s| s == BOUND) {
                p.extend(rest.into_iter().skip(1));
                Some(p)
            } else {
                None
            }
        }
        // C# `a ?? b` and `c ? a : b`: the operands supply the value's type.
        "binary_expression"
            if crate::parse::current() == Some(crate::lang::Lang::CSharp)
                && n.by_field("operator").is_some_and(|op| text(op, src) == "??") =>
        {
            either(path_of(n.by_field("left")?, src), n.by_field("right"), src)
        }
        "conditional_expression" if crate::parse::current() == Some(crate::lang::Lang::CSharp) => {
            match path_of(n.by_field("consequence")?, src) {
                Some(first) => either(Some(first), n.by_field("alternative"), src),
                None => path_of(n.by_field("alternative")?, src),
            }
        }
        // C# `p with { … }`: a copy of `p`
        "with_expression" => path_of(kids(n).into_iter().find(|c| !is_comment(c))?, src),
        // `s?[0]`: an element of `s`
        "element_binding_expression" => Some(vec![BOUND.to_string(), ELEMENT.to_string()]),
        "member_binding_expression" => {
            let mut p = vec![BOUND.to_string()];
            p.extend(path_of(n.by_field("name")?, src)?);
            Some(p)
        }
        // Swift `(x as! Foo)`: a tuple of one value is the value
        "tuple_expression" if kids(n).len() == 1 => {
            let only = kids(n)[0];
            path_of(only.by_field("value").unwrap_or(only), src)
        }
        // Kotlin / Swift: `a.b` with no fields, or Swift `target`/`suffix`
        "navigation_expression" => {
            let ks = kids(n);
            let mut p = ks
                .first()
                .and_then(|f| path_of(*f, src).or_else(|| kotlin_literal(*f, src)))
                .unwrap_or_else(|| vec![UNKNOWN.into()]);
            let suffix = ks.iter().find(|c| c.kind_str() == "navigation_suffix")?;
            let name = kids(*suffix).into_iter().last()?;
            p.extend(member_path(name, src)?);
            Some(p)
        }
        "navigation_suffix" => kids(n).into_iter().last().and_then(|c| path_of(c, src)),
        // `a.b.C` written as one node: Kotlin `identifier`, Java/C# qualified
        // names, PHP `qualified_name` / `namespace_name`, Scala `stable_identifier`
        "user_type"
        | "namespace_name"
        | "stable_identifier"
        | "dotted_name"
        | "nested_identifier"
        | "nested_type_identifier"
        | "named_type"
        | "class_constant_access_expression" => {
            let mut p = Vec::new();
            for c in kids(n) {
                if matches!(c.kind_str(), "type_arguments" | "type_projection") {
                    continue;
                }
                p.extend(path_of(c, src)?);
            }
            // Swift `Foo.Type`, `Foo.Protocol`: the metatype of `Foo`
            if k == "user_type"
                && p.len() > 1
                && p.last().is_some_and(|s| s == "Type" || s == "Protocol")
                && crate::parse::current() == Some(crate::lang::Lang::Swift)
            {
                p.pop();
            }
            (!p.is_empty()).then_some(p)
        }
        "alias_qualified_name" => {
            let alias = n.by_field("alias")?;
            let name = n.by_field("name")?;
            let mut p = Vec::new();
            if crate::parse::current() == Some(crate::lang::Lang::CSharp) {
                let alias = text(alias, src);
                // `S::T` is not `S.T`: the qualifier is looked up only as an
                // alias. `global::T` starts at the global namespace.
                p.push(if alias == "global" { "\\".to_string() } else { format!("::{alias}") });
            } else {
                p.extend(path_of(alias, src)?);
            }
            p.extend(path_of(name, src)?);
            Some(p)
        }
        "qualified_name" => {
            // PHP: prefix namespace_name + name; C# has qualifier/name fields
            let mut p = Vec::new();
            // (PHP `\Name`: the global namespace, written `\`)
            if crate::parse::current() == Some(crate::lang::Lang::Php)
                && text(n, src).trim_start().starts_with('\\')
            {
                p.push("\\".to_string());
            }
            for c in kids(n) {
                p.extend(path_of(c, src)?);
            }
            (p.len() > usize::from(p.first().is_some_and(|h| h == "\\"))).then_some(p)
        }
        "generic_type" | "generic_name" | "parameterized_type" | "template_type" => n
            .by_field("name")
            .or_else(|| n.by_field("type"))
            .or_else(|| kids(n).into_iter().next())
            .and_then(|c| path_of(c, src)),
        "attribute" if n.by_field("object").is_none() => {
            n.by_field("name").and_then(|c| path_of(c, src))
        }
        "pointer_type"
        | "reference_type"
        | "nullable_type"
        | "optional_type"
        | "type"
        | "type_annotation"
        | "parenthesized_expression"
        | "non_null_expression"
        | "reference_expression"
        | "unary_expression" => kids(n).into_iter().find_map(|c| path_of(c, src)),
        "postfix_unary_expression"
            if crate::parse::current() == Some(crate::lang::Lang::CSharp) =>
        {
            kids(n).into_iter().find_map(|c| path_of(c, src))
        }
        // Kotlin `a ?: b`: what a holds once it is not null (`?: return`
        // ends the branch); `if`, `when` and `try` used as a value: the
        // value every branch agrees on
        "elvis_expression" if crate::parse::current() == Some(crate::lang::Lang::Kotlin) => {
            let ks = kids(n);
            let left = ks.first().and_then(|c| path_of(*c, src)).filter(|p| p[0] != UNKNOWN);
            left.or_else(|| {
                let right = *ks.last()?;
                (right.kind_str() != "jump_expression").then(|| path_of(right, src)).flatten()
            })
        }
        "if_expression" | "when_expression" | "try_expression"
            if crate::parse::current() == Some(crate::lang::Lang::Kotlin) =>
        {
            kotlin_branch_values(n, src)
        }
        // Java `(c ? a : b).m()`: the branches' type, read from the first
        // (`null` takes the other's; JLS 15.25)
        "ternary_expression" if crate::parse::current() == Some(crate::lang::Lang::Java) => {
            let a = n.by_field("consequence")?;
            let b = n.by_field("alternative")?;
            if a.kind_str() == "null_literal" {
                path_of(b, src)
            } else {
                path_of(a, src)
            }
        }
        // Swift `c ? a : b`, `if c { a } else { b }` as a value: the first
        // branch's (the branches have one type)
        "ternary_expression" if crate::parse::current() == Some(crate::lang::Lang::Swift) => {
            path_of(n.by_field("if_true")?, src)
        }
        "if_statement" if crate::parse::current() == Some(crate::lang::Lang::Swift) => {
            let first = kids(n).into_iter().find(|c| c.kind_str() == "statements")?;
            path_of(*kids(first).last()?, src)
        }
        // Python `a or b`: a when it is true, else b; `a if c else b`: one of
        // the two (6.11, 6.13). The value is of the type they share
        // (`[lub]`), an operand nothing types left out by the resolver.
        "boolean_operator"
            if crate::parse::current() == Some(crate::lang::Lang::Python)
                && n.by_field("operator").is_some_and(|op| text(op, src) == "or") =>
        {
            lub_path([n.by_field("left"), n.by_field("right")], src)
        }
        "conditional_expression" if crate::parse::current() == Some(crate::lang::Lang::Python) => {
            let ks: Vec<Node> = kids(n).into_iter().filter(|c| !is_comment(c)).collect();
            lub_path([ks.first().copied(), ks.last().copied()], src)
        }
        // Python `await load()`: an `async def`'s annotation is the result
        // already (the coroutine is no wrapper the source writes)
        "await" if crate::parse::current() == Some(crate::lang::Lang::Python) => {
            kids(n).into_iter().find(|c| !is_comment(c)).and_then(|c| path_of(c, src))
        }
        // `await x`, Rust `x?`: what the wrapper holds
        "await_expression" | "try_expression" => {
            let mut p = kids(n).into_iter().find(|c| !is_comment(c)).and_then(|c| {
                path_of(c, src).or_else(|| {
                    (crate::parse::current() == Some(crate::lang::Lang::CSharp)
                        && c.kind_str() == "integer_literal")
                        .then(|| vec!["int".into()])
                })
            })?;
            if p.last().is_some_and(|s| s != OPENED) {
                p.push(OPENED.into());
            }
            Some(p)
        }
        // Java `a.b.C` written as names with no fields
        "scoped_type_identifier"
        | "scoped_identifier"
        | "qualified_identifier"
        | "nested_namespace_specifier" => {
            let mut p = Vec::new();
            // C++ `::Helper()`: the global namespace, written `::`
            if ((n.kind_str() == "qualified_identifier" && n.by_field("scope").is_none())
                || (n.kind_str() == "scoped_identifier"
                    && crate::parse::current() == Some(crate::lang::Lang::Rust)))
                && text(n, src).trim_start().starts_with("::")
            {
                p.push("::".to_string());
            }
            for c in kids(n) {
                if matches!(c.kind_str(), "type_arguments" | "annotation" | "marker_annotation") {
                    continue;
                }
                p.extend(path_of(c, src)?);
            }
            (!p.is_empty()).then_some(p)
        }
        _ => None,
    }
}

pub fn is_call_kind(k: &str) -> bool {
    // (Go `Map[int](x)`: what the grammar reads as a conversion to a generic
    // type is most often a call of a generic function; a conversion of a
    // type is read as one where the name resolves to a type)
    if k == "type_conversion_expression" {
        return true;
    }
    (k.contains("call") || k.contains("invocation"))
        && !k.contains("signature")
        && !k.contains("suffix")
        && !k.contains("macro")
        && k != "call_signature"
        && k != "constructor_invocation"
        // (Kotlin `::handle`: a function named, not called)
        && k != "callable_reference"
        // (Java `super(…)` / `this(…)`: a construction, read where it is)
        && k != "explicit_constructor_invocation"
}

/// The callee of a call node, and whether it constructs (`new`).
pub fn callee(n: Node, src: &[u8]) -> Option<(RefKind, Vec<String>)> {
    let k = n.kind_str();
    // C++ `a.operator+(b)`: the grammar reads `a` as the function and the
    // rest, `.operator+`, as an error; the member is the operator function
    if k == "call_expression" && crate::parse::current() == Some(crate::lang::Lang::Cpp) {
        let error = kids(n).into_iter().find(|c| {
            c.kind_str() == "ERROR" && {
                let t = text(*c, src);
                t.starts_with('.') || t.starts_with("->")
            }
        });
        if let Some(op) =
            error.and_then(|e| kids(e).into_iter().find(|c| c.kind_str() == "operator_name"))
        {
            let mut p = path_of(n.by_field("function")?, src).filter(|p| p[0] != UNKNOWN)?;
            p.push(text(op, src));
            return Some((RefKind::Call, p));
        }
    }
    // Swift `g[0]`, `super[i]`, `Reg[0]`: the subscript of what it is
    // written on
    if k == "call_expression"
        && crate::parse::current() == Some(crate::lang::Lang::Swift)
        && swift_subscript(n, src)
    {
        let object = swift_call_target(kids(n).into_iter().next()?);
        let mut p = path_of(object, src).filter(|p| p[0] != UNKNOWN)?;
        p.push("subscript".into());
        return Some((RefKind::Call, p));
    }
    if matches!(
        k,
        "new_expression"
            | "object_creation_expression"
            | "instance_expression"
            | "struct_expression"
            | "composite_literal"
            | "implicit_object_creation_expression"
            // (Swift `Res<Cred>(value: 1)`: a construction written with its
            // type arguments)
            | "constructor_expression"
            // (C++ `Pool{}`, C `(item){ 0 }`)
            | "compound_literal_expression"
    ) {
        // Scala `new Outer.Inner(…)`, `new scopt.OptionParser[Config](…)`:
        // the type named through what holds it
        let stable = kids(n).into_iter().find_map(|c| match c.kind_str() {
            "stable_type_identifier" => Some(c),
            "generic_type" => {
                c.by_field("type").filter(|t| t.kind_str() == "stable_type_identifier")
            }
            _ => None,
        });
        if let Some(st) = stable {
            return Some((RefKind::New, stable_path(st, src)));
        }
        // Java `outer.new Inner()`: the member class of the type of `outer`
        // (JLS 15.9.1)
        if k == "object_creation_expression"
            && crate::parse::current() == Some(crate::lang::Lang::Java)
        {
            let ty = n.by_field("type");
            let outer = n.child(0).filter(|c| c.is_named() && ty.is_none_or(|t| t.id() != c.id()));
            if let (Some(outer), Some(ty)) = (outer, ty) {
                let mut p = path_of(outer, src)?;
                p.extend(first_type(ty, src)?);
                return Some((RefKind::New, p));
            }
        }
        let t = n
            .by_field("constructor")
            .or_else(|| n.by_field("constructed_type"))
            .or_else(|| n.by_field("type"))
            .or_else(|| n.by_field("name"))
            .or_else(|| {
                kids(n).into_iter().find(|c| {
                    TYPE_KINDS.contains(&c.kind_str()) || NAME_KINDS.contains(&c.kind_str())
                })
            })?;
        let p = path_of(t, src).or_else(|| {
            // C# parses the type of `new var()` as `implicit_type`. In an
            // object creation it is a type name, and a class named `var` wins.
            (t.kind_str() == "implicit_type"
                && crate::parse::current() == Some(crate::lang::Lang::CSharp))
            .then(|| vec![text(t, src)])
        })?;
        return Some((RefKind::New, p));
    }
    if !is_call_kind(k) {
        return None;
    }
    // Java `method_invocation`, Ruby `call`, PHP member/scoped calls: object
    // and name as fields of the call itself
    if let Some(name) = n.by_field("method").or_else(|| n.by_field("name")) {
        if n.by_field("function").is_none() {
            let recv = n
                .by_field("object")
                .or_else(|| n.by_field("receiver"))
                .or_else(|| n.by_field("scope"));
            let mut p = match recv {
                Some(r) => path_of(r, src).unwrap_or_else(|| vec![UNKNOWN.into()]),
                None => Vec::new(),
            };
            // Java `Outer.super.m()`: the superclass of the class named
            // (JLS 15.12.1)
            if recv.is_some_and(|r| r.kind_str() != "super")
                && crate::parse::current() == Some(crate::lang::Lang::Java)
                && kids(n).iter().any(|c| c.kind_str() == "super")
            {
                p.push("super".into());
            }
            p.extend(path_of(name, src)?);
            return Some((RefKind::Call, p));
        }
    }
    if k == "type_conversion_expression" {
        return Some((RefKind::Call, path_of(n.by_field("type")?, src)?));
    }
    let f = n
        .by_field("function")
        .or_else(|| kids(n).into_iter().find(|c| !c.kind_str().contains("argument")))?;
    if f.kind_str() == "import" {
        return None; // JS `import()`: an import, read by the module
    }
    let f = swift_call_target(f);
    // Swift `Self()`: a construction of the type around
    if text(f, src) == "Self" && crate::parse::current() == Some(crate::lang::Lang::Swift) {
        return Some((RefKind::New, vec!["self".into()]));
    }
    // Rust `(h.run)()` reads and calls the field; unlike `h.run()`, its
    // parenthesized callee is not a method-call expression.
    if crate::parse::current() == Some(crate::lang::Lang::Rust)
        && f.kind_str() == "parenthesized_expression"
        && kids(f).into_iter().any(|c| c.kind_str() == "field_expression")
    {
        return Some((RefKind::Attr, path_of(f, src)?));
    }
    Some((RefKind::Call, path_of(f, src)?))
}

/// tree-sitter-swift parses `n + repo.find()` and `!a.ok()` as a call of
/// the whole operation (`call_expression(additive_expression(n + repo.find),
/// ())`): the call is of the operation's right side, `repo.find`. What a
/// call node's callee really is, through such operations (arithmetic and
/// prefix ones; comparisons, `&&`, `??` and ranges parse as written).
pub fn swift_call_target(mut f: Node) -> Node {
    if crate::parse::current() != Some(crate::lang::Lang::Swift) {
        return f;
    }
    for _ in 0..16 {
        let next = match f.kind_str() {
            "additive_expression" | "multiplicative_expression" => f.by_field("rhs"),
            "prefix_expression" => f.by_field("target"),
            _ => None,
        };
        match next {
            Some(n) => f = n,
            None => break,
        }
    }
    f
}

/// Whether `n`, under the ancestors `anc` (outermost first), is the right
/// side of the operations a Swift call node was misparsed around
/// (`swift_call_target`), and so what that call calls.
pub fn swift_misparsed_callee(n: Node, anc: &[Node]) -> bool {
    if crate::parse::current() != Some(crate::lang::Lang::Swift) {
        return false;
    }
    let up: Vec<Node> = anc.iter().rev().take(17).copied().collect();
    let mut cur = n;
    let mut i = 0;
    while let Some(p) = up.get(i) {
        let side = match p.kind_str() {
            "additive_expression" | "multiplicative_expression" => p.by_field("rhs"),
            "prefix_expression" => p.by_field("target"),
            _ => None,
        };
        if side.is_none_or(|x| x.id() != cur.id()) {
            break;
        }
        cur = *p;
        i += 1;
    }
    i > 0
        && up.get(i).is_some_and(|c| {
            c.kind_str() == "call_expression"
                && kids(*c).into_iter().next().is_some_and(|x| x.id() == cur.id())
        })
}

/// The types a type position names: `Foo`, `pkg.Foo`, the arguments of
/// `List<Foo>` (as `generic_arg`).
/// The dotted names a Python string annotation writes (`"Optional[a.B]"`:
/// `Optional`, `a.B`); nothing of a string that is no type expression.
fn forward_reference_names(s: &str) -> Vec<Vec<String>> {
    if s.len() > 200 || !s.chars().all(|c| c.is_alphanumeric() || c == '_' || " .,[]|".contains(c))
    {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in s.chars().chain(std::iter::once(' ')) {
        if c.is_alphanumeric() || c == '_' || c == '.' {
            cur.push(c);
            continue;
        }
        let name = std::mem::take(&mut cur);
        let parts: Vec<String> = name.split('.').map(str::to_string).collect();
        let ok = !name.is_empty()
            && parts
                .iter()
                .all(|p| p.chars().next().is_some_and(|x| x.is_alphabetic() || x == '_'))
            && name != "None";
        if ok {
            out.push(parts);
        }
    }
    out
}

/// The types a TypeScript type alias's value names. `infer A` in the
/// `extends` of a conditional type declares `A` for that clause and the
/// true branch only; in the false branch and outside, `A` is the outer one
/// (NameResolver's KindInferType).
fn alias_types(t: Node, src: &[u8], hidden: &[String], out: &mut Vec<(Vec<String>, &'static str)>) {
    fn has_conditional(n: Node) -> bool {
        kids(n).into_iter().any(|c| c.kind_str() == "conditional_type" || has_conditional(c))
    }
    let keep = |v: Vec<(Vec<String>, &'static str)>, hide: &[String], out: &mut Vec<_>| {
        out.extend(v.into_iter().filter(|(p, _)| !(p.len() == 1 && hide.contains(&p[0]))));
    };
    if t.kind_str() == "conditional_type" {
        let mut inferred: Vec<String> = hidden.to_vec();
        if let Some(r) = t.by_field("right") {
            let mut stack = vec![r];
            while let Some(x) = stack.pop() {
                if x.kind_str() == "infer_type" {
                    inferred.extend(kids(x).into_iter().next().map(|c| text(c, src)));
                }
                stack.extend(kids(x));
            }
        }
        for (field, hide) in [
            ("left", hidden),
            ("right", inferred.as_slice()),
            ("consequence", inferred.as_slice()),
            ("alternative", hidden),
        ] {
            if let Some(c) = t.by_field(field) {
                if field == "right" || !has_conditional(c) {
                    let mut v = Vec::new();
                    types_in(c, src, "alias", &mut v);
                    keep(v, hide, out);
                } else {
                    alias_types(c, src, hide, out);
                }
            }
        }
    } else if has_conditional(t) {
        for c in kids(t) {
            alias_types(c, src, hidden, out);
        }
    } else {
        let mut v = Vec::new();
        types_in(t, src, "alias", &mut v);
        keep(v, hidden, out);
    }
}

/// A Python subscript that names a generic type in a type position
/// (`types.ParamType[int]`, `t.Dict[str, Item]`): what is subscripted, a
/// name or a dotted one, and the arguments written.
fn python_generic_subscript(n: Node) -> Option<(Node, Vec<Node>)> {
    if n.kind_str() != "subscript" || crate::parse::current() != Some(crate::lang::Lang::Python) {
        return None;
    }
    let value =
        n.by_field("value").filter(|v| matches!(v.kind_str(), "identifier" | "attribute"))?;
    let args = kids(n)
        .into_iter()
        .filter(|c| c.is_named() && c.id() != value.id() && !is_comment(c))
        .collect();
    Some((value, args))
}

fn types_in(
    n: Node,
    src: &[u8],
    context: &'static str,
    out: &mut Vec<(Vec<String>, &'static str)>,
) {
    let mut stack = vec![(n, context)];
    while let Some((node, ctx)) = stack.pop() {
        let k = node.kind_str();
        // TypeScript `infer U`: a name the conditional type declares
        if k == "infer_type" {
            continue;
        }
        // TypeScript `{ [K in keyof Src]: Val }`: K is the mapped type's own
        // name, in its constraint and its value alike
        if k == "index_signature" {
            if let Some(clause) =
                kids(node).into_iter().find(|c| c.kind_str() == "mapped_type_clause")
            {
                let own = clause.by_field("name").map(|x| text(x, src));
                let mut v = Vec::new();
                if let Some(t) = clause.by_field("type") {
                    types_in(t, src, ctx, &mut v);
                }
                for c in kids(node).into_iter().filter(|c| c.id() != clause.id()) {
                    types_in(c, src, ctx, &mut v);
                }
                out.extend(
                    v.into_iter()
                        .filter(|(p, _)| !(p.len() == 1 && own.as_deref() == Some(p[0].as_str()))),
                );
                continue;
            }
        }
        // TypeScript `x is Repo`: the name tested is no type
        if k == "type_predicate" {
            if let Some(t) = node.by_field("type") {
                stack.push((t, ctx));
            }
            continue;
        }
        // TypeScript `import('./m').Repo`: the module's Repo
        if k == "member_expression"
            && matches!(
                crate::parse::current(),
                Some(crate::lang::Lang::TypeScript | crate::lang::Lang::Tsx)
            )
        {
            if let Some(p) = ts_import_type(node, src) {
                out.push((p, ctx));
                continue;
            }
        }
        // Python `x: "Later"`, `-> "list[Item]"`: a forward reference names
        // the types written in the string (PEP 484, 563)
        if k == "string" && crate::parse::current() == Some(crate::lang::Lang::Python) {
            for c in kids(node).into_iter().filter(|c| c.kind_str() == "string_content") {
                out.extend(forward_reference_names(&text(c, src)).into_iter().map(|p| (p, ctx)));
            }
            continue;
        }
        // A Rust trait object has one principal trait; the remaining bounds
        // are auto traits or a lifetime, not alternative value types. The
        // grammar nests `dyn Show + Send + 'static` in `bounded_type` nodes.
        if matches!(k, "dynamic_type" | "bounded_type")
            && crate::parse::current() == Some(crate::lang::Lang::Rust)
        {
            let children = kids(node);
            let principal = if k == "dynamic_type" {
                // (`dyn Fn(&DirEntry) -> bool`: the trait is a function type,
                // whose parameter and result types are written in it)
                node.by_field("trait")
                    .or_else(|| children.into_iter().find(|c| TYPE_KINDS.contains(&c.kind_str())))
            } else {
                children.into_iter().next()
            };
            if let Some(principal) = principal {
                stack.push((principal, ctx));
            }
            continue;
        }
        if matches!(k, "generic_type" | "generic_name" | "parameterized_type" | "template_type")
            || (k == "user_type" && kids(node).iter().any(|c| c.kind_str() == "type_arguments"))
        {
            // (Scala `a.b.C[Int]`: the type is written with its package)
            let stable = node
                .by_field("type")
                .filter(|t| t.kind_str() == "stable_type_identifier")
                .map(|t| stable_path(t, src));
            let written = stable.or_else(|| path_of(node, src));
            // (Python `Literal["a", "b"]`: its arguments are values)
            let literal = written.as_ref().and_then(|p| p.last()).is_some_and(|l| l == "Literal")
                && crate::parse::current() == Some(crate::lang::Lang::Python);
            if let Some(p) = written {
                out.push((p, ctx));
            }
            if literal {
                continue;
            }
            for c in kids(node) {
                if matches!(
                    c.kind_str(),
                    "type_arguments"
                        | "type_parameter"
                        | "template_argument_list"
                        | "type_argument_list"
                ) {
                    stack.extend(kids(c).into_iter().map(|a| (a, "generic_arg")));
                }
            }
            continue;
        }
        // Python `types.ParamType[t.Any]`, `t.List[Item]`: a generic type
        // named through a module parses as a subscript (the grammar's
        // `generic_type` takes one identifier). The type is what is
        // subscripted, and the rest its arguments, as in `ParamType[Any]`.
        if let Some((value, args)) = python_generic_subscript(node) {
            let written = path_of(value, src);
            let literal = written.as_ref().and_then(|p| p.last()).is_some_and(|l| l == "Literal");
            if let Some(p) = written {
                out.push((p, ctx));
            }
            if !literal {
                stack.extend(args.into_iter().map(|a| (a, "generic_arg")));
            }
            continue;
        }
        // Scala `scopt.RenderingMode`: one type, named through its package
        if k == "stable_type_identifier" {
            out.push((stable_path(node, src), ctx));
            continue;
        }
        // C++ `Outer::Inner`, `ns::Type` (one written with arguments,
        // `std::vector<Foo>`, is read through its name below)
        let qualified_type = k == "qualified_identifier"
            && node.by_field("name").is_some_and(|c| c.kind_str() == "type_identifier")
            && node.by_field("scope").is_some_and(|c| {
                matches!(c.kind_str(), "namespace_identifier" | "type_identifier")
            });
        if let Some(p) = c_tag_path(node, src) {
            out.push((p, ctx));
            continue;
        }
        if TYPE_KINDS.contains(&k) || k == "identifier" || qualified_type {
            if let Some(p) = path_of(node, src) {
                out.push((p, ctx));
            }
            continue;
        }
        if k == "attribute" {
            if let Some(p) = path_of(node, src) {
                out.push((p, ctx));
            }
            continue;
        }
        let sub = if matches!(k, "type_arguments" | "type_parameter" | "type_argument_list") {
            "generic_arg"
        } else {
            ctx
        };
        // a parameter of a function type (`(ctx: RefinementCtx) => void`):
        // its type is a type, its name is not
        if matches!(k, "required_parameter" | "optional_parameter" | "rest_parameter") {
            if let Some(t) = node.by_field("type") {
                stack.push((t, "parameter_type"));
            }
            continue;
        }
        stack.extend(kids(node).into_iter().map(|c| (c, sub)));
    }
}

/// The names of a Scala `stable_type_identifier`, in the order written.
fn stable_path(n: Node, src: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![n];
    while let Some(x) = stack.pop() {
        let ks = kids(x);
        if ks.is_empty() {
            out.push(text(x, src));
        }
        stack.extend(ks.into_iter().rev());
    }
    out
}

/// Type references in the signature of a callable or a field: parameters,
/// result, the declared type.
fn signature_types(def: Node, src: &[u8], out: &mut Vec<(Vec<String>, &'static str)>) {
    // (Objective-C: an `@implementation`'s method is wrapped)
    let def = match def.kind_str() {
        "implementation_definition" => {
            kids(def).into_iter().find(|c| c.kind_str() == "method_definition").unwrap_or(def)
        }
        _ => def,
    };
    let mut cursor = def.walk();
    for (i, child) in def.children(&mut cursor).enumerate() {
        let field = def.field_name_for_child(i as u32);
        match field {
            Some("receiver") => {}
            Some("parameters") => param_types(child, src, out),
            // Go `(*Response, Directive, error)`: every result names its type
            Some("result") if child.kind_str() == "parameter_list" => {
                for one in kids(child) {
                    types_in(one, src, "return_type", out);
                }
            }
            Some("return_type") | Some("result") | Some("returns") => {
                types_in(child, src, "return_type", out)
            }
            // Java / C / C++ method and function: `type` is the result
            Some("type")
                if !def.kind_str().contains("field") && !def.kind_str().contains("property") =>
            {
                types_in(child, src, "return_type", out)
            }
            // C / C++: the parameters sit inside the declarator chain
            Some("declarator") => {
                let mut stack = vec![child];
                while let Some(d) = stack.pop() {
                    if let Some(ps) = params_field(d) {
                        param_types(ps, src, out);
                        break;
                    }
                    stack.extend(kids(d));
                }
            }
            // Objective-C `- (Item *)find:(Key *)k`: the first `method_type`
            // is the result (`instancetype`: the receiver's own class), each
            // `method_parameter`'s a parameter's type
            None if crate::parse::current() == Some(crate::lang::Lang::ObjC)
                && matches!(child.kind_str(), "method_type" | "method_parameter") =>
            {
                if child.kind_str() == "method_parameter" {
                    for ty in kids(child).into_iter().filter(|c| c.kind_str() == "method_type") {
                        types_in(ty, src, "parameter_type", out);
                    }
                } else if i == 1
                    || def.child(i as u32 - 1).is_some_and(|p| matches!(p.kind_str(), "-" | "+"))
                {
                    if text(child, src).trim_matches(|c| c == '(' || c == ')').trim()
                        == "instancetype"
                    {
                        out.push((vec!["self".into()], "return_type"));
                    } else {
                        types_in(child, src, "return_type", out);
                    }
                }
            }
            _ => match child.kind_str() {
                "function_value_parameters"
                | "parameter_list"
                | "formal_parameters"
                | "parameter" => param_types(child, src, out),
                // Kotlin: the result type is a bare child of the function
                // (and Swift's, a subscript's too)
                "user_type" | "nullable_type"
                    if matches!(
                        def.kind_str(),
                        "function_declaration" | "subscript_declaration"
                    ) =>
                {
                    types_in(child, src, "return_type", out)
                }
                _ => {}
            },
        }
    }
}

fn param_types(params: Node, src: &[u8], out: &mut Vec<(Vec<String>, &'static str)>) {
    let mut stack = vec![params];
    while let Some(n) = stack.pop() {
        let mut cursor = n.walk();
        for (i, child) in n.children(&mut cursor).enumerate() {
            if !child.is_named() {
                continue;
            }
            let field = n.field_name_for_child(i as u32);
            if field.is_some_and(|f| VALUE_FIELDS.contains(&f) || f == "pattern") {
                continue;
            }
            if field == Some("type")
                || matches!(
                    child.kind_str(),
                    "type_annotation" | "user_type" | "nullable_type" | "named_type"
                )
            {
                types_in(child, src, "parameter_type", out);
            } else if !NAME_KINDS.contains(&child.kind_str()) {
                stack.push(child);
            }
        }
    }
}

/// The decorators, annotations and attributes on a definition. For C# the
/// argument count accompanies an attribute with a constructor call.
fn decorators(def: Node, src: &[u8], out: &mut Vec<(Vec<String>, Option<u8>, Option<u8>)>) {
    let mut found: Vec<Node> = Vec::new();
    // Python: the decorated_definition around it
    if let Some(p) = def.parent() {
        if p.kind_str() == "decorated_definition" {
            found.extend(kids(p).into_iter().filter(|c| c.kind_str() == "decorator"));
        }
    }
    // TS / JS: decorators stacked before it
    let mut prev = if found.is_empty() { def.prev_named_sibling() } else { None };
    while let Some(p) = prev {
        if p.kind_str() != "decorator" {
            break;
        }
        found.push(p);
        prev = p.prev_named_sibling();
    }
    // Java / Kotlin modifiers, C# attribute lists, PHP attributes
    for c in kids(def) {
        if matches!(c.kind_str(), "modifiers" | "attribute_list" | "decorator") {
            let mut stack = vec![c];
            while let Some(n) = stack.pop() {
                if DECORATOR_KINDS.contains(&n.kind_str()) && n.kind_str() != "attribute_item" {
                    found.push(n);
                } else {
                    stack.extend(kids(n));
                }
            }
        }
    }
    // A C# parameter's attribute belongs to the callable it declares.
    if crate::parse::current() == Some(crate::lang::Lang::CSharp) {
        if let Some(params) = params_field(def) {
            let mut stack = vec![params];
            while let Some(n) = stack.pop() {
                if n.kind_str() == "attribute" {
                    found.push(n);
                } else {
                    stack.extend(kids(n));
                }
            }
        }
    }
    for d in found {
        // (Kotlin `@get:Tag`: the use-site target is no name)
        let target = d.by_field("name").or_else(|| {
            kids(d)
                .into_iter()
                .find(|c| c.kind_str() != "arguments" && c.kind_str() != "use_site_target")
        });
        let Some(mut t) = target else { continue };
        // Kotlin `@Deprecated("old")`: the annotation's type, before its arguments
        if t.kind_str() == "constructor_invocation" {
            if let Some(ty) = kids(t).into_iter().next() {
                t = ty;
            }
        }
        // (JS / TS `@color("red")`: the factory is called, with these arguments)
        let mut called = None;
        if is_call_kind(t.kind_str()) {
            if matches!(
                crate::parse::current(),
                Some(
                    crate::lang::Lang::JavaScript
                        | crate::lang::Lang::TypeScript
                        | crate::lang::Lang::Tsx
                )
            ) {
                called = arg_count(t).or(Some(0));
            }
            if let Some(f) = t.by_field("function").or_else(|| kids(t).into_iter().next()) {
                t = f;
            }
        }
        if let Some(p) = path_of(t, src) {
            if !p.iter().any(|s| s == UNKNOWN) {
                let arity = p.last().and_then(|name| written_arity(t, name, src));
                out.push((p, arg_count(d).or(called), arity));
            }
        }
    }
}

fn is_callable(kind: crate::facts::DefKind) -> bool {
    kind.is_callable()
}

/// The name a declarator or pattern binds: `x`, `*x`, `&x`, `$x`, `mut x`.
pub fn bound_name(n: Node, src: &[u8]) -> Option<String> {
    let mut cur = n;
    for _ in 0..6 {
        match cur.kind_str() {
            "identifier"
            | "simple_identifier"
            | "field_identifier"
            | "property_identifier"
            | "shorthand_property_identifier_pattern"
            | "bound_identifier"
            | "name" => {
                return Some(text(cur, src));
            }
            "variable_name" => return Some(text(cur, src).trim_start_matches('$').to_string()),
            "instance_variable" => return Some(text(cur, src).trim_start_matches('@').to_string()),
            _ => {}
        }
        cur = cur
            .by_field("declarator")
            .or_else(|| cur.by_field("name"))
            .or_else(|| cur.by_field("pattern"))
            .or_else(|| {
                kids(cur).into_iter().find(|c| {
                    matches!(
                        c.kind_str(),
                        "identifier"
                            | "simple_identifier"
                            | "variable_name"
                            | "bound_identifier"
                            | "name"
                            | "field_identifier"
                    ) || c.kind_str().ends_with("declarator")
                        || c.kind_str().ends_with("pattern")
                })
            })?;
    }
    None
}

/// Generic types that hold the value they are about: the field's type is
/// what they wrap (`Box<dyn Transport>`, `Optional<Foo>`, `Arc<Mutex<Pool>>`).
const WRAPPERS: &[&str] = &[
    "Box",
    "Arc",
    "Rc",
    "Weak",
    "Option",
    "Cell",
    "RefCell",
    "Mutex",
    "RwLock",
    "Pin",
    "Cow",
    "Optional",
    "Lazy",
    "Provider",
    "Supplier",
    "AtomicReference",
    "Ref",
    "Mono",
    "Future",
    "Promise",
    "Readonly",
    "Partial",
    "Required",
    "unique_ptr",
    "shared_ptr",
    "weak_ptr",
    "optional",
    "CompletableFuture",
    "ListenableFuture",
    "Deferred",
];

/// Wrappers that hold their value closed: what is called on one is the
/// wrapper's own method until it is opened (`unwrap()`, `get()`, `await`,
/// `?`, `.Result`). The others (`Box`, `Arc`, `Rc`, `Readonly`) answer
/// for what they hold.
const SEALED: &[&str] = &[
    "Option",
    "Optional",
    "optional",
    "Mutex",
    "RwLock",
    "RefCell",
    "Cell",
    "Weak",
    "weak_ptr",
    "AtomicReference",
    "Provider",
    "Supplier",
    "Mono",
    "Future",
    "Promise",
    "CompletableFuture",
    "ListenableFuture",
    "Deferred",
    "Result",
    "Task",
    "ValueTask",
];

/// A wrapper only in one language's library, where a project of another is
/// free to define a type of that name (retrofit's `Result<T>`): Rust
/// `Result`, C# `Task` / `ValueTask`.
fn language_wrapper(name: &str, n: Node) -> bool {
    match name {
        "Result" => n.language().name() == Some("rust"),
        "Task" | "ValueTask" => n.language().name() == Some("c_sharp"),
        // Python's typing: `Annotated[T, …]` is T with notes, `Final[T]` and
        // `ClassVar[T]` say how the name is bound, `NotRequired[T]` and
        // `ReadOnly[T]` how a key is; `Union[T, None]` is `Optional[T]`
        "Annotated" | "Final" | "ClassVar" | "NotRequired" | "ReadOnly" => {
            n.language().name() == Some("python")
        }
        "Union" => n.language().name() == Some("python") && python_union_of_one(n),
        _ => false,
    }
}

/// Whether the Python `Union[…]` a type position writes has one member
/// besides `None`: the legacy spelling of `Optional[T]`.
fn python_union_of_one(n: Node) -> bool {
    let mut stack = vec![(n, 0)];
    while let Some((x, depth)) = stack.pop() {
        let args: Option<Vec<Node>> = if x.kind_str() == "generic_type" {
            kids(x)
                .into_iter()
                .find(|c| c.kind_str() == "type_parameter")
                .map(|a| kids(a).into_iter().filter(|c| c.is_named()).collect())
        } else {
            python_generic_subscript(x).map(|(_, args)| args)
        };
        if let Some(args) = args {
            let none = |a: &Node| {
                let a = if a.kind_str() == "type" { kids(*a).into_iter().next() } else { Some(*a) };
                a.is_some_and(|a| a.kind_str() == "none")
            };
            return args.iter().filter(|a| !none(a)).count() == 1;
        }
        if depth < 2 && x.kind_str() == "type" {
            stack.extend(kids(x).into_iter().map(|c| (c, depth + 1)));
        }
    }
    false
}

/// Wrappers of Rust's standard library: elsewhere the name is a type like
/// any other (a Java project's own `Box<T>`).
const RUST_WRAPPERS: &[&str] = &["Box", "Arc", "Rc", "Cell", "RefCell", "Pin", "Cow"];

/// Whether `name` is in one of the wrapper tables, whatever the language.
pub fn wrapper_name(name: &str) -> bool {
    WRAPPERS.contains(&name)
        || SEALED.contains(&name)
        || matches!(name, "Result" | "Task" | "ValueTask")
}

fn is_wrapper(name: &str, n: Node) -> bool {
    // (the project's own `Optional<T>`, `Future<T>`, in a file that sees it)
    if crate::parse::shadowed(name) {
        return false;
    }
    if RUST_WRAPPERS.contains(&name) {
        return n.language().name() == Some("rust");
    }
    WRAPPERS.contains(&name) || language_wrapper(name, n)
}

/// Whether the type a position writes is a wrapper's (`Option<Foo>`,
/// `Promise<Foo>`), not a tuple or a union with one in it.
fn wrapper_named(t: Node, src: &[u8]) -> bool {
    // (Python `-> t.Optional[Foo]`: the wrapper named through its module)
    let inner = if t.kind_str() == "type" { kids(t).into_iter().next().unwrap_or(t) } else { t };
    let written = match python_generic_subscript(inner) {
        Some((value, _)) => path_of(value, src),
        None => path_of(t, src),
    };
    written.and_then(|p| p.last().cloned()).is_some_and(|name| is_wrapper(&name, t))
}

/// Whether a type position is a wrapper that holds its value closed, or one
/// around such a wrapper (`Arc<Mutex<Pool>>`), around a type it names.
/// The types of a Python union a parameter is written with, `None` left out:
/// `A | B | None`, `Union[A, B]`, `Optional[A]`, a forward reference
/// `"Timeout"` as its name. Empty when the type is no union (or not Python).
fn union_alts(param: Node, src: &[u8]) -> Vec<Vec<String>> {
    if matches!(
        crate::parse::current(),
        Some(crate::lang::Lang::TypeScript | crate::lang::Lang::Tsx)
    ) {
        return ts_union_alts(param, src);
    }
    if param.language().name() != Some("python") {
        return Vec::new();
    }
    let Some(t) = param.by_field("type") else { return Vec::new() };
    let t = if t.kind_str() == "type" { kids(t).into_iter().next().unwrap_or(t) } else { t };
    let mut members = Vec::new();
    let mut stack = vec![t];
    let mut union = false;
    while let Some(n) = stack.pop() {
        match n.kind_str() {
            "binary_operator" if n.by_field("operator").is_some_and(|o| o.kind_str() == "|") => {
                union = true;
                stack.extend([n.by_field("right"), n.by_field("left")].into_iter().flatten());
            }
            "subscript"
                if n.by_field("value").is_some_and(|v| {
                    matches!(
                        path_of(v, src).as_ref().and_then(|p| p.last()).map(String::as_str),
                        Some("Union" | "Optional")
                    )
                }) =>
            {
                union = true;
                let mut args: Vec<Node> =
                    kids(n).into_iter().skip(1).filter(|c| c.is_named()).collect();
                args.reverse();
                stack.extend(args);
            }
            // (`Union[A, B]` with the name imported: the grammar's own
            // generic type, its arguments in a `type_parameter`)
            "generic_type"
                if kids(n).first().is_some_and(|v| {
                    v.kind_str() == "identifier"
                        && matches!(text(*v, src).as_str(), "Union" | "Optional")
                }) =>
            {
                union = true;
                let mut args: Vec<Node> = kids(n)
                    .into_iter()
                    .filter(|c| c.kind_str() == "type_parameter")
                    .flat_map(kids)
                    .filter(|c| c.is_named())
                    .collect();
                args.reverse();
                stack.extend(args);
            }
            "type" => stack.extend(kids(n)),
            "none" => {}
            "string" => {
                let name = text(n, src).trim_matches(|c| c == '"' || c == '\'').to_string();
                if !name.is_empty()
                    && name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.')
                {
                    members.push(name.split('.').map(String::from).collect());
                }
            }
            "identifier" | "attribute" => {
                if let Some(p) = path_of(n, src) {
                    members.push(p);
                }
            }
            _ => {}
        }
    }
    if union {
        members
    } else {
        Vec::new()
    }
}

/// The named types of a TypeScript union or intersection a parameter is
/// written with (`x: Repo | Other`, `p: Named & Aged`), `null`, `undefined`
/// and literal types left out. Empty when the type is neither.
fn ts_union_alts(param: Node, src: &[u8]) -> Vec<Vec<String>> {
    let Some(t) = param.by_field("type") else { return Vec::new() };
    let t = if t.kind_str() == "type_annotation" {
        kids(t).into_iter().find(|c| c.is_named()).unwrap_or(t)
    } else {
        t
    };
    if !matches!(t.kind_str(), "union_type" | "intersection_type") {
        return Vec::new();
    }
    let mut members = Vec::new();
    let mut stack = vec![t];
    while let Some(n) = stack.pop() {
        match n.kind_str() {
            "union_type" | "intersection_type" | "parenthesized_type" => {
                let mut c = kids(n).into_iter().filter(|c| c.is_named()).collect::<Vec<_>>();
                c.reverse();
                stack.extend(c);
            }
            "type_identifier" | "nested_type_identifier" | "generic_type" => {
                if let Some(p) = first_type(n, src) {
                    members.push(p);
                }
            }
            _ => {}
        }
    }
    members
}

fn sealed_type(t: Node, src: &[u8]) -> bool {
    // the type written is itself the wrapper (a tuple of one is not)
    if !wrapper_named(t, src) {
        return false;
    }
    let mut v = Vec::new();
    types_in(t, src, "", &mut v);
    let last = |p: &Vec<String>| p.last().cloned().unwrap_or_default();
    if v.len() < 2 {
        return false;
    }
    // (Python's `Optional[X]` is X or None, no wrapper of it)
    let python = t.language().name() == Some("python");
    let sealed = |name: &str| {
        SEALED.contains(&name) && is_wrapper(name, t) && !(python && name == "Optional")
    };
    v[..v.len() - 1].iter().any(|(p, _)| sealed(&last(p)))
}

/// The first type a type position names, through wrappers.
fn first_type(n: Node, src: &[u8]) -> Option<Vec<String>> {
    if matches!(n.kind_str(), "implicit_type" | "placeholder_type_specifier")
        || (n.child_count() == 0 && text(n, src) == "var")
    {
        return None; // `var`, `auto`: the type is the value's
    }
    // Swift `A & B`: A, then B where A lacks what is asked (`[&B]`)
    let composed = if n.kind_str() == "protocol_composition_type" {
        Some(n)
    } else if matches!(n.kind_str(), "type_annotation" | "parameter") {
        kids(n).into_iter().find(|c| c.kind_str() == "protocol_composition_type")
    } else {
        None
    };
    if let Some(c) = composed {
        let parts: Vec<Vec<String>> = kids(c)
            .into_iter()
            .filter(|x| x.is_named())
            .filter_map(|x| first_type(x, src))
            .collect();
        if let Some((head, more)) = parts.split_first() {
            let mut p = head.clone();
            for m in more {
                p.push(intersected(&m.join(".")));
            }
            return Some(p);
        }
    }
    let mut v = Vec::new();
    types_in(n, src, "", &mut v);
    // types_in yields the outer type, then its arguments (in reverse order)
    let mut it = v.into_iter().map(|(p, _)| p);
    let first = it.next()?;
    let wrapper = first.last().is_some_and(|l| is_wrapper(l, n));
    if wrapper {
        // what it holds is its first type argument (`Option<Space<M>>` holds
        // a `Space`, not the `M` written deepest)
        // (only where that argument is written with arguments of its own:
        // any other is the last the walk gives, as before)
        let held = first_type_argument(n).filter(|a| first_type_argument(*a).is_some());
        if let Some(inner) = held.and_then(|a| first_type(a, src)) {
            return Some(inner);
        }
        let rest: Vec<Vec<String>> = it.collect();
        if let Some(inner) = rest.into_iter().last() {
            return Some(inner);
        }
    }
    Some(first)
}

/// The first type argument written in `n`, of the outermost type that has any.
fn first_type_argument(n: Node) -> Option<Node> {
    let mut level = vec![n];
    for _ in 0..6 {
        let mut next = Vec::new();
        for x in level {
            if matches!(
                x.kind_str(),
                "type_arguments" | "type_argument_list" | "template_argument_list"
            ) {
                return kids(x).into_iter().find(|c| c.kind_str() != "lifetime" && !is_comment(c));
            }
            next.extend(kids(x));
        }
        level = next;
    }
    None
}

/// What a value constructs: `Foo()`, `new Foo()`, `Foo::new()`, `Foo{}`,
/// `&Foo{}`, `Foo.new`. The path is the callee's; the resolver keeps it only
/// when it names a type.
/// A cast: what the value is, written at the site.
fn is_cast(n: Node) -> bool {
    matches!(
        n.kind_str(),
        "cast_expression" | "as_expression" | "type_assertion" | "type_assertion_expression"
    )
}

fn value_type(v: Node, src: &[u8]) -> Option<Vec<String>> {
    if crate::parse::current() == Some(crate::lang::Lang::Lua) {
        return crate::lang::lua::value_type(v, src);
    }
    // Swift `t.init()`: a value of the type t is
    if crate::parse::current() == Some(crate::lang::Lang::Swift)
        && v.kind_str() == "call_expression"
        && swift_init_call(v, src).is_some()
    {
        return swift_init_call(v, src);
    }
    // Swift `xs[0]`, `[Repo()]`, `[Repo]()`, `c ? a : b`: `path_of`'s reading
    if crate::parse::current() == Some(crate::lang::Lang::Swift)
        && (matches!(v.kind_str(), "array_literal" | "ternary_expression" | "if_statement")
            || (v.kind_str() == "navigation_expression"
                && v.by_field("suffix")
                    .and_then(|s| s.by_field("suffix"))
                    .is_some_and(|s| text(s, src) == "self"))
            || swift_type_of(v, src).is_some()
            || (v.kind_str() == "call_expression"
                && (swift_subscript(v, src)
                    || v.child(0).is_some_and(|c| c.kind_str() == "array_literal"))))
    {
        return path_of(v, src).filter(|p| p[0] != UNKNOWN);
    }
    match v.kind_str() {
        // C# `Make()!`: the null-forgiving operator changes no type
        "postfix_unary_expression"
            if crate::parse::current() == Some(crate::lang::Lang::CSharp)
                && v.child(v.child_count().saturating_sub(1))
                    .is_some_and(|c| c.kind_str() == "!") =>
        {
            value_type(kids(v).into_iter().find(|c| !is_comment(c))?, src)
        }
        // C# `var (x, y) = this;`: the object itself
        "this" | "this_expression"
            if crate::parse::current() == Some(crate::lang::Lang::CSharp) =>
        {
            Some(vec!["self".into()])
        }
        // C# `new Repo[n]`: a collection whose elements are Repo.
        "array_creation_expression"
            if crate::parse::current() == Some(crate::lang::Lang::CSharp) =>
        {
            let mut p = first_type(v.by_field("type")?, src)?;
            p.push(MANY.into());
            Some(p)
        }
        // C# `new[] { new Repo() }`: the initializer supplies the element type.
        "implicit_array_creation_expression"
            if crate::parse::current() == Some(crate::lang::Lang::CSharp) =>
        {
            let init = kids(v).into_iter().find(|c| c.kind_str() == "initializer_expression")?;
            let mut p = kids(init).into_iter().find_map(|c| value_type(c, src))?;
            p.push(MANY.into());
            Some(p)
        }
        // a cast says what the value is: C# / Java `(Foo)x`, C# `x as Foo`
        // (`right`), TS `x as Foo` and Kotlin `x as Foo` / `as?` (the type
        // child), TS `<Foo>x`
        "cast_expression" => v.by_field("type").and_then(|t| first_type(t, src)),
        "as_expression" => v
            .by_field("right")
            .or_else(|| {
                kids(v).into_iter().rev().find(|c| {
                    matches!(
                        c.kind_str(),
                        "type_identifier" | "user_type" | "generic_type" | "nullable_type"
                    ) || c.kind_str().ends_with("_type")
                })
            })
            .and_then(|t| first_type(t, src)),
        // Go `x.(*Foo)`
        "type_assertion_expression" => v.by_field("type").and_then(|t| first_type(t, src)),
        "type_assertion" => kids(v)
            .into_iter()
            .find(|c| c.kind_str() == "type_arguments")
            .and_then(|t| kids(t).into_iter().next())
            .and_then(|t| first_type(t, src)),
        // Go `xs[1:3]`: what it slices
        "slice_expression" if crate::parse::current() == Some(crate::lang::Lang::Go) => {
            path_of(v, src).filter(|p| p[0] != UNKNOWN)
        }
        // Go `<-ch`: an element of the channel
        "unary_expression" if go_received(v, src).is_some() => {
            let mut p = path_of(go_received(v, src)?, src).filter(|p| p[0] != UNKNOWN)?;
            p.push(ELEMENT.into());
            Some(p)
        }
        // Go `make([]*T, n)`, `make(chan *T)`: a collection of T; `append(s,
        // x)` is s, grown
        "call_expression"
            if crate::parse::current() == Some(crate::lang::Lang::Go)
                && v.by_field("function")
                    .is_some_and(|f| matches!(text(f, src).as_str(), "make" | "append")) =>
        {
            let args = v.by_field("arguments")?;
            let first = kids(args).into_iter().find(|c| !is_comment(c))?;
            if text(v.by_field("function")?, src) == "append" {
                return path_of(first, src).filter(|p| p[0] != UNKNOWN);
            }
            let mut p = elem_type(first, src)?;
            p.push(MANY.into());
            Some(p)
        }
        // Go `new(T)`: a T (a pointer to one, which the walk does not tell apart)
        "call_expression"
            if crate::parse::current() == Some(crate::lang::Lang::Go)
                && v.by_field("function").is_some_and(|f| text(f, src) == "new") =>
        {
            let args = v.by_field("arguments")?;
            let t = kids(args).into_iter().find(|c| !is_comment(c))?;
            first_type(t, src).or_else(|| path_of(t, src))
        }
        // A Rust block's value is its final expression, not one of its
        // statements: `let r = { let t = Repo::new(); t };` gives r t's type.
        "block" if crate::parse::current() == Some(crate::lang::Lang::Rust) => {
            kids(v).into_iter().last().and_then(|tail| value_type(tail, src))
        }
        // C++ `auto *p = &r`: the address holds what its operand holds. As
        // with the other pointer paths, the resolver follows it to the object.
        "pointer_expression"
            if crate::parse::current() == Some(crate::lang::Lang::Cpp)
                && v.by_field("operator").is_some_and(|op| text(op, src) == "&") =>
        {
            let value = v.by_field("argument")?;
            value_type(value, src).or_else(|| path_of(value, src))
        }
        "parenthesized_expression" | "reference_expression" | "unary_expression" => {
            kids(v).into_iter().find_map(|c| {
                value_type(c, src).or_else(|| {
                    // (Go `&xs[i]`: the element's address)
                    (c.kind_str() == "index_expression"
                        && crate::parse::current() == Some(crate::lang::Lang::Go))
                    .then(|| path_of(c, src))
                    .flatten()
                })
            })
        }
        "await" if crate::parse::current() == Some(crate::lang::Lang::Python) => {
            kids(v).into_iter().find_map(|c| value_type(c, src))
        }
        // `let x = load()?`, `val u = await find()`: what the wrapper holds
        "await_expression" | "try_expression" => {
            let mut p = kids(v).into_iter().find_map(|c| {
                value_type(c, src).or_else(|| {
                    (crate::parse::current() == Some(crate::lang::Lang::CSharp)
                        && c.kind_str() == "integer_literal")
                        .then(|| vec!["int".into()])
                })
            })?;
            p.push(OPENED.into());
            Some(p)
        }
        // a chain (`builder(x).tag(y)`) is kept: the resolver follows what
        // each call returns; one that starts at something unnameable is not
        // (a mapping of a collection, `xs.map { it.owner }`, is the
        // collection of what each gives)
        _ => {
            // Kotlin `r ?: return 0`, `if` / `when` / `try` as a value
            if crate::parse::current() == Some(crate::lang::Lang::Kotlin)
                && matches!(
                    v.kind_str(),
                    "elvis_expression" | "if_expression" | "when_expression" | "try_expression"
                )
            {
                return path_of(v, src).filter(|p| p.first().is_some_and(|s| s != UNKNOWN));
            }
            if crate::parse::current() == Some(crate::lang::Lang::CSharp)
                && (matches!(
                    v.kind_str(),
                    "conditional_expression" | "conditional_access_expression"
                ) || (v.kind_str() == "binary_expression"
                    && v.by_field("operator").is_some_and(|op| text(op, src) == "??")))
            {
                return path_of(v, src).filter(|p| p.first().is_some_and(|s| s != UNKNOWN));
            }
            if matches!(
                v.kind_str(),
                "list_comprehension" | "set_comprehension" | "generator_expression"
            ) {
                return path_of(v, src).filter(|p| p.first().is_some_and(|s| s != UNKNOWN));
            }
            // Python `cache or Cache()`, `a if c else b`: one of the two
            if crate::parse::current() == Some(crate::lang::Lang::Python)
                && matches!(v.kind_str(), "boolean_operator" | "conditional_expression")
            {
                return path_of(v, src).filter(|p| p.first().is_some_and(|s| s != UNKNOWN));
            }
            // (a member read with no call is what the member holds: `req :=
            // dl.Request`)
            let read = || {
                matches!(
                    v.kind_str(),
                    "selector_expression"
                        | "member_expression"
                        | "field_expression"
                        | "navigation_expression"
                        | "member_access_expression"
                        | "field_access"
                        | "attribute"
                )
                .then(|| path_of(v, src))
                .flatten()
                .filter(|p| p.len() >= 2 && !p.iter().any(|s| s == "()" || s.starts_with('[')))
            };
            // (`const request = first`: what the name holds)
            if matches!(v.kind_str(), "identifier" | "simple_identifier") {
                return path_of(v, src)
                    .filter(|p| p.len() == 1 && p[0] != "self" && p[0] != "super");
            }
            let Some(called) = callee(v, src).map(|(_, p)| p) else {
                return read().filter(|p| p.first().is_some_and(|s| s != UNKNOWN));
            };
            let mapped =
                if is_call_kind(v.kind_str()) { mapped_call(v, src, &called) } else { None };
            Some(mapped.unwrap_or(called)).filter(|p| p.first().is_some_and(|s| s != UNKNOWN))
        }
    }
}

/// C, C++: the functions a node puts in slots of a struct. An initializer
/// of a variable (`static funcs byName = { .close = netClose, netRead }`:
/// by name, or by position among its elements) or an assignment to a member
/// (`c->f.read = netRead`). Only a bare name is a function put there; the
/// resolver keeps it when it names one.
/// What takes each slot fact: the holder, the field or position, the value.
type SlotSink<'a> = dyn FnMut(Vec<String>, Option<String>, Option<u32>, Node) + 'a;

fn slot_facts(n: Node, src: &[u8]) -> Vec<crate::facts::SlotFact> {
    let mut out = Vec::new();
    let mut fact = |holder: Vec<String>, field: Option<String>, position: Option<u32>, v: Node| {
        out.push(crate::facts::SlotFact {
            holder,
            field,
            position,
            value: text(v, src),
            line: line(v),
            from_def: None,
            byte: v.start_byte(),
        });
    };
    // what an initializer list puts in the slots of `holder`: by position, by
    // a designator (`.ops.read = f` is the slot `read` of the member `ops`),
    // and an inner list for an array's element (`{ { f }, { g } }`)
    fn list(l: Node, holder: &[String], src: &[u8], depth: usize, fact: &mut SlotSink) {
        for (i, item) in kids(l).into_iter().filter(|c| !is_comment(c)).enumerate() {
            match item.kind_str() {
                "identifier" => fact(holder.to_vec(), None, u32::try_from(i).ok(), item),
                "initializer_pair" => {
                    let designators: Vec<Node> = kids(item)
                        .into_iter()
                        .filter(|c| c.kind_str() == "field_designator")
                        .collect();
                    let value = item.by_field("value").filter(|v| v.kind_str() == "identifier");
                    let names: Vec<String> = designators
                        .iter()
                        .filter_map(|d| kids(*d).into_iter().next().map(|f| text(f, src)))
                        .collect();
                    let whole = names.len() == designators.len()
                        && kids(item).into_iter().all(|c| {
                            !matches!(
                                c.kind_str(),
                                "subscript_designator" | "subscript_range_designator"
                            )
                        });
                    if let (Some((field, through)), Some(v), true) =
                        (names.split_last(), value, whole)
                    {
                        let mut h = holder.to_vec();
                        h.extend(through.iter().cloned());
                        fact(h, Some(field.clone()), None, v);
                    }
                }
                // (an element of an array of structs: its slots are the
                // element type's, which the array is declared with)
                "initializer_list" if depth == 0 => list(item, holder, src, depth + 1, fact),
                _ => {}
            }
        }
    }
    match n.kind_str() {
        "init_declarator" => {
            let Some(l) = n.by_field("value").filter(|v| v.kind_str() == "initializer_list") else {
                return out;
            };
            let Some(name) = n.by_field("declarator").and_then(|d| bound_name(d, src)) else {
                return out;
            };
            list(l, &[name], src, 0, &mut fact);
        }
        // `(struct ops){ .read = f }`: the slots of the type written
        "compound_literal_expression" => {
            let ty = n.by_field("type").and_then(|t| {
                let t = if t.kind_str() == "type_descriptor" { t.by_field("type")? } else { t };
                match t.kind_str() {
                    "struct_specifier" | "union_specifier" => c_tag_path(t, src)
                        .or_else(|| t.by_field("name").map(|nm| vec![text(nm, src)])),
                    "type_identifier" => Some(vec![text(t, src)]),
                    _ => None,
                }
            });
            if let (Some(ty), Some(l)) =
                (ty, n.by_field("value").filter(|v| v.kind_str() == "initializer_list"))
            {
                list(l, &ty, src, 1, &mut fact);
            }
        }
        "assignment_expression" => {
            let left = n.by_field("left").filter(|l| l.kind_str() == "field_expression");
            let right = n.by_field("right").filter(|r| r.kind_str() == "identifier");
            let op = n.by_field("operator").map(|o| text(o, src));
            if let (Some(l), Some(r), Some("=")) = (left, right, op.as_deref()) {
                if let Some(mut path) = path_of(l, src) {
                    if path.len() >= 2 {
                        let field = path.pop();
                        fact(path, field, None, r);
                    }
                }
            }
        }
        _ => {}
    }
    out
}

/// The name a C++ deduction guide is for (`Wrapper(T&&, bool) ->
/// Wrapper<T, true>;`): a declaration with no type before its declarator, a
/// trailing result, and the result's template the declarator's own name.
fn deduction_guide(n: Node, src: &[u8]) -> Option<String> {
    if n.kind_str() != "declaration" || n.by_field("type").is_some() {
        return None;
    }
    let decl = n.by_field("declarator").filter(|d| d.kind_str() == "function_declarator")?;
    let name = text(decl.by_field("declarator").filter(|d| d.kind_str() == "identifier")?, src);
    let trailing = kids(decl).into_iter().find(|c| c.kind_str() == "trailing_return_type")?;
    let mut t = kids(trailing).into_iter().find(|c| c.kind_str() == "type_descriptor")?;
    t = t.by_field("type")?;
    let of = if t.kind_str() == "template_type" { t.by_field("name")? } else { t };
    (text(of, src) == name).then_some(name)
}

/// The arguments a type writes for its template, as written: `Response`,
/// `true` of `AsyncWrapper<Response, true>` (through a `type_descriptor`).
fn template_args(t: Node, src: &[u8]) -> Vec<String> {
    let mut t = t;
    for _ in 0..3 {
        match t.kind_str() {
            "type_descriptor" => match t.by_field("type") {
                Some(x) => t = x,
                None => return Vec::new(),
            },
            "qualified_identifier" => match t.by_field("name") {
                Some(x) => t = x,
                None => return Vec::new(),
            },
            _ => break,
        }
    }
    if t.kind_str() != "template_type" {
        return Vec::new();
    }
    t.by_field("arguments")
        .map(|a| kids(a).into_iter().filter(|c| !is_comment(c)).map(|c| text(c, src)).collect())
        .unwrap_or_default()
}

/// C++ `T(x);` directly in a block: a declaration of `x` with a parenthesized
/// declarator ([stmt.ambig]), which the grammar reads as a conversion call.
/// Only a name the file defines as a type is a declaration's type; an ordinary
/// `f(x)` call keeps its expression meaning. Returns the type and name nodes.
pub(crate) fn cpp_parenthesized_declaration<'t>(
    statement: Node<'t>,
    src: &[u8],
    defs: &[crate::facts::Def],
) -> Option<(Node<'t>, Node<'t>)> {
    if crate::parse::current() != Some(crate::lang::Lang::Cpp)
        || statement.kind_str() != "expression_statement"
        || statement.parent().is_none_or(|p| p.kind_str() != "compound_statement")
    {
        return None;
    }
    let children = kids(statement);
    let [call] = children.as_slice() else { return None };
    if call.kind_str() != "call_expression" {
        return None;
    }
    let ty = call.by_field("function").filter(|f| f.kind_str() == "identifier")?;
    if !defs.iter().any(|d| {
        d.name == text(ty, src)
            && (d.kind.is_class_like() || d.kind == crate::facts::DefKind::TypeAlias)
    }) {
        return None;
    }
    let args = call.by_field("arguments")?;
    let names = kids(args).into_iter().filter(|a| !is_comment(a)).collect::<Vec<_>>();
    let [name] = names.as_slice() else { return None };
    (name.kind_str() == "identifier").then_some((ty, *name))
}

/// A C++ variable the grammar took for a function's declaration: its name,
/// its type's path, the names passed and the calls passed.
/// A misread variable: its name, its type, the bare names and calls passed
/// to it, the qualified names passed beside a `this` (`std::thread
/// t(Env::Entry, this);`), and whether a `this` was passed.
type Misread<'t> = (String, Vec<String>, Vec<Node<'t>>, Vec<Node<'t>>, Vec<Node<'t>>, bool);

/// C++ `Pool pool(context);` where every "parameter type" is a name the
/// function has as a local or parameter, or `Random rnd(seed());` with a
/// call where a type would be: a variable constructed from them, which the
/// grammar reads as the declaration of a function.
/// Python `type Alias = Inner` (3.12) and `Alias: TypeAlias = Inner`: the
/// class named on the right, which the alias is (PEP 695, PEP 613), never
/// the `TypeAlias` annotation.
fn python_aliased(node: Node, src: &[u8]) -> Option<Vec<String>> {
    if crate::parse::current() != Some(crate::lang::Lang::Python) {
        return None;
    }
    let right = node.by_field("right")?;
    let right = if right.kind_str() == "type" { kids(right).into_iter().next()? } else { right };
    matches!(right.kind_str(), "identifier" | "attribute").then(|| path_of(right, src)).flatten()
}

/// Go, Rust: a field or variable whose written type is a pointer, a
/// reference or a container (`*Inner`, `&mut Inner`, `[]Inner`,
/// `map[string]Inner`, a channel, a function, an interface): what is reached
/// through it is not stored in it.
fn written_indirect(node: Node) -> bool {
    let lang = crate::parse::current();
    if !matches!(lang, Some(crate::lang::Lang::Go | crate::lang::Lang::Rust)) {
        return false;
    }
    let Some(t) = node.by_field("type") else { return false };
    match lang {
        Some(crate::lang::Lang::Go) => matches!(
            t.kind_str(),
            "pointer_type"
                | "slice_type"
                | "map_type"
                | "channel_type"
                | "function_type"
                | "interface_type"
        ),
        _ => matches!(t.kind_str(), "reference_type" | "pointer_type"),
    }
}

fn misread_variable<'t>(
    n: Node<'t>,
    src: &[u8],
    anc: &[Node],
    locals: &[Local],
    function: &dyn Fn(&str) -> bool,
) -> Option<Misread<'t>> {
    if n.kind_str() != "declaration" || anc.last()?.kind_str() != "compound_statement" {
        return None;
    }
    let decl = n.by_field("declarator").filter(|d| d.kind_str() == "function_declarator")?;
    let name = decl.by_field("declarator").filter(|d| d.kind_str() == "identifier")?;
    let params = params_field(decl)?;
    let mut args = Vec::new();
    // `Random rnd(test::RandomSeed());`: a call where a parameter's type
    // would be written, which only a variable's arguments have
    let mut calls = Vec::new();
    // `std::thread t(PosixEnv::Entry, this);`: `this` is no type, so what it
    // is passed with are arguments, a qualified name among them
    let mut this_arg = false;
    let mut qualified = Vec::new();
    for p in kids(params).into_iter().filter(|c| !is_comment(c)) {
        if p.kind_str() != "parameter_declaration" {
            return None;
        }
        let ty = p.by_field("type");
        if p.named_child_count() == 1 {
            match ty {
                Some(t) if t.kind_str() == "type_identifier" && text(t, src) == "this" => {
                    this_arg = true;
                    continue;
                }
                Some(t) if t.kind_str() == "qualified_identifier" => {
                    qualified.push(t);
                    continue;
                }
                _ => {}
            }
        }
        match p.by_field("declarator") {
            Some(d)
                if d.kind_str() == "abstract_function_declarator"
                    && d.by_field("declarator").is_none()
                    && params_field(d).is_some_and(|ps| kids(ps).is_empty()) =>
            {
                calls.push(p.by_field("type")?);
                continue;
            }
            // a bare name and nothing else: no declarator, no qualifier
            Some(_) => return None,
            None => {}
        }
        let ty = p.by_field("type").filter(|t| t.kind_str() == "type_identifier")?;
        if p.named_child_count() != 1 {
            return None;
        }
        args.push(ty);
    }
    if !this_arg && !qualified.is_empty() {
        return None; // `Pool pool(std::string);` declares a function
    }
    if args.is_empty() && calls.is_empty() && !this_arg {
        return None; // `Pool pool();` declares a function
    }
    let func = anc
        .iter()
        .rev()
        .find(|a| matches!(a.kind_str(), "function_definition" | "lambda_expression"))?;
    let (lo, at) = (func.start_byte(), n.start_byte());
    let params_of = func
        .by_field("declarator")
        .and_then(|d| {
            let mut cur = d;
            for _ in 0..4 {
                if let Some(p) = params_field(cur) {
                    return Some(p);
                }
                cur = cur.by_field("declarator")?;
            }
            None
        })
        .map(|ps| {
            kids(ps)
                .into_iter()
                .filter_map(|p| p.by_field("declarator").and_then(|d| bound_name(d, src)))
                .collect::<Vec<String>>()
        })
        .unwrap_or_default();
    // (`std::thread t(worker);`: a function of the file, and no type of its
    // name, is no parameter's type either, [dcl.ambig.res])
    let known = |a: &Node| {
        let t = text(*a, src);
        params_of.contains(&t)
            || locals.iter().any(|l| l.name == t && lo <= l.byte && l.byte < at)
            || function(&t)
    };
    if !this_arg && !args.iter().all(known) {
        return None;
    }
    // (as a declared local's type is written: `first_type`)
    let ty = first_type(n.by_field("type")?, src)?;
    Some((text(name, src), ty, args, calls, qualified, this_arg))
}

/// A construction whose type is written on the declaration and not at the
/// call: C# `Box b = new(1, 2)` (a local, a field, a property), C++ `Buf b(3)`
/// and `Buf b{3}`. The type's path and how many arguments are passed.
fn declared_construction<'t>(
    n: Node<'t>,
    src: &[u8],
    anc: &[Node<'t>],
    lang: Option<crate::lang::Lang>,
) -> Option<(Vec<String>, Option<u8>, Option<Node<'t>>)> {
    let count =
        |list: Node| u8::try_from(kids(list).iter().filter(|c| !is_comment(c)).count()).ok();
    match n.kind_str() {
        "implicit_object_creation_expression" => {
            let decl = anc.iter().rev().take(3).find(|a| {
                matches!(a.kind_str(), "variable_declaration" | "property_declaration")
            })?;
            let path = path_of(decl.by_field("type")?, src)?;
            let list = kids(n).into_iter().find(|c| c.kind_str() == "argument_list");
            Some((path, list.and_then(count), None))
        }
        "init_declarator" if lang == Some(crate::lang::Lang::Cpp) => {
            let value = n.by_field("value")?;
            if !matches!(value.kind_str(), "argument_list" | "initializer_list") {
                return None;
            }
            // the object itself, not a pointer or a reference to one
            if n.by_field("declarator")?.kind_str() != "identifier" {
                return None;
            }
            let decl = anc.last().filter(|a| a.kind_str() == "declaration")?;
            let path = path_of(decl.by_field("type")?, src)?;
            Some((path, count(value), Some(value)))
        }
        _ => None,
    }
}

/// The path every branch of a Kotlin `if`, `when` or `try` used as a value
/// gives (its last expression; a branch that jumps gives none), when they
/// agree.
fn kotlin_branch_values(n: Node, src: &[u8]) -> Option<Vec<String>> {
    let branches: Vec<Node> = match n.kind_str() {
        "if_expression" => {
            let bodies: Vec<Node> =
                kids(n).into_iter().filter(|c| c.kind_str() == "control_structure_body").collect();
            // (no `else`: no value)
            if bodies.len() < 2 {
                return None;
            }
            bodies
        }
        "when_expression" => kids(n)
            .into_iter()
            .filter(|c| c.kind_str() == "when_entry")
            .filter_map(|e| kids(e).into_iter().find(|c| c.kind_str() == "control_structure_body"))
            .collect(),
        "try_expression" => kids(n)
            .into_iter()
            .filter(|c| matches!(c.kind_str(), "statements" | "catch_block"))
            .collect(),
        _ => return None,
    };
    let mut paths: Vec<Vec<String>> = Vec::new();
    for b in branches {
        let Some(v) = kotlin_branch_last(b) else { continue };
        if v.kind_str() == "jump_expression" {
            continue;
        }
        let p = path_of(v, src)?;
        if p[0] == UNKNOWN {
            return None;
        }
        if !paths.contains(&p) {
            paths.push(p);
        }
    }
    match paths.len() {
        0 => None,
        1 => paths.pop(),
        // the branches' common supertype (`[lub]`, each branch, `[/lub]`)
        _ if paths.len() <= 8 => {
            let mut out = vec![LUB.to_string()];
            for (i, p) in paths.into_iter().enumerate() {
                if i > 0 {
                    out.push(LUB_OR.into());
                }
                out.extend(p);
            }
            out.push(LUB_END.into());
            Some(out)
        }
        _ => None,
    }
}

/// The path of a value that is one of two expressions: the one path they
/// both have, the path of the only one that has any, else a `[lub]` of the two.
fn lub_path(branches: [Option<Node>; 2], src: &[u8]) -> Option<Vec<String>> {
    let mut paths: Vec<Vec<String>> = Vec::new();
    for b in branches.into_iter().flatten() {
        if let Some(p) = path_of(b, src).filter(|p| p.first().is_some_and(|h| h != UNKNOWN)) {
            if !paths.contains(&p) {
                paths.push(p);
            }
        }
    }
    let second = paths.pop()?;
    let Some(first) = paths.pop() else { return Some(second) };
    let mut out = vec![LUB.to_string()];
    out.extend(first);
    out.push(LUB_OR.into());
    out.extend(second);
    out.push(LUB_END.into());
    Some(out)
}

/// A Kotlin value whose branches give different types: the path of their
/// least upper bound is `[lub]`, each branch's path with `[|]` between
/// them, and `[/lub]` (the resolver's `lub_of`).
pub const LUB: &str = "[lub]";
pub const LUB_OR: &str = "[|]";
pub const LUB_END: &str = "[/lub]";

/// The branches of a `[lub]` path and what follows it.
pub fn lub_parts(path: &[String]) -> Option<(Vec<Vec<String>>, &[String])> {
    if path.first().is_none_or(|h| h != LUB) {
        return None;
    }
    let mut depth = 0usize;
    let mut branches = vec![Vec::new()];
    for (i, s) in path.iter().enumerate().skip(1) {
        match s.as_str() {
            LUB => depth += 1,
            LUB_END if depth == 0 => return Some((branches, &path[i + 1..])),
            LUB_END => depth -= 1,
            LUB_OR if depth == 0 => {
                branches.push(Vec::new());
                continue;
            }
            _ => {}
        }
        branches.last_mut()?.push(s.clone());
    }
    None
}

/// The last expression of a Kotlin branch.
fn kotlin_branch_last(b: Node) -> Option<Node> {
    let mut v = b;
    loop {
        match v.kind_str() {
            "catch_block" => v = kids(v).into_iter().find(|c| c.kind_str() == "statements")?,
            "control_structure_body" | "statements" => {
                v = kids(v).into_iter().rfind(|c| !is_comment(c))?;
            }
            _ => return Some(v),
        }
    }
}

/// Kotlin `this@L` / `super@L` (Kotlin specification, 'This-expressions'):
/// the label names a class around (`[L, self]`, `[L, super]`, which the
/// walk reads as Java's `Outer.this`), an extension function around (its
/// receiver type) or a lambda around, by its own label or the name of the
/// function it is passed to (the value a scope function hands it).
fn kotlin_labeled(n: Node, src: &[u8], word: &str) -> Option<Vec<String>> {
    if crate::parse::current() != Some(crate::lang::Lang::Kotlin) {
        return None;
    }
    let Some(label) = kids(n).into_iter().find(|c| c.kind_str() == "type_identifier") else {
        // a plain `this` in a scope function's lambda is the value it hands
        // the lambda, up to the function or class around
        if word != "self" || n.kind_str() != "this_expression" {
            return None;
        }
        let mut at = n.parent();
        while let Some(a) = at {
            match a.kind_str() {
                "annotated_lambda" => {
                    let call = a.parent().and_then(|s| s.parent());
                    match call.and_then(|c| receiver_lambda(c, src)) {
                        Some((_, _, crate::facts::ReceiverOf::Value(p))) => return Some(p),
                        Some(_) => return None,
                        None => {}
                    }
                }
                "function_declaration"
                | "class_declaration"
                | "object_declaration"
                | "anonymous_function"
                | "object_literal"
                | "secondary_constructor"
                | "anonymous_initializer"
                | "getter"
                | "setter" => return None,
                _ => {}
            }
            at = a.parent();
        }
        return None;
    };
    let label = text(label, src);
    let mut at = n.parent();
    while let Some(a) = at {
        match a.kind_str() {
            "class_declaration" | "object_declaration" => {
                let name = kids(a).into_iter().find(|c| c.kind_str() == "type_identifier");
                if name.is_some_and(|c| text(c, src) == label) {
                    return Some(vec![label, word.into()]);
                }
            }
            "function_declaration" if word == "self" => {
                let name = kids(a).into_iter().find(|c| c.kind_str() == "simple_identifier");
                if name.is_some_and(|c| text(c, src) == label) {
                    let recv = kids(a).into_iter().find(|c| c.kind_str() == "receiver_type")?;
                    return first_type(recv, src);
                }
            }
            "annotated_lambda" if word == "self" => {
                let own = kids(a)
                    .into_iter()
                    .find(|c| c.kind_str() == "label")
                    .map(|c| text(c, src).trim_end_matches('@').to_string());
                let call = a.parent().and_then(|s| s.parent());
                let called = call.and_then(|c| callee(c, src)).and_then(|(_, p)| p.last().cloned());
                if own.as_deref() == Some(label.as_str())
                    || (own.is_none() && called.as_deref() == Some(label.as_str()))
                {
                    return match call.and_then(|c| receiver_lambda(c, src)) {
                        Some((_, _, crate::facts::ReceiverOf::Value(p))) => Some(p),
                        _ => None,
                    };
                }
            }
            _ => {}
        }
        at = a.parent();
    }
    None
}

/// The receiver type of a callable's last function-typed parameter that has
/// one: Kotlin `fun withIndent(block: Builder.() -> Unit)`.
fn lambda_receiver(n: Node, src: &[u8]) -> Option<Vec<String>> {
    let params = kids(n).into_iter().find(|c| c.kind_str() == "function_value_parameters")?;
    kids(params).into_iter().rev().filter(|p| p.kind_str() == "parameter").find_map(|p| {
        let mut stack = kids(p);
        while let Some(c) = stack.pop() {
            match c.kind_str() {
                "function_type" => {
                    let recv = kids(c).into_iter().find(|x| x.kind_str() == "receiver_type")?;
                    return first_type(recv, src);
                }
                "nullable_type" | "parenthesized_type" | "type_modifiers" => stack.extend(kids(c)),
                _ => {}
            }
        }
        None
    })
}

/// A Kotlin call with a trailing lambda: the lambda's byte range and where
/// its receiver, if it has one, comes from.
fn receiver_lambda(n: Node, src: &[u8]) -> Option<(usize, usize, crate::facts::ReceiverOf)> {
    use crate::facts::ReceiverOf;
    if n.kind_str() != "call_expression" {
        return None;
    }
    let suffix = kids(n).into_iter().find(|c| c.kind_str() == "call_suffix")?;
    let ks = kids(suffix);
    let lambda = ks.iter().find(|c| c.kind_str() == "annotated_lambda")?;
    let (_, path) = callee(n, src)?;
    let last = path.last()?.as_str();
    let of = match last {
        // the scope functions whose lambda has the value as its receiver
        "apply" | "run" if path.len() > 1 => ReceiverOf::Value(path[..path.len() - 1].to_vec()),
        "with" if path.len() == 1 => {
            let args = ks.iter().find(|c| c.kind_str() == "value_arguments")?;
            let arg = kids(*args).into_iter().next()?;
            let value = kids(arg).into_iter().last()?;
            ReceiverOf::Value(
                path_of(value, src)
                    .or_else(|| kotlin_literal(value, src))
                    .filter(|p| p[0] != UNKNOWN)?,
            )
        }
        // `it`, not a receiver
        "also" | "let" | "takeIf" | "takeUnless" => return None,
        _ if path[0] == UNKNOWN => return None,
        _ => ReceiverOf::Callee(path),
    };
    Some((lambda.start_byte(), lambda.end_byte(), of))
}

/// Give each use the innermost receiver lambda around it, and each lambda the
/// one around it.
fn bind_receivers(
    found: &[(usize, usize, crate::facts::ReceiverOf)],
    refs: &mut [RefFact],
) -> Vec<crate::facts::ReceiverScope> {
    if found.is_empty() || found.len() > usize::from(u16::MAX) {
        return Vec::new();
    }
    // smallest range first: the first that holds a position is the innermost
    let mut order: Vec<usize> = (0..found.len()).collect();
    order.sort_by_key(|&i| found[i].1 - found[i].0);
    let innermost = |byte: usize, inside: Option<usize>| {
        order.iter().copied().find(|&i| {
            Some(i) != inside
                && found[i].0 <= byte
                && byte < found[i].1
                && inside.is_none_or(|x| found[i].1 - found[i].0 > found[x].1 - found[x].0)
        })
    };
    for r in refs.iter_mut() {
        r.recv = innermost(r.byte, None).and_then(|i| u16::try_from(i).ok());
    }
    found
        .iter()
        .enumerate()
        .map(|(i, (start, _, of))| crate::facts::ReceiverScope {
            of: of.clone(),
            outer: innermost(*start, Some(i)).and_then(|o| u16::try_from(o).ok()),
        })
        .collect()
}

/// A function written where a value goes: its `return` is its own.
fn is_closure(kind: &str) -> bool {
    matches!(
        kind,
        "arrow_function"
            | "function_expression"
            | "lambda_expression"
            | "lambda_literal"
            | "anonymous_function"
            | "anonymous_function_creation_expression"
            | "func_literal"
            | "closure_expression"
            | "lambda"
            | "do_block"
    )
}

/// The value of a `return` statement.
fn returned_value<'t>(n: Node<'t>, src: &[u8]) -> Option<Node<'t>> {
    let v = match n.kind_str() {
        "return_statement" | "return_expression" | "return" => {
            kids(n).into_iter().find(|c| !is_comment(c))?
        }
        // Kotlin `return x`, `return@label x` (also `throw`, `break`)
        "jump_expression" if text(n, src).starts_with("return") => {
            kids(n).into_iter().rfind(|c| c.kind_str() != "label" && !is_comment(c))?
        }
        "control_transfer_statement" => n.by_field("result")?,
        _ => return None,
    };
    // Ruby `return Foo.new`: the one argument
    if v.kind_str() == "argument_list" {
        let ks = kids(v);
        return (ks.len() == 1).then(|| ks[0]);
    }
    Some(v)
}

/// The value a definition's body is, where it is an expression: Kotlin `fun
/// f() = x`, Scala `def f = x`, `() => x`, the last expression of a Ruby method.
fn body_value(n: Node) -> Option<Node> {
    if let Some(fb) = kids(n).into_iter().find(|c| c.kind_str() == "function_body") {
        return fb
            .child(0)
            .filter(|c| c.kind_str() == "=")
            .and_then(|_| kids(fb).into_iter().last());
    }
    let body = n.by_field("body")?;
    match body.kind_str() {
        "body_statement" => kids(body).into_iter().rfind(|c| !is_comment(c)),
        k if k.contains("block") || k.contains("statement") || k == "function_body" => None,
        _ if matches!(
            n.kind_str(),
            "arrow_function" | "function_definition" | "lambda_expression"
        ) =>
        {
            Some(body)
        }
        _ => None,
    }
}

/// What a returned value constructs or calls; `self` for the object itself.
fn returned_path(v: Node, src: &[u8]) -> Option<Vec<String>> {
    if path_of(v, src).is_some_and(|p| p == ["self"]) {
        return Some(vec!["self".into()]);
    }
    value_type(v, src)
}

/// `return [copiedText, copy]`: the names a callable returns as a tuple or
/// an array literal, the first time it does.
/// `return { show, hide: close }`: the members of an object literal a
/// function returns, each with the name its value is.
fn note_members(def: &mut Def, v: Node, src: &[u8]) {
    if !def.rare().returned_members.is_empty() || v.kind_str() != "object" {
        return;
    }
    for c in kids(v) {
        match c.kind_str() {
            "shorthand_property_identifier" => {
                let t = text(c, src);
                def.rare_mut().returned_members.push((t.clone(), t));
            }
            "pair" => {
                let key = c.by_field("key").filter(|k| k.kind_str() == "property_identifier");
                let value = c.by_field("value").filter(|x| x.kind_str() == "identifier");
                if let (Some(k), Some(x)) = (key, value) {
                    def.rare_mut().returned_members.push((text(k, src), text(x, src)));
                }
            }
            _ => {}
        }
    }
}

fn note_parts(def: &mut Def, v: Node, src: &[u8]) {
    if !def.rare().returned_parts.is_empty()
        || !matches!(
            v.kind_str(),
            "array" | "tuple_expression" | "tuple" | "list" | "array_literal"
        )
    {
        return;
    }
    // (an item that is no name keeps its place, empty)
    let names: Vec<String> = kids(v)
        .into_iter()
        .filter(|c| !is_comment(c))
        .map(|c| {
            // (C#'s and Swift's items sit in an argument / a `value`)
            let c = if c.kind_str() == "argument" {
                kids(c).into_iter().last().unwrap_or(c)
            } else {
                c
            };
            if matches!(c.kind_str(), "identifier" | "simple_identifier") {
                text(c, src)
            } else {
                String::new()
            }
        })
        .collect();
    if names.len() >= 2 && names.iter().any(|n| !n.is_empty()) {
        def.rare_mut().returned_parts = names;
    }
}

fn note_return(def: &mut Def, path: Vec<String>) {
    if def.returns.len() < 4 && !def.returns.contains(&path) {
        def.returns.push(path);
    }
}

fn is_comment(n: &Node) -> bool {
    n.kind_str().contains("comment")
}

/// How many arguments a call passes: the entries of its argument list, and a
/// trailing lambda (Kotlin, Swift) as one more.
fn arg_count(n: Node) -> Option<u8> {
    // C# `new Options { Flag = true }`: no list, no argument
    if n.kind_str() == "object_creation_expression"
        && n.by_field("arguments").is_none()
        && n.by_field("initializer").is_some()
    {
        return Some(0);
    }
    let (list, lambdas) = argument_list(n)?;
    let passed = list.map_or(0, |l| kids(l).iter().filter(|c| !is_comment(c)).count());
    u8::try_from(passed + lambdas).ok()
}

/// Whether a call passes `this` / `self` as one of its arguments.
fn passes_self(n: Node, src: &[u8]) -> bool {
    let list = n.by_field("arguments").or_else(|| {
        let sfx = kids(n).into_iter().find(|c| c.kind_str() == "call_suffix")?;
        kids(sfx).into_iter().find(|c| c.kind_str() == "value_arguments")
    });
    list.is_some_and(|l| {
        kids(l).into_iter().any(|a| {
            // the argument itself, or the value of `name = this`
            let v = if a.kind_str().contains("argument") {
                kids(a).into_iter().last()
            } else {
                Some(a)
            };
            v.and_then(|v| path_of(v, src)).is_some_and(|p| p == ["self"])
        })
    })
}

/// RSpec `shared_examples 'name' do … end` (true) or `it_behaves_like 'name'`
/// / `include_examples 'name'` (false), with the name.
fn shared_examples_call(n: Node, src: &[u8]) -> Option<(String, bool)> {
    if n.kind_str() != "call" || n.by_field("receiver").is_some() {
        return None;
    }
    let method = text(n.by_field("method")?, src);
    let declares = match method.as_str() {
        "shared_examples" | "shared_examples_for" | "shared_context" => true,
        "it_behaves_like" | "it_should_behave_like" | "include_examples" | "include_context" => {
            false
        }
        _ => return None,
    };
    let first = kids(n.by_field("arguments")?).into_iter().next()?;
    let name = match first.kind_str() {
        "string" => string_value(first, src),
        "simple_symbol" => text(first, src).trim_start_matches(':').to_string(),
        _ => return None,
    };
    Some((name, declares))
}

/// The names a Ruby call declares on a type without a `def`: `attr_accessor
/// :a`, `def_delegators :@x, :a, :b`, `Struct.new(:a, :b)` (and any `X.new`
/// given only symbols, such as a struct-like base class).
fn ruby_attrs(n: Node, src: &[u8]) -> Vec<String> {
    if n.kind_str() != "call" {
        return Vec::new();
    }
    let Some(method) = n.by_field("method").map(|m| text(m, src)) else {
        return Vec::new();
    };
    let Some(args) = n.by_field("arguments") else { return Vec::new() };
    let ks = kids(args);
    let symbols: Vec<String> = ks
        .iter()
        .filter(|a| a.kind_str() == "simple_symbol")
        .map(|a| text(*a, src).trim_start_matches(':').to_string())
        .filter(|s| !s.starts_with('@'))
        .collect();
    let declares = n.by_field("receiver").is_none()
        && matches!(
            method.as_str(),
            "attr_accessor"
                | "attr_reader"
                | "attr_writer"
                | "def_delegators"
                | "def_delegator"
                | "delegate"
                | "alias_method"
                | "memoized"
        );
    let structure = method == "new" && !ks.is_empty() && symbols.len() == ks.len();
    if declares || structure {
        symbols
    } else {
        Vec::new()
    }
}

/// The names of the type parameters a declaration writes: `<T, R>`.
fn type_params(n: Node, src: &[u8]) -> Vec<String> {
    // C++ writes them on the `template <typename T>` around the declaration
    let template = n.parent().filter(|p| p.kind_str() == "template_declaration");
    let lists: Vec<Node> = match template {
        Some(t) => {
            kids(t).into_iter().filter(|c| c.kind_str() == "template_parameter_list").collect()
        }
        None => Vec::new(),
    };
    if !lists.is_empty() {
        return lists
            .into_iter()
            .flat_map(kids)
            .filter(|tp| tp.kind_str().contains("type_parameter"))
            .filter_map(|tp| {
                tp.by_field("name")
                    .or_else(|| kids(tp).into_iter().find(|c| c.kind_str() == "type_identifier"))
                    .map(|c| text(c, src))
            })
            .collect();
    }
    type_params_bounds(n, src).0
}

/// The type parameters a declaration writes, and the first type each is
/// bound by (`<T extends Foo>`, `<S: Sink>`, `where T : Foo`, `[A <: Base]`).
fn type_params_bounds(n: Node, src: &[u8]) -> (Vec<String>, Vec<Option<Vec<String>>>) {
    let mut names: Vec<String> = Vec::new();
    let mut bounds: Vec<Option<Vec<String>>> = Vec::new();
    // Python 3.12 `def f[T: Base](…)`, `class C[U]` (PEP 695): one
    // `type_parameter` whose `type`s are the parameters, a bound written
    // `T: Base` (a `constrained_type`)
    if let Some(list) = n.by_field("type_parameters").filter(|l| l.kind_str() == "type_parameter") {
        for t in kids(list).into_iter().filter(|c| c.kind_str() == "type") {
            let inner = kids(t);
            match inner.first() {
                Some(c) if c.kind_str() == "identifier" => {
                    names.push(text(*c, src));
                    bounds.push(None);
                }
                Some(c) if c.kind_str() == "constrained_type" => {
                    let parts: Vec<Node> =
                        kids(*c).into_iter().filter(|x| x.kind_str() == "type").collect();
                    if let Some(name) = parts
                        .first()
                        .and_then(|p| kids(*p).into_iter().find(|x| x.kind_str() == "identifier"))
                    {
                        names.push(text(name, src));
                        bounds.push(parts.get(1).and_then(|b| bound_path(&text(*b, src))));
                    }
                }
                _ => {}
            }
        }
        return (names, bounds);
    }
    let lists = kids(n)
        .into_iter()
        .filter(|c| matches!(c.kind_str(), "type_parameters" | "type_parameter_list"));
    for tp in lists.flat_map(kids) {
        // (Scala writes the names and their bounds side by side)
        if tp.kind_str().contains("identifier") {
            names.push(text(tp, src));
            bounds.push(None);
        } else if tp.kind_str() == "upper_bound" {
            // (`[A: Read]` asks for a `Read[A]`: it says nothing of `A`)
            if let Some(last) = bounds.last_mut().filter(|b| b.is_none()) {
                *last = bound_path(&text(tp, src));
            }
        } else if tp.kind_str().ends_with("bound") {
        } else if let Some(id) = kids(tp).into_iter().find(|c| c.kind_str().contains("identifier"))
        {
            names.push(text(id, src));
            let written = &src[id.end_byte().min(tp.end_byte())..tp.end_byte()];
            bounds.push(bound_path(&String::from_utf8_lossy(written)));
        }
    }
    // Scala 3 `extension [A, B](x: F[A]) def m(…)`: the extension's are the
    // method's too
    let around = n.parent().into_iter().chain(n.parent().and_then(|p| p.parent()));
    if let Some(ext) = around.into_iter().find(|a| a.kind_str() == "extension_definition") {
        let (more, their) = type_params_bounds(ext, src);
        names.extend(more);
        bounds.extend(their);
    }
    // `where T: Foo`, `where T : Foo`
    let clauses = kids(n).into_iter().filter(|c| {
        matches!(
            c.kind_str(),
            "where_clause" | "type_constraints" | "type_parameter_constraints_clause"
        )
    });
    for clause in clauses {
        let rows = if clause.kind_str() == "type_parameter_constraints_clause" {
            vec![clause]
        } else {
            kids(clause)
        };
        for row in rows {
            let row = match kids(row).as_slice() {
                [only] if only.kind_str().ends_with("constraint") => *only,
                _ => row,
            };
            let ks = kids(row);
            let Some((left, rest)) = ks.split_first() else { continue };
            let name = text(*left, src);
            let Some(i) = names.iter().position(|x| *x == name) else { continue };
            if let (None, Some(last)) = (&bounds[i], rest.last()) {
                let written = &src[left.end_byte().min(last.end_byte())..last.end_byte()];
                bounds[i] = bound_path(&String::from_utf8_lossy(written));
            }
        }
    }
    // (a bound that is the parameter itself says nothing; another parameter
    // bounds it as its own bound does: `<T extends Foo, U extends T>`)
    let written = bounds.clone();
    for (i, b) in bounds.iter_mut().enumerate() {
        let mut seen = vec![i];
        while let Some(j) =
            b.as_ref().filter(|p| p.len() == 1).and_then(|p| names.iter().position(|x| *x == p[0]))
        {
            if seen.contains(&j) {
                *b = None;
                break;
            }
            seen.push(j);
            *b = written.get(j).cloned().flatten();
        }
    }
    (names, bounds)
}

/// Every C# type constraint of each declared type parameter, including the
/// parameter-to-parameter edges that the legacy single-bound field omits.
fn csharp_type_bounds(n: Node, src: &[u8], names: &[String]) -> Vec<Vec<Vec<String>>> {
    let mut out = vec![Vec::new(); names.len()];
    for clause in
        kids(n).into_iter().filter(|c| c.kind_str() == "type_parameter_constraints_clause")
    {
        let row = kids(clause);
        let Some(left) = row.first() else { continue };
        let name = text(*left, src);
        let Some(i) = names.iter().position(|p| p == &name) else { continue };
        for constraint in row.iter().skip(1) {
            let path = first_type(*constraint, src).or_else(|| {
                kids(*constraint)
                    .into_iter()
                    .find_map(|c| first_type(c, src).or_else(|| path_of(c, src)))
            });
            if let Some(path) = path.filter(|p| !p.is_empty()) {
                out[i].push(path);
            }
        }
    }
    out
}

/// Every bound of each Java type parameter: `<T extends C & I>` (JLS 4.4).
fn java_type_bounds(n: Node, src: &[u8], names: &[String]) -> Vec<Vec<Vec<String>>> {
    let mut out = vec![Vec::new(); names.len()];
    for p in n.by_field("type_parameters").into_iter().flat_map(kids) {
        if p.kind_str() != "type_parameter" {
            continue;
        }
        let ks = kids(p);
        let Some(name) = ks.iter().find(|c| c.kind_str().ends_with("identifier")) else {
            continue;
        };
        let Some(i) = names.iter().position(|x| *x == text(*name, src)) else { continue };
        for b in ks.iter().filter(|c| c.kind_str() == "type_bound").flat_map(|b| kids(*b)) {
            if let Some(path) = first_type(b, src).filter(|p| !p.is_empty()) {
                out[i].push(path);
            }
        }
    }
    out
}

/// Kotlin `<T : A>` and `where T : A, T : B`: every bound of each type
/// parameter, in the order written.
fn kotlin_type_bounds(n: Node, src: &[u8], names: &[String]) -> Vec<Vec<Vec<String>>> {
    let mut out = vec![Vec::new(); names.len()];
    let mut add = |pair: Node| {
        let ks = kids(pair);
        let Some(name) = ks.first().filter(|c| c.kind_str() == "type_identifier") else {
            return;
        };
        let Some(i) = names.iter().position(|x| *x == text(*name, src)) else { return };
        for b in ks.iter().skip(1) {
            if let Some(path) = first_type(*b, src).filter(|p| !p.is_empty()) {
                out[i].push(path);
            }
        }
    };
    for c in kids(n) {
        match c.kind_str() {
            "type_parameters" => {
                kids(c).into_iter().filter(|p| p.kind_str() == "type_parameter").for_each(&mut add)
            }
            "type_constraints" => {
                kids(c).into_iter().filter(|p| p.kind_str() == "type_constraint").for_each(&mut add)
            }
            _ => {}
        }
    }
    out
}

/// Rust defaults of a declaration's type parameters, in declaration order.
fn rust_type_defaults(n: Node, src: &[u8]) -> Vec<Option<Vec<String>>> {
    n.by_field("type_parameters")
        .into_iter()
        .flat_map(kids)
        .filter(|p| p.kind_str() == "type_parameter")
        .map(|p| p.by_field("default_type").and_then(|t| path_of(t, src)))
        .collect()
}

/// Rust's where predicates, including those whose subject is a generic type,
/// an associated-type projection or `Self`, not just a type parameter.
fn rust_where_bounds(n: Node, src: &[u8]) -> Vec<(String, Vec<String>)> {
    let mut out = Vec::new();
    for clause in kids(n).into_iter().filter(|c| c.kind_str() == "where_clause") {
        for row in kids(clause).into_iter().filter(|r| r.kind_str() == "where_predicate") {
            let parts = kids(row);
            let Some(left) = row.by_field("left").or_else(|| parts.first().copied()) else {
                continue;
            };
            let subject: String = text(left, src).split_whitespace().collect();
            let Some(right) = parts.last() else { continue };
            if let Some(bound) = bound_path(&text(*right, src)) {
                out.push((subject, bound));
            }
        }
    }
    out
}

/// The type a bound names, from its text: `: Sink + Send`, `extends Foo<T>`,
/// `<: Base`. One named type, alone or the first of several; anything else
/// (`FnMut(Match) -> bool`, `keyof T`, `[A, B]`, `~int | ~string`, a default
/// `= Foo`) is no type whose members the parameter has.
fn bound_path(written: &str) -> Option<Vec<String>> {
    let mut t = written.trim();
    // Go `S ~[]E`: a type parameter's core type can be a collection even
    // though the bound is not itself a named interface.
    if crate::parse::current() == Some(crate::lang::Lang::Go) {
        if let Some(element) = t.strip_prefix("~[]") {
            let element = element.trim().trim_start_matches('*');
            let path: Vec<String> =
                element.split(['.', ':']).filter(|p| !p.is_empty()).map(str::to_string).collect();
            if !path.is_empty()
                && path.iter().all(|p| {
                    p.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
                        && p.chars().all(|c| c.is_alphanumeric() || c == '_')
                })
            {
                return Some(std::iter::once("[]".to_string()).chain(path).collect());
            }
        }
    }
    for lead in ["<:", ":", "extends ", "any ", "some "] {
        if let Some(rest) = t.strip_prefix(lead) {
            t = rest.trim_start();
        }
    }
    let name_end = t
        .char_indices()
        .find(|(_, c)| !(c.is_alphanumeric() || matches!(c, '_' | '.' | ':')))
        .map_or(t.len(), |(i, _)| i);
    let (name, mut rest) = (&t[..name_end], t[name_end..].trim_start());
    if rest.starts_with('<') {
        let mut depth = 0usize;
        let close = rest.char_indices().find(|(_, c)| {
            match c {
                '<' => depth += 1,
                '>' => depth -= 1,
                _ => {}
            }
            depth == 0
        })?;
        rest = rest[close.0 + 1..].trim_start();
    }
    // Go `G Getter[Item]`: the bound is the generic interface
    if rest.starts_with('[') && crate::parse::current() == Some(crate::lang::Lang::Go) {
        let mut depth = 0usize;
        let close = rest.char_indices().find(|(_, c)| {
            match c {
                '[' => depth += 1,
                ']' => depth -= 1,
                _ => {}
            }
            depth == 0
        })?;
        rest = rest[close.0 + 1..].trim_start();
    }
    if !(rest.is_empty() || rest.starts_with(['+', '&', ','])) {
        return None;
    }
    let path: Vec<String> =
        name.split(['.', ':']).filter(|p| !p.is_empty()).map(str::to_string).collect();
    let named = !path.is_empty()
        && path.iter().all(|p| p.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_'));
    named.then_some(path)
}

/// The type parameters of a type declaration whose bound names the type
/// itself: `T` in `Builder<T : Builder<T>>`, `B<T extends B<T>>`, `where T :
/// B<T>`.
fn self_params(n: Node, src: &[u8], name: &str) -> Vec<String> {
    let word = |hay: &str| {
        hay.match_indices(name).any(|(i, _)| {
            let before = hay[..i].chars().next_back();
            let after = hay[i + name.len()..].chars().next();
            !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
                && !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
        })
    };
    let mut out = Vec::new();
    for list in kids(n) {
        match list.kind_str() {
            "type_parameters" | "type_parameter_list" => {
                for tp in kids(list) {
                    let ks = kids(tp);
                    let Some(id) = ks.iter().find(|c| c.kind_str().contains("identifier")) else {
                        continue;
                    };
                    let bound: String = ks
                        .iter()
                        .filter(|c| c.id() != id.id())
                        .map(|c| text(*c, src))
                        .collect::<Vec<_>>()
                        .join(" ");
                    if word(&bound) {
                        out.push(text(*id, src));
                    }
                }
            }
            // C# `where T : B<T>`
            "type_parameter_constraints_clause" => {
                let ks = kids(list);
                if let Some(id) = ks.first() {
                    let rest: String =
                        ks[1..].iter().map(|c| text(*c, src)).collect::<Vec<_>>().join(" ");
                    if word(&rest) {
                        out.push(text(*id, src));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The call a declaration's value is (`val x = f(…)`, `var x = a.b<T>()`).
fn declared_call(n: Node) -> Option<Node> {
    fn call(c: Node) -> Option<Node> {
        // (C# `Make()!`: the call before the null-forgiving operator)
        if c.kind_str() == "postfix_unary_expression" {
            return kids(c).into_iter().next().filter(|x| is_call_kind(x.kind_str()));
        }
        is_call_kind(c.kind_str()).then_some(c)
    }
    value_node(n).and_then(call).or_else(|| {
        // Kotlin keeps the value beside the declaration; C# in the declarator
        kids(n).into_iter().find_map(|c| call(c).or_else(|| kids(c).into_iter().find_map(call)))
    })
}

/// The type a call is handed explicitly: its one type argument (`mock<Foo>()`,
/// `sp.GetService<IFoo>()`) or the one class literal among its arguments
/// (`create(Service::class.java)`, `create(Service.class)`, `typeof(Bar)`).
fn given_type(call: Node, src: &[u8]) -> Option<Vec<String>> {
    // the call's own type arguments: not those of a call it is chained on,
    // nor of its arguments
    let mut stack = kids(call);
    let mut hops = 0;
    while let Some(c) = stack.pop() {
        hops += 1;
        if hops > 40 {
            break;
        }
        let k = c.kind_str();
        if matches!(k, "type_arguments" | "type_argument_list") {
            let ks: Vec<Node> = kids(c).into_iter().filter(|x| !is_comment(x)).collect();
            return match ks.as_slice() {
                [one] => first_type(*one, src).or_else(|| path_of(*one, src)),
                _ => None,
            };
        }
        if is_call_kind(k) || matches!(k, "value_arguments" | "argument_list" | "arguments") {
            continue;
        }
        if matches!(
            k,
            "call_suffix" | "generic_name" | "member_access_expression" | "navigation_suffix"
        ) || c.child_count() <= 3
        {
            stack.extend(kids(c));
        }
    }
    let (list, _) = argument_list(call)?;
    let literals: Vec<Node> = kids(list?)
        .into_iter()
        .map(|a| {
            if a.kind_str().contains("argument") {
                kids(a).into_iter().last().unwrap_or(a)
            } else {
                a
            }
        })
        .filter(|v| {
            let t = text(*v, src);
            matches!(v.kind_str(), "class_literal" | "typeof_expression")
                || t.ends_with("::class")
                || t.ends_with("::class.java")
                || t.ends_with("::class.javaObjectType")
        })
        .collect();
    let [one] = literals.as_slice() else { return None };
    // the type named first in it
    let mut stack = vec![*one];
    while let Some(c) = stack.pop() {
        if matches!(
            c.kind_str(),
            "type_identifier" | "identifier" | "user_type" | "simple_identifier"
        ) {
            return first_type(c, src).or_else(|| path_of(c, src));
        }
        stack.extend(kids(c).into_iter().rev());
    }
    None
}

/// The argument list of a call, and how many trailing lambdas follow it.
fn argument_list(n: Node) -> Option<(Option<Node>, usize)> {
    if let Some(a) = n.by_field("arguments") {
        return Some((Some(a), 0));
    }
    if let Some(sfx) = kids(n).into_iter().find(|c| c.kind_str() == "call_suffix") {
        let ks = kids(sfx);
        let lambdas = ks.iter().filter(|c| c.kind_str().contains("lambda")).count();
        return Some((ks.into_iter().find(|c| c.kind_str() == "value_arguments"), lambdas));
    }
    kids(n).into_iter().find(|c| c.kind_str().contains("argument")).map(|a| (Some(a), 0))
}

/// What a value is, as an argument: a literal's kind, or the path the
/// resolver can type. An operator expression's answer is kept while its file
/// is read (`ARG_MEMO`).
fn arg_kind(v: Node, src: &[u8]) -> crate::facts::Arg {
    if !is_operator_expression(v) {
        return arg_kind_of(v, src);
    }
    let known =
        |n: &Node| ARG_MEMO.with(|m| m.borrow().as_ref().and_then(|m| m.get(&n.id()).cloned()));
    if let Some(hit) = known(&v) {
        return hit;
    }
    // (asked outside `read_at`: a memo for this question only)
    let _own = ARG_MEMO.with(|m| m.borrow().is_none()).then(ArgMemo::start);
    // the operator expressions under this one, each after those it is made
    // of, walked with a stack of our own: worked out in that order, each
    // finds its operands in the memo, so the recursion stays one link deep
    // (20,000 links overflowed the thread's stack)
    let mut order: Vec<Node> = Vec::new();
    let mut todo: Vec<(Node, bool)> = vec![(v, false)];
    while let Some((n, after)) = todo.pop() {
        if after {
            order.push(n);
            continue;
        }
        todo.push((n, true));
        for c in kids(n) {
            if is_operator_expression(c) && known(&c).is_none() {
                todo.push((c, false));
            }
        }
    }
    let mut last = crate::facts::Arg::Unknown;
    for n in order {
        last = arg_kind_of(n, src);
        let kind = last.clone();
        ARG_MEMO.with(|m| {
            if let Some(m) = m.borrow_mut().as_mut() {
                m.insert(n.id(), kind);
            }
        });
    }
    last
}

/// The operator expressions `arg_kind` keeps (`ARG_MEMO`).
fn is_operator_expression(n: Node) -> bool {
    matches!(
        n.kind_str(),
        "binary_expression" | "additive_expression" | "multiplicative_expression"
    )
}

/// `arg_kind`, worked out.
fn arg_kind_of(v: Node, src: &[u8]) -> crate::facts::Arg {
    use crate::facts::Arg;
    let k = v.kind_str();
    // Swift `.post`, `.status(301)`
    let implicit = implicit_member_call(v, src).or_else(|| {
        (k == "prefix_expression" && src.get(v.start_byte()) == Some(&b'.'))
            .then(|| v.by_field("target"))
            .flatten()
            .filter(|t| t.kind_str() == "simple_identifier")
            .map(|t| text(t, src))
    });
    if let Some(name) = implicit {
        return Arg::Implicit(name);
    }
    let java = crate::parse::current() == Some(crate::lang::Lang::Java);
    // Java `-1`, `-0.5f`: the literal the sign is written on
    if java && k == "unary_expression" {
        let op = v.by_field("operator").map(|o| text(o, src)).unwrap_or_default();
        if let Some(operand) = v.by_field("operand").filter(|_| op == "-" || op == "+") {
            if operand.kind_str().ends_with("_literal") {
                return arg_kind(operand, src);
            }
        }
    }
    // Java `() -> em.find(x)`: its parameters and what its body can give
    if java && k == "lambda_expression" {
        use crate::facts::{JAVA_LAMBDA_EITHER, JAVA_LAMBDA_VALUE, JAVA_LAMBDA_VOID};
        let params = match v.by_field("parameters") {
            Some(p) if p.kind_str() == "identifier" => 1,
            Some(p) => kids(p).len(),
            None => 0,
        };
        let shape = match v.by_field("body") {
            Some(b) if b.kind_str() == "block" => {
                if java_block_returns_value(b) {
                    JAVA_LAMBDA_VALUE
                } else {
                    JAVA_LAMBDA_VOID
                }
            }
            Some(b)
                if matches!(
                    b.kind_str(),
                    "method_invocation"
                        | "assignment_expression"
                        | "update_expression"
                        | "object_creation_expression"
                ) =>
            {
                JAVA_LAMBDA_EITHER
            }
            Some(_) => JAVA_LAMBDA_VALUE,
            None => JAVA_LAMBDA_EITHER,
        };
        return u8::try_from(params).map_or(Arg::Func, |n| Arg::JavaLambda(n, shape));
    }
    // Java `new String[] {…}`: an array, which no type of the project is
    if java && k == "array_creation_expression" {
        if let Some(t) = v.by_field("type") {
            return Arg::Written(format!("{}[]", text(t, src)));
        }
    }
    if (k == "character_literal" && crate::parse::current() == Some(crate::lang::Lang::Java))
        || (k == "char_literal" && crate::parse::current() == Some(crate::lang::Lang::Cpp))
    {
        Arg::Char
    } else if k.contains("string") || k.contains("char_literal") || k == "character_literal" {
        Arg::Str
    } else if k.contains("integer")
        || k.contains("number")
        || k.contains("float")
        || k.contains("decimal")
        || matches!(k, "real_literal" | "long_literal" | "hex_literal" | "int_literal")
    {
        let t = text(v, src);
        let hex = t.starts_with("0x") || t.starts_with("0X");
        let int = !t.is_empty()
            && !t.contains('.')
            && (hex || !t.contains(['e', 'E', 'f', 'F', 'd', 'D']))
            && !t.ends_with(['l', 'L'])
            && t.trim_start_matches('-').chars().next().is_some_and(|c| c.is_ascii_digit());
        if int {
            Arg::Int
        } else if crate::parse::current() == Some(crate::lang::Lang::Java) && !hex {
            // (JLS 3.10.1, 3.10.2: `L` a long, `f` a float, any other
            // floating literal a double)
            let low = t.to_ascii_lowercase();
            Arg::Written(
                if low.ends_with('l') {
                    "long"
                } else if low.ends_with('f') {
                    "float"
                } else {
                    "double"
                }
                .to_string(),
            )
        } else {
            Arg::Num
        }
    } else if matches!(k, "true" | "false" | "boolean_literal" | "boolean" | "bool_literal") {
        Arg::Bool
    } else if matches!(k, "null" | "nil" | "none" | "null_literal" | "nullptr" | "undefined") {
        Arg::Null
    } else if matches!(k, "lambda_expression" | "anonymous_method_expression")
        && crate::parse::current() == Some(crate::lang::Lang::CSharp)
    {
        // (`delegate { … }` writes no list: it fits a delegate of any)
        if k == "anonymous_method_expression" && v.by_field("parameters").is_none() {
            Arg::Func
        } else {
            u8::try_from(closure_params(v, src).len()).map_or(Arg::Func, Arg::Lambda)
        }
    } else if matches!(k, "annotated_lambda" | "lambda_literal")
        && crate::parse::current() == Some(crate::lang::Lang::Kotlin)
    {
        // Kotlin `{ n: Int -> … }`: a function of as many parameters as it
        // writes before `->`; `{ … }` with none takes none or `it`
        let lam = if k == "lambda_literal" {
            Some(v)
        } else {
            kids(v).into_iter().find(|c| c.kind_str() == "lambda_literal")
        };
        lam.filter(|l| kids(*l).iter().any(|c| c.kind_str() == "lambda_parameters"))
            .and_then(|l| {
                let t = text(l, src);
                let head = t.trim_start_matches('{').split("->").next()?.to_string();
                let mut depth = 0i32;
                let mut count = 1u8;
                for ch in head.chars() {
                    match ch {
                        '(' | '<' => depth += 1,
                        ')' | '>' => depth -= 1,
                        ',' if depth == 0 => count += 1,
                        _ => {}
                    }
                }
                (!head.trim().is_empty()).then_some(Arg::Lambda(count))
            })
            .unwrap_or(Arg::Func)
    } else if is_closure(k) || k == "annotated_lambda" || k == "block" {
        Arg::Func
    } else if matches!(k, "class_literal" | "typeof_expression")
        || (k == "callable_reference" && text(v, src).ends_with("::class"))
    {
        Arg::Class
    } else if matches!(
        k,
        "comparison_expression"
            | "equality_expression"
            | "conjunction_expression"
            | "disjunction_expression"
            | "check_expression"
            | "instanceof_expression"
            | "is_pattern_expression"
    ) {
        Arg::Bool
    } else if matches!(k, "binary_expression" | "additive_expression" | "multiplicative_expression")
    {
        // `"a" + b` is a string; a comparison a flag; arithmetic on a number
        // a number
        let ks = kids(v);
        let mut cursor = v.walk();
        let op = v
            .children(&mut cursor)
            .find(|c| !c.is_named())
            .map(|c| c.kind_str().to_string())
            .unwrap_or_default();
        if matches!(
            op.as_str(),
            "==" | "!=" | "<" | ">" | "<=" | ">=" | "&&" | "||" | "===" | "!=="
        ) {
            return Arg::Bool;
        }
        // each operand once: asked again for every question, a chain of n
        // (`a + b + c + …`) was read 3^n times (a C# test source of roslyn's
        // never finished)
        let kinds: Vec<Arg> = ks.iter().map(|c| arg_kind(*c, src)).collect();
        let has = |want: Arg| kinds.contains(&want);
        if has(Arg::Str) {
            Arg::Str
        } else if matches!(op.as_str(), "+" | "-")
            && matches!(
                crate::parse::current(),
                Some(crate::lang::Lang::C | crate::lang::Lang::Cpp)
            )
        {
            // (C / C++ `sep + 1` may be a pointer moved along, no number)
            Arg::Unknown
        } else if has(Arg::Num) || has(Arg::Int) {
            Arg::Num
        } else {
            Arg::Unknown
        }
    } else if k == "ternary_expression" && crate::parse::current() == Some(crate::lang::Lang::Java)
    {
        // `c ? a : b`: what both branches are; `null` takes the other's type
        let (Some(a), Some(b)) = (v.by_field("consequence"), v.by_field("alternative")) else {
            return Arg::Unknown;
        };
        match (arg_kind(a, src), arg_kind(b, src)) {
            (Arg::Null, x) | (x, Arg::Null) => x,
            (x, y) if x == y => x,
            (Arg::Int | Arg::Num, Arg::Int | Arg::Num) => Arg::Num,
            _ => Arg::Unknown,
        }
    } else if k == "array_access"
        && crate::parse::current() == Some(crate::lang::Lang::Java)
        && v.by_field("array").is_some_and(|a| a.kind_str() == "identifier")
    {
        // `vs[i]`: an element of the array a name holds
        let name = v.by_field("array").map(|a| text(a, src)).unwrap_or_default();
        Arg::Path(vec![name, ELEMENT.to_string()])
    } else if k == "cast_expression"
        && crate::parse::current() == Some(crate::lang::Lang::Java)
        && v.by_field("type").is_some_and(|t| {
            matches!(t.kind_str(), "integral_type" | "floating_point_type" | "boolean_type")
        })
    {
        // Java `(char) 111`: the primitive it is cast to
        Arg::Written(v.by_field("type").map(|t| text(t, src)).unwrap_or_default())
    } else if matches!(k, "cast_expression" | "as_expression") {
        // `(Foo) x`, `x as Foo`: the type it is cast to
        v.by_field("type")
            .or_else(|| kids(v).into_iter().last())
            .and_then(|t| first_type(t, src))
            .map_or(Arg::Unknown, Arg::Path)
    } else if callee(v, src).is_some_and(|(_, p)| {
        p.last().is_some_and(|m| matches!(m.as_str(), "toString" | "ToString" | "to_string"))
    }) {
        Arg::Str
    } else {
        value_type(v, src)
            .or_else(|| path_of(v, src))
            .filter(|p| p.first().is_some_and(|h| h != UNKNOWN))
            .map_or(Arg::Unknown, Arg::Path)
    }
}

/// The arguments of a call: each one's label, where it is passed by name
/// (Kotlin `name = x`, Swift `with: x`, C# `name: x`, Python `name=x`), and
/// what it is.
fn arg_facts(n: Node, src: &[u8]) -> Vec<crate::facts::ArgFact> {
    let Some((list, lambdas)) = argument_list(n) else { return Vec::new() };
    let mut out = arg_facts_of(list, lambdas, src);
    // Kotlin: a trailing lambda says how many parameters it writes
    if lambdas > 0
        && out.len() >= lambdas
        && crate::parse::current() == Some(crate::lang::Lang::Kotlin)
    {
        let base = out.len() - lambdas;
        let trailing: Vec<Node> = kids(n)
            .into_iter()
            .filter(|c| c.kind_str() == "call_suffix")
            .flat_map(kids)
            .filter(|c| c.kind_str().contains("lambda"))
            .collect();
        for (i, l) in trailing.into_iter().enumerate() {
            if let Some(a) = out.get_mut(base + i) {
                a.kind = arg_kind(l, src);
            }
        }
    }
    out
}

/// `arg_facts` of an argument list itself (and the trailing lambdas after it).
fn arg_facts_of(list: Option<Node>, lambdas: usize, src: &[u8]) -> Vec<crate::facts::ArgFact> {
    use crate::facts::{Arg, ArgFact};
    let mut out = Vec::new();
    for a in list.into_iter().flat_map(kids).filter(|c| !is_comment(c)) {
        let ks = kids(a);
        let wrapped = a.kind_str().contains("argument");
        let label = a
            .by_field("name")
            .filter(|_| wrapped)
            .or_else(|| {
                // Kotlin `name = x`; C# `name: x` (`name_colon`)
                let mut cursor = a.walk();
                let named = a.children(&mut cursor).any(|c| !c.is_named() && c.kind_str() == "=");
                (wrapped && named && ks.len() > 1).then(|| ks[0])
            })
            .or_else(|| ks.iter().copied().find(|c| c.kind_str() == "name_colon"))
            .map(|l| text(l, src).trim_end_matches(':').trim().to_string());
        let value =
            if wrapped { a.by_field("value").or_else(|| ks.last().copied()) } else { Some(a) };
        let passing = (crate::parse::current() == Some(crate::lang::Lang::CSharp))
            .then(|| {
                let mut cursor = a.walk();
                let mode = a
                    .children(&mut cursor)
                    .find(|c| matches!(c.kind_str(), "ref" | "in"))
                    .map(|c| c.kind_str().to_string());
                mode
            })
            .flatten();
        out.push(ArgFact {
            label,
            kind: value.map_or(Arg::Unknown, |v| arg_kind(v, src)),
            passing,
        });
    }
    out.extend((0..lambdas).map(|_| ArgFact { label: None, kind: Arg::Func, passing: None }));
    if out.len() > 8 {
        return Vec::new();
    }
    out
}

/// C, C++: the parameter list of a function written down its declarator
/// chain (`void *create(int n)` is a `pointer_declarator` around the
/// `function_declarator`, `Foo& get(int i)` a `reference_declarator`).
fn declarator_params(n: Node) -> Option<Node> {
    let mut d = n.by_field("declarator")?;
    for _ in 0..6 {
        if let Some(ps) = params_field(d) {
            return Some(ps);
        }
        d = d.by_field("declarator").or_else(|| {
            // (`reference_declarator` names no field for what it wraps)
            kids(d).into_iter().find(|c| c.kind_str().ends_with("declarator"))
        })?;
    }
    None
}

/// Whether a Rust callable's receiver is a mutable reference, lifetimes
/// included (`&mut self`, `&'a mut self`).
fn rust_mutable_receiver(n: Node, src: &[u8]) -> bool {
    params_field(n).is_some_and(|params| {
        kids(params).into_iter().any(|p| {
            if p.kind_str() != "self_parameter" {
                return false;
            }
            let receiver = text(p, src);
            receiver.starts_with('&') && receiver.contains("mut self")
        })
    })
}

/// The nearest Rust block around an item. Item names are visible throughout
/// that block, before their declaration too, and nowhere outside it.
fn rust_item_scope(n: Node) -> Option<(u32, u32)> {
    let mut cur = n.parent();
    while let Some(p) = cur {
        match p.kind_str() {
            "block" => {
                return Some((
                    line(p),
                    line(p) + p.end_position().row as u32 - p.start_position().row as u32,
                ))
            }
            "mod_item" | "source_file" => return None,
            _ => cur = p.parent(),
        }
    }
    None
}

/// The lines of the block a Kotlin local function is written in, when that
/// is a block inside a function's body (`if (c) { fun f() … }`): a name of
/// that block only. One written directly in a body has none.
/// The companion object a Kotlin class declares, by its name.
fn kotlin_companion(n: Node, src: &[u8]) -> Option<String> {
    let body = kids(n).into_iter().find(|c| c.kind_str() == "class_body")?;
    let co = kids(body).into_iter().find(|c| c.kind_str() == "companion_object")?;
    Some(
        kids(co)
            .into_iter()
            .find(|c| c.kind_str() == "type_identifier")
            .map(|c| text(c, src))
            .unwrap_or_else(|| "Companion".to_string()),
    )
}

fn kotlin_local_scope(n: Node) -> Option<(u32, u32)> {
    if n.kind_str() != "function_declaration" {
        return None;
    }
    let stmts = n.parent().filter(|p| p.kind_str() == "statements")?;
    let block = stmts.parent()?;
    if matches!(block.kind_str(), "function_body" | "class_body" | "source_file") {
        return None;
    }
    Some((
        line(block),
        line(block) + block.end_position().row as u32 - block.start_position().row as u32,
    ))
}

/// The one named type a TypeScript alias stands for: a name, a dotted
/// name, a generic type's name, or the one named part of an intersection
/// whose other parts are object types.
fn ts_aliased(v: Node, src: &[u8]) -> Option<Vec<String>> {
    match v.kind_str() {
        "type_identifier" => Some(vec![text(v, src)]),
        "nested_type_identifier" => {
            Some(text(v, src).split('.').map(|s| s.trim().to_string()).collect())
        }
        "generic_type" => v.by_field("name").and_then(|n| ts_aliased(n, src)),
        "parenthesized_type" => kids(v).into_iter().find_map(|c| ts_aliased(c, src)),
        // `type RepoCtor = new () => Repo`: what `new c()` makes
        "constructor_type" => v.by_field("type").and_then(|t| ts_aliased(t, src)),
        "intersection_type" => {
            let mut named = Vec::new();
            let mut stack = vec![v];
            while let Some(x) = stack.pop() {
                match x.kind_str() {
                    "intersection_type" => stack.extend(kids(x)),
                    "object_type" => {}
                    _ => named.push(ts_aliased(x, src)?),
                }
            }
            (named.len() == 1).then(|| named.remove(0))
        }
        _ => None,
    }
}

/// Whether a TypeScript declaration is written in `declare global { … }`.
fn in_declare_global(n: Node) -> bool {
    // `export as namespace Lib;` (a UMD module's global name)
    if is_umd_global(n) {
        return true;
    }
    let mut cur = n.parent();
    while let Some(p) = cur {
        if p.kind_str() == "ambient_declaration" {
            return crate::generic::all_kids(p).iter().any(|c| c.kind_str() == "global");
        }
        if matches!(p.kind_str(), "program" | "class_body" | "internal_module" | "module") {
            return false;
        }
        cur = p.parent();
    }
    false
}

/// The name of TS `export as namespace Lib;`: the global name a UMD module
/// is known by in scripts.
pub fn is_umd_global(n: Node) -> bool {
    n.kind_str() == "identifier"
        && n.parent().is_some_and(|p| {
            p.kind_str() == "export_statement"
                && crate::generic::all_kids(p).iter().any(|c| c.kind_str() == "namespace")
        })
}

/// The lines of the block a TypeScript declaration is written in, when that
/// block is no function's body (there the declaration is the function's)
/// and no file's or namespace's level.
/// Whether a JavaScript file is strict code: a module (an `import` or
/// `export` at its top level) or a script that starts `"use strict"`.
fn js_strict(root: Node, src: &[u8]) -> bool {
    let top = kids(root);
    top.iter().any(|c| matches!(c.kind_str(), "import_statement" | "export_statement"))
        || top
            .iter()
            .find(|c| c.kind_str() != "comment" && c.kind_str() != "hash_bang_line")
            .is_some_and(|c| {
                c.kind_str() == "expression_statement"
                    && matches!(
                        text(*c, src).trim_end_matches(';'),
                        "\"use strict\"" | "'use strict'"
                    )
            })
}

fn ecma_block_scope(n: Node) -> Option<(u32, u32)> {
    let mut cur = n.parent();
    while let Some(p) = cur {
        match p.kind_str() {
            "statement_block" => {
                let owner = p.parent().map(|o| o.kind_str()).unwrap_or("");
                if matches!(
                    owner,
                    "function_declaration"
                        | "generator_function_declaration"
                        | "function_expression"
                        | "function"
                        | "generator_function"
                        | "arrow_function"
                        | "method_definition"
                        | "internal_module"
                        | "module"
                        | "class_static_block"
                        | "ambient_declaration"
                ) {
                    return None;
                }
                return Some((
                    line(p),
                    line(p) + p.end_position().row as u32 - p.start_position().row as u32,
                ));
            }
            "program" | "class_body" => return None,
            _ => cur = p.parent(),
        }
    }
    None
}

/// A Kotlin parameter's function type (`f: (Repo) -> Int`, or one that may
/// be null), which its grammar gives no field.
fn kotlin_function_type(c: Node) -> Option<Node> {
    if c.kind_str() != "parameter" || crate::parse::current() != Some(crate::lang::Lang::Kotlin) {
        return None;
    }
    kids(c).into_iter().find(|x| {
        x.kind_str() == "function_type"
            || (x.kind_str() == "nullable_type"
                && kids(*x).iter().any(|y| {
                    y.kind_str() == "function_type"
                        || (y.kind_str() == "parenthesized_type"
                            && kids(*y).iter().any(|z| z.kind_str() == "function_type"))
                }))
    })
}

/// The parameters a callable declares (`self` / `cls` apart).
fn param_list(n: Node, src: &[u8]) -> Vec<crate::facts::ParamFact> {
    let list = params_field(n).or_else(|| declarator_params(n)).or_else(|| {
        kids(n).into_iter().find(|c| {
            matches!(
                c.kind_str(),
                "function_value_parameters" | "parameter_list" | "formal_parameters"
            )
        })
    });
    // Swift writes the parameters as the declaration's own children
    match list {
        Some(l) => params_in(l, false, src),
        None => params_in(n, true, src),
    }
}

/// The parameters written in `holder`; `only_parameters` when it holds other
/// things beside them.
fn params_in(holder: Node, only_parameters: bool, src: &[u8]) -> Vec<crate::facts::ParamFact> {
    use crate::facts::ParamFact;
    let mut out: Vec<ParamFact> = Vec::new();
    let (mut after_eq, mut vararg) = (false, false);
    // C# puts a lone parameter's type and name directly in its parameter
    // list: read the list as one parameter, not those children as two.
    let mut cursor = holder.walk();
    let raw: Vec<Node> = holder.children(&mut cursor).collect();
    let lone = holder.kind_str() == "parameter"
        || (holder.kind_str() == "parameter_list"
            && raw.iter().any(|c| c.kind_str() == "identifier")
            && raw.iter().any(|c| c.kind_str().contains("type"))
            && !raw.iter().any(|c| c.kind_str() == "parameter"));
    // In a mixed C# parameter list the grammar exposes the final `params`
    // parameter as direct type / identifier children beside `parameter` nodes.
    // Read that tail as one parameter below, not each token as its own.
    let csharp_tail = holder.kind_str() == "parameter_list"
        && raw.iter().any(|c| c.kind_str() == "parameter")
        && raw.iter().any(|c| c.kind_str() == "identifier")
        && raw.iter().any(|c| c.kind_str().contains("type"));
    let children: Vec<Node> = if lone {
        vec![holder]
    } else if csharp_tail {
        raw.iter().copied().filter(|c| c.kind_str() == "parameter").collect()
    } else {
        raw.clone()
    };
    for c in children {
        if !c.is_named() {
            // Kotlin and Swift write a default beside the parameter
            after_eq = c.kind_str() == "=";
            continue;
        }
        if is_comment(&c) {
            continue;
        }
        if after_eq {
            after_eq = false;
            if let Some(last) = out.last_mut() {
                last.optional = true;
            }
            continue;
        }
        if c.kind_str() == "parameter_modifiers" {
            vararg = text(c, src).contains("vararg");
            continue;
        }
        // `internal constructor(…)`: the constructor's own modifiers
        if c.kind_str() == "modifiers" {
            continue;
        }
        if only_parameters && c.kind_str() != "parameter" {
            continue;
        }
        let t = text(c, src);
        if c.kind_str() == "receiver_parameter"
            || (matches!(c.kind_str(), "identifier" | "self_parameter")
                && matches!(t.as_str(), "self" | "cls" | "&self" | "&mut self" | "mut self"))
        {
            continue;
        }
        let typed = locals_of(c, src, true).into_iter().next();
        let name = c
            .by_field("external_name")
            .map(|e| text(e, src))
            .or_else(|| typed.as_ref().map(|(name, ..)| name.clone()))
            .or_else(|| bound_name(c, src))
            // (TS `function run(this: Repo)`: the type `this` has in the body)
            .or_else(|| {
                c.by_field("pattern").filter(|p| p.kind_str() == "this").map(|_| "this".to_string())
            })
            .unwrap_or_default();
        let k = c.kind_str();
        let mut tokens = c.walk();
        let (mut eq, mut dots) = (false, false);
        for x in c.children(&mut tokens) {
            eq |= !x.is_named() && x.kind_str() == "=";
            dots |= x.kind_str() == "..." || x.kind_str() == "variadic_parameter";
        }
        // a function type names no type of its own: `Function` stands for it
        let mut ty = typed.map(|(_, ty, ..)| ty).unwrap_or_default();
        // (Python `stream: Sync | None`: the one type of the union; of
        // several, the first, with all of them kept)
        let mut alts = union_alts(c, src);
        if alts.len() == 1 {
            ty = alts.remove(0);
        } else if let Some(first) = alts.first() {
            ty = first.clone();
        }
        if ty.is_empty() {
            let mut stack = kids(c);
            let mut hops = 0;
            while let Some(x) = stack.pop() {
                hops += 1;
                if x.kind_str().contains("function_type") || x.kind_str() == "lambda_type" {
                    ty = vec!["Function".into()];
                    break;
                }
                if hops < 12
                    && (x.kind_str().contains("type") || x.kind_str().contains("annotation"))
                {
                    stack.extend(kids(x));
                }
            }
        }
        // (Go `repos ...*Repo` is a `[]*Repo`)
        let elem = written_elem(c, src).or_else(|| {
            (k == "variadic_parameter_declaration")
                .then(|| c.by_field("type").and_then(|t| first_type(t, src)))
                .flatten()
        });
        // (Java `Base... a`: an array of Base, its type a child of no field)
        let spread = (k == "spread_parameter")
            .then(|| {
                kids(c).into_iter().find(|x| x.is_named() && x.kind_str() != "variable_declarator")
            })
            .flatten();
        let elem = elem.or_else(|| spread.and_then(|t| first_type(t, src)));
        let cpp_type =
            matches!(crate::parse::current(), Some(crate::lang::Lang::C | crate::lang::Lang::Cpp))
                .then(|| cpp_declared_type(c, &name, src))
                .flatten();
        out.push(ParamFact {
            cpp_type,
            name,
            ty,
            elem,
            keyed: written_keyed(c, src),
            key: written_key(c, src),
            optional: eq
                || k.contains("default")
                || k == "optional_parameter"
                || ["value", "default_value", "default"].iter().any(|f| c.by_field(f).is_some()),
            variadic: std::mem::take(&mut vararg)
                || dots
                || ["splat", "variadic", "spread", "rest"].iter().any(|w| k.contains(w))
                || t.trim_start_matches('(').starts_with("params "),
            passing: (crate::parse::current() == Some(crate::lang::Lang::CSharp))
                .then(|| {
                    t.split_whitespace().find(|w| matches!(*w, "ref" | "in")).map(str::to_string)
                })
                .flatten(),
            written: c
                .by_field("type")
                .or(spread)
                // (Kotlin: a function type, which a lambda's parameters read)
                .or_else(|| kotlin_function_type(c))
                .map(|ty| {
                    let w: String = text(ty, src).split_whitespace().collect();
                    if spread.is_some() {
                        w + "[]"
                    } else {
                        w
                    }
                })
                .unwrap_or_default(),
            alts,
        });
    }
    // C / C++ `int Log(int level, ...)`: the variable arguments
    if matches!(crate::parse::current(), Some(crate::lang::Lang::C | crate::lang::Lang::Cpp))
        && holder.kind_str() == "parameter_list"
        && raw.iter().any(|c| !c.is_named() && c.kind_str() == "...")
    {
        out.push(ParamFact {
            name: "...".to_string(),
            variadic: true,
            written: "...".to_string(),
            ..ParamFact::default()
        });
    }
    if csharp_tail {
        let ty = raw.iter().rev().copied().find(|c| c.kind_str().contains("type"));
        let name = raw
            .iter()
            .rev()
            .find(|c| c.kind_str() == "identifier")
            .map(|c| text(*c, src))
            .unwrap_or_default();
        let written = ty.map(|t| text(t, src).split_whitespace().collect()).unwrap_or_default();
        let tail = raw.iter().map(|c| text(*c, src)).collect::<Vec<_>>().join(" ");
        out.push(ParamFact {
            cpp_type: None,
            name,
            ty: ty.and_then(|t| first_type(t, src)).unwrap_or_default(),
            elem: ty.and_then(|t| written_elem(t, src)),
            keyed: false,
            key: None,
            optional: false,
            variadic: tail.split_whitespace().any(|w| w == "params"),
            passing: tail
                .split_whitespace()
                .find(|w| matches!(*w, "ref" | "in"))
                .map(str::to_string),
            written,
            alts: Vec::new(),
        });
    }
    out
}

fn is_self_member(n: Node, src: &[u8]) -> Option<String> {
    for (obj, member) in MEMBER_FIELDS {
        if let (Some(o), Some(m)) = (n.by_field(obj), n.by_field(member)) {
            let head = path_of(o, src)?;
            if head == ["self"] {
                return Some(text(m, src));
            }
        }
    }
    None
}

/// Typed names a node declares: `(name, type path, declared, field)`.
/// A closure's byte range and the names it binds (name, type path, declared).
type ClosureScope = (usize, usize, Vec<(String, Vec<String>, bool)>);

/// Give each closure parameter a name of its own (`r@1042`) in the uses
/// inside the closure, and a local of that name: `r` in `func(w
/// http.ResponseWriter, r *http.Request) { … }` is the request there and
/// whatever `r` was outside, and an untyped block parameter is no outer name.
fn bind_closure_params(closures: &[ClosureScope], refs: &mut [RefFact], locals: &mut Vec<Local>) {
    if closures.is_empty() {
        return;
    }
    // innermost first: the smallest range that holds a use binds its name
    let mut order: Vec<usize> = (0..closures.len()).collect();
    order.sort_by_key(|&i| closures[i].1 - closures[i].0);
    let mut used = vec![false; closures.len()];
    for r in refs.iter_mut() {
        let Some(head) = r.path.first() else { continue };
        let bare = head.trim_start_matches('$');
        let found = order.iter().copied().find(|&i| {
            let (start, end, params) = &closures[i];
            *start <= r.byte && r.byte < *end && params.iter().any(|(n, _, _)| n == bare)
        });
        if let Some(i) = found {
            let sigil = if head.starts_with('$') { "$" } else { "" };
            r.path[0] = format!("{sigil}{bare}@{}", closures[i].0);
            used[i] = true;
        }
    }
    rename_closure_heads(closures, &order, locals, &mut used);
    for (i, (start, _, params)) in closures.iter().enumerate() {
        if !used[i] {
            continue;
        }
        for (name, path, declared) in params {
            locals.push(Local {
                name: format!("{name}@{start}"),
                path: path.clone(),
                declared: *declared,
                field: false,
                assigned: false,
                value_args: Vec::new(),
                sealed: false,
                keyed: false,
                from_def: None,
                byte: *start,
                until: 0,
                scope: 0,
                after: 0,
                rare: None,
            });
        }
    }
    // and the parameters of a closure inside another, typed from its
    // parameters (`chunk -> chunk.forEach { it.d() }`)
    rename_closure_heads(closures, &order, locals, &mut used);
}

/// Renames the head of a local's path to the closure parameter it names
/// (`name@byte`, as `bind_closure_params` does for uses): a local assigned
/// inside a closure from one of its parameters, or a parameter of a closure
/// inside it typed from one.
fn rename_closure_heads(
    closures: &[ClosureScope],
    order: &[usize],
    locals: &mut [Local],
    used: &mut [bool],
) {
    for l in locals.iter_mut() {
        let Some(head) = l.path.first() else { continue };
        let bare = head.trim_start_matches('$').to_string();
        let found = order.iter().copied().find(|&i| {
            let (start, end, params) = &closures[i];
            // (a closure's own parameter is typed from outside it: `it` in
            // `it.item().let { it.go() }` is the outer lambda's)
            let own = l.byte == *start && l.name == format!("{bare}@{start}");
            !own && *start <= l.byte && l.byte < *end && params.iter().any(|(n, _, _)| *n == bare)
        });
        if let Some(i) = found {
            let sigil = if head.starts_with('$') { "$" } else { "" };
            l.path[0] = format!("{sigil}{bare}@{}", closures[i].0);
            used[i] = true;
        }
    }
}

/// A closure's parameter: its name, the path of its type, whether declared.
type Param = (String, Vec<String>, bool);

/// The names a closure binds: `|headers|` (Ruby, Rust), `x -> …` (Java),
/// `{ property -> … }` (Kotlin), `item => …` (JS, C#), `lambda x: …`,
/// `rescue => e`. Typed where the source writes a type, else untyped: either
/// way the name is not an outer one.
fn closure_params(n: Node, src: &[u8]) -> Vec<Param> {
    let mut stack: Vec<(Node, usize)> = match n.kind_str() {
        "block_parameters"
        | "lambda_parameters"
        | "closure_parameters"
        | "inferred_parameters"
        | "exception_variable" => vec![(n, 0)],
        // C++ puts the parameter list under its lambda declarator.
        "lambda_expression" if crate::parse::current() == Some(crate::lang::Lang::Cpp) => n
            .by_field("declarator")
            .and_then(|d| d.by_field("parameters"))
            .into_iter()
            .map(|p| (p, 0))
            .collect(),
        "arrow_function"
        | "function_expression"
        | "lambda_expression"
        | "anonymous_method_expression"
        | "anonymous_function"
        | "anonymous_function_creation_expression"
        | "func_literal"
        | "lambda" => ["parameter", "parameters"]
            .iter()
            .filter_map(|f| n.by_field(f))
            // (Kotlin's `fun(r: Repo) { … }` gives its list no field)
            .chain(
                (n.kind_str() == "anonymous_function")
                    .then(|| {
                        kids(n).into_iter().find(|c| c.kind_str() == "function_value_parameters")
                    })
                    .flatten(),
            )
            .map(|p| (p, 0))
            .collect(),
        // Swift `{ p in … }`, `{ (p: Plane) -> Pilot in … }`
        "lambda_literal" => n
            .by_field("type")
            .into_iter()
            .flat_map(kids)
            .filter(|c| c.kind_str() == "lambda_function_type_parameters")
            .flat_map(kids)
            .map(|p| (p, 0))
            .collect(),
        _ => return Vec::new(),
    };
    // in the order written: which parameter is the first matters (an
    // element, an index); `_` keeps its place
    let mut out: Vec<(usize, Param)> = Vec::new();
    while let Some((p, depth)) = stack.pop() {
        let k = p.kind_str();
        // (C# `d => …`: the parameter is the node itself)
        if matches!(k, "identifier" | "simple_identifier" | "variable_name" | "implicit_parameter")
        {
            let name =
                if k == "implicit_parameter" { Some(text(p, src)) } else { bound_name(p, src) };
            if let Some(name) = name {
                if !matches!(name.as_str(), "self" | "this") {
                    out.push((p.start_byte(), (name, Vec::new(), false)));
                }
            }
            continue;
        }
        if k.contains("type") || depth > 5 {
            continue;
        }
        // JS / TS `([key, value], index) => …`, `({ a, b: c }) => …`: every
        // name the pattern binds is the closure's
        if k == "shorthand_property_identifier_pattern" {
            out.push((p.start_byte(), (text(p, src), Vec::new(), false)));
            continue;
        }
        if k == "pair_pattern" {
            stack.extend(p.by_field("value").map(|v| (v, depth + 1)));
            continue;
        }
        if matches!(k, "array_pattern" | "object_pattern" | "rest_pattern" | "assignment_pattern") {
            let inner = if k == "assignment_pattern" {
                p.by_field("left").into_iter().collect()
            } else {
                kids(p)
            };
            stack.extend(inner.into_iter().map(|c| (c, depth + 1)));
            continue;
        }
        if let Some(pattern) = p
            .by_field("pattern")
            .filter(|x| matches!(x.kind_str(), "array_pattern" | "object_pattern"))
        {
            stack.push((pattern, depth + 1));
            continue;
        }
        let typed = locals_of(p, src, true);
        if !typed.is_empty() {
            out.extend(
                typed
                    .into_iter()
                    .map(|(name, path, declared, _)| (p.start_byte(), (name, path, declared))),
            );
            continue;
        }
        // a parameter with a default or a pattern: its name, not its value
        match p.by_field("name").or_else(|| p.by_field("pattern")) {
            Some(name) => stack.push((name, depth + 1)),
            None => stack.extend(kids(p).into_iter().map(|c| (c, depth + 1))),
        }
    }
    out.sort_by_key(|(byte, _)| *byte);
    out.into_iter().map(|(_, param)| param).collect()
}

/// The parameter of a parameter list (or the parameter itself) that declares
/// `name`.
fn param_node<'t>(ps: Node<'t>, name: &str, src: &[u8]) -> Option<Node<'t>> {
    let mut stack = vec![(ps, 0)];
    while let Some((n, depth)) = stack.pop() {
        let k = n.kind_str();
        if k.contains("parameter") && !k.ends_with("parameters") && !k.ends_with("_list") {
            if locals_of(n, src, true).iter().any(|(x, ..)| x == name) {
                return Some(n);
            }
            continue;
        }
        if depth < 3 {
            stack.extend(kids(n).into_iter().map(|c| (c, depth + 1)));
        }
    }
    None
}

/// How many type arguments a call writes for what it calls: C#
/// `client.Get<User>(id)` (the called name is a `generic_name`), Java
/// `this.<User>get(id)`.
/// The last names of the type arguments a Rust `generic_type` is written
/// with: `RequestBuilder<WithBody, u8>` gives `["WithBody", "u8"]`, a
/// lifetime nothing.
fn rust_targ_names(generic: Node, src: &[u8]) -> Vec<String> {
    let Some(list) = generic.by_field("type_arguments") else { return Vec::new() };
    kids(list)
        .into_iter()
        .filter_map(|a| match a.kind_str() {
            "type_identifier" | "primitive_type" => Some(text(a, src)),
            "scoped_type_identifier" => a.by_field("name").map(|x| text(x, src)),
            "generic_type" => a.by_field("type").map(|t| {
                let t = t.by_field("name").unwrap_or(t);
                text(t, src)
            }),
            _ => None,
        })
        .collect()
}

/// Rust `Type::<A>::f()`: the type arguments of the type before the name
/// called (`["A"]`), where the call writes them.
fn rust_path_targs(n: Node, src: &[u8]) -> Vec<String> {
    let Some(f) = n.by_field("function").filter(|f| f.kind_str() == "scoped_identifier") else {
        return Vec::new();
    };
    match f.by_field("path") {
        Some(p) if p.kind_str() == "generic_type" => rust_targ_names(p, src),
        _ => Vec::new(),
    }
}

/// TS `make<Repo>()`: the path of its first explicit type argument. On
/// `make<Repo>().find()`, the outer reference carries it too, as Go's does.
fn ts_path_targs(n: Node, src: &[u8]) -> Vec<String> {
    if let Some(list) = n.by_field("type_arguments") {
        return kids(list)
            .into_iter()
            .find(|c| c.is_named())
            .and_then(|t| path_of(t, src))
            .unwrap_or_default();
    }
    n.by_field("function")
        .filter(|f| f.kind_str() == "member_expression")
        .and_then(|f| f.by_field("object"))
        .filter(|o| o.kind_str() == "call_expression")
        .map(|o| ts_path_targs(o, src))
        .unwrap_or_default()
}

/// C++ `storage.get_all<User>()`, `db->load<person>(id)`, `make<T>()`: the
/// path of the first explicit type argument of the function called.
fn cpp_path_targs(n: Node, src: &[u8]) -> Vec<String> {
    let Some(mut f) = n.by_field("function") else { return Vec::new() };
    if f.kind_str() == "field_expression" {
        match f.by_field("field") {
            Some(x) => f = x,
            None => return Vec::new(),
        }
    }
    if !matches!(f.kind_str(), "template_method" | "template_function") {
        return Vec::new();
    }
    f.by_field("arguments")
        .and_then(|a| kids(a).into_iter().find(|c| c.kind_str() == "type_descriptor"))
        .and_then(|d| d.by_field("type"))
        .and_then(|t| path_of(t, src))
        .unwrap_or_default()
}

/// C++ sqlite_orm `make_table("users", make_column("id", &User::id), …)`:
/// the type its columns are members of (the last name of `User`) and the
/// table, lower-cased as every data model's is.
fn sqlite_orm_table(n: Node, src: &[u8]) -> Option<(String, String)> {
    let callee = n.by_field("function")?;
    let name = match callee.kind_str() {
        "identifier" => text(callee, src),
        "qualified_identifier" => text(callee, src).rsplit("::").next()?.to_string(),
        _ => return None,
    };
    if name != "make_table" && name != "make_without_rowid_table" {
        return None;
    }
    let args: Vec<Node> =
        n.by_field("arguments").map(kids)?.into_iter().filter(|c| !is_comment(c)).collect();
    let first = args.first().filter(|a| a.kind_str() == "string_literal")?;
    let table = string_value(*first, src).to_ascii_lowercase();
    // the first `&T::member` among the columns' arguments
    let mut stack: Vec<Node> = args[1..].iter().rev().copied().collect();
    while let Some(a) = stack.pop() {
        if a.kind_str() == "pointer_expression" {
            if let Some(q) =
                a.by_field("argument").filter(|q| q.kind_str() == "qualified_identifier")
            {
                let t = text(q, src);
                let mut parts: Vec<&str> = t.split("::").map(str::trim).collect();
                parts.pop();
                if let Some(ty) = parts.last().filter(|p| !p.is_empty()) {
                    let ty = ty.split('<').next().unwrap_or(ty).trim().to_string();
                    return Some((ty, table));
                }
            }
        }
        let mut ks = kids(a);
        ks.reverse();
        stack.extend(ks);
    }
    None
}

/// Go `Zero[Item]()`: the path of its first explicit type argument. On
/// `Zero[Item]().Run()`, the outer reference carries it too, since that is
/// the reference whose result type the resolver is asking about.
fn go_path_targs(n: Node, src: &[u8]) -> Vec<String> {
    let Some(f) = n.by_field("function") else { return Vec::new() };
    if f.kind_str() == "index_expression" {
        let Some(object) = f.by_field("operand") else { return Vec::new() };
        if !go_instantiation(f, object, src) {
            return Vec::new();
        }
        let mut cursor = f.walk();
        return f
            .children_by_field_name("index", &mut cursor)
            .next()
            .and_then(|i| path_of(i, src))
            .unwrap_or_default();
    }
    if f.kind_str() == "selector_expression" {
        return f
            .by_field("operand")
            .filter(|o| o.kind_str() == "call_expression")
            .map(|o| go_path_targs(o, src))
            .unwrap_or_default();
    }
    Vec::new()
}

fn call_targs(n: Node) -> u8 {
    let called = n.by_field("function").map(|f| {
        if f.kind_str() == "member_access_expression" {
            f.by_field("name").unwrap_or(f)
        } else {
            f
        }
    });
    let list = called
        .filter(|x| x.kind_str() == "generic_name")
        .and_then(|x| kids(x).into_iter().find(|c| c.kind_str() == "type_argument_list"))
        .or_else(|| n.by_field("type_arguments"))
        // Kotlin `b.get<Int>("x")`: the call suffix's type arguments
        .or_else(|| {
            kids(n)
                .into_iter()
                .find(|c| c.kind_str() == "call_suffix")
                .and_then(|s| kids(s).into_iter().find(|c| c.kind_str() == "type_arguments"))
        });
    list.map(|l| kids(l).len().min(255) as u8).unwrap_or(0)
}

/// A name a statement binds: name, path, declared, the range it holds in.
type Bound = (String, Vec<String>, bool, Option<(usize, usize)>);

/// Names a statement binds whose type the source states at the binding:
/// `(name, path, declared, range)`. A loop variable written with its type (Java
/// `for (Pet pet : pets)`, C# `foreach (Pet pet in pets)`), a type pattern
/// (Java `o instanceof Pet p`, C# `o is Pet p`, `case Pet p:`), and a name
/// bound to what a wrapper holds: Rust `if let Some(p) = e`, `while let`,
/// `let Some(p) = e else { … }`, a `match` arm's `Some(p)` / `Ok(p)` or the
/// fields of an enum variant, Swift `if let p = e` / `guard let p = e`. A
/// pattern that writes no name (`x is Foo`) binds none. The range is where
/// the name holds when that is narrower than the block around: a `match`
/// arm's bindings are the arm's (r[names.scopes.pattern-bindings.match-arm]).
/// Where a Java pattern variable is in scope (JLS 6.3.1): of an `instanceof`
/// in the condition of an `if`, `while` or `?:`, the branch its match is true
/// in; negated (`!(o instanceof T t)`), the `else` branch, or after an `if` or
/// `while` that has none (`(start, 0)`: to the end of the block around). Of a
/// pattern elsewhere (an argument, a `return`): nothing narrower than the
/// block (`None`).
fn java_pattern_scope(inst: Node, anc: &[Node]) -> Option<(usize, usize)> {
    let mut negated = false;
    let mut conjunct = false;
    let mut from = inst;
    for a in anc.iter().rev() {
        match a.kind_str() {
            "parenthesized_expression" => {}
            "unary_expression" => {
                if a.by_field("operator").map(|o| o.kind_str()) != Some("!") {
                    return None;
                }
                negated = !negated;
            }
            "binary_expression" => {
                let op = a.by_field("operator").map(|o| o.kind_str());
                // `a && b`: true in b and where the whole is; `a || b`: false
                // in b and where the whole is false
                match op {
                    Some("&&") if !negated => conjunct = true,
                    Some("||") if negated => conjunct = true,
                    _ => return None,
                }
            }
            "if_statement" | "while_statement" | "ternary_expression" => {
                if a.by_field("condition").map(|c| c.id()) != Some(from.id()) {
                    return None;
                }
                let then = a.by_field("consequence").or_else(|| a.by_field("body"));
                let other = a.by_field("alternative");
                return if !negated {
                    then.map(|t| (inst.start_byte(), t.end_byte()))
                } else if let Some(o) = other {
                    Some((o.start_byte(), o.end_byte()))
                } else if a.kind_str() == "ternary_expression" || conjunct {
                    None
                } else {
                    Some((a.end_byte(), 0))
                };
            }
            _ => return None,
        }
        from = *a;
    }
    None
}

/// The scope of a Java type or record pattern's variable: the switch rule or
/// group of its case label (JLS 6.3.3), or that of the `instanceof` it is
/// written in.
fn java_pattern_home(anc: &[Node]) -> Option<(usize, usize)> {
    for (i, a) in anc.iter().enumerate().rev() {
        match a.kind_str() {
            "switch_label" => {
                let rule = anc[..i].iter().rev().find(|r| {
                    matches!(r.kind_str(), "switch_rule" | "switch_block_statement_group")
                })?;
                return Some((a.start_byte(), rule.end_byte()));
            }
            "instanceof_expression" => return java_pattern_scope(*a, &anc[..i]),
            "pattern"
            | "type_pattern"
            | "record_pattern"
            | "record_pattern_body"
            | "record_pattern_component" => {}
            _ => return None,
        }
    }
    None
}

/// The names a JS / TS binding pattern binds: `e`, `{ a, b: c }`,
/// `[x, ...rest]`, `{ a = 1 }` (never the default's names).
fn ecma_pattern_names(p: Node, src: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![(p, 0usize)];
    while let Some((p, depth)) = stack.pop() {
        if depth > 8 {
            continue;
        }
        match p.kind_str() {
            "identifier" | "shorthand_property_identifier_pattern" => out.push(text(p, src)),
            "pair_pattern" => stack.extend(p.by_field("value").map(|v| (v, depth + 1))),
            "assignment_pattern" | "object_assignment_pattern" => {
                stack.extend(p.by_field("left").map(|v| (v, depth + 1)))
            }
            "array_pattern" | "object_pattern" | "rest_pattern" => {
                stack.extend(kids(p).into_iter().map(|c| (c, depth + 1)))
            }
            _ => {}
        }
    }
    out.reverse();
    out
}

fn bound_by_pattern(n: Node, src: &[u8], anc: &[Node]) -> Vec<Bound> {
    let mut out: Vec<Bound> = Vec::new();
    if matches!(n.kind_str(), "if_statement" | "expression_statement")
        && matches!(
            crate::parse::current(),
            Some(crate::lang::Lang::TypeScript | crate::lang::Lang::Tsx)
        )
    {
        return ts_narrowing(n, src, anc);
    }
    if crate::parse::current() == Some(crate::lang::Lang::Kotlin)
        && matches!(
            n.kind_str(),
            "if_expression"
                | "conjunction_expression"
                | "when_expression"
                | "as_expression"
                | "assignment"
                | "call_expression"
        )
    {
        return kotlin_narrowing(n, src, anc);
    }
    // Go `switch v := x.(type) { case *Repo: … }`: in a clause of one type v
    // is that type, in one of several, `nil` or `default` what x is (the
    // spec's "Type switches"); each clause is a block of its own
    if n.kind_str() == "type_switch_statement"
        && crate::parse::current() == Some(crate::lang::Lang::Go)
    {
        let Some(name) = n
            .by_field("alias")
            .and_then(|a| kids(a).into_iter().find(|c| c.kind_str() == "identifier"))
            .map(|a| text(a, src))
            .filter(|a| a != "_")
        else {
            return out;
        };
        let guard = n.by_field("value").and_then(|v| path_of(v, src)).filter(|p| p[0] != UNKNOWN);
        for clause in kids(n) {
            if !matches!(clause.kind_str(), "type_case" | "default_case") {
                continue;
            }
            let mut cursor = clause.walk();
            let types: Vec<Node> = clause.children_by_field_name("type", &mut cursor).collect();
            let path = match types.as_slice() {
                [one] if text(*one, src) != "nil" => first_type(*one, src),
                _ => guard.clone(),
            };
            if let Some(path) = path {
                out.push((
                    name.clone(),
                    path,
                    false,
                    Some((clause.start_byte(), clause.end_byte())),
                ));
            }
        }
        return out;
    }
    let typed = |ty: Option<Node>, name: Option<Node>, out: &mut Vec<_>| {
        let ty = ty.and_then(|t| first_type(t, src));
        let name = name.filter(|x| x.kind_str() == "identifier").map(|x| text(x, src));
        if let (Some(ty), Some(name)) = (ty, name) {
            out.push((name, ty, true, None));
        }
    };
    let java = crate::parse::current() == Some(crate::lang::Lang::Java);
    match n.kind_str() {
        // Scala `case r: Repo =>`, Java `try (Repo r = open())`
        "typed_pattern" => typed(n.by_field("type"), n.by_field("pattern"), &mut out),
        "resource" => {
            typed(n.by_field("type"), n.by_field("name"), &mut out);
            // `try (var r = open())`: what its value is
            let var = n.by_field("type").is_some_and(|t| text(t, src) == "var");
            if let (true, Some(name), Some(value)) = (var, n.by_field("name"), n.by_field("value"))
            {
                if let Some(path) =
                    value_type(value, src).filter(|p| p.first().is_some_and(|h| h != UNKNOWN))
                {
                    out.push((text(name, src), path, false, None));
                }
            }
            // Java: the rest of the resources and the try block, never a
            // catch or finally block (JLS 14.20.3)
            if java {
                let body = anc
                    .iter()
                    .rev()
                    .find(|a| a.kind_str() == "try_with_resources_statement")
                    .and_then(|t| t.by_field("body"));
                if let Some(body) = body {
                    for b in &mut out {
                        b.3 = Some((n.start_byte(), body.end_byte()));
                    }
                }
            }
        }
        "enhanced_for_statement" | "foreach_statement" => {
            let name = n.by_field("name").or_else(|| n.by_field("left"));
            typed(n.by_field("type"), name, &mut out);
            // Java: the loop's body, not the expression iterated (JLS 14.14.2)
            if let Some(body) = n.by_field("body").filter(|_| java) {
                for b in &mut out {
                    b.3 = Some((body.start_byte(), body.end_byte()));
                }
            }
        }
        "instanceof_expression" => {
            typed(n.by_field("right"), n.by_field("name"), &mut out);
            if java {
                let range = java_pattern_scope(n, anc);
                for b in &mut out {
                    b.3 = range;
                }
            }
        }
        // Java `case Repo r ->`, `o instanceof Box(Repo r)`: the type, then
        // the name, with no field names
        "type_pattern" | "record_pattern_component" if java => {
            let named = kids(n);
            let name = named.last().copied().filter(|x| x.kind_str() == "identifier");
            let ty = named.first().copied().filter(|t| t.kind_str() != "identifier");
            let var = ty.is_some_and(|t| text(t, src) == "var");
            if named.len() == 2 && !var {
                typed(ty, name, &mut out);
            }
            // `Holder(var r)`: the record's component of that position
            // (JLS 14.30.1)
            if let (true, Some(name), Some(body)) = (var, name, anc.last()) {
                let record = anc
                    .len()
                    .checked_sub(2)
                    .map(|i| anc[i])
                    .filter(|r| r.kind_str() == "record_pattern")
                    .and_then(|r| kids(r).into_iter().next())
                    .and_then(|t| path_of(t, src));
                let at = kids(*body)
                    .into_iter()
                    .filter(|c| c.kind_str().starts_with("record_pattern"))
                    .position(|c| c.id() == n.id());
                if let (Some(mut path), Some(at)) = (record, at) {
                    path.push(tuple_part(at));
                    out.push((text(name, src), path, false, None));
                }
            }
            let range = java_pattern_home(anc);
            for b in &mut out {
                b.3 = range;
            }
        }
        // Swift `catch { … }`: an implicit `error` of the type `Error`
        // (The Swift Programming Language, "Error Handling")
        "catch_block"
            if crate::parse::current() == Some(crate::lang::Lang::Swift)
                && n.by_field("error").is_none() =>
        {
            out.push((
                "error".to_string(),
                vec!["Error".to_string()],
                true,
                Some((n.start_byte(), n.end_byte())),
            ));
        }
        // Kotlin `catch (e: Fault) { … }`: the catch block
        "catch_block" if crate::parse::current() == Some(crate::lang::Lang::Kotlin) => {
            let ty = kids(n).into_iter().find(|c| c.kind_str() == "user_type");
            let name = kids(n).into_iter().find(|c| c.kind_str() == "simple_identifier");
            if let (Some(ty), Some(name)) = (ty.and_then(|t| first_type(t, src)), name) {
                out.push((text(name, src), ty, true, Some((n.start_byte(), n.end_byte()))));
            }
        }
        // Java `catch (Fail e) { … }`: the catch block (JLS 14.20)
        "catch_formal_parameter" if java => {
            let types: Vec<Node> = kids(n)
                .into_iter()
                .filter(|c| c.kind_str() == "catch_type")
                .flat_map(kids)
                .collect();
            // (of a multi-catch, the first alternative: a member the code
            // can use is one of their lub, which each of them inherits)
            if let Some(first) = types.first() {
                typed(Some(*first), n.by_field("name"), &mut out);
            }
            let body = anc
                .last()
                .filter(|c| c.kind_str() == "catch_clause")
                .and_then(|c| c.by_field("body"));
            if let Some(body) = body {
                for b in &mut out {
                    b.3 = Some((body.start_byte(), body.end_byte()));
                }
            }
        }
        "declaration_pattern" => {
            let csharp = crate::parse::current() == Some(crate::lang::Lang::CSharp);
            let implicit =
                csharp && n.by_field("type").is_some_and(|t| t.kind_str() == "implicit_type");
            if implicit {
                // C# `value is var bound`: the binding has the input's type,
                // not a type named `var` (C# standard, pattern variables).
                if let Some(path) = anc
                    .last()
                    .filter(|p| p.kind_str() == "is_pattern_expression")
                    .and_then(|p| p.by_field("expression"))
                    .and_then(|v| path_of(v, src))
                    .filter(|p| !p.iter().any(|s| s == UNKNOWN))
                {
                    if let Some(name) = n.by_field("name").map(|x| text(x, src)) {
                        out.push((name, path, false, None));
                    }
                }
            } else {
                typed(n.by_field("type"), n.by_field("name"), &mut out);
            }
            // A switch pattern variable belongs to its section or arm alone:
            // neither another section nor another arm can refer to it.
            if csharp {
                if let Some(scope) = anc
                    .last()
                    .filter(|p| matches!(p.kind_str(), "switch_section" | "switch_expression_arm"))
                {
                    for binding in &mut out {
                        binding.3 = Some((scope.start_byte(), scope.end_byte()));
                    }
                }
            }
        }
        // JS / TS `catch (e)`, `catch ({ message })`: the names are the
        // catch block's alone (ECMAScript CatchClauseEvaluation)
        "catch_clause"
            if matches!(
                crate::parse::current(),
                Some(
                    crate::lang::Lang::JavaScript
                        | crate::lang::Lang::TypeScript
                        | crate::lang::Lang::Tsx
                )
            ) =>
        {
            if let (Some(p), Some(body)) = (n.by_field("parameter"), n.by_field("body")) {
                for name in ecma_pattern_names(p, src) {
                    out.push((name, Vec::new(), false, Some((body.start_byte(), body.end_byte()))));
                }
            }
        }
        "catch_declaration" if crate::parse::current() == Some(crate::lang::Lang::CSharp) => {
            typed(n.by_field("type"), n.by_field("name"), &mut out);
            // The exception variable covers both the filter and the body, and
            // ends with the catch clause.
            if let Some(scope) = anc.last().filter(|p| p.kind_str() == "catch_clause") {
                for binding in &mut out {
                    binding.3 = Some((scope.start_byte(), scope.end_byte()));
                }
            }
        }
        "let_condition" | "let_declaration" => {
            let pattern = n.by_field("pattern");
            let scrutinee = n.by_field("value");
            let value = scrutinee.and_then(|v| held_path(v, src));
            // (`let (a, b) = f();` of plain names is `destructured`'s unless
            // the source writes the type of the value being taken apart)
            let plain_tuple = |p: Node| {
                n.kind_str() == "let_declaration"
                    && p.kind_str() == "tuple_pattern"
                    && kids(p).iter().all(|c| matches!(c.kind_str(), "identifier" | "mut_pattern"))
            };
            let written = n
                .by_field("type")
                .or_else(|| scrutinee.and_then(|v| rust_scrutinee_type(v, src, anc)));
            match (pattern, written) {
                (Some(p), Some(t)) if p.kind_str() != "identifier" => {
                    let mut found = Vec::new();
                    rust_pattern_binds(p, value, Some(t), src, anc, &mut found, 0);
                    out.extend(found.into_iter().map(|(a, b, c)| (a, b, c, None)));
                }
                (Some(p), _) if !plain_tuple(p) => out.extend(
                    held_by_pattern(p, value.as_deref(), src, anc)
                        .into_iter()
                        .map(|(a, b, c)| (a, b, c, None)),
                ),
                _ => {}
            }
            if n.kind_str() == "let_condition" {
                // A condition binding covers the operands after it and the
                // selected body, never an `else` block or code after a loop.
                let range = anc.iter().rev().find_map(|a| match a.kind_str() {
                    "if_expression" => {
                        a.by_field("consequence").map(|body| (n.start_byte(), body.end_byte()))
                    }
                    "while_expression" => Some((n.start_byte(), a.end_byte())),
                    _ => None,
                });
                if let Some(range) = range {
                    for binding in &mut out {
                        binding.3 = Some(range);
                    }
                }
            }
        }
        // Rust `fn run((a, b): (A, B))`: a parameter that takes its value apart
        "parameter" if crate::parse::current() == Some(crate::lang::Lang::Rust) => {
            if let (Some(p), Some(t)) = (n.by_field("pattern"), n.by_field("type")) {
                if !matches!(p.kind_str(), "identifier" | "self" | "mut_pattern") {
                    let mut found = Vec::new();
                    rust_pattern_binds(p, None, Some(t), src, anc, &mut found, 0);
                    out.extend(found.into_iter().map(|(a, b, c)| (a, b, c, None)));
                }
            }
        }
        // Rust `for (k, v) in xs`: the parts of each element
        "for_expression" if crate::parse::current() == Some(crate::lang::Lang::Rust) => {
            let item_ty = n
                .by_field("value")
                .and_then(|v| first_type_argument(rust_parameter_type(v, src, anc)?))
                .filter(|t| t.kind_str() == "tuple_type");
            let p = n.by_field("pattern").filter(|p| {
                p.kind_str() != "identifier" && (item_ty.is_some() || pair_names(*p, src).is_none())
            });
            let of = n.by_field("value").and_then(|v| path_of(v, src)).filter(|v| v[0] != UNKNOWN);
            if let Some(p) = p {
                let mut found = Vec::new();
                let each = of.map(|mut v| {
                    v.push(ITERATED.into());
                    v
                });
                rust_pattern_binds(p, each, item_ty, src, anc, &mut found, 0);
                let range = Some((n.start_byte(), n.end_byte()));
                out.extend(found.into_iter().map(|(a, b, c)| (a, b, c, range)));
            }
        }
        "match_expression" => {
            let scrutinee = n.by_field("value");
            let value = scrutinee.and_then(|v| held_path(v, src));
            let arms = n.by_field("body").map(kids).unwrap_or_default();
            for arm in arms.into_iter().filter(|a| a.kind_str() == "match_arm") {
                let pattern = arm.by_field("pattern").and_then(|p| kids(p).into_iter().next());
                if let Some(p) = pattern {
                    let arm_range = Some((arm.start_byte(), arm.end_byte()));
                    let tuple_values =
                        scrutinee.filter(|v| v.kind_str() == "tuple_expression").map(kids);
                    if let (Some(values), "tuple_pattern") = (tuple_values, p.kind_str()) {
                        for (part, v) in pattern_items(p, None).into_iter().zip(values) {
                            let mut found = Vec::new();
                            rust_pattern_binds(
                                part,
                                held_path(v, src),
                                rust_scrutinee_type(v, src, anc),
                                src,
                                anc,
                                &mut found,
                                0,
                            );
                            out.extend(found.into_iter().map(|(a, b, c)| (a, b, c, arm_range)));
                        }
                    } else {
                        out.extend(
                            held_by_pattern(p, value.as_deref(), src, anc)
                                .into_iter()
                                .map(|(a, b, c)| (a, b, c, arm_range)),
                        );
                    }
                }
            }
        }
        // Swift `case .first(let r):`, `case let (a, b):`, `case let r as
        // Repo:`: what each name of the entry's patterns holds, in the entry
        "switch_entry" if crate::parse::current() == Some(crate::lang::Lang::Swift) => {
            let subject = anc
                .last()
                .filter(|s| s.kind_str() == "switch_statement")
                .and_then(|s| s.by_field("expr"))
                .and_then(|v| held_path(v, src))
                .filter(|p| p[0] != UNKNOWN);
            if let Some(subject) = subject {
                let range = Some((n.start_byte(), n.end_byte()));
                for sp in kids(n).into_iter().filter(|c| c.kind_str() == "switch_pattern") {
                    for p in kids(sp).into_iter().filter(|c| c.kind_str() == "pattern") {
                        let mut found = Vec::new();
                        swift_pattern_binds(p, subject.clone(), false, src, &mut found);
                        out.extend(found.into_iter().map(|(a, b)| (a, b, false, range)));
                    }
                }
            }
        }
        // Swift: `bound_identifier`, `=`, then the value, once per binding
        "if_statement" | "guard_statement" => {
            let mut cursor = n.walk();
            let all: Vec<(Option<&str>, Node)> = n
                .children(&mut cursor)
                .enumerate()
                .map(|(i, c)| (n.field_name_for_child(i as u32), c))
                .collect();
            // where the names are bound (TSPL 'If Statement', 'Guard
            // Statement'): an `if`'s in its first block, a `guard`'s from
            // the end of the statement to the end of the block around it
            let range = if n.kind_str() == "guard_statement" {
                anc.last().map(|b| (n.end_byte(), b.end_byte()))
            } else {
                let open = all.iter().position(|(_, c)| c.kind_str() == "{");
                let close = open.and_then(|o| {
                    all.iter().skip(o).position(|(_, c)| c.kind_str() == "}").map(|x| x + o)
                });
                open.zip(close).map(|(o, c)| (all[o].1.start_byte(), all[c].1.end_byte()))
            };
            // `if case .second(let item) = b`: the case's name, its
            // patterns, then `=` and the value
            if let Some(at) =
                all.iter().position(|(f, c)| *f == Some("condition") && c.kind_str() == "case")
            {
                let eq = all.iter().skip(at).position(|(_, c)| c.kind_str() == "=").map(|e| e + at);
                let value = eq
                    .and_then(|e| all.get(e + 1))
                    .and_then(|(_, v)| held_path(*v, src))
                    .filter(|p| p[0] != UNKNOWN);
                if let (Some(e), Some(value)) = (eq, value) {
                    let between = &all[at + 1..e];
                    let case = between
                        .iter()
                        .find(|(_, c)| c.kind_str() == "simple_identifier")
                        .map(|(_, c)| text(*c, src));
                    let subs: Vec<Node> = between
                        .iter()
                        .filter(|(_, c)| c.kind_str() == "pattern")
                        .map(|(_, c)| *c)
                        .collect();
                    let binding =
                        between.iter().any(|(_, c)| c.kind_str() == "value_binding_pattern");
                    let mut found = Vec::new();
                    match case {
                        Some(case) => {
                            for (i, sub) in subs.iter().enumerate() {
                                let mut v = value.clone();
                                v.push(case.clone());
                                v.push(format!("[#{i}]"));
                                swift_pattern_binds(*sub, v, binding, src, &mut found);
                            }
                        }
                        None => {
                            for sub in subs {
                                swift_pattern_binds(sub, value.clone(), binding, src, &mut found);
                            }
                        }
                    }
                    out.extend(found.into_iter().map(|(a, b)| (a, b, false, range)));
                }
                return out;
            }
            for (i, (field, c)) in all.iter().enumerate() {
                if *field != Some("bound_identifier") {
                    continue;
                }
                let name = text(*c, src);
                let eq = all.get(i + 1).is_some_and(|(_, x)| x.kind_str() == "=");
                let value = all.get(i + 2).filter(|_| eq).and_then(|(_, v)| held_path(*v, src));
                // `if let pet {`, `if let pet = pet`, `guard let self`: the
                // name goes on meaning what it meant
                let Some(mut path) = value else { continue };
                if path[0] == UNKNOWN || path == [name.clone()] || name == "self" {
                    continue;
                }
                path.push(OPENED.into());
                out.push((name, path, false, range));
            }
        }
        _ => {}
    }
    out
}

/// The types a Swift enumeration case carries (`case first(Repo)`, `case
/// pair(a: Repo, b: Other)`), in order; nothing for a case written with
/// others on one line (`case a(Int), b(Repo)`).
fn swift_case_payload(n: Node, src: &[u8]) -> Vec<Vec<String>> {
    let names = kids(n).into_iter().filter(|c| c.kind_str() == "simple_identifier").count();
    let Some(params) = n.by_field("data_contents").filter(|_| names == 1) else {
        return Vec::new();
    };
    let mut cursor = params.walk();
    let types: Vec<Node> = params
        .children(&mut cursor)
        .enumerate()
        .filter(|(i, _)| params.field_name_for_child(*i as u32) == Some("name"))
        .map(|(_, c)| c)
        .filter(|c| c.kind_str() != "simple_identifier")
        .collect();
    types.into_iter().map(|t| first_type(t, src).unwrap_or_default()).collect()
}

/// The names a Swift pattern binds and what each holds, `value` being the
/// path of what the pattern matches (TSPL 'Patterns'): a case pattern's
/// parts are the case's payload (`[value, case, [#i]]`), a tuple pattern's
/// the tuple's parts, `let r as Repo` a Repo; `binding` is a `let` / `var`
/// written around the pattern.
fn swift_pattern_binds(
    p: Node,
    value: Vec<String>,
    binding: bool,
    src: &[u8],
    out: &mut Vec<(String, Vec<String>)>,
) {
    if out.len() > 32 || value.len() > 24 {
        return;
    }
    let ks = kids(p);
    let binding = binding || ks.iter().any(|c| c.kind_str() == "value_binding_pattern");
    // `let r as Repo`: what is bound is a Repo
    let cast = p.by_field("name").filter(|t| t.kind_str() != "simple_identifier");
    let value = match cast.and_then(|t| first_type(t, src)) {
        Some(t) => t,
        None => value,
    };
    if let Some(b) = p.by_field("bound_identifier") {
        out.push((text(b, src), value));
        return;
    }
    let subs: Vec<Node> = ks.iter().copied().filter(|c| c.kind_str() == "pattern").collect();
    let case = ks.iter().find(|c| c.kind_str() == "simple_identifier").map(|c| text(*c, src));
    match case {
        // `.first(let r)`: the case's payload, part by part
        Some(case) if !subs.is_empty() => {
            for (i, sub) in subs.into_iter().enumerate() {
                let mut v = value.clone();
                v.push(case.clone());
                v.push(format!("[#{i}]"));
                swift_pattern_binds(sub, v, binding, src, out);
            }
        }
        // a name under `let` (`case let .first(item)`'s `item`)
        Some(name) if binding && cast.is_none() => out.push((name, value)),
        // `(a, b)`: the tuple's parts; `let r as Repo`'s pattern
        None if cast.is_some() => {
            for sub in subs {
                swift_pattern_binds(sub, value.clone(), binding, src, out);
            }
        }
        None => {
            for (i, sub) in subs.into_iter().enumerate() {
                let mut v = value.clone();
                v.push(format!("[#{i}]"));
                swift_pattern_binds(sub, v, binding, src, out);
            }
        }
        _ => {}
    }
}

/// The path of a value a pattern takes apart: what it constructs or calls
/// (`load()`), else the name or field it is (`pet`, `&self.pet`).
fn held_path(v: Node, src: &[u8]) -> Option<Vec<String>> {
    value_type(v, src).or_else(|| {
        let mut v = v;
        while matches!(v.kind_str(), "reference_expression" | "parenthesized_expression") {
            v = kids(v).into_iter().last()?;
        }
        path_of(v, src)
    })
}

/// A Rust operator expression's operand and the trait method it calls
/// (`a + b`: `a`, `add`), or None for an operator no trait gives (`&&`,
/// `||`, `&x`) or a node that is no operator.
/// Rust `?` on a Result converts its error with `From::from` into the error
/// type the enclosing function declares. The destination, not the operand,
/// selects the impl; Option's `?` performs no conversion.
fn rust_try_from(n: Node, src: &[u8], anc: &[Node]) -> Option<Vec<String>> {
    if n.kind_str() != "try_expression" {
        return None;
    }
    let result = anc.iter().rev().find_map(|a| a.by_field("return_type"))?;
    if path_of(result, src)?.last()? != "Result" {
        return None;
    }
    let args = kids(result).into_iter().find(|c| c.kind_str() == "type_arguments")?;
    let mut path = kids(args).into_iter().filter_map(|c| path_of(c, src)).nth(1)?;
    path.push("from".into());
    Some(path)
}

/// C / C++: the type a declaration writes for `name`, as `base|shape`: the
/// base type as written (`char`, `Cfg`, `std::string`) and what the
/// declarator and qualifiers make of it (`const`, `*`, `const*`, `&`,
/// `const&`, `&&`; an array is a pointer, as a parameter is).
fn cpp_declared_type(decl: Node, name: &str, src: &[u8]) -> Option<String> {
    let ty = decl.by_field("type")?;
    let base: String = text(ty, src).split_whitespace().collect::<Vec<_>>().join(" ");
    let mut constant =
        kids(decl).into_iter().any(|c| c.kind_str() == "type_qualifier" && text(c, src) == "const");
    let mut cursor = decl.walk();
    let declarators: Vec<Node> = decl.children_by_field_name("declarator", &mut cursor).collect();
    let mut d = declarators
        .into_iter()
        .find(|d| name.is_empty() || bound_name(*d, src).is_some_and(|n| n == name));
    if d.is_none() && !name.is_empty() {
        return None;
    }
    let (mut ptrs, mut reference) = (0, "");
    let mut hops = 0;
    while let Some(x) = d {
        hops += 1;
        if hops > 12 {
            break;
        }
        match x.kind_str() {
            "pointer_declarator"
            | "abstract_pointer_declarator"
            | "array_declarator"
            | "abstract_array_declarator" => ptrs += 1,
            "reference_declarator" | "abstract_reference_declarator" => {
                reference = if text(x, src).trim_start().starts_with("&&") { "&&" } else { "&" };
            }
            "init_declarator" | "parenthesized_declarator" => {}
            _ => break,
        }
        d = x.by_field("declarator").or_else(|| {
            kids(x)
                .into_iter()
                .find(|c| c.kind_str().contains("declarator") || c.kind_str() == "identifier")
        });
    }
    if base.starts_with("const ") {
        constant = true;
    }
    let base = base.trim_start_matches("const ").to_string();
    let shape = format!("{}{}{}", if constant { "const" } else { "" }, "*".repeat(ptrs), reference);
    Some(format!("{base}|{shape}"))
}

/// C++: the path of a class type written as a cast's type or a function's
/// result (`Wrapper`, `ns::Wrapper`, `Box<int>`): no pointer, reference or
/// primitive type.
fn cpp_class_type_path(t: Node, src: &[u8]) -> Option<Vec<String>> {
    let t = if t.kind_str() == "type_descriptor" {
        if t.by_field("declarator").is_some() {
            return None;
        }
        t.by_field("type")?
    } else {
        t
    };
    let written = match t.kind_str() {
        "type_identifier" | "qualified_identifier" => text(t, src),
        "template_type" => text(t.by_field("name")?, src),
        _ => return None,
    };
    if written.contains('<') {
        return None;
    }
    let path: Vec<String> = written.split("::").map(|s| s.trim().to_string()).collect();
    path.iter().all(|s| !s.is_empty()).then_some(path)
}

/// C++: the names declared under `scope` as pointers or arrays (`const Slice*
/// keys`, `Repo raws[2]`, `Env* env_;`): an operator on one of them is the
/// built-in one, never an operator function of the class it points at.
fn cpp_pointer_names(scope: Node, src: &[u8]) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    let mut stack = vec![scope];
    while let Some(x) = stack.pop() {
        if matches!(x.kind_str(), "pointer_declarator" | "array_declarator") {
            if let Some(name) = bound_name(x, src) {
                out.insert(name);
            }
        }
        stack.extend(kids(x));
    }
    out
}

/// C++: whether an operator's operand is a name declared as a pointer or an
/// array in the function around it, `func` (or a pointer field of the file).
fn cpp_operand_is_pointer(
    operand: &[String],
    func: Option<Node>,
    root: Node,
    src: &[u8],
    cache: &mut HashMap<usize, std::collections::HashSet<String>>,
) -> bool {
    let Some(name) = operand.last() else { return false };
    if operand.len() == 1 {
        if let Some(func) = func {
            if cache.entry(func.id()).or_insert_with(|| cpp_pointer_names(func, src)).contains(name)
            {
                return true;
            }
        }
    }
    // (a field: `this->env_`, `opt->env`; the file's declarations of the name)
    cache
        .entry(root.id())
        .or_insert_with(|| {
            let mut fields = std::collections::HashSet::new();
            let mut stack = vec![root];
            while let Some(x) = stack.pop() {
                if x.kind_str() == "field_declaration" {
                    fields.extend(cpp_pointer_names(x, src));
                } else if !matches!(x.kind_str(), "function_definition" | "compound_statement") {
                    stack.extend(kids(x));
                }
            }
            fields
        })
        .contains(name)
}

/// C++ operator expressions other than the binary ones: the operand whose
/// class is asked, the operator function's name, the other operand (an
/// argument) and whether it is a postfix `++` / `--`, which passes the `int`
/// dummy argument ([over.match.oper], [over.inc]): `-a` `operator-`, `*h`
/// `operator*`, `&g` `operator&`, `++c` / `c++` `operator++`, `a = b`
/// `operator=`, `a += b` `operator+=`, `g[i]` `operator[]`.
fn cpp_operator_use<'t>(
    n: Node<'t>,
    src: &[u8],
) -> Option<(Node<'t>, String, Option<Node<'t>>, bool)> {
    match n.kind_str() {
        "unary_expression" | "pointer_expression" => {
            let op = text(n.by_field("operator")?, src);
            matches!(op.as_str(), "-" | "+" | "!" | "~" | "*" | "&")
                .then(|| (n.by_field("argument"), format!("operator{op}")))
                .and_then(|(a, name)| Some((a?, name, None, false)))
        }
        "update_expression" => {
            let operand = n.by_field("argument")?;
            let op = text(n.by_field("operator")?, src);
            let postfix = n.by_field("operator")?.start_byte() > operand.start_byte();
            Some((operand, format!("operator{op}"), None, postfix))
        }
        "assignment_expression" => {
            let op = text(n.by_field("operator")?, src);
            Some((n.by_field("left")?, format!("operator{op}"), n.by_field("right"), false))
        }
        "subscript_expression" => {
            let index = n
                .by_field("indices")
                .and_then(|i| kids(i).into_iter().find(|c| c.is_named() && !is_comment(c)))
                .or_else(|| n.by_field("index"));
            Some((n.by_field("argument")?, "operator[]".to_string(), index, false))
        }
        _ => None,
    }
}

fn rust_operator<'t>(n: Node<'t>, src: &[u8]) -> Option<(Node<'t>, &'static str)> {
    let binary = |op: &str| -> Option<&'static str> {
        Some(match op {
            "+" => "add",
            "-" => "sub",
            "*" => "mul",
            "/" => "div",
            "%" => "rem",
            "&" => "bitand",
            "|" => "bitor",
            "^" => "bitxor",
            "<<" => "shl",
            ">>" => "shr",
            "==" | "!=" => "eq",
            "<" | ">" | "<=" | ">=" => "partial_cmp",
            _ => return None,
        })
    };
    match n.kind_str() {
        "binary_expression" => {
            let op = text(n.by_field("operator")?, src);
            Some((n.by_field("left")?, binary(&op)?))
        }
        "compound_assignment_expr" => {
            let op = text(n.by_field("operator")?, src);
            let method = match op.as_str() {
                "+=" => "add_assign",
                "-=" => "sub_assign",
                "*=" => "mul_assign",
                "/=" => "div_assign",
                "%=" => "rem_assign",
                "&=" => "bitand_assign",
                "|=" => "bitor_assign",
                "^=" => "bitxor_assign",
                "<<=" => "shl_assign",
                ">>=" => "shr_assign",
                _ => return None,
            };
            Some((n.by_field("left")?, method))
        }
        "unary_expression" => {
            let op = n.child(0).map(|c| text(c, src))?;
            let operand = kids(n).into_iter().next()?;
            let method = match op.as_str() {
                "-" => "neg",
                "!" => "not",
                // (`*self` in a `&self` method takes the reference apart,
                // the language's own dereference)
                "*" if operand.kind_str() == "self" || text(operand, src) == "self" => return None,
                "*" => "deref",
                _ => return None,
            };
            Some((operand, method))
        }
        "index_expression" => Some((kids(n).into_iter().next()?, "index")),
        _ => None,
    }
}

/// The special methods a Python expression or statement calls without
/// writing their names: `(operand path, method names, reflected)`, the names
/// joined by `|` in the order Python tries them. A reflected use (`b.__radd__`
/// of `a + b`) stands only where the use before it names nothing.
fn python_protocol_uses(
    n: Node,
    src: &[u8],
    parent: Option<Node>,
) -> Vec<(Vec<String>, String, bool)> {
    let mut out = Vec::new();
    let path =
        |x: Node| path_of(x, src).filter(|p| !p.is_empty() && !p.iter().any(|s| s == UNKNOWN));
    let binary = |op: &str| -> Option<&'static str> {
        Some(match op {
            "+" => "add",
            "-" => "sub",
            "*" => "mul",
            "@" => "matmul",
            "/" => "truediv",
            "//" => "floordiv",
            "%" => "mod",
            "**" => "pow",
            "<<" => "lshift",
            ">>" => "rshift",
            "&" => "and",
            "|" => "or",
            "^" => "xor",
            _ => return None,
        })
    };
    let async_kw = |x: Node| x.child(0).is_some_and(|c| c.kind_str() == "async");
    match n.kind_str() {
        "binary_operator" => {
            let op = n.by_field("operator").map(|o| text(o, src)).unwrap_or_default();
            if let (Some(name), Some(l), Some(r)) =
                (binary(&op), n.by_field("left"), n.by_field("right"))
            {
                if let Some(p) = path(l) {
                    out.push((p, format!("__{name}__"), false));
                }
                if let Some(p) = path(r) {
                    out.push((p, format!("__r{name}__"), true));
                }
            }
        }
        "augmented_assignment" => {
            let op = n.by_field("operator").map(|o| text(o, src)).unwrap_or_default();
            if let (Some(name), Some(l)) = (binary(op.trim_end_matches('=')), n.by_field("left")) {
                if let Some(p) = path(l) {
                    out.push((p, format!("__i{name}__|__{name}__"), false));
                }
            }
        }
        "unary_operator" => {
            let op = n.by_field("operator").map(|o| text(o, src)).unwrap_or_default();
            let name = match op.as_str() {
                "-" => "__neg__",
                "+" => "__pos__",
                "~" => "__invert__",
                _ => return out,
            };
            if let Some(p) = n.by_field("argument").and_then(path) {
                out.push((p, name.into(), false));
            }
        }
        "comparison_operator" => {
            let mut operands: Vec<Node> = Vec::new();
            let mut ops: Vec<String> = Vec::new();
            let mut cursor = n.walk();
            for c in n.children(&mut cursor) {
                if c.is_named() {
                    operands.push(c);
                } else {
                    let w = text(c, src);
                    match (ops.last().map(String::as_str), w.as_str()) {
                        (Some("not"), "in") | (Some("is"), "not") => {
                            let last = ops.pop().unwrap_or_default();
                            ops.push(format!("{last} {w}"));
                        }
                        _ if ops.len() + 1 == operands.len() => ops.push(w),
                        _ => {
                            if let Some(last) = ops.last_mut() {
                                last.push(' ');
                                last.push_str(&w);
                            }
                        }
                    }
                }
            }
            for (i, op) in ops.iter().enumerate() {
                let (Some(&l), Some(&r)) = (operands.get(i), operands.get(i + 1)) else { break };
                let (name, reflected) = match op.as_str() {
                    "<" => ("lt", "gt"),
                    ">" => ("gt", "lt"),
                    "<=" => ("le", "ge"),
                    ">=" => ("ge", "le"),
                    "==" => ("eq", "eq"),
                    "!=" => ("ne", "ne"),
                    "in" | "not in" => {
                        if let Some(p) = path(r) {
                            out.push((p, "__contains__|__iter__|__getitem__".into(), false));
                        }
                        continue;
                    }
                    _ => continue,
                };
                if let Some(p) = path(l) {
                    out.push((p, format!("__{name}__"), false));
                }
                if let Some(p) = path(r) {
                    out.push((p, format!("__{reflected}__"), true));
                }
            }
        }
        "subscript" => {
            // (a subscript in an annotation is a generic's arguments)
            if parent.is_some_and(|a| matches!(a.kind_str(), "type" | "generic_type")) {
                return out;
            }
            let name = match parent {
                Some(a)
                    if a.kind_str() == "assignment"
                        && a.by_field("left").is_some_and(|l| l.id() == n.id()) =>
                {
                    "__setitem__"
                }
                Some(a) if a.kind_str() == "augmented_assignment" => return out,
                Some(a) if a.kind_str() == "delete_statement" => "__delitem__",
                Some(a)
                    if a.kind_str() == "expression_list"
                        && a.parent().is_some_and(|d| d.kind_str() == "delete_statement") =>
                {
                    "__delitem__"
                }
                _ => "__getitem__",
            };
            if let Some(p) = n.by_field("value").and_then(path) {
                out.push((p, name.into(), false));
            }
        }
        "for_statement" | "for_in_clause" => {
            let name = if async_kw(n) { "__aiter__" } else { "__iter__" };
            if let Some(p) = n.by_field("right").and_then(path) {
                out.push((p, name.into(), false));
            }
        }
        "await" => {
            // (awaiting a call of an `async def` awaits its coroutine)
            if let Some(x) = kids(n).into_iter().next().filter(|x| x.kind_str() != "call") {
                if let Some(p) = path(x) {
                    out.push((p, "__await__".into(), false));
                }
            }
        }
        _ => {}
    }
    out
}

/// Python `a, b = Repo(), Other()`: each name the value at its place;
/// `first, *rest = xs`: the names an element of xs, the starred one a
/// list of them (the Reference's 7.2). Anything else is `destructured`'s.
fn python_unpacking(l: Node, r: Node, src: &[u8]) -> Vec<(String, Vec<String>, bool, bool)> {
    let names: Vec<Node> = kids(l).into_iter().filter(|c| !is_comment(c)).collect();
    let mut out = Vec::new();
    let starred = names.iter().any(|c| c.kind_str() == "list_splat_pattern");
    let values: Vec<Node> = if r.kind_str() == "expression_list" {
        kids(r).into_iter().filter(|c| !is_comment(c)).collect()
    } else {
        Vec::new()
    };
    if starred {
        let Some(of) = path_of(r, src).filter(|p| p[0] != UNKNOWN) else { return out };
        for c in names {
            if c.kind_str() == "list_splat_pattern" {
                if let Some(x) = kids(c).into_iter().find(|x| x.kind_str() == "identifier") {
                    out.push((text(x, src), of.clone(), false, false));
                }
            } else if c.kind_str() == "identifier" && text(c, src) != "_" {
                let mut p = of.clone();
                p.push(ITERATED.into());
                out.push((text(c, src), p, false, false));
            }
        }
    } else if values.len() == names.len() {
        for (c, v) in names.into_iter().zip(values) {
            if c.kind_str() == "identifier" && text(c, src) != "_" {
                out.push((text(c, src), value_type(v, src).unwrap_or_default(), false, false));
            }
        }
    }
    out
}

/// The parts of a Rust tuple or tuple struct pattern in the order written,
/// `_` (an unnamed node) included: what says which part each one takes.
fn pattern_items<'t>(p: Node<'t>, ty: Option<Node<'t>>) -> Vec<Node<'t>> {
    crate::generic::all_kids(p)
        .into_iter()
        .filter(|c| {
            !is_comment(c)
                && !matches!(c.kind_str(), "(" | ")" | ",")
                && ty.is_none_or(|t| t.id() != c.id())
        })
        .collect()
}

/// What a Rust pattern binds, each name with the path of the part of the
/// value it takes (`value`; None where the walk cannot tell, a name that
/// still hides the outer ones): a tuple's part `[#i]`, a slice's element
/// `[]`, a struct's field, what `Some(p)` / `Ok(p)` holds once opened, a
/// tuple struct's or variant's numbered field; `x @ p` and each side of
/// `a | b` take the value itself. With `ty`, the type a parameter or a `let`
/// writes, a name takes that type and a tuple's parts the tuple type's parts
/// (the Reference's 'Patterns').
fn rust_pattern_binds(
    p: Node,
    value: Option<Vec<String>>,
    ty: Option<Node>,
    src: &[u8],
    anc: &[Node],
    out: &mut Vec<(String, Vec<String>, bool)>,
    depth: usize,
) {
    if depth > 8 {
        return;
    }
    let mut p = p;
    while matches!(p.kind_str(), "reference_pattern" | "ref_pattern" | "mut_pattern") {
        match kids(p).into_iter().last() {
            Some(inner) => p = inner,
            None => return,
        }
    }
    let mut ty = ty;
    while let Some(t) = ty.filter(|t| t.kind_str() == "reference_type") {
        ty = t.by_field("type");
    }
    let part = |v: &Option<Vec<String>>, marker: String| {
        v.as_ref().filter(|v| v.first().is_none_or(|h| h != UNKNOWN)).map(|v| {
            let mut v = v.clone();
            v.push(marker);
            v
        })
    };
    let rest = |c: &Node| matches!(c.kind_str(), "remaining_field_pattern" | "rest_pattern");
    match p.kind_str() {
        "identifier" => {
            let name = text(p, src);
            if name == "_" {
                return;
            }
            match ty.and_then(|t| first_type(t, src)) {
                Some(t) => out.push((name, t, true)),
                None => out.push((name, value.unwrap_or_default(), false)),
            }
        }
        "captured_pattern" => {
            let ks: Vec<Node> = kids(p).into_iter().filter(|c| !is_comment(c)).collect();
            if let Some(first) = ks.first().filter(|c| c.kind_str() == "identifier") {
                rust_pattern_binds(*first, value.clone(), ty, src, anc, out, depth + 1);
            }
            if let Some(last) = ks.last().filter(|c| ks.len() > 1 && !rest(c)) {
                rust_pattern_binds(*last, value, ty, src, anc, out, depth + 1);
            }
        }
        "or_pattern" => {
            for alt in kids(p).into_iter().filter(|c| !is_comment(c)) {
                rust_pattern_binds(alt, value.clone(), ty, src, anc, out, depth + 1);
            }
        }
        "tuple_pattern" => {
            let parts: Vec<Node> =
                ty.filter(|t| t.kind_str() == "tuple_type").map(kids).unwrap_or_default();
            let mut known = true;
            for (i, c) in pattern_items(p, None).into_iter().enumerate() {
                if rest(&c) {
                    known = false;
                    continue;
                }
                let v = if known { part(&value, tuple_part(i)) } else { None };
                let t = if known { parts.get(i).copied() } else { None };
                rust_pattern_binds(c, v, t, src, anc, out, depth + 1);
            }
        }
        "slice_pattern" => {
            for c in kids(p).into_iter().filter(|c| !is_comment(c) && !rest(c)) {
                rust_pattern_binds(c, part(&value, ELEMENT.into()), None, src, anc, out, depth + 1);
            }
        }
        "tuple_struct_pattern" => {
            let Some(t) = p.by_field("type") else { return };
            let binds: Vec<Node> = pattern_items(p, Some(t));
            let variant = text(t, src);
            match variant.as_str() {
                "Some" | "Ok" => {
                    let v = part(&value, OPENED.into());
                    let inner = ty.map(|t| {
                        let outer = text(t, src);
                        let outer = outer.split('<').next().unwrap_or(&outer);
                        if matches!(outer.trim(), "Option" | "Result") {
                            first_type_argument(t).unwrap_or(t)
                        } else {
                            // `pop()` on Vec<T> yields Option<T>: the pattern
                            // opens that option, but the written scrutinee
                            // type supplied here is already its item T.
                            t
                        }
                    });
                    for c in binds {
                        rust_pattern_binds(c, v.clone(), inner, src, anc, out, depth + 1);
                    }
                }
                "Err" | "None" => {
                    for c in binds {
                        rust_pattern_binds(c, None, None, src, anc, out, depth + 1);
                    }
                }
                _ => {
                    let base = path_of(t, src);
                    let mut known = true;
                    for (i, c) in binds.into_iter().enumerate() {
                        if rest(&c) {
                            known = false;
                            continue;
                        }
                        let v = if known { part(&base, tuple_part(i)) } else { None };
                        let field = rust_variant_part_type(t, i, src, anc);
                        rust_pattern_binds(c, v, field, src, anc, out, depth + 1);
                    }
                }
            }
        }
        "struct_pattern" => {
            let base = p.by_field("type").and_then(|t| path_of(t, src));
            let children = kids(p);
            for (at, f) in
                children.iter().enumerate().filter(|(_, c)| c.kind_str() == "field_pattern")
            {
                let Some(name) = f.by_field("name").map(|x| text(x, src)) else { continue };
                // tree-sitter puts the number of `Pair { 0: first, .. }` in an
                // ERROR node before the field; it is still the numbered field.
                let numbered = children[..at].iter().rev().find_map(|c| {
                    (c.kind_str() == "ERROR")
                        .then(|| kids(*c).into_iter().find(|x| x.kind_str() == "integer_literal"))
                        .flatten()
                });
                let field = match name
                    .parse::<usize>()
                    .ok()
                    .or_else(|| numbered.and_then(|n| text(n, src).parse::<usize>().ok()))
                {
                    Some(i) => tuple_part(i),
                    None => name.clone(),
                };
                let field_ty = numbered
                    .and_then(|n| text(n, src).parse::<usize>().ok())
                    .or_else(|| name.parse::<usize>().ok())
                    .and_then(|i| rust_variant_part_type(p.by_field("type")?, i, src, anc));
                let v = part(&base, field);
                match f.by_field("pattern") {
                    Some(inner) => rust_pattern_binds(inner, v, field_ty, src, anc, out, depth + 1),
                    None if name != "_" && field_ty.is_some() => {
                        let typed = first_type(field_ty.unwrap(), src).unwrap_or_default();
                        out.push((name, typed, true));
                    }
                    None if name != "_" => out.push((name, v.unwrap_or_default(), false)),
                    None => {}
                }
            }
        }
        _ => {}
    }
}

/// The type a function parameter writes for the value a Rust pattern matches.
fn rust_parameter_type<'t>(v: Node<'t>, src: &[u8], anc: &[Node<'t>]) -> Option<Node<'t>> {
    let path = path_of(v, src)?;
    let [name] = path.as_slice() else { return None };
    for a in anc.iter().rev() {
        let Some(params) = a.by_field("parameters") else { continue };
        for p in kids(params).into_iter().filter(|p| p.kind_str() == "parameter") {
            if p.by_field("pattern").is_some_and(|p| text(p, src) == *name) {
                return p.by_field("type");
            }
        }
    }
    None
}

/// The written type of a pattern's scrutinee, including what `Vec<T>::pop`
/// returns. The resolver still handles values whose type is not written here.
fn rust_scrutinee_type<'t>(v: Node<'t>, src: &[u8], anc: &[Node<'t>]) -> Option<Node<'t>> {
    if let Some(t) = rust_parameter_type(v, src, anc) {
        return Some(t);
    }
    if v.kind_str() != "call_expression" {
        return None;
    }
    let fun = v.by_field("function")?;
    if fun.by_field("field").is_none_or(|f| text(f, src) != "pop") {
        return None;
    }
    let receiver = fun.by_field("value")?;
    first_type_argument(rust_parameter_type(receiver, src, anc)?)
}

/// The type of a tuple struct's or enum variant's `i`th field, read from its
/// declaration in the same source tree (`E::X(n) | E::Y(n)`).
fn rust_variant_part_type<'t>(
    written: Node<'t>,
    i: usize,
    src: &[u8],
    anc: &[Node<'t>],
) -> Option<Node<'t>> {
    let root = *anc.first()?;
    let written_name = text(written, src);
    let names: Vec<&str> = written_name.split("::").collect();
    let (type_name, variant) = match names.as_slice() {
        [one] => (*one, None),
        [owner, variant] => (*owner, Some(*variant)),
        _ => return None,
    };
    let n = rust_type_decl(root, type_name, src)?;
    let fields = if let Some(variant) = variant {
        kids(n).into_iter().find_map(|body| {
            (body.kind_str() == "enum_variant_list")
                .then(|| {
                    kids(body).into_iter().find(|v| {
                        v.kind_str() == "enum_variant"
                            && v.by_field("name").is_some_and(|name| text(name, src) == variant)
                    })
                })
                .flatten()
        })
    } else {
        Some(n)
    }?;
    let list =
        kids(fields).into_iter().find(|c| c.kind_str() == "ordered_field_declaration_list")?;
    kids(list)
        .into_iter()
        .filter_map(|c| {
            if c.kind_str() == "field_declaration" {
                c.by_field("type")
            } else {
                (matches!(c.kind_str(), "type_identifier" | "primitive_type")
                    || c.kind_str().ends_with("_type"))
                .then_some(c)
            }
        })
        .nth(i)
}

/// The first `enum` or `struct` named `name` under `root`, in the order a
/// stack walk from `root` meets them (each node's children pushed in order,
/// the last one popped first). A pattern asks it of every tuple-struct
/// pattern, and a walk of the whole tree each time made a file of many
/// patterns quadratic (engine/src/resolve/mod.rs: 4 s of its 6), so while
/// `read_at` reads a tree, the walk is made once and its first node of each
/// name kept (`TYPE_DECLS`).
fn rust_type_decl<'t>(root: Node<'t>, name: &str, src: &[u8]) -> Option<Node<'t>> {
    let walk = |found: &mut HashMap<String, (usize, usize, usize)>, only: Option<&str>| {
        let mut stack = vec![root];
        while let Some(n) = stack.pop() {
            if matches!(n.kind_str(), "enum_item" | "struct_item") {
                if let Some(named) = n.by_field("name") {
                    let named = text(named, src);
                    if only.is_none_or(|only| only == named) {
                        found.entry(named).or_insert((n.start_byte(), n.end_byte(), n.id()));
                        if only.is_some() {
                            return;
                        }
                    }
                }
            }
            stack.extend(kids(n));
        }
    };
    let at = TYPE_DECLS.with(|m| {
        let mut m = m.borrow_mut();
        let memo = m.as_mut()?;
        let decls = memo.entry(root.id()).or_insert_with(|| {
            let mut found = HashMap::new();
            walk(&mut found, None);
            found
        });
        Some(decls.get(name).copied())
    });
    let (start, end, id) = match at {
        Some(at) => at?,
        // (asked outside `read_at`: the walk for this name only)
        None => {
            let mut found = HashMap::new();
            walk(&mut found, Some(name));
            found.remove(name)?
        }
    };
    // the node again, from its bytes: the smallest node over them, or one of
    // its ancestors over the same bytes
    let mut n = root.descendant_for_byte_range(start, end)?;
    while n.id() != id {
        n = n.parent().filter(|p| p.start_byte() == start && p.end_byte() == end)?;
    }
    Some(n)
}

/// What a Rust pattern binds out of a value: `Some(p)` / `Ok(p)` is what the
/// value holds once opened, `Slot::Full(a, b)` the fields of that variant.
/// `Err(e)` and a pattern that names nothing bind nothing the source types.
fn held_by_pattern(
    p: Node,
    value: Option<&[String]>,
    src: &[u8],
    anc: &[Node],
) -> Vec<(String, Vec<String>, bool)> {
    let mut p = p;
    while matches!(p.kind_str(), "reference_pattern" | "ref_pattern" | "mut_pattern") {
        match kids(p).into_iter().last() {
            Some(inner) => p = inner,
            None => return Vec::new(),
        }
    }
    // a pattern of patterns: the general walk (a bare `Some(p)` keeps the
    // rule below: `if let Some(x) = x` binds nothing new)
    if matches!(
        p.kind_str(),
        "tuple_pattern" | "slice_pattern" | "struct_pattern" | "captured_pattern" | "or_pattern"
    ) || (p.kind_str() == "tuple_struct_pattern"
        && p.by_field("type")
            .is_some_and(|t| !matches!(text(t, src).as_str(), "Some" | "Ok" | "Err" | "None")))
    {
        let mut out = Vec::new();
        rust_pattern_binds(p, value.map(<[String]>::to_vec), None, src, anc, &mut out, 0);
        return out;
    }
    if p.kind_str() != "tuple_struct_pattern" {
        return Vec::new();
    }
    let Some(ty) = p.by_field("type") else { return Vec::new() };
    let binds: Vec<Node> = kids(p).into_iter().filter(|c| c.id() != ty.id()).collect();
    let name_of = |c: Node| {
        let mut c = c;
        while matches!(c.kind_str(), "reference_pattern" | "ref_pattern" | "mut_pattern") {
            c = kids(c).into_iter().last()?;
        }
        (c.kind_str() == "identifier").then(|| text(c, src)).filter(|n| n != "_")
    };
    let variant = text(ty, src);
    // a name the pattern binds whose type the walk cannot tell (`Err(e)`,
    // `Some(x)` of something unnamed) is still a local: it hides the outer
    // names, and a distinctive method name may say what it is
    let untyped = |binds: &[Node]| -> Vec<(String, Vec<String>, bool)> {
        binds.iter().filter_map(|c| name_of(*c)).map(|n| (n, Vec::new(), false)).collect()
    };
    match variant.as_str() {
        "Some" | "Ok" => {
            let (Some(value), [one]) = (value, binds.as_slice()) else { return untyped(&binds) };
            if value.first().is_some_and(|h| h == UNKNOWN) {
                return untyped(&binds);
            }
            let mut path = value.to_vec();
            path.push(OPENED.into());
            // (`if let Some(x) = x`: the name goes on meaning what it meant)
            let mut out = Vec::new();
            rust_pattern_binds(*one, Some(path), None, src, anc, &mut out, 0);
            out.into_iter().filter(|(name, _, _)| value != [name.clone()]).collect()
        }
        "Err" | "None" => untyped(&binds),
        _ => {
            let Some(of) = path_of(ty, src) else { return Vec::new() };
            binds
                .iter()
                .enumerate()
                .filter_map(|(i, c)| {
                    let mut path = of.clone();
                    path.push(tuple_part(i));
                    Some((name_of(*c)?, path, false))
                })
                .collect()
        }
    }
}

fn locals_of(n: Node, src: &[u8], in_params: bool) -> Vec<(String, Vec<String>, bool, bool)> {
    let k = n.kind_str();
    let mut out = Vec::new();
    if !in_params && crate::parse::current() == Some(crate::lang::Lang::Lua) {
        return crate::lang::lua::locals_of(n, src);
    }
    // C++ `catch (Repo& x) { … }`: the exception-declaration is a local of
    // the handler, whose block scope `is_scope` already bounds.
    if k == "catch_clause" && crate::parse::current() == Some(crate::lang::Lang::Cpp) {
        if let Some(params) = n.by_field("parameters") {
            for parameter in
                kids(params).into_iter().filter(|c| c.kind_str() == "parameter_declaration")
            {
                out.extend(locals_of(parameter, src, true));
            }
        }
        return out;
    }
    // Kotlin `when (val r = make())`: a local of the `when`, typed as
    // written or by its value
    if k == "when_subject" && crate::parse::current() == Some(crate::lang::Lang::Kotlin) {
        let named = kids(n);
        if let Some(var) = named.iter().find(|c| c.kind_str() == "variable_declaration") {
            let name = kids(*var)
                .into_iter()
                .find(|c| c.kind_str() == "simple_identifier")
                .map(|c| text(c, src));
            let written = kids(*var)
                .into_iter()
                .find(|c| c.kind_str().contains("type"))
                .and_then(|t| first_type(t, src));
            let value = named.iter().skip_while(|c| c.id() != var.id()).nth(1);
            if let Some(name) = name {
                match written {
                    Some(t) => out.push((name, t, true, false)),
                    None => out.push((
                        name,
                        value.and_then(|v| value_type(*v, src)).unwrap_or_default(),
                        false,
                        false,
                    )),
                }
            }
        }
        return out;
    }
    // C# `TryGet(k, out var r)`, `out Item r`: a local of the block around
    // the call, of the type the out parameter is declared with (the
    // standard's 12.17)
    if k == "invocation_expression" && crate::parse::current() == Some(crate::lang::Lang::CSharp) {
        let callee = n
            .by_field("function")
            .and_then(|f| path_of(f, src))
            .filter(|p| !p.iter().any(|s| s == UNKNOWN));
        let args = n.by_field("arguments").map(kids).unwrap_or_default();
        for (i, a) in args.into_iter().filter(|c| !is_comment(c)).enumerate() {
            if !a.child(0).is_some_and(|c| c.kind_str() == "out") {
                continue;
            }
            let Some(decl) = kids(a).into_iter().find(|c| c.kind_str() == "declaration_expression")
            else {
                continue;
            };
            let Some(name) = decl.by_field("name").and_then(|x| bound_name(x, src)) else {
                continue;
            };
            if name == "_" {
                continue;
            }
            let ty = decl.by_field("type");
            match ty.filter(|t| t.kind_str() != "implicit_type").and_then(|t| first_type(t, src)) {
                Some(t) => out.push((name, t, true, false)),
                None => {
                    let path = callee.clone().map(|mut p| {
                        p.push(out_param(i));
                        p
                    });
                    out.push((name, path.unwrap_or_default(), false, false));
                }
            }
        }
        if !out.is_empty() {
            return out;
        }
    }
    // (Rust `(a, b): (A, B)`, `Pair(x, y): Pair`: a pattern that takes the
    // value apart binds its names in `bound_by_pattern`, each its own part)
    if k == "parameter"
        && crate::parse::current() == Some(crate::lang::Lang::Rust)
        && n.by_field("pattern").is_some_and(|p| {
            matches!(
                p.kind_str(),
                "tuple_pattern" | "tuple_struct_pattern" | "struct_pattern" | "slice_pattern"
            )
        })
    {
        return out;
    }
    // parameters: `x: Foo`, `Foo x`, `x Foo`, `$x: Foo`
    if in_params && k.contains("parameter") && !k.ends_with("parameters") && !k.ends_with("_list") {
        let ty = n.by_field("type").and_then(|t| first_type(t, src)).or_else(|| {
            kids(n)
                .into_iter()
                .find(|c| {
                    matches!(
                        c.kind_str(),
                        "user_type" | "nullable_type" | "type_annotation" | "named_type" | "type"
                    )
                })
                .and_then(|t| first_type(t, src))
        });
        let ts = matches!(
            crate::parse::current(),
            Some(crate::lang::Lang::TypeScript | crate::lang::Lang::Tsx)
        );
        // TypeScript `{ repo, b: c }: Svc`: each name is the property of
        // the type it is bound to (an instance of it: `Svc`, `()`, `repo`)
        if ts {
            if let Some(pat) = n.by_field("pattern").filter(|p| p.kind_str() == "object_pattern") {
                // (`{ a }: { a: A }`: what the object type writes for a)
                let object = n
                    .by_field("type")
                    .and_then(|t| kids(t).into_iter().find(|c| c.is_named()))
                    .filter(|t| t.kind_str() == "object_type");
                let written = |key: &str| -> Option<Vec<String>> {
                    let o = object?;
                    kids(o).into_iter().find_map(|c| {
                        (c.kind_str() == "property_signature"
                            && c.by_field("name").is_some_and(|x| text(x, src) == key))
                        .then(|| c.by_field("type").and_then(|t| first_type(t, src)))
                        .flatten()
                    })
                };
                let base = ty.clone().filter(|_| object.is_none()).map(|mut t| {
                    t.push("()".to_string());
                    t
                });
                for c in kids(pat) {
                    let (name, key) = match c.kind_str() {
                        "shorthand_property_identifier_pattern" => {
                            (text(c, src), Some(text(c, src)))
                        }
                        // `{ b = 1 }`: b, defaulted
                        "object_assignment_pattern" => {
                            let Some(l) = c.by_field("left").filter(|l| {
                                l.kind_str() == "shorthand_property_identifier_pattern"
                            }) else {
                                continue;
                            };
                            (text(l, src), Some(text(l, src)))
                        }
                        // `{ ...rest }`: a name all the same
                        "rest_pattern" => {
                            let Some(x) =
                                kids(c).into_iter().find(|x| x.kind_str() == "identifier")
                            else {
                                continue;
                            };
                            (text(x, src), None)
                        }
                        "pair_pattern" => {
                            let Some(v) =
                                c.by_field("value").filter(|v| v.kind_str() == "identifier")
                            else {
                                continue;
                            };
                            let key = c
                                .by_field("key")
                                .filter(|k| k.kind_str() == "property_identifier")
                                .map(|k| text(k, src));
                            (text(v, src), key)
                        }
                        _ => continue,
                    };
                    if let Some(t) = key.as_deref().and_then(written) {
                        out.push((name, t, true, false));
                        continue;
                    }
                    let path = match (&base, key) {
                        (Some(b), Some(key)) => {
                            let mut p = b.clone();
                            p.push(key);
                            p
                        }
                        _ => Vec::new(),
                    };
                    out.push((name, path, false, false));
                }
                return out;
            }
        }
        // TypeScript `r: typeof base`: what the value base is
        let query = ts
            && n.by_field("type").is_some_and(|t| {
                kids(t)
                    .into_iter()
                    .find(|c| c.is_named())
                    .is_some_and(|c| c.kind_str() == "type_query")
            });
        // TypeScript `r: Holder['repo']`: an instance's property `repo`
        let looked = ts
            .then(|| {
                let t = n.by_field("type")?;
                let l = kids(t).into_iter().find(|c| c.is_named())?;
                if l.kind_str() != "lookup_type" {
                    return None;
                }
                let parts = kids(l);
                let (obj, key) = (parts.first()?, parts.get(1)?);
                let key = (key.kind_str() == "literal_type")
                    .then(|| kids(*key).into_iter().next())
                    .flatten()
                    .filter(|s| s.kind_str() == "string")
                    .and_then(|s| kids(s).into_iter().next())
                    .map(|f| text(f, src))?;
                let mut p = first_type(*obj, src)?;
                p.push("()".to_string());
                p.push(key);
                Some(p)
            })
            .flatten();
        let ty = looked.or(ty);
        // TypeScript `t: [Repo, Other]`: a tuple is none of its elements'
        // types (`t[0]` is read through the tuple, `object_literals`)
        let tuple = ts
            && n.by_field("type").is_some_and(|t| {
                kids(t)
                    .into_iter()
                    .find(|c| c.is_named())
                    .is_some_and(|c| c.kind_str() == "tuple_type")
            });
        let ty = if tuple { Some(Vec::new()) } else { ty };
        // TypeScript `r = new Repo()`: what its default value is
        let written = ty.is_some() && !query;
        let ty = ty.or_else(|| {
            ts.then(|| n.by_field("value").and_then(|v| value_type(v, src)))
                .flatten()
                .filter(|p| p.first().is_some_and(|h| h != UNKNOWN))
        });
        // TypeScript `const h: Handler = { handle(r) { … } }`: an untyped
        // parameter of a method of an object literal written for a type is
        // that type's method's parameter (contextual typing)
        let contextual = ty.is_none() && ts && n.by_field("value").is_none();
        let ty = ty.or_else(|| contextual.then(|| ts_contextual_method_param(n, src)).flatten());
        let contextual = contextual && ty.is_some();
        // an untyped parameter still shadows outer names (path left empty)
        let ty = ty.or_else(|| Some(Vec::new()));
        if let Some(ty) = ty {
            // Go: several names share one type
            let mut names: Vec<String> = Vec::new();
            let mut cursor = n.walk();
            for (i, c) in n.children(&mut cursor).enumerate() {
                if n.field_name_for_child(i as u32) == Some("name") && c.kind_str() == "identifier"
                {
                    names.push(text(c, src));
                }
            }
            if names.is_empty() {
                let named = n
                    .by_field("name")
                    .or_else(|| n.by_field("pattern"))
                    .or_else(|| n.by_field("declarator"))
                    .or_else(|| {
                        kids(n).into_iter().find(|c| {
                            matches!(
                                c.kind_str(),
                                "identifier" | "simple_identifier" | "variable_name"
                            )
                        })
                    });
                names.extend(named.and_then(|x| bound_name(x, src)));
            }
            // a parameter that is also a field: TS `private svc: Svc`, PHP
            // promotion, Kotlin / Scala `val x: Foo` in a constructor
            let field = kids(n).iter().any(|c| {
                matches!(
                    c.kind_str(),
                    "accessibility_modifier" | "visibility_modifier" | "readonly"
                ) || (c.kind_str() == "binding_pattern_kind")
            }) || matches!(k, "property_promotion_parameter" | "class_parameter");
            let declared = (written || (ty.is_empty() && !query)) && !contextual;
            for name in names {
                if name != "self" && name != "this" {
                    out.push((name, ty.clone(), declared, field));
                }
            }
        }
        return out;
    }
    // A C# setter's implicit `value` parameter has the property's type and
    // hides a field of the same name throughout the accessor body.
    if k == "accessor_declaration"
        && crate::parse::current() == Some(crate::lang::Lang::CSharp)
        && n.child(0).is_some_and(|c| matches!(c.kind_str(), "set" | "init"))
    {
        if let Some(property) =
            n.parent().and_then(|p| p.parent()).filter(|p| p.kind_str() == "property_declaration")
        {
            if let Some(ty) = property.by_field("type").and_then(|t| first_type(t, src)) {
                out.push(("value".into(), ty, true, false));
            }
        }
        return out;
    }
    // Swift `set { … }` / `set(v)`, `willSet` / `didSet`: `newValue` (or the
    // name written) and `oldValue` have the property's type, names of the
    // accessor only (The Swift Programming Language, "Properties")
    if matches!(k, "computed_setter" | "willset_clause" | "didset_clause")
        && crate::parse::current() == Some(crate::lang::Lang::Swift)
    {
        let property = std::iter::successors(n.parent(), |p| p.parent())
            .take(3)
            .find(|p| p.kind_str() == "property_declaration");
        let ty = property
            .and_then(|p| kids(p).into_iter().find(|c| c.kind_str() == "type_annotation"))
            .and_then(|t| t.by_field("name").or_else(|| kids(t).into_iter().next()))
            .and_then(|t| first_type(t, src))
            .unwrap_or_default();
        let written = kids(n).into_iter().find(|c| c.kind_str() == "simple_identifier");
        let name = match (written, k) {
            (Some(w), _) => text(w, src),
            (None, "didset_clause") => "oldValue".to_string(),
            (None, _) => "newValue".to_string(),
        };
        out.push((name, ty, true, false));
        return out;
    }
    match k {
        // `x = Foo()`, `self.x = Foo()`, `$x = new Foo`, `@x = Foo.new`
        "assignment" | "assignment_expression" => {
            // (C# `new Article { Author = author }`: a member of the object being
            // made is set, no name is declared)
            if n.parent().is_some_and(|p| {
                matches!(
                    p.kind_str(),
                    "initializer_expression"
                        | "anonymous_object_creation_expression"
                        | "with_initializer"
                        | "object_creation_expression"
                )
            }) {
                return out;
            }
            // (Python `conf: Maker` with no value: an annotation alone makes
            // the name a local of the function, of that type, 7.2.2)
            if let (Some(l), None, Some(ty)) =
                (n.by_field("left"), n.by_field("right"), n.by_field("type"))
            {
                if l.kind_str() == "identifier"
                    && crate::parse::current() == Some(crate::lang::Lang::Python)
                {
                    let path = first_type(ty, src).unwrap_or_default();
                    out.push((text(l, src), path, true, false));
                }
                return out;
            }
            let (Some(l), Some(r)) = (n.by_field("left"), n.by_field("right")) else {
                return out;
            };
            if crate::parse::current() == Some(crate::lang::Lang::Python)
                && matches!(l.kind_str(), "pattern_list" | "tuple_pattern")
            {
                return python_unpacking(l, r, src);
            }
            // (Python `self.repo: Repo = make()`: the attribute is declared a
            // Repo for every method of the class, whatever the value is; a
            // local so written is its value where the walk types it, which is
            // the narrowing an assignment does, and the declaration where it
            // cannot, PEP 526)
            let written = n
                .by_field("type")
                .filter(|_| crate::parse::current() == Some(crate::lang::Lang::Python))
                .and_then(|t| first_type(t, src));
            if let (Some(t), Some(f)) = (&written, is_self_member(l, src)) {
                out.push((f, t.clone(), true, true));
                return out;
            }
            let Some(ty) = value_type(r, src) else {
                // assigned something the walk cannot type: still a local that
                // shadows outer names
                if matches!(l.kind_str(), "identifier" | "variable_name") {
                    if let Some(name) = bound_name(l, src) {
                        let declared = written.is_some();
                        out.push((name, written.unwrap_or_default(), declared, false));
                    }
                }
                return out;
            };
            if let Some(f) = is_self_member(l, src) {
                out.push((f, ty, false, true));
            } else if l.kind_str() == "instance_variable" {
                out.push((text(l, src).trim_start_matches('@').to_string(), ty, false, true));
            } else if let Some(name) = bound_name(l, src) {
                if l.child_count() == 0 || l.kind_str() == "variable_name" {
                    out.push((name, ty, false, false));
                }
            }
        }
        // `const x = new Foo()`, `let x = Foo::new()`, `let x: Foo = …`
        // (Scala `val r = new Repo` in a method: one of a class or an object
        // is a definition, `Scala::state_defs`)
        "val_definition" | "var_definition"
            if n.parent()
                .is_some_and(|p| matches!(p.kind_str(), "compilation_unit" | "template_body")) => {}
        "variable_declarator"
        | "let_declaration"
        | "init_declarator"
        | "val_definition"
        | "var_definition" => {
            // `const { show, hide: close } = useToast()`: each name is that
            // member of what the value is
            let pattern = n.by_field("name").filter(|x| x.kind_str() == "object_pattern");
            if let Some(pattern) = pattern {
                let value = n.by_field("value");
                let Some(mut of) = value.and_then(|v| value_type(v, src)) else { return out };
                if value.is_some_and(|v| v.kind_str() == "call_expression") {
                    of.push(UNKNOWN.into());
                }
                for c in kids(pattern) {
                    let (key, name) = match c.kind_str() {
                        "shorthand_property_identifier_pattern" => (text(c, src), text(c, src)),
                        "pair_pattern" => {
                            let k = c.by_field("key").map(|x| text(x, src));
                            let v = c
                                .by_field("value")
                                .filter(|x| x.kind_str() == "identifier")
                                .map(|x| text(x, src));
                            match (k, v) {
                                (Some(k), Some(v)) => (k, v),
                                _ => continue,
                            }
                        }
                        _ => continue,
                    };
                    let mut path = of.clone();
                    path.push(key);
                    out.push((name, path, false, false));
                }
                return out;
            }
            // (Rust `let Pair(_, r) = p;`, `let Cfg { repo, .. } = c;`: the
            // names of a pattern that takes the value apart are
            // `bound_by_pattern`'s, each its part; the type named is no local)
            if k == "let_declaration"
                && n.by_field("pattern").is_some_and(|p| {
                    matches!(
                        p.kind_str(),
                        "tuple_struct_pattern"
                            | "struct_pattern"
                            | "slice_pattern"
                            | "captured_pattern"
                            | "or_pattern"
                    )
                })
            {
                return out;
            }
            let name = n
                .by_field("name")
                .or_else(|| n.by_field("pattern"))
                .or_else(|| n.by_field("declarator"))
                .and_then(|x| bound_name(x, src));
            let declared = n.by_field("type").and_then(|t| first_type(t, src));
            let value = n.by_field("value");
            let valued = value.and_then(|v| value_type(v, src));
            // (a cast writes the type as surely as a declaration does)
            let cast = value.is_some_and(is_cast);
            if let Some(name) = name {
                match (declared, valued) {
                    (Some(t), _) => out.push((name, t, true, false)),
                    (None, Some(t)) => out.push((name, t, cast, false)),
                    // (a local all the same: `let hostname = 3;` hides a
                    // function `hostname` where the value is passed on)
                    // (not one a module is bound to: `const m = await
                    // import('./m.js')`, `const x = require('m')`)
                    _ => {
                        // (nor one a class expression is bound to: `const
                        // Maker = class { … }` is the class `Maker`)
                        let bound = value.is_some_and(|v| {
                            if v.kind_str() == "class" && v.by_field("name").is_none() {
                                return true;
                            }
                            let t = text(v, src);
                            t.contains("import(") || t.contains("require(")
                        });
                        if !bound {
                            out.push((name, Vec::new(), false, false));
                        }
                    }
                }
            }
        }
        // `Foo x = …;` (Java, C#, C++): the declared type, else the value's
        "local_variable_declaration"
        | "field_declaration"
        | "variable_declaration"
        | "declaration"
        | "property_declaration"
        | "public_field_definition"
        | "property_signature" => {
            // (TypeScript `interface Opts { repo?: Repo }`: a field of the
            // interface; an object type written elsewhere has no owner)
            if k == "property_signature"
                && !n.parent().and_then(|b| b.parent()).is_some_and(|i| {
                    matches!(i.kind_str(), "interface_declaration" | "type_alias_declaration")
                })
            {
                return out;
            }
            // Swift `var a = Repo(), b = Other()`: each name with the type or
            // value written after it
            if k == "property_declaration"
                && crate::parse::current() == Some(crate::lang::Lang::Swift)
            {
                let mut cursor = n.walk();
                let names = n.children_by_field_name("name", &mut cursor).count();
                if names > 1 {
                    let field = n.parent().is_some_and(|p| p.kind_str() == "class_body");
                    let mut cur: Option<SwiftDeclarator> = None;
                    let flush =
                        |c: Option<SwiftDeclarator>,
                         out: &mut Vec<(String, Vec<String>, bool, bool)>| {
                            if let Some((name, ty, value)) = c {
                                match (ty, value) {
                                    (Some(t), _) => out.push((name, t, true, field)),
                                    (None, Some(v)) => out.push((name, v, false, field)),
                                    (None, None) => out.push((name, Vec::new(), false, field)),
                                }
                            }
                        };
                    for i in 0..n.child_count() {
                        let Some(c) = n.child(i) else { continue };
                        match n.field_name_for_child(i) {
                            Some("name") => {
                                flush(cur.take(), &mut out);
                                cur = bound_name(c, src).map(|x| (x, None, None));
                            }
                            Some("value") => {
                                if let Some(cur) = cur.as_mut() {
                                    cur.2 = value_type(c, src);
                                }
                            }
                            _ if c.kind_str() == "type_annotation" => {
                                if let Some(cur) = cur.as_mut() {
                                    cur.1 = first_type(c, src);
                                }
                            }
                            _ => {}
                        }
                    }
                    flush(cur.take(), &mut out);
                    return out;
                }
            }
            // a field only when declared in a type's body (Swift / Kotlin use
            // property_declaration for locals too)
            let field =
                matches!(k, "field_declaration" | "public_field_definition" | "property_signature")
                    || (k == "property_declaration"
                        && n.parent().is_some_and(|p| {
                            matches!(
                                p.kind_str(),
                                "class_body"
                                    | "declaration_list"
                                    | "protocol_body"
                                    | "enum_class_body"
                                    | "field_declaration_list"
                            )
                        }));
            // C / C++: `extern T x;` declares no local, in a block either.
            if k == "declaration"
                && matches!(
                    crate::parse::current(),
                    Some(crate::lang::Lang::C | crate::lang::Lang::Cpp)
                )
                && is_extern(n, src)
            {
                return out;
            }
            let declared = n.by_field("type").and_then(|t| first_type(t, src)).or_else(|| {
                kids(n)
                    .into_iter()
                    .find(|c| matches!(c.kind_str(), "user_type" | "type_annotation"))
                    .and_then(|t| first_type(t, src))
            });
            // (C, C++ `Foo x;`: the declarator is the bare name)
            let c_like = k == "declaration"
                && matches!(
                    crate::parse::current(),
                    Some(crate::lang::Lang::C | crate::lang::Lang::Cpp)
                );
            let mut declarators: Vec<Node> = kids(n)
                .into_iter()
                .filter(|c| {
                    c.kind_str().ends_with("declarator")
                        || c.kind_str() == "variable_declaration"
                        || (c_like && c.kind_str() == "identifier")
                })
                .collect();
            if declarators.is_empty() {
                declarators.push(n);
            }
            for d in declarators {
                let inner: Vec<Node> = if d.kind_str() == "variable_declaration" {
                    kids(d)
                        .into_iter()
                        .filter(|c| {
                            c.kind_str().ends_with("declarator")
                                || c.kind_str() == "simple_identifier"
                        })
                        .collect()
                } else {
                    vec![d]
                };
                let d_type = if d.kind_str() == "variable_declaration" {
                    d.by_field("type")
                        .and_then(|t| first_type(t, src))
                        // (Kotlin's grammar gives the type no field name)
                        .or_else(|| {
                            kids(d)
                                .into_iter()
                                .find(|c| matches!(c.kind_str(), "user_type" | "nullable_type"))
                                .and_then(|t| first_type(t, src))
                        })
                        .or_else(|| declared.clone())
                } else {
                    declared.clone()
                };
                for x in inner {
                    // (`var (a, b) = F()`: taken apart where it is visited)
                    if destructured(x, src).is_some() {
                        continue;
                    }
                    let name = if x.id() == n.id() {
                        n.by_field("name").and_then(|nm| bound_name(nm, src))
                    } else {
                        bound_name(x, src)
                    };
                    let Some(name) = name else { continue };
                    // Kotlin `val c = Plain()`: the value sits beside the
                    // `variable_declaration`, in the property declaration
                    let beside = || {
                        (d.kind_str() == "variable_declaration" && k == "property_declaration")
                            .then(|| {
                                kids(n).into_iter().filter(|c| c.id() != d.id()).find(|c| {
                                    callee(*c, src).is_some()
                                        || is_cast(*c)
                                        || matches!(
                                            c.kind_str(),
                                            "elvis_expression"
                                                | "if_expression"
                                                | "when_expression"
                                                | "try_expression"
                                        )
                                })
                            })
                            .flatten()
                    };
                    let value = x
                        .by_field("value")
                        .or_else(|| {
                            // (C# `var x = await f()`: no field names the value)
                            kids(x).into_iter().find(|c| {
                                callee(*c, src).is_some()
                                    || is_cast(*c)
                                    || matches!(
                                        c.kind_str(),
                                        "await_expression"
                                            | "try_expression"
                                            | "conditional_expression"
                                            | "conditional_access_expression"
                                            | "array_creation_expression"
                                            | "implicit_array_creation_expression"
                                            // (`var sut = Parser.Default`: what
                                            // the member holds)
                                            | "member_access_expression"
                                            // (`var x = Make()!;`: what is
                                            // before the `!`)
                                            | "postfix_unary_expression"
                                    )
                                    || (c.kind_str() == "binary_expression"
                                        && c.by_field("operator")
                                            .is_some_and(|op| text(op, src) == "??"))
                            })
                        })
                        .or_else(beside);
                    let cast = value.is_some_and(is_cast);
                    let valued = value.and_then(|v| value_type(v, src));
                    match (&d_type, valued) {
                        (Some(t), _) => out.push((name, t.clone(), true, field)),
                        (None, Some(t)) => {
                            // With a class named `var` in scope, `var v = new var()`
                            // declares that type; the value's path is not the
                            // implicit-type keyword to discard.
                            let named_var = crate::parse::current()
                                == Some(crate::lang::Lang::CSharp)
                                && t == ["var"];
                            out.push((name, t, cast || named_var, field));
                        }
                        // `val n = 5` in a function: a local all the same,
                        // which hides the outer name
                        _ if k == "property_declaration" && !field => {
                            out.push((name, Vec::new(), false, false));
                        }
                        // Java `boolean b = true;`, `int i` in a body: declared
                        // with a primitive, which no path names (it hides a
                        // field of its name all the same; a field is a state
                        // definition of its own)
                        _ if crate::parse::current() == Some(crate::lang::Lang::Java)
                            && !field
                            && (java_primitive_type(n, src).is_some()
                                || java_primitive_array(n, src).is_some()) =>
                        {
                            out.push((name, Vec::new(), true, field));
                        }
                        _ => {}
                    }
                }
            }
        }
        // Python `with Foo() as x:`: what the manager's `__enter__` returns
        // (`__aenter__` under `async with`; the walk stays on the manager
        // when its class declares none: the Reference's 8.5); `case Circle()
        // as c:` the class the pattern names, else the subject
        "as_pattern" => {
            let value = kids(n).into_iter().next();
            // (a pattern's `as` name has no field: the last child)
            let alias = n
                .by_field("alias")
                .or_else(|| kids(n).into_iter().skip(1).rfind(|c| c.kind_str() == "identifier"))
                .and_then(|a| bound_name(a, src));
            if let (Some(v), Some(name)) = (value, alias) {
                if v.kind_str() == "case_pattern" {
                    let class = kids(v).into_iter().find(|c| c.kind_str() == "class_pattern");
                    let ty = class
                        .and_then(|c| kids(c).into_iter().find(|x| x.kind_str() == "dotted_name"))
                        .map(|d| {
                            kids(d)
                                .into_iter()
                                .filter(|x| x.kind_str() == "identifier")
                                .map(|x| text(x, src))
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();
                    out.push((name, ty, class.is_some(), false));
                } else if let Some(mut t) = value_type(v, src) {
                    if n.parent().is_some_and(|p| p.kind_str() == "with_item") {
                        let in_async = n
                            .parent()
                            .and_then(|p| p.parent())
                            .and_then(|p| p.parent())
                            .is_some_and(|w| w.child(0).is_some_and(|c| c.kind_str() == "async"));
                        // (a local's value path is what is called: `f()` is `f`)
                        if v.kind_str() == "call" && t.last().is_some_and(|s| s != UNKNOWN) {
                            t.push(UNKNOWN.into());
                        }
                        t.push(if in_async { "__aenter__" } else { "__enter__" }.into());
                        t.push(UNKNOWN.into());
                    }
                    out.push((name, t, false, false));
                }
            }
        }
        // Python `(h := Maker())`: a local of the function the expression is
        // in, a comprehension's included (the Reference's 6.12)
        "named_expression" => {
            if let Some(name) = n.by_field("name").and_then(|x| bound_name(x, src)) {
                let ty = n.by_field("value").and_then(|v| value_type(v, src)).unwrap_or_default();
                out.push((name, ty, false, false));
            }
        }
        // Python `del x`: the target is a name bound in the block (4.2.1)
        "delete_statement" => {
            let targets = kids(n);
            let targets = match targets.first() {
                Some(l) if l.kind_str() == "expression_list" => kids(*l),
                _ => targets,
            };
            for x in targets.into_iter().filter(|x| x.kind_str() == "identifier") {
                out.push((text(x, src), Vec::new(), false, false));
            }
        }
        // Python `case [helper]:`, `case {"k": v}:`, `Circle(radius=r)`: a
        // capture pattern binds its name in the function (8.6.4); a dotted
        // name is a value pattern and binds nothing
        "case_pattern" | "keyword_pattern" => {
            let capture = if k == "case_pattern" {
                kids(n)
                    .into_iter()
                    .find(|c| c.kind_str() == "dotted_name")
                    .filter(|_| n.named_child_count() == 1)
            } else {
                kids(n).into_iter().rfind(|c| c.kind_str() == "dotted_name")
            };
            if let Some(d) = capture.filter(|d| d.named_child_count() == 1) {
                let name = text(d, src);
                if name != "_" {
                    // (`case Holder(a, b):`: the `i`th positional capture is
                    // the attribute `__match_args__` lists `i`th, `[#i]`)
                    let positional = (k == "case_pattern")
                        .then(|| n.parent())
                        .flatten()
                        .filter(|p| p.kind_str() == "class_pattern")
                        .and_then(|p| {
                            let class =
                                kids(p).into_iter().find(|c| c.kind_str() == "dotted_name")?;
                            let at = kids(p)
                                .into_iter()
                                .filter(|c| c.kind_str() == "case_pattern")
                                .position(|c| c.id() == n.id())?;
                            let mut path = path_of(class, src)?;
                            path.push(tuple_part(at));
                            Some(path)
                        });
                    out.push((name, positional.unwrap_or_default(), false, false));
                }
            }
        }
        // Go `var buf bytes.Buffer`, `var a, b = f(), g()`: every name
        "var_spec" => {
            let ty = n.by_field("type").and_then(|t| first_type(t, src));
            let values = n.by_field("value").map(kids).unwrap_or_default();
            let mut cursor = n.walk();
            let names: Vec<Node> = n.children_by_field_name("name", &mut cursor).collect();
            for (i, name) in names.into_iter().enumerate() {
                if text(name, src) == "_" {
                    continue;
                }
                match &ty {
                    Some(t) => out.push((text(name, src), t.clone(), true, false)),
                    None => {
                        let t = values.get(i).and_then(|v| value_type(*v, src)).unwrap_or_default();
                        out.push((text(name, src), t, false, false));
                    }
                }
            }
        }
        // Go `case r := <-ch:` in a `select`: a local of the clause, the
        // channel's element (`case r = <-ch:` assigns and declares nothing)
        "receive_statement" => {
            let (Some(l), Some(r)) = (n.by_field("left"), n.by_field("right")) else {
                return out;
            };
            if !text(n, src).contains(":=") {
                return out;
            }
            let names: Vec<Node> =
                kids(l).into_iter().filter(|c| c.kind_str() == "identifier").collect();
            if let Some(first) = names.first().filter(|x| text(**x, src) != "_") {
                out.push((text(*first, src), value_type(r, src).unwrap_or_default(), false, false));
            }
            for x in names.iter().skip(1).filter(|x| text(**x, src) != "_") {
                out.push((text(*x, src), Vec::new(), false, false));
            }
        }
        // Go `x := Foo{}`, `a, b := …`
        "short_var_declaration" => {
            let (Some(l), Some(r)) = (n.by_field("left"), n.by_field("right")) else {
                return out;
            };
            // (every name it declares is a local, typed or not: `endpoint :=
            // "/secure"` hides a package's `endpoint`)
            let values = kids(r);
            for (i, name) in kids(l).into_iter().enumerate() {
                if name.kind_str() != "identifier" || text(name, src) == "_" {
                    continue;
                }
                let t = values.get(i).and_then(|v| value_type(*v, src)).unwrap_or_default();
                out.push((text(name, src), t, false, false));
            }
        }
        _ => {}
    }
    out
}

/// The text of a string literal without its quotes.
/// Whether a Java lambda's block body returns a value (`return x;`), not
/// counting a lambda or class written inside it.
fn java_block_returns_value(block: Node) -> bool {
    let mut stack = kids(block);
    while let Some(n) = stack.pop() {
        match n.kind_str() {
            "lambda_expression" | "class_body" => continue,
            "return_statement" if n.named_child_count() > 0 => return true,
            _ => stack.extend(kids(n)),
        }
    }
    false
}

/// The string literal a Go function's body returns when its one statement is
/// `return "x"`.
fn go_returned_string(n: Node, src: &[u8]) -> Option<String> {
    let body = n.by_field("body")?;
    let stmts: Vec<Node> = kids(body).into_iter().filter(|c| !is_comment(c)).collect();
    let stmts = match stmts.as_slice() {
        [one] if one.kind_str() == "statement_list" => kids(*one),
        _ => stmts,
    };
    let [ret] = stmts.as_slice() else { return None };
    if ret.kind_str() != "return_statement" {
        return None;
    }
    let mut v = ret.named_child(0)?;
    if v.kind_str() == "expression_list" {
        v = v.named_child(0)?;
    }
    matches!(v.kind_str(), "interpreted_string_literal" | "raw_string_literal")
        .then(|| string_value(v, src))
        .filter(|s| !s.is_empty())
}

pub fn string_value(n: Node, src: &[u8]) -> String {
    let mut stack = vec![n];
    while let Some(c) = stack.pop() {
        if c.kind_str().contains("content") || c.kind_str() == "string_fragment" {
            return text(c, src);
        }
        stack.extend(kids(c));
    }
    let t = text(n, src);
    t.trim_matches(|c| c == '"' || c == '\'' || c == '`' || c == '<' || c == '>').to_string()
}

/// A new import fact at `n`, module-level until the walk says otherwise.
pub fn import(n: Node, form: ImportForm, module: impl Into<String>) -> ImportFact {
    ImportFact {
        line: line(n),
        form,
        module: module.into(),
        names: Vec::new(),
        alias: None,
        runs: Runs::ModuleLevel,
        is_static: false,
        system: false,
        public: false,
        byte: n.start_byte(),
        scope: None,
        within: Vec::new(),
        require: false,
        only: Vec::new(),
        except: Vec::new(),
    }
}

/// Read the references, imports and package of `facts`' file; `facts.defs`
/// must already be filled.
pub fn read(m: &dyn LanguageModule, root: Node, src: &[u8], facts: &mut FileFacts) {
    read_at(m, root, src, facts, 0);
}

thread_local! {
    /// `arg_kind` of the operator expressions of the tree being read, by node
    /// id. A chain `a + b + … + z` is a binary node per link, each asking what
    /// its left side is, which asks the link below: read again at every link
    /// (C#'s user-defined operator uses ask each operand of each link), 4,000
    /// terms took 18 s. Only while `read_at` reads one tree (`ArgMemo`): node
    /// ids are another tree's afterwards, and a Rust macro's arguments, parsed
    /// into a tree of their own, have a memo of their own.
    static ARG_MEMO: std::cell::RefCell<Option<HashMap<usize, crate::facts::Arg>>> =
        const { std::cell::RefCell::new(None) };
    /// `rust_type_decl`'s first `enum` / `struct` of each name, by the id of
    /// the root it was walked from: only while `read_at` reads one tree
    /// (`TypeDeclMemo`), as `ARG_MEMO`.
    static TYPE_DECLS: std::cell::RefCell<Option<TypeDecls>> =
        const { std::cell::RefCell::new(None) };
}

/// Root id -> type name -> (start byte, end byte, node id).
type TypeDecls = HashMap<usize, HashMap<String, (usize, usize, usize)>>;

/// `TYPE_DECLS` for one tree, the outer tree's again once dropped.
struct TypeDeclMemo(Option<TypeDecls>);

impl TypeDeclMemo {
    fn start() -> Self {
        TypeDeclMemo(TYPE_DECLS.with(|m| m.borrow_mut().replace(HashMap::new())))
    }
}

impl Drop for TypeDeclMemo {
    fn drop(&mut self) {
        let outer = self.0.take();
        TYPE_DECLS.with(|m| *m.borrow_mut() = outer);
    }
}

/// `ARG_MEMO` for one tree: a new one when made, the outer tree's again once
/// dropped (none at the top, a panic in the reader included).
struct ArgMemo(Option<HashMap<usize, crate::facts::Arg>>);

impl ArgMemo {
    fn start() -> Self {
        ArgMemo(ARG_MEMO.with(|m| m.borrow_mut().replace(HashMap::new())))
    }
}

impl Drop for ArgMemo {
    fn drop(&mut self) {
        let outer = self.0.take();
        ARG_MEMO.with(|m| *m.borrow_mut() = outer);
    }
}

/// `read`, `depth` macros deep (a Rust macro's arguments are read again as
/// expressions: `macro_refs`).
/// Rust `impl<S: Sink> Core<S> { … }`: the bound is written on the `impl`,
/// not on `struct Core<S>`, and a member asked of a field typed `S` in the
/// impl's methods is a member of `Sink` (rustc reads the impl's generics for
/// its items). The bound is given to the struct's parameter in the same
/// position of the self type's arguments, when every `impl` of the struct in
/// the file that bounds it agrees; a bound the struct writes itself stays.
fn rust_impl_bounds(root: Node, src: &[u8], defs: &mut [Def]) {
    let mut found: HashMap<(usize, usize), Option<Vec<String>>> = HashMap::new();
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        if n.kind_str() != "impl_item" {
            stack.extend(kids(n));
            continue;
        }
        let (names, bounds) = type_params_bounds(n, src);
        if names.is_empty() {
            continue;
        }
        let Some(ty) = n.by_field("type").filter(|t| t.kind_str() == "generic_type") else {
            // a blanket impl (`impl<S: Sink> Sink for &mut S`): every
            // parameter is its methods'
            let own: Vec<(String, Option<Vec<String>>)> =
                names.iter().cloned().zip(bounds.iter().cloned()).collect();
            give_impl_params(n, &own, defs);
            continue;
        };
        let Some(base) = ty.by_field("type").map(|b| text(b, src)) else { continue };
        let args: Vec<String> = ty
            .by_field("type_arguments")
            .map(kids)
            .unwrap_or_default()
            .into_iter()
            .filter(|a| !matches!(a.kind_str(), "lifetime" | "<" | ">" | ","))
            .map(|a| text(a, src))
            .collect();
        let Some(si) = defs.iter().position(|d| {
            d.kind.is_class_like() && d.name == base && !d.rare().type_params.is_empty()
        }) else {
            continue;
        };
        let struct_param = |pos: usize, name: &str| {
            defs.iter().any(|d| {
                d.kind.is_class_like()
                    && d.name == base
                    && d.rare().type_params.get(pos).is_some_and(|p| p == name)
            })
        };
        // the impl's parameters that are not the struct's own under the same
        // name (`impl<'a, S: Sink> Sink for &'a mut S`, `impl<X: Sink> Core<X>`)
        // are names of its methods: `S::Error` in a signature is the bound's
        let own: Vec<(String, Option<Vec<String>>)> = names
            .iter()
            .zip(bounds.iter())
            .filter(|(name, _)| {
                !args.iter().enumerate().any(|(pos, a)| a == *name && struct_param(pos, name))
            })
            .map(|(name, b)| (name.clone(), b.clone()))
            .collect();
        give_impl_params(n, &own, defs);
        for (pos, arg) in args.iter().enumerate() {
            let Some(i) = names.iter().position(|x| x == arg) else { continue };
            let Some(bound) = bounds.get(i).cloned().flatten() else { continue };
            if pos >= defs[si].rare().type_params.len() {
                continue;
            }
            found
                .entry((si, pos))
                .and_modify(|b| {
                    if b.as_ref() != Some(&bound) {
                        *b = None; // two impls bound it differently
                    }
                })
                .or_insert(Some(bound));
        }
    }
    for ((si, pos), bound) in found {
        let d = &mut defs[si];
        if d.rare().type_bounds.len() < d.rare().type_params.len() {
            let n = d.rare().type_params.len();
            d.rare_mut().type_bounds.resize(n, None);
        }
        if d.rare().type_bounds[pos].is_none() {
            d.rare_mut().type_bounds[pos] = bound;
        }
    }
}

/// The callables an `impl` block holds get its parameters as their own,
/// after any of theirs (a method's own parameter of the name comes first).
fn give_impl_params(imp: Node, params: &[(String, Option<Vec<String>>)], defs: &mut [Def]) {
    if params.is_empty() {
        return;
    }
    let (lo, hi) = (imp.start_byte(), imp.end_byte());
    for d in defs.iter_mut() {
        if !d.kind.is_callable() || d.start_byte < lo || d.start_byte >= hi || d.block {
            continue;
        }
        if d.rare().type_bounds.len() < d.rare().type_params.len() {
            let n = d.rare().type_params.len();
            d.rare_mut().type_bounds.resize(n, None);
        }
        for (name, bound) in params {
            if !d.rare().type_params.iter().any(|p| p == name) {
                d.rare_mut().type_params.push(name.clone());
                d.rare_mut().type_bounds.push(bound.clone());
            }
        }
    }
}

fn read_at(m: &dyn LanguageModule, root: Node, src: &[u8], facts: &mut FileFacts, depth: usize) {
    let _memo = ArgMemo::start();
    let _types = TypeDeclMemo::start();
    let rust = facts.lang == Some(crate::lang::Lang::Rust);
    let js_strict_file = facts.lang == Some(crate::lang::Lang::JavaScript) && js_strict(root, src);
    // Rust macro invocations, for the calls in their arguments
    let mut macros: Vec<Node> = Vec::new();
    let macro_depth = depth;
    let by_node: HashMap<usize, usize> =
        facts.defs.iter().enumerate().map(|(i, d)| (d.node_id, i)).collect();
    let mut refs: Vec<RefFact> = Vec::new();
    let mut imports: Vec<ImportFact> = Vec::new();
    let mut locals: Vec<Local> = Vec::new();
    // byte ranges of declarations the grammar misread (`misread_variable`)
    let mut misread: Vec<(usize, usize)> = Vec::new();
    // JS: what a `this` at each byte belongs to (`RefFact::this_of`)
    let mut this_at: HashMap<usize, Vec<String>> = HashMap::new();
    // C++: the names each function declares as pointers or arrays, and the
    // file's pointer fields (`cpp_pointer_names`)
    let mut cpp_pointers: HashMap<usize, std::collections::HashSet<String>> = HashMap::new();
    let csharp = facts.lang == Some(crate::lang::Lang::CSharp);
    let java = facts.lang == Some(crate::lang::Lang::Java);
    let push = |refs: &mut Vec<RefFact>, n: Node, kind, path: Vec<String>, context, def| {
        if path.is_empty() || path.last().is_some_and(|s| s == UNKNOWN || s.is_empty()) {
            return;
        }
        let arity = (csharp
            && (matches!(kind, RefKind::Type | RefKind::New)
                || (kind == RefKind::Call
                    && path.len() >= 2
                    && path[0].chars().next().is_some_and(|c| c.is_uppercase()))))
        .then(|| {
            let name = if kind == RefKind::Call { &path[0] } else { path.last()? };
            // A call's reference node can be just `Make`; its receiver
            // `Box<int>` is beside it in the enclosing member access.
            let mut at = Some(n);
            let mut depth = 0;
            while let Some(x) = at {
                if let Some(arity) = written_arity(x, name, src) {
                    return Some(arity);
                }
                at = x.parent();
                depth += 1;
                if depth == 5 {
                    break;
                }
            }
            None
        })
        .flatten();
        refs.push(RefFact {
            line: line(n),
            kind,
            path,
            context,
            from_def: def,
            rare: None,
            args: None,
            self_arg: false,
            hints: Vec::new(),
            targs: 0,
            arity,
            recv: None,
            // (Java `new Object() { … }.hi()`: the call is the method's
            // around, not the anonymous class's it starts with)
            byte: java
                .then(|| {
                    n.by_field("object")
                        .filter(|o| {
                            o.kind_str() == "object_creation_expression"
                                && kids(*o).iter().any(|c| c.kind_str() == "class_body")
                        })
                        .and_then(|_| n.by_field("name"))
                })
                .flatten()
                .map_or(n.start_byte(), |x| x.start_byte()),
        });
    };
    // `(span node, name node, kind, from state_defs)`
    let mut extras: Vec<(Node, Node, crate::facts::DefKind, bool)> = Vec::new();
    // (Objective-C: each `@property`, whose accessors are added once the
    // classes have their indexes)
    let mut objc_props: Vec<Node> = Vec::new();
    let mut objc_ivars: HashMap<usize, Vec<String>> = HashMap::new();
    let mut state = crate::state::State::new(m.assignment_declares());
    let mut conc = crate::concurrency::Walk::default();
    conc.types =
        facts.defs.iter().filter(|d| d.kind.is_class_like()).map(|d| d.name.clone()).collect();
    let reads_sync = crate::concurrency::reads(facts.lang);
    let mut resources: Vec<crate::resources::ResourceUse> = Vec::new();
    // `(node, depth)`; `anc` holds the ancestors of the node being visited
    let mut stack = vec![(root, 0usize)];
    let mut anc: Vec<Node> = Vec::new();
    // per ancestor: where in `anc` the nearest one that holds locals
    // (`holds_locals`) is, and whether the nearest C# `checked` /
    // `unchecked` around is `checked`: carried down the walk, never looked
    // for again at every node (a chain of 8,000 `+` was quadratic)
    let mut in_force: Vec<Option<usize>> = Vec::new();
    let mut checks: Vec<bool> = Vec::new();
    // (and where the nearest C++ function or lambda around is)
    let mut functions: Vec<Option<usize>> = Vec::new();
    // closures that are no definitions: (start, end, the names they bind)
    let mut closures: Vec<ClosureScope> = Vec::new();
    // a closure called where it is written as a declaration's value: its
    // first byte -> (the declared name, the declaration's first byte)
    let mut invoked: HashMap<usize, (String, usize)> = HashMap::new();
    // where a declaration whose value is a function starts
    let mut function_decls: std::collections::HashSet<usize> = std::collections::HashSet::new();
    let mut outer_names: Vec<(usize, String)> = Vec::new();
    // every closure: (start, end, first line, last line, node id)
    let mut blocks: Vec<(usize, usize, u32, u32, usize)> = Vec::new();
    // lambdas with a receiver: (start, end, where the receiver comes from)
    let mut receivers: Vec<(usize, usize, crate::facts::ReceiverOf)> = Vec::new();
    let mut steps = 0usize;
    // block scopes: a local declared while a node was read lives until the
    // block around that node ends
    let scoped = !matches!(
        facts.lang,
        Some(crate::lang::Lang::Python | crate::lang::Lang::Ruby | crate::lang::Lang::Php) | None
    );
    let ecma = matches!(
        facts.lang,
        Some(
            crate::lang::Lang::JavaScript | crate::lang::Lang::TypeScript | crate::lang::Lang::Tsx
        )
    );
    let go = facts.lang == Some(crate::lang::Lang::Go);
    let cpp = facts.lang == Some(crate::lang::Lang::Cpp);
    let python = facts.lang == Some(crate::lang::Lang::Python);
    let mut stamped = 0usize;
    let mut until = 0usize;
    // (Python: a comprehension's targets are its own names, 6.2.6; its first
    // iterable is evaluated in the scope around it: the local is out of
    // force from its target to that iterable's end)
    let mut py_after = 0usize;
    let mut scope = 0usize;
    let mut declared: Option<(usize, usize)> = None;
    let mut value_nodes: HashMap<usize, Option<(usize, usize)>> = HashMap::new();
    let gated = m.may_disable(src);
    while let Some((n, depth)) = stack.pop() {
        if gated && !m.enabled(n, src) {
            continue;
        }
        for l in locals[stamped..].iter_mut().filter(|l| !l.field && l.until == 0) {
            l.until = until;
            l.scope = scope;
            if let Some((_, end)) = declared.filter(|(value, _)| l.byte < *value && scoped) {
                l.after = end;
            }
            if py_after != 0 {
                l.after = py_after;
            }
        }
        stamped = locals.len();
        py_after = 0;
        anc.truncate(depth);
        in_force.truncate(depth);
        checks.truncate(depth);
        functions.truncate(depth);
        // (the nearest function or lambda around this node, never itself)
        let function = functions.last().copied().flatten().map(|i| anc[i]);
        until = 0;
        scope = 0;
        // (the declaration the node is, or is the name of)
        // (never a definition's own node: a parameter's default value is
        // no value its function is declared with)
        // (each node's answer is kept: the ancestors are asked again for each
        // of their children, and a literal of 20,000 elements made it
        // quadratic: `value_node` reads every child of the node it is given)
        declared = std::iter::once(&n)
            .chain(anc.iter().rev().take(2))
            .filter(|a| !by_node.contains_key(&a.id()))
            .find_map(|a| {
                *value_nodes
                    .entry(a.id())
                    // (a `for … of` / `for … in` declaration ends with what it
                    // iterates: its body is where the name is in force)
                    .or_insert_with(|| {
                        value_node(*a).map(|v| {
                            let loop_head = a.kind_str() == "for_in_statement";
                            (v.start_byte(), if loop_head { v.end_byte() } else { a.end_byte() })
                        })
                    })
            });
        // (JS `var` is the function's, whatever block it is written in)
        // (`for (var x of xs)` too)
        let hoisted = ecma
            && (n.kind_str() == "variable_declaration"
                || anc.last().is_some_and(|a| a.kind_str() == "variable_declaration")
                || (n.kind_str() == "for_in_statement"
                    && n.by_field("kind").is_some_and(|k| text(k, src) == "var")));
        if scoped && !hoisted {
            // (what a definition's own node declares, its parameters, is its;
            // the nearest block among the ancestors is carried down the walk,
            // `in_force`: looked for anew at every node, a chain of 8,000 `+`
            // was quadratic)
            let around = if holds_locals(&n, facts.lang, &by_node, &facts.defs) {
                Some(n)
            } else {
                in_force.last().copied().flatten().map(|i| anc[i])
            };
            (scope, until) = around
                // (the block's start only where a statement's init declares:
                // a function's parameters and its body are one block)
                .map_or((0, 0), |a| {
                    let statement = (go && GO_STATEMENT_BLOCKS.contains(&a.kind_str()))
                        || (cpp && CPP_STATEMENT_BLOCKS.contains(&a.kind_str()))
                        || (facts.lang == Some(crate::lang::Lang::Kotlin)
                            && a.kind_str() == "when_expression");
                    (if statement { a.start_byte() } else { 0 }, a.end_byte())
                });
        }
        if n.kind_str() == "decorator"
            && matches!(facts.lang, Some(crate::lang::Lang::TypeScript | crate::lang::Lang::Tsx))
        {
            facts.decorator_spans.push((n.start_byte(), n.end_byte()));
        }
        if n.kind_str() == "class_declaration" && facts.lang == Some(crate::lang::Lang::Kotlin) {
            let ks = kids(n);
            let start = ks
                .iter()
                .find(|c| matches!(c.kind_str(), "primary_constructor" | "delegation_specifier"))
                .map(|c| c.start_byte());
            let end = ks
                .iter()
                .find(|c| matches!(c.kind_str(), "class_body" | "enum_class_body"))
                .map_or(n.end_byte(), |c| c.start_byte());
            if let Some(start) = start {
                facts.header_spans.push((start, end));
            }
        }
        if python && n.kind_str() == "lambda" {
            let in_class = anc
                .iter()
                .rev()
                .find(|a| {
                    matches!(a.kind_str(), "function_definition" | "lambda" | "class_definition")
                })
                .is_some_and(|a| a.kind_str() == "class_definition");
            if let (true, Some(b)) = (in_class, n.by_field("body")) {
                facts.class_inner_scopes.push((b.start_byte(), b.end_byte(), 0, 0));
            }
        }
        if python && n.kind_str() == "for_in_clause" {
            if let Some(c) = n.parent().filter(|c| {
                matches!(
                    c.kind_str(),
                    "list_comprehension"
                        | "set_comprehension"
                        | "dictionary_comprehension"
                        | "generator_expression"
                )
            }) {
                until = c.end_byte();
                let first = kids(c).into_iter().find(|x| x.kind_str() == "for_in_clause");
                if first.is_some_and(|x| x.id() == n.id()) {
                    py_after = n.by_field("right").map_or(0, |r| r.end_byte());
                    // (one written in a class body: only its first iterable
                    // is read in the class scope, 6.2.6 / 4.2.2)
                    let in_class = anc
                        .iter()
                        .rev()
                        .find(|a| {
                            matches!(
                                a.kind_str(),
                                "function_definition" | "lambda" | "class_definition"
                            )
                        })
                        .is_some_and(|a| a.kind_str() == "class_definition");
                    if let (true, Some(r)) = (in_class, n.by_field("right")) {
                        facts.class_inner_scopes.push((
                            c.start_byte(),
                            c.end_byte(),
                            r.start_byte(),
                            r.end_byte(),
                        ));
                    }
                }
            }
        }
        steps += 1;
        if steps > 2_000_000 {
            break;
        }
        if rust && n.kind_str() == "macro_invocation" {
            macros.push(n);
            // (outside any definition, its arguments are a scope: `rgtest!(name,
            // |dir: Dir, mut cmd: TestCommand| { … })`)
            if let Some(tt) = kids(n).into_iter().find(|c| c.kind_str() == "token_tree") {
                blocks.push((
                    tt.start_byte(),
                    tt.end_byte(),
                    tt.start_position().row as u32 + 1,
                    tt.end_position().row as u32 + 1,
                    tt.id(),
                ));
            }
        }
        // a declaration whose value is a function: `const f: T = () => …`
        if n.by_field("value").is_some_and(|v| is_closure(v.kind_str())) {
            function_decls.insert(n.start_byte());
        }
        // `var Dataset = (function () { function Dataset() {} … return
        // Dataset })()`: the function called where it is written, as the
        // value of a declaration; the declared name is what it returns
        if is_closure(n.kind_str()) {
            let mut up = anc.iter().rev().filter(|a| a.kind_str() != "parenthesized_expression");
            let call = up.next().filter(|c| {
                c.kind_str() == "call_expression"
                    && c.by_field("function").is_some_and(|f| {
                        f.start_byte() <= n.start_byte() && n.end_byte() <= f.end_byte()
                    })
            });
            let decl = call.and(up.next()).filter(|d| d.kind_str() == "variable_declarator");
            if let Some(d) = decl {
                if let Some(name) = d.by_field("name").filter(|x| x.kind_str() == "identifier") {
                    invoked.insert(n.start_byte(), (text(name, src), d.start_byte()));
                }
            }
        }
        // (Ruby's `{ … }` block is a `block` under its call)
        if is_closure(n.kind_str())
            || (n.kind_str() == "block" && anc.last().is_some_and(|a| a.kind_str() == "call"))
        {
            blocks.push((
                n.start_byte(),
                n.end_byte(),
                n.start_position().row as u32 + 1,
                n.end_position().row as u32 + 1,
                n.id(),
            ));
        }
        if facts.package.is_none() {
            if let Some(p) = m.package_of(n, src) {
                facts.package = Some(p);
            }
        }
        facts.exports.extend(m.exports_of(n, src));
        if let Some(found) = m.imports_of(n, src) {
            imports.extend(found);
            continue;
        }
        // C# `[assembly: Stamp]`: no declaration owns it; the file is its source.
        if n.kind_str() == "global_attribute" {
            for a in kids(n).into_iter().filter(|a| a.kind_str() == "attribute") {
                if let Some(path) = a.by_field("name").and_then(|name| path_of(name, src)) {
                    let arity = a.by_field("name").and_then(|name| {
                        path.last().and_then(|last| written_arity(name, last, src))
                    });
                    let at = refs.len();
                    push(&mut refs, a, RefKind::Decorator, path, "decorator", None);
                    refs[at].arity = arity;
                }
            }
        }
        // Rust `impl RequestBuilder<WithBody> { fn new() … }`: the impl's type
        // arguments, on each function of its body
        if n.kind_str() == "impl_item" {
            let targs = n
                .by_field("type")
                .filter(|t| t.kind_str() == "generic_type")
                .map(|t| rust_targ_names(t, src))
                .unwrap_or_default();
            // (`impl<M: Matcher> Matcher for &M`: for its own type parameter)
            let blanket = n.by_field("type").is_some_and(|mut t| {
                while matches!(t.kind_str(), "reference_type" | "pointer_type") {
                    match t.by_field("type") {
                        Some(x) => t = x,
                        None => return false,
                    }
                }
                t.kind_str() == "type_identifier"
                    && type_params(n, src).iter().any(|p| *p == text(t, src))
            });
            let of_trait = n.by_field("trait").is_some();
            if !targs.is_empty() || blanket || of_trait {
                for item in n.by_field("body").map(kids).unwrap_or_default() {
                    if let Some(&di) = by_node.get(&item.id()) {
                        facts.defs[di].rare_mut().owner_targs = targs.clone();
                        facts.defs[di].blanket = blanket;
                        facts.defs[di].trait_impl = of_trait;
                    }
                }
            }
        }
        facts.spec_includes.extend(m.spec_includes(n, src));
        if facts.lang == Some(crate::lang::Lang::ObjC) {
            match n.kind_str() {
                "property_declaration" => objc_props.push(n),
                "struct_declaration" => {
                    if let Some(ty) = crate::lang::objc::declared_type(n, src) {
                        objc_ivars.insert(n.start_byte(), ty);
                    }
                }
                "compatibility_alias_declaration" => {
                    if let Some(class) = n.by_field("alias") {
                        objc_ivars.insert(n.start_byte(), vec![text(class, src)]);
                    }
                }
                _ => {}
            }
        }
        if !by_node.contains_key(&n.id()) {
            if let Some((name, kind)) = m.extra_def(n, src) {
                extras.push((n, name, kind, false));
            }
            extras.extend(m.state_defs(n, src).into_iter().map(|(a, b, k)| (a, b, k, true)));
            // C# properties are added as extra definitions below. Their
            // attributes still belong to the property at this source span.
            if crate::parse::current() == Some(crate::lang::Lang::CSharp)
                && n.kind_str() == "property_declaration"
            {
                let mut decos = Vec::new();
                decorators(n, src, &mut decos);
                for (p, args, arity) in decos {
                    let at = refs.len();
                    push(&mut refs, n, RefKind::Decorator, p.clone(), "decorator", None);
                    refs[at].arity = arity;
                    if args.is_some() {
                        let at = refs.len();
                        push(&mut refs, n, RefKind::New, p, "attribute_constructor", None);
                        refs[at].args = args;
                        refs[at].arity = arity;
                    }
                }
            }
            let found = m.heritage_of(n, src);
            if !found.is_empty() {
                let owner = m.heritage_owner(n, src);
                for (kind, path) in found {
                    let at = refs.len();
                    push(&mut refs, n, kind, path, "", None);
                    if let Some(r) = refs.get_mut(at) {
                        r.rare_mut().from_owner = owner.clone();
                    }
                }
            }
        }
        if let Some(&di) = by_node.get(&n.id()) {
            facts.defs[di].private = m.private_def(n, src);
            facts.defs[di].is_static = m.static_def(n, src);
            if let Some(o) = m.object_of(n, src) {
                facts.defs[di].rare_mut().object = Some(o);
            }
            if facts.defs[di].kind.is_callable() {
                facts.defs[di].rare_mut().receiver = m.receiver_of(n, src);
            }
            if matches!(n.kind_str(), "object_creation_expression" | "object_literal") {
                facts.defs[di].anonymous = true;
            }
            // Swift `case first(Repo)`: the types of what the case carries,
            // in order (what `case .first(let r)` takes apart)
            if n.kind_str() == "enum_entry" {
                facts.defs[di].rare_mut().rets = swift_case_payload(n, src);
            }
            if facts.defs[di].kind.is_class_like() {
                let name = facts.defs[di].name.clone();
                facts.defs[di].rare_mut().self_params = self_params(n, src, &name);
                // `class Response<T>`: what a declaration's type arguments bind
                facts.defs[di].rare_mut().type_params = type_params(n, src);
                facts.defs[di].rare_mut().type_bounds = type_params_bounds(n, src).1;
                if csharp {
                    facts.defs[di].rare_mut().type_bounds_all =
                        csharp_type_bounds(n, src, &facts.defs[di].rare().type_params);
                } else if java {
                    facts.defs[di].rare_mut().type_bounds_all =
                        java_type_bounds(n, src, &facts.defs[di].rare().type_params);
                } else if facts.lang == Some(crate::lang::Lang::Kotlin) {
                    facts.defs[di].rare_mut().type_bounds_all =
                        kotlin_type_bounds(n, src, &facts.defs[di].rare().type_params);
                }
                if rust {
                    facts.defs[di].rare_mut().type_defaults = rust_type_defaults(n, src);
                }
                // `class UserRepo : Repo<User>`: what it binds its bases' to
                facts.defs[di].rare_mut().base_targs = base_targs(n, src);
                // Rust `struct Script(Arc<Mutex<State>>)`: its numbered fields
                if let Some(list) =
                    kids(n).into_iter().find(|c| c.kind_str() == "ordered_field_declaration_list")
                {
                    let types: Vec<Node> = kids(list)
                        .into_iter()
                        .filter(|c| !is_comment(c) && !c.kind_str().contains("visibility"))
                        .filter(|c| c.kind_str() != "attribute_item")
                        .collect();
                    facts.defs[di].rare_mut().rets =
                        types.iter().map(|t| first_type(*t, src).unwrap_or_default()).collect();
                    facts.defs[di].rare_mut().part_sealed =
                        types.iter().map(|t| sealed_type(*t, src)).collect();
                }
                // Java `record Holder(Repo repo)`: its components, in order
                // (what a record pattern takes apart)
                if n.kind_str() == "record_declaration" {
                    if let Some(ps) = n.by_field("parameters") {
                        facts.defs[di].rare_mut().rets = kids(ps)
                            .into_iter()
                            .filter(|c| c.kind_str() == "formal_parameter")
                            .map(|c| {
                                c.by_field("type")
                                    .and_then(|t| first_type(t, src))
                                    .unwrap_or_default()
                            })
                            .collect();
                    }
                }
                // Kotlin `class Name(val a: A, b: B = …)`: the primary
                // constructor's parameters are the class's
                if let Some(pc) =
                    kids(n).into_iter().find(|c| c.kind_str() == "primary_constructor")
                {
                    facts.defs[di].plist = params_in(pc, false, src);
                    facts.defs[di].params = u8::try_from(facts.defs[di].plist.len()).ok();
                }
            }
            // `type Either<L, A> = …`: its parameters are names of its own
            if facts.defs[di].kind == crate::facts::DefKind::TypeAlias {
                facts.defs[di].rare_mut().type_params = type_params(n, src);
                if n.kind_str() == "delegate_declaration" {
                    facts.defs[di].plist = param_list(n, src);
                    facts.defs[di].params = u8::try_from(facts.defs[di].plist.len()).ok();
                }
                // Rust `type Repos = Vec<Repo>`: iterating the alias yields
                // the collection's element, not the alias itself.
                if n.kind_str() == "type_item"
                    && crate::parse::current() == Some(crate::lang::Lang::Rust)
                {
                    facts.defs[di].rare_mut().elem = written_elem(n, src);
                }
                // Go `type byName []*Command`, `type Header map[string][]string`:
                // a defined collection type holds its element (and keys)
                if matches!(n.kind_str(), "type_spec" | "type_alias")
                    && crate::parse::current() == Some(crate::lang::Lang::Go)
                {
                    facts.defs[di].rare_mut().elem = written_elem(n, src)
                        .or_else(|| n.by_field("type").and_then(|t| map_value(t, src)));
                    facts.defs[di].rare_mut().targs = written_targs(n, src);
                    facts.defs[di].rare_mut().targ_elems = written_targ_elems(n, src);
                    facts.defs[di].keyed = written_keyed(n, src);
                    facts.defs[di].rare_mut().key = written_key(n, src);
                    // the type named on the right: an alias is that type
                    // (`type A = T`: `declared_type`); a defined type has its
                    // fields, embeddings and, of an interface, its methods
                    // (`type Copy Base`: `value_path`)
                    let named = n
                        .by_field("type")
                        .filter(|t| {
                            matches!(
                                t.kind_str(),
                                "type_identifier"
                                    | "qualified_type"
                                    | "generic_type"
                                    | "pointer_type"
                                    | "parenthesized_type"
                            )
                        })
                        .and_then(|t| first_type(t, src).or_else(|| path_of(t, src)));
                    if n.kind_str() == "type_alias" {
                        facts.defs[di].declared_type = named;
                    } else {
                        facts.defs[di].value_path = named;
                    }
                }
            }
            if facts.defs[di].kind.is_callable() {
                facts.defs[di].rare_mut().lambda_receiver = lambda_receiver(n, src);
                facts.defs[di].rare_mut().type_params = type_params(n, src);
                facts.defs[di].rare_mut().type_bounds = type_params_bounds(n, src).1;
                if csharp {
                    facts.defs[di].rare_mut().type_bounds_all =
                        csharp_type_bounds(n, src, &facts.defs[di].rare().type_params);
                } else if java {
                    facts.defs[di].rare_mut().type_bounds_all =
                        java_type_bounds(n, src, &facts.defs[di].rare().type_params);
                } else if facts.lang == Some(crate::lang::Lang::Kotlin) {
                    facts.defs[di].rare_mut().type_bounds_all =
                        kotlin_type_bounds(n, src, &facts.defs[di].rare().type_params);
                }
                // Go `func (b Box[U]) Go(u U)`: the receiver's type arguments
                // are the method's names for the type's parameters (bounded
                // as the type's are: `type_param_around`)
                if n.kind_str() == "method_declaration" {
                    let named = go_receiver_type_params(n, src);
                    facts.defs[di].rare_mut().type_bounds.extend(named.iter().map(|_| None));
                    facts.defs[di].rare_mut().type_params.extend(named);
                }
                facts.defs[di].rare_mut().elem =
                    return_elem(n, src).or_else(|| go_yield_elem(n, src));
                facts.defs[di].keyed = return_keyed(n, src);
                facts.defs[di].rare_mut().key = return_key(n, src);
                facts.defs[di].rare_mut().targs = return_targs(n, src);
                facts.defs[di].rare_mut().targ_elems = return_targ_elems(n, src);
                (facts.defs[di].rare_mut().rets, facts.defs[di].rare_mut().ret_names) =
                    return_tuple(n, src);
                if let Some((inner, sealed)) = return_wraps(n, src) {
                    facts.defs[di].wraps = Some(inner);
                    facts.defs[di].sealed = sealed;
                }
                facts.defs[di].plist = if facts.lang == Some(crate::lang::Lang::Elixir) {
                    crate::lang::elixir::params(n, src)
                } else {
                    param_list(n, src)
                };
                facts.defs[di].params = u8::try_from(facts.defs[di].plist.len()).ok();
                facts.defs[di].rust_mut_self = rust && rust_mutable_receiver(n, src);
                if let Some(v) = body_value(n) {
                    if let Some(path) = returned_path(v, src) {
                        note_return(&mut facts.defs[di], path);
                    }
                    note_parts(&mut facts.defs[di], v, src);
                    note_members(&mut facts.defs[di], v, src);
                }
            }
            // Java: the result type a method writes, as written (`Number`,
            // `List<Elem>`): an argument's type where it is no project type
            if facts.lang == Some(crate::lang::Lang::Java) && n.kind_str() == "method_declaration" {
                facts.defs[di].written_head = n.by_field("type").map(|t| text(t, src));
            }
            // GORM: `func (Order) TableName() string { return "orders" }`
            if facts.lang == Some(crate::lang::Lang::Go)
                && n.kind_str() == "method_declaration"
                && facts.defs[di].name == "TableName"
            {
                facts.defs[di].rare_mut().table = go_returned_string(n, src);
            }
            if rust {
                facts.defs[di].rare_mut().where_bounds = rust_where_bounds(n, src);
                facts.defs[di].rare_mut().scope_lines = rust_item_scope(n);
            }
            if facts.lang == Some(crate::lang::Lang::Lua) {
                facts.defs[di].rare_mut().scope_bytes = crate::lang::lua::local_scope(n, src);
            }
            if facts.lang == Some(crate::lang::Lang::Kotlin) {
                facts.defs[di].rare_mut().scope_lines = kotlin_local_scope(n);
                facts.defs[di].rare_mut().companion = kotlin_companion(n, src);
                facts.defs[di].operator =
                    kids(n).into_iter().filter(|c| c.kind_str() == "modifiers").flat_map(kids).any(
                        |c| matches!(text(c, src).as_str(), "operator" | "infix" | "override"),
                    );
            }
            // (TypeScript: a declaration in a block is a name of the block,
            // a function's too: NameResolver's block locals)
            // (JavaScript: in strict code, a module or a `"use strict"`
            // script, as TypeScript's; a sloppy script hoists it, Annex B)
            // (a `var` is the function's wherever it is written)
            let var = js_strict_file && {
                let mut up = Some(n);
                let mut found = false;
                for _ in 0..3 {
                    let Some(x) = up else { break };
                    if x.kind_str() == "variable_declaration" {
                        found = true;
                        break;
                    }
                    up = x.parent();
                }
                found
            };
            if js_strict_file && !var {
                facts.defs[di].rare_mut().scope_lines = ecma_block_scope(n);
            }
            if matches!(facts.lang, Some(crate::lang::Lang::TypeScript | crate::lang::Lang::Tsx)) {
                facts.defs[di].rare_mut().scope_lines = ecma_block_scope(n);
                facts.defs[di].global = in_declare_global(n);
                // `type R = Repo`, `type Bear = Animal & { honey: boolean }`:
                // the one type the alias names is what a value of it has
                // `set(): this`: the result is what the method is called on
                let returns_this = n
                    .by_field("return_type")
                    .is_some_and(|r| kids(r).iter().any(|c| c.kind_str() == "this_type"));
                if returns_this {
                    facts.defs[di].written_head = Some("this".to_string());
                }
                // `interface Dict { [key: string]: Repo }`: what an index gives
                // (`type Repos = { [K in 'a' | 'b']: Repo }`: a mapped type's
                // members are all of its type, as an index signature's are)
                if matches!(
                    n.kind_str(),
                    "interface_declaration" | "class_declaration" | "type_alias_declaration"
                ) {
                    let body = if n.kind_str() == "type_alias_declaration" {
                        n.by_field("value").filter(|v| v.kind_str() == "object_type")
                    } else {
                        n.by_field("body")
                    };
                    let sig = body.and_then(|b| {
                        kids(b).into_iter().find(|c| {
                            c.kind_str() == "index_signature"
                                && (n.kind_str() == "type_alias_declaration"
                                    || !kids(*c)
                                        .iter()
                                        .any(|x| x.kind_str() == "mapped_type_clause"))
                        })
                    });
                    if let Some(t) = sig.and_then(|s| s.by_field("type")) {
                        facts.defs[di].rare_mut().elem = first_type(t, src);
                    }
                }
                // `isRepo(x): x is Repo`, `assertRepo(x): asserts x is Repo`:
                // the parameter a call narrows (`is x`, `asserts x`)
                if let Some(pred) = ts_predicate(n, src) {
                    facts.defs[di].written_head = Some(pred);
                }
                if n.kind_str() == "type_alias_declaration" {
                    facts.defs[di].declared_type =
                        n.by_field("value").and_then(|v| ts_aliased(v, src));
                }
                // (`@dec(…) export class C`: the grammar puts the decorators
                // on the export, yet what they use is the class's, as
                // `@dec(…) class C` is)
                if let Some(p) = n.parent().filter(|p| p.kind_str() == "export_statement") {
                    if kids(p).iter().any(|c| c.kind_str() == "decorator") {
                        facts.defs[di].start_byte = p.start_byte();
                    }
                }
            }
            // (a class expression's name is a name of its own body only, as a
            // function expression's is: `const Made = class Inner { … }`)
            if matches!(
                facts.lang,
                Some(
                    crate::lang::Lang::JavaScript
                        | crate::lang::Lang::TypeScript
                        | crate::lang::Lang::Tsx
                )
            ) && n.kind_str() == "class"
                && n.by_field("name").is_some()
            {
                facts.defs[di].rare_mut().scope_lines = Some((
                    line(n),
                    line(n) + n.end_position().row as u32 - n.start_position().row as u32,
                ));
            }
            if facts.defs[di].kind.is_class_like() {
                let name = facts.defs[di].name.clone();
                facts.defs[di].rare_mut().table =
                    crate::resources::declared_table(n, src, facts.lang, &name);
            }
            let def: &Def = &facts.defs[di];
            for (kind, path) in m.heritage_of(n, src) {
                push(&mut refs, n, kind, path, "", Some(di));
            }
            let mut decos = Vec::new();
            decorators(n, src, &mut decos);
            for (p, args, arity) in decos {
                let at = refs.len();
                push(&mut refs, n, RefKind::Decorator, p.clone(), "decorator", Some(di));
                refs[at].arity = arity;
                if crate::parse::current() == Some(crate::lang::Lang::CSharp) && args.is_some() {
                    let at = refs.len();
                    push(&mut refs, n, RefKind::New, p, "attribute_constructor", Some(di));
                    refs[at].args = args;
                    refs[at].arity = arity;
                } else if ecma && args.is_some() {
                    // `@color("red")`: a call of the factory
                    let at = refs.len();
                    push(&mut refs, n, RefKind::Call, p, "decorator_call", Some(di));
                    refs[at].args = args;
                }
            }
            // (a scope with parameters is one for them too: C# 14
            // `extension(RestRequest request) { … }`, whose members use `request`)
            // (a Java annotation element, `Mode mode() default …;`, writes its
            // type as a method writes its result)
            if is_callable(def.kind)
                || def.block
                || matches!(
                    n.kind_str(),
                    "delegate_declaration" | "annotation_type_element_declaration"
                )
            {
                let mut types = Vec::new();
                signature_types(n, src, &mut types);
                for (p, ctx) in types {
                    push(&mut refs, n, RefKind::Type, p, ctx, Some(di));
                }
                let mut pstack: Vec<Node> = Vec::new();
                pstack.extend(params_field(n));
                pstack.extend(n.by_field("receiver"));
                pstack.extend(kids(n).into_iter().filter(|c| {
                    matches!(
                        c.kind_str(),
                        "parameter"
                            | "function_value_parameters"
                            | "parameter_list"
                            | "formal_parameters"
                            | "class_parameters"
                            | "primary_constructor"
                    )
                }));
                if let Some(ps) = declarator_params(n) {
                    pstack.push(ps);
                }
                // Java `Handler h = r -> r.find()`: the lambda's parameters,
                // typed by the target type (JLS 15.27.3); `r` alone is no list
                let lambda = (facts.lang == Some(crate::lang::Lang::Java))
                    .then(|| {
                        if n.kind_str() == "lambda_expression" {
                            Some((n, anc.to_vec()))
                        } else {
                            n.by_field("value").filter(|v| v.kind_str() == "lambda_expression").map(
                                |v| {
                                    let mut up = anc.to_vec();
                                    up.push(n);
                                    (v, up)
                                },
                            )
                        }
                    })
                    .flatten();
                // Objective-C `- (void)add:(Item *)it to:(Cart *)c`: each
                // `method_parameter` is a local of the type it writes
                if facts.lang == Some(crate::lang::Lang::ObjC) {
                    let method = match n.kind_str() {
                        "implementation_definition" => {
                            kids(n).into_iter().find(|c| c.kind_str() == "method_definition")
                        }
                        "method_definition" | "method_declaration" => Some(n),
                        _ => None,
                    };
                    let params = method.map(kids).unwrap_or_default();
                    for p in params.into_iter().filter(|c| c.kind_str() == "method_parameter") {
                        let Some(name) =
                            kids(p).into_iter().rev().find(|c| c.kind_str() == "identifier")
                        else {
                            continue;
                        };
                        let mut written = Vec::new();
                        if let Some(ty) =
                            kids(p).into_iter().find(|c| c.kind_str() == "method_type")
                        {
                            types_in(ty, src, "parameter_type", &mut written);
                        }
                        locals.push(Local {
                            name: text(name, src),
                            path: written.into_iter().next().map(|(p, _)| p).unwrap_or_default(),
                            declared: true,
                            field: false,
                            assigned: false,
                            value_args: Vec::new(),
                            sealed: false,
                            keyed: false,
                            from_def: Some(di),
                            byte: n.start_byte(),
                            until: 0,
                            scope: 0,
                            after: 0,
                            rare: None,
                        });
                    }
                }
                if let Some((lam, up)) = lambda {
                    pstack.clear();
                    let types = java_lambda_types(&up, lam, src).unwrap_or_default();
                    for (j, (name, written, _)) in closure_params(lam, src).into_iter().enumerate()
                    {
                        // (a type either way; untyped and with no target,
                        // it still hides a field of its name)
                        let path = if written.is_empty() {
                            types.get(j).cloned().unwrap_or_default()
                        } else {
                            written
                        };
                        locals.push(Local {
                            name,
                            path,
                            declared: true,
                            field: false,
                            assigned: false,
                            value_args: Vec::new(),
                            sealed: false,
                            keyed: false,
                            from_def: Some(di),
                            byte: lam.start_byte(),
                            until: 0,
                            scope: 0,
                            after: 0,
                            rare: None,
                        });
                    }
                }
                while let Some(ps) = pstack.pop() {
                    // (Rust `(a, b): (A, B)`: `bound_by_pattern` binds the parts)
                    if facts.lang == Some(crate::lang::Lang::Rust)
                        && ps.kind_str() == "parameter"
                        && ps.by_field("pattern").is_some_and(|p| {
                            matches!(
                                p.kind_str(),
                                "tuple_pattern"
                                    | "tuple_struct_pattern"
                                    | "struct_pattern"
                                    | "slice_pattern"
                            )
                        })
                    {
                        continue;
                    }
                    let found = locals_of(ps, src, true);
                    if found.is_empty() {
                        for c in kids(ps) {
                            // an untyped parameter written as a bare name
                            // (Python, JS, Ruby): it shadows outer names
                            let defaulted = c.prev_sibling().is_some_and(|p| p.kind_str() == "=");
                            if defaulted {
                                continue;
                            }
                            // JS `({ a, b: c }, [x = 1] = [])`: every name the
                            // pattern binds (ECMAScript BoundNames)
                            let ecma = matches!(
                                facts.lang,
                                Some(
                                    crate::lang::Lang::JavaScript
                                        | crate::lang::Lang::TypeScript
                                        | crate::lang::Lang::Tsx
                                )
                            );
                            if ecma
                                && matches!(
                                    c.kind_str(),
                                    "object_pattern"
                                        | "array_pattern"
                                        | "assignment_pattern"
                                        | "rest_pattern"
                                )
                            {
                                for name in ecma_pattern_names(c, src) {
                                    locals.push(Local {
                                        name,
                                        path: Vec::new(),
                                        declared: false,
                                        field: false,
                                        assigned: false,
                                        value_args: Vec::new(),
                                        sealed: false,
                                        keyed: false,
                                        from_def: Some(di),
                                        byte: c.start_byte(),
                                        until: 0,
                                        scope: 0,
                                        after: 0,
                                        rare: None,
                                    });
                                }
                                continue;
                            }
                            if matches!(c.kind_str(), "identifier" | "simple_identifier") {
                                let name = text(c, src);
                                // (JS `function run(a) { function a() {} }`:
                                // the body's function is the name, not the
                                // parameter: FunctionDeclarationInstantiation)
                                let replaced = ecma
                                    && facts.defs.iter().any(|d| {
                                        d.parent == Some(di)
                                            && d.kind.is_callable()
                                            && d.name == name
                                            && d.rare().scope_lines.is_none()
                                    });
                                if name != "self" && name != "cls" && !replaced {
                                    locals.push(Local {
                                        name,
                                        path: Vec::new(),
                                        declared: false,
                                        field: false,
                                        assigned: false,
                                        value_args: Vec::new(),
                                        sealed: false,
                                        keyed: false,
                                        from_def: Some(di),
                                        byte: c.start_byte(),
                                        until: 0,
                                        scope: 0,
                                        after: 0,
                                        rare: None,
                                    });
                                }
                            } else if matches!(
                                c.kind_str(),
                                "default_parameter"
                                    | "list_splat_pattern"
                                    | "dictionary_splat_pattern"
                                    | "assignment_pattern"
                                    | "rest_pattern"
                                    | "optional_parameter"
                                    | "splat_parameter"
                                    | "hash_splat_parameter"
                            ) && !(c.kind_str() == "optional_parameter"
                                && c.by_field("type").is_some())
                            {
                                let name = c
                                    .by_field("name")
                                    .or_else(|| c.by_field("left"))
                                    .or_else(|| {
                                        kids(c).into_iter().find(|x| x.kind_str() == "identifier")
                                    })
                                    .map(|x| text(x, src));
                                if let Some(name) = name {
                                    locals.push(Local {
                                        name,
                                        path: Vec::new(),
                                        declared: false,
                                        field: false,
                                        assigned: false,
                                        value_args: Vec::new(),
                                        sealed: false,
                                        keyed: false,
                                        from_def: Some(di),
                                        byte: c.start_byte(),
                                        until: 0,
                                        scope: 0,
                                        after: 0,
                                        rare: None,
                                    });
                                }
                            } else {
                                // (a default Kotlin and Swift write beside its
                                // parameter, `x: Int = tick()`, was passed over)
                                pstack.push(c);
                            }
                        }
                    }
                    for (name, mut path, declared, field) in found {
                        // what its own declaration writes (`Optional<User> u`,
                        // `Map<K, V> m`, `Call<Contact> call`)
                        let own = declared.then(|| param_node(ps, &name, src)).flatten();
                        // Kotlin `vararg rs: Repo`: an array of Repo (the
                        // specification's "Variable length parameters")
                        let vararg = facts.lang == Some(crate::lang::Lang::Kotlin)
                            && !path.is_empty()
                            && own.and_then(|c| c.prev_named_sibling()).is_some_and(|m| {
                                m.kind_str() == "parameter_modifiers"
                                    && text(m, src).contains("vararg")
                            });
                        let elem =
                            vararg.then(|| std::mem::replace(&mut path, vec!["Array".to_string()]));
                        // (Java: a primitive or an array of one, which the
                        // path leaves empty: `int i`, `long[] vs`)
                        let java_head = (facts.lang == Some(crate::lang::Lang::Java))
                            .then(|| param_node(ps, &name, src))
                            .flatten()
                            .and_then(|c| {
                                java_primitive_type(c, src).or_else(|| java_primitive_array(c, src))
                            });
                        locals.push(Local {
                            sealed: own.is_some_and(|c| written_sealed(c, src)),
                            keyed: own.is_some_and(|c| written_keyed(c, src)),
                            name,
                            path,
                            declared,
                            field,
                            assigned: false,
                            value_args: Vec::new(),
                            from_def: Some(di),
                            byte: ps.start_byte(),
                            until: 0,
                            scope: 0,
                            after: 0,
                            rare: LocalRare {
                                annotated: None,
                                cpp_type: None,
                                targs: own.map(|c| written_targs(c, src)).unwrap_or_default(),
                                tuple: own
                                    .and_then(|c| c.by_field("type"))
                                    .map(|t| tuple_parts(t, src).0)
                                    .unwrap_or_default(),
                                call_result: None,
                                given: None,
                                targ_elems: own
                                    .map(|c| written_targ_elems(c, src))
                                    .unwrap_or_default(),
                                key: own.and_then(|c| written_key(c, src)),
                                // A predefined C# parameter type has no resolvable
                                // value path; retain what the declaration writes.
                                written_head: (facts.lang == Some(crate::lang::Lang::CSharp))
                                    .then(|| own.and_then(|c| written_head(c, src)))
                                    .flatten()
                                    .or(java_head),
                                elem,
                            }
                            .boxed(),
                        });
                    }
                }
            }
            // a class's constructor parameters (C# primary constructors, Kotlin,
            // Scala `class A(val x: B)`): their types are the class's
            if def.kind.is_class_like() {
                let mut types = Vec::new();
                // (Java `record Pair(Repo left, …)`: its components)
                let record = n.kind_str() == "record_declaration";
                for c in kids(n) {
                    if matches!(
                        c.kind_str(),
                        "parameter_list" | "primary_constructor" | "class_parameters"
                    ) || (record && c.kind_str() == "formal_parameters")
                    {
                        param_types(c, src, &mut types);
                    }
                }
                for (p, ctx) in types {
                    push(&mut refs, n, RefKind::Type, p, ctx, Some(di));
                }
                // (C#'s primary constructor is a `parameter_list` on the class)
                let csharp = facts.lang == Some(crate::lang::Lang::CSharp);
                for c in kids(n) {
                    if matches!(c.kind_str(), "primary_constructor" | "class_parameters")
                        || (csharp && c.kind_str() == "parameter_list")
                        || (record && c.kind_str() == "formal_parameters")
                    {
                        let mut st = vec![c];
                        while let Some(x) = st.pop() {
                            let found = locals_of(x, src, true);
                            if found.is_empty() {
                                st.extend(kids(x));
                            }
                            for (name, path, declared, _) in found {
                                let own = declared.then(|| param_node(x, &name, src)).flatten();
                                locals.push(Local {
                                    sealed: own.is_some_and(|c| written_sealed(c, src)),
                                    keyed: own.is_some_and(|c| written_keyed(c, src)),
                                    name,
                                    path,
                                    declared,
                                    field: true,
                                    assigned: false,
                                    value_args: Vec::new(),
                                    from_def: Some(di),
                                    byte: x.start_byte(),
                                    until: 0,
                                    scope: 0,
                                    after: 0,
                                    rare: LocalRare {
                                        annotated: None,
                                        cpp_type: None,
                                        targs: own
                                            .map(|c| written_targs(c, src))
                                            .unwrap_or_default(),
                                        tuple: Vec::new(),
                                        call_result: None,
                                        given: None,
                                        elem: None,
                                        targ_elems: own
                                            .map(|c| written_targ_elems(c, src))
                                            .unwrap_or_default(),
                                        key: own.and_then(|c| written_key(c, src)),
                                        written_head: None,
                                    }
                                    .boxed(),
                                });
                            }
                        }
                    }
                }
            }
        } else if m.is_field(n) {
            let declared = n
                .by_field("type")
                .or_else(|| {
                    kids(n)
                        .into_iter()
                        .find(|c| c.kind_str() == "variable_declaration")
                        .and_then(|v| v.by_field("type"))
                })
                // (Swift `var fav: ColorOptions`: the annotation is a child
                // with no field name)
                .or_else(|| kids(n).into_iter().find(|c| c.kind_str() == "type_annotation"));
            if let Some(t) = declared {
                let mut types = Vec::new();
                types_in(t, src, "field", &mut types);
                for (p, ctx) in types {
                    push(&mut refs, n, RefKind::Type, p, ctx, None);
                }
            }
        }
        // a variable's declared type: `x: Foo = …`, `let x: Foo`, `Foo x = …`
        if matches!(
            n.kind_str(),
            "assignment"
                | "variable_declarator"
                | "let_declaration"
                | "local_variable_declaration"
                | "short_var_declaration"
                | "var_spec"
                // (Rust `const FLAGS: &[&dyn Flag] = …`, `static N: Foo = …`)
                | "const_item"
                | "static_item"
                // (Go `const RequestIDKey ctxKey = 0`)
                | "const_spec"
                // (Java `for (El e : xs)`, an interface's `Filter ALL = …`;
                // Scala `val c: Compress = …`)
                | "enhanced_for_statement"
                | "constant_declaration"
                | "val_definition"
                | "var_definition"
                | "val_declaration"
                | "var_declaration"
        ) {
            if let Some(t) = n.by_field("type") {
                let mut types = Vec::new();
                types_in(t, src, "variable_type", &mut types);
                for (p, ctx) in types {
                    push(&mut refs, n, RefKind::Type, p, ctx, None);
                }
            }
        }
        // Rust `struct Wrapper(pub Inner);`, `enum E { Loaded(Ignore) }`: the
        // types of a tuple struct's or variant's fields
        if n.kind_str() == "ordered_field_declaration_list" {
            let mut cursor = n.walk();
            let written: Vec<Node> = n.children_by_field_name("type", &mut cursor).collect();
            for t in written {
                let mut types = Vec::new();
                types_in(t, src, "field", &mut types);
                for (p, ctx) in types {
                    push(&mut refs, t, RefKind::Type, p, ctx, None);
                }
            }
        }
        // Python `type Items[T] = list[T] | Item`: the types its value names,
        // but its own type parameters
        if n.kind_str() == "type_alias_statement" {
            let own: Vec<String> = n
                .by_field("left")
                .and_then(|l| kids(l).into_iter().find(|c| c.kind_str() == "generic_type"))
                .and_then(|g| kids(g).into_iter().find(|c| c.kind_str() == "type_parameter"))
                .map(|tp| kids(tp).into_iter().map(|c| text(c, src)).collect())
                .unwrap_or_default();
            if let Some(t) = n.by_field("right") {
                let mut types = Vec::new();
                types_in(t, src, "alias", &mut types);
                for (p, ctx) in types {
                    if !(p.len() == 1 && own.contains(&p[0])) {
                        push(&mut refs, n, RefKind::Type, p, ctx, None);
                    }
                }
            }
        }
        // TypeScript: the types a type alias is written with, and those of an
        // interface's property, call, construct and index signatures
        if ecma
            && matches!(
                n.kind_str(),
                "type_alias_declaration"
                    | "property_signature"
                    | "call_signature"
                    | "construct_signature"
                    | "index_signature"
            )
        {
            let mut types = Vec::new();
            match n.kind_str() {
                "type_alias_declaration" => {
                    if let Some(t) = n.by_field("value") {
                        alias_types(t, src, &[], &mut types);
                    }
                }
                // (a parameter written without a type is a name, not a type)
                "call_signature" | "construct_signature" => signature_types(n, src, &mut types),
                _ => {
                    for f in ["type", "index_type"] {
                        if let Some(t) = n.by_field(f) {
                            types_in(t, src, "field", &mut types);
                        }
                    }
                }
            }
            for (p, ctx) in types {
                push(&mut refs, n, RefKind::Type, p, ctx, None);
            }
        }
        // the types a type parameter is bound by: `[T <: Txn[T]]`, `[T: Show]`,
        // `<T extends Foo>`, `<S: Sink>`
        if matches!(n.kind_str(), "type_parameters" | "type_parameter_list") {
            let mut types = Vec::new();
            for tp in kids(n) {
                if tp.kind_str().ends_with("bound") {
                    types_in(tp, src, "bound", &mut types);
                } else if !tp.kind_str().contains("identifier") {
                    for c in kids(tp).into_iter().skip(1) {
                        types_in(c, src, "bound", &mut types);
                    }
                }
            }
            for (p, ctx) in types {
                push(&mut refs, n, RefKind::Type, p, ctx, None);
            }
        }
        // Python `case shapes.Circle():` names the class, `case consts.LIMIT:`
        // reads the value (a dotted name is a value pattern, 8.6.4.3)
        if python && matches!(n.kind_str(), "class_pattern" | "case_pattern") {
            let dotted = kids(n).into_iter().find(|c| c.kind_str() == "dotted_name");
            if let Some(p) = dotted.and_then(|d| path_of(d, src)) {
                if n.kind_str() == "class_pattern" {
                    push(&mut refs, n, RefKind::Type, p, "pattern", None);
                } else if p.len() > 1 && kids(n).len() == 1 {
                    push(&mut refs, n, RefKind::Read, p, "read", None);
                }
            }
        }
        // Scala patterns that name a type: `case Succ(p)`, `case o: Obj[In]`
        if matches!(n.kind_str(), "case_class_pattern" | "typed_pattern") {
            if let Some(t) = n.by_field("type") {
                let mut types = Vec::new();
                types_in(t, src, "pattern", &mut types);
                for (p, ctx) in types {
                    push(&mut refs, n, RefKind::Type, p, ctx, None);
                }
            }
        }
        // a type named to test or to convert a value, or to catch one: `s is
        // Foo`, `s as Foo`, `(Foo) s`, `s instanceof Foo`, `s.(Foo)`, `catch
        // (e: Foo)`; and Kotlin's `val x: Foo`, whose type has no field name
        if matches!(
            n.kind_str(),
            "instanceof_expression"
                | "cast_expression"
                | "is_expression"
                | "is_pattern_expression"
                | "as_expression"
                | "check_expression"
                | "type_test"
                | "type_assertion_expression"
                | "type_assertion"
                | "satisfies_expression"
                | "type_cast_expression"
                | "catch_block"
                | "catch_declaration"
                | "catch_formal_parameter"
                | "catch_clause"
                | "type_case"
                | "declaration_pattern"
                | "type_pattern"
                | "typeof_expression"
                | "variable_declaration"
        ) {
            let kotlin = facts.lang == Some(crate::lang::Lang::Kotlin);
            let ks = kids(n);
            let written: Vec<Node> = if n.kind_str() == "variable_declaration" {
                // (C# gives a declaration's type a field: `Foo<T> x = …`)
                if kotlin {
                    ks.into_iter().skip(1).collect()
                } else {
                    n.by_field("type").into_iter().collect()
                }
            } else if n.kind_str() == "cast_expression"
                && facts.lang == Some(crate::lang::Lang::Java)
            {
                // (Java `(A & B) x`: each type of the intersection)
                let mut cursor = n.walk();
                n.children_by_field_name("type", &mut cursor).collect()
            } else if let Some(t) = n.by_field("type").or_else(|| n.by_field("right")) {
                vec![t]
            } else if n.kind_str() == "catch_clause" {
                Vec::new() // (JS: it names no type)
            } else {
                // (after the value tested: what is left that writes a type)
                let tested = usize::from(
                    !(n.kind_str().starts_with("catch")
                        || matches!(
                            n.kind_str(),
                            "type_test" | "typeof_expression" | "type_pattern"
                        )),
                );
                ks.into_iter()
                    .skip(tested)
                    .filter(|c| c.kind_str().contains("type") || c.kind_str().contains("pattern"))
                    .collect()
            };
            let mut types = Vec::new();
            for t in written {
                if !matches!(t.kind_str(), "declaration_pattern" | "type_pattern") {
                    types_in(t, src, "cast", &mut types);
                }
            }
            for (p, ctx) in types {
                push(&mut refs, n, RefKind::Type, p, ctx, None);
            }
        }
        // Swift `case is Repo:`: the type tested
        if facts.lang == Some(crate::lang::Lang::Swift)
            && n.kind_str() == "pattern"
            && n.child(0).is_some_and(|c| c.kind_str() == "is")
        {
            if let Some(t) = n.by_field("name") {
                let mut types = Vec::new();
                types_in(t, src, "cast", &mut types);
                for (p, ctx) in types {
                    push(&mut refs, n, RefKind::Type, p, ctx, None);
                }
            }
        }
        // what a type alias is written with (TypeScript's has its own rule
        // above), and what a `where` clause bounds a type parameter by
        if matches!(
            n.kind_str(),
            "typealias_declaration" | "type_alias" | "type_item" | "alias_declaration"
        ) {
            let named = n.by_field("type").map(|t| vec![t]).unwrap_or_else(|| {
                kids(n)
                    .into_iter()
                    .skip(1)
                    .filter(|c| {
                        !c.kind_str().contains("parameter") && !c.kind_str().contains("modifier")
                    })
                    .collect()
            });
            let mut types = Vec::new();
            for t in named {
                types_in(t, src, "alias", &mut types);
            }
            for (p, ctx) in types {
                push(&mut refs, n, RefKind::Type, p, ctx, None);
            }
        }
        // Positions `benchmarks/positions.py` listed as never read.
        // A closure's own signature: `func(next Handler) Handler { … }`,
        // `|a: Arg| -> Ret { … }`, `function (Foo $x): Bar { … }`
        if is_closure(n.kind_str()) && !by_node.contains_key(&n.id()) {
            let mut types = Vec::new();
            signature_types(n, src, &mut types);
            for (p, ctx) in types {
                push(&mut refs, n, RefKind::Type, p, ctx, None);
            }
        }
        {
            let mut types = Vec::new();
            match n.kind_str() {
                // Java `throws Err`, Swift `throws(ParserError)`
                "throws" | "throws_clause" => {
                    for t in kids(n) {
                        types_in(t, src, "throws", &mut types);
                    }
                }
                // Java `sealed interface Shape permits Circle`
                "permits" if crate::parse::current() == Some(crate::lang::Lang::Java) => {
                    for t in kids(n) {
                        types_in(t, src, "permits", &mut types);
                    }
                }
                // Java `El... many`
                "spread_parameter" => {
                    for t in kids(n).into_iter().filter(|c| c.kind_str() != "variable_declarator") {
                        types_in(t, src, "parameter_type", &mut types);
                    }
                }
                // Java `El.class`
                "class_literal" => {
                    if let Some(t) = kids(n).into_iter().next() {
                        types_in(t, src, "class_literal", &mut types);
                    }
                }
                // Swift `var handler: (any Handler)? { get }` in a protocol
                "protocol_property_declaration" => {
                    for t in kids(n).into_iter().filter(|c| c.kind_str() == "type_annotation") {
                        types_in(t, src, "field", &mut types);
                    }
                }
                // Rust `Mode::L(Limited { n }) => …`: the struct a pattern
                // takes apart
                "struct_pattern" => {
                    if let Some(t) = n.by_field("type") {
                        types_in(t, src, "pattern", &mut types);
                    }
                }
                // C# `new Err[2]`, Java `new El[] { … }`: the element type
                "array_creation_expression" => {
                    if let Some(t) = n.by_field("type") {
                        types_in(t, src, "constructor", &mut types);
                    }
                }
                // Swift `(any Handler).self`: a type named as a value
                "navigation_expression" => {
                    let named = n.by_field("element").filter(|t| t.kind_str().ends_with("_type"));
                    if let Some(t) = named {
                        types_in(t, src, "value", &mut types);
                    }
                }
                _ => {}
            }
            for (p, ctx) in types {
                push(&mut refs, n, RefKind::Type, p, ctx, None);
            }
        }
        if facts.lang == Some(crate::lang::Lang::Go) {
            let mut types = Vec::new();
            match n.kind_str() {
                // `type Key Opt`, `type Mid []func(Handler) Handler`: what a
                // defined type is defined as (a struct's fields and an
                // interface's methods are read where they are written)
                "type_spec" => {
                    let written = n
                        .by_field("type")
                        .filter(|t| !matches!(t.kind_str(), "struct_type" | "interface_type"));
                    if let Some(t) = written {
                        types_in(t, src, "alias", &mut types);
                    }
                }
                // `[]*Opt{…}`, `map[string]Handler{…}`: the types a literal
                // of a slice, an array or a map is made of
                "composite_literal" => {
                    let written = n.by_field("type").filter(|t| {
                        matches!(
                            t.kind_str(),
                            "slice_type" | "array_type" | "map_type" | "implicit_length_array_type"
                        )
                    });
                    if let Some(t) = written {
                        types_in(t, src, "constructor", &mut types);
                    }
                }
                // `make(map[string]Enc)`, `make(chan Handler, 1)`: a type
                // written as an argument
                "argument_list" => {
                    for a in kids(n) {
                        if a.kind_str().ends_with("_type") || a.kind_str() == "type_identifier" {
                            types_in(a, src, "type_argument", &mut types);
                        }
                    }
                }
                _ => {}
            }
            for (p, ctx) in types {
                push(&mut refs, n, RefKind::Type, p, ctx, None);
            }
        }
        if matches!(facts.lang, Some(crate::lang::Lang::C | crate::lang::Lang::Cpp)) {
            let mut types = Vec::new();
            match n.kind_str() {
                // `printbuffer p = { 0 };`, `item *q;`, `int f(item x);`: the
                // type a declaration is written with
                "declaration" => {
                    if let Some(t) = n.by_field("type").filter(|t| {
                        !(t.kind_str() == "enum_specifier" && t.by_field("body").is_some())
                    }) {
                        types_in(t, src, "variable_type", &mut types);
                    }
                }
                // a member function declared in its class: `static Pool*
                // Get(Slice& s);`, `virtual Handle* Lookup(…) = 0;`
                "field_declaration" => {
                    // A nested enum's enumerators are its definitions, not
                    // types written by the declaration that holds the enum.
                    if let Some(t) = n.by_field("type").filter(|t| {
                        !(t.kind_str() == "enum_specifier" && t.by_field("body").is_some())
                    }) {
                        types_in(t, src, "field", &mut types);
                    }
                }
                // `friend class Wrap<Pool, true>;`, `auto make() -> Pool`,
                // `setup<Slice>(p)`: a type named as a friend, as a trailing
                // result, as an explicit template argument of a call
                "friend_declaration" | "trailing_return_type" => {
                    for t in kids(n) {
                        types_in(t, src, "type", &mut types);
                    }
                }
                "template_function" | "template_method" => {
                    if let Some(a) = n.by_field("arguments") {
                        for t in kids(a) {
                            types_in(t, src, "generic_arg", &mut types);
                        }
                    }
                }
                // `typedef item *item_ptr;`: what the name stands for (a
                // struct written there with its body is a definition)
                "type_definition" => {
                    let written = n.by_field("type").filter(|t| t.by_field("body").is_none());
                    if let Some(t) = written {
                        types_in(t, src, "alias", &mut types);
                    }
                }
                _ => {}
            }
            for (p, ctx) in types {
                push(&mut refs, n, RefKind::Type, p, ctx, None);
            }
        }
        // (a C# `where_clause` is a LINQ query's: only Rust's bounds types)
        if matches!(n.kind_str(), "type_constraints" | "type_parameter_constraints_clause")
            || (n.kind_str() == "where_clause" && facts.lang == Some(crate::lang::Lang::Rust))
        {
            let mut types = Vec::new();
            types_in(n, src, "bound", &mut types);
            for (p, ctx) in types {
                push(&mut refs, n, RefKind::Type, p, ctx, None);
            }
        }
        // JS / TS / PHP `s instanceof Foo`
        if n.kind_str() == "binary_expression"
            && n.by_field("operator").is_some_and(|o| o.kind_str() == "instanceof")
        {
            if let Some(p) = n.by_field("right").and_then(|r| path_of(r, src)) {
                push(&mut refs, n, RefKind::Type, p, "cast", None);
            }
        }
        // `typeof Backbone.Model`: the value whose type is meant
        if n.kind_str() == "type_query" {
            if let Some(p) = kids(n).into_iter().next().and_then(|v| path_of(v, src)) {
                push(&mut refs, n, RefKind::Type, p, "type_query", None);
            }
        }
        // C# `from c in cs where … select …`: the range variables are names of
        // the query (up to an `into`, which starts a scope of its own), and
        // each clause a call of the source's query method (the standard's
        // 12.20.3; context `language_call`, kept only where it resolves)
        if facts.lang == Some(crate::lang::Lang::CSharp) && n.kind_str() == "query_expression" {
            let (scopes, calls) = csharp_query(n, src);
            for (lo, hi, params) in &scopes {
                for (name, ..) in params {
                    state.block(*lo, *hi, name.clone());
                }
            }
            closures.extend(scopes);
            for path in calls {
                let at = refs.len();
                push(&mut refs, n, RefKind::Call, path, "language_call", None);
                if let Some(r) = refs.get_mut(at) {
                    r.args = Some(1);
                }
            }
        }
        // Kotlin `get() = field + 1`, `set(v) { field = v }`: `field` is the
        // property's backing field and `v` its new value, both of the
        // property's type, names of the accessor only (the specification's
        // "Getters and setters")
        if facts.lang == Some(crate::lang::Lang::Kotlin)
            && matches!(n.kind_str(), "getter" | "setter")
        {
            if let Some(prop) = kotlin_accessor_property(n) {
                let ty = kids(prop)
                    .into_iter()
                    .find(|c| c.kind_str() == "variable_declaration")
                    .and_then(|v| {
                        kids(v)
                            .into_iter()
                            .find(|c| c.kind_str().contains("type"))
                            .and_then(|t| first_type(t, src))
                    })
                    .or_else(|| state_value_path(prop, src))
                    .unwrap_or_default();
                let mut params: Vec<Param> = vec![("field".to_string(), ty.clone(), true)];
                if let Some(p) =
                    kids(n).into_iter().find(|c| c.kind_str() == "parameter_with_optional_type")
                {
                    let own = kids(p)
                        .into_iter()
                        .find(|c| c.kind_str().contains("type"))
                        .and_then(|t| first_type(t, src));
                    if let Some(name) = kids(p)
                        .into_iter()
                        .find(|c| c.kind_str() == "simple_identifier")
                        .map(|c| text(c, src))
                    {
                        params.push((name, own.unwrap_or_else(|| ty.clone()), true));
                    }
                }
                for (name, ..) in &params {
                    state.block(n.start_byte(), n.end_byte(), name.clone());
                }
                closures.push((n.start_byte(), n.end_byte(), params));
            }
        }
        if !by_node.contains_key(&n.id()) {
            // the parameters of a closure, a block or a handler that is no
            // definition of its own: names of its body only
            let mut params = closure_params(n, src);
            // `xs.forEach { x -> … }`, `xs.map(x => …)`, `xs.each do |x|`:
            // the first parameter is an element of `xs` (`x.let { … }`: `x`
            // itself); a Kotlin lambda that names none has `it`
            // (Swift's has `$0`)
            let lambda = implicit_parameter(n);
            if lambda.is_some() || params.first().is_some_and(|(_, path, _)| path.is_empty()) {
                if let Some((at, of, each)) = iterated_on(&anc, n, src) {
                    let mut one = of.clone();
                    if each {
                        one.push(ITERATED.into());
                    }
                    let mut first = of.clone();
                    first.push(KEY.into());
                    let mut second = of;
                    second.push(VALUE.into());
                    // `{ (k, v) -> … }`, `([k, v]) => …`, `|(k, v)|`: an entry
                    // taken apart, its value second
                    let destructured = each && at == 0 && destructures_pair(n);
                    let two = params.len() == 2;
                    if let (Some(it), 0) = (lambda, at) {
                        params = vec![(it.to_string(), one, false)];
                    } else if destructured && two {
                        if params[0].1.is_empty() {
                            params[0].1 = first;
                        }
                        if params[1].1.is_empty() {
                            params[1].1 = second;
                        }
                    } else if lambda.is_none() && params.get(at).is_some_and(|p| p.1.is_empty()) {
                        params[at].1 = one;
                        // `m.forEach((k, v) -> …)`: a map's key and value (a
                        // list's element and index)
                        if each && at == 0 && two && params[1].1.is_empty() {
                            params[0].1 = first;
                            params[1].1 = second;
                        }
                        // `xs.fold(Acc()) { acc, x -> … }`: the accumulator
                        if at == 1 && params[0].1.is_empty() {
                            if let Some(init) = fold_init(&anc, n, src) {
                                params[0].1 = init;
                            }
                        }
                    }
                }
            }
            // C# `r => r.Find()` where a delegate type is written for it: the
            // declared `Func<Repo, int>`, or the parameter the lambda is an
            // argument for (the standard's 12.19.4)
            if facts.lang == Some(crate::lang::Lang::CSharp)
                && params.iter().any(|(_, path, _)| path.is_empty())
            {
                if let Some(types) = csharp_lambda_types(&anc, n, src) {
                    for (j, p) in params.iter_mut().enumerate() {
                        if let Some(t) = types.get(j).filter(|_| p.1.is_empty()) {
                            p.1 = t.clone();
                        }
                    }
                }
            }
            // Java `r -> r.find()` where a functional interface is the target:
            // a declared local's or field's type, the method's result for a
            // `return`, or the parameter of the call it is an argument of
            // (JLS 15.27.3)
            if facts.lang == Some(crate::lang::Lang::Java)
                && n.kind_str() == "lambda_expression"
                && params.iter().any(|(_, path, _)| path.is_empty())
            {
                if let Some(types) = java_lambda_types(&anc, n, src) {
                    for (j, p) in params.iter_mut().enumerate() {
                        if let Some(t) = types.get(j).filter(|t| p.1.is_empty() && !t.is_empty()) {
                            p.1 = t.clone();
                            // (a type, unless it is asked of a call's
                            // parameter, which a library's method leaves
                            // unnamed)
                            p.2 = t.last().is_none_or(|x| lambda_param_index(x).is_none());
                        }
                    }
                }
            }
            // JS / TS `((r) => r.find())(new Repo())`: a function called where
            // it is written has its untyped parameters typed by the arguments
            if ecma
                && matches!(n.kind_str(), "function_expression" | "arrow_function" | "function")
                && params.iter().any(|(_, path, _)| path.is_empty())
            {
                let mut up =
                    anc.iter().rev().skip_while(|a| a.kind_str() == "parenthesized_expression");
                let call = up.next().filter(|c| {
                    c.kind_str() == "call_expression"
                        && c.by_field("function").is_some_and(|f| {
                            f.start_byte() <= n.start_byte() && n.end_byte() <= f.end_byte()
                        })
                });
                let args: Vec<Node> = call
                    .and_then(|c| c.by_field("arguments"))
                    .map(kids)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|a| !is_comment(a))
                    .collect();
                for (j, p) in params.iter_mut().enumerate() {
                    if !p.1.is_empty() {
                        continue;
                    }
                    if let Some(t) = args
                        .get(j)
                        .and_then(|a| value_type(*a, src))
                        .filter(|t| t.first().is_some_and(|h| h != UNKNOWN))
                    {
                        p.1 = t;
                        p.2 = false;
                    }
                }
            }
            // TS `each((r) => r.find())` of `each(cb: (r: Repo) => void)`:
            // an untyped parameter of a function passed to a call is the
            // parameter of the function type the callee declares there
            // (contextual typing, the handbook's "Contextual Typing")
            if matches!(facts.lang, Some(crate::lang::Lang::TypeScript | crate::lang::Lang::Tsx))
                && matches!(n.kind_str(), "function_expression" | "arrow_function" | "function")
                && params.iter().any(|(_, path, _)| path.is_empty())
            {
                if let Some(types) = ts_callback_types(&anc, n, src) {
                    for (j, p) in params.iter_mut().enumerate() {
                        if let Some(t) = types.get(j).filter(|_| p.1.is_empty()) {
                            p.1 = t.clone();
                            p.2 = false;
                        }
                    }
                }
            }
            // Kotlin `each { r -> r.find() }`, `val f: (Repo) -> Int = { it.find()
            // }`, `{ (a, b) -> … }`: a lambda's parameters are those of the
            // function type it is given as (the declaration's, or the callee's
            // parameter's: `[λi.j]`); one taken apart is that type's
            // `componentN` (the specification's "Lambda literals")
            if facts.lang == Some(crate::lang::Lang::Kotlin) {
                let (lam, up) = if n.kind_str() == "lambda_parameters" {
                    (anc.last().copied(), &anc[..anc.len().saturating_sub(1)])
                } else {
                    // (a lambda that writes its parameters is read at them)
                    let lam = Some(n).filter(|n| {
                        n.kind_str() == "lambda_literal" && kotlin_lambda_shape(*n, src).is_empty()
                    });
                    (lam, &anc[..])
                };
                if let Some(lam) = lam.filter(|l| l.kind_str() == "lambda_literal") {
                    let shape = kotlin_lambda_shape(lam, src);
                    let mut whole: Vec<Option<Vec<String>>> = vec![None; shape.len().max(1)];
                    if let Some((at, of, each)) = iterated_on(up, lam, src) {
                        if let Some(w) = whole.get_mut(at) {
                            let mut one = of;
                            if each {
                                one.push(ITERATED.into());
                            }
                            *w = Some(one);
                        }
                    }
                    let mut declared = vec![false; whole.len()];
                    if let Some((types, from_type)) = kotlin_lambda_types(up, src, whole.len()) {
                        for (j, t) in types.into_iter().enumerate() {
                            if whole[j].is_none() && !t.is_empty() {
                                whole[j] = Some(t);
                                declared[j] = from_type;
                            }
                        }
                    }
                    if shape.is_empty() && params.is_empty() && implicit_parameter(lam).is_some() {
                        if let Some(Some(t)) = whole.first() {
                            params = vec![("it".to_string(), t.clone(), declared[0])];
                        }
                    }
                    for (j, (names, multi)) in shape.iter().enumerate() {
                        let Some(w) = whole.get(j).cloned().flatten() else { continue };
                        for (q, name) in names.iter().enumerate() {
                            if *multi && name != "_" {
                                let mut c = w.clone();
                                c.push(format!("component{}", q + 1));
                                let at = refs.len();
                                push(&mut refs, lam, RefKind::Call, c, "operator", None);
                                if let Some(r) = refs.get_mut(at) {
                                    r.args = Some(0);
                                }
                            }
                            let Some(p) =
                                params.iter_mut().find(|p| p.0 == *name && p.1.is_empty())
                            else {
                                continue;
                            };
                            if *multi {
                                p.1 = w.clone();
                                p.1.push(format!("[#{q}]"));
                            } else {
                                p.1 = w.clone();
                                p.2 = declared[j];
                            }
                        }
                    }
                }
            }
            // Swift `{ [repo = Other()] in … }`: a capture with a value is a
            // name of the closure, of its value's type
            if facts.lang == Some(crate::lang::Lang::Swift) && n.kind_str() == "lambda_literal" {
                let items = n.by_field("captures").into_iter().flat_map(kids);
                for item in items.filter(|c| c.kind_str() == "capture_list_item") {
                    if let (Some(name), Some(value)) =
                        (item.by_field("name"), item.by_field("value"))
                    {
                        let ty = value_type(value, src).unwrap_or_default();
                        params.push((text(name, src), ty, false));
                    }
                }
            }
            // C++ `[r = Other()]`: an init-capture is a name of the closure,
            // typed by its initializer, and hides an outer name of its own.
            if facts.lang == Some(crate::lang::Lang::Cpp) && n.kind_str() == "lambda_expression" {
                let items = n.by_field("captures").into_iter().flat_map(kids);
                for item in items.filter(|c| c.kind_str() == "lambda_capture_initializer") {
                    if let (Some(name), Some(value)) =
                        (item.by_field("left"), item.by_field("right"))
                    {
                        let ty = value_type(value, src).unwrap_or_default();
                        params.push((text(name, src), ty, false));
                    }
                }
            }
            // (C#: a single `_` is a parameter; two or more are discards)
            let sole_discard = facts.lang == Some(crate::lang::Lang::CSharp) && params.len() == 1;
            params.retain(|(name, ..)| name != "_" || sole_discard);
            if !params.is_empty() {
                // a parameter list stands for the block around it
                let body = if n.kind_str().ends_with("_parameters")
                    || n.kind_str() == "exception_variable"
                {
                    anc.last().copied().unwrap_or(n)
                } else {
                    n
                };
                // JS: a function passed to a call, with its parameters in order
                if matches!(n.kind_str(), "function_expression" | "arrow_function" | "function")
                    && anc.last().is_some_and(|a| a.kind_str() == "arguments")
                {
                    let call = anc.len().checked_sub(2).and_then(|i| anc.get(i));
                    if let Some(callee) = call
                        .filter(|c| c.kind_str() == "call_expression")
                        .and_then(|c| c.by_field("function"))
                        .and_then(|c| path_of(c, src))
                    {
                        let names = params.iter().map(|(name, ..)| name.clone()).collect();
                        facts.callbacks.push((body.start_byte(), callee, names));
                    }
                }
                // (a Python lambda's defaults are read before its parameters
                // are names: its scope starts at its body)
                let start = if body.kind_str() == "lambda"
                    && crate::parse::current() == Some(crate::lang::Lang::Python)
                {
                    body.by_field("body").unwrap_or(body).start_byte()
                } else {
                    body.start_byte()
                };
                closures.push((start, body.end_byte(), params));
            }
            // `for (x in xs)`, `for x in xs`, `for _, x := range xs`
            for (name, of) in loop_variable(n, src, &anc) {
                locals.push(Local {
                    name,
                    path: of,
                    declared: false,
                    field: false,
                    assigned: false,
                    value_args: Vec::new(),
                    sealed: false,
                    keyed: false,
                    from_def: None,
                    byte: n.start_byte(),
                    until: 0,
                    scope: 0,
                    after: 0,
                    rare: None,
                });
            }
        }
        if !by_node.contains_key(&n.id()) {
            // an untyped `x = …` declares a local only where assigning declares
            // (Python, Ruby); elsewhere it writes a variable declared before
            let plain_assignment = matches!(n.kind_str(), "assignment" | "assignment_expression")
                && !m.assignment_declares();
            // `let (a, b) = f()`: each name is a part of what `f` returns
            let parts = destructured(n, src);
            if let Some((names, value)) = &parts {
                let of = value_type(*value, src);
                let literal: Option<Vec<_>> = (value.kind_str() == "tuple_expression").then(|| {
                    kids(*value)
                        .into_iter()
                        .map(|part| {
                            // C# wraps each tuple element in `argument`.
                            let part = (part.kind_str() == "argument")
                                .then(|| kids(part).into_iter().last())
                                .flatten()
                                .unwrap_or(part);
                            path_of(part, src)
                        })
                        .collect::<Vec<_>>()
                });
                let declared_parts = (n.kind_str() == "assignment_expression"
                    && crate::parse::current() == Some(crate::lang::Lang::CSharp))
                .then(|| {
                    n.by_field("left")
                        .map(kids)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|p| {
                            let p = (p.kind_str() == "argument")
                                .then(|| kids(p).into_iter().last())
                                .flatten()
                                .unwrap_or(p);
                            // a written type is the local's, whatever the value
                            // is (`(Base a, int n) = (d, 1)`); `var` writes none
                            p.by_field("type")
                                .filter(|t| t.kind_str() != "implicit_type")
                                .map(|t| first_type(t, src).unwrap_or_default())
                        })
                        .collect::<Vec<_>>()
                })
                .filter(|ps| ps.len() == names.len());
                // (C# `(Count, var b) = p`: a bare name is assigned, only a
                // declaration makes a local, Roslyn's `BindDeconstructionVariables`)
                let assigns: Vec<bool> = if n.kind_str() == "assignment_expression"
                    && crate::parse::current() == Some(crate::lang::Lang::CSharp)
                {
                    n.by_field("left")
                        .map(kids)
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|c| !is_comment(c))
                        .map(|p| {
                            let p = (p.kind_str() == "argument")
                                .then(|| kids(p).into_iter().last())
                                .flatten()
                                .unwrap_or(p);
                            p.kind_str() != "declaration_expression"
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                if of.is_some() || literal.is_some() {
                    for (i, name) in names
                        .iter()
                        .enumerate()
                        .filter(|(i, n)| *n != "_" && !assigns.get(*i).copied().unwrap_or(false))
                    {
                        let mut path = if let Some(part) = declared_parts
                            .as_ref()
                            .and_then(|parts| parts.get(i))
                            .cloned()
                            .flatten()
                        {
                            // `(Item a, Thing b) = p` writes each local's type.
                            part
                        } else if let Some(part) =
                            literal.as_ref().and_then(|parts| parts.get(i)).cloned().flatten()
                        {
                            // A tuple literal's element is the value itself,
                            // more direct than a part of the tuple's type.
                            part
                        } else if let Some(of) = &of {
                            let mut path = of.clone();
                            path.push(tuple_part(i));
                            path
                        } else {
                            Vec::new()
                        };
                        locals.push(Local {
                            name: name.clone(),
                            path: std::mem::take(&mut path),
                            declared: false,
                            field: false,
                            assigned: plain_assignment,
                            value_args: Vec::new(),
                            sealed: false,
                            keyed: false,
                            from_def: None,
                            byte: n.start_byte(),
                            until: 0,
                            scope: 0,
                            after: 0,
                            rare: None,
                        });
                    }
                }
            }
            // `for (Pet pet : pets)`, `o is Pet p`, `if let Some(p) = e`
            for (name, path, declared, range) in bound_by_pattern(n, src, &anc) {
                locals.push(Local {
                    name,
                    path,
                    declared,
                    field: false,
                    assigned: false,
                    value_args: Vec::new(),
                    sealed: false,
                    keyed: false,
                    from_def: None,
                    byte: range.map_or(n.start_byte(), |(lo, _)| lo),
                    until: range.map_or(0, |(_, hi)| hi),
                    scope: 0,
                    after: range.map_or(0, |(lo, _)| lo),
                    rare: None,
                });
            }
            let taken_apart = parts.is_some();
            // (a Rust `let` is in force once it has ended: its own value
            // still sees the declaration before it, `let r = r.clone();`)
            let declared_at =
                if n.kind_str() == "let_declaration" { n.end_byte() } else { n.start_byte() };
            // (Lua: a `for`'s variables are names of its body; its
            // expression list is read before they exist, §3.3.5)
            let declared_at = match n.by_field("body") {
                Some(body)
                    if n.kind_str() == "for_statement"
                        && facts.lang == Some(crate::lang::Lang::Lua) =>
                {
                    body.start_byte()
                }
                _ => declared_at,
            };
            for (name, mut path, declared, field) in
                locals_of(n, src, false).into_iter().filter(|_| !taken_apart)
            {
                // Ruby `s = stubs`: a bare name on the right is a call (or
                // another local), and the local is what that gives
                if path.is_empty() && facts.lang == Some(crate::lang::Lang::Ruby) {
                    if let Some(r) = n.by_field("right").filter(|r| r.kind_str() == "identifier") {
                        path = vec![text(r, src)];
                    }
                }
                if plain_assignment && path.is_empty() {
                    continue;
                }
                let call = (!declared && !path.is_empty()).then(|| declared_call(n)).flatten();
                let given = call.and_then(|c| given_type(c, src));
                let value_args = call
                    .map(|c| arg_facts(c, src))
                    .filter(|a| !a.is_empty() && a.len() <= 4)
                    .unwrap_or_default();
                // `val y = xs[0]`: an element of `xs`
                if path.is_empty() && !declared {
                    if let Some(of) = indexed(n, src) {
                        path = of;
                    }
                }
                // Java `var xs = new ArrayList<Repo>();`: the type the
                // creation writes, its arguments included (JLS 14.4.1)
                let mut declared = declared;
                let mut written = n;
                if let Some(made) = java_var_creation(n, src) {
                    if let Some(p) = made.by_field("type").and_then(|t| first_type(t, src)) {
                        path = p;
                        declared = true;
                        written = made;
                    }
                }
                let rare = LocalRare {
                    annotated: (facts.lang == Some(crate::lang::Lang::Python)
                        && !declared
                        && !field
                        && n.kind_str() == "assignment")
                        .then(|| n.by_field("type").and_then(|t| first_type(t, src)))
                        .flatten(),
                    cpp_type: if matches!(
                        facts.lang,
                        Some(crate::lang::Lang::C | crate::lang::Lang::Cpp)
                    ) {
                        // (`short t = 3;` declares from its `init_declarator`)
                        let decl = if n.by_field("type").is_some() {
                            n
                        } else {
                            anc.last().copied().unwrap_or(n)
                        };
                        cpp_declared_type(decl, &name, src)
                    } else {
                        None
                    },
                    tuple: if declared {
                        Vec::new()
                    } else if facts.lang == Some(crate::lang::Lang::CSharp) {
                        csharp_deconstruction_value_parts(n, src).unwrap_or_default()
                    } else {
                        rust_tuple_value_parts(n, src)
                    },
                    call_result: (!declared)
                        .then(|| n.by_field("value"))
                        .flatten()
                        .filter(|v| v.kind_str() == "closure_expression")
                        .and_then(|v| v.by_field("body"))
                        .and_then(|v| returned_path(v, src)),
                    elem: if declared {
                        written_elem(written, src)
                    } else {
                        rust_array_value_elem(n, src).or_else(|| kotlin_collection_elem(n, src))
                    },
                    targs: Some(written_targs(written, src))
                        .filter(|t| declared && !t.is_empty())
                        .unwrap_or_else(|| csharp_cast_targs(n, src)),
                    targ_elems: if declared {
                        written_targ_elems(written, src)
                    } else {
                        Vec::new()
                    },
                    key: if declared { written_key(written, src) } else { None },
                    // (C / C++: `std` of `std::x`; Java: a primitive, which
                    // the path of a written type leaves empty, `boolean b`)
                    written_head: if declared
                        && matches!(facts.lang, Some(crate::lang::Lang::C | crate::lang::Lang::Cpp))
                    {
                        written_head(n, src)
                    } else if facts.lang == Some(crate::lang::Lang::Java) {
                        java_primitive_type(n, src).or_else(|| java_primitive_array(n, src))
                    } else {
                        None
                    },
                    given,
                }
                .boxed();
                locals.push(Local {
                    name,
                    path,
                    declared,
                    field,
                    assigned: plain_assignment,
                    value_args,
                    sealed: declared && written_sealed(written, src),
                    keyed: declared && written_keyed(written, src),
                    from_def: None,
                    byte: declared_at,
                    until: 0,
                    scope: 0,
                    after: 0,
                    rare,
                });
            }
        }
        // C# `p is { Name: "…", Home.City: "…" }`: the names before the
        // colons are members of the pattern input. A typed recursive pattern
        // supplies that type directly; otherwise it is the `is` input (or the
        // value of a switch statement).
        if facts.lang == Some(crate::lang::Lang::CSharp)
            && n.kind_str() == "property_pattern_clause"
        {
            let pattern = anc.last().filter(|p| p.kind_str() == "recursive_pattern");
            let receiver = pattern
                .and_then(|p| p.by_field("type"))
                .and_then(|t| first_type(t, src))
                .or_else(|| {
                    anc.iter()
                        .find(|a| a.kind_str() == "is_pattern_expression")
                        .and_then(|a| a.by_field("expression"))
                        .and_then(|v| path_of(v, src))
                })
                .or_else(|| {
                    anc.iter()
                        .find(|a| matches!(a.kind_str(), "switch_statement" | "switch_expression"))
                        .and_then(|a| a.by_field("value").or_else(|| kids(*a).into_iter().next()))
                        .and_then(|v| path_of(v, src))
                })
                .filter(|p| !p.iter().any(|s| s == UNKNOWN));
            if let Some(receiver) = receiver {
                for sub in kids(n).into_iter().filter(|c| c.kind_str() == "subpattern") {
                    if let Some(path) =
                        kids(sub).into_iter().next().and_then(|member| path_of(member, src))
                    {
                        // Each dotted step reads its own member: resolving
                        // `p.Home.City` must not leave `Person.Home` implicit.
                        let mut full = receiver.clone();
                        for member in path {
                            full.push(member);
                            push(
                                &mut refs,
                                sub,
                                RefKind::Attr,
                                full.clone(),
                                "property_read",
                                None,
                            );
                        }
                    }
                }
            }
        }
        // type arguments anywhere: `Deserialize<Person>()`, `IRequest<Envelope>`,
        // `List<Foo>` in a body (signatures repeat them; edges are unique)
        if matches!(n.kind_str(), "type_arguments" | "type_argument_list") {
            // C# looks up every name of a base list outside the type being
            // declared, including the arguments of a constructed base.
            let context = if facts.lang == Some(crate::lang::Lang::CSharp)
                && anc.iter().any(|a| a.kind_str() == "base_list")
            {
                "base_type_arg"
            } else {
                "generic_arg"
            };
            let mut types = Vec::new();
            for c in kids(n) {
                types_in(c, src, context, &mut types);
            }
            for (p, ctx) in types {
                push(&mut refs, n, RefKind::Type, p, ctx, None);
            }
        }
        // Kotlin operator conventions (kotlin.core/operators.md): `a + b` is
        // `a.plus(b)`, `a[i]` is `a.get(i)`, `a upTo b` is `a.upTo(b)` (an
        // `infix fun`); context `operator`, resolved only through a's type
        // (C++ `a + b`: `a.operator+(b)` when a's class declares it,
        // [over.match.oper])
        if facts.lang == Some(crate::lang::Lang::Cpp) && n.kind_str() == "binary_expression" {
            let op = n.by_field("operator").map(|o| text(o, src));
            let left = n.by_field("left");
            let right = n.by_field("right");
            let lhs = left.and_then(|l| path_of(l, src));
            let rhs = right.and_then(|r| path_of(r, src));
            // (an operand that is `this`, a null pointer or a name declared as
            // a pointer or array makes the operator the built-in one: `next
            // != this`, `p == nullptr`, `child != current_`)
            let mut builtin = false;
            for (side, path) in [(left, &lhs), (right, &rhs)] {
                let Some(side) = side else { continue };
                if matches!(side.kind_str(), "this" | "null" | "nullptr")
                    || (side.kind_str() == "pointer_expression"
                        && side.by_field("operator").is_some_and(|o| text(o, src) == "&"))
                    // (the bytes, not a copy: the left side of `a + b + …`
                    // is the rest of the chain)
                    || matches!(&src[side.byte_range()], b"this" | b"nullptr" | b"NULL")
                    || path.as_ref().is_some_and(|p| {
                        cpp_operand_is_pointer(p, function, root, src, &mut cpp_pointers)
                    })
                {
                    builtin = true;
                }
            }
            let (lhs, rhs) = if builtin { (None, None) } else { (lhs, rhs) };
            let hint = |value: Option<Node>| {
                value
                    .map(|v| crate::facts::ArgFact {
                        label: None,
                        kind: arg_kind(v, src),
                        passing: None,
                    })
                    .into_iter()
                    .collect::<Vec<_>>()
            };
            if let Some(op) = op.filter(|op| {
                matches!(
                    op.as_str(),
                    "+" | "-"
                        | "*"
                        | "/"
                        | "%"
                        | "|"
                        | "&"
                        | "^"
                        | "<<"
                        | ">>"
                        | "=="
                        | "!="
                        | "<"
                        | ">"
                        | "<="
                        | ">="
                )
            }) {
                // C++20 first tries the operator as written. Only then does
                // `!=` rewrite to `==`, and a relational operator to `<=>`.
                let names = match op.as_str() {
                    "!=" => "operator!=|operator==".to_string(),
                    "<" | ">" | "<=" | ">=" => format!("operator{op}|operator<=>"),
                    _ => format!("operator{op}"),
                };
                if let Some(mut path) = lhs.filter(|p| !p.iter().any(|s| s == UNKNOWN)) {
                    path.push(names);
                    let at = refs.len();
                    push(&mut refs, n, RefKind::Call, path, "operator", None);
                    if let Some(r) = refs.get_mut(at) {
                        r.hints = hint(right);
                    }
                }
                // Equality also has a reversed candidate: `5 == a` can call
                // `a.operator==(5)`, and `m == f` can call `f.operator==(m)`.
                // The resolver emits it only when no ordinary candidate wins.
                if matches!(op.as_str(), "==" | "!=") {
                    if let Some(mut path) = rhs.filter(|p| !p.iter().any(|s| s == UNKNOWN)) {
                        path.push("operator==".to_string());
                        let at = refs.len();
                        push(&mut refs, n, RefKind::Call, path, "operator_reversed", None);
                        if let Some(r) = refs.get_mut(at) {
                            r.hints = hint(left);
                        }
                    }
                }
            }
        }
        // (C++ `-a`, `*h`, `++c`, `a = b`, `a += b`, `g[i]`: the operator
        // function of the operand's class, else a free one; a postfix `++`
        // takes the `int` dummy argument)
        if facts.lang == Some(crate::lang::Lang::Cpp) {
            if let Some((operand, name, other, postfix)) = cpp_operator_use(n, src) {
                // (an address, `this` or a null pointer given to it makes the
                // operand a pointer: `reporter.status = &s`)
                let pointer_given = other.is_some_and(|v| {
                    matches!(v.kind_str(), "this" | "null" | "nullptr")
                        || matches!(text(v, src).as_str(), "this" | "nullptr" | "NULL")
                        || (v.kind_str() == "pointer_expression"
                            && v.by_field("operator").is_some_and(|o| text(o, src) == "&"))
                });
                if let Some(mut path) = path_of(operand, src)
                    .filter(|_| !pointer_given)
                    .filter(|p| !p.iter().any(|s| s == UNKNOWN))
                    .filter(|p| !cpp_operand_is_pointer(p, function, root, src, &mut cpp_pointers))
                {
                    path.push(name);
                    let kind = match other {
                        Some(v) => Some(arg_kind(v, src)),
                        None if postfix => Some(crate::facts::Arg::Int),
                        None => None,
                    };
                    let at = refs.len();
                    push(&mut refs, n, RefKind::Call, path, "operator", None);
                    if let Some(r) = refs.get_mut(at) {
                        r.hints = kind
                            .map(|kind| crate::facts::ArgFact { label: None, kind, passing: None })
                            .into_iter()
                            .collect();
                        r.args = u8::try_from(r.hints.len()).ok();
                    }
                }
            }
        }
        // Swift: an operator is a static method of its operand's type named
        // by it (`static func + (a: Money, b: Money)`, `static prefix func
        // +++`; "Advanced Operators"); context `operator`, kept only where it
        // resolves to one
        if facts.lang == Some(crate::lang::Lang::Swift) {
            let op = match n.kind_str() {
                "infix_expression"
                | "additive_expression"
                | "multiplicative_expression"
                | "equality_expression"
                | "comparison_expression" => {
                    n.by_field("op").zip(n.by_field("lhs")).map(|(o, l)| (text(o, src), l, 2))
                }
                "prefix_expression" => n
                    .by_field("operation")
                    .filter(|o| matches!(o.kind_str(), "custom_operator" | "-" | "!" | "~"))
                    .zip(n.by_field("target"))
                    .map(|(o, t)| (text(o, src), t, 1)),
                _ => None,
            };
            if let Some((op, operand, args)) = op {
                if let Some(mut path) =
                    path_of(operand, src).filter(|p| !p.iter().any(|s| s == UNKNOWN))
                {
                    path.push(op);
                    let at = refs.len();
                    push(&mut refs, n, RefKind::Call, path, "operator", None);
                    if let Some(r) = refs.get_mut(at) {
                        r.args = Some(args);
                    }
                }
            }
        }
        // Rust: an operator is the method of its trait (the Reference's
        // 'Operator expressions', `std::ops` / `std::cmp`): `a + b` is
        // `a.add(b)`, `a += b` `a.add_assign(b)`, `-a` `a.neg()`, `!a`
        // `a.not()`, `*a` `a.deref()`, `a[i]` `a.index(i)`, `a == b`
        // `a.eq(&b)`, `a < b` `a.partial_cmp(&b)`; context `operator`, kept
        // only where it resolves to a method of the operand's type
        if facts.lang == Some(crate::lang::Lang::Rust) {
            if let Some((operand, method)) = rust_operator(n, src) {
                if let Some(mut path) =
                    path_of(operand, src).filter(|p| !p.iter().any(|s| s == UNKNOWN))
                {
                    path.push(method.to_string());
                    let at = refs.len();
                    push(&mut refs, n, RefKind::Call, path, "operator", None);
                    if let Some(r) = refs.get_mut(at) {
                        r.args = Some(u8::from(!matches!(n.kind_str(), "unary_expression")));
                    }
                }
            }
            if let Some(path) = rust_try_from(n, src, &anc) {
                let at = refs.len();
                push(&mut refs, n, RefKind::Call, path, "operator", None);
                if let Some(r) = refs.get_mut(at) {
                    r.args = Some(1);
                }
            }
        }
        // Python: the special methods the language calls by name (the
        // Reference's 3.3.6 to 3.3.8, 3.4): `a + b` is `a.__add__(b)`, else
        // `b.__radd__(a)`; `a += b` `__iadd__`, else `__add__`; `x in a`
        // `__contains__`, else `__iter__`, else `__getitem__`; `a[i]`
        // `__getitem__` (`__setitem__` assigned, `__delitem__` deleted); `for
        // x in a` `__iter__` (`__aiter__`), `await a` `__await__`; context
        // `operator`, kept only where it resolves to a method of the
        // operand's type (`|` separates the names tried in turn)
        if python {
            for (path, method, reflected) in python_protocol_uses(n, src, anc.last().copied()) {
                let mut path = path;
                path.push(method);
                let at = refs.len();
                let context = if reflected { "operator_reflected" } else { "operator" };
                push(&mut refs, n, RefKind::Call, path, context, None);
                if let Some(r) = refs.get_mut(at) {
                    r.args = Some(1);
                }
            }
        }
        // (C# `a + b`, `-a`, `a++`, `a += b`: the user-defined operator of the
        // operand's type, the standard's 12.4.3 to 12.4.5; kept only where it
        // resolves to one)
        // (each operand's type is asked, with the operands as the arguments
        // that pick the overload; in a `checked` context the checked operator
        // first; `a && b` is `operator false` and `operator &`, a condition
        // `operator true`, a cast or a declaration a conversion operator)
        if facts.lang == Some(crate::lang::Lang::CSharp) {
            for (operands, name, args) in
                csharp_operator_uses(n, src, checks.last().copied().unwrap_or(false))
            {
                let count = u8::try_from(args.len()).ok();
                let hints: Vec<crate::facts::ArgFact> = args
                    .iter()
                    .map(|a| crate::facts::ArgFact {
                        label: None,
                        kind: arg_kind(*a, src),
                        passing: None,
                    })
                    .collect();
                let mut seen: Vec<Vec<String>> = Vec::new();
                for operand in operands {
                    let Some(mut path) = operand.filter(|p| !p.iter().any(|s| s == UNKNOWN)) else {
                        continue;
                    };
                    path.push(name.clone());
                    if seen.contains(&path) {
                        continue;
                    }
                    seen.push(path.clone());
                    let at = refs.len();
                    push(&mut refs, n, RefKind::Call, path, "operator", None);
                    if let Some(r) = refs.get_mut(at) {
                        r.args = count;
                        r.hints = hints.clone();
                    }
                }
            }
        }
        // (C# `g[1]`, `base[i]`, `s?[0]`, `new Bag { ["x"] = 1 }`: the indexer of
        // the receiver's type, picked by the arguments, the standard's
        // 12.8.12.4; kept only where it resolves to one)
        if facts.lang == Some(crate::lang::Lang::CSharp) {
            if let Some((mut path, list, uses)) = csharp_indexer(n, anc.last().copied(), src) {
                let first = kids(list).into_iter().find(|c| !is_comment(c));
                let value = first.and_then(|a| kids(a).into_iter().next().or(Some(a)));
                let from_end = value.is_some_and(|v| {
                    v.kind_str() == "prefix_unary_expression"
                        && text(v, src).trim_start().starts_with('^')
                });
                let range = value.is_some_and(|v| v.kind_str() == "range_expression");
                if from_end {
                    // `b[^1]`: the translation reads Count and uses the int
                    // indexer with Count - 1 (C# implicit index support).
                    let mut count = path.clone();
                    count.push("Count".into());
                    push(&mut refs, n, RefKind::Read, count, "read", None);
                }
                if range {
                    // `b[1..]`: the pattern-based translation calls
                    // Slice(start, length), rather than the indexer.
                    path.push("Slice".into());
                    let at = refs.len();
                    push(&mut refs, n, RefKind::Call, path, "language_call", None);
                    if let Some(r) = refs.get_mut(at) {
                        r.args = Some(2);
                        r.hints = (0..2)
                            .map(|_| crate::facts::ArgFact {
                                label: None,
                                kind: crate::facts::Arg::Int,
                                passing: None,
                            })
                            .collect();
                    }
                } else {
                    path.push(INDEXER.into());
                    let args =
                        u8::try_from(kids(list).iter().filter(|c| !is_comment(c)).count()).ok();
                    for context in uses {
                        let at = refs.len();
                        push(&mut refs, n, RefKind::Call, path.clone(), context, None);
                        if let Some(r) = refs.get_mut(at) {
                            r.args = args;
                            r.hints = arg_facts_of(Some(list), 0, src);
                            if from_end {
                                if let Some(first) = r.hints.first_mut() {
                                    first.kind = crate::facts::Arg::Int;
                                }
                            }
                        }
                    }
                }
            }
        }
        // (C# `x is _`: `_` is bound as a type first, Roslyn's `BindIsOperator`;
        // it names one only where the project declares a type `_`)
        if facts.lang == Some(crate::lang::Lang::CSharp)
            && n.kind_str() == "is_pattern_expression"
            && n.by_field("pattern").is_some_and(|p| p.kind_str() == "discard")
        {
            push(&mut refs, n, RefKind::Type, vec!["_".into()], "cast", None);
        }
        // (C# `var (a, b) = p`, `(a, b) = p`, `foreach (var (a, b) in xs)`,
        // `p is (var a, var b)`: the `Deconstruct` of the value's type with as
        // many out parameters as names, the standard's 12.7 and 11.2.5;
        // context `language_call`, kept only where it resolves to one)
        if facts.lang == Some(crate::lang::Lang::CSharp) {
            for (mut path, count) in csharp_deconstructions(n, src) {
                path.push("Deconstruct".into());
                let at = refs.len();
                push(&mut refs, n, RefKind::Call, path, "language_call", None);
                if let Some(r) = refs.get_mut(at) {
                    r.args = u8::try_from(count).ok();
                }
            }
            // Each typed element converts the corresponding out value to its
            // written type; a user-defined conversion may belong to either
            // the source element's type or the target type.
            for (source, target) in csharp_deconstruction_conversions(n, src) {
                let name = format!("operator {}", target.join("."));
                let hint = crate::facts::ArgFact {
                    label: None,
                    kind: crate::facts::Arg::Path(source.clone()),
                    passing: None,
                };
                for mut path in [source, target] {
                    path.push(name.clone());
                    let at = refs.len();
                    push(&mut refs, n, RefKind::Call, path, "operator", None);
                    if let Some(r) = refs.get_mut(at) {
                        r.args = Some(1);
                        r.hints = vec![hint.clone()];
                    }
                }
            }
        }
        // (C# `new Bag { 1, { 2, 3 } }`: each element is a call of the `Add`
        // of the type created, the standard's 12.8.17.4; context `language_call`,
        // kept only where it resolves to one)
        if facts.lang == Some(crate::lang::Lang::CSharp) && n.kind_str() == "initializer_expression"
        {
            let made = n
                .parent()
                .filter(|m| m.kind_str() == "object_creation_expression")
                .and_then(|m| m.by_field("type"))
                .and_then(|t| path_of(t, src))
                .filter(|p| !p.iter().any(|s| s == UNKNOWN));
            if let Some(ty) = made {
                for e in kids(n).into_iter().filter(|c| !is_comment(c)) {
                    if matches!(e.kind_str(), "assignment_expression") {
                        continue;
                    }
                    let args = if e.kind_str() == "initializer_expression" {
                        kids(e).iter().filter(|c| !is_comment(c)).count()
                    } else {
                        1
                    };
                    let mut path = ty.clone();
                    path.push("Add".into());
                    let at = refs.len();
                    push(&mut refs, e, RefKind::Call, path, "language_call", None);
                    if let Some(r) = refs.get_mut(at) {
                        r.args = u8::try_from(args).ok();
                    }
                }
            }
        }
        // (C# `await c` calls the `GetAwaiter` of c's type, the standard's
        // 12.9.8.2; context `language_call`, kept only where it resolves to one)
        if facts.lang == Some(crate::lang::Lang::CSharp) && n.kind_str() == "await_expression" {
            let of = kids(n).into_iter().find(|c| !is_comment(c)).and_then(|x| {
                path_of(x, src)
                    .or_else(|| (x.kind_str() == "integer_literal").then(|| vec!["int".into()]))
            });
            if let Some(mut path) = of.filter(|p| !p.iter().any(|s| s == UNKNOWN)) {
                path.push("GetAwaiter".into());
                let at = refs.len();
                push(&mut refs, n, RefKind::Call, path, "language_call", None);
                if let Some(r) = refs.get_mut(at) {
                    r.args = Some(0);
                }
            }
        }
        // (C# `foreach (var x in bag)` calls the `GetEnumerator` of bag's type,
        // `await foreach` its `GetAsyncEnumerator`: the standard's 13.9.5;
        // context `language_call`, kept only where it resolves to one)
        if facts.lang == Some(crate::lang::Lang::CSharp) && n.kind_str() == "foreach_statement" {
            let of = n.by_field("right").and_then(|r| path_of(r, src));
            if let Some(mut path) = of.filter(|p| !p.iter().any(|s| s == UNKNOWN)) {
                let awaited = n.child(0).is_some_and(|c| c.kind_str() == "await");
                path.push(if awaited { "GetAsyncEnumerator" } else { "GetEnumerator" }.into());
                let at = refs.len();
                push(&mut refs, n, RefKind::Call, path, "language_call", None);
                if let Some(r) = refs.get_mut(at) {
                    r.args = Some(0);
                }
            }
        }
        if facts.lang == Some(crate::lang::Lang::Kotlin) {
            for (path, args, given) in kotlin_operator_calls(n, src) {
                let at = refs.len();
                push(&mut refs, n, RefKind::Call, path, "operator", None);
                if let (Some(r), Some(a)) = (refs.get_mut(at), args) {
                    r.args = Some(a as u8);
                    r.hints = given
                        .iter()
                        .map(|v| crate::facts::ArgFact {
                            label: None,
                            kind: arg_kind(*v, src),
                            passing: None,
                        })
                        .collect();
                }
            }
        }
        // JSX: `<FormMessage />`, `<Table.Cell>` render a component
        if matches!(n.kind_str(), "jsx_opening_element" | "jsx_self_closing_element") {
            if let Some(path) = n.by_field("name").and_then(|x| path_of(x, src)) {
                if path.first().is_some_and(|h| h.chars().next().is_some_and(|c| c.is_uppercase()))
                {
                    push(&mut refs, n, RefKind::Call, path, "jsx", None);
                }
            }
        }
        if let Some(found) = receiver_lambda(n, src) {
            receivers.push(found);
        }
        // Kotlin `fun Item.(): Int { … }`: an anonymous function with a
        // receiver, whose body sees an `Item` as `this`
        if facts.lang == Some(crate::lang::Lang::Kotlin) && n.kind_str() == "anonymous_function" {
            let ks = kids(n);
            let params = ks.iter().position(|c| c.kind_str() == "function_value_parameters");
            let recv = params.and_then(|i| {
                ks[..i].iter().rev().find_map(|c| match c.kind_str() {
                    "type_identifier" => Some(vec![text(*c, src)]),
                    "user_type" | "nullable_type" => first_type(*c, src),
                    _ => None,
                })
            });
            let body = ks.iter().find(|c| c.kind_str() == "function_body");
            if let (Some(mut recv), Some(body)) = (recv, body) {
                recv.push("()".to_string());
                receivers.push((
                    body.start_byte(),
                    body.end_byte(),
                    crate::facts::ReceiverOf::Value(recv),
                ));
            }
        }
        if facts.lang == Some(crate::lang::Lang::Ruby) {
            if let Some((name, declares)) = shared_examples_call(n, src) {
                let line = n.start_position().row as u32 + 1;
                if declares {
                    facts.shared_examples.push((name, line, n.end_position().row as u32 + 1));
                } else {
                    facts.example_includes.push((name, line));
                }
            }
            let found = ruby_attrs(n, src);
            if !found.is_empty() {
                // the class or module the declaration is written in
                let owner = anc.iter().rev().find_map(|a| {
                    by_node.get(&a.id()).copied().filter(|&di| facts.defs[di].kind.is_class_like())
                });
                for name in found {
                    if let Some(di) = owner {
                        if !facts.defs[di].rare().attrs.contains(&name) {
                            facts.defs[di].rare_mut().attrs.push(name.clone());
                        }
                    }
                    if !facts.attrs.contains(&name) {
                        facts.attrs.push(name);
                    }
                }
            }
        }
        // `return Foo()` in a definition (not in a closure inside it)
        if let Some(v) = returned_value(n, src) {
            let home = anc.iter().rev().find_map(|a| match by_node.get(&a.id()) {
                Some(&di) if facts.defs[di].kind.is_callable() => Some(Some(di)),
                _ if is_closure(a.kind_str()) => Some(None),
                _ => None,
            });
            if let Some(Some(di)) = home {
                if let Some(path) = returned_path(v, src) {
                    note_return(&mut facts.defs[di], path);
                }
                note_parts(&mut facts.defs[di], v, src);
                note_members(&mut facts.defs[di], v, src);
            }
        }
        // C++ `Repo(x);`: the parenthesized declarator declares a local of
        // Repo; it neither calls Repo nor reads the outer x as an argument.
        if cpp {
            if let Some((ty, name)) = cpp_parenthesized_declaration(n, src, &facts.defs) {
                if let Some(path) = first_type(ty, src) {
                    push(&mut refs, ty, RefKind::Type, path.clone(), "variable_type", None);
                    locals.push(Local {
                        name: text(name, src),
                        path,
                        declared: true,
                        field: false,
                        assigned: false,
                        value_args: Vec::new(),
                        sealed: false,
                        keyed: false,
                        from_def: None,
                        byte: name.end_byte(),
                        until: 0,
                        scope: 0,
                        after: 0,
                        rare: LocalRare {
                            annotated: None,
                            cpp_type: None,
                            tuple: Vec::new(),
                            call_result: None,
                            given: None,
                            elem: None,
                            targs: Vec::new(),
                            targ_elems: Vec::new(),
                            key: None,
                            written_head: Some(text(ty, src)),
                        }
                        .boxed(),
                    });
                }
            }
        }
        // reads and writes of variables, fields and constants, and of what
        // lies outside the program (environment, files, tables, events)
        state.visit(n, src, &anc, &facts.defs);
        if reads_sync {
            conc.visit(n, src, &anc, facts.lang);
        }
        crate::resources::visit(n, src, facts.lang, &anc, &mut resources);
        // (Objective-C dot syntax: a message, which the assignment around
        // it makes the setter's)
        let objc = facts.lang == Some(crate::lang::Lang::ObjC);
        let extra = if objc && n.kind_str() == "field_expression" {
            crate::lang::objc::dot_refs(n, anc.last().copied(), src)
        } else if objc && n.kind_str() == "subscript_expression" {
            // (`obj[i]`: a message, whose selector the index's type picks)
            let keyed = n.by_field("index").and_then(|i| objc_keyed_index(i, src, &locals));
            Some(keyed.map_or_else(Vec::new, |k| {
                crate::lang::objc::subscript_refs(n, anc.last().copied(), src, k)
            }))
        } else {
            m.refs_of(n, src)
        };
        if let Some(extra) = extra {
            for (kind, path, context) in extra {
                let at = refs.len();
                push(&mut refs, n, kind, path, context, None);
                // (Elixir: a function is its name and its arity, which a
                // call passes and a capture writes)
                if facts.lang == Some(crate::lang::Lang::Elixir) {
                    if let Some(r) = refs.get_mut(at) {
                        r.args = crate::lang::elixir::arity(n, src);
                    }
                }
            }
        } else if anc.last().is_some_and(|p| p.kind_str() == "decorator") {
            // the decorator expression itself is the definition's decorator
            // reference, not a call of the enclosing scope
        } else if let Some((name, of)) = implicit_member_value(n, src, &anc) {
            // Swift `.body` not called: a case or static member of the type the
            // place asks for
            let at = refs.len();
            push(&mut refs, n, RefKind::Attr, vec![IMPLICIT.into(), name], "implicit", None);
            if let Some(r) = refs.get_mut(at) {
                r.rare_mut().implicit = Some(of);
            }
        } else if let Some(name) = implicit_member_call(n, src) {
            // Swift `.status(301)`: a static member of the type the place asks
            // for (an argument's parameter, a declared type, a result)
            if let Some(of) = implicit_place(&anc, src) {
                let at = refs.len();
                push(&mut refs, n, RefKind::Call, vec![IMPLICIT.into(), name], "call", None);
                if let Some(r) = refs.get_mut(at) {
                    r.args = arg_count(n);
                    r.hints = arg_facts(n, src);
                    r.rare_mut().implicit = Some(of);
                }
            }
        } else if cpp
            && anc.last().is_some_and(|statement| {
                cpp_parenthesized_declaration(*statement, src, &facts.defs).is_some()
            })
        {
            // The apparent conversion call is the declaration handled above.
        } else if let Some((kind, path)) = callee(n, src) {
            let context = if kind == RefKind::New {
                "constructor"
            } else if crate::state::python_default(n, &anc) {
                // (Python: a call in a default value, run where the `def` is)
                "default_call"
            } else if facts.lang == Some(crate::lang::Lang::Kotlin)
                && anc.iter().any(|a| a.kind_str() == "annotation")
            {
                // (Kotlin `@Uses(Inner(1))`: an annotation written as an
                // argument is named, never constructed)
                "annotation_arg"
            } else {
                "call"
            };
            // `new Callback<T>() { … }` is a definition itself: the class has
            // that type as its base, and the method around it constructs it
            let anon = by_node.get(&n.id()).copied().filter(|_| {
                kind == RefKind::New && crate::generic::anonymous_class(n, src).is_some()
            });
            let at = match anon {
                Some(di) => {
                    push(&mut refs, n, RefKind::Base, path.clone(), "", Some(di));
                    let at = refs.len();
                    let outer = facts.defs[di].parent;
                    if outer.is_some() {
                        push(&mut refs, n, kind, path, context, outer);
                    }
                    at
                }
                None => {
                    let at = refs.len();
                    push(&mut refs, n, kind, path, context, None);
                    at
                }
            };
            if let Some(r) = refs.get_mut(at) {
                r.args = arg_count(n);
                r.self_arg = passes_self(n, src);
                r.hints = arg_facts(n, src);
                r.targs = call_targs(n);
                if n.kind_str() == "call_expression"
                    && crate::parse::current() == Some(crate::lang::Lang::Rust)
                {
                    r.rare_mut().path_targs = rust_path_targs(n, src);
                } else if n.kind_str() == "call_expression"
                    && crate::parse::current() == Some(crate::lang::Lang::Go)
                {
                    r.rare_mut().path_targs = go_path_targs(n, src);
                } else if n.kind_str() == "call_expression"
                    && matches!(
                        crate::parse::current(),
                        Some(crate::lang::Lang::TypeScript | crate::lang::Lang::Tsx)
                    )
                {
                    r.rare_mut().path_targs = ts_path_targs(n, src);
                } else if n.kind_str() == "call_expression"
                    && crate::parse::current() == Some(crate::lang::Lang::Cpp)
                {
                    r.rare_mut().path_targs = cpp_path_targs(n, src);
                }
            }
            // functions handed over as values: `MockTransport(app)`,
            // `map(str.strip, xs)`, `hooks = [on_request]` inside an argument
            if let Some(args) = n.by_field("arguments").or_else(|| {
                kids(n)
                    .into_iter()
                    .find(|c| c.kind_str().contains("argument") || c.kind_str() == "call_suffix")
            }) {
                let mut st = kids(args);
                while let Some(a) = st.pop() {
                    match a.kind_str() {
                        "identifier" | "simple_identifier" => {
                            // A Go conversion's argument is an ordinary value
                            // read, not a function handed over as a callback.
                            let conversion = a
                                .parent()
                                .and_then(|p| p.parent())
                                .filter(|p| p.kind_str() == "call_expression")
                                .and_then(|p| p.by_field("function"))
                                .filter(|p| p.kind_str() == "identifier")
                                .is_some_and(|p| {
                                    let name = text(p, src);
                                    facts.defs.iter().any(|d| {
                                        d.parent.is_none()
                                            && d.name == name
                                            && (d.kind.is_class_like()
                                                || d.kind == crate::facts::DefKind::TypeAlias)
                                    })
                                });
                            // (Kotlin: a name written alone is a value, never
                            // a function, which is `::f`)
                            let kotlin = crate::parse::current() == Some(crate::lang::Lang::Kotlin);
                            push(
                                &mut refs,
                                a,
                                if conversion
                                    && crate::parse::current() == Some(crate::lang::Lang::Go)
                                {
                                    RefKind::Read
                                } else {
                                    RefKind::Indirect
                                },
                                vec![text(a, src)],
                                if kotlin { "value" } else { "argument" },
                                None,
                            );
                        }
                        // Go `http.HandlerFunc(mx.routeHTTP)`, `time.AfterFunc(d,
                        // cb.onTimeout)`: a method value handed over
                        "selector_expression"
                            if crate::parse::current() == Some(crate::lang::Lang::Go) =>
                        {
                            if let Some(p) = path_of(a, src) {
                                push(&mut refs, a, RefKind::Indirect, p, "argument", None);
                            }
                        }
                        // Python `to_thread(retriever.search, q)`, `map(str.strip,
                        // xs)`: a bound method handed over, as a bare function is
                        "attribute"
                            if crate::parse::current() == Some(crate::lang::Lang::Python) =>
                        {
                            if let Some(p) =
                                path_of(a, src).filter(|p| !p.iter().any(|s| s == "()"))
                            {
                                push(&mut refs, a, RefKind::Indirect, p, "argument", None);
                            }
                        }
                        // PHP `[$this, 'handle']`, `[Foo::class, 'handle']`: a
                        // method named by the object and its name
                        "array_creation_expression" => {
                            if let Some(p) = php_callable(a, src) {
                                push(&mut refs, a, RefKind::Indirect, p, "argument", None);
                            }
                        }
                        "argument" | "value_argument" | "value_arguments" | "list" | "array"
                        | "tuple" | "keyword_argument" | "pair" | "dictionary" | "object"
                        | "array_literal" | "collection_literal" => {
                            let ctx_kids = kids(a);
                            // (Python `f(b=2)`: `b` names a parameter, no value)
                            let keyword = (a.kind_str() == "keyword_argument")
                                .then(|| a.by_field("name").map(|x| x.id()))
                                .flatten()
                                // (Kotlin `HttpUrl(scheme = s)`: the same)
                                .or_else(|| {
                                    (a.kind_str() == "value_argument"
                                        && ctx_kids.get(1).is_some_and(|c| c.kind_str() == "="))
                                    .then(|| ctx_kids.first().map(|x| x.id()))
                                    .flatten()
                                });
                            st.extend(ctx_kids.into_iter().filter(|c| {
                                !matches!(c.kind_str(), "lambda" | "arrow_function")
                                    && Some(c.id()) != keyword
                            }));
                        }
                        _ => {}
                    }
                }
            }
        } else if let Some((path, args, list)) = declared_construction(n, src, &anc, facts.lang) {
            let at = refs.len();
            push(&mut refs, n, RefKind::New, path, "constructor", None);
            if let Some(r) = refs.get_mut(at) {
                r.args = args;
                // (C++ `D d("x")`: what the arguments are picks the
                // constructor)
                if list.is_some() {
                    r.hints = arg_facts_of(list, 0, src);
                }
            }
        }
        // A class named `var` makes the apparent implicit type of a local
        // declaration an ordinary type name (`var v = new var()`).
        if csharp
            && matches!(n.kind_str(), "implicit_type" | "identifier")
            && text(n, src) == "var"
            && anc.last().is_some_and(|p| {
                matches!(p.kind_str(), "local_variable_declaration" | "variable_declaration")
            })
            && facts.defs.iter().any(|d| d.kind.is_class_like() && d.name == "var")
        {
            push(&mut refs, n, RefKind::Type, vec!["var".into()], "declared", None);
        }
        // C# `nameof(Order.Total)`: its argument is bound as a name/member
        // access, not evaluated. If a real method named nameof is in scope,
        // the invocation still resolves to that method as usual.
        if csharp && n.kind_str() == "invocation_expression" {
            let is_nameof = n
                .by_field("function")
                .and_then(|f| path_of(f, src))
                .is_some_and(|p| p == ["nameof"]);
            if is_nameof {
                if let Some(arg) = n
                    .by_field("arguments")
                    .map(kids)
                    .unwrap_or_default()
                    .into_iter()
                    .find(|a| !is_comment(a))
                    .and_then(|a| kids(a).into_iter().find(|c| !is_comment(c)))
                    .and_then(|a| path_of(a, src))
                {
                    push(&mut refs, n, RefKind::Attr, arg, "nameof", None);
                }
            }
        }
        // C# `Action<string> a = Handle` / `Func<int> f = r.Size`: a method
        // group converted to the delegate type written on its declaration.
        if csharp && matches!(n.kind_str(), "identifier" | "member_access_expression") {
            let target = csharp_method_group_target(n, anc.last().copied(), src);
            let event = anc.last().copied().is_some_and(|p| {
                p.kind_str() == "assignment_expression"
                    && p.by_field("right").is_some_and(|right| right.id() == n.id())
                    && {
                        let written = text(p, src);
                        written.contains("+=") || written.contains("-=")
                    }
            });
            if target.is_some() || event {
                if let Some(path) = path_of(n, src) {
                    let at = refs.len();
                    push(&mut refs, n, RefKind::Indirect, path.clone(), "method_group", None);
                    if let Some((params, delegate)) = target {
                        let rare = refs[at].rare_mut();
                        rare.delegate_params = params;
                        rare.delegate_type = delegate;
                    }
                    if event {
                        push(&mut refs, n, RefKind::Attr, path, "event_method_group", None);
                    }
                }
            }
        }
        // `this::helper`, `Util::twice`, `::handle`: the function the
        // reference names; Kotlin `Foo::class`: the class
        if matches!(n.kind_str(), "callable_reference" | "method_reference") {
            let ks: Vec<Node> = kids(n).into_iter().filter(|c| !is_comment(c)).collect();
            // (the grammar keeps `class` out of the tree)
            if text(n, src).ends_with("::class") {
                if let Some(p) = ks.first().and_then(|c| path_of(*c, src)) {
                    push(&mut refs, n, RefKind::Type, p, "class_literal", None);
                }
            } else if let Some(p) = referenced(n, src) {
                push(&mut refs, n, RefKind::Indirect, p, "argument", None);
            }
        }
        // Kotlin `o::find` as a file's last expression: the grammar reads a
        // navigation whose suffix is `::find`
        if n.kind_str() == "navigation_expression" && facts.lang == Some(crate::lang::Lang::Kotlin)
        {
            let ks = kids(n);
            if let [recv, sfx] = ks.as_slice() {
                if sfx.kind_str() == "navigation_suffix"
                    && text(*sfx, src).trim_start().starts_with("::")
                {
                    let name = kids(*sfx).last().map(|c| text(*c, src));
                    if let (Some(mut p), Some(name)) = (path_of(*recv, src), name) {
                        if name != "class" {
                            p.push(name);
                            push(&mut refs, n, RefKind::Indirect, p, "argument", None);
                        }
                    }
                }
            }
        }
        // Swift `case option(ParsedArgument)`: the types a case carries
        if n.kind_str() == "enum_type_parameters" {
            let mut types = Vec::new();
            types_in(n, src, "field", &mut types);
            for (p, ctx) in types {
                push(&mut refs, n, RefKind::Type, p, ctx, None);
            }
        }
        // Python `except Exit as e:`, `except (A, m.B):`: the types caught
        if n.kind_str() == "except_clause" {
            let mut caught = n.by_field("value").or_else(|| {
                kids(n).into_iter().find(|c| c.kind_str() != "block" && !is_comment(c))
            });
            if let Some(c) = caught.filter(|c| c.kind_str() == "as_pattern") {
                caught = kids(c).into_iter().next();
            }
            let each: Vec<Node> = match caught {
                Some(c) if matches!(c.kind_str(), "tuple" | "parenthesized_expression") => kids(c),
                Some(c) => vec![c],
                None => Vec::new(),
            };
            for c in each {
                if matches!(c.kind_str(), "identifier" | "attribute") {
                    if let Some(p) = path_of(c, src) {
                        push(&mut refs, c, RefKind::Type, p, "except", None);
                    }
                }
            }
        }
        // (Kotlin's grammar reads `Repo::class` outside an argument list as a
        // navigation with nothing after the `::class`)
        if n.kind_str() == "navigation_expression" && facts.lang == Some(crate::lang::Lang::Kotlin)
        {
            let ks = kids(n);
            let bare = ks.len() == 2
                && ks[1].kind_str() == "navigation_suffix"
                && kids(ks[1]).is_empty()
                && text(ks[1], src) == "::class";
            if bare {
                if let Some(p) = path_of(ks[0], src) {
                    push(&mut refs, n, RefKind::Type, p, "class_literal", None);
                }
            }
        }
        // C# `: base(1, text)` / `: this("x")`: the constructor of the base
        // class, or another of the class itself
        // (Java `super(1, text);` / `this("x");` in a constructor)
        if matches!(n.kind_str(), "constructor_initializer" | "explicit_constructor_invocation") {
            let written = text(n, src);
            let word = written.trim_start_matches(':').trim_start();
            let head = if word.starts_with("base") || word.starts_with("super") {
                "super"
            } else {
                "self"
            };
            let passed = kids(n)
                .into_iter()
                .find(|c| c.kind_str() == "argument_list")
                .map(|l| kids(l).iter().filter(|c| !is_comment(c)).count());
            let at = refs.len();
            push(&mut refs, n, RefKind::New, vec![head.to_string()], "constructor", None);
            if let Some(r) = refs.get_mut(at) {
                r.args = passed.and_then(|n| u8::try_from(n).ok());
            }
        }
        // C++ `(Wrapper)n`, `static_cast<Wrapper>(n)`: a cast to a class
        // constructs it ([expr.cast], [expr.static.cast]); `return 5;` and
        // `return {1, 2};` in a function returning a class copy-initialize
        // its result, a call of its constructor ([stmt.return])
        if facts.lang == Some(crate::lang::Lang::Cpp) {
            let mut made: Option<(Vec<String>, Vec<crate::facts::ArgFact>)> = None;
            match n.kind_str() {
                "cast_expression" => {
                    if let Some(ty) = n.by_field("type").and_then(|t| cpp_class_type_path(t, src)) {
                        made =
                            Some((ty, arg_facts_of(Some(n), 0, src).into_iter().skip(1).collect()));
                    }
                }
                "call_expression" => {
                    let f = n.by_field("function").filter(|f| f.kind_str() == "template_function");
                    let cast = f.and_then(|f| f.by_field("name")).is_some_and(|x| {
                        matches!(text(x, src).as_str(), "static_cast" | "std::static_cast")
                    });
                    let ty = f
                        .and_then(|f| f.by_field("arguments"))
                        .and_then(|a| kids(a).into_iter().find(|c| !is_comment(c)))
                        .and_then(|t| cpp_class_type_path(t, src));
                    if let (true, Some(ty)) = (cast, ty) {
                        made = Some((ty, arg_facts_of(n.by_field("arguments"), 0, src)));
                    }
                }
                "return_statement" => {
                    let value = kids(n).into_iter().find(|c| !is_comment(c));
                    let literal = value.filter(|v| {
                        matches!(
                            v.kind_str(),
                            "number_literal"
                                | "string_literal"
                                | "char_literal"
                                | "concatenated_string"
                                | "raw_string_literal"
                                | "initializer_list"
                        )
                    });
                    let func = anc.iter().rev().find(|a| {
                        matches!(a.kind_str(), "function_definition" | "lambda_expression")
                    });
                    let ty = func
                        .filter(|f| f.kind_str() == "function_definition")
                        .filter(|f| {
                            f.by_field("declarator")
                                .is_some_and(|d| d.kind_str() == "function_declarator")
                        })
                        .and_then(|f| f.by_field("type"))
                        .and_then(|t| cpp_class_type_path(t, src));
                    if let (Some(v), Some(ty)) = (literal, ty) {
                        let hints = if v.kind_str() == "initializer_list" {
                            arg_facts_of(Some(v), 0, src)
                        } else {
                            vec![crate::facts::ArgFact {
                                label: None,
                                kind: arg_kind(v, src),
                                passing: None,
                            }]
                        };
                        made = Some((ty, hints));
                    }
                }
                _ => {}
            }
            if let Some((path, hints)) = made {
                let at = refs.len();
                push(&mut refs, n, RefKind::New, path, "conversion", None);
                if let Some(r) = refs.get_mut(at) {
                    r.args = u8::try_from(hints.len()).ok();
                    r.hints = hints;
                }
            }
        }
        // C++ `delete r` / `delete[] rs`: the destructor of r's class
        // ([expr.delete])
        if facts.lang == Some(crate::lang::Lang::Cpp) && n.kind_str() == "delete_expression" {
            let arg = kids(n).into_iter().rev().find(|c| !is_comment(c));
            if let Some(mut path) =
                arg.and_then(|a| path_of(a, src)).filter(|p| !p.iter().any(|s| s == UNKNOWN))
            {
                path.push(DESTRUCTOR.to_string());
                push(&mut refs, n, RefKind::Call, path, "delete", None);
            }
        }
        // C++ `R(int count) : Base(1), count(count)`: a mem-initializer names
        // a member of the class, which it writes, or a base (by its name or
        // a typedef of it), whose constructor it calls ([class.base.init])
        if facts.lang == Some(crate::lang::Lang::Cpp) && n.kind_str() == "field_initializer" {
            let named = kids(n).into_iter().find(|c| !is_comment(c));
            let list = kids(n)
                .into_iter()
                .find(|c| matches!(c.kind_str(), "argument_list" | "initializer_list"));
            if let Some(named) = named {
                let path = match named.kind_str() {
                    "field_identifier" => Some(vec![text(named, src)]),
                    "template_method" => named.by_field("name").map(|x| vec![text(x, src)]),
                    _ => path_of(named, src),
                };
                if let Some(path) = path.filter(|p| !p.iter().any(|s| s == UNKNOWN)) {
                    if path.len() == 1 {
                        push(
                            &mut refs,
                            named,
                            RefKind::Write,
                            vec!["self".to_string(), path[0].clone()],
                            "mem_init",
                            None,
                        );
                    }
                    let at = refs.len();
                    push(&mut refs, named, RefKind::New, path, "mem_init", None);
                    if let Some(r) = refs.get_mut(at) {
                        let hints = arg_facts_of(list, 0, src);
                        r.args = u8::try_from(hints.len()).ok();
                        r.hints = hints;
                    }
                }
            }
        }
        // Kotlin `constructor() : super("abc")` / `: this(1)`: the base's
        // constructor, or another of the class itself; `UP('^')` in an enum
        // class the enum's
        if facts.lang == Some(crate::lang::Lang::Kotlin)
            && matches!(n.kind_str(), "constructor_delegation_call" | "enum_entry")
        {
            let list = kids(n).into_iter().find(|c| c.kind_str() == "value_arguments");
            if n.kind_str() == "constructor_delegation_call" || list.is_some() {
                let head = if n.kind_str() == "constructor_delegation_call"
                    && text(n, src).trim_start().starts_with("super")
                {
                    "super"
                } else {
                    "self"
                };
                let at = refs.len();
                push(&mut refs, n, RefKind::New, vec![head.to_string()], "constructor", None);
                if let Some(r) = refs.get_mut(at) {
                    let hints = arg_facts_of(list, 0, src);
                    r.args = u8::try_from(hints.len()).ok();
                    r.hints = hints;
                }
            }
        }
        // Java `LOW(1)` in an enum: the enum's constructor the arguments
        // pick (JLS 8.9.1), from the constant
        if n.kind_str() == "enum_constant" && facts.lang == Some(crate::lang::Lang::Java) {
            if let Some(list) = n.by_field("arguments") {
                let at = refs.len();
                push(&mut refs, n, RefKind::New, vec!["self".to_string()], "constructor", None);
                if let Some(r) = refs.get_mut(at) {
                    let hints = arg_facts_of(Some(list), 0, src);
                    r.args = u8::try_from(hints.len()).ok();
                    r.hints = hints;
                }
            }
        }
        // C#: an instance constructor with no initializer calls the base's
        // parameterless constructor implicitly (the standard's 15.11.2).
        if n.kind_str() == "constructor_declaration"
            && facts.lang == Some(crate::lang::Lang::CSharp)
            && !kids(n).into_iter().any(|c| {
                c.kind_str() == "constructor_initializer"
                    || (c.kind_str() == "modifier" && text(c, src) == "static")
            })
        {
            let at = refs.len();
            push(&mut refs, n, RefKind::New, vec!["super".to_string()], "constructor", None);
            if let Some(r) = refs.get_mut(at) {
                r.args = Some(0);
            }
        }
        // PHP `Repo::class`: the class named
        if n.kind_str() == "class_constant_access_expression" {
            let ks = kids(n);
            if ks.len() == 2 && text(ks[1], src) == "class" {
                if let Some(p) = path_of(ks[0], src).filter(|p| p[0] != "self" && p[0] != "super") {
                    push(&mut refs, n, RefKind::Type, p, "class_literal", None);
                }
            }
        }
        // JS `this` in a function expression no definition holds
        if n.kind_str() == "this"
            && matches!(
                facts.lang,
                Some(
                    crate::lang::Lang::JavaScript
                        | crate::lang::Lang::TypeScript
                        | crate::lang::Lang::Tsx
                )
            )
        {
            if let Some(of) = this_attached(&anc, src) {
                this_at.insert(n.start_byte(), of);
            }
        }
        // JS `Object.defineProperty(this, 'router', …)`, `Object.create(p, {
        // app: … })`: properties defined at run time
        if n.kind_str() == "call_expression"
            && matches!(
                facts.lang,
                Some(crate::lang::Lang::JavaScript | crate::lang::Lang::TypeScript)
            )
        {
            let callee = n.by_field("function").and_then(|c| path_of(c, src));
            let args: Vec<Node> = n
                .by_field("arguments")
                .map(|a| kids(a).into_iter().filter(|c| !is_comment(c)).collect())
                .unwrap_or_default();
            match (callee.as_deref(), args.as_slice()) {
                (Some([o, d]), [_, name, ..]) if o == "Object" && d == "defineProperty" => {
                    facts.runtime_props.extend(string_arg(*name, src));
                }
                (Some([o, c]), [_, props, ..])
                    if o == "Object" && c == "create" && props.kind_str() == "object" =>
                {
                    for pair in kids(*props).into_iter().filter(|p| p.kind_str() == "pair") {
                        if let Some(k) = pair.by_field("key") {
                            facts
                                .runtime_props
                                .push(text(k, src).trim_matches(['\'', '"']).to_string());
                        }
                    }
                }
                _ => {}
            }
        }
        // JS `const article = req.article`: a name given a request's property
        if n.kind_str() == "variable_declarator"
            && matches!(
                facts.lang,
                Some(crate::lang::Lang::JavaScript | crate::lang::Lang::TypeScript)
            )
        {
            let name = n.by_field("name").filter(|x| x.kind_str() == "identifier");
            let value = n.by_field("value").filter(|v| v.kind_str() == "member_expression");
            if let (Some(name), Some(v)) = (name, value) {
                let object = v.by_field("object").filter(|o| o.kind_str() == "identifier");
                if let (Some(o), Some(p)) = (object, v.by_field("property")) {
                    if matches!(text(o, src).as_str(), "req" | "request") {
                        facts.request_aliases.push((text(name, src), text(p, src)));
                    }
                }
            }
        }
        // JS `req.article = …`: a property put on a request
        if n.kind_str() == "assignment_expression"
            && matches!(
                facts.lang,
                Some(crate::lang::Lang::JavaScript | crate::lang::Lang::TypeScript)
            )
        {
            if let Some(left) = n.by_field("left").filter(|l| l.kind_str() == "member_expression") {
                let object = left.by_field("object").filter(|o| o.kind_str() == "identifier");
                let prop = left.by_field("property");
                if let (Some(o), Some(p)) = (object, prop) {
                    if matches!(text(o, src).as_str(), "req" | "request") {
                        facts.request_props.push(text(p, src));
                    }
                }
            }
        }
        // JS `mongoose.model('Article', ArticleSchema)`: a model registered
        if n.kind_str() == "call_expression"
            && matches!(
                facts.lang,
                Some(crate::lang::Lang::JavaScript | crate::lang::Lang::TypeScript)
            )
        {
            let callee = n.by_field("function").and_then(|c| path_of(c, src));
            if callee.is_some_and(|c| c == ["mongoose", "model"] || c == ["model"]) {
                let args: Vec<Node> = n
                    .by_field("arguments")
                    .map(|a| kids(a).into_iter().filter(|c| !is_comment(c)).collect())
                    .unwrap_or_default();
                if let [name, schema, ..] = args.as_slice() {
                    if let (Some(name), "identifier") = (string_arg(*name, src), schema.kind_str())
                    {
                        facts.models.push((name, text(*schema, src)));
                    }
                }
            }
        }
        // C++ sqlite_orm `make_table("users", make_column("id", &User::id), …)`
        if n.kind_str() == "call_expression" && facts.lang == Some(crate::lang::Lang::Cpp) {
            if let Some(t) = sqlite_orm_table(n, src) {
                facts.orm_tables.push(t);
            }
        }
        // C, C++: a function put in a slot of a struct
        if matches!(facts.lang, Some(crate::lang::Lang::C | crate::lang::Lang::Cpp)) {
            facts.slots.extend(slot_facts(n, src));
        }
        // C++ `Wrapper(T&&, bool) -> Wrapper<T, true>;`: a deduction guide,
        // which declares no function (the template's own name, a trailing
        // result naming it, no type before it)
        if facts.lang == Some(crate::lang::Lang::Cpp) {
            if let Some(name) = deduction_guide(n, src) {
                let (lo, hi) = (n.start_byte(), n.end_byte());
                for d in facts.defs.iter_mut() {
                    if d.name == name && lo <= d.start_byte && d.end_byte <= hi {
                        d.misread = true;
                    }
                }
                misread.push((lo, hi));
            }
        }
        // C, C++ `typedef struct conn conn_t;`, C++ `using Header = …;`: what
        // the alias names
        // Kotlin / Swift `typealias Store = Repo`: another name for one type
        // (a function type, a tuple or a union names no type of its own)
        // (Rust `type Cfg = Config;`, `type Wide = m::Wide<u8>;`: the type named)
        if (matches!(n.kind_str(), "type_alias" | "typealias_declaration")
            && matches!(facts.lang, Some(crate::lang::Lang::Kotlin | crate::lang::Lang::Swift)))
            || (n.kind_str() == "type_item" && facts.lang == Some(crate::lang::Lang::Rust))
        {
            let named = n
                .by_field("value")
                .or_else(|| n.by_field("type").filter(|_| n.kind_str() == "type_item"))
                .or_else(|| kids(n).into_iter().rev().find(|c| !is_comment(c)))
                .map(|t| match t.kind_str() {
                    "generic_type" => t.by_field("type").unwrap_or(t),
                    _ => t,
                })
                .filter(|t| {
                    matches!(
                        t.kind_str(),
                        "user_type" | "type_identifier" | "scoped_type_identifier"
                    )
                });
            if let Some(ty) = named.and_then(|t| path_of(t, src)) {
                let (lo, hi) = (n.start_byte(), n.end_byte());
                for d in facts.defs.iter_mut() {
                    if d.kind == crate::facts::DefKind::TypeAlias
                        && lo <= d.start_byte
                        && d.end_byte <= hi
                        && d.declared_type.is_none()
                    {
                        d.declared_type = Some(ty.clone());
                    }
                }
            }
        }
        // Python `class C(metaclass=Meta)`: the metaclass, whose methods are
        // the class's attributes
        if python && n.kind_str() == "class_definition" {
            let meta = n.by_field("superclasses").and_then(|b| {
                kids(b).into_iter().find(|k| {
                    k.kind_str() == "keyword_argument"
                        && k.by_field("name").is_some_and(|x| text(x, src) == "metaclass")
                })
            });
            if let (Some(&di), Some(p)) = (
                by_node.get(&n.id()),
                meta.and_then(|k| k.by_field("value")).and_then(|v| path_of(v, src)),
            ) {
                facts.defs[di].rare_mut().metaclass = Some(p);
            }
            // `__match_args__ = ("repo", "other")` in its body
            let listed = n.by_field("body").into_iter().flat_map(kids).find_map(|st| {
                let a = kids(st).into_iter().find(|c| c.kind_str() == "assignment")?;
                a.by_field("left").filter(|l| text(*l, src) == "__match_args__")?;
                let right = a.by_field("right").filter(|r| r.kind_str() == "tuple")?;
                kids(right)
                    .into_iter()
                    .map(|x| {
                        (x.kind_str() == "string")
                            .then(|| kids(x).into_iter().find(|c| c.kind_str() == "string_content"))
                            .flatten()
                            .map(|c| text(c, src))
                    })
                    .collect::<Option<Vec<String>>>()
            });
            if let (Some(&di), Some(names)) = (by_node.get(&n.id()), listed) {
                facts.defs[di].rare_mut().match_args = names;
            }
        }
        // Python `global x` / `nonlocal x`: an assignment to x in the function
        // binds the module's (or the enclosing function's) name, no local
        if matches!(n.kind_str(), "global_statement" | "nonlocal_statement") {
            // (`global x` makes x the module's in the functions written in
            // this one too, 4.2.2: the function is kept with the name)
            let home = (n.kind_str() == "global_statement")
                .then(|| anc.iter().rev().find_map(|a| by_node.get(&a.id()).copied()))
                .flatten();
            for c in kids(n).into_iter().filter(|c| c.kind_str() == "identifier") {
                outer_names.push((n.start_byte(), text(c, src)));
                if let Some(di) = home {
                    facts.py_globals.push((di, text(c, src)));
                }
            }
        }
        // Scala `export p.print` / `export q.{a, b}`: members forwarded
        if n.kind_str() == "export_declaration" {
            let mut cursor = n.walk();
            let path: Vec<String> = n
                .children_by_field_name("path", &mut cursor)
                .filter(|c| c.is_named())
                .map(|c| text(c, src))
                .collect();
            let picked: Vec<String> = kids(n)
                .into_iter()
                .filter(|c| c.kind_str() == "namespace_selectors")
                .flat_map(kids)
                .filter(|c| c.kind_str() == "identifier")
                .map(|c| text(c, src))
                .collect();
            if picked.is_empty() {
                if path.len() >= 2 {
                    facts.forwards.push((n.start_byte(), path));
                }
            } else {
                for m in picked {
                    let mut p = path.clone();
                    p.push(m);
                    facts.forwards.push((n.start_byte(), p));
                }
            }
        }
        // C++ `inline namespace v2 { … }`, and `namespace A::inline v2`,
        // whose grammar keeps `inline` inside the nested name specifier.
        if n.kind_str() == "namespace_definition"
            && (kids(n).iter().any(|c| c.kind_str() == "inline")
                || text(n, src).trim_start().starts_with("inline")
                || n.by_field("name").is_some_and(|name| {
                    name.kind_str() == "nested_namespace_specifier"
                        && crate::generic::all_kids(name).iter().any(|c| c.kind_str() == "inline")
                }))
        {
            facts.inline_namespaces.push(n.start_byte());
        }
        // TS `import Internal = My.Internal;`: a name for what the path names
        if n.kind_str() == "import_alias" {
            let ks = kids(n);
            let name = ks.first().filter(|c| c.kind_str() == "identifier").map(|c| text(*c, src));
            let of = ks.get(1).and_then(|c| path_of(*c, src));
            if let (Some(name), Some(of)) = (name, of) {
                if of.first() != Some(&name) {
                    facts.ns_aliases.push((name, of));
                }
            }
        }
        // C++ `namespace u = util;`
        if n.kind_str() == "namespace_alias_definition" {
            let name = n.by_field("name").map(|c| text(c, src));
            let of =
                kids(n).into_iter().rev().find(|c| !is_comment(c)).and_then(|c| path_of(c, src));
            if let (Some(name), Some(of)) = (name, of) {
                if of != [name.clone()] {
                    facts.ns_aliases.push((name, of));
                }
            }
        }
        if matches!(
            facts.lang,
            Some(crate::lang::Lang::C | crate::lang::Lang::Cpp | crate::lang::Lang::ObjC)
        ) && matches!(n.kind_str(), "type_definition" | "alias_declaration")
        {
            if let Some(t) = n.by_field("type") {
                let (lo, hi) = (n.start_byte(), n.end_byte());
                for d in facts.defs.iter_mut() {
                    if d.kind == crate::facts::DefKind::TypeAlias
                        && lo <= d.start_byte
                        && d.end_byte <= hi
                        && d.declared_type.is_none()
                    {
                        // `typedef struct conn { … } conn_t;`: the struct's own
                        // name (what its body holds is no target), none for an
                        // anonymous one
                        d.declared_type = if matches!(
                            t.kind_str(),
                            "struct_specifier"
                                | "union_specifier"
                                | "enum_specifier"
                                | "class_specifier"
                        ) {
                            c_tag_path(t, src)
                                .or_else(|| t.by_field("name").map(|nm| vec![text(nm, src)]))
                        } else {
                            first_type(t, src)
                        };
                        d.rare_mut().alias_args = template_args(t, src);
                    }
                }
            }
        }
        // C++ `Pool pool(context);` beside a local `context`: the grammar
        // reads a declaration of a function `pool`, the language a variable
        // (a local hides a type of its name)
        if facts.lang == Some(crate::lang::Lang::Cpp) {
            if let Some((name, ty, args, calls, qualified, this_arg)) =
                misread_variable(n, src, &anc, &locals, &|t: &str| {
                    let mut f = false;
                    for d in facts.defs.iter().filter(|d| d.parent.is_none() && d.name == t) {
                        if d.kind.is_class_like() || d.kind == crate::facts::DefKind::TypeAlias {
                            return false;
                        }
                        f |= d.kind.is_callable();
                    }
                    f
                })
            {
                let (lo, hi) = (n.start_byte(), n.end_byte());
                for d in facts.defs.iter_mut() {
                    if d.name == name && lo <= d.start_byte && d.end_byte <= hi {
                        d.misread = true;
                        // (`spans.py`'s grammar reads a call or a `this`
                        // among the arguments as the variable it is)
                        d.unspanned = !calls.is_empty() || this_arg;
                    }
                }
                misread.push((lo, hi));
                // The local was just declared by the node the grammar took
                // for a callable. Its children are stamped next: give them
                // the real block around that misread declaration, not the
                // fake callable's own range.
                (scope, until) = anc
                    .iter()
                    .rev()
                    .find(|a| {
                        is_scope(a.kind_str())
                            || by_node.get(&a.id()).is_some_and(|&d| !facts.defs[d].misread)
                            || CPP_STATEMENT_BLOCKS.contains(&a.kind_str())
                    })
                    .map_or((0, 0), |a| {
                        let statement = CPP_STATEMENT_BLOCKS.contains(&a.kind_str());
                        (if statement { a.start_byte() } else { 0 }, a.end_byte())
                    });
                let at = refs.len();
                push(&mut refs, n, RefKind::New, ty.clone(), "constructor", None);
                if let Some(r) = refs.get_mut(at) {
                    r.args = u8::try_from(
                        args.len() + calls.len() + qualified.len() + usize::from(this_arg),
                    )
                    .ok();
                }
                for a in args {
                    push(&mut refs, a, RefKind::Indirect, vec![text(a, src)], "argument", None);
                }
                for q in qualified {
                    let path = text(q, src).split("::").map(str::to_string).collect();
                    push(&mut refs, q, RefKind::Indirect, path, "argument", None);
                }
                for c in calls {
                    if let Some(path) = path_of(c, src) {
                        push(&mut refs, c, RefKind::Call, path, "call", None);
                    }
                }
                locals.push(Local {
                    name,
                    path: ty,
                    declared: true,
                    field: false,
                    assigned: false,
                    value_args: Vec::new(),
                    sealed: false,
                    keyed: false,
                    from_def: None,
                    byte: n.start_byte(),
                    until: 0,
                    scope: 0,
                    after: 0,
                    rare: LocalRare {
                        annotated: None,
                        cpp_type: None,
                        tuple: Vec::new(),
                        call_result: None,
                        given: None,
                        elem: None,
                        targs: Vec::new(),
                        targ_elems: Vec::new(),
                        key: None,
                        written_head: written_head(n, src),
                    }
                    .boxed(),
                });
            }
        }
        let mut cursor = n.walk();
        let children: Vec<Node> = n.children(&mut cursor).filter(|c| c.is_named()).collect();
        in_force.push(if holds_locals(&n, facts.lang, &by_node, &facts.defs) {
            Some(anc.len())
        } else {
            in_force.last().copied().flatten()
        });
        checks.push(match n.kind_str() {
            "checked_expression" | "checked_statement" => {
                n.child(0).is_some_and(|c| c.kind_str() == "checked")
            }
            _ => checks.last().copied().unwrap_or(false),
        });
        functions.push(if matches!(n.kind_str(), "function_definition" | "lambda_expression") {
            Some(anc.len())
        } else {
            functions.last().copied().flatten()
        });
        anc.push(n);
        stack.extend(children.into_iter().rev().map(|c| (c, depth + 1)));
    }
    for l in locals[stamped..].iter_mut().filter(|l| !l.field && l.until == 0) {
        l.until = until;
        l.scope = scope;
        if let Some((_, end)) = declared.filter(|(value, _)| l.byte < *value && scoped) {
            l.after = end;
        }
        if py_after != 0 {
            l.after = py_after;
        }
    }
    // (what the signature of a misread declaration wrote is no use: its
    // "parameter types" are the arguments, read above)
    if !misread.is_empty() {
        refs.retain(|r| {
            !(matches!(r.context, "parameter_type" | "return_type")
                && misread.iter().any(|&(lo, hi)| lo <= r.byte && r.byte < hi))
        });
    }
    if !this_at.is_empty() {
        for r in refs.iter_mut().filter(|r| r.path.first().is_some_and(|h| h == "self")) {
            let this_of = this_at.get(&r.byte).cloned();
            if this_of.is_some() || r.rare.is_some() {
                r.rare_mut().this_of = this_of;
            }
        }
    }
    let before_extras = facts.defs.len();
    add_extras(&mut facts.defs, &extras, m, src);
    if facts.lang == Some(crate::lang::Lang::ObjC) {
        for (node, path, di) in
            objc_accessors(&mut facts.defs, &objc_props, &objc_ivars, before_extras, src)
        {
            push(&mut refs, node, RefKind::Type, path, "return_type", Some(di));
        }
    }
    // A Kotlin property's annotations (`@Tag val item`, `@get:Tag`): read
    // once the property has its index
    if facts.lang == Some(crate::lang::Lang::Kotlin) {
        for (node, _, _, _) in &extras {
            if node.kind_str() != "property_declaration" {
                continue;
            }
            let Some(di) =
                (before_extras..facts.defs.len()).find(|&i| facts.defs[i].node_id == node.id())
            else {
                continue;
            };
            let mut decos = Vec::new();
            decorators(*node, src, &mut decos);
            for (p, _, arity) in decos {
                let at = refs.len();
                push(&mut refs, *node, RefKind::Decorator, p, "decorator", Some(di));
                refs[at].arity = arity;
            }
        }
    }
    // Extra definitions receive their indices only now. Attach a C#
    // property's attribute refs to that property rather than its outer type.
    if csharp {
        for (di, def) in
            facts.defs.iter().enumerate().filter(|(_, d)| d.kind == crate::facts::DefKind::Property)
        {
            for r in refs.iter_mut().filter(|r| {
                r.from_def.is_none()
                    && matches!(r.kind, RefKind::Decorator | RefKind::New)
                    && (r.context == "decorator" || r.context == "attribute_constructor")
                    && def.start_byte <= r.byte
                    && r.byte < def.end_byte
            }) {
                r.from_def = Some(di);
            }
        }
    }
    // Go `const ( A Color = iota; B )`: a spec with no type and no value
    // repeats the one before it, type and all (the spec's "Constant
    // declarations")
    if facts.lang == Some(crate::lang::Lang::Go) {
        for decl in kids(root).into_iter().filter(|c| c.kind_str() == "const_declaration") {
            // (the type and the value of the spec before)
            type Repeated = (Option<Vec<String>>, Option<Vec<String>>);
            let mut prev: Option<Repeated> = None;
            for spec in kids(decl).into_iter().filter(|c| c.kind_str() == "const_spec") {
                let (lo, hi) = (spec.start_byte(), spec.end_byte());
                let repeats = spec.by_field("type").is_none() && spec.by_field("value").is_none();
                let mine = facts.defs.iter_mut().filter(|d| {
                    d.kind == crate::facts::DefKind::Constant
                        && lo <= d.start_byte
                        && d.start_byte < hi
                });
                if repeats {
                    if let Some((ty, value)) = &prev {
                        for d in mine {
                            d.declared_type.clone_from(ty);
                            d.value_path.clone_from(value);
                        }
                    }
                } else if let Some(d) = mine.into_iter().next() {
                    prev = Some((d.declared_type.clone(), d.value_path.clone()));
                }
            }
        }
    }
    if rust {
        rust_impl_bounds(root, src, &mut facts.defs);
    }
    let hoisted = add_blocks(&mut facts.defs, blocks, &invoked);
    locals.retain(|l| !hoisted.iter().any(|(name, at)| *at == l.byte && *name == l.name));
    let defs = &facts.defs;
    // `subject { conn }`, `let(:conn) { … }`: the call that declares a
    // callable is no use of a name
    let declaring: std::collections::HashSet<usize> = defs
        .iter()
        .filter(|d| d.extra && d.kind.is_callable() && d.params == Some(0))
        .map(|d| d.start_byte)
        .collect();
    if !declaring.is_empty() {
        refs.retain(|r| !(r.path.len() == 1 && declaring.contains(&r.byte)));
    }
    // what a Rust macro's arguments read and write (`assert_eq!(c.n, 1)`):
    // the same walk on the arguments read as an expression
    for mac in &macros {
        state.add_uses(macro_state_uses(*mac, src));
    }
    refs.extend(state.finish(defs, &imports, m.needs_import(), |bytes| {
        innermost_where(defs, bytes, |d| !d.misread)
    }));
    // `assert_eq!(handle_count(&pool), 2)`: the grammar gives a macro's
    // arguments as tokens; read as expressions they are calls like any other
    for mac in macros {
        let (found, bound) = macro_refs(m, mac, src, macro_depth);
        refs.extend(found);
        locals.extend(bound);
    }
    bind_closure_params(&closures, &mut refs, &mut locals);
    facts.receivers = bind_receivers(&receivers, &mut refs);
    // what runs on another thread, under a lock or in unsafe code, and the
    // synchronization each state's declaration writes
    if reads_sync {
        // (a callable whose closure parameter runs under its own lock)
        for from in conc.closure_lockers() {
            if let Some(d) = facts
                .defs
                .iter_mut()
                .filter(|d| d.kind.is_callable() && d.start_byte <= from && from < d.end_byte)
                .max_by_key(|d| d.start_byte)
            {
                d.rare_mut().locks_closure = true;
            }
        }
        // (a callable that gives back only new objects)
        for from in conc.returns_new() {
            if let Some(d) = facts
                .defs
                .iter_mut()
                .filter(|d| d.kind.is_callable() && d.start_byte <= from && from < d.end_byte)
                .max_by_key(|d| d.start_byte)
            {
                d.rare_mut().returns_new = true;
            }
        }
        facts.closure_args = conc.closure_args;
        facts.sync_ranges = conc.ranges;
        for d in facts.defs.iter_mut().filter(|d| d.kind.is_state()) {
            let Some(node) = root.descendant_for_byte_range(d.start_byte, d.end_byte) else {
                continue;
            };
            let (sync, guarded) =
                crate::concurrency::sync_of(crate::concurrency::declaration_of(node), src);
            // (a Swift actor's property: isolated, one task at a time)
            let sync = sync.or_else(|| {
                (facts.lang == Some(crate::lang::Lang::Swift)
                    && crate::concurrency::actor_isolated(node, src))
                .then_some("actor")
            });
            if sync.is_some() || guarded.is_some() {
                let r = d.rare_mut();
                r.sync = sync.map(str::to_string);
                r.guarded_by = guarded;
            }
        }
    }
    // the innermost definition around each use (a sweep: defs are in source
    // pre-order, so a stack of open ranges is the chain of ancestors)
    assign_defs(&facts.defs, &mut refs);
    assign_local_defs(&facts.defs, &mut locals);
    let bytes: Vec<usize> = resources.iter().map(|r| r.byte).collect();
    for (r, d) in resources.iter_mut().zip(homes(&facts.defs, &bytes)) {
        r.from_def = d;
    }
    facts.resources = resources;
    let bytes: Vec<usize> = facts.slots.iter().map(|s| s.byte).collect();
    for (s, d) in facts.slots.iter_mut().zip(homes(&facts.defs, &bytes)) {
        s.from_def = d;
    }
    // `const pick: Picker = () => …`: the name is the function it declares,
    // a definition of the scope; the type written beside it makes no local
    // that would hide it where it is passed as a value
    {
        let defs = &facts.defs;
        locals.retain(|l| {
            l.field
                || !function_decls.contains(&l.byte)
                || !defs.iter().any(|d| {
                    d.kind.is_callable()
                        && !d.block
                        && !d.misread
                        && d.name == l.name
                        && d.parent == l.from_def
                })
        });
    }
    // (`global counter` in a function: `counter = …` there is the module's)
    if !outer_names.is_empty() {
        let bytes: Vec<usize> = outer_names.iter().map(|(b, _)| *b).collect();
        let named: Vec<(Option<usize>, String)> = homes(&facts.defs, &bytes)
            .into_iter()
            .zip(outer_names.iter().map(|(_, n)| n.clone()))
            .collect();
        locals.retain(|l| l.field || !named.iter().any(|(d, n)| *d == l.from_def && *n == l.name));
    }
    // one per (definition, name, field): a declared type over a guessed one
    locals.retain(|l| {
        !matches!(l.path.as_slice(), [t] if t == "var" || t == "auto" || t == "let")
            || (facts.lang == Some(crate::lang::Lang::CSharp) && l.path == ["var"])
    });
    locals.sort_by(|a, b| {
        (a.from_def, &a.name, !a.field, a.assigned, a.until, !a.declared).cmp(&(
            b.from_def,
            &b.name,
            !b.field,
            b.assigned,
            b.until,
            !b.declared,
        ))
    });
    // (Rust declares a name again in the scope it is in, `let r = a(); let r
    // = b();`, and in each arm of a `match`: every one is kept, and a use
    // has the one declared last before it, `Project::local_in_force`)
    // (and a name declared in two blocks is two locals: `if (a) { const x =
    // new A() } else { const x = new B() }`; an assignment's hint is never
    // one beside a declaration)
    // (Python: a field and a local of one name are two names, `self.request
    // = request` in `__init__(self, request: Request)`: the field never takes
    // the parameter's place)
    let redeclares = facts.lang == Some(crate::lang::Lang::Rust);
    // (Go: an `else if` init declares the name again in a block that ends
    // where the first one's does: two blocks, two locals)
    let go_blocks = facts.lang == Some(crate::lang::Lang::Go);
    let apart = facts.lang == Some(crate::lang::Lang::Python);
    // (TypeScript: a name a condition narrows is a local of its own over the
    // code the condition guards, beside the declaration)
    let narrowed = |l: &Local| {
        l.path.last().is_some_and(|s| s == NARROWED || s == ASSERTED || s == REASSIGNED)
    };
    locals.dedup_by(|b, a| {
        a.from_def == b.from_def
            && a.name == b.name
            && !narrowed(a)
            && !narrowed(b)
            && !(apart && a.field != b.field)
            && !(redeclares && !a.field && !b.field)
            && (a.field || b.field || b.assigned || a.until == b.until)
            && !(go_blocks && a.scope != 0 && b.scope != 0 && a.scope != b.scope)
    });
    // (Elixir's `alias`, `import`, `require` and `use` are expanded where
    // the module is compiled, a function's own included: none runs later)
    let compiled = facts.lang == Some(crate::lang::Lang::Elixir);
    for imp in imports.iter_mut() {
        if !compiled && imp.runs == Runs::ModuleLevel && inside_callable(&facts.defs, imp.byte) {
            imp.runs = Runs::Deferred;
        }
    }
    // an implicit member in an argument: the call it is an argument of, by
    // its place among the references (the node's byte until here)
    let at: HashMap<usize, u32> = refs
        .iter()
        .enumerate()
        .filter(|(_, r)| matches!(r.kind, RefKind::Call | RefKind::New))
        .map(|(i, r)| (r.byte, i as u32))
        .collect();
    for r in refs.iter_mut() {
        let Some(rare) = r.rare.as_deref_mut() else { continue };
        if let Some(Implicit::Arg { call, .. }) = &mut rare.implicit {
            match at.get(&(*call as usize)) {
                Some(i) => *call = *i,
                None => rare.implicit = None,
            }
        }
    }
    refs.retain(|r| r.path.first().is_none_or(|h| h != IMPLICIT) || r.rare().implicit.is_some());
    // JS / TS `const o = { repo: new Repo() }; o.repo.find()`, `this.repo`
    // in a method of the literal: the property is what is written for it
    if ecma {
        let literals = object_literals(root, src);
        if !literals.is_empty() {
            // (a property read with nothing after it is the literal's own:
            // only what is asked of it is the value's)
            // `t[0]` of a tuple: the index is the key (`#0`)
            let tuples = literals
                .iter()
                .any(|l| l.entries.first().is_some_and(|(k, _)| k.as_deref() == Some("#0")));
            let indexed = |path: &[String], byte: usize| -> Option<Vec<String>> {
                if !tuples || path.get(1).is_none_or(|s| s != ELEMENT) {
                    return None;
                }
                let id = root.descendant_for_byte_range(byte, byte)?;
                if id.kind_str() != "identifier" || text(id, src) != path[0] {
                    return None;
                }
                let sub = id.parent().filter(|s| {
                    s.kind_str() == "subscript_expression"
                        && s.by_field("object").is_some_and(|o| o.id() == id.id())
                })?;
                let index = sub.by_field("index").filter(|i| i.kind_str() == "number")?;
                let mut p = path.to_vec();
                p[1] = format!("#{}", text(index, src));
                Some(p)
            };
            for r in refs.iter_mut().filter(|r| r.path.len() >= 2) {
                let keyed = indexed(&r.path, r.byte);
                let path = keyed.as_deref().unwrap_or(&r.path);
                if let Some(p) = through_literal(
                    &literals,
                    path,
                    r.byte,
                    (r.path.len() == 2).then_some(r.kind == RefKind::Call),
                ) {
                    r.path = p;
                }
            }
            for l in locals.iter_mut().filter(|l| !l.field) {
                if let Some(p) = through_literal(&literals, &l.path, l.byte, None) {
                    l.path = p;
                }
            }
        }
    }
    facts.refs = refs;
    facts.imports = imports;
    facts.locals = locals;
}

/// The last segment of the path of a local a TypeScript condition narrows
/// (`if (x instanceof Repo)`: `[Repo, "[is]"]`; `if (isRepo(x))`: `[isRepo,
/// "()", "[is]"]`, a type only when `isRepo`'s result is a predicate on the
/// parameter it is given).
pub const NARROWED: &str = "[is]";
/// The same for an assertion function called as a statement
/// (`assertRepo(x);`: `[assertRepo, "()", "[asserts]"]`).
pub const ASSERTED: &str = "[asserts]";
/// The same for a local assigned again (`x = new Repo();`: `[Repo, "()",
/// "[=]"]`), from the assignment to the end of its block.
pub const REASSIGNED: &str = "[=]";

/// The predicate a TypeScript function's result is (`x is Repo`: `is x`,
/// `asserts x is Repo`: `asserts x`); never one on `this`.
fn ts_predicate(n: Node, src: &[u8]) -> Option<String> {
    let r = n.by_field("return_type")?;
    let mut stack = kids(r);
    let mut asserts = r.kind_str() == "asserts_annotation";
    while let Some(c) = stack.pop() {
        match c.kind_str() {
            "asserts" => {
                asserts = true;
                stack.extend(kids(c));
            }
            "type_predicate" => {
                let name = c.by_field("name").filter(|x| x.kind_str() == "identifier")?;
                c.by_field("type")?;
                let word = if asserts { "asserts" } else { "is" };
                return Some(format!("{word} {}", text(name, src)));
            }
            _ => {}
        }
    }
    None
}

/// What a TypeScript condition says of a name: `x instanceof Repo` (the
/// type, written), `isRepo(x)` (the call's path, which the resolver types
/// by the predicate). With whether it is negated (`!(…)`).
fn ts_narrowed_by(c: Node, src: &[u8]) -> Option<(String, Vec<String>, bool, bool)> {
    let mut c = c;
    let mut negated = false;
    loop {
        match c.kind_str() {
            "parenthesized_expression" => c = kids(c).into_iter().find(|x| x.is_named())?,
            "unary_expression" if c.by_field("operator").is_some_and(|o| text(o, src) == "!") => {
                negated = !negated;
                c = c.by_field("argument")?;
            }
            _ => break,
        }
    }
    match c.kind_str() {
        "binary_expression"
            if c.by_field("operator").is_some_and(|o| text(o, src) == "instanceof") =>
        {
            let left = c.by_field("left").filter(|l| l.kind_str() == "identifier")?;
            let mut ty = path_of(c.by_field("right")?, src)?;
            if ty.first().is_none_or(|h| h == UNKNOWN) {
                return None;
            }
            ty.push(NARROWED.to_string());
            Some((text(left, src), ty, true, negated))
        }
        "call_expression" => {
            let mut path = path_of(c.by_field("function")?, src)?;
            if path.first().is_none_or(|h| h == UNKNOWN) {
                return None;
            }
            let first = kids(c.by_field("arguments")?).into_iter().find(|a| a.is_named())?;
            if first.kind_str() != "identifier" {
                return None;
            }
            path.push("()".to_string());
            path.push(NARROWED.to_string());
            Some((text(first, src), path, false, negated))
        }
        _ => None,
    }
}

/// Whether a statement never ends normally (`return`, `throw`, `break`,
/// `continue`, or a block whose last statement is one).
fn ts_exits(n: Node) -> bool {
    match n.kind_str() {
        "return_statement" | "throw_statement" | "break_statement" | "continue_statement" => true,
        "statement_block" => kids(n).into_iter().next_back().is_some_and(ts_exits),
        _ => false,
    }
}

/// Kotlin's smart casts (the specification's "Smart casts"): a name a
/// condition checks with `is` is of that type where the check holds. `if (x
/// is T) { … }` over the branch; `if (x !is T) return` over the `else` and,
/// when the branch cannot end normally, the rest of the block; `x is T && …`
/// over the right side; `when (x) { is T -> … }` (or `when (val v = …)`,
/// or `when { x is T -> … }`) over the entry's body; a statement `x as T`
/// over the rest of the block; and `x = T()` (an assignment statement) over
/// the rest of the block, as TypeScript's narrowing is (`NARROWED`,
/// `REASSIGNED`).
fn kotlin_narrowing(n: Node, src: &[u8], anc: &[Node]) -> Vec<Bound> {
    let mut out: Vec<Bound> = Vec::new();
    // `x is T` (and whether it is `!is`) → (x, [T, "[is]"])
    let checked = |c: Node| -> Option<(String, Vec<String>, bool)> {
        let mut c = c;
        while c.kind_str() == "parenthesized_expression" {
            c = kids(c).into_iter().find(|x| x.is_named())?;
        }
        if c.kind_str() != "check_expression" {
            return None;
        }
        let mut cursor = c.walk();
        let tokens: Vec<String> = c
            .children(&mut cursor)
            .filter(|x| !x.is_named())
            .map(|x| x.kind_str().to_string())
            .collect();
        if !tokens.iter().any(|t| t == "is") {
            return None;
        }
        let negated = tokens.iter().any(|t| t == "!" || t == "!is");
        let parts = kids(c);
        // (`this is Circle`: the receiver, written `self` in paths)
        let name = parts.first().and_then(|x| match x.kind_str() {
            "simple_identifier" => Some(text(*x, src)),
            "this_expression" if text(*x, src) == "this" => Some("self".to_string()),
            // (`h.item is Repo`: a stable property, named `h.item`; the walk
            // reads it after `h`, `item`)
            "navigation_expression" => {
                let ks = kids(*x);
                let head = ks.first().filter(|k| k.kind_str() == "simple_identifier")?;
                let suffix = ks.get(1).filter(|k| k.kind_str() == "navigation_suffix")?;
                let member = kids(*suffix)
                    .into_iter()
                    .find(|k| k.kind_str() == "simple_identifier")
                    .filter(|_| text(*suffix, src).starts_with('.'))?;
                (ks.len() == 2).then(|| format!("{}.{}", text(*head, src), text(member, src)))
            }
            _ => None,
        })?;
        let mut ty = path_of(*parts.last()?, src)?;
        if ty.first().is_none_or(|h| h == UNKNOWN) {
            return None;
        }
        ty.push(NARROWED.to_string());
        Some((name, ty, negated))
    };
    // the statements a statement is one of, to the end of their block
    let rest = |stmt: Node| -> Option<(usize, usize)> {
        let block = anc.last().filter(|a| a.kind_str() == "statements")?;
        Some((stmt.end_byte(), block.end_byte()))
    };
    let exits = |b: Node| -> bool {
        let mut b = b;
        loop {
            match b.kind_str() {
                "control_structure_body" | "statements" => {
                    match kids(b).into_iter().rfind(|x| x.is_named()) {
                        Some(x) => b = x,
                        None => return false,
                    }
                }
                // `error("…")`, `TODO()`, or a function of the file declared
                // to return `Nothing`
                "call_expression" => {
                    let Some(callee) = kids(b)
                        .into_iter()
                        .next()
                        .filter(|c| c.kind_str() == "simple_identifier")
                        .map(|c| text(c, src))
                    else {
                        return false;
                    };
                    return matches!(callee.as_str(), "error" | "TODO")
                        || anc.first().is_some_and(|root| {
                            kids(*root).into_iter().any(|d| {
                                d.kind_str() == "function_declaration"
                                    && kids(d).into_iter().any(|c| {
                                        c.kind_str() == "simple_identifier"
                                            && text(c, src) == callee
                                    })
                                    && kids(d).into_iter().any(|c| {
                                        c.kind_str() == "user_type" && text(c, src) == "Nothing"
                                    })
                            })
                        });
                }
                "jump_expression" => {
                    let mut cursor = b.walk();
                    let word = b
                        .children(&mut cursor)
                        .find(|x| !x.is_named())
                        .map(|x| x.kind_str().to_string());
                    return matches!(
                        word.as_deref(),
                        Some("return" | "throw" | "break" | "continue")
                    ) || text(b, src).starts_with("return")
                        || text(b, src).starts_with("throw");
                }
                _ => return false,
            }
        }
    };
    // `x is A && x is B`: every positive check of a conjunction, one type
    // per name, the others after it as `[&B]`
    let conjoined = |c: Node| -> Option<(String, Vec<String>, bool)> {
        let mut c = c;
        while c.kind_str() == "parenthesized_expression" {
            c = kids(c).into_iter().find(|x| x.is_named())?;
        }
        if c.kind_str() != "conjunction_expression" {
            return checked(c);
        }
        let mut found: Vec<(String, Vec<String>)> = Vec::new();
        let mut stack = vec![c];
        while let Some(x) = stack.pop() {
            if x.kind_str() == "conjunction_expression" {
                stack.extend(kids(x).into_iter().rev());
            } else if let Some((name, mut ty, false)) = checked(x) {
                ty.pop();
                found.push((name, ty));
            }
        }
        let (name, mut ty) = found.first().cloned()?;
        for (other, more) in &found[1..] {
            if *other == name {
                ty.push(intersected(&more.join(".")));
            }
        }
        ty.push(NARROWED.to_string());
        Some((name, ty, false))
    };
    match n.kind_str() {
        "if_expression" => {
            let parts = kids(n);
            let Some((name, ty, negated)) = parts.first().and_then(|c| conjoined(*c)) else {
                return out;
            };
            let bodies: Vec<Node> = parts
                .iter()
                .copied()
                .filter(|x| x.kind_str() == "control_structure_body")
                .collect();
            if !negated {
                if let Some(t) = bodies.first() {
                    out.push((name, ty, true, Some((t.start_byte(), t.end_byte()))));
                }
                return out;
            }
            if let Some(e) = bodies.get(1) {
                out.push((name.clone(), ty.clone(), true, Some((e.start_byte(), e.end_byte()))));
            }
            if let (Some(t), Some(range)) = (bodies.first(), rest(n)) {
                if exits(*t) {
                    out.push((name, ty, true, Some(range)));
                }
            }
        }
        // `require(x is Repo)`, `check(…)`, `assert(…)` as a statement: x is
        // a Repo for the rest of the block (their contracts)
        "call_expression" => {
            let parts = kids(n);
            let callee = parts.first().filter(|c| c.kind_str() == "simple_identifier");
            if !callee
                .is_some_and(|c| matches!(text(*c, src).as_str(), "require" | "check" | "assert"))
            {
                return out;
            }
            let arg = parts
                .get(1)
                .filter(|c| c.kind_str() == "call_suffix")
                .and_then(|c| kids(*c).into_iter().find(|x| x.kind_str() == "value_arguments"))
                .map(kids)
                .filter(|args| args.len() == 1)
                .and_then(|args| kids(args[0]).into_iter().last());
            if let (Some((name, ty, false)), Some(range)) = (arg.and_then(conjoined), rest(n)) {
                out.push((name, ty, true, Some(range)));
            }
        }
        "conjunction_expression" => {
            let parts = kids(n);
            if let (Some((name, ty, false)), Some(right)) =
                (parts.first().and_then(|c| checked(*c)), parts.get(1))
            {
                out.push((name, ty, true, Some((right.start_byte(), right.end_byte()))));
            }
        }
        "when_expression" => {
            let parts = kids(n);
            // the subject's name: `when (x)`, `when (val v = …)`
            let subject = parts.iter().find(|x| x.kind_str() == "when_subject").and_then(|s| {
                let ks = kids(*s);
                ks.iter()
                    .find(|x| x.kind_str() == "variable_declaration")
                    .and_then(|v| {
                        kids(*v).into_iter().find(|x| x.kind_str() == "simple_identifier")
                    })
                    .or_else(|| ks.first().copied().filter(|x| x.kind_str() == "simple_identifier"))
                    .map(|x| text(x, src))
            });
            for entry in parts.iter().filter(|x| x.kind_str() == "when_entry") {
                let ks = kids(*entry);
                let Some(body) = ks.iter().find(|x| x.kind_str() == "control_structure_body")
                else {
                    continue;
                };
                let conds: Vec<Node> =
                    ks.iter().copied().filter(|x| x.kind_str() == "when_condition").collect();
                if conds.len() != 1 {
                    continue;
                }
                let inner = kids(conds[0]).into_iter().next();
                let found = match inner {
                    Some(t) if t.kind_str() == "type_test" => {
                        let mut cursor = t.walk();
                        let negated = t
                            .children(&mut cursor)
                            .any(|x| !x.is_named() && matches!(x.kind_str(), "!" | "!is"));
                        let ty = kids(t).into_iter().last().and_then(|x| path_of(x, src));
                        match (subject.clone(), ty) {
                            (Some(name), Some(mut ty))
                                if !negated && ty.first().is_some_and(|h| h != UNKNOWN) =>
                            {
                                ty.push(NARROWED.to_string());
                                Some((name, ty))
                            }
                            _ => None,
                        }
                    }
                    Some(c) if subject.is_none() => match checked(c) {
                        Some((name, ty, false)) => Some((name, ty)),
                        _ => None,
                    },
                    _ => None,
                };
                if let Some((name, ty)) = found {
                    out.push((name, ty, true, Some((body.start_byte(), body.end_byte()))));
                }
            }
        }
        "as_expression" => {
            let parts = kids(n);
            let mut cursor = n.walk();
            let safe = n.children(&mut cursor).any(|x| x.kind_str() == "as?");
            let name = parts.first().filter(|x| x.kind_str() == "simple_identifier");
            let ty = parts.last().and_then(|t| path_of(*t, src));
            if let (false, Some(name), Some(mut ty), Some(range)) = (safe, name, ty, rest(n)) {
                if ty.first().is_some_and(|h| h != UNKNOWN) {
                    ty.push(NARROWED.to_string());
                    out.push((text(*name, src), ty, true, Some(range)));
                }
            }
        }
        "assignment" => {
            let parts = kids(n);
            let mut cursor = n.walk();
            let plain = n.children(&mut cursor).any(|x| !x.is_named() && x.kind_str() == "=");
            let target = parts
                .first()
                .filter(|t| t.kind_str() == "directly_assignable_expression")
                .map(|t| kids(*t))
                .filter(|ks| ks.len() == 1 && ks[0].kind_str() == "simple_identifier")
                .map(|ks| text(ks[0], src));
            let value = parts
                .get(1)
                .and_then(|v| value_type(*v, src))
                .filter(|p| p.first().is_some_and(|h| h != UNKNOWN));
            if let (true, Some(name), Some(mut path), Some(range)) = (plain, target, value, rest(n))
            {
                path.push(REASSIGNED.to_string());
                out.push((name, path, false, Some(range)));
            }
        }
        _ => {}
    }
    out
}

/// TypeScript's narrowing of a name (the handbook's "Narrowing"): a local of
/// the narrowed type over the code a condition guards. `if (x instanceof
/// Repo) { … }` and `if (isRepo(x)) { … }` narrow x in the `then` branch;
/// negated, in the `else` branch and, when the `then` branch never ends
/// normally, in the rest of the block (`if (!(x instanceof Repo)) return`);
/// `assertRepo(x);` from the statement on.
fn ts_narrowing(n: Node, src: &[u8], anc: &[Node]) -> Vec<Bound> {
    let mut out: Vec<Bound> = Vec::new();
    let block = anc.last().filter(|a| a.kind_str() == "statement_block");
    if n.kind_str() == "expression_statement" {
        // `x = new Repo();`: x is what it is assigned until the block ends
        if let Some(a) = kids(n).into_iter().find(|c| c.kind_str() == "assignment_expression") {
            let left = a.by_field("left").filter(|l| l.kind_str() == "identifier");
            let path = a
                .by_field("right")
                .and_then(|v| value_type(v, src))
                .filter(|p| p.first().is_some_and(|h| h != UNKNOWN));
            if let (Some(block), Some(left), Some(mut path)) = (block, left, path) {
                path.push(REASSIGNED.to_string());
                out.push((text(left, src), path, false, Some((n.end_byte(), block.end_byte()))));
            }
            return out;
        }
        let Some(call) = kids(n).into_iter().find(|c| c.kind_str() == "call_expression") else {
            return out;
        };
        let (Some(block), Some((name, mut path, false, false))) =
            (block, ts_narrowed_by(call, src))
        else {
            return out;
        };
        if let Some(last) = path.last_mut() {
            *last = ASSERTED.to_string();
        }
        out.push((name, path, false, Some((n.end_byte(), block.end_byte()))));
        return out;
    }
    let Some((name, path, declared, negated)) =
        n.by_field("condition").and_then(|c| ts_narrowed_by(c, src))
    else {
        return out;
    };
    let then = n.by_field("consequence");
    let otherwise = n.by_field("alternative");
    if !negated {
        if let Some(t) = then {
            out.push((name, path, declared, Some((t.start_byte(), t.end_byte()))));
        }
        return out;
    }
    if let Some(e) = otherwise {
        out.push((name.clone(), path.clone(), declared, Some((e.start_byte(), e.end_byte()))));
    }
    if let (Some(t), Some(block)) = (then, block) {
        if ts_exits(t) {
            out.push((name, path, declared, Some((n.end_byte(), block.end_byte()))));
        }
    }
    out
}

/// A JS / TS object literal: what each property is written as.
struct ObjectLiteral {
    /// The `const` it is the value of, from the end of its declaration to
    /// the end of the block it is declared in.
    name: Option<(String, usize, usize)>,
    /// `key: value` (the value's path, if it has one) and `...spread`, in
    /// the order written.
    entries: Vec<(Option<String>, Option<Vec<String>>)>,
    /// The methods of the literal, where `this` is the literal.
    methods: Vec<(usize, usize)>,
}

fn object_literals(root: Node, src: &[u8]) -> Vec<ObjectLiteral> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        stack.extend(kids(n));
        // `t: typeof handlers`: what is asked of t is asked of handlers (an
        // entry with no key: a spread of the whole value)
        if matches!(n.kind_str(), "required_parameter" | "optional_parameter") {
            let pname = n.by_field("pattern").filter(|p| p.kind_str() == "identifier");
            let queried = n
                .by_field("type")
                .and_then(|t| kids(t).into_iter().find(|c| c.is_named()))
                .filter(|t| t.kind_str() == "type_query")
                .and_then(|q| kids(q).into_iter().find(|c| c.is_named()))
                .filter(|x| x.kind_str() == "identifier");
            let body = n.parent().and_then(|ps| ps.parent());
            if let (Some(pname), Some(x), Some(body)) = (pname, queried, body) {
                out.push(ObjectLiteral {
                    name: Some((text(pname, src), n.end_byte(), body.end_byte())),
                    entries: vec![(None, Some(vec![text(x, src)]))],
                    methods: Vec::new(),
                });
                continue;
            }
        }
        // `t: [Repo, Other]`: `t[0]` is an instance of the first element's
        // type (the entries are keyed `#0`, `#1`, …)
        if matches!(n.kind_str(), "required_parameter" | "optional_parameter") {
            let pname = n.by_field("pattern").filter(|p| p.kind_str() == "identifier");
            let ty = n
                .by_field("type")
                .and_then(|t| kids(t).into_iter().find(|c| c.is_named()))
                .filter(|t| t.kind_str() == "tuple_type");
            let body = n.parent().and_then(|ps| ps.parent());
            if let (Some(pname), Some(ty), Some(body)) = (pname, ty, body) {
                let entries = kids(ty)
                    .into_iter()
                    .filter(|c| c.is_named() && !is_comment(c))
                    .enumerate()
                    .map(|(i, c)| {
                        let path = (!matches!(c.kind_str(), "rest_type" | "optional_type"))
                            .then(|| first_type(c, src))
                            .flatten()
                            .map(|mut t| {
                                t.push("()".to_string());
                                t
                            });
                        (Some(format!("#{i}")), path)
                    })
                    .collect();
                out.push(ObjectLiteral {
                    name: Some((text(pname, src), n.end_byte(), body.end_byte())),
                    entries,
                    methods: Vec::new(),
                });
                continue;
            }
        }
        // `o: { a: A; b: B }`: a parameter of an object type is an instance
        // of what each property is written with
        if matches!(n.kind_str(), "required_parameter" | "optional_parameter") {
            let pname = n.by_field("pattern").filter(|p| p.kind_str() == "identifier");
            let ty = n
                .by_field("type")
                .and_then(|t| kids(t).into_iter().find(|c| c.is_named()))
                .filter(|t| t.kind_str() == "object_type");
            let body = n.parent().and_then(|ps| ps.parent());
            if let (Some(pname), Some(ty), Some(body)) = (pname, ty, body) {
                let mut entries = Vec::new();
                for c in kids(ty) {
                    let Some(key) = c
                        .by_field("name")
                        .filter(|k| k.kind_str() == "property_identifier")
                        .map(|k| text(k, src))
                    else {
                        continue;
                    };
                    let path = (c.kind_str() == "property_signature")
                        .then(|| c.by_field("type").and_then(|t| first_type(t, src)))
                        .flatten()
                        .map(|mut t| {
                            t.push("()".to_string());
                            t
                        });
                    entries.push((Some(key), path));
                }
                out.push(ObjectLiteral {
                    name: Some((text(pname, src), n.end_byte(), body.end_byte())),
                    entries,
                    methods: Vec::new(),
                });
            }
            continue;
        }
        if n.kind_str() != "object" {
            continue;
        }
        let mut entries = Vec::new();
        let mut methods = Vec::new();
        for c in kids(n) {
            match c.kind_str() {
                "pair" => {
                    let key = c
                        .by_field("key")
                        .filter(|k| k.kind_str() == "property_identifier")
                        .map(|k| text(k, src));
                    let Some(key) = key else { continue };
                    let value = c.by_field("value");
                    if value
                        .is_some_and(|v| matches!(v.kind_str(), "function_expression" | "function"))
                    {
                        if let Some(v) = value {
                            methods.push((v.start_byte(), v.end_byte()));
                        }
                        entries.push((Some(key), None));
                        continue;
                    }
                    let path = value
                        .and_then(|v| value_type(v, src))
                        .filter(|p| p.first().is_some_and(|h| h != UNKNOWN));
                    entries.push((Some(key), path));
                }
                "shorthand_property_identifier" => {
                    let name = text(c, src);
                    entries.push((Some(name.clone()), Some(vec![name])));
                }
                "spread_element" => {
                    let path = kids(c)
                        .into_iter()
                        .find(|x| x.is_named())
                        .and_then(|v| value_type(v, src))
                        .filter(|p| p.first().is_some_and(|h| h != UNKNOWN));
                    entries.push((None, path));
                }
                "method_definition" => {
                    if let Some(name) = c.by_field("name").map(|k| text(k, src)) {
                        entries.push((Some(name), None));
                    }
                    methods.push((c.start_byte(), c.end_byte()));
                }
                _ => {}
            }
        }
        let name = n
            .parent()
            .filter(|d| {
                d.kind_str() == "variable_declarator"
                    && d.by_field("value").is_some_and(|v| v.id() == n.id())
            })
            .and_then(|d| {
                let decl = d.parent().filter(|l| {
                    l.kind_str() == "lexical_declaration"
                        && crate::generic::all_kids(*l).iter().any(|c| c.kind_str() == "const")
                })?;
                let name = d.by_field("name").filter(|x| x.kind_str() == "identifier")?;
                let block = decl
                    .parent()
                    .filter(|b| b.kind_str() == "export_statement")
                    .and_then(|e| e.parent())
                    .or_else(|| decl.parent())?;
                Some((text(name, src), d.end_byte(), block.end_byte()))
            });
        out.push(ObjectLiteral { name, entries, methods });
    }
    out
}

/// `o.repo…` (or `this.repo…` in a method of the literal) written at `byte`:
/// the path of what the literal writes for `repo`, and the rest after it.
/// With `spread_only`, only a property a spread gives (the property itself
/// is then the spread value's).
fn through_literal(
    literals: &[ObjectLiteral],
    path: &[String],
    byte: usize,
    // Some: only a spread answers (Some(true): a call, which an entry
    // that is a bare name answers too)
    spread_only: Option<bool>,
) -> Option<Vec<String>> {
    let (head, rest) = path.split_first()?;
    let key = rest.first()?;
    let lit = if head == "self" {
        literals
            .iter()
            .filter_map(|l| {
                let (lo, hi) = *l.methods.iter().find(|(lo, hi)| *lo <= byte && byte < *hi)?;
                Some((hi - lo, l))
            })
            .min_by_key(|(len, _)| *len)
            .map(|(_, l)| l)?
    } else {
        literals.iter().find(|l| {
            l.name.as_ref().is_some_and(|(n, from, to)| n == head && *from <= byte && byte < *to)
        })?
    };
    let mut whole = None;
    for (k, value) in lit.entries.iter().rev() {
        match k {
            Some(k) if k == key => {
                // (`const api = { helper }; api.helper()`: a call of an entry
                // that is a bare name calls what the name is)
                let bare = spread_only == Some(true)
                    && value.as_ref().is_some_and(|v| v.len() == 1)
                    && rest.len() == 1;
                if spread_only.is_some() && !bare {
                    return None;
                }
                whole = Some(value.clone()?);
                break;
            }
            None => {
                let mut p = value.clone()?;
                p.push(key.clone());
                whole = Some(p);
                break;
            }
            _ => {}
        }
    }
    let mut whole = whole?;
    whole.extend(rest.iter().skip(1).cloned());
    Some(whole)
}

/// The head of the path of a Swift implicit member expression (`.name`).
pub const IMPLICIT: &str = "[.]";

/// `.status(301)`: the name of an implicit member that is called.
fn implicit_member_call(n: Node, src: &[u8]) -> Option<String> {
    if n.kind_str() != "call_expression" {
        return None;
    }
    let head = kids(n).into_iter().next().filter(|c| c.kind_str() == "prefix_expression")?;
    if src.get(head.start_byte()) != Some(&b'.') {
        return None;
    }
    let target = head.by_field("target")?;
    (target.kind_str() == "simple_identifier").then(|| text(target, src))
}

/// `.body` written where a value is and not called, with the place that types
/// it: what `implicit_place` reads, the other side of `==` / `!=`, the target of
/// an assignment, the value `??` falls back from, or the subject of the
/// `switch` whose `case .body:` it is.
fn implicit_member_value(n: Node, src: &[u8], anc: &[Node]) -> Option<(String, Implicit)> {
    if crate::parse::current() != Some(crate::lang::Lang::Swift) {
        return None;
    }
    let parent = anc.last()?;
    // `case .body:`: the grammar keeps the name, and drops the dot, in a pattern
    if n.kind_str() == "simple_identifier" && parent.kind_str() == "pattern" {
        let entry = anc.iter().rev().nth(2).filter(|e| e.kind_str() == "switch_entry")?;
        let switch = anc.iter().rev().nth(3).filter(|s| s.kind_str() == "switch_statement")?;
        let _ = entry;
        let dot = src[..n.start_byte()].iter().rev().find(|b| !b.is_ascii_whitespace());
        if dot != Some(&b'.') || kids(*parent).len() != 1 {
            return None;
        }
        let subject = switch.by_field("expr")?;
        return Some((text(n, src), Implicit::Value(path_of(subject, src)?)));
    }
    if n.kind_str() != "prefix_expression" || src.get(n.start_byte()) != Some(&b'.') {
        return None;
    }
    let target = n.by_field("target").filter(|t| t.kind_str() == "simple_identifier")?;
    if parent.kind_str() == "call_expression" {
        return None; // `.status(301)`: `implicit_member_call`'s
    }
    let name = text(target, src);
    let other = |field: &str| parent.by_field(field).filter(|o| o.id() != n.id());
    let place = match parent.kind_str() {
        "equality_expression" => {
            let side = other("lhs").or_else(|| other("rhs"))?;
            Implicit::Value(path_of(side, src)?)
        }
        "assignment" => {
            let t = parent.by_field("target")?;
            let t = kids(t).into_iter().next().unwrap_or(t);
            Implicit::Value(path_of(t, src)?)
        }
        "nil_coalescing_expression" => Implicit::Value(path_of(other("value")?, src)?),
        _ => implicit_place(anc, src)?,
    };
    Some((name, place))
}

/// The place an implicit member stands in, which is what types it: an
/// argument of a call (`anc` ends `call_expression`, `call_suffix`,
/// `value_arguments`, `value_argument`), the value of a declaration with a
/// written type, or what a `return` gives.
fn implicit_place(anc: &[Node], src: &[u8]) -> Option<Implicit> {
    let parent = anc.last()?;
    match parent.kind_str() {
        "value_argument" => {
            let list = anc.get(anc.len().checked_sub(2)?)?;
            let call = anc.iter().rev().find(|a| a.kind_str() == "call_expression")?;
            let index = kids(*list)
                .into_iter()
                .filter(|c| c.kind_str() == "value_argument")
                .position(|c| c.id() == parent.id())?;
            let label = parent
                .by_field("name")
                .map(|l| text(l, src).trim_end_matches(':').trim().to_string())
                .filter(|l| !l.is_empty());
            Some(Implicit::Arg {
                call: u32::try_from(call.start_byte()).ok()?,
                index: u8::try_from(index).ok()?,
                label,
            })
        }
        "property_declaration" => written_type(*parent, src).map(Implicit::Typed),
        "control_transfer_statement" => Some(Implicit::Return),
        // `{ .status(1) }`: the one expression of a body is what it returns
        "statements" => {
            let body = anc.get(anc.len().checked_sub(2)?)?;
            (body.kind_str() == "function_body" && kids(*parent).len() == 1)
                .then_some(Implicit::Return)
        }
        _ => None,
    }
}

/// The reads and writes in the arguments of a Rust macro invocation (see
/// `macro_refs`), at their bytes and lines in the file.
fn macro_state_uses(mac: Node, src: &[u8]) -> Vec<RefFact> {
    const PREFIX: &[u8] = b"fn __m(){";
    let Some(tt) = kids(mac).into_iter().find(|c| c.kind_str() == "token_tree") else {
        return Vec::new();
    };
    let tokens = &src[tt.start_byte()..tt.end_byte()];
    if !matches!(tokens.first(), Some(b'(' | b'[')) || tokens.len() > 20_000 {
        return Vec::new();
    }
    let wrapped = [PREFIX, tokens, b";}".as_slice()].concat();
    let Ok(tree) = crate::parse::parse(crate::lang::Lang::Rust, &wrapped, None) else {
        return Vec::new();
    };
    if tree.root_node().has_error() {
        return Vec::new();
    }
    let mut st = crate::state::State::new(false);
    let mut stack: Vec<(Node, usize)> = vec![(tree.root_node(), 0)];
    let mut anc: Vec<Node> = Vec::new();
    while let Some((n, depth)) = stack.pop() {
        anc.truncate(depth);
        st.visit(n, &wrapped, &anc, &[]);
        anc.push(n);
        for c in kids(n).into_iter().rev() {
            stack.push((c, depth + 1));
        }
    }
    let row = tt.start_position().row as u32;
    st.take_uses()
        .into_iter()
        .filter(|u| u.byte >= PREFIX.len())
        .map(|mut u| {
            u.byte = tt.start_byte() + u.byte - PREFIX.len();
            u.line += row;
            u
        })
        .collect()
}

/// The calls and constructions in the arguments of a Rust macro invocation
/// (`assert!(f(x))`, `vec![a(), b()]`, `format!("{}", c.name())`): the token
/// tree is parsed again as an expression, on its own, and what it holds is
/// placed where it stands in the file. Arguments that are no expressions (a
/// `{ … }` body, a pattern, `a => b` arms) parse with an error and are left
/// out, and so is the pattern after the first argument of `matches!`.
fn macro_refs(
    m: &dyn LanguageModule,
    mac: Node,
    src: &[u8],
    depth: usize,
) -> (Vec<RefFact>, Vec<Local>) {
    const PREFIX: &[u8] = b"fn __m(){";
    let none = || (Vec::new(), Vec::new());
    if depth >= 3 {
        return none();
    }
    let Some(tt) = kids(mac).into_iter().find(|c| c.kind_str() == "token_tree") else {
        return none();
    };
    let tokens = &src[tt.start_byte()..tt.end_byte()];
    if !matches!(tokens.first(), Some(b'(' | b'[')) || tokens.len() > 20_000 {
        return none();
    }
    let name = mac
        .by_field("macro")
        .map(|n| text(n, src))
        .unwrap_or_default()
        .rsplit("::")
        .next()
        .unwrap_or_default()
        .to_string();
    // `matches!(value, Pattern)`: only the value is an expression
    let tokens: Vec<u8> = if matches!(name.as_str(), "matches" | "assert_matches") {
        let (mut level, mut cut) = (0usize, None);
        for (i, b) in tokens.iter().enumerate() {
            match b {
                b'(' | b'[' | b'{' => level += 1,
                b')' | b']' | b'}' => level = level.saturating_sub(1),
                b',' if level == 1 => {
                    cut = Some(i);
                    break;
                }
                _ => {}
            }
        }
        match cut {
            Some(i) => [&tokens[..i], b")".as_slice()].concat(),
            None => tokens.to_vec(),
        }
    } else {
        tokens.to_vec()
    };
    let wrapped = [PREFIX, tokens.as_slice(), b";}".as_slice()].concat();
    let Ok(tree) = crate::parse::parse(crate::lang::Lang::Rust, &wrapped, None) else {
        return none();
    };
    if tree.root_node().has_error() {
        return none();
    }
    let mut scratch = FileFacts::new(String::new(), Some(crate::lang::Lang::Rust), false, &wrapped);
    read_at(m, tree.root_node(), &wrapped, &mut scratch, depth + 1);
    let row = tt.start_position().row as u32;
    let moved = |byte: usize| tt.start_byte() + byte.saturating_sub(PREFIX.len());
    // a closure parameter's `name@byte` names the closure where it is in the
    // file, as one read outside a macro does
    let renamed = |seg: &str| -> String {
        match seg.rsplit_once('@') {
            Some((name, at)) => match at.parse::<usize>() {
                Ok(b) => format!("{name}@{}", moved(b)),
                Err(_) => seg.to_string(),
            },
            None => seg.to_string(),
        }
    };
    // the names the arguments bind — a closure's typed parameters, a `let`
    // in its body — are locals of the definition (or the block) around
    let locals: Vec<Local> = scratch
        .locals
        .into_iter()
        .filter(|l| !l.field && l.byte >= PREFIX.len())
        .map(|mut l| {
            l.name = renamed(&l.name);
            l.path = l.path.iter().map(|s| renamed(s)).collect();
            l.byte = moved(l.byte);
            l.from_def = None;
            l
        })
        .collect();
    let refs = scratch
        .refs
        .into_iter()
        .filter(|r| matches!(r.kind, RefKind::Call | RefKind::New))
        .filter(|r| r.byte >= PREFIX.len())
        .filter(|r| r.rare().implicit.is_none())
        .map(|mut r| {
            r.path = r.path.iter().map(|s| renamed(s)).collect();
            r.byte = moved(r.byte);
            r.line += row;
            r.from_def = None;
            r.recv = None;
            r
        })
        .collect();
    (refs, locals)
}

/// The value node of a declaration: `= …` of an assignment, a declarator, a
/// field or a property.
fn value_node<'t>(node: Node<'t>) -> Option<Node<'t>> {
    ["value", "right", "default_value", "initializer"]
        .iter()
        .find_map(|f| node.by_field(f))
        .or_else(|| {
            // C/C++, Go and Kotlin keep it one level down
            kids(node).into_iter().find_map(|c| {
                c.by_field("value").or_else(|| {
                    (c.kind_str() == "expression_list").then(|| c.named_child(0)).flatten()
                })
            })
        })
        .or_else(|| {
            // Kotlin `val store = Repo()`: what follows the `=`, with no field
            if node.kind_str() != "property_declaration" {
                return None;
            }
            let mut cursor = node.walk();
            let all: Vec<Node> = node.children(&mut cursor).collect();
            let eq = all.iter().position(|c| c.kind_str() == "=")?;
            all.get(eq + 1).copied().filter(|c| c.is_named())
        })
        // Go `var store = &Repo{}`: the first of the values
        .map(|v| match v.kind_str() {
            "expression_list" => v.named_child(0).unwrap_or(v),
            _ => v,
        })
}

/// A short string literal a declaration holds.
fn state_value(node: Node, src: &[u8]) -> Option<String> {
    let v = value_node(node)?;
    if !(v.kind_str().contains("string") || v.kind_str() == "encapsed_string") {
        return None;
    }
    let s = string_value(v, src);
    (s.len() <= 200 && !s.contains('\n')).then_some(s)
}

/// Kotlin's operator conventions (the specification's "Operator
/// overloading"): each expression that calls a function by its operator
/// name, as the path of the receiver and the name, with the number of
/// arguments where it decides. `a + b` is `a.plus(b)`, `a < b`
/// `a.compareTo(b)`, `a == b` `a.equals(b)`, `x in c` `c.contains(x)`,
/// `a..b` `a.rangeTo(b)`, `++a` `a.inc()`, `-a` `a.unaryMinus()`, `a[i]`
/// `a.get(i)`, `a[i] = v` `a.set(i, v)`, `a += b` `a.plusAssign(b)` else
/// `a.plus(b)` (tried in turn: `plusAssign|plus`), `a[i] += v` `a.get(i)`,
/// its `plus` and `a.set(…)`, `for (x in c)` `c.iterator()` with its
/// `hasNext()` and `next()`, `val (a, b) = p` `p.component1()` …, and `val x
/// by d` `d.getValue(…)` (and `setValue` for a `var`). Each is kept only
/// where it resolves to a callable of the operand's type.
fn kotlin_operator_calls<'t>(
    n: Node<'t>,
    src: &[u8],
) -> Vec<(Vec<String>, Option<usize>, Vec<Node<'t>>)> {
    let named = kids(n);
    let token = || {
        let mut cursor = n.walk();
        let found: Vec<String> = n
            .children(&mut cursor)
            .filter(|c| !c.is_named())
            .map(|c| c.kind_str().to_string())
            .collect();
        found
    };
    // (a call's result in the middle of the path is a value: `f() + 1`)
    let known = |p: &Option<Vec<String>>| {
        p.as_ref().is_some_and(|p| {
            p.first().is_some_and(|h| h != UNKNOWN)
                && p.last().is_some_and(|l| l != UNKNOWN || p.len() > 1)
        })
    };
    let on = |x: Option<&Node>, m: &str| -> Option<Vec<String>> {
        let mut p = x.and_then(|l| path_of(*l, src));
        if !known(&p) {
            return None;
        }
        if let Some(p) = p.as_mut() {
            p.push(m.to_string());
        }
        p
    };
    // `a[i]++`: `a.set(i, a.get(i).inc())` (the specification's
    // "Increments and decrements" on an indexing expression)
    let indexed_set = |x: Option<&Node>| -> Option<(Vec<String>, Option<usize>, Vec<Node<'t>>)> {
        let x = x.filter(|x| x.kind_str() == "indexing_expression")?;
        let parts = kids(*x);
        let suffix = parts.get(1).filter(|s| s.kind_str() == "indexing_suffix")?;
        let p = on(parts.first(), "set")?;
        Some((p, Some(kids(*suffix).len() + 1), Vec::new()))
    };
    let mut out: Vec<(Vec<String>, Option<usize>, Vec<Node<'t>>)> = Vec::new();
    // the argument of a binary operator: the operand on the other side
    let right: Vec<Node<'t>> = named.get(1).copied().into_iter().collect();
    let left: Vec<Node<'t>> = named.first().copied().into_iter().collect();
    let ops = token();
    let op = ops.first().cloned().unwrap_or_default();
    match n.kind_str() {
        "additive_expression" | "multiplicative_expression" => {
            let m = match op.as_str() {
                "+" => "plus",
                "-" => "minus",
                "*" => "times",
                "/" => "div",
                "%" => "rem",
                _ => "",
            };
            if !m.is_empty() {
                out.extend(on(named.first(), m).map(|p| (p, Some(1), right.clone())));
            }
        }
        "indexing_expression" => {
            out.extend(on(named.first(), "get").map(|p| (p, None, Vec::new())))
        }
        // `make()(1)`: the `invoke` of what the call gives
        "call_expression" if named.first().is_some_and(|c| c.kind_str() == "call_expression") => {
            out.extend(on(named.first(), "invoke").map(|p| (p, None, Vec::new())))
        }
        "infix_expression" => {
            if let Some(m) = named.get(1).filter(|x| x.kind_str() == "simple_identifier") {
                out.extend(
                    on(named.first(), &text(*m, src))
                        .map(|p| (p, Some(1), named.get(2).copied().into_iter().collect())),
                );
            }
        }
        "comparison_expression" => {
            out.extend(on(named.first(), "compareTo").map(|p| (p, Some(1), right.clone())))
        }
        "equality_expression" if matches!(op.as_str(), "==" | "!=") => {
            out.extend(on(named.first(), "equals").map(|p| (p, Some(1), right.clone())))
        }
        "check_expression" if ops.iter().any(|o| o == "in") => {
            out.extend(on(named.last(), "contains").map(|p| (p, Some(1), left.clone())))
        }
        "range_test" => out.extend(on(named.last(), "contains").map(|p| (p, Some(1), Vec::new()))),
        "range_expression" => {
            let m = if op == "..<" { "rangeUntil" } else { "rangeTo" };
            out.extend(on(named.first(), m).map(|p| (p, Some(1), right.clone())));
        }
        "prefix_expression" => {
            let m = match op.as_str() {
                "++" => "inc",
                "--" => "dec",
                "-" => "unaryMinus",
                "+" => "unaryPlus",
                "!" => "not",
                _ => "",
            };
            if !m.is_empty() {
                out.extend(on(named.last(), m).map(|p| (p, Some(0), Vec::new())));
                out.extend(indexed_set(named.last()));
            }
        }
        "postfix_expression" => {
            let m = match op.as_str() {
                "++" => "inc",
                "--" => "dec",
                _ => "",
            };
            if !m.is_empty() {
                out.extend(on(named.first(), m).map(|p| (p, Some(0), Vec::new())));
                out.extend(indexed_set(named.first()));
            }
        }
        "assignment" => {
            let Some(target) =
                named.first().filter(|t| t.kind_str() == "directly_assignable_expression")
            else {
                return out;
            };
            let parts = kids(*target);
            let indexed = parts.last().filter(|x| x.kind_str() == "indexing_suffix");
            // `a.b` / `a.b[i]` written as a target: its parts, before an index
            let upto = parts.len() - usize::from(indexed.is_some());
            let mut whole: Vec<String> = Vec::new();
            for part in &parts[..upto] {
                match path_of(*part, src) {
                    Some(p) => whole.extend(p),
                    None => return out,
                }
            }
            let whole = Some(whole).filter(|w| !w.is_empty());
            let compound = match op.as_str() {
                "+=" => Some(("plusAssign", "plus")),
                "-=" => Some(("minusAssign", "minus")),
                "*=" => Some(("timesAssign", "times")),
                "/=" => Some(("divAssign", "div")),
                "%=" => Some(("remAssign", "rem")),
                _ => None,
            };
            if let Some(ix) = indexed {
                let n_index = kids(*ix).len();
                let get = whole.clone().filter(|w| known(&Some(w.clone()))).map(|mut w| {
                    w.push("get".into());
                    w
                });
                if let Some(get) = get {
                    if let Some((_, plain)) = compound {
                        let mut value = get.clone();
                        value.push("()".into());
                        value.push(plain.to_string());
                        out.push((get.clone(), Some(n_index), Vec::new()));
                        out.push((value, Some(1), right.clone()));
                    }
                    let mut set = get.clone();
                    if let Some(last) = set.last_mut() {
                        *last = "set".into();
                    }
                    out.push((set, Some(n_index + 1), Vec::new()));
                }
            } else if let Some((assign, plain)) = compound {
                let mut p = whole;
                if known(&p) {
                    if let Some(p) = p.as_mut() {
                        p.push(format!("{assign}|{plain}"));
                    }
                    out.extend(p.map(|p| (p, Some(1), right.clone())));
                }
            }
        }
        "for_statement" => {
            // `for (x in c)`: the expression after `in`
            let mut cursor = n.walk();
            let mut after_in = false;
            let mut iterable = None;
            for c in n.children(&mut cursor) {
                if after_in && c.is_named() {
                    iterable = Some(c);
                    break;
                }
                if !c.is_named() && c.kind_str() == "in" {
                    after_in = true;
                }
            }
            if let Some(iter) = on(iterable.as_ref(), "iterator") {
                let mut it = iter.clone();
                it.push("()".into());
                let mut has = it.clone();
                has.push("hasNext".into());
                it.push("next".into());
                out.push((iter, Some(0), Vec::new()));
                out.push((has, Some(0), Vec::new()));
                out.push((it, Some(0), Vec::new()));
            }
            // `for ((a, b) in c)`: each element's `componentN`
            let of = iterable.and_then(|x| path_of(x, src)).filter(|p| known(&Some(p.clone())));
            let multi = named.iter().find(|c| c.kind_str() == "multi_variable_declaration");
            if let (Some(of), Some(multi)) = (of, multi) {
                for (i, v) in kids(*multi).iter().enumerate() {
                    if v.kind_str() != "variable_declaration" || text(*v, src).trim() == "_" {
                        continue;
                    }
                    let mut p = of.clone();
                    p.push(ITERATED.into());
                    p.push(format!("component{}", i + 1));
                    out.push((p, Some(0), Vec::new()));
                }
            }
        }
        "property_declaration" => {
            if let Some(multi) = named.iter().find(|c| c.kind_str() == "multi_variable_declaration")
            {
                let value = named.iter().skip_while(|c| c.id() != multi.id()).nth(1);
                for (i, v) in kids(*multi).iter().enumerate() {
                    if v.kind_str() != "variable_declaration" || text(*v, src).trim() == "_" {
                        continue;
                    }
                    out.extend(
                        on(value, &format!("component{}", i + 1)).map(|p| (p, Some(0), Vec::new())),
                    );
                }
            }
            if let Some(del) = named.iter().find(|c| c.kind_str() == "property_delegate") {
                let value = kids(*del).into_iter().next();
                out.extend(on(value.as_ref(), "getValue").map(|p| (p, Some(2), Vec::new())));
                let var = named
                    .iter()
                    .any(|c| c.kind_str() == "binding_pattern_kind" && text(*c, src) == "var");
                if var {
                    out.extend(on(value.as_ref(), "setValue").map(|p| (p, Some(3), Vec::new())));
                }
            }
        }
        _ => {}
    }
    out
}

/// The marker that ends a path naming an element of what comes before it.
pub const ELEMENT: &str = "[]";

/// The marker after a path that names a collection of what comes before it
/// (`xs.map { it.owner }` is `xs`, `[]`, `owner`, `[+]`).
pub const MANY: &str = "[+]";

/// The marker that ends a path naming what an iteration over what comes
/// before it gives: an element of a list, nothing known of a map (its
/// entries, or in Python its keys).
pub const ITERATED: &str = "[*]";

/// The marker that ends a path naming the second of the pair an iteration
/// gives: the value of a map's entry, the element beside an index
/// (`withIndex()`, `enumerate()`).
pub const VALUE: &str = "[v]";

/// The marker that ends a path naming the first of the pair an iteration
/// gives: a map's key, an element (`forEach((x, i) => …)`), nothing beside an
/// index.
pub const KEY: &str = "[k]";

/// The marker after a path that names a map from the elements of what
/// precedes it to what each gives (`xs.associateWith { it.owner }`).
pub const MANY_KEYED: &str = "[+=]";

/// A path segment: the wrapper the path named so far is opened (`await x`,
/// Rust `x?`). Nothing to a value that is no wrapper.
pub const OPENED: &str = "[?]";

/// Methods that give a collection of what their lambda gives for each element.
const MAPPING_METHODS: &[&str] = &[
    "map",
    "mapNotNull",
    "flatMap",
    "Select",
    "SelectMany",
    "collect",
    "flat_map",
    "filter_map",
    "compactMap",
    "mapTo",
    "mapIndexedNotNull",
];

/// The path of a collection made of what `each` gives per element of `of`,
/// `var` being the name the element goes by in `each`.
fn mapped(of: &[String], var: &str, each: Vec<String>) -> Option<Vec<String>> {
    if each.first().is_none_or(|h| h == UNKNOWN) || of.first().is_none_or(|h| h == UNKNOWN) {
        return None;
    }
    let mut out = if each[0] == var {
        // a member of the element
        let mut p = of.to_vec();
        p.push(ITERATED.into());
        p.extend(each.into_iter().skip(1));
        p
    } else {
        // something built or called per element: `Bar(it)`
        each
    };
    out.push(MANY.into());
    Some(out)
}

/// PHP's callable written as an array: `[$this, 'handle']` is the method
/// `handle` of the object, `[Foo::class, 'handle']` of `Foo`.
fn php_callable(a: Node, src: &[u8]) -> Option<Vec<String>> {
    let items: Vec<Node> =
        kids(a).into_iter().filter(|c| c.kind_str() == "array_element_initializer").collect();
    let [of, name] = items.as_slice() else { return None };
    let (of, name) = (kids(*of).into_iter().next()?, kids(*name).into_iter().next()?);
    if !matches!(name.kind_str(), "string" | "encapsed_string") {
        return None;
    }
    let name = string_value(name, src);
    let mut p = match of.kind_str() {
        "variable_name" if text(of, src) == "$this" => vec!["self".to_string()],
        "class_constant_access_expression" => {
            let ks = kids(of);
            (ks.len() == 2 && text(ks[1], src) == "class").then(|| path_of(ks[0], src)).flatten()?
        }
        _ => return None,
    };
    let plain = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_');
    plain.then(|| {
        p.push(name);
        p
    })
}

/// A function given by reference: `Item::owner` (Kotlin, Java, Rust) and
/// `this::convert` name what it is; `::Item`, `Item::new` a construction;
/// Swift's `\.owner` a member of each element (an empty head, as Ruby's
/// `&:owner`).
fn referenced(f: Node, src: &[u8]) -> Option<Vec<String>> {
    match f.kind_str() {
        "callable_reference" | "method_reference" => {
            let ks: Vec<Node> = kids(f).into_iter().filter(|c| !is_comment(c)).collect();
            let (last, of) = ks.split_last()?;
            let name = text(*last, src);
            let mut p = Vec::new();
            for c in of {
                p.extend(path_of(*c, src)?);
            }
            if name != "new" {
                p.push(name);
            }
            (!p.is_empty()).then_some(p)
        }
        "key_path_expression" => {
            let names: Vec<String> = kids(f)
                .into_iter()
                .filter(|c| {
                    c.kind_str() == "navigation_suffix" || c.kind_str() == "simple_identifier"
                })
                .filter_map(|c| path_of(c, src))
                .flatten()
                .collect();
            match names.as_slice() {
                [one] => Some(vec![String::new(), one.clone()]),
                _ => None,
            }
        }
        // Rust `map(Part::head)`
        "scoped_identifier" => path_of(f, src).filter(|p| p.len() >= 2),
        // Swift `\.owner`: the key path is the target of a navigation
        "navigation_expression"
            if f.by_field("target").is_some_and(|t| {
                t.kind_str() == "key_path_expression" && t.named_child_count() == 0
            }) =>
        {
            let suffix = f.by_field("suffix")?;
            let name = path_of(suffix, src)?;
            match name.as_slice() {
                [one] => Some(vec![String::new(), one.clone()]),
                _ => None,
            }
        }
        _ => None,
    }
}

/// What a lambda's body gives: its one expression, its last one where the
/// language makes that the value (Kotlin, Ruby, Rust, Scala), or what its
/// `return`s give when they agree.
fn lambda_result(body: Node, src: &[u8]) -> Option<Vec<String>> {
    if let Some(e) = single_expression(body) {
        return path_of(e, src);
    }
    let statements: Vec<Node> = kids(body).into_iter().filter(|c| !is_comment(c)).collect();
    let tail = statements.last().copied().filter(|t| {
        !t.kind_str().ends_with("declaration")
            && !t.kind_str().contains("return")
            && !matches!(
                t.kind_str(),
                "let_declaration" | "expression_statement" | "local_variable_declaration"
            )
            || (t.kind_str() == "expression_statement"
                && matches!(body.kind_str(), "statements" | "block_body" | "body_statement"))
    });
    // the `return`s of the body, not of a lambda inside it
    let mut returned: Vec<Vec<String>> = Vec::new();
    let mut stack: Vec<(Node, usize)> = statements.iter().map(|c| (*c, 0)).collect();
    while let Some((n, depth)) = stack.pop() {
        if is_closure(n.kind_str()) || depth > 6 {
            continue;
        }
        if let Some(v) = returned_value(n, src) {
            returned.push(path_of(v, src)?);
            continue;
        }
        stack.extend(kids(n).into_iter().map(|c| (c, depth + 1)));
    }
    match (returned.first(), tail) {
        (Some(first), _) => returned.iter().all(|r| r == first).then(|| first.clone()),
        (None, Some(t)) => {
            let t = if t.kind_str() == "expression_statement" {
                kids(t).into_iter().last()?
            } else {
                t
            };
            path_of(t, src)
        }
        _ => None,
    }
}

/// Whether `name` is a local a lambda's body declares, and what it is
/// assigned: `Some(Some(path))`, `Some(None)` for a local of no path, `None`
/// for a name the body does not declare.
fn lambda_local(body: Node, name: &str, src: &[u8]) -> Option<Option<Vec<String>>> {
    let mut stack: Vec<(Node, usize)> = kids(body).into_iter().map(|c| (c, 0)).collect();
    while let Some((n, depth)) = stack.pop() {
        if is_closure(n.kind_str()) || depth > 3 {
            continue;
        }
        let declares = matches!(
            n.kind_str(),
            "property_declaration"
                | "let_declaration"
                | "local_variable_declaration"
                | "variable_declaration"
                | "lexical_declaration"
                | "variable_declarator"
                | "short_var_declaration"
                | "assignment"
                | "init_declarator"
        );
        if declares {
            let named = ["name", "pattern", "left", "declarator"]
                .iter()
                .find_map(|f| n.by_field(f))
                .or_else(|| {
                    kids(n).into_iter().find(|c| {
                        matches!(c.kind_str(), "variable_declaration" | "variable_declarator")
                    })
                })
                .and_then(|x| bound_name(x, src));
            if named.as_deref() == Some(name) {
                let value = value_node(n).or_else(|| {
                    // Kotlin `val o = x.owner`: the value beside the declaration
                    kids(n).into_iter().rev().find(|c| {
                        !matches!(c.kind_str(), "variable_declaration" | "binding_pattern_kind")
                            && !c.kind_str().contains("modifier")
                    })
                });
                return Some(value.and_then(|v| path_of(v, src)));
            }
        }
        stack.extend(kids(n).into_iter().map(|c| (c, depth + 1)));
    }
    None
}

/// The one expression a lambda's body is, through the block that holds it.
fn single_expression(body: Node) -> Option<Node> {
    let mut cur = body;
    for _ in 0..6 {
        match cur.kind_str() {
            "statements" | "block" | "statement_block" | "block_body" | "body_statement"
            | "compound_statement" => {
                let ks: Vec<Node> = kids(cur).into_iter().filter(|c| !is_comment(c)).collect();
                match ks.as_slice() {
                    [one] => cur = *one,
                    _ => return None,
                }
            }
            "expression_statement" | "return_statement" | "return" => {
                cur = kids(cur).into_iter().last()?;
            }
            _ => return Some(cur),
        }
    }
    None
}

/// `xs.map { it.owner }`, `xs.map(x => x.owner)`, `xs.map(&:owner)`,
/// `xs.stream().map(x -> x.owner())`: the path of the collection it gives.
fn mapped_call(n: Node, src: &[u8], path: &[String]) -> Option<Vec<String>> {
    let (method, of) = path.split_last()?;
    // Kotlin's scope functions: `x.also { }`, `x.apply { }`, `x.takeIf { }`
    // give x (or null); `x.let { it.owner }` what its lambda gives
    if crate::parse::current() == Some(crate::lang::Lang::Kotlin)
        && !of.is_empty()
        && of[0] != UNKNOWN
        && kids(n).iter().any(|c| c.kind_str() == "call_suffix")
    {
        match method.as_str() {
            "also" | "apply" | "takeIf" | "takeUnless" => return Some(of.to_vec()),
            "let" => {
                let Ok(Some(mut p)) = mapped_path(n, src, of) else { return None };
                if p.last().is_some_and(|x| x == MANY) {
                    p.pop();
                }
                if p.len() > of.len() && p.starts_with(of) && p[of.len()] == ITERATED {
                    p.remove(of.len());
                }
                return Some(p);
            }
            _ => {}
        }
    }
    if !of.is_empty() && matches!(method.as_str(), "fold" | "Aggregate" | "inject" | "reduce") {
        if let Some(init) = fold_value(n, src) {
            return Some(init);
        }
    }
    // `xs.associateWith { it.owner }`: a map from the elements to them
    if method == "associateWith" && !of.is_empty() {
        let mut p = match mapped_by(n, src, of) {
            Mapped::To(p) => p,
            _ => return None,
        };
        if p.last().is_some_and(|s| s == MANY) {
            p.pop();
            p.push(MANY_KEYED.into());
            return Some(p);
        }
        return None;
    }
    if of.is_empty() || !MAPPING_METHODS.contains(&method.as_str()) {
        return None;
    }
    match mapped_by(n, src, of) {
        // a function is given and what it gives has no name: the result is
        // a collection of something unknown, not of the same elements
        Mapped::Unnamed => Some(vec![UNKNOWN.into()]),
        Mapped::To(p) => Some(p),
        Mapped::NoFunction => None,
    }
}

enum Mapped {
    To(Vec<String>),
    Unnamed,
    NoFunction,
}

fn mapped_by(n: Node, src: &[u8], of: &[String]) -> Mapped {
    match mapped_path(n, src, of) {
        Ok(Some(p)) => Mapped::To(p),
        Ok(None) => Mapped::Unnamed,
        Err(()) => Mapped::NoFunction,
    }
}

/// `Err` when the call is given no function to map with (Java
/// `.collect(toList())`), `Ok(None)` when it is and its result has no path.
fn mapped_path(n: Node, src: &[u8], of: &[String]) -> Result<Option<Vec<String>>, ()> {
    // the one function given to it: an argument, a trailing lambda, a block
    let mut given: Vec<Node> = Vec::new();
    if let Some((list, _)) = argument_list(n) {
        for a in list.into_iter().flat_map(kids).filter(|c| !is_comment(c)) {
            given.push(if a.kind_str().contains("argument") && a.kind_str() != "block_argument" {
                kids(a).into_iter().last().unwrap_or(a)
            } else {
                a
            });
        }
    }
    if let Some(sfx) = kids(n).into_iter().find(|c| c.kind_str() == "call_suffix") {
        given.extend(kids(sfx).into_iter().filter_map(|c| match c.kind_str() {
            "annotated_lambda" => kids(c).into_iter().find(|c| c.kind_str() == "lambda_literal"),
            // Swift's trailing closure
            "lambda_literal" => Some(c),
            _ => None,
        }));
    }
    given.extend(n.by_field("block"));
    let [f] = given.as_slice() else { return Err(()) };
    // Ruby `&:owner`: the method of that name on each element
    if f.kind_str() == "block_argument" {
        let Some(sym) = kids(*f).into_iter().find(|c| c.kind_str() == "simple_symbol") else {
            return Ok(None);
        };
        let name = text(sym, src).trim_start_matches(':').to_string();
        return Ok(mapped(of, "", vec![String::new(), name]));
    }
    // `map(Item::owner)`, `map(::Item)`, `map(Item::new)`, Swift `map(\.owner)`
    if let Some(each) = referenced(*f, src) {
        return Ok(match each.first().map(String::as_str) {
            Some("") => mapped(of, "", each),
            _ => {
                let mut each = each;
                each.push(MANY.into());
                Some(each)
            }
        });
    }
    if !(is_closure(f.kind_str()) || f.kind_str() == "block") {
        return Err(());
    }
    let params = params_field(*f).or_else(|| f.by_field("parameter")).or_else(|| {
        kids(*f).into_iter().find(|c| {
            matches!(c.kind_str(), "lambda_parameters" | "block_parameters" | "closure_parameters")
        })
    });
    let names = match params.map(|ps| closure_params(ps, src)) {
        Some(names) if !names.is_empty() => names,
        _ => closure_params(*f, src),
    };
    // the first parameter is the element (`xs.map((x, i) => …)`)
    let var = match names.first() {
        Some((one, ..)) => one.clone(),
        // a lambda that names no parameter has `it` or `$0`
        None => match implicit_parameter(*f) {
            Some(it) => it.to_string(),
            None => return Ok(None),
        },
    };
    let body = f.by_field("body").or_else(|| {
        kids(*f).into_iter().rfind(|c| !c.kind_str().contains("parameter") && !is_comment(c))
    });
    let each = body
        .and_then(|b| lambda_result(b, src))
        // a local of the lambda: what it is assigned (`val o = it.owner; o`)
        .and_then(|each| match body.and_then(|b| lambda_local(b, &each[0], src)) {
            Some(Some(value)) => {
                let mut p = value;
                p.extend(each.into_iter().skip(1));
                Some(p)
            }
            Some(None) => None,
            None => Some(each),
        })
        // what another parameter gives has no name outside the lambda
        .filter(|each| !names.iter().skip(1).any(|(other, ..)| *other == each[0]));
    Ok(each.and_then(|each| mapped(of, &var, each)))
}

/// Names of collection types whose one type argument is their element's.
const COLLECTIONS: &[&str] = &[
    "List",
    "MutableList",
    "ArrayList",
    "LinkedList",
    "Set",
    "MutableSet",
    "HashSet",
    "LinkedHashSet",
    "TreeSet",
    "Collection",
    "MutableCollection",
    "Iterable",
    "Sequence",
    "Array",
    "IEnumerable",
    "IList",
    "ICollection",
    "IReadOnlyList",
    "IReadOnlyCollection",
    "Vec",
    "VecDeque",
    "Seq",
    "Queue",
    "Deque",
    "ArrayDeque",
    "Stack",
    "list",
    "set",
    "frozenset",
    "Iterator",
    "Flow",
    "Stream",
    "ReadonlyArray",
    "ImmutableList",
    "IAsyncEnumerable",
    "AsyncIterable",
    "Flux",
    "Slice",
    "ArraySlice",
    "NonEmptyList",
    "PersistentList",
    // C++'s standard sequences (`std::vector<Foo>`)
    "vector",
    "deque",
    "forward_list",
    "unordered_set",
    "multiset",
    "span",
    "queue",
    "priority_queue",
];

/// The element type a type position names, when it names a collection:
/// `List<Foo>`, `Foo[]`, `[]Foo`, `[Foo]`, `list[Foo]`.
fn elem_type(t: Node, src: &[u8]) -> Option<Vec<String>> {
    // an array or slice type, through a pointer, a reference or an annotation
    let mut stack = vec![(t, 0)];
    while let Some((n, depth)) = stack.pop() {
        if matches!(
            n.kind_str(),
            "array_type" | "slice_type" | "variadic_parameter" | "channel_type"
        ) {
            // (Go `chan *Job`, `<-chan *Job`: what is received)
            let inner = n
                .by_field("element")
                .or_else(|| n.by_field("value"))
                .or_else(|| kids(n).into_iter().find(|c| c.is_named()))?;
            return first_type(inner, src);
        }
        if depth < 3
            && matches!(
                n.kind_str(),
                "type_annotation"
                    | "pointer_type"
                    | "reference_type"
                    | "nullable_type"
                    | "optional_type"
                    | "type"
                    | "parenthesized_type"
            )
        {
            stack.extend(kids(n).into_iter().map(|c| (c, depth + 1)));
        }
    }
    let mut v = Vec::new();
    types_in(t, src, "", &mut v);
    // the outer type and its arguments, in whichever order the grammar
    // gives them
    let at = v.iter().position(|(_, ctx)| *ctx != "generic_arg").unwrap_or(0);
    if v.is_empty() {
        return None;
    }
    let (outer, _) = v.remove(at);
    let args: Vec<Vec<String>> = v.into_iter().map(|(p, _)| p).collect();
    if COLLECTIONS.contains(&outer.last()?.as_str()) && args.len() == 1 {
        return Some(args[0].clone());
    }
    // (Python's `typing` / `collections.abc` iterables: `Generator[Y, S,
    // R]` and `AsyncGenerator[Y, S]` yield their first argument)
    if crate::parse::current() == Some(crate::lang::Lang::Python) && !args.is_empty() {
        let name = outer.last()?.as_str();
        let first = PY_ITERABLES.contains(&name) && args.len() == 1
            || matches!(name, "Generator" | "AsyncGenerator");
        if first {
            return Some(args[0].clone());
        }
    }
    // (TypeScript's iterables: `Generator<T, R, N>`, `Iterable<T>`, …,
    // whose first argument is what they give)
    if matches!(
        crate::parse::current(),
        Some(crate::lang::Lang::TypeScript | crate::lang::Lang::Tsx)
    ) && !args.is_empty()
        && TS_ITERABLES.contains(&outer.last()?.as_str())
    {
        return Some(args[0].clone());
    }
    map_value(t, src)
}

/// Python's iterable types of one element type beside `COLLECTIONS`.
const PY_ITERABLES: &[&str] = &[
    "AsyncIterator",
    "AsyncIterable",
    "Iterable",
    "Iterator",
    "Sequence",
    "MutableSequence",
    "Collection",
    "AbstractSet",
    "MutableSet",
    "Reversible",
    "KeysView",
    "ValuesView",
    "deque",
];

/// TypeScript's library iterables whose first type argument is their element.
const TS_ITERABLES: &[&str] = &[
    "Generator",
    "AsyncGenerator",
    "Iterable",
    "Iterator",
    "IterableIterator",
    "AsyncIterable",
    "AsyncIterator",
    "AsyncIterableIterator",
    "ReadonlyArray",
    "ReadonlySet",
    "ArrayLike",
];

/// Names of map types whose second type argument is their values' type.
const MAPS: &[&str] = &[
    "Map",
    "MutableMap",
    "HashMap",
    "LinkedHashMap",
    "TreeMap",
    "SortedMap",
    "NavigableMap",
    "ConcurrentHashMap",
    "ConcurrentMap",
    "WeakHashMap",
    "EnumMap",
    "ImmutableMap",
    "PersistentMap",
    "Dictionary",
    "IDictionary",
    "IReadOnlyDictionary",
    "ConcurrentDictionary",
    "SortedDictionary",
    "ImmutableDictionary",
    "BTreeMap",
    "IndexMap",
    "dict",
    "Dict",
    "Mapping",
    "MutableMapping",
    "OrderedDict",
    "DefaultDict",
    "defaultdict",
    "Record",
    "ReadonlyMap",
    // C++'s (`std::map<K, V>`)
    "map",
    "unordered_map",
    "multimap",
];

/// The generic type a type position names, through annotations and
/// pointers: its name and the nodes of its type arguments, in order.
fn generic_args<'t>(t: Node<'t>, src: &[u8]) -> Option<(String, Vec<Node<'t>>)> {
    let mut stack = vec![(t, 0)];
    while let Some((n, depth)) = stack.pop() {
        let args = kids(n).into_iter().find(|c| {
            matches!(
                c.kind_str(),
                "type_arguments"
                    | "type_argument_list"
                    | "template_argument_list"
                    | "type_parameter"
            )
        });
        if let Some(args) = args {
            let name = path_of(n, src).and_then(|p| p.last().cloned())?;
            let given = kids(args).into_iter().filter(|c| !is_comment(c)).collect();
            return Some((name, given));
        }
        // (Python `t.List[Item]`: the same, written through a module)
        if let Some((value, given)) = python_generic_subscript(n) {
            let name = path_of(value, src).and_then(|p| p.last().cloned())?;
            return Some((name, given));
        }
        if depth < 3
            && matches!(
                n.kind_str(),
                "type_annotation"
                    | "nullable_type"
                    | "optional_type"
                    | "type"
                    | "pointer_type"
                    | "reference_type"
                    | "parenthesized_type"
                    | "user_type"
            )
        {
            stack.extend(kids(n).into_iter().map(|c| (c, depth + 1)));
        }
    }
    None
}

/// The type arguments a type position writes (`Response<User>`: `[["User"]]`),
/// unless it is a wrapper's, whose argument is the type itself.
fn targs_of(t: Node, src: &[u8]) -> Vec<Vec<String>> {
    match generic_args(t, src) {
        Some((name, given)) if !is_wrapper(&name, t) => {
            let args: Option<Vec<Vec<String>>> =
                given.into_iter().map(|a| first_type(a, src)).collect();
            args.unwrap_or_default()
        }
        _ => Vec::new(),
    }
}

/// C# `var p = (Parsed<Opts>)result;`, `var p = result as Parsed<Opts>;`: the
/// type arguments the cast writes are the local's, as a declared type's are.
fn csharp_cast_targs(n: Node, src: &[u8]) -> Vec<Vec<String>> {
    if crate::parse::current() != Some(crate::lang::Lang::CSharp) {
        return Vec::new();
    }
    // (the declarator, or the declaration that holds one)
    let n = match n.kind_str() {
        "variable_declarator" => n,
        "variable_declaration" | "local_declaration_statement" => {
            let mut found = None;
            let mut stack = kids(n);
            while let Some(c) = stack.pop() {
                if c.kind_str() == "variable_declarator" {
                    found = Some(c);
                    break;
                }
                if c.kind_str() == "variable_declaration" {
                    stack.extend(kids(c));
                }
            }
            match found {
                Some(d) => d,
                None => return Vec::new(),
            }
        }
        _ => return Vec::new(),
    };
    let Some(mut value) = kids(n).into_iter().skip(1).find(|c| !is_comment(c)) else {
        return Vec::new();
    };
    // (`(…)!`, `((T)x)`: what is inside)
    while matches!(value.kind_str(), "parenthesized_expression" | "postfix_unary_expression") {
        match kids(value).into_iter().find(|c| !is_comment(c)) {
            Some(inner) => value = inner,
            None => return Vec::new(),
        }
    }
    let ty = match value.kind_str() {
        "cast_expression" => value.by_field("type"),
        "as_expression" => value.by_field("right"),
        _ => None,
    };
    ty.map(|t| targs_of(t, src)).unwrap_or_default()
}

/// The element type of each type argument a type position writes that is a
/// collection (`Call<List<Contributor>>`: `[Some(["Contributor"])]`).
fn targ_elems_of(t: Node, src: &[u8]) -> Vec<Option<Vec<String>>> {
    match generic_args(t, src) {
        Some((name, given)) if !is_wrapper(&name, t) => {
            given.into_iter().map(|a| elem_type(a, src)).collect()
        }
        _ => Vec::new(),
    }
}

/// `targ_elems_of` for what a declaration declares (see `written_targs`).
fn written_targ_elems(node: Node, src: &[u8]) -> Vec<Option<Vec<String>>> {
    let mut places = vec![node];
    places.extend(
        kids(node).into_iter().filter(|c| {
            c.kind_str().ends_with("declaration") || c.kind_str().ends_with("declarator")
        }),
    );
    places
        .into_iter()
        .map(|n| match n.by_field("type") {
            Some(t) => targ_elems_of(t, src),
            None => kids(n)
                .into_iter()
                .find(|c| matches!(c.kind_str(), "user_type" | "type_annotation" | "nullable_type"))
                .map(|t| targ_elems_of(t, src))
                .unwrap_or_default(),
        })
        .find(|a| !a.is_empty())
        .unwrap_or_default()
}

/// `targ_elems_of` for the type a callable declares it returns.
fn return_targ_elems(def: Node, src: &[u8]) -> Vec<Option<Vec<String>>> {
    let mut cursor = def.walk();
    for (i, child) in def.children(&mut cursor).enumerate() {
        let result = match def.field_name_for_child(i as u32) {
            Some("return_type") | Some("returns") => true,
            Some("result") => child.kind_str() != "parameter_list",
            Some("type") => {
                !def.kind_str().contains("field") && !def.kind_str().contains("property")
            }
            Some(_) => false,
            None => {
                matches!(child.kind_str(), "user_type" | "nullable_type")
                    && def.kind_str() == "function_declaration"
            }
        };
        if result {
            return targ_elems_of(child, src);
        }
    }
    Vec::new()
}

/// A class's bases written with type arguments, from its heritage clauses:
/// Java `extends` / `implements`, Kotlin's delegation specifiers, C#'s base
/// list, TS `extends` / `implements`, Swift's inheritance specifiers.
fn base_targs(class: Node, src: &[u8]) -> Vec<(Vec<String>, Vec<Vec<String>>)> {
    let heritage = |k: &str| {
        matches!(
            k,
            "superclass"
                | "super_interfaces"
                | "extends_interfaces"
                | "delegation_specifier"
                | "delegation_specifiers"
                | "base_list"
                | "class_heritage"
                | "extends_clause"
                | "implements_clause"
                | "inheritance_specifier"
                | "type_list"
                | "constructor_invocation"
                | "interface_type_list"
        )
    };
    let mut out = Vec::new();
    let mut stack: Vec<(Node, usize)> =
        kids(class).into_iter().filter(|c| heritage(c.kind_str())).map(|c| (c, 0)).collect();
    while let Some((n, depth)) = stack.pop() {
        // TS `extends Repo<User>`: the name and its arguments side by side
        if n.kind_str() == "extends_clause" {
            let args = kids(n).into_iter().find(|c| c.kind_str() == "type_arguments");
            let value = n.by_field("value").and_then(|v| path_of(v, src));
            if let (Some(args), Some(name)) = (args, value) {
                let args: Option<Vec<Vec<String>>> = kids(args)
                    .into_iter()
                    .filter(|c| !is_comment(c))
                    .map(|a| first_type(a, src))
                    .collect();
                if let Some(args) = args.filter(|a| !a.is_empty()) {
                    out.push((name, args));
                }
                continue;
            }
        }
        let generic = matches!(n.kind_str(), "generic_type" | "generic_name")
            || (n.kind_str() == "user_type"
                && kids(n).iter().any(|c| c.kind_str() == "type_arguments"));
        if generic {
            let name = match n.kind_str() {
                "user_type" => path_of(n, src),
                _ => n
                    .by_field("name")
                    .or_else(|| n.by_field("type"))
                    .or_else(|| kids(n).into_iter().next())
                    .and_then(|c| path_of(c, src)),
            };
            let args = targs_of(n, src);
            if let (Some(name), false) = (name, args.is_empty()) {
                out.push((name, args));
            }
            continue;
        }
        if depth < 4 {
            stack.extend(kids(n).into_iter().map(|c| (c, depth + 1)));
        }
    }
    out
}

/// The type arguments a declaration writes on what it declares.
fn written_targs(node: Node, src: &[u8]) -> Vec<Vec<String>> {
    let mut places = vec![node];
    places.extend(
        kids(node).into_iter().filter(|c| {
            c.kind_str().ends_with("declaration") || c.kind_str().ends_with("declarator")
        }),
    );
    places
        .into_iter()
        .map(|n| match n.by_field("type") {
            Some(t) => targs_of(t, src),
            None => kids(n)
                .into_iter()
                .find(|c| matches!(c.kind_str(), "user_type" | "type_annotation" | "nullable_type"))
                .map(|t| targs_of(t, src))
                .unwrap_or_default(),
        })
        .find(|a| !a.is_empty())
        .unwrap_or_default()
}

/// The name of a member as a path segment: a tuple's numbered field (Rust
/// `self.0`, Swift `pair.1`) is its part (`[#0]`).
fn member_path(m: Node, src: &[u8]) -> Option<Vec<String>> {
    // (Swift's member sits in a `navigation_suffix`)
    let m = match m.kind_str() {
        "navigation_suffix" => kids(m).into_iter().last()?,
        _ => m,
    };
    if m.kind_str() == "integer_literal" {
        return text(m, src).parse().ok().map(|i| vec![tuple_part(i)]);
    }
    path_of(m, src)
}

/// JS / TS `r["find"]`: the segment `[:find]`, the member `find` where the
/// value has one, else an element (`[]`).
pub fn keyed_member(name: &str) -> String {
    format!("[:{name}]")
}

/// The name a `[:name]` segment asks for.
pub fn keyed_member_name(seg: &str) -> Option<&str> {
    seg.strip_prefix("[:")?.strip_suffix(']')
}

/// The marker of the `i`th part of a tuple (`[#0]`, `[#1]`).
/// The anonymous class a `[new@BYTE]` path head names: where it is made.
pub fn anonymous_at(seg: &str) -> Option<usize> {
    seg.strip_prefix("[new@")?.strip_suffix(']')?.parse().ok()
}

/// Another type of a Java intersection cast: `[&Beta]`, asked when the
/// first does not have the member.
pub fn intersected(t: &str) -> String {
    format!("[&{t}]")
}

/// The type an `[&T]` segment names, dotted.
pub fn intersected_type(seg: &str) -> Option<&str> {
    seg.strip_prefix("[&")?.strip_suffix(']')
}

pub fn tuple_part(i: usize) -> String {
    format!("[#{i}]")
}

/// Which part of a tuple a path segment names, if it is a tuple part.
pub fn tuple_index(seg: &str) -> Option<usize> {
    seg.strip_prefix("[#")?.strip_suffix(']')?.parse().ok()
}

/// The parts of the tuple a type position names: `(A, B)` (Rust, Swift, C#,
/// TS `[A, B]`), `Pair<A, B>`, `Triple`, `tuple[A, B]`, `Tuple<A, B>`.
fn tuple_parts(t: Node, src: &[u8]) -> (Vec<Vec<String>>, Vec<String>) {
    let mut stack = vec![(t, 0)];
    while let Some((n, depth)) = stack.pop() {
        if n.kind_str() == "tuple_type" {
            let items: Vec<Node> = kids(n).into_iter().filter(|c| !is_comment(c)).collect();
            let parts = items
                .iter()
                .map(|c| {
                    let ty = c.by_field("type").unwrap_or(*c);
                    first_type(ty, src).unwrap_or_default()
                })
                .collect();
            let names = items
                .iter()
                .map(|c| c.by_field("name").map(|n| text(n, src)).unwrap_or_default())
                .collect();
            return (parts, names);
        }
        if let Some((name, given)) = generic_args(n, src) {
            if matches!(name.as_str(), "Pair" | "Triple" | "tuple" | "Tuple" | "ValueTuple") {
                let parts =
                    given.into_iter().map(|a| first_type(a, src).unwrap_or_default()).collect();
                return (parts, Vec::new());
            }
            return (Vec::new(), Vec::new());
        }
        if depth < 3
            && matches!(n.kind_str(), "type_annotation" | "type" | "nullable_type" | "array_type")
        {
            stack.extend(kids(n).into_iter().map(|c| (c, depth + 1)));
        }
    }
    (Vec::new(), Vec::new())
}

/// The parts of the tuple a callable declares it returns (Go: its results).
fn return_tuple(def: Node, src: &[u8]) -> (Vec<Vec<String>>, Vec<String>) {
    let mut cursor = def.walk();
    for (i, child) in def.children(&mut cursor).enumerate() {
        let result = match def.field_name_for_child(i as u32) {
            Some("return_type") | Some("returns") => true,
            Some("result") if child.kind_str() == "parameter_list" => {
                let parts: Vec<Vec<String>> = kids(child)
                    .into_iter()
                    .filter(|c| c.kind_str() == "parameter_declaration")
                    .map(|c| {
                        c.by_field("type").and_then(|t| first_type(t, src)).unwrap_or_default()
                    })
                    .collect();
                return if parts.len() >= 2 {
                    (parts, Vec::new())
                } else {
                    (Vec::new(), Vec::new())
                };
            }
            Some("result") => true,
            Some("type") => {
                !def.kind_str().contains("field") && !def.kind_str().contains("property")
            }
            // (Swift's grammar files the result type under `name`)
            Some("name") => child.kind_str() == "tuple_type",
            Some(_) => false,
            None => {
                matches!(child.kind_str(), "user_type" | "nullable_type" | "tuple_type")
                    && def.kind_str() == "function_declaration"
            }
        };
        if result {
            return tuple_parts(child, src);
        }
    }
    (Vec::new(), Vec::new())
}

/// A declaration that takes a tuple apart (`let (a, b) = f()`, `val (a, b) =
/// f()`, `var (a, b) = F()`, `a, b = f()`, `const [a, b] = f()`, Go `a, b :=
/// f()`): its names in order (`_` where none is bound) and its value.
fn destructured<'t>(n: Node<'t>, src: &[u8]) -> Option<(Vec<String>, Node<'t>)> {
    let one = |c: Node| -> String {
        // C# tuple elements are arguments around their declaration / value.
        let mut cur =
            (c.kind_str() == "argument").then(|| kids(c).into_iter().last()).flatten().unwrap_or(c);
        for _ in 0..3 {
            if matches!(cur.kind_str(), "identifier" | "simple_identifier") {
                return text(cur, src);
            }
            if let Some(name) = cur.by_field("name").and_then(|n| bound_name(n, src)) {
                return name;
            }
            let ks: Vec<Node> = kids(cur).into_iter().filter(|x| !is_comment(x)).collect();
            match ks.last() {
                Some(x)
                    if matches!(
                        cur.kind_str(),
                        "mut_pattern"
                            | "variable_declaration"
                            | "declaration_expression"
                            | "pattern"
                    ) =>
                {
                    cur = *x
                }
                _ => break,
            }
        }
        "_".to_string()
    };
    let names_of = |p: Node| -> Option<Vec<String>> {
        if !matches!(
            p.kind_str(),
            "tuple_pattern"
                | "array_pattern"
                | "pattern_list"
                | "multi_variable_declaration"
                | "pattern"
                | "expression_list"
                | "parenthesized_variable_designation"
        ) && !(p.kind_str() == "tuple_expression"
            && crate::parse::current() == Some(crate::lang::Lang::CSharp))
        {
            return None;
        }
        let names: Vec<String> = kids(p).into_iter().filter(|c| !is_comment(c)).map(one).collect();
        (names.len() >= 2).then_some(names)
    };
    let (pattern, value) = match n.kind_str() {
        "let_declaration" => (n.by_field("pattern")?, n.by_field("value")?),
        "assignment_expression" if crate::parse::current() == Some(crate::lang::Lang::CSharp) => {
            (n.by_field("left")?, n.by_field("right")?)
        }
        "assignment" | "short_var_declaration" => {
            let right = n.by_field("right")?;
            let right = if right.kind_str() == "expression_list" {
                match kids(right).as_slice() {
                    [one] => *one,
                    _ => return None,
                }
            } else {
                right
            };
            // Go's comma-ok forms (`v, ok := m[k]`, `x.(T)`, `<-ch`) give a
            // value and a bool, no tuple: the first name is the value
            if go_comma_ok(right, src) {
                return None;
            }
            // (Python `first, *rest = xs`: elements, `python_unpacking`'s)
            if n.by_field("left")
                .is_some_and(|l| kids(l).iter().any(|c| c.kind_str() == "list_splat_pattern"))
            {
                return None;
            }
            (n.by_field("left")?, right)
        }
        "variable_declarator" => {
            let p = n
                .by_field("name")
                .or_else(|| kids(n).into_iter().find(|c| c.kind_str() == "tuple_pattern"))?;
            let v = n.by_field("value").or_else(|| {
                kids(n).into_iter().find(|c| {
                    callee(*c, src).is_some()
                        || matches!(c.kind_str(), "await_expression" | "try_expression")
                })
            });
            // (C# `var (a, b) = p`: whatever p is, its parts)
            let v = match v {
                Some(v) => v,
                None if p.kind_str() == "tuple_pattern"
                    && crate::parse::current() == Some(crate::lang::Lang::CSharp) =>
                {
                    kids(n).into_iter().skip(1).find(|c| !is_comment(c)).or_else(|| {
                        n.child(n.child_count().checked_sub(1)?).filter(|c| c.kind_str() == "this")
                    })?
                }
                None => return None,
            };
            (p, v)
        }
        "property_declaration" => {
            let p = n.by_field("name").or_else(|| {
                kids(n).into_iter().find(|c| c.kind_str() == "multi_variable_declaration")
            })?;
            let v = n
                .by_field("value")
                .or_else(|| kids(n).into_iter().rev().find(|c| callee(*c, src).is_some()))
                // (Kotlin `val (a, b) = p`: whatever follows the `=`)
                .or_else(|| {
                    value_node(n).filter(|_| p.kind_str() == "multi_variable_declaration")
                })?;
            (p, v)
        }
        _ => return None,
    };
    Some((names_of(pattern)?, value))
}

/// Go: the names a method's receiver gives its type's parameters
/// (`func (b *Box[K, V]) …`: `K`, `V`).
fn go_receiver_type_params(n: Node, src: &[u8]) -> Vec<String> {
    let Some(recv) = n.by_field("receiver") else { return Vec::new() };
    let mut stack = vec![recv];
    while let Some(x) = stack.pop() {
        if x.kind_str() == "type_arguments" {
            return kids(x)
                .into_iter()
                .filter_map(|a| {
                    let id =
                        if a.kind_str() == "type_elem" { kids(a).into_iter().next()? } else { a };
                    (id.kind_str() == "type_identifier").then(|| text(id, src))
                })
                .collect();
        }
        stack.extend(kids(x));
    }
    Vec::new()
}

/// C#: the operand whose type's operator an operator expression calls, and
/// the operator (`a + b`: a, `+`; `a += b`: a, `+`; `-a`, `a++`: a, `-`, `++`).
fn csharp_operator<'t>(n: Node<'t>, src: &[u8]) -> Option<(Node<'t>, String)> {
    const BINARY: &[&str] =
        &["+", "-", "*", "/", "%", "==", "!=", "<", ">", "<=", ">=", "<<", ">>", "&", "|", "^"];
    match n.kind_str() {
        "binary_expression" => {
            let op = text(n.by_field("operator")?, src);
            if !BINARY.contains(&op.as_str()) {
                return None;
            }
            Some((n.by_field("left")?, op))
        }
        "assignment_expression" => {
            let op = text(n.by_field("operator")?, src);
            let bare = op.strip_suffix('=').filter(|b| !b.is_empty() && BINARY.contains(b))?;
            Some((n.by_field("left")?, bare.to_string()))
        }
        "prefix_unary_expression" | "postfix_unary_expression" => {
            let mut cursor = n.walk();
            let op = n.children(&mut cursor).find(|c| !c.is_named())?;
            let op = text(op, src);
            matches!(op.as_str(), "-" | "+" | "!" | "~" | "++" | "--")
                .then(|| kids(n).into_iter().find(|c| c.is_named() && !is_comment(c)))
                .flatten()
                .map(|x| (x, op))
        }
        _ => None,
    }
}

/// C#: a deconstruction and the ones nested in it (`var (a, (b, c)) = o`: the
/// `Deconstruct` of o, and that of its second part, Roslyn's
/// `MakeDeconstructionConversion`): each value's path and how many names it gives.
fn csharp_deconstructions(n: Node, src: &[u8]) -> Vec<(Vec<String>, usize)> {
    fn nested(p: Node, path: &[String], out: &mut Vec<(Vec<String>, usize)>) {
        for (i, c) in kids(p).into_iter().filter(|c| !is_comment(c)).enumerate() {
            // a tuple's element is an `argument` around a tuple or `var (b, c)`
            let mut cur = c;
            for _ in 0..3 {
                if matches!(
                    cur.kind_str(),
                    "tuple_pattern" | "tuple_expression" | "parenthesized_variable_designation"
                ) {
                    let count = kids(cur).into_iter().filter(|c| !is_comment(c)).count();
                    if count >= 2 {
                        let mut inner = path.to_vec();
                        inner.push(tuple_part(i));
                        out.push((inner.clone(), count));
                        nested(cur, &inner, out);
                    }
                    break;
                }
                if !matches!(cur.kind_str(), "argument" | "declaration_expression") {
                    break;
                }
                match kids(cur).into_iter().rfind(|c| !is_comment(c)) {
                    Some(last) => cur = last,
                    None => break,
                }
            }
        }
    }
    // an element of a list: the tuple-like it is, under its `argument` /
    // `declaration_expression`
    fn tuple_like(c: Node) -> Option<Node> {
        let mut cur = c;
        for _ in 0..3 {
            if matches!(
                cur.kind_str(),
                "tuple_pattern" | "tuple_expression" | "parenthesized_variable_designation"
            ) {
                return Some(cur);
            }
            if !matches!(cur.kind_str(), "argument" | "declaration_expression") {
                return None;
            }
            cur = kids(cur).into_iter().rfind(|c| !is_comment(c))?;
        }
        None
    }
    // a list against a tuple literal: each nested list takes apart the
    // element it stands against (`(a, (var b, var c)) = (1, o)`: o)
    fn against_literal(
        pattern: Node,
        value: Node,
        src: &[u8],
        out: &mut Vec<(Vec<String>, usize)>,
    ) {
        let ps: Vec<Node> = kids(pattern).into_iter().filter(|c| !is_comment(c)).collect();
        let vs: Vec<Node> = kids(value).into_iter().filter(|c| !is_comment(c)).collect();
        if ps.len() != vs.len() {
            return;
        }
        for (p, v) in ps.into_iter().zip(vs) {
            let Some(sub) = tuple_like(p) else { continue };
            let count = kids(sub).into_iter().filter(|c| !is_comment(c)).count();
            let v = (v.kind_str() == "argument")
                .then(|| kids(v).into_iter().rfind(|c| !is_comment(c)))
                .flatten()
                .unwrap_or(v);
            if count < 2 {
                continue;
            }
            if v.kind_str() == "tuple_expression" {
                against_literal(sub, v, src, out);
            } else if let Some(path) = path_of(v, src).filter(|p| !p.iter().any(|s| s == UNKNOWN)) {
                out.push((path.clone(), count));
                nested(sub, &path, out);
            }
        }
    }
    let Some((path, count, pattern)) = csharp_deconstruction(n, src) else {
        let mut out = Vec::new();
        let sides = match n.kind_str() {
            "assignment_expression" => n.by_field("left").zip(n.by_field("right")),
            "variable_declarator" => {
                let ks = kids(n);
                ks.first().copied().zip(ks.iter().skip(1).find(|c| !is_comment(c)).copied())
            }
            _ => None,
        };
        if let Some((left, right)) = sides.filter(|(l, r)| {
            matches!(l.kind_str(), "tuple_pattern" | "tuple_expression")
                && r.kind_str() == "tuple_expression"
        }) {
            against_literal(left, right, src, &mut out);
        }
        return out;
    };
    let mut out = vec![(path.clone(), count)];
    if let Some(pattern) = pattern {
        nested(pattern, &path, &mut out);
    }
    out
}

/// C#: the value a deconstruction takes apart (the path of what it is, an
/// element of it in a `foreach`), how many names it gives and the node that
/// writes them.
fn csharp_deconstruction<'t>(
    n: Node<'t>,
    src: &[u8],
) -> Option<(Vec<String>, usize, Option<Node<'t>>)> {
    let named = |x: Node| kids(x).into_iter().filter(|c| !is_comment(c)).count();
    let mut written = None;
    let (value, count, iterated) = match n.kind_str() {
        "variable_declarator" => {
            let ks = kids(n);
            let pattern = ks.first().filter(|c| c.kind_str() == "tuple_pattern")?;
            // (`var (x, y) = this;`: `this` is no named node)
            let value = ks.iter().skip(1).find(|c| !is_comment(c)).copied().or_else(|| {
                n.child(n.child_count().checked_sub(1)?).filter(|c| c.kind_str() == "this")
            })?;
            written = Some(*pattern);
            (value, named(*pattern), false)
        }
        "assignment_expression" => {
            let left = n.by_field("left").filter(|l| l.kind_str() == "tuple_expression")?;
            let op = n.by_field("operator").map(|o| text(o, src))?;
            if op != "=" {
                return None;
            }
            written = Some(left);
            (n.by_field("right")?, named(left), false)
        }
        "foreach_statement" => {
            let left = n.by_field("left").filter(|l| l.kind_str() == "tuple_pattern")?;
            written = Some(left);
            (n.by_field("right")?, named(left), true)
        }
        "is_pattern_expression" => {
            let pattern = n.by_field("pattern")?;
            if pattern.kind_str() != "recursive_pattern" || pattern.by_field("type").is_some() {
                return None;
            }
            let clause =
                kids(pattern).into_iter().find(|c| c.kind_str() == "positional_pattern_clause")?;
            let subs = kids(clause).into_iter().filter(|c| c.kind_str() == "subpattern").count();
            (n.by_field("expression")?, subs, false)
        }
        _ => return None,
    };
    if count < 2 || matches!(value.kind_str(), "tuple_expression") {
        return None;
    }
    let mut path = path_of(value, src).filter(|p| !p.iter().any(|s| s == UNKNOWN))?;
    if iterated {
        path.push(ITERATED.into());
    }
    Some((path, count, written))
}

/// C#: the source element and written target type of each conversion a typed
/// deconstruction performs, including conversions in nested variable lists.
fn csharp_deconstruction_conversions(n: Node, src: &[u8]) -> Vec<(Vec<String>, Vec<String>)> {
    fn collect(
        pattern: Node,
        path: &[String],
        src: &[u8],
        out: &mut Vec<(Vec<String>, Vec<String>)>,
    ) {
        for (i, c) in kids(pattern).into_iter().filter(|c| !is_comment(c)).enumerate() {
            let mut cur = (c.kind_str() == "argument")
                .then(|| kids(c).into_iter().rfind(|c| !is_comment(c)))
                .flatten()
                .unwrap_or(c);
            let mut source = path.to_vec();
            source.push(tuple_part(i));
            if cur.kind_str() == "declaration_expression" {
                if let Some(target) = cur
                    .by_field("type")
                    .filter(|t| t.kind_str() != "implicit_type")
                    .and_then(|t| first_type(t, src))
                {
                    out.push((source.clone(), target));
                }
            }
            for _ in 0..2 {
                if matches!(
                    cur.kind_str(),
                    "tuple_pattern" | "tuple_expression" | "parenthesized_variable_designation"
                ) {
                    collect(cur, &source, src, out);
                    break;
                }
                if cur.kind_str() != "declaration_expression" {
                    break;
                }
                let Some(last) = kids(cur).into_iter().rfind(|c| !is_comment(c)) else { break };
                cur = last;
            }
        }
    }
    let mut out = Vec::new();
    if let Some((path, _, Some(pattern))) = csharp_deconstruction(n, src) {
        collect(pattern, &path, src, &mut out);
    }
    out
}

/// C#: a deconstruction assignment used as a value yields the tuple of the
/// left-hand variables' types, not the `Deconstruct` out-parameter types.
fn csharp_deconstruction_value_parts(n: Node, src: &[u8]) -> Option<Vec<Vec<String>>> {
    let mut value = n.by_field("value").or_else(|| {
        (n.kind_str() == "variable_declarator")
            .then(|| kids(n).into_iter().skip(1).find(|c| !is_comment(c)))
            .flatten()
    })?;
    for _ in 0..3 {
        if value.kind_str() == "assignment_expression" {
            break;
        }
        if value.kind_str() != "parenthesized_expression" {
            return None;
        }
        value = kids(value).into_iter().find(|c| !is_comment(c))?;
    }
    if value.kind_str() != "assignment_expression"
        || value.by_field("operator").is_none_or(|op| text(op, src) != "=")
    {
        return None;
    }
    let left = value.by_field("left").filter(|l| l.kind_str() == "tuple_expression")?;
    let parts = kids(left)
        .into_iter()
        .filter(|c| !is_comment(c))
        .map(|c| {
            let cur = (c.kind_str() == "argument")
                .then(|| kids(c).into_iter().rfind(|c| !is_comment(c)))
                .flatten()
                .unwrap_or(c);
            if cur.kind_str() == "declaration_expression" {
                cur.by_field("type")
                    .filter(|t| t.kind_str() != "implicit_type")
                    .and_then(|t| first_type(t, src))
                    .unwrap_or_default()
            } else {
                path_of(cur, src).unwrap_or_default()
            }
        })
        .collect::<Vec<_>>();
    (parts.len() >= 2).then_some(parts)
}

/// The path segment for the type arguments a cast used where it is written
/// gives its type (`[of Opts,App.Item]`, after the type and `()`).
pub fn cast_targs(args: &[Vec<String>]) -> String {
    let parts: Vec<String> = args.iter().map(|a| a.join(".")).collect();
    format!("[of {}]", parts.join(","))
}

/// The type arguments a `cast_targs` segment holds.
pub fn cast_targs_of(seg: &str) -> Option<Vec<Vec<String>>> {
    let inner = seg.strip_prefix("[of ")?.strip_suffix(']')?;
    Some(inner.split(',').map(|a| a.split('.').map(str::to_string).collect()).collect())
}

/// What marks a path as one of two values (`a ?? b`, `c ? a : b`): the first
/// value's path, `[alt N]`, then the `N` segments of the second's. The type
/// is the first's unless it converts to the second's (a base of it).
pub const ALT: &str = "[alt ";

/// The path of `a ?? b` / `c ? a : b`: a's, with b's after an `ALT` marker
/// when b is a plain name or member the reader can write.
fn either(first: Option<Vec<String>>, second: Option<Node>, src: &[u8]) -> Option<Vec<String>> {
    let mut path = first?;
    let other = second
        .filter(|s| {
            matches!(s.kind_str(), "identifier" | "member_access_expression" | "this_expression")
        })
        .and_then(|s| path_of(s, src))
        .filter(|p| !p.iter().any(|s| s == UNKNOWN || s.starts_with('[')));
    if let Some(other) = other.filter(|o| *o != path && !path.iter().any(|s| s.starts_with(ALT))) {
        path.push(format!("{ALT}{}]", other.len()));
        path.extend(other);
    }
    Some(path)
}

/// The path segment for what the `i`th argument of a call is given back as,
/// an `out` parameter (`[out i]`, after the callee's path).
pub fn out_param(i: usize) -> String {
    format!("[out {i}]")
}

/// Which argument an `out_param` segment names.
pub fn out_param_index(seg: &str) -> Option<usize> {
    seg.strip_prefix("[out ")?.strip_suffix(']')?.parse().ok()
}

/// The parameters a Kotlin lambda writes, each with the names it binds and
/// whether it takes its value apart (`{ (a, b), c -> … }`: `[a, b]` taken
/// apart, then `[c]`); none for a lambda that writes no parameter list.
fn kotlin_lambda_shape(lam: Node, src: &[u8]) -> Vec<(Vec<String>, bool)> {
    let Some(list) = kids(lam).into_iter().find(|c| c.kind_str() == "lambda_parameters") else {
        return Vec::new();
    };
    let name_of = |v: Node| {
        kids(v)
            .into_iter()
            .find(|c| c.kind_str() == "simple_identifier")
            .map(|c| text(c, src))
            .unwrap_or_else(|| text(v, src).trim().to_string())
    };
    kids(list)
        .into_iter()
        .filter_map(|c| match c.kind_str() {
            "variable_declaration" => Some((vec![name_of(c)], false)),
            "multi_variable_declaration" => Some((
                kids(c)
                    .into_iter()
                    .filter(|v| v.kind_str() == "variable_declaration")
                    .map(name_of)
                    .collect(),
                true,
            )),
            _ => None,
        })
        .collect()
}

/// The paths of a Kotlin lambda's parameters from where it is written: a
/// declaration's function type (`val f: (Repo) -> Int = { … }`: the types,
/// `true`), or the call it is an argument of, trailing or in the list (the
/// callee's path and `[λi.j]`, `false`). A named argument is left out.
fn kotlin_lambda_types(anc: &[Node], src: &[u8], count: usize) -> Option<(Vec<Vec<String>>, bool)> {
    let mut up = anc.iter().rev().skip_while(|a| a.kind_str() == "parenthesized_expression");
    let parent = up.next()?;
    let (call, at) = match parent.kind_str() {
        "property_declaration" => {
            let var = kids(*parent).into_iter().find(|c| c.kind_str() == "variable_declaration")?;
            let ft = kids(var).into_iter().find(|c| c.kind_str() == "function_type")?;
            let written: String = text(ft, src).split_whitespace().collect();
            return kotlin_function_type_params(&written).map(|t| (t, true));
        }
        "annotated_lambda" => {
            let suffix = up.next().filter(|s| s.kind_str() == "call_suffix")?;
            let before = kids(*suffix)
                .into_iter()
                .find(|c| c.kind_str() == "value_arguments")
                .map_or(0, |a| {
                    kids(a).into_iter().filter(|v| v.kind_str() == "value_argument").count()
                });
            (up.next()?, before)
        }
        "value_argument" => {
            // (a named argument: `f = { … }`)
            if kids(*parent).into_iter().any(|c| c.kind_str() == "simple_identifier") {
                return None;
            }
            let list = up.next().filter(|l| l.kind_str() == "value_arguments")?;
            let at = kids(*list)
                .into_iter()
                .filter(|v| v.kind_str() == "value_argument")
                .position(|v| v.id() == parent.id())?;
            up.next().filter(|s| s.kind_str() == "call_suffix")?;
            (up.next()?, at)
        }
        _ => return None,
    };
    if call.kind_str() != "call_expression" {
        return None;
    }
    let target = kids(*call).into_iter().next()?;
    let callee = path_of(target, src).filter(|p| !p.iter().any(|s| s == UNKNOWN))?;
    Some((
        (0..count)
            .map(|j| {
                let mut p = callee.clone();
                p.push(lambda_param(at, j));
                p
            })
            .collect(),
        false,
    ))
}

/// The parameter types a Kotlin function type is written with, its spaces
/// taken out (`(Repo,Int)->Unit`, `(r:Repo)->Unit`, `((Repo)->Unit)?`), by
/// position; a type that is no plain name is empty. A function type with a
/// receiver (`Repo.()->Unit`) has none.
pub fn kotlin_function_type_params(written: &str) -> Option<Vec<Vec<String>>> {
    let mut w = written.trim().trim_start_matches(':');
    w = w.strip_prefix("suspend").unwrap_or(w);
    // `((Repo) -> Unit)?`
    if let Some(inner) = w.strip_suffix(")?").and_then(|x| x.strip_prefix('(')) {
        if inner.starts_with('(') {
            w = inner;
        }
    }
    if !w.starts_with('(') {
        return None;
    }
    let mut depth = 0i32;
    let mut close = None;
    for (i, ch) in w.char_indices() {
        match ch {
            '(' | '<' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(i);
                    break;
                }
            }
            '>' if !w[..i].ends_with('-') => depth -= 1,
            _ => {}
        }
    }
    let close = close?;
    if !w[close + 1..].starts_with("->") {
        return None;
    }
    let inner = &w[1..close];
    let mut parts = Vec::new();
    let (mut depth, mut start) = (0i32, 0);
    for (i, ch) in inner.char_indices() {
        match ch {
            '(' | '<' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '>' if !inner[..i].ends_with('-') => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&inner[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if !inner[start..].trim().is_empty() {
        parts.push(&inner[start..]);
    }
    Some(
        parts
            .into_iter()
            .map(|p| {
                // (a named parameter: `r: Repo`)
                let ty = match p.split_once(':') {
                    Some((name, t)) if !name.contains(['<', '(']) => t,
                    _ => p,
                };
                let head = ty.split(['<', '?']).next().unwrap_or("").trim();
                if head.is_empty()
                    || !head.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.')
                {
                    Vec::new()
                } else {
                    head.split('.').map(str::to_string).collect()
                }
            })
            .collect(),
    )
}

/// The path segment for the `j`th parameter of the delegate the `i`th argument
/// of a call is given as (`[λi.j]`, after the callee's path).
pub fn lambda_param(i: usize, j: usize) -> String {
    format!("[λ{i}.{j}]")
}

/// Which argument and which of its parameters a `lambda_param` segment names.
/// The paths of a TypeScript function's parameters where it is passed to a
/// call (`each((r) => …)`): the callee's path and `[λi.j]`, the `j`th
/// parameter of the function type the callee's `i`th parameter is written as.
fn ts_callback_types(anc: &[Node], n: Node, src: &[u8]) -> Option<Vec<Vec<String>>> {
    let mut up = anc.iter().rev().skip_while(|a| a.kind_str() == "parenthesized_expression");
    let list = up.next().filter(|l| l.kind_str() == "arguments")?;
    let call =
        up.next().filter(|c| matches!(c.kind_str(), "call_expression" | "new_expression"))?;
    let at = kids(*list)
        .into_iter()
        .filter(|c| !is_comment(c) && !matches!(c.kind_str(), "(" | ")" | ","))
        .position(|c| c.start_byte() <= n.start_byte() && n.end_byte() <= c.end_byte())?;
    let target = call.by_field("function").or_else(|| call.by_field("constructor"))?;
    let callee = path_of(target, src).filter(|p| !p.iter().any(|s| s == UNKNOWN))?;
    let count = closure_params(n, src).len();
    Some(
        (0..count)
            .map(|j| {
                let mut p = callee.clone();
                p.push(lambda_param(at, j));
                p
            })
            .collect(),
    )
}

/// The parameter types a TypeScript function type is written with (`(r:
/// Repo, n?: number) => void`: `Repo`, `number`), by position; an untyped
/// one is empty.
pub fn ts_function_type_params(written: &str) -> Option<Vec<Vec<String>>> {
    // (a parameter's written type is its annotation, `:` and all)
    let w = written.trim().trim_start_matches(':').trim_start();
    let open = w.find('(')?;
    if !w[..open].trim().is_empty() && !w[..open].trim().starts_with('<') {
        return None;
    }
    let mut depth = 0i32;
    let mut close = None;
    for (i, ch) in w.char_indices().skip(open) {
        match ch {
            '(' | '<' | '[' | '{' => depth += 1,
            ')' | '>' | ']' | '}' => {
                if ch == '>' && w[..i].ends_with('=') {
                    continue;
                }
                depth -= 1;
                if depth == 0 {
                    close = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    if !w[close + 1..].trim_start().starts_with("=>") {
        return None;
    }
    let inner = &w[open + 1..close];
    let mut parts = Vec::new();
    let (mut depth, mut start) = (0i32, 0);
    for (i, ch) in inner.char_indices() {
        match ch {
            '(' | '<' | '[' | '{' => depth += 1,
            ')' | '>' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&inner[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if !inner[start..].trim().is_empty() {
        parts.push(&inner[start..]);
    }
    Some(
        parts
            .into_iter()
            .map(|p| {
                let ty = p.split_once(':').map(|(_, t)| t.trim()).unwrap_or("");
                let head = ty.split(['<', '[', '|', '&', ' ']).next().unwrap_or("").trim();
                if head.is_empty()
                    || !head
                        .chars()
                        .all(|c| c.is_alphanumeric() || c == '_' || c == '$' || c == '.')
                {
                    Vec::new()
                } else {
                    head.split('.').map(str::to_string).collect()
                }
            })
            .collect(),
    )
}

/// The path of an untyped parameter of a method written in a TypeScript
/// object literal whose type is declared (`const h: Handler = { handle(r) {
/// … } }`): the type and `[p.handle.j]`, the `j`th parameter of its member
/// `handle`. Only the parameter's few ancestors are climbed.
fn ts_contextual_method_param(n: Node, src: &[u8]) -> Option<Vec<String>> {
    let list = n.parent().filter(|l| l.kind_str() == "formal_parameters")?;
    let j = kids(list)
        .into_iter()
        .filter(|c| c.kind_str().ends_with("parameter"))
        .position(|c| c.id() == n.id())?;
    let method = list.parent()?;
    let (name, object) = match method.kind_str() {
        "method_definition" => (text(method.by_field("name")?, src), method.parent()?),
        // `{ handle: (r) => … }`, `{ handle: function (r) { … } }`
        "arrow_function" | "function_expression" | "function" => {
            let pair = method.parent().filter(|p| p.kind_str() == "pair")?;
            (text(pair.by_field("key")?, src), pair.parent()?)
        }
        _ => return None,
    };
    if object.kind_str() != "object" {
        return None;
    }
    let mut holder = object.parent()?;
    while matches!(holder.kind_str(), "parenthesized_expression" | "satisfies_expression") {
        holder = holder.parent()?;
    }
    let written = match holder.kind_str() {
        "variable_declarator" | "public_field_definition" => holder.by_field("type"),
        _ => None,
    }?;
    let mut p = first_type(written, src)?;
    p.push(method_param(&name, j));
    Some(p)
}

/// The `j`th parameter of member `name` of the type before it (`[p.name.j]`).
pub fn method_param(name: &str, j: usize) -> String {
    format!("[p.{name}.{j}]")
}

/// The member and parameter a `method_param` segment names.
pub fn method_param_index(seg: &str) -> Option<(&str, usize)> {
    let (name, j) = seg.strip_prefix("[p.")?.strip_suffix(']')?.rsplit_once('.')?;
    Some((name, j.parse().ok()?))
}

pub fn lambda_param_index(seg: &str) -> Option<(usize, usize)> {
    let (i, j) = seg.strip_prefix("[λ")?.strip_suffix(']')?.split_once('.')?;
    Some((i.parse().ok()?, j.parse().ok()?))
}

/// A written generic type taken apart: `Func<Repo, int>` is `Func` and the
/// paths `Repo`, `int` (a dotted argument split at its dots); a type with no
/// type arguments is its name and none.
pub fn split_generic(written: &str) -> (String, Vec<Vec<String>>) {
    let written = written.trim().trim_end_matches('?');
    let Some((name, inner)) = written.split_once('<') else {
        return (written.to_string(), Vec::new());
    };
    let inner = inner.strip_suffix('>').unwrap_or(inner);
    let mut args: Vec<Vec<String>> = Vec::new();
    let (mut depth, mut start) = (0usize, 0usize);
    let part = |s: &str| s.trim().split('.').map(String::from).collect::<Vec<_>>();
    for (i, ch) in inner.char_indices() {
        match ch {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                args.push(part(&inner[start..i]));
                start = i + 1;
            }
            _ => {}
        }
    }
    args.push(part(&inner[start..]));
    let bare = name.trim().rsplit('.').next().unwrap_or(name).to_string();
    (bare, args)
}

/// How many parameters the library delegate a C# parameter is written as
/// takes (`Func<int, int>`: 1, `Action`: 0), or None for any other type.
pub fn csharp_delegate_arity(written: &str) -> Option<usize> {
    let (name, args) = split_generic(written);
    if args.is_empty() {
        return (name == "Action").then_some(0);
    }
    csharp_delegate_params(&name, &args).map(|p| p.len())
}

/// The parameter types of the C# delegates the standard library writes with
/// type arguments: `Func<A, B, R>` takes A and B, `Action<A>` and
/// `Predicate<A>` take A.
pub fn csharp_delegate_params(name: &str, args: &[Vec<String>]) -> Option<Vec<Vec<String>>> {
    match name {
        "Func" => Some(args[..args.len().saturating_sub(1)].to_vec()),
        "Action" | "Predicate" | "Comparison" | "EventHandler" => Some(args.to_vec()),
        "Converter" => Some(args.iter().take(1).cloned().collect()),
        _ => None,
    }
}

/// The delegate parameters of a method group assigned in a typed C# variable
/// declaration (`Action<string> a = Handle`). Primitive arguments are kept as
/// written too, so `int` and `string` overloads remain distinguishable.
type DelegateTarget = (Vec<Vec<String>>, Option<Vec<String>>);

/// `up` is `n`'s parent, from the walk's ancestors (`parent()` walks down from
/// the root, and this is asked for every identifier).
fn csharp_method_group_target(n: Node, up: Option<Node>, src: &[u8]) -> Option<DelegateTarget> {
    let ty = match up {
        Some(declarator) if declarator.kind_str() == "variable_declarator" => {
            // (the value, never the name the declarator declares)
            if declarator.by_field("value").is_some_and(|v| v.id() != n.id())
                || !kids(declarator).iter().skip(1).any(|v| v.id() == n.id())
            {
                return None;
            }
            declarator
                .parent()
                .filter(|p| p.kind_str() == "variable_declaration")?
                .by_field("type")?
        }
        Some(cast)
            if cast.kind_str() == "cast_expression"
                && cast.by_field("value").is_some_and(|v| v.id() == n.id()) =>
        {
            cast.by_field("type")?
        }
        // `new D(x.M)`: the constructed delegate supplies the method group's
        // target signature just as a typed variable declaration does.
        Some(argument) if argument.kind_str() == "argument" => argument
            .parent()
            .filter(|p| p.kind_str() == "argument_list")?
            .parent()
            .filter(|p| p.kind_str() == "object_creation_expression")?
            .by_field("type")?,
        _ => return None,
    };
    let (name, args) = split_generic(&text(ty, src));
    match csharp_delegate_params(&name, &args) {
        Some(params) => Some((params, None)),
        None => Some((Vec::new(), path_of(ty, src))),
    }
}

/// C#: the types of a lambda's (or an anonymous method's) parameters, where
/// what it is given to writes them: a declaration's `Func<…>` / `Action<…>`
/// type, or, as an argument of a call, the `lambda_param` path of each
/// parameter of the callee's delegate parameter.
fn csharp_lambda_types(anc: &[Node], n: Node, src: &[u8]) -> Option<Vec<Vec<String>>> {
    if !matches!(n.kind_str(), "lambda_expression" | "anonymous_method_expression") {
        return None;
    }
    let up = |i: usize| anc.len().checked_sub(i + 1).map(|j| anc[j]);
    let parent = up(0)?;
    match parent.kind_str() {
        "variable_declarator" => {
            let decl = up(1).filter(|d| d.kind_str() == "variable_declaration")?;
            let ty = decl.by_field("type").filter(|t| t.kind_str() == "generic_name")?;
            let ks = kids(ty);
            let name = text(*ks.first()?, src);
            let list = ks.iter().find(|c| c.kind_str() == "type_argument_list")?;
            let args: Vec<Vec<String>> = kids(*list)
                .into_iter()
                .filter(|c| !is_comment(c))
                .map(|a| first_type(a, src).unwrap_or_default())
                .collect();
            csharp_delegate_params(&name, &args)
        }
        "argument" => {
            let list = up(1).filter(|l| l.kind_str() == "argument_list")?;
            // (`new Parser(config => …)`: the constructor's parameter, asked of
            // the type built)
            let call = up(2).filter(|c| {
                matches!(c.kind_str(), "invocation_expression" | "object_creation_expression")
            })?;
            let at = kids(list)
                .into_iter()
                .filter(|c| !is_comment(c))
                .position(|c| c.id() == parent.id())?;
            let callee = if call.kind_str() == "object_creation_expression" {
                first_type(call.by_field("type")?, src)
            } else {
                path_of(call.by_field("function")?, src)
            }
            .filter(|p| !p.is_empty() && !p.iter().any(|s| s == UNKNOWN))?;
            let count = closure_params(n, src).len();
            Some(
                (0..count)
                    .map(|j| {
                        let mut p = callee.clone();
                        p.push(lambda_param(at, j));
                        p
                    })
                    .collect(),
            )
        }
        _ => None,
    }
}

/// What a path segment after a Java functional interface names: the type of
/// the `j`th parameter of its one abstract method (`[fn.0]`).
pub fn functional_param(j: usize) -> String {
    format!("[fn.{j}]")
}

/// Which parameter a `functional_param` segment names.
pub fn functional_param_index(seg: &str) -> Option<usize> {
    seg.strip_prefix("[fn.")?.strip_suffix(']')?.parse().ok()
}

/// The parameters of a JDK functional interface written with its type
/// arguments (`Function<Repo, Integer>`: `Repo`), by position among them.
pub fn java_functional_params(name: &str, args: &[Vec<String>]) -> Option<Vec<Vec<String>>> {
    let at: &[usize] = match name {
        "Consumer" | "Function" | "Predicate" | "UnaryOperator" | "ToIntFunction"
        | "ToLongFunction" | "ToDoubleFunction" | "Comparable" => &[0],
        "BiConsumer" | "BiFunction" | "BiPredicate" | "ToIntBiFunction" | "ToLongBiFunction"
        | "ToDoubleBiFunction" => &[0, 1],
        "BinaryOperator" | "Comparator" => &[0, 0],
        "ObjIntConsumer" | "ObjLongConsumer" | "ObjDoubleConsumer" => &[0],
        _ => return None,
    };
    at.iter().map(|i| args.get(*i).cloned()).collect()
}

/// The types of a Java lambda's parameters from its target type (JLS
/// 15.27.3): a declared local's or field's type, the result of the method a
/// `return` is in, or the parameter of the call it is passed to. A JDK
/// functional interface written with type arguments gives them; any other
/// type is asked for its one abstract method (`[fn.j]`), a call's parameter
/// for the delegate it is written as (`[λi.j]`).
fn java_lambda_types(anc: &[Node], n: Node, src: &[u8]) -> Option<Vec<Vec<String>>> {
    let count = closure_params(n, src).len();
    let up = |i: usize| anc.len().checked_sub(i + 1).map(|j| anc[j]);
    let parent = up(0)?;
    let of_type = |ty: Node| -> Option<Vec<Vec<String>>> {
        if ty.kind_str() == "generic_type" {
            let ks = kids(ty);
            let name = text(*ks.first()?, src);
            let name = name.rsplit('.').next().unwrap_or(&name).to_string();
            if let Some(list) = ks.iter().find(|c| c.kind_str() == "type_arguments") {
                let args: Vec<Vec<String>> = kids(*list)
                    .into_iter()
                    .filter(|c| !is_comment(c))
                    .map(|a| first_type(a, src).unwrap_or_default())
                    .collect();
                if let Some(params) = java_functional_params(&name, &args) {
                    return Some(params);
                }
            }
        }
        let head = first_type(ty, src)?;
        Some(
            (0..count)
                .map(|j| {
                    let mut p = head.clone();
                    p.push(functional_param(j));
                    p
                })
                .collect(),
        )
    };
    match parent.kind_str() {
        "variable_declarator" => {
            let decl = up(1)?;
            if !matches!(decl.kind_str(), "local_variable_declaration" | "field_declaration") {
                return None;
            }
            of_type(decl.by_field("type")?)
        }
        "return_statement" => {
            let m = anc.iter().rev().find(|a| {
                matches!(a.kind_str(), "method_declaration" | "lambda_expression" | "class_body")
            })?;
            if m.kind_str() != "method_declaration" {
                return None;
            }
            of_type(m.by_field("type")?)
        }
        "argument_list" => {
            let call = up(1).filter(|c| c.kind_str() == "method_invocation")?;
            let at = kids(parent)
                .into_iter()
                .filter(|c| !is_comment(c))
                .position(|c| c.id() == n.id())?;
            let callee = path_of_callee_java(call, src)?;
            Some(
                (0..count)
                    .map(|j| {
                        let mut p = callee.clone();
                        p.push(lambda_param(at, j));
                        p
                    })
                    .collect(),
            )
        }
        _ => None,
    }
}

/// The path of what a Java method invocation calls: its object's path and
/// the method's name.
fn path_of_callee_java(call: Node, src: &[u8]) -> Option<Vec<String>> {
    let name = text(call.by_field("name")?, src);
    let mut p = match call.by_field("object") {
        Some(o) => path_of(o, src).filter(|p| !p.iter().any(|s| s == UNKNOWN))?,
        None => Vec::new(),
    };
    p.push(name);
    Some(p)
}

/// The name a C# indexer is declared under (`generic::KEYWORD_NAMES`).
pub const INDEXER: &str = "this[]";

/// C# element access as a use of an indexer: the receiver's path, the list of
/// arguments, and how it is used (`indexer` read, `indexer=` written, both
/// for `+=` and `++`, `indexer{}` named by an object initializer). An access
/// of a receiver the reader cannot name is none.
/// `up` is `n`'s parent, from the walk's ancestors (asked for every node).
fn csharp_indexer<'t>(
    n: Node<'t>,
    up: Option<Node<'t>>,
    src: &[u8],
) -> Option<(Vec<String>, Node<'t>, Vec<crate::facts::Context>)> {
    let (path, list) = match n.kind_str() {
        "element_access_expression" => {
            let list = n.by_field("subscript")?;
            let path = match n.by_field("expression") {
                Some(e) => path_of(e, src)?,
                // `base[i]`: the keyword is no named node
                None if kids(n).len() == 1
                    && src.get(n.start_byte()..n.start_byte() + 4) == Some(b"base".as_slice()) =>
                {
                    vec!["super".into()]
                }
                None => return None,
            };
            (path, list)
        }
        // `s?[0]`: the element of what the access is conditional on
        "element_binding_expression" => {
            let up = up?;
            if up.kind_str() == "conditional_access_expression" {
                (path_of(kids(up).into_iter().next()?, src)?, n)
            } else if up.kind_str() == "assignment_expression"
                && up.by_field("left").is_some_and(|l| l.id() == n.id())
            {
                // `new Bag { ["x"] = 1 }`
                let init = up.parent().filter(|i| i.kind_str() == "initializer_expression")?;
                let made =
                    init.parent().filter(|m| m.kind_str() == "object_creation_expression")?;
                let ty = made.by_field("type")?;
                return Some((path_of(ty, src)?, n, vec!["indexer{}"]));
            } else {
                return None;
            }
        }
        _ => return None,
    };
    if path.iter().any(|s| s == UNKNOWN) {
        return None;
    }
    let uses = match up {
        Some(a)
            if a.kind_str() == "assignment_expression"
                && a.by_field("left").is_some_and(|l| l.id() == n.id()) =>
        {
            let op = a.by_field("operator").map(|o| text(o, src)).unwrap_or_default();
            if op == "=" {
                vec!["indexer="]
            } else {
                vec!["indexer", "indexer="]
            }
        }
        Some(a)
            if matches!(a.kind_str(), "prefix_unary_expression" | "postfix_unary_expression")
                && {
                    let mut cursor = a.walk();
                    let incremented = a
                        .children(&mut cursor)
                        .any(|c| !c.is_named() && matches!(c.kind_str(), "++" | "--"));
                    incremented
                } =>
        {
            vec!["indexer", "indexer="]
        }
        _ => vec!["indexer"],
    };
    Some((path, list, uses))
}

/// C#: a query expression's scopes (its range variables, with the paths of
/// what they range over, up to an `into` and after it) and the query methods
/// its clauses call, each as the source's path and the method's name.
fn csharp_query<'t>(n: Node<'t>, src: &[u8]) -> (Vec<ClosureScope>, Vec<Vec<String>>) {
    let mut scopes: Vec<ClosureScope> = Vec::new();
    let mut calls: Vec<Vec<String>> = Vec::new();
    let mut params: Vec<Param> = Vec::new();
    let mut start = n.start_byte();
    let mut source: Option<Vec<String>> = None;
    let mut ordered = false;
    let mut clauses = 0usize;
    let named =
        |x: Node<'t>| kids(x).into_iter().filter(|c| !is_comment(c)).collect::<Vec<Node<'t>>>();
    let ranged = |x: Node| -> Option<Vec<String>> {
        let mut p = path_of(x, src).filter(|p| p[0] != UNKNOWN)?;
        p.push(ITERATED.into());
        Some(p)
    };
    let call = |source: &Option<Vec<String>>, name: &str, calls: &mut Vec<Vec<String>>| {
        if let Some(mut p) = source.clone() {
            p.push(name.into());
            if !calls.contains(&p) {
                calls.push(p);
            }
        }
    };
    let mut cursor = n.walk();
    let children: Vec<Node> = n.children(&mut cursor).collect();
    let mut i = 0;
    while i < children.len() {
        let c = children[i];
        match c.kind_str() {
            "from_clause" | "join_clause" => {
                let ks = named(c);
                let name = c
                    .by_field("name")
                    .or_else(|| ks.iter().copied().find(|x| x.kind_str() == "identifier"));
                let ty = c.by_field("type").and_then(|t| first_type(t, src));
                // the source: the first expression after `in`
                let mut cur = c.walk();
                let all: Vec<Node> = c.children(&mut cur).collect();
                let after_in = all.iter().position(|x| x.kind_str() == "in").and_then(|k| {
                    all[k + 1..].iter().copied().find(|x| x.is_named() && !is_comment(x))
                });
                if let Some(name) = name.map(|x| text(x, src)) {
                    let path = match &ty {
                        Some(t) => Some(t.clone()),
                        None => after_in.and_then(ranged),
                    };
                    params.push((name, path.clone().unwrap_or_default(), ty.is_some()));
                }
                if c.kind_str() == "join_clause" {
                    call(&source, "Join", &mut calls);
                } else if source.is_none() {
                    source = after_in.and_then(|x| path_of(x, src)).filter(|p| p[0] != UNKNOWN);
                } else {
                    call(&source, "SelectMany", &mut calls);
                }
                clauses += usize::from(source.is_some() && c.kind_str() != "from_clause");
            }
            "let_clause" => {
                let ks = named(c);
                if let (Some(name), Some(v)) = (ks.first(), ks.get(1)) {
                    let path = path_of(*v, src).filter(|p| p[0] != UNKNOWN);
                    params.push((text(*name, src), path.unwrap_or_default(), false));
                }
                call(&source, "Select", &mut calls);
                clauses += 1;
            }
            "where_clause" => {
                call(&source, "Where", &mut calls);
                clauses += 1;
            }
            "order_by_clause" => {
                for (k, _) in named(c).iter().enumerate() {
                    let first = k == 0 && !ordered;
                    call(&source, if first { "OrderBy" } else { "ThenBy" }, &mut calls);
                }
                ordered = true;
                clauses += 1;
            }
            "group_clause" => {
                call(&source, "GroupBy", &mut calls);
                clauses += 1;
            }
            "select_clause" => {
                // `select x` of the one range variable after other clauses is
                // no call (the standard's 12.20.3.4)
                let ks = named(c);
                let degenerate = params.len() == 1
                    && clauses > 0
                    && ks.len() == 1
                    && ks[0].kind_str() == "identifier"
                    && text(ks[0], src) == params[0].0;
                if !degenerate {
                    call(&source, "Select", &mut calls);
                }
            }
            "into" => {
                // a continuation: the names so far end here, `into g` begins
                if !params.is_empty() {
                    scopes.push((start, c.start_byte(), std::mem::take(&mut params)));
                }
                start = c.start_byte();
                if let Some(g) = children.get(i + 1).filter(|g| g.kind_str() == "identifier") {
                    // (a group: what was grouped, as a collection of it)
                    let path = source.clone().unwrap_or_default();
                    params.push((text(*g, src), path, false));
                    i += 1;
                }
                ordered = false;
            }
            _ => {}
        }
        i += 1;
    }
    if !params.is_empty() {
        scopes.push((start, n.end_byte(), params));
    }
    (scopes, calls)
}

/// C#: the user-defined operators an expression or statement uses: for each,
/// the paths whose types are asked for it (an operand's, or the type a cast
/// names), its name and the operands it is given.
#[allow(clippy::type_complexity)]
fn csharp_operator_uses<'t>(
    n: Node<'t>,
    src: &[u8],
    checked: bool,
) -> Vec<(Vec<Option<Vec<String>>>, String, Vec<Node<'t>>)> {
    let pathed = |x: Node| path_of(x, src);
    // (an operand the reader can name: no literal, no call's result)
    let plain = |x: Node| {
        matches!(
            x.kind_str(),
            "identifier"
                | "member_access_expression"
                | "this_expression"
                | "element_access_expression"
        )
    };
    // (`checked`: the nearest `checked` / `unchecked` around is `checked`)
    let mut out = Vec::new();
    match n.kind_str() {
        "binary_expression" => {
            let (Some(l), Some(r)) = (n.by_field("left"), n.by_field("right")) else {
                return out;
            };
            let op = n.by_field("operator").map(|o| text(o, src)).unwrap_or_default();
            if op == "&&" || op == "||" {
                let (test, bit) = if op == "&&" { ("false", "&") } else { ("true", "|") };
                out.push((vec![pathed(l), pathed(r)], format!("operator{bit}"), vec![l, r]));
                // (`operator true` / `operator false` are those of the type
                // that declares the `&` chosen: the path goes through it)
                let through = pathed(l).map(|mut p| {
                    p.push(format!("operator{bit}"));
                    p
                });
                out.push((vec![through], format!("operator {test}"), vec![l]));
                return out;
            }
            // (`(a, x) == (b, y)` compares element by element: each pair is
            // an `==` of its own, Roslyn's `BindTupleBinaryOperator`)
            if matches!(op.as_str(), "==" | "!=")
                && l.kind_str() == "tuple_expression"
                && r.kind_str() == "tuple_expression"
            {
                let parts = |t: Node<'t>| -> Vec<Node<'t>> {
                    kids(t)
                        .into_iter()
                        .filter(|c| !is_comment(c))
                        .map(|c| {
                            (c.kind_str() == "argument")
                                .then(|| kids(c).into_iter().last())
                                .flatten()
                                .unwrap_or(c)
                        })
                        .collect()
                };
                let (ls, rs) = (parts(l), parts(r));
                if ls.len() == rs.len() {
                    for (a, b) in ls.into_iter().zip(rs) {
                        out.push((vec![pathed(a), pathed(b)], format!("operator{op}"), vec![a, b]));
                    }
                }
                return out;
            }
            if let Some((_, op)) = csharp_operator(n, src) {
                let name = if checked && matches!(op.as_str(), "+" | "-" | "*" | "/") {
                    format!("operator checked {op}")
                } else {
                    format!("operator{op}")
                };
                out.push((vec![pathed(l), pathed(r)], name, vec![l, r]));
            }
        }
        "assignment_expression" | "prefix_unary_expression" | "postfix_unary_expression" => {
            if let Some((operand, op)) = csharp_operator(n, src) {
                let mut args = vec![operand];
                let mut asked = vec![pathed(operand)];
                if n.kind_str() == "assignment_expression" {
                    if let Some(r) = n.by_field("right") {
                        // (C# 14: an instance `void operator +=(T)` of the
                        // left operand's type is asked first, Roslyn's
                        // `BindCompoundAssignment`)
                        out.push((vec![pathed(operand)], format!("operator{op}="), vec![r]));
                        args.push(r);
                        asked.push(pathed(r));
                    }
                } else if matches!(op.as_str(), "++" | "--") {
                    // (C# 14: an instance `void operator ++()`, asked first)
                    out.push((vec![pathed(operand)], format!("operator{op}"), Vec::new()));
                }
                let name =
                    if checked && args.len() == 2 && matches!(op.as_str(), "+" | "-" | "*" | "/") {
                        format!("operator checked {op}")
                    } else {
                        format!("operator{op}")
                    };
                out.push((asked, name, args));
            }
        }
        // `if (flag)`, `while (flag)`, `flag ? a : b`: `operator true`
        "if_statement" | "while_statement" | "do_statement" | "conditional_expression" => {
            if let Some(c) = n.by_field("condition").filter(|c| plain(*c)) {
                out.push((vec![pathed(c)], "operator true".into(), vec![c]));
            }
        }
        // `(Meters)feet`: a conversion operator of either type
        "cast_expression" => {
            let (Some(t), Some(v)) = (n.by_field("type"), n.by_field("value")) else {
                return out;
            };
            if matches!(t.kind_str(), "identifier" | "predefined_type") && plain(v) {
                let name = format!("operator {}", text(t, src));
                let ty = (t.kind_str() == "identifier").then(|| vec![text(t, src)]);
                out.push((vec![ty, pathed(v)], name, vec![v]));
            }
        }
        // `byte b = digit;`: an implicit conversion operator of the value's type
        "variable_declaration" => {
            let Some(t) = n
                .by_field("type")
                .filter(|t| matches!(t.kind_str(), "identifier" | "predefined_type"))
            else {
                return out;
            };
            for d in kids(n).into_iter().filter(|c| c.kind_str() == "variable_declarator") {
                let value = kids(d).into_iter().skip(1).find(|c| c.is_named() && !is_comment(c));
                if let Some(v) = value.filter(|v| plain(*v)) {
                    out.push((vec![pathed(v)], format!("operator {}", text(t, src)), vec![v]));
                }
            }
        }
        _ => {}
    }
    out
}

/// Go's predeclared types, which an index never is.
const GO_PREDECLARED_TYPES: &[&str] = &[
    "any",
    "bool",
    "byte",
    "comparable",
    "complex64",
    "complex128",
    "error",
    "float32",
    "float64",
    "int",
    "int8",
    "int16",
    "int32",
    "int64",
    "rune",
    "string",
    "uint",
    "uint8",
    "uint16",
    "uint32",
    "uint64",
    "uintptr",
];

/// Go: whether `x[i]` is an instantiation with type arguments (`Map[int]`,
/// `NewStack[Item]`) rather than an index: every index is a type written as
/// one (`*T`, `[]T`, `map[K]V`, `pkg.T`), a predeclared type, or a
/// capitalized name after a capitalized operand (an index of a variable is
/// most often a lowercase name or a literal).
fn go_instantiation(n: Node, object: Node, src: &[u8]) -> bool {
    if crate::parse::current() != Some(crate::lang::Lang::Go) {
        return false;
    }
    let mut cursor = n.walk();
    let index: Vec<Node> = n.children_by_field_name("index", &mut cursor).collect();
    let capital = |x: &str| x.chars().next().is_some_and(|c| c.is_ascii_uppercase());
    let operand = text(object, src);
    let last = operand.rsplit('.').next().unwrap_or(&operand).to_string();
    !index.is_empty()
        && index.iter().all(|i| {
            let t = text(*i, src);
            matches!(
                i.kind_str(),
                "pointer_type"
                    | "slice_type"
                    | "array_type"
                    | "map_type"
                    | "channel_type"
                    | "generic_type"
                    | "qualified_type"
                    | "function_type"
                    | "interface_type"
                    | "struct_type"
                    | "type_elem"
            ) || GO_PREDECLARED_TYPES.contains(&t.as_str())
                || (i.kind_str() == "identifier" && capital(&t) && capital(&last))
        })
}

/// Go: an expression that gives a value and a bool when two names take it
/// (`m[k]`, `x.(T)`, `<-ch`).
fn go_comma_ok(v: Node, src: &[u8]) -> bool {
    crate::parse::current() == Some(crate::lang::Lang::Go)
        && (matches!(v.kind_str(), "index_expression" | "type_assertion_expression")
            || (v.kind_str() == "unary_expression" && text(v, src).trim_start().starts_with("<-")))
}

/// Go `<-ch`: the channel received from.
fn go_received<'t>(v: Node<'t>, src: &[u8]) -> Option<Node<'t>> {
    (crate::parse::current() == Some(crate::lang::Lang::Go)
        && v.kind_str() == "unary_expression"
        && text(v, src).trim_start().starts_with("<-"))
    .then(|| v.by_field("operand"))
    .flatten()
}

/// The type arguments of the type a callable declares it returns.
fn return_targs(def: Node, src: &[u8]) -> Vec<Vec<String>> {
    let mut cursor = def.walk();
    for (i, child) in def.children(&mut cursor).enumerate() {
        let result = match def.field_name_for_child(i as u32) {
            Some("return_type") | Some("returns") => true,
            Some("result") => child.kind_str() != "parameter_list",
            Some("type") => {
                !def.kind_str().contains("field") && !def.kind_str().contains("property")
            }
            Some(_) => false,
            None => {
                matches!(child.kind_str(), "user_type" | "nullable_type")
                    && def.kind_str() == "function_declaration"
            }
        };
        if result {
            return targs_of(child, src);
        }
    }
    Vec::new()
}

/// The type of the values of the map a type position names: `Map<K, V>`,
/// `dict[K, V]`, Go `map[K]V`, Swift `[K: V]`.
fn map_value(t: Node, src: &[u8]) -> Option<Vec<String>> {
    let mut stack = vec![(t, 0)];
    while let Some((n, depth)) = stack.pop() {
        match n.kind_str() {
            "map_type" => return n.by_field("value").and_then(|v| first_type(v, src)),
            "dictionary_type" => {
                let v = n.by_field("value").or_else(|| kids(n).get(1).copied())?;
                return first_type(v, src);
            }
            _ => {}
        }
        let args = kids(n).into_iter().find(|c| {
            matches!(
                c.kind_str(),
                "type_arguments"
                    | "type_argument_list"
                    | "template_argument_list"
                    | "type_parameter"
            )
        });
        if let Some(args) = args {
            let named = path_of(n, src).and_then(|p| p.last().cloned());
            if !named.is_some_and(|x| MAPS.contains(&x.as_str())) {
                return None;
            }
            let given: Vec<Node> = kids(args).into_iter().filter(|c| !is_comment(c)).collect();
            return match given.as_slice() {
                [_, v] => first_type(*v, src),
                _ => None,
            };
        }
        if depth < 3
            && matches!(
                n.kind_str(),
                "type_annotation"
                    | "nullable_type"
                    | "optional_type"
                    | "type"
                    | "pointer_type"
                    | "reference_type"
                    | "parenthesized_type"
                    | "generic_type"
                    | "user_type"
                    | "generic_name"
            )
        {
            stack.extend(kids(n).into_iter().map(|c| (c, depth + 1)));
        }
    }
    None
}

/// The operand types of an unannotated Rust tuple literal, in field order.
fn rust_tuple_value_parts(node: Node, src: &[u8]) -> Vec<Vec<String>> {
    if crate::parse::current() != Some(crate::lang::Lang::Rust) {
        return Vec::new();
    }
    let Some(value) = node.by_field("value").filter(|v| v.kind_str() == "tuple_expression") else {
        return Vec::new();
    };
    let parts: Option<Vec<_>> = kids(value).into_iter().map(|part| path_of(part, src)).collect();
    parts.filter(|parts| parts.len() >= 2).unwrap_or_default()
}

/// The element type an unannotated Rust array literal gives its local. An
/// unsuffixed integer element has Rust's default `i32` type. Keeping this in
/// `elem`, rather than `path`, does not mistake the array for one element.
fn rust_array_value_elem(node: Node, src: &[u8]) -> Option<Vec<String>> {
    if crate::parse::current() != Some(crate::lang::Lang::Rust) {
        return None;
    }
    let value = node.by_field("value")?;
    if value.kind_str() != "array_expression" {
        return None;
    }
    let first = kids(value).into_iter().next()?;
    if first.kind_str() == "integer_literal" {
        return Some(vec!["i32".to_string()]);
    }
    path_of(first, src)
}

/// Kotlin `val xs = listOf(Repo())`, `mutableListOf<Repo>()`, `buildList {
/// add(Repo()) }`: the element the factory's type argument or first element
/// gives (Kotlin's inference of the type parameter from the arguments, and
/// builder inference from the lambda's `add` calls).
fn kotlin_collection_elem(node: Node, src: &[u8]) -> Option<Vec<String>> {
    const FACTORIES: &[&str] = &[
        "listOf",
        "mutableListOf",
        "arrayListOf",
        "listOfNotNull",
        "setOf",
        "mutableSetOf",
        "hashSetOf",
        "linkedSetOf",
        "sortedSetOf",
        "arrayOf",
        "sequenceOf",
        "emptyList",
        "emptySet",
        "buildList",
        "buildSet",
    ];
    if crate::parse::current() != Some(crate::lang::Lang::Kotlin)
        || node.kind_str() != "property_declaration"
    {
        return None;
    }
    let value = value_node(node).filter(|v| v.kind_str() == "call_expression")?;
    let callee = kids(value).into_iter().next().filter(|c| c.kind_str() == "simple_identifier")?;
    let name = text(callee, src);
    if !FACTORIES.contains(&name.as_str()) {
        return None;
    }
    let suffix = kids(value).into_iter().find(|c| c.kind_str() == "call_suffix")?;
    if let Some(t) = kids(suffix).into_iter().find(|c| c.kind_str() == "type_arguments") {
        return kids(t).into_iter().next().and_then(|p| first_type(p, src));
    }
    if name.starts_with("build") {
        // the first `add(x)` written directly in the builder's lambda
        let lambda = kids(suffix)
            .into_iter()
            .find(|c| c.kind_str() == "annotated_lambda")
            .and_then(|a| kids(a).into_iter().find(|c| c.kind_str() == "lambda_literal"))?;
        let stmts = kids(lambda).into_iter().find(|c| c.kind_str() == "statements")?;
        return kids(stmts).into_iter().find_map(|st| {
            let parts = kids(st);
            if st.kind_str() != "call_expression"
                || parts.first().map(|c| text(*c, src)).as_deref() != Some("add")
            {
                return None;
            }
            kotlin_first_argument(parts.get(1)?, src)
        });
    }
    kotlin_first_argument(&suffix, src)
}

/// The path of the first value argument of a Kotlin `call_suffix`.
fn kotlin_first_argument(suffix: &Node, src: &[u8]) -> Option<Vec<String>> {
    let args = kids(*suffix).into_iter().find(|c| c.kind_str() == "value_arguments")?;
    let arg = kids(args).into_iter().find(|c| c.kind_str() == "value_argument")?;
    let expr = kids(arg).into_iter().last()?;
    path_of(expr, src)
}

/// The creation a Java `var` declaration of one variable is given (`var xs
/// = new ArrayList<Repo>();`), when it makes no anonymous class.
fn java_var_creation<'t>(n: Node<'t>, src: &[u8]) -> Option<Node<'t>> {
    if crate::parse::current() != Some(crate::lang::Lang::Java)
        || n.kind_str() != "local_variable_declaration"
        || n.by_field("type").is_none_or(|t| text(t, src) != "var")
    {
        return None;
    }
    let mut cursor = n.walk();
    let decls: Vec<Node> = n.children_by_field_name("declarator", &mut cursor).collect();
    let [one] = decls.as_slice() else { return None };
    one.by_field("value").filter(|v| {
        v.kind_str() == "object_creation_expression"
            && !kids(*v).iter().any(|c| c.kind_str() == "class_body")
    })
}

/// The element type of the collection a declaration or a parameter is
/// written as.
fn written_elem(node: Node, src: &[u8]) -> Option<Vec<String>> {
    // Java `Repo r[]`: the brackets after the name make the type an array
    // of the one written (JLS 10.2)
    if crate::parse::current() == Some(crate::lang::Lang::Java) {
        let ty = node.by_field("type").filter(|t| t.kind_str() != "array_type");
        let dims = std::iter::once(node)
            .chain(node.by_field("declarator"))
            .any(|n| n.by_field("dimensions").is_some());
        if let (Some(ty), true) = (ty, dims) {
            return first_type(ty, src);
        }
    }
    let mut places = vec![node];
    places.extend(
        kids(node).into_iter().filter(|c| {
            c.kind_str().ends_with("declaration") || c.kind_str().ends_with("declarator")
        }),
    );
    places.into_iter().find_map(|n| {
        n.by_field("type").and_then(|t| elem_type(t, src)).or_else(|| {
            kids(n)
                .into_iter()
                .find(|c| {
                    matches!(
                        c.kind_str(),
                        "user_type" | "type_annotation" | "nullable_type" | "array_type"
                    )
                })
                .and_then(|t| elem_type(t, src))
        })
    })
}

/// The type of the keys of the map a type position names (see `map_value`).
fn map_key(t: Node, src: &[u8]) -> Option<Vec<String>> {
    let mut stack = vec![(t, 0)];
    while let Some((n, depth)) = stack.pop() {
        match n.kind_str() {
            "map_type" => return n.by_field("key").and_then(|k| first_type(k, src)),
            "dictionary_type" => {
                let k = n.by_field("key").or_else(|| kids(n).first().copied())?;
                return first_type(k, src);
            }
            _ => {}
        }
        if let Some((name, given)) = generic_args(n, src) {
            if !MAPS.contains(&name.as_str()) {
                return None;
            }
            return match given.as_slice() {
                [k, _] => first_type(*k, src),
                _ => None,
            };
        }
        if depth < 3
            && matches!(
                n.kind_str(),
                "type_annotation" | "nullable_type" | "optional_type" | "type"
            )
        {
            stack.extend(kids(n).into_iter().map(|c| (c, depth + 1)));
        }
    }
    None
}

/// The key type of the map a declaration writes for what it declares.
fn written_key(node: Node, src: &[u8]) -> Option<Vec<String>> {
    let mut places = vec![node];
    places.extend(
        kids(node).into_iter().filter(|c| {
            c.kind_str().ends_with("declaration") || c.kind_str().ends_with("declarator")
        }),
    );
    places.into_iter().find_map(|n| match n.by_field("type") {
        Some(t) => map_key(t, src),
        None => kids(n)
            .into_iter()
            .find(|c| {
                matches!(
                    c.kind_str(),
                    "user_type" | "type_annotation" | "nullable_type" | "dictionary_type"
                )
            })
            .and_then(|t| map_key(t, src)),
    })
}

/// The key type of the map a callable declares it returns.
fn return_key(def: Node, src: &[u8]) -> Option<Vec<String>> {
    let mut cursor = def.walk();
    for (i, child) in def.children(&mut cursor).enumerate() {
        let result = match def.field_name_for_child(i as u32) {
            Some("return_type") | Some("returns") => true,
            Some("result") => child.kind_str() != "parameter_list",
            Some("type") => {
                !def.kind_str().contains("field") && !def.kind_str().contains("property")
            }
            Some(_) => false,
            None => {
                matches!(child.kind_str(), "user_type" | "nullable_type")
                    && def.kind_str() == "function_declaration"
            }
        };
        if result {
            return map_key(child, src);
        }
    }
    None
}

/// Whether a declaration writes a map's type for what it declares.
fn written_keyed(node: Node, src: &[u8]) -> bool {
    let mut places = vec![node];
    places.extend(
        kids(node).into_iter().filter(|c| {
            c.kind_str().ends_with("declaration") || c.kind_str().ends_with("declarator")
        }),
    );
    places.into_iter().any(|n| match n.by_field("type") {
        Some(t) => map_value(t, src).is_some(),
        None => kids(n)
            .into_iter()
            .find(|c| {
                matches!(
                    c.kind_str(),
                    "user_type" | "type_annotation" | "nullable_type" | "dictionary_type"
                )
            })
            .is_some_and(|t| map_value(t, src).is_some()),
    })
}

/// Whether a callable declares it returns a map.
fn return_keyed(def: Node, src: &[u8]) -> bool {
    let mut cursor = def.walk();
    for (i, child) in def.children(&mut cursor).enumerate() {
        let result = match def.field_name_for_child(i as u32) {
            Some("return_type") | Some("returns") => true,
            Some("result") => {
                // Go `(map[string]*Foo, error)`: the first result
                if child.kind_str() == "parameter_list" {
                    return kids(child).into_iter().next().is_some_and(|f| written_keyed(f, src));
                }
                true
            }
            Some("type") => {
                !def.kind_str().contains("field") && !def.kind_str().contains("property")
            }
            Some(_) => false,
            None => {
                matches!(child.kind_str(), "user_type" | "nullable_type")
                    && def.kind_str() == "function_declaration"
            }
        };
        if result {
            return map_value(child, src).is_some();
        }
    }
    false
}

/// Whether a declaration writes a sealed wrapper for what it declares
/// (`opt: Optional<Foo>`, `Arc<Mutex<Pool>> pool`): the places
/// `written_type` reads.
fn written_sealed(node: Node, src: &[u8]) -> bool {
    let mut places = vec![node];
    places.extend(
        kids(node).into_iter().filter(|c| {
            c.kind_str().ends_with("declaration") || c.kind_str().ends_with("declarator")
        }),
    );
    places.into_iter().any(|n| match n.by_field("type") {
        Some(t) => sealed_type(t, src),
        None => kids(n)
            .into_iter()
            .find(|c| matches!(c.kind_str(), "user_type" | "type_annotation" | "nullable_type"))
            .is_some_and(|t| sealed_type(t, src)),
    })
}

/// What a callable declares it returns, when that is a wrapper around a
/// type (`-> Option<Foo>`, `Promise<Foo>`, `Task<Foo>`, `Box<dyn Foo>`): the
/// type, and whether the wrapper holds it closed.
fn return_wraps(def: Node, src: &[u8]) -> Option<(Vec<String>, bool)> {
    let mut cursor = def.walk();
    for (i, child) in def.children(&mut cursor).enumerate() {
        let result = match def.field_name_for_child(i as u32) {
            Some("return_type") | Some("returns") => true,
            // (Go has no wrappers, and its results are a list)
            Some("result") => child.kind_str() != "parameter_list",
            Some("type") => {
                !def.kind_str().contains("field") && !def.kind_str().contains("property")
            }
            Some(_) => false,
            None => {
                matches!(child.kind_str(), "user_type" | "nullable_type")
                    && def.kind_str() == "function_declaration"
            }
        };
        if result {
            if !wrapper_named(child, src) {
                return None;
            }
            return first_type(child, src).map(|inner| (inner, sealed_type(child, src)));
        }
    }
    None
}

/// Go 1.23's iterator element: in `func(yield func(T) bool)`, the first
/// parameter of the `yield` callback. The callable may be the iterator itself
/// or a function returning it.
fn go_yield_elem(def: Node, src: &[u8]) -> Option<Vec<String>> {
    if crate::parse::current() != Some(crate::lang::Lang::Go) {
        return None;
    }
    let callback = |function: Node| {
        let params = function.by_field("parameters")?;
        let yield_param =
            kids(params).into_iter().find(|p| p.kind_str() == "parameter_declaration")?;
        let yielded = yield_param.by_field("type")?.by_field("parameters")?;
        let first = kids(yielded).into_iter().find(|p| p.kind_str() == "parameter_declaration")?;
        first_type(first.by_field("type")?, src)
    };
    let callback_types = |function: Node| {
        let params = function.by_field("parameters")?;
        let yield_param =
            kids(params).into_iter().find(|p| p.kind_str() == "parameter_declaration")?;
        let mut types = Vec::new();
        types_in(yield_param.by_field("type")?, src, "", &mut types);
        types.into_iter().next().map(|(p, _)| p)
    };
    if let Some(params) = def.by_field("parameters") {
        let direct = kids(params)
            .into_iter()
            .filter(|p| p.kind_str() == "parameter_declaration")
            .filter_map(|p| p.by_field("type"))
            .filter(|t| t.kind_str() == "function_type")
            .find_map(callback_types);
        if direct.is_some() {
            return direct;
        }
    }
    def.by_field("result").filter(|r| r.kind_str() == "function_type").and_then(callback)
}

/// The element type of the collection a callable declares it returns.
fn return_elem(def: Node, src: &[u8]) -> Option<Vec<String>> {
    let mut cursor = def.walk();
    for (i, child) in def.children(&mut cursor).enumerate() {
        let result = match def.field_name_for_child(i as u32) {
            Some("return_type") | Some("returns") => true,
            Some("result") => {
                // Go `([]Foo, error)`: the first result
                if child.kind_str() == "parameter_list" {
                    return kids(child).into_iter().next().and_then(|f| written_elem(f, src));
                }
                true
            }
            Some("type") => {
                !def.kind_str().contains("field") && !def.kind_str().contains("property")
            }
            Some(_) => false,
            None => {
                matches!(child.kind_str(), "user_type" | "nullable_type")
                    && def.kind_str() == "function_declaration"
            }
        };
        if result {
            return elem_type(child, src);
        }
    }
    None
}

/// `xs[0]` as the value a declaration holds: an element of `xs`.
fn indexed(decl: Node, src: &[u8]) -> Option<Vec<String>> {
    fn subscript(v: Node) -> bool {
        matches!(
            v.kind_str(),
            "subscript_expression"
                | "index_expression"
                | "element_access_expression"
                | "indexing_expression"
                | "subscript"
                | "element_reference"
                | "array_access"
        )
    }
    let v = value_node(decl).filter(|v| subscript(*v)).or_else(|| {
        kids(decl).into_iter().find_map(|c| {
            subscript(c).then_some(c).or_else(|| kids(c).into_iter().find(|x| subscript(*x)))
        })
    })?;
    let object = ["object", "operand", "value", "expression", "array"]
        .iter()
        .find_map(|f| v.by_field(f))
        .or_else(|| kids(v).into_iter().next())?;
    let mut path = path_of(object, src).filter(|p| p[0] != UNKNOWN)?;
    path.push(ELEMENT.into());
    Some(path)
}

/// Methods whose lambda takes an element of the receiver first.
const ITERATION_METHODS: &[&str] = &[
    "forEach",
    "map",
    "filter",
    "any",
    "all",
    "none",
    "find",
    "first",
    "last",
    "firstOrNull",
    "lastOrNull",
    "single",
    "singleOrNull",
    "count",
    "sumOf",
    "maxBy",
    "minBy",
    "maxByOrNull",
    "minByOrNull",
    "sortedBy",
    "sortedByDescending",
    "groupBy",
    "associateBy",
    "associate",
    "associateWith",
    "flatMap",
    "mapNotNull",
    "filterNot",
    "takeWhile",
    "dropWhile",
    "partition",
    "onEach",
    "each",
    "select",
    "reject",
    "collect",
    "detect",
    "find_all",
    "filter_map",
    "each_with_object",
    "for_each",
    "Where",
    "Select",
    "Any",
    "All",
    "First",
    "FirstOrDefault",
    "Single",
    "SingleOrDefault",
    "OrderBy",
    "OrderByDescending",
    "ForEach",
    "some",
    "every",
    "findIndex",
    "findLast",
    "compactMap",
    "allSatisfy",
    "contains",
    "removeAll",
    "joinToString",
    "distinctBy",
    "indexOfFirst",
    "sort_by",
    "group_by",
    "flat_map",
    "min_by",
    "max_by",
    "for_each",
    "ForEach",
    "each",
    "each_with_index",
    "onEach",
    "mapNotNull",
    "flatMap",
    "filterNot",
    "sortedBy",
    "sortedByDescending",
    "groupBy",
    "associateBy",
    "associateWith",
    "associate",
    "partition",
    "takeWhile",
    "dropWhile",
    "indexOfFirst",
    "firstNotNullOfOrNull",
    "some",
    "every",
    "findLast",
    "findIndex",
    "Where",
    "Select",
    "SelectMany",
    "Any",
    "All",
    "First",
    "FirstOrDefault",
    "Single",
    "SingleOrDefault",
    "Last",
    "LastOrDefault",
    "Count",
    "OrderBy",
    "OrderByDescending",
    "GroupBy",
    "ToDictionary",
    "RemoveAll",
    "Find",
    "FindAll",
    "Exists",
    "select",
    "reject",
    "detect",
    "find_all",
    "collect",
    "flat_map",
    "filter_map",
    "sort_by",
    "group_by",
    "min_by_key",
    "max_by_key",
    "sort_by_key",
    "position",
    "take_while",
    "skip_while",
    "inspect",
    "retain",
    "compactMap",
    "contains",
    "allSatisfy",
    "anyMatch",
    "allMatch",
    "noneMatch",
    "removeIf",
    "peek",
    "ifPresent",
    "sumBy",
    "maxOf",
    "minOf",
    "maxByOrNull",
    "minByOrNull",
];

/// Methods whose lambda takes an index, then an element of the receiver.
const INDEXED_METHODS: &[&str] =
    &["forEachIndexed", "mapIndexed", "mapIndexedNotNull", "filterIndexed", "onEachIndexed"];

/// Methods whose lambda takes an accumulator, then an element.
const FOLDING_METHODS: &[&str] = &["fold", "Aggregate", "inject", "reduce", "reduceRight"];

/// `xs.fold(Acc()) { … }`, C# `Aggregate(seed, …)`, Ruby `inject(init)`, JS
/// `reduce(f, init)`: the path of the initial value, which the result and
/// the accumulator are.
fn fold_init(anc: &[Node], _lambda: Node, src: &[u8]) -> Option<Vec<String>> {
    let call = anc.iter().rev().take(5).find(|a| is_call_kind(a.kind_str()))?;
    fold_value(*call, src)
}

fn fold_value(call: Node, src: &[u8]) -> Option<Vec<String>> {
    let (_, path) = callee(call, src)?;
    let method = path.last()?;
    let (list, _) = argument_list(call)?;
    let args: Vec<Node> = kids(list?)
        .into_iter()
        .filter(|c| !is_comment(c))
        .map(|a| {
            if a.kind_str().contains("argument") {
                kids(a).into_iter().last().unwrap_or(a)
            } else {
                a
            }
        })
        .collect();
    let init = match (method.as_str(), args.as_slice()) {
        ("fold" | "Aggregate" | "inject", [init, ..]) if !is_closure(init.kind_str()) => *init,
        // JS `xs.reduce((acc, x) => …, init)`
        ("reduce", [f, init]) if is_closure(f.kind_str()) => *init,
        _ => return None,
    };
    value_type(init, src).or_else(|| path_of(init, src)).filter(|p| p[0] != UNKNOWN)
}

/// Methods whose lambda takes the receiver itself.
const SELF_METHODS: &[&str] = &["let", "also", "takeIf", "takeUnless", "tap", "then"];

/// The name of the one parameter a lambda that declares none has: Kotlin
/// `it`, Swift `$0` (read as `0`).
fn implicit_parameter(n: Node) -> Option<&'static str> {
    if n.kind_str() != "lambda_literal"
        || n.by_field("type").is_some()
        || kids(n).iter().any(|c| c.kind_str() == "lambda_parameters")
    {
        return None;
    }
    // the two grammars share the node's kind
    let swift = n.language().name().is_some_and(|l| l == "swift");
    Some(if swift { "0" } else { "it" })
}

/// The call a lambda is given to: which of its parameters is the element,
/// the path of the receiver, and whether that parameter is an element of
/// it (else the receiver itself, `x.let { … }`).
fn iterated_on(anc: &[Node], n: Node, src: &[u8]) -> Option<(usize, Vec<String>, bool)> {
    let lambda_start = n.start_byte();
    let call = anc.iter().rev().take(5).find(|a| is_call_kind(a.kind_str()))?;
    let (_, path) = callee(*call, src)?;
    // given to the call, not the receiver the call is made on
    let receiver_end = ["function", "object", "receiver"]
        .iter()
        .find_map(|f| call.by_field(f))
        .or_else(|| kids(*call).into_iter().next())
        .map_or(0, |r| r.end_byte());
    if path.len() < 2 || path[0] == UNKNOWN || lambda_start < receiver_end {
        return None;
    }
    let (method, receiver) = path.split_last()?;
    let mut of = receiver.to_vec();
    let of = std::mem::take(&mut of);
    if ITERATION_METHODS.contains(&method.as_str()) {
        Some((0, of, true))
    } else if INDEXED_METHODS.contains(&method.as_str())
        || FOLDING_METHODS.contains(&method.as_str())
    {
        Some((1, of, true))
    } else if SELF_METHODS.contains(&method.as_str()) {
        Some((0, of, false))
    } else {
        None
    }
}

/// `xs.zip(ys)` (Kotlin, Rust, Swift) or Python `zip(xs, ys)`: the paths of
/// the two collections zipped.
fn zipped(n: Node, src: &[u8]) -> Option<(Vec<String>, Vec<String>)> {
    if !is_call_kind(n.kind_str()) {
        return None;
    }
    let (_, path) = callee(n, src)?;
    let (method, of) = path.split_last()?;
    if method != "zip" {
        return None;
    }
    let (list, _) = argument_list(n)?;
    let args: Vec<Node> = kids(list?)
        .into_iter()
        .filter(|c| !is_comment(c))
        .map(|a| {
            if a.kind_str().contains("argument") {
                kids(a).into_iter().last().unwrap_or(a)
            } else {
                a
            }
        })
        .collect();
    let named = |a: &Node| path_of(*a, src).filter(|p| p[0] != UNKNOWN);
    match (of.is_empty(), args.as_slice()) {
        (false, [other]) => Some((of.to_vec(), named(other)?)),
        (true, [a, b]) => Some((named(a)?, named(b)?)),
        _ => None,
    }
}

/// Whether a lambda's one parameter is a pair taken apart: Kotlin `{ (k, v)
/// -> … }`, JS `([k, v]) => …`, Rust `|(k, v)|`.
fn destructures_pair(n: Node) -> bool {
    let first = match n.kind_str() {
        "lambda_literal" => kids(n)
            .into_iter()
            .find(|c| c.kind_str() == "lambda_parameters")
            .and_then(|ps| kids(ps).into_iter().next()),
        _ => ["parameters", "parameter"].iter().find_map(|f| n.by_field(f)).and_then(|ps| {
            if matches!(ps.kind_str(), "array_pattern" | "tuple_pattern") {
                Some(ps)
            } else {
                kids(ps).into_iter().next()
            }
        }),
    };
    first.is_some_and(|p| {
        matches!(p.kind_str(), "multi_variable_declaration" | "array_pattern" | "tuple_pattern")
            && kids(p).len() == 2
    })
}

/// The two names of a pair taken apart (`(k, v)`, `[k, v]`, `k, v`), when
/// each is one name.
fn pair_names(var: Node, src: &[u8]) -> Option<(String, String)> {
    if !matches!(
        var.kind_str(),
        "multi_variable_declaration"
            | "tuple_pattern"
            | "pattern_list"
            | "array_pattern"
            | "pattern"
            | "parenthesized_variable_designation"
    ) {
        return None;
    }
    let one = |c: Node| -> Option<String> {
        match c.kind_str() {
            "identifier" | "simple_identifier" => bound_name(c, src),
            "variable_declaration" | "pattern" => match kids(c).as_slice() {
                [x] if matches!(x.kind_str(), "identifier" | "simple_identifier") => {
                    bound_name(*x, src)
                }
                _ => None,
            },
            _ => None,
        }
    };
    match kids(var).into_iter().filter(|c| !is_comment(c)).collect::<Vec<_>>().as_slice() {
        [a, b] => Some((one(*a)?, one(*b)?)),
        _ => None,
    }
}

/// The variables of a loop over a collection, and the paths of what they
/// are: one name is what the iteration gives (`[*]`), two taken apart are a
/// key or index and the value beside it (`[v]`), Go's `range` its own pair.
fn loop_variable(n: Node, src: &[u8], anc: &[Node]) -> Vec<(String, Vec<String>)> {
    if crate::parse::current() == Some(crate::lang::Lang::Rust)
        && n.kind_str() == "for_expression"
        && n.by_field("pattern").is_some_and(|p| p.kind_str() != "identifier")
        && (n.by_field("pattern").is_some_and(|p| pair_names(p, src).is_none())
            || n.by_field("value").is_some_and(|v| {
                rust_parameter_type(v, src, anc)
                    .and_then(first_type_argument)
                    .is_some_and(|t| t.kind_str() == "tuple_type")
            }))
    {
        return Vec::new();
    }
    loop_vars(n, src).unwrap_or_default()
}

fn loop_vars(n: Node, src: &[u8]) -> Option<Vec<(String, Vec<String>)>> {
    let k = n.kind_str();
    let (var, iterable) = match k {
        // Go `for k, x := range xs`: the second name is the element (or a
        // map's value), the first the key; one name alone is the first.
        // (Of a slice the first is an index the walk types as an element:
        // a program that compiles uses no member of an int, so it names
        // nothing either way; of a channel it is the element.)
        "range_clause" => {
            // (`for _, current = range repos`: assigns, declares nothing)
            if !text(n, src).contains(":=") {
                return None;
            }
            let left: Vec<Node> = kids(n.by_field("left")?)
                .into_iter()
                .filter(|c| c.kind_str() == "identifier")
                .collect();
            let of = path_of(n.by_field("right")?, src).filter(|p| p[0] != UNKNOWN)?;
            let mut out = Vec::new();
            for (i, var) in left.iter().enumerate().take(2) {
                let name = text(*var, src);
                if name == "_" {
                    continue;
                }
                let mut path = of.clone();
                path.push(if i == 0 { KEY.into() } else { ELEMENT.into() });
                out.push((name, path));
            }
            return Some(out);
        }
        "for_statement"
        | "enhanced_for_statement"
        | "foreach_statement"
        | "for_in_statement"
        | "for_expression"
        | "for_in_clause"
        | "for_range_loop"
        | "for" => {
            // a type written for the variable types it already
            if n.by_field("type").is_some_and(|t| first_type(t, src).is_some()) {
                return None;
            }
            let var = ["left", "name", "pattern", "item", "declarator"]
                .iter()
                .find_map(|f| n.by_field(f))
                .or_else(|| {
                    kids(n).into_iter().find(|c| {
                        matches!(
                            c.kind_str(),
                            "variable_declaration" | "multi_variable_declaration"
                        )
                    })
                })?;
            let iterable = ["right", "value", "collection"]
                .iter()
                .find_map(|f| n.by_field(f))
                .or_else(|| {
                    // Kotlin: the expression after the variable
                    let ks = kids(n);
                    let at = ks.iter().position(|c| c.id() == var.id())?;
                    ks.get(at + 1).copied()
                })?;
            // JS `for (k in obj)` names keys, not elements
            let mut cursor = n.walk();
            if k == "for_in_statement" && !n.children(&mut cursor).any(|c| c.kind_str() == "of") {
                return None;
            }
            (var, iterable)
        }
        _ => return None,
    };
    // (a Rust pattern of a loop other than a pair of names is
    // `bound_by_pattern`'s; a typed pair is sorted out in `loop_variable`)
    if crate::parse::current() == Some(crate::lang::Lang::Rust)
        && var.kind_str() != "identifier"
        && pair_names(var, src).is_none()
    {
        return None;
    }
    // C# `foreach (var (n, (i, t)) in xs)`: a list of any length, a list in
    // it the parts of that part
    if crate::parse::current() == Some(crate::lang::Lang::CSharp)
        && var.kind_str() == "tuple_pattern"
        && kids(var).iter().any(|c| c.kind_str() == "tuple_pattern")
    {
        fn parts(p: Node, of: &[String], src: &[u8], out: &mut Vec<(String, Vec<String>)>) {
            for (i, c) in kids(p).into_iter().filter(|c| !is_comment(c)).enumerate() {
                let mut path = of.to_vec();
                path.push(tuple_part(i));
                if c.kind_str() == "tuple_pattern" {
                    parts(c, &path, src, out);
                } else if c.kind_str() == "identifier" && text(c, src) != "_" {
                    out.push((text(c, src), path));
                }
            }
        }
        let mut of = path_of(iterable, src).filter(|p| p[0] != UNKNOWN)?;
        of.push(ITERATED.into());
        let mut out = Vec::new();
        parts(var, &of, src, &mut out);
        return Some(out);
    }
    if let Some((key, value)) = pair_names(var, src) {
        // `for ((a, b) in xs.zip(ys))`, Python `zip(xs, ys)`: one of each
        if let Some((left, right)) = zipped(iterable, src) {
            let mut out = Vec::new();
            for (name, mut of) in [(key, left), (value, right)] {
                of.push(ITERATED.into());
                out.push((name, of));
            }
            out.retain(|(n, _)| n != "_");
            return Some(out);
        }
        // Python `for i, x in enumerate(xs)`: an index and an element of xs
        if crate::parse::current() == Some(crate::lang::Lang::Python)
            && iterable.kind_str() == "call"
            && iterable.by_field("function").is_some_and(|f| text(f, src) == "enumerate")
        {
            let arg = iterable
                .by_field("arguments")
                .and_then(|a| kids(a).into_iter().find(|c| c.is_named() && !is_comment(c)));
            let mut of = arg.and_then(|a| path_of(a, src)).filter(|p| p[0] != UNKNOWN)?;
            of.push(ITERATED.into());
            let out = vec![(key, Vec::new()), (value, of)];
            return Some(out.into_iter().filter(|(n, _)| n != "_").collect());
        }
        let of = path_of(iterable, src).filter(|p| p[0] != UNKNOWN)?;
        // C# `foreach (var (a, b) in xs)`: the parts of each element
        if crate::parse::current() == Some(crate::lang::Lang::CSharp) {
            let out = [key, value].into_iter().enumerate().map(|(i, name)| {
                let mut p = of.clone();
                p.push(ITERATED.into());
                p.push(tuple_part(i));
                (name, p)
            });
            return Some(out.filter(|(n, _)| n != "_").collect());
        }
        let mut first = of.clone();
        first.push(KEY.into());
        let mut path = of;
        path.push(VALUE.into());
        let out = vec![(key, first), (value, path)];
        return Some(out.into_iter().filter(|(n, _)| n != "_").collect());
    }
    // one name, not a pattern of several
    let name = match var.kind_str() {
        "identifier" | "simple_identifier" | "variable_name" => bound_name(var, src)?,
        // C++ `auto& r`, `auto* r`
        "reference_declarator" | "pointer_declarator" => {
            let inner = kids(var).into_iter().find(|c| c.kind_str() == "identifier")?;
            bound_name(inner, src)?
        }
        "variable_declaration" | "pattern" | "value_binding_pattern" => {
            let ks = kids(var);
            let ids: Vec<&Node> = ks
                .iter()
                .filter(|c| matches!(c.kind_str(), "identifier" | "simple_identifier"))
                .collect();
            // (Swift `for case let item? in xs`: `let` and one name)
            let swift_let = ks.len() == 2
                && ks.iter().any(|c| c.kind_str() == "value_binding_pattern")
                && crate::parse::current() == Some(crate::lang::Lang::Swift);
            match ids.as_slice() {
                [one] if ks.len() == 1 || var.kind_str() == "variable_declaration" || swift_let => {
                    bound_name(**one, src)?
                }
                _ => return None,
            }
        }
        _ => return None,
    };
    if name == "_" {
        return None;
    }
    let mut path = path_of(iterable, src).filter(|p| p[0] != UNKNOWN)?;
    path.push(ITERATED.into());
    // Swift `for case let item? in xs`: the element opened
    if crate::parse::current() == Some(crate::lang::Lang::Swift)
        && text(var, src).trim_end().ends_with('?')
    {
        path.push(OPENED.into());
    }
    Some(vec![(name, path)])
}

/// The type a declaration writes for what it declares (`val x: Foo`, `Foo x`,
/// `x: Foo = …`): on the declaration or on the declarator one level down.
fn written_type(node: Node, src: &[u8]) -> Option<Vec<String>> {
    let mut places = vec![node];
    places.extend(
        kids(node).into_iter().filter(|c| {
            c.kind_str().ends_with("declaration") || c.kind_str().ends_with("declarator")
        }),
    );
    places.into_iter().find_map(|n| {
        let field = n.by_field("type");
        field.and_then(|t| first_type(t, src).or_else(|| predefined(t, src))).or_else(|| {
            kids(n)
                .into_iter()
                .find(|c| matches!(c.kind_str(), "user_type" | "type_annotation" | "nullable_type"))
                .and_then(|t| first_type(t, src))
        })
    })
}

/// The primitive type a Java declaration writes (`boolean`, `int`, `double`):
/// the path of a written type leaves it empty.
fn java_primitive_type(node: Node, src: &[u8]) -> Option<String> {
    node.by_field("type")
        .filter(|t| {
            matches!(t.kind_str(), "integral_type" | "floating_point_type" | "boolean_type")
        })
        .map(|t| text(t, src))
}

/// A Java array of a primitive a declaration writes (`int[]`, `long[]`), as
/// written: its element is that primitive.
fn java_primitive_array(node: Node, src: &[u8]) -> Option<String> {
    let t = node.by_field("type").filter(|t| t.kind_str() == "array_type")?;
    let element = t.by_field("element")?;
    matches!(element.kind_str(), "integral_type" | "floating_point_type" | "boolean_type")
        .then(|| format!("{}[]", text(element, src)))
}

/// The first name of the outer type a declaration writes (see
/// `Def::written_head`).
fn written_head(node: Node, src: &[u8]) -> Option<String> {
    let t = std::iter::once(node)
        .chain(kids(node).into_iter().filter(|c| {
            c.kind_str().ends_with("declaration") || c.kind_str().ends_with("declarator")
        }))
        .find_map(|n| n.by_field("type"))?;
    // (as written: the readers of types drop a C++ namespace)
    let written = text(t, src);
    let head =
        written.split(|c: char| !(c.is_alphanumeric() || c == '_')).find(|s| !s.is_empty())?;
    Some(head.to_string())
}

/// A type of the language itself, as written (C# `string`, `string?`): no
/// type of the project, but what an extension can be written for.
fn predefined(t: Node, src: &[u8]) -> Option<Vec<String>> {
    let t = if t.kind_str() == "nullable_type" { kids(t).into_iter().next()? } else { t };
    (t.kind_str() == "predefined_type").then(|| vec![text(t, src)])
}

/// What constructs the value a declaration holds (`Settings()`).
/// The call a declaration's value is, and its arguments: `mongoose.model`,
/// `['Article']` of `const Article = mongoose.model('Article')`.
fn value_call<'t>(node: Node<'t>) -> Option<(Node<'t>, Vec<Node<'t>>)> {
    let v = value_node(node)?;
    if v.kind_str() != "call_expression" {
        return None;
    }
    let args = v.by_field("arguments")?;
    Some((v.by_field("function")?, kids(args).into_iter().filter(|c| !is_comment(c)).collect()))
}

/// JS `var req = Object.create(http.IncomingMessage.prototype)`: the path of
/// what the object is created from (see `Def::created_from`).
fn created_from(node: Node, src: &[u8]) -> Option<Vec<String>> {
    let (callee, args) = value_call(node)?;
    (path_of(callee, src)? == ["Object", "create"]).then_some(())?;
    path_of(*args.first()?, src)
}

/// JS `const Article = mongoose.model('Article')`: the model's name (see
/// `Def::model_name`).
fn model_named(node: Node, src: &[u8]) -> Option<String> {
    let (callee, args) = value_call(node)?;
    let path = path_of(callee, src)?;
    if !(path == ["mongoose", "model"] || path == ["model"]) || args.len() != 1 {
        return None;
    }
    string_arg(args[0], src)
}

/// The text of a string literal argument, without its quotes.
fn string_arg(n: Node, src: &[u8]) -> Option<String> {
    if !matches!(n.kind_str(), "string" | "template_string") {
        return None;
    }
    let t = text(n, src);
    let t = t.trim_matches(|c| c == '\'' || c == '"' || c == '`');
    (!t.contains("${")).then(|| t.to_string())
}

/// JS: what a function expression `this` belongs to is attached to (see
/// `RefFact::this_of`), from the ancestors of the `this` node; `None` inside
/// a definition (whose object `Def::object` says) or an arrow function's
/// own `this` (it has none: the one around).
fn this_attached(anc: &[Node], src: &[u8]) -> Option<Vec<String>> {
    for (i, a) in anc.iter().enumerate().rev() {
        match a.kind_str() {
            "arrow_function" => continue,
            "function_expression" | "function" | "generator_function" => {
                let parent = anc.get(i.checked_sub(1)?)?;
                return match parent.kind_str() {
                    // `app[method] = function () {…}`
                    "assignment_expression" => {
                        let left = parent.by_field("left")?;
                        (left.kind_str() == "subscript_expression")
                            .then(|| path_of(left.by_field("object")?, src))
                            .flatten()
                    }
                    // `UserSchema.path('name').validate(function () {…})`
                    "arguments" => {
                        let call = anc.get(i.checked_sub(2)?)?;
                        (call.kind_str() == "call_expression")
                            .then(|| path_of(call.by_field("function")?, src))
                            .flatten()
                    }
                    _ => None,
                };
            }
            "function_declaration"
            | "method_definition"
            | "class_body"
            | "generator_function_declaration" => return None,
            _ => {}
        }
    }
    None
}

fn state_value_path(node: Node, src: &[u8]) -> Option<Vec<String>> {
    let Some(mut v) = value_node(node) else {
        return kotlin_property_value(node, src);
    };
    // `var app = module.exports = express()`: what the last one assigns
    while v.kind_str() == "assignment_expression" {
        v = v.by_field("right")?;
    }
    // Ruby `Store = Repo`, `Store = Shop::Repo`: another name for the class
    if matches!(v.kind_str(), "constant" | "scope_resolution") {
        return path_of(v, src);
    }
    value_type(v, src)
}

/// What a Kotlin property with no initializer holds: `val r by
/// Provider()` the delegate's `getValue` result, `val r get() = Repo()` what
/// its getter's expression body gives.
fn kotlin_property_value(node: Node, src: &[u8]) -> Option<Vec<String>> {
    if node.kind_str() != "property_declaration"
        || crate::parse::current() != Some(crate::lang::Lang::Kotlin)
    {
        return None;
    }
    if let Some(del) = kids(node).into_iter().find(|c| c.kind_str() == "property_delegate") {
        let mut p = kids(del).into_iter().next().and_then(|v| value_type(v, src))?;
        if p.first().is_some_and(|h| h == UNKNOWN) {
            return None;
        }
        p.extend(["getValue".to_string(), "()".to_string()]);
        return Some(p);
    }
    let getter = kotlin_accessors(node).into_iter().find(|a| a.kind_str() == "getter")?;
    let body = kids(getter).into_iter().find(|c| c.kind_str() == "function_body")?;
    let expr = kids(body).into_iter().find(|c| c.is_named() && !is_comment(c))?;
    if expr.kind_str() == "statements" {
        return None;
    }
    value_type(expr, src)
}

/// C#: how many type arguments the type named `name` is written with in
/// `n` (the first place it is written there): `Some(0)` for the bare name.
fn written_arity(n: Node, name: &str, src: &[u8]) -> Option<u8> {
    let mut stack = vec![n];
    let mut seen = 0usize;
    while let Some(x) = stack.pop() {
        seen += 1;
        if seen > 600 {
            return None;
        }
        match x.kind_str() {
            "generic_name" => {
                let ks = kids(x);
                if ks.first().is_some_and(|c| text(*c, src) == name) {
                    let args = ks.iter().find(|c| c.kind_str() == "type_argument_list")?;
                    return u8::try_from(kids(*args).len()).ok();
                }
            }
            "identifier" if text(x, src) == name => return Some(0),
            _ => {}
        }
        stack.extend(kids(x).into_iter().rev());
    }
    None
}

/// The parameter list of a declaration. (Scala gives a generic method's type
/// parameters the same field name: `def opt[B <: Base](b: B)`.)
fn params_field<'t>(n: Node<'t>) -> Option<Node<'t>> {
    let mut c = n.walk();
    if !c.goto_first_child() {
        return None;
    }
    loop {
        if c.field_name() == Some("parameters")
            && !c.node().kind_str().starts_with("type_parameter")
        {
            return Some(c.node());
        }
        if !c.goto_next_sibling() {
            return None;
        }
    }
}

/// Whether a node of this kind is a scope of its own for what is declared
/// in it: a block, a loop, a `catch`, a closure, one arm of a match.
/// Go: each `if`, `for`, `switch` and `select` statement is an implicit
/// block (the spec's "Blocks"), so what its init statement declares ends
/// with the statement (`for` is a scope already, by its name).
const GO_STATEMENT_BLOCKS: &[&str] =
    &["if_statement", "expression_switch_statement", "type_switch_statement", "select_statement"];
/// C++ gives an `if` or `switch` statement one scope around its initializer,
/// condition and substatements ([stmt.if], [stmt.switch], [basic.scope.block]).
const CPP_STATEMENT_BLOCKS: &[&str] = &["if_statement", "switch_statement"];

/// Whether a local declared under `a` is in force until `a` ends: a block, a
/// body, a loop, a definition (unless the grammar misread a variable as one),
/// Go's and C++'s statements that declare in their head, Kotlin's `when`;
/// never Go's `for` clause, which declares for the whole statement.
fn holds_locals(
    a: &Node,
    lang: Option<crate::lang::Lang>,
    by_node: &HashMap<usize, usize>,
    defs: &[crate::facts::Def],
) -> bool {
    use crate::lang::Lang;
    let (go, cpp) = (lang == Some(Lang::Go), lang == Some(Lang::Cpp));
    let k = a.kind_str();
    let clause = go && matches!(k, "for_clause" | "range_clause");
    let when = lang == Some(Lang::Kotlin) && k == "when_expression";
    let definition = by_node.get(&a.id()).is_some_and(|&d| !defs[d].misread);
    !clause
        && (is_scope(k)
            || definition
            || when
            || (go && GO_STATEMENT_BLOCKS.contains(&k))
            || (cpp && CPP_STATEMENT_BLOCKS.contains(&k)))
}

pub(crate) fn is_scope(kind: &str) -> bool {
    kind.ends_with("block")
        || kind.ends_with("_body")
        // (`for_statement`, `for_in_statement`, `foreach_statement`,
        // `enhanced_for_statement`: not `formal_parameters`)
        || kind.starts_with("for_")
        || kind.starts_with("foreach")
        || kind.contains("_for_")
        || kind.contains("catch")
        || is_closure(kind)
        || matches!(
            kind,
            "compound_statement"
                | "statements"
                | "while_statement"
                | "using_statement"
                | "match_arm"
                | "case_clause"
                // (Go: each clause of a `switch` or `select` is a block)
                | "expression_case"
                | "default_case"
                | "type_case"
                | "communication_case"
                | "switch_entry"
                | "when_entry"
        )
}

fn inside_callable(defs: &[Def], byte: usize) -> bool {
    defs.iter().any(|d| d.kind.is_callable() && d.start_byte <= byte && byte < d.end_byte)
}

/// For each byte offset, the innermost definition whose range holds it.
pub(crate) fn innermost(defs: &[Def], bytes: &[usize]) -> Vec<Option<usize>> {
    innermost_where(defs, bytes, |_| true)
}

/// The definition a use at each byte belongs to: the innermost one, but a
/// field first assigned in a method (`self.x = make()`, an extra definition
/// whose parent is the class) gives way to that method, which is what calls
/// `make()`. A field or constant declared outside any callable keeps its uses.
pub(crate) fn homes(defs: &[Def], bytes: &[usize]) -> Vec<Option<usize>> {
    // (a variable the grammar took for a declaration is home to nothing)
    if !defs.iter().any(|d| d.extra) {
        return innermost_where(defs, bytes, |d| !d.misread);
    }
    let all = innermost_where(defs, bytes, |d| !d.misread);
    let plain = innermost_where(defs, bytes, |d| !d.extra && !d.misread);
    all.into_iter()
        .zip(plain)
        .map(|(a, p)| match (a, p) {
            (Some(a), Some(p)) if defs[a].extra && defs[p].kind.is_callable() => Some(p),
            (a, _) => a,
        })
        .collect()
}

fn innermost_where(
    defs: &[Def],
    bytes: &[usize],
    keep: impl Fn(&Def) -> bool,
) -> Vec<Option<usize>> {
    let mut by_start: Vec<usize> = (0..defs.len()).filter(|&i| keep(&defs[i])).collect();
    by_start.sort_by_key(|&i| (defs[i].start_byte, std::cmp::Reverse(defs[i].end_byte)));
    let mut order: Vec<usize> = (0..bytes.len()).collect();
    order.sort_by_key(|&i| bytes[i]);
    let mut out = vec![None; bytes.len()];
    let mut open: Vec<usize> = Vec::new();
    let mut next = 0;
    for i in order {
        let b = bytes[i];
        while next < by_start.len() && defs[by_start[next]].start_byte <= b {
            let d = by_start[next];
            while open.last().is_some_and(|&o| defs[o].end_byte <= defs[d].start_byte) {
                open.pop();
            }
            open.push(d);
            next += 1;
        }
        while open.last().is_some_and(|&o| defs[o].end_byte <= b) {
            open.pop();
        }
        out[i] = open.last().copied();
    }
    out
}

/// A C# property written with a body: an accessor with a block or an
/// expression, or `=> expr` for the property itself. (`{ get; set; }` has
/// none: what initializes it is the type's use.)
fn computed_property(node: Node) -> bool {
    if node.kind_str() != "property_declaration" {
        return false;
    }
    // Kotlin: a property with a getter, a setter or a delegate (`val x by
    // Slot()`: reading it calls the delegate's `getValue`)
    if crate::parse::current() == Some(crate::lang::Lang::Kotlin) {
        return kids(node)
            .into_iter()
            .any(|c| matches!(c.kind_str(), "getter" | "setter" | "property_delegate"));
    }
    if crate::parse::current() != Some(crate::lang::Lang::CSharp) {
        return false;
    }
    kids(node).into_iter().any(|c| match c.kind_str() {
        "arrow_expression_clause" => true,
        "accessor_list" => kids(c).into_iter().any(|a| {
            kids(a).into_iter().any(|b| matches!(b.kind_str(), "block" | "arrow_expression_clause"))
        }),
        _ => false,
    })
}

/// The closures no definition holds, as definitions of their own (see
/// `Def::block`): a test file's `it('…', () => { … })` has locals like a
/// function's, and each such callback its own. One inside another has it as
/// its parent, so the inner one sees the outer one's locals; so has a
/// definition written in one (`const helper = () => …` in a `describe`).
///
/// `invoked`: the closures called where they are written as the value of a
/// declaration (`var Dataset = (function () { function Dataset() {} return
/// Dataset })()`). The definition of the declared name written in one is
/// what the declaration names (`Def::returned_out`: the scope of the
/// declaration knows it too), and the (name, first byte) of each such
/// declaration is returned, which is then no local.
fn add_blocks(
    defs: &mut Vec<Def>,
    mut blocks: Vec<(usize, usize, u32, u32, usize)>,
    invoked: &HashMap<usize, (String, usize)>,
) -> Vec<(String, usize)> {
    if blocks.is_empty() {
        return Vec::new();
    }
    blocks.sort_by_key(|b| (b.0, std::cmp::Reverse(b.1)));
    let starts: Vec<usize> = blocks.iter().map(|b| b.0).collect();
    let inside = innermost_where(defs, &starts, |d| !d.misread);
    // the blocks open around the one being added: (index in `defs`, end)
    let mut open: Vec<(usize, usize)> = Vec::new();
    for (b, held) in blocks.into_iter().zip(inside) {
        if held.is_some() {
            continue;
        }
        let (start, end, first, last, node_id) = b;
        while open.last().is_some_and(|&(_, e)| e <= start) {
            open.pop();
        }
        let parent = open.last().map(|&(i, _)| i);
        defs.push(Def {
            const_method: false,
            blanket: false,
            private: false,
            explicit_interface: false,
            is_override: false,
            is_new: false,
            is_static: false,
            friend: false,
            deleted: false,
            enum_scoped: false,
            name: String::new(),
            qualname: String::new(),
            kind: crate::facts::DefKind::Other,
            region_start: first,
            def_line: first,
            end_line: last,
            parent,
            is_test: false,
            extra: false,
            decl_only: false,
            container: false,
            value_path: None,
            declared_type: None,
            written_head: None,
            wraps: None,
            keyed: false,
            sealed: false,
            rust_mut_self: false,
            trait_impl: false,
            anonymous: false,
            misread: false,
            block: true,
            returned_out: false,
            global: false,
            field: false,
            computed: false,
            mutable: false,
            unspanned: false,
            operator: false,
            params: None,
            plist: Vec::new(),
            returns: Vec::new(),
            node_id,
            start_byte: start,
            end_byte: end,
            rare: None,
        });
        open.push((defs.len() - 1, end));
    }
    // a definition written in such a closure is a name of it, as one
    // written in a function is the function's: not the file's
    // (an RSpec `let` keeps its own scope, `Def::scope_lines`)
    let orphans: Vec<usize> = (0..defs.len())
        .filter(|&i| !defs[i].block && !defs[i].extra && defs[i].parent.is_none())
        .collect();
    let starts: Vec<usize> = orphans.iter().map(|&i| defs[i].start_byte).collect();
    let around = innermost_where(defs, &starts, |d| d.block);
    let mut hoisted = Vec::new();
    for (i, block) in orphans.into_iter().zip(around) {
        defs[i].parent = block;
        let Some(b) = block else { continue };
        if let Some((name, at)) = invoked.get(&defs[b].start_byte) {
            if defs[i].name == *name && (defs[i].kind.is_callable() || defs[i].kind.is_class_like())
            {
                defs[i].returned_out = true;
                hoisted.push((name.clone(), *at));
            }
        }
    }
    hoisted
}

fn assign_defs(defs: &[Def], refs: &mut [RefFact]) {
    let idx: Vec<usize> = (0..refs.len())
        .filter(|&i| refs[i].from_def.is_none() && refs[i].rare().from_owner.is_none())
        .collect();
    let bytes: Vec<usize> = idx.iter().map(|&i| refs[i].byte).collect();
    for (k, d) in homes(defs, &bytes).into_iter().enumerate() {
        refs[idx[k]].from_def = d;
    }
}

fn assign_local_defs(defs: &[Def], locals: &mut [Local]) {
    let idx: Vec<usize> = (0..locals.len()).filter(|&i| locals[i].from_def.is_none()).collect();
    let bytes: Vec<usize> = idx.iter().map(|&i| locals[i].byte).collect();
    for (k, d) in homes(defs, &bytes).into_iter().enumerate() {
        locals[idx[k]].from_def = d;
    }
}

/// Properties and constants as definitions, after the `spans.py` ones (so
/// every index into `defs` stays valid), each under the definition around it.
/// C, C++ `extern redisAllocFuncs hiredisAllocFns;`: a declaration of a
/// variable defined elsewhere.
pub(crate) fn is_extern(n: Node, src: &[u8]) -> bool {
    kids(n).iter().any(|c| c.kind_str() == "storage_class_specifier" && text(*c, src) == "extern")
}

/// Objective-C: the accessor methods each `@property` declares, methods of
/// the class (or category, or protocol) it is written in, the getter's
/// result the property's type; and the type each instance variable is
/// declared with.
/// Objective-C `obj[index]`: whether the index is an object (dictionary-style
/// subscripting, `objectForKeyedSubscript:`) or an integer (array-style,
/// `objectAtIndexedSubscript:`), clang's BuildObjCSubscriptExpression. A name
/// is an object when it is declared with a type of a name (`Obj *k`, `id k`);
/// one declared otherwise, or not among the locals, is taken for an integer.
/// None where the expression does not say.
fn objc_keyed_index(i: Node, src: &[u8], locals: &[Local]) -> Option<bool> {
    match i.kind_str() {
        "number_literal" | "char_literal" | "binary_expression" | "unary_expression"
        | "sizeof_expression" | "update_expression" | "true" | "false" => Some(false),
        "string_literal"
        | "concatenated_string"
        | "at_expression"
        | "array_literal"
        | "dictionary_literal"
        | "message_expression"
        | "selector_expression"
        | "self" => Some(true),
        "parenthesized_expression" => kids(i)
            .into_iter()
            .find(|c| c.is_named())
            .and_then(|c| objc_keyed_index(c, src, locals)),
        "identifier" => {
            let name = text(i, src);
            let local = locals.iter().rev().find(|l| {
                l.name == name
                    && l.byte <= i.start_byte()
                    && (l.until == 0 || i.start_byte() < l.until)
            });
            Some(local.is_some_and(|l| l.declared && !l.path.is_empty()))
        }
        _ => None,
    }
}

fn objc_accessors<'t>(
    defs: &mut Vec<Def>,
    props: &[Node<'t>],
    ivar_types: &HashMap<usize, Vec<String>>,
    extras_from: usize,
    src: &[u8],
) -> Vec<(Node<'t>, Vec<String>, usize)> {
    // (an instance variable's type: its `struct_declaration` writes it as
    // no field; and the class a `@compatibility_alias` names)
    for d in defs.iter_mut().skip(extras_from) {
        if matches!(d.kind, crate::facts::DefKind::Property | crate::facts::DefKind::TypeAlias)
            && d.declared_type.is_none()
        {
            d.declared_type = ivar_types.get(&d.start_byte).cloned();
        }
    }
    let mut types = Vec::new();
    for node in props {
        let b = node.start_byte();
        let Some(parent) = defs
            .iter()
            .enumerate()
            .filter(|(_, d)| {
                d.start_byte <= b
                    && b < d.end_byte
                    && (d.kind.is_class_like() || d.kind == crate::facts::DefKind::Extension)
            })
            .max_by_key(|(_, d)| d.start_byte)
            .map(|(i, _)| i)
        else {
            continue;
        };
        let ty = crate::lang::objc::declared_type(*node, src);
        let qual = defs[parent].qualname.clone();
        let mut synthesized = Vec::new();
        for (name_node, acc) in crate::lang::objc::accessors(*node, src) {
            let di = defs.len();
            let rare = crate::facts::DefRare {
                property: Some(text(name_node, src)),
                ..Default::default()
            };
            defs.push(Def {
                rare: rare.boxed(),
                name: acc.name.clone(),
                qualname: format!("{qual}.{}", acc.name),
                kind: crate::facts::DefKind::Method,
                parent: Some(parent),
                is_static: acc.class,
                extra: true,
                decl_only: true,
                def_line: line(*node),
                region_start: line(*node),
                end_line: line(*node) + node.end_position().row as u32
                    - node.start_position().row as u32,
                params: Some(u8::from(acc.setter)),
                node_id: node.id(),
                start_byte: node.start_byte(),
                end_byte: node.end_byte(),
                ..Default::default()
            });
            if !acc.setter {
                if let Some(t) = &ty {
                    types.push((*node, t.clone(), di));
                }
                // (and the instance variable it is backed by, `_level`)
                if !acc.class && defs[parent].kind != crate::facts::DefKind::Interface {
                    synthesized.push(format!("_{}", text(name_node, src)));
                }
            }
        }
        for ivar in synthesized {
            if defs.iter().any(|d| d.parent == Some(parent) && d.name == ivar) {
                continue;
            }
            defs.push(Def {
                qualname: format!("{qual}.{ivar}"),
                name: ivar,
                kind: crate::facts::DefKind::Property,
                parent: Some(parent),
                extra: true,
                def_line: line(*node),
                region_start: line(*node),
                end_line: line(*node),
                declared_type: ty.clone(),
                node_id: node.id(),
                start_byte: node.start_byte(),
                end_byte: node.end_byte(),
                ..Default::default()
            });
        }
    }
    types
}

fn add_extras(
    defs: &mut Vec<Def>,
    extras: &[(Node, Node, crate::facts::DefKind, bool)],
    m: &dyn LanguageModule,
    src: &[u8],
) {
    let base = defs.len();
    // a name declared twice in one scope (`X = 1` … `X = 2`) is one variable:
    // the first declaration
    let mut seen: std::collections::HashSet<(Option<usize>, String)> =
        std::collections::HashSet::new();
    for (node, name_node, kind, state) in extras {
        let b = node.start_byte();
        let parent = defs[..base]
            .iter()
            .enumerate()
            .filter(|(_, d)| d.start_byte <= b && b < d.end_byte)
            .max_by_key(|(_, d)| d.start_byte)
            .map(|(i, _)| i);
        // a field first assigned in a method (`self.x = …` in `__init__`) is the
        // type's, not the method's
        let mut parent = parent;
        if *kind == crate::facts::DefKind::Property {
            // Go `var s struct { r *Repo }`: the field belongs to the
            // anonymous struct variable, not directly to the function.
            let inline = (crate::parse::current() == Some(crate::lang::Lang::Go))
                .then(|| {
                    defs[base..]
                        .iter()
                        .enumerate()
                        .filter(|(_, d)| {
                            d.rare().inline_body.is_some_and(|(lo, hi)| lo <= b && b < hi)
                        })
                        .map(|(i, _)| base + i)
                        .next_back()
                })
                .flatten();
            if let Some(container) = inline {
                parent = Some(container);
            } else {
                while let Some(p) = parent.filter(|&p| defs[p].kind.is_callable()) {
                    parent = defs[p].parent;
                }
            }
        }
        // (`$x`, PHP; `:conn`, the symbol that names an RSpec `let`)
        // (PHP `$hits`, Ruby `$stdout` and the symbol `:conn` that names an
        // RSpec `let`; a JS / TS `$name` is spelled with its `$`)
        let written = text(*name_node, src);
        let sigils = matches!(
            crate::parse::current(),
            Some(crate::lang::Lang::Php | crate::lang::Lang::Ruby | crate::lang::Lang::Swift)
        );
        let name = if sigils {
            written.trim_start_matches(['$', ':']).to_string()
        } else {
            written.trim_start_matches(':').to_string()
        };
        if name == "_" && crate::parse::current() != Some(crate::lang::Lang::CSharp) {
            continue; // Go `var _ I = (*T)(nil)`: a compile-time check, no variable
        }
        // (properties and constants found before keep their own rule)
        if *state {
            // (Java keeps fields and methods apart, JLS 8.2: `int size;`
            // beside `int size()` is a field of its own)
            let java = crate::parse::current() == Some(crate::lang::Lang::Java);
            let taken = defs[..base].iter().any(|d| {
                d.parent == parent
                    && d.rare().owner.is_none()
                    && d.name == name
                    && !(java && d.kind.is_callable())
            });
            // (Kotlin `val Double.label` beside `val label`: an extension
            // property is a name of its receiver type, no redeclaration)
            let extension = crate::parse::current() == Some(crate::lang::Lang::Kotlin)
                && kids(*node).iter().any(|c| c.kind_str() == "receiver_type");
            let key =
                if extension { format!("{name}@{}", node.start_byte()) } else { name.clone() };
            if (taken && !extension) || !seen.insert((parent, key)) {
                continue;
            }
        }
        // An associated const/static belongs to the impl's type, not to the
        // module's bare-value namespace. Impl blocks have no Def of their own,
        // so retain the same owner spelling as their methods.
        let owner = (crate::parse::current() == Some(crate::lang::Lang::Rust) && kind.is_state())
            .then(|| {
                let mut around = node.parent();
                while let Some(a) = around {
                    if a.kind_str() == "impl_item" {
                        return m.heritage_owner(a, src);
                    }
                    around = a.parent();
                }
                None
            })
            .flatten()
            // (a Swift extension's property is its type's, as its methods are)
            .or_else(|| {
                parent
                    .filter(|p| defs[*p].kind == crate::facts::DefKind::Extension)
                    .map(|p| defs[p].name.clone())
            });
        let qualname = match (&owner, parent) {
            (Some(owner), _) => format!("{owner}.{name}"),
            (None, Some(p)) => format!("{}.{name}", defs[p].qualname),
            (None, None) => name.clone(),
        };
        // C, C++ `struct { … } ev;`, Go `DB struct { … }`: a field of an
        // anonymous struct type
        let inline = node
            .by_field("type")
            .filter(|t| {
                matches!(t.kind_str(), "struct_specifier" | "union_specifier" | "struct_type")
            })
            .filter(|t| t.by_field("name").is_none())
            .and_then(|t| {
                t.by_field("body").or_else(|| {
                    (t.kind_str() == "struct_type")
                        .then(|| {
                            kids(t).into_iter().find(|c| c.kind_str() == "field_declaration_list")
                        })
                        .flatten()
                })
            })
            .map(|b| (b.start_byte(), b.end_byte()))
            .filter(|_| *state);
        let def_line = line(*node);
        // a callable written as a call with a block (RSpec `let(:conn) {
        // Client.new }`): what the block's last expression gives is its
        // result, and it is a name of the block it is written in
        let block = kind.is_callable().then(|| node.by_field("block")).flatten();
        let returns: Vec<Vec<String>> = block
            .and_then(|b| b.by_field("body"))
            .and_then(|body| kids(body).into_iter().rfind(|c| !is_comment(c)))
            .and_then(|v| returned_path(v, src))
            .into_iter()
            .collect();
        let scope_lines = if crate::parse::current() == Some(crate::lang::Lang::Rust) {
            rust_item_scope(*node)
        } else {
            block.and_then(|_| {
                let around = node.parent()?.parent()?;
                matches!(around.kind_str(), "do_block" | "block")
                    .then(|| (line(around), m.end_line(around)))
            })
        };
        let global = in_declare_global(*node);
        let accessor = kotlin_top_accessor(*node);
        let kotlin_property = node.kind_str() == "property_declaration"
            && crate::parse::current() == Some(crate::lang::Lang::Kotlin);
        defs.push(Def {
            const_method: false,
            blanket: false,
            private: m.private_def(*node, src),
            explicit_interface: kids(*node)
                .into_iter()
                .any(|c| c.kind_str() == "explicit_interface_specifier"),
            is_override: m.override_def(*node, src),
            is_new: m.new_def(*node, src),
            is_static: m.static_def(*node, src),
            friend: false,
            deleted: false,
            enum_scoped: false,
            name,
            qualname,
            kind: *kind,
            region_start: m.region_start(*node, def_line),
            def_line,
            end_line: accessor.map_or(m.end_line(*node), |a| m.end_line(a)),
            parent,
            is_test: false,
            extra: true,
            decl_only: *state && is_extern(*node, src),
            container: crate::state::holds_container(*node, src),
            value_path: state_value_path(*node, src),
            declared_type: if inline.is_some() {
                None
            } else if *kind == crate::facts::DefKind::TypeAlias {
                python_aliased(*node, src).or_else(|| written_type(*node, src))
            } else {
                written_type(*node, src)
            },
            written_head: written_head(*node, src),
            wraps: written_sealed(*node, src).then(|| written_type(*node, src)).flatten(),
            sealed: written_sealed(*node, src),
            keyed: written_keyed(*node, src),
            rust_mut_self: false,
            trait_impl: false,
            anonymous: false,
            misread: false,
            block: false,
            returned_out: false,
            global,
            field: *state && crate::parse::current() == Some(crate::lang::Lang::CSharp),
            computed: (!*state && computed_property(*node)) || accessor.is_some(),
            mutable: kotlin_property
                && kids(*node)
                    .into_iter()
                    .any(|c| c.kind_str() == "binding_pattern_kind" && text(c, src) == "var"),
            unspanned: false,
            operator: false,
            params: block.map(|_| 0),
            plist: Vec::new(),
            returns,
            node_id: node.id(),
            start_byte: node.start_byte(),
            end_byte: accessor.map_or(node.end_byte(), |a| a.end_byte()),
            rare: DefRare {
                indirect: *state && written_indirect(*node),
                locks_closure: false,
                returns_new: false,
                owner_targs: Vec::new(),
                owner,
                object: None,
                table: crate::resources::declared_table(*node, src, None, ""),
                value: state_value(*node, src),
                alias_args: Vec::new(),
                property: None,
                elem: written_elem(*node, src),
                key: written_key(*node, src),
                returned_parts: Vec::new(),
                returned_members: Vec::new(),
                scope_lines,
                scope_bytes: None,
                targs: written_targs(*node, src),
                targ_elems: written_targ_elems(*node, src),
                base_targs: Vec::new(),
                rets: Vec::new(),
                ret_names: Vec::new(),
                part_sealed: Vec::new(),
                receiver: kotlin_property.then(|| m.receiver_of(*node, src)).flatten(),
                inline_body: inline,
                created_from: kind.is_state().then(|| created_from(*node, src)).flatten(),
                metaclass: None,
                match_args: Vec::new(),
                companion: None,
                model_name: kind.is_state().then(|| model_named(*node, src)).flatten(),
                lambda_receiver: None,
                self_params: Vec::new(),
                attrs: Vec::new(),
                type_params: Vec::new(),
                type_bounds: Vec::new(),
                type_bounds_all: Vec::new(),
                type_defaults: Vec::new(),
                where_bounds: Vec::new(),
                sync: None,
                guarded_by: None,
            }
            .boxed(),
        });
    }
}

/// A Kotlin property's `get()` / `set(v)`: written in the declaration, or
/// (`kotlin_top_accessor`) as the statements after it.
fn kotlin_accessors(node: Node) -> Vec<Node> {
    let mut out: Vec<Node> =
        kids(node).into_iter().filter(|c| matches!(c.kind_str(), "getter" | "setter")).collect();
    if let Some(last) = kotlin_top_accessor(node) {
        let mut at = node.next_named_sibling();
        while let Some(n) = at {
            if matches!(n.kind_str(), "getter" | "setter") {
                out.push(n);
            }
            if n.id() == last.id() {
                break;
            }
            at = n.next_named_sibling();
        }
    }
    out
}

/// The Kotlin property a `get()` / `set(v)` belongs to: the declaration
/// around it, or the one the statements before it follow.
fn kotlin_accessor_property(n: Node) -> Option<Node> {
    if let Some(p) = n.parent().filter(|p| p.kind_str() == "property_declaration") {
        return Some(p);
    }
    let mut at = n.prev_named_sibling();
    while let Some(p) = at {
        match p.kind_str() {
            "getter" | "setter" => {}
            "property_declaration" => return Some(p),
            _ if is_comment(&p) => {}
            _ => return None,
        }
        at = p.prev_named_sibling();
    }
    None
}

/// A Kotlin top-level property's `get()` / `set(v)`: the grammar writes
/// them as the file's next statements, not inside the declaration. The
/// last of them, when there is one.
fn kotlin_top_accessor(node: Node) -> Option<Node> {
    if node.kind_str() != "property_declaration"
        || crate::parse::current() != Some(crate::lang::Lang::Kotlin)
        || node.parent().is_none_or(|p| !matches!(p.kind_str(), "source_file" | "class_body"))
    {
        return None;
    }
    let mut last = None;
    let mut at = node.next_named_sibling();
    while let Some(n) = at {
        match n.kind_str() {
            "getter" | "setter" => last = Some(n),
            _ if is_comment(&n) => {}
            _ => break,
        }
        at = n.next_named_sibling();
    }
    last
}

/// A Swift declarator of `var a = Repo(), b = Other()`: its name, its
/// written type and its value's.
type SwiftDeclarator = (String, Option<Vec<String>>, Option<Vec<String>>);

/// Swift `xs[0]`: a call whose argument list is written in brackets.
pub fn swift_subscript(n: Node, src: &[u8]) -> bool {
    kids(n)
        .into_iter()
        .find(|c| c.kind_str() == "call_suffix")
        .and_then(|s| kids(s).into_iter().find(|c| c.kind_str() == "value_arguments"))
        .is_some_and(|a| src.get(a.start_byte()) == Some(&b'['))
}

/// Swift `type(of: x)`: x.
fn swift_type_of<'t>(n: Node<'t>, src: &[u8]) -> Option<Node<'t>> {
    if n.kind_str() != "call_expression" {
        return None;
    }
    let ks = kids(n);
    ks.first().filter(|f| f.kind_str() == "simple_identifier" && text(**f, src) == "type")?;
    let args = ks
        .iter()
        .find(|c| c.kind_str() == "call_suffix")
        .and_then(|s| kids(*s).into_iter().find(|c| c.kind_str() == "value_arguments"))?;
    let all = kids(args);
    let [arg] = all.as_slice() else { return None };
    let label = arg.by_field("name").map(|l| text(l, src));
    (label.as_deref() == Some("of")).then(|| arg.by_field("value")).flatten()
}

/// Swift `t.init()`, `Repo.init(size: 1)`: a construction of what `init` is
/// asked of, as the path `t`, `()`.
fn swift_init_call(n: Node, src: &[u8]) -> Option<Vec<String>> {
    if n.kind_str() != "call_expression" || swift_subscript(n, src) {
        return None;
    }
    let (_, mut p) = callee(n, src)?;
    if p.len() < 2 || p.last().is_none_or(|s| s != "init") {
        return None;
    }
    p.pop();
    p.push(UNKNOWN.into());
    Some(p)
}

#[cfg(test)]
mod type_decl_tests {
    use super::*;

    /// `rust_type_decl` finds, for each name, the node the walk of the whole
    /// tree it replaced found first, whether `read_at`'s memo holds the walk
    /// or the name is looked up alone; a name declared twice keeps the first
    /// one that walk met, and a name nowhere is none.
    #[test]
    fn the_memo_finds_what_the_walk_found() {
        let src = b"mod a { pub enum E { X(u8) } pub struct S(u8); }\n\
                    enum E { X(String), Y(i32, bool) }\n\
                    struct S(i64);\n\
                    fn f() { struct Inner(u16); }\n";
        let tree = crate::parse::parse(crate::lang::Lang::Rust, src, None).unwrap();
        let root = tree.root_node();
        let walked = |name: &str| {
            let mut stack = vec![root];
            while let Some(n) = stack.pop() {
                if matches!(n.kind_str(), "enum_item" | "struct_item")
                    && n.by_field("name").is_some_and(|m| text(m, src) == name)
                {
                    return Some(n.id());
                }
                stack.extend(kids(n));
            }
            None
        };
        for name in ["E", "S", "Inner", "Missing"] {
            let alone = rust_type_decl(root, name, src).map(|n| n.id());
            let _memo = TypeDeclMemo::start();
            let memo = rust_type_decl(root, name, src).map(|n| n.id());
            let again = rust_type_decl(root, name, src).map(|n| n.id());
            assert_eq!(alone, walked(name), "{name}");
            assert_eq!((memo, again), (alone, alone), "{name}");
        }
        assert!(walked("Missing").is_none() && walked("E").is_some());
    }
}
