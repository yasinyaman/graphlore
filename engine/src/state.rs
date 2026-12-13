//! Shared state: which definitions read and which write a variable, a field
//! or a constant.
//!
//! Two functions that never call each other still affect each other when one
//! writes what the other reads. The walk records, for every name and member
//! access in an expression, whether it is read (`RefKind::Read`, or `Attr` for
//! a member read on its own) or written (`RefKind::Write`): assigned, changed
//! in place (`x += 1`, `x[k] = v`, `del x`), or the receiver of a call whose
//! method name says it changes its receiver (`x.append(v)`). Resolution then
//! keeps the ones that name a variable, property or constant node.
//!
//! A name a function declares itself (a parameter, a local, in Python any name
//! it assigns without `global`) is its own and is left out here, where the
//! file's declarations are known.

use crate::parse::Fields;
use crate::parse::Kinds;
use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use crate::facts::{Def, ImportFact, RefFact, RefKind};
use crate::generic::{kids, line, prefix, text};
use crate::refs::{
    bound_name, cpp_parenthesized_declaration, is_call_kind, is_extern, path_of, MEMBER_FIELDS,
    UNKNOWN,
};

/// Member-access shapes: `a.b`, `a::b`, `a->b`.
const MEMBER_KINDS: &[&str] = &[
    "attribute",
    "member_expression",
    "field_expression",
    "member_access_expression",
    "conditional_access_expression",
    "navigation_expression",
    "selector_expression",
    "field_access",
    "scoped_identifier",
    "qualified_identifier",
    "scoped_property_access_expression",
    "class_constant_access_expression",
    "scope_resolution",
];
/// Bare names that can be a variable, a constant or a field.
const BARE_KINDS: &[&str] = &[
    "identifier",
    "simple_identifier",
    "constant",
    "class_variable",
    "global_variable",
    "instance_variable",
];
const ASSIGNMENTS: &[&str] = &[
    "assignment",
    "augmented_assignment",
    "assignment_expression",
    "augmented_assignment_expression",
    "operator_assignment",
    "assignment_statement",
    "compound_assignment_expr",
    "reference_assignment_expression",
];
const UPDATES: &[&str] = &[
    "update_expression",
    "inc_statement",
    "dec_statement",
    "postfix_unary_expression",
    "prefix_unary_expression",
    "postfix_expression",
    "prefix_expression",
];
/// Several targets written side by side: `a, b = …`, `[a, b] = …`.
const TARGET_LISTS: &[&str] = &[
    "pattern_list",
    "tuple_pattern",
    "list_pattern",
    "expression_list",
    "left_assignment_list",
    "array_pattern",
    "tuple",
    "list",
    "tuple_expression",
    "parenthesized_expression",
];
/// Nodes that declare the names they bind.
const DECLARATIONS: &[&str] = &[
    "variable_declarator",
    "let_declaration",
    "init_declarator",
    "var_spec",
    "const_spec",
    "short_var_declaration",
    "range_clause",
    "for_in_clause",
    "for_statement",
    "for_in_statement",
    "for_expression",
    "foreach_statement",
    "catch_clause",
    "catch_declaration",
    "catch_formal_parameter",
    "as_pattern",
    "named_expression",
    "let_condition",
    "property_declaration",
    "local_variable_declaration",
    "variable_declaration",
    "declaration",
    "resource",
    "lambda_parameters",
    "closure_parameters",
    "val_definition",
    "var_definition",
    "enhanced_for_statement",
    "for_each_statement",
    "receive_statement",
    "type_switch_statement",
];
/// Method names that change the receiver they are called on. A call of one on
/// a variable is a write of it (`INFERRED`: the name is the only evidence).
pub const MUTATORS: &[&str] = &[
    // Python
    "append",
    "extend",
    "insert",
    "add",
    "update",
    "pop",
    "popitem",
    "remove",
    "discard",
    "clear",
    "setdefault",
    "sort",
    "reverse",
    "appendleft",
    "popleft",
    // JavaScript
    "push",
    "unshift",
    "shift",
    "splice",
    "set",
    "delete",
    "fill",
    "copyWithin",
    // JVM and Kotlin
    "put",
    "putAll",
    "putIfAbsent",
    "addAll",
    "removeAll",
    "removeIf",
    "retainAll",
    "offer",
    "poll",
    "computeIfAbsent",
    "compute",
    "merge",
    "incrementAndGet",
    "decrementAndGet",
    "getAndIncrement",
    "getAndSet",
    "addFirst",
    "addLast",
    "removeFirst",
    "removeLast",
    // C++ and Rust
    "push_back",
    "push_front",
    "pop_back",
    "pop_front",
    "emplace",
    "emplace_back",
    "erase",
    "resize",
    "truncate",
    "drain",
    "retain",
    "entry",
    "store",
    "swap",
    "fetch_add",
    "fetch_sub",
    "push_str",
    "get_or_insert_with",
    "get_mut",
    "borrow_mut",
    // C#
    "Add",
    "AddRange",
    "Remove",
    "RemoveAt",
    "RemoveAll",
    "Clear",
    "Insert",
    "Enqueue",
    "Dequeue",
    "Push",
    "Pop",
    "TryAdd",
    "TryRemove",
    "AddOrUpdate",
    "Set",
    "Store",
    "Delete",
    // Ruby and PHP
    "concat",
    "delete_if",
    "replace",
    "store",
    "merge!",
    "push!",
    "map!",
    "reject!",
    "select!",
    "increment",
    "decrement",
    // Swift
    "removeAll",
    "removeValue",
    "updateValue",
    "formUnion",
];
const MAX_CLIMB: usize = 8;
/// Calls a mutating call can go through and still change the variable it
/// started from: `CACHE.lock().unwrap().insert(k, v)`, `map.entry(k).or_default()`.
const PASS_THROUGH: &[&str] = &[
    "lock",
    "unwrap",
    "expect",
    "borrow_mut",
    "write",
    "get_mut",
    "as_mut",
    "entry",
    "or_insert",
    "or_default",
    "or_insert_with",
    "values_mut",
    "iter_mut",
    "get_or_init",
];

/// Whether a declaration holds a collection or a builder, by its declared type
/// or its value.
pub fn holds_container(node: Node, src: &[u8]) -> bool {
    use std::sync::OnceLock;
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(concat!(
            r"(?i)(^\s*[\[{]|\b(dict|list|set|map|array|vec|vector|deque|queue|stack|cache|buffer|",
            r"builder|collection|registry|table|bag|counter|defaultdict|ordereddict|weakmap|weakset|",
            r"hashmap|hashset|btreemap|btreeset|arraylist|linkedlist|concurrenthashmap|dictionary|",
            r"mutablelistof|mutablemapof|mutablesetof|arrayof|listof|mapof|setof|sortedmap|",
            r"mutablelist|mutablemap|mutableset|stringbuilder|bytearray|bytes\.buffer|sync\.map)\b|",
            r"\bmake\(|\[\]\w|\bnew\s+\w*(list|map|set|array|dictionary|queue|stack|collection)\w*)"
        ))
        .unwrap()
    });
    let mut parts = Vec::new();
    for field in ["type", "value", "right", "default_value", "initializer"] {
        if let Some(c) = node.by_field(field) {
            parts.push(c);
        }
    }
    if parts.is_empty() {
        // no fields to go by (Kotlin, Swift, C# declarators): the declaration
        // past its name
        parts.extend(kids(node).into_iter().skip(1));
    }
    parts.iter().any(|p| {
        let t = text(*p, src);
        re.is_match(prefix(&t, 200))
    })
}

/// The state uses of one file, gathered node by node.
#[derive(Default)]
pub struct State {
    uses: Vec<RefFact>,
    /// `(byte, name)` of every name a declaration binds.
    declared: Vec<(usize, String)>,
    /// Names declared in a block, a loop or a closure: `(the first byte it
    /// hides from, its end, the name)`. Outside every function nothing else
    /// says that a use in there is the block's own.
    blocked: Vec<(usize, usize, String)>,
    /// Python `global x` / `nonlocal x`: assignments of `x` are not locals.
    outer: Vec<(usize, String)>,
    /// Kotlin: where a declaration of `declared` ends, by its `(byte, name)`;
    /// the name is the local's only after it (a use before the declaration,
    /// or in its own initializer, is the outer name).
    after: HashMap<(usize, String), usize>,
    /// An assignment to a bare name declares a local (Python).
    pub assignment_declares: bool,
}

impl State {
    pub fn new(assignment_declares: bool) -> Self {
        State { assignment_declares, ..Default::default() }
    }

    /// The uses recorded so far, taken out (a Rust macro's arguments are read
    /// on their own and given to the file's walk: `add_uses`).
    pub fn take_uses(&mut self) -> Vec<RefFact> {
        std::mem::take(&mut self.uses)
    }

    /// Uses read elsewhere, at their places in this file.
    pub fn add_uses(&mut self, uses: Vec<RefFact>) {
        self.uses.extend(uses);
    }

    /// Record what `n` reads, writes and declares. Called for every node.
    /// Names a scope the walk found itself declares between two bytes (a C#
    /// query's range variables): a use of one there is no variable's.
    pub fn block(&mut self, lo: usize, hi: usize, name: String) {
        self.blocked.push((lo, hi, name));
    }

    pub fn visit<'t>(&mut self, n: Node<'t>, src: &[u8], anc: &[Node<'t>], defs: &[Def]) {
        // (Elixir: a name is a variable of its clause, never shared state, and
        // a module attribute is the module's constant; `Elixir::refs_of` reads
        // the calls, captures and structs)
        if crate::parse::current() == Some(crate::lang::Lang::Elixir) {
            return;
        }
        // (Objective-C: its uses are not read yet, its state with them)
        if crate::parse::current() == Some(crate::lang::Lang::ObjC) {
            return;
        }
        let k = n.kind_str();
        // The argument of C++ `T(x);` is the declared name, not a value read.
        if BARE_KINDS.contains(&k)
            && up(anc, 2).is_some_and(|statement| {
                cpp_parenthesized_declaration(statement, src, defs).is_some()
            })
        {
            return;
        }
        if matches!(k, "global_statement" | "nonlocal_statement") {
            for c in kids(n) {
                self.outer.push((n.start_byte(), text(c, src)));
            }
            return;
        }
        let had = self.declared.len();
        self.declarations(n, k, src, defs);
        if self.declared.len() > had {
            use crate::lang::Lang;
            let lang = crate::parse::current();
            let scoped = !matches!(lang, Some(Lang::Python | Lang::Ruby | Lang::Php) | None);
            // (JS `var` is the function's, whatever block it is written in)
            let hoisted = matches!(lang, Some(Lang::JavaScript | Lang::TypeScript | Lang::Tsx))
                && (k == "variable_declaration"
                    || up(anc, 0).is_some_and(|p| p.kind_str() == "variable_declaration"));
            // (the body of a type is no block: what it declares are members)
            let of_type = |kind: &str| {
                [
                    "class",
                    "interface",
                    "enum",
                    "struct",
                    "object",
                    "trait",
                    "impl",
                    "protocol",
                    "template",
                    "extension",
                    "declaration_list",
                    "record",
                    "union",
                    "namespace",
                    "module",
                ]
                .iter()
                .any(|w| kind.contains(w))
            };
            // (TS: a namespace's body is the namespace's, whose `const` is a
            // member: no block of the function around)
            let chain: Vec<&Node> = std::iter::once(&n).chain(anc.iter().rev()).collect();
            let ns_body = |i: usize| {
                chain[i].kind_str() == "statement_block"
                    && chain
                        .get(i + 1)
                        .is_some_and(|p| matches!(p.kind_str(), "internal_module" | "module"))
            };
            let scope = (0..chain.len())
                .find(|&i| {
                    crate::refs::is_scope(chain[i].kind_str()) || of_type(chain[i].kind_str())
                })
                .filter(|&i| scoped && !hoisted && !of_type(chain[i].kind_str()) && !ns_body(i))
                .map(|i| chain[i]);
            // (Kotlin: a `val` / `var` is the local's from the end of its
            // declaration on, its own `variable_declaration` included)
            let kotlin_end = (lang == Some(Lang::Kotlin))
                .then(|| {
                    std::iter::once(n)
                        .chain((0..2).filter_map(|i| up(anc, i)))
                        .find(|x| x.kind_str() == "property_declaration")
                        .map(|x| x.end_byte())
                })
                .flatten();
            if let Some(scope) = scope {
                let (lo, hi) = (scope.start_byte(), scope.end_byte());
                let lo = kotlin_end.map_or(lo, |e| lo.max(e));
                let c_family = matches!(lang, Some(Lang::C | Lang::Cpp));
                self.blocked.extend(self.declared[had..].iter().map(|(at, name)| {
                    // C, C++: the declarator's end is the locus. An array
                    // bound before it still reads the outer name.
                    let from = if c_family { *at } else { lo };
                    (from, hi, name.clone())
                }));
                // (its range says where it hides: no local of the whole function)
                self.declared.truncate(had);
            } else if let Some(e) = kotlin_end {
                for (b, name) in &self.declared[had..] {
                    self.after.insert((*b, name.clone()), e);
                }
            }
        }
        if k == "infix_expression" && scala_compound(n, src) {
            // Scala `hits += 1`
            let mut out = Vec::new();
            if let Some(t) = n.by_field("left") {
                targets(t, src, "augmented", &mut out, 0);
            }
            for (node, path, ctx) in out {
                self.push(node, RefKind::Write, path.clone(), ctx);
                self.push(node, RefKind::Read, path, "read");
            }
        } else if k == "assignment_expression"
            && up(anc, 0).is_some_and(|p| p.kind_str() == "arguments")
            && crate::parse::current() == Some(crate::lang::Lang::Scala)
        {
            // Scala `Local(a = 1)`: an argument given by name writes nothing
        } else if k == "attribute_argument"
            && crate::parse::current() == Some(crate::lang::Lang::CSharp)
            && n.by_field("name").is_some()
        {
            // C# `[Help(Topic = "t")]`: the name is the attribute's member;
            // tree-sitter represents it as an attribute_argument, not an
            // assignment_expression.
            if let (Some(name), Some(mut path)) =
                (n.by_field("name"), csharp_attribute_owner(anc, src))
            {
                path.push(text(name, src));
                self.push(name, RefKind::Write, path, "assign");
            }
        } else if ASSIGNMENTS.contains(&k) || go_assigning(n, k, src) {
            let target = n
                .by_field("left")
                .or_else(|| n.by_field("target"))
                .or_else(|| kids(n).into_iter().next());
            let has_value = n.by_field("right").is_some()
                || n.by_field("result").is_some()
                || n.named_child_count() >= 2;
            if let (Some(t), true) = (target, has_value) {
                let augmented = is_augmented(n, k, src);
                let mut out = Vec::new();
                targets(t, src, if augmented { "augmented" } else { "assign" }, &mut out, 0);
                // C# `new C { X = 1, Inner = { Size = 2 } }`: a member of
                // what is created (the standard's 12.8.17.3)
                if let Some(prefix) =
                    csharp_initialized(anc, src).or_else(|| csharp_attribute_owner(anc, src))
                {
                    for (_, path, _) in out.iter_mut().filter(|(_, p, _)| p.len() == 1) {
                        let mut full = prefix.clone();
                        full.append(path);
                        *path = full;
                    }
                }
                for (node, path, ctx) in out {
                    // `x = 1` declares a local `x`; `$x = 1`, `@@x = 1` do not
                    if self.assignment_declares
                        && !augmented
                        && path.len() == 1
                        && ctx == "assign"
                        && node.kind_str() == "identifier"
                    {
                        self.declared.push((node.start_byte(), path[0].clone()));
                    }
                    self.push(node, RefKind::Write, path.clone(), ctx);
                    if augmented {
                        self.push(node, RefKind::Read, path, "read");
                    }
                }
            }
        } else if UPDATES.contains(&k) {
            let t = text(n, src);
            // Swift `bump(&count)`: an `inout` argument is written (and read)
            // by the call ("In-Out Parameters")
            let inout = k == "prefix_expression"
                && crate::parse::current() == Some(crate::lang::Lang::Swift)
                && n.by_field("operation").is_some_and(|o| text(o, src) == "&");
            if t.starts_with("++")
                || t.starts_with("--")
                || t.ends_with("++")
                || t.ends_with("--")
                || inout
            {
                let target = n
                    .by_field("argument")
                    .or_else(|| n.by_field("operand"))
                    .or_else(|| n.by_field("target").filter(|_| inout))
                    .or_else(|| kids(n).into_iter().next());
                let mut out = Vec::new();
                if let Some(t) = target {
                    targets(t, src, "augmented", &mut out, 0);
                }
                for (node, path, ctx) in out {
                    self.push(node, RefKind::Write, path.clone(), ctx);
                    self.push(node, RefKind::Read, path, "read");
                }
            }
        } else if k == "delete_statement" {
            let mut out = Vec::new();
            for c in kids(n) {
                targets(c, src, "delete", &mut out, 0);
            }
            for (node, path, ctx) in out {
                self.push(node, RefKind::Write, path, ctx);
            }
        }
        if BARE_KINDS.contains(&k)
            || (k == "type_identifier" && crate::parse::current() == Some(crate::lang::Lang::Rust))
            // JS `{ helper }`: the value of the name
            || k == "shorthand_property_identifier"
        {
            // Rust's grammar calls a unit struct used as a value a
            // `type_identifier`; outside a type position it is an ordinary use.
            // (C++ `~Repo()`: a destructor's name reads no value)
            if up(anc, 0).is_some_and(|p| p.kind_str() == "destructor_name") {
                return;
            }
            self.bare(n, src, anc);
        } else if MEMBER_KINDS.contains(&k) {
            self.member(n, src, anc);
        }
    }

    fn push(&mut self, n: Node, kind: RefKind, path: Vec<String>, context: &'static str) {
        let through_call = matches!(kind, RefKind::Read | RefKind::Attr)
            && path.iter().any(|s| s == UNKNOWN)
            && read_through_call(&path);
        if path.is_empty() || path.iter().any(|s| s.is_empty() || (s == UNKNOWN && !through_call)) {
            return;
        }
        // (C# `(_, var b) = p`: `_` is a discard only where no variable of
        // the name is in scope, Roslyn's `BindDeconstructionVariables`; a
        // write of it names the field `_` or nothing)
        let underscore_target = kind == RefKind::Write
            && path == ["_"]
            && crate::parse::current() == Some(crate::lang::Lang::CSharp);
        if path.len() == 1
            && matches!(path[0].as_str(), "self" | "super" | "crate" | "_")
            && !underscore_target
        {
            return;
        }
        self.uses.push(RefFact {
            line: line(n),
            kind,
            path,
            context,
            from_def: None,
            rare: None,
            args: None,
            self_arg: false,
            hints: Vec::new(),
            targs: 0,
            arity: None,
            recv: None,
            byte: n.start_byte(),
        });
    }

    fn declarations(&mut self, n: Node, k: &str, src: &[u8], defs: &[Def]) {
        let parameter = k.contains("parameter") && !k.contains("type_parameter");
        if let Some((_, name)) = cpp_parenthesized_declaration(n, src, defs) {
            self.declared.push((name.end_byte(), text(name, src)));
            return;
        }
        if !parameter && !DECLARATIONS.contains(&k) {
            return;
        }
        // C / C++: only the declarator binds a name. The initializer's names
        // are uses (`int (*fp)(int) = _Generic(…, int: f, default: g)`), and
        // an `extern` declaration names an object of external linkage, not a
        // local. The enclosing declaration handles every init_declarator.
        if matches!(crate::parse::current(), Some(crate::lang::Lang::C | crate::lang::Lang::Cpp))
            && matches!(k, "declaration" | "init_declarator")
        {
            if k == "declaration" && !is_extern(n, src) {
                let mut cursor = n.walk();
                for d in n.children_by_field_name("declarator", &mut cursor) {
                    if let Some(name) = bound_name(d, src) {
                        // The locus follows the complete declarator and
                        // precedes its initializer (`int N[N]`, `T x = …`).
                        let at = if d.kind_str() == "init_declarator" {
                            d.by_field("declarator").map_or_else(|| d.end_byte(), |v| v.end_byte())
                        } else {
                            d.end_byte()
                        };
                        self.declared.push((at, name));
                    }
                }
            }
            return;
        }
        // (Go `for _, x = range xs`, `case x = <-ch`: assigned, not declared)
        if go_assigning(n, k, src) {
            return;
        }
        // Java `try (res)`: an existing variable named, no declaration
        // (JLS 14.20.3)
        if k == "resource" && n.by_field("name").is_none() {
            return;
        }
        // JS `for ([a, b] of rows)` with no `let` / `const` / `var` assigns
        // names declared elsewhere
        if k == "for_in_statement"
            && n.by_field("kind").is_none()
            && matches!(
                crate::parse::current(),
                Some(
                    crate::lang::Lang::JavaScript
                        | crate::lang::Lang::TypeScript
                        | crate::lang::Lang::Tsx
                )
            )
        {
            return;
        }
        if let Some(name) = bound_name(n, src) {
            self.declared.push((n.start_byte(), name));
        }
        // names bound by a pattern or listed on the left: `a, b := f()`,
        // `for k, v in d`, `const { a, b } = x`, `let (a, b) = t`
        for field in ["left", "name", "pattern", "declarator", "alias", "key", "value_name"] {
            // (every one of them: Go `var body, expected string`)
            let mut cursor = n.walk();
            let sides: Vec<Node> = n.children_by_field_name(field, &mut cursor).collect();
            for side in sides {
                let mut stack = vec![(side, 0)];
                while let Some((c, depth)) = stack.pop() {
                    if BARE_KINDS.contains(&c.kind_str())
                        || c.kind_str() == "shorthand_property_identifier_pattern"
                    {
                        self.declared.push((n.start_byte(), text(c, src)));
                    } else if matches!(
                        c.kind_str(),
                        "object_assignment_pattern" | "assignment_pattern"
                    ) {
                        // (`{ cb = fallback }`: the default is read, not bound)
                        stack.extend(c.by_field("left").map(|x| (x, depth + 1)));
                    } else if c.kind_str() == "pair_pattern" {
                        // (`{ key: name }`: the key names a property)
                        stack.extend(c.by_field("value").map(|x| (x, depth + 1)));
                    } else if depth < 4 && !MEMBER_KINDS.contains(&c.kind_str()) {
                        stack.extend(kids(c).into_iter().map(|x| (x, depth + 1)));
                    }
                }
            }
        }
    }

    /// A bare name in an expression.
    fn bare<'t>(&mut self, n: Node<'t>, src: &[u8], anc: &[Node<'t>]) {
        // Scala `Local(a = 1)`: the name of an argument, no variable
        if crate::parse::current() == Some(crate::lang::Lang::Scala)
            && up(anc, 1).is_some_and(|g| g.kind_str() == "arguments")
            && up(anc, 0).is_some_and(|p| {
                p.kind_str() == "assignment_expression"
                    && p.by_field("left").is_some_and(|l| l.id() == n.id())
            })
        {
            return;
        }
        let Some(p) = up(anc, 0) else { return };
        let pk = p.kind_str();
        if crate::parse::current() == Some(crate::lang::Lang::CSharp) {
            // A property-pattern member belongs to the pattern input, not to
            // the enclosing class. `refs` emits it with that input as receiver.
            if pk == "subpattern" && first_named(p) == Some(n.id()) {
                return;
            }
            // In `x is B`, B is tested as a type, not read as a value. Case
            // labels (`case Zero:`, `case Limits.Max:`) remain value reads.
            if pk == "constant_pattern"
                && up(anc, 1).is_some_and(|g| g.kind_str() == "is_pattern_expression")
            {
                return;
            }
        }
        // Kotlin `Command(name = "x")`: the name of an argument, no variable
        if pk == "value_argument"
            && p.child(0).is_some_and(|c| c.id() == n.id())
            && p.child(1).is_some_and(|c| c.kind_str() == "=")
        {
            return;
        }
        // C# `p with { Age = 3 }`: the copy's member written (the grammar
        // gives the names and values as children of the initializer, in turn)
        if pk == "with_initializer" && crate::parse::current() == Some(crate::lang::Lang::CSharp) {
            let named: Vec<Node> =
                kids(p).into_iter().filter(|c| !c.kind_str().contains("comment")).collect();
            if named.iter().position(|c| c.id() == n.id()).is_some_and(|i| i % 2 == 0) {
                let copied = up(anc, 1)
                    .filter(|w| w.kind_str() == "with_expression")
                    .and_then(|w| kids(w).into_iter().next())
                    .and_then(|v| path_of(v, src))
                    .filter(|v| !v.iter().any(|s| s == crate::refs::UNKNOWN));
                if let Some(mut path) = copied {
                    path.push(text(n, src));
                    self.push(n, RefKind::Write, path, "assign");
                }
                return;
            }
        }
        // (a parameter's name; its default value is read like any other)
        let default_value = ["value", "default_value", "default"]
            .iter()
            .any(|f| p.by_field(f).is_some_and(|v| v.id() == n.id()))
            || (crate::parse::current() == Some(crate::lang::Lang::CSharp) && {
                // C#'s `parameter` gives its default no field: it follows `=`.
                let mut cursor = p.walk();
                let children: Vec<Node> = p.children(&mut cursor).collect();
                children
                    .iter()
                    .position(|c| c.kind_str() == "=")
                    .is_some_and(|eq| children.iter().skip(eq + 1).any(|c| c.id() == n.id()))
            });
        if pk.contains("parameter") && !default_value {
            self.declared.push((n.start_byte(), text(n, src)));
            return;
        }
        // the key of a Go composite literal (`S{n: 1}`) names a field of the
        // new value, it reads nothing
        // (of a map, an array or a slice the key is a value: `map[int]string{
        // Key: "k"}` reads the constant Key)
        if pk == "literal_element"
            && up(anc, 1)
                .is_some_and(|k| k.kind_str() == "keyed_element" && first_named(k) == Some(p.id()))
            && !up(anc, 3).is_some_and(|lit| {
                lit.kind_str() == "composite_literal"
                    && lit.by_field("type").is_some_and(|t| {
                        matches!(t.kind_str(), "map_type" | "array_type" | "slice_type")
                    })
            })
        {
            return;
        }
        // (a Rust attribute's arguments are macro input: `#[derive(Debug)]`
        // names a derive macro, never a value)
        if anc
            .iter()
            .rev()
            .take(8)
            .any(|a| matches!(a.kind_str(), "attribute_item" | "inner_attribute_item"))
        {
            return;
        }
        // Java `case RED:` in a switch on an enum: the constant of the
        // selector's enum (JLS 6.5.6.1), whatever a field of that name is;
        // the resolver falls back to the bare name for a constant expression
        if pk == "switch_label" && crate::parse::current() == Some(crate::lang::Lang::Java) {
            let selector = anc
                .iter()
                .rev()
                .find(|a| matches!(a.kind_str(), "switch_expression" | "switch_statement"))
                .and_then(|sw| sw.by_field("condition"))
                .map(|c| {
                    if c.kind_str() == "parenthesized_expression" {
                        kids(c).into_iter().next().unwrap_or(c)
                    } else {
                        c
                    }
                })
                .and_then(|v| {
                    if v.kind_str() == "identifier" {
                        Some(vec![bare_name(v, src)])
                    } else {
                        member_path(v, src)
                    }
                })
                .filter(|v| !v.iter().any(|s| s == UNKNOWN));
            if let Some(mut path) = selector {
                path.push(bare_name(n, src));
                self.push(n, RefKind::Read, path, "case_label");
                return;
            }
        }
        // (a base named where a type is declared is its base, no value read)
        if pk.contains("heritage")
            || pk.contains("extends")
            || pk.contains("implements")
            || pk.contains("superclass")
            || pk.contains("delegation_specifier")
            || matches!(pk, "base_list" | "base_class_clause" | "super_interfaces")
            || (pk == "argument_list"
                && up(anc, 1).is_some_and(|c| c.kind_str() == "class_definition"))
        {
            return;
        }
        // C# `Maybe.Nothing<T>()`, `List<string>`: the name inside a
        // `generic_name` is a generic method's or a type's, no value read
        if pk == "generic_name" {
            return;
        }
        // (Python `timeout: float = DEFAULT`: the default is a value, the
        // node's kind only says the parameter is typed)
        let typed_default = is_typed_default(p, n);
        // (Go `[Size]int`: the length is a constant read)
        let array_length =
            pk == "array_type" && p.by_field("length").is_some_and(|l| l.id() == n.id());
        if pk.contains("import")
            || (pk.contains("type") && !typed_default && !array_length)
            || pk.contains("label")
            || pk.contains("decorator")
            || (pk.contains("annotation") && !java_element_value(pk))
            || matches!(pk, "global_statement" | "nonlocal_statement" | "keyed_element")
        {
            return;
        }
        // the member part of `a.b`, a declared name, a callee, a key
        for field in [
            "name",
            "property",
            "attribute",
            "field",
            "function",
            "key",
            "label",
            "alias",
            "method",
            "declarator",
            "pattern",
            "suffix",
            // (`new Foo { … }`: the type built, no value read; a JS `new`
            // takes a value, which is read)
            "type",
        ] {
            if p.by_field(field).is_some_and(|x| x.id() == n.id()) {
                return;
            }
        }
        if pk == "navigation_suffix" || (is_call_kind(pk) && first_named(p) == Some(n.id())) {
            return;
        }
        if MEMBER_KINDS.contains(&pk) && first_named(p) != Some(n.id()) {
            return; // the member part of a shape with no fields
        }
        // a Rust macro's arguments are tokens to the grammar: a name after
        // `::` or `.` there is the last part of a path or a member
        // (`assert!(f(Mode::Count))`, `assert_eq!(c.n, 1)`), never a bare
        // name of its own; `macro_state_uses` reads the arguments as the
        // expression they are
        if pk == "token_tree"
            && n.prev_sibling().is_some_and(|s| matches!(s.kind_str(), "::" | "."))
        {
            return;
        }
        if is_write_target(n, anc) || crate::refs::swift_misparsed_callee(n, anc) {
            return;
        }
        // C `(*f)(x)`: the function called through `*` and parentheses
        if crate::parse::current() == Some(crate::lang::Lang::C) {
            let mut cur = n;
            let mut i = 0;
            while let Some(p) = up(anc, i) {
                if matches!(p.kind_str(), "parenthesized_expression" | "pointer_expression") {
                    cur = p;
                    i += 1;
                    continue;
                }
                if i > 0 && is_callee(p, cur) {
                    return;
                }
                break;
            }
        }
        let path = vec![bare_name(n, src)];
        if calls_mutator(n, src, anc) {
            self.push(n, RefKind::Write, path.clone(), "mutate");
        }
        // (the object of `a.b` is read on the way to `b`: no value of its own)
        // (Swift `Repo.self`: the name itself is the value)
        let swift_self = crate::parse::current() == Some(crate::lang::Lang::Swift)
            && up(anc, 0)
                .and_then(|p| p.by_field("suffix"))
                .and_then(|s| s.by_field("suffix"))
                .is_some_and(|s| text(s, src) == "self");
        let ctx = if MEMBER_KINDS.contains(&pk) && !swift_self {
            "object"
        } else if python_default(n, anc) {
            // (read where the `def` is written: the resolver looks it up in
            // the scope around the function)
            "default"
        } else {
            "read"
        };
        self.push(n, RefKind::Read, path, ctx);
    }

    /// `a.b` in an expression: read on its own (`Attr`, as a method taken as a
    /// value is), read on the way to something else, or changed in place.
    fn member<'t>(&mut self, n: Node<'t>, src: &[u8], anc: &[Node<'t>]) {
        let Some(path) = member_path(n, src) else { return };
        let through_call = path.iter().any(|s| s == UNKNOWN);
        if path.len() < 2 || (through_call && !read_through_call(&path)) {
            return;
        }
        let Some(p) = up(anc, 0) else { return };
        // (C++ `Status::operator=` defined out of its class: the name a
        // definition is written with, no value read)
        if p.kind_str() == "function_declarator" {
            return;
        }
        if crate::parse::current() == Some(crate::lang::Lang::CSharp)
            && p.kind_str() == "subpattern"
            && first_named(p) == Some(n.id())
        {
            return;
        }
        if is_callee(p, n) || is_write_target(n, anc) || crate::refs::swift_misparsed_callee(n, anc)
        {
            return;
        }
        if p.kind_str().contains("import")
            || (p.kind_str().contains("type") && !is_typed_default(p, n))
        {
            return;
        }
        // Swift `Repo.self`, `r.self`: the type or value itself is read
        if crate::parse::current() == Some(crate::lang::Lang::Swift)
            && path.last().is_some_and(|s| s == "self")
        {
            if !is_object(p, n) {
                self.push(n, RefKind::Read, path[..path.len() - 1].to_vec(), "read");
            }
            return;
        }
        if is_object(p, n) {
            if !through_call && calls_mutator(n, src, anc) {
                self.push(n, RefKind::Write, path.clone(), "mutate");
            }
            self.push(n, RefKind::Read, path, "read");
        } else {
            self.push(n, RefKind::Attr, path, "property_read");
        }
    }

    /// The uses that are not of a name the enclosing function declared; in a
    /// language where a name from another file has to be imported
    /// (`needs_import`), only the file's own state names and its imports.
    pub fn finish(
        mut self,
        defs: &[Def],
        imports: &[ImportFact],
        needs_import: bool,
        innermost: impl Fn(&[usize]) -> Vec<Option<usize>>,
    ) -> Vec<RefFact> {
        let at = |pairs: &[(usize, String)]| -> Vec<(Option<usize>, String)> {
            let bytes: Vec<usize> = pairs.iter().map(|(b, _)| *b).collect();
            innermost(&bytes).into_iter().zip(pairs.iter().map(|(_, n)| n.clone())).collect()
        };
        // the callable that owns a position, through properties and constants
        let owner = |mut d: Option<usize>| -> Option<usize> {
            while let Some(x) = d {
                if !defs[x].extra {
                    return defs[x].kind.is_callable().then_some(x);
                }
                d = defs[x].parent;
            }
            None
        };
        let outer: HashSet<(usize, String)> =
            at(&self.outer).into_iter().filter_map(|(d, n)| Some((owner(d)?, n))).collect();
        // (each name with the first byte it hides from: 0, the whole function)
        let mut locals: HashMap<usize, HashMap<String, usize>> = HashMap::new();
        for ((d, name), (b, _)) in at(&self.declared).into_iter().zip(&self.declared) {
            if let Some(f) = owner(d) {
                if !outer.contains(&(f, name.clone())) {
                    let from = self.after.get(&(*b, name.clone())).copied().unwrap_or(0);
                    let e = locals.entry(f).or_default().entry(name).or_insert(from);
                    *e = (*e).min(from);
                }
            }
        }
        // (Java: a local or anonymous class may inherit a field of the name,
        // which hides the method's local around it; resolution knows its
        // bases, so the use is kept for it: JLS 6.4.1)
        let java = crate::parse::current() == Some(crate::lang::Lang::Java);
        let shadowed = |mut d: Option<usize>, name: &str, byte: usize| -> bool {
            while let Some(x) = d {
                if locals.get(&x).and_then(|s| s.get(name)).is_some_and(|&from| from <= byte) {
                    return true;
                }
                if java
                    && defs[x].kind.is_class_like()
                    && defs[x].parent.is_some_and(|p| defs[p].kind.is_callable())
                {
                    return false;
                }
                d = defs[x].parent;
            }
            false
        };
        let mut known: HashSet<&str> = HashSet::new();
        if needs_import {
            // the file's own names (a variable, or a class whose field is written)
            known.extend(defs.iter().map(|d| d.name.as_str()));
            for imp in imports {
                for (name, alias) in &imp.names {
                    known.insert(alias.as_deref().unwrap_or(name.as_str()));
                }
                if let Some(a) = &imp.alias {
                    known.insert(a.as_str());
                }
                known.extend(imp.module.rsplit(['.', '/', ':']).next());
                // (Python `import pkg.m` binds `pkg`)
                if crate::parse::current() == Some(crate::lang::Lang::Python) {
                    known.extend(imp.module.split('.').next());
                }
            }
        }
        let star = imports.iter().any(|i| i.form == crate::facts::ImportForm::Wildcard);
        let bytes: Vec<usize> = self.uses.iter().map(|u| u.byte).collect();
        let homes = innermost(&bytes);
        let mut seen: HashSet<(Option<usize>, RefKind, Vec<String>)> = HashSet::new();
        let mut out = Vec::new();
        for (mut u, home) in std::mem::take(&mut self.uses).into_iter().zip(homes) {
            let head = u.path[0].as_str();
            // the declaration of the variable itself is not a use of it
            if let Some(h) = home {
                if u.path.len() == 1
                    && defs[h].extra
                    && defs[h].name == *u.path.last().expect("a path")
                {
                    continue;
                }
            }
            // a local of the same name hides a variable; `local.field` is the
            // field of the object the local holds, which resolution types
            if u.path.len() == 1 && shadowed(home, head, u.byte) {
                continue;
            }
            // (or the name of a block the use is written in, unless what the
            // block declares by it is a function: `const f = () => …`)
            // (Java: a local or anonymous class between the block and the use,
            // as above)
            let class_between = |lo: usize| {
                java && defs.iter().any(|d| {
                    d.kind.is_class_like()
                        && d.parent.is_some_and(|p| defs[p].kind.is_callable())
                        && lo <= d.start_byte
                        && d.start_byte <= u.byte
                        && u.byte < d.end_byte
                })
            };
            if u.path.len() == 1
                && self.blocked.iter().any(|(lo, hi, n)| {
                    n == head
                        && *lo <= u.byte
                        && u.byte < *hi
                        && !class_between(*lo)
                        && !defs.iter().any(|d| {
                            d.name == *n
                                && d.kind.is_callable()
                                && *lo <= d.start_byte
                                && d.start_byte < *hi
                        })
                })
            {
                continue;
            }
            // (`ctx.headers` of a parameter or local `ctx`: the member of the
            // object it holds, which resolution types)
            let of_local = u.path.len() > 1
                && (shadowed(home, head, u.byte)
                    || self
                        .blocked
                        .iter()
                        .any(|(lo, hi, n)| n == head && *lo <= u.byte && u.byte < *hi));
            // (a glob import brings names the file never writes: a type or a
            // constant it names, `Bar` of `use other::*;`, is kept for
            // resolution to look up there)
            let globbed = star && head.chars().next().is_some_and(char::is_uppercase);
            if needs_import
                && !matches!(head, "self" | "super" | "crate")
                && !known.contains(head)
                && !of_local
                && !globbed
            {
                continue;
            }
            if !seen.insert((home, u.kind, u.path.clone())) {
                continue;
            }
            u.from_def = None; // assigned with the other references
            out.push(u);
        }
        out
    }
}

/// A bare name as the definitions spell it (`$hits` is `hits`, as
/// `add_extras` strips the sigil).
fn bare_name(n: Node, src: &[u8]) -> String {
    let written = text(n, src);
    // (the sigil is PHP's: a JS / TS `$name` is spelled with it)
    if matches!(
        crate::parse::current(),
        Some(crate::lang::Lang::Php | crate::lang::Lang::Ruby | crate::lang::Lang::Swift)
    ) {
        written.trim_start_matches('$').to_string()
    } else {
        written
    }
}

/// `path_of`, and PHP `self::$total` (whose `$total` `path_of` cannot name).
/// Java `@Ann(MAX)`, `@Ann(v = MAX)`, `@Ann({A, B})`: an element value is an
/// expression (JLS 9.7.1), whose names are read.
fn java_element_value(pk: &str) -> bool {
    crate::parse::current() == Some(crate::lang::Lang::Java)
        && matches!(
            pk,
            "annotation_argument_list" | "element_value_pair" | "element_value_array_initializer"
        )
}

fn member_path(n: Node, src: &[u8]) -> Option<Vec<String>> {
    if n.kind_str() == "scoped_property_access_expression" {
        let mut p = path_of(n.by_field("scope")?, src)?;
        let name = n.by_field("name")?;
        let inner = kids(name).into_iter().find(|c| c.kind_str() == "name").unwrap_or(name);
        p.push(text(inner, src).trim_start_matches('$').to_string());
        return Some(p);
    }
    path_of(n, src)
}

/// C# `tokens.Last().Text`, C `make_ptr()->value`, `Make().Name`: a member
/// read of what a call gives is a read of that member, which the walk types
/// through the call; the path starts at a name and ends on the member.
fn read_through_call(path: &[String]) -> bool {
    matches!(crate::parse::current(), Some(crate::lang::Lang::CSharp | crate::lang::Lang::C))
        && path.first().is_some_and(|s| s != UNKNOWN && !s.starts_with('['))
        && path.last().is_some_and(|s| s != UNKNOWN && !s.starts_with('['))
}

/// Scala writes `x += 1` as an infix expression.
fn scala_compound(n: Node, src: &[u8]) -> bool {
    n.by_field("operator").is_some_and(|o| {
        let t = text(o, src);
        t.len() >= 2 && t.ends_with('=') && !matches!(t.as_str(), "==" | "!=" | "<=" | ">=" | "===")
    })
}

fn first_named(n: Node) -> Option<usize> {
    n.named_child(0).map(|c| c.id())
}

/// `a op= b`, as opposed to `a = b`.
fn is_augmented(n: Node, k: &str, src: &[u8]) -> bool {
    if k.contains("augmented") || k.contains("compound") || k == "operator_assignment" {
        return true;
    }
    let mut cursor = n.walk();
    let op = n.by_field("operator").or_else(|| {
        n.children(&mut cursor).find(|c| !c.is_named() && text(*c, src).ends_with('='))
    });
    op.is_some_and(|o| {
        let t = text(o, src);
        t != "="
            && t != ":="
            && t.ends_with('=')
            && !matches!(t.as_str(), "==" | "!=" | "<=" | ">=")
    })
}

/// The names and members an assignment target writes.
fn targets<'t>(
    t: Node<'t>,
    src: &[u8],
    ctx: &'static str,
    out: &mut Vec<(Node<'t>, Vec<String>, &'static str)>,
    depth: usize,
) {
    if depth > MAX_CLIMB {
        return;
    }
    let k = t.kind_str();
    if BARE_KINDS.contains(&k) {
        out.push((t, vec![bare_name(t, src)], ctx));
    } else if MEMBER_KINDS.contains(&k) {
        if let Some(p) = member_path(t, src) {
            out.push((t, p, ctx));
            c_enclosing(t, src, out);
        }
    } else if is_item(k) {
        let base = ["value", "object", "operand", "argument", "expression", "array"]
            .iter()
            .find_map(|f| t.by_field(f))
            .or_else(|| kids(t).into_iter().next());
        if let Some(b) = base {
            targets(b, src, if ctx == "delete" { ctx } else { "item" }, out, depth + 1);
        }
    } else if k == "directly_assignable_expression" {
        // Kotlin / Swift: a name, `a.b` or `a[i]` spelled as base and suffix
        let ks = kids(t);
        match ks.as_slice() {
            [one] => targets(*one, src, ctx, out, depth + 1),
            // (Kotlin `o.st.n = 1`: every suffix is a member on the way; with
            // an index or a call between them, `o.xs[0].n`, the member's
            // owner is no path)
            [base, rest @ ..]
                if rest.last().is_some_and(|l| l.kind_str() == "navigation_suffix") =>
            {
                if !rest.iter().all(|s| s.kind_str() == "navigation_suffix") {
                    return;
                }
                if let Some(mut p) = path_of(*base, src) {
                    for s in rest {
                        let Some(name) = kids(*s).into_iter().last() else { return };
                        p.push(text(name, src));
                    }
                    out.push((t, p, ctx));
                }
            }
            [base, ..] => targets(*base, src, "item", out, depth + 1),
            [] => {}
        }
    } else if k == "struct_expression" && crate::parse::current() == Some(crate::lang::Lang::Rust) {
        // Destructuring assignment is parsed with expression nodes:
        // `Position { x: LAST, y: _ } = p`. The labels name Position's fields;
        // only the values on their right are existing places being assigned.
        for list in kids(t).into_iter().filter(|c| c.kind_str() == "field_initializer_list") {
            for field in kids(list) {
                if matches!(field.kind_str(), "field_initializer" | "shorthand_field_initializer") {
                    let value = field.by_field("value").unwrap_or(field);
                    targets(value, src, ctx, out, depth + 1);
                }
            }
        }
    } else if TARGET_LISTS.contains(&k) {
        for c in kids(t) {
            // (C# wraps each element of a tuple in `argument`; a
            // `declaration_expression` there declares, it writes nothing)
            let c = (c.kind_str() == "argument" && k == "tuple_expression")
                .then(|| kids(c).into_iter().last())
                .flatten()
                .unwrap_or(c);
            targets(c, src, ctx, out, depth + 1);
        }
    }
}

/// C, C++ `r->path.data = p`, `h2c->state.length -= n`: a member reached
/// through `.` is stored inside the object before the dot, so a write of it
/// changes that object too: a write (context `member`, not the `mutate` a
/// method's name guesses) of each enclosing member or variable, up to the
/// first `->`, `*`, subscript or call: past those the object is reached
/// through a pointer and is not written (ISO C 6.5.2.3: `.` designates a
/// member of the structure or union itself). Go, Rust, C# and Swift write
/// `.` for a member of a value and of a reference alike: the enclosing
/// writes are offered the same way and the resolver keeps those whose
/// member holds its value (a Go or Rust field not written as a pointer or a
/// reference, a C# or Swift field of a `struct` type).
fn c_enclosing<'t>(t: Node<'t>, src: &[u8], out: &mut Vec<(Node<'t>, Vec<String>, &'static str)>) {
    use crate::lang::Lang;
    let lang = crate::parse::current();
    // (the member expression's kind and its object's field)
    let (kind, object) = match lang {
        Some(Lang::C | Lang::Cpp) => ("field_expression", "argument"),
        Some(Lang::Rust) => ("field_expression", "value"),
        Some(Lang::Go) => ("selector_expression", "operand"),
        Some(Lang::CSharp) => ("member_access_expression", "expression"),
        Some(Lang::Swift) => ("navigation_expression", "target"),
        _ => return,
    };
    let mut cur = t;
    for _ in 0..MAX_CLIMB {
        if cur.kind_str() != kind {
            return;
        }
        if matches!(lang, Some(Lang::C | Lang::Cpp))
            && !cur.by_field("operator").is_some_and(|o| text(o, src) == ".")
        {
            return;
        }
        let Some(obj) = cur.by_field(object) else { return };
        if obj.kind_str() == kind {
            let Some(p) = member_path(obj, src) else { return };
            out.push((obj, p, "member"));
            cur = obj;
        } else if matches!(obj.kind_str(), "identifier" | "simple_identifier") {
            out.push((obj, vec![bare_name(obj, src)], "member"));
            return;
        } else {
            return;
        }
    }
}

fn is_item(k: &str) -> bool {
    k.contains("subscript")
        || k == "index_expression"
        || k.contains("element_access")
        || k == "element_reference"
        || k == "indexing_expression"
}

/// The `i`-th ancestor (0: the parent) from the walk's stack of ancestors:
/// tree-sitter finds a parent by walking down from the root again.
fn up<'t>(anc: &[Node<'t>], i: usize) -> Option<Node<'t>> {
    anc.len().checked_sub(i + 1).map(|j| anc[j])
}

/// C# `[Help(Topic = "t")]`: the named argument writes the attribute's member.
fn csharp_attribute_owner(anc: &[Node], src: &[u8]) -> Option<Vec<String>> {
    if crate::parse::current() != Some(crate::lang::Lang::CSharp) {
        return None;
    }
    let attribute = anc.iter().rev().find(|a| a.kind_str() == "attribute")?;
    let mut path = path_of(attribute.by_field("name")?, src)?;
    let last = path.last_mut()?;
    if !last.ends_with("Attribute") {
        last.push_str("Attribute");
    }
    Some(path)
}

/// Whether `n` is written: assigned to, updated or deleted.
/// C#: the path of what an object initializer's assignment writes a member
/// of: `new C { X = 1 }` is `C`; nested, `new C { Inner = { Size = 2 } }` is
/// `C`, `Inner`. None outside an object initializer.
fn csharp_initialized(anc: &[Node], src: &[u8]) -> Option<Vec<String>> {
    if crate::parse::current() != Some(crate::lang::Lang::CSharp) {
        return None;
    }
    let mut names: Vec<String> = Vec::new();
    let mut i = 0;
    loop {
        if up(anc, i)?.kind_str() != "initializer_expression" {
            return None;
        }
        let holder = up(anc, i + 1)?;
        match holder.kind_str() {
            "object_creation_expression" => {
                // (the type's member: a state path holds no `()`, and the
                // type answers for the value it makes)
                let mut p = path_of(holder.by_field("type")?, src)?;
                names.reverse();
                p.extend(names);
                return Some(p);
            }
            // `new() { X = 1 }`: the type is the place's — the parameter it
            // is given as (the callee's path and `[out i]`, which the walk
            // turns into that parameter's type), or the declared type
            "implicit_object_creation_expression" => {
                let place = up(anc, i + 2)?;
                let mut p = match place.kind_str() {
                    "argument" => {
                        let list = up(anc, i + 3).filter(|l| l.kind_str() == "argument_list")?;
                        let call =
                            up(anc, i + 4).filter(|c| c.kind_str() == "invocation_expression")?;
                        let at = kids(list)
                            .into_iter()
                            .filter(|c| c.kind_str() != "comment")
                            .position(|c| c.id() == place.id())?;
                        let mut p = path_of(call.by_field("function")?, src)
                            .filter(|p| !p.iter().any(|s| s == UNKNOWN))?;
                        p.push(crate::refs::out_param(at));
                        p
                    }
                    "variable_declarator" => {
                        let decl =
                            up(anc, i + 3).filter(|d| d.kind_str() == "variable_declaration")?;
                        let ty =
                            decl.by_field("type").filter(|t| t.kind_str() != "implicit_type")?;
                        path_of(ty, src)?
                    }
                    // `return new() { … };`, `=> new() { … }`: the result the
                    // member around declares
                    "return_statement" | "arrow_expression_clause" => {
                        let mut found = None;
                        for j in i + 3..i + 3 + MAX_CLIMB * 4 {
                            let Some(a) = up(anc, j) else { break };
                            match a.kind_str() {
                                "lambda_expression" | "anonymous_method_expression" => break,
                                "method_declaration"
                                | "local_function_statement"
                                | "property_declaration"
                                | "operator_declaration"
                                | "conversion_operator_declaration" => {
                                    found = a.by_field("returns").or_else(|| a.by_field("type"));
                                    break;
                                }
                                _ => {}
                            }
                        }
                        path_of(found?, src)?
                    }
                    _ => return None,
                };
                names.reverse();
                p.extend(names);
                return Some(p);
            }
            "assignment_expression" => {
                names.push(text(holder.by_field("left")?, src));
                i += 2;
            }
            _ => return None,
        }
    }
}

/// Go `for k, v = range xs` and `case x = <-ch`: assignments (written
/// with `:=`, they declare).
fn go_assigning(n: Node, k: &str, src: &[u8]) -> bool {
    matches!(k, "range_clause" | "receive_statement")
        && crate::parse::current() == Some(crate::lang::Lang::Go)
        && n.by_field("left").is_some()
        && !text(n, src).contains(":=")
}

pub fn writes_to<'t>(n: Node<'t>, anc: &[Node<'t>]) -> bool {
    is_write_target(n, anc)
}

/// Whether `n` is what an assignment, an update or a `del` writes (through any
/// `[…]` around it).
fn is_write_target<'t>(n: Node<'t>, anc: &[Node<'t>]) -> bool {
    let mut cur = n;
    for i in 0..MAX_CLIMB {
        let Some(p) = up(anc, i) else { return false };
        let pk = p.kind_str();
        // (Go's `range` / receive targets, `=` or `:=`: written, never read)
        let go_target = matches!(pk, "range_clause" | "receive_statement")
            && crate::parse::current() == Some(crate::lang::Lang::Go);
        if ASSIGNMENTS.contains(&pk) || go_target {
            let target =
                p.by_field("left").or_else(|| p.by_field("target")).or_else(|| p.named_child(0));
            return target.is_some_and(|t| t.id() == cur.id());
        }
        if UPDATES.contains(&pk) || pk == "delete_statement" {
            // (C# `x!`, the null-forgiving operator, changes nothing: what is
            // around it decides)
            let forgiving = pk == "postfix_unary_expression"
                && crate::parse::current() == Some(crate::lang::Lang::CSharp)
                && p.child(p.child_count().saturating_sub(1)).is_some_and(|c| c.kind_str() == "!");
            if forgiving {
                cur = p;
                continue;
            }
            return true;
        }
        let rust_destructuring = crate::parse::current() == Some(crate::lang::Lang::Rust)
            && matches!(pk, "struct_expression" | "field_initializer_list" | "field_initializer");
        let through = TARGET_LISTS.contains(&pk)
            || rust_destructuring
            || pk == "directly_assignable_expression"
            // (C# wraps each element of a tuple in `argument`: `(Count, var b) = p`)
            || (pk == "argument"
                && crate::parse::current() == Some(crate::lang::Lang::CSharp)
                && up(anc, i + 1).is_some_and(|g| g.kind_str() == "tuple_expression"))
            || (is_item(pk) && p.named_child(0).is_some_and(|c| c.id() == cur.id()));
        if !through {
            return false;
        }
        cur = p;
    }
    false
}

/// `(object, member name)` of a member access or of a call written with its
/// receiver as a field (Java `a.m()`, Ruby `a.m`).
fn member_parts<'t>(p: Node<'t>, src: &[u8]) -> Option<(Node<'t>, String)> {
    let k = p.kind_str();
    if !(MEMBER_KINDS.contains(&k) || is_call_kind(k)) {
        return None;
    }
    for (obj, member) in MEMBER_FIELDS {
        if let (Some(o), Some(m)) = (p.by_field(obj), p.by_field(member)) {
            return Some((o, text(m, src)));
        }
    }
    if k == "navigation_expression" {
        let ks = kids(p);
        let suffix = ks.iter().find(|c| c.kind_str() == "navigation_suffix")?;
        let name = kids(*suffix).into_iter().last()?;
        return Some((*ks.first()?, text(name, src)));
    }
    if MEMBER_KINDS.contains(&k) {
        let ks = kids(p);
        if ks.len() >= 2 {
            return Some((ks[0], text(*ks.last()?, src)));
        }
    }
    None
}

fn is_object(p: Node, n: Node) -> bool {
    let k = p.kind_str();
    if !(MEMBER_KINDS.contains(&k) || is_call_kind(k)) {
        return false;
    }
    MEMBER_FIELDS.iter().any(|(obj, member)| {
        p.by_field(member).is_some() && p.by_field(obj).is_some_and(|o| o.id() == n.id())
    }) || (MEMBER_KINDS.contains(&k) && first_named(p) == Some(n.id()))
}

/// Whether `n` is what call `p` calls.
fn is_callee(p: Node, n: Node) -> bool {
    is_call_kind(p.kind_str())
        && (p.by_field("function").is_some_and(|f| f.id() == n.id())
            || (p.by_field("function").is_none() && first_named(p) == Some(n.id())))
}

/// Whether a method that changes its receiver is called on `n`, directly or
/// further along the chain (`CACHE.lock().unwrap().insert(k, v)`).
fn calls_mutator<'t>(n: Node<'t>, src: &[u8], anc: &[Node<'t>]) -> bool {
    let mut cur = n;
    let mut i = 0;
    for _ in 0..MAX_CLIMB {
        let Some(p) = up(anc, i) else { return false };
        if !is_object(p, cur) {
            return false;
        }
        let Some((_, name)) = member_parts(p, src) else { return false };
        if is_call_kind(p.kind_str()) {
            // the call node itself carries receiver and method name
            if MUTATORS.contains(&name.as_str()) {
                return true;
            }
            if !PASS_THROUGH.contains(&name.as_str()) {
                return false;
            }
            cur = p;
            i += 1;
            continue;
        }
        let Some(call) = up(anc, i + 1).filter(|pp| is_callee(*pp, p)) else { return false };
        if MUTATORS.contains(&name.as_str()) {
            return true;
        }
        // `request.getHeader(…).replace(…)` changes a string, not `request`
        if !PASS_THROUGH.contains(&name.as_str()) {
            return false;
        }
        cur = call;
        i += 2;
    }
    false
}

/// `n` is (in) a Python parameter's default value: evaluated when the
/// `def` runs, in the scope around it (Language Reference 8.7).
pub(crate) fn python_default(n: Node, anc: &[Node]) -> bool {
    if crate::parse::current() != Some(crate::lang::Lang::Python) {
        return false;
    }
    let mut child = n;
    for i in 0..anc.len() {
        let Some(a) = up(anc, i) else { return false };
        match a.kind_str() {
            "default_parameter" | "typed_default_parameter" => {
                // (a lambda's defaults are read in the function around it,
                // whose scope the use already has)
                return a.by_field("value").is_some_and(|v| v.id() == child.id())
                    && up(anc, i + 1).is_some_and(|l| l.kind_str() == "parameters");
            }
            "function_definition" | "lambda" | "class_definition" | "module" => return false,
            _ => child = a,
        }
    }
    false
}

/// `n` is the default value of a typed parameter (Python
/// `typed_default_parameter`'s `value`): a value read, not a type.
fn is_typed_default(p: Node, n: Node) -> bool {
    p.kind_str() == "typed_default_parameter"
        && p.by_field("value").is_some_and(|v| v.id() == n.id())
}
