//! From the facts of every file to the edges between them: imports, calls,
//! constructions, bases, type references and decorators.
//!
//! A name is looked up the way the language looks it up, in order: the
//! enclosing definitions (and, where methods see their class's members without
//! `this`, the class and its bases), the file's own top level, the names its
//! imports bind, the package or namespace it shares with other files, its
//! wildcard imports. What that finds is `EXTRACTED`. Only when it finds nothing
//! is the name looked up across the project — one candidate, or one left after
//! preferring the files the caller imports, the same directory and the longest
//! common path — and that is `INFERRED`. A name with no candidate, or with
//! several, gets no edge: the build reports how many there were.
//!
//! How a module path names files is the one thing each language does its own
//! way; that lives in `modules.rs`.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use serde_json::{json, Value};

use crate::facts::{Def, DefKind, FileFacts, ImportForm, ReceiverOf, RefFact, RefKind, Runs};
use crate::graph::assemble::Assembled;
use crate::graph::ids::{slug, IdAllocator};
use crate::lang::Lang;
use crate::resources::ResourceKind;

mod decl;
mod http;
mod modules;
pub mod reuse;
pub mod trace;

use trace::{FileKeyed, Named, NamedSet, Trace, Traced};

pub type DefRef = (usize, usize);

/// Language families: files of one family can name each other's definitions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Family {
    Python,
    Ecma,
    Go,
    Jvm,
    CSharp,
    Rust,
    Php,
    Ruby,
    Swift,
    C,
    Lua,
    Elixir,
}

/// Every family, for a question asked of each.
const FAMILIES: [Family; 12] = [
    Family::Python,
    Family::Ecma,
    Family::Go,
    Family::Jvm,
    Family::CSharp,
    Family::Rust,
    Family::Php,
    Family::Ruby,
    Family::Swift,
    Family::C,
    Family::Lua,
    Family::Elixir,
];

impl Family {
    pub fn of(lang: Lang) -> Family {
        match lang {
            Lang::Python => Family::Python,
            Lang::JavaScript | Lang::TypeScript | Lang::Tsx => Family::Ecma,
            Lang::Go => Family::Go,
            Lang::Java | Lang::Kotlin | Lang::Scala => Family::Jvm,
            Lang::CSharp => Family::CSharp,
            Lang::Rust => Family::Rust,
            Lang::Php => Family::Php,
            Lang::Ruby => Family::Ruby,
            Lang::Swift => Family::Swift,
            // (Objective-C is C with classes and messages: its headers are
            // C's, found as C's are)
            Lang::C | Lang::Cpp | Lang::ObjC => Family::C,
            Lang::Lua => Family::Lua,
            Lang::Elixir => Family::Elixir,
        }
    }

    /// The ecosystem an external name belongs to (part of its node id).
    pub fn ecosystem(self) -> &'static str {
        match self {
            Family::Python => "py",
            Family::Ecma => "npm",
            Family::Go => "go",
            Family::Jvm => "jvm",
            Family::CSharp => "dotnet",
            Family::Rust => "crate",
            Family::Php => "php",
            Family::Ruby => "gem",
            Family::Swift => "swift",
            Family::C => "c",
            Family::Lua => "lua",
            Family::Elixir => "hex",
        }
    }

    /// Whether a method sees its class's members by their bare names.
    /// Whether a name can have several definitions told apart by their
    /// parameters.
    fn overloads(self) -> bool {
        matches!(self, Family::Jvm | Family::CSharp | Family::Swift | Family::C)
    }

    fn implicit_this(self) -> bool {
        matches!(self, Family::Jvm | Family::CSharp | Family::C | Family::Swift | Family::Ruby)
    }

    pub fn name(self) -> &'static str {
        match self {
            Family::Python => "python",
            Family::Ecma => "javascript/typescript",
            Family::Go => "go",
            Family::Jvm => "jvm",
            Family::CSharp => "csharp",
            Family::Rust => "rust",
            Family::Php => "php",
            Family::Ruby => "ruby",
            Family::Swift => "swift",
            Family::C => "c/c++",
            Family::Lua => "lua",
            Family::Elixir => "elixir",
        }
    }
}

/// What a name resolves to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Def(DefRef),
    /// A module that is a set of files (a Python or JS module, a Go package,
    /// a header, a Swift module).
    Module(Vec<usize>),
    /// A Python package directory with no `__init__.py`.
    Dir(String),
    /// A JVM package, a C# or PHP namespace (`.`-separated).
    Ns(String),
    /// An external name: the external module's index, then the names reached
    /// through it (`from abc import ABC` is `abc` + `[ABC]`).
    Ext(usize, Vec<String>),
}

/// What an import statement's module names.
#[derive(Clone, Debug)]
pub enum ModRes {
    Target(Target),
    /// The module is external: its label.
    Ext(String),
    /// A relative or project path that names no file, or several.
    Missing,
}

#[derive(Clone, Debug)]
enum Bind {
    T(Target),
    /// A name taken out of a module: looked up when used, so that re-exports
    /// are followed.
    Member(Target, String),
}

/// What the type parameters of a generic type stand for where a path names
/// one of it: `Response<Contact> r` makes `Response`'s `T` `Contact` for
/// `r.body()`. Each argument is a path with the file and scope it is
/// written in.
#[derive(Clone, Debug)]
struct Binds {
    owner: DefRef,
    args: Vec<BoundArg>,
}

/// What a call reference calls, if anything (`Project::call_target`).
type Called = Option<(DefRef, Confidence)>;

/// The walk's per-reference state (`Project::suspend`).
type Suspended = (bool, bool, Option<(usize, u16)>, Option<(usize, usize)>, Option<u8>, bool);

/// A local's written type arguments, their element types, and the
/// definition it is a local of.
type LocalTargs<'a> = (&'a [Vec<String>], &'a [Option<Vec<String>>], usize);

/// What one type parameter stands for: the path written, the element type
/// when that is a collection (`List<Contributor>`), and where it is written.
#[derive(Clone, Debug)]
struct BoundArg {
    path: Vec<String>,
    elem: Option<Vec<String>>,
    file: usize,
    scope: Option<usize>,
}

#[derive(Default)]
struct Scope {
    /// Local name -> what it is bound to, and the import that bound it.
    bindings: HashMap<String, (Bind, usize)>,
    /// Rust: what later imports of the file bind a name `bindings` already
    /// has to (a `use` of an inline module beside the file's own of the name:
    /// `rust_binding` takes the one of the module the use is in).
    again: Vec<(String, Bind, usize)>,
    /// Rust: names a `use` in a block binds there only: the block's range,
    /// the name, what it is bound to, the import.
    scoped: Vec<(usize, usize, String, Bind, usize)>,
    /// Wildcard imports, with the import index.
    stars: Vec<(Target, usize)>,
    /// What each import's module resolved to.
    modules: Vec<ModRes>,
    /// Files the imports name (for preferring candidates).
    imported: HashSet<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Confidence {
    Extracted,
    Inferred,
}

impl Confidence {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Confidence::Extracted => "EXTRACTED",
            Confidence::Inferred => "INFERRED",
        }
    }
    pub(crate) fn score(self) -> f64 {
        match self {
            Confidence::Extracted => 1.0,
            Confidence::Inferred => 0.55,
        }
    }
}

/// Members of the strings, collections and promises every language has: a
/// use of one says nothing of what type a value is.
const CORE_MEMBERS: &[&str] = &[
    "append",
    "extend",
    "items",
    "keys",
    "values",
    "get",
    "set",
    "pop",
    "push",
    "length",
    "map",
    "filter",
    "forEach",
    "reduce",
    "then",
    "catch",
    "finally",
    "toString",
    "split",
    "join",
    "strip",
    "lower",
    "upper",
    "format",
    "update",
    "add",
    "remove",
    "find",
    "indexOf",
    "includes",
    "slice",
    "concat",
    "sort",
    "reverse",
    "size",
    "count",
    "isEmpty",
    "contains",
    "equals",
    "hashCode",
    "iterator",
    "next",
    "to_string",
    "clone",
    "unwrap",
    "len",
    "iter",
    "into",
    "as_ref",
    "copy",
    "clear",
    "insert",
    "delete",
    "has",
    "entries",
    "trim",
    "replace",
    "startsWith",
    "endsWith",
    "substring",
    "charAt",
    "toLowerCase",
    "toUpperCase",
    "encode",
    "decode",
    "first",
    "last",
    "isNotEmpty",
    "also",
    "let",
    "apply",
    "run",
    "hash",
    "compareTo",
    "getClass",
    "wait",
    "notify",
    "ToString",
    "Equals",
    "GetHashCode",
    "GetType",
    "Count",
    "Length",
    "Add",
    "Remove",
    "Contains",
    "Select",
    "Where",
    "Any",
    "All",
    "First",
    "Last",
    "startswith",
    "endswith",
    "isdigit",
    "splitlines",
    "setdefault",
    "index",
    "call",
    "bind",
];

/// Whether a member name is one the language's own values answer to.
fn is_core_member(fam: Family, name: &str) -> bool {
    CORE_MEMBERS.contains(&name)
        || match fam {
            Family::Ruby => RUBY_CORE_METHODS.contains(&name),
            Family::Swift => SWIFT_CORE_METHODS.contains(&name),
            _ => false,
        }
}

/// Methods of Ruby's core objects (String, Array, Hash, Object): a project
/// method of one of these names is not what an untyped receiver is asked.
const RUBY_CORE_METHODS: &[&str] = &[
    "dup",
    "clone",
    "shift",
    "unshift",
    "gsub",
    "gsub!",
    "sub",
    "strip",
    "split",
    "join",
    "select",
    "reject",
    "merge",
    "merge!",
    "fetch",
    "freeze",
    "inspect",
    "pretty_inspect",
    "to_s",
    "to_h",
    "to_a",
    "to_sym",
    "to_i",
    "to_f",
    "to_str",
    "to_proc",
    "to_json",
    "keys",
    "values",
    "first",
    "last",
    "empty?",
    "nil?",
    "include?",
    "key?",
    "has_key?",
    "respond_to?",
    "send",
    "public_send",
    "size",
    "length",
    "count",
    "clear",
    "replace",
    "concat",
    "reverse",
    "sort",
    "sort_by",
    "uniq",
    "compact",
    "flatten",
    "detect",
    "any?",
    "all?",
    "none?",
    "start_with?",
    "end_with?",
    "match",
    "match?",
    "downcase",
    "upcase",
    "capitalize",
    "encode",
    "force_encoding",
    "bytes",
    "chars",
    "lines",
    "then",
    "instance_of?",
    "is_a?",
    "kind_of?",
    "equal?",
    "eql?",
    "hash",
    "format",
    "group_by",
    "partition",
    "each_with_object",
    "each_with_index",
    "inject",
    "reduce",
    "slice",
    "take",
    "drop",
    "index",
    "insert",
    "sample",
    "rotate",
    "transform_values",
    "transform_keys",
    "each_key",
    "each_value",
    "each_pair",
    "each_line",
    "store",
    "dig",
    "values_at",
    "collect",
    "find_all",
    "flat_map",
    "zip",
    "tally",
    "succ",
    "round",
    "floor",
    "ceil",
    "times",
    "upto",
    "unpack",
    "pack",
    "scan",
    "squeeze",
    "center",
    "ljust",
    "rjust",
    "prepend",
    "append",
    "to_set",
    "entries",
    "member?",
    "cycle",
    "lazy",
    "instance_variable_get",
    "instance_variable_set",
    "define_method",
    "method",
    "methods",
    "class",
    "frozen?",
    "tap",
];

/// Instance methods of .NET's own strings, collections and types: on a
/// receiver that is not a project type they are the library's before an
/// extension of the same name (`List<T>.ForEach`, `string.Split`).
const CSHARP_CORE_METHODS: &[&str] = &[
    "Split",
    "ForEach",
    "GetProperties",
    "Contains",
    "Find",
    "FindAll",
    "Add",
    "AddRange",
    "Remove",
    "Clear",
    "IndexOf",
    "Insert",
    "CopyTo",
    "ToString",
    "Equals",
    "GetHashCode",
    "GetType",
    "Trim",
    "Replace",
    "Substring",
    "StartsWith",
    "EndsWith",
    "ToLower",
    "ToUpper",
    "CompareTo",
    "Join",
    "Format",
    "GetEnumerator",
    "Dispose",
    "Close",
    "Read",
    "Write",
    "GetBytes",
    "GetString",
];

/// Methods of Rust's standard types (`Mutex::lock`, `Clone::clone`,
/// `io::Error::kind`): what the diagnostics count as a library's name.
const RUST_CORE_METHODS: &[&str] = &[
    "lock",
    "clone",
    "kind",
    "iter",
    "iter_mut",
    "into_iter",
    "get",
    "get_mut",
    "insert",
    "remove",
    "push",
    "pop",
    "len",
    "is_empty",
    "resize",
    "clear",
    "extend",
    "parse",
    "unwrap",
    "expect",
    "map",
    "and_then",
    "as_ref",
    "as_mut",
    "to_string",
    "to_owned",
    "into_owned",
    "read",
    "write",
    "flush",
    "take",
    "replace",
    "contains",
    "split",
    "trim",
    "next",
    // `str` / `String`, `Path`, `Peekable`, `fs::FileType` (rust-analyzer on
    // ripgrep: a guess by these names went to a project method of the name
    // where the receiver was the standard library's)
    "as_str",
    "as_bytes",
    "parent",
    "is_file",
    "is_dir",
    "is_symlink",
    "file_name",
    "peek",
];

/// Rust's primitive types: a path that starts at one is the language's.
const RUST_PRIMITIVES: &[&str] = &[
    "bool", "char", "str", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64",
    "i128", "isize", "f32", "f64",
];

/// The types Rust's prelude names in every module (`String`, `Vec`): a type
/// written with one of these, where the project defines none of the name,
/// is the standard library's.
const RUST_PRELUDE_TYPES: &[&str] = &["String", "Vec", "Option", "Result", "Box"];

/// The traits Rust's prelude names in every module: their methods need no
/// `use` (`Error::from(e)`, `x.clone()`), where the project defines no trait
/// of the name.
const RUST_PRELUDE_TRAITS: &[&str] = &[
    "AsMut",
    "AsRef",
    "Clone",
    "Default",
    "DoubleEndedIterator",
    "Drop",
    "Eq",
    "ExactSizeIterator",
    "Extend",
    "From",
    "FromIterator",
    "Into",
    "IntoIterator",
    "Iterator",
    "Ord",
    "PartialEq",
    "PartialOrd",
    "ToOwned",
    "ToString",
    "TryFrom",
    "TryInto",
];

/// Methods of C++'s standard library (`std::string::c_str`).
const CPP_CORE_METHODS: &[&str] = &[
    "c_str",
    "size",
    "length",
    "empty",
    "begin",
    "end",
    "find",
    "substr",
    "push_back",
    "emplace_back",
    "reserve",
    "data",
    "at",
    "front",
    "back",
    "erase",
    "insert",
    "clear",
    "reset",
    "get",
    "lock",
    "unlock",
    "load",
    "store",
    "count",
    "str",
];

/// Names JavaScript's own arrays, strings, promises and maps answer to, and
/// Node's and the DOM's event emitters and streams: on a receiver the walk
/// cannot type they say nothing about a project method of the same name
/// (`socket.once('close', …)` beside a project `once`).
const ECMA_CORE_METHODS: &[&str] = &[
    "concat",
    "indexOf",
    "lastIndexOf",
    "includes",
    "slice",
    "splice",
    "forEach",
    "filter",
    "map",
    "reduce",
    "reduceRight",
    "some",
    "every",
    "find",
    "findIndex",
    "findLast",
    "findLastIndex",
    "flat",
    "flatMap",
    "join",
    "reverse",
    "sort",
    "shift",
    "unshift",
    "push",
    "pop",
    "fill",
    "keys",
    "values",
    "entries",
    "copyWithin",
    "toSorted",
    "toReversed",
    "toSpliced",
    "charAt",
    "charCodeAt",
    "codePointAt",
    "endsWith",
    "startsWith",
    "localeCompare",
    "match",
    "matchAll",
    "normalize",
    "padEnd",
    "padStart",
    "repeat",
    "replace",
    "replaceAll",
    "search",
    "split",
    "substring",
    "substr",
    "toLowerCase",
    "toUpperCase",
    "trim",
    "trimStart",
    "trimEnd",
    "toString",
    "valueOf",
    "toJSON",
    "toLocaleString",
    "toFixed",
    "hasOwnProperty",
    "isPrototypeOf",
    "apply",
    "call",
    "bind",
    "then",
    "catch",
    "finally",
    "get",
    "set",
    "has",
    "delete",
    "clear",
    "add",
    "next",
    "exec",
    "test",
    "on",
    "once",
    "off",
    "emit",
    "addListener",
    "removeListener",
    "removeAllListeners",
    "listeners",
    "listenerCount",
    "prependListener",
    "prependOnceListener",
    "setMaxListeners",
    "eventNames",
    "pipe",
    "unpipe",
    "write",
    "end",
    "read",
    "destroy",
    "pause",
    "resume",
    "cork",
    "uncork",
    "setEncoding",
    "abort",
    "addEventListener",
    "removeEventListener",
    "dispatchEvent",
    "appendChild",
    "removeChild",
    "querySelector",
    "querySelectorAll",
    "getElementById",
    "getElementsByClassName",
    "getElementsByTagName",
    "setAttribute",
    "getAttribute",
    "removeAttribute",
    "preventDefault",
    "stopPropagation",
    "getContext",
    "getComputedStyle",
    "getBoundingClientRect",
    "focus",
    "blur",
    "click",
    "json",
    "text",
    "arrayBuffer",
    "blob",
    "getTime",
    "toISOString",
];

/// The same for Swift's collections and strings.
const SWIFT_CORE_METHODS: &[&str] = &[
    "sorted",
    "filter",
    "reduce",
    "forEach",
    "contains",
    "append",
    "joined",
    "split",
    "compactMap",
    "flatMap",
    "prefix",
    "suffix",
    "dropFirst",
    "dropLast",
    "reversed",
    "enumerated",
    "firstIndex",
    "lastIndex",
    "lowercased",
    "uppercased",
    "hasPrefix",
    "hasSuffix",
    "replacingOccurrences",
    "trimmingCharacters",
    "components",
    "encode",
    "decode",
    "removeAll",
    "removeFirst",
    "removeLast",
    "allSatisfy",
    "shuffled",
    "randomElement",
    "merging",
    "mapValues",
    "compactMapValues",
    "withUnsafeBytes",
    "resume",
    "cancel",
    "wait",
    "signal",
    "lock",
    "unlock",
    "async",
    "sync",
    "store",
    "value",
    "elementsEqual",
    "starts",
    "index",
    "distance",
    "formIndex",
    "popLast",
    "popFirst",
    "union",
    "intersection",
    "subtracting",
    "isSubset",
    "isSuperset",
    "addingPercentEncoding",
    "data",
    "write",
];

/// Whether a path segment is something of collections: an element, a method
/// that keeps the collection or one that gives an element.
/// What a collection says of itself: its size, whether it is empty. After a
/// name or call declared as a collection (`fn matches(&self) -> &[Match]`),
/// `matches().is_empty()` asks the collection, never an element's method of
/// the name (rust-analyzer on ripgrep: `[T]::is_empty`, not `Match::is_empty`).
const SIZE_METHODS: &[&str] = &["len", "is_empty", "isEmpty", "size", "length", "Count", "Length"];

fn is_collection_step(seg: &str) -> bool {
    seg == "partition"
        || SIZE_METHODS.contains(&seg)
        || NESTING_METHODS.contains(&seg)
        || GROUPING_METHODS.contains(&seg)
        || ASSOCIATING_METHODS.contains(&seg)
        || FLATTENING_METHODS.contains(&seg)
        || REDUCING_METHODS.contains(&seg)
        || is_element_marker(seg)
        || KEEPING_METHODS.contains(&seg)
        || ELEMENT_ACCESSORS.contains(&seg)
        || KEY_LOOKUPS.contains(&seg)
        || PAIRING_METHODS.contains(&seg)
        || MAP_VIEWS.contains(&seg)
}

/// Puts back the file a walk was asked from when the walk ends.
struct Asking<'a>(&'a RefCell<Option<usize>>, Option<usize>);

impl Drop for Asking<'_> {
    fn drop(&mut self) {
        *self.0.borrow_mut() = self.1;
    }
}

/// What a JavaScript function has of its own: a method read with one of
/// these after it is the function, not a getter's value.
const FUNCTION_MEMBERS: &[&str] = &["bind", "call", "apply", "name", "length", "prototype"];

/// `[]`, `[*]`, `[v]`: one of what precedes (see `refs::ELEMENT`).
fn is_element_marker(seg: &str) -> bool {
    seg == crate::refs::ELEMENT
        || seg == crate::refs::ITERATED
        || seg == crate::refs::VALUE
        || seg == crate::refs::KEY
}

/// Methods of a map that take a key and give its value.
const KEY_LOOKUPS: &[&str] = &[
    "get",
    "getValue",
    "getOrDefault",
    "getOrPut",
    "getOrElse",
    "getOrNull",
    "computeIfAbsent",
    "remove",
    "GetValueOrDefault",
    "fetch",
    "get_mut",
];

/// Methods that give each element with its index (a pair).
const PAIRING_METHODS: &[&str] =
    &["enumerate", "withIndex", "enumerated", "each_with_index", "with_index", "Index"];

/// Methods that give lists of consecutive elements.
const NESTING_METHODS: &[&str] = &[
    "chunked",
    "windowed",
    "chunks",
    "windows",
    "chunks_exact",
    "each_slice",
    "each_cons",
    "Chunk",
];

/// Methods that group the elements under a key: a map of lists of them.
const GROUPING_METHODS: &[&str] = &["groupBy", "GroupBy", "group_by", "ToLookup"];

/// Methods that key each element: a map whose values are the elements.
const ASSOCIATING_METHODS: &[&str] =
    &["associateBy", "ToDictionary", "keyBy", "index_by", "indexBy", "uniqueIndex"];

/// Methods that give the elements of a collection of collections.
const FLATTENING_METHODS: &[&str] = &["flatten", "Flatten", "flat", "SelectMany"];

/// Methods that fold the elements into one of them.
const REDUCING_METHODS: &[&str] =
    &["reduce", "reduceOrNull", "Aggregate", "inject", "maxWith", "minWith", "maxWithOrNull"];

/// A map's views: its values (a collection of them), its entries (a map
/// still), its keys (nothing known).
const MAP_VIEWS: &[&str] =
    &["values", "Values", "entries", "entrySet", "items", "keys", "Keys", "keySet", "keys_mut"];

/// Methods of a collection that give a collection of the same elements.
const KEEPING_METHODS: &[&str] = &[
    "filter",
    "filterNot",
    "filterNotNull",
    "sorted",
    "sortedBy",
    "sortedByDescending",
    "sortedWith",
    "sortedDescending",
    "reversed",
    "distinct",
    "distinctBy",
    "take",
    "takeWhile",
    "takeLast",
    "drop",
    "dropWhile",
    "dropLast",
    "toList",
    "toMutableList",
    "toSet",
    "toMutableSet",
    "toTypedArray",
    "asSequence",
    "asIterable",
    "asReversed",
    "onEach",
    "shuffled",
    "subList",
    "slice",
    "stream",
    "parallelStream",
    "collect",
    "toArray",
    "iterator",
    "iter",
    "into_iter",
    "iter_mut",
    "rev",
    "skip",
    "step_by",
    "peekable",
    "cloned",
    "copied",
    "to_vec",
    "Where",
    "OrderBy",
    "OrderByDescending",
    "ThenBy",
    "Take",
    "Skip",
    "Distinct",
    "Reverse",
    "ToList",
    "ToArray",
    "AsEnumerable",
    "AsQueryable",
    "select",
    "reject",
    "sort",
    "sort_by",
    "uniq",
    "compact",
    "reverse",
    "take_while",
    "drop_while",
    "to_a",
    "each",
    "toSorted",
    "toReversed",
    "prefix",
    "suffix",
    "dropFirst",
    "limit",
    "peek",
    "lazy",
    "unmodifiable",
    "asList",
    "toCollection",
    "filterIsInstance",
    "sort_by_key",
    "dedup",
    "freeze",
    "dup",
    "clone",
    "copy",
];

/// Methods of an optional that give what it holds.
/// C#'s predefined types, as a parameter writes them: a value of one converts
/// to no class of the project that declares no conversion from it.
const CSHARP_PREDEFINED: &[&str] = &[
    "object", "string", "bool", "char", "byte", "sbyte", "short", "ushort", "int", "uint", "long",
    "ulong", "float", "double", "decimal",
];
const UNWRAPPERS: &[&str] = &[
    "get",
    "unwrap",
    "expect",
    "unwrap_or_default",
    "orElseThrow",
    "orElse",
    "orElseGet",
    "getOrThrow",
    "as_ref",
    "as_mut",
    "cloned",
    "clone",
    "await",
    "Value",
    "Result",
    "lock",
    "try_lock",
    "borrow",
    "borrow_mut",
    "read",
    "write",
    "upgrade",
    "unwrap_or",
    "unwrap_or_else",
    "join",
    "block",
    "getOrNull",
    "value",
    "GetAwaiter",
    "GetResult",
];

/// Methods of a wrapper that give a wrapper of the same value
/// (`res.map_err(…)?`, `opt.filter { … }`, `task.ConfigureAwait(false)`).
const SEALED_KEEPING: &[&str] = &[
    "map_err",
    "ok_or",
    "ok_or_else",
    "ok",
    "or",
    "or_else",
    "filter",
    "as_deref",
    "as_deref_mut",
    "context",
    "with_context",
    "inspect",
    "take",
    "ConfigureAwait",
];

/// Methods of a collection that give one of its elements.
const ELEMENT_ACCESSORS: &[&str] = &[
    "first",
    "last",
    "get",
    "single",
    "next",
    "pop",
    "peek",
    "poll",
    "firstOrNull",
    "lastOrNull",
    "singleOrNull",
    "elementAt",
    "random",
    "getOrNull",
    "removeFirst",
    "removeLast",
    "First",
    "Last",
    "Single",
    "FirstOrDefault",
    "LastOrDefault",
    "SingleOrDefault",
    "ElementAt",
    "shift",
    "sample",
    "front",
    "back",
    "at",
    "removeAt",
    "min",
    "max",
    "find",
    "find_by",
    "detect",
    "Find",
    "findLast",
    "minBy",
    "maxBy",
    "minByOrNull",
    "maxByOrNull",
    "min_by",
    "max_by",
    "min_by_key",
    "max_by_key",
    "nth",
    "findFirst",
    "findAny",
    "MinBy",
    "MaxBy",
];

/// Words in the name of a generic function that returns something built
/// around the type it is given, not a value of it.
const WRAPPERS_OF_WHAT_THEY_ARE_GIVEN: &[&str] = &[
    "list",
    "set",
    "map",
    "array",
    "seq",
    "flow",
    "collection",
    "optional",
    "option",
    "task",
    "future",
    "channel",
    "lazy",
    "provider",
    "empty",
    "result",
    "async",
    "enumerable",
    "vec",
    "iterator",
    "stream",
    "observable",
    "deferred",
    "state",
    "single",
    "some",
    "many",
    "all",
];

/// What a built-in type name takes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Prim {
    Str,
    Num,
    Bool,
    /// A class handed over as a value: `Class<T>`, `KClass<T>`, `Type`.
    Class,
    /// Something to call: a function type, `Runnable`, `Action`, `Func`.
    Func,
    /// Anything: `Any`, `Object`, a type parameter.
    Any,
}

/// The kind of value a parameter type named `name` takes, when the name is
/// one every language's library has; `None` for a name the project may define.
/// How well a Kotlin literal fits a library type the parameter is written
/// with: `None` when the type is no library type this knows, `Some(None)`
/// when the literal cannot be one (no implicit conversion), else its rank:
/// an integer literal is an `Int`, then `Short`, `Byte`, `Long`, signed
/// before unsigned; `1.5` a `Double`; `"x"` a `String`.
fn kotlin_literal_rank(arg: &crate::facts::Arg, ty: &str) -> Option<Option<i32>> {
    use crate::facts::Arg;
    const KNOWN: &[&str] = &[
        "Int",
        "Long",
        "Short",
        "Byte",
        "UInt",
        "ULong",
        "UShort",
        "UByte",
        "Double",
        "Float",
        "String",
        "Char",
        "Boolean",
        "CharSequence",
        "Number",
        "Any",
        "Comparable",
    ];
    if !KNOWN.contains(&ty) {
        return None;
    }
    let ranks: &[(&str, i32)] = match arg {
        Arg::Int => &[
            ("Int", 8),
            ("Short", 7),
            ("Byte", 6),
            ("Long", 5),
            ("UInt", 4),
            ("ULong", 3),
            ("UShort", 2),
            ("UByte", 2),
            ("Number", 0),
            ("Comparable", 0),
            ("Any", 0),
        ],
        Arg::Num => &[("Double", 2), ("Float", 1), ("Number", 0), ("Comparable", 0), ("Any", 0)],
        Arg::Str => &[("String", 2), ("CharSequence", 1), ("Comparable", 0), ("Any", 0)],
        Arg::Bool => &[("Boolean", 2), ("Comparable", 0), ("Any", 0)],
        Arg::Char => &[("Char", 2), ("Comparable", 0), ("Any", 0)],
        _ => return None,
    };
    Some(ranks.iter().find(|(n, _)| *n == ty).map(|(_, r)| *r))
}

fn primitive(name: &str) -> Option<Prim> {
    Some(match name {
        "String" | "CharSequence" | "str" | "string" | "Substring" | "NSString"
        | "StringBuilder" | "Char" | "char" | "Character" => Prim::Str,
        "Int" | "Long" | "Short" | "Byte" | "Double" | "Float" | "int" | "long" | "short"
        | "byte" | "double" | "float" | "Integer" | "Number" | "UInt" | "ULong" | "Int32"
        | "Int64" | "UInt32" | "UInt64" | "decimal" | "uint" | "ulong" | "number" | "usize"
        | "isize" | "i32" | "i64" | "u32" | "u64" | "u8" | "f32" | "f64" | "CGFloat"
        | "TimeInterval" | "BigDecimal" | "BigInteger" | "size_t" => Prim::Num,
        "Boolean" | "boolean" | "bool" | "Bool" => Prim::Bool,
        "Class" | "KClass" | "Type" | "KType" => Prim::Class,
        "Function" | "Runnable" | "Callable" | "Supplier" | "Consumer" | "Predicate" | "Action"
        | "Func" | "BiFunction" | "BiConsumer" | "Closure" | "Function0" | "Function1"
        | "Function2" => Prim::Func,
        "Any" | "Object" | "object" | "dynamic" | "any" | "unknown" | "AnyObject" | "id"
        | "Comparable" | "Serializable" | "var" | "auto" => Prim::Any,
        // a type parameter by convention: `T`, `R`, `E`, `TResult`
        n if n.len() == 1 && n.chars().all(|c| c.is_ascii_uppercase()) => Prim::Any,
        _ => return None,
    })
}

/// A Java primitive type's place among the numeric ones (`boolean` is none
/// of them), for the widening of JLS 5.1.2.
const JAVA_NUMERIC: [&str; 7] = ["byte", "short", "char", "int", "long", "float", "double"];

/// A Java primitive type's name, as written.
fn java_primitive(name: &str) -> Option<&str> {
    (name == "boolean" || JAVA_NUMERIC.contains(&name)).then_some(name)
}

/// The primitive a Java boxed type holds (`Integer` is `int`).
fn java_unboxed(name: &str) -> Option<&'static str> {
    Some(match name {
        "Integer" => "int",
        "Long" => "long",
        "Short" => "short",
        "Byte" => "byte",
        "Double" => "double",
        "Float" => "float",
        "Character" => "char",
        "Boolean" => "boolean",
        _ => return None,
    })
}

/// Whether a primitive widens to another (JLS 5.1.2): up the numeric order,
/// never to `char`, and `boolean` to nothing.
fn java_widens(from: &str, to: &str) -> Option<usize> {
    let a = JAVA_NUMERIC.iter().position(|x| *x == from)?;
    let b = JAVA_NUMERIC.iter().position(|x| *x == to)?;
    (b > a && to != "char").then(|| b - a)
}

/// What a JDK method of one result type gives, whatever it is called on
/// (`Optional.isPresent`, `Number.longValue`, `String.length`): read only for
/// a receiver the project does not type.
fn java_library_result(method: &str) -> Option<&'static str> {
    Some(match method {
        "isPresent" | "isEmpty" | "hasNext" | "booleanValue" | "isNaN" | "isInfinite" => "boolean",
        "intValue" | "length" | "size" | "ordinal" | "getTotalSeconds" => "int",
        "longValue" | "toEpochMilli" | "getTime" => "long",
        "doubleValue" => "double",
        "floatValue" => "float",
        "getCurrencyCode" | "toExternalForm" | "getHostAddress" | "getSimpleName"
        | "toPlainString" | "toLowerCase" | "toUpperCase" | "getName" | "getCanonicalName"
        | "getTypeName" => "String",
        "getClass" => "Class",
        _ => return None,
    })
}

/// The supertypes of a JDK type, the nearest first, all of them (but
/// `Object`): a type this does not list is no supertype of it.
fn java_jdk_supertypes(t: &str) -> Option<&'static [&'static str]> {
    Some(match t {
        "Class" => &["Type", "GenericDeclaration", "AnnotatedElement", "Serializable"],
        "ParameterizedType" | "WildcardType" | "TypeVariable" | "GenericArrayType" => &["Type"],
        "String" => &["CharSequence", "Comparable", "Serializable"],
        "StringBuilder" | "StringBuffer" => &["CharSequence", "Appendable", "Serializable"],
        "StringReader" | "InputStreamReader" | "BufferedReader" | "CharArrayReader" => {
            &["Reader", "Readable", "Closeable", "AutoCloseable"]
        }
        "Reader" => &["Readable", "Closeable", "AutoCloseable"],
        "StringWriter" | "PrintWriter" | "BufferedWriter" | "OutputStreamWriter"
        | "CharArrayWriter" => &["Writer", "Appendable", "Closeable", "Flushable", "AutoCloseable"],
        "Writer" => &["Appendable", "Closeable", "Flushable", "AutoCloseable"],
        "PrintStream" => {
            &["FilterOutputStream", "OutputStream", "Appendable", "Closeable", "Flushable"]
        }
        _ => return None,
    })
}

/// Whether a JDK type is one whose supertypes `java_jdk_supertypes` lists, or
/// one of the supertypes it lists: what it says of another type is known.
fn is_known_jdk(t: &str) -> bool {
    java_jdk_supertypes(t).is_some()
        || matches!(
            t,
            "Type"
                | "CharSequence"
                | "Appendable"
                | "Readable"
                | "Closeable"
                | "Flushable"
                | "AutoCloseable"
                | "Number"
                | "Integer"
                | "Long"
                | "Double"
                | "Float"
                | "Short"
                | "Byte"
                | "Boolean"
                | "Character"
                | "int"
                | "long"
                | "double"
                | "float"
                | "short"
                | "byte"
                | "boolean"
                | "char"
        )
}

/// A written name that looks like a type parameter (`T`, `E2`): no JDK type.
fn type_param_named(n: &str) -> bool {
    let mut cs = n.chars();
    cs.next().is_some_and(char::is_uppercase) && cs.all(|c| c.is_ascii_digit())
}

/// A JDK functional interface's one method: how many parameters it takes
/// and whether it gives a value.
fn java_jdk_functional(name: &str) -> Option<(u8, bool)> {
    Some(match name {
        "Runnable" => (0, false),
        "Callable" | "Supplier" | "BooleanSupplier" | "IntSupplier" | "LongSupplier"
        | "DoubleSupplier" => (0, true),
        "Consumer" | "IntConsumer" | "LongConsumer" | "DoubleConsumer" => (1, false),
        "Function" | "UnaryOperator" | "Predicate" | "IntFunction" | "ToIntFunction"
        | "ToLongFunction" | "ToDoubleFunction" | "IntPredicate" | "Comparable" => (1, true),
        "BiConsumer" => (2, false),
        "BiFunction" | "BinaryOperator" | "BiPredicate" | "Comparator" => (2, true),
        _ => return None,
    })
}

/// Java: what an argument of some JDK type the source does not name is
/// written as: no type of the project (`java_library_arg`).
const JDK_VALUE: &str = "<jdk>";

/// JDK static methods that give one of their arguments back: their result
/// can be a type of the project.
const JAVA_IDENTITY_STATICS: &[&str] = &[
    "requireNonNull",
    "requireNonNullElse",
    "requireNonNullElseGet",
    "max",
    "min",
    "firstNonNull",
    "getOnlyElement",
    "getFirst",
    "getLast",
    "cast",
    "identity",
];

/// Java: which type argument a JDK generic's member gives (`Map<K, V>.get` the
/// second, `Iterator<E>.next` the first), `None` for a member this does not
/// know.
fn java_generic_member(receiver: &str, member: &str) -> Option<usize> {
    let receiver = receiver.rsplit('.').next().unwrap_or(receiver);
    Some(match (receiver, member) {
        (
            "Map" | "HashMap" | "LinkedHashMap" | "TreeMap" | "SortedMap" | "NavigableMap"
            | "ConcurrentMap" | "ConcurrentHashMap",
            "get" | "remove" | "getOrDefault" | "put" | "putIfAbsent",
        ) => 1,
        ("Entry", "getKey") => 0,
        ("Entry", "getValue" | "setValue") => 1,
        (
            "List" | "ArrayList" | "LinkedList" | "Deque" | "ArrayDeque" | "Queue" | "Stack"
            | "Vector",
            "get" | "getFirst" | "getLast" | "removeFirst" | "removeLast" | "poll" | "peek" | "pop"
            | "element" | "remove" | "pollFirst" | "pollLast" | "peekFirst" | "peekLast",
        ) => 0,
        ("Iterator" | "ListIterator" | "Enumeration", "next" | "previous" | "nextElement") => 0,
        ("Optional", "get" | "orElse" | "orElseThrow" | "orElseGet") => 0,
        (
            "Supplier" | "Callable" | "AtomicReference" | "ThreadLocal" | "Future",
            "get" | "call",
        ) => 0,
        _ => return None,
    })
}

/// Java: what a JDK class's constant or static method is (`Double.NaN` a
/// `double`, `Long.parseLong(s)` a `long`, `String.valueOf(x)` a `String`).
fn java_library_static(class: &str, member: &str) -> Option<&'static str> {
    let constant = matches!(
        member,
        "NaN" | "POSITIVE_INFINITY" | "NEGATIVE_INFINITY" | "MAX_VALUE" | "MIN_VALUE"
    );
    Some(match (class, member) {
        ("Double", _) if constant => "double",
        ("Float", _) if constant => "float",
        ("Long", _) if constant => "long",
        ("Integer", _) if constant => "int",
        ("Short", _) if constant => "short",
        ("Byte", _) if constant => "byte",
        ("Double", "parseDouble") => "double",
        ("Float", "parseFloat") => "float",
        ("Long", "parseLong") => "long",
        ("Integer", "parseInt") => "int",
        ("Boolean", "parseBoolean") => "boolean",
        ("Double", "valueOf") => "Double",
        ("Float", "valueOf") => "Float",
        ("Long", "valueOf") => "Long",
        ("Integer", "valueOf") => "Integer",
        ("Boolean", "valueOf") => "Boolean",
        ("Boolean", "TRUE" | "FALSE") => "Boolean",
        ("String", "valueOf" | "format" | "join") => "String",
        ("Integer" | "Long" | "Double" | "Boolean", "toString") => "String",
        _ => return None,
    })
}

/// Java: what a JDK method gives on a receiver written as a JDK type
/// (`OptionalLong.orElse` a `long`, `AtomicBoolean.get` a `boolean`).
fn java_library_member(receiver: &str, member: &str) -> Option<&'static str> {
    let receiver = receiver.split('<').next().unwrap_or(receiver).trim();
    Some(match (receiver, member) {
        ("OptionalLong", "orElse" | "getAsLong") => "long",
        ("OptionalInt", "orElse" | "getAsInt") => "int",
        ("OptionalDouble", "orElse" | "getAsDouble") => "double",
        ("AtomicLong", "get" | "getAndIncrement" | "incrementAndGet" | "getAndAdd") => "long",
        ("AtomicInteger", "get" | "getAndIncrement" | "incrementAndGet" | "getAndAdd") => "int",
        ("AtomicBoolean", "get") => "boolean",
        ("AtomicLongArray", "get") => "long",
        ("AtomicIntegerArray", "get") => "int",
        ("ZoneId" | "ZoneOffset", "getId") => "String",
        ("Duration", "toSeconds" | "toMillis" | "getSeconds" | "toNanos") => "long",
        ("Class", "getName" | "getSimpleName" | "getCanonicalName") => "String",
        (
            "String",
            "replace" | "replaceAll" | "replaceFirst" | "trim" | "strip" | "substring" | "concat"
            | "repeat" | "formatted" | "intern" | "stripLeading" | "stripTrailing",
        ) => "String",
        _ => return None,
    })
}

/// JDK classes that extend `Number` and hold no primitive (no unboxing).
const JAVA_NUMBER_CLASSES: [&str; 6] =
    ["BigDecimal", "BigInteger", "AtomicInteger", "AtomicLong", "LongAdder", "DoubleAdder"];

/// A value of the Java type `from` (primitive or boxed) passed for a
/// parameter written `to`: `Some(None)` when it cannot be, `Some(Some(score))`
/// when it can (phase 1 above phase 2, the nearest widening first), `None`
/// when neither is a primitive or a boxed type this reads.
fn java_primitive_fit(from: &str, to: &str) -> Option<Option<i32>> {
    const PHASE1: i32 = 20;
    let boxed_numeric = |n: &str| java_unboxed(n).is_some_and(|p| p != "boolean" && p != "char");
    let supertype_of_boxed = |n: &str| matches!(n, "Object" | "Serializable" | "Comparable");
    if let Some(p) = java_primitive(from) {
        if from == to {
            return Some(Some(PHASE1));
        }
        if java_primitive(to).is_some() {
            return Some(java_widens(p, to).map(|d| PHASE1 - d as i32));
        }
        // boxing (phase 2): to its own box, or a supertype of the box
        if java_unboxed(to) == Some(p) {
            return Some(Some(3));
        }
        if java_unboxed(to).is_some() || (to == "Number" && !matches!(p, "boolean" | "char")) {
            return Some(if to == "Number" { Some(2) } else { None });
        }
        if supertype_of_boxed(to) {
            return Some(Some(1));
        }
        return None;
    }
    if JAVA_NUMBER_CLASSES.contains(&from) {
        return Some(match to {
            _ if to == from => Some(PHASE1),
            "Number" => Some(PHASE1 - 1),
            _ if supertype_of_boxed(to) => Some(PHASE1 - 2),
            _ if java_primitive(to).is_some() || java_unboxed(to).is_some() || to == "String" => {
                None
            }
            _ => return None,
        });
    }
    let held = java_unboxed(from)?;
    if from == to {
        return Some(Some(PHASE1));
    }
    // subtyping (phase 1): a boxed number is a Number
    if to == "Number" && boxed_numeric(from) {
        return Some(Some(PHASE1 - 1));
    }
    if java_unboxed(to).is_some() {
        return Some(None);
    }
    // unboxing (phase 2), and widening after it
    if java_primitive(to).is_some() {
        // (`g(long)` is more specific than `g(double)`: the nearest
        // widening of the unboxed value first)
        return Some(if held == to {
            Some(9)
        } else {
            java_widens(held, to).map(|d| 9 - d.min(6) as i32)
        });
    }
    if supertype_of_boxed(to) {
        return Some(Some(PHASE1 - 2));
    }
    None
}

/// `(definition, name)` -> the member names used on that name there.
type UsedOn = HashMap<(usize, String), Vec<(String, bool)>>;

/// A type worked out for something, and how surely.
type Typed = Option<(DefRef, Confidence)>;

struct ExtNode {
    label: String,
    eco: &'static str,
}

/// Counts per family for the build report.
#[derive(Default, Clone, serde::Serialize)]
pub struct ResolveStats {
    pub edges: BTreeMap<String, usize>,
    pub inferred: usize,
    pub unresolved: usize,
    pub unresolved_imports: usize,
}

const COMMON_METHODS: &[&str] = &[
    "new",
    "get",
    "set",
    "run",
    "init",
    "close",
    "open",
    "read",
    "write",
    "add",
    "remove",
    "delete",
    "update",
    "find",
    "call",
    "apply",
    "map",
    "filter",
    "push",
    "pop",
    "len",
    "size",
    "length",
    "start",
    "stop",
    "send",
    "handle",
    "process",
    "execute",
    "build",
    "create",
    "parse",
    "load",
    "save",
    "reset",
    "clear",
    "contains",
    "equals",
    "hash",
    "to_s",
    "toString",
    "String",
    "value",
    "values",
    "keys",
    "items",
    "next",
    "append",
    "insert",
    "list",
    "join",
    "split",
    "format",
    "copy",
    "clone",
    "flush",
    "wait",
    "then",
    "on",
    "emit",
    "log",
    "debug",
    "info",
    "warn",
    "error",
    "fetch",
    "put",
    "post",
    "patch",
    "head",
    "options",
    "use",
    "render",
    "toJSON",
    "json",
    "text",
    "data",
    "name",
    "id",
    "type",
    "is_empty",
    "isEmpty",
    "iter",
    "into",
    "from",
    "as_ref",
    "unwrap",
    "expect",
    "describe",
    "validate",
    "configure",
    "setup",
    "teardown",
    "main",
    "test",
    "check",
    "dispose",
    "compare",
    "compareTo",
    "hashCode",
    "Equals",
    "GetHashCode",
    "ToString",
    "Dispose",
    "Add",
    "Remove",
    "Get",
    "Set",
    "Contains",
    "Clear",
    "__init__",
    "__call__",
    "__str__",
    "__repr__",
    "__eq__",
    "__hash__",
    "__enter__",
    "__exit__",
    "invoke",
    "resolve",
    "reject",
    "catch",
    "finally",
    "match",
    "replace",
    "trim",
    "lower",
    "upper",
    "encode",
    "decode",
    "count",
    "sum",
    "max",
    "min",
    "sort",
    "reverse",
    "first",
    "last",
    "each",
];

/// A cache of one file's resolution, emptied at each file (`forget`): each
/// value with where it was worked out (`Trace::valid`).
type Memo<K, V> = RefCell<HashMap<K, (V, u32)>>;
/// A cache kept across files: each value with what working it out read.
type KeptMemo<K, V> = RefCell<HashMap<K, (V, Rc<trace::Frame>)>>;
/// Per file: the lexical children of each definition by bare name.
type Children = Vec<HashMap<usize, HashMap<String, Vec<usize>>>>;

/// What of a file's facts a read of its declarations sees
/// (`trace::part::DECL`): no function body's content. Every field it hands
/// out is in `decl.rs`'s print.
#[derive(Clone, Copy)]
pub struct DeclView<'a>(&'a FileFacts);

impl<'a> DeclView<'a> {
    pub fn defs(&self) -> &'a [Def] {
        &self.0.defs
    }
    pub fn path(&self) -> &'a String {
        &self.0.path
    }
    pub fn lang(&self) -> Option<Lang> {
        self.0.lang
    }
    pub fn package(&self) -> &'a Option<String> {
        &self.0.package
    }
    pub fn imports(&self) -> &'a [crate::facts::ImportFact] {
        &self.0.imports
    }
    pub fn exports(&self) -> &'a [(String, String)] {
        &self.0.exports
    }
    pub fn ns_aliases(&self) -> &'a [(String, Vec<String>)] {
        &self.0.ns_aliases
    }
    pub fn shared_examples(&self) -> &'a [(String, u32, u32)] {
        &self.0.shared_examples
    }
    pub fn inline_namespaces(&self) -> &'a [usize] {
        &self.0.inline_namespaces
    }
    pub fn orm_tables(&self) -> &'a [(String, String)] {
        &self.0.orm_tables
    }
    /// The references of its declarations, in order (`decl::is_decl_ref`).
    pub fn decl_refs(&self) -> impl Iterator<Item = &'a RefFact> {
        self.0.refs.iter().filter(|r| decl::is_decl_ref(r))
    }
}

impl<'a> Traced<&'a [FileFacts]> {
    /// File `i`'s declarations, recorded as a read of those only.
    #[track_caller]
    pub fn decl(&self, i: usize) -> DeclView<'a> {
        self.note_decl(i);
        let files: &'a [FileFacts] = self.raw();
        DeclView(&files[i])
    }
}

pub struct Project<'a> {
    pub root: PathBuf,
    pub files: Traced<&'a [FileFacts]>,
    pub by_path: Named<&'a str, usize>,
    pub family: Vec<Option<Family>>,
    pub manifests: Vec<(String, PathBuf)>,
    /// Per file: the workspace repository it is in (`""`: none, or the
    /// project is one repository).
    pub repo: Vec<String>,
    repos: Vec<String>,
    hubs: Traced<&'a [Arc<str>]>,
    def_ids: Traced<&'a [Vec<Option<Arc<str>>>]>,
    /// The ids handed out, to share the one a node holds (`shared`).
    ids: &'a IdAllocator,
    /// Per file: top-level definitions (no definition encloses them, or only
    /// namespaces) by bare name.
    top: Traced<Vec<HashMap<String, Vec<usize>>>>,
    /// Per file: lexical children of each definition by bare name.
    children: Traced<Children>,
    /// Every definition by bare name.
    by_name: Named<String, Vec<DefRef>>,
    /// Extension functions and methods (`Def::receiver`), by name.
    extensions: Named<String, Vec<DefRef>>,
    /// Every definition by qualname.
    by_qual: Named<String, Vec<DefRef>>,
    /// Package-qualified names (`a.b.C`, `Shop.Models.Item`) of the families
    /// that have packages or namespaces.
    fqn: Named<String, Vec<DefRef>>,
    /// Package / namespace names that exist, per family.
    namespaces: NamedSet<(Family, String)>,
    /// Package / namespace / module -> files.
    pkg_files: Named<(Family, String), Vec<usize>>,
    /// `(family, owner type name)` -> methods attached by owner (Go receivers,
    /// Rust impls, C++ `A::m`, Swift extensions).
    owner_methods: Named<(Family, String), Vec<DefRef>>,
    modsys: modules::ModuleSystems,
    scopes: Traced<Vec<Scope>>,
    exts: RefCell<Vec<ExtNode>>,
    ext_index: RefCell<HashMap<(&'static str, String), usize>>,
    bases_memo: KeptMemo<DefRef, Vec<DefRef>>,
    /// `(file, definition, name)` -> typed local / parameter.
    locals: FileKeyed<(usize, usize), Vec<(&'a str, usize)>>,
    /// The locals of one name in one definition, in the order they are
    /// declared, where there are several (Rust `let r = a(); let r = b();`).
    shadows: FileKeyed<(usize, usize), Shadows<'a>>,
    /// type -> field name -> the field's local (its declared or assigned type).
    fields: Named<DefRef, HashMap<String, (usize, usize)>>,
    depth: RefCell<usize>,
    /// Set while a type reference is resolved: names then mean types only
    /// (`Item Item { get; set; }`: the property's type, not the property).
    types_only: RefCell<bool>,
    /// The path being resolved is the callee of a call.
    calling: RefCell<bool>,
    /// `elem_of_as` is asking what a path holds (its `[]` is no subscript
    /// written in the source)
    asking_elem: Cell<bool>,
    /// The receiver lambda the use being resolved sits in: `(file, index)`.
    recv: RefCell<Option<(usize, u16)>>,
    /// Names some type answers to without defining them (`FileFacts::attrs`).
    attrs: NamedSet<(Family, String)>,
    /// The types that declare a name without defining it (`Def::attrs`).
    attr_owners: Named<(Family, String), Vec<DefRef>>,
    /// Per file: the member names used on each name, per definition.
    used_on: RefCell<HashMap<usize, Rc<UsedOn>>>,
    /// What `structural_type` found for a local: `(file, definition, name)`.
    structural: Memo<(usize, usize, String), Option<DefRef>>,
    /// The types of locals already worked out: `(file, index of the local)`.
    local_types: Memo<(usize, usize), Typed>,
    /// Whether a local assigned a value holds it in a sealed wrapper
    /// (`let r = load();` with `fn load() -> Result<Foo, E>`), per local.
    sealed_locals: Memo<(usize, usize), bool>,
    /// How many parts the tuple a local's value is has (0: no tuple), per
    /// local.
    tuple_locals: Memo<(usize, usize), usize>,
    /// What a call reference calls, with its overload picked, per reference
    /// (`call_target`): what an implicit member in its arguments is typed by.
    call_targets: Memo<(usize, usize), Called>,
    /// Whether the reference being resolved was answered by a name alone
    /// (`fallback_method`, a single extension in sight): no scope said so.
    guessed: std::cell::Cell<bool>,
    /// Set when a typing was cut short by where it was asked from (a local
    /// already being typed, the depth of the walk): what was worked out
    /// since may differ elsewhere and is not kept (`local_type_at`).
    cut: std::cell::Cell<bool>,
    /// The Go type an embedded field's name was taken for (`member`): a
    /// read that ends there is of the field, which has no node
    embedded_hit: std::cell::Cell<Option<DefRef>>,
    /// C++: the `operator->` / `operator*` a member was reached through
    /// (`h->Run()` of a smart pointer), called by the use too.
    cpp_operator_hit: std::cell::Cell<Option<DefRef>>,
    /// The bindings a local's value gives, per local (`local_value_binds`).
    value_binds: Memo<(usize, usize), Option<Binds>>,
    /// The bindings the last path walked ended with.
    end_binds: RefCell<Option<Binds>>,
    /// A local's value is being typed: the method its path ends with is what
    /// gives the type (`let p = self.pool.lock().unwrap()`), not a call to
    /// link, so a library's method at the end still types it.
    typing_value: RefCell<bool>,
    /// The locals whose type is being worked out: `(file, index of the local)`.
    typing: RefCell<HashSet<(usize, usize)>>,
    /// The use being resolved, when it is a call: `(file, index of the use)`.
    cur: RefCell<Option<(usize, usize)>>,
    /// Where the use being resolved is written, whatever its kind: `(file,
    /// byte)`. What a name means depends on it (a block's local, a
    /// redeclaration).
    site: RefCell<Option<(usize, usize)>>,
    /// Lua `_G.f`: the global, whatever local of the name is in sight.
    lua_globals: Cell<bool>,
    /// What the reference being resolved is (a type written, a call, …).
    ref_kind: RefCell<Option<RefKind>>,
    /// The file the path being walked is written in: of several blocks of
    /// one namespace, its own and those it includes come first.
    asking: RefCell<Option<usize>>,
    /// Go: each type's aliases (`go_aliases`), worked out on first use.
    go_alias_map: RefCell<Option<HashMap<DefRef, Vec<DefRef>>>>,
    /// How many arguments the call being resolved passes.
    args: RefCell<Option<u8>>,
    /// One of them is `this`.
    self_arg: RefCell<bool>,
    /// The receiver type of each such lambda, once worked out.
    recv_types: Memo<(usize, u16), Typed>,
    /// Import -> files a resolved use went through it to.
    used: RefCell<HashMap<(usize, usize), HashSet<usize>>>,
    /// What resolution reads, frame by frame (`trace.rs`).
    pub trace: Rc<Trace>,
    /// Tables of the whole project that a lookup would otherwise scan every
    /// file for (`index_scans`), each asked by key: the definitions with
    /// `Def::object` by (object, name); what `Object.create(X.prototype)`
    /// builds, by X (file, object); the files registering a Mongoose model;
    /// the request properties project code assigns; the files including RSpec
    /// shared examples, by name (file, line); the modules `config.include`
    /// names; the PHP classes by the last name of a written base.
    object_members: Named<(String, String), Vec<DefRef>>,
    created_from: Named<String, Vec<(usize, String)>>,
    model_files: Named<String, Vec<usize>>,
    /// C++ sqlite_orm: the files whose `make_table` is made of a type of this name.
    orm_table_files: Named<String, Vec<usize>>,
    request_props: NamedSet<String>,
    example_includes: Named<String, Vec<(usize, u32)>>,
    spec_includes: Named<String, Vec<Vec<String>>>,
    php_bases: Named<String, Vec<DefRef>>,
    /// The files with a top-level definition of a name, in file order
    /// (`top_in` reads only those), and the Go files of each (directory,
    /// package).
    top_files: Named<String, Vec<usize>>,
    go_pkg: Named<(String, String), Vec<usize>>,
    /// TypeScript module augmentation: (the augmented file's path, a name)
    /// -> what `declare module './file' { … }` declares under that name
    augments: Named<(String, String), Vec<DefRef>>,
}

impl trace::KeyText for Family {
    fn feed(&self, h: &mut trace::Fnv) {
        h.write(self.name().as_bytes());
    }
}

/// The key of a qualified name in `by_qual`: Ruby writes one name both ways
/// (`class Far::Compact`, and `class Compact` inside `module Far`).
fn qual_key(fam: Family, qualname: &str) -> String {
    if fam == Family::Ruby {
        qualname.replace("::", ".")
    } else {
        qualname.to_string()
    }
}

/// The definition around definition `x` of file `f`: where what its
/// signature writes is looked up.
fn defs_parent(files: &Traced<&[FileFacts]>, f: usize, x: usize) -> Option<usize> {
    files[f].defs[x].parent
}

fn is_top(defs: &[Def], d: usize) -> bool {
    let mut p = defs[d].parent;
    while let Some(x) = p {
        if defs[x].kind != DefKind::Namespace {
            return false;
        }
        p = defs[x].parent;
    }
    true
}

/// Whether every definition around `d` is a type (a struct, union or enum):
/// none is a function, whose names are a block's.
fn in_types_only(defs: &[Def], d: usize) -> bool {
    let mut p = defs[d].parent;
    while let Some(x) = p {
        if !defs[x].kind.is_class_like() {
            return false;
        }
        p = defs[x].parent;
    }
    true
}

pub fn dir_of(rel: &str) -> &str {
    rel.rfind('/').map(|i| &rel[..i]).unwrap_or("")
}

/// `a/./b/../c` -> `a/c`; `None` when it climbs above the root.
pub fn normalize(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for p in path.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            x => parts.push(x),
        }
    }
    Some(parts.join("/"))
}

impl<'a> Project<'a> {
    /// Forget what was worked out for the file resolved before: what a
    /// file's references resolve to is then worked out from what it reads
    /// alone, and a cached answer cannot hide another file's reads from it
    /// (`trace.rs`). Kept across files: the bases of each type, which save
    /// most of the time a cache across files saves (their frames are
    /// flattened, so they hold no other file's work), Go's aliases (one key)
    /// and the member names used in each file (a read of that file only).
    fn forget(&self) {
        self.structural.borrow_mut().clear();
        self.local_types.borrow_mut().clear();
        self.sealed_locals.borrow_mut().clear();
        self.tuple_locals.borrow_mut().clear();
        self.call_targets.borrow_mut().clear();
        self.value_binds.borrow_mut().clear();
        self.recv_types.borrow_mut().clear();
    }

    pub fn new(
        root: &Path,
        files: &'a [FileFacts],
        asm: &'a Assembled,
        manifests: Vec<(String, PathBuf)>,
        repos: &[String],
    ) -> Project<'a> {
        let trace = Rc::new(Trace::default());
        let mut by_path = Named::new("by_path", trace.clone());
        by_path.raw_mut().extend(files.iter().enumerate().map(|(i, f)| (f.path.as_str(), i)));
        let family: Vec<Option<Family>> = files.iter().map(|f| f.lang.map(Family::of)).collect();
        let tr = || trace.clone();
        let mut p = Project {
            root: root.to_path_buf(),
            files: Traced::new(files, tr()),
            by_path,
            family,
            manifests,
            repo: files
                .iter()
                .map(|f| {
                    repos
                        .iter()
                        .filter(|r| f.path.starts_with(&format!("{r}/")))
                        .max_by_key(|r| r.len())
                        .cloned()
                        .unwrap_or_default()
                })
                .collect(),
            repos: repos.to_vec(),
            ids: &asm.ids,
            hubs: Traced::new_decl(&asm.hubs, tr()),
            def_ids: Traced::new_decl(&asm.def_ids, tr()),
            top: Traced::new_decl(Vec::new(), tr()),
            children: Traced::new_decl(Vec::new(), tr()),
            by_name: Named::new("by_name", tr()),
            extensions: Named::new("extensions", tr()),
            by_qual: Named::new("by_qual", tr()),
            fqn: Named::new("fqn", tr()),
            namespaces: NamedSet::new("namespaces", tr()),
            pkg_files: Named::new("pkg_files", tr()),
            owner_methods: Named::new("owner_methods", tr()),
            modsys: modules::ModuleSystems::default(),
            scopes: Traced::new_decl(Vec::new(), tr()),
            exts: RefCell::new(Vec::new()),
            ext_index: RefCell::new(HashMap::new()),
            bases_memo: RefCell::new(HashMap::new()),
            locals: FileKeyed::new(tr()),
            shadows: FileKeyed::new(tr()),
            fields: Named::new("fields", tr()),
            depth: RefCell::new(0),
            types_only: RefCell::new(false),
            calling: RefCell::new(false),
            asking_elem: Cell::new(false),
            recv: RefCell::new(None),
            attrs: NamedSet::new("attrs", tr()),
            attr_owners: Named::new("attr_owners", tr()),
            used_on: RefCell::new(HashMap::new()),
            structural: RefCell::new(HashMap::new()),
            local_types: RefCell::new(HashMap::new()),
            sealed_locals: RefCell::new(HashMap::new()),
            tuple_locals: RefCell::new(HashMap::new()),
            call_targets: RefCell::new(HashMap::new()),
            guessed: std::cell::Cell::new(false),
            embedded_hit: std::cell::Cell::new(None),
            cpp_operator_hit: std::cell::Cell::new(None),
            cut: std::cell::Cell::new(false),
            value_binds: RefCell::new(HashMap::new()),
            end_binds: RefCell::new(None),
            typing_value: RefCell::new(false),
            typing: RefCell::new(HashSet::new()),
            cur: RefCell::new(None),
            site: RefCell::new(None),
            lua_globals: Cell::new(false),
            ref_kind: RefCell::new(None),
            asking: RefCell::new(None),
            go_alias_map: RefCell::new(None),
            args: RefCell::new(None),
            self_arg: RefCell::new(false),
            recv_types: RefCell::new(HashMap::new()),
            used: RefCell::new(HashMap::new()),
            trace: trace.clone(),
            object_members: Named::new("object_members", tr()),
            created_from: Named::new("created_from", tr()),
            model_files: Named::new("model_files", tr()),
            orm_table_files: Named::new("orm_table_files", tr()),
            request_props: NamedSet::new("request_props", tr()),
            example_includes: Named::new("example_includes", tr()),
            spec_includes: Named::new("spec_includes", tr()),
            php_bases: Named::new("php_bases", tr()),
            top_files: Named::new("top_files", tr()),
            go_pkg: Named::new("go_pkg", tr()),
            augments: Named::new("augments", tr()),
        };
        p.index();
        rss("indexes: names");
        p.index_locals();
        rss("indexes: locals");
        p.index_scans();
        rss("indexes: scans");
        p.modsys = modules::ModuleSystems::build(&p);
        p.index_augments();
        rss("indexes: modules");
        *p.scopes.raw_mut() = (0..files.len()).map(|f| p.scope_of(f)).collect();
        rss("indexes: scopes");
        // the files a file's imported names live in (`use A\B\C`, `import a.b.C`)
        for f in 0..files.len() {
            let mut more = Vec::new();
            let scoped = p.scopes[f].scoped.iter().map(|(_, _, _, b, _)| b);
            let again = p.scopes[f].again.iter().map(|(_, b, _)| b);
            for b in p.scopes[f].bindings.values().map(|(b, _)| b).chain(scoped).chain(again) {
                if let Some(Target::Def((g, _))) = p.eval(b, 2) {
                    more.push(g);
                }
            }
            p.scopes.raw_mut()[f].imported.extend(more);
        }
        // Rust: what a module star-imported (`use crate::prelude::*;`)
        // passes on with `pub use crate::error::Error;`. Only a star import:
        // a crate root re-exports most of the crate, and a file that names
        // one thing out of it does not see the rest
        // C# `global using N;`: a namespace every file under the directory
        // of the file that writes it has open (the project it is compiled in)
        let mut global: Vec<(String, Target)> = Vec::new();
        for (g, file) in files.iter().enumerate() {
            if p.family[g] != Some(Family::CSharp) {
                continue;
            }
            let dir = match file.path.rfind('/') {
                Some(i) => file.path[..=i].to_string(),
                None => String::new(),
            };
            for (star, i) in &p.scopes[g].stars {
                let written = file.imports.get(*i).is_some_and(|imp| imp.public);
                if written && !matches!(star, Target::Ext(..)) {
                    global.push((dir.clone(), star.clone()));
                }
            }
        }
        if !global.is_empty() {
            for (f, file) in files.iter().enumerate() {
                if p.family[f] != Some(Family::CSharp) {
                    continue;
                }
                for (dir, star) in &global {
                    if file.path.starts_with(dir.as_str()) {
                        if let Target::Module(fs) = star {
                            p.scopes.raw_mut()[f].imported.extend(fs.iter().copied());
                        }
                        // (no import of this file's to count the use on)
                        p.scopes.raw_mut()[f].stars.push((star.clone(), usize::MAX));
                    }
                }
            }
        }
        let public: Vec<Vec<usize>> = (0..files.len()).map(|g| p.rust_public(g)).collect();
        for f in 0..files.len() {
            if p.family[f] != Some(Family::Rust) {
                continue;
            }
            let mut more = Vec::new();
            for (star, _) in &p.scopes[f].stars {
                if let Target::Module(fs) = star {
                    for &g in fs {
                        more.extend(public[g].iter().copied().filter(|&h| h != f));
                    }
                }
            }
            p.scopes.raw_mut()[f].imported.extend(more);
        }
        // … and the files a module it imports passes on (`module.exports =
        // require('./lib/app')`, `exports.response = res`, `export * from`):
        // a package's entry stands for the files it is made of
        let passes: Vec<Vec<usize>> = (0..files.len()).map(|g| p.passes_on(g)).collect();
        if passes.iter().any(|x| !x.is_empty()) {
            for (f, scope) in p.scopes.raw_mut().iter_mut().enumerate() {
                let mut seen: HashSet<usize> = HashSet::new();
                let mut frontier: Vec<usize> = scope.imported.iter().copied().collect();
                for _ in 0..3 {
                    let mut next = Vec::new();
                    for g in frontier {
                        for &h in &passes[g] {
                            if h != f && seen.insert(h) {
                                next.push(h);
                            }
                        }
                    }
                    frontier = next;
                    if frontier.is_empty() {
                        break;
                    }
                }
                scope.imported.extend(seen);
            }
        }
        // Go's aliases, worked out once before any file's frame is open
        if p.family.contains(&Some(Family::Go)) {
            p.go_aliases((0, 0));
        }
        p
    }

    /// The files a Rust module's `pub use` names are in.
    fn rust_public(&self, g: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let s = &self.scopes[g];
        for (i, imp) in self.files.decl(g).imports().iter().enumerate() {
            if !imp.public {
                continue;
            }
            match s.modules.get(i) {
                Some(ModRes::Target(Target::Module(fs))) => out.extend(fs.iter().copied()),
                Some(ModRes::Target(Target::Def((h, _)))) => out.push(*h),
                _ => {}
            }
            for (name, alias) in &imp.names {
                let local = alias.as_deref().unwrap_or(name);
                if let Some((b, _)) = s.bindings.get(local) {
                    if let Some(Target::Def((h, _))) = self.eval(b, 2) {
                        out.push(h);
                    }
                }
            }
        }
        out.retain(|&h| h != g);
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The files module `g` passes on to whoever imports it: the ones it
    /// re-exports whole, and the ones a name it exports was imported from.
    fn passes_on(&self, g: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let s = &self.scopes[g];
        for (i, imp) in self.files.decl(g).imports().iter().enumerate() {
            if imp.form == ImportForm::ReExport {
                if let Some(ModRes::Target(Target::Module(fs))) = s.modules.get(i) {
                    out.extend(fs.iter().copied());
                }
            }
        }
        for (local, _) in self.files.decl(g).exports() {
            if let Some((b, _)) = s.bindings.get(local) {
                match self.eval(b, 2) {
                    Some(Target::Module(fs)) => out.extend(fs),
                    Some(Target::Def((h, _))) => out.push(h),
                    _ => {}
                }
            }
        }
        out.retain(|&h| h != g);
        out.sort_unstable();
        out.dedup();
        out
    }

    fn index(&mut self) {
        for (fi, f) in self.files.iter().enumerate() {
            let mut top: HashMap<String, Vec<usize>> = HashMap::new();
            let mut children: HashMap<usize, HashMap<String, Vec<usize>>> = HashMap::new();
            let fam = self.family[fi];
            if let Some(fam) = fam {
                self.attrs.raw_mut().extend(f.attrs.iter().map(|a| (fam, a.clone())));
            }
            for (di, d) in f.defs.iter().enumerate() {
                if let Some(fam) = fam {
                    for a in &d.rare().attrs {
                        self.attr_owners
                            .raw_mut()
                            .entry((fam, a.clone()))
                            .or_default()
                            .push((fi, di));
                    }
                }
                // a class with no name of its own answers to none, nor a
                // variable the grammar took for a declaration
                if d.anonymous || d.misread || d.block {
                    continue;
                }
                // a method declared for a type (Go receiver, Rust impl, C++
                // `A::m`) is no module-level name
                // C++ `class AsyncWrapper<T, true>`: a specialization answers
                // to the template's name too
                let bare = (fam == Some(Family::C) && d.kind.is_class_like())
                    .then(|| specialized(&d.name))
                    .flatten();
                // (nor is a type an `impl` gives its trait: `type Output = …`)
                let of_owner = d.rare().owner.is_some()
                    && (d.kind.is_callable()
                        || d.kind == DefKind::TypeAlias
                        || (fam == Some(Family::Rust) && d.kind.is_state()));
                // (nor a Go struct's field, whatever holds the struct: a field
                // of the anonymous struct a test table is made of)
                let go_field = fam == Some(Family::Go) && d.kind == DefKind::Property;
                // C: an enumerator, and a struct, union or enum declared in
                // another, is a name of the file scope (C 6.2.1, 6.7.2.2,
                // 6.7.2.3), unless a function holds it
                let c_file_scope = f.lang == Some(Lang::C)
                    && (d.kind == DefKind::EnumMember || d.kind.is_class_like())
                    && in_types_only(&f.defs, di);
                // C++: an unscoped enumerator is also a name of the scope
                // around its enum. A scoped enumerator is only `E::name`.
                let cpp_unscoped = f.lang == Some(Lang::Cpp)
                    && d.kind == DefKind::EnumMember
                    && d.parent
                        .is_some_and(|p| f.defs[p].kind == DefKind::Enum && !f.defs[p].enum_scoped);
                if (is_top(&f.defs, di) || c_file_scope) && !of_owner && !go_field {
                    top.entry(d.name.clone()).or_default().push(di);
                    if let Some(b) = bare {
                        top.entry(b.to_string()).or_default().push(di);
                    }
                }
                // (what a module pattern's function returns is a name of
                // the scope its declaration is written in)
                if d.returned_out {
                    match d.parent.and_then(|b| f.defs[b].parent) {
                        Some(outer) => children
                            .entry(outer)
                            .or_default()
                            .entry(d.name.clone())
                            .or_default()
                            .push(di),
                        None => top.entry(d.name.clone()).or_default().push(di),
                    }
                }
                if let Some(par) = d.parent {
                    children.entry(par).or_default().entry(d.name.clone()).or_default().push(di);
                    // (an Objective-C accessor answers to its property's
                    // name too: `c.on` is `isOn` under `getter=isOn`)
                    if let Some(prop) = d.rare().property.as_ref().filter(|p| **p != d.name) {
                        children.entry(par).or_default().entry(prop.clone()).or_default().push(di);
                    }
                    // (Swift's protocol requirement `var name: T { get }` is
                    // named as its span is, `var name`: it answers to `name`)
                    if let Some(b) = (fam == Some(Family::Swift))
                        .then(|| {
                            d.name.strip_prefix("var ").or_else(|| d.name.strip_prefix("let "))
                        })
                        .flatten()
                    {
                        children.entry(par).or_default().entry(b.to_string()).or_default().push(di);
                    }
                    if let Some(b) = bare {
                        children.entry(par).or_default().entry(b.to_string()).or_default().push(di);
                    }
                }
                if cpp_unscoped {
                    match d.parent.and_then(|p| f.defs[p].parent) {
                        Some(outer) => children
                            .entry(outer)
                            .or_default()
                            .entry(d.name.clone())
                            .or_default()
                            .push(di),
                        None => top.entry(d.name.clone()).or_default().push(di),
                    }
                }
                let Some(fam) = fam else { continue };
                if let Some(b) = bare {
                    let q = specialized(&d.qualname).unwrap_or(b);
                    self.by_qual.raw_mut().entry(qual_key(fam, q)).or_default().push((fi, di));
                }
                if self.def_ids[fi].get(di).is_some_and(|x| x.is_some()) {
                    self.by_name.raw_mut().entry(d.name.clone()).or_default().push((fi, di));
                }
                // (an RSpec `let` is a name of its block only: the scoped
                // lookup in `resolve_name_any` is its one way in)
                if d.rare().scope_lines.is_none() {
                    self.by_qual
                        .raw_mut()
                        .entry(qual_key(fam, &d.qualname))
                        .or_default()
                        .push((fi, di));
                }
                if d.rare().receiver.is_some() && !d.decl_only {
                    self.extensions.raw_mut().entry(d.name.clone()).or_default().push((fi, di));
                }
                // (Elixir: every prefix of a module's name, `MyApp` of
                // `MyApp.Accounts.User` included, is the project's)
                if fam == Family::Elixir && matches!(d.kind, DefKind::Module | DefKind::Interface) {
                    let mut parts: Vec<&str> = d.qualname.split('.').collect();
                    while !parts.is_empty() {
                        self.namespaces.raw_mut().insert((fam, parts.join(".")));
                        parts.pop();
                    }
                }
                if d.kind == DefKind::Namespace {
                    let ns = d.qualname.replace("::", ".");
                    self.namespaces.raw_mut().insert((fam, ns.clone()));
                    self.pkg_files.raw_mut().entry((fam, ns)).or_default().push(fi);
                }
                if let Some(fq) = self.fqn_of(fi, di) {
                    self.fqn.raw_mut().entry(fq).or_default().push((fi, di));
                }
                if let Some(owner) = &d.rare().owner {
                    // (and a Swift extension's property, a member of its type)
                    if d.kind.is_callable()
                        || (fam == Family::Rust
                            && (d.kind == DefKind::TypeAlias || d.kind.is_state()))
                        || (fam == Family::Swift && d.kind.is_state())
                    {
                        let bare = owner.rsplit(['.', ':']).next().unwrap_or(owner).to_string();
                        self.owner_methods.raw_mut().entry((fam, bare)).or_default().push((fi, di));
                    }
                }
            }
            if let (Some(fam), Some(pkg)) = (fam, f.package.as_ref()) {
                let pkg = pkg.replace('\\', ".");
                let mut parts: Vec<&str> = pkg.split('.').collect();
                while !parts.is_empty() {
                    self.namespaces.raw_mut().insert((fam, parts.join(".")));
                    parts.pop();
                }
                self.pkg_files.raw_mut().entry((fam, pkg)).or_default().push(fi);
            }
            self.top.raw_mut().push(top);
            self.children.raw_mut().push(children);
        }
    }

    /// The prints of every key of the project-wide indexes, for
    /// incremental resolution (`reuse.rs`).
    fn key_prints(&self) -> HashMap<u64, u64> {
        let mut out = HashMap::new();
        self.by_path.prints(&mut out);
        self.by_name.prints(&mut out);
        self.extensions.prints(&mut out);
        self.by_qual.prints(&mut out);
        self.fqn.prints(&mut out);
        self.namespaces.prints(&mut out);
        self.pkg_files.prints(&mut out);
        self.owner_methods.prints(&mut out);
        self.attrs.prints(&mut out);
        self.attr_owners.prints(&mut out);
        self.object_members.prints(&mut out);
        self.created_from.prints(&mut out);
        self.model_files.prints(&mut out);
        self.orm_table_files.prints(&mut out);
        self.request_props.prints(&mut out);
        self.example_includes.prints(&mut out);
        self.spec_includes.prints(&mut out);
        self.php_bases.prints(&mut out);
        self.top_files.prints(&mut out);
        self.go_pkg.prints(&mut out);
        self.augments.prints(&mut out);
        // a type's fields, each local by what names it in a print (its index
        // moves when a body before it gains a local)
        for (c, map) in self.fields.raw() {
            let mut names: Vec<(&String, &(usize, usize))> = map.iter().collect();
            names.sort_unstable();
            let mut h = trace::Fnv::new();
            for (n, &(fi, li)) in names {
                h.write(n.as_bytes());
                h.sep();
                let (decl, id) = decl::local_id(&self.files.raw()[fi], li);
                h.write(&[u8::from(decl)]);
                h.write(&(fi as u64).to_le_bytes());
                h.write(&(id as u64).to_le_bytes());
            }
            out.insert(trace::key_hash("fields", c), h.0 | 1);
        }
        // the Go aliases of the whole project, one key
        if self.family.contains(&Some(Family::Go)) {
            self.go_aliases((0, 0));
            let mut all: Vec<(DefRef, Vec<DefRef>)> =
                self.go_alias_map.borrow().iter().flatten().map(|(k, v)| (*k, v.clone())).collect();
            all.sort();
            let mut h = trace::Fnv::new();
            for (k, v) in &all {
                use trace::Print;
                k.print(&mut h);
                v.print(&mut h);
            }
            out.insert(trace::key_hash("go_aliases", ""), h.0 | 1);
        }
        out
    }

    /// What other files read of file `f`: its content (`content`, the
    /// facts cache's hash), its scope and its node ids.
    fn file_print(&self, f: usize, content: u64) -> u64 {
        let mut h = trace::Fnv::new();
        h.write(&content.to_le_bytes());
        self.scope_print(&mut h, f, &|b| b);
        h.0
    }

    /// What a read of file `f`'s declarations depends on (`trace::part::DECL`):
    /// its declarations with their positions as ranks (`decl.rs`), its scope
    /// (a block `use`'s range by the same ranks), its node ids and its hub.
    fn decl_print(&self, f: usize, content: u64) -> u64 {
        let (facts, ranks) = decl::print(&self.files.raw()[f], content);
        let mut h = trace::Fnv::new();
        h.write(&facts.to_le_bytes());
        self.scope_print(&mut h, f, &|b| ranks.byte(b));
        h.0
    }

    /// The scope of file `f`, its node ids and its hub, with the bytes of a
    /// block `use` as `at` gives them.
    fn scope_print(&self, h: &mut trace::Fnv, f: usize, at: &dyn Fn(usize) -> usize) {
        let target = |t: &Target| match t {
            Target::Ext(e, rest) => {
                let ext = &self.exts.borrow()[*e];
                format!("Ext({}:{} {rest:?})", ext.eco, ext.label)
            }
            t => format!("{t:?}"),
        };
        let bind = |b: &Bind| match b {
            Bind::T(t) => format!("T({})", target(t)),
            Bind::Member(t, n) => format!("M({},{n})", target(t)),
        };
        let scope = &self.scopes.raw()[f];
        let mut names: Vec<(&String, &(Bind, usize))> = scope.bindings.iter().collect();
        names.sort_by(|a, b| a.0.cmp(b.0));
        for (n, (b, i)) in names {
            h.write(format!("b{n}={}#{i}", bind(b)).as_bytes());
            h.sep();
        }
        for (n, b, i) in &scope.again {
            h.write(format!("a{n}={}#{i}", bind(b)).as_bytes());
            h.sep();
        }
        for (lo, hi, n, b, i) in &scope.scoped {
            h.write(format!("s{}-{}:{n}={}#{i}", at(*lo), at(*hi), bind(b)).as_bytes());
            h.sep();
        }
        for (t, i) in &scope.stars {
            h.write(format!("*{}#{i}", target(t)).as_bytes());
            h.sep();
        }
        for m in &scope.modules {
            let text = match m {
                ModRes::Target(t) => target(t),
                ModRes::Ext(l) => format!("ext:{l}"),
                ModRes::Missing => "missing".to_string(),
            };
            h.write(text.as_bytes());
            h.sep();
        }
        let mut imported: Vec<usize> = scope.imported.iter().copied().collect();
        imported.sort_unstable();
        h.write(format!("{imported:?}").as_bytes());
        h.write(format!("{:?}", self.def_ids.raw()[f]).as_bytes());
        h.write(self.hubs.raw()[f].as_bytes());
    }

    /// No reference being resolved: the per-reference state of the walk as
    /// it is before the first one.
    fn neutral(&self) {
        self.restore((false, false, None, None, None, false));
        *self.site.borrow_mut() = None;
        self.lua_globals.set(false);
        *self.ref_kind.borrow_mut() = None;
        *self.asking.borrow_mut() = None;
        *self.depth.borrow_mut() = 0;
        self.typing.borrow_mut().clear();
        *self.typing_value.borrow_mut() = false;
        *self.end_binds.borrow_mut() = None;
        self.guessed.set(false);
        self.embedded_hit.set(None);
        self.cpp_operator_hit.set(None);
        self.cut.set(false);
    }

    /// The Go files of a (directory, package).
    pub(super) fn go_pkg_files(&self, key: &(String, String)) -> &[usize] {
        self.go_pkg.get(key).map(Vec::as_slice).unwrap_or(&[])
    }

    /// The tables `object_members` … `php_bases`, in file order (so that a
    /// lookup lists its candidates in the order a scan of the files did).
    /// `declare module './x' { interface C { … } }`: what each such block
    /// declares, under the file it augments (TypeScript merges it with that
    /// module's declarations of the name).
    fn index_augments(&mut self) {
        let files = *self.files.raw();
        let mut found: Vec<((String, String), DefRef)> = Vec::new();
        for (g, facts) in files.iter().enumerate() {
            if self.family[g] != Some(Family::Ecma) {
                continue;
            }
            for (i, d) in facts.defs.iter().enumerate() {
                // (the module's name is its qualname: its own name is cut at
                // the last `.`)
                let q = &d.qualname;
                let quoted = q.len() > 2 && (q.starts_with("'.") || q.starts_with("\"."));
                if d.kind != DefKind::Namespace || d.parent.is_some() || !quoted {
                    continue;
                }
                let spec = &q[1..q.len() - 1];
                let Some(h) = modules::js_relative(self, &facts.path, spec) else { continue };
                let target = files[h].path.clone();
                for (j, c) in facts.defs.iter().enumerate() {
                    if c.parent == Some(i) {
                        found.push(((target.clone(), c.name.clone()), (g, j)));
                    }
                }
            }
        }
        for (k, r) in found {
            self.augments.raw_mut().entry(k).or_default().push(r);
        }
    }

    fn index_scans(&mut self) {
        let files = *self.files.raw();
        for (g, top) in self.top.raw().iter().enumerate() {
            for name in top.keys() {
                self.top_files.raw_mut().entry(name.clone()).or_default().push(g);
            }
        }
        for (g, facts) in files.iter().enumerate() {
            if facts.lang == Some(crate::lang::Lang::Go) {
                let dir = facts.path.rsplit_once('/').map(|x| x.0).unwrap_or("").to_string();
                let pkg = facts.package.clone().unwrap_or_default();
                self.go_pkg.raw_mut().entry((dir, pkg)).or_default().push(g);
            }
        }
        for (g, facts) in files.iter().enumerate() {
            for (i, x) in facts.defs.iter().enumerate() {
                if let Some(o) = &x.rare().object {
                    let key = (o.clone(), x.name.clone());
                    self.object_members.raw_mut().entry(key).or_default().push((g, i));
                }
                if let Some(p) = x.rare().created_from.as_deref() {
                    if p.len() >= 2 && p[p.len() - 1] == "prototype" && x.kind.is_state() {
                        let entry = self.created_from.raw_mut().entry(p[p.len() - 2].clone());
                        entry.or_default().push((g, x.name.clone()));
                    }
                }
            }
            for (m, _) in &facts.models {
                let at = self.model_files.raw_mut().entry(m.clone()).or_default();
                if at.last() != Some(&g) {
                    at.push(g);
                }
            }
            for (t, _) in &facts.orm_tables {
                let at = self.orm_table_files.raw_mut().entry(t.clone()).or_default();
                if at.last() != Some(&g) {
                    at.push(g);
                }
            }
            self.request_props.raw_mut().extend(facts.request_props.iter().cloned());
            for (n, at) in &facts.example_includes {
                self.example_includes.raw_mut().entry(n.clone()).or_default().push((g, *at));
            }
            if !facts.spec_includes.is_empty() {
                let all = self.spec_includes.raw_mut().entry(String::new()).or_default();
                all.extend(facts.spec_includes.iter().cloned());
            }
            if self.family.get(g).copied().flatten() == Some(Family::Php) {
                for r in &facts.refs {
                    if matches!(r.kind, RefKind::Inherits | RefKind::Base) {
                        if let (Some(last), Some(d)) = (r.path.last(), r.from_def) {
                            self.php_bases.raw_mut().entry(last.clone()).or_default().push((g, d));
                        }
                    }
                }
            }
        }
    }

    fn index_locals(&mut self) {
        // per definition, its locals' names (borrowed from the facts: none
        // copied) sorted, each with the local the index names; a list of
        // shadows only for a name declared more than once
        let files: &'a [FileFacts] = self.files.raw();
        let mut by_def: HashMap<(usize, usize), Vec<(&'a str, usize)>> = HashMap::new();
        let mut fields: HashMap<DefRef, HashMap<String, (usize, usize)>> = HashMap::new();
        for (fi, f) in files.iter().enumerate() {
            for (li, l) in f.locals.iter().enumerate() {
                let Some(d) = l.from_def else { continue };
                if l.field {
                    if let Some(c) = self.class_of(fi, Some(d)) {
                        fields.entry(c).or_default().entry(l.name.clone()).or_insert((fi, li));
                    }
                } else {
                    by_def.entry((fi, d)).or_default().push((l.name.as_str(), li));
                }
            }
        }
        let mut locals: HashMap<(usize, usize), Vec<(&'a str, usize)>> = HashMap::new();
        let mut shadows: HashMap<(usize, usize), Shadows<'a>> = HashMap::new();
        for (key, mut all) in by_def {
            // (by name, each name's locals in the order they were read)
            all.sort_by(|a, b| a.0.cmp(b.0).then(a.1.cmp(&b.1)));
            let mut names: Vec<(&'a str, usize)> = Vec::new();
            let mut twice: Shadows<'a> = Vec::new();
            for group in all.chunk_by(|a, b| a.0 == b.0) {
                let name = group[0].0;
                if group.len() == 1 {
                    names.push((name, group[0].1));
                    continue;
                }
                let mut v: Vec<usize> = group.iter().map(|&(_, li)| li).collect();
                v.sort_by_key(|&li| (self.local_at(key.0, li).byte, li));
                // (the one the index names is the first declared)
                names.push((name, v[0]));
                twice.push((name, v));
            }
            if !twice.is_empty() {
                shadows.insert(key, twice);
            }
            locals.insert(key, names);
        }
        *self.shadows.raw_mut() = shadows;
        *self.locals.raw_mut() = locals;
        *self.fields.raw_mut() = fields;
    }

    /// The type a local path names: a type, or the type a constructor or
    /// factory method belongs to (`Foo::new()`, `Foo.create()`).
    fn type_of_path(
        &self,
        f: usize,
        d: Option<usize>,
        path: &[String],
        declared: bool,
    ) -> Option<DefRef> {
        {
            let mut depth = self.depth.borrow_mut();
            if *depth > 3 {
                self.cut.set(true);
                return None;
            }
            *depth += 1;
        }
        let before = self.types_only.replace(declared);
        // the path was written somewhere else (a declaration, a signature):
        // the receiver lambda around the use being resolved says nothing of it
        let recv = self.recv.replace(None);
        let out = self.type_of_path_inner(f, d, path).map(|(t, _)| t);
        *self.recv.borrow_mut() = recv;
        *self.types_only.borrow_mut() = before;
        *self.depth.borrow_mut() -= 1;
        out
    }

    /// A path of one of two values (`refs::ALT`: `a ?? b`, `c ? a : b`) as
    /// the path of the one whose type is the expression's: the first's,
    /// unless the first's type has the second's among its bases (the
    /// standard's 12.15: B when only a converts to B; 12.18: the best common
    /// type). What follows the two is kept after it.
    fn alt_path(&self, f: usize, d: Option<usize>, path: &[String]) -> Option<Vec<String>> {
        let at = path.iter().position(|s| s.starts_with(crate::refs::ALT))?;
        let n: usize = path[at][crate::refs::ALT.len()..].trim_end_matches(']').parse().ok()?;
        let first = &path[..at];
        let second = path.get(at + 1..at + 1 + n)?;
        let rest = &path[at + 1 + n..];
        let takes_second = || {
            let a = self.type_of_path(f, d, first, false)?;
            let b = self.type_of_path(f, d, second, false)?;
            if a == b {
                return None;
            }
            let mut level = vec![a];
            for _ in 0..8 {
                level = level.iter().flat_map(|c| self.bases(*c)).collect();
                if level.is_empty() {
                    return None;
                }
                if level.contains(&b) {
                    return Some(());
                }
            }
            None
        };
        let mut one = if takes_second().is_some() { second.to_vec() } else { first.to_vec() };
        one.extend(rest.iter().cloned());
        Some(one)
    }

    fn type_of_path_inner(
        &self,
        f: usize,
        d: Option<usize>,
        path: &[String],
    ) -> Option<(DefRef, Confidence)> {
        if let Some(one) = self.alt_path(f, d, path) {
            return self.type_of_path_inner(f, d, &one);
        }
        // Kotlin `if (c) Left() else Right()`: the branches' common supertype
        if let Some((branches, rest)) = crate::refs::lub_parts(path) {
            let t = self.lub_of(f, d, &branches)?;
            if rest.is_empty() {
                return Some((t, Confidence::Inferred));
            }
            return match self.walk(Target::Def(t), rest, Confidence::Inferred)? {
                (Target::Def(x), c) if self.def(x).kind.is_class_like() => Some((x, c)),
                _ => None,
            };
        }
        // an element of a collection: `xs[]`
        if let Some((last, of)) = path.split_last() {
            if is_element_marker(last) {
                // (Python `Stack[int]`: a class subscripted by its name is
                // the class, a generic alias)
                if let [name] = of {
                    if self.family[f] == Some(Family::Python)
                        && last == crate::refs::ELEMENT
                        && name != "self"
                        && !self.is_local_name(f, d, name)
                    {
                        if let Some((Target::Def(c), conf)) = self.resolve_path(f, d, of, true) {
                            if self.def(c).kind.is_class_like() {
                                return Some((c, conf));
                            }
                        }
                    }
                }
                return self.elem_of_as(f, d, of, last);
            }
        }
        // Rust `Self` written in a struct's, enum's or trait's own body is
        // that type (r[names.scopes.self.def-scope])
        // Rust `Self` written in a struct's or enum's own fields is that type
        // (r[names.scopes.self.def-scope])
        if let (Some(x), [one]) = (d, path) {
            // (the reader writes the `Self` type as the word for the object)
            if (one == "Self" || one == "self")
                && self.family[f] == Some(Family::Rust)
                && self.files.decl(f).defs()[x].kind.is_class_like()
                && self.files.decl(f).defs()[x].rare().owner.is_none()
            {
                return Some(((f, x), Confidence::Extracted));
            }
        }
        let found = self.resolve_path(f, d, path, true);
        match found? {
            (Target::Def(r), conf) => {
                let def = self.def(r);
                let k = def.kind;
                // C, C++ `using AsyncResponseC = AsyncWrapper<Response, true>;`,
                // `typedef struct conn conn_t;`: the type the alias names, and of
                // a template's specializations the one its arguments fit
                // (and Kotlin / Swift `typealias Store = Repo`)
                // (and Go `type A = T`, the one alias form it has)
                let c_alias = k == DefKind::TypeAlias
                    && (matches!(self.family[r.0], Some(Family::C | Family::Jvm | Family::Swift))
                        || (matches!(
                            self.family[r.0],
                            Some(Family::Go | Family::Rust | Family::Ecma | Family::Python)
                        ) && def.declared_type.is_some()));
                // Python `Alias = Inner` at module level, with no annotation:
                // an alias where a type is written (PEP 484, "Type aliases";
                // PEP 613: an unannotated assignment of a class is one)
                let py_alias = k == DefKind::Variable
                    && *self.types_only.borrow()
                    && self.family[r.0] == Some(Family::Python)
                    && def.parent.is_none()
                    && def.declared_type.is_none();
                // `typedef struct reader { … } reader;`: the struct written
                // inside the alias, which holds the members
                let inside = c_alias
                    .then(|| self.children[r.0].get(&r.1))
                    .flatten()
                    .map(|m| {
                        m.values()
                            .flatten()
                            .map(|&i| (r.0, i))
                            .filter(|c| self.def(*c).kind.is_class_like())
                            .collect::<Vec<DefRef>>()
                    })
                    .and_then(|v| (v.len() == 1).then(|| v[0]));
                let aliased = inside
                    .or_else(|| {
                        c_alias
                            .then_some(def.declared_type.as_ref())
                            .flatten()
                            .and_then(|ty| self.type_of_path(r.0, def.parent, ty, true))
                            .filter(|t| *t != r && self.is_type_like(*t))
                    })
                    .or_else(|| {
                        py_alias
                            .then_some(def.value_path.as_ref())
                            .flatten()
                            .and_then(|v| self.type_of_path(r.0, def.parent, v, true))
                            .filter(|t| *t != r && self.def(*t).kind.is_class_like())
                    });
                if let Some(t) = aliased {
                    Some((self.specialization_for(t, &def.rare().alias_args), conf))
                } else if k.is_class_like() || k == DefKind::TypeAlias {
                    Some((r, conf))
                } else if k.is_callable()
                    && self.family[r.0] == Some(Family::Ecma)
                    && self.has_prototype_members(r)
                {
                    // `function Widget() {}` with `Widget.prototype.render =
                    // function …`: what `new Widget()` makes has those
                    Some((r, conf))
                } else if let Some((t, declared)) = k
                    .is_callable()
                    .then(|| {
                        self.go_explicit_result(f, d, r, path)
                            .or_else(|| self.ecma_overload_result(f, d, r, path))
                            .or_else(|| {
                                (self.family[r.0] == Some(Family::Ecma))
                                    .then(|| self.csharp_inferred_result(f, d, r, path))
                                    .flatten()
                            })
                            .or_else(|| self.return_type(r))
                    })
                    .flatten()
                {
                    // a call of a function whose result is a project type
                    Some((t, if declared { conf } else { Confidence::Inferred }))
                } else if k.is_callable() && path.len() >= 2 && self.returns_self_param(r) {
                    // `builder(x).tag(y)`: `tag` returns the builder it is called on
                    self.type_of_path_inner(f, d, &path[..path.len() - 1])
                } else if k.is_callable() && path.len() == 2 && is_factory(&def.name) {
                    // `Foo::new()`, `Foo.create()`: a type's own constructor
                    let owner = self.class_of(r.0, Some(r.1))?;
                    (self.def(owner).name == path[0]).then_some((owner, conf))
                } else if k == DefKind::Constructor {
                    self.class_of(r.0, Some(r.1)).map(|t| (t, conf))
                } else if k == DefKind::EnumMember && !*self.types_only.borrow() {
                    // `Path.method(.get)`: a case makes a value of its enum
                    def.parent
                        .map(|p| (r.0, p))
                        .filter(|e| self.def(*e).kind.is_class_like())
                        .map(|e| (e, conf))
                } else if k.is_state() && !*self.types_only.borrow() {
                    // a value that is a field or a variable (`guard let q =
                    // cat`): the type that holds, as surely as it is written
                    let written = def.declared_type.is_some();
                    self.held_type(r)
                        .map(|t| (t, if written { conf } else { Confidence::Inferred }))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// Whether a call's written type arguments are read for `c`'s language
    /// (C#, Java), so that a count of them says which callable is meant.
    fn writes_type_arguments(&self, c: DefRef) -> bool {
        use crate::lang::Lang;
        matches!(self.files.decl(c.0).lang(), Some(Lang::CSharp | Lang::Java | Lang::Kotlin))
    }

    /// Whether two callables take the same parameters as written: they
    /// differ in their type parameters alone (`Get(Request r)` beside
    /// `Get<T>(Request r)`).
    fn same_parameters(&self, a: DefRef, b: DefRef) -> bool {
        let (x, y) = (&self.def(a).plist, &self.def(b).plist);
        // (`IRequest<TResponse>` is not `IRequest`: the type as written,
        // type arguments and all)
        x.len() == y.len()
            && x.iter().zip(y).all(|(p, q)| {
                !p.written.is_empty() && p.written == q.written && p.variadic == q.variadic
            })
    }

    /// Whether `c` is a member of a C# 14 `extension(T x) { … }` block: the
    /// grammar reads the block as a constructor named `extension`, which the
    /// engine keeps as a scope only (`LanguageModule::scope_only`).
    fn in_extension_block(&self, c: DefRef) -> bool {
        self.def(c).parent.is_some_and(|p| {
            let block = &self.files.decl(c.0).defs()[p];
            block.block && block.name == "extension"
        })
    }

    /// Whether callable `c` can take the call `r` makes, and how well: `None`
    /// when the count of arguments, a name one is passed under or the type of
    /// one rules it out; else a score, higher for each argument whose type is
    /// the parameter's. What the facts do not say counts for nothing either
    /// way.
    fn fit(&self, f: usize, d: Option<usize>, c: DefRef, r: &RefFact) -> Option<i32> {
        let def = self.def(c);
        if self.family[c.0] == Some(Family::CSharp)
            && def.rare().receiver.is_none()
            && !r.context.starts_with("operator")
            && r.path.len() >= 2
        {
            let head = &r.path[0];
            let through_value =
                matches!(head.as_str(), "self" | "super") || self.is_local_name(f, d, head);
            let through_type = !through_value
                && matches!(self.resolve_name(f, d, head), Some(Target::Def(t)) if self.def(t).kind.is_class_like());
            if (through_value && def.is_static) || (through_type && !def.is_static) {
                return None;
            }
        }
        if !self.objc_message_fits(f, d, c, r) {
            return None;
        }
        if def.params.is_none() {
            return Some(0);
        }
        // a C# extension's first parameter is the receiver (a member of an
        // `extension(T x) { … }` block has it on the block)
        // (called as the static method it is, `Delim(source, ",")` or
        // `Ext.Delim(source, ",")`, the receiver is its first argument)
        let static_form = self.family[c.0] == Some(Family::CSharp)
            && def.rare().receiver.is_some()
            && r.kind == RefKind::Call
            && match r.path.as_slice() {
                [_] => true,
                [.., owner, _] => {
                    !self.is_local_name(f, d, owner)
                        && def.parent.is_some_and(|p| {
                            let holder = &self.files.decl(c.0).defs()[p];
                            holder.kind.is_class_like() && holder.name == *owner
                        })
                }
                [] => false,
            };
        let plist = match (&def.rare().receiver, self.family[c.0]) {
            (Some(_), Some(Family::CSharp))
                if !def.plist.is_empty() && !self.in_extension_block(c) && !static_form =>
            {
                &def.plist[1..]
            }
            _ => &def.plist[..],
        };
        // type arguments written at the call (`client.Get<User>(id)`) are
        // for a callable that declares as many type parameters; a call that
        // writes none says nothing (they may be inferred)
        if r.targs > 0
            && self.writes_type_arguments(c)
            && def.rare().type_params.len() != usize::from(r.targs)
        {
            return None;
        }
        let variadic = plist.iter().any(|x| x.variadic);
        // Java: a variable arity method is a fixed arity method of an array
        // in the first two phases (`m(null)` passes the array), and applies
        // with its arguments as the array's elements only in the third,
        // after every method the first two find (JLS 15.12.2.1–4)
        let java_lang = self.files.decl(c.0).lang() == Some(crate::lang::Lang::Java);
        let java_expanded = java_lang
            && variadic
            && !(r.args.is_some_and(|a| usize::from(a) == plist.len())
                && r.hints
                    .get(plist.len().wrapping_sub(1))
                    .is_some_and(|h| matches!(h.kind, crate::facts::Arg::Null)));
        // A C# method group converts to the delegate whose parameter list the
        // method matches; the delegate's return type does not select an overload.
        let custom_delegate;
        let target = if !r.rare().delegate_params.is_empty() {
            Some(r.rare().delegate_params.as_slice())
        } else if let Some(path) = &r.rare().delegate_type {
            let alias = self.type_of_path(f, d, path, true)?;
            let def = self.def(alias);
            if def.kind != DefKind::TypeAlias {
                return None;
            }
            custom_delegate = def
                .plist
                .iter()
                .map(|p| {
                    if p.ty.is_empty() {
                        vec![p.written.trim().trim_end_matches('?').to_string()]
                    } else {
                        p.ty.clone()
                    }
                })
                .collect::<Vec<_>>();
            Some(custom_delegate.as_slice())
        } else {
            None
        };
        if r.kind == RefKind::Indirect
            && self.family[c.0] == Some(Family::CSharp)
            && target.is_some_and(|given| {
                given.len() != plist.len()
                    || !given.iter().zip(plist).all(|(given, param)| {
                        let written = param.written.trim().trim_end_matches('?');
                        given.last().map(String::as_str).unwrap_or("")
                            == param.ty.last().map(String::as_str).unwrap_or(written)
                    })
            })
        {
            return None;
        }
        if let Some(a) = r.args.map(usize::from) {
            let required = plist.iter().filter(|x| !x.optional && !x.variadic).count();
            if (a > plist.len() && !variadic) || a < required {
                return None;
            }
        }
        // Swift passes labelled arguments in order; elsewhere a name ends
        // the positional ones
        let swift = self.family[c.0] == Some(Family::Swift);
        let (mut score, mut positional) = (0, true);
        // C++ `r.Get()`: a const object calls only a const member function,
        // another prefers the one that is not ([over.match.funcs])
        let cpp = self.files.decl(c.0).lang() == Some(Lang::Cpp);
        if cpp
            && r.path.len() == 2
            && def.parent.is_some_and(|p| self.files.decl(c.0).defs()[p].kind.is_class_like())
            && !def.is_static
        {
            if let Some(given) =
                self.cpp_given_type(f, d, &crate::facts::Arg::Path(vec![r.path[0].clone()]))
            {
                let constant = given.1.starts_with("const");
                if constant && !def.const_method {
                    return None;
                }
                if !constant && def.const_method {
                    score -= 1;
                }
            }
        }
        for (i, a) in r.hints.iter().enumerate() {
            let param = match &a.label {
                Some(l) => {
                    positional = swift;
                    let at = if swift { plist.get(i).filter(|x| x.name == *l) } else { None };
                    at.or_else(|| plist.iter().find(|x| x.name == *l))?
                }
                None if positional => match plist.get(i).or(plist.last().filter(|x| x.variadic)) {
                    // an unlabelled argument is not one Swift wants a label for
                    Some(x) if swift && x.name != "_" && !x.name.is_empty() => {
                        if !matches!(a.kind, crate::facts::Arg::Func) {
                            return None;
                        }
                        x
                    }
                    // (a closure for the parameter that asks for no label,
                    // before one a trailing closure could also stand for)
                    Some(x) if swift && matches!(a.kind, crate::facts::Arg::Func) => {
                        score += 1;
                        x
                    }
                    Some(x) => x,
                    None => continue,
                },
                None => continue,
            };
            if self.family[c.0] == Some(Family::CSharp) {
                match (a.passing.as_deref(), param.passing.as_deref()) {
                    (Some("ref"), Some("ref")) | (Some("in"), Some("in")) => score += 2,
                    (Some("ref" | "in"), _) => return None,
                    (None, Some("ref")) => return None,
                    (None, Some("in")) => score -= 1,
                    _ => {}
                }
            }
            // (C# `int`, `string`, `object` and Java's primitives are types
            // the path of a written type leaves empty: the written text is
            // the type)
            let written: Vec<String>;
            let w = param.written.trim().trim_end_matches('?');
            // An inferred type argument must satisfy the method's constraints.
            // Literal kinds settle the special `struct` / `class` constraints.
            if self.family[c.0] == Some(Family::CSharp) {
                if let Some(i) = def.rare().type_params.iter().position(|p| p == w) {
                    let has = |word: &str| {
                        def.rare().type_bounds.get(i).is_some_and(|b| {
                            b.as_ref().is_some_and(|p| p.last().is_some_and(|n| n == word))
                        }) || def.rare().type_bounds_all.get(i).is_some_and(|bs| {
                            bs.iter().any(|p| p.last().is_some_and(|n| n == word))
                        })
                    };
                    use crate::facts::Arg;
                    if (has("struct") && matches!(a.kind, Arg::Str | Arg::Null))
                        || (has("class") && matches!(a.kind, Arg::Int | Arg::Num | Arg::Bool))
                    {
                        return None;
                    }
                }
            }
            // Kotlin `fun <T : Number> write(x: T)`: a literal fits a type
            // parameter only where every bound the library defines takes it
            if self.files.decl(c.0).lang() == Some(Lang::Kotlin) && param.ty.len() == 1 {
                if let Some(i) = def.rare().type_params.iter().position(|p| *p == param.ty[0]) {
                    use crate::facts::Arg;
                    let takes: &[&str] = match a.kind {
                        Arg::Str => &["CharSequence", "String", "Comparable", "Any"],
                        Arg::Int => {
                            &["Number", "Int", "Long", "Short", "Byte", "Comparable", "Any"]
                        }
                        Arg::Num => &["Number", "Double", "Float", "Comparable", "Any"],
                        Arg::Bool => &["Boolean", "Comparable", "Any"],
                        Arg::Char => &["Char", "Comparable", "Any"],
                        _ => &[],
                    };
                    let known = [
                        "CharSequence",
                        "String",
                        "Comparable",
                        "Any",
                        "Number",
                        "Int",
                        "Long",
                        "Short",
                        "Byte",
                        "Double",
                        "Float",
                        "Boolean",
                        "Char",
                    ];
                    let bounds = def.rare().type_bounds_all.get(i).cloned().unwrap_or_default();
                    let out = !takes.is_empty()
                        && bounds.iter().any(|b| {
                            b.len() == 1
                                && known.contains(&b[0].as_str())
                                && !takes.contains(&b[0].as_str())
                        });
                    if out {
                        return None;
                    }
                }
            }
            // (only for a literal: a C# type of the project can convert to a
            // predefined one through an `implicit operator`)
            let literal = !matches!(a.kind, crate::facts::Arg::Path(_));
            let element;
            let ty = if java_lang && param.variadic {
                // (each argument an element, or `null` the array itself)
                element = if java_expanded {
                    param.elem.clone().unwrap_or_else(|| {
                        let bare = param.written.trim_end_matches("[]");
                        if bare.is_empty() {
                            Vec::new()
                        } else {
                            vec![bare.to_string()]
                        }
                    })
                } else {
                    vec![param.written.clone()]
                };
                &element
            } else if self.family[c.0] == Some(Family::CSharp)
                && param.variadic
                && r.args.is_some_and(|n| usize::from(n) != plist.len())
                && param.elem.is_some()
            {
                // In expanded form each argument converts to the params
                // array's element type, not to the array itself.
                element = param.elem.clone().unwrap_or_default();
                &element
            } else if (literal
                || (self.family[c.0] == Some(Family::C) && primitive(w).is_some())
                || (self.files.decl(c.0).lang() == Some(crate::lang::Lang::Java)
                    && java_primitive(w).is_some()))
                && (matches!(self.family[c.0], Some(Family::CSharp | Family::C))
                    || self.files.decl(c.0).lang() == Some(crate::lang::Lang::Java))
                && param.ty.is_empty()
                && !w.is_empty()
                && w.chars().all(char::is_alphanumeric)
            {
                written = vec![w.to_string()];
                &written
            } else if matches!(a.kind, crate::facts::Arg::JavaLambda(..)) && !w.is_empty() {
                // (Java: the interface a lambda is passed for, by the name
                // written: the path of `Supplier<String>` is its argument's)
                written = vec![w.split('<').next().unwrap_or(w).trim().to_string()];
                &written
            } else {
                &param.ty
            };
            // C# `r.Apply(x => x + 1)`: a lambda fits only a delegate of as
            // many parameters (the standard's 10.7.1)
            if let crate::facts::Arg::Lambda(k) = &a.kind {
                if let Some(n) = crate::refs::csharp_delegate_arity(&param.written) {
                    if n != usize::from(*k) {
                        return None;
                    }
                    score += 1;
                }
            }
            // Kotlin: a lambda fits a function type of as many parameters;
            // a literal has no implicit conversion and ranks its types
            if self.files.decl(c.0).lang() == Some(crate::lang::Lang::Kotlin) {
                if let crate::facts::Arg::Lambda(k) = &a.kind {
                    if let Some(ps) = crate::refs::kotlin_function_type_params(&param.written) {
                        if ps.len() != usize::from(*k) {
                            return None;
                        }
                        score += 1;
                    }
                }
                if literal && ty.len() == 1 {
                    if let Some(rank) = kotlin_literal_rank(&a.kind, &ty[0]) {
                        score += rank?;
                        continue;
                    }
                }
            }
            // C++: the implicit conversion sequence of a built-in type, a
            // pointer or a reference to the parameter, ranked as
            // [over.ics.rank] ranks them (identity, qualification,
            // promotion, conversion; a pointer to bool last)
            if cpp {
                // (an ellipsis conversion is worse than any other, [over.ics.rank])
                if param.variadic && param.name == "..." {
                    score -= 100;
                    continue;
                }
                if let (Some(pt), Some(given)) =
                    (param.cpp_type.as_deref(), self.cpp_given_type(f, d, &a.kind))
                {
                    match cpp_conversion_rank(&given, pt) {
                        CppRank::Fits(x) => {
                            score += x;
                            continue;
                        }
                        CppRank::No => return None,
                        CppRank::Unknown => {
                            // a derived class (a pointer or reference to
                            // one) to a base: the nearer base is the better
                            // conversion ([over.ics.rank] 4.4)
                            if let Some(dist) = self.cpp_base_distance(f, d, c, &given, pt) {
                                score += 39 - dist.min(8) as i32;
                                continue;
                            }
                        }
                    }
                }
            }
            score += self.arg_fits(f, d, c, &a.kind, ty)?;
            // an argument that is a parameter of the caller, declared with the
            // very type this parameter is written with (type arguments and
            // all), is an identity conversion: the better one (C# §12.6.4.5;
            // `GetPopulateArray(getFormattables, …)` with `Func<object,
            // IEnumerable<IFormattable>> getFormattables` beside an overload
            // taking `Func<object, IEnumerable<IConvertible>>`)
            if let crate::facts::Arg::Path(path) = &a.kind {
                if let ([name], Some(di)) = (path.as_slice(), d) {
                    let norm = |t: &str| -> String {
                        t.chars().filter(|ch| !ch.is_whitespace()).collect::<String>()
                    };
                    let theirs = norm(param.written.trim_end_matches('?'));
                    let given = self.files.decl(f).defs()[di]
                        .plist
                        .iter()
                        .find(|x| x.name == *name)
                        .map(|x| norm(x.written.trim_end_matches('?')));
                    if !theirs.is_empty() && given.as_deref() == Some(theirs.as_str()) {
                        score += 2;
                    }
                    // (a caller's parameter of a predefined type, `object obj`,
                    // converts to no class of the project without a cast,
                    // unless that class declares the conversion: `base.Equals(obj)`
                    // beside `Equals(Error other)`)
                    if self.family[c.0] == Some(Family::CSharp)
                        && given.as_deref().is_some_and(|g| CSHARP_PREDEFINED.contains(&g))
                        && !param.ty.is_empty()
                        && !def.rare().type_params.iter().any(|t| t == w)
                    {
                        let to = self.type_of_path(c.0, Some(c.1), &param.ty, true).filter(|t| {
                            matches!(self.def(*t).kind, DefKind::Class | DefKind::Struct)
                        });
                        if let Some(t) = to {
                            let name = format!("operator {}", self.def(t).name);
                            if self.members(t, &name).is_empty() {
                                return None;
                            }
                        }
                    }
                    if self.family[c.0] == Some(Family::CSharp) {
                        // (`object` and a type parameter take any argument:
                        // a reference conversion, or boxing, §10.2.8–9)
                        if let (Some(g), Some(p)) = (
                            given.as_deref().and_then(primitive),
                            primitive(w).filter(|p| *p != Prim::Any),
                        ) {
                            if g != p {
                                return None;
                            }
                            if g == Prim::Num {
                                score += 1;
                            }
                        }
                    }
                }
            }
        }
        // a `params` member applicable only in its expanded form is worse than
        // one applicable in its normal form (C# §12.6.4.3)
        if java_expanded {
            score -= 100;
        } else if variadic && r.args.is_some_and(|a| usize::from(a) != plist.len()) {
            score -= 1;
        }
        Some(score)
    }

    /// One argument against one parameter's written type.
    fn arg_fits(
        &self,
        f: usize,
        d: Option<usize>,
        c: DefRef,
        arg: &crate::facts::Arg,
        ty: &[String],
    ) -> Option<i32> {
        use crate::facts::Arg;
        let Some(name) = ty.last() else { return Some(0) };
        let prim = primitive(name);
        // a literal is no instance of a class of the project where nothing
        // converts one implicitly
        let strict = matches!(self.family[c.0], Some(Family::Jvm | Family::CSharp));
        let java = self.files.decl(c.0).lang() == Some(crate::lang::Lang::Java);
        // (a type parameter of the method or its class: any argument)
        let type_param = || {
            self.def(c).rare().type_params.iter().any(|t| t == name)
                || self
                    .class_of(c.0, self.def(c).parent)
                    .is_some_and(|k| self.def(k).rare().type_params.iter().any(|t| t == name))
        };
        // A C# type parameter inferred from a literal denotes that literal's
        // type: the identity conversion beats boxing it to `object`.
        if self.family[c.0] == Some(Family::CSharp)
            && type_param()
            && matches!(arg, Arg::Str | Arg::Char | Arg::Int | Arg::Num | Arg::Bool)
            && !self.overloads(c).iter().any(|other| {
                self.def(*other).rare().type_params.is_empty()
                    && self.def(*other).plist.iter().any(|p| {
                        let w = p.written.trim().trim_end_matches('?');
                        matches!(
                            (arg, w),
                            (Arg::Str | Arg::Char, "string" | "char")
                                | (Arg::Int, "int")
                                | (Arg::Num, "double")
                                | (Arg::Bool, "bool")
                        )
                    })
            })
        {
            return Some(1);
        }
        let literal = |want: Prim| match prim {
            Some(p) if p == want => Some(1),
            Some(Prim::Any) => Some(0),
            Some(_) => None,
            None if strict && self.param_type(c, ty).is_some() => None,
            // Java: a literal is a `String`, a boxed number or a `Boolean`,
            // final classes of the platform: no other library type is one
            None if java && !type_param() => None,
            None => Some(0),
        };
        // Java: a number or a flag fits a primitive parameter without boxing,
        // which phase 1 of overload resolution takes first (JLS 15.12.2.2);
        // of the primitives an integer literal widens to, the narrowest is
        // the most specific (15.12.2.5: int <: long <: float <: double)
        let unboxed = java
            && matches!(
                name.as_str(),
                "int" | "long" | "short" | "byte" | "double" | "float" | "char" | "boolean"
            );
        let widening = |n: &str| match n {
            "int" => 4,
            "long" => 3,
            "float" => 2,
            "double" => 1,
            _ => 0,
        };
        match arg {
            // (C++: a string literal is a `const char*` exactly, a
            // `std::string` through a user-defined conversion)
            Arg::Str if self.family[c.0] == Some(Family::C) => {
                literal(Prim::Str).map(|x| x + i32::from(name == "char"))
            }
            // Java: a string literal is a `String`, never a `char` or a
            // `Character` (JLS 3.10.5); a character literal a `char`, boxed
            // to `Character` and widened to `int` and on (5.1.2, 5.1.7)
            Arg::Str if java && matches!(name.as_str(), "char" | "Character") => None,
            Arg::Str => literal(Prim::Str),
            Arg::Char if java => match name.as_str() {
                "char" => Some(3),
                "Character" => Some(2),
                "int" | "long" | "float" | "double" => Some(0),
                "String" | "CharSequence" | "StringBuilder" => None,
                _ => literal(Prim::Str),
            },
            Arg::Char => literal(Prim::Str),
            Arg::Num if self.family[c.0] == Some(Family::CSharp) => literal(Prim::Num)
                .map(|x| x + if name == "double" { 2 } else { i32::from(name == "float") }),
            Arg::Num => literal(Prim::Num).map(|x| x + i32::from(unboxed)),
            Arg::Int if java && matches!(name.as_str(), "short" | "byte" | "char") => None,
            // (C++: an `int` parameter is an exact match, any other numeric
            // type a conversion, [over.ics.rank])
            Arg::Int if self.family[c.0] == Some(Family::C) => {
                literal(Prim::Num).map(|x| x + if name == "int" { 2 } else { 0 })
            }
            Arg::Int if self.family[c.0] == Some(Family::CSharp) => literal(Prim::Num)
                .map(|x| x + if name == "int" { 2 } else { i32::from(name == "long") }),
            Arg::Int => {
                literal(Prim::Num).map(|x| x + if unboxed { 1 + widening(name) } else { 0 })
            }
            Arg::Bool => literal(Prim::Bool).map(|x| x + i32::from(unboxed)),
            // (Java: a class literal is a `Class`, which is a `Type`: the
            // parameter written `Class<T>` is the more specific, 15.12.2.5)
            Arg::Class => literal(Prim::Class).map(|x| x + i32::from(java && name == "Class")),
            // a lambda is something to call: no string, number, flag or
            // class (it may be an interface of one method, which a class of
            // the project can be)
            // (Java: a lambda fits a functional interface whose one method
            // takes as many parameters and gives what the body can; of a
            // body that is either, the one that gives a value is the more
            // specific, JLS 15.12.2.5)
            Arg::JavaLambda(n, shape) => self.java_lambda_fit(c, ty, *n, *shape),
            Arg::Func | Arg::Lambda(_) => match prim {
                Some(Prim::Func) => Some(1),
                // a name the project gives a type (`typealias Validation =
                // (…) -> Result`): what a lambda is passed for
                None if self
                    .type_of_path(c.0, self.def(c).parent, ty, true)
                    .is_some_and(|t| self.def(t).kind == DefKind::TypeAlias) =>
                {
                    Some(1)
                }
                Some(Prim::Any) | None => Some(0),
                Some(_) => None,
            },
            Arg::Null
                if self.family[c.0] == Some(Family::CSharp)
                    && matches!(prim, Some(Prim::Num | Prim::Bool)) =>
            {
                None
            }
            // (Java: `null` is no primitive, and of the references it is
            // passed as the most specific is taken, a type of the project
            // over `Object`, JLS 15.12.2.5)
            Arg::Null if java => {
                if matches!(
                    name.as_str(),
                    "int" | "long" | "short" | "byte" | "double" | "float" | "char" | "boolean"
                ) {
                    None
                } else if name == "Object" || type_param() {
                    Some(0)
                } else {
                    Some(1)
                }
            }
            Arg::Unknown | Arg::Null => Some(0),
            // (Java: a `double` / `float` / `long` literal, a primitive cast)
            Arg::Written(w) if java => {
                self.java_library_arg(f, d, c, &[], Some(w), ty).unwrap_or(Some(0))
            }
            Arg::Written(_) => Some(0),
            // `.status(301)`: a static member of the parameter's type. A
            // type that has it is the one meant; one that has none is not,
            // unless it is a protocol (its conforming types add their own)
            Arg::Implicit(member) => match self.param_type(c, ty) {
                Some(pt) if self.class_member(pt, member, 4).is_some() => Some(2),
                Some(pt) if self.def(pt).kind == DefKind::Interface => Some(0),
                Some(_) => None,
                None => Some(0),
            },
            Arg::Path(path) => {
                let at = if path.len() == 1 && path[0] == "self" {
                    // `this` in a lambda with a receiver is the receiver
                    let recv = *self.recv.borrow();
                    recv.and_then(|(_, i)| self.receiver_type(f, d, i))
                        .map(|(t, _)| t)
                        .or_else(|| self.class_of(f, d))
                } else {
                    self.value_type_of(f, d, path)
                };
                // a field, a property or a constant: the type it is declared
                // with, or its value's
                let held = if at.is_none() { self.state_of(f, d, path) } else { None };
                let at = at.or_else(|| held.and_then(|p| self.held_type(p)));
                // (Java: a JDK generic's member, `Map.Entry<String, Elem>
                // .getValue()`, gives the project type it is written with)
                let generic =
                    if java && at.is_none() { self.java_generic_result(f, d, path) } else { None };
                let at = at.or_else(|| {
                    generic
                        .as_ref()
                        .and_then(|t| self.type_of_path(f, d, t, true))
                        .filter(|t| self.is_type_like(*t))
                });
                let Some(at) = at else {
                    // no type of the project: the type the source writes for
                    // the name still says a string from a number, and whether
                    // it is the parameter's own
                    let written = (path.len() == 1)
                        .then(|| self.local_written_type(f, d, &path[0]))
                        .flatten()
                        .or_else(|| held.and_then(|p| self.written_field_type(p)));
                    // (a primitive local, `boolean b`, whose written type the
                    // path leaves empty)
                    let written = written.or_else(|| {
                        ((java || self.family[c.0] == Some(Family::CSharp)) && path.len() == 1)
                            .then(|| self.local_written_head(f, d, &path[0]).map(str::to_string))
                            .flatten()
                    });
                    // (Java: a JDK method of a fixed result type called on a
                    // value the project does not type, `o.isPresent()`; a
                    // JDK class's constant or static method, `Double.NaN`,
                    // `String.valueOf(x)`; a JDK method whose result its
                    // receiver's written type fixes, `OptionalLong.orElse`)
                    // (Java: an element of an array of a primitive, `vs[i]`;
                    // a JDK generic's member, `Map<K, String>.get` a `String`;
                    // the result a project method writes, `Number`)
                    let written = written.or_else(|| {
                        if !java || path.len() != 2 {
                            return None;
                        }
                        if path[1] == crate::refs::ELEMENT {
                            return self
                                .local_written_head(f, d, &path[0])?
                                .strip_suffix("[]")
                                .map(str::to_string);
                        }
                        generic.as_ref().and_then(|t| t.last().cloned())
                    });
                    let written = written.or_else(|| {
                        if !java || path.len() < 2 {
                            return None;
                        }
                        let recv = self.recv.replace(None);
                        let calling = self.calling.replace(true);
                        let found = self.resolve_path(f, d, path, false);
                        *self.calling.borrow_mut() = calling;
                        *self.recv.borrow_mut() = recv;
                        match found {
                            Some((Target::Def(p), _)) if self.def(p).kind.is_callable() => {
                                let w = self.def(p).written_head.as_deref()?;
                                let head = w.split('<').next().unwrap_or(w).trim();
                                // (a type parameter of the method or its class
                                // can be any type)
                                let own = self.def(p).rare().type_params.iter().any(|t| t == head)
                                    || self.class_of(p.0, self.def(p).parent).is_some_and(|k| {
                                        self.def(k).rare().type_params.iter().any(|t| t == head)
                                    });
                                (!head.is_empty() && !own).then(|| head.to_string())
                            }
                            _ => None,
                        }
                    });
                    let written = written.or_else(|| {
                        if !java || path.len() < 2 || self.names_project_callable(f, d, path) {
                            return None;
                        }
                        let member = path.last()?.as_str();
                        let head = path[0].as_str();
                        let jdk_class = head.chars().next().is_some_and(char::is_uppercase)
                            && self.type_of_path(f, d, &path[..1], true).is_none()
                            && !path.iter().any(|s| s.starts_with('['));
                        if jdk_class {
                            if let Some(t) = java_library_static(head, member) {
                                return Some(t.to_string());
                            }
                        }
                        if path.len() == 2 {
                            let recv = self.local_written_type(f, d, head).or_else(|| {
                                self.state_of(f, d, &path[..1])
                                    .and_then(|p| self.written_field_type(p))
                            });
                            if let Some(t) = recv.and_then(|r| java_library_member(&r, member)) {
                                return Some(t.to_string());
                            }
                        }
                        java_library_result(member).map(str::to_string).or_else(|| {
                            // any other JDK class's static method gives a value
                            // of no type of the project (but what gives its
                            // argument back, `Objects.requireNonNull(x)`)
                            (jdk_class && !JAVA_IDENTITY_STATICS.contains(&member))
                                .then(|| JDK_VALUE.to_string())
                        })
                    });
                    if java {
                        if let Some(fits) =
                            self.java_library_arg(f, d, c, path, written.as_deref(), ty)
                        {
                            return fits;
                        }
                    }
                    return match written {
                        Some(w) if w.eq_ignore_ascii_case(name) => Some(1),
                        Some(w) => match (primitive(&w), prim) {
                            (Some(Prim::Any), _) | (_, Some(Prim::Any)) | (None, _) => Some(0),
                            (Some(a), Some(b)) if a == b => Some(1),
                            (Some(_), Some(_)) => None,
                            (Some(_), None) if strict && self.param_type(c, ty).is_some() => None,
                            (Some(_), None) => Some(0),
                        },
                        None => Some(0),
                    };
                };
                // (a parameter whose written type the project defines is that
                // type, whatever its name: an `enum Type` is no `Class`)
                let prim = prim.filter(|_| self.param_type(c, ty).is_none());
                match prim {
                    Some(Prim::Any) => Some(0),
                    // an object of the project is no string, number or flag
                    Some(_) => None,
                    None => match self.param_type(c, ty) {
                        // (the parameter's very type over one of its bases:
                        // `request(_: Endpoint)` over `request(_: any
                        // URLConvertible)` for an `Endpoint`)
                        Some(pt) if pt == at => Some(3),
                        Some(pt) if self.is_a(at, pt, 6) => Some(
                            2 + if self.family[c.0] == Some(Family::CSharp) {
                                self.type_depth(pt, 6)
                            } else {
                                0
                            },
                        ),
                        // not one of its bases: no fit, where a type's
                        // bases are all written on it. A Swift protocol can
                        // be conformed to in an extension elsewhere, and a
                        // C++ class converts through a constructor
                        Some(pt) if self.bases_are_written(pt) => None,
                        Some(_) | None => Some(0),
                    },
                }
            }
        }
    }

    /// Java: an argument of a type the project does not define, against one
    /// parameter, where the source writes that type: a cast (`(String) x`,
    /// the path of its type), a construction (`new StringReader(s)`, the
    /// type and `()`) or a local, parameter or field declared with it.
    /// That very type is the better fit; a type of the project is none (a
    /// library's class names no base of the project, JLS 8.1.4); a string
    /// and a character are not one another. `None` where the source does
    /// not write the type.
    fn java_library_arg(
        &self,
        f: usize,
        d: Option<usize>,
        c: DefRef,
        path: &[String],
        written: Option<&str>,
        ty: &[String],
    ) -> Option<Option<i32>> {
        let name = ty.last()?;
        let capital = |s: &str| s.chars().next().is_some_and(char::is_uppercase);
        let named = match path {
            [t] if capital(t) && written.is_none() => t.as_str(),
            [t, call] if call == crate::refs::UNKNOWN && capital(t) => t.as_str(),
            _ => written?,
        };
        // (a type of the project, or a type parameter: the walk's to type)
        if self.type_of_path(f, d, &[named.to_string()], true).is_some()
            || primitive(named) == Some(Prim::Any)
        {
            return None;
        }
        // A primitive or boxed value, by the phases of JLS 15.12.2: what
        // applies by identity, widening or subtyping (phase 1) before what
        // needs boxing or unboxing (phase 2), and of widenings the nearest
        // (15.12.2.5: int <: long <: float <: double)
        if let Some(score) = java_primitive_fit(named, name) {
            return Some(score);
        }
        let stringy = |n: &str| matches!(n, "String" | "CharSequence");
        let chary = |n: &str| matches!(n, "char" | "Character");
        // a JDK type whose supertypes this knows: one of them takes it (the
        // nearer the better), another JDK type does not
        if let Some(supers) = java_jdk_supertypes(named) {
            if named != name.as_str() && self.param_type(c, ty).is_none() && !type_param_named(name)
            {
                return Some(
                    supers
                        .iter()
                        .position(|s| s == name)
                        .map(|i| 1 - i32::from(i > 0))
                        .or_else(|| (name == "Object").then_some(0))
                        .or_else(|| (!is_known_jdk(name)).then_some(0)),
                );
            }
        }
        Some(if named == name.as_str() {
            Some(2)
        } else if (stringy(named) && chary(name))
            || (chary(named) && stringy(name))
            || self.param_type(c, ty).is_some()
        {
            None
        } else {
            match (primitive(named), primitive(name)) {
                (Some(a), Some(b)) if a != b && a != Prim::Any && b != Prim::Any => None,
                _ => Some(0),
            }
        })
    }

    /// Java: the type argument a JDK generic's member gives, for a receiver
    /// written with it (`names.get(k)` of `Map<K, String> names`: `String`;
    /// `it.next()` of `Iterator<?> it`: `Object`), `None` where the type
    /// argument is a type parameter or the member is not one this knows.
    fn java_generic_result(
        &self,
        f: usize,
        d: Option<usize>,
        path: &[String],
    ) -> Option<Vec<String>> {
        let [recv, member] = path else { return None };
        let defs = &self.files.decl(f).defs();
        let mut local = None;
        let mut cur = d;
        while let Some(x) = cur {
            if let Some(&li) = self.local_index(&(f, x, &recv[..])) {
                local = Some(li);
                break;
            }
            cur = defs[x].parent;
        }
        let (head, targs) = if let Some(li) = local {
            let l = self.local_at(f, li);
            if !l.declared {
                return None;
            }
            (l.path.last()?.clone(), l.rare().targs.clone())
        } else {
            let p = self.state_of(f, d, std::slice::from_ref(recv))?;
            let def = self.def(p);
            (def.declared_type.as_ref()?.last()?.clone(), def.rare().targs.clone())
        };
        // (a type of the project of that name is no JDK generic)
        if self.type_of_path(f, d, std::slice::from_ref(&head), true).is_some() {
            return None;
        }
        let i = java_generic_member(&head, member)?;
        if targs.is_empty() {
            // a raw type or `?`: an `Object`
            return Some(vec!["Object".to_string()]);
        }
        let t = targs.get(i)?;
        // (a type parameter of what is around says nothing)
        let name = t.last()?;
        let type_param = |x: Option<usize>| {
            let mut cur = x;
            while let Some(k) = cur {
                if defs[k].rare().type_params.iter().any(|p| p == name) {
                    return true;
                }
                cur = defs[k].parent;
            }
            false
        };
        (!type_param(d)).then(|| t.clone())
    }

    /// Java: how a lambda of `n` parameters and body `shape` fits a parameter
    /// written `ty`: the functional interface's one method (a JDK one this
    /// knows, or the project's) must take `n` and give what the body can.
    fn java_lambda_fit(&self, c: DefRef, ty: &[String], n: u8, shape: u8) -> Option<i32> {
        use crate::facts::{JAVA_LAMBDA_EITHER, JAVA_LAMBDA_VALUE, JAVA_LAMBDA_VOID};
        let name = ty.last()?;
        // (arity, gives a value) of the one method
        let sam = match self.param_type(c, ty) {
            Some(t) if self.def(t).kind == DefKind::Interface => {
                let methods: Vec<&Def> = self.children[t.0]
                    .get(&t.1)
                    .into_iter()
                    .flat_map(|m| m.values())
                    .flatten()
                    .map(|&i| self.def((t.0, i)))
                    .filter(|d| d.kind.is_callable())
                    .collect();
                match methods.as_slice() {
                    [m] => Some((
                        u8::try_from(m.plist.len()).ok()?,
                        m.written_head.as_deref().is_some_and(|w| w.trim() != "void"),
                    )),
                    _ => None,
                }
            }
            Some(_) => return None,
            None => java_jdk_functional(name),
        };
        let Some((arity, value)) = sam else {
            // a type this does not know: no reason against it
            return if primitive(name).is_some_and(|p| p != Prim::Func && p != Prim::Any) {
                None
            } else {
                Some(0)
            };
        };
        if arity != n {
            return None;
        }
        match (shape, value) {
            (JAVA_LAMBDA_VOID, true) | (JAVA_LAMBDA_VALUE, false) => None,
            (JAVA_LAMBDA_EITHER, true) => Some(2),
            _ => Some(1),
        }
    }

    /// Whether a call the arguments rule `m` out for is a library's: a typed
    /// language (Java, Kotlin, C#), and the class `m` is a member of, or a
    /// base of it, has a base the project does not define.
    fn library_overload_meant(&self, f: usize, d: Option<usize>, m: DefRef, r: &RefFact) -> bool {
        // (only a call written as one: an operator, indexer or a call the
        // language makes, `Add` of a collection initializer, has arguments
        // of its own reading)
        if !matches!(self.family[m.0], Some(Family::Jvm | Family::CSharp))
            || r.args.is_none()
            || r.context != "call"
            || self.fit(f, d, m, r).is_some()
        {
            return false;
        }
        let Some(owner) = self.class_of(m.0, self.def(m).parent) else { return false };
        let mut level = vec![owner];
        let mut seen = HashSet::new();
        for _ in 0..6 {
            level.retain(|c| seen.insert(*c));
            if level.is_empty() {
                return false;
            }
            if level.iter().any(|c| self.implements_library_type(*c)) {
                return true;
            }
            level = level.iter().flat_map(|c| self.bases(*c)).collect();
        }
        false
    }

    /// Whether a path names a callable of the project (its own `size()`,
    /// whatever its result): then no library's result is read for it.
    fn names_project_callable(&self, f: usize, d: Option<usize>, path: &[String]) -> bool {
        let recv = self.recv.replace(None);
        let calling = self.calling.replace(true);
        let found = self.resolve_path(f, d, path, false);
        *self.calling.borrow_mut() = calling;
        *self.recv.borrow_mut() = recv;
        matches!(found, Some((Target::Def(p), _)) if self.def(p).kind.is_callable())
    }

    /// The field, property, variable or constant a path names, if it names one.
    fn state_of(&self, f: usize, d: Option<usize>, path: &[String]) -> Option<DefRef> {
        if path.iter().any(|s| s == "()") {
            return None;
        }
        let recv = self.recv.replace(None);
        let calling = self.calling.replace(false);
        let found = self.resolve_path(f, d, path, true);
        *self.calling.borrow_mut() = calling;
        *self.recv.borrow_mut() = recv;
        match found {
            Some((Target::Def(p), _)) if self.def(p).kind.is_state() => Some(p),
            _ => None,
        }
    }

    /// The project type a field, property or constant holds.
    fn held_type(&self, p: DefRef) -> Option<DefRef> {
        let def = self.def(p);
        let declared = def
            .declared_type
            .as_ref()
            .and_then(|ty| self.type_of_path(p.0, def.parent, ty, true))
            .filter(|t| self.is_type_like(*t));
        // (Kotlin: a type written is the property's type, never its value's:
        // `val x: Any = Repo()` is an Any)
        if declared.is_none()
            && def.declared_type.is_some()
            && self.files.decl(p.0).lang() == Some(Lang::Kotlin)
        {
            return None;
        }
        declared.or_else(|| {
            self.class_of(p.0, def.parent)
                .and_then(|owner| self.field_type(owner, &def.name, 3))
                .or_else(|| self.state_type(p))
                .map(|(t, _)| t)
        })
    }

    /// The type a field is declared with, as written (`String`, `Int`).
    fn written_field_type(&self, p: DefRef) -> Option<String> {
        self.def(p).declared_type.as_ref()?.last().cloned()
    }

    /// The project type a parameter of `c` is written with.
    fn param_type(&self, c: DefRef, ty: &[String]) -> Option<DefRef> {
        self.type_of_path(c.0, self.def(c).parent, ty, true).filter(|t| self.is_type_like(*t))
    }

    /// Whether every type that is a `base` says so where it is declared, so
    /// that one that does not is not one.
    fn bases_are_written(&self, base: DefRef) -> bool {
        match self.family[base.0] {
            Some(Family::Jvm | Family::CSharp) => true,
            Some(Family::Swift) => self.def(base).kind != DefKind::Interface,
            _ => false,
        }
    }

    /// Whether type `t` has `base` among its bases.
    /// The least upper bound of the types of a value's branches: the
    /// nearest type of the first that every other is (a class's nearest
    /// supertype first, breadth first).
    fn lub_of(&self, f: usize, d: Option<usize>, branches: &[Vec<String>]) -> Option<DefRef> {
        let typed = branches.iter().map(|b| {
            self.type_of_path(f, d, b, false).filter(|t| self.def(*t).kind.is_class_like())
        });
        // (Python `cache or Cache()`, `a if c else b`: nothing types an
        // operand that is a plain parameter, and it rules nothing out)
        let types: Vec<DefRef> = if self.family[f] == Some(Family::Python) {
            typed.flatten().collect()
        } else {
            typed.collect::<Option<_>>()?
        };
        let (first, others) = types.split_first()?;
        let mut queue = std::collections::VecDeque::from([*first]);
        let mut seen = vec![*first];
        while let Some(c) = queue.pop_front() {
            if others.iter().all(|o| *o == c || self.is_a(*o, c, 6)) {
                return Some(c);
            }
            for b in self.bases(c) {
                if !seen.contains(&b) && seen.len() < 32 {
                    seen.push(b);
                    queue.push_back(b);
                }
            }
        }
        None
    }

    fn is_a(&self, t: DefRef, base: DefRef, depth: usize) -> bool {
        depth > 0 && self.bases(t).into_iter().any(|b| b == base || self.is_a(b, base, depth - 1))
    }

    /// A rough inheritance depth for overload conversion targets: with the
    /// same argument, the more derived applicable parameter is better.
    fn type_depth(&self, t: DefRef, depth: usize) -> i32 {
        if depth == 0 {
            return 0;
        }
        self.bases(t).into_iter().map(|b| 1 + self.type_depth(b, depth - 1)).max().unwrap_or(0)
    }

    /// Whether no type of the family answers to `name` but by one method:
    /// no property or field of that name (Swift `var status`, Ruby
    /// `@status`), and no attribute declared without a `def` (Ruby
    /// `attr_reader :status`, `Struct.new(:status)`).
    fn sole_holder(&self, fam: Family, name: &str) -> bool {
        // nor a name the language's own strings, arrays and hashes answer to
        let core = match fam {
            Family::Ruby => RUBY_CORE_METHODS,
            Family::Swift => SWIFT_CORE_METHODS,
            _ => &[],
        };
        if core.contains(&name) || self.attrs.contains(&(fam, name.to_string())) {
            return false;
        }
        !self
            .by_name
            .get(name)
            .into_iter()
            .flatten()
            .any(|r| self.family[r.0] == Some(fam) && self.def(*r).kind.is_state())
    }

    /// The candidates that fit best; of those, the ones not marked deprecated
    /// when some are not (a deprecated overload is kept for old callers).
    fn top_fits(&self, fits: &[(DefRef, i32)]) -> Vec<DefRef> {
        let top = fits.iter().map(|(_, s)| *s).max();
        let best: Vec<DefRef> =
            fits.iter().filter(|(_, s)| Some(*s) == top).map(|(c, _)| *c).collect();
        let current: Vec<DefRef> = best.iter().copied().filter(|c| !self.deprecated(*c)).collect();
        if current.is_empty() {
            best
        } else {
            current
        }
    }

    /// Of candidates that fit alike, those that take exactly the arguments
    /// passed, before those that need a default or a vararg to.
    fn exact_first(&self, best: Vec<DefRef>, r: &RefFact) -> Vec<DefRef> {
        let Some(a) = r.args.map(usize::from) else { return best };
        let exact: Vec<DefRef> = best
            .iter()
            .copied()
            .filter(|c| {
                let pl = &self.def(*c).plist;
                self.def(*c).params.is_some() && pl.len() == a && !pl.iter().any(|x| x.variadic)
            })
            .collect();
        if exact.is_empty() {
            best
        } else {
            exact
        }
    }

    /// Whether functions are assigned to the function `c` as its members in
    /// its file (an ES5 constructor's `prototype`, see `assigned_member`).
    fn has_prototype_members(&self, c: DefRef) -> bool {
        let name = self.def(c).name.as_str();
        self.def(c).rare().object.is_none()
            && self
                .files
                .decl(c.0)
                .defs()
                .iter()
                .any(|x| x.kind.is_callable() && x.rare().object.as_deref() == Some(name))
    }

    /// Whether a Python method is a `@property` (or `@cached_property`).
    fn is_property(&self, c: DefRef) -> bool {
        self.files.decl(c.0).decl_refs().any(|r| {
            r.from_def == Some(c.1)
                && r.kind == RefKind::Decorator
                && r.path
                    .last()
                    .is_some_and(|n| matches!(n.as_str(), "property" | "cached_property"))
        })
    }

    /// Whether a definition carries `@Deprecated` / `[Obsolete]` / `#[deprecated]`.
    fn deprecated(&self, c: DefRef) -> bool {
        self.files.decl(c.0).decl_refs().any(|r| {
            r.from_def == Some(c.1)
                && r.kind == RefKind::Decorator
                && r.path
                    .iter()
                    .any(|n| matches!(n.as_str(), "Deprecated" | "Obsolete" | "deprecated"))
        })
    }

    /// The callables written beside `m` under its name: its overloads.
    fn overloads(&self, m: DefRef) -> Vec<DefRef> {
        let d = self.def(m);
        let named = match d.parent {
            Some(par) => self.children[m.0].get(&par).and_then(|x| x.get(&d.name)),
            None => self.top[m.0].get(&d.name),
        };
        let mut out: Vec<DefRef> = named
            .into_iter()
            .flatten()
            .map(|&i| (m.0, i))
            .filter(|r| {
                let x = self.def(*r);
                // (of one scope: `::Helper` and `app::Helper` are no overloads
                // of each other)
                x.kind.is_callable()
                    && !x.decl_only
                    && !x.explicit_interface
                    && x.rare().owner == d.rare().owner
                    && x.parent == d.parent
                    // (Kotlin: an extension and a function of the name are
                    // called on different receivers, never one for the other;
                    // a companion's member and the class's are of two scopes)
                    && (self.files.decl(m.0).lang() != Some(crate::lang::Lang::Kotlin)
                        || (x.rare().receiver == d.rare().receiver
                            && x.is_static == d.is_static
                            && x.rare().scope_lines == d.rare().scope_lines))
            })
            .collect();
        if self.family[m.0] == Some(Family::CSharp) && out.iter().any(|r| !self.def(*r).is_override)
        {
            out.retain(|r| !self.def(*r).is_override);
        }
        out.sort();
        // Swift: those an extension of the type adds under the name
        // (`extension Session { func request(_ endpoint: Endpoint) }`)
        // (never for a function declared in a function: its overloads are
        // its own scope's)
        let local = d.parent.is_some_and(|p| self.files.decl(m.0).defs()[p].kind.is_callable());
        if self.family[m.0] == Some(Family::Swift) && !local {
            if let Some(c) = self.class_of(m.0, Some(m.1)) {
                for x in self.members(c, &d.name) {
                    let def = self.def(x);
                    if def.kind.is_callable() && !def.decl_only && !out.contains(&x) {
                        out.push(x);
                    }
                }
            }
        }
        // and those a base adds under the name: with other parameters (one
        // with the same is overridden, not another overload)
        let shape = |r: DefRef| -> Vec<String> {
            self.def(r)
                .plist
                .iter()
                .map(|x| {
                    // C# predefined types have no project path, but their
                    // written types still distinguish overload signatures.
                    x.ty.last().cloned().unwrap_or_else(|| x.written.clone())
                })
                .collect()
        };
        if let Some(c) =
            d.parent.map(|par| (m.0, par)).filter(|c| self.def(*c).kind.is_class_like())
        {
            let mut seen: Vec<DefRef> = vec![c];
            let mut queue = self.bases(c);
            while let Some(b) = queue.pop() {
                if seen.contains(&b) || seen.len() > 8 {
                    continue;
                }
                seen.push(b);
                for x in self.members(b, &d.name) {
                    let def = self.def(x);
                    if def.kind.is_callable()
                        && !def.decl_only
                        && self.java_inherited(x)
                        && !out.iter().any(|o| shape(*o) == shape(x))
                    {
                        out.push(x);
                    }
                }
                queue.extend(self.bases(b));
            }
        }
        out
    }

    /// C# `Func<int> f = r.Size`: when no instance member answers, an
    /// extension of the receiver's type whose method-group signature fits the
    /// delegate. The extension's first parameter is the bound receiver.
    fn csharp_method_group_extension(
        &self,
        f: usize,
        d: Option<usize>,
        r: &RefFact,
    ) -> Option<(Target, Confidence)> {
        if self.family[f] != Some(Family::CSharp) || r.kind != RefKind::Indirect || r.path.len() < 2
        {
            return None;
        }
        let owner = self.type_of_path(f, d, &r.path[..r.path.len() - 1], false)?;
        let mut names = vec![self.def(owner).name.clone()];
        names.extend(self.bases(owner).into_iter().map(|b| self.def(b).name.clone()));
        let found: Vec<DefRef> = self
            .extensions
            .get(r.path.last()?)
            .into_iter()
            .flatten()
            .copied()
            .filter(|e| {
                self.family[e.0] == Some(Family::CSharp)
                    && self.def(*e).rare().receiver.as_ref().is_some_and(|t| {
                        let bare = t.split('<').next().unwrap_or(t);
                        names.iter().any(|n| bare.rsplit('.').next() == Some(n.as_str()))
                    })
                    && self.fit(f, d, *e, r).is_some()
            })
            .collect();
        match found.as_slice() {
            [one] => Some((Target::Def(*one), Confidence::Extracted)),
            _ => None,
        }
    }

    /// Of the overloads of `m`, the one the call `r` can be of: the only one
    /// that takes its arguments, else the one whose parameters are their
    /// types. `m` when that does not decide.
    ///
    /// When several fit alike, all of them (at most four, the one found
    /// first): the call is of one of them, and the facts do not say which.
    fn pick_overload(&self, f: usize, d: Option<usize>, m: DefRef, r: &RefFact) -> Vec<DefRef> {
        // Objective-C: the method of the name a class message, or an
        // instance's, can take: along the class and its bases, in the order
        // they are asked (`[Sub make]` beside Sub's instance `-make` is
        // Base's `+make`)
        if self.files.decl(f).lang() == Some(Lang::ObjC) && !self.objc_message_fits(f, d, m, r) {
            let name = self.def(m).name.clone();
            let mut level: Vec<DefRef> = self.def(m).parent.map(|p| (m.0, p)).into_iter().collect();
            let mut seen: HashSet<DefRef> = level.iter().copied().collect();
            for _ in 0..16 {
                let mut next = Vec::new();
                for c in &level {
                    if let Some(x) = self
                        .members(*c, &name)
                        .into_iter()
                        .find(|x| self.objc_message_fits(f, d, *x, r))
                    {
                        return vec![x];
                    }
                    next.extend(self.bases(*c).into_iter().filter(|b| seen.insert(*b)));
                }
                if next.is_empty() {
                    break;
                }
                level = next;
            }
            // (none: the caller asks `objc_message_fits` again, and finds
            // nothing)
            return vec![m];
        }
        // Rust `RequestBuilder::<WithBody>::new()`: the `new` of the impl
        // written for those type arguments. A receiver's declared
        // `RequestBuilder<WithBody>` type selects the same way for `r.new()`.
        if let Some(x) = self.impl_for_type_args(m, &r.rare().path_targs) {
            return vec![x];
        }
        let path = if r.path.last().is_some_and(|p| p == "()") {
            &r.path[..r.path.len() - 1]
        } else {
            &r.path
        };
        if self.family[m.0] == Some(Family::Rust) && path.len() >= 2 {
            let targs = self
                .rust_receiver_written_type(f, d, &path[..path.len() - 1])
                .map(|written| Self::rust_written_type_args(&written))
                .unwrap_or_default();
            if let Some(x) = self.impl_for_type_args(m, &targs) {
                return vec![x];
            }
        }
        // where one name can have several definitions at once; elsewhere a
        // second definition replaces the first
        if !self.family[m.0].is_some_and(Family::overloads) {
            return vec![m];
        }
        // C#: no method of the type takes as many type arguments as the call
        // writes; an extension of the name that does is what is called
        // (`parser.ParseArguments<A, B>(args)` beside `ParseArguments<T>`)
        let wider = || -> Vec<DefRef> {
            if r.targs == 0 || self.family[m.0] != Some(Family::CSharp) {
                return Vec::new();
            }
            let found: Vec<DefRef> = self
                .extensions
                .get(&self.def(m).name)
                .into_iter()
                .flatten()
                .copied()
                .filter(|e| {
                    self.family[e.0] == Some(Family::CSharp)
                        && self.def(*e).rare().type_params.len() == usize::from(r.targs)
                })
                .collect();
            if found.len() <= 4 {
                found
            } else {
                Vec::new()
            }
        };
        // C#: no method of the type takes these arguments; an extension of
        // the name for the type that does is what is called (the standard's
        // 12.8.10.3: extensions are looked for when no instance method is
        // applicable)
        let applicable_extensions = || -> Vec<DefRef> {
            if self.family[m.0] != Some(Family::CSharp) || r.args.is_none() {
                return Vec::new();
            }
            let Some(owner) = self.def(m).parent.map(|o| (m.0, o)) else { return Vec::new() };
            if !self.def(owner).kind.is_class_like() {
                return Vec::new();
            }
            let mut names = vec![self.def(owner).name.clone()];
            names.extend(self.bases(owner).into_iter().map(|b| self.def(b).name.clone()));
            let found: Vec<DefRef> = self
                .extensions
                .get(&self.def(m).name)
                .into_iter()
                .flatten()
                .copied()
                .filter(|e| {
                    self.family[e.0] == Some(Family::CSharp)
                        && self.def(*e).rare().receiver.as_ref().is_some_and(|t| {
                            let bare = t.split('<').next().unwrap_or(t);
                            names.iter().any(|n| bare.rsplit('.').next() == Some(n.as_str()))
                        })
                        && self.fit(f, d, *e, r).is_some()
                })
                .collect();
            if found.len() <= 4 {
                found
            } else {
                Vec::new()
            }
        };
        let using_declared = if self.files.decl(f).lang() == Some(Lang::Cpp) && path.len() == 1 {
            self.cpp_using_declaration_candidates(f, d, &path[0], true)
                .or_else(|| self.cpp_using_declaration_candidates(f, d, &path[0], false))
                .filter(|candidates| candidates.contains(&m))
        } else {
            None
        };
        let mut all = using_declared.unwrap_or_else(|| self.overloads(m));
        if self.family[m.0] == Some(Family::CSharp) && path.len() > 1 {
            // Unlike a class, an interface can inherit unrelated overload sets.
            // Member lookup keeps every base interface's candidates, not just
            // the first base that declares the name.
            if let Some(receiver) = self
                .type_of_path(f, d, &path[..path.len() - 1], false)
                .filter(|r| self.def(*r).kind == DefKind::Interface)
            {
                let mut level = self.bases(receiver);
                let mut seen = HashSet::from([receiver]);
                for _ in 0..8 {
                    level.retain(|b| seen.insert(*b));
                    if level.is_empty() {
                        break;
                    }
                    for base in &level {
                        for candidate in self.members(*base, &self.def(m).name) {
                            if self.def(candidate).kind.is_callable()
                                && self.csharp_accessible(candidate)
                                && !all.contains(&candidate)
                            {
                                all.push(candidate);
                            }
                        }
                    }
                    level = level.iter().flat_map(|b| self.bases(*b)).collect();
                }
                all.sort_unstable();
            }
        }
        if all.len() < 2 {
            // (C#: `m` is an override beside one other member of the name, so
            // member lookup has only that member: `Equals(other)` written in
            // `override Equals(object)` is `Equals(Token)`)
            let m = all.first().copied().unwrap_or(m);
            if self.fit(f, d, m, r).is_none() {
                let ext = applicable_extensions();
                if !ext.is_empty() {
                    return ext;
                }
            }
            if self.def(m).rare().type_params.len() != usize::from(r.targs) {
                let wider = wider();
                if !wider.is_empty() {
                    return wider;
                }
            }
            return vec![m];
        }
        let fits: Vec<(DefRef, i32)> =
            all.iter().filter_map(|c| self.fit(f, d, *c, r).map(|s| (*c, s))).collect();
        // C# first discards an applicable base member hidden by an applicable
        // member of a more derived type; only then does it compare conversions
        // (the standard's 12.6.4.3). A better base conversion cannot revive it.
        let fits = if self.family[m.0] == Some(Family::CSharp) {
            let owner = |c: DefRef| {
                self.def(c).parent.map(|p| (c.0, p)).filter(|o| self.def(*o).kind.is_class_like())
            };
            fits.iter()
                .copied()
                .filter(|(c, _)| {
                    let Some(base) = owner(*c) else { return true };
                    !fits.iter().any(|(other, _)| {
                        other != c
                            && owner(*other).is_some_and(|derived| {
                                derived != base && self.is_a(derived, base, 8)
                            })
                    })
                })
                .collect()
        } else {
            fits
        };
        let mut best = self.exact_first(self.top_fits(&fits), r);
        if self.family[m.0] == Some(Family::CSharp) && best.len() > 1 {
            // Between two `params` methods applicable only in expanded form,
            // more declared parameters leave fewer elements in the array.
            if let Some(a) = r.args.map(usize::from) {
                let expanded = |c: DefRef| {
                    let pl = &self.def(c).plist;
                    pl.len() != a && pl.iter().any(|p| p.variadic)
                };
                if best.iter().all(|c| expanded(*c)) {
                    let most = best.iter().map(|c| self.def(*c).plist.len()).max().unwrap_or(0);
                    let longer: Vec<DefRef> =
                        best.iter().copied().filter(|c| self.def(*c).plist.len() == most).collect();
                    if longer.len() < best.len() {
                        best = longer;
                    }
                }
            }
            // For null, a conversion target that itself converts to the other
            // candidate's target is the more specific one (string over object,
            // and likewise a derived project type over its base).
            for (i, arg) in r.hints.iter().enumerate() {
                if !matches!(arg.kind, crate::facts::Arg::Null) || best.len() < 2 {
                    continue;
                }
                let written = |c: DefRef| {
                    self.def(c)
                        .plist
                        .get(i)
                        .map(|p| p.written.trim().trim_end_matches('?').to_string())
                        .unwrap_or_default()
                };
                let more_specific = |from: DefRef, to: DefRef| {
                    let a = written(from);
                    let b = written(to);
                    if a == b {
                        return false;
                    }
                    if (a == "string" && b == "object") || (a != "object" && b == "object") {
                        return true;
                    }
                    match (
                        self.def(from).plist.get(i).and_then(|p| self.param_type(from, &p.ty)),
                        self.def(to).plist.get(i).and_then(|p| self.param_type(to, &p.ty)),
                    ) {
                        (Some(a), Some(b)) => a != b && self.is_a(a, b, 8),
                        _ => false,
                    }
                };
                let narrower: Vec<DefRef> = best
                    .iter()
                    .copied()
                    .filter(|c| !best.iter().any(|other| more_specific(*other, *c)))
                    .collect();
                if !narrower.is_empty() && narrower.len() < best.len() {
                    best = narrower;
                }
            }
        }
        if best.is_empty() {
            let ext = applicable_extensions();
            if !ext.is_empty() {
                return ext;
            }
            let wider = wider();
            if !wider.is_empty() {
                return wider;
            }
            return vec![m];
        }
        // a call that writes no type arguments, between a callable and its
        // generic twin of the same parameters: the plain one (C# and Java
        // prefer it; the generic one is called with its argument written)
        if r.targs == 0 && best.len() > 1 && self.writes_type_arguments(m) {
            let plain: Vec<DefRef> = best
                .iter()
                .copied()
                .filter(|c| self.def(*c).rare().type_params.is_empty())
                .collect();
            let twins = !plain.is_empty()
                && best.iter().all(|c| {
                    self.def(*c).rare().type_params.is_empty()
                        || plain.iter().any(|p| self.same_parameters(*p, *c))
                });
            if twins && plain.len() < best.len() {
                best = plain;
            }
        }
        // C++ and Swift: of candidates that fit alike, one that is no template
        // (no generic parameters) is better ([over.match.best]; Swift's
        // isDeclAsSpecializedAs opens the generic one's parameters)
        // Only a generic one whose parameters are its type parameters
        // themselves (`Show<T>(T x)`) is known to fit alike: one taking a
        // closure or a `Box<T>` may be the only one that fits at all.
        // (and only where every argument is a literal of a known kind: an
        // array literal or a value the walk cannot type may be the very
        // `Sequence` the generic one takes)
        let known_args = r.args.is_some_and(|a| usize::from(a) == r.hints.len())
            && r.hints.iter().all(|h| {
                use crate::facts::Arg;
                matches!(h.kind, Arg::Str | Arg::Num | Arg::Int | Arg::Bool)
            });
        if best.len() > 1
            && r.targs == 0
            && known_args
            && (matches!(self.family[m.0], Some(Family::C | Family::Swift))
                || self.files.decl(m.0).lang() == Some(Lang::Kotlin))
        {
            // (Kotlin: a non-parameterized callable is more specific, the
            // spec's 'Choosing the most specific candidate')
            let opened = |c: DefRef| {
                let d = self.def(c);
                !d.rare().type_params.is_empty()
                    && d.plist.iter().all(|p| {
                        let w = p.written.trim();
                        d.rare()
                            .type_params
                            .iter()
                            .any(|t| t == w || (p.ty.len() == 1 && p.ty[0] == *t))
                    })
            };
            let plain: Vec<DefRef> = best
                .iter()
                .copied()
                .filter(|c| self.def(*c).rare().type_params.is_empty())
                .collect();
            if !plain.is_empty() && best.iter().all(|c| plain.contains(c) || opened(*c)) {
                best = plain;
            }
        }
        if let Some(at) = best.iter().position(|c| *c == m) {
            best.swap(0, at);
        }
        best.truncate(4);
        best
    }

    /// The receiver type of a lambda with one (`FileFacts::receivers`): the
    /// value of `x.apply { … }` / `with(x) { … }`, or what the function called
    /// declares for its lambda (`block: Builder.() -> Unit`).
    fn receiver_type(&self, f: usize, d: Option<usize>, i: u16) -> Option<(DefRef, Confidence)> {
        if let Some((known, _)) =
            self.recv_types.borrow().get(&(f, i)).filter(|(_, at)| self.trace.valid(*at))
        {
            return *known;
        }
        let at = self.trace.epoch();
        let out = self.receiver_type_uncached(f, d, i);
        self.recv_types.borrow_mut().insert((f, i), (out, at));
        out
    }

    fn receiver_type_uncached(
        &self,
        f: usize,
        d: Option<usize>,
        i: u16,
    ) -> Option<(DefRef, Confidence)> {
        let scope = self.files[f].receivers.get(usize::from(i))?;
        // what names the receiver is written outside the lambda
        let before = self.recv.replace(scope.outer.map(|o| (f, o)));
        let types = self.types_only.replace(false);
        let calling = self.calling.replace(false);
        let out = match &scope.of {
            ReceiverOf::Value(path) => self.type_of_path_inner(f, d, path),
            ReceiverOf::Callee(path) => match self.resolve_path(f, d, path, true) {
                Some((Target::Def(c), conf)) => {
                    self.def(c).rare().lambda_receiver.clone().and_then(|p| {
                        self.type_of_path(c.0, self.def(c).parent, &p, true).map(|t| (t, conf))
                    })
                }
                _ => None,
            },
        }
        .filter(|(t, _)| self.def(*t).kind.is_class_like());
        *self.calling.borrow_mut() = calling;
        *self.types_only.borrow_mut() = types;
        *self.recv.borrow_mut() = before;
        out
    }

    /// A bare name inside lambdas with a receiver: a member of the innermost
    /// receiver that has one of that name (Kotlin looks there before the
    /// class around).
    fn receiver_member(
        &self,
        f: usize,
        d: Option<usize>,
        name: &str,
    ) -> Option<(DefRef, Confidence)> {
        let (file, mut at) = (*self.recv.borrow())?;
        if file != f {
            return None;
        }
        for _ in 0..8 {
            // (`with(2.0) { label }`: a literal's type, the library's: an
            // extension written for it)
            let literal = match &self.files[f].receivers.get(usize::from(at))?.of {
                ReceiverOf::Value(p) if p.len() == 1 => p[0]
                    .strip_prefix(crate::refs::LITERAL)
                    .and_then(|t| t.strip_suffix(']'))
                    .map(str::to_string),
                _ => None,
            };
            if let Some(ty) = literal {
                if let Some((Target::Def(m), Confidence::Extracted)) =
                    self.extension_method(f, name, Some(&ty))
                {
                    return Some((m, Confidence::Extracted));
                }
            }
            if let Some((t, conf)) = self.receiver_type(f, d, at) {
                if let Some(m) = self.class_member(t, name, 4) {
                    return Some((m, conf));
                }
                // an extension written for the receiver's type
                let on = self.def(t).name.clone();
                if let Some((Target::Def(m), Confidence::Extracted)) =
                    self.extension_method(f, name, Some(&on))
                {
                    return Some((m, conf));
                }
            }
            at = self.files[f].receivers.get(usize::from(at))?.outer?;
        }
        None
    }

    /// Kotlin member extensions (specification, 'Receivers'): `fun Y.foo()`
    /// declared in a class X is called as `y.foo()` where an X is an implicit
    /// receiver, the receiver of a lambda around the use (`with(x) { … }`) or
    /// a class around it. The one of the innermost such X written for the
    /// type `on` is it.
    fn kotlin_member_extension(
        &self,
        f: usize,
        d: Option<usize>,
        name: &str,
        on: DefRef,
    ) -> Option<DefRef> {
        if self.files.decl(f).lang() != Some(crate::lang::Lang::Kotlin) {
            return None;
        }
        let on_name = self.def(on).name.clone();
        let written_for = |m: DefRef| {
            let def = self.def(m);
            def.kind.is_callable()
                && def.rare().receiver.as_deref().is_some_and(|w| {
                    let plain = w.split('<').next().unwrap_or(w).trim_end_matches('?').trim();
                    plain.rsplit('.').next() == Some(on_name.as_str())
                })
        };
        let mut holders: Vec<DefRef> = Vec::new();
        let recv = *self.recv.borrow();
        if let Some((file, start)) = recv {
            if file == f {
                let mut at = Some(start);
                for _ in 0..8 {
                    let Some(i) = at else { break };
                    if let Some((t, _)) = self.receiver_type(f, d, i) {
                        holders.push(t);
                    }
                    at = self.files[f].receivers.get(usize::from(i)).and_then(|r| r.outer);
                }
            }
        }
        let mut at = d;
        for _ in 0..16 {
            let Some(x) = at else { break };
            let def = self.def((f, x));
            if def.kind.is_class_like() {
                holders.push((f, x));
            }
            at = def.parent;
        }
        holders
            .into_iter()
            .filter(|t| self.def(*t).kind.is_class_like())
            .find_map(|t| self.class_member(t, name, 4).filter(|m| written_for(*m)))
    }

    /// Kotlin's implicit receivers past the lambdas: an extension function
    /// or property around the use (its receiver type's member, or an
    /// extension written for that type), then the class around, for an
    /// extension written for it when it has no member of the name
    /// (Kotlin specification, 'Receivers').
    fn kotlin_implicit_receiver(
        &self,
        f: usize,
        d: Option<usize>,
        name: &str,
    ) -> Option<(DefRef, Confidence)> {
        if self.files.decl(f).lang() != Some(crate::lang::Lang::Kotlin) {
            return None;
        }
        let extension_for = |t: DefRef| {
            let on = self.def(t).name.clone();
            match self.extension_method(f, name, Some(&on)) {
                Some((Target::Def(m), Confidence::Extracted)) => Some(m),
                _ => None,
            }
        };
        // (`if (this is Circle) radius()`: the receiver a smart cast narrows,
        // `self` with `[is]` in paths)
        if let Some(path) = self.local_path_in_force(f, d, "self") {
            if path.last().is_some_and(|l| l == crate::refs::NARROWED) {
                let head: Vec<String> =
                    path.iter().take_while(|p| !p.starts_with('[')).cloned().collect();
                let more = path
                    .iter()
                    .filter_map(|p| p.strip_prefix("[&").and_then(|p| p.strip_suffix(']')))
                    .map(|p| p.split('.').map(str::to_string).collect::<Vec<_>>());
                for ty in std::iter::once(head).chain(more) {
                    let t = self
                        .type_of_path(f, d, &ty, true)
                        .filter(|t| self.def(*t).kind.is_class_like());
                    if let Some(m) = t.and_then(|t| self.class_member(t, name, 4)) {
                        return Some((m, Confidence::Extracted));
                    }
                }
            }
        }
        let mut at = d;
        for _ in 0..16 {
            let x = at?;
            let def = self.def((f, x));
            if def.kind.is_class_like() {
                if self.class_member((f, x), name, 4).is_some() {
                    return None;
                }
                return extension_for((f, x)).map(|m| (m, Confidence::Extracted));
            }
            if let Some(w) = &def.rare().receiver {
                let plain = w.split('<').next().unwrap_or(w).trim_end_matches('?').trim();
                let path: Vec<String> = plain.split('.').map(str::to_string).collect();
                let t = self
                    .type_of_path(f, def.parent, &path, true)
                    .filter(|t| self.def(*t).kind.is_class_like());
                if let Some(t) = t {
                    if let Some(m) = self.class_member(t, name, 4) {
                        return Some((m, Confidence::Extracted));
                    }
                    if let Some(m) = extension_for(t) {
                        return Some((m, Confidence::Extracted));
                    }
                }
            }
            at = def.parent;
        }
        None
    }

    /// Go `Zero[Item]()`: an explicit argument substituted for the callable's
    /// type parameter in its declared result.
    fn go_explicit_result(
        &self,
        f: usize,
        d: Option<usize>,
        c: DefRef,
        path: &[String],
    ) -> Option<(DefRef, bool)> {
        let ecma = self.family[c.0] == Some(Family::Ecma);
        if !(ecma || self.family[c.0] == Some(Family::Go)) || path.last().is_none_or(|p| p != "()")
        {
            return None;
        }
        let given = self.cur.borrow().and_then(|(cf, ri)| {
            let r = &self.files[cf].refs[ri];
            (cf == f && r.path.starts_with(path) && !r.rare().path_targs.is_empty())
                .then(|| r.rare().path_targs.clone())
        })?;
        let returned = self.return_path(c)?;
        if returned.len() != 1 || !self.def(c).rare().type_params.contains(&returned[0]) {
            return None;
        }
        // (TS `make<Repo>()`: the first type argument stands for the first
        // type parameter only)
        if ecma && self.def(c).rare().type_params.first() != Some(&returned[0]) {
            return None;
        }
        self.type_of_path(f, d, &given, true).map(|t| (t, true))
    }

    /// TS overload signatures (`function pick(x: string): Repo;` before the
    /// implementation): the first whose parameters the call's arguments do
    /// not rule out gives the result (the checker's `chooseOverload`).
    fn ecma_overload_result(
        &self,
        f: usize,
        d: Option<usize>,
        c: DefRef,
        path: &[String],
    ) -> Option<(DefRef, bool)> {
        if self.family[c.0] != Some(Family::Ecma) || path.last().is_none_or(|p| p != "()") {
            return None;
        }
        let decl = self.files.decl(c.0);
        if !matches!(decl.lang(), Some(crate::lang::Lang::TypeScript | crate::lang::Lang::Tsx)) {
            return None;
        }
        let defs = decl.defs();
        let own = &defs[c.1];
        // (the last of them is the implementation, which no caller sees)
        let mut sigs: Vec<usize> = (0..defs.len())
            .filter(|&x| {
                defs[x].name == own.name
                    && defs[x].parent == own.parent
                    && defs[x].kind.is_callable()
            })
            .collect();
        sigs.pop();
        if sigs.len() < 2 {
            return None;
        }
        let invoked = &path[..path.len() - 1];
        let at =
            self.cur.borrow().and_then(|(cf, ri)| (cf == f).then(|| self.files[f].refs[ri].byte));
        let call = self.files[f]
            .refs
            .iter()
            .find(|r| r.path == invoked && r.args.is_some() && Some(r.byte) == at)?
            .clone();
        // a parameter's written type, as the alternatives of its union
        let alts = |w: &str| -> Vec<String> {
            w.trim().trim_start_matches(':').split('|').map(|a| a.trim().to_string()).collect()
        };
        // what an argument's type is written as, where the source says
        let arg_alts = |a: &crate::facts::Arg| -> Option<Vec<String>> {
            use crate::facts::Arg;
            match a {
                Arg::Str => Some(vec!["string".into()]),
                Arg::Num | Arg::Int => Some(vec!["number".into()]),
                Arg::Bool => Some(vec!["boolean".into()]),
                Arg::Path(p) if p.len() == 1 => {
                    let ds = self.files.decl(f).defs();
                    let mut cur = d;
                    while let Some(x) = cur {
                        if let Some(q) = ds[x].plist.iter().find(|q| q.name == p[0]) {
                            return (!q.written.is_empty()).then(|| alts(&q.written));
                        }
                        cur = ds[x].parent;
                    }
                    None
                }
                _ => None,
            }
        };
        const OPEN: &[&str] = &["any", "unknown"];
        let fits = |sig: usize| -> bool {
            let plist = &defs[sig].plist;
            if call.args.is_some_and(|n| usize::from(n) > plist.len())
                && !plist.iter().any(|q| q.variadic)
            {
                return false;
            }
            call.hints.iter().zip(plist).all(|(h, q)| {
                let Some(given) = arg_alts(&h.kind) else { return true };
                let wanted = alts(&q.written);
                if q.written.is_empty() || wanted.iter().any(|w| OPEN.contains(&w.as_str())) {
                    return true;
                }
                // (only primitives are compared: a literal type, a type
                // parameter or a project type says nothing here)
                const PRIMITIVE: &[&str] = &["string", "number", "boolean", "bigint", "symbol"];
                if !given.iter().all(|g| PRIMITIVE.contains(&g.as_str())) {
                    return true;
                }
                if !wanted.iter().all(|w| PRIMITIVE.contains(&w.as_str())) {
                    return true;
                }
                given.iter().all(|g| wanted.contains(g))
            })
        };
        let sig = sigs.into_iter().find(|&x| fits(x))?;
        self.return_type((c.0, sig))
    }

    /// C# `Id(new Item())` / `First(list)`: infer a returned method type
    /// parameter from the corresponding argument. A constructed interface or
    /// array parameter infers from the argument's element type.
    fn csharp_inferred_result(
        &self,
        f: usize,
        d: Option<usize>,
        c: DefRef,
        path: &[String],
    ) -> Option<(DefRef, bool)> {
        let ecma = self.family[c.0] == Some(Family::Ecma);
        // (Kotlin `fun <T> id(x: T): T`: `id(Repo())` is a Repo)
        let kotlin = self.files.decl(c.0).lang() == Some(Lang::Kotlin);
        if !(ecma || kotlin || self.family[c.0] == Some(Family::CSharp))
            || path.last().is_none_or(|p| p != "()")
        {
            return None;
        }
        let returned = self.return_path(c)?;
        let [param] = returned.as_slice() else { return None };
        if !self.def(c).rare().type_params.contains(param) {
            return None;
        }
        // The outer chain reference carries no argument hints; the invocation
        // reference for this segment does (in TS, the one written where the
        // use being resolved starts)
        let invoked = &path[..path.len() - 1];
        let at =
            self.cur.borrow().and_then(|(cf, ri)| (cf == f).then(|| self.files[f].refs[ri].byte));
        let refs = &self.files[f].refs;
        let call = refs
            .iter()
            .find(|r| ecma && r.path == invoked && !r.hints.is_empty() && Some(r.byte) == at)
            .or_else(|| refs.iter().find(|r| r.path == invoked && !r.hints.is_empty()))?;
        for (i, p) in self.def(c).plist.iter().enumerate() {
            let Some(crate::facts::Arg::Path(given)) = call.hints.get(i).map(|a| &a.kind) else {
                continue;
            };
            // (a TS parameter's text is its annotation, `:` and all)
            let written =
                if ecma { p.written.trim().trim_start_matches(':') } else { p.written.trim() };
            let found = if written == param || (kotlin && p.ty.as_slice() == [param.clone()]) {
                self.value_type_of(f, d, given)
            } else if kotlin {
                None
            } else if ecma {
                let elem = [
                    format!("{param}[]"),
                    format!("Array<{param}>"),
                    format!("ReadonlyArray<{param}>"),
                    format!("Iterable<{param}>"),
                    format!("readonly{param}[]"),
                ];
                if elem.iter().any(|e| e == written) {
                    self.elem_of(f, d, given).map(|(t, _)| t)
                } else {
                    None
                }
            } else if written.contains(param.as_str()) {
                self.elem_of(f, d, given).map(|(t, _)| t)
            } else {
                None
            };
            if found.is_some() {
                return found.map(|t| (t, true));
            }
        }
        None
    }

    /// The project type a callable returns, and whether it declares it. One
    /// that declares nothing returns what its `return`s and expression body
    /// construct (`fun builder(n) = Builder(n)`, `return self`), when they
    /// agree: read from the body, so a guess.
    fn return_type(&self, r: DefRef) -> Option<(DefRef, bool)> {
        // a tuple is no one type (Go's first result is what its callers
        // take, `v, err := f()`)
        if !self.def(r).rare().rets.is_empty() && self.family[r.0] != Some(Family::Go) {
            return None;
        }
        // `-> Option<Foo>`, `Promise<Foo>`: what the wrapper holds (whether
        // it has to be opened first is the walk's `sealed`)
        if let Some(inner) = self.def(r).wraps.as_ref().filter(|_| self.def(r).kind.is_callable()) {
            // (`-> Result<Self, Error>`: the type the method is declared for)
            let own = matches!(inner.as_slice(), [one] if one == "self" || one == "Self");
            let t = if own {
                self.class_of(r.0, Some(r.1))?
            } else {
                self.type_of_path(r.0, self.def(r).parent, inner, true)?
            };
            return self.is_type_like(t).then_some((t, true));
        }
        let declared = self.files.decl(r.0).decl_refs().find(|x| {
            x.from_def == Some(r.1) && x.kind == RefKind::Type && x.context == "return_type"
        });
        // (Python `-> Any`: the annotation says the result can be anything,
        // not what it is; what the body returns still does)
        let declared = declared.filter(|rt| {
            !(self.family[r.0] == Some(Family::Python)
                && rt.path.last().is_some_and(|s| s == "Any")
                && matches!(
                    rt.path.first().and_then(|h| self.resolve_name(r.0, self.def(r).parent, h)),
                    Some(Target::Ext(_, _))
                ))
        });
        let Some(rt) = declared else {
            let mut found: Option<DefRef> = None;
            for path in &self.def(r).returns {
                let t = if path.len() == 1 && path[0] == "self" {
                    self.class_of(r.0, Some(r.1))
                } else {
                    self.type_of_path(r.0, Some(r.1), path, false)
                };
                match (t, found) {
                    (Some(t), None) => found = Some(t),
                    (Some(t), Some(f)) if t != f => return None,
                    _ => {}
                }
            }
            return found.filter(|t| self.is_type_like(*t)).map(|t| (t, false));
        };
        let mut path = rt.path.clone();
        if self.family[r.0] == Some(Family::Rust) && path.first().is_some_and(|part| part == "Self")
        {
            path[0] = "self".to_string();
        }
        if path == ["self"] {
            // `-> Self`, `: this`: the method's own type (builders)
            return self.class_of(r.0, Some(r.1)).map(|t| (t, true));
        }
        // Rust `-> Self::Item`: `Self` is the impl's owner, so the associated
        // type must be resolved in the method's own definition scope.
        let scope = if self.family[r.0] == Some(Family::Rust)
            && path.first().is_some_and(|part| part == "self")
        {
            Some(r.1)
        } else {
            self.def(r).parent
        };
        let mut t = self.type_of_path(r.0, scope, &path, true)?;
        if self.family[r.0] == Some(Family::Rust) && self.def(t).kind == DefKind::TypeAlias {
            let alias = self.def(t);
            let under = alias.declared_type.as_ref().or(alias.value_path.as_ref())?;
            t = self.type_of_path(t.0, alias.parent, under, true)?;
        }
        self.is_type_like(t).then_some((t, true))
    }

    /// Objective-C: whether a bare name written in `d` of `f` can mean the
    /// class's member `m`: only an instance variable, and only in an
    /// instance method (a method is reached by a message alone; a class
    /// method has no instance). Everything else may.
    fn objc_bare_member(&self, f: usize, d: Option<usize>, m: DefRef) -> bool {
        if self.files.decl(f).lang() != Some(Lang::ObjC) {
            return true;
        }
        if self.def(m).kind != DefKind::Property || self.def(m).is_static {
            return false;
        }
        !self.objc_in_class_method(f, d)
    }

    /// Objective-C: whether `d` of `f` is (in) a class method, `+`, where
    /// `self` is the class.
    fn objc_in_class_method(&self, f: usize, d: Option<usize>) -> bool {
        let defs = self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            if defs[x].kind.is_callable() && !defs[x].block {
                return defs[x].is_static;
            }
            cur = defs[x].parent;
        }
        false
    }

    /// Objective-C: whether method `c` can answer the message `r` sends to
    /// what its path names: a class (`[Cart shared]`, `self` in a class
    /// method) takes its class methods, and the instance methods of a root
    /// class, which every class object is an instance of; anything else, its
    /// instance methods.
    fn objc_message_fits(&self, f: usize, d: Option<usize>, c: DefRef, r: &RefFact) -> bool {
        let def = self.def(c);
        if self.files.decl(f).lang() != Some(Lang::ObjC)
            || !def.kind.is_callable()
            || r.kind != RefKind::Call
            || r.path.len() != 2
        {
            return true;
        }
        let head = r.path[0].as_str();
        // (a variable may hold a class, `Class<Maker> k`: not judged)
        let class_side = match head {
            "self" | "super" => self.objc_in_class_method(f, d),
            _ if self.is_local_name(f, d, head) => return true,
            // (a class, or another name of one: `typedef Cart Basket`,
            // `@compatibility_alias Old Cart`)
            _ => matches!(
                self.resolve_name(f, d, head),
                Some(Target::Def(t))
                    if self.def(t).kind.is_class_like() || self.def(t).kind == DefKind::TypeAlias
            ),
        };
        if class_side {
            def.is_static || def.parent.is_some_and(|p| self.objc_root((c.0, p)))
        } else {
            !def.is_static
        }
    }

    /// Objective-C: a class that names no superclass, in any of its
    /// declarations (a root class: `NSObject`, `NSProxy`).
    fn objc_root(&self, c: DefRef) -> bool {
        self.def(c).kind == DefKind::Class
            && std::iter::once(c).chain(self.partials(c)).all(|p| {
                !self
                    .files
                    .decl(p.0)
                    .decl_refs()
                    .any(|x| x.from_def == Some(p.1) && x.kind == RefKind::Inherits)
            })
    }

    /// Objective-C: the files `f` sees, itself and those its `#import`s
    /// and `#include`s name, followed through the headers they import.
    fn objc_sight(&self, f: usize) -> HashSet<usize> {
        let mut seen: HashSet<usize> = HashSet::from([f]);
        let mut frontier = vec![f];
        while let Some(g) = frontier.pop() {
            for &h in &self.scopes[g].imported {
                if seen.insert(h) {
                    frontier.push(h);
                }
            }
        }
        seen
    }

    /// An Objective-C method declared `instancetype`: it returns an object
    /// of the class it was sent to.
    fn objc_instancetype(&self, c: DefRef) -> bool {
        self.files.decl(c.0).lang() == Some(Lang::ObjC)
            && self.files.decl(c.0).decl_refs().any(|x| {
                x.from_def == Some(c.1)
                    && x.kind == RefKind::Type
                    && x.context == "return_type"
                    && x.path == ["self"]
            })
    }

    /// A type a value can have: a class-like, or a Go defined type that is
    /// no struct or interface (`type Middlewares []func(…)`, `type nodes
    /// []*node`), which has methods of its own.
    fn is_type_like(&self, t: DefRef) -> bool {
        let k = self.def(t).kind;
        k.is_class_like()
            || (k == DefKind::TypeAlias && self.family[t.0] == Some(Family::Go))
            || self.ecma_object_alias(t)
            || self.c_struct_alias(t)
    }

    /// Whether a member written inside `t` (`t.n = 1` written as `o.t.n = 1`)
    /// changes `t` itself (state.rs `c_enclosing`): C, C++ by the syntax
    /// alone (`.`, never `->`); a Go or Rust field or variable not written as
    /// a pointer, a reference or a container, of a struct type; a C# or
    /// Swift one whose type is a `struct`. In Java, Kotlin, Scala, Python,
    /// JS / TS, PHP and Ruby every object is reached by reference.
    fn holds_by_value(&self, t: DefRef) -> bool {
        let d = self.def(t);
        match self.family[t.0] {
            Some(Family::C) => true,
            Some(Family::Go | Family::Rust) => {
                !d.rare().indirect
                    && self.held_type(t).is_some_and(|c| {
                        matches!(self.def(c).kind, DefKind::Struct | DefKind::Class | DefKind::Enum)
                    })
            }
            Some(Family::CSharp | Family::Swift) => {
                self.held_type(t).is_some_and(|c| self.def(c).kind == DefKind::Struct)
            }
            _ => false,
        }
    }

    /// A C, C++ alias of a struct or union written without a tag
    /// (`typedef struct { int len; } inner_t;`): no other definition holds
    /// its members, the alias does, so a field declared with it (`inner_t
    /// st;`, read `o->st.len`) holds a type as `struct tag` would.
    fn c_struct_alias(&self, t: DefRef) -> bool {
        let d = self.def(t);
        d.kind == DefKind::TypeAlias
            && d.declared_type.is_none()
            && self.family[t.0] == Some(Family::C)
            && self.children[t.0]
                .get(&t.1)
                .is_some_and(|m| m.values().flatten().any(|&i| self.def((t.0, i)).kind.is_state()))
    }

    /// A TypeScript alias of an object type (`type Box<T> = { value: T }`,
    /// `type Repos = { [K in 'a' | 'b']: Repo }`): a type whose members are
    /// the properties written in it, as an interface's are.
    fn ecma_object_alias(&self, t: DefRef) -> bool {
        let d = self.def(t);
        d.kind == DefKind::TypeAlias
            && d.declared_type.is_none()
            && self.family[t.0] == Some(Family::Ecma)
    }

    /// A C# parameter or local of a delegate declared by the project. A bare
    /// invocation means that delegate, even though it is not a callable Def.
    fn csharp_delegate_local(&self, f: usize, d: Option<usize>, name: &str) -> Option<DefRef> {
        if let Some((t, _)) = self.local_type(f, d, name) {
            if self.def(t).kind == DefKind::TypeAlias {
                return Some(t);
            }
        }
        let defs = self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            if let Some(param) = defs[x].plist.iter().find(|p| p.name == name) {
                let path = if param.ty.is_empty() {
                    vec![param
                        .written
                        .split('<')
                        .next()
                        .unwrap_or(&param.written)
                        .trim()
                        .to_string()]
                } else {
                    param.ty.clone()
                };
                return self
                    .type_of_path(f, Some(x), &path, true)
                    .filter(|t| self.def(*t).kind == DefKind::TypeAlias);
            }
            cur = defs[x].parent;
        }
        None
    }

    /// The type of a local name or parameter seen from `d`.
    fn local_type(&self, f: usize, d: Option<usize>, name: &str) -> Option<(DefRef, Confidence)> {
        // Go, C#, C/C++, Java: a local of a block the use is not written in
        // (`if x := f(); …` ended with the `if`, `{ var y = … }`), or one
        // declared after the use (Java), types nothing there
        if (matches!(self.family[f], Some(Family::Go | Family::CSharp | Family::C))
            || matches!(
                self.files.decl(f).lang(),
                Some(Lang::Java | Lang::Python | Lang::Kotlin | Lang::Swift)
            ))
            && (*self.site.borrow()).is_some_and(|(sf, _)| sf == f)
            && !self.is_local_name(f, d, name)
        {
            return None;
        }
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            if let Some(&li) = self.local_index(&(f, x, name)) {
                let mut li = self.local_in_force(f, x, name, li);
                // a redeclaration's own value names the declaration before
                // it (`let agent = agent.clone();`)
                while self.typing.borrow().contains(&(f, li)) {
                    // (which one depends on what is being typed around)
                    self.cut.set(true);
                    match self.declared_before(f, x, name, li) {
                        Some(prev) => li = prev,
                        None => break,
                    }
                }
                let out = self.local_type_at(f, x, li, name);
                // … and one the walk cannot type gives way to the declaration
                // before it that it can: most often its value is made from
                // that one (`let timings = mem::take(timings);`), and the
                // walk has no blocks to say the earlier one is out of scope
                // (a TypeScript condition that narrows nothing leaves the
                // name what it was: `if (isValid(x))`)
                if out.is_none() {
                    let narrowed = self.local_at(f, li).path.last().is_some_and(|s| {
                        s == crate::refs::NARROWED
                            || s == crate::refs::ASSERTED
                            || s == crate::refs::REASSIGNED
                    });
                    let mut at = li;
                    while let Some(prev) = self.declared_before(f, x, name, at) {
                        if let Some((t, c)) = self.local_type_at(f, x, prev, name) {
                            return Some((t, if narrowed { c } else { Confidence::Inferred }));
                        }
                        at = prev;
                    }
                }
                return out;
            }
            cur = defs[x].parent;
        }
        None
    }

    /// The type a TypeScript condition narrows a name to: what `instanceof`
    /// names (`[Repo, "[is]"]`), or what the predicate of the function called
    /// says of the parameter given (`[isRepo, "()", "[is]"]` with `isRepo(x):
    /// x is Repo`; `[assertRepo, "()", "[asserts]"]` with `asserts x is
    /// Repo`). Nothing when the function's result is no such predicate.
    fn ts_narrowed_type(
        &self,
        f: usize,
        x: usize,
        path: &[String],
        declared: bool,
    ) -> Option<(DefRef, Confidence)> {
        let (mark, path) = path.split_last()?;
        if mark == crate::refs::REASSIGNED {
            let t = self.type_of_path(f, Some(x), path, false)?;
            return self.is_type_like(t).then_some((t, Confidence::Inferred));
        }
        if declared {
            let t = self.type_of_path(f, Some(x), path, true)?;
            return self.is_type_like(t).then_some((t, Confidence::Extracted));
        }
        let callee = path.strip_suffix(&["()".to_string()])?;
        let Some((Target::Def(func), _)) = self.resolve_path(f, Some(x), callee, false) else {
            return None;
        };
        let d = self.def(func);
        let (word, param) = d.written_head.as_deref()?.split_once(' ')?;
        let wanted = if mark == crate::refs::NARROWED { "is" } else { "asserts" };
        if word != wanted || d.plist.first().map(|p| p.name.as_str()) != Some(param) {
            return None;
        }
        self.return_type(func).map(|(t, _)| (t, Confidence::Extracted))
    }

    /// TypeScript `{ repo }: Svc`, `r: Holder['repo']`: the path `[Svc, "()",
    /// repo]` of a property of an instance of a type that may be an
    /// interface, which is no value to call: the type of each field in turn.
    fn ts_instance_property(&self, f: usize, x: usize, path: &[String]) -> Option<DefRef> {
        if self.family[f] != Some(Family::Ecma) || path.len() < 3 || path[1] != "()" {
            return None;
        }
        let mut t = self.type_of_path(f, Some(x), &path[..1], true)?;
        for seg in &path[2..] {
            if !self.def(t).kind.is_class_like() {
                return None;
            }
            t = self.field_type(t, seg, 4)?.0;
        }
        Some(t)
    }

    /// `x.m` where `x` is a TypeScript parameter written as a union (`x: Repo
    /// | Other`) or an intersection (`p: Named & Aged`) and no condition
    /// narrows it there: the member `m` of each of its types that has one
    /// (the compiler's union and intersection properties). A Python
    /// parameter written `x: A | B`, `Union[A, B]` likewise: a value of a
    /// union is of one of its members, so `x.m` is the `m` of each that has
    /// one, whichever is written first.
    fn union_members(&self, f: usize, d: Option<usize>, path: &[String]) -> Vec<DefRef> {
        if path.len() != 2
            || !matches!(
                self.files.decl(f).lang(),
                Some(Lang::TypeScript | Lang::Tsx | Lang::Python)
            )
        {
            return Vec::new();
        }
        let name = &path[0];
        let defs = self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            if let Some(&li) = self.local_index(&(f, x, &name[..])) {
                let li = self.local_in_force(f, x, name, li);
                let first =
                    self.shadow_list(&(f, x, &name[..])).is_none_or(|all| all.first() == Some(&li));
                let Some(p) = defs[x].plist.iter().find(|p| p.name == *name) else {
                    return Vec::new();
                };
                if !first || p.alts.len() < 2 {
                    return Vec::new();
                }
                let mut out: Vec<DefRef> = Vec::new();
                for alt in &p.alts {
                    let Some(t) = self.type_of_path(f, Some(x), alt, true) else { continue };
                    if !self.def(t).kind.is_class_like() {
                        continue;
                    }
                    if let Some(m) = self.class_member(t, &path[1], 4) {
                        if !out.contains(&m) {
                            out.push(m);
                        }
                    }
                }
                return out;
            }
            cur = defs[x].parent;
        }
        Vec::new()
    }

    /// The declaration of the name before local `li` in the definition.
    fn declared_before(&self, f: usize, x: usize, name: &str, li: usize) -> Option<usize> {
        let all = self.shadow_list(&(f, x, name))?;
        let at = all.iter().position(|&i| i == li)?;
        at.checked_sub(1).map(|i| all[i])
    }

    /// The type of local `li` of definition `x`, worked out once.
    fn local_type_at(
        &self,
        f: usize,
        x: usize,
        li: usize,
        name: &str,
    ) -> Option<(DefRef, Confidence)> {
        // typing a local can come back to it (`let session =
        // session(using: x)`: the value names the local): the second
        // time round it has no type
        if let Some((known, _)) =
            self.local_types.borrow().get(&(f, li)).filter(|(_, at)| self.trace.valid(*at))
        {
            return *known;
        }
        // worked out from the top, the answer is the local's own and
        // is kept; inside another typing it may be cut short, and is kept
        // when nothing cut it (`cut`): typing locals that each name the one
        // before (Go's `in, out := &in.X, &out.X`, hundreds of times in a
        // generated file) types each once, not the whole chain at every use
        let whole = self.typing.borrow().is_empty() && *self.depth.borrow() == 0;
        if !self.typing.borrow_mut().insert((f, li)) {
            self.cut.set(true);
            return None;
        }
        let outer_cut = self.cut.replace(false);
        let at = self.trace.epoch();
        // a local's type is the same whatever use asks for it: its
        // value's path is what is called there (`x = f()` -> `f`),
        // a written type is not
        let value = !self.local_at(f, li).declared;
        // (`if let Some(r) = opt` beside the parameter `opt`: the
        // value is that parameter, which nothing calls)
        let held = value && self.holds_declared_local(f, x, li);
        let calling = self.calling.replace(value && !held);
        let typing_value = self.typing_value.replace(value);
        let recv = self.recv.replace(None);
        // (its value is written where it is declared: a name in it is the
        // one in force there, not where the use being resolved is written)
        let site = self.site.replace(Some((f, self.local_at(f, li).byte)));
        let out = self.local_type_of(f, x, li, name);
        *self.site.borrow_mut() = site;
        *self.recv.borrow_mut() = recv;
        *self.typing_value.borrow_mut() = typing_value;
        *self.calling.borrow_mut() = calling;
        self.typing.borrow_mut().remove(&(f, li));
        let was_cut = self.cut.replace(outer_cut);
        self.cut.set(outer_cut || was_cut);
        if whole || !was_cut {
            self.local_types.borrow_mut().insert((f, li), (out, at));
        }
        out
    }

    /// Of several locals of one name in a definition, the one in force where
    /// the reference being resolved is written: the last declared before it
    /// (the first, for a use above them all). `li` is the one the index holds.
    fn local_in_force(&self, f: usize, x: usize, name: &str, li: usize) -> usize {
        if self.shadows.is_empty() {
            return li;
        }
        let Some(all) = self.shadow_list(&(f, x, name)) else { return li };
        let Some((_, at)) = (*self.site.borrow()).filter(|(sf, _)| *sf == f) else {
            return li;
        };
        let locals = &self.files[f].locals;
        // the one whose block the use is written in, the innermost of them
        // (declared last); else the last declared before the use
        // (the arms of one `match` are declared at the same place: the first)
        // (and not in its own value: `let convertible = Wrap(convertible)`)
        let inside = |i: &usize| {
            (locals[*i].until == 0 || at < locals[*i].until)
                && (locals[*i].after == 0 || locals[*i].after <= at || at < locals[*i].byte)
        };
        // (Python: a comprehension's target is its name in the whole
        // comprehension, its body written before it included: the innermost)
        if self.files.decl(f).lang() == Some(Lang::Python) {
            if let Some(i) = all
                .iter()
                .copied()
                .filter(|&i| locals[i].until != 0 && inside(&i))
                .min_by_key(|&i| locals[i].until)
            {
                return i;
            }
        }
        let before = || all.iter().rev().copied().filter(|&i| locals[i].byte <= at);
        let Some(last) = before().find(inside).or_else(|| before().next()) else {
            return all.iter().copied().find(inside).unwrap_or(all[0]);
        };
        all.iter().copied().find(|&i| locals[i].byte == locals[last].byte).unwrap_or(last)
    }

    /// Where the first local of the name is declared in the definition.
    /// Ruby: whether every local `name` of the definitions around is first
    /// assigned after `byte` (a use there is no use of the local).
    fn ruby_local_starts_after(&self, f: usize, d: Option<usize>, name: &str, byte: usize) -> bool {
        if self.files.decl(f).lang() != Some(crate::lang::Lang::Ruby) {
            return false;
        }
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            if let Some(&li) = self.local_index(&(f, x, name)) {
                return self.first_declared(f, x, name, li) > byte;
            }
            cur = defs[x].parent;
        }
        false
    }

    fn first_declared(&self, f: usize, x: usize, name: &str, li: usize) -> usize {
        match self.shadow_list(&(f, x, name)) {
            Some(all) => self.local_at(f, all[0]).byte,
            None => self.local_at(f, li).byte,
        }
    }

    /// Whether local `li` is what a binding opens out of another local that
    /// is declared with its type (`[opt, "[?]"]`, `opt: Option<Repo>`).
    fn holds_declared_local(&self, f: usize, x: usize, li: usize) -> bool {
        let l = &self.local_at(f, li);
        // (or is that local under another name: the `it` of `r.let { … }`)
        let head = match l.path.as_slice() {
            [head] => head,
            [head, mark] if mark == crate::refs::OPENED => head,
            _ => return false,
        };
        if *head == l.name {
            return false;
        }
        let defs = &self.files.decl(f).defs();
        let mut cur = Some(x);
        while let Some(y) = cur {
            if let Some(&other) = self.local_index(&(f, y, &head[..])) {
                return other != li && self.local_at(f, other).declared;
            }
            cur = defs[y].parent;
        }
        false
    }

    /// The type of local `li` of definition `x` (see `local_type`).
    fn local_type_of(
        &self,
        f: usize,
        x: usize,
        li: usize,
        name: &str,
    ) -> Option<(DefRef, Confidence)> {
        let l = &self.local_at(f, li);
        if l.path.is_empty() {
            // pytest hands a test the result of the fixture its parameter
            // names (`def test_x(runner):` beside `@pytest.fixture def runner()`)
            if let Some(t) = self.fixture_type(f, x, name) {
                return Some((t, Confidence::Inferred));
            }
            // no type written, nothing typeable assigned: the one
            // type that answers everything asked of it here
            return self.structural_type(f, x, name).map(|t| (t, Confidence::Inferred));
        }
        if l.path.last().is_some_and(|s| {
            s == crate::refs::NARROWED || s == crate::refs::ASSERTED || s == crate::refs::REASSIGNED
        }) {
            return self.ts_narrowed_type(f, x, &l.path, l.declared);
        }
        if self.family[f] == Some(Family::CSharp)
            && l.path.len() == 2
            && l.path[1] == crate::refs::OPENED
        {
            let awaited = self.extension_method(f, "GetAwaiter", Some(&l.path[0]));
            if let Some((Target::Def(get), _)) = awaited {
                if let Some((waiter, _)) = self.return_type(get) {
                    if let Some(result) = self.class_member(waiter, "GetResult", 3) {
                        return self.return_type(result).map(|(t, _)| (t, Confidence::Extracted));
                    }
                }
            }
        }
        let t = self
            .type_of_path(f, Some(x), &l.path, l.declared)
            .or_else(|| self.csharp_local_type_at_arity(f, l))
            .or_else(|| self.rust_box_new_result(f, x, l))
            .or_else(|| self.given_result(f, x, l))
            .or_else(|| self.bound_result(f, x, l))
            .or_else(|| self.accessed(f, x, l))
            .or_else(|| self.ts_instance_property(f, x, &l.path));
        let Some(t) = t else {
            // (Python `x: Kind = raw()`: where the value says nothing, the
            // name is what it is declared, and no guess is made beside it)
            if let Some(written) = &l.rare().annotated {
                return self
                    .type_of_path(f, Some(x), written, true)
                    .filter(|t| self.is_type_like(*t))
                    .map(|t| (t, Confidence::Extracted));
            }
            // a value the walk cannot type, unless it is of a
            // library's type: the same
            let external = l.declared
                || matches!(
                    l.path.first().and_then(|h| self.resolve_name(f, Some(x), h)),
                    Some(Target::Ext(_, _))
                )
                || self.gives_library_value(f, x, &l.path);
            if external {
                return None;
            }
            return self.structural_type(f, x, name).map(|t| (t, Confidence::Inferred));
        };
        // TS `const r = new c("x")`, `c: Ctor` with `new (…): Repo`: what
        // the construct (or call) signature of c's interface gives
        let t = if self.family[f] == Some(Family::Ecma)
            && !l.declared
            && l.path.len() == 1
            && self.def(t).kind == DefKind::Interface
            && self.is_local_name(f, Some(x), &l.path[0])
        {
            self.return_type(t).map_or(t, |(r, _)| r)
        } else {
            t
        };
        // (TS contextual typing: the type the callee or the object's type
        // writes for the parameter, as sure as a written one)
        let contextual = self.family[f] == Some(Family::Ecma)
            && l.path.last().is_some_and(|s| {
                crate::refs::lambda_param_index(s).is_some()
                    || crate::refs::method_param_index(s).is_some()
            });
        // (Kotlin: a local's type is its initializer's, so one the value
        // constructs, `val a = Adder()`, is that class)
        let built = self.files.decl(f).lang() == Some(Lang::Kotlin)
            && l.path.len() == 1
            && self.def(t).kind.is_class_like()
            && self.def(t).name == l.path[0];
        let conf = if l.declared || contextual || built {
            Confidence::Extracted
        } else {
            Confidence::Inferred
        };
        Some((t, conf))
    }

    /// Whether the value of `path` comes out of a library: it starts with a
    /// call of a project function whose written result type is a library's
    /// (`def build_parser() -> argparse.ArgumentParser`, then
    /// `build_parser().parse_args()`). What is asked of such a value is the
    /// library's, never a project type that happens to have the names.
    fn gives_library_value(&self, f: usize, x: usize, path: &[String]) -> bool {
        if path.get(1).map(String::as_str) != Some(crate::refs::UNKNOWN) {
            return false;
        }
        let Some(Target::Def(r)) = self.resolve_name(f, Some(x), &path[0]) else {
            return false;
        };
        self.def(r).kind.is_callable() && self.library_typed(r)
    }

    /// What a pytest fixture named `name` returns, for a parameter of that
    /// name of a function in test code: the fixture of the file itself, else
    /// of the nearest `conftest.py` in its directory or one above. A fixture
    /// is a top-level function under `@pytest.fixture` / `@fixture`.
    fn fixture_type(&self, f: usize, x: usize, name: &str) -> Option<DefRef> {
        if self.family[f] != Some(Family::Python)
            || !self.files.decl(f).defs()[x].kind.is_callable()
        {
            return None;
        }
        let is_fixture = |c: DefRef| {
            let d = self.def(c);
            d.kind.is_callable()
                && d.parent.is_none()
                && self.files.decl(c.0).decl_refs().any(|r| {
                    r.from_def == Some(c.1)
                        && r.kind == RefKind::Decorator
                        && r.path.last().is_some_and(|n| n == "fixture")
                })
        };
        let dir = |p: &str| p.rfind('/').map(|i| p[..=i].to_string()).unwrap_or_default();
        let here = dir(self.files.decl(f).path());
        let mut best: Option<(usize, DefRef)> = None;
        for &c in self.by_name.get(name).into_iter().flatten() {
            if self.family[c.0] != Some(Family::Python) || !is_fixture(c) {
                continue;
            }
            let path = &self.files.decl(c.0).path();
            // the file's own fixture wins over any conftest's
            let rank = if c.0 == f {
                usize::MAX
            } else if path.ends_with("conftest.py") && here.starts_with(dir(path).as_str()) {
                dir(path).len()
            } else {
                continue;
            };
            if best.is_none_or(|(r, _)| rank > r) {
                best = Some((rank, c));
            }
        }
        let (_, fixture) = best?;
        // a fixture that yields is declared as the iterator of what its
        // tests are given (`-> Iterator[Server]`, `Generator[Server, None,
        // None]`): the value is the element
        if let (Some(ret), Some(elem)) =
            (self.return_path(fixture), self.def(fixture).rare().elem.as_ref())
        {
            const YIELDS: &[&str] = &[
                "Iterator",
                "Iterable",
                "Generator",
                "AsyncIterator",
                "AsyncIterable",
                "AsyncGenerator",
            ];
            if ret.last().is_some_and(|n| YIELDS.contains(&n.as_str())) {
                return self
                    .type_of_path(fixture.0, self.def(fixture).parent, elem, true)
                    .filter(|t| self.is_type_like(*t));
            }
        }
        self.return_type(fixture).map(|(t, _)| t)
    }

    /// The type of a local assigned a generic call that is handed a type
    /// (`val s = retrofit.create(Service::class.java)`, `mock<Foo>()`,
    /// `sp.GetRequiredService<IFoo>()`): that type, when the function called
    /// returns its own type parameter — or is not the project's, and is not
    /// named like something that wraps what it is given (`listOf<Foo>()`).
    fn given_result(&self, f: usize, d: usize, l: &crate::facts::Local) -> Option<DefRef> {
        let given = l.rare().given.as_ref()?;
        let name = l.path.last()?;
        let before = self.recv.replace(None);
        let callee = self.resolve_path(f, Some(d), &l.path, true);
        *self.recv.borrow_mut() = before;
        match callee {
            Some((Target::Def(c), _)) if self.def(c).kind.is_callable() => {
                let ret = self.files.decl(c.0).decl_refs().find(|x| {
                    x.from_def == Some(c.1) && x.kind == RefKind::Type && x.context == "return_type"
                })?;
                // it returns its own type parameter, not something of it
                if ret.path.len() != 1 || !self.def(c).rare().type_params.contains(&ret.path[0]) {
                    return None;
                }
            }
            Some(_) => return None,
            None => {
                let lower = name.to_lowercase();
                let csharp = self.family[f] == Some(Family::CSharp);
                // a type's name called (Kotlin `ArrayList<Foo>()`) builds
                // that type; C# names its methods like types
                if (!csharp && name.chars().next().is_some_and(char::is_uppercase))
                    || WRAPPERS_OF_WHAT_THEY_ARE_GIVEN.iter().any(|w| lower.contains(w))
                    || lower.ends_with("of")
                {
                    return None;
                }
            }
        }
        self.type_of_path(f, Some(d), given, true).filter(|t| self.def(*t).kind.is_class_like())
    }

    /// The type of a value written as an argument: a path typed as a value,
    /// whatever call is being resolved around it.
    fn value_type_of(&self, f: usize, d: Option<usize>, path: &[String]) -> Option<DefRef> {
        let calling = self.calling.replace(false);
        let out = self.type_of_path(f, d, path, false);
        *self.calling.borrow_mut() = calling;
        out
    }

    /// The type of the elements of what `path` names: a local, parameter or
    /// field declared as a collection (`xs: List<Foo>`, `Foo[] xs`), or the
    /// result of a call that declares it returns one.
    fn elem_of(&self, f: usize, d: Option<usize>, path: &[String]) -> Option<(DefRef, Confidence)> {
        self.elem_of_as(f, d, path, crate::refs::ELEMENT)
    }

    /// `elem_of` for one marker (`refs::ELEMENT`, `ITERATED`, `VALUE`): what an
    /// index, an iteration or the second of a pair gives.
    fn elem_of_as(
        &self,
        f: usize,
        d: Option<usize>,
        path: &[String],
        how: &str,
    ) -> Option<(DefRef, Confidence)> {
        let typed = |file: usize, scope: Option<usize>, elem: &[String]| {
            self.type_of_path(file, scope, elem, true)
                .filter(|t| self.is_type_like(*t))
                .map(|t| (t, Confidence::Extracted))
        };
        // Go `for i := range n` with `n Count` (`type Count int`): i is a Count
        if how == crate::refs::KEY && self.family[f] == Some(Family::Go) {
            if let Some((t, conf)) = self.type_of_path_inner(f, d, path) {
                let td = self.def(t);
                let integer = td.value_path.as_ref().and_then(|v| v.last()).is_some_and(|u| {
                    matches!(
                        u.as_str(),
                        "int"
                            | "int8"
                            | "int16"
                            | "int32"
                            | "int64"
                            | "uint"
                            | "uint8"
                            | "uint16"
                            | "uint32"
                            | "uint64"
                            | "uintptr"
                    )
                });
                if td.kind == DefKind::TypeAlias && td.rare().elem.is_none() && !td.keyed && integer
                {
                    return Some((t, conf));
                }
            }
        }
        if let [name] = path {
            let defs = &self.files.decl(f).defs();
            let mut cur = d;
            while let Some(x) = cur {
                if let Some(&li) = self.local_index(&(f, x, &name[..])) {
                    let l = &self.local_at(f, li);
                    // a parameter's is on the definition's parameter list
                    let param = defs[x].plist.iter().find(|p| p.name == *name);
                    let elem = l.rare().elem.clone().or_else(|| param.and_then(|p| p.elem.clone()));
                    let keyed = l.keyed || param.is_some_and(|p| p.keyed);
                    // Go `S ~[]E`: the parameter's core type supplies the
                    // element, in the scope where the constraint is written.
                    if elem.is_none() && self.family[f] == Some(Family::Go) && l.path.len() == 1 {
                        if let Some((owner, Some(bound))) =
                            self.type_param_around(f, Some(x), &l.path[0])
                        {
                            if bound.first().is_some_and(|b| b == "[]") {
                                return typed(f, Some(owner), &bound[1..]);
                            }
                        }
                    }
                    // Go `c byName` with `type byName []*Command`: the defined
                    // type holds the element, in the file it is written in
                    if elem.is_none() && l.declared && !l.path.is_empty() {
                        if let Some(mut t) = self.type_of_path(f, Some(x), &l.path, true) {
                            // (`type More Items`, `type Items []Item`: through
                            // the chain to the one written as a collection)
                            for _ in 0..4 {
                                let td = self.def(t);
                                if td.kind != DefKind::TypeAlias || td.rare().elem.is_some() {
                                    break;
                                }
                                let Some(under) = td.value_path.clone() else { break };
                                match self.type_of_path(t.0, td.parent, &under, true) {
                                    Some(u) if u != t => t = u,
                                    _ => break,
                                }
                            }
                            let td = self.def(t);
                            if td.kind == DefKind::TypeAlias && td.rare().elem.is_some() {
                                let e = td.rare().elem.clone()?;
                                let fits = match how {
                                    crate::refs::ITERATED | crate::refs::KEY => !td.keyed,
                                    crate::refs::VALUE => td.keyed,
                                    _ => true,
                                };
                                if how == crate::refs::KEY && td.keyed {
                                    let k = td.rare().key.clone()?;
                                    return typed(t.0, td.parent, &k);
                                }
                                return if fits { typed(t.0, td.parent, &e) } else { None };
                            }
                        }
                    }
                    if let Some(e) = elem {
                        // (the first of a map's pair is its key)
                        if how == crate::refs::KEY && keyed {
                            let key =
                                l.rare().key.clone().or_else(|| param.and_then(|p| p.key.clone()));
                            return key.and_then(|k| typed(f, Some(x), &k));
                        }
                        let fits = match how {
                            crate::refs::ITERATED | crate::refs::KEY => !keyed,
                            crate::refs::VALUE => keyed,
                            _ => true,
                        };
                        return if fits { typed(f, Some(x), &e) } else { None };
                    }
                    // an optional is a collection of at most one
                    // (`opt.ifPresent { it.run() }`)
                    if l.sealed && how != crate::refs::VALUE {
                        return typed(f, Some(x), &l.path);
                    }
                    // another name for a collection: `val ys = xs`
                    let alias = !l.declared
                        && !l.path.is_empty()
                        && l.path[0] != *name
                        && !l.path.is_empty();
                    // (`if let Some(r) = opt`: what an optional gives once
                    // opened is the value, no collection of it)
                    let opened_optional = matches!(l.path.as_slice(),
                        [of, mark] if mark == crate::refs::OPENED
                            && self.local_sealed(f, Some(x), of));
                    if alias && !opened_optional {
                        // (`let a = b; let b = a;`: two names for each other
                        // name no collection; the second time round a local
                        // is not followed again, as in `local_type_at`)
                        if !self.typing.borrow_mut().insert((f, li)) {
                            self.cut.set(true);
                            return None;
                        }
                        let found = self.elem_of_as(f, Some(x), &l.path, how);
                        self.typing.borrow_mut().remove(&(f, li));
                        return found.map(|(t, _)| (t, Confidence::Inferred));
                    }
                    // Rust `value[index]`: the receiver's `Index` impl names
                    // the result through its associated `Output` type.
                    if how == crate::refs::ELEMENT
                        && self.family[f] == Some(Family::Rust)
                        && l.declared
                        && !l.path.is_empty()
                    {
                        let owner = self.type_of_path(f, Some(x), &l.path, true);
                        if let Some(output) = owner
                            .and_then(|c| self.rust_trait_associated_type(c, "Index", "Output"))
                        {
                            return Some((output, Confidence::Extracted));
                        }
                    }
                    // C#: a value of a project type with an enumerator or an
                    // indexer of its own, which the walk below asks
                    // (Python: `__iter__` / `__getitem__`, `python_item`;
                    // Kotlin: `iterator()` / `get`, `kotlin_item`)
                    if !(l.declared
                        && !l.path.is_empty()
                        && (matches!(self.family[f], Some(Family::CSharp | Family::Python))
                            || (self.files.decl(f).lang() == Some(Lang::Kotlin)
                                && how == crate::refs::ITERATED)))
                    {
                        return None;
                    }
                    break;
                }
                cur = defs[x].parent;
            }
        }
        // a field, a call's result, or a chain of collection methods on
        // one (`xs.filter { … }.sortedBy { … }`, `xs.map { it.owner }`)
        if *self.depth.borrow() > 3 {
            self.cut.set(true);
            return None;
        }
        *self.depth.borrow_mut() += 1;
        let recv = self.recv.replace(None);
        let calling = self.calling.replace(false);
        let types = self.types_only.replace(false);
        let mut marked = path.to_vec();
        marked.push(how.to_string());
        let asking = self.asking_elem.replace(true);
        let found = self.resolve_path_inner(f, d, &marked, true, false);
        self.asking_elem.set(asking);
        *self.types_only.borrow_mut() = types;
        *self.calling.borrow_mut() = calling;
        *self.recv.borrow_mut() = recv;
        *self.depth.borrow_mut() -= 1;
        match found {
            Some((Target::Def(t), conf)) if self.def(t).kind.is_class_like() => Some((t, conf)),
            _ => None,
        }
    }

    /// The element type of what definition `p` is declared as or returns.
    fn elem_type_of(&self, p: DefRef) -> Option<DefRef> {
        let def = self.def(p);
        self.type_of_path(p.0, def.parent, def.rare().elem.as_ref()?, true)
            .filter(|t| self.is_type_like(*t))
    }

    /// `val x = xs.first()`: an element of the collection `xs`.
    fn accessed(&self, f: usize, d: usize, l: &crate::facts::Local) -> Option<DefRef> {
        let (method, of) = l.path.split_last()?;
        let lookup = KEY_LOOKUPS.contains(&method.as_str());
        if of.is_empty() || !(lookup || ELEMENT_ACCESSORS.contains(&method.as_str())) {
            return None;
        }
        // (a map's `first()` is an entry; `get(k)` its value)
        let how = if lookup { crate::refs::ELEMENT } else { crate::refs::ITERATED };
        self.elem_of_as(f, Some(d), of, how).map(|(t, _)| t)
    }

    /// Rust's standard `Box::new(value)` holds value's type. A project's own
    /// Box keeps its ordinary return-type resolution instead.
    fn rust_box_new_result(&self, f: usize, d: usize, l: &crate::facts::Local) -> Option<DefRef> {
        if self.family[f] != Some(Family::Rust) || l.path != ["Box", "new"] {
            return None;
        }
        if !matches!(self.resolve_name(f, Some(d), "Box"), None | Some(Target::Ext(..))) {
            return None;
        }
        let crate::facts::Arg::Path(value) = &l.value_args.first()?.kind else { return None };
        self.value_type_of(f, Some(d), value)
    }

    /// The type of a local assigned a call of a function that returns its
    /// own type parameter, bound by an argument: `fun <T> pick(x: T): T`
    /// gives the argument's type, `fun <T> head(xs: List<T>): T` its element's.
    fn bound_result(&self, f: usize, d: usize, l: &crate::facts::Local) -> Option<DefRef> {
        if l.value_args.is_empty() {
            return None;
        }
        let recv = self.recv.replace(None);
        let callee = self.resolve_path(f, Some(d), &l.path, true);
        *self.recv.borrow_mut() = recv;
        let Some((Target::Def(c), _)) = callee else { return None };
        let def = self.def(c);
        if !def.kind.is_callable() {
            return None;
        }
        let ret = self.files.decl(c.0).decl_refs().find(|x| {
            x.from_def == Some(c.1) && x.kind == RefKind::Type && x.context == "return_type"
        })?;
        let [t] = ret.path.as_slice() else { return None };
        if !def.rare().type_params.contains(t) {
            return None;
        }
        for (p, a) in def.plist.iter().zip(&l.value_args) {
            let crate::facts::Arg::Path(q) = &a.kind else { continue };
            if a.label.is_some() {
                break;
            }
            if p.ty.len() == 1 && p.ty[0] == *t {
                return self.value_type_of(f, Some(d), q);
            }
            if p.elem.as_ref().is_some_and(|e| e.len() == 1 && e[0] == *t) {
                return self.elem_of(f, Some(d), q).map(|(x, _)| x);
            }
        }
        None
    }

    /// A special method Python calls without its name (`a + b`, `x in a`,
    /// `a[i]`, `for x in a`): the first of the `|`-separated names of the
    /// path's last part that is a method of the operand's type. A
    /// subscription of a class (`Stack[int]`) is the class's generic form,
    /// no `__getitem__` of its instances.
    fn python_protocol(
        &self,
        f: usize,
        d: Option<usize>,
        path: &[String],
        strict: bool,
    ) -> Option<(Target, Confidence)> {
        let (last, head) = path.split_last()?;
        if head.len() == 1
            && last.starts_with("__getitem__")
            && !self.is_local_name(f, d, &head[0])
            && matches!(self.resolve_path(f, d, head, true), Some((Target::Def(t), _)) if self.def(t).kind.is_class_like())
        {
            return None;
        }
        for name in alternatives(last) {
            let mut q = head.to_vec();
            q.push(name.to_string());
            let found = self.resolve_path(f, d, &q, strict);
            if matches!(found, Some((Target::Def(t), Confidence::Extracted)) if self.def(t).kind.is_callable())
            {
                return found;
            }
        }
        None
    }

    /// The classes of the arguments that give a C++ call its associated
    /// namespaces and hidden friends ([basic.lookup.argdep]).
    fn cpp_argument_classes(
        &self,
        f: usize,
        d: Option<usize>,
        arguments: &[crate::facts::Arg],
    ) -> Vec<DefRef> {
        let mut classes = Vec::new();
        for arg in arguments {
            let crate::facts::Arg::Path(path) = arg else { continue };
            if let Some(c) =
                self.value_type_of(f, d, path).filter(|c| self.def(*c).kind.is_class_like())
            {
                classes.push(c);
            }
        }
        classes.sort_unstable();
        classes.dedup();
        classes
    }

    /// The innermost namespace around each argument class. ADL considers its
    /// direct members, not names a using-directive merely makes visible there.
    fn cpp_associated_namespaces(&self, classes: &[DefRef]) -> Vec<DefRef> {
        let mut namespaces = Vec::new();
        for &c in classes {
            let mut parent = self.def(c).parent;
            while let Some(i) = parent {
                let def = &self.files.decl(c.0).defs()[i];
                if def.kind == DefKind::Namespace {
                    namespaces.push((c.0, i));
                    break;
                }
                parent = def.parent;
            }
        }
        namespaces.sort_unstable();
        namespaces.dedup();
        namespaces
    }

    /// The direct namespace functions ADL adds to an unqualified call.
    fn cpp_namespace_candidates(
        &self,
        f: usize,
        d: Option<usize>,
        name: &str,
        classes: &[DefRef],
        r: &RefFact,
    ) -> Vec<(DefRef, i32)> {
        self.cpp_associated_namespaces(classes)
            .into_iter()
            .flat_map(|ns| self.namespace_members(ns, name))
            .filter(|c| self.def(*c).kind.is_callable())
            .filter_map(|c| self.fit(f, d, c, r).map(|score| (c, score)))
            .collect()
    }

    /// The one best hidden friend of `name` associated with an argument's
    /// class. A friend defined in a class is no ordinary member or namespace
    /// name, but ADL considers it beside the namespace's own functions.
    fn cpp_hidden_friend(
        &self,
        f: usize,
        d: Option<usize>,
        name: &str,
        arguments: &[crate::facts::Arg],
        r: &RefFact,
    ) -> Option<(DefRef, i32)> {
        let classes = self.cpp_argument_classes(f, d, arguments);
        let fits: Vec<(DefRef, i32)> = classes
            .into_iter()
            .flat_map(|c| self.members(c, name))
            .filter(|c| self.def(*c).friend && self.def(*c).kind.is_callable())
            .filter_map(|c| self.fit(f, d, c, r).map(|score| (c, score)))
            .collect();
        let best = self.exact_first(self.top_fits(&fits), r);
        let [one] = best.as_slice() else { return None };
        let score = fits.iter().find(|(c, _)| c == one)?.1;
        Some((*one, score))
    }

    /// An unqualified C++ call considers ordinary lookup and ADL together.
    /// The generic top-level index also contains namespace members, including
    /// names a using-directive makes visible: keep those in the overload set,
    /// but do not let one hide a direct global function. With no visible
    /// function, an explicit template-id is found by ADL alone ([temp.names]).
    fn cpp_unqualified_call(
        &self,
        f: usize,
        d: Option<usize>,
        r: &RefFact,
        strict: bool,
    ) -> Option<(Target, Confidence)> {
        let mut ordinary = self.resolve_path(f, d, &r.path, strict);
        // `add(1)` on an object (a local, a parameter, a field, a variable)
        // of class type: the `operator()` of its class ([over.call])
        let object = self.is_local_name(f, d, &r.path[0])
            || matches!(&ordinary, Some((Target::Def(c), _)) if {
                let k = self.def(*c).kind;
                !k.is_callable() && !k.is_class_like() && k != DefKind::Namespace
            });
        if object {
            let q = [r.path[0].clone(), "operator()".to_string()];
            if let Some(hit) = self.resolve_path(f, d, &q, strict) {
                if matches!(hit, (Target::Def(t), _) if self.def(t).kind.is_callable()) {
                    return Some(hit);
                }
            }
        }
        // A class member found by ordinary lookup turns ADL off, even when a
        // namespace function would be the better overload.
        if matches!(&ordinary, Some((Target::Def(c), _)) if self.def(*c).kind.is_callable() && self.def(*c).parent.is_some_and(|p| self.def((c.0, p)).kind.is_class_like()))
        {
            return ordinary;
        }
        let mut enclosing = Vec::new();
        let mut cur = d;
        let defs = self.files.decl(f).defs();
        if let Some(x) = d {
            if defs[x].parent.is_none() && defs[x].kind.is_callable() {
                if let Some(owner) = defs[x].rare().owner.as_deref() {
                    // An out-of-line definition's namespace comes from its
                    // declarator, not from its lexical parents.
                    enclosing.push(owner.to_string());
                    let mut nested = owner;
                    while let Some((outer, _)) = nested.rsplit_once('.') {
                        enclosing.push(outer.to_string());
                        nested = outer;
                    }
                }
            }
        }
        while let Some(x) = cur {
            if defs[x].kind == DefKind::Namespace {
                enclosing.push(defs[x].qualname.clone());
                // `namespace outer::inner` also opens each namespace named
                // by its flattened qualname's prefixes.
                let mut nested = defs[x].qualname.as_str();
                while let Some((outer, _)) = nested.rsplit_once('.') {
                    enclosing.push(outer.to_string());
                    nested = outer;
                }
            }
            cur = defs[x].parent;
        }
        let unrelated = match &ordinary {
            Some((Target::Def(c), _)) if self.def(*c).kind.is_callable() => {
                self.def(*c).parent.and_then(|p| {
                    // An inline namespace's members are ordinary members of
                    // every namespace around it, not names imported there by
                    // a using-directive ([namespace.def.general]).
                    let mut scope = Some(p);
                    let mut ordinary_here = false;
                    while let Some(i) = scope {
                        let namespace = self.def((c.0, i));
                        if namespace.kind != DefKind::Namespace {
                            break;
                        }
                        if enclosing.contains(&namespace.qualname) {
                            ordinary_here = true;
                            break;
                        }
                        if !self.files.decl(c.0).inline_namespaces().contains(&namespace.start_byte)
                        {
                            break;
                        }
                        scope = namespace.parent;
                    }
                    (self.def((c.0, p)).kind == DefKind::Namespace && !ordinary_here).then_some(*c)
                })
            }
            _ => None,
        };
        // A block using-declaration is an ordinary declaration that hides the
        // outer function, not a using-directive whose nominee a global beats.
        let block_declared = match &ordinary {
            Some((Target::Def(c), _)) => self
                .cpp_using_declaration_candidates(f, d, &r.path[0], true)
                .is_some_and(|candidates| candidates.contains(c)),
            _ => false,
        };
        let unrelated = if block_declared { None } else { unrelated };
        let mut imported = None;
        if unrelated.is_some() {
            let direct = self.top[f]
                .get(&r.path[0])
                .into_iter()
                .flatten()
                .copied()
                .filter(|&i| defs[i].parent.is_none() && defs[i].kind.is_callable())
                .map(|i| (f, i));
            if let Some(global) = self.best(direct) {
                imported = unrelated;
                ordinary = Some((Target::Def(global), Confidence::Extracted));
            }
        }
        let arguments: Vec<crate::facts::Arg> = r.hints.iter().map(|a| a.kind.clone()).collect();
        let classes = self.cpp_argument_classes(f, d, &arguments);
        let mut fits = self.cpp_namespace_candidates(f, d, &r.path[0], &classes, r);
        if let Some(friend) = self.cpp_hidden_friend(f, d, &r.path[0], &arguments, r) {
            fits.push(friend);
        }
        if imported.is_none() && unrelated.is_some() && r.targs > 0 && !fits.is_empty() {
            ordinary = None;
        }
        let ordinary_def = match &ordinary {
            Some((Target::Def(c), _)) if self.def(*c).kind.is_callable() => Some(*c),
            _ => None,
        };
        for c in ordinary_def.into_iter().chain(imported) {
            if let Some(score) = self.fit(f, d, c, r) {
                fits.push((c, score));
            }
        }
        fits.sort_unstable();
        fits.dedup_by_key(|(c, _)| *c);
        if fits.is_empty() {
            return ordinary;
        }
        let best = self.exact_first(self.top_fits(&fits), r);
        if ordinary_def.is_some_and(|c| best.contains(&c)) {
            return ordinary;
        }
        match best.as_slice() {
            [one] => Some((Target::Def(*one), Confidence::Extracted)),
            _ => None,
        }
    }

    /// C++ argument-dependent lookup for an operator expression: the free
    /// operators of the innermost namespace around either operand's class
    /// ([basic.lookup.argdep], [over.match.oper]). The member path has already
    /// had its ordinary candidates tried. The two explicit parameters of a
    /// non-member operator take both operands, reversed for a reversed
    /// equality candidate.
    fn cpp_operator_adl(
        &self,
        f: usize,
        d: Option<usize>,
        r: &RefFact,
    ) -> Option<(Target, Confidence)> {
        let (names, receiver) = r.path.split_last()?;
        let this = crate::facts::Arg::Path(receiver.to_vec());
        // (a unary operator has no other operand: `-a` is `operator-(a)`)
        let mut operands = match r.hints.first().map(|h| h.kind.clone()) {
            Some(other) if r.context == "operator_reversed" => vec![other, this],
            Some(other) => vec![this, other],
            None => vec![this],
        };
        let mut namespaces = Vec::new();
        // (an operator function needs an operand of class or enumeration
        // type: on built-in operands the built-in operator is meant)
        let mut typed = false;
        for arg in &operands {
            let crate::facts::Arg::Path(path) = arg else { continue };
            // (`Flags::A | Flags::B`: an enumerator is a value of its enum)
            let Some(c) = self
                .type_of_path(f, d, path, false)
                .map(|c| match self.def(c).kind {
                    DefKind::EnumMember => self.def(c).parent.map_or(c, |p| (c.0, p)),
                    _ => c,
                })
                .filter(|c| self.def(*c).kind.is_class_like())
            else {
                continue;
            };
            typed = true;
            let mut parent = self.def(c).parent;
            while let Some(i) = parent {
                let def = &self.files.decl(c.0).defs()[i];
                if def.kind == DefKind::Namespace {
                    namespaces.push((c.0, i));
                    break;
                }
                parent = def.parent;
            }
        }
        namespaces.sort_unstable();
        namespaces.dedup();
        let operands_len = operands.len();
        let hints = operands
            .drain(..)
            .map(|kind| crate::facts::ArgFact { label: None, kind, passing: None })
            .collect();
        let mut call = r.clone();
        call.args = u8::try_from(operands_len).ok();
        call.hints = hints;
        let arguments: Vec<crate::facts::Arg> = call.hints.iter().map(|a| a.kind.clone()).collect();
        for name in alternatives(names) {
            let candidates = namespaces.iter().flat_map(|ns| {
                self.namespace_members(*ns, name)
                    .into_iter()
                    .filter(|c| self.def(*c).kind.is_callable())
            });
            if let Some(first) = self.best(candidates) {
                let picked = self.pick_overload(f, d, first, &call);
                if self.fit(f, d, picked[0], &call).is_some() {
                    let conf = if picked.len() == 1 {
                        Confidence::Extracted
                    } else {
                        Confidence::Inferred
                    };
                    return Some((Target::Def(picked[0]), conf));
                }
            }
            if let Some((friend, _)) = self.cpp_hidden_friend(f, d, name, &arguments, &call) {
                return Some((Target::Def(friend), Confidence::Extracted));
            }
            // (the non-member candidates of ordinary unqualified lookup from
            // where the expression is written, which ignores members of the
            // classes around it: [over.match.oper] p3.2)
            if !typed {
                continue;
            }
            if let Some(first) = self.best(self.cpp_nonmember_functions(f, d, name)) {
                let picked = self.pick_overload(f, d, first, &call);
                if self.fit(f, d, picked[0], &call).is_some() {
                    let conf = if picked.len() == 1 {
                        Confidence::Extracted
                    } else {
                        Confidence::Inferred
                    };
                    return Some((Target::Def(picked[0]), conf));
                }
            }
        }
        None
    }

    /// C++: what the operator function `name` of class `c` (or of a base)
    /// returns: `operator[]`, `operator->`, `operator*`.
    fn cpp_operator_result(&self, c: DefRef, name: &str) -> Option<DefRef> {
        let mut at = vec![c];
        for _ in 0..4 {
            let given = at.iter().find_map(|k| {
                self.members(*k, name)
                    .into_iter()
                    .filter(|x| self.def(*x).kind.is_callable())
                    .find_map(|x| self.return_type(x).map(|(r, _)| r))
            });
            if given.is_some() {
                return given;
            }
            at = at.iter().flat_map(|k| self.bases(*k)).collect();
            if at.is_empty() {
                break;
            }
        }
        None
    }

    /// C++ unqualified lookup of a function name that ignores class members:
    /// the functions of the innermost namespace around `d` that has one,
    /// else of the global namespace in the file and the files it includes.
    fn cpp_nonmember_functions(&self, f: usize, d: Option<usize>, name: &str) -> Vec<DefRef> {
        let defs = self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            if defs[x].kind == DefKind::Namespace {
                let found: Vec<DefRef> = self
                    .namespace_members((f, x), name)
                    .into_iter()
                    .filter(|c| {
                        self.def(*c).kind.is_callable()
                            && self
                                .def(*c)
                                .parent
                                .is_some_and(|p| self.def((c.0, p)).kind == DefKind::Namespace)
                    })
                    .collect();
                if !found.is_empty() {
                    return found;
                }
            }
            cur = defs[x].parent;
        }
        let mut files: Vec<usize> = vec![f];
        files.extend(self.scopes[f].imported.iter().copied().filter(|&g| g != f));
        files
            .iter()
            .flat_map(|&g| self.top[g].get(name).into_iter().flatten().map(move |&i| (g, i)))
            .filter(|c| self.def(*c).parent.is_none() && self.def(*c).kind.is_callable())
            .collect()
    }

    /// TS: the type a function's `this` parameter declares (`function
    /// run(this: Repo)`), of the innermost callable around.
    fn ecma_this_param(&self, f: usize, d: Option<usize>) -> Option<DefRef> {
        let defs = self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            if defs[x].kind.is_class_like() {
                return None;
            }
            if defs[x].kind.is_callable() {
                if let Some(p) = defs[x].plist.first().filter(|p| p.name == "this") {
                    let written = p.written.trim().trim_start_matches(':').trim();
                    let path: Vec<String> =
                        written.split('.').map(|s| s.trim().to_string()).collect();
                    return self.type_of_path(f, Some(x), &path, true);
                }
            }
            cur = defs[x].parent;
        }
        None
    }

    /// Whether callable `c` declares that it returns a type parameter its
    /// type binds to itself (`fun tag(x: Any): T` in `Builder<T : Builder<T>>`).
    fn returns_self_param(&self, c: DefRef) -> bool {
        // (TS `set(): this`: the type it is called on)
        if self.family[c.0] == Some(Family::Ecma)
            && self.def(c).written_head.as_deref() == Some("this")
        {
            return true;
        }
        let ret = self.files.decl(c.0).decl_refs().find(|x| {
            x.from_def == Some(c.1) && x.kind == RefKind::Type && x.context == "return_type"
        });
        let Some(ret) = ret.filter(|r| r.path.len() == 1) else { return false };
        // (Python `def __enter__(self: T) -> T`: a type variable the method's
        // own `self` is annotated with)
        if self.files.decl(c.0).lang() == Some(Lang::Python)
            && self.def(c).plist.first().is_some_and(|p| {
                matches!(p.name.as_str(), "self" | "cls") && p.written == ret.path[0]
            })
        {
            return true;
        }
        self.class_of(c.0, Some(c.1))
            .is_some_and(|o| self.def(o).rare().self_params.contains(&ret.path[0]))
    }

    /// The member names used on each name in each definition of file `f`.
    fn used_on(&self, f: usize) -> Rc<UsedOn> {
        // (what file `f`'s references are: a read of that file)
        self.trace.file(f);
        if let Some(known) = self.used_on.borrow().get(&f) {
            return known.clone();
        }
        let mut out: UsedOn = HashMap::new();
        for r in &self.files[f].refs {
            let (Some(d), [head, member, ..]) = (r.from_def, r.path.as_slice()) else { continue };
            if member.starts_with(['(', '[']) || matches!(head.as_str(), "self" | "super" | "()") {
                continue;
            }
            // (an operator written `a + b` or `a upTo b` says nothing of what
            // a is: a library type answers to it as well)
            if r.context.starts_with("operator") {
                continue;
            }
            // called there, or only read
            let called = r.path.len() == 2 && matches!(r.kind, RefKind::Call);
            let names = out.entry((d, head.clone())).or_default();
            match names.iter_mut().find(|(n, _)| n == member) {
                Some(known) => known.1 |= called,
                None => names.push((member.clone(), called)),
            }
        }
        let out = Rc::new(out);
        self.used_on.borrow_mut().insert(f, out.clone());
        out
    }

    /// Whether type `c` answers to `name`: a member of its own or of a base,
    /// or a name it declares without defining (`Def::attrs`).
    ///
    /// `called`: the name is called there, which a field does not answer
    /// (but in Ruby, where reading an attribute is a call).
    fn answers(&self, c: DefRef, name: &str, called: bool, depth: usize) -> bool {
        let strict = called && self.family[c.0] != Some(Family::Ruby);
        self.members(c, name).iter().any(|m| !strict || self.def(*m).kind.is_callable())
            || self.def(c).rare().attrs.iter().any(|a| a == name)
            || (depth > 0
                && self.bases(c).into_iter().any(|b| self.answers(b, name, called, depth - 1)))
    }

    /// The type of a local nothing in the source types, from what is asked of
    /// it: the one type of the project that answers every member name used on
    /// it in its definition. Names the language's own strings and collections
    /// have say nothing, and two names at least must say something. A guess:
    /// duck typing writes no type, and a library's type could answer too.
    fn structural_type(&self, f: usize, d: usize, name: &str) -> Option<DefRef> {
        let key = (f, d, name.to_string());
        if let Some((known, _)) =
            self.structural.borrow().get(&key).filter(|(_, at)| self.trace.valid(*at))
        {
            return *known;
        }
        // a cycle ends here
        self.structural.borrow_mut().insert(key.clone(), (None, trace::ALWAYS));
        let at = self.trace.epoch();
        let found = self.structural_type_uncached(f, d, name);
        self.structural.borrow_mut().insert(key, (found, at));
        found
    }

    fn structural_type_uncached(&self, f: usize, d: usize, name: &str) -> Option<DefRef> {
        let fam = self.family[f]?;
        let used = self.used_on(f);
        let names: Vec<&(String, bool)> = used
            .get(&(d, name.to_string()))
            .into_iter()
            .flatten()
            .filter(|(n, _)| !is_core_member(fam, n))
            .collect();
        if names.len() < 2 {
            return None;
        }
        // every type that has one of the names, then those that answer all
        let mut pool: Vec<DefRef> = Vec::new();
        for (n, _) in &names {
            let defined =
                self.by_name.get(n.as_str()).into_iter().flatten().copied().filter_map(|r| {
                    let x = self.def(r);
                    // the type it is a member of (a Go receiver's, an impl's)
                    (self.family[r.0] == Some(fam) && (x.kind.is_callable() || x.kind.is_state()))
                        .then(|| self.class_of(r.0, Some(r.1)))
                        .flatten()
                });
            let declared = self.attr_owners.get(&(fam, n.clone())).into_iter().flatten().copied();
            pool.extend(defined.chain(declared));
        }
        pool.sort();
        pool.dedup();
        let fits: Vec<DefRef> = pool
            .into_iter()
            .filter(|c| {
                !self.def(*c).anonymous
                    && names.iter().all(|(n, called)| self.answers(*c, n, *called, 4))
            })
            .collect();
        // one type; or one that the others all derive from
        let found = match fits.as_slice() {
            [one] => Some(*one),
            [] => None,
            many => {
                many.iter().copied().find(|b| many.iter().all(|c| c == b || self.is_a(*c, *b, 6)))
            }
        };
        found
    }

    /// A parameter or local whose type is not known: it shadows every outer
    /// name, so nothing is resolved through it.
    fn is_untyped_local(&self, f: usize, d: Option<usize>, name: &str) -> bool {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            if let Some(&li) = self.local_index(&(f, x, name)) {
                return self.local_at(f, li).path.is_empty();
            }
            cur = defs[x].parent;
        }
        false
    }

    /// `this.name` inside a function assigned to an object: another function
    /// of the same file assigned to that object.
    fn object_member(&self, f: usize, d: Option<usize>, name: &str) -> Option<DefRef> {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        let obj = loop {
            let x = cur?;
            if let Some(o) = &defs[x].rare().object {
                break o.clone();
            }
            cur = defs[x].parent;
        };
        let cands: Vec<DefRef> = defs
            .iter()
            .enumerate()
            .filter(|(_, x)| x.name == name && x.rare().object.as_deref() == Some(obj.as_str()))
            .map(|(i, _)| (f, i))
            .collect();
        self.best(cands)
    }

    /// A local assigned something external (`ts := httptest.NewServer()`):
    /// its methods are the external type's, never a project namesake's.
    /// Inline namespaces opened by C++'s nested spelling
    /// `namespace A::inline B { … }`. Unlike an ordinary inline child, B has
    /// no synthetic A block around it: A is its owner, not its parent.
    fn cpp_nested_inline_namespaces(&self, ns: &str) -> Vec<DefRef> {
        let prefix = format!("{ns}.");
        let mut out: Vec<DefRef> = self
            .namespaces
            .iter()
            .filter(|(fam, name)| *fam == Family::C && name.starts_with(&prefix))
            .flat_map(|(_, name)| self.by_qual.get(name).into_iter().flatten().copied())
            .filter(|r| {
                let d = self.def(*r);
                d.kind == DefKind::Namespace
                    && d.rare().owner.as_deref() == Some(ns)
                    && self.files.decl(r.0).inline_namespaces().contains(&d.start_byte)
            })
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// The members named `name` of a namespace: its block's, and in C, C++
    /// and C# those of every block that opens the same namespace
    /// (`namespace cpr { … }` in each header), its own first.
    fn namespace_members(&self, c: DefRef, name: &str) -> Vec<DefRef> {
        let own = self.children[c.0].get(&c.1).and_then(|m| m.get(name));
        let mut out: Vec<DefRef> = own.into_iter().flatten().map(|&k| (c.0, k)).collect();
        // (C# `namespace Shop.Text { … }` is opened by every file that puts a
        // type in it, as a C++ namespace is by every header)
        // (TS: the blocks of a `namespace N` merge, in its file, and across
        // files that are no modules, whose top level is one global scope)
        let Some(fam @ (Family::C | Family::CSharp | Family::Ecma)) = self.family[c.0] else {
            return out;
        };
        let key = qual_key(fam, &self.def(c).qualname);
        for &other in self.by_qual.get(&key).into_iter().flatten() {
            if other == c || self.def(other).kind != DefKind::Namespace {
                continue;
            }
            if fam == Family::Ecma
                && other.0 != c.0
                && (self.ecma_module(c.0) || self.ecma_module(other.0))
            {
                continue;
            }
            let kids = self.children[other.0].get(&other.1).and_then(|m| m.get(name));
            out.extend(kids.into_iter().flatten().map(|&k| (other.0, k)));
        }
        // C++ `inline namespace v2` inside the namespace: its members are the
        // namespace's ([namespace.def])
        if fam == Family::C {
            let blocks: Vec<DefRef> = std::iter::once(c)
                .chain(self.by_qual.get(&key).into_iter().flatten().copied())
                .collect();
            for b in blocks {
                let inline = &self.files.decl(b.0).inline_namespaces();
                if inline.is_empty() {
                    continue;
                }
                for kids in self.children[b.0].get(&b.1).into_iter().flat_map(|m| m.values()) {
                    for &k in kids {
                        let d = &self.files.decl(b.0).defs()[k];
                        if d.kind == DefKind::Namespace && inline.contains(&d.start_byte) {
                            // Inline membership is transitive, and every
                            // block reopening the inline child contributes.
                            out.extend(self.namespace_members((b.0, k), name));
                        }
                    }
                }
            }
            for inline in self.cpp_nested_inline_namespaces(&self.def(c).qualname) {
                out.extend(self.namespace_members(inline, name));
            }
            out.sort();
            out.dedup();
        }
        // a method defined for a type in the block (`Response Session::Get()
        // { … }` inside `namespace cpr { }`) is the type's, no name of the
        // namespace
        out.retain(|m| {
            let d = self.def(*m);
            !(d.rare().owner.is_some() && d.kind.is_callable())
        });
        out
    }

    /// Qualified namespace lookup adds using-directives only when the namespace
    /// itself declares nothing of the name. Unqualified lookup and ADL keep
    /// `namespace_members`, whose direct declarations have their own rules.
    fn qualified_namespace_members(&self, c: DefRef, name: &str) -> Vec<DefRef> {
        let direct = self.namespace_members(c, name);
        if !direct.is_empty() || self.files.decl(c.0).lang() != Some(Lang::Cpp) {
            return direct;
        }
        let mut out = self.cpp_using_namespace_members(c, name, &mut HashSet::new());
        out.sort();
        out.dedup();
        out
    }

    fn cpp_using_namespace_members(
        &self,
        c: DefRef,
        name: &str,
        visited: &mut HashSet<DefRef>,
    ) -> Vec<DefRef> {
        let f = c.0;
        let key = qual_key(Family::C, &self.def(c).qualname);
        let blocks: Vec<DefRef> = std::iter::once(c)
            .chain(self.by_qual.get(&key).into_iter().flatten().copied())
            .filter(|ns| {
                self.def(*ns).kind == DefKind::Namespace
                    && (ns.0 == f || self.scopes[f].imported.contains(&ns.0))
            })
            .collect();
        let mut out = Vec::new();
        for b in blocks {
            if !visited.insert(b) {
                continue;
            }
            let scope = (self.def(b).start_byte, self.def(b).end_byte);
            for imp in self
                .files
                .decl(b.0)
                .imports()
                .iter()
                .filter(|imp| imp.form == ImportForm::Wildcard && imp.scope == Some(scope))
            {
                for ns in self
                    .by_qual
                    .get(&qual_key(Family::C, &imp.module))
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|ns| {
                        self.def(*ns).kind == DefKind::Namespace
                            && (ns.0 == f || self.scopes[f].imported.contains(&ns.0))
                    })
                {
                    let direct: Vec<DefRef> = self
                        .namespace_members(ns, name)
                        .into_iter()
                        .filter(|r| r.0 == f || self.scopes[f].imported.contains(&r.0))
                        .collect();
                    if direct.is_empty() {
                        out.extend(self.cpp_using_namespace_members(ns, name, visited));
                    } else {
                        out.extend(direct);
                    }
                }
            }
            for imp in self
                .files
                .decl(b.0)
                .imports()
                .iter()
                .filter(|imp| imp.form == ImportForm::From && imp.scope == Some(scope))
            {
                for (imported, alias) in &imp.names {
                    if alias.as_deref().unwrap_or(imported) != name {
                        continue;
                    }
                    for ns in self
                        .by_qual
                        .get(&qual_key(Family::C, &imp.module))
                        .into_iter()
                        .flatten()
                        .copied()
                        .filter(|ns| {
                            self.def(*ns).kind == DefKind::Namespace
                                && (ns.0 == f || self.scopes[f].imported.contains(&ns.0))
                        })
                    {
                        out.extend(
                            self.namespace_members(ns, imported)
                                .into_iter()
                                .filter(|r| r.0 == f || self.scopes[f].imported.contains(&r.0))
                                // The declaration nominates the overloads in
                                // scope at its locus, not later same-file ones.
                                .filter(|r| r.0 != b.0 || self.def(*r).start_byte < imp.byte),
                        );
                    }
                }
            }
        }
        out
    }

    /// The class whose body directly holds a C++ using-declaration. The fact's
    /// scope is the field list, while the definition spans the whole class.
    fn cpp_class_using_owner(&self, f: usize, imp: &crate::facts::ImportFact) -> Option<DefRef> {
        if self.files.decl(f).lang() != Some(Lang::Cpp) || imp.form != ImportForm::From {
            return None;
        }
        let (lo, hi) = imp.scope?;
        self.files
            .decl(f)
            .defs()
            .iter()
            .enumerate()
            .filter(|(_, def)| {
                def.kind.is_class_like() && def.start_byte <= lo && hi <= def.end_byte
            })
            .min_by_key(|(_, def)| def.end_byte - def.start_byte)
            .map(|(i, _)| (f, i))
    }

    /// A C++ class using-declaration can make an enumerator a member of the
    /// class's lookup scope. Keep this narrow: other nominated class members
    /// (base functions, fields and inherited constructors) have their own rules.
    fn cpp_class_using_enumerator(&self, c: DefRef, name: &str) -> Option<DefRef> {
        let f = c.0;
        let mut out = Vec::new();
        for imp in self.files.decl(f).imports().iter().filter(|imp| {
            self.cpp_class_using_owner(f, imp) == Some(c)
                && imp.names.iter().any(|(n, alias)| alias.as_deref().unwrap_or(n) == name)
        }) {
            for (imported, _) in &imp.names {
                for e in self
                    .by_qual
                    .get(&qual_key(Family::C, &imp.module))
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|e| {
                        self.def(*e).kind == DefKind::Enum
                            && (e.0 == f || self.scopes[f].imported.contains(&e.0))
                            && (e.0 != f || self.def(*e).start_byte < imp.byte)
                    })
                {
                    out.extend(self.members(e, imported).into_iter().filter(|m| {
                        self.def(*m).kind == DefKind::EnumMember
                            && (m.0 == f || self.scopes[f].imported.contains(&m.0))
                            && (m.0 != f || self.def(*m).start_byte < imp.byte)
                    }));
                }
            }
        }
        self.best(out)
    }

    /// The overloads a C++ using-declaration nominates for a bare name. Block
    /// declarations are looked up separately from file-scope ones: the former
    /// hide outer names, while the latter join namespace-scope lookup. The
    /// nominated set is fixed at each declaration's locus.
    fn cpp_using_declaration_candidates(
        &self,
        f: usize,
        d: Option<usize>,
        name: &str,
        block: bool,
    ) -> Option<Vec<DefRef>> {
        if self.files.decl(f).lang() != Some(Lang::Cpp) {
            return None;
        }
        let defs = self.files.decl(f).defs();
        let site = (*self.site.borrow()).filter(|(sf, _)| *sf == f).map(|(_, at)| at);
        let home = d.map(|x| (defs[x].start_byte, defs[x].end_byte));
        let at = site.or(home.map(|(a, _)| a));
        let imports = self.files.decl(f).imports();
        let eligible = |imp: &crate::facts::ImportFact| {
            imp.form == ImportForm::From
                && imp.scope.is_some() == block
                && imp.names.iter().any(|(n, alias)| alias.as_deref().unwrap_or(n) == name)
                && at.is_none_or(|at| imp.byte <= at)
                && if block {
                    let Some((lo, hi)) = imp.scope else { return false };
                    let in_scope = match (site, home) {
                        (Some(at), _) => lo <= at && at < hi,
                        (None, Some((a, b))) => a <= lo && hi <= b,
                        _ => false,
                    };
                    // Namespace-body declarations participate in namespace
                    // lookup, not in the closer block-declaration rule.
                    in_scope
                        && !defs.iter().any(|def| {
                            def.kind == DefKind::Namespace
                                && (def.start_byte, def.end_byte) == (lo, hi)
                        })
                } else {
                    true
                }
        };
        let selected = if block {
            imports
                .iter()
                .filter(|imp| eligible(imp))
                .filter_map(|imp| imp.scope)
                .min_by_key(|(lo, hi)| hi - lo)
        } else {
            None
        };
        if block && selected.is_none() {
            return None;
        }
        let mut out = Vec::new();
        for imp in imports.iter().filter(|imp| eligible(imp) && imp.scope == selected) {
            for (imported, _) in &imp.names {
                for ns in self
                    .by_qual
                    .get(&qual_key(Family::C, &imp.module))
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|ns| {
                        self.def(*ns).kind == DefKind::Namespace
                            && (ns.0 == f || self.scopes[f].imported.contains(&ns.0))
                    })
                {
                    out.extend(
                        self.namespace_members(ns, imported)
                            .into_iter()
                            .filter(|r| r.0 == f || self.scopes[f].imported.contains(&r.0))
                            .filter(|r| r.0 != f || self.def(*r).start_byte < imp.byte),
                    );
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        (!out.is_empty()).then_some(out)
    }

    /// The namespace a visible C++ alias names. Its target is looked up among
    /// namespaces only: a local class or variable of the same name hides none.
    fn namespace_alias(
        &self,
        f: usize,
        d: Option<usize>,
        name: &str,
        depth: usize,
    ) -> Option<DefRef> {
        if depth == 0 || self.is_local_name(f, d, name) {
            return None;
        }
        let of = self.files.decl(f).ns_aliases().iter().find(|(a, _)| a == name)?.1.clone();
        let defs = self.files.decl(f).defs();
        let visible = defs.iter().any(|def| {
            def.kind == DefKind::Namespace
                && def.name == name
                && def
                    .parent
                    .is_none_or(|p| std::iter::successors(d, |x| defs[*x].parent).any(|x| x == p))
        });
        if !visible {
            return None;
        }
        self.namespace_target(f, d, &of, depth - 1)
    }

    /// A namespace named by a C++ alias's (possibly qualified) target.
    fn namespace_target(
        &self,
        f: usize,
        d: Option<usize>,
        path: &[String],
        depth: usize,
    ) -> Option<DefRef> {
        if path.is_empty() || depth == 0 {
            return None;
        }
        if path.len() == 1 {
            if let Some(alias) = self.namespace_alias(f, d, &path[0], depth) {
                return Some(alias);
            }
        }
        let defs = self.files.decl(f).defs();
        let mut prefixes = Vec::new();
        let mut cur = d;
        while let Some(x) = cur {
            if defs[x].kind == DefKind::Namespace {
                prefixes.push(format!("{}.", defs[x].qualname));
            }
            cur = defs[x].parent;
        }
        prefixes.push(String::new());
        for pre in prefixes {
            let key = format!("{pre}{}", path.join("."));
            let found =
                self.by_qual.get(&qual_key(Family::C, &key)).into_iter().flatten().copied().filter(
                    |r| {
                        self.def(*r).kind == DefKind::Namespace
                            && self
                                .files
                                .decl(r.0)
                                .ns_aliases()
                                .iter()
                                .all(|(a, _)| a != &self.def(*r).name)
                    },
                );
            if let Some(found) = self.best(found) {
                return Some(found);
            }
        }
        None
    }

    /// The other specializations of the C++ template `c` is one of (and the
    /// template itself): `AsyncWrapper<T, false>` beside `AsyncWrapper<T, true>`.
    fn specializations(&self, c: DefRef) -> Vec<DefRef> {
        let d = self.def(c);
        if self.family[c.0] != Some(Family::C) || !d.kind.is_class_like() {
            return Vec::new();
        }
        let q = specialized(&d.qualname).unwrap_or(&d.qualname);
        let mut out: Vec<DefRef> = self
            .by_qual
            .get(&qual_key(Family::C, q))
            .into_iter()
            .flatten()
            .copied()
            .filter(|o| *o != c && self.def(*o).kind.is_class_like())
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// Of `t` and the other specializations of its template, the one the
    /// written arguments fit (`<Response, true>` fits `<T, true>`, not `<T,
    /// false>`): a value argument must be the same, a type one fits any. `t`
    /// when none or several fit.
    fn specialization_for(&self, t: DefRef, args: &[String]) -> DefRef {
        if args.is_empty() {
            return t;
        }
        let mut all = vec![t];
        all.extend(self.specializations(t));
        let fits: Vec<DefRef> = all
            .into_iter()
            .filter(|c| {
                let spec = specialization_args(&self.def(*c).name);
                !spec.is_empty()
                    && spec
                        .iter()
                        .enumerate()
                        .all(|(i, s)| !literal_arg(s) || args.get(i).is_some_and(|a| a == s))
            })
            .collect();
        match fits.as_slice() {
            [one] => *one,
            _ => t,
        }
    }

    /// The slot of a struct a `SlotFact` fills: the field of the holder's
    /// type it names, or the one at its position among the struct's fields
    /// (data fields count) when the initializer gives none. A slot is a
    /// function pointer, so a callable definition of its struct.
    fn slot_of(&self, f: usize, s: &crate::facts::SlotFact) -> Option<DefRef> {
        // the holder's struct, or a field of an anonymous struct type (`ac->ev`
        // of `struct { … } ev;`), which answers for its members
        let t = match self.type_of_path(f, s.from_def, &s.holder, false) {
            Some(t) if self.def(t).kind.is_class_like() => t,
            _ => match self.resolve_path(f, s.from_def, &s.holder, true) {
                Some((Target::Def(x), _)) if self.def(x).rare().inline_body.is_some() => x,
                _ => return None,
            },
        };
        let inline = self.def(t).rare().inline_body;
        // (an anonymous struct's members are the outer struct's, in its body)
        let (owner, range) = match inline {
            Some(r) => (self.def(t).parent.map(|p| (t.0, p))?, Some(r)),
            None => (t, None),
        };
        let slot = match (&s.field, s.position) {
            (Some(name), _) if inline.is_some() => self.best(self.members(t, name))?,
            (Some(name), _) => self.class_member(t, name, 2)?,
            (None, Some(i)) => {
                let mut fields: Vec<DefRef> = self.children[owner.0]
                    .get(&owner.1)
                    .into_iter()
                    .flat_map(|m| m.values().flatten())
                    .map(|&d| (owner.0, d))
                    .filter(|c| {
                        let x = self.def(*c);
                        let inside =
                            range.is_none_or(|(lo, hi)| lo <= x.start_byte && x.end_byte <= hi);
                        inside
                            && (x.kind.is_state()
                                || (x.kind.is_callable() && x.kind != DefKind::Constructor))
                    })
                    .collect();
                fields.sort_by_key(|c| self.def(*c).start_byte);
                fields.dedup();
                *fields.get(usize::try_from(i).ok()?)?
            }
            _ => return None,
        };
        self.def(slot).kind.is_callable().then_some(slot)
    }

    /// JS `this.lookup()` in an ES5 constructor `function View() {…}`: the
    /// function assigned to `View.prototype.lookup` (`Def::object` `View`).
    fn constructor_member(&self, f: usize, d: Option<usize>, name: &str) -> Option<DefRef> {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            if defs[x].kind.is_callable() && defs[x].rare().object.is_none() {
                let ctor = defs[x].name.as_str();
                let cands: Vec<DefRef> = defs
                    .iter()
                    .enumerate()
                    .filter(|(_, y)| y.name == name && y.rare().object.as_deref() == Some(ctor))
                    .map(|(i, _)| (f, i))
                    .collect();
                if !cands.is_empty() {
                    return self.best(cands);
                }
            }
            cur = defs[x].parent;
        }
        None
    }

    /// JS `this.x` in a function expression no definition holds, by what the
    /// function is attached to (`RefFact::this_of`): `app[method] = function
    /// () { this.route() }` is `app.route`; a callback a Mongoose schema is
    /// handed (`UserSchema.path('name').validate(function () {
    /// this.skipValidation() })`) runs on a document, whose methods are the
    /// file's `UserSchema.methods`, `INFERRED`.
    fn this_of_member(&self, f: usize, name: &str) -> Option<(DefRef, Confidence)> {
        let of = (*self.cur.borrow())
            .filter(|(cf, _)| *cf == f)
            .and_then(|(cf, ri)| self.files[cf].refs[ri].rare().this_of.clone())?;
        let defs = &self.files.decl(f).defs();
        let named = |object: &str| -> Vec<DefRef> {
            defs.iter()
                .enumerate()
                .filter(|(_, y)| y.name == name && y.rare().object.as_deref() == Some(object))
                .map(|(i, _)| (f, i))
                .collect()
        };
        let head = of.first()?;
        if of.len() == 1 {
            return self.best(named(head)).map(|m| (m, Confidence::Extracted));
        }
        let schema = defs.iter().any(|y| {
            y.name == *head
                && y.kind.is_state()
                && y.value_path.as_deref().is_some_and(|v| v.last().is_some_and(|s| s == "Schema"))
        });
        schema.then(|| self.best(named("methods"))).flatten().map(|m| (m, Confidence::Inferred))
    }

    /// JS: a member of what a framework hands a function. A parameter named
    /// `req` / `request` (`res` / `response`) of no written type, in a
    /// project that builds the framework's request (response) object
    /// itself, express's `Object.create(http.IncomingMessage.prototype)`:
    /// the functions assigned to that object, or to an `app.request`
    /// (`app.response`). A local constructing a Mongoose model (`new
    /// Article(…)`, `Article` a `mongoose.model('Article')`): a function of
    /// the `methods` of the schema the model is registered with.
    fn handed_member(&self, f: usize, d: Option<usize>, head: &str, name: &str) -> Option<DefRef> {
        if self.local_type(f, d, head).is_some() {
            return None;
        }
        let bare = head.split('@').next().unwrap_or(head);
        let untyped = head.contains('@') || self.is_untyped_local(f, d, head);
        let proto = match bare {
            "req" | "request" if untyped => Some(("IncomingMessage", "request")),
            "res" | "response" if untyped => Some(("ServerResponse", "response")),
            _ => None,
        };
        if let Some((created, alias)) = proto {
            let mut cands: Vec<DefRef> = Vec::new();
            let mut built = false;
            let objects = self.created_from.get(created).into_iter().flatten();
            for (g, obj) in objects.filter(|(g, _)| self.family[*g] == Some(Family::Ecma)) {
                built = true;
                let members = self.object_members.get(&(obj.clone(), name.to_string()));
                cands.extend(members.into_iter().flatten().filter(|m| m.0 == *g).copied());
            }
            // (only a project that builds the object itself)
            if !built {
                return None;
            }
            // (`app.response.message = function`: what the app adds to them)
            let added = self.object_members.get(&(alias.to_string(), name.to_string()));
            cands.extend(
                added
                    .into_iter()
                    .flatten()
                    .filter(|m| self.family[m.0] == Some(Family::Ecma))
                    .copied(),
            );
            return self.best(cands);
        }
        // the document a Mongoose model's static hands its callback (`User.
        // load(options, function (err, user) {…})`: the second parameter)
        if let Some((bare, at)) = head.split_once('@') {
            let at: usize = at.parse().ok()?;
            let (_, callee, params) = self.files[f].callbacks.iter().find(|(b, ..)| *b == at)?;
            if params.iter().position(|p| p == bare) != Some(1) || callee.len() != 2 {
                return None;
            }
            let Some(Target::Def(v)) = self.resolve_name(f, d, &callee[0]) else { return None };
            let model = self.def(v).rare().model_name.clone()?;
            return self.model_method(&model, name);
        }
        // a document of a Mongoose model
        let path = self.local_path(f, d, head)?;
        let [model] = path.as_slice() else { return None };
        let Some(Target::Def(v)) = self.resolve_name(f, d, model) else { return None };
        let registered = self.def(v).rare().model_name.clone()?;
        self.model_method(&registered, name)
    }

    /// A function of the `methods` of the schema the Mongoose model
    /// `model` is registered with (`mongoose.model('Article', ArticleSchema)`).
    fn model_method(&self, model: &str, name: &str) -> Option<DefRef> {
        let mut cands: Vec<DefRef> = Vec::new();
        let methods = self.object_members.get(&("methods".to_string(), name.to_string()));
        let methods: Vec<DefRef> = methods.into_iter().flatten().copied().collect();
        for g in self.model_files.get(model).into_iter().flatten() {
            cands.extend(methods.iter().filter(|m| m.0 == *g).copied());
        }
        self.best(cands)
    }

    /// Whether the project builds a framework's request or response object
    /// itself (`Object.create(http.IncomingMessage.prototype)`).
    fn builds_framework_object(&self) -> bool {
        self.created_from.contains_key("IncomingMessage")
            || self.created_from.contains_key("ServerResponse")
    }

    /// JS `req.article.removeComment()`, `const article = req.article`: the
    /// receiver is a property of the request that project code assigns
    /// (`req.article = yield Article.load(id)` in a middleware).
    fn attached_to_request(&self, f: usize, d: Option<usize>, path: &[String]) -> bool {
        let is_req = |h: &str| matches!(h.split('@').next().unwrap_or(h), "req" | "request");
        let prop = match path {
            [h, p, ..] if is_req(h) && path.len() >= 3 => Some(p.clone()),
            [h, ..] => self
                .local_path(f, d, h)
                .and_then(|lp| match lp.as_slice() {
                    [r, p] if is_req(r) => Some(p.clone()),
                    _ => None,
                })
                .or_else(|| {
                    // (`const article = req.article`, which makes no typed
                    // local)
                    self.files[f]
                        .request_aliases
                        .iter()
                        .find(|(n, _)| n == h)
                        .map(|(_, p)| p.clone())
                }),
            _ => None,
        };
        let Some(prop) = prop else { return false };
        self.request_props.contains(&prop)
    }

    /// The path a local's declaration gives it (its type as written).
    fn local_path(&self, f: usize, d: Option<usize>, name: &str) -> Option<&Vec<String>> {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            if let Some(&li) = self.local_index(&(f, x, name)) {
                return Some(&self.local_at(f, li).path);
            }
            cur = defs[x].parent;
        }
        None
    }

    /// `local_path` of the local of the name in force where the use is.
    fn local_path_in_force(&self, f: usize, d: Option<usize>, name: &str) -> Option<Vec<String>> {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            if let Some(&li) = self.local_index(&(f, x, name)) {
                let li = self.local_in_force(f, x, name, li);
                return Some(self.local_at(f, li).path.clone());
            }
            cur = defs[x].parent;
        }
        None
    }

    /// The first name of the type a local's declaration writes (C, C++:
    /// `std` of `std::promise<void> release;`).
    fn local_written_head(&self, f: usize, d: Option<usize>, name: &str) -> Option<&str> {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            if let Some(&li) = self.local_index(&(f, x, name)) {
                return self.local_at(f, li).rare().written_head.as_deref();
            }
            cur = defs[x].parent;
        }
        None
    }

    /// C++: what an argument is, as `(base, shape, rvalue)` (see
    /// `ParamFact::cpp_type`): a literal's type, or a local's or
    /// parameter's declared type.
    fn cpp_given_type(
        &self,
        f: usize,
        d: Option<usize>,
        a: &crate::facts::Arg,
    ) -> Option<(String, String, bool)> {
        use crate::facts::Arg;
        let lit = |b: &str, s: &str| Some((b.to_string(), s.to_string(), true));
        match a {
            Arg::Int => lit("int", ""),
            Arg::Num => lit("double", ""),
            Arg::Char => lit("char", ""),
            Arg::Bool => lit("bool", ""),
            // (C++ `'a'` and `"a"` are both `Arg::Str`: `arg_fits` tells)
            Arg::Path(p) if p.len() == 1 => {
                let defs = &self.files.decl(f).defs();
                let mut cur = d;
                while let Some(x) = cur {
                    if let Some(written) = defs[x]
                        .plist
                        .iter()
                        .find(|q| q.name == p[0])
                        .and_then(|q| q.cpp_type.as_deref())
                    {
                        let (b, s) = written.split_once('|')?;
                        return Some((b.to_string(), s.to_string(), false));
                    }
                    if let Some(&li) = self.local_index(&(f, x, &p[0][..])) {
                        let written = self.local_at(f, li).rare().cpp_type.clone()?;
                        let (b, s) = written.split_once('|')?;
                        return Some((b.to_string(), s.to_string(), false));
                    }
                    cur = defs[x].parent;
                }
                // (`Payload()` is given as the class's name: a temporary)
                let c = self.type_of_path(f, d, p, false)?;
                let def = self.def(c);
                (def.kind.is_class_like() && def.name == p[0])
                    .then(|| (p[0].clone(), String::new(), true))
            }
            _ => None,
        }
    }

    /// C++: how many steps of inheritance lead from the class an argument
    /// is (or points at) to the parameter's class, with as many pointers.
    fn cpp_base_distance(
        &self,
        f: usize,
        d: Option<usize>,
        c: DefRef,
        given: &(String, String, bool),
        param: &str,
    ) -> Option<usize> {
        let (pb, ps) = param.split_once('|')?;
        let ptrs = |s: &str| s.chars().filter(|x| *x == '*').count();
        if ptrs(&given.1) != ptrs(ps) {
            return None;
        }
        let path =
            |t: &str| -> Vec<String> { t.split("::").map(|x| x.trim().to_string()).collect() };
        let from = self.type_of_path(f, d, &path(&given.0), true)?;
        let to = self.type_of_path(c.0, Some(c.1), &path(pb), true)?;
        if from == to {
            return None;
        }
        let mut level = vec![from];
        let mut seen = HashSet::new();
        for dist in 1..=8 {
            let mut next = Vec::new();
            for x in level {
                for b in self.written_bases(x) {
                    if b == to {
                        return Some(dist);
                    }
                    if seen.insert(b) {
                        next.push(b);
                    }
                }
            }
            if next.is_empty() {
                return None;
            }
            level = next;
        }
        None
    }

    fn is_external_local(&self, f: usize, d: Option<usize>, name: &str) -> bool {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            if let Some(&li) = self.local_index(&(f, x, name)) {
                let l = &self.local_at(f, li);
                let head = l.path.first().map(String::as_str).unwrap_or("");
                if head.is_empty() || matches!(head, "self" | "super" | "()") {
                    return false;
                }
                return matches!(self.resolve_name(f, Some(x), head), Some(Target::Ext(_, _)));
            }
            cur = defs[x].parent;
        }
        false
    }

    /// A local written with a type whose capital head names nothing of the
    /// project (`$p = new \ReflectionProperty(…)`, `let a: SocketAddr`): a
    /// library's type the file imports by no name the engine reads.
    fn is_outside_local(&self, f: usize, d: Option<usize>, name: &str) -> bool {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            if let Some(&li) = self.local_index(&(f, x, name)) {
                let l = &self.local_at(f, li);
                // (PHP `new \\ReflectionProperty(…)`: the global namespace's
                // `\\` is no part of the name)
                let start = usize::from(l.path.first().is_some_and(|h| h == "\\"));
                let head = l.path.get(start).map(String::as_str).unwrap_or("");
                if start == 1 {
                    return head.chars().next().is_some_and(|c| c.is_uppercase())
                        && matches!(
                            self.resolve_path(f, Some(x), &l.path[..2], true),
                            Some((Target::Ext(..), _)) | None
                        );
                }
                return head.chars().next().is_some_and(|c| c.is_uppercase())
                    && !self.by_name.contains_key(head)
                    && !self.is_local_name(f, Some(x), head)
                    && self.resolve_name(f, Some(x), head).is_none();
            }
            cur = defs[x].parent;
        }
        false
    }

    /// Whether `recv` (a path with its last name taken off) is something the
    /// source writes with a library's type: the result of a project function
    /// declared to return one, a field or variable declared as one, or a local
    /// assigned such a thing.
    fn receiver_is_library(&self, f: usize, d: Option<usize>, recv: &[String]) -> bool {
        let held: Vec<String>;
        let mut recv = recv;
        if let [name] = recv {
            let defs = &self.files.decl(f).defs();
            let mut cur = d;
            let mut local = None;
            while let Some(x) = cur {
                if let Some(&li) = self.local_index(&(f, x, &name[..])) {
                    local = Some(self.local_in_force(f, x, name, li));
                    break;
                }
                cur = defs[x].parent;
            }
            match local {
                Some(li) if !self.local_at(f, li).declared => {
                    held = self.local_at(f, li).path.clone();
                    recv = &held;
                }
                // (`var buf bytes.Buffer`: declared with a library's type)
                Some(li) => {
                    let head = self.local_at(f, li).path.first();
                    // (written through an import, or a name the project has
                    // nothing of: `bytes.Buffer`, `Buffer`)
                    return head.is_some_and(|h| {
                        !self.is_local_name(f, d, h)
                            && match self.resolve_name(f, d, h) {
                                Some(Target::Ext(..)) => true,
                                None => !self.by_name.contains_key(h.as_str()),
                                _ => false,
                            }
                    });
                }
                None => {}
            }
        }
        let callee = match recv.split_last() {
            Some((last, before)) if last == "()" => before,
            _ => recv,
        };
        if callee.is_empty() || callee.iter().any(|s| s.starts_with('[')) {
            return false;
        }
        let guessed = self.guessed.get();
        let calling = self.calling.replace(false);
        let at = self.resolve_path_inner(f, d, callee, false, false);
        *self.calling.borrow_mut() = calling;
        self.guessed.set(guessed);
        matches!(at, Some((Target::Def(x), Confidence::Extracted)) if self.library_typed(x))
    }

    /// Whether what a field or variable holds, or a function returns, is
    /// written as a type the project does not define.
    fn library_typed(&self, x: DefRef) -> bool {
        let def = self.def(x);
        let written = if def.kind.is_callable() {
            self.return_path(x)
        } else if def.kind.is_state() {
            def.declared_type.as_ref()
        } else {
            None
        };
        // (Python `-> Any`, `x: Any`: anything, so nothing a library defines)
        let written = written.filter(|p| {
            !(self.family[x.0] == Some(Family::Python) && p.last().is_some_and(|s| s == "Any"))
        });
        let Some(head) = written.and_then(|p| p.first()) else { return false };
        match self.resolve_name(x.0, def.parent, head) {
            Some(Target::Ext(..)) => true,
            // (Rust: `s: String`, `n: u32`, named by the prelude or the language)
            None => {
                self.family[x.0] == Some(Family::Rust)
                    && (RUST_PRIMITIVES.contains(&head.as_str())
                        || RUST_PRELUDE_TYPES.contains(&head.as_str()))
            }
            _ => false,
        }
    }

    /// A local that does not hide the outer name: a plain assignment where
    /// assigning declares nothing, or, for a bare call (`called`), a local
    /// with a written type (`baseUrl(…)` beside `String baseUrl` calls the
    /// method, not the string) or one assigned from the outer thing of its own
    /// name (`let agent = agent();`: the call is the function's; a longer
    /// initializer is `own_initializer`'s).
    fn local_keeps_outer(&self, f: usize, d: Option<usize>, name: &str, called: bool) -> bool {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            if let Some(&li) = self.local_index(&(f, x, name)) {
                let l = &self.local_at(f, li);
                // (a use written before the local is declared is no use of
                // it: `stream(…)` above `val stream = response.body()`)
                // (where a declaration is what makes a local: an assignment
                // can be one of several, a comprehension binds after its use;
                // in Ruby the first assignment the parser meets makes the
                // local, so a use above it is a method call)
                let declares = !matches!(self.family[f], Some(Family::Python | Family::Php));
                let first = self.first_declared(f, x, name, li);
                let before =
                    declares && (*self.site.borrow()).is_some_and(|(sf, at)| sf == f && at < first);
                // C, C++: a variable hides a function of its name (they share
                // one scope), unless it is of a project type, where the walk
                // has no call operator to name
                if called
                    && !before
                    && l.declared
                    && self.family[f] == Some(Family::C)
                    && self
                        .local_type(f, d, name)
                        .is_none_or(|(t, _)| !self.def(t).kind.is_class_like())
                {
                    return false;
                }
                // (`baseUrl(…)` beside `String baseUrl`: only where methods
                // and variables are names of two kinds; anywhere else the
                // call is of the local, whatever its type says)
                let two_kinds =
                    matches!(self.files.decl(f).lang(), Some(Lang::Java | Lang::Kotlin));
                // (Python `check = None` beside `def check(…):` in one
                // function: a `def` binds the name as an assignment does, 4.2.1,
                // so the name can be that function wherever it is used)
                let own_def = self.family[f] == Some(Family::Python)
                    && self.children[f]
                        .get(&x)
                        .and_then(|m| m.get(name))
                        .into_iter()
                        .flatten()
                        .any(|&c| defs[c].kind.is_callable() || defs[c].kind.is_class_like());
                return l.assigned
                    || own_def
                    || before
                    || (called
                        && ((l.declared && two_kinds)
                            || l.path.first().is_some_and(|h| h == name)));
            }
            cur = defs[x].parent;
        }
        false
    }

    /// A Rust item of the block around the current use shadows a generic
    /// parameter of the enclosing function, throughout that block.
    fn rust_block_item_in_scope(&self, f: usize, d: Option<usize>, name: &str) -> bool {
        if self.family[f] != Some(Family::Rust) {
            return false;
        }
        let defs = &self.files.decl(f).defs();
        let Some(line) = (*self.cur.borrow())
            .filter(|(cf, _)| *cf == f)
            .map(|(cf, ri)| self.files[cf].refs[ri].line)
        else {
            return false;
        };
        std::iter::successors(d, |x| defs[*x].parent).any(|x| {
            self.children[f]
                .get(&x)
                .and_then(|m| m.get(name))
                .into_iter()
                .flatten()
                .any(|&i| defs[i].rare().scope_lines.is_some_and(|(a, b)| a <= line && line <= b))
        })
    }

    /// A member supplied by any C# constraint of a type parameter. Constraints
    /// are a closed effective-member set: another type parameter contributes
    /// its own constraints recursively, and a class constraint contributes its
    /// inherited members too.
    fn csharp_type_param_member(
        &self,
        f: usize,
        d: Option<usize>,
        param: &str,
        name: &str,
        depth: usize,
    ) -> Option<DefRef> {
        if depth == 0 {
            return None;
        }
        let (x, first) = self.type_param_around(f, d, param)?;
        let def = &self.files.decl(f).defs()[x];
        let i = def.rare().type_params.iter().position(|p| p == param)?;
        let mut bounds = def.rare().type_bounds_all.get(i).cloned().unwrap_or_default();
        if bounds.is_empty() {
            bounds.extend(first);
        }
        for bound in bounds {
            if bound.len() == 1 && bound[0] == param {
                continue;
            }
            if bound.len() == 1 && self.type_param_around(f, Some(x), &bound[0]).is_some() {
                if let Some(found) =
                    self.csharp_type_param_member(f, Some(x), &bound[0], name, depth - 1)
                {
                    return Some(found);
                }
                continue;
            }
            let before = self.types_only.replace(true);
            let named =
                self.resolve_path_inner(f, defs_parent(&self.files, f, x), &bound, false, false);
            *self.types_only.borrow_mut() = before;
            if let Some((Target::Def(t), _)) = named {
                if let Some(found) = self.class_member(t, name, 4) {
                    return Some(found);
                }
            }
        }
        None
    }

    /// The definition around `d` (or `d` itself) that declares a type
    /// parameter `name`, and the type that bounds it.
    fn type_param_around(
        &self,
        f: usize,
        d: Option<usize>,
        name: &str,
    ) -> Option<(usize, Option<Vec<String>>)> {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        let mut last = None;
        while let Some(x) = cur {
            if let Some(i) = defs[x].rare().type_params.iter().position(|p| p == name) {
                let bound = defs[x].rare().type_bounds.get(i).cloned().flatten();
                // (Go: a receiver's name for the type's parameter has the
                // type's bound)
                let bound = bound.or_else(|| {
                    (self.family[f] == Some(Family::Go) && defs[x].kind.is_callable())
                        .then(|| self.class_of(f, Some(x)))
                        .flatten()
                        .and_then(|c| self.def(c).rare().type_bounds.get(i).cloned().flatten())
                });
                return Some((x, bound));
            }
            last = Some(x);
            // (Kotlin: a nested class that is not `inner` sees no type
            // parameter of the class around it)
            if defs[x].is_static
                && defs[x].kind.is_class_like()
                && self.files.decl(f).lang() == Some(Lang::Kotlin)
            {
                return None;
            }
            cur = defs[x].parent;
        }
        // Rust: a method of `impl<S: Sink> Core<S>` has no parent; the
        // parameters of the type it is written for are in scope in it
        let owner = defs[last?].rare().owner.as_deref()?;
        if self.family[f] != Some(Family::Rust) {
            return None;
        }
        let x = defs.iter().position(|c| {
            c.kind.is_class_like()
                && c.name == owner
                && c.rare().type_params.iter().any(|p| p == name)
        })?;
        let i = defs[x].rare().type_params.iter().position(|p| p == name)?;
        Some((x, defs[x].rare().type_bounds.get(i).cloned().flatten()))
    }

    /// The type a Rust receiver is written with. For a call result, keep the
    /// declared projection (`Self::Out` on `S` is `S::Out`) even when no
    /// concrete implementation can be selected for the type parameter.
    fn rust_receiver_written_type(
        &self,
        f: usize,
        d: Option<usize>,
        path: &[String],
    ) -> Option<String> {
        if path == ["self"] {
            return Some("Self".to_string());
        }
        let path =
            if path.last().is_some_and(|p| p == "()") { &path[..path.len() - 1] } else { path };
        if let [name] = path {
            let defs = &self.files.decl(f).defs();
            let mut cur = d;
            while let Some(x) = cur {
                if let Some(p) = defs[x].plist.iter().find(|p| p.name == *name) {
                    let written = p.written.strip_prefix('&').unwrap_or(&p.written).trim();
                    let written = written
                        .split_whitespace()
                        .filter(|part| *part != "mut" && !part.starts_with('\''))
                        .collect::<String>();
                    return (!written.is_empty()).then_some(written);
                }
                if let Some(&li) = self.local_index(&(f, x, &name[..])) {
                    let l = self.local_at(f, self.local_in_force(f, x, name, li));
                    if l.declared && !l.rare().targs.is_empty() {
                        let base = l.path.last()?;
                        let args = l
                            .rare()
                            .targs
                            .iter()
                            .filter_map(|arg| arg.last().cloned())
                            .collect::<Vec<_>>()
                            .join(",");
                        return Some(format!("{base}<{args}>"));
                    }
                }
                cur = defs[x].parent;
            }
            return None;
        }
        let (target, _) = self.resolve_path(f, d, path, true)?;
        let Target::Def(r) = target else { return None };
        let rt = self.files.decl(r.0).decl_refs().find(|x| {
            x.from_def == Some(r.1) && x.kind == RefKind::Type && x.context == "return_type"
        })?;
        let mut result = rt.path.join("::");
        if rt.path.first().is_some_and(|p| p == "Self" || p == "self") {
            let receiver = self.rust_receiver_written_type(f, d, &path[..path.len() - 1])?;
            result =
                result.replacen(if rt.path[0] == "Self" { "Self" } else { "self" }, &receiver, 1);
        }
        Some(result)
    }

    /// A method supplied by a Rust `where` predicate for exactly the type the
    /// receiver writes. This applies to generic types and projections as well
    /// as bare parameters, and to `where Self: Shape` in a trait default body.
    fn rust_where_member(
        &self,
        f: usize,
        d: Option<usize>,
        receiver: &str,
        name: &str,
    ) -> Option<DefRef> {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            for (subject, bound) in &defs[x].rare().where_bounds {
                if subject != receiver {
                    continue;
                }
                let t = self.type_of_path(f, defs[x].parent, bound, true)?;
                return self.class_member(t, name, 4);
            }
            cur = defs[x].parent;
        }
        None
    }

    /// The slice method an array reaches by Rust's final unsize receiver step.
    /// A primitive slice impl is represented by its trait declaration, as the
    /// other primitive trait calls are; a project element keeps its impl node.
    fn rust_array_member(&self, f: usize, d: Option<usize>, path: &[String]) -> Option<DefRef> {
        let path =
            if path.last().is_some_and(|p| p == "()") { &path[..path.len() - 1] } else { path };
        let [name, method] = path else { return None };
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        let mut elem = None;
        while let Some(x) = cur {
            if let Some(&li) = self.local_index(&(f, x, &name[..])) {
                let li = self.local_in_force(f, x, name, li);
                elem = self.local_at(f, li).rare().elem.clone();
                break;
            }
            cur = defs[x].parent;
        }
        let elem = elem?.last()?.clone();
        let candidates = self.by_name.get(method).into_iter().flatten().copied().filter(|m| {
            let owner = self.def(*m).rare().owner.as_deref().unwrap_or_default();
            let slice = owner.strip_prefix('[').and_then(|o| o.strip_suffix(']'));
            self.family[m.0] == Some(Family::Rust)
                && slice == Some(elem.as_str())
                && self.rust_impl_trait(*m).is_some_and(|tr| self.rust_trait_in_scope(f, *m, &tr))
        });
        for m in candidates {
            if !RUST_PRIMITIVES.contains(&elem.as_str()) {
                return Some(m);
            }
            let tr = self.rust_impl_trait(m)?;
            let Some(t) = self.type_of_path(m.0, self.def(m).parent, &[tr], true) else {
                continue;
            };
            if let Some(declaration) =
                self.members(t, method).into_iter().find(|r| self.def(*r).parent == Some(t.1))
            {
                return Some(declaration);
            }
        }
        None
    }

    /// Whether `path` is the value a local named like its head is declared
    /// with (`val builder = builder(x).tag(y)`): the declaration does not
    /// see itself, so there the head is the outer name.
    fn own_initializer(&self, f: usize, d: Option<usize>, path: &[String]) -> bool {
        let Some(name) = path.first() else { return false };
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            if let Some(&li) = self.local_index(&(f, x, &name[..])) {
                let l = &self.local_at(f, li);
                // the whole value, or a part of its chain (`tls::Config::builder()`
                // in `let tls = tls::Config::builder().build()`)
                return l.path.len() > 1
                    && l.path[0] == *name
                    && (path.starts_with(&l.path) || (path.len() > 1 && l.path.starts_with(path)));
            }
            cur = defs[x].parent;
        }
        false
    }

    /// The local `name` of a block outside every definition that the use
    /// being resolved is written in.
    fn file_block_local(&self, f: usize, name: &str) -> Option<&crate::facts::Local> {
        let (_, at) = (*self.site.borrow()).filter(|(sf, _)| *sf == f)?;
        self.files[f]
            .locals
            .iter()
            .filter(|l| l.from_def.is_none() && !l.field && l.until != 0 && l.name == name)
            .filter(|l| l.byte <= at && at < l.until && (l.after == 0 || l.after <= at))
            .max_by_key(|l| l.byte)
    }

    /// The type of a file-scope C++ object used with `.`, not `::`. The two
    /// have the same extracted call path, but only object access also records
    /// the receiver's read. A class of the same name is not that object.
    fn cpp_file_object_type(&self, f: usize, d: Option<usize>, name: &str) -> Option<DefRef> {
        if self.files.decl(f).lang() != Some(Lang::Cpp) {
            return None;
        }
        let (cf, ri) = (*self.cur.borrow()).filter(|(cf, _)| *cf == f)?;
        let r = &self.files[cf].refs[ri];
        if r.kind != RefKind::Call || r.path.len() != 2 || r.path[0] != name {
            return None;
        }
        let object = self.files[f].refs.iter().any(|o| {
            o.byte == r.byte
                && o.kind == RefKind::Read
                && o.context == "object"
                && o.path.len() == 1
                && o.path[0] == name
        });
        if !object {
            return None;
        }
        let local = self.files[f]
            .locals
            .iter()
            .filter(|l| {
                l.from_def.is_none()
                    && !l.field
                    && l.until == 0
                    && l.name == name
                    && l.byte <= r.byte
            })
            .max_by_key(|l| l.byte)?;
        self.type_of_path(f, d, &local.path, local.declared)
    }

    /// Whether the name is a local or parameter declared with its type.
    fn declared_local(&self, f: usize, d: Option<usize>, name: &str) -> bool {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            if let Some(&li) = self.local_index(&(f, x, name)) {
                let l = self.local_at(f, self.local_in_force(f, x, name, li));
                return l.declared && !l.assigned;
            }
            cur = defs[x].parent;
        }
        false
    }

    /// A "local" recorded from a plain assignment that declares nothing.
    fn local_is_hint(&self, f: usize, d: Option<usize>, name: &str) -> bool {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            if let Some(&li) = self.local_index(&(f, x, name)) {
                return self.local_at(f, li).assigned;
            }
            cur = defs[x].parent;
        }
        false
    }

    /// Whether a name is a parameter or local of the enclosing definitions.
    fn is_local_name(&self, f: usize, d: Option<usize>, name: &str) -> bool {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        // (one declared in a block is a local inside the block: `{ let count
        // = 5 } return count` names the outer `count`)
        let at = (*self.site.borrow()).filter(|(sf, _)| *sf == f).map(|(_, at)| at);
        while let Some(x) = cur {
            let key = (f, x, name);
            if let Some(&li) = self.local_index(&key) {
                let all = self.shadow_list(&key);
                let mut each = all.into_iter().flatten().copied().chain(std::iter::once(li));
                let locals = &self.files[f].locals;
                // (Go: a local's scope begins after its declaration, the value
                // it is declared with outside it, and a parameter's is the
                // body: the spec's Declarations and scope)
                let go = self.family[f] == Some(Family::Go);
                // (Java: from its declarator on, its own value included:
                // JLS 6.3)
                let java = self.files.decl(f).lang() == Some(Lang::Java);
                // C, C++: a variable's scope starts at its declarator, before
                // its initializer; a use above the declaration is the outer one.
                let c_family = self.family[f] == Some(Family::C);
                // (Python: a comprehension's target is no name of its first
                // iterable, 6.2.6)
                let python = self.files.decl(f).lang() == Some(Lang::Python);
                // (Kotlin: from its declaration on, and not in its own
                // initializer, which names the outer one)
                // (Swift likewise: a local is in scope from its declaration
                // to the end of its block, ASTScopeLookup)
                let kotlin = matches!(self.files.decl(f).lang(), Some(Lang::Kotlin | Lang::Swift));
                let in_scope = |at: usize, i: usize| {
                    let l = &locals[i];
                    (l.until == 0 || at < l.until)
                        && (!go || (l.byte <= at && (l.declared || l.after == 0 || l.after <= at)))
                        && (!java || l.byte <= at)
                        && (!c_family || l.byte <= at)
                        && (!kotlin || l.field || (l.byte <= at && (l.after == 0 || l.after <= at)))
                        && (!python || l.after == 0 || at < l.byte || l.after <= at)
                };
                if at.is_none_or(|at| each.any(|i| in_scope(at, i))) {
                    return true;
                }
            }
            // (Java: a field a local or anonymous class inherits hides a
            // local of the method around it, JLS 6.4.1)
            if defs[x].kind.is_class_like()
                && defs[x].parent.is_some_and(|p| defs[p].kind.is_callable())
                && self.files.decl(f).lang() == Some(Lang::Java)
                && self.class_member((f, x), name, 4).is_some_and(|m| self.def(m).kind.is_state())
            {
                return false;
            }
            cur = defs[x].parent;
        }
        false
    }

    /// The other declarations of a C# `partial` type: the definitions of its
    /// fully qualified name with as many type parameters (`RestResponse<T>`
    /// beside `RestResponse` is another type).
    fn partials(&self, c: DefRef) -> Vec<DefRef> {
        let def = self.def(c);
        // TypeScript: the interfaces of one name in one scope are one
        // interface, and a class merges with the interfaces of its name
        // (declaration merging); a script's top level is the global scope,
        // which every script and `declare global { … }` writes in; `declare
        // module './x' { … }` adds to the module's declarations
        let merges = |k: DefKind| matches!(k, DefKind::Interface | DefKind::Class);
        if self.family[c.0] == Some(Family::Ecma) && merges(def.kind) {
            let mut out: Vec<DefRef> = self
                .files
                .decl(c.0)
                .defs()
                .iter()
                .enumerate()
                .filter(|(i, d)| {
                    *i != c.1
                        && merges(d.kind)
                        && (d.kind == DefKind::Interface || def.kind == DefKind::Interface)
                        && d.qualname == def.qualname
                        && d.parent == def.parent
                })
                .map(|(i, _)| (c.0, i))
                .collect();
            if def.parent.is_none() {
                if !self.ecma_module(c.0) || def.global {
                    for g in self.top_files_of(&def.name) {
                        if g == c.0 || self.family[g] != Some(Family::Ecma) {
                            continue;
                        }
                        for i in self.top_named(g, &def.name) {
                            let other = self.def((g, i));
                            if other.kind == DefKind::Interface
                                && (!self.ecma_module(g) || other.global)
                            {
                                out.push((g, i));
                            }
                        }
                    }
                }
                let key = (self.files.decl(c.0).path().clone(), def.name.clone());
                for &r in self.augments.get(&key).into_iter().flatten() {
                    if merges(self.def(r).kind) {
                        out.push(r);
                    }
                }
            }
            return out;
        }
        // Objective-C: a class is its `@interface`, its `@implementation`
        // and its categories and extensions, wherever they are written, of
        // one name in the files that import one another; a protocol is each
        // `@protocol` of its name so
        if self.files.decl(c.0).lang() == Some(Lang::ObjC) && def.parent.is_none() {
            let protocol = |k: DefKind| k == DefKind::Interface;
            let class = |k: DefKind| k == DefKind::Class || k == DefKind::Extension;
            if !protocol(def.kind) && !class(def.kind) {
                return Vec::new();
            }
            let sight = self.objc_sight(c.0);
            let mut out = Vec::new();
            for g in self.top_files_of(&def.name) {
                if self.files.decl(g).lang() != Some(Lang::ObjC)
                    || !(sight.contains(&g) || self.objc_sight(g).contains(&c.0))
                {
                    continue;
                }
                for i in self.top_named(g, &def.name) {
                    let k = self.def((g, i)).kind;
                    if (g, i) != c
                        && (protocol(k) == protocol(def.kind))
                        && (protocol(k) || class(k))
                    {
                        out.push((g, i));
                    }
                }
            }
            return out;
        }
        if self.family[c.0] != Some(Family::CSharp) || !def.kind.is_class_like() {
            return Vec::new();
        }
        let Some(fq) = self.fqn_of(c.0, c.1) else { return Vec::new() };
        self.fqn
            .get(&fq)
            .into_iter()
            .flatten()
            .copied()
            .filter(|r| {
                let other = self.def(*r);
                *r != c
                    && self.family[r.0] == Some(Family::CSharp)
                    && other.kind == def.kind
                    && other.rare().type_params.len() == def.rare().type_params.len()
            })
            .collect()
    }

    /// C#: a member the type named does not have, of another type of the
    /// same fully qualified name with another number of type parameters
    /// (`Maybe.Nothing<T>()` beside `class Maybe<T>` and `static class Maybe`:
    /// the name written without arguments is either).
    fn namesake_member(&self, c: DefRef, name: &str) -> Option<DefRef> {
        let def = self.def(c);
        if self.family[c.0] != Some(Family::CSharp) || !def.kind.is_class_like() {
            return None;
        }
        let fq = self.fqn_of(c.0, c.1)?;
        self.fqn
            .get(&fq)
            .into_iter()
            .flatten()
            .copied()
            .filter(|r| {
                let other = self.def(*r);
                *r != c
                    && self.family[r.0] == Some(Family::CSharp)
                    && other.kind.is_class_like()
                    && other.rare().type_params.len() != def.rare().type_params.len()
            })
            .find_map(|r| self.class_member(r, name, 4))
    }

    /// The field `name` of type `c`, declared on it or on another declaration
    /// of a partial type.
    fn field_of(&self, c: DefRef, name: &str) -> Option<(usize, usize)> {
        let own = |t: &DefRef| self.fields.get(t).and_then(|m| m.get(name)).copied();
        own(&c).or_else(|| self.partials(c).iter().find_map(own))
    }

    /// The types of the union a field is assigned from: the parameter of the
    /// method that assigns it (`self.stream = stream`, `stream: A | B`).
    fn field_alts(&self, c: DefRef, name: &str) -> Vec<DefRef> {
        let Some((fi, li)) = self.field_of(c, name) else { return Vec::new() };
        let l = &self.local_at(fi, li);
        let (Some(m), [param]) = (l.from_def, l.path.as_slice()) else { return Vec::new() };
        let Some(p) = self.files.decl(fi).defs()[m].plist.iter().find(|p| p.name == *param) else {
            return Vec::new();
        };
        p.alts
            .iter()
            .filter_map(|a| self.type_of_path(fi, Some(m), a, true))
            .filter(|t| self.def(*t).kind.is_class_like())
            .collect()
    }

    /// The type of a field of a type (through its bases).
    fn field_type(&self, c: DefRef, name: &str, depth: usize) -> Option<(DefRef, Confidence)> {
        if let Some((fi, li)) = self.field_of(c, name) {
            let l = &self.local_at(fi, li);
            let t = self.type_of_path(fi, l.from_def, &l.path, l.declared)?;
            // (Kotlin: a property's type is its initializer's, so one the
            // value constructs, `val items = Grid()`, is that class: as
            // `state_type` reads it)
            let built = self.files.decl(fi).lang() == Some(Lang::Kotlin)
                && l.path.len() == 1
                && self.def(t).kind.is_class_like();
            let conf =
                if l.declared || built { Confidence::Extracted } else { Confidence::Inferred };
            return Some((t, conf));
        }
        if depth == 0 {
            return None;
        }
        self.bases(c).into_iter().find_map(|b| self.field_type(b, name, depth - 1))
    }

    /// The package-qualified name of a definition, for the families whose
    /// names live in packages or namespaces.
    fn fqn_of(&self, fi: usize, di: usize) -> Option<String> {
        let fam = self.family[fi]?;
        if !matches!(fam, Family::Jvm | Family::CSharp | Family::Php) {
            return None;
        }
        let d = &self.files.decl(fi).defs()[di];
        let qual = d.qualname.replace('\\', ".").replace("::", ".");
        match &self.files.decl(fi).package() {
            Some(p) => Some(format!("{}.{}", p.replace('\\', "."), qual)),
            None => Some(qual),
        }
    }

    /// Whether the locals of definition `x` of file `f` are declarations
    /// (a class's, a namespace's: in `decl.rs`'s print) and not a function
    /// body's content.
    fn decl_scope(&self, f: usize, x: usize) -> bool {
        self.files.raw()[f].defs.get(x).is_some_and(decl::holds_declarations)
    }

    /// Local `li` of file `f`: a read of the file's declarations when the
    /// local is one of a declaration scope, else of the whole file.
    #[track_caller]
    fn local_at(&self, f: usize, li: usize) -> &crate::facts::Local {
        let l = &self.files.raw()[f].locals[li];
        if l.from_def.is_some_and(|x| self.decl_scope(f, x)) {
            self.files.note_decl(f);
        } else {
            self.trace.file(f);
        }
        l
    }

    /// The local of a name in definition `k.1` of file `k.0` (`locals`).
    #[track_caller]
    fn local_index(&self, k: &(usize, usize, &str)) -> Option<&usize> {
        let names = self.locals.get_as(&(k.0, k.1), self.decl_scope(k.0, k.1))?;
        let at = names.binary_search_by(|(n, _)| (*n).cmp(k.2)).ok()?;
        let li = &names[at].1;
        if self.kotlin_parameter_out_of_sight(k.0, k.1, k.2) {
            return None;
        }
        Some(li)
    }

    /// Kotlin: the plain constructor parameter `name` of the class `d` is in
    /// (its header, a property's initializer, an `init` block), as the local
    /// that holds it.
    fn kotlin_constructor_param(
        &self,
        f: usize,
        d: Option<usize>,
        name: &str,
    ) -> Option<(usize, usize)> {
        let decl = self.files.decl(f);
        if decl.lang() != Some(Lang::Kotlin) {
            return None;
        }
        let defs = decl.defs();
        let x = d?;
        let c = if defs[x].kind.is_class_like() {
            x
        } else {
            let p = defs[x].parent?;
            (defs[x].kind.is_state() && !defs[x].computed && defs[p].kind.is_class_like())
                .then_some(p)?
        };
        self.kotlin_plain_parameter(f, c, name)
    }

    /// The local of class `c`'s primary constructor parameter `name` when it
    /// is written without `val` / `var` (no property of the class).
    fn kotlin_plain_parameter(&self, f: usize, c: usize, name: &str) -> Option<(usize, usize)> {
        // (a function of the name, a companion's, is no property)
        let property = self.children[f]
            .get(&c)
            .and_then(|m| m.get(name))
            .is_some_and(|xs| xs.iter().any(|&i| self.def((f, i)).kind.is_state()));
        if property || self.kotlin_parameter_out_of_sight(f, c, name) {
            return None;
        }
        let (fi, li) = self.field_of((f, c), name)?;
        (fi == f && self.local_at(fi, li).from_def == Some(c)).then_some((fi, li))
    }

    /// Kotlin: a primary constructor's parameter written without `val` /
    /// `var` is a name of the class header, the property initializers and
    /// the `init` blocks only: in a method, or a class inside, the name is
    /// the scope's around (Kotlin specification, 'Classifier declaration').
    fn kotlin_parameter_out_of_sight(&self, f: usize, x: usize, name: &str) -> bool {
        let decl = self.files.decl(f);
        if decl.lang() != Some(Lang::Kotlin) || !decl.defs()[x].kind.is_class_like() {
            return false;
        }
        let Some(at) = (*self.site.borrow()).filter(|(sf, _)| *sf == f).map(|(_, at)| at) else {
            return false;
        };
        let defs = decl.defs();
        // (a `val` / `var` parameter is a property of the class too)
        let property = self.children[f]
            .get(&x)
            .and_then(|m| m.get(name))
            .is_some_and(|xs| xs.iter().any(|&i| defs[i].kind.is_state()));
        if property {
            return false;
        }
        // (`class Spec private constructor(…)`: the primary constructor is
        // a definition of the header, which sees its parameters)
        let headers = &self.files[f].header_spans;
        defs.iter().enumerate().any(|(i, d)| {
            i != x
                && !headers.iter().any(|&(a, b)| a <= d.start_byte && d.start_byte < b)
                && d.start_byte <= at
                && at < d.end_byte
                && (d.kind.is_callable() || d.kind.is_class_like() || d.computed)
                && {
                    let mut up = d.parent;
                    let mut inside = false;
                    for _ in 0..32 {
                        match up {
                            Some(u) if u == x => {
                                inside = true;
                                break;
                            }
                            Some(u) => up = defs[u].parent,
                            None => break,
                        }
                    }
                    inside
                }
        })
    }

    /// The locals of one name in one definition, where there are several.
    #[track_caller]
    fn shadow_list(&self, k: &(usize, usize, &str)) -> Option<&Vec<usize>> {
        let names = self.shadows.get_as(&(k.0, k.1), self.decl_scope(k.0, k.1))?;
        let at = names.binary_search_by(|(n, _)| (*n).cmp(k.2)).ok()?;
        Some(&names[at].1)
    }

    #[track_caller]
    pub fn def(&self, r: DefRef) -> &Def {
        &self.files.decl(r.0).defs()[r.1]
    }

    /// The id as its node holds it (an external name's: a new one).
    fn shared(&self, id: &str) -> Arc<str> {
        self.ids.shared(id)
    }

    fn node_id(&self, r: DefRef) -> Option<&str> {
        self.def_ids.get(r.0)?.get(r.1)?.as_deref()
    }

    pub fn ext(&self, label: &str, eco: &'static str) -> usize {
        if let Some(&i) = self.ext_index.borrow().get(&(eco, label.to_string())) {
            return i;
        }
        let mut exts = self.exts.borrow_mut();
        exts.push(ExtNode { label: label.to_string(), eco });
        let i = exts.len() - 1;
        self.ext_index.borrow_mut().insert((eco, label.to_string()), i);
        i
    }

    fn scope_of(&self, f: usize) -> Scope {
        let mut s = Scope::default();
        let Some(fam) = self.family[f] else { return s };
        let _asking = Asking(&self.asking, self.asking.replace(Some(f)));
        for (i, imp) in self.files.decl(f).imports().iter().enumerate() {
            if self.cpp_class_using_owner(f, imp).is_some() {
                s.modules.push(ModRes::Missing);
                continue;
            }
            let res = modules::resolve_import(self, fam, f, imp);
            let target = match &res {
                ModRes::Target(t) => Some(t.clone()),
                ModRes::Ext(label) => {
                    Some(Target::Ext(self.ext(label, fam.ecosystem()), Vec::new()))
                }
                ModRes::Missing => None,
            };
            if let Some(Target::Module(fs)) = &target {
                s.imported.extend(fs.iter().copied());
            }
            if let Some(t) = target {
                for (name, bind) in modules::bindings(self, fam, f, imp, &t) {
                    // (a `use` in a block binds the name in the block only)
                    if let Some((lo, hi)) = imp.scope {
                        s.scoped.push((lo, hi, name, bind, i));
                        continue;
                    }
                    if fam == Family::Rust && s.bindings.contains_key(&name) {
                        s.again.push((name, bind, i));
                        continue;
                    }
                    s.bindings.entry(name).or_insert((bind, i));
                }
                // (a Scala wildcard in a block or after a definition is
                // asked where it is in force, never as the file's)
                if (imp.form == ImportForm::Wildcard || modules::is_star(fam, imp))
                    && !(imp.scope.is_some()
                        && self.files.decl(f).lang() == Some(crate::lang::Lang::Scala))
                {
                    s.stars.push((t, i));
                }
            }
            s.modules.push(res);
        }
        s
    }

    // ---- lookups ---------------------------------------------------------

    /// The best of several definitions: one with a body over a prototype.
    /// The workspace repository a root-relative path is in (`""`: none).
    pub fn repo_of_path(&self, path: &str) -> &str {
        self.repos
            .iter()
            .filter(|r| path == r.as_str() || path.starts_with(&format!("{r}/")))
            .max_by_key(|r| r.len())
            .map_or("", |r| r.as_str())
    }

    fn best(&self, cands: impl IntoIterator<Item = DefRef>) -> Option<DefRef> {
        let mut v: Vec<DefRef> = cands.into_iter().collect();
        v.sort_by_key(|r| (self.def(*r).decl_only, *r));
        v.dedup();
        // (Lua: a local definition is a name of its file, from its
        // declaration to the end of its block, §3.5: elsewhere the outer
        // meaning holds)
        // (and a local in sight hides a global of its name, the one
        // declared last the others: the innermost)
        if v.iter().any(|r| self.def(*r).rare().scope_bytes.is_some()) {
            v.retain(|r| self.lua_in_scope(*r));
            let last =
                v.iter().filter_map(|r| self.def(*r).rare().scope_bytes).map(|(lo, _)| lo).max();
            if let Some(last) = last {
                v.retain(|r| self.def(*r).rare().scope_bytes.is_some_and(|(lo, _)| lo == last));
            }
        }
        // (two repositories of a workspace each defining the name: the
        // asking file's own, as an import means the importer's module)
        if v.len() > 1 {
            if let Some(f) = *self.asking.borrow() {
                let home = &self.repo[f];
                if !home.is_empty() && v.iter().any(|c| self.repo[c.0] == *home) {
                    v.retain(|c| self.repo[c.0] == *home);
                }
            }
        }
        let first = *v.first()?;
        // A prototype stands for the definition with the same qualname.
        if self.def(first).decl_only {
            if let Some(defn) = self.definition_of(first) {
                return Some(defn);
            }
        }
        Some(first)
    }

    fn definition_of(&self, r: DefRef) -> Option<DefRef> {
        let d = self.def(r);
        let fam = self.family[r.0];
        // (C `int twice(int);` in a function: a declaration of the function
        // of the file scope, C 6.2.2p5)
        // (`int (*helper)(void) = make;`, which the grammar also reads as a
        // function declarator, is a local of the function: no such thing)
        let qual = if fam == Some(Family::C)
            && d.parent.is_some_and(|x| {
                self.def((r.0, x)).kind.is_callable()
                    && self.local_index(&(r.0, x, &d.name[..])).is_none()
                    && self.local_index(&(r.0, r.1, &d.name[..])).is_none()
            }) {
            &d.name
        } else {
            &d.qualname
        };
        let cands: Vec<DefRef> = self
            .by_qual
            .get(&fam.map_or_else(|| qual.clone(), |x| qual_key(x, qual)))
            .into_iter()
            .flatten()
            .copied()
            .filter(|c| !self.def(*c).decl_only && self.family[c.0] == fam)
            // (C: a `static` definition of another file has internal
            // linkage, never the one an outside declaration names)
            .filter(|c| !(fam == Some(Family::C) && c.0 != r.0 && self.def(*c).private))
            .collect();
        (cands.len() == 1).then(|| cands[0])
    }

    /// C++ [basic.lookup.general]: an unqualified function search finds a
    /// namespace's declarations only before the use. Type declarations keep
    /// their existing lookup paths: a friend declaration can introduce a name.
    fn cpp_namespace_function_declared_after_use(&self, r: DefRef) -> bool {
        if self.files.decl(r.0).lang() != Some(Lang::Cpp) || !self.def(r).kind.is_callable() {
            return false;
        }
        let defs = &self.files.decl(r.0).defs();
        let Some(parent) = self.def(r).parent else { return false };
        defs[parent].kind == DefKind::Namespace
            && (*self.site.borrow()).is_some_and(|(f, at)| f == r.0 && at < self.def(r).start_byte)
    }

    /// Top-level `name` in files.
    fn top_in(&self, files: &[usize], name: &str) -> Option<DefRef> {
        // an `extension Session { … }` adds to a type, it does not declare the
        // name: in a module that only extends it, the name is still the type's
        // (only the files that define the name at their top level are read)
        let defining: &[usize] = self.top_files.get(name).map(Vec::as_slice).unwrap_or(&[]);
        let mut found: Vec<DefRef> = files
            .iter()
            .filter(|f| defining.binary_search(f).is_ok())
            .flat_map(|&f| self.top[f].get(name).into_iter().flatten().map(move |&d| (f, d)))
            // (an RSpec `let` is a name of its block only)
            .filter(|r| {
                self.def(*r).kind != DefKind::Extension
                    && self.def(*r).rare().scope_lines.is_none()
                    && !self.cpp_namespace_function_declared_after_use(*r)
            })
            .collect();
        // C: where an ordinary type name is written, a typedef of that name
        // is its meaning; a tag of the same spelling belongs to the tag name
        // space and is reached only through `struct` / `union` / `enum`.
        if found.len() > 1
            && self.naming_type()
            && found.iter().all(|r| self.files.decl(r.0).lang() == Some(Lang::C))
            && found.iter().any(|r| self.def(*r).kind == DefKind::TypeAlias)
        {
            found.retain(|r| self.def(*r).kind == DefKind::TypeAlias);
        }
        // TS: a name can be a type and a value at once (`export interface
        // $ZodString` beside `export const $ZodString`): where a type is
        // written it is the type, anywhere else the value
        if found.len() > 1 && found.iter().all(|r| self.family[r.0] == Some(Family::Ecma)) {
            let is_type =
                |r: &DefRef| matches!(self.def(*r).kind, DefKind::Interface | DefKind::TypeAlias);
            let wanted = self.naming_type();
            if found.iter().any(|r| is_type(r) == wanted) {
                found.retain(|r| is_type(r) == wanted);
            }
        }
        // TS: what a `namespace` holds is a name inside it (the walk up the
        // definitions around finds it there), not beside one the file declares
        if found.len() > 1 && found.iter().all(|r| self.family[r.0] == Some(Family::Ecma)) {
            let outer = |r: &DefRef| self.def(*r).parent.is_none();
            if found.iter().any(outer) {
                found.retain(outer);
            }
        }
        // JS / TS: a method of an object literal (`{ array() { … } }`) is a
        // property, no binding of the module: the module's function or class
        // of the name is (ECMAScript 15.2)
        if found.len() > 1 && found.iter().all(|r| self.family[r.0] == Some(Family::Ecma)) {
            let binding = |r: &DefRef| self.def(*r).kind != DefKind::Method;
            if found.iter().any(binding) {
                found.retain(binding);
            }
        }
        self.best(found)
    }

    /// The members of a type: its lexical children, and the methods attached
    /// to it by owner.
    fn members(&self, c: DefRef, name: &str) -> Vec<DefRef> {
        // a field of an anonymous struct type: the members its body declares,
        // which the struct around holds
        if let Some((lo, hi)) = self.def(c).rare().inline_body {
            let outer = self.def(c).parent;
            return self
                .files
                .decl(c.0)
                .defs()
                .iter()
                .enumerate()
                .filter(|(_, x)| {
                    x.name == name
                        && (x.parent == Some(c.1) || x.parent == outer)
                        && lo <= x.start_byte
                        && x.end_byte <= hi
                })
                .map(|(i, _)| (c.0, i))
                .collect();
        }
        let mut out: Vec<DefRef> = self.children[c.0]
            .get(&c.1)
            .and_then(|m| m.get(name))
            .into_iter()
            .flatten()
            .map(|&d| (c.0, d))
            .collect();
        if let Some(fam) = self.family[c.0] {
            let cname = &self.def(c).name;
            for &m in self.owner_methods.get(&(fam, cname.clone())).into_iter().flatten() {
                if self.def(m).name == name && self.owner_scope_matches(c, m) {
                    out.push(m);
                }
            }
        }
        // a C# partial type: what its other declarations hold
        for p in self.partials(c) {
            let more = self.children[p.0].get(&p.1).and_then(|m| m.get(name));
            out.extend(more.into_iter().flatten().map(|&d| (p.0, d)));
        }
        out.retain(|m| !self.def(*m).explicit_interface);
        out
    }

    /// Whether an owner-attached method `m` can belong to type `c`: same Go
    /// package directory, same Rust crate, or anywhere for C++ and Swift.
    fn owner_scope_matches(&self, c: DefRef, m: DefRef) -> bool {
        match self.family[c.0] {
            Some(Family::Go) => {
                dir_of(self.files.decl(c.0).path()) == dir_of(self.files.decl(m.0).path())
            }
            // (Lua: `function M.f()` is a field of the table its own file
            // binds `M` to)
            Some(Family::Lua) => c.0 == m.0,
            Some(Family::Rust) => {
                if self.modsys.crate_of(c.0) != self.modsys.crate_of(m.0) {
                    return false;
                }
                // two types of one name in a crate (a private `Config` per
                // module): the `impl` is of the one its own file names
                let name = &self.def(c).name;
                let twins = self.by_name.get(name).into_iter().flatten().any(|r| {
                    *r != c
                        && self.def(*r).kind.is_class_like()
                        && self.modsys.crate_of(r.0) == self.modsys.crate_of(c.0)
                });
                if !twins {
                    return true;
                }
                // Resolve from where the impl is written even in the same file:
                // a block's type hides the module's same-named type there.
                match self.resolve_name(m.0, self.def(m).parent, name) {
                    Some(Target::Def(x)) if self.def(x).kind.is_class_like() => x == c,
                    _ => true,
                }
            }
            _ => true,
        }
    }

    /// The bases of a type that resolve to project types.
    /// The one other type declared beside `c` under its name (a generic and
    /// a plain `RestResponse`, a class and its companion).
    fn namesake(&self, c: DefRef) -> Option<DefRef> {
        let d = self.def(c);
        let named = match d.parent {
            Some(par) => self.children[c.0].get(&par).and_then(|x| x.get(&d.name)),
            None => self.top[c.0].get(&d.name),
        }?;
        let others: Vec<usize> = named
            .iter()
            .copied()
            .filter(|&i| i != c.1 && self.files.decl(c.0).defs()[i].kind.is_class_like())
            .collect();
        match others.as_slice() {
            [one] => Some((c.0, *one)),
            _ => None,
        }
    }

    fn bases(&self, c: DefRef) -> Vec<DefRef> {
        if let Some((b, frame)) = self.bases_memo.borrow().get(&c) {
            self.files.note_decl(c.0);
            self.trace.absorb(frame);
            return b.clone();
        }
        // a cycle ends here
        self.bases_memo.borrow_mut().insert(c, (Vec::new(), Rc::default()));
        // worked out the same whoever asks first: kept across files, the
        // answer must not carry the state of the reference that asked
        let walk = self.suspend();
        let site = self.site.replace(None);
        let kind = self.ref_kind.replace(None);
        let asking = self.asking.replace(None);
        let depth = self.depth.replace(0);
        let typing = self.typing.replace(HashSet::new());
        let typing_value = self.typing_value.replace(false);
        let end_binds = self.end_binds.replace(None);
        let guessed = self.guessed.replace(false);
        let embedded = self.embedded_hit.replace(None);
        let operator_hit = self.cpp_operator_hit.replace(None);
        self.trace.open_kept();
        let mut out = self.written_bases(c);
        // a C# partial type has the bases any of its declarations writes
        for p in self.partials(c) {
            for b in self.written_bases(p) {
                if b != c && !out.contains(&b) {
                    out.push(b);
                }
            }
        }
        // (Objective-C: a class's protocols, and its categories', are asked
        // for a method before its superclass)
        if self.files.decl(c.0).lang() == Some(Lang::ObjC) {
            out.sort_by_key(|b| self.def(*b).kind != DefKind::Interface);
        }
        let frame = self.trace.close_kept();
        self.embedded_hit.set(embedded);
        self.cpp_operator_hit.set(operator_hit);
        self.guessed.set(guessed);
        *self.end_binds.borrow_mut() = end_binds;
        *self.typing_value.borrow_mut() = typing_value;
        *self.typing.borrow_mut() = typing;
        *self.depth.borrow_mut() = depth;
        *self.asking.borrow_mut() = asking;
        *self.ref_kind.borrow_mut() = kind;
        *self.site.borrow_mut() = site;
        self.restore(walk);
        self.bases_memo.borrow_mut().insert(c, (out.clone(), frame));
        out
    }

    /// Whether a type writes a base the project does not define: its members
    /// are not all the project's.
    fn has_outside_base(&self, c: DefRef) -> bool {
        !self.outside_bases(c).is_empty()
    }

    /// The last names of the bases a type writes that the project does not
    /// define.
    fn outside_bases(&self, c: DefRef) -> Vec<&str> {
        let cname = &self.def(c).name;
        let outer = self.def(c).parent;
        self.files
            .decl(c.0)
            .decl_refs()
            .filter(|r| {
                let mine = r.from_def == Some(c.1)
                    || r.rare().from_owner.as_ref().is_some_and(|o| o == cname);
                mine && matches!(
                    r.kind,
                    RefKind::Inherits | RefKind::Implements | RefKind::Base | RefKind::MixesIn
                ) && !matches!(
                    self.resolve_path(c.0, outer, &r.path, true),
                    Some((Target::Def(_), _))
                )
            })
            .filter_map(|r| r.path.last().map(|s| s.trim_start_matches('\\')))
            .collect()
    }

    /// Whether a type implements a library type that declares members a
    /// caller names (`implements RequestInterface`, `extends Writable`): not
    /// a marker (`Sendable`, `JsonSerializable`), not an exception base, and
    /// not in Ruby, where a mix-in or a base class leaves a class's own
    /// methods its own.
    fn implements_library_type(&self, c: DefRef) -> bool {
        self.family[c.0] != Some(Family::Ruby)
            && self.outside_bases(c).iter().any(|b| !MARKER_BASES.contains(b))
    }

    /// The bases one declaration of a type writes.
    /// Kotlin: the overload of a callable reference passed to a call that the
    /// function types of the call's parameters take, when one alone does.
    fn kotlin_reference_overload(
        &self,
        f: usize,
        d: Option<usize>,
        r: &RefFact,
        all: &[DefRef],
    ) -> Option<DefRef> {
        let calls: Vec<RefFact> = self.files[f]
            .refs
            .iter()
            .filter(|c| {
                c.kind == RefKind::Call
                    && c.from_def == r.from_def
                    && c.line == r.line
                    && c.byte < r.byte
                    && c.args.is_some()
            })
            .cloned()
            .collect();
        let last = |p: &[String]| p.last().cloned().unwrap_or_default();
        for c in calls {
            let Some((Target::Def(g), _)) = self.resolve_path(f, d, &c.path, true) else {
                continue;
            };
            if !self.def(g).kind.is_callable() {
                continue;
            }
            for param in &self.def(g).plist {
                let Some(ps) = crate::refs::kotlin_function_type_params(&param.written) else {
                    continue;
                };
                let fits: Vec<DefRef> = all
                    .iter()
                    .copied()
                    .filter(|o| {
                        let pl = &self.def(*o).plist;
                        pl.len() == ps.len()
                            && pl.iter().zip(&ps).all(|(x, y)| last(&x.ty) == last(y))
                    })
                    .collect();
                if let [one] = fits.as_slice() {
                    return Some(*one);
                }
            }
        }
        None
    }

    /// Whether the use being resolved is a Kotlin operator or infix call of
    /// `name` (`a + b` is `plus`): only an `operator` / `infix` member
    /// answers it.
    /// Kotlin: whether the use being resolved calls `name` (`size()`,
    /// `x.size()`), not reads it.
    fn kotlin_called(&self, name: &str) -> bool {
        let Some((cf, ri)) = *self.cur.borrow() else { return false };
        if self.files.decl(cf).lang() != Some(Lang::Kotlin) {
            return false;
        }
        let r = &self.files[cf].refs[ri];
        r.kind == RefKind::Call
            && r.context == "call"
            && r.args.is_some()
            && r.path.last().is_some_and(|l| l == name)
    }

    /// Kotlin: a property whose declared type cannot be called (`val size:
    /// Int`): a call of its name is a function's, here or further out (the
    /// invoke convention needs a function type or an `operator fun invoke`).
    fn kotlin_uninvocable(&self, m: DefRef) -> bool {
        let def = self.def(m);
        if !def.kind.is_state() || self.files.decl(m.0).lang() != Some(Lang::Kotlin) {
            return false;
        }
        let Some(ty) = def.declared_type.clone() else { return false };
        let kind = self.ref_kind.replace(None);
        let held = self.type_of_path(m.0, def.parent, &ty, true);
        self.ref_kind.replace(kind);
        held.is_none_or(|t| self.class_member(t, "invoke", 4).is_none())
    }

    /// Kotlin: the `setValue` (`write`) or `getValue` of the delegate of
    /// property `t` (`var count: Int by Cell()`), when it is the project's.
    fn kotlin_delegate_accessor(&self, t: DefRef, write: bool) -> Option<DefRef> {
        let def = self.def(t);
        if self.files.decl(t.0).lang() != Some(Lang::Kotlin) || !def.kind.is_state() {
            return None;
        }
        let vp = def.value_path.as_ref()?;
        let [before @ .., get, call] = vp.as_slice() else { return None };
        if get != "getValue" || call != "()" || before.is_empty() {
            return None;
        }
        let mut q = before.to_vec();
        q.push(if write { "setValue" } else { "getValue" }.to_string());
        match self.resolve_path(t.0, def.parent, &q, true) {
            Some((Target::Def(m), Confidence::Extracted)) if self.def(m).kind.is_callable() => {
                Some(m)
            }
            _ => None,
        }
    }

    fn kotlin_operator_call(&self, name: &str) -> bool {
        let Some((cf, ri)) = *self.cur.borrow() else { return false };
        if self.files.decl(cf).lang() != Some(Lang::Kotlin) {
            return false;
        }
        let r = &self.files[cf].refs[ri];
        r.kind == RefKind::Call
            && r.context == "operator"
            && r.path.last().is_some_and(|l| l.split('|').any(|n| n == name))
    }

    /// Kotlin: a member every overload of which the call's arguments rule
    /// out (`w("x")` beside `fun w(n: Int)`, `w(b = 1)` beside `fun w(a:
    /// Int)`): the call is looked up in the scopes further out.
    fn kotlin_inapplicable(&self, f: usize, d: Option<usize>, m: DefRef) -> bool {
        if self.files.decl(m.0).lang() != Some(Lang::Kotlin) {
            return false;
        }
        if self.def(m).kind.is_state() {
            return self.kotlin_called(&self.def(m).name) && self.kotlin_uninvocable(m);
        }
        if !self.def(m).kind.is_callable() {
            return false;
        }
        let Some((cf, ri)) = *self.cur.borrow() else { return false };
        if cf != f {
            return false;
        }
        let r = self.files[cf].refs[ri].clone();
        if r.kind != RefKind::Call
            || r.args.is_none()
            || r.path.len() != 1
            || r.path[0] != self.def(m).name
        {
            return false;
        }
        let mut all = self.overloads(m);
        if !all.contains(&m) {
            all.push(m);
        }
        all.iter().all(|c| self.fit(f, d, *c, &r).is_none())
    }

    /// The class a Kotlin `typealias` names (`typealias Poly = Shape`),
    /// followed through aliases of aliases.
    fn kotlin_aliased(&self, t: DefRef) -> Option<DefRef> {
        let def = self.def(t);
        if def.kind != DefKind::TypeAlias
            || self.files.decl(t.0).lang() != Some(crate::lang::Lang::Kotlin)
        {
            return None;
        }
        let ty = def.declared_type.clone()?;
        self.type_of_path(t.0, def.parent, &ty, true)
            .filter(|c| *c != t && self.def(*c).kind.is_class_like())
    }

    /// C / C++: the class a `typedef` or `using X = T;` names, for a
    /// construction or a mem-initializer written with the alias
    /// (`C() : GlobalA()`).
    /// An Objective-C property's getter (or setter): the accessor method
    /// written for its `@property` declaration, which spans the property.
    /// The accessor dot syntax means by `prop`: the getter (or the setter)
    /// the class of `t`, the method its name found, writes for its property
    /// `prop`. None when no property of the name is declared.
    fn objc_accessor(&self, t: DefRef, prop: &str, setter: bool) -> Option<DefRef> {
        let class = (t.0, self.def(t).parent?);
        let a = self.members(class, prop).into_iter().find(|&a| {
            let a = self.def(a);
            a.rare().property.as_deref() == Some(prop) && a.params == Some(u8::from(setter))
        })?;
        // (the method written for it, where one is: its @implementation's)
        self.best(self.members(class, &self.def(a).name))
    }

    fn c_aliased(&self, t: DefRef) -> Option<DefRef> {
        let def = self.def(t);
        if def.kind != DefKind::TypeAlias
            || !matches!(
                self.files.decl(t.0).lang(),
                Some(crate::lang::Lang::Cpp | crate::lang::Lang::C | crate::lang::Lang::ObjC)
            )
        {
            return None;
        }
        let ty = def.declared_type.clone()?;
        self.type_of_path(t.0, def.parent, &ty, true)
            .filter(|c| *c != t && self.def(*c).kind.is_class_like())
    }

    fn written_bases(&self, c: DefRef) -> Vec<DefRef> {
        let mut out: Vec<(DefRef, RefKind)> = Vec::new();
        let cname = &self.def(c).name;
        for r in self.files.decl(c.0).decl_refs() {
            let mine =
                r.from_def == Some(c.1) || r.rare().from_owner.as_ref().is_some_and(|o| o == cname);
            if !mine
                || !matches!(
                    r.kind,
                    RefKind::Inherits
                        | RefKind::Implements
                        | RefKind::Base
                        | RefKind::MixesIn
                        | RefKind::Embeds
                )
            {
                continue;
            }
            let outer = self.def(c).parent;
            // the state the main loop gives a base it resolves (`bases` puts
            // the asker's back): whoever asks first, the same answer
            *self.types_only.borrow_mut() = true;
            *self.calling.borrow_mut() = false;
            *self.recv.borrow_mut() = r.recv.map(|i| (c.0, i));
            *self.args.borrow_mut() = r.args;
            *self.self_arg.borrow_mut() = r.self_arg;
            *self.cur.borrow_mut() = None;
            *self.site.borrow_mut() = Some((c.0, r.byte));
            *self.ref_kind.borrow_mut() = Some(r.kind);
            if let Some((Target::Def(b), _)) = self.resolve_path(c.0, outer, &r.path, true) {
                // (`class Tri : Poly(3)` with `typealias Poly = Shape`)
                let b = self.kotlin_aliased(b).unwrap_or(b);
                if b != c {
                    out.push((b, r.kind));
                } else if let Some(other) = self.namesake(c) {
                    // C# `RestResponse<T> : RestResponse`: the base is the
                    // other type of the name, not the class itself
                    out.push((other, r.kind));
                }
            }
        }
        // the order members are looked up in: Ruby's ancestors are the class,
        // its modules from the last included, then the superclass
        // (`include_modules_at`); a PHP trait's methods come before the
        // parent class's (spec 16-traits.md)
        match self.files.decl(c.0).lang() {
            Some(crate::lang::Lang::Ruby) => {
                let (mixed, rest): (Vec<_>, Vec<_>) =
                    out.into_iter().partition(|(_, k)| *k == RefKind::MixesIn);
                mixed.into_iter().rev().chain(rest).map(|(b, _)| b).collect()
            }
            Some(crate::lang::Lang::Php) => {
                let (mixed, rest): (Vec<_>, Vec<_>) =
                    out.into_iter().partition(|(_, k)| *k == RefKind::MixesIn);
                mixed.into_iter().chain(rest).map(|(b, _)| b).collect()
            }
            _ => out.into_iter().map(|(b, _)| b).collect(),
        }
    }

    /// A member of a type, through its bases. An inaccessible C# member is
    /// not a candidate: lookup continues with the bases and outer scopes.
    /// A Python class's C3 linearization, `c` first; none when the bases
    /// give no consistent order (or none deeper than `depth`).
    fn python_mro(&self, c: DefRef, depth: usize) -> Option<Vec<DefRef>> {
        let bases = self.bases(c);
        if bases.is_empty() {
            return Some(vec![c]);
        }
        if depth == 0 || bases.contains(&c) {
            return None;
        }
        let mut seqs: Vec<Vec<DefRef>> =
            bases.iter().map(|b| self.python_mro(*b, depth - 1)).collect::<Option<_>>()?;
        seqs.push(bases);
        let mut out = vec![c];
        loop {
            seqs.retain(|s| !s.is_empty());
            if seqs.is_empty() {
                return Some(out);
            }
            // the first head that is in no other list's tail
            let head =
                seqs.iter().map(|s| s[0]).find(|h| seqs.iter().all(|s| !s[1..].contains(h)))?;
            if out.contains(&head) {
                return None;
            }
            out.push(head);
            for s in seqs.iter_mut() {
                if s[0] == head {
                    s.remove(0);
                }
            }
        }
    }

    fn class_member(&self, c: DefRef, name: &str, depth: usize) -> Option<DefRef> {
        if self.files.decl(c.0).lang() == Some(Lang::Cpp) {
            if let Some(m) = self.cpp_class_using_enumerator(c, name) {
                return Some(m);
            }
        }
        let operator_call = self.kotlin_operator_call(name);
        let mut own: Vec<DefRef> = self
            .members(c, name)
            .into_iter()
            .filter(|m| {
                !operator_call
                    || !self.def(*m).kind.is_callable()
                    || self.files.decl(m.0).lang() != Some(Lang::Kotlin)
                    || self.def(*m).operator
            })
            .filter(|m| self.csharp_accessible(*m))
            .filter(|m| self.rust_method_accessible(*m))
            // (Kotlin: a property that cannot be called is no candidate for a
            // call of its name; the function is, here or in a base)
            .filter(|m| !(self.kotlin_called(name) && self.kotlin_uninvocable(*m)))
            .filter(|m| {
                let Some((f, _)) = *self.site.borrow() else { return true };
                // (a member asked of the trait itself, `dyn Trait` or a
                // bound `T: Trait`, needs no `use` of the trait)
                self.def(c).kind == DefKind::Interface
                    || self.family[m.0] != Some(Family::Rust)
                    || self
                        .rust_impl_trait(*m)
                        .is_none_or(|tr| self.rust_trait_in_scope(f, *m, &tr))
            })
            .collect();
        // C# member lookup discards overrides when the type declares another
        // member of the name. With no other member, the override is the one
        // bound (and can supply a covariant result type).
        if self.family[c.0] == Some(Family::CSharp) && own.iter().any(|m| !self.def(*m).is_override)
        {
            own.retain(|m| !self.def(*m).is_override);
        }
        // An inherent method is picked before a trait's of the same name, but
        // a `&mut self` inherent method does not shadow a shared trait method.
        if self.family[c.0] == Some(Family::Rust) {
            if own.iter().any(|m| self.rust_impl_trait(*m).is_some() && !self.def(*m).rust_mut_self)
            {
                own.retain(|m| self.rust_impl_trait(*m).is_some() || !self.def(*m).rust_mut_self);
            }
            if own.iter().any(|m| self.rust_impl_trait(*m).is_none()) {
                own.retain(|m| self.rust_impl_trait(*m).is_none());
            }
        }
        // A non-invocable C# member hides a same-named base member only when
        // it is itself invocable (for example, a delegate field). Do this only
        // when a base callable exists: receiver type lookups also happen while
        // the surrounding reference is a call and must still see properties.
        if self.family[c.0] == Some(Family::CSharp)
            && *self.ref_kind.borrow() == Some(RefKind::Call)
            && depth > 0
            && own.iter().any(|m| !self.def(*m).kind.is_callable())
        {
            let inherited = self.bases(c).into_iter().find_map(|b| {
                self.class_member(b, name, depth - 1).filter(|m| self.def(*m).kind.is_callable())
            });
            if let Some(m) = inherited {
                own.retain(|m| self.csharp_invocable(*m));
                if own.is_empty() {
                    return Some(m);
                }
            }
        }
        if let Some(m) = self.best(own) {
            return Some(m);
        }
        if let Some(m) = self.rust_blanket_member(c, name) {
            return Some(m);
        }
        if depth == 0 {
            return None;
        }
        // Go: the member at the shallowest depth of embedding, level by
        // level (the spec's Selectors; go/types lookupFieldOrMethodImpl)
        if self.family[c.0] == Some(Family::Go) {
            let mut level = self.bases(c);
            let mut seen: HashSet<DefRef> = HashSet::from([c]);
            for _ in 0..depth {
                level.retain(|b| seen.insert(*b));
                if level.is_empty() {
                    return None;
                }
                // (an unexported name of another package is another name:
                // it is not the one asked for, and the lookup goes on)
                if let Some(m) = level.iter().find_map(|b| {
                    let found: Vec<DefRef> = self
                        .members(*b, name)
                        .into_iter()
                        .filter(|m| self.go_visible_here(*m, name))
                        .collect();
                    self.best(found)
                }) {
                    return Some(m);
                }
                level = level.iter().flat_map(|b| self.bases(*b)).collect();
            }
            return None;
        }
        // Python: the bases in the order of the class's C3 linearization
        // (`D(B, C)` with `B(A)`, `C(A)`: D, B, C, A; the data model's
        // "Resolving MRO entries"); an order C3 cannot give is read as before
        if self.family[c.0] == Some(Family::Python) {
            if let Some(mro) = self.python_mro(c, depth.min(8)) {
                let found = mro.iter().skip(1).find_map(|k| self.best(self.members(*k, name)));
                // (else the metaclass's, of the class or of a base: what
                // `type.__getattribute__` falls back to)
                return found.or_else(|| {
                    mro.iter().find_map(|k| {
                        let def = self.def(*k);
                        let meta = def.rare().metaclass.as_ref()?;
                        let m = self.type_of_path(k.0, def.parent, meta, true)?;
                        (m != c && self.def(m).kind.is_class_like())
                            .then(|| self.class_member(m, name, depth - 1))
                            .flatten()
                    })
                });
            }
        }
        // Java: of the default methods several interfaces give, the one of the
        // most specific interface (JLS 8.4.8.4, 9.4.1.3); a class's method
        // wins over an interface's
        if self.files.decl(c.0).lang() == Some(Lang::Java) {
            let owner = |m: &DefRef| self.def(*m).parent.map(|p| (m.0, p));
            let from_interface =
                |m: &DefRef| owner(m).is_some_and(|o| self.def(o).kind == DefKind::Interface);
            let bases = self.bases(c);
            let look = |b: &DefRef| {
                self.class_member(*b, name, depth - 1).filter(|m| self.java_inherited(*m))
            };
            let (at, first) =
                bases.iter().enumerate().find_map(|(i, b)| look(b).map(|m| (i, m)))?;
            if !from_interface(&first) {
                return Some(first);
            }
            let mut found = vec![first];
            found.extend(bases[at + 1..].iter().filter_map(look));
            return found
                .iter()
                .copied()
                .find(|m| {
                    let Some(o) = owner(m) else { return false };
                    !found.iter().any(|x| owner(x).is_some_and(|ox| ox != o && self.is_a(ox, o, 6)))
                })
                .or(Some(first));
        }
        // (Kotlin, Scala: a base's private member is no member of the subclass)
        if matches!(self.files.decl(c.0).lang(), Some(Lang::Kotlin | Lang::Scala)) {
            return self.bases(c).into_iter().find_map(|b| {
                self.class_member(b, name, depth - 1).filter(|m| self.java_inherited(*m))
            });
        }
        self.bases(c).into_iter().find_map(|b| self.class_member(b, name, depth - 1))
    }

    /// Java: whether a subclass or an implementing class inherits member `m`
    /// of its base: never a `private` member (JLS 8.2), nor a `static` method
    /// of an interface (JLS 8.4.8, 9.4.1).
    fn java_inherited(&self, m: DefRef) -> bool {
        let lang = self.files.decl(m.0).lang();
        // (Kotlin, Scala: a private member is its class's only; Scala spec
        // 5.2 'private members are not inherited by subclasses')
        if matches!(lang, Some(Lang::Kotlin | Lang::Scala)) {
            return !self.def(m).private;
        }
        if lang != Some(Lang::Java) {
            return true;
        }
        let d = self.def(m);
        if d.private {
            return false;
        }
        !(d.is_static
            && d.kind.is_callable()
            && d.parent.is_some_and(|p| self.def((m.0, p)).kind == DefKind::Interface))
    }

    /// A method a blanket impl supplies when the receiver's concrete type
    /// satisfies the impl parameter's trait bounds. An inherent or an ordinary
    /// trait impl method has already won; only `impl<T: Bound> Trait for T` is
    /// considered here, not one for a reference or another constructed type.
    fn rust_blanket_member(&self, c: DefRef, name: &str) -> Option<DefRef> {
        if self.family[c.0] != Some(Family::Rust) {
            return None;
        }
        let (f, _) = (*self.site.borrow())?;
        let candidates = self.by_name.get(name).into_iter().flatten().copied().filter(|m| {
            let d = self.def(*m);
            if self.family[m.0] != Some(Family::Rust) || !d.blanket {
                return false;
            }
            let Some(param) = d.rare().owner.as_deref() else { return false };
            let Some(i) = d.rare().type_params.iter().position(|p| p == param) else {
                return false;
            };
            let bounds = d.rare().type_bounds.get(i).and_then(|b| b.as_ref());
            let tr = self.rust_impl_trait(*m);
            tr.as_ref().is_some_and(|tr| self.rust_trait_in_scope(f, *m, tr))
                && bounds.into_iter().flatten().all(|bound| {
                    self.bases(c).into_iter().any(|base| {
                        self.def(base).kind == DefKind::Interface && self.def(base).name == *bound
                    })
                })
        });
        for method in candidates {
            let tr = self.rust_impl_trait(method)?;
            let Some(t) = self.type_of_path(method.0, self.def(method).parent, &[tr], true) else {
                continue;
            };
            if let Some(declaration) = self.best(self.members(t, name)) {
                return Some(declaration);
            }
        }
        None
    }

    /// C# invocation leaves out fields and properties unless their type is a
    /// delegate; such a member does not hide a base method of the same name.
    fn csharp_invocable(&self, m: DefRef) -> bool {
        if self.family[m.0] != Some(Family::CSharp)
            || *self.ref_kind.borrow() != Some(RefKind::Call)
            || self.def(m).kind.is_callable()
            || self.def(m).kind.is_class_like()
        {
            return true;
        }
        // Looking up a delegate field's type is not itself an invocation;
        // don't let this filter hide the properties that type lookup needs.
        let kind = self.ref_kind.replace(None);
        let delegate = self.held_type(m).is_some_and(|t| self.def(t).kind == DefKind::TypeAlias);
        self.ref_kind.replace(kind);
        delegate
    }

    /// C# private members are visible throughout their containing type,
    /// nested types and other partial declarations included, and nowhere else.
    fn csharp_accessible(&self, m: DefRef) -> bool {
        if self.family[m.0] != Some(Family::CSharp) || !self.def(m).private {
            return true;
        }
        let Some(owner) = self.def(m).parent.map(|p| (m.0, p)) else { return false };
        let Some((f, at)) = *self.site.borrow() else { return false };
        std::iter::once(owner).chain(self.partials(owner)).any(|c| {
            let d = self.def(c);
            c.0 == f && d.start_byte <= at && at < d.end_byte
        })
    }

    /// A private Rust inherent method is visible in its module and that
    /// module's descendants, not to a caller outside it. (A variant is
    /// written with no visibility of its own: it has its enum's.)
    fn rust_method_accessible(&self, m: DefRef) -> bool {
        if self.family[m.0] != Some(Family::Rust)
            || !self.def(m).private
            || self.def(m).kind == DefKind::EnumMember
            || self.rust_impl_trait(m).is_some()
        {
            return true;
        }
        let Some((f, at)) = *self.site.borrow() else { return true };
        let defs = &self.files.decl(m.0).defs();
        let module_at = |at| {
            defs.iter()
                .enumerate()
                .filter(|(_, d)| {
                    d.kind == DefKind::Namespace && d.start_byte <= at && at < d.end_byte
                })
                .min_by_key(|(_, d)| d.end_byte - d.start_byte)
                .map(|(i, _)| i)
        };
        let owner = module_at(self.def(m).start_byte);
        if f != m.0 {
            // a module in a file of its own below the method's
            // (`flags/defs.rs` calls what `flags/mod.rs` keeps private)
            return owner.is_none()
                && match (self.modsys.rust_module(m.0), self.modsys.rust_module(f)) {
                    (Some((theirs, above)), Some((mine, below))) => {
                        theirs == mine && below.len() > above.len() && below.starts_with(above)
                    }
                    _ => false,
                };
        }
        let Some(owner) = owner else { return true };
        let mut here = module_at(at);
        while let Some(i) = here {
            if i == owner {
                return true;
            }
            here = defs[i].parent;
        }
        false
    }

    /// A Rust or C++ type alias delegates a member it does not declare itself
    /// to the type it names (`Id::make()` where `type Id = Wide`).
    fn alias_member(&self, c: DefRef, name: &str, depth: usize) -> Option<DefRef> {
        let d = self.def(c);
        if !matches!(self.family[c.0], Some(Family::Rust | Family::C))
            || d.kind != DefKind::TypeAlias
            || depth == 0
        {
            return None;
        }
        let path = d.declared_type.as_ref().or(d.value_path.as_ref())?;
        let under = self.type_of_path(c.0, d.parent, path, true).filter(|t| *t != c)?;
        match self.member(&Target::Def(under), name, depth - 1) {
            Some(Target::Def(m)) => Some(m),
            _ => None,
        }
    }

    /// The concrete type an impl gives one of its trait's associated types.
    fn rust_trait_associated_type(&self, c: DefRef, tr: &str, name: &str) -> Option<DefRef> {
        let alias = self.members(c, name).into_iter().find(|r| {
            self.def(*r).kind == DefKind::TypeAlias
                && self.rust_impl_trait(*r).as_deref() == Some(tr)
        })?;
        let d = self.def(alias);
        let path = d.declared_type.as_ref().or(d.value_path.as_ref())?;
        self.type_of_path(alias.0, d.parent, path, true)
    }

    /// A member reached through Rust's user-defined `Deref` chain. The
    /// receiver's own members are tried before this helper, and each target's
    /// own members before the next target.
    fn rust_deref_member(&self, c: DefRef, name: &str, depth: usize) -> Option<DefRef> {
        if self.family[c.0] != Some(Family::Rust) || depth == 0 {
            return None;
        }
        let mut current = c;
        let mut seen = HashSet::from([c]);
        for _ in 0..depth {
            let target = self.rust_trait_associated_type(current, "Deref", "Target")?;
            if !seen.insert(target) {
                return None;
            }
            if let Some(found) = self.class_member(target, name, 4) {
                return Some(found);
            }
            current = target;
        }
        None
    }

    /// Go: whether a member named `name` is the name the use being resolved
    /// writes. An unexported name (not starting with a capital) is qualified
    /// by its package (the spec's Uniqueness of identifiers; go/types'
    /// `sameId`): another package's is another identifier.
    fn go_visible_here(&self, m: DefRef, name: &str) -> bool {
        if name.chars().next().is_some_and(char::is_uppercase) {
            return true;
        }
        let Some((here, _)) = *self.site.borrow() else { return true };
        let dir = |p: &str| p.rfind('/').map_or(String::new(), |i| p[..i].to_string());
        let (a, b) = (self.files.decl(here), self.files.decl(m.0));
        dir(a.path()) == dir(b.path()) && a.package() == b.package()
    }

    /// The constructors a type declares, in source order.
    fn constructors(&self, c: DefRef) -> Vec<DefRef> {
        let full = &self.def(c).name;
        // (a C++ specialization's constructors carry the template's name)
        let cname = &specialized(full).unwrap_or(full).to_string();
        // (a C# partial type's are those of every file that declares it)
        let mut out: Vec<DefRef> = std::iter::once(c)
            .chain(self.partials(c))
            .flat_map(|p| {
                self.children[p.0]
                    .get(&p.1)
                    .into_iter()
                    .flat_map(|m| m.values().flatten())
                    .map(move |&d| (p.0, d))
            })
            .filter(|r| {
                let d = self.def(*r);
                (d.kind == DefKind::Constructor && d.name != "deinit")
                    || (d.kind.is_callable()
                        // (a Java method of its class's name is a method: a
                        // constructor is declared without a result type)
                        && self.files.decl(r.0).lang() != Some(crate::lang::Lang::Java)
                        && (d.name == *cname
                            || matches!(
                                d.name.as_str(),
                                "__init__" | "constructor" | "initialize" | "__construct"
                            )))
            })
            .collect();
        // C++ `using B::B;` in the class: B's constructors are inherited
        // ([class.inhctor.init], [namespace.udecl])
        if self.files.decl(c.0).lang() == Some(Lang::Cpp) && self.def(c).kind.is_class_like() {
            let (lo, hi) = (self.def(c).start_byte, self.def(c).end_byte);
            let inherited: Vec<String> = self
                .files
                .decl(c.0)
                .imports()
                .iter()
                .filter(|imp| {
                    imp.form == ImportForm::From
                        && imp.scope.is_some_and(|(a, b)| lo <= a && b <= hi)
                })
                .filter_map(|imp| {
                    let base = imp.module.rsplit("::").next().unwrap_or(&imp.module);
                    let base = base.rsplit('.').next().unwrap_or(base);
                    imp.names.iter().any(|(n, _)| n == base).then(|| base.to_string())
                })
                .collect();
            for name in inherited {
                for b in self.written_bases(c) {
                    if b != c && self.def(b).name == name {
                        out.extend(self.constructors(b));
                    }
                }
            }
        }
        out.sort();
        out
    }

    /// A member of a Ruby module or class that another file adds: `module
    /// Faraday` is opened again by every file that puts something in it.
    fn reopened_member(&self, c: DefRef, name: &str) -> Option<DefRef> {
        if self.family[c.0] != Some(Family::Ruby) {
            return None;
        }
        let key = format!("{}.{name}", qual_key(Family::Ruby, &self.def(c).qualname));
        self.best(
            self.by_qual
                .get(&key)
                .into_iter()
                .flatten()
                .copied()
                .filter(|r| self.family[r.0] == Some(Family::Ruby)),
        )
    }

    /// JS: a function assigned to a function as its member (`Dataset.extractData
    /// = function () { … }` beside `function Dataset() { … }`), in its file.
    fn assigned_member(&self, c: DefRef, name: &str) -> Option<DefRef> {
        if self.family[c.0] != Some(Family::Ecma) || !self.def(c).kind.is_callable() {
            return None;
        }
        let owner = self.def(c).name.as_str();
        let found = self.files.decl(c.0).defs().iter().enumerate().filter(|(_, d)| {
            d.name == name && d.kind.is_callable() && d.rare().object.as_deref() == Some(owner)
        });
        self.best(found.map(|(i, _)| (c.0, i)))
    }

    /// RSpec: a bare name in `shared_examples 'x' do … end` that no block
    /// around it declares is a `let` of the place the examples are included
    /// (`it_behaves_like 'x'`): the innermost one around that line, when
    /// every place that includes them gives the same.
    fn shared_example_let(&self, f: usize, d: Option<usize>, name: &str) -> Option<DefRef> {
        if self.family[f] != Some(Family::Ruby) || self.files.decl(f).shared_examples().is_empty() {
            return None;
        }
        let line = (*self.cur.borrow())
            .filter(|(cf, _)| *cf == f)
            .map(|(cf, ri)| self.files[cf].refs[ri].line)
            .or_else(|| d.map(|x| self.files.decl(f).defs()[x].def_line))?;
        let shared = self
            .files
            .decl(f)
            .shared_examples()
            .iter()
            .filter(|(_, a, b)| *a <= line && line <= *b)
            .min_by_key(|(_, a, b)| b - a)?;
        let mut found: Vec<DefRef> = Vec::new();
        let including = self.example_includes.get(&shared.0).into_iter().flatten();
        for &(g, at) in including.filter(|(g, _)| self.family[*g] == Some(Family::Ruby)) {
            let file = &self.files[g];
            let at = &at;
            {
                let inner = self.top[g]
                    .get(name)
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|&i| {
                        file.defs[i].rare().scope_lines.is_some_and(|(a, b)| a <= *at && *at <= b)
                    })
                    .min_by_key(|&i| file.defs[i].rare().scope_lines.map(|(a, b)| b - a));
                match inner {
                    Some(i) if !found.contains(&(g, i)) => found.push((g, i)),
                    _ => {}
                }
            }
        }
        match found.as_slice() {
            [one] => Some(*one),
            _ => None,
        }
    }

    /// A member a Ruby class has through what another opening of it mixes in
    /// or extends: `Faraday::Response.register_middleware` in a file that
    /// opens `class Response` again, beside `extend MiddlewareRegistry` in
    /// the file that declares it.
    fn reopened_base_member(&self, c: DefRef, name: &str) -> Option<DefRef> {
        if self.family[c.0] != Some(Family::Ruby) {
            return None;
        }
        let key = qual_key(Family::Ruby, &self.def(c).qualname);
        let mut openings: Vec<DefRef> = self
            .by_qual
            .get(&key)
            .into_iter()
            .flatten()
            .copied()
            .filter(|r| {
                *r != c
                    && self.family[r.0] == Some(Family::Ruby)
                    && self.def(*r).kind.is_class_like()
            })
            .collect();
        openings.sort();
        openings.into_iter().find_map(|r| self.class_member(r, name, 4))
    }

    /// What a JS/TS module is when it is used as a value (`const Foo =
    /// require('./foo'); new Foo()`): the definition it assigns to
    /// `module.exports` or exports as its default, through modules that pass
    /// another one on (`module.exports = require('./lib/app')`).
    fn module_default(&self, files: &[usize], depth: usize) -> Option<Target> {
        let f = *files.first()?;
        if !matches!(self.family[f], Some(Family::Ecma | Family::Lua)) || depth == 0 {
            return None;
        }
        files
            .iter()
            .find_map(|&g| modules::reexport(self, g, "default", depth - 1))
            .filter(|t| matches!(t, Target::Def(_)))
    }

    /// Go: a member a type has through what it is written as, when it has
    /// none of the name itself. An alias (`type A = T`) is T; a defined type
    /// (`type Copy Base`) has Base's fields and what Base's embedded fields
    /// promote, and, when Base is an interface, its methods, but never the
    /// methods declared for Base; a method declared on an alias of a type is
    /// the type's (`func (a A) M()`).
    fn go_type_member(&self, c: DefRef, name: &str, depth: usize) -> Option<Target> {
        let d = self.def(c);
        if !self.members(c, name).is_empty() {
            return None;
        }
        if d.kind == DefKind::TypeAlias {
            if let Some(ty) = &d.declared_type {
                let t = self.type_of_path(c.0, d.parent, ty, true).filter(|t| *t != c)?;
                return self.member(&Target::Def(t), name, depth - 1);
            }
            let under = d.value_path.as_ref()?;
            let u = self.type_of_path(c.0, d.parent, under, true).filter(|u| *u != c)?;
            let ud = self.def(u);
            if ud.kind == DefKind::Interface || ud.kind == DefKind::TypeAlias {
                return self.member(&Target::Def(u), name, depth - 1);
            }
            let found = self.member(&Target::Def(u), name, depth - 1)?;
            // (Base's own methods are not Copy's)
            if let Target::Def(m) = found {
                if self.def(m).kind.is_callable() && self.members(u, name).contains(&m) {
                    return None;
                }
            }
            return Some(found);
        }
        // a method written on an alias of this type
        self.go_aliases(c)
            .into_iter()
            .find_map(|a| self.members(a, name).first().map(|&m| Target::Def(m)))
    }

    /// C# `[Cache]`: the attribute class `CacheAttribute` before a class
    /// `Cache`; `[@Cache]` is `Cache` alone (the standard's 23.3).
    fn csharp_attribute(
        &self,
        f: usize,
        d: Option<usize>,
        path: &[String],
        strict: bool,
    ) -> Option<(Target, Confidence)> {
        let last = path.last()?;
        // The attributed type's own nested class is the innermost scope.
        if path.len() == 1 {
            if let Some(owner) = d.filter(|&i| self.def((f, i)).kind.is_class_like()) {
                let bare = last.strip_prefix('@').unwrap_or(last);
                let name = if bare.ends_with("Attribute") || last.starts_with('@') {
                    bare.to_string()
                } else {
                    format!("{bare}Attribute")
                };
                if let Some(t) = self.members((f, owner), &name).into_iter().find(|&m| {
                    self.def(m).kind.is_class_like() && self.def(m).parent == Some(owner)
                }) {
                    return Some((Target::Def(t), Confidence::Extracted));
                }
            }
        }
        if let Some(bare) = last.strip_prefix('@') {
            let mut q = path.to_vec();
            *q.last_mut()? = bare.to_string();
            return self.resolve_path(f, d, &q, strict);
        }
        if !last.ends_with("Attribute") {
            let mut q = path.to_vec();
            q.last_mut()?.push_str("Attribute");
            if let Some(found @ (Target::Def(t), _)) = self.resolve_path(f, d, &q, strict) {
                if self.def(t).kind.is_class_like() {
                    return Some(found);
                }
            }
        }
        self.resolve_path(f, d, path, strict)
    }

    /// Go: the aliases (`type A = T`) whose type is `c`.
    fn go_aliases(&self, c: DefRef) -> Vec<DefRef> {
        // one map of the whole project's aliases: what it holds is the key
        // `go_aliases` (`alias_fingerprint`), not a read of every file
        self.trace.key(trace::key_hash("go_aliases", ""));
        if self.go_alias_map.borrow().is_none() {
            // (worked out from the top, whatever asks first)
            let depth = self.depth.replace(0);
            let saved = self.suspend();
            let typing = self.typing.replace(HashSet::new());
            self.trace.open();
            let mut map: HashMap<DefRef, Vec<DefRef>> = HashMap::new();
            for (f, file) in self.files.iter().enumerate() {
                if self.family[f] != Some(Family::Go) {
                    continue;
                }
                for (i, def) in file.defs.iter().enumerate() {
                    if def.kind != DefKind::TypeAlias {
                        continue;
                    }
                    let Some(ty) = &def.declared_type else { continue };
                    if let Some(t) = self.type_of_path(f, def.parent, ty, true) {
                        if t != (f, i) {
                            map.entry(t).or_default().push((f, i));
                        }
                    }
                }
            }
            self.trace.discard();
            *self.typing.borrow_mut() = typing;
            self.restore(saved);
            *self.depth.borrow_mut() = depth;
            *self.go_alias_map.borrow_mut() = Some(map);
        }
        self.go_alias_map.borrow().as_ref().and_then(|m| m.get(&c).cloned()).unwrap_or_default()
    }

    /// `name` looked up inside a target.
    fn member(&self, t: &Target, name: &str, depth: usize) -> Option<Target> {
        // Kotlin `Motor.make()` through `typealias Motor = Engine`: the
        // aliased class's member (its companion's included)
        if let Target::Def(c) = t {
            if let Some(a) = self.kotlin_aliased(*c) {
                return self.member(&Target::Def(a), name, depth);
            }
            // `Repo.Companion.make()`, `Repo.Factory.make()`: the companion's
            // members are the class's
            if self.def(*c).rare().companion.as_deref() == Some(name)
                && self.members(*c, name).is_empty()
            {
                return Some(Target::Def(*c));
            }
            // Scala: a name bound to a class and its companion object (an
            // import renames both, spec 4 'Non-given Imports') has the
            // object's members where the class has none of the name
            if self.files.decl(c.0).lang() == Some(Lang::Scala)
                && self.def(*c).kind.is_class_like()
                && self.members(*c, name).is_empty()
            {
                if let Some(o) = self.namesake(*c) {
                    if !self.members(o, name).is_empty() {
                        return self.member(&Target::Def(o), name, depth);
                    }
                }
            }
        }
        // C++ `delete r`: the destructor of r's class (`refs::DESTRUCTOR`)
        if name == crate::refs::DESTRUCTOR {
            let Target::Def(c) = t else { return None };
            if !self.def(*c).kind.is_class_like() {
                return None;
            }
            let dtor = format!("~{}", self.def(*c).name);
            return self.members(*c, &dtor).into_iter().next().map(Target::Def);
        }
        // C++ `h->Run()`, `(*h).Run()` on a smart pointer or an iterator: a
        // member the class lacks is that of what its `operator->` (else its
        // `operator*`) returns ([over.ref], [over.unary]); a raw pointer is
        // typed as the class itself
        if let Target::Def(c) = t {
            if self.files.decl(c.0).lang() == Some(Lang::Cpp)
                && self.def(*c).kind.is_class_like()
                && depth < 4
                && self.class_member(*c, name, depth).is_none()
            {
                for op in ["operator->", "operator*"] {
                    let Some(r) = self.cpp_operator_result(*c, op).filter(|r| r != c) else {
                        continue;
                    };
                    if self.class_member(r, name, depth).is_some() {
                        if let Some(o) = self.members(*c, op).into_iter().next() {
                            self.cpp_operator_hit.set(Some(o));
                        }
                        return self.member(&Target::Def(r), name, depth + 1);
                    }
                }
            }
        }
        match t {
            Target::Def(c) => {
                let d = self.def(*c);
                // Go: an embedded field is named by its type (`f.basicWriter`
                // of `struct { basicWriter }`), which the struct embeds
                if self.family[c.0] == Some(Family::Go)
                    && d.kind == DefKind::Struct
                    && self.members(*c, name).is_empty()
                {
                    let embedded = self.bases(*c).into_iter().find(|b| self.def(*b).name == name);
                    if let Some(b) = embedded {
                        self.embedded_hit.set(Some(b));
                        return Some(Target::Def(b));
                    }
                }
                if self.family[c.0] == Some(Family::Go) && depth > 0 {
                    if let Some(found) = self.go_type_member(*c, name, depth) {
                        return Some(found);
                    }
                }
                if d.kind == DefKind::Namespace {
                    let all = self.qualified_namespace_members(*c, name);
                    // (two files can each define the name in the namespace:
                    // `leveldb::Benchmark` of each benchmark's own file)
                    if let Some(f) = *self.asking.borrow() {
                        let own: Vec<DefRef> = all.iter().copied().filter(|m| m.0 == f).collect();
                        if !own.is_empty() {
                            return self.best(own).map(Target::Def);
                        }
                        let seen: Vec<DefRef> = all
                            .iter()
                            .copied()
                            .filter(|m| {
                                self.scopes.get(f).is_some_and(|s| s.imported.contains(&m.0))
                            })
                            .collect();
                        if !seen.is_empty() {
                            return self.best(seen).map(Target::Def);
                        }
                    }
                    if let Some(d) = self.best(all) {
                        return Some(Target::Def(d));
                    }
                    // TS `export as namespace Lib;`: a global name of the
                    // module that writes it, whose members are its exports
                    if self.family[c.0] == Some(Family::Ecma) && d.global && depth > 0 {
                        return self.member(&Target::Module(vec![c.0]), name, depth - 1);
                    }
                    if self.family[c.0] == Some(Family::Rust) {
                        // (no scope yet while the scopes are being built: an
                        // import's own path is walked then, as for a file)
                        if let Some(scope) = self.scopes.get(c.0).filter(|_| depth > 0) {
                            if let Some((b, _)) = self.rust_binding(c.0, Some(c.1), name) {
                                if let Some(t) = self.eval(&b, depth - 1) {
                                    return Some(t);
                                }
                            }
                            for (star, imp) in &scope.stars {
                                if matches!(star, Target::Ext(..))
                                    || !self.rust_import_in_scope(c.0, Some(c.1), *imp)
                                    || !self.star_brings(c.0, *imp, name)
                                {
                                    continue;
                                }
                                if let Some(t) = self.member(star, name, depth - 1) {
                                    return Some(t);
                                }
                            }
                        }
                        return modules::inline_submodule(self, *c, name);
                    }
                    return None;
                }
                // TS: a function, class or enum merged with a `namespace` of
                // its name has what the namespace declares
                if self.family[c.0] == Some(Family::Ecma) && d.kind != DefKind::Namespace {
                    let merged = self
                        .by_qual
                        .get(&qual_key(Family::Ecma, &d.qualname))
                        .into_iter()
                        .flatten()
                        .copied()
                        .filter(|o| o.0 == c.0 && self.def(*o).kind == DefKind::Namespace)
                        .flat_map(|o| self.namespace_members(o, name))
                        .collect::<Vec<_>>();
                    if !merged.is_empty() && self.members(*c, name).is_empty() {
                        return self.best(merged).map(Target::Def);
                    }
                }
                // `Color.RED.label()`: an enum's value has the enum's members
                // (after what the value declares itself: Java `DEFAULT { … }`)
                if d.kind == DefKind::EnumMember {
                    if let Some(own) = self.class_member(*c, name, 4) {
                        return Some(Target::Def(own));
                    }
                    let of =
                        d.parent.map(|p| (c.0, p)).filter(|e| self.def(*e).kind.is_class_like());
                    if let Some(e) = of {
                        return self.member(&Target::Def(e), name, depth);
                    }
                }
                if name == "new" && self.family[c.0] == Some(Family::Ruby) {
                    return Some(Target::Def(*c)); // `Klass.new` constructs Klass
                }
                self.class_member(*c, name, 4)
                    .or_else(|| self.alias_member(*c, name, depth))
                    .or_else(|| self.rust_deref_member(*c, name, depth))
                    .or_else(|| self.namesake_member(*c, name))
                    .or_else(|| self.reopened_member(*c, name))
                    .or_else(|| self.reopened_base_member(*c, name))
                    .or_else(|| self.assigned_member(*c, name))
                    .or_else(|| self.forwarded_member(*c, name, depth))
                    .map(Target::Def)
            }
            Target::Module(files) => {
                // JS / TS `export { helper as y }`: the module's `y` is helper,
                // whatever the file's own `y` is (an export specifier puts the
                // name among the exports, not in the file's scope)
                if depth > 0 {
                    for &g in files {
                        let renamed = self.family[g] == Some(Family::Ecma)
                            && self
                                .files
                                .decl(g)
                                .exports()
                                .iter()
                                .any(|(l, e)| e == name && l != name);
                        if renamed {
                            if let Some(t) = modules::reexport(self, g, name, depth - 1) {
                                return Some(t);
                            }
                        }
                    }
                }
                if files.iter().any(|&f| self.family[f] == Some(Family::Rust)) {
                    // An inline `mod` has its own scope. Its items are not
                    // top-level items of the file's module (`crate::f` cannot
                    // mean `crate::m::f`).
                    let direct = files
                        .iter()
                        .flat_map(|&f| {
                            self.top[f]
                                .get(name)
                                .into_iter()
                                .flatten()
                                .filter(move |&&d| self.files.decl(f).defs()[d].parent.is_none())
                                .map(move |&d| (f, d))
                        })
                        .collect::<Vec<_>>();
                    if let Some(d) = self.best(direct) {
                        return Some(Target::Def(d));
                    }
                } else if let Some(d) = self.top_in(files, name) {
                    return Some(Target::Def(d));
                }
                if let Some(sub) = modules::submodule(self, files, name) {
                    return Some(sub);
                }
                if depth == 0 {
                    return None;
                }
                // re-exported: a name the module binds by importing it
                for &f in files {
                    if let Some((b, _)) = self.scopes.get(f).and_then(|s| s.bindings.get(name)) {
                        if let Some(t) = self.eval(b, depth - 1) {
                            return Some(t);
                        }
                    }
                    if let Some(t) = modules::reexport(self, f, name, depth - 1) {
                        return Some(t);
                    }
                    for (star, imp) in self.scopes.get(f).map(|s| s.stars.as_slice()).unwrap_or(&[])
                    {
                        if matches!(star, Target::Ext(..)) || !self.star_brings(f, *imp, name) {
                            continue;
                        }
                        if let Some(t) = self.member(star, name, depth - 1) {
                            return Some(t);
                        }
                    }
                }
                // CommonJS: what `require` gives is what the module assigns
                // to `module.exports`; a name not the module's own is that
                // thing's (`const Foo = require('./foo'); Foo.create()`)
                if name != "default" {
                    if let Some(d @ Target::Def(_)) = self.module_default(files, depth - 1) {
                        return self.member(&d, name, depth - 1);
                    }
                }
                None
            }
            Target::Dir(d) => modules::dir_member(self, d, name),
            Target::Ns(ns) => {
                let full = format!("{ns}.{name}");
                if let Some(d) = self.best(self.fqn.get(&full).into_iter().flatten().copied()) {
                    return Some(Target::Def(d));
                }
                // (a namespace of that name, in any family)
                if FAMILIES.iter().any(|fam| self.namespaces.contains(&(*fam, full.clone()))) {
                    return Some(Target::Ns(full));
                }
                // A nested inline namespace has no synthetic block for its
                // enclosing namespace, so qualified lookup reaches its
                // members through this namespace-prefix target as well.
                if self.asking.borrow().is_some_and(|f| self.family[f] == Some(Family::C)) {
                    let found: Vec<DefRef> = self
                        .cpp_nested_inline_namespaces(ns)
                        .into_iter()
                        .flat_map(|c| self.qualified_namespace_members(c, name))
                        .collect();
                    return self.best(found).map(Target::Def);
                }
                None
            }
            Target::Ext(e, rest) => {
                let mut r = rest.clone();
                r.push(name.to_string());
                Some(Target::Ext(*e, r))
            }
        }
    }

    fn eval(&self, b: &Bind, depth: usize) -> Option<Target> {
        match b {
            Bind::T(t) => Some(t.clone()),
            Bind::Member(m, name) => self.member(m, name, depth),
        }
    }

    /// The type a definition belongs to: its class, or the type it is
    /// declared for (receiver, impl, extension, `A::m`).
    fn class_of(&self, f: usize, d: Option<usize>) -> Option<DefRef> {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            let def = &defs[x];
            if def.kind.is_class_like() || self.ecma_object_alias((f, x)) {
                return Some((f, x));
            }
            if def.kind == DefKind::Extension {
                return self.type_named(f, &def.name);
            }
            if let Some(owner) = &def.rare().owner {
                // (`impl<T> Holder<T>`: the type is `Holder`)
                let plain = owner.split('<').next().unwrap_or(owner).trim();
                let bare = plain.rsplit(['.', ':']).next().unwrap_or(plain);
                if let Some(t) = self.type_named(f, bare) {
                    return Some(t);
                }
            }
            cur = def.parent;
        }
        None
    }

    /// A C# local's written generic type, selected by arity when a namespace
    /// of the same name wins the ordinary lookup (`Result<T>` beside namespace
    /// `Result`; C# §7.8.1). Unparameterized paths keep that ordinary lookup.
    fn csharp_local_type_at_arity(&self, f: usize, l: &crate::facts::Local) -> Option<DefRef> {
        let arity = l.rare().targs.len().max(l.rare().targ_elems.len());
        if self.family[f] != Some(Family::CSharp) || !l.declared || arity == 0 {
            return None;
        }
        let [name] = l.path.as_slice() else { return None };
        let cands = self
            .by_name
            .get(name)
            .into_iter()
            .flatten()
            .copied()
            .filter(|r| {
                self.family[r.0] == Some(Family::CSharp)
                    && self.def(*r).kind.is_class_like()
                    && self.def(*r).rare().type_params.len() == arity
                    && self.in_reach_by_name(f, *r)
            })
            .collect();
        self.narrow(f, cands).map(|(r, _)| r)
    }

    /// A type by bare name: in the file, then in its family's scope.
    fn type_named(&self, f: usize, name: &str) -> Option<DefRef> {
        let local: Vec<DefRef> = self
            .files
            .decl(f)
            .defs()
            .iter()
            .enumerate()
            .filter(|(_, d)| d.kind.is_class_like() && d.name == name && !d.anonymous)
            .map(|(i, _)| (f, i))
            .collect();
        if !local.is_empty() {
            return self.best(local);
        }
        let fam = self.family[f];
        let cands: Vec<DefRef> = self
            .by_name
            .get(name)
            .into_iter()
            .flatten()
            .copied()
            .filter(|r| self.family[r.0] == fam && self.def(*r).kind.is_class_like())
            .filter(|r| self.in_reach_by_name(f, *r))
            .collect();
        self.narrow(f, cands).map(|(r, _)| r)
    }

    /// A bare name as the language sees it from `d` in file `f`; in a type
    /// position, only a type (or a module / namespace on the way to one).
    fn resolve_name(&self, f: usize, d: Option<usize>, name: &str) -> Option<Target> {
        let t = self.resolve_name_any(f, d, name)?;
        if !self.acceptable(&t) {
            // nothing but a member had the name: in a type position, the type
            let ty = self.type_named(f, name)?;
            return Some(Target::Def(ty));
        }
        Some(t)
    }

    /// In a type position (`types_only`), only a type or a module / namespace
    /// can be what a name means; a member of the same name shadows nothing.
    fn acceptable(&self, t: &Target) -> bool {
        if !*self.types_only.borrow() {
            return true;
        }
        match t {
            Target::Def(r) => {
                let k = self.def(*r).kind;
                k.is_class_like() || matches!(k, DefKind::TypeAlias | DefKind::Namespace)
            }
            _ => true,
        }
    }

    fn resolve_name_any(&self, f: usize, d: Option<usize>, name: &str) -> Option<Target> {
        let fam = self.family[f]?;
        let defs = &self.files.decl(f).defs();
        // Rust: a `use` in a block around the use shadows the module's names
        // (r[names.resolution.expansion.imports.shadowing]); the innermost
        // (with no site, the use is somewhere in `d`: a block of `d` is in
        // sight, the innermost first)
        let site = (*self.site.borrow()).filter(|(sf, _)| *sf == f).map(|(_, at)| at);
        let home = d.map(|x| (defs[x].start_byte, defs[x].end_byte));
        if site.is_some() || home.is_some() {
            let inner = self.scopes[f]
                .scoped
                .iter()
                .filter(|(lo, hi, n, _, _)| {
                    n == name
                        && match (site, home) {
                            (Some(at), _) => *lo <= at && at < *hi,
                            (None, Some((a, b))) => a <= *lo && *hi <= b,
                            _ => false,
                        }
                })
                .min_by_key(|(lo, hi, ..)| hi - lo);
            if let Some((_, _, _, b, imp)) = inner {
                if let Some(t) = self.eval(b, 3) {
                    if self.acceptable(&t) {
                        self.note_use(f, *imp, &t);
                        return Some(t);
                    }
                }
            }
        }
        // C++: a using-declaration in a block declares the name there and
        // hides every outer meaning, with the overload set fixed at its locus.
        if let Some(candidates) = self.cpp_using_declaration_candidates(f, d, name, true) {
            if let Some(r) = self.best(candidates) {
                if self.acceptable(&Target::Def(r)) {
                    return Some(Target::Def(r));
                }
            }
        }
        // enclosing definitions: nested functions; class members where
        // methods see them
        let item_line = (*self.cur.borrow())
            .filter(|(cf, _)| *cf == f)
            .map(|(cf, ri)| self.files[cf].refs[ri].line)
            .or_else(|| d.map(|x| defs[x].def_line));
        let mut cur = d;
        // (Python: what is written directly in a class body sees the class's
        // names; a method's body, a lambda's and a comprehension's past its
        // first iterable do not, 4.2.2 / 6.2.6)
        let mut python_body = fam == Family::Python
            && !site.is_some_and(|at| {
                self.files[f]
                    .class_inner_scopes
                    .iter()
                    .any(|&(a, b, ia, ib)| a <= at && at < b && !(ia <= at && at < ib))
            });
        // (Kotlin: past a nested class that is not `inner`, or a companion's
        // member, there is no instance of the classes around: only their
        // classifiers and companions' members are names there)
        let kotlin = self.files.decl(f).lang() == Some(Lang::Kotlin);
        let mut no_instance = false;
        let kotlin_static_ok = |no_instance: bool, m: DefRef| {
            !no_instance || self.def(m).is_static || self.def(m).kind.is_class_like()
        };
        while let Some(x) = cur {
            // (Python: a scope that declares the name `global` binds it as
            // the module's, for itself and the functions inside it)
            if fam == Family::Python
                && self.files[f].py_globals.iter().any(|(g, n)| *g == x && n == name)
            {
                break;
            }
            let python_member = python_body && defs[x].kind.is_class_like();
            if defs[x].kind.is_callable() || defs[x].block || defs[x].kind.is_class_like() {
                python_body = false;
            }
            // (TS: the names another block of the namespace exports)
            if fam == Family::Ecma
                && defs[x].kind == DefKind::Namespace
                && self.children[f].get(&x).and_then(|m| m.get(name)).is_none()
            {
                let merged = self.namespace_members((f, x), name);
                if let Some(r) = self.best(merged) {
                    if self.acceptable(&Target::Def(r)) {
                        return Some(Target::Def(r));
                    }
                }
            }
            // C++: an included reopening of the namespace is the same scope
            // for unqualified lookup ([namespace.def]). A direct declaration
            // keeps the ordinary lookup above; members of an inline namespace
            // participate here with the same declaration-locus rule.
            if self.files.decl(f).lang() == Some(Lang::Cpp)
                && defs[x].kind == DefKind::Namespace
                && self.children[f].get(&x).and_then(|m| m.get(name)).is_none()
            {
                let merged = self
                    .namespace_members((f, x), name)
                    .into_iter()
                    .filter(|r| {
                        (r.0 == f || self.scopes[f].imported.contains(&r.0))
                            && self.def(*r).parent.is_some_and(|p| {
                                let parent = self.def((r.0, p));
                                parent.kind == DefKind::Namespace
                                    && (parent.qualname == defs[x].qualname
                                        || self
                                            .files
                                            .decl(r.0)
                                            .inline_namespaces()
                                            .contains(&parent.start_byte))
                            })
                            && !self.cpp_namespace_function_declared_after_use(*r)
                    })
                    .collect::<Vec<_>>();
                if let Some(r) = self.best(merged) {
                    if self.acceptable(&Target::Def(r)) {
                        return Some(Target::Def(r));
                    }
                }
            }
            // C++ `namespace outer::inner { … }` opens `outer` too
            // ([namespace.def.general]): after `inner`, unqualified lookup
            // searches the visible blocks of `outer` before the global scope.
            if self.files.decl(f).lang() == Some(Lang::Cpp)
                && defs[x].kind == DefKind::Namespace
                && self.children[f].get(&x).and_then(|m| m.get(name)).is_none()
            {
                if let Some(outer) = defs[x].rare().owner.as_deref() {
                    let enclosing = self
                        .by_qual
                        .get(&qual_key(fam, outer))
                        .into_iter()
                        .flatten()
                        .copied()
                        .filter(|ns| {
                            self.def(*ns).kind == DefKind::Namespace
                                && (ns.0 == f || self.scopes[f].imported.contains(&ns.0))
                        })
                        .flat_map(|ns| {
                            self.children[ns.0]
                                .get(&ns.1)
                                .and_then(|m| m.get(name))
                                .into_iter()
                                .flatten()
                                .map(move |&i| (ns.0, i))
                        })
                        .filter(|r| {
                            let d = self.def(*r);
                            !(d.rare().owner.is_some() && d.kind.is_callable())
                                && !self.cpp_namespace_function_declared_after_use(*r)
                        });
                    if let Some(r) = self.best(enclosing) {
                        if self.acceptable(&Target::Def(r)) {
                            return Some(Target::Def(r));
                        }
                    }
                }
            }
            // (Kotlin: the local functions of every function around come
            // before the members of an implicit receiver: a local class's
            // method calls the function's local `f` before its own `f`, the
            // specification's "Call without an explicit receiver")
            if kotlin && defs[x].kind.is_class_like() {
                let mut up = defs[x].parent;
                while let Some(y) = up {
                    if defs[y].kind.is_callable() || defs[y].block {
                        let local = self.children[f]
                            .get(&y)
                            .and_then(|m| m.get(name))
                            .into_iter()
                            .flatten()
                            .copied()
                            .filter(|&i| {
                                defs[i].kind.is_callable()
                                    && site.is_none_or(|at| defs[i].start_byte <= at)
                                    && item_line.is_none_or(|line| {
                                        defs[i]
                                            .rare()
                                            .scope_lines
                                            .is_none_or(|(a, b)| a <= line && line <= b)
                                    })
                            });
                        if let Some(r) = self.best(local.map(|i| (f, i))) {
                            if self.acceptable(&Target::Def(r)) {
                                return Some(Target::Def(r));
                            }
                        }
                    }
                    up = defs[y].parent;
                }
            }
            if let Some(k) = self.children[f].get(&x).and_then(|m| m.get(name)) {
                // (a closure no definition holds is a scope like a function)
                let callable_scope = defs[x].kind.is_callable() || defs[x].block;
                // (Python: a class body's names are seen by what is written
                // directly in it, never by its methods' bodies)
                // (TS: an enum's members are names inside the enum, before
                // the file's: checker `resolveEntityName` in an initializer.
                // C and C++ enumeration scopes work the same way, except that
                // an enumerator is visible only after its own definition.)
                let member_scope = (fam.implicit_this() && defs[x].kind.is_class_like())
                    || python_member
                    || (matches!(fam, Family::Ecma | Family::C) && defs[x].kind == DefKind::Enum);
                if callable_scope || member_scope || defs[x].kind == DefKind::Namespace {
                    // (Java: a local class is a name from its declaration on,
                    // JLS 6.3; before it the outer meaning holds)
                    // (Kotlin: a local function or class likewise, the
                    // specification's "Scopes and identifiers")
                    let java_local_before = |i: usize| {
                        callable_scope
                            && site.is_some_and(|at| at < defs[i].start_byte)
                            && ((defs[i].kind.is_class_like()
                                && self.files.decl(f).lang() == Some(Lang::Java))
                                || (kotlin
                                    && (defs[i].kind.is_class_like()
                                        || defs[i].kind.is_callable())))
                    };
                    // (Python: a class body runs in order: a name is the
                    // class's once its statement has run)
                    let python_unbound =
                        |i: usize| python_member && site.is_some_and(|at| at < defs[i].end_byte);
                    // [basic.scope.pdecl]: an enumerator's locus is after its
                    // definition. Its own initializer therefore sees the outer
                    // name; a later initializer sees this enumerator.
                    let enum_unbound = |i: usize| {
                        fam == Family::C
                            && defs[x].kind == DefKind::Enum
                            && site.is_some_and(|at| at < defs[i].end_byte)
                    };
                    let kotlin_members = kotlin && defs[x].kind.is_class_like();
                    // (Kotlin: a member before a companion's of its name, from
                    // where there is an instance)
                    let instance_one = kotlin_members
                        && !no_instance
                        && k.iter().any(|&i| !defs[i].is_static && !defs[i].kind.is_class_like());
                    let candidates = k.iter().copied().filter(|&i| {
                        !(kotlin_members && !kotlin_static_ok(no_instance, (f, i)))
                            && !(kotlin_members && self.kotlin_inapplicable(f, d, (f, i)))
                            && !(instance_one && defs[i].is_static)
                            && !java_local_before(i)
                            && !python_unbound(i)
                            && !enum_unbound(i)
                            && !self.cpp_namespace_function_declared_after_use((f, i))
                            && !defs[i].explicit_interface
                            && self.csharp_invocable((f, i))
                            && ((fam != Family::Rust && defs[i].rare().scope_lines.is_none())
                                || item_line.is_some_and(|line| {
                                    defs[i]
                                        .rare()
                                        .scope_lines
                                        .is_none_or(|(a, b)| a <= line && line <= b)
                                }))
                    });
                    let mut candidates: Vec<usize> = candidates.collect();
                    // (Kotlin: of a function's local functions in sight, the
                    // one of the innermost block)
                    if kotlin && callable_scope && candidates.len() > 1 {
                        let span =
                            |i: usize| defs[i].rare().scope_lines.map_or(u32::MAX, |(a, b)| b - a);
                        let inner = candidates.iter().map(|&i| span(i)).min().unwrap_or(u32::MAX);
                        candidates.retain(|&i| span(i) == inner);
                    }
                    if let Some(r) = self.best(candidates.into_iter().map(|i| (f, i))) {
                        if self.acceptable(&Target::Def(r)) {
                            return Some(Target::Def(r));
                        }
                    }
                }
            }
            // C++: after the declarator-id of an out-of-line definition, the
            // function's parameter list and body are in its namespace's scope
            // ([basic.scope.namespace]). Its lexical parent is outside that
            // namespace, so follow the owner written in the declarator.
            if self.files.decl(f).lang() == Some(Lang::Cpp)
                && defs[x].parent.is_none()
                && defs[x].kind.is_callable()
            {
                if let Some(owner) = defs[x].rare().owner.as_deref() {
                    let candidates = self
                        .by_qual
                        .get(&qual_key(fam, owner))
                        .into_iter()
                        .flatten()
                        .copied()
                        .filter(|ns| {
                            self.def(*ns).kind == DefKind::Namespace
                                && (ns.0 == f || self.scopes[f].imported.contains(&ns.0))
                        })
                        .flat_map(|ns| self.namespace_members(ns, name))
                        .filter(|r| {
                            (r.0 == f || self.scopes[f].imported.contains(&r.0))
                                && !self.cpp_namespace_function_declared_after_use(*r)
                        });
                    if let Some(r) = self.best(candidates) {
                        if self.acceptable(&Target::Def(r)) {
                            return Some(Target::Def(r));
                        }
                    }
                }
            }
            // (Ruby: a constant is looked up in the lexical nesting first, and
            // only then in the ancestors of the innermost class, the
            // `class_of` lookup below: vm_get_ev_const)
            let ruby_constant =
                fam == Family::Ruby && name.chars().next().is_some_and(char::is_uppercase);
            if fam.implicit_this()
                && defs[x].kind.is_class_like()
                && !ruby_constant
                && !(fam == Family::C && defs[x].kind == DefKind::Enum)
            {
                if let Some(m) = self.class_member((f, x), name, 4) {
                    if self.acceptable(&Target::Def(m))
                        && kotlin_static_ok(no_instance, m)
                        && !self.kotlin_inapplicable(f, d, m)
                        && self.objc_bare_member(f, d, m)
                    {
                        return Some(Target::Def(m));
                    }
                }
            }
            if kotlin && defs[x].is_static {
                no_instance = true;
            }
            cur = defs[x].parent;
        }
        if fam.implicit_this() {
            if let Some(c) = self.class_of(f, d) {
                if !(fam == Family::C && self.def(c).kind == DefKind::Enum) {
                    if let Some(m) = self.class_member(c, name, 4) {
                        if self.acceptable(&Target::Def(m))
                            && kotlin_static_ok(no_instance, m)
                            && !self.kotlin_inapplicable(f, d, m)
                            && self.objc_bare_member(f, d, m)
                        {
                            return Some(Target::Def(m));
                        }
                    }
                }
            }
        }
        // RSpec `let(:conn)`: a name of the block it is written in; of
        // several, the innermost around the use, and none outside them
        let scoped: Vec<usize> = self.top[f]
            .get(name)
            .into_iter()
            .flatten()
            .copied()
            .filter(|&i| defs[i].rare().scope_lines.is_some())
            .collect();
        if !scoped.is_empty() {
            let at = (*self.cur.borrow())
                .filter(|(cf, _)| *cf == f)
                .map(|(cf, ri)| self.files[cf].refs[ri].line)
                .or_else(|| d.map(|x| defs[x].def_line));
            let inner = at.and_then(|line| {
                scoped
                    .iter()
                    .copied()
                    .filter(|&i| {
                        defs[i].rare().scope_lines.is_some_and(|(a, b)| a <= line && line <= b)
                    })
                    .min_by_key(|&i| defs[i].rare().scope_lines.map(|(a, b)| b - a))
            });
            if let Some(i) = inner {
                return Some(Target::Def((f, i)));
            }
        }
        if let Some(found) = self.shared_example_let(f, d, name) {
            return Some(Target::Def(found));
        }
        // Kotlin: an import by name (an alias too) comes before the
        // package's declarations, the file's own included; a name renamed by
        // an `as` import is no name of the file (spec 'Linked scopes')
        let kotlin_hidden: Vec<Target> = if kotlin {
            if let Some((b, imp)) = self.rust_binding(f, d, name) {
                if let Some(t) = self.eval(&b, 3) {
                    if self.acceptable(&t) {
                        self.note_use(f, imp, &t);
                        return Some(t);
                    }
                }
            }
            self.files
                .decl(f)
                .imports()
                .iter()
                .filter(|i| i.form == ImportForm::From)
                .flat_map(|i| i.names.iter())
                .filter(|(n, a)| n == name && a.as_deref().is_some_and(|a| a != name))
                .filter_map(|(_, a)| {
                    let (b, _) = self.scopes[f].bindings.get(a.as_deref()?)?;
                    self.eval(b, 3)
                })
                .collect()
        } else {
            Vec::new()
        };
        // A file-scope C++ using-declaration is a namespace-scope declaration,
        // not a project-wide guess by the imported function's name.
        if let Some(candidates) = self.cpp_using_declaration_candidates(f, d, name, false) {
            if let Some(r) = self.best(candidates) {
                if self.acceptable(&Target::Def(r)) {
                    return Some(Target::Def(r));
                }
            }
        }
        let top = if fam == Family::Rust {
            // Scope filters apply before choosing among same-named items: an
            // inner block's item must not hide the module's item outside it.
            self.best(
                self.top[f]
                    .get(name)
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|&i| {
                        let r = (f, i);
                        self.def(r).kind != DefKind::Extension
                            && self.def(r).rare().scope_lines.is_none()
                            && self.acceptable(&Target::Def(r))
                    })
                    .map(|i| (f, i)),
            )
        } else {
            self.top_in(&[f], name)
        };
        if let Some(r) = top {
            if self.acceptable(&Target::Def(r))
                && !kotlin_hidden.contains(&Target::Def(r))
                && self.cs_namespace_in_sight(f, d, r)
                && self.rust_module_in_sight(f, d, r)
            {
                return Some(Target::Def(r));
            }
        }
        // A glob in a block is a closer import than a named import of the
        // module. Wildcards have no named binding, so find their block here.
        let scala = self.files.decl(f).lang() == Some(crate::lang::Lang::Scala);
        if (fam == Family::Rust || scala) && (site.is_some() || home.is_some()) {
            let inner = self
                .files
                .decl(f)
                .imports()
                .iter()
                .enumerate()
                .filter(|(_, imp)| {
                    imp.form == ImportForm::Wildcard
                        && imp.scope.is_some_and(|(lo, hi)| match (site, home) {
                            (Some(at), _) => lo <= at && at < hi,
                            (None, Some((a, b))) => a <= lo && hi <= b,
                            _ => false,
                        })
                })
                .min_by_key(|(_, imp)| {
                    let (lo, hi) = imp.scope.expect("filtered scoped import");
                    hi - lo
                });
            if let Some((imp, _)) = inner {
                // (Scala: the qualifier is a name of the scope, a value too)
                let qualifier = if scala { self.scala_import_qualifier(f, d, imp) } else { None };
                let star = qualifier.or_else(|| match &self.scopes[f].modules[imp] {
                    ModRes::Target(t) => Some(t.clone()),
                    _ => None,
                });
                if let Some(star) = &star {
                    if !matches!(star, Target::Ext(..)) {
                        if let Some(t) = self.member(star, name, 2) {
                            if self.acceptable(&t)
                                && self.rust_glob_visible(f, d, star, name, &t)
                                && self.scala_star_ok(f, imp, name, &t)
                            {
                                self.note_use(f, imp, &t);
                                return Some(t);
                            }
                        }
                    }
                }
            }
        }
        let scope = &self.scopes[f];
        if let Some((b, imp)) = self.rust_binding(f, d, name) {
            if let Some(t) = self.eval(&b, 3) {
                if self.acceptable(&t) {
                    self.note_use(f, imp, &t);
                    return Some(t);
                }
            }
        }
        // Scala: a wildcard import beats a member of the package another
        // compilation unit defines (Typer's `BindingPrec`: WildImport above
        // PackageClause); Java has it the other way round
        if self.files.decl(f).lang() == Some(crate::lang::Lang::Scala) {
            for (star, imp) in &scope.stars {
                if matches!(star, Target::Ext(..)) {
                    continue;
                }
                if let Some(t) = self.member(star, name, 2) {
                    if self.acceptable(&t) && self.scala_star_ok(f, *imp, name, &t) {
                        self.note_use(f, *imp, &t);
                        return Some(t);
                    }
                }
            }
        }
        if let Some(t) = modules::scope_lookup(self, fam, f, d, name) {
            if self.acceptable(&t) && !kotlin_hidden.contains(&t) {
                return Some(t);
            }
        }
        for (star, imp) in &scope.stars {
            // an external module's contents are unknown: it names nothing
            if matches!(star, Target::Ext(..))
                || !self.rust_import_in_scope(f, d, *imp)
                || !self.star_brings(f, *imp, name)
            {
                continue;
            }
            let import = self.files.decl(f).imports().get(*imp);
            let found = if fam == Family::CSharp && import.is_some_and(|imp| imp.is_static) {
                // `using static T` imports the members T declares, not the
                // members its bases declare (C# §14.5.4).
                match star {
                    Target::Def(c) => self.best(self.members(*c, name)).map(Target::Def),
                    _ => self.member(star, name, 2),
                }
            } else {
                self.member(star, name, 2)
            };
            if let Some(t) = found {
                if self.acceptable(&t)
                    && self.rust_glob_visible(f, d, star, name, &t)
                    && self.scala_star_ok(f, *imp, name, &t)
                {
                    self.note_use(f, *imp, &t);
                    return Some(t);
                }
            }
        }
        // a spec: the methods of the modules `RSpec.configure` includes in
        // every example (`config.include Faraday::IntegrationHelpers`). A
        // name it calls that nothing else answers to can only be theirs
        if fam == Family::Ruby && crate::community::is_test_path(self.files.decl(f).path()) {
            if let Some(m) = self.spec_helper_member(name) {
                return Some(Target::Def(m));
            }
        }
        None
    }

    /// Scala: what the qualifier of import `imp` names as a name of the
    /// scope where it is written (spec 4 'Import Clauses': `import p.*` where
    /// p is a stable identifier, resolved like any other name: through an
    /// earlier import, or a value whose type's members it brings).
    fn scala_import_qualifier(&self, f: usize, d: Option<usize>, imp: usize) -> Option<Target> {
        thread_local! {
            static BUSY: std::cell::RefCell<Vec<(usize, usize)>> =
                const { std::cell::RefCell::new(Vec::new()) };
        }
        if BUSY.with(|b| b.borrow().contains(&(f, imp))) {
            return None;
        }
        let module = self.files.decl(f).imports().get(imp)?.module.clone();
        let path: Vec<String> = module.split('.').map(str::to_string).collect();
        if path.is_empty() || path[0].is_empty() {
            return None;
        }
        BUSY.with(|b| b.borrow_mut().push((f, imp)));
        let calling = self.calling.replace(false);
        let found = (|| {
            if let [one] = path.as_slice() {
                if self.is_local_name(f, d, one) {
                    return self.local_type(f, d, one).map(|(t, _)| Target::Def(t));
                }
            }
            match self.resolve_path(f, d, &path, false) {
                Some((Target::Def(x), _)) if self.def(x).kind.is_class_like() => {
                    Some(Target::Def(x))
                }
                Some((Target::Def(x), _)) if self.def(x).kind == DefKind::Namespace => {
                    Some(Target::Def(x))
                }
                Some((Target::Module(m), _)) => Some(Target::Module(m)),
                Some((Target::Def(_), _)) => self.type_of_path(f, d, &path, false).map(Target::Def),
                _ => None,
            }
        })();
        *self.calling.borrow_mut() = calling;
        BUSY.with(|b| b.borrow_mut().retain(|x| *x != (f, imp)));
        found
    }

    /// Scala: whether a wildcard import brings `found` as `name`: not when
    /// a selector of the same clause names it (`import p.{X as Y, *}`,
    /// `import p.{X as _, *}`), nor a private member (spec 4 'Import
    /// Clauses': only the importable members).
    fn scala_star_ok(&self, f: usize, imp: usize, name: &str, found: &Target) -> bool {
        let decl = self.files.decl(f);
        if decl.lang() != Some(crate::lang::Lang::Scala) {
            return true;
        }
        let imports = decl.imports();
        let Some(byte) = imports.get(imp).map(|i| i.byte) else { return true };
        if imports.iter().any(|i| {
            i.byte == byte && i.form == ImportForm::From && i.names.iter().any(|(n, _)| n == name)
        }) {
            return false;
        }
        !matches!(found, Target::Def(m) if self.def(*m).private)
    }

    /// A method named `name` of a module some file's `RSpec.configure`
    /// includes (`config.include M`): the one there is.
    fn spec_helper_member(&self, name: &str) -> Option<DefRef> {
        let mut found: Option<DefRef> = None;
        {
            for path in self.spec_includes.get("").into_iter().flatten() {
                let key = qual_key(Family::Ruby, &path.join("::"));
                let modules = self.by_qual.get(&key).into_iter().flatten().copied();
                for module in modules.filter(|m| self.def(*m).kind.is_class_like()) {
                    let hit = self
                        .members(module, name)
                        .into_iter()
                        .chain(self.reopened_member(module, name))
                        .find(|x| self.def(*x).kind.is_callable());
                    if let Some(x) = hit {
                        if found.is_some_and(|y| y != x) {
                            return None;
                        }
                        found = Some(x);
                    }
                }
            }
        }
        found
    }

    fn note_use(&self, f: usize, imp: usize, t: &Target) {
        if let Target::Def((g, _)) = t {
            if *g != f {
                self.trace.used(f, imp, *g);
                self.used.borrow_mut().entry((f, imp)).or_default().insert(*g);
            }
        }
    }

    /// A path (`["mod", "f"]`, `["self", "m"]`) as seen from `d` in `f`.
    /// `bases` is set when resolving a base list (no name-only fallback for
    /// members then).
    /// JS / TS: a class's static members and its instances' are two tables.
    /// A static member reached through a value (`r.find()` of `r: Repo`,
    /// `this.find()`) is not the instance's: the instance member of the name
    /// a base declares is, else nothing.
    fn ecma_instance_member(
        &self,
        f: usize,
        d: Option<usize>,
        path: &[String],
        found: Option<(Target, Confidence)>,
    ) -> Option<(Target, Confidence)> {
        let Some((Target::Def(m), conf)) = found else { return found };
        if self.family[f] != Some(Family::Ecma) || !self.def(m).is_static || path.len() < 2 {
            return found;
        }
        let head = path[0].as_str();
        // (`this` / `super` in a static method or a static block is the
        // class: only a method of the instances makes them a value)
        let instance_side = || {
            let defs = self.files.decl(f).defs();
            let mut cur = d;
            while let Some(x) = cur {
                if defs[x].kind.is_class_like() {
                    return false;
                }
                if defs[x].kind.is_callable()
                    && defs[x].parent.is_some_and(|p| defs[p].kind.is_class_like())
                {
                    return !defs[x].is_static;
                }
                cur = defs[x].parent;
            }
            false
        };
        let through_value = (matches!(head, "self" | "this" | "super") && instance_side())
            || self.is_local_name(f, d, head);
        if !through_value {
            return found;
        }
        let name = &self.def(m).name;
        let class = self.class_of(m.0, self.def(m).parent)?;
        // (`static find()` beside `find()`: the class's own instance member)
        let own = self
            .files
            .decl(class.0)
            .defs()
            .iter()
            .position(|x| x.parent == Some(class.1) && !x.is_static && &x.name == name)
            .map(|i| (class.0, i));
        own.into_iter()
            .map(Some)
            .chain(self.bases(class).into_iter().map(|b| self.class_member(b, name, 4)))
            .flatten()
            .find(|x| !self.def(*x).is_static)
            .map(|x| (Target::Def(x), conf))
    }

    fn resolve_path(
        &self,
        f: usize,
        d: Option<usize>,
        path: &[String],
        bases: bool,
    ) -> Option<(Target, Confidence)> {
        // (Lua `_G.f`: the global table's field, the global `f`, which no
        // local hides: manual 'Environments and the Global Environment')
        if self.family[f] == Some(Family::Lua) && path.len() >= 2 && path[0] == "_G" {
            let outer = self.lua_globals.replace(true);
            let found = self.resolve_path_any(f, d, &path[1..], bases);
            self.lua_globals.set(outer);
            return found;
        }
        let found = self.resolve_path_any(f, d, path, bases);
        // (Lua: a local definition of this file out of its scope is no
        // meaning, however it was found, a guess by name included; another
        // file's is reached through what that file returns)
        let here = (*self.site.borrow()).map(|(sf, _)| sf);
        match found {
            Some((Target::Def(t), _)) if here == Some(t.0) && !self.lua_in_scope(t) => None,
            found => found,
        }
    }

    /// Whether a Lua local definition is a name where the reference being
    /// resolved is written (§3.5): in its file, from its declaration to the
    /// end of its block. Any other definition is.
    fn lua_in_scope(&self, r: DefRef) -> bool {
        let Some((lo, hi)) = self.def(r).rare().scope_bytes else { return true };
        if self.lua_globals.get() {
            return false;
        }
        match *self.site.borrow() {
            Some((sf, at)) => sf == r.0 && lo <= at && at < hi,
            None => self.asking.borrow().is_none_or(|a| a == r.0),
        }
    }

    /// Elixir: what a call, a capture (`&f/1`) or a struct (`%Mod{}`)
    /// names, by the compiler's rules and nothing else (no guess by name):
    /// a remote `Mod.f` is the function of that name and arity in the module
    /// `Mod` expands to where it is written (`elixir_aliases:expand`), a
    /// private one only from inside that module; a local `f` is the innermost
    /// module's own function, else one an `import` in force brings in
    /// (`elixir_dispatch:find_imports`).
    fn elixir_ref(&self, f: usize, d: Option<usize>, r: &RefFact) -> Option<(Target, Confidence)> {
        let defs = self.files.decl(f).defs();
        let mut module = d;
        while let Some(x) = module {
            if matches!(defs[x].kind, DefKind::Module | DefKind::Interface) {
                break;
            }
            module = defs[x].parent;
        }
        let here = module.map(|m| (f, m));
        let found = if matches!(r.context, "struct" | "derive") || r.kind == RefKind::Implements {
            let name = modules::elixir_expand(self, f, r.byte, &r.path.join("."));
            modules::elixir_module_def(self, &name)
        } else {
            let (name, segs) = r.path.split_last()?;
            if segs.is_empty() {
                here.and_then(|m| self.elixir_function(m, name, r.args, true))
                    .or_else(|| self.elixir_imported(f, r.byte, name, r.args))
            } else {
                let module = modules::elixir_expand(self, f, r.byte, &segs.join("."));
                let m = modules::elixir_module_def(self, &module)?;
                self.elixir_function(m, name, r.args, here == Some(m))
            }
        };
        found.map(|t| (Target::Def(t), Confidence::Extracted))
    }

    /// The function `name` of an Elixir module that takes `arity` arguments
    /// (a parameter with a default makes the lower arities too); a private
    /// one only when `private` allows it. Of several clauses, the first.
    fn elixir_function(
        &self,
        m: DefRef,
        name: &str,
        arity: Option<u8>,
        private: bool,
    ) -> Option<DefRef> {
        let defs = self.files.decl(m.0).defs();
        defs.iter()
            .position(|x| {
                let all = x.plist.len();
                let required = x.plist.iter().filter(|p| !p.optional).count();
                x.parent == Some(m.1)
                    && x.kind.is_callable()
                    && x.name == name
                    && (private || !x.private)
                    && arity.is_none_or(|a| required <= a as usize && a as usize <= all)
            })
            .map(|i| (m.0, i))
    }

    /// The function a local Elixir call reaches through the imports in force
    /// where it is written: per module, its latest `import` decides (`only:`
    /// lists replace the names, an `except:` after an import of the module
    /// narrows that import's), and a name with a leading `_` is imported only
    /// when `only:` lists it.
    fn elixir_imported(
        &self,
        f: usize,
        byte: usize,
        name: &str,
        arity: Option<u8>,
    ) -> Option<DefRef> {
        enum Allowed {
            Only(Vec<(String, u8)>),
            All(Vec<(String, u8)>),
        }
        let mut per: Vec<(DefRef, Allowed)> = Vec::new();
        for (i, imp) in self.files.decl(f).imports().iter().enumerate() {
            let in_force =
                imp.byte < byte && imp.scope.is_none_or(|(lo, hi)| lo <= byte && byte < hi);
            if !in_force || !matches!(imp.form, ImportForm::Wildcard | ImportForm::From) {
                continue;
            }
            let Some(ModRes::Target(Target::Def(m))) = self.scopes[f].modules.get(i) else {
                continue;
            };
            let m = *m;
            let prev = per.iter().position(|(pm, _)| *pm == m);
            let listed = !imp.only.is_empty() && !imp.only[0].0.starts_with(':');
            let allowed = if listed {
                Allowed::Only(imp.only.clone())
            } else {
                match prev.map(|j| &per[j].1) {
                    Some(Allowed::Only(was)) if !imp.except.is_empty() => Allowed::Only(
                        was.iter().filter(|x| !imp.except.contains(x)).cloned().collect(),
                    ),
                    Some(Allowed::All(was)) if !imp.except.is_empty() => {
                        Allowed::All(was.iter().chain(&imp.except).cloned().collect())
                    }
                    _ => Allowed::All(imp.except.clone()),
                }
            };
            match prev {
                Some(j) => {
                    per.remove(j);
                    per.push((m, allowed));
                }
                None => per.push((m, allowed)),
            }
        }
        let named = |list: &[(String, u8)]| {
            list.iter().any(|(n, a)| n == name && arity.is_none_or(|x| x == *a))
        };
        per.iter().rev().find_map(|(m, allowed)| {
            let ok = match allowed {
                Allowed::Only(list) => named(list),
                Allowed::All(except) => !name.starts_with('_') && !named(except),
            };
            ok.then(|| self.elixir_function(*m, name, arity, false)).flatten()
        })
    }

    fn resolve_path_any(
        &self,
        f: usize,
        d: Option<usize>,
        path: &[String],
        bases: bool,
    ) -> Option<(Target, Confidence)> {
        // C 6.2.3: `struct item` names the tag even when a typedef named
        // `item` stands for another type. The extractor preserves that syntax
        // in the first segment; only a class-like tag can answer it.
        if self.files.decl(f).lang() == Some(Lang::C) {
            if let Some(head) = path.first() {
                let name = ["struct ", "union ", "enum "]
                    .into_iter()
                    .find_map(|prefix| head.strip_prefix(prefix));
                if let Some(name) = name {
                    let tag = self.type_named(f, name)?;
                    return self.walk(Target::Def(tag), &path[1..], Confidence::Extracted);
                }
            }
        }
        // JS / TS `r["find"]`: the member of that name, else an element
        if let Some(i) = path.iter().position(|s| crate::refs::keyed_member_name(s).is_some()) {
            let mut named = path.to_vec();
            named[i] = crate::refs::keyed_member_name(&path[i])?.to_string();
            if let Some(found) = self.resolve_path(f, d, &named, bases) {
                return Some(found);
            }
            named[i] = crate::refs::ELEMENT.to_string();
            return self.resolve_path(f, d, &named, bases);
        }
        // JS / TS `o.#secret`: a private name is the member of the class
        // around the use that declares it, whatever `o` is
        // (PrivateEnvironment: the innermost class with the name)
        if self.family[f] == Some(Family::Ecma)
            && path.len() == 2
            && path[1].starts_with('#')
            && path[0] != "self"
        {
            let defs = self.files.decl(f).defs();
            let mut cur = d;
            while let Some(x) = cur {
                if defs[x].kind.is_class_like() {
                    if let Some(i) =
                        defs.iter().position(|m| m.parent == Some(x) && m.name == path[1])
                    {
                        return Some((Target::Def((f, i)), Confidence::Extracted));
                    }
                }
                cur = defs[x].parent;
            }
        }
        let found = self.resolve_path_inner(f, d, path, bases, false);
        let found = self.ecma_instance_member(f, d, path, found);
        // `new Name(text)` inside a class with a method `Name`: `new` names a
        // type, never the method of that name
        let found = match found {
            Some((Target::Def(m), _))
                if *self.ref_kind.borrow() == Some(RefKind::New)
                    && self.def(m).kind.is_callable()
                    && self.def(m).kind != DefKind::Constructor
                    && self.files.decl(f).lang().is_some_and(|l| {
                        matches!(
                            l,
                            Lang::CSharp
                                | Lang::Java
                                | Lang::JavaScript
                                | Lang::TypeScript
                                | Lang::Tsx
                                | Lang::Php
                                | Lang::Cpp
                        )
                    }) =>
            {
                let before = self.types_only.replace(true);
                let typed = self.resolve_path_inner(f, d, path, bases, false);
                *self.types_only.borrow_mut() = before;
                match typed {
                    Some((Target::Def(c), conf)) if self.def(c).kind.is_class_like() => {
                        Some((Target::Def(c), conf))
                    }
                    _ => found,
                }
            }
            other => other,
        };
        // a module called, constructed or named as a type is what it exports
        // as itself (`const express = require('../'); express()`)
        if let Some((Target::Module(fs), conf)) = &found {
            if *self.calling.borrow() || *self.types_only.borrow() || bases {
                if let Some(t) = self.module_default(fs, 3) {
                    return Some((t, *conf));
                }
            }
        }
        // Rust `io::Error::error_message(msg)`: a method a trait of the
        // project gives a library's type, called through the type's path
        let found = match found {
            Some((Target::Ext(..), _))
                if self.family[f] == Some(Family::Rust)
                    && *self.calling.borrow()
                    && !bases
                    && path.len() >= 2
                    && !path.iter().any(|s| s == "()" || s.starts_with('['))
                    && path[path.len() - 2].chars().next().is_some_and(char::is_uppercase)
                    && !RUST_CORE_METHODS.contains(&path[path.len() - 1].as_str()) =>
            {
                let (name, on) = (&path[path.len() - 1], &path[path.len() - 2]);
                let guessed = self.guessed.get();
                match self.extension_method(f, name, Some(on)) {
                    Some((t, Confidence::Extracted)) => Some((t, Confidence::Extracted)),
                    _ => {
                        self.guessed.set(guessed);
                        found
                    }
                }
            }
            other => other,
        };
        let found = found.or_else(|| {
            // C++ `port::CondVar cv;`, `typename SkipList<K, C>::Node*`: a
            // type written with a qualifier the walk could not follow is
            // looked up by its own name, as one written bare
            let as_type = self.naming_type();
            if self.family[f] == Some(Family::C)
                && as_type
                && path.len() >= 2
                && !path.iter().any(|s| s == "()" || s.starts_with('['))
            {
                if let Some(t) =
                    self.resolve_path_inner(f, d, &path[path.len() - 1..], bases, false)
                {
                    return Some(t);
                }
            }
            // Ruby `@pki.issue(…)`: a field the walk cannot type is a
            // receiver it cannot name
            if self.family[f] == Some(Family::Ruby) && !bases && *self.calling.borrow() {
                if let [head, field, method] = path {
                    // (not a method of the class called on the way)
                    let is_field = head == "self"
                        && self
                            .class_of(f, d)
                            .is_none_or(|c| self.class_member(c, field, 4).is_none());
                    if is_field {
                        return self.unknown_receiver(f, method, None);
                    }
                }
            }
            // an element (`xs[0].run()`) or a mapping (`xs.map { … }`) the
            // walk could not type is a receiver it cannot name: what is
            // called on it is found by a distinctive name alone
            // (or an opened wrapper: `query.fetch_one().await?.into_comment()`)
            let marker = |s: &String| {
                s == crate::refs::ELEMENT || s == crate::refs::MANY || s == crate::refs::OPENED
            };
            if let Some(at) = path.iter().rposition(marker) {
                let mut unnamed = vec!["()".to_string()];
                unnamed.extend_from_slice(&path[at + 1..]);
                return self.resolve_path_inner(f, d, &unnamed, bases, false);
            }
            // Laravel `auth()->user()`: the model the project authenticates
            // with, the one class that extends `Authenticatable`
            if self.family[f] == Some(Family::Php)
                && path.len() >= 5
                && path[0] == "auth"
                && path[1] == "()"
                && path[2] == "user"
                && path[3] == "()"
                && self.resolve_name(f, d, "auth").is_none_or(|t| matches!(t, Target::Ext(..)))
            {
                if let Some(model) = self.authenticatable_model() {
                    return self.walk(Target::Def(model), &path[4..], Confidence::Inferred);
                }
            }
            // C# top-level statements (`var builder = …; builder.Services.
            // AddJwt()`): a variable that names nothing in sight, called with
            // the name of an extension the file can see. (A capital head is a
            // library's type, `HttpUtility.UrlEncode(s)`: a static call.)
            if self.family[f] == Some(Family::CSharp)
                && path.len() >= 2
                && path[0].chars().next().is_some_and(|c| c.is_lowercase())
                && !bases
                && *self.calling.borrow()
                && !path.iter().any(|s| s.starts_with('[') || s.contains('@'))
                && !self.is_local_name(f, d, &path[0])
                && self.resolve_name(f, d, &path[0]).is_none()
                && self.qualified(f, d, &path[..1]).is_none()
            {
                if let Some(found) = self.extension_method(f, path.last()?, None) {
                    return Some(found);
                }
            }
            if let Some(found) = self.library_extension_call(f, d, path, bases) {
                return Some(found);
            }
            // `let request = request.with_agent(a)`: the name before the
            // declaration is one the facts no longer hold (a parameter it
            // shadows); only the method's name says what is called
            (path.len() == 2
                && !bases
                && *self.calling.borrow()
                && self.own_initializer(f, d, path))
            .then(|| self.unknown_receiver(f, &path[1], None))
            .flatten()
        });
        // a guess by a method's name on a receiver the source says is a
        // library's (`jar := newJar()` with `func newJar() *cookiejar.Jar`,
        // `c.Flags().HasFlags()`): the method is the library's
        // (the call being resolved, copied out: `fit` asks for it again)
        let current = *self.cur.borrow();
        match found {
            // (an extension written for a library's type is what such a
            // receiver can be asked)
            Some((Target::Def(t), Confidence::Inferred))
                if path.len() >= 2
                    && self.def(t).rare().receiver.is_none()
                    // (nor a method a project trait gives a library's type:
                    // `impl UriExt for Uri`; one of an impl for any type,
                    // `impl<M: Matcher> Matcher for &M`, is no such method)
                    && (self.def(t).blanket
                        || self
                            .class_of(t.0, Some(t.1))
                            .is_some_and(|c| self.def(c).kind != DefKind::Interface))
                    && self.receiver_is_library(f, d, &path[..path.len() - 1]) =>
            {
                None
            }
            // C#: an extension guessed by its name on a receiver whose
            // declared type cannot be the one it is written for
            // (`value.TrimEnd()` on a `string` beside `TrimEnd(this
            // StringBuilder)`, `xs.Select(…)` on an `IEnumerable<string>`
            // beside `Select(this Result r, …)`)
            Some((Target::Def(t), Confidence::Inferred))
                if path.len() == 2
                    && self.family[f] == Some(Family::CSharp)
                    && self.def(t).rare().receiver.is_some()
                    && self.csharp_extension_cannot_take(f, d, &path[0], t) =>
            {
                None
            }
            // C#: nor one that cannot take the arguments the call writes
            // (`x.MatchJust(out var v)` beside `MatchJust<A, B>(this
            // Maybe<…> m, out A a, out B b)`: the type's own method is meant)
            Some((Target::Def(t), Confidence::Inferred))
                if path.len() >= 2
                    && self.family[f] == Some(Family::CSharp)
                    && self.def(t).rare().receiver.is_some()
                    && current.filter(|(cf, _)| *cf == f).is_some_and(|(cf, ri)| {
                        let r = &self.files[cf].refs[ri];
                        r.path == path && self.fit(f, d, t, r).is_none()
                    }) =>
            {
                None
            }
            other => other,
        }
    }

    /// Whether the C# extension `t` cannot be called on the local or
    /// parameter `name`, by the type its declaration writes: a library's
    /// type is never a type of the project, and a predefined sealed type
    /// (`string`, `int`) is itself, `object`, an interface or a type
    /// parameter. What the declaration does not say rules nothing out.
    fn csharp_extension_cannot_take(
        &self,
        f: usize,
        d: Option<usize>,
        name: &str,
        t: DefRef,
    ) -> bool {
        let bare = |w: &str| -> Option<String> {
            let w = w.trim().trim_end_matches('?');
            if w.is_empty() || w.contains('[') || w.contains('(') {
                return None;
            }
            let head = w.split('<').next().unwrap_or(w);
            Some(head.rsplit('.').next().unwrap_or(head).trim().to_string())
        };
        let defs = &self.files.decl(f).defs();
        // the declared type of `name`: a parameter's written text, or a
        // declared local's path
        let mut declared: Option<String> = None;
        let mut cur = d;
        while let Some(x) = cur {
            if let Some(p) = defs[x].plist.iter().find(|p| p.name == name) {
                declared = bare(&p.written);
                break;
            }
            if let Some(&li) = self.local_index(&(f, x, name)) {
                let l = self.local_at(f, self.local_in_force(f, x, name, li));
                if l.declared {
                    declared = l.path.last().cloned();
                }
                break;
            }
            cur = defs[x].parent;
        }
        let Some(declared) = declared.filter(|n| n != "var" && n != "dynamic") else {
            return false;
        };
        let project_type = |n: &str| {
            self.by_name.get(n).into_iter().flatten().any(|r| {
                self.family[r.0] == Some(Family::CSharp) && self.def(*r).kind.is_class_like()
            })
        };
        if project_type(&declared) || self.def(t).rare().type_params.contains(&declared) {
            return false;
        }
        // (a type parameter of the definition around says nothing either)
        let mut cur = d;
        while let Some(x) = cur {
            if defs[x].rare().type_params.contains(&declared) {
                return false;
            }
            cur = defs[x].parent;
        }
        let Some(written) = self.def(t).rare().receiver.as_deref().and_then(bare) else {
            return false;
        };
        if self.def(t).rare().type_params.contains(&written) {
            return false;
        }
        if project_type(&written) {
            return true;
        }
        let interface = written.len() > 1
            && written.starts_with('I')
            && written.chars().nth(1).is_some_and(char::is_uppercase);
        CSHARP_PREDEFINED.contains(&declared.as_str())
            && declared != "object"
            && !written.eq_ignore_ascii_case(&declared)
            && !matches!(written.as_str(), "object" | "Object" | "ValueType")
            && !interface
    }

    /// A call the walk could not follow, by the name of the one extension in
    /// sight written for a type the project does not define
    /// (`e.Name.LocalName.Squash()` beside `Squash(this string s)`,
    /// `user.email.isEmailValid()` beside `fun String.isEmailValid()`):
    /// `INFERRED`. The receiver is something the walk gives no project type
    /// (a library's member, a chain of them); one it does type has the
    /// extensions written for that type, asked where the walk ends.
    fn library_extension_call(
        &self,
        f: usize,
        d: Option<usize>,
        path: &[String],
        bases: bool,
    ) -> Option<(Target, Confidence)> {
        let (name, of) = path.split_last()?;
        if bases
            || !*self.calling.borrow()
            || of.is_empty()
            || name == "()"
            || name.starts_with('[')
            // (`self.name()` is a member of the type around, or nothing)
            || (of.len() == 1 && matches!(of[0].as_str(), "self" | "super"))
            // (`HttpUtility.UrlEncode(s)`: a static call on a library's type;
            // Rust `usize::from(b)`: on a primitive)
            || (of.len() == 1
                && (of[0].chars().next().is_some_and(|c| c.is_uppercase())
                    || (self.family[f] == Some(Family::Rust)
                        && RUST_PRIMITIVES.contains(&of[0].as_str())))
                && !self.is_local_name(f, d, &of[0]))
        {
            return None;
        }
        let guessed = self.guessed.get();
        let (Target::Def(c), _) = self.extension_method(f, name, None)? else {
            self.guessed.set(guessed);
            return None;
        };
        let written = self.def(c).rare().receiver.clone().or_else(|| self.extended_type(c));
        let outside = written.is_some_and(|w| {
            let plain = w.split('<').next().unwrap_or(&w).trim_end_matches('?').trim();
            let bare = plain.rsplit(['.', ':']).next().unwrap_or(plain);
            !bare.is_empty() && self.type_named(c.0, bare).is_none()
        });
        // a local whose type the source names was asked where the walk
        // stopped, with that type: another library's is not this one
        let named_local = of.len() == 1
            && (self.is_external_local(f, d, &of[0])
                || self.local_written_type(f, d, &of[0]).is_some());
        // a name that is also a member of a type of the project says nothing
        // of an unknown receiver (`self.0.connect()` beside `impl Connector
        // for ()`)
        let fam = self.family[f];
        let only_extensions = self.by_name.get(name.as_str()).into_iter().flatten().all(|r| {
            let x = self.def(*r);
            self.family[r.0] != fam
                || !x.kind.is_callable()
                || x.decl_only
                || x.rare().receiver.is_some()
                || self.extended_type(*r).is_some()
                // (the declaration in the trait such an impl is of:
                // `trait UriExt { fn host_bare(&self); }`)
                || (x.parent.is_some_and(|p| self.def((r.0, p)).kind == DefKind::Interface)
                    && self.by_name.get(name.as_str()).into_iter().flatten().any(|o| {
                        o.0 == r.0 && self.extended_type(*o).is_some()
                    }))
        });
        if !outside
            || named_local
            || !only_extensions
            || self.type_of_path(f, d, of, false).is_some()
        {
            self.guessed.set(guessed);
            return None;
        }
        // (by a name alone: never from the extension to itself, a wrapper
        // calling the library's method of its own name)
        self.guessed.set(true);
        Some((Target::Def(c), Confidence::Inferred))
    }

    /// `want_many`: the path is asked what it is a collection of (`elem_of`):
    /// the answer is the element type, and a path that names one thing is none.
    fn resolve_path_inner(
        &self,
        f: usize,
        d: Option<usize>,
        path: &[String],
        bases: bool,
        want_many: bool,
    ) -> Option<(Target, Confidence)> {
        let fam = self.family[f]?;
        let _asking = Asking(&self.asking, self.asking.replace(Some(f)));
        if fam == Family::Rust {
            if let Some(found) = self.rust_qualified_trait_member(f, d, path) {
                return Some(found);
            }
        }
        // `let p = setup(); p.0.go()`: a part of the tuple a local holds is
        // that part of its value
        if let Some(whole) = self.tuple_local_path(f, d, path) {
            return self.resolve_path_inner(f, d, &whole, bases, want_many);
        }
        // `a ?? b`, `c ? a : b`: the one of the two whose type both have
        if let Some(one) = self.alt_path(f, d, path) {
            return self.resolve_path_inner(f, d, &one, bases, want_many);
        }
        // `await x`, `x?` (`refs::OPENED`): taken out of the path, and kept as
        // where a wrapper is opened (`opened[i]`: before the `i`th name)
        let stripped: Vec<String>;
        let mut opened = Vec::new();
        let path = if path.iter().any(|s| s == crate::refs::OPENED) {
            let mut clean = Vec::with_capacity(path.len());
            for s in path {
                if s == crate::refs::OPENED {
                    if let Some(last) = opened.last_mut() {
                        *last = true;
                    }
                } else {
                    clean.push(s.clone());
                    opened.push(false);
                }
            }
            // `opened[i]`: right after name `i`, so before name `i + 1`
            stripped = clean;
            &stripped[..]
        } else {
            path
        };
        let opened_after = |i: usize| opened.get(i).copied().unwrap_or(false);
        let (head, rest) = path.split_first()?;
        // C++ `Object Cfg; Cfg.Get()`: the object read distinguishes this
        // from `Cfg::Get()`, whose qualifier ignores the variable.
        if fam == Family::C && rest.len() == 1 {
            if let Some(t) = self.cpp_file_object_type(f, d, head) {
                return self.walk(Target::Def(t), rest, Confidence::Extracted);
            }
        }
        // Kotlin `"x".tag()`: a literal's type is the library's; only an
        // extension written for it, else for `Any`, is the project's
        if let Some(ty) = head.strip_prefix(crate::refs::LITERAL).and_then(|t| t.strip_suffix(']'))
        {
            let [name] = rest else { return None };
            return self
                .extension_method(f, name, Some(ty))
                .filter(|(x, c)| {
                    *c == Confidence::Extracted
                        || matches!(x, Target::Def(e) if self.def(*e).rare().receiver.as_deref() == Some("Any"))
                })
                .map(|(x, _)| (x, Confidence::Extracted));
        }
        // Kotlin `(if (c) Left() else Right()).area()`: a member of the
        // branches' common supertype
        if let Some((branches, after)) = crate::refs::lub_parts(path) {
            let t = self.lub_of(f, d, &branches)?;
            return self.walk(Target::Def(t), after, Confidence::Inferred);
        }
        // Kotlin: a primary constructor's plain parameter, where it is in
        // sight, is a local: its type's member, or nothing of the project
        if let Some((fi, li)) = self.kotlin_constructor_param(f, d, head) {
            if rest.is_empty() {
                return None;
            }
            let l = self.local_at(fi, li);
            let (from, lpath, declared) = (l.from_def, l.path.clone(), l.declared);
            let t = self.type_of_path(fi, from, &lpath, declared)?;
            let conf = if declared { Confidence::Extracted } else { Confidence::Inferred };
            return self.walk(Target::Def(t), rest, conf);
        }
        if fam == Family::Rust
            && rest.is_empty()
            && !self.top[f]
                .get(head)
                .into_iter()
                .flatten()
                .any(|i| self.files.decl(f).defs()[*i].parent.is_none())
            && self.rust_private_glob_blocks(f, d, head)
        {
            return None;
        }
        // C#: an alias or namespace import of the innermost namespace body is
        // considered before a type of an enclosing namespace (§14.5.1–3).
        // Compilation-unit imports keep the ordinary lookup below.
        if fam == Family::CSharp && head != "\\" && !head.starts_with("::") {
            if let Some(imported) = self.csharp_inner_using(f, d, head) {
                let mut whole: Vec<String> = vec!["\\".to_string()];
                whole.extend(imported.module.split('.').map(str::to_string));
                if imported.alias.is_none() {
                    whole.push(head.clone());
                }
                whole.extend(rest.iter().cloned());
                if let Some(found) = self.resolve_path_inner(f, d, &whole, bases, want_many) {
                    return Some(found);
                }
            }
        }
        // Go `var s struct { r *Repo }`: the local's anonymous struct is a
        // definition with an inline body; its fields are members of that body.
        if fam == Family::Go && !rest.is_empty() {
            let mut scope = d;
            while let Some(x) = scope {
                if let Some(v) = self
                    .files
                    .decl(f)
                    .defs()
                    .iter()
                    .enumerate()
                    .find(|(_, v)| {
                        v.parent == Some(x) && v.name == *head && v.rare().inline_body.is_some()
                    })
                    .map(|(i, _)| (f, i))
                {
                    let target = Target::Def(v);
                    if let Some(Target::Def(p)) = self.member(&target, &rest[0], 3) {
                        if rest.len() == 1 {
                            return Some((Target::Def(p), Confidence::Extracted));
                        }
                        if self.def(p).kind.is_state() {
                            let held = self.held_type(p)?;
                            return self.walk(Target::Def(held), &rest[1..], Confidence::Extracted);
                        }
                    }
                    return self.walk(target, rest, Confidence::Extracted);
                }
                scope = self.files.decl(f).defs()[x].parent;
            }
        }
        // Rust's param-env includes bounds on generic types and associated
        // projections, not only those written directly on a type parameter.
        if fam == Family::Rust && path.len() >= 2 && !bases && !*self.types_only.borrow() {
            let defs = &self.files.decl(f).defs();
            let bounded = std::iter::successors(d, |x| defs[*x].parent)
                .any(|x| !defs[x].rare().where_bounds.is_empty());
            if bounded {
                if let Some(receiver) =
                    self.rust_receiver_written_type(f, d, &path[..path.len() - 1])
                {
                    if let Some(m) = self.rust_where_member(f, d, &receiver, path.last()?) {
                        return Some((Target::Def(m), Confidence::Extracted));
                    }
                }
            }
        }
        // Rust's last receiver step unsizes an array to a slice. The local's
        // element type, written or read from its array literal, selects only
        // the trait impl for that slice, not another element type's method.
        if fam == Family::Rust && path.len() >= 2 && !bases && !*self.types_only.borrow() {
            if let Some(m) = self.rust_array_member(f, d, path) {
                return Some((Target::Def(m), Confidence::Extracted));
            }
        }
        // C# `where T : IShape, ISized`: a value of T has the effective
        // members of every constraint, including constraints reached through
        // another type parameter.
        if (fam == Family::CSharp
            || (fam == Family::Jvm
                && matches!(self.files.decl(f).lang(), Some(Lang::Java | Lang::Kotlin))))
            && rest.len() == 1
            && !bases
        {
            if let Some(param) = self.local_path(f, d, head).filter(|p| p.len() == 1).cloned() {
                if let Some(m) = self.csharp_type_param_member(f, d, &param[0], &rest[0], 8) {
                    return Some((Target::Def(m), Confidence::Extracted));
                }
            }
        }
        // a type parameter of a definition around (`interface Box<T> { v: T }`
        // beside a `type T`) is no name of the project; where types and
        // values are names of two kinds, only where a type is written
        // (a member asked of it, or of a value typed by it, is a member of
        // the type that bounds it: `fn run<S: Sink>(s: S) { s.begin() }`)
        if fam != Family::Ecma || self.naming_type() {
            if let Some((x, bound)) = self.type_param_around(f, d, head).filter(|_| {
                !self.is_local_name(f, d, head) && !self.rust_block_item_in_scope(f, d, head)
            }) {
                // (a type's parameter bound by the type itself is the type it
                // is used on, which `Binds` and `self_params` know)
                let own = &self.files.decl(f).defs()[x];
                let bound = bound.filter(|_| !own.rare().self_params.iter().any(|p| p == head))?;
                let before = self.types_only.replace(true);
                let named = self.resolve_path_inner(
                    f,
                    defs_parent(&self.files, f, x),
                    &bound,
                    false,
                    false,
                );
                *self.types_only.borrow_mut() = before;
                let (t, _) = named?;
                return if rest.is_empty() {
                    Some((t, Confidence::Extracted))
                } else {
                    // Go `PT(&v).Set()`: converting to the type parameter
                    // gives a value of its constraint; the conversion's call
                    // marker is not a member of that constraint.
                    let rest = if fam == Family::Go && rest.first().is_some_and(|p| p == "()") {
                        &rest[1..]
                    } else {
                        rest
                    };
                    self.walk(t, rest, Confidence::Extracted)
                };
            }
        }
        // TS: where a type is written, a value of the name (`const Repo = 1`)
        // is no meaning of it; the type around is (types and values are two
        // meanings of a name: the name resolver's `meaning & SymbolFlagsType`)
        if fam == Family::Ecma && *self.types_only.borrow() && self.is_local_name(f, d, head) {
            if let Some(t) = self.resolve_name(f, d, head) {
                return if rest.is_empty() {
                    Some((t, Confidence::Extracted))
                } else {
                    self.walk(t, rest, Confidence::Extracted)
                };
            }
        }
        // a `let` in a block at the top of a file (`for (let x; …) { x }`
        // beside a file-level `var x`): a local of that block, which no
        // definition holds
        if let Some(l) = self.file_block_local(f, head) {
            if rest.is_empty() || l.path.is_empty() {
                return None;
            }
            let t = self.type_of_path(f, d, &l.path, l.declared)?;
            return self.walk(Target::Def(t), rest, Confidence::Extracted);
        }
        // a local declared with a type, called: the call is of what it holds,
        // which is no definition (`cb('hi')` with `cb: (x: string) => number`)
        if rest.is_empty()
            && !bases
            && *self.calling.borrow()
            && !*self.types_only.borrow()
            && self.declared_local(f, d, head)
            && !self.local_keeps_outer(f, d, head, true)
        {
            return None;
        }
        // C++ `log::Writer log(file);`: where a type is written, a name
        // before `::` is a namespace or a type, never the variable of that name
        if fam == Family::C
            && !rest.is_empty()
            && self.naming_type()
            && self.is_local_name(f, d, head)
        {
            let named = self
                .resolve_name(f, d, head)
                .and_then(|t| self.walk(t, rest, Confidence::Extracted));
            if named.is_some() {
                return named;
            }
        }
        // C++ `d.Base::f()`: the nested-name-specifier nominates the class
        // whose member is meant, not a member of the receiver's class. An
        // alias of a base class is a qualifier too ([basic.lookup.qual.general]).
        if fam == Family::C && rest.len() >= 3 && rest[0] == crate::refs::CPP_QUALIFIED_MEMBER {
            let (receiver, _) = self.local_type(f, d, head)?;
            let nested = self.member(&Target::Def(receiver), &rest[1], 3);
            let before = self.types_only.replace(true);
            let named = self.resolve_path(f, d, &rest[1..2], false);
            *self.types_only.borrow_mut() = before;
            let qualifier = match nested {
                Some(Target::Def(q)) => Some(q),
                _ => match named {
                    Some((Target::Def(q), _)) => Some(q),
                    _ => None,
                },
            }?;
            if self.def(qualifier).kind.is_class_like()
                || self.def(qualifier).kind == DefKind::TypeAlias
            {
                return self.walk(Target::Def(qualifier), &rest[2..], Confidence::Extracted);
            }
            return None;
        }
        // Rust: a module and a function of one name are in two namespaces
        // (`mod log` beside `fn log`): `log::write()` is the module's,
        // `log()` the function (r[names.namespaces.kinds])
        // (C: a struct tag and a function of one name are two name spaces,
        // C 6.2.3; C++ hides the class behind the function, [basic.scope.hiding])
        if matches!(fam, Family::Rust | Family::C) && !self.is_local_name(f, d, head) {
            let called = rest.first().is_none_or(|s| s == "()") && !self.naming_type();
            if let Some(r) = self.rust_namespace_pick(f, d, head, called) {
                return self.walk(Target::Def(r), rest, Confidence::Extracted);
            }
        }
        // C++ `Status::OK()` in a member of Status: the name before `::` is
        // the class, never the constructor of its name the member lookup
        // finds first ([class.qual]: a constructor is not found by a
        // nested-name-specifier)
        if fam == Family::C && rest.first().is_some_and(|s| s != "()") {
            if let Some(Target::Def(c)) = self.resolve_name_any(f, d, head) {
                // (a constructor is a callable of its class's name: the
                // grammar gives it no kind of its own)
                if self.def(c).kind.is_callable() {
                    let class = self.class_of(c.0, Some(c.1));
                    if let Some(class) = class.filter(|k| &self.def(*k).name == head) {
                        return self.walk(Target::Def(class), rest, Confidence::Extracted);
                    }
                }
            }
        }
        // PHP `\\App\\Models\\User`, `\\DateTimeImmutable`: fully qualified, from
        // the global namespace (spec 18-namespaces.md)
        if matches!(fam, Family::Php | Family::CSharp) && head == "\\" {
            for k in (1..=rest.len()).rev() {
                let key = rest[..k].join(".");
                let found = self
                    .fqn
                    .get(&key)
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|r| self.family[r.0] == Some(fam));
                if let Some(r) = self.best(found) {
                    return self.walk(Target::Def(r), &rest[k..], Confidence::Extracted);
                }
            }
            // (a function or class the project declares in the global
            // namespace: a file with no `namespace`, nothing around it)
            let (name, more) = rest.split_first()?;
            let global: Vec<DefRef> = self
                .by_name
                .get(name)
                .into_iter()
                .flatten()
                .copied()
                .filter(|r| {
                    // (`namespace { … }` is a block of the global namespace)
                    let global_block = |p: usize| {
                        let d = &self.files.decl(r.0).defs()[p];
                        d.kind == DefKind::Namespace && d.name.trim().is_empty()
                    };
                    self.family[r.0] == Some(fam)
                        && match self.def(*r).parent {
                            None => self.files.decl(r.0).package().is_none(),
                            Some(p) => global_block(p),
                        }
                })
                .collect();
            // (one the project does not declare is PHP's own or a library's,
            // `\\ReflectionProperty`, `\\rewind`: it names nothing, as the same
            // name written bare does)
            let r = self.best(global)?;
            return self.walk(Target::Def(r), more, Confidence::Extracted);
        }
        // C# `S::Repo`: the qualifier is an alias, never a type or namespace
        // of that name. The reader marks it so it cannot become `S.Repo`.
        if fam == Family::CSharp && head.starts_with("::") {
            let alias = head.trim_start_matches("::");
            let imported = self.csharp_inner_using(f, d, alias).or_else(|| {
                self.files
                    .decl(f)
                    .imports()
                    .iter()
                    .find(|i| i.scope.is_none() && i.alias.as_deref() == Some(alias))
            })?;
            let mut whole: Vec<String> = imported.module.split('.').map(str::to_string).collect();
            whole.extend(rest.iter().cloned());
            return self.resolve_path_inner(f, d, &whole, bases, want_many).or_else(|| {
                // A using alias's target is bound as a namespace-or-type name;
                // an already qualified target can also be read from the root.
                let mut rooted = vec!["\\".to_string()];
                rooted.extend(whole);
                self.resolve_path_inner(f, d, &rooted, bases, want_many)
            });
        }
        // C++ `::Helper()`: a name of the global namespace (no namespace
        // around), in the file or a file it includes ([namespace.qual])
        if fam == Family::C && head == "::" {
            let (name, more) = rest.split_first()?;
            let mut files: Vec<usize> = vec![f];
            files.extend(self.scopes[f].imported.iter().copied().filter(|&g| g != f));
            let found: Vec<DefRef> = files
                .iter()
                .flat_map(|&g| self.top[g].get(name).into_iter().flatten().map(move |&i| (g, i)))
                .filter(|r| self.def(*r).parent.is_none())
                .collect();
            let r = self.best(found)?;
            return self.walk(Target::Def(r), more, Confidence::Extracted);
        }
        // Scala `_root_.b.B`: the top-level package b, whatever a package
        // around names b (spec 9 'Package References')
        if head == "_root_" && self.files.decl(f).lang() == Some(Lang::Scala) {
            for k in (1..rest.len()).rev() {
                if let Some(pkg) = modules::ns_target(self, fam, f, &rest[..k].join(".")) {
                    return self.walk(pkg, &rest[k..], Confidence::Extracted);
                }
            }
            return None;
        }
        // TS `import('./m').Repo` written as a type: the module's Repo
        if fam == Family::Ecma {
            if let Some(spec) = head.strip_prefix(crate::refs::IMPORT_TYPE) {
                return match modules::js_spec(self, f, spec) {
                    ModRes::Target(t) => self.walk(t, rest, Confidence::Extracted),
                    _ => None,
                };
            }
        }
        // TS `import Internal = My.Internal;`, also named alone: `new C()`.
        if fam == Family::Ecma && !self.files.decl(f).ns_aliases().is_empty() {
            let named = self.files.decl(f).ns_aliases().iter().find(|(a, _)| a == head);
            if let Some((_, of)) = named.filter(|_| !self.is_local_name(f, d, head)) {
                let mut whole = of.clone();
                whole.extend(rest.iter().cloned());
                return self.resolve_path_inner(f, d, &whole, bases, want_many);
            }
        }
        // C++ `namespace u = util; u::twice()`: only a namespace can be the
        // alias's target, including through another alias or a nested path.
        if fam == Family::C && !rest.is_empty() && !self.files.decl(f).ns_aliases().is_empty() {
            if let Some(ns) = self.namespace_alias(f, d, head, 8) {
                return self.walk(Target::Def(ns), rest, Confidence::Extracted);
            }
        }
        // In a Rust module path, `self::super` is just `super`: the first
        // qualifier selects the current module, the second starts walking up.
        if fam == Family::Rust && head == "self" && rest.first().is_some_and(|s| s == "super") {
            return self.resolve_path_inner(f, d, rest, bases, want_many);
        }
        let mut conf = Confidence::Extracted;
        // Whether `t` is what a sealed wrapper holds, not opened yet: after a
        // name, field or call declared as one (`Optional<Foo>`, `-> Result<Foo,
        // E>`, `Promise<Foo>`); until `await`, `?`, an unwrapper (`unwrap()`,
        // `get()`, `.Result`) or `[]` (the parameter of `opt.map { … }`)
        let mut sealed = false;
        // Whether `t` stands for a collection of itself: after a name
        // declared as one (`xs: List<Foo>`), a call that returns one, a
        // method that keeps one (`filter`, `sorted`) or `[+]`; until an
        // element is taken (`first()`, `[]`).
        let mut many = false;
        // `t` is a map's values (iterating it gives entries or keys), or
        // elements each with an index (`withIndex()`)
        let mut keyed = false;
        let mut indexed = false;
        // the type of the map's keys, when it is known
        let mut keys: Option<DefRef> = None;
        // after `partition`: a pair of collections of the same elements
        let mut partitioned = false;
        // how many collections deep the elements are, beyond the one `many`
        // says (`xs.chunked(2)`: 1)
        let mut nest: u8 = 0;
        // what comes after position `i` is something of collections, or the
        // path ends there and a collection is what is asked for
        let collection_next = |i: usize| match rest.get(i) {
            Some(s) => is_collection_step(s),
            None => want_many,
        };
        // `val builder = builder(x).tag(y)`: inside its own initializer the
        // name is still the outer one
        let own_init = self.own_initializer(f, d, path);
        // a local or parameter declared as a collection
        // (Swift `o!.find()` of an `Optional<Repo>`: what a sealed wrapper
        // opened holds is no collection of its argument)
        let opened_wrapper = opened_after(0)
            && fam == Family::Swift
            && self.is_local_name(f, d, head)
            && self.local_sealed(f, d, head);
        let head_many = (!own_init && collection_next(0) && !opened_wrapper)
            .then(|| self.local_elem(f, d, head))
            .flatten();
        // JS: what a framework hands a function (express's own `req` / `res`),
        // a document of a Mongoose model
        if fam == Family::Ecma && !rest.is_empty() && !bases && head_many.is_none() {
            if let Some(m) = self.handed_member(f, d, head, &rest[0]) {
                return self.walk(Target::Def(m), &rest[1..], Confidence::Inferred);
            }
        }
        // `self` / `super` where the language has no such word (Go, C, C++,
        // Java's `self`, C#'s `super`): a name like any other when the scope
        // has one. (`this` reaches here as `self` too, so the word is the
        // receiver unless something is named that.)
        let lang = self.files.decl(f).lang();
        let has_word = match head.as_str() {
            "self" => matches!(
                lang,
                Some(Lang::Python | Lang::Rust | Lang::Swift | Lang::Ruby | Lang::Php)
            ),
            "super" => {
                !matches!(lang, Some(Lang::Go | Lang::C | Lang::Cpp | Lang::CSharp | Lang::Php))
            }
            _ => true,
        };
        let plain_word = !has_word
            && (self.is_local_name(f, d, head) || self.resolve_name(f, d, head).is_some());
        // JS `const { make } = Repo; make()`, `const m = repo.find; m()`:
        // the member the local was taken from
        if fam == Family::Ecma
            && rest.is_empty()
            && !bases
            && *self.calling.borrow()
            && !*self.types_only.borrow()
            && self.is_local_name(f, d, head)
        {
            if let Some(fun) = self.local_function(f, d, head) {
                return Some((Target::Def(fun), Confidence::Inferred));
            }
        }
        let mut t = match head.as_str() {
            // Java `new Object() { void hi() {} }.hi()`: the anonymous class
            // made there (JLS 15.9.3)
            _ if crate::refs::anonymous_at(head).is_some() => {
                let at = crate::refs::anonymous_at(head)?;
                let x = self
                    .files
                    .decl(f)
                    .defs()
                    .iter()
                    .position(|x| x.anonymous && x.start_byte == at)?;
                // (a member it does not have, `getClass()`, is a library's)
                // (and the class alone is no name the source writes)
                if rest.first().is_none_or(|m| self.class_member((f, x), m, 4).is_none()) {
                    return None;
                }
                Target::Def((f, x))
            }
            _ if head_many.is_some() => {
                let (elem, c) = head_many?;
                conf = c;
                many = true;
                keyed = self.local_keyed(f, d, head);
                keys = keyed.then(|| self.local_key(f, d, head)).flatten();
                Target::Def(elem)
            }
            "::" if fam == Family::Rust => {
                if !self.modsys.rust_2015(self, f) {
                    return None; // since 2018 this starts in the extern prelude
                }
                let root = modules::crate_root(self, f)?;
                return self.walk(root, rest, conf);
            }
            "self" if !plain_word => {
                if rest.is_empty() {
                    // PHP `new static()` / `new self()`, C# `: this(…)`, Java
                    // `this(…)`: the class around
                    // (and Swift `Self()`)
                    let constructs =
                        matches!(fam, Family::Php | Family::CSharp | Family::Jvm | Family::Swift)
                            && *self.ref_kind.borrow() == Some(RefKind::New);
                    return constructs
                        .then(|| self.class_of(f, d))
                        .flatten()
                        .map(|c| (Target::Def(c), conf));
                }
                // Ruby `self.class.from(x)`: a method of the class itself
                if fam == Family::Ruby && rest.len() > 1 && rest[0] == "class" {
                    let c = self.class_of(f, d)?;
                    let skip = if rest.get(1).is_some_and(|s| s == "()") { 2 } else { 1 };
                    return self.walk(Target::Def(c), &rest[skip..], conf);
                }
                // TS `function run(this: Repo)`: `this` is what the
                // parameter declares
                if fam == Family::Ecma {
                    if let Some(t) = self.ecma_this_param(f, d) {
                        return self.walk(Target::Def(t), rest, conf);
                    }
                }
                match self.class_of(f, d) {
                    Some(c) => Target::Def(c),
                    // JS `this` inside a function assigned to an object; a
                    // method beside this one in an `impl` for a type the
                    // project does not define (`impl AuthorityExt for Authority`)
                    None => {
                        let found = self
                            .object_member(f, d, &rest[0])
                            .or_else(|| self.owner_sibling(f, d, &rest[0]))
                            .or_else(|| self.constructor_member(f, d, &rest[0]))
                            .map(|m| (m, conf))
                            .or_else(|| self.this_of_member(f, &rest[0]));
                        let (m, conf) = found?;
                        return self.walk(Target::Def(m), &rest[1..], conf);
                    }
                }
            }
            // Rust `super::x`: the parent module
            "super" if fam == Family::Rust => {
                // inside an inline `mod inner { … }` the parent is the module
                // the block is written in: the one around it, else the file's
                let defs = &self.files.decl(f).defs();
                let inline = |from: Option<usize>| {
                    let mut cur = from;
                    while let Some(x) = cur {
                        if defs[x].kind == DefKind::Namespace {
                            return Some(x);
                        }
                        cur = defs[x].parent;
                    }
                    None
                };
                let mut t = match inline(d) {
                    Some(x) => match inline(defs[x].parent) {
                        Some(outer) => Target::Def((f, outer)),
                        None => Target::Module(vec![f]),
                    },
                    None => modules::rust_parent(self, f)?,
                };
                let mut rest = rest;
                // `super` may be repeated; each one selects the parent of
                // the module the preceding qualifier selected.
                while rest.first().is_some_and(|s| s == "super") {
                    rest = &rest[1..];
                    t = match &t {
                        Target::Def((g, x)) if *g == f && defs[*x].kind == DefKind::Namespace => {
                            match inline(defs[*x].parent) {
                                Some(outer) => Target::Def((f, outer)),
                                None => Target::Module(vec![f]),
                            }
                        }
                        Target::Module(files) if files.len() == 1 => {
                            modules::rust_parent(self, files[0])?
                        }
                        _ => return None,
                    };
                }
                return self.walk(t, rest, conf);
            }
            "super" if !plain_word => {
                let c = self.class_of(f, d)?;
                // Python `super().m`: the call adds nothing
                let rest = if rest.first().is_some_and(|s| s == "()") { &rest[1..] } else { rest };
                // C# `: base(…)`, Java `super(…)`: the class the constructor's
                // class extends
                if rest.is_empty()
                    && matches!(fam, Family::CSharp | Family::Jvm)
                    && *self.ref_kind.borrow() == Some(RefKind::New)
                {
                    let base = self
                        .bases(c)
                        .into_iter()
                        .find(|b| matches!(self.def(*b).kind, DefKind::Class | DefKind::Struct))?;
                    return Some((Target::Def(base), conf));
                }
                // JS / TS `super(…)` in a constructor: the constructor of the
                // class it extends (or of the nearest base that declares one)
                if rest.is_empty() && fam == Family::Ecma {
                    let base = self
                        .bases(c)
                        .into_iter()
                        .find(|b| matches!(self.def(*b).kind, DefKind::Class))?;
                    let ctor = self.class_member(base, "constructor", 4)?;
                    return Some((Target::Def(ctor), conf));
                }
                // Ruby `super` / `super(x)`: the method of the same name
                // further up
                if rest.is_empty() && fam == Family::Ruby {
                    let defs = &self.files.decl(f).defs();
                    let mut cur = d;
                    while let Some(x) = cur {
                        if defs[x].kind.is_callable() && !defs[x].block {
                            let m = self
                                .bases(c)
                                .into_iter()
                                .find_map(|b| self.class_member(b, &defs[x].name, 4))?;
                            return Some((Target::Def(m), conf));
                        }
                        cur = defs[x].parent;
                    }
                    return None;
                }
                let name = rest.first()?;
                let m = self.bases(c).into_iter().find_map(|b| self.class_member(b, name, 4))?;
                if let Some(found) = self.walk(Target::Def(m), &rest[1..], conf) {
                    return Some(found);
                }
                // (`super.repo.find()`: what a field of a base holds)
                if rest.len() < 2 || self.def(m).kind.is_callable() {
                    return None;
                }
                let (t, fc) =
                    self.bases(c).into_iter().find_map(|b| self.field_type(b, name, 4))?;
                let conf = if fc == Confidence::Inferred { fc } else { conf };
                return self.walk(Target::Def(t), &rest[1..], conf);
            }
            "crate" if fam == Family::Rust => modules::crate_root(self, f)?,
            "()" => {
                // a receiver the walk could not name: a method by name alone
                if rest.len() != 1 || bases {
                    return None;
                }
                return self.unknown_receiver(f, &rest[0], None);
            }
            // PHP `$x`: a variable. Its declared or assigned type, else only
            // a distinctive method name
            v if v.starts_with('$') && fam == Family::Php => match self.local_type(f, d, &v[1..]) {
                Some((t, c)) => {
                    conf = c;
                    Target::Def(t)
                }
                None => {
                    let known = self.is_local_name(f, d, &v[1..]);
                    let external = known && self.is_external_local(f, d, &v[1..]);
                    if !external
                        && !bases
                        && (rest.len() == 1 || (rest.len() == 2 && rest[0] == "()"))
                    {
                        return self
                            .fallback_method(f, rest.last()?)
                            .map(|r| (Target::Def(r), Confidence::Inferred));
                    }
                    return None;
                }
            },
            // a parameter or local of no known type, or of a type the project
            // does not define: only an extension written for it can be meant
            // (where the use is in the local's block, and after its declaration)
            _ if !own_init
                && (self.is_untyped_local(f, d, head) || self.is_external_local(f, d, head))
                && self.is_local_name(f, d, head)
                && !self.local_keeps_outer(
                    f,
                    d,
                    head,
                    rest.is_empty() && *self.calling.borrow(),
                )
                && (*self.types_only.borrow() || self.local_type(f, d, head).is_none()) =>
            {
                if fam == Family::Rust && rest.first().is_some_and(|s| s == "()") {
                    if let Some(result) = self.local_call_result(f, d, head) {
                        return self.walk(Target::Def(result), &rest[1..], Confidence::Inferred);
                    }
                }
                if rest.len() == 1 && !bases && *self.calling.borrow() {
                    // (`var message = new HttpRequestMessage()`: the type it
                    // constructs is the one an extension is written for)
                    let on = self
                        .local_written_type(f, d, head)
                        // C# keeps a predefined type out of the value path:
                        // `string s` and `int n` still name their receivers.
                        .or_else(|| {
                            (fam == Family::CSharp)
                                .then(|| self.local_written_head(f, d, head).map(str::to_string))
                                .flatten()
                        })
                        .or_else(|| self.local_built_type(f, d, head));
                    // a type the project does not define has no method of
                    // the project's; a local of no known type is an unknown
                    // receiver: a distinctive method name may say what it is
                    // Where every type of the module is in scope with no
                    // import to say which (Ruby, Swift), only a name no
                    // other type answers to
                    let open_world = matches!(fam, Family::Ruby | Family::Swift);
                    if self.is_external_local(f, d, head)
                        || (open_world && !self.sole_holder(fam, &rest[0]))
                    {
                        return self.extension_method(f, &rest[0], on.as_deref());
                    }
                    // (or the one extension of that name in sight: `{ error
                    // in error.asAFError() }`)
                    return self
                        .unknown_receiver(f, &rest[0], on.as_deref())
                        .or_else(|| self.extension_method(f, &rest[0], on.as_deref()));
                }
                return self.extension_property_hop(f, rest, bases, conf);
            }
            // a local assigned something the walk cannot type (`let pool =
            // self.pool.lock().unwrap()`) still hides every outer name of its
            // own: only a distinctive method name says what is called on it
            _ if !own_init
                && self.is_local_name(f, d, head)
                && !*self.types_only.borrow()
                && !self.local_keeps_outer(
                    f,
                    d,
                    head,
                    rest.is_empty() && *self.calling.borrow(),
                )
                && self.local_type(f, d, head).is_none() =>
            {
                // `const [text, copy] = useCopy(); copy(id)`: the function the
                // part is
                if rest.is_empty() && !bases && *self.calling.borrow() {
                    if let Some(fun) = self.local_function(f, d, head) {
                        return Some((Target::Def(fun), Confidence::Inferred));
                    }
                }
                if !bases && (rest.len() == 1 || (rest.len() == 2 && rest[0] == "()")) {
                    let on = self
                        .local_written_type(f, d, head)
                        .or_else(|| {
                            (fam == Family::CSharp)
                                .then(|| self.local_written_head(f, d, head).map(str::to_string))
                                .flatten()
                        })
                        .or_else(|| self.local_built_type(f, d, head))
                        .filter(|_| rest.len() == 1);
                    return self.unknown_receiver(f, rest.last()?, on.as_deref());
                }
                return self.extension_property_hop(f, rest, bases, conf);
            }
            _ => match (!(own_init
                || (rest.is_empty()
                    && !(fam == Family::CSharp
                        && *self.calling.borrow()
                        && self.csharp_delegate_local(f, d, head).is_some()))
                // the name by itself, where an assignment only hinted at what
                // it holds (`service = make()`), is the variable, not its
                // type; and a bare call beside a local that cannot be what is
                // called (`let agent = agent();`, `baseUrl(…)` beside `String
                // baseUrl`) is a call of the outer name
                && (self.local_is_hint(f, d, head)
                    || (*self.calling.borrow() && self.local_keeps_outer(f, d, head, true)))))
            .then(|| self.local_type(f, d, head))
            .flatten()
            .or_else(|| {
                (fam == Family::CSharp && *self.calling.borrow())
                    .then(|| self.csharp_delegate_local(f, d, head))
                    .flatten()
                    .map(|t| (t, Confidence::Extracted))
            })
            .map(|(t, c)| {
                conf = c;
                Target::Def(t)
            })
            .or_else(|| {
                // inside `x.apply { … }`: the receiver's member, before the
                // names of the class around
                if own_init || *self.types_only.borrow() {
                    return None;
                }
                let (m, c) = self.receiver_member(f, d, head)?;
                conf = conf.max(c);
                // the class around has a callable of the name too: the
                // receiver's is the one meant unless it cannot take the
                // arguments (`buildString { emit(this, flags) }` hands the
                // receiver to the outer `emit`). Types would say; the count
                // of arguments is what the facts have, so this is a guess
                if self.def(m).kind.is_callable() {
                    if let Some(Target::Def(o)) = self.resolve_name(f, d, head) {
                        if o != m && self.def(o).kind.is_callable() {
                            let args = (*self.args.borrow()).filter(|_| rest.is_empty());
                            let owner = self.def(m).parent.map(|p| (m.0, p));
                            let too_few = args.is_some_and(|a| {
                                owner.is_some_and(|c| {
                                    self.members(c, head)
                                        .iter()
                                        .all(|x| self.def(*x).params.is_some_and(|n| n < a))
                                })
                            });
                            // the arguments' types, where the site shows them
                            let cur = (*self.cur.borrow()).filter(|_| rest.is_empty());
                            if let Some((cf, ci)) = cur {
                                let r = &self.files[cf].refs[ci];
                                let best = |x: DefRef| {
                                    self.overloads(x)
                                        .into_iter()
                                        .filter_map(|c| self.fit(f, d, c, r))
                                        .max()
                                };
                                match (best(m), best(o)) {
                                    (None, Some(_)) => return None,
                                    (Some(_), None) => return Some(Target::Def(m)),
                                    (Some(a), Some(b)) if a > b => return Some(Target::Def(m)),
                                    (Some(a), Some(b)) if b > a => return None,
                                    _ => {}
                                }
                            }
                            // `buildString { emit(this) }`: the receiver is
                            // handed to the outer `emit`, not to its own
                            if too_few || (*self.self_arg.borrow() && rest.is_empty()) {
                                return None;
                            }
                            conf = Confidence::Inferred;
                        }
                    }
                }
                Some(Target::Def(m))
            })
            .or_else(|| {
                // Kotlin: an extension's receiver is `this` inside it, before
                // the class around; and the class around takes an extension
                // written for it before a top-level function
                if own_init || *self.types_only.borrow() {
                    return None;
                }
                let (m, c) = self.kotlin_implicit_receiver(f, d, head)?;
                conf = conf.max(c);
                Some(Target::Def(m))
            })
            .or_else(|| {
                let found = self.resolve_name(f, d, head)?;
                // a function of the name with a member asked of it, not
                // called: the field of that name is what is meant (Kotlin
                // `constructor(builder: Builder, tags: TagMap =
                // builder.buildTagMap())` beside `fun builder(…)`)
                if let Target::Def(x) = &found {
                    let asked = rest.first().is_some_and(|s| s != "()" && !s.starts_with('['));
                    if asked && self.def(*x).kind.is_callable() && fam.implicit_this() {
                        let held = self.class_of(f, d).and_then(|c| self.field_type(c, head, 3));
                        if let Some((t, cf)) = held {
                            conf = cf;
                            return Some(Target::Def(t));
                        }
                    }
                }
                Some(found)
            })
            .or_else(|| {
                // a field seen without `this` (Java, C#, C++, Swift, Ruby)
                let c = if fam.implicit_this() { self.class_of(f, d)? } else { return None };
                let (t, cf) = self.field_type(c, head, 3)?;
                conf = cf;
                Some(Target::Def(t))
            }) {
                Some(t) => t,
                None => {
                    if let Some(found) = self.qualified(f, d, path) {
                        return Some(found);
                    }
                    // `res.get()` where the file assigns functions to `res`
                    if rest.len() == 1 {
                        let defs = &self.files.decl(f).defs();
                        let cands: Vec<DefRef> = defs
                            .iter()
                            .enumerate()
                            .filter(|(_, x)| {
                                x.name == rest[0]
                                    && x.rare().object.as_deref() == Some(head.as_str())
                            })
                            .map(|(i, _)| (f, i))
                            .collect();
                        if let Some(m) = self.best(cands) {
                            return Some((Target::Def(m), Confidence::Extracted));
                        }
                    }
                    if rest.is_empty() {
                        if bases {
                            return None;
                        }
                        return self
                            .fallback_name(f, d, head)
                            .map(|r| (Target::Def(r), Confidence::Inferred));
                    }
                    let upper = head.chars().next().is_some_and(|c| c.is_uppercase());
                    if upper {
                        conf = Confidence::Inferred;
                        let found = self.type_named(f, head)?;
                        // In Rust an out-of-scope project type does not become
                        // visible merely because it shadows a prelude name.
                        if fam == Family::Rust {
                            return None;
                        }
                        Target::Def(found)
                    } else if fam == Family::Rust && RUST_PRIMITIVES.contains(&head.as_str()) {
                        // `usize::from(b)`, `str::len(s)`: a primitive's
                        // associated function, the language's (a trait of the
                        // project implemented for it is asked by its path)
                        return None;
                    } else if !bases && (rest.len() == 1 || (rest.len() == 2 && rest[0] == "()")) {
                        return self.unknown_receiver(f, rest.last()?, None);
                    } else {
                        return None;
                    }
                }
            },
        };
        // C++: a template's bare name where several specializations declare
        // it (`AsyncWrapper{…}`, a local `AsyncWrapper w{…}`): which one the
        // arguments make is not read, so `t` is one of them, not picked
        let mut unpicked = false;
        if let Target::Def(c) = t {
            if fam == Family::C && !self.specializations(c).is_empty() {
                let bare = specialized(&self.def(c).name);
                let written = if bare.is_some_and(|b| b == head.as_str()) {
                    true
                } else {
                    // (`Wrapper w{…}`: the local's declared type is the bare name)
                    self.local_path(f, d, head)
                        .and_then(|p| p.last())
                        .is_some_and(|last| bare.is_some_and(|b| b == last))
                };
                if written {
                    unpicked = true;
                    conf = conf.max(Confidence::Inferred);
                }
            }
        }
        // a property named bare (implicit `this`), or a module variable, with
        // more after it: on through its type
        if let Target::Def(p) = t {
            if !many && self.def(p).kind.is_state() && collection_next(0) {
                if let Some(elem) = self.elem_type_of(p) {
                    keyed = self.def(p).keyed;
                    keys = self.def_key(p);
                    t = Target::Def(elem);
                    many = true;
                }
            }
        }
        let head_def = match t {
            Target::Def(p) if self.def(p).kind.is_state() => Some(p),
            _ => None,
        };
        if let Target::Def(p) = t {
            if !many && self.def(p).kind.is_state() && !rest.is_empty() {
                let typed = self
                    .class_of(p.0, self.def(p).parent)
                    .and_then(|owner| self.field_type(owner, &self.def(p).name.clone(), 3))
                    // the type its declaration writes (Go `var rooms
                    // *Manager`, Kotlin `val kind: Kind = builder.kind`)
                    .or_else(|| self.declared_state_type(p))
                    .or_else(|| self.state_type(p));
                match typed {
                    Some((ft, cf)) => {
                        conf = conf.max(cf);
                        t = Target::Def(ft);
                    }
                    // a constant bound to an import (`const users =
                    // require('./users')`): on through the module
                    None => {
                        let top =
                            p.0 == f && self.def(p).parent.is_none() && self.def(p).name == *head;
                        let bound = self.scopes[f].bindings.get(head.as_str()).filter(|_| top);
                        // a module variable holding what the walk cannot type
                        // (`var app = express()`) is a receiver it cannot
                        // name, as a local would be: a distinctive method
                        // name may say what is called. Never one holding a
                        // library's value (`http.createServer()`)
                        if bound.is_none()
                            && self.def(p).parent.is_none()
                            && rest.len() == 1
                            && !bases
                            && *self.calling.borrow()
                            && !*self.types_only.borrow()
                            && self.holds_project_value(p)
                        {
                            return self.unknown_receiver(f, &rest[0], None);
                        }
                        // a field of a type the project does not define
                        // (`WireMockServer _server`): an extension written
                        // for that type
                        if bound.is_none()
                            && rest.len() == 1
                            && !bases
                            && *self.calling.borrow()
                            && !*self.types_only.borrow()
                        {
                            if let Some(found) = self.extension_on_member(f, p, &rest[0]) {
                                return Some(found);
                            }
                        }
                        // `const api = { load() { … } }; api.load()`: a
                        // function written in the object the constant holds
                        if bound.is_none() && fam == Family::Ecma {
                            let name = &self.def(p).name;
                            let own: Vec<DefRef> = self
                                .files
                                .decl(p.0)
                                .defs()
                                .iter()
                                .enumerate()
                                .filter(|(_, x)| {
                                    x.name == rest[0]
                                        && x.rare().object.as_deref() == Some(name.as_str())
                                })
                                .map(|(i, _)| (p.0, i))
                                .collect();
                            if let Some(m) = self.best(own) {
                                return self.walk(Target::Def(m), &rest[1..], conf);
                            }
                        }
                        let (b, imp) = bound?;
                        let m = self.eval(b, 3)?;
                        self.note_use(f, *imp, &m);
                        t = m;
                    }
                }
            }
        }
        // `Response<Contact> r`: what the type's parameters stand for
        let mut binds: Option<Binds> = None;
        if let (Target::Def(c), false) = (&t, own_init || many || rest.is_empty()) {
            let c = *c;
            binds = match head_def {
                Some(p) => {
                    let def = self.def(p);
                    self.binds_for(
                        c,
                        &def.rare().targs,
                        &def.rare().targ_elems,
                        p.0,
                        def.parent,
                        None,
                    )
                }
                None => self
                    .local_targs(f, d, head)
                    .and_then(|(args, elems, x)| self.binds_for(c, args, elems, f, Some(x), None))
                    // `Holder` with `Holder<T = Config>`: no written arguments,
                    // but the declaration's defaults still bind its fields.
                    .or_else(|| self.binds_for(c, &[], &[], f, d, None))
                    // `val r = call.execute()`: the bindings its value gives
                    .or_else(|| self.local_value_binds(f, d, head, c)),
            };
        }
        // a local, parameter or field (named bare) declared as, or assigned,
        // a sealed wrapper
        if !many && !own_init && !rest.is_empty() {
            sealed = match head_def {
                Some(p) => self.def(p).sealed,
                None => self.is_local_name(f, d, head) && self.local_sealed(f, d, head),
            };
        }
        if opened_after(0) {
            sealed = false;
        }
        // the type the member being walked through was looked up on
        let mut on: Option<DefRef> = None;
        let mut skip = 0;
        // an element was just taken and may still be in an optional
        let mut one = false;
        // a wrapper was just opened, and what it gave may be another
        // (`lock().unwrap()`): only unwrappers are skipped, it is no optional
        let mut unwrapping = false;
        let csharp = fam == Family::CSharp;
        // Kotlin `if (x is A && x is B) x.b()`: a local narrowed to several
        // types hands the walk the others (`[&B]`), as a Swift `A & B` does
        let widened: Vec<String>;
        let rest: &[String] = match (fam, head_def, rest.is_empty()) {
            (Family::Jvm | Family::Swift, None, false) => {
                match self.local_path_in_force(f, d, head) {
                    Some(lp) if lp.iter().any(|s| crate::refs::intersected_type(s).is_some()) => {
                        widened = lp
                            .iter()
                            .filter(|s| crate::refs::intersected_type(s).is_some())
                            .cloned()
                            .chain(rest.iter().cloned())
                            .collect();
                        &widened
                    }
                    // (`if (h.item is Repo) h.item.find()`: a stable property a
                    // smart cast narrows, read after its name)
                    _ => match rest
                        .first()
                        .and_then(|m| self.local_path_in_force(f, d, &format!("{head}.{m}")))
                    {
                        Some(lp)
                            if lp.last().is_some_and(|l| l == crate::refs::NARROWED)
                                && rest.len() >= 2 =>
                        {
                            let ty: Vec<String> =
                                lp.iter().take_while(|p| !p.starts_with('[')).cloned().collect();
                            widened = std::iter::once(rest[0].clone())
                                .chain(std::iter::once(format!("[is:{}]", ty.join("."))))
                                .chain(rest[1..].iter().cloned())
                                .collect();
                            &widened
                        }
                        _ => rest,
                    },
                }
            }
            _ => rest,
        };
        for (i, seg) in rest.iter().enumerate() {
            // Kotlin: a property a smart cast narrows (`[is:Repo]` after its
            // name) is a value of that type, whatever it is declared as
            if seg.starts_with("[is:") {
                continue;
            }
            if let Some(ty) = rest
                .get(i + 1)
                .and_then(|s| s.strip_prefix("[is:"))
                .and_then(|s| s.strip_suffix(']'))
                .filter(|_| {
                    // (only a stable property: a `val` with no getter of its
                    // own, of the type the walk is on)
                    let Target::Def(c) = t else { return false };
                    let Some(p) = self.class_member(c, seg, 4) else { return false };
                    let def = self.def(p);
                    def.kind.is_state() && !def.mutable && !def.computed
                })
            {
                let ty: Vec<String> = ty.split('.').map(str::to_string).collect();
                if let Some(x) =
                    self.type_of_path(f, d, &ty, true).filter(|x| self.def(*x).kind.is_class_like())
                {
                    t = Target::Def(x);
                    binds = None;
                    continue;
                }
            }
            // Python `Stack[int]`, `Base[T]`: a class subscripted by its name
            // is the class (a generic alias, `__class_getitem__`)
            if i == 0
                && fam == Family::Python
                && seg == crate::refs::ELEMENT
                && !(self.asking_elem.get() && rest.len() == 1)
                && head != "self"
                && head_def.is_none()
                && matches!(t, Target::Def(c) if self.def(c).kind.is_class_like())
                && !self.is_local_name(f, d, head)
            {
                continue;
            }
            // Kotlin `Color.entries`, `Color.values()`: the enum's entries,
            // a collection of it
            if !many && matches!(seg.as_str(), "entries" | "values") {
                if let Target::Def(c) = t {
                    // (an `enum class` reads as a class with entries)
                    let entries = self.def(c).kind == DefKind::Enum
                        || self.children[c.0].get(&c.1).is_some_and(|m| {
                            m.values()
                                .flatten()
                                .any(|&x| self.def((c.0, x)).kind == DefKind::EnumMember)
                        });
                    if entries
                        && self.files.decl(c.0).lang() == Some(Lang::Kotlin)
                        && self.class_member(c, seg, 4).is_none()
                    {
                        many = true;
                        skip = usize::from(rest.get(i + 1).is_some_and(|s| s == "()"));
                        continue;
                    }
                }
            }
            // An enumerator used as a value has its enum's type. Extensions
            // are therefore looked up on Color, not on the Color.Red member.
            if csharp {
                if let Target::Def(member) = t {
                    if self.def(member).kind == DefKind::EnumMember {
                        t = Target::Def((member.0, self.def(member).parent?));
                    }
                }
            }
            // `S?` is `Nullable<S>`: its Value property yields the S already
            // recorded by the declaration's type reader.
            if csharp
                && seg == "Value"
                && matches!(t, Target::Def(c) if self.def(c).kind.is_class_like() && self.class_member(c, "Value", 4).is_none())
            {
                continue;
            }
            // C# `await c` of a project type: what its awaiter gives
            if csharp && opened_after(i) {
                if let Target::Def(c) = t {
                    if let Some(x) = self.csharp_awaited(f, c) {
                        t = Target::Def(x);
                    }
                }
            }
            if skip > 0 {
                skip -= 1;
                if skip == 0 && opened_after(i + 1) {
                    sealed = false;
                }
                continue;
            }
            // Java `Outer.this` (JLS 15.8.4): the object of the class named,
            // and only of a class named: `r.self()` on a `Repo r` is a method
            // called `self`, which is no word of Java's
            if seg == "self"
                && i == 0
                && matches!(
                    self.files.decl(f).lang(),
                    Some(crate::lang::Lang::Java | crate::lang::Lang::Kotlin)
                )
                && matches!(t, Target::Def(c)
                    if self.def(c).kind.is_class_like() && self.def(c).name == *head)
            {
                continue;
            }
            // Java `Outer.super.m()`: the superclass of the class named;
            // `I.super.m()` of an interface, that interface's (JLS 15.12.1)
            if seg == "super"
                && i == 0
                && matches!(
                    self.files.decl(f).lang(),
                    Some(crate::lang::Lang::Java | crate::lang::Lang::Kotlin)
                )
            {
                if let Target::Def(c) = t {
                    if self.def(c).kind.is_class_like() && self.def(c).name == *head {
                        if self.def(c).kind != DefKind::Interface {
                            let base = self
                                .bases(c)
                                .into_iter()
                                .find(|b| self.def(*b).kind != DefKind::Interface)?;
                            t = Target::Def(base);
                            binds = None;
                        }
                        continue;
                    }
                }
            }
            // Java `((Alpha & Beta) o).beta()`: the first type of the
            // intersection that has the member asked next (JLS 4.9)
            if let Some(alt) = crate::refs::intersected_type(seg) {
                let Target::Def(c) = t else { return None };
                let next = rest[i + 1..].iter().find(|s| {
                    *s != crate::refs::UNKNOWN && crate::refs::intersected_type(s).is_none()
                });
                let has = next.is_none_or(|m| self.class_member(c, m, 4).is_some());
                if !has {
                    let alt: Vec<String> = alt.split('.').map(str::to_string).collect();
                    if let Some(x) = self
                        .type_of_path(f, d, &alt, true)
                        .filter(|x| self.def(*x).kind.is_class_like())
                    {
                        t = Target::Def(x);
                        binds = None;
                    }
                }
                continue;
            }
            // C# `TryGet(k, out var r)`: `r` has the out parameter's type
            if let Some(arg) = crate::refs::out_param_index(seg) {
                let Target::Def(c) = t else { return None };
                let def = self.def(c);
                if !def.kind.is_callable() {
                    return None;
                }
                let skip = usize::from(def.rare().receiver.is_some());
                let p = def.plist.get(arg + skip).filter(|p| !p.ty.is_empty())?;
                let ty = self
                    .type_of_path(c.0, Some(c.1), &p.ty, true)
                    .filter(|x| self.def(*x).kind.is_class_like())?;
                t = Target::Def(ty);
                binds = None;
                continue;
            }
            // C# `((Parsed<Opts>)r).Value`: the cast's type arguments bind the
            // type's parameters
            if let Some(args) = crate::refs::cast_targs_of(seg) {
                if let Target::Def(c) = t {
                    if self.def(c).kind.is_class_like() {
                        binds = self.binds_for(c, &args, &[], f, d, None);
                    }
                }
                continue;
            }
            // C# `Apply(r => r.Find())`: `r` is the parameter of the delegate
            // the callee's parameter is declared as
            if let Some((arg, j)) = crate::refs::lambda_param_index(seg) {
                let Target::Def(c) = t else { return None };
                let callee: Vec<String> =
                    std::iter::once(head.clone()).chain(rest[..i].iter().cloned()).collect();
                t = Target::Def(
                    self.csharp_lambda_param(c, arg, j)
                        .or_else(|| self.kotlin_lambda_type_arg(f, d, c, arg, j, &callee))?,
                );
                binds = None;
                continue;
            }
            // TS `const h: Handler = { handle(r) { … } }`: `r` is the
            // parameter of the type's member `handle`
            if let Some((name, j)) = crate::refs::method_param_index(seg) {
                let Target::Def(c) = t else { return None };
                let m = self.class_member(c, name, 4).filter(|m| self.def(*m).kind.is_callable());
                let p = m.and_then(|m| {
                    let p = self.def(m).plist.get(j).filter(|p| !p.ty.is_empty())?;
                    self.type_of_path(m.0, Some(m.1), &p.ty, true)
                });
                t = Target::Def(p.filter(|x| self.is_type_like(*x))?);
                binds = None;
                continue;
            }
            // Java `Handler h = r -> r.find()`: `r` is the parameter of the
            // one abstract method of the functional interface
            if let Some(j) = crate::refs::functional_param_index(seg) {
                let Target::Def(c) = t else { return None };
                t = Target::Def(self.java_functional_param(c, j)?);
                binds = None;
                continue;
            }
            // `let (a, b) = f()`: `a` is `f`'s result's first part
            if let Some(part) = crate::refs::tuple_index(seg) {
                // either half of `partition`: a collection of the same
                if many && std::mem::take(&mut partitioned) && part < 2 {
                    continue;
                }
                let Target::Def(c) = t else { return None };
                let def = self.def(c);
                // Python `case Holder(a, b):`: the attribute `__match_args__`
                // lists at that place
                if def.kind.is_class_like() && !def.rare().match_args.is_empty() {
                    let name = def.rare().match_args.get(part)?.clone();
                    t = Target::Def(self.field_type(c, &name, 3)?.0);
                    binds = None;
                    continue;
                }
                // Kotlin `val (a, b) = p`: what the type's `componentN`
                // returns (a data class's: its primary constructor's
                // property at that place)
                if def.kind.is_class_like() && self.files.decl(c.0).lang() == Some(Lang::Kotlin) {
                    t = Target::Def(self.kotlin_component(f, c, part)?);
                    binds = None;
                    continue;
                }
                // C# `var (a, b) = p`: the out parameters of the type's
                // `Deconstruct`
                if def.kind.is_class_like()
                    && def.rare().rets.is_empty()
                    && self.family[c.0] == Some(Family::CSharp)
                {
                    t = Target::Def(self.csharp_deconstructed(f, c, part)?);
                    binds = None;
                    continue;
                }
                // Rust `self.0` on `struct Script(Arc<Mutex<State>>)`; Swift
                // `case .first(let r)`: what the case carries at that place
                if def.kind.is_class_like()
                    || (def.kind == DefKind::EnumMember && !def.rare().rets.is_empty())
                {
                    let p = def.rare().rets.get(part).filter(|p| !p.is_empty())?;
                    let ft = self
                        .type_of_path(c.0, def.parent, p, true)
                        .filter(|t| self.def(*t).kind.is_class_like())?;
                    sealed = def.rare().part_sealed.get(part).copied().unwrap_or(false)
                        && !opened_after(i + 1);
                    binds = None;
                    t = Target::Def(ft);
                    continue;
                }
                if !def.kind.is_callable() {
                    return None;
                }
                let typed = match def.rare().rets.get(part) {
                    Some(p) if !p.is_empty() => self
                        .type_of_path(c.0, def.parent, p, true)
                        .filter(|t| self.def(*t).kind.is_class_like()),
                    // a function that declares no tuple: its result is the first
                    _ if part == 0 && def.rare().rets.is_empty() => {
                        self.return_type(c).map(|(r, _)| r)
                    }
                    _ => None,
                };
                // `return [copiedText, copy]`: a part whose type names no class
                // is the definition of that name inside the callable
                let named = || {
                    let name = def.rare().returned_parts.get(part).filter(|n| !n.is_empty())?;
                    let inner = self.children[c.0].get(&c.1)?.get(name)?;
                    inner.first().map(|&i| (c.0, i))
                };
                t = Target::Def(typed.or_else(named)?);
                binds = None;
                continue;
            }
            // `[]`: one of the collection
            // (of an optional, `xs.find { … }?.let { … }`: what it holds)
            if is_element_marker(seg) {
                // `val xs = repo.all(); for (x in xs)`: the value's path ends
                // at the callable, and its result is the collection
                if !many && !one && !sealed {
                    let Target::Def(c) = t else { return None };
                    // C# `foreach (var x in bag)` over a project type: the
                    // `Current` of what its `GetEnumerator` gives, else the
                    // `IEnumerable<T>` it is written with (the standard's
                    // 13.9.5)
                    if self.def(c).kind.is_class_like()
                        && seg == crate::refs::ITERATED
                        && self.family[c.0] == Some(Family::CSharp)
                    {
                        if let Some(x) = self.csharp_iterated(f, c) {
                            t = Target::Def(x);
                            continue;
                        }
                    }
                    // Kotlin `for (r in rows)` / `rows[0]` over a project
                    // type: what the `next` of its `iterator()` returns, what
                    // its `get` returns (the operator conventions)
                    if self.def(c).kind.is_class_like()
                        && self.files.decl(c.0).lang() == Some(Lang::Kotlin)
                        && (seg == crate::refs::ITERATED || seg == crate::refs::ELEMENT)
                    {
                        if let Some(x) = self.kotlin_item(f, c, seg == crate::refs::ITERATED) {
                            t = Target::Def(x);
                            continue;
                        }
                    }
                    // Python `for r in box` / `box[0]` over a project type:
                    // the element its `__iter__` (`__aiter__`) declares, what
                    // its `__getitem__` returns (the Reference's 3.3.7)
                    if self.def(c).kind.is_class_like()
                        && self.family[c.0] == Some(Family::Python)
                        && (seg == crate::refs::ITERATED || seg == crate::refs::ELEMENT)
                    {
                        if let Some(x) = self.python_item(c, seg == crate::refs::ITERATED) {
                            t = Target::Def(x);
                            continue;
                        }
                    }
                    // TS `d['x']` of `interface Dict { [key: string]: Repo }`:
                    // what the index signature gives
                    if self.def(c).kind.is_class_like()
                        && seg == crate::refs::ELEMENT
                        && self.family[c.0] == Some(Family::Ecma)
                    {
                        let given = self
                            .def(c)
                            .rare()
                            .elem
                            .as_ref()
                            .and_then(|e| self.type_of_path(c.0, self.def(c).parent, e, true));
                        if let Some(x) = given {
                            t = Target::Def(x);
                            continue;
                        }
                    }
                    // C++ `t[0]` of a class with an `operator[]`: what it
                    // returns ([over.sub]); of a class without one, an
                    // element of an array of it or of a pointer to it (a
                    // value of the class: [expr.sub]). Only a `[]` written:
                    // asked whether a value is a collection, no class is.
                    if self.def(c).kind.is_class_like()
                        && seg == crate::refs::ELEMENT
                        && self.files.decl(c.0).lang() == Some(Lang::Cpp)
                        && !self.asking_elem.get()
                    {
                        t = Target::Def(self.cpp_operator_result(c, "operator[]").unwrap_or(c));
                        continue;
                    }
                    // C# `shelf[0]` of a type with an indexer: what the
                    // indexer gives (of several, the first that says)
                    if self.def(c).kind.is_class_like() && seg == crate::refs::ELEMENT {
                        let mut given = None;
                        let mut at = vec![c];
                        for _ in 0..4 {
                            // (Swift's `subscript`)
                            let name = if self.family[c.0] == Some(Family::Swift) {
                                "subscript"
                            } else {
                                crate::refs::INDEXER
                            };
                            given = at.iter().find_map(|k| {
                                self.members(*k, name)
                                    .into_iter()
                                    .find_map(|x| self.return_type(x).map(|(r, _)| r))
                            });
                            if given.is_some() {
                                break;
                            }
                            at = at.iter().flat_map(|k| self.bases(*k)).collect();
                        }
                        if let Some(r) = given {
                            t = Target::Def(r);
                            continue;
                        }
                    }
                    if !self.def(c).kind.is_callable() {
                        return None;
                    }
                    let declared = self.elem_type_of(c).or_else(|| {
                        let e = self.def(c).rare().elem.as_ref()?;
                        self.bound_type(binds.as_ref(), e, c, on)
                            .and_then(|(t, nested)| (!nested).then_some(t))
                    });
                    let bound = || {
                        self.return_path(c)
                            .and_then(|p| self.bound_type(binds.as_ref(), p, c, on))
                            .and_then(|(t, nested)| nested.then_some(t))
                    };
                    let elem = declared.or_else(bound)?;
                    keyed = self.def(c).keyed;
                    keys = self.def_key(c);
                    t = Target::Def(elem);
                    many = true;
                }
                // `for ((k, v) in m)`: a map's key; beside an index nothing;
                // the first of what a list gives, its element
                if seg == crate::refs::KEY {
                    if !many || indexed {
                        return None;
                    }
                    if keyed {
                        t = Target::Def(keys?);
                        many = false;
                        keyed = false;
                        nest = 0;
                        continue;
                    }
                }
                // C# `foreach (var (k, v) in m)` over a map: the key and the
                // value of each `KeyValuePair` it gives
                if many
                    && keyed
                    && !indexed
                    && fam == Family::CSharp
                    && seg == crate::refs::ITERATED
                {
                    if let Some(part) = rest.get(i + 1).and_then(|s| crate::refs::tuple_index(s)) {
                        if nest > 0 || part > 1 {
                            return None;
                        }
                        if part == 0 {
                            t = Target::Def(keys?);
                        }
                        many = false;
                        keyed = false;
                        skip = 1;
                        continue;
                    }
                }
                if many {
                    let fits = match seg.as_str() {
                        // an index or a key: the element, a map's value
                        crate::refs::ELEMENT => !indexed,
                        // what iterating gives: an element; a map's entries
                        // or keys, and pairs with an index, are none
                        crate::refs::ITERATED | crate::refs::KEY => !keyed && !indexed,
                        // the second of the pair: a value or an element
                        _ => keyed || indexed,
                    };
                    if !fits {
                        return None;
                    }
                    // one of a collection of collections is a collection
                    if nest > 0 {
                        nest -= 1;
                        keyed = false;
                        indexed = false;
                        continue;
                    }
                } else if seg == crate::refs::VALUE {
                    return None;
                }
                many = false;
                keyed = false;
                indexed = false;
                sealed = false;
                continue;
            }
            if sealed && seg != crate::refs::MANY {
                // a method of the wrapper: what it gives is the wrapper's to
                // say; as the thing called it is the library's
                let called = rest.get(i + 1).is_some_and(|s| s == "()");
                let last = i + 1 + usize::from(called) == rest.len();
                if last && self.linking_call() {
                    return None;
                }
                if UNWRAPPERS.contains(&seg.as_str()) {
                    sealed = false;
                    // (and what it gives may be another: `lock().unwrap()`)
                    unwrapping = true;
                } else if !SEALED_KEEPING.contains(&seg.as_str()) {
                    return None;
                }
                skip = usize::from(called);
                if skip == 0 && opened_after(i + 1) {
                    sealed = false;
                }
                continue;
            }
            // `[+]`: a collection of what the path named so far gives
            // (`[+=]`: a map whose values those are)
            if seg == crate::refs::MANY || seg == crate::refs::MANY_KEYED {
                let Target::Def(x) = t else { return None };
                let def = self.def(x);
                let of = if def.kind.is_class_like() {
                    Some(x)
                } else if def.kind.is_callable() {
                    self.return_type(x).map(|(r, _)| r)
                } else if def.kind.is_state() {
                    self.held_type(x)
                } else {
                    None
                };
                t = Target::Def(of.filter(|_| !many)?);
                many = true;
                keyed = seg == crate::refs::MANY_KEYED;
                keys = None;
                indexed = false;
                nest = 0;
                continue;
            }
            if many {
                // a method of collections: its name says what it gives
                // (called, or read like a property: Swift `xs.first`); as
                // the thing called it is the library's method, nothing here
                if i + 1 == rest.len() && self.linking_call() {
                    return None;
                }
                let s = seg.as_str();
                if keyed && KEY_LOOKUPS.contains(&s) {
                    // `m.get(k)`, `m.getValue(k)`: the value
                    many = false;
                    keyed = false;
                    one = true;
                } else if keyed && MAP_VIEWS.contains(&s) {
                    match s {
                        "values" | "Values" => keyed = false,
                        "entries" | "entrySet" | "items" => {}
                        // the keys: a collection of the key type, when known
                        _ => {
                            t = Target::Def(keys?);
                            keyed = false;
                            nest = 0;
                        }
                    }
                } else if PAIRING_METHODS.contains(&s) && !keyed {
                    indexed = true;
                } else if NESTING_METHODS.contains(&s) && !keyed && !indexed {
                    // `chunked(2)`, `windows(3)`: lists of the elements
                    nest += 1;
                } else if GROUPING_METHODS.contains(&s) && !keyed && !indexed {
                    // `groupBy { … }`: a map whose values are lists of them
                    keyed = true;
                    nest += 1;
                } else if ASSOCIATING_METHODS.contains(&s) && !keyed && !indexed {
                    // `associateBy { it.id }`: a map whose values are them
                    keyed = true;
                } else if FLATTENING_METHODS.contains(&s) && !keyed && !indexed {
                    // `flatten()`: the elements of the lists
                    if nest == 0 {
                        return None;
                    }
                    nest -= 1;
                } else if s == "partition" && !keyed && !indexed {
                    // `val (ok, bad) = xs.partition { … }`: two of them
                    partitioned = true;
                } else if REDUCING_METHODS.contains(&s) && !keyed && !indexed && nest == 0 {
                    // `reduce { a, b -> … }`: one of them
                    many = false;
                    one = true;
                } else if ELEMENT_ACCESSORS.contains(&s) {
                    // (a map's `first()` is an entry, and so is a pair's)
                    if keyed || indexed {
                        return None;
                    }
                    if nest > 0 {
                        nest -= 1;
                    } else {
                        many = false;
                        one = true;
                    }
                } else if !KEEPING_METHODS.contains(&s) {
                    return None;
                }
                skip = usize::from(rest.get(i + 1).is_some_and(|s| s == "()"));
                continue;
            }
            // `xs.first().unwrap()`, `xs.stream().findFirst().get()`: the
            // element out of the optional it came in, unless its type has
            // a member of that name
            let after_element = std::mem::take(&mut one);
            if (after_element || std::mem::take(&mut unwrapping))
                && UNWRAPPERS.contains(&seg.as_str())
            {
                if let Target::Def(c) = t {
                    if self.class_member(c, seg, 4).is_none() {
                        // (as the thing called, it is the library's)
                        if i + 1 == rest.len() && self.linking_call() {
                            return None;
                        }
                        one = after_element;
                        unwrapping = !after_element;
                        skip = usize::from(rest.get(i + 1).is_some_and(|s| s == "()"));
                        continue;
                    }
                }
            }
            // Python `with Manager() as r:`: r is what `__enter__` returns,
            // the manager itself when its class declares none (a library
            // base's `__enter__` returns self)
            if matches!(seg.as_str(), "__enter__" | "__aenter__")
                && self.files.decl(f).lang() == Some(crate::lang::Lang::Python)
            {
                if let Target::Def(c) = t {
                    if self.def(c).kind.is_class_like() && self.class_member(c, seg, 4).is_none() {
                        skip = usize::from(rest.get(i + 1).is_some_and(|s| s == "()"));
                        continue;
                    }
                }
            }
            // Kotlin `x.apply { … }.build()`, `x.also(f).done()`: the scope
            // functions that give the receiver back
            if matches!(seg.as_str(), "apply" | "also")
                && i + 1 < rest.len()
                && self.files.decl(f).lang() == Some(crate::lang::Lang::Kotlin)
            {
                if let Target::Def(c) = t {
                    if self.def(c).kind.is_class_like() && self.class_member(c, seg, 4).is_none() {
                        skip = usize::from(rest.get(i + 1).is_some_and(|s| s == "()"));
                        continue;
                    }
                }
            }
            if seg == "()" {
                // A Rust tuple has no single result type. Keep its callable
                // until the following numbered field selects one of its parts.
                if fam == Family::Rust
                    && rest.get(i + 1).and_then(|s| crate::refs::tuple_index(s)).is_some()
                    && matches!(t, Target::Def(c) if !self.def(c).rare().rets.is_empty())
                {
                    continue;
                }
                // the result of a call: constructing a type gives one of it;
                // anything else returns what the walk cannot know
                if let Target::Def(c) = t {
                    // A declared delegate returns its signature's result when
                    // invoked (`Maker mk; mk().Weigh()`). At the end of the
                    // path the invocation itself targets the delegate.
                    if csharp && self.def(c).kind == DefKind::TypeAlias {
                        if i + 1 == rest.len() {
                            continue;
                        }
                        let declared = self.files.decl(c.0).decl_refs().find(|r| {
                            r.from_def == Some(c.1)
                                && r.kind == RefKind::Type
                                && r.context == "return_type"
                        });
                        let result = declared
                            .and_then(|r| {
                                let [name] = r.path.as_slice() else { return None };
                                binds.as_ref().and_then(|b| self.bound_param(b, name))
                            })
                            .map(|x| x.0)
                            .or_else(|| self.return_type(c).map(|x| x.0))?;
                        t = Target::Def(result);
                        binds = None;
                        continue;
                    }
                    // TS: a value typed by an interface with a call or
                    // construct signature (`(n: number): Repo`, `new (…):
                    // Repo`), called, is what the signature gives
                    if self.family[c.0] == Some(Family::Ecma)
                        && self.def(c).kind == DefKind::Interface
                    {
                        if let Some((r, _)) = self.return_type(c) {
                            t = Target::Def(r);
                            binds = None;
                            continue;
                        }
                    }
                    // (Go `Celsius(x)`: a conversion gives a value of the
                    // type, a defined non-struct type as a struct)
                    if self.is_type_like(c) {
                        continue;
                    }
                    // a function that declares it returns a collection, with
                    // something of collections after it
                    // (`flatMap { it.children() }`: each gives a collection,
                    // and the whole is one of their elements)
                    let flat = rest.get(i + 1).is_some_and(|s| s == crate::refs::MANY);
                    if self.def(c).kind.is_callable() && (flat || collection_next(i + 1)) {
                        // (`fun all(): List<T>` on a `Response<Contact>`)
                        let elem = self.elem_type_of(c).or_else(|| {
                            let e = self.def(c).rare().elem.as_ref()?;
                            self.bound_type(binds.as_ref(), e, c, on)
                                .and_then(|(t, nested)| (!nested).then_some(t))
                        });
                        if let Some(elem) = elem {
                            binds = None;
                            keyed = self.def(c).keyed && !flat;
                            keys = self.def_key(c);
                            t = Target::Def(elem);
                            many = true;
                            skip = usize::from(flat);
                            continue;
                        }
                    }
                    // `useToast().show`: a member of the object literal the
                    // function returns, which names a function of its own
                    if let Some(next) = rest.get(i + 1) {
                        let def = self.def(c);
                        let named = def.rare().returned_members.iter().find(|(k, _)| k == next);
                        if let Some((_, local)) = named {
                            let inner = self.children[c.0]
                                .get(&c.1)
                                .and_then(|m| m.get(local))
                                .and_then(|ds| ds.first())
                                .map(|&x| (c.0, x))
                                .filter(|x| self.def(*x).kind.is_callable());
                            if let Some(inner) = inner {
                                t = Target::Def(inner);
                                skip = 1;
                                continue;
                            }
                        }
                    }
                    // several callables of the name (`Result.response()`
                    // beside `response(Response)`): a call in the middle of
                    // a chain writes no arguments the walk keeps, so the one
                    // whose result has what is asked next
                    let c = match self.overload_giving(c, rest.get(i + 1)) {
                        Some(other) => {
                            conf = conf.max(Confidence::Inferred);
                            other
                        }
                        None => c,
                    };
                    // Objective-C `+ (instancetype)alloc` sent to `Cart`: a
                    // `Cart`, whichever class declares it
                    if self.objc_instancetype(c) {
                        if let Some(on) = on {
                            t = Target::Def(on);
                            continue;
                        }
                    }
                    // TS `set(): this`: the type the method was called on,
                    // before what its body returns (the class it is written in)
                    if self.family[c.0] == Some(Family::Ecma)
                        && self.def(c).written_head.as_deref() == Some("this")
                    {
                        if let Some(on) = on {
                            t = Target::Def(on);
                            continue;
                        }
                    }
                    // a method that declares its result: `builder().a().b()`
                    if self.def(c).kind.is_callable() {
                        let called_path: Vec<String> =
                            std::iter::once(head).chain(rest[..=i].iter()).cloned().collect();
                        if let Some((r, declared)) = self
                            .ecma_overload_result(f, d, c, &called_path)
                            .or_else(|| self.csharp_inferred_result(f, d, c, &called_path))
                            .or_else(|| self.go_explicit_result(f, d, c, &called_path))
                            .or_else(|| self.return_type(c))
                        {
                            if !declared {
                                conf = conf.max(Confidence::Inferred);
                            }
                            // `fun execute(): Response<T>`: the result's own
                            // bindings, through the ones the call was made under
                            let def = self.def(c);
                            binds = self.binds_for(
                                r,
                                &def.rare().targs,
                                &def.rare().targ_elems,
                                c.0,
                                def.parent,
                                binds.as_ref(),
                            );
                            t = Target::Def(r);
                            sealed = self.def(c).sealed && !opened_after(i + 1);
                            continue;
                        }
                        // `fun body(): T` on a `Response<Contact>`
                        // (a `List<Contributor>` it stands for: a collection)
                        if let Some((r, nested)) = self
                            .return_path(c)
                            .and_then(|p| self.bound_type(binds.as_ref(), p, c, on))
                        {
                            binds = None;
                            many = nested;
                            t = Target::Def(r);
                            continue;
                        }
                        // a result bound to the type itself: the type the
                        // method was called on
                        if let Some(on) = on.filter(|_| self.returns_self_param(c)) {
                            t = Target::Def(on);
                            continue;
                        }
                    }
                }
                if rest.len() == i + 2 && !bases {
                    return self.unknown_receiver(f, &rest[i + 1], None);
                }
                return None;
            }
            // Ruby calls without parentheses: `stubs.match(env)` is what
            // `stubs` returns, then `match`
            if fam == Family::Ruby {
                if let Target::Def(c) = t {
                    if self.def(c).kind.is_callable() {
                        match self.return_type(c) {
                            Some((r, declared)) => {
                                if !declared {
                                    conf = conf.max(Confidence::Inferred);
                                }
                                t = Target::Def(r);
                            }
                            None if rest.len() == i + 1 && !bases => {
                                return self.unknown_receiver(f, seg, None);
                            }
                            None => return None,
                        }
                    }
                }
            }
            if let Target::Def(x) = t {
                if self.def(x).kind.is_class_like() {
                    on = Some(x);
                }
            }
            let mut found = self.member(&t, seg, 3);
            // a field beside a method of its name (Rust `input: ConsumeBuf`
            // and a trait's `fn input()`, Java, PHP): read without a call,
            // with more after it, the name is the field
            if let (Target::Def(c), Some(Target::Def(m))) = (&t, &found) {
                let read = rest.get(i + 1).is_some_and(|s| s != "()");
                // (Java `Outer.Inner.go()`: a field before a member class of
                // its name, JLS 6.5.2)
                let java_type = self.def(*m).kind.is_class_like()
                    && self.files.decl(f).lang() == Some(Lang::Java);
                if read && fam != Family::Ruby && (self.def(*m).kind.is_callable() || java_type) {
                    let field =
                        self.members(*c, seg).into_iter().find(|x| self.def(*x).kind.is_state());
                    if let Some(field) = field {
                        found = Some(Target::Def(field));
                    } else if java_type {
                        // (a field whose node is its class's namesake: its
                        // declared type)
                        if let Some((ft, _)) = self.field_type(*c, seg, 3) {
                            found = Some(Target::Def(ft));
                        }
                    }
                }
            }
            // C++ `cpr::async(…)` beside `class async`: the name called is the
            // function, a name with `::` after it the type
            if let Target::Def(ns) = t {
                if fam == Family::C && self.def(ns).kind == DefKind::Namespace {
                    let more = rest.get(i + 1).is_some_and(|s| s != "()" && !s.starts_with('['));
                    let cands = self.qualified_namespace_members(ns, seg);
                    let fits: Vec<DefRef> = cands
                        .iter()
                        .copied()
                        .filter(|m| {
                            let k = self.def(*m).kind;
                            if more {
                                k.is_class_like() || k == DefKind::Namespace
                            } else {
                                k.is_callable()
                            }
                        })
                        .collect();
                    if let Some(m) = self.best(fits) {
                        found = Some(Target::Def(m));
                    }
                }
            }
            // C++: the member of a specialization the arguments did not pick
            // (`test_wrapper.Cancel()` on an `AsyncWrapper w{…}`) is the one
            // specialization that answers to it, `INFERRED`; a name several
            // answer to names none of them. On one they did pick, a member it
            // lacks is still the one other specialization's that has it.
            if fam == Family::C && (unpicked || found.is_none()) {
                if let Target::Def(c) = t {
                    let mut all = self.specializations(c);
                    if unpicked {
                        all.push(c);
                    }
                    let mut hits: Vec<DefRef> =
                        all.into_iter().filter_map(|s| self.class_member(s, seg, 3)).collect();
                    hits.sort();
                    hits.dedup();
                    found = match hits.as_slice() {
                        [one] => {
                            conf = conf.max(Confidence::Inferred);
                            Some(Target::Def(*one))
                        }
                        [] if !unpicked => found,
                        _ => None,
                    };
                }
            }
            unpicked = false;
            // Python `@property def cookies(self) -> Cookies`: read without
            // a call, with more after it, it is what it returns
            if let Some(Target::Def(m)) = &found {
                let m = *m;
                let next = rest.get(i + 1);
                // (a JS / TS method read so is a getter: a function has no
                // members of the project's)
                let property = match fam {
                    // (Objective-C `cart.owner.name`: a getter's result)
                    Family::C if self.files.decl(m.0).lang() == Some(Lang::ObjC) => true,
                    Family::Python => self.is_property(m),
                    Family::Ecma => next.is_some_and(|s| !FUNCTION_MEMBERS.contains(&s.as_str())),
                    _ => false,
                };
                if property
                    && self.def(m).kind.is_callable()
                    && next.is_some_and(|s| s != "()" && !s.starts_with('['))
                {
                    if let Some((r, declared)) = self.return_type(m) {
                        if !declared {
                            conf = conf.max(Confidence::Inferred);
                        }
                        found = Some(Target::Def(r));
                    }
                }
            }
            // Go `store.Default.Find()`: a variable or constant of another
            // package, with more after it, is what it holds
            if fam == Family::Go && !matches!(t, Target::Def(_)) && i + 1 < rest.len() {
                if let Some(Target::Def(p)) = &found {
                    let p = *p;
                    if self.def(p).kind.is_state() {
                        if let Some((ht, cf)) =
                            self.declared_state_type(p).or_else(|| self.state_type(p))
                        {
                            conf = conf.max(cf);
                            t = Target::Def(ht);
                            continue;
                        }
                    }
                }
            }
            // a property with more after it: go on through its type
            let through_property = matches!(&found, Some(Target::Def(p))
                if matches!(self.def(*p).kind, DefKind::Property | DefKind::Constant))
                && i + 1 < rest.len();
            // a field declared as a collection, with something of
            // collections after it
            if let Some(Target::Def(p)) = &found {
                let flat = rest.get(i + 1).is_some_and(|s| s == crate::refs::MANY);
                if self.def(*p).kind.is_state() && (flat || collection_next(i + 1)) {
                    // (`items: T[]` on a `Page<User>`)
                    let elem = self.elem_type_of(*p).or_else(|| {
                        let e = self.def(*p).rare().elem.as_ref()?;
                        self.bound_type(binds.as_ref(), e, *p, on)
                            .and_then(|(t, nested)| (!nested).then_some(t))
                    });
                    if let Some(elem) = elem {
                        binds = None;
                        keyed = self.def(*p).keyed && !flat;
                        keys = self.def_key(*p);
                        t = Target::Def(elem);
                        many = true;
                        skip = usize::from(flat);
                        continue;
                    }
                }
            }
            if through_property {
                if let Target::Def(c) = t {
                    // (a class attribute with only an annotation, `chief:
                    // Chief`, is typed where it is declared)
                    let declared = || match &found {
                        Some(Target::Def(p)) => {
                            self.held_type(*p).map(|t| (t, Confidence::Extracted))
                        }
                        _ => None,
                    };
                    // a field of an anonymous struct type (C `struct { … } ev;`,
                    // Go `DB struct { … }`): its members are the ones its body
                    // declares, whatever a type written inside it says
                    if let Some(Target::Def(p)) = &found {
                        if self.def(*p).rare().inline_body.is_some() {
                            t = Target::Def(*p);
                            continue;
                        }
                    }
                    if let Some((mut ft, cf)) = self.field_type(c, seg, 3).or_else(declared) {
                        conf = conf.max(cf);
                        // a field assigned a union-typed parameter (`stream:
                        // Sync | Async`): a member the first type lacks is of
                        // the one type of the union that has it
                        if let Some(next) =
                            rest.get(i + 1).filter(|s| !s.starts_with('[') && *s != "()")
                        {
                            if self.member(&Target::Def(ft), next, 3).is_none() {
                                let alts: Vec<DefRef> = self
                                    .field_alts(c, seg)
                                    .into_iter()
                                    .filter(|a| self.member(&Target::Def(*a), next, 3).is_some())
                                    .collect();
                                if let [one] = alts.as_slice() {
                                    ft = *one;
                                    conf = Confidence::Inferred;
                                }
                            }
                        }
                        sealed = self.member_sealed(c, seg, found.as_ref()) && !opened_after(i + 1);
                        binds = match &found {
                            Some(Target::Def(p)) => {
                                let def = self.def(*p);
                                self.binds_for(
                                    ft,
                                    &def.rare().targs,
                                    &def.rare().targ_elems,
                                    p.0,
                                    def.parent,
                                    binds.as_ref(),
                                )
                            }
                            _ => None,
                        };
                        t = Target::Def(ft);
                        continue;
                    }
                    // `val body: T` on a `Response<Contact>`
                    if let Some(Target::Def(p)) = &found {
                        // Go `type ItemBox Box[Item]`: the underlying field's
                        // T is bound by the defined type's own type arguments.
                        let defined = if fam == Family::Go && self.def(c).kind == DefKind::TypeAlias
                        {
                            let d = self.def(c);
                            d.value_path.as_ref().and_then(|path| {
                                self.type_of_path(c.0, d.parent, path, true).and_then(|u| {
                                    self.binds_for(
                                        u,
                                        &d.rare().targs,
                                        &d.rare().targ_elems,
                                        c.0,
                                        d.parent,
                                        binds.as_ref(),
                                    )
                                })
                            })
                        } else {
                            None
                        };
                        let member_binds = defined.as_ref().or(binds.as_ref());
                        let bound_owner = if defined.is_some() {
                            self.def(*p).parent.map(|parent| (p.0, parent)).unwrap_or(c)
                        } else {
                            c
                        };
                        let written = self.def(*p).declared_type.as_ref();
                        if let Some((ft, nested)) = written
                            .and_then(|w| self.bound_type(member_binds, w, *p, on))
                            .or_else(|| self.bound_field(member_binds, bound_owner, seg))
                        {
                            binds = None;
                            many = nested;
                            t = Target::Def(ft);
                            continue;
                        }
                        // C `ac->ev.addRead`: `ev` is of an anonymous struct
                        // type, whose members the field answers for
                        if self.def(*p).rare().inline_body.is_some() {
                            t = Target::Def(*p);
                            continue;
                        }
                        // a property of a type the project does not define
                        // (`request.Name.IsNotEmpty()`, `string Name`): only
                        // an extension written for that type can be meant
                        if i + 2 == rest.len() && !bases && *self.calling.borrow() {
                            return self.extension_on_member(f, *p, &rest[i + 1]);
                        }
                    }
                }
                return None;
            }
            match found {
                Some(next) => t = next,
                None => {
                    // `self.repo.find()`: through the field's type
                    let Target::Def(c) = t else { return None };
                    // Lombok: `getTags()` / `setTags(…)` / `isActive()` of a
                    // class annotated `@Data`, `@Getter`, `@Setter` or `@Value`
                    // is the field it reads or writes
                    if self.def(c).kind.is_class_like() && !bases {
                        if let Some(field) = self.lombok_field(c, seg) {
                            if i + 1 == rest.len() {
                                return Some((Target::Def(field), conf));
                            }
                            if rest[i + 1] == "()" {
                                t = Target::Def(self.held_type(field)?);
                                skip = 1;
                                continue;
                            }
                        }
                    }
                    // the last name is no member of the type: an extension
                    // written for it (`typeSpec.trimmedToString()`)
                    let extendable = self.def(c).kind.is_class_like()
                        || (csharp && self.def(c).kind == DefKind::TypeAlias);
                    // (Kotlin `Maker.build()`: a class named, not an
                    // instance, is its companion: the extension written for
                    // `Maker.Companion`, never one for `Maker`)
                    if extendable
                        && i == 0
                        && i + 1 == rest.len()
                        && !bases
                        && self.files.decl(f).lang() == Some(Lang::Kotlin)
                        && !matches!(head.as_str(), "self" | "super")
                        && !self.is_local_name(f, d, head)
                        && self.def(c).name == *head
                    {
                        if let Some(cn) = self.def(c).rare().companion.clone() {
                            let on = format!("{}.{}", self.def(c).name, cn);
                            return self.extension_method(f, seg, Some(&on)).filter(|(x, _)| {
                                matches!(x, Target::Def(e)
                                    if self.def(*e).rare().receiver.as_deref() == Some(on.as_str()))
                            });
                        }
                    }
                    // (Kotlin `with(x) { y.foo() }`: a member extension of a
                    // receiver in scope, dispatched on it, written for y's type)
                    if extendable && i + 1 == rest.len() && !bases {
                        if let Some(m) = self.kotlin_member_extension(f, d, seg, c) {
                            return Some((Target::Def(m), Confidence::Extracted));
                        }
                    }
                    if extendable && i + 1 == rest.len() && !bases {
                        return self.extension_for(f, seg, c);
                    }
                    // (Kotlin `r.label`: the extension property written for
                    // the receiver's type, where only state is asked for)
                    if extendable
                        && i + 1 == rest.len()
                        && self.files.decl(f).lang() == Some(Lang::Kotlin)
                    {
                        return self.extension_for(f, seg, c).filter(|(x, cf)| {
                            *cf == Confidence::Extracted
                                && matches!(x, Target::Def(p) if self.def(*p).kind.is_state())
                        });
                    }
                    // … and one called in the middle of a chain, whose result
                    // the walk goes on from (`c.argument().optional()`)
                    if extendable && !bases && i + 2 < rest.len() && rest[i + 1] == "()" {
                        if let Some((Target::Def(x), cf)) = self.extension_for(f, seg, c) {
                            if self.def(x).kind.is_callable() {
                                if let Some((rt, declared)) = self.return_type(x) {
                                    conf = conf.max(cf);
                                    if !declared {
                                        conf = conf.max(Confidence::Inferred);
                                    }
                                    binds = None;
                                    t = Target::Def(rt);
                                    skip = 1;
                                    continue;
                                }
                            }
                        }
                    }
                    let object_alias = self.ecma_object_alias(c);
                    if !(self.def(c).kind.is_class_like() || object_alias) || i + 1 == rest.len() {
                        return None;
                    }
                    if let Some((ft, nested)) = self.bound_field(binds.as_ref(), c, seg) {
                        binds = None;
                        many = nested;
                        t = Target::Def(ft);
                        continue;
                    }
                    // TS `r.a` of `{ [K in 'a' | 'b']: Repo }` (or of an index
                    // signature): a property no member names is what the
                    // signature gives
                    let signed = || {
                        (self.family[c.0] == Some(Family::Ecma))
                            .then_some(self.def(c).rare().elem.as_ref())
                            .flatten()
                            .and_then(|e| self.type_of_path(c.0, self.def(c).parent, e, true))
                            .map(|x| (x, Confidence::Extracted))
                    };
                    let (ft, cf) = self.field_type(c, seg, 3).or_else(signed)?;
                    conf = conf.max(cf);
                    sealed = self.member_sealed(c, seg, None) && !opened_after(i + 1);
                    binds = None;
                    t = Target::Def(ft);
                }
            }
            if opened_after(i + 1) {
                sealed = false;
            }
        }
        if csharp && opened_after(rest.len()) {
            if let Target::Def(c) = t {
                if let Some(x) = self.csharp_awaited(f, c) {
                    t = Target::Def(x);
                }
            }
        }
        // a collection is no definition; one thing is no collection (an
        // optional is a collection of at most one)
        if many != want_many && !(want_many && sealed) {
            return None;
        }
        *self.end_binds.borrow_mut() = binds;
        Some((t, conf))
    }

    /// The bindings a local assigned a call has (`val r = call.execute()` on
    /// a `Call<Contact>`: `Response`'s `T` is `Contact`), when its type is
    /// `ty`.
    fn local_value_binds(
        &self,
        f: usize,
        d: Option<usize>,
        name: &str,
        ty: DefRef,
    ) -> Option<Binds> {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        let (x, li) = loop {
            let x = cur?;
            if let Some(&li) = self.local_index(&(f, x, name)) {
                break (x, li);
            }
            cur = defs[x].parent;
        };
        let l = &self.local_at(f, li);
        if l.declared || l.path.is_empty() || l.path.last().is_some_and(|s| s.starts_with('[')) {
            return None;
        }
        if let Some((known, _)) =
            self.value_binds.borrow().get(&(f, li)).filter(|(_, at)| self.trace.valid(*at))
        {
            return known.clone();
        }
        let whole = self.typing.borrow().is_empty() && *self.depth.borrow() == 0;
        if *self.depth.borrow() > 3 || !self.typing.borrow_mut().insert((f, li)) {
            self.cut.set(true);
            return None;
        }
        let at = self.trace.epoch();
        *self.depth.borrow_mut() += 1;
        let recv = self.recv.replace(None);
        let types = self.types_only.replace(false);
        self.end_binds.replace(None);
        let value = self.resolve_path(f, Some(x), &l.path, true);
        let at_end = self.end_binds.replace(None);
        *self.types_only.borrow_mut() = types;
        *self.recv.borrow_mut() = recv;
        *self.depth.borrow_mut() -= 1;
        self.typing.borrow_mut().remove(&(f, li));
        let out = match value {
            Some((Target::Def(c), _)) if self.def(c).kind.is_callable() => {
                let def = self.def(c);
                self.return_type(c).filter(|(r, _)| *r == ty).and_then(|(r, _)| {
                    self.binds_for(
                        r,
                        &def.rare().targs,
                        &def.rare().targ_elems,
                        c.0,
                        def.parent,
                        at_end.as_ref(),
                    )
                })
            }
            _ => None,
        };
        if whole {
            self.value_binds.borrow_mut().insert((f, li), (out.clone(), at));
        }
        out
    }

    /// The bindings `args` (written in file `f`, scope `scope`) give `owner`'s
    /// type parameters; an argument that is itself a type parameter `outer`
    /// binds (`fun execute(): Response<T>` in `Call<T>`) takes its binding.
    fn binds_for(
        &self,
        owner: DefRef,
        args: &[Vec<String>],
        elems: &[Option<Vec<String>>],
        f: usize,
        scope: Option<usize>,
        outer: Option<&Binds>,
    ) -> Option<Binds> {
        let def = self.def(owner);
        if !(def.kind.is_class_like()
            || (def.kind == DefKind::TypeAlias && self.family[owner.0] == Some(Family::CSharp))
            || self.ecma_object_alias(owner))
            || def.rare().type_params.is_empty()
            || args.len() > def.rare().type_params.len()
        {
            return None;
        }
        let written = args.len();
        let mut completed = args.to_vec();
        for i in written..def.rare().type_params.len() {
            completed.push(def.rare().type_defaults.get(i).cloned().flatten()?);
        }
        let args = completed
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let passed = match (a.as_slice(), outer) {
                    ([x], Some(o)) => {
                        self.def(o.owner).rare().type_params.iter().position(|p| p == x)
                    }
                    _ => None,
                };
                match (passed, outer) {
                    (Some(j), Some(o)) if i < written => o.args[j].clone(),
                    _ => BoundArg {
                        path: a.clone(),
                        elem: elems.get(i).cloned().flatten(),
                        file: if i < written { f } else { owner.0 },
                        scope: if i < written { scope } else { def.parent },
                    },
                }
            })
            .collect();
        Some(Binds { owner, args })
    }

    /// The bindings of `target`'s type parameters seen from `start` (the
    /// class bindings `b` are for, or the type a member was looked up on)
    /// through the type arguments its bases are written with: `class
    /// UserRepo : Repo<User>` binds `Repo`'s `T` to `User`.
    fn inherited_binds(
        &self,
        start: DefRef,
        b: Option<&Binds>,
        target: DefRef,
        depth: usize,
    ) -> Option<Binds> {
        if depth == 0 {
            return None;
        }
        let def = self.def(start);
        let outer = b.filter(|b| b.owner == start);
        for (base, args) in &def.rare().base_targs {
            let Some(bt) = self
                .type_of_path(start.0, def.parent, base, true)
                .filter(|t| self.def(*t).kind.is_class_like())
            else {
                continue;
            };
            let Some(nb) = self.binds_for(bt, args, &[], start.0, def.parent, outer) else {
                continue;
            };
            if bt == target {
                return Some(nb);
            }
            if let Some(found) = self.inherited_binds(bt, Some(&nb), target, depth - 1) {
                return Some(found);
            }
        }
        None
    }

    /// The type a type parameter `name` of the class around `member` stands
    /// for under `b`: only for a member of the class the bindings are for, and
    /// never for a type parameter of the member itself.
    ///
    /// A member a base declares (`Repo<T>.find()` on a `UserRepo`) takes the
    /// bindings the base is written with. The answer says whether the type
    /// is the element of the collection the parameter stands for
    /// (`Response<List<Contributor>>`'s `body()`).
    fn bound_type(
        &self,
        b: Option<&Binds>,
        name: &[String],
        member: DefRef,
        on: Option<DefRef>,
    ) -> Option<(DefRef, bool)> {
        let [name] = name else { return None };
        let def = self.def(member);
        // (Go `func (s *Stack[U]) Top() U`: a receiver's name for the type's
        // parameter, which the bindings answer by the type's own name)
        let renamed;
        let name = match def.rare().type_params.iter().position(|p| p == name) {
            Some(i) if self.family[member.0] == Some(Family::Go) && def.kind.is_callable() => {
                let owner = self.class_of(member.0, Some(member.1))?;
                renamed = self.def(owner).rare().type_params.get(i)?.clone();
                &renamed
            }
            Some(_) => return None,
            None => name,
        };
        let owner = self.class_of(member.0, Some(member.1))?;
        if let Some(b) = b.filter(|b| b.owner == owner) {
            return self.bound_param(b, name);
        }
        let start = b.map(|b| b.owner).or(on).filter(|s| *s != owner)?;
        let through = self.inherited_binds(start, b, owner, 3)?;
        self.bound_param(&through, name)
    }

    /// The type type parameter `name` of `b.owner` stands for, and whether
    /// it is the element of a collection it stands for.
    fn bound_param(&self, b: &Binds, name: &str) -> Option<(DefRef, bool)> {
        let i = self.def(b.owner).rare().type_params.iter().position(|p| p == name)?;
        let a = &b.args[i];
        let class = |p: &[String]| {
            self.type_of_path(a.file, a.scope, p, true)
                .filter(|t| self.def(*t).kind.is_class_like())
        };
        class(&a.path)
            .map(|t| (t, false))
            .or_else(|| a.elem.as_ref().and_then(|e| class(e)).map(|t| (t, true)))
    }

    /// A field of `c` (assigned in a method, or a constructor's `val x: T`)
    /// whose written type is a type parameter `b` binds.
    fn bound_field(&self, b: Option<&Binds>, c: DefRef, name: &str) -> Option<(DefRef, bool)> {
        let b = b.filter(|b| b.owner == c)?;
        let &(fi, li) = self.fields.get(&c)?.get(name)?;
        let l = &self.local_at(fi, li);
        match l.path.as_slice() {
            [x] if l.declared => self.bound_param(b, x),
            _ => None,
        }
    }

    /// The type a callable declares it returns, as written.
    fn return_path(&self, c: DefRef) -> Option<&Vec<String>> {
        self.files
            .decl(c.0)
            .decl_refs()
            .find(|x| {
                x.from_def == Some(c.1) && x.kind == RefKind::Type && x.context == "return_type"
            })
            .map(|x| &x.path)
    }

    /// The type arguments a local or parameter is declared with, and the
    /// definition it is a local of.
    fn local_targs(&self, f: usize, d: Option<usize>, name: &str) -> Option<LocalTargs<'_>> {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            if let Some(&li) = self.local_index(&(f, x, name)) {
                let l = &self.local_at(f, li);
                return (!l.rare().targs.is_empty()).then_some((
                    &l.rare().targs[..],
                    &l.rare().targ_elems[..],
                    x,
                ));
            }
            cur = defs[x].parent;
        }
        None
    }

    /// `p.0`, `p.Item2`, `p.second` where local `p` holds the tuple a call
    /// returns: the value's path with the part and the rest after it.
    fn tuple_local_path(&self, f: usize, d: Option<usize>, path: &[String]) -> Option<Vec<String>> {
        let (head, rest) = path.split_first()?;
        let segment = rest.first()?;
        let (part, consumed) = if self.family[f] == Some(Family::CSharp)
            && matches!(segment.as_str(), crate::refs::ITERATED | crate::refs::ELEMENT)
        {
            // An array of tuples: its element's parts are recorded on the
            // local's declared tuple type just as an unwrapped tuple's are.
            (crate::refs::tuple_index(rest.get(1)?), 2)
        } else {
            let part = match segment.as_str() {
                s if crate::refs::tuple_index(s).is_some() => Some(crate::refs::tuple_index(s)?),
                "first" | "Item1" => Some(0),
                "second" | "Item2" => Some(1),
                "third" | "Item3" => Some(2),
                "Item4" => Some(3),
                // A C# named tuple element is resolved through the callable's
                // declared element names below.
                _ if self.family[f] == Some(Family::CSharp) => None,
                _ => return None,
            };
            (part, 1)
        };
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        let (x, li) = loop {
            let x = cur?;
            if let Some(&li) = self.local_index(&(f, x, &head[..])) {
                break (x, li);
            }
            cur = defs[x].parent;
        };
        let l = &self.local_at(f, li);
        if let Some(part) = part.and_then(|part| l.rare().tuple.get(part)) {
            let mut whole = part.clone();
            whole.extend(rest.iter().skip(consumed).cloned());
            return Some(whole);
        }
        if l.declared || l.path.is_empty() || l.path.iter().any(|s| s.starts_with("[#")) {
            return None;
        }
        // A C# tuple's named elements come directly from the definition's
        // recorded return type. Do not resolve the receiver again: doing so
        // would record its call and perturb overload selection.
        if part.is_none() && l.path.len() == 1 {
            let mut candidates = self.by_name.get(&l.path[0]).into_iter().flatten().filter(|c| {
                self.def(**c).kind.is_callable() && self.def(**c).rare().rets.len() >= 2
            });
            let (Some(c), None) = (candidates.next(), candidates.next()) else { return None };
            let named = self.def(*c).rare().ret_names.iter().position(|n| n == segment)?;
            let mut whole = l.path.clone();
            whole.push(crate::refs::tuple_part(named));
            whole.extend(rest.iter().skip(1).cloned());
            return Some(whole);
        }
        let part = part?;
        // the value is a call of a function that returns a tuple
        let known = self.tuple_locals.borrow().get(&(f, li)).cloned();
        let parts = match known {
            Some((n, at)) if self.trace.valid(at) => n,
            _ => {
                let whole = self.typing.borrow().is_empty() && *self.depth.borrow() == 0;
                if !self.typing.borrow_mut().insert((f, li)) {
                    return None;
                }
                let at = self.trace.epoch();
                let recv = self.recv.replace(None);
                let value = self.resolve_path(f, Some(x), &l.path, true);
                *self.recv.borrow_mut() = recv;
                self.typing.borrow_mut().remove(&(f, li));
                let n = match value {
                    Some((Target::Def(c), _)) if self.def(c).kind.is_callable() => {
                        self.def(c).rare().rets.len()
                    }
                    _ => 0,
                };
                if whole {
                    self.tuple_locals.borrow_mut().insert((f, li), (n, at));
                }
                n
            }
        };
        if parts <= part {
            return None;
        }
        let mut whole = l.path.clone();
        whole.push(crate::refs::tuple_part(part));
        whole.extend(rest.iter().skip(1).cloned());
        Some(whole)
    }

    /// The per-reference state of the walk, taken out so another reference
    /// can be resolved in the middle of one (`restore` puts it back).
    fn suspend(&self) -> Suspended {
        (
            self.types_only.replace(false),
            self.calling.replace(false),
            self.recv.replace(None),
            self.cur.replace(None),
            self.args.replace(None),
            self.self_arg.replace(false),
        )
    }

    fn restore(&self, s: Suspended) {
        *self.types_only.borrow_mut() = s.0;
        *self.calling.borrow_mut() = s.1;
        *self.recv.borrow_mut() = s.2;
        *self.cur.borrow_mut() = s.3;
        *self.args.borrow_mut() = s.4;
        *self.self_arg.borrow_mut() = s.5;
    }

    /// The argument names of a Rust type exactly as a parameter declares it
    /// (`W<String>` gives `String`). Nested generic, tuple and array arguments
    /// do not split at their own commas; references and lifetimes are not type
    /// arguments recorded by `refs::rust_targ_names` either.
    fn rust_written_type_args(written: &str) -> Vec<String> {
        let Some(start) = written.find('<') else { return Vec::new() };
        let Some(end) = written.rfind('>').filter(|end| *end > start) else { return Vec::new() };
        let inner = &written[start + 1..end];
        let mut parts = Vec::new();
        let mut depth = 0_i32;
        let mut from = 0;
        for (at, ch) in inner.char_indices() {
            match ch {
                '<' | '(' | '[' | '{' => depth += 1,
                '>' | ')' | ']' | '}' => depth -= 1,
                ',' if depth == 0 => {
                    parts.push(&inner[from..at]);
                    from = at + 1;
                }
                _ => {}
            }
        }
        parts.push(&inner[from..]);
        let mut out = Vec::new();
        for part in parts {
            let part = part.trim();
            if part.is_empty() || part.starts_with(['&', '\'']) {
                return Vec::new();
            }
            let root = part.split('<').next().unwrap_or(part).trim();
            let name = root.rsplit("::").next().unwrap_or(root);
            if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                return Vec::new();
            }
            out.push(name.to_string());
        }
        out
    }

    /// Of the functions of one name the impls of a generic Rust type define
    /// (`impl RequestBuilder<WithoutBody> { fn new() }`, `impl
    /// RequestBuilder<WithBody> { fn new() }`), the one whose impl is written
    /// with the type arguments the call or its receiver names. None when `m`
    /// is already that one, or no single other is.
    fn impl_for_type_args(&self, m: DefRef, targs: &[String]) -> Option<DefRef> {
        if targs.is_empty() || self.family[m.0] != Some(Family::Rust) {
            return None;
        }
        let def = self.def(m);
        if def.rare().owner_targs.is_empty() || def.rare().owner_targs == targs {
            return None;
        }
        let key = qual_key(Family::Rust, &def.qualname);
        let found: Vec<DefRef> = self
            .by_qual
            .get(&key)
            .into_iter()
            .flatten()
            .copied()
            .filter(|o| {
                *o != m
                    && self.family[o.0] == Some(Family::Rust)
                    && self.def(*o).rare().owner_targs == targs
            })
            .collect();
        match found.as_slice() {
            [one] => Some(*one),
            _ => None,
        }
    }

    /// What call reference `ri` of file `f` calls, with the overload its
    /// arguments are for: a callable, or the one constructor that takes them.
    fn call_target(&self, f: usize, ri: usize) -> Option<(DefRef, Confidence)> {
        if let Some((known, _)) =
            self.call_targets.borrow().get(&(f, ri)).filter(|(_, at)| self.trace.valid(*at))
        {
            return *known;
        }
        // (a call that comes back to itself has no answer)
        self.call_targets.borrow_mut().insert((f, ri), (None, trace::ALWAYS));
        let at = self.trace.epoch();
        let r = &self.files[f].refs[ri];
        let d = r.from_def;
        let saved = self.suspend();
        *self.calling.borrow_mut() = true;
        *self.recv.borrow_mut() = r.recv.map(|i| (f, i));
        *self.cur.borrow_mut() = Some((f, ri));
        *self.args.borrow_mut() = r.args;
        *self.self_arg.borrow_mut() = r.self_arg;
        let found = match &r.rare().implicit {
            Some(place) => self.implicit_member(f, d, r, place),
            None => self.resolve_path(f, d, &r.path, false),
        };
        let out = match found {
            Some((Target::Def(m), conf)) if self.def(m).kind.is_callable() => {
                let picked = self.pick_overload(f, d, m, r);
                let conf = if picked.len() > 1 { Confidence::Inferred } else { conf };
                Some((picked[0], conf))
            }
            // a construction: the one constructor that can take the call
            Some((Target::Def(t), conf)) if self.def(t).kind.is_class_like() => {
                let fitting: Vec<DefRef> = self
                    .constructors(t)
                    .into_iter()
                    .filter(|c| self.fit(f, d, *c, r).is_some())
                    .collect();
                match fitting.as_slice() {
                    [one] => Some((*one, conf)),
                    _ => None,
                }
            }
            _ => None,
        };
        self.restore(saved);
        self.call_targets.borrow_mut().insert((f, ri), (out, at));
        out
    }

    /// A Swift implicit member (`.status(301)`, the path `[IMPLICIT, name]`):
    /// the static member of that name on the type its place asks for — the
    /// parameter it is an argument for, the type its declaration writes, or
    /// the result of the function it is returned from. No type, no edge.
    fn implicit_member(
        &self,
        f: usize,
        d: Option<usize>,
        r: &RefFact,
        place: &crate::facts::Implicit,
    ) -> Option<(Target, Confidence)> {
        use crate::facts::Implicit;
        let name = r.path.get(1)?;
        // the type the place asks for, as a project type, or as the name of a
        // library type it writes
        let (ty, written, conf): (Option<DefRef>, Option<String>, Confidence) = match place {
            Implicit::Arg { call, index, label } => match self.call_target(f, *call as usize) {
                Some((callee, conf)) => {
                    let plist = &self.def(callee).plist;
                    let param = match label {
                        Some(l) => plist.iter().find(|p| p.name == *l)?,
                        None => {
                            let unlabeled = |p: &&crate::facts::ParamFact| p.name == "_";
                            plist.get(usize::from(*index)).filter(unlabeled).or_else(|| {
                                let mut all = plist.iter().filter(unlabeled);
                                match (all.next(), all.next()) {
                                    (Some(one), None) => Some(one),
                                    _ => None,
                                }
                            })?
                        }
                    };
                    (self.param_type(callee, &param.ty), param.ty.last().cloned(), conf)
                }
                None => {
                    // `Endpoint(path: .delay(…))`, a struct that declares no
                    // `init`: its memberwise one takes the stored property
                    // the label names
                    let label = label.as_ref()?;
                    let r2 = &self.files[f].refs[*call as usize];
                    let saved = self.suspend();
                    let t = self.type_of_path(f, r2.from_def, &r2.path, false);
                    self.restore(saved);
                    let t = t.filter(|t| {
                        self.def(*t).kind.is_class_like() && self.constructors(*t).is_empty()
                    })?;
                    let field = self
                        .members(t, label)
                        .into_iter()
                        .find(|m| self.def(*m).kind.is_state())?;
                    (self.held_type(field), self.written_field_type(field), Confidence::Extracted)
                }
            },
            Implicit::Typed(path) => {
                (self.type_of_path(f, d, path, true), path.last().cloned(), Confidence::Extracted)
            }
            Implicit::Value(path) => {
                let saved = self.suspend();
                let t = self.type_of_path(f, d, path, false);
                self.restore(saved);
                (t, None, Confidence::Extracted)
            }
            Implicit::Return => {
                let defs = &self.files.decl(f).defs();
                let mut cur = d;
                loop {
                    let x = cur?;
                    // `static let x: HTTPHeader = { … return .acceptEncoding(…) }()`:
                    // the closure that initializes a property returns its type
                    if defs[x].kind.is_state() {
                        let p = (f, x);
                        break (
                            self.held_type(p),
                            self.written_field_type(p),
                            Confidence::Extracted,
                        );
                    }
                    if defs[x].kind.is_callable() {
                        let (t, declared) = self.return_type((f, x))?;
                        if !declared || defs[x].sealed {
                            return None;
                        }
                        break (Some(t), None, Confidence::Extracted);
                    }
                    cur = defs[x].parent;
                }
            }
        };
        match ty.filter(|t| self.def(*t).kind.is_class_like()) {
            Some(ty) => self.class_member(ty, name, 4).map(|m| (Target::Def(m), conf)),
            // a library type: a static member an extension of it adds
            // (`.streamCompletionQueue(forRequestID:)` for a `DispatchQueue`)
            None => {
                let written = written?;
                let bare = written.split('<').next()?.trim_end_matches('?').to_string();
                let mut cands = self.by_name.get(name.as_str())?.iter().copied().filter(|c| {
                    self.family[c.0] == Some(Family::Swift)
                        && self.extended_type(*c).is_some_and(|t| t == bare)
                });
                match (cands.next(), cands.next()) {
                    (Some(one), None) => Some((Target::Def(one), conf)),
                    _ => None,
                }
            }
        }
    }

    /// Why a call has no edge, when its name is the one callable of that name
    /// in the project (so an edge was plausible): the row
    /// `benchmarks/unresolved.py` counts. `None` for a name the project does
    /// not define, or defines more than once.
    fn explain_unresolved(&self, f: usize, d: Option<usize>, r: &RefFact) -> Option<Value> {
        let name = r.path.last().filter(|s| !s.starts_with('[') && *s != "()")?;
        let fam = self.family[f]?;
        // (an RSpec `let` is a bare name of its block: no member of anything)
        let member_call = r.path.len() >= 2;
        let mut cands = self.by_name.get(name.as_str())?.iter().copied().filter(|c| {
            self.def(*c).kind.is_callable()
                && self.family[c.0] == Some(fam)
                && self.node_id(*c).is_some()
                && !(member_call && self.def(*c).rare().scope_lines.is_some())
        });
        let (c, None) = (cands.next()?, cands.next()) else { return None };
        let marker = r.path.iter().any(|s| s.starts_with('['));
        let head = r.path[0].as_str();
        let bare = head.split('@').next().unwrap_or(head);
        // (a PHP `$x` is a local under its bare name)
        let lhead = head.trim_start_matches('$');
        let lbare = bare.trim_start_matches('$');
        let reason = if r.path.len() == 1 {
            "bare name: not in scope".to_string()
        } else if head == "self" {
            "self: no such member on the type around".to_string()
        } else if head == "super" {
            "super: no such member on a base".to_string()
        } else if head == crate::refs::IMPLICIT {
            "implicit member: its place gives no type".to_string()
        } else if head == "()" {
            "receiver the walk cannot name".to_string()
        } else if self.is_local_name(f, d, lhead) || self.is_local_name(f, d, lbare) {
            if self.is_untyped_local(f, d, lhead) {
                "untyped local or parameter".to_string()
            } else if self.is_external_local(f, d, lhead) {
                "local of a library type".to_string()
            } else {
                match self.local_type(f, d, lhead) {
                    Some((t, _)) if r.path.len() == 2 => {
                        format!("typed local: no such member on its type ({:?})", self.def(t).kind)
                    }
                    Some(_) => "typed local: a step of the path names nothing".to_string(),
                    None => "local the walk cannot type".to_string(),
                }
            }
        } else if head.contains('@') {
            "closure parameter outside any definition".to_string()
        } else {
            match self.resolve_path(f, d, &r.path[..1], true) {
                Some((Target::Def(t), _)) if self.def(t).kind.is_class_like() => {
                    "type: no such member".to_string()
                }
                Some((Target::Def(t), _)) if self.def(t).kind.is_state() => {
                    "field or variable: its type names nothing".to_string()
                }
                Some((Target::Def(_), _)) => "function: its result names nothing".to_string(),
                Some((Target::Ext(..), _)) => "library name".to_string(),
                Some(_) => "module or namespace: no such name".to_string(),
                None => "head name not found".to_string(),
            }
        };
        let visible = c.0 == f
            || self.scopes[f].imported.contains(&c.0)
            || dir_of(self.files.decl(c.0).path()) == dir_of(self.files.decl(f).path());
        let cd = self.def(c);
        // a row that is most likely a library's name the project happens to
        // have one definition of, and why: not what the engine is missing
        let core = match fam {
            Family::Ecma => ECMA_CORE_METHODS,
            Family::CSharp => CSHARP_CORE_METHODS,
            Family::Ruby => RUBY_CORE_METHODS,
            Family::Swift => SWIFT_CORE_METHODS,
            Family::Rust => RUST_CORE_METHODS,
            Family::C => CPP_CORE_METHODS,
            _ => &[],
        };
        let lower = name.to_lowercase();
        // a capital head that names nothing of the project and no local:
        // a library's type or global (`Date.now()`, `Assert.NotNull(x)`)
        let bare_head = head.split('@').next().unwrap_or(head);
        let outside_head = r.path.len() >= 2
            && reason == "head name not found"
            && bare_head.chars().next().is_some_and(|c| c.is_uppercase())
            && !self.by_name.contains_key(bare_head)
            && !self.is_local_name(f, d, bare_head);
        // C, C++: `std::…` is the library's, even where the project opens
        // `namespace std { }` to add a specialization
        let std_head = fam == Family::C && bare_head == "std" && r.path.len() >= 2;
        // a field or variable declared with a `std::` type
        let std_field = || {
            let held = self.resolve_path(f, d, &r.path[..1], true);
            matches!(held, Some((Target::Def(t), _)) if self.def(t).written_head.as_deref() == Some("std"))
        };
        let std_held = fam == Family::C
            && (self.local_written_head(f, d, bare_head) == Some("std")
                || (reason == "field or variable: its type names nothing" && std_field()));
        let test = |i: usize, def: &Def| {
            def.is_test || crate::community::is_test_path(self.files.decl(i).path())
        };
        let self_field_assigned = self.files[f].refs.iter().any(|x| {
            x.kind == RefKind::Write
                && x.path.len() == 2
                && x.path[0] == "self"
                && x.path[1] == *name
        });
        let holds_library_value = || match self.resolve_path(f, d, &r.path[..1], true) {
            Some((Target::Def(v), _)) if self.def(v).kind.is_state() => {
                let x = self.def(v);
                x.value_path.as_ref().and_then(|p| p.first()).is_some_and(|h| {
                    matches!(self.resolve_name(v.0, x.parent, h), Some(Target::Ext(..)))
                })
            }
            _ => false,
        };
        // the longest start of the path that names something: a library's
        // name, or a field, variable or function whose written type is one
        // (`$this->request->getBody()`, `RequestInterface $request`). What
        // hangs off it is the library's, unless the one definition is an
        // extension written for such a type.
        // (a C# method with no type around is one a `#if` inside an
        // expression cost its class: it may be an extension all the same)
        let extension = cd.rare().receiver.is_some()
            || self.extended_type(c).is_some()
            || (fam == Family::CSharp && cd.parent.is_none());
        // a name of the project between the head and the name called: the
        // path may come back into the project (`trust.af.evaluate()`)
        let comes_back = r.path.len() > 2
            && r.path[1..r.path.len() - 1].iter().any(|s| self.by_name.contains_key(s.as_str()));
        let library_step = || {
            if r.path.len() < 2 || extension {
                return false;
            }
            if self.is_outside_local(f, d, lhead) && self.local_type(f, d, lhead).is_none() {
                return !comes_back;
            }
            for k in (1..r.path.len()).rev() {
                let last = r.path[k - 1].as_str();
                if last == "()" || last.starts_with('[') {
                    continue;
                }
                match self.resolve_path(f, d, &r.path[..k], true) {
                    Some((Target::Ext(..), _)) => return true,
                    Some((Target::Def(x), _)) => return self.library_typed(x),
                    Some(_) => return false,
                    None => {}
                }
            }
            false
        };
        // where a method is not in scope by its bare name, a bare call is a
        // function's (PHP `\rewind($h)` beside a `rewind()` method, a Go
        // `h := func…` beside a method `h`)
        // (PHP `\\rewind(…)`, fully qualified, is as bare: the global function)
        let bare = r.path.len() == 1 || (r.path.len() == 2 && r.path[0] == "\\");
        let bare_is_no_method = bare
            && !fam.implicit_this()
            && cd.parent.is_some_and(|p| self.def((c.0, p)).kind.is_class_like());
        // a `let` of another block of this file: the name here is a local of
        // the block it is used in
        let let_elsewhere = r.path.len() == 1 && c.0 == f && cd.rare().scope_lines.is_some();
        let library_like = if reason == "library name"
            || reason == "local of a library type"
            || std_held
            || library_step()
        {
            Some("the receiver is a library's")
        } else if r.path.len() >= 2 && self.attrs.contains(&(fam, name.to_string())) {
            // (`env.status` beside `Env = Options.new(:status, …)`, `conn.adapter`
            // beside `def_delegators :builder, :adapter`: the receiver may be
            // the type that declares it with no `def`, typed or not — a
            // typed one that lacks the `def` has the attribute, or nothing)
            Some("a type declares an attribute of the name")
        } else if bare_is_no_method {
            Some("a bare name is no method here")
        } else if let_elsewhere {
            Some("the one definition is a let of another block")
        } else if outside_head || std_head {
            Some("the head is a library's type or global")
        } else if core.contains(&name.as_str())
            || COMMON_METHODS.iter().any(|m| m.to_lowercase() == lower)
            || self.builtin(f, name)
        {
            Some("a name the language's own types answer to")
        } else if c.0 != f
            && test(c.0, cd)
            && !crate::community::is_test_path(self.files.decl(f).path())
        {
            Some("the one definition is test code, the call is not")
        } else if matches!(head, "self" | "super")
            && r.path.len() == 2
            && self.class_of(f, d).is_some_and(|t| self.has_outside_base(t))
        {
            // (`$this->fail()` in a PHPUnit test, `self.assertEqual()`)
            Some("the type around has a base the project does not define")
        } else if r.path.len() >= 2
            && UNTYPED_RECEIVER_REASONS.contains(&reason.as_str())
            && cd.parent.is_some()
            // (a member extension function is the project's own)
            && cd.rare().receiver.is_none()
            && self.class_of(c.0, Some(c.1)).is_some_and(|t| self.implements_library_type(t))
        {
            // (`$request->getUri()` on an untyped parameter: the project's
            // one `getUri` is a `RequestInterface` implementation, and the
            // receiver may be any other)
            Some("the one definition implements a library type's member")
        } else if r.path.len() == 1
            && self.is_local_name(f, d, head)
            // (not the function the local is itself: `const updateTheme =
            // useCallback(…)` declared in the caller is the candidate)
            && !(c.0 == f && cd.parent.is_some() && cd.parent == d)
        {
            // (`done(err)`: what the caller was handed, a callback)
            Some("the name is a local or parameter of the caller")
        } else if vendored_path(self.files.decl(c.0).path()) {
            Some("the one definition is in vendored or minified code")
        } else if fam == Family::Ecma && head == "self" && r.path.len() == 2 && self_field_assigned
        {
            // (`this.engine(…)` after `this.engine = opts.engines[ext]`)
            Some("the member is a field assigned a value, not a method")
        } else if fam == Family::Ecma
            && head == "self"
            && r.path.len() >= 3
            && self.files.iter().any(|g| g.runtime_props.contains(&r.path[1]))
        {
            // (`this.router.route()`, `router` from `Object.defineProperty`)
            Some("the receiver is a property defined at run time")
        } else if fam == Family::Ecma && holds_library_value() {
            // (`const app = express(); app.listen(…)`)
            Some("the receiver holds a library's value")
        } else if fam == Family::Ecma && self.attached_to_request(f, d, &r.path) {
            Some("the receiver is a property middleware attaches to a request")
        } else if fam == Family::Ecma
            && matches!(bare_head, "req" | "request" | "res" | "response")
            && (head.contains('@') || self.is_untyped_local(f, d, head))
            && !self.builds_framework_object()
        {
            // (`req.logout()`: passport's, on the framework's request)
            Some("the receiver is what a framework hands the function")
        } else {
            None
        };
        Some(json!({
            "file": self.files.decl(f).path(),
            "line": r.line,
            "language": self.files.decl(f).lang().map(|l| l.name()),
            "path": r.path.join("."),
            "name": name,
            "in_definition": d.is_some_and(|x| !self.files.decl(f).defs()[x].block),
            "markers": marker,
            "reason": reason,
            "candidate": {
                "file": self.files.decl(c.0).path(),
                "qualname": cd.qualname,
                "extension": cd.rare().receiver.is_some() || self.extended_type(c).is_some(),
                "member": cd.parent.is_some(),
            },
            "candidate_visible": visible,
            "library_like": library_like,
        }))
    }

    /// Whether the path being resolved is written where a type is: a
    /// declaration's type, a construction, a base.
    fn naming_type(&self) -> bool {
        *self.types_only.borrow()
            || matches!(
                *self.ref_kind.borrow(),
                Some(
                    RefKind::Type
                        | RefKind::New
                        | RefKind::Inherits
                        | RefKind::Implements
                        | RefKind::Base
                )
            )
    }

    /// Whether the path being walked is a call to link (not a local's value
    /// being typed).
    fn linking_call(&self) -> bool {
        *self.calling.borrow() && !*self.typing_value.borrow()
    }

    /// Whether member `name` of type `c` (found as `found`, or a field
    /// assigned in a method) holds its value in a sealed wrapper.
    fn member_sealed(&self, c: DefRef, name: &str, found: Option<&Target>) -> bool {
        if let Some(Target::Def(p)) = found {
            return self.def(*p).sealed;
        }
        match self.fields.get(&c).and_then(|m| m.get(name)) {
            Some(&(fi, li)) => self.local_at(fi, li).sealed,
            None => self.bases(c).into_iter().any(|b| {
                self.fields
                    .get(&b)
                    .and_then(|m| m.get(name))
                    .is_some_and(|&(fi, li)| self.local_at(fi, li).sealed)
            }),
        }
    }

    /// Whether a local or parameter holds a sealed wrapper: declared as one,
    /// or assigned a call of a function that returns one and not opened
    /// there (`let r = load();`, not `let r = load()?;`).
    fn local_sealed(&self, f: usize, d: Option<usize>, name: &str) -> bool {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            if let Some(&li) = self.local_index(&(f, x, name)) {
                let l = &self.local_at(f, li);
                if l.declared || l.sealed {
                    return l.sealed;
                }
                if l.path.is_empty() || l.path.last().is_some_and(|s| s == crate::refs::OPENED) {
                    return false;
                }
                if let Some((known, _)) = self
                    .sealed_locals
                    .borrow()
                    .get(&(f, li))
                    .filter(|(_, at)| self.trace.valid(*at))
                {
                    return *known;
                }
                // (worked out from the top it is the local's own answer and
                // kept, as `local_type` keeps a type)
                let whole = self.typing.borrow().is_empty() && *self.depth.borrow() == 0;
                if *self.depth.borrow() > 3 || !self.typing.borrow_mut().insert((f, li)) {
                    return false;
                }
                let at = self.trace.epoch();
                *self.depth.borrow_mut() += 1;
                let recv = self.recv.replace(None);
                let types = self.types_only.replace(false);
                let value = self.resolve_path(f, Some(x), &l.path, true);
                *self.types_only.borrow_mut() = types;
                *self.recv.borrow_mut() = recv;
                *self.depth.borrow_mut() -= 1;
                self.typing.borrow_mut().remove(&(f, li));
                let sealed = matches!(value, Some((Target::Def(c), _))
                    if self.def(c).kind.is_callable() && self.def(c).sealed);
                if whole {
                    self.sealed_locals.borrow_mut().insert((f, li), (sealed, at));
                }
                return sealed;
            }
            cur = defs[x].parent;
        }
        false
    }

    /// The type of the keys of the map definition `p` is declared as or
    /// returns.
    fn def_key(&self, p: DefRef) -> Option<DefRef> {
        let def = self.def(p);
        self.type_of_path(p.0, def.parent, def.rare().key.as_ref()?, true)
            .filter(|t| self.def(*t).kind.is_class_like())
    }

    /// The type of the keys of the map a local or parameter is declared as.
    fn local_key(&self, f: usize, d: Option<usize>, name: &str) -> Option<DefRef> {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            if let Some(&li) = self.local_index(&(f, x, name)) {
                let l = &self.local_at(f, li);
                let key = l.rare().key.clone().or_else(|| {
                    defs[x].plist.iter().find(|p| p.name == *name).and_then(|p| p.key.clone())
                })?;
                return self
                    .type_of_path(f, Some(x), &key, true)
                    .filter(|t| self.def(*t).kind.is_class_like());
            }
            cur = defs[x].parent;
        }
        None
    }

    /// The type a Rust closure held by a local returns when called.
    fn local_call_result(&self, f: usize, d: Option<usize>, name: &str) -> Option<DefRef> {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        let (x, li) = loop {
            let x = cur?;
            if let Some(&li) = self.local_index(&(f, x, name)) {
                break (x, li);
            }
            cur = defs[x].parent;
        };
        let path = self.local_at(f, li).rare().call_result.as_ref()?;
        let target = self.type_of_path(f, Some(x), path, true)?;
        if self.def(target).kind.is_callable() {
            self.return_type(target).map(|(t, _)| t)
        } else {
            self.is_type_like(target).then_some(target)
        }
    }

    /// The function a local holds when it is a part of a callable's tuple
    /// that names one (`const [text, copy] = useCopy()`).
    fn local_function(&self, f: usize, d: Option<usize>, name: &str) -> Option<DefRef> {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        let (x, li) = loop {
            let x = cur?;
            if let Some(&li) = self.local_index(&(f, x, name)) {
                break (x, li);
            }
            cur = defs[x].parent;
        };
        let l = &self.local_at(f, li);
        // (`const [text, copy] = useCopy()`, `const { show } = useToast()`)
        let part = l.path.last().is_some_and(|s| crate::refs::tuple_index(s).is_some());
        let member = l.path.len() >= 3 && l.path[l.path.len() - 2] == "()";
        // (JS `const { make } = Repo`, `const f = obj.find`: the member)
        // (Lua `local alias = real`, `local f = M.f`: the name or field the
        // local holds, a function being a value, §2.1)
        let taken = (self.family[f] == Some(Family::Ecma)
            && l.path.len() >= 2
            && l.path.iter().all(|s| !s.starts_with('[') && s != "()"))
            || (self.family[f] == Some(Family::Lua) && !l.path.is_empty());
        if l.declared || !(part || member || taken) {
            return None;
        }
        if !self.typing.borrow_mut().insert((f, li)) {
            return None;
        }
        let recv = self.recv.replace(None);
        let calling = self.calling.replace(false);
        let found = self.resolve_path(f, Some(x), &l.path, true);
        *self.calling.borrow_mut() = calling;
        *self.recv.borrow_mut() = recv;
        self.typing.borrow_mut().remove(&(f, li));
        match found {
            Some((Target::Def(fun), _)) if self.def(fun).kind.is_callable() => Some(fun),
            _ => None,
        }
    }

    /// Whether a local or parameter is declared as a map.
    fn local_keyed(&self, f: usize, d: Option<usize>, name: &str) -> bool {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            if let Some(&li) = self.local_index(&(f, x, name)) {
                return self.local_at(f, li).keyed
                    || defs[x].plist.iter().any(|p| p.name == *name && p.keyed);
            }
            cur = defs[x].parent;
        }
        false
    }

    /// The element type of a local or parameter declared as a collection
    /// (or another name for one).
    fn local_elem(&self, f: usize, d: Option<usize>, name: &str) -> Option<(DefRef, Confidence)> {
        if !self.is_local_name(f, d, name) {
            return None;
        }
        self.elem_of(f, d, std::slice::from_ref(&name.to_string()))
    }

    fn walk(&self, t: Target, rest: &[String], conf: Confidence) -> Option<(Target, Confidence)> {
        Some((self.walk_target(t, rest)?, conf))
    }

    fn walk_target(&self, mut t: Target, rest: &[String]) -> Option<Target> {
        // (Java: a field named with more after it is what it holds)
        let java_held = |t: Target| match t {
            Target::Def(r)
                if self.def(r).kind.is_state()
                    && self.files.decl(r.0).lang() == Some(Lang::Java) =>
            {
                self.held_type(r).map(Target::Def)
            }
            _ => Some(t),
        };
        if !rest.is_empty() {
            t = java_held(t)?;
        }
        for (i, seg) in rest.iter().enumerate() {
            // Invoking a value of a declared C# delegate type yields that
            // delegate's return type (`Maker mk; mk().Weigh()`).
            if seg == "()" {
                if let Target::Def(r) = t {
                    if self.family[r.0] == Some(Family::CSharp)
                        && self.def(r).kind == DefKind::TypeAlias
                    {
                        t = Target::Def(self.return_type(r)?.0);
                        continue;
                    }
                    // Kotlin `lib.Outer.Inner().find()`: what a class makes is
                    // one of it, what a function gives its result
                    if self.files.decl(r.0).lang() == Some(Lang::Kotlin) {
                        let k = self.def(r).kind;
                        if k.is_class_like() {
                            continue;
                        }
                        if k.is_callable() {
                            t = Target::Def(self.return_type(r)?.0);
                            continue;
                        }
                    }
                }
            }
            t = self.member(&t, seg, 3)?;
            // Java `lib.Consts.MAIN.go()` (JLS 6.5.2)
            if i + 1 < rest.len() {
                t = java_held(t)?;
            }
        }
        Some(t)
    }

    /// A fully qualified path written out: `a.b.C.m` (JVM, C#), `ns::f` (C++),
    /// `Shop::Cart` (Ruby), `B\\Foo` relative to the current PHP namespace.
    fn qualified(
        &self,
        f: usize,
        d: Option<usize>,
        path: &[String],
    ) -> Option<(Target, Confidence)> {
        let fam = self.family[f]?;
        let joined = |p: &[String]| p.join(".");
        let mut prefixes: Vec<String> = Vec::new();
        if let Some(pkg) = &self.files.decl(f).package() {
            let pkg = pkg.replace('\\', ".");
            prefixes.push(format!("{pkg}."));
            // C#: a name is looked up in every namespace around the file's
            // (`Users.UserHelpers` from `App.Features.Articles` is
            // `App.Features.Users.UserHelpers`)
            if fam == Family::CSharp {
                let mut parts: Vec<&str> = pkg.split('.').collect();
                while parts.len() > 1 {
                    parts.pop();
                    prefixes.push(format!("{}.", parts.join(".")));
                }
            }
        }
        // the namespaces / modules lexically around the use (C#, C++, Ruby)
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            if matches!(defs[x].kind, DefKind::Namespace | DefKind::Module)
                || (fam == Family::Ruby && defs[x].kind.is_class_like())
            {
                prefixes.push(format!("{}.", defs[x].qualname.replace("::", ".")));
            }
            cur = defs[x].parent;
        }
        prefixes.push(String::new());
        for k in (1..=path.len()).rev() {
            let head = joined(&path[..k]);
            for pre in &prefixes {
                let key = format!("{pre}{head}");
                // (where names live in packages, `fqn` holds them all: a
                // name of another package is not one written without it.
                // Not C#, whose project files import namespaces for every
                // source: `<Using Include="…"/>`)
                let packaged = matches!(fam, Family::Jvm | Family::Php);
                let found = self
                    .fqn
                    .get(&key)
                    .or_else(|| self.by_qual.get(&key).filter(|_| !packaged))
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|r| self.family[r.0] == Some(fam))
                    .filter(|r| fam != Family::Rust || self.rust_module_in_sight(f, d, *r))
                    // (Rust: a crate's names are its own)
                    // (… or what the file imports by that name from a crate
                    // the engine cannot follow: `use grep::printer::ColorSpecs`
                    // through a facade crate)
                    .filter(|r| {
                        fam != Family::Rust
                            || self.crate_of(r.0) == self.crate_of(f)
                            || self.imports_name(f, &path[0])
                    })
                    // (Rust: a qualname holds no module path, so a bare one
                    // matches an item of every module of the crate; an item of
                    // another module is in scope only through a `use`, the
                    // file's own or a glob's: `Result` in `lib.rs` is the
                    // prelude's, not `http::Result`)
                    // (Python too: a module's names are its own, its imports'
                    // and the builtins, Reference 4.2.2; a qualname holds no
                    // module path either)
                    .filter(|r| {
                        !matches!(fam, Family::Rust | Family::Python)
                            || !pre.is_empty()
                            || r.0 == f
                            || self.scopes[f].imported.contains(&r.0)
                            || self.imports_name(f, &path[0])
                    })
                    // An inaccessible name of a glob is still that name's
                    // binding: it cannot be replaced by a project-wide guess.
                    .filter(|r| {
                        fam != Family::Rust
                            || k != 1
                            || !pre.is_empty()
                            || (r.0 == f && self.def(*r).parent.is_none())
                            || !self.rust_private_glob_blocks(f, d, &path[0])
                    })
                    // PHP: a global class is no name of a namespaced file
                    // written bare (only functions and constants fall back)
                    .filter(|r| {
                        !(fam == Family::Php
                            && k == 1
                            && pre.is_empty()
                            && self.files.decl(f).package().is_some()
                            && self.files.decl(r.0).package().is_none()
                            && self.def(*r).kind.is_class_like())
                    })
                    // JS / TS: a module's declarations are its own (an
                    // import names what another module exports, the scopes'
                    // work); only a script's top level is global
                    .filter(|r| {
                        fam != Family::Ecma
                            || !pre.is_empty()
                            || r.0 == f
                            || !self.ecma_module(r.0)
                            || self.def(*r).global
                            || self.imports_name(f, &path[0])
                    })
                    // Ruby: a method at another file's top level is there
                    // only for the files that require it
                    .filter(|r| {
                        fam != Family::Ruby
                            || !pre.is_empty()
                            || r.0 == f
                            || !self.def(*r).kind.is_callable()
                            || self.scopes[f].imported.contains(&r.0)
                    });
                // (C, C++: of the definitions of one qualified name, the
                // file's own, then those of the files it includes)
                let mut found: Vec<DefRef> = found.collect();
                if fam == Family::C && found.len() > 1 {
                    let own: Vec<DefRef> = found.iter().copied().filter(|r| r.0 == f).collect();
                    let seen: Vec<DefRef> = found
                        .iter()
                        .copied()
                        .filter(|r| self.scopes[f].imported.contains(&r.0))
                        .collect();
                    if !own.is_empty() {
                        found = own;
                    } else if !seen.is_empty() {
                        found = seen;
                    }
                }
                if let Some(r) = self.best(found) {
                    let t = self.walk_target(Target::Def(r), &path[k..])?;
                    return Some((t, Confidence::Extracted));
                }
                let namespace_prefix = self.namespaces.contains(&(fam, key.clone()))
                    || (fam == Family::C && !self.cpp_nested_inline_namespaces(&key).is_empty());
                if k < path.len() && namespace_prefix {
                    let t = self.walk_target(Target::Ns(key), &path[k..])?;
                    return Some((t, Confidence::Extracted));
                }
            }
        }
        None
    }

    /// One candidate out of several: those in files `f` imports, then those
    /// in its directory, then the one sharing the longest path prefix.
    fn narrow(&self, f: usize, cands: Vec<DefRef>) -> Option<(DefRef, bool)> {
        let mut c = cands;
        c.sort();
        c.dedup();
        match c.len() {
            0 => return None,
            1 => return Some((c[0], false)),
            _ => {}
        }
        // a prototype and its definition are one candidate
        let defs: Vec<DefRef> = c.iter().copied().filter(|r| !self.def(*r).decl_only).collect();
        if defs.len() == 1 {
            return Some((defs[0], false));
        }
        let via: Vec<DefRef> = match self.scopes.get(f) {
            Some(s) => c.iter().copied().filter(|r| s.imported.contains(&r.0)).collect(),
            None => Vec::new(),
        };
        if via.len() == 1 {
            return Some((via[0], true));
        }
        let here = dir_of(self.files.decl(f).path());
        let same: Vec<DefRef> =
            c.iter().copied().filter(|r| dir_of(self.files.decl(r.0).path()) == here).collect();
        if same.len() == 1 {
            return Some((same[0], false));
        }
        let common = |r: &DefRef| {
            let a = self.files.decl(f).path().split('/').collect::<Vec<_>>();
            let b = self.files.decl(r.0).path().split('/').collect::<Vec<_>>();
            a.iter().zip(&b).take_while(|(x, y)| x == y).count()
        };
        let best = c.iter().map(common).max()?;
        let top: Vec<DefRef> = c.iter().copied().filter(|r| common(r) == best).collect();
        (top.len() == 1).then(|| (top[0], false))
    }

    fn builtin(&self, f: usize, name: &str) -> bool {
        self.files.decl(f).lang().is_some_and(|l| l.module().builtins().contains(&name))
    }

    /// Whether a JS / TS file is a module (it imports or exports something,
    /// ES or CommonJS): its top-level declarations are its own, where a
    /// script's are global. (A file whose only exports are `export`
    /// declarations, with no import, reads as a script: the facts do not
    /// list such exports.)
    /// The files that define `name` at their top level.
    fn top_files_of(&self, name: &str) -> Vec<usize> {
        self.top_files.get(name).cloned().unwrap_or_default()
    }

    /// The definitions `name` names at the top level of file `g`.
    fn top_named(&self, g: usize, name: &str) -> Vec<usize> {
        self.top[g].get(name).cloned().unwrap_or_default()
    }

    fn ecma_module(&self, g: usize) -> bool {
        let d = self.files.decl(g);
        !d.imports().is_empty() || !d.exports().is_empty()
    }

    /// Whether an import of file `f` binds `name`, resolved or not.
    fn imports_name(&self, f: usize, name: &str) -> bool {
        self.scopes[f].bindings.contains_key(name)
            || self.files.decl(f).imports().iter().any(|imp| {
                imp.alias.as_deref() == Some(name)
                    || imp.names.iter().any(|(n, a)| a.as_deref().unwrap_or(n) == name)
                    || imp.module.rsplit("::").next() == Some(name)
            })
    }

    /// The directory of the Cargo package file `f` belongs to: the deepest
    /// one above it that a manifest names (empty: none, or the root's).
    fn crate_of(&self, f: usize) -> &str {
        let path = self.files.decl(f).path().as_str();
        self.modsys
            .rs_crates_in
            .values()
            .map(|src| src.strip_suffix("src").unwrap_or(src).trim_end_matches('/'))
            .filter(|dir| dir.is_empty() || path.starts_with(&format!("{dir}/")))
            .max_by_key(|dir| dir.len())
            .unwrap_or("")
    }

    /// Whether a guess by name alone may name `r` from file `f`: where names
    /// live in packages (JVM, PHP), only one of the file's own package or of
    /// none, and no type nested in a type of another file.
    fn in_reach_by_name(&self, f: usize, r: DefRef) -> bool {
        // (Rust: a name of another crate is in reach only through a `use`)
        if self.family[f] == Some(Family::Rust) {
            return self.crate_of(f) == self.crate_of(r.0)
                || self.imports_name(f, &self.def(r).name);
        }
        // (Python: a bare name is the module's, an import's or a builtin; a
        // definition of a module the file does not import is none of them)
        if self.family[f] == Some(Family::Python) {
            return r.0 == f
                || self.scopes[f].imported.contains(&r.0)
                || self.imports_name(f, &self.def(r).name);
        }
        // (Ruby: a bare constant is the lexical scope's, its ancestors' or the
        // top level's. A bare call is a method of self: a class or module's
        // member is no bare name outside it, which the scopes have looked in.
        // Only a definition written at the top level can be guessed by name.)
        if self.family[f] == Some(Family::Ruby) {
            return self.def(r).parent.is_none();
        }
        // (JS / TS: a declaration of another module is no global; a script's
        // top level is)
        if self.family[f] == Some(Family::Ecma) {
            return r.0 == f
                || !self.ecma_module(r.0)
                || self.def(r).global
                || self.imports_name(f, &self.def(r).name);
        }
        if !matches!(self.family[f], Some(Family::Jvm | Family::Php)) {
            return true;
        }
        let theirs = &self.files.decl(r.0).package();
        let nested = self.def(r).parent.is_some_and(|p| self.def((r.0, p)).kind.is_class_like());
        // (PHP: only a function or a constant falls back from a namespace to
        // the global one; a class name does not, spec 18-namespaces.md)
        let global_ok = theirs.is_none()
            && !(self.family[f] == Some(Family::Php)
                && self.files.decl(f).package().is_some()
                && self.def(r).kind.is_class_like());
        (global_ok || *theirs == self.files.decl(f).package()) && !(nested && r.0 != f)
    }

    /// A bare name defined nowhere in reach: a project-wide unique function or
    /// type of the same family.
    fn fallback_name(&self, f: usize, d: Option<usize>, name: &str) -> Option<DefRef> {
        if self.builtin(f, name) {
            return None;
        }
        let fam = self.family[f];
        let free = !fam.is_some_and(|x| x.implicit_this());
        let cands: Vec<DefRef> = self
            .by_name
            .get(name)?
            .iter()
            .copied()
            .filter(|r| self.family[r.0] == fam)
            .filter(|r| {
                fam != Some(Family::Rust)
                    || !RUST_PRELUDE_TYPES.contains(&name)
                    || self.rust_module_in_sight(f, d, *r)
            })
            .filter(|r| {
                let item = self.def(*r);
                (item.kind.is_callable() || item.kind.is_class_like())
                    && !(free && item.kind == DefKind::Method)
                    && item.rare().scope_lines.is_none()
            })
            // where names live in packages, a name of another package is
            // not in reach without an import (which the scopes have read),
            // nor is a type nested in a type of another file. (Not C#: a
            // project file can import a namespace for every source, `<Using
            // Include="…"/>`, which nothing here reads.)
            .filter(|r| self.in_reach_by_name(f, *r))
            .collect();
        self.narrow(f, cands).map(|(r, _)| r)
    }

    /// A method called on a receiver the walk cannot type: an extension of
    /// that name the caller can see, else a method only one type has.
    fn unknown_receiver(
        &self,
        f: usize,
        name: &str,
        on: Option<&str>,
    ) -> Option<(Target, Confidence)> {
        self.extension_method(f, name, on).or_else(|| {
            self.fallback_method(f, name).map(|r| (Target::Def(r), Confidence::Inferred))
        })
    }

    /// The one PHP class whose written base is `Authenticatable`
    /// (`Illuminate\Foundation\Auth\User as Authenticatable`): what
    /// Laravel's `auth()->user()` gives.
    fn authenticatable_model(&self) -> Option<DefRef> {
        let mut found = None;
        for &(fi, d) in self.php_bases.get("Authenticatable").into_iter().flatten() {
            if found.is_some_and(|x| x != (fi, d)) {
                return None;
            }
            found = Some((fi, d));
        }
        found.filter(|c| self.def(*c).kind.is_class_like())
    }

    /// The field a Lombok accessor reads or writes: `getTags` / `isActive` /
    /// `setTags` of a type (or a base) annotated `@Data`, `@Value`, `@Getter`
    /// or `@Setter`, or whose field of that name is.
    fn lombok_field(&self, c: DefRef, name: &str) -> Option<DefRef> {
        if self.files.decl(c.0).lang() != Some(crate::lang::Lang::Java) {
            return None;
        }
        let (prop, setter) = if let Some(p) = name.strip_prefix("get") {
            (p, false)
        } else if let Some(p) = name.strip_prefix("is") {
            (p, false)
        } else {
            (name.strip_prefix("set")?, true)
        };
        let mut chars = prop.chars();
        let first = chars.next().filter(|c| c.is_uppercase())?;
        let field: String = first.to_lowercase().chain(chars).collect();
        let marked = |d: DefRef, words: &[&str]| {
            self.files.decl(d.0).decl_refs().any(|r| {
                r.from_def == Some(d.1)
                    && r.kind == RefKind::Decorator
                    && r.path.last().is_some_and(|n| words.contains(&n.as_str()))
            })
        };
        let words: &[&str] =
            if setter { &["Data", "Setter"] } else { &["Data", "Value", "Getter"] };
        let mut types = vec![c];
        types.extend(self.bases(c));
        types.into_iter().find_map(|t| {
            let f = self.members(t, &field).into_iter().find(|m| self.def(*m).kind.is_state())?;
            (marked(t, words) || marked(f, words)).then_some(f)
        })
    }

    /// Swift `request.headers.update(…)` on a local of a library type (or
    /// of none the walk knows): `headers` is a property extensions add to
    /// library types; when every such property of the name holds the same
    /// project type, the walk goes on through it (`INFERRED`).
    fn extension_property_hop(
        &self,
        f: usize,
        rest: &[String],
        bases: bool,
        conf: Confidence,
    ) -> Option<(Target, Confidence)> {
        if self.family[f] != Some(Family::Swift) || rest.len() < 2 || bases {
            return None;
        }
        let name = rest.first().filter(|s| !s.starts_with('[') && *s != "()")?;
        let mut held: Option<DefRef> = None;
        for c in self.by_name.get(name.as_str())?.iter().copied() {
            // (a property an extension of a library type adds is the
            // extension's child; a method carries the type as its owner)
            let in_extension = self.def(c).parent.is_some_and(|p| {
                let e = self.def((c.0, p));
                e.kind == DefKind::Extension && self.type_named(c.0, &e.name).is_none()
            });
            if self.family[c.0] != Some(Family::Swift)
                || !self.def(c).kind.is_state()
                || !(in_extension || self.extended_type(c).is_some())
            {
                continue;
            }
            let t = self.held_type(c)?;
            if held.is_some_and(|h| h != t) {
                return None;
            }
            held = Some(t);
        }
        self.walk(Target::Def(held?), &rest[1..], conf.max(Confidence::Inferred))
    }

    /// The type of the `j`th parameter of the delegate the C# callable `c`'s
    /// `arg`th parameter is declared as (`Func<Repo, int> f`: `Repo` for
    /// `j` 0; a delegate the project declares: its own parameter), an
    /// extension's receiver not counted.
    fn csharp_lambda_param(&self, c: DefRef, arg: usize, j: usize) -> Option<DefRef> {
        // (of overloads, the ones whose delegate has such a parameter, when
        // they agree: `Apply(Func<int>)` beside `Apply(Func<Repo, int>)`)
        let mut found: Option<DefRef> = None;
        // (`new Parser(config => …)`: the constructors of the type built)
        let candidates =
            if self.def(c).kind.is_class_like() { self.constructors(c) } else { self.overloads(c) };
        for o in candidates {
            if let Some(t) = self.csharp_lambda_param_of(o, arg, j) {
                if found.is_some_and(|x| x != t) {
                    return None;
                }
                found = Some(t);
            }
        }
        found
    }

    /// The type of the `j`th parameter of the one abstract method of the Java
    /// functional interface `c` (JLS 9.8): its one method that is neither
    /// static nor private, a base interface's when it declares none.
    fn java_functional_param(&self, c: DefRef, j: usize) -> Option<DefRef> {
        if self.def(c).kind != DefKind::Interface {
            return None;
        }
        let mut at = vec![c];
        for _ in 0..4 {
            let mut abstract_methods: Vec<DefRef> = Vec::new();
            for i in &at {
                let own: Vec<usize> = self.children[i.0]
                    .get(&i.1)
                    .into_iter()
                    .flat_map(|m| m.values())
                    .flatten()
                    .copied()
                    .collect();
                abstract_methods.extend(own.into_iter().map(|x| (i.0, x)).filter(|m| {
                    let d = self.def(*m);
                    d.kind.is_callable() && !d.is_static && !d.private
                }));
            }
            if let [m] = abstract_methods.as_slice() {
                let d = self.def(*m);
                let p = d.plist.get(j).filter(|p| !p.ty.is_empty())?;
                return self
                    .type_of_path(m.0, Some(m.1), &p.ty, true)
                    .filter(|t| self.def(*t).kind.is_class_like());
            }
            if !abstract_methods.is_empty() {
                return None;
            }
            at = at.iter().flat_map(|i| self.bases(*i)).collect();
            if at.is_empty() {
                return None;
            }
        }
        None
    }

    /// Kotlin `each(rs) { r -> … }` with `fun <T> each(xs: List<T>, f: (T)
    /// -> Unit)`: the lambda's parameter is a type parameter of the callee,
    /// which the argument given for another parameter written with it says
    /// (`rs`, a list of Repo).
    fn kotlin_lambda_type_arg(
        &self,
        f: usize,
        d: Option<usize>,
        c: DefRef,
        arg: usize,
        j: usize,
        callee: &[String],
    ) -> Option<DefRef> {
        let def = self.def(c);
        if self.files.decl(c.0).lang() != Some(Lang::Kotlin) || !def.kind.is_callable() {
            return None;
        }
        let param = def.plist.get(arg)?;
        let ps = crate::refs::kotlin_function_type_params(param.written.trim())?;
        let tp = match ps.get(j)?.as_slice() {
            [one] if def.rare().type_params.contains(one) => one.clone(),
            _ => return None,
        };
        let call_path: Vec<String> =
            callee.iter().filter(|s| s.as_str() != "()").cloned().collect();
        let call = self.files[f]
            .refs
            .iter()
            .find(|r| r.kind == RefKind::Call && r.path == call_path && !r.hints.is_empty())?;
        def.plist.iter().enumerate().find_map(|(k, p)| {
            if k == arg {
                return None;
            }
            let crate::facts::Arg::Path(given) = &call.hints.get(k)?.kind else { return None };
            if p.ty.as_slice() == [tp.clone()] {
                self.value_type_of(f, d, given)
            } else if p.elem.as_deref() == Some(&[tp.clone()][..]) {
                self.elem_of(f, d, given).map(|(t, _)| t)
            } else {
                None
            }
        })
    }

    fn csharp_lambda_param_of(&self, c: DefRef, arg: usize, j: usize) -> Option<DefRef> {
        let def = self.def(c);
        if !def.kind.is_callable() {
            return None;
        }
        let kotlin = self.files.decl(c.0).lang() == Some(Lang::Kotlin);
        // (a Kotlin extension's receiver is no parameter of its list)
        let skip = usize::from(def.rare().receiver.is_some() && !kotlin);
        let param = def.plist.get(arg + skip)?;
        let written = param.written.trim();
        let typed = |path: &[String], file: usize, scope: Option<usize>| {
            self.type_of_path(file, scope, path, true).filter(|t| self.def(*t).kind.is_class_like())
        };
        // Kotlin `f: (Repo) -> Int`: the function type's own parameter
        if kotlin {
            let ps = crate::refs::kotlin_function_type_params(written)?;
            let p = ps.get(j).filter(|p| !p.is_empty())?;
            return typed(p, c.0, Some(c.1));
        }
        // TS `cb: (r: Repo) => void`: the function type's own parameter
        if self.family[c.0] == Some(Family::Ecma) {
            if let Some(ps) = crate::refs::ts_function_type_params(written) {
                let p = ps.get(j).filter(|p| !p.is_empty())?;
                return typed(p, c.0, Some(c.1));
            }
            // (an alias of a function type, an interface with a call
            // signature: its parameter, as written there)
            let d = self.type_of_path(c.0, Some(c.1), &param.ty, true)?;
            let dd = self.def(d);
            let p = match dd.kind {
                DefKind::TypeAlias | DefKind::Interface => dd.plist.get(j)?,
                _ => return None,
            };
            return typed(&p.ty, d.0, Some(d.1));
        }
        let (bare, args) = crate::refs::split_generic(written);
        let java = self.files.decl(c.0).lang() == Some(Lang::Java);
        if !args.is_empty() {
            let bare_name = bare.rsplit('.').next().unwrap_or(&bare);
            let params = if java {
                crate::refs::java_functional_params(bare_name, &args)
            } else {
                crate::refs::csharp_delegate_params(&bare, &args)
            };
            if let Some(params) = params {
                let p = params.get(j)?;
                return typed(p, c.0, Some(c.1));
            }
        }
        // a delegate the project declares
        if param.ty.is_empty() {
            return None;
        }
        let d = self.type_of_path(c.0, Some(c.1), &param.ty, true)?;
        // (Java: a functional interface of the project)
        if java {
            return self.java_functional_param(d, j);
        }
        let dd = self.def(d);
        if dd.kind.is_class_like() {
            return None;
        }
        let p = dd.plist.get(j).filter(|p| !p.ty.is_empty())?;
        typed(&p.ty, d.0, Some(d.1))
    }

    /// What C# `await` of a value of the project type `c` gives: the result
    /// of the `GetResult` of what its `GetAwaiter` (its own, a base's, or an
    /// extension for it) returns (the standard's 12.9.8.2).
    fn csharp_awaited(&self, f: usize, c: DefRef) -> Option<DefRef> {
        if !self.def(c).kind.is_class_like() {
            return None;
        }
        let awaiter = self
            .class_member(c, "GetAwaiter", 4)
            .filter(|m| self.def(*m).kind.is_callable())
            .or_else(|| match self.extension_for(f, "GetAwaiter", c) {
                Some((Target::Def(m), Confidence::Extracted)) => Some(m),
                _ => None,
            })?;
        let w = self.return_type(awaiter).map(|(r, _)| r)?;
        let result = self.class_member(w, "GetResult", 4)?;
        self.return_type(result).map(|(r, _)| r).filter(|r| self.def(*r).kind.is_class_like())
    }

    /// The type of the `part`th out parameter of the `Deconstruct` a C#
    /// deconstruction of a value of type `c` calls: its own or a base's, else
    /// an extension for it; of several, only a type they agree on.
    fn csharp_deconstructed(&self, f: usize, c: DefRef, part: usize) -> Option<DefRef> {
        let typed = |m: DefRef, skip: usize| {
            let d = self.def(m);
            let p = d.plist.get(part + skip).filter(|p| !p.ty.is_empty())?;
            self.type_of_path(m.0, Some(m.1), &p.ty, true)
                .filter(|t| self.def(*t).kind.is_class_like())
        };
        let mut at = vec![c];
        for _ in 0..4 {
            let found: Vec<DefRef> = at
                .iter()
                .flat_map(|k| self.members(*k, "Deconstruct"))
                .filter(|m| self.def(*m).plist.len() > part)
                .collect();
            if !found.is_empty() {
                let types: Vec<Option<DefRef>> = found.iter().map(|m| typed(*m, 0)).collect();
                return types.windows(2).all(|w| w[0] == w[1]).then(|| types[0]).flatten();
            }
            at = at.iter().flat_map(|k| self.bases(*k)).collect();
            if at.is_empty() {
                break;
            }
        }
        match self.extension_for(f, "Deconstruct", c) {
            Some((Target::Def(m), Confidence::Extracted)) => typed(m, 1),
            _ => None,
        }
    }

    /// The operator function `name` of the Kotlin type `c`: its member, its
    /// bases', else an extension written for it.
    fn kotlin_operator(&self, f: usize, c: DefRef, name: &str) -> Option<DefRef> {
        self.class_member(c, name, 4).filter(|m| self.def(*m).kind.is_callable()).or_else(|| {
            match self.extension_for(f, name, c) {
                Some((Target::Def(m), Confidence::Extracted)) => Some(m),
                _ => None,
            }
        })
    }

    /// A class-like result of a Kotlin callable.
    fn kotlin_result(&self, m: DefRef) -> Option<DefRef> {
        self.return_type(m).map(|(r, _)| r).filter(|x| self.def(*x).kind.is_class_like())
    }

    /// What a Kotlin `for` over (`iterated`) or an index of a value of the
    /// project type `c` gives: the result of the `next` of what its
    /// `iterator()` returns, the result of its `get`.
    fn kotlin_item(&self, f: usize, c: DefRef, iterated: bool) -> Option<DefRef> {
        if !iterated {
            return self.kotlin_result(self.kotlin_operator(f, c, "get")?);
        }
        let m = self.kotlin_operator(f, c, "iterator")?;
        match self.kotlin_result(m) {
            Some(it) => self.kotlin_result(self.kotlin_operator(f, it, "next")?),
            // (`Iterator<Repo>`: the library's, whose element is written)
            None => self.elem_type_of(m).filter(|x| self.def(*x).kind.is_class_like()),
        }
    }

    /// The `part`th name of a Kotlin destructuring of a value of type `c`:
    /// what `component{part + 1}` returns, else, for a data class, the type
    /// of its primary constructor's property at that place.
    fn kotlin_component(&self, f: usize, c: DefRef, part: usize) -> Option<DefRef> {
        let name = format!("component{}", part + 1);
        if let Some(m) = self.kotlin_operator(f, c, &name) {
            return self.kotlin_result(m);
        }
        let p = self.def(c).plist.get(part).filter(|p| !p.ty.is_empty())?;
        self.type_of_path(c.0, self.def(c).parent, &p.ty, true)
            .filter(|t| self.def(*t).kind.is_class_like())
    }

    /// What a Python `for` over (`iterated`) or a subscription of a value
    /// of the project class `c` gives: the element of the iterator its
    /// `__iter__` or `__aiter__` declares (`-> Iterator[Repo]`), else of its
    /// `__getitem__`; what `__getitem__` returns. The class and its bases.
    fn python_item(&self, c: DefRef, iterated: bool) -> Option<DefRef> {
        let names: &[&str] =
            if iterated { &["__iter__", "__aiter__", "__getitem__"] } else { &["__getitem__"] };
        for name in names {
            let Some(m) = self.class_member(c, name, 4).filter(|m| self.def(*m).kind.is_callable())
            else {
                continue;
            };
            let got = if iterated && *name != "__getitem__" {
                self.elem_type_of(m)
            } else {
                self.return_type(m).map(|(r, _)| r)
            };
            if let Some(x) = got.filter(|x| self.def(*x).kind.is_class_like()) {
                return Some(x);
            }
        }
        None
    }

    /// What a C# `foreach` over a value of the project type `c` gives: the
    /// type of the `Current` of what `c`'s `GetEnumerator` (or
    /// `GetAsyncEnumerator`, or such an extension for `c`) returns, the
    /// method before an interface (`IEnumerable<T>`, whose `T` it is
    /// otherwise).
    fn csharp_iterated(&self, f: usize, c: DefRef) -> Option<DefRef> {
        let value_of = |x: DefRef| {
            let k = self.def(x).kind;
            if k.is_callable() {
                self.return_type(x).map(|(r, _)| r)
            } else if k.is_state() {
                self.held_type(x)
            } else {
                None
            }
        };
        let current = |e: DefRef| {
            let cur = self.class_member(e, "Current", 4)?;
            value_of(cur).filter(|t| self.def(*t).kind.is_class_like())
        };
        for name in ["GetEnumerator", "GetAsyncEnumerator"] {
            let mut at = vec![c];
            for _ in 0..4 {
                let found = at.iter().find_map(|k| {
                    self.members(*k, name).into_iter().find_map(|m| {
                        let e = self.return_type(m).map(|(r, _)| r)?;
                        self.def(e).kind.is_class_like().then(|| current(e)).flatten()
                    })
                });
                if found.is_some() {
                    return found;
                }
                at = at.iter().flat_map(|k| self.bases(*k)).collect();
                if at.is_empty() {
                    break;
                }
            }
            if let Some((Target::Def(m), Confidence::Extracted)) = self.extension_for(f, name, c) {
                if let Some(x) = self.return_type(m).map(|(r, _)| r).and_then(&current) {
                    return Some(x);
                }
            }
        }
        // a source of a query with no enumerator: what its `Select` or
        // `Where` hands its delegate (the standard's 12.20.4)
        for name in ["Select", "Where"] {
            for m in self.members(c, name) {
                if let Some(x) = self.csharp_lambda_param_of(m, 0, 0) {
                    return Some(x);
                }
            }
        }
        // `class Bag : IEnumerable<Item>`
        let def = self.def(c);
        def.rare().base_targs.iter().find_map(|(base, args)| {
            let last = base.last()?;
            if !matches!(last.as_str(), "IEnumerable" | "IAsyncEnumerable") {
                return None;
            }
            let [arg] = args.as_slice() else { return None };
            self.type_of_path(c.0, def.parent, arg, true)
                .filter(|t| self.def(*t).kind.is_class_like())
        })
    }

    /// An extension named `name` written for type `c`, or for one of its
    /// bases (`client.BuildUri(r)` on a `RestClient`, written for
    /// `IRestClient`): that is what the language calls. Else what
    /// `extension_method` makes of the type's own name.
    fn extension_for(&self, f: usize, name: &str, c: DefRef) -> Option<(Target, Confidence)> {
        let own = self.extension_method(f, name, Some(&self.def(c).name));
        if matches!(own, Some((_, Confidence::Extracted))) {
            return own;
        }
        let mut seen = vec![c];
        let mut frontier = vec![c];
        for _ in 0..4 {
            let mut next = Vec::new();
            for t in frontier {
                for b in self.bases(t) {
                    if !seen.contains(&b) {
                        seen.push(b);
                        next.push(b);
                    }
                }
            }
            for b in &next {
                let found = self.extension_method(f, name, Some(&self.def(*b).name));
                if matches!(found, Some((_, Confidence::Extracted))) {
                    return found;
                }
            }
            if next.is_empty() {
                break;
            }
            frontier = next;
        }
        own.or_else(|| {
            // A default method can come from a trait whose blanket impl has
            // no body of its own. `fallback_method` keeps only the in-scope
            // trait; blanket impl bodies themselves are never guessed here.
            (self.family[f] == Some(Family::Rust))
                .then(|| {
                    self.fallback_method(f, name)
                        .filter(|m| self.rust_impl_trait(*m).is_some())
                        .map(|m| (Target::Def(m), Confidence::Inferred))
                })
                .flatten()
        })
    }

    /// `name` called on a field or property `p` whose written type the
    /// project does not define: the extension written for that type, else
    /// the one extension of the name in sight (`extension_method`). Where no
    /// type is written there is nothing to go by.
    fn extension_on_member(&self, f: usize, p: DefRef, name: &str) -> Option<(Target, Confidence)> {
        let def = self.def(p);
        let written = def.declared_type.as_ref()?.last()?;
        if self.type_named(p.0, written).is_some() {
            return None;
        }
        self.extension_method(f, name, Some(written))
    }

    /// An extension function or method named `name` (`Def::receiver`) that
    /// file `f` can see: its own, one in a file it imports, in its directory
    /// or in its package. `on` is the receiver's type when the source writes
    /// it: the extension written for that type is `EXTRACTED`; otherwise a
    /// single candidate (the file's own first) is `INFERRED`.
    /// The namespaces a C# file declares: the one written for the whole file
    /// (`namespace N;`), else each block at its top (`namespace N { … }`).
    fn csharp_namespaces(&self, f: usize) -> Vec<String> {
        if let Some(p) = &self.files.decl(f).package() {
            return vec![p.clone()];
        }
        self.files
            .decl(f)
            .defs()
            .iter()
            .filter(|d| d.kind == DefKind::Namespace && d.parent.is_none())
            .map(|d| d.qualname.replace("::", "."))
            .collect()
    }

    /// Scala `export p.print` in `c`: the member it forwards, looked up from
    /// inside `c` ("Export Clauses": an alias of the member selected).
    fn forwarded_member(&self, c: DefRef, name: &str, depth: usize) -> Option<DefRef> {
        let facts = &self.files[c.0];
        if facts.forwards.is_empty() || depth == 0 {
            return None;
        }
        let d = self.def(c);
        let path = facts.forwards.iter().find_map(|(at, p)| {
            (d.start_byte <= *at && *at < d.end_byte && p.last().is_some_and(|l| l == name))
                .then_some(p)
        })?;
        match self.resolve_path(c.0, Some(c.1), path, true)? {
            (Target::Def(m), _) if m != c => Some(m),
            _ => None,
        }
    }

    /// Rust: of a module and a value of one name in the nearest scope that
    /// declares the name, the value where it is called, the module where a
    /// path goes on from it. `None` when the scope has only one kind.
    fn rust_namespace_pick(
        &self,
        f: usize,
        d: Option<usize>,
        name: &str,
        called: bool,
    ) -> Option<DefRef> {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        let mut cands: Vec<usize> = Vec::new();
        while let Some(x) = cur {
            if let Some(k) = self.children[f].get(&x).and_then(|m| m.get(name)) {
                cands = k.clone();
                break;
            }
            cur = defs[x].parent;
        }
        let self_import = self.family[f] == Some(Family::Rust)
            && self.files.decl(f).imports().iter().enumerate().any(|(i, imp)| {
                imp.form == ImportForm::Module
                    && imp.alias.is_none()
                    && imp.module.rsplit("::").next() == Some(name)
                    && self.rust_import_in_scope(f, d, i)
            });
        if cands.is_empty() {
            cands = self.top[f].get(name).cloned().unwrap_or_default();
            if self_import {
                cands.retain(|i| self.rust_module_in_sight(f, d, (f, *i)));
            }
        }
        let c_family = self.family[f] == Some(Family::C);
        let module = |i: &usize| {
            matches!(defs[*i].kind, DefKind::Module | DefKind::Namespace)
                || ((c_family || self.family[f] == Some(Family::Rust))
                    && defs[*i].kind.is_class_like())
        };
        // (C++: a constructor defined out of its class, `T::T()`, is the
        // class's, not a function beside it)
        let value = |i: &usize| {
            defs[*i].kind.is_callable()
                && !(c_family
                    && (defs[*i].rare().owner.is_some() || defs[*i].kind == DefKind::Constructor))
        };
        // The imported half of the name need not have a local definition:
        // `use bar::foo::{self}` beside `fn foo` still leaves the local
        // function in the value namespace and the imported module in the
        // type namespace. Other named imports retain their shadowing order.
        if !self_import && !(cands.iter().any(module) && cands.iter().any(value)) {
            return None;
        }
        let pick: Vec<DefRef> = cands
            .iter()
            .filter(|i| if called { value(i) } else { module(i) })
            .map(|&i| (f, i))
            .collect();
        self.best(pick)
    }

    /// The innermost namespace body's using that binds `name`: an alias must
    /// match it; a wildcard may supply a type of that name. `None` for a name
    /// no using of a surrounding namespace body can supply.
    fn csharp_inner_using(
        &self,
        f: usize,
        d: Option<usize>,
        name: &str,
    ) -> Option<&crate::facts::ImportFact> {
        let at = self.files.decl(f).defs().get(d?)?.start_byte;
        self.files
            .decl(f)
            .imports()
            .iter()
            .filter(|imp| {
                imp.scope.is_some_and(|(lo, hi)| lo <= at && at < hi)
                    && (imp.alias.as_deref() == Some(name)
                        || (imp.alias.is_none() && imp.form == ImportForm::Wildcard))
            })
            .max_by_key(|imp| {
                (
                    imp.scope.map_or(0, |(lo, _)| lo),
                    // Within one body an alias hides a type a wildcard import
                    // could supply under the same name.
                    imp.alias.as_deref() == Some(name),
                )
            })
    }

    /// The C# namespace a definition is written in: the innermost
    /// namespace block around it, else the file's.
    fn cs_namespace_of(&self, f: usize, mut i: usize) -> Option<String> {
        loop {
            let d = &self.files.decl(f).defs()[i];
            if d.kind == DefKind::Namespace {
                return Some(d.qualname.replace("::", "."));
            }
            match d.parent {
                Some(p) => i = p,
                None => return self.files.decl(f).package().clone(),
            }
        }
    }

    /// C#: a definition of another namespace block of the file is no name
    /// of the use's namespace unless that block is around it (§7.8.1).
    fn cs_namespace_in_sight(&self, f: usize, d: Option<usize>, r: DefRef) -> bool {
        if self.family[f] != Some(Family::CSharp) || r.0 != f {
            return true;
        }
        let (Some(theirs), Some(mine)) =
            (self.cs_namespace_of(r.0, r.1), d.and_then(|x| self.cs_namespace_of(f, x)))
        else {
            return true;
        };
        mine == theirs || mine.strip_prefix(theirs.as_str()).is_some_and(|x| x.starts_with('.'))
    }

    /// A glob brings a Rust name only where that name is visible. Private
    /// items and imports remain visible to their module's descendants, which
    /// is what makes `use super::*` in a child module work.
    fn rust_glob_visible(
        &self,
        f: usize,
        d: Option<usize>,
        star: &Target,
        name: &str,
        found: &Target,
    ) -> bool {
        if self.family[f] != Some(Family::Rust) {
            return true;
        }
        let Target::Def(r) = found else { return true };
        let ancestor = |ns: DefRef| {
            if ns.0 != f {
                return false;
            }
            let defs = &self.files.decl(f).defs();
            let mut cur = d;
            while let Some(x) = cur {
                if x == ns.1 {
                    return true;
                }
                cur = defs[x].parent;
            }
            false
        };
        let direct = match star {
            Target::Def(ns) => *r == (ns.0, r.1) && self.def(*r).parent == Some(ns.1),
            Target::Module(fs) => fs.contains(&r.0) && self.def(*r).parent.is_none(),
            _ => true,
        };
        if direct {
            // Enum variants have their enum's visibility; their extracted
            // `private` flag is only the default for a child definition.
            if self.def(*r).kind == DefKind::EnumMember {
                let Some(parent) = self.def(*r).parent.map(|p| (r.0, p)) else { return false };
                return !self.def(parent).private || self.rust_private_in_reach(f, d, parent);
            }
            return !self.def(*r).private || self.rust_private_in_reach(f, d, *r);
        }
        let ns = match star {
            Target::Def(ns) if self.def(*ns).kind == DefKind::Namespace => *ns,
            _ => return true,
        };
        if ancestor(ns) {
            return true;
        }
        let scope = &self.scopes[ns.0];
        if let Some((_, imp)) = self.rust_binding(ns.0, Some(ns.1), name) {
            return self.files.decl(ns.0).imports().get(imp).is_some_and(|imp| imp.public);
        }
        // A public glob re-export has no named binding of its own. It must
        // actually reach this answer; an unrelated public glob must not make
        // a private import of the same module visible.
        scope.stars.iter().any(|(through, imp)| {
            self.files.decl(ns.0).imports().get(*imp).is_some_and(|imp| imp.public)
                && self.member(through, name, 1).as_ref() == Some(found)
        })
    }

    /// A private Rust item is visible in the module that declares it and in
    /// that module's descendants: the inline modules below it in its file,
    /// and, for an item of the file's own module, the files below the file
    /// (`flags/defs.rs` under `flags/mod.rs`).
    fn rust_private_in_reach(&self, f: usize, d: Option<usize>, item: DefRef) -> bool {
        let defs = &self.files.decl(item.0).defs();
        let mut owner = defs[item.1].parent;
        while let Some(i) = owner.filter(|i| defs[*i].kind != DefKind::Namespace) {
            owner = defs[i].parent;
        }
        if f != item.0 {
            return owner.is_none()
                && match (self.modsys.rust_module(item.0), self.modsys.rust_module(f)) {
                    (Some((theirs, above)), Some((mine, below))) => {
                        theirs == mine && below.len() > above.len() && below.starts_with(above)
                    }
                    _ => false,
                };
        }
        let Some(owner) = owner else { return true };
        let mut cur = d;
        while let Some(x) = cur {
            if x == owner {
                return true;
            }
            cur = defs[x].parent;
        }
        false
    }

    /// What an import of the file binds `name` to where `d` is: in Rust the
    /// `use` of the module around `d`, of the several the file's modules
    /// may each write for one name.
    fn rust_binding(&self, f: usize, d: Option<usize>, name: &str) -> Option<(Bind, usize)> {
        let scope = &self.scopes[f];
        let first = scope.bindings.get(name)?;
        if self.rust_import_in_scope(f, d, first.1) {
            return Some(first.clone());
        }
        scope
            .again
            .iter()
            .find(|(n, _, imp)| n == name && self.rust_import_in_scope(f, d, *imp))
            .map(|(_, b, imp)| (b.clone(), *imp))
    }

    /// Whether a glob import brings `name`. Rust `use super::Thing;` in an
    /// inline module is read as a glob of the file's own module that brings
    /// that one name (`Rust::imports_of`); every other glob brings any.
    fn star_brings(&self, f: usize, imp: usize, name: &str) -> bool {
        if self.family[f] != Some(Family::Rust) {
            return true;
        }
        self.files.decl(f).imports().get(imp).is_none_or(|i| {
            i.form != ImportForm::Wildcard
                || i.names.is_empty()
                || i.names.iter().any(|(n, _)| n == name)
        })
    }

    /// A `use` belongs to its innermost inline module, not to every module
    /// that happens to share its source file.
    fn rust_import_in_scope(&self, f: usize, d: Option<usize>, imp: usize) -> bool {
        if self.family[f] != Some(Family::Rust) {
            return true;
        }
        let Some(imp) = self.files.decl(f).imports().get(imp) else { return false };
        // `extern crate self as name` adds the alias to the extern prelude,
        // which every module of the crate can use.
        if imp.form == ImportForm::Module && imp.module == "self" && imp.alias.is_some() {
            return true;
        }
        let defs = &self.files.decl(f).defs();
        let module_of = |mut cur: Option<usize>| {
            while let Some(x) = cur {
                if defs[x].kind == DefKind::Namespace {
                    return Some(x);
                }
                cur = defs[x].parent;
            }
            None
        };
        let imported = defs
            .iter()
            .enumerate()
            .filter(|(_, d)| {
                d.kind == DefKind::Namespace && d.start_byte <= imp.byte && imp.byte < d.end_byte
            })
            .min_by_key(|(_, d)| d.end_byte - d.start_byte)
            .map(|(i, _)| i);
        imported == module_of(d)
    }

    /// A glob can name an item the importing module cannot see. That failed
    /// lookup must not turn into a name-only guess of the same item.
    fn rust_private_glob_blocks(&self, f: usize, d: Option<usize>, name: &str) -> bool {
        let mut blocked = false;
        for (star, imp) in &self.scopes[f].stars {
            if matches!(star, Target::Ext(..))
                || !self.rust_import_in_scope(f, d, *imp)
                || !self.star_brings(f, *imp, name)
            {
                continue;
            }
            if let Some(found) = self.member(star, name, 2) {
                if self.rust_glob_visible(f, d, star, name, &found) {
                    return false;
                }
                blocked = true;
            }
        }
        blocked
    }

    /// Rust: an item of an inline module, function or inner block is no name
    /// outside that scope (r[names.scopes.items.nested-modules], statement
    /// items). An inline module does not inherit the file's top-level items.
    fn rust_module_in_sight(&self, f: usize, d: Option<usize>, r: DefRef) -> bool {
        if self.family[f] != Some(Family::Rust) || r.0 != f {
            return true;
        }
        let defs = &self.files.decl(f).defs();
        let scope_of = |mut i: usize| -> Option<usize> {
            while let Some(p) = defs[i].parent {
                if matches!(defs[p].kind, DefKind::Module | DefKind::Namespace)
                    || defs[p].block
                    || defs[p].kind.is_callable()
                {
                    return Some(p);
                }
                i = p;
            }
            None
        };
        let Some(theirs) = scope_of(r.1) else {
            let mut cur = d;
            while let Some(x) = cur {
                if matches!(defs[x].kind, DefKind::Module | DefKind::Namespace) {
                    return false;
                }
                cur = defs[x].parent;
            }
            return true;
        };
        let mut cur = d;
        while let Some(x) = cur {
            if x == theirs {
                return true;
            }
            cur = defs[x].parent;
        }
        false
    }

    /// Kotlin: of extensions written for the receiver's type, those of the
    /// first set the specification lists (overload-resolution.md, 'Call with
    /// an explicit receiver'): declared in a function around the use, then
    /// imported by name, then of the file's package, then star-imported.
    fn kotlin_extension_order(&self, f: usize, exact: Vec<DefRef>) -> Vec<DefRef> {
        let home = (*self.cur.borrow())
            .filter(|(cf, _)| *cf == f)
            .and_then(|(cf, ri)| self.files[cf].refs[ri].from_def);
        let around = |r: &DefRef| -> bool {
            let Some(p) = self.def(*r).parent else { return false };
            let mut cur = home;
            while let Some(x) = cur {
                if r.0 == f && x == p {
                    return true;
                }
                cur = self.files.decl(f).defs()[x].parent;
            }
            false
        };
        let pkg_of = |g: usize| self.files.decl(g).package().clone().unwrap_or_default();
        let named = |r: &DefRef| {
            let name = &self.def(*r).name;
            self.files.decl(f).imports().iter().any(|imp| {
                imp.form == ImportForm::From
                    && imp.module == pkg_of(r.0)
                    && imp.names.iter().any(|(n, _)| n == name)
            })
        };
        let rank = |r: &DefRef| -> u8 {
            if around(r) {
                0
            } else if named(r) {
                1
            } else if pkg_of(r.0) == pkg_of(f) {
                2
            } else {
                3
            }
        };
        let best = exact.iter().map(rank).min().unwrap_or(3);
        exact.into_iter().filter(|r| rank(r) == best).collect()
    }

    /// Whether `using static T;` makes this extension method declared on T
    /// available as an extension (C# §14.5.4). Inherited extensions do not
    /// qualify: the declaration's parent must be the imported type itself.
    fn csharp_using_static_extension(&self, f: usize, method: DefRef) -> bool {
        if self.family[f] != Some(Family::CSharp) {
            return false;
        }
        let Some(parent) = self.def(method).parent.map(|p| (method.0, p)) else {
            return false;
        };
        self.scopes[f].stars.iter().any(|(target, imp)| {
            self.files.decl(f).imports().get(*imp).is_some_and(|imp| imp.is_static)
                && matches!(target, Target::Def(c) if *c == parent)
        })
    }

    /// Of extensions written for one type, those of the namespace closest
    /// around the use being resolved.
    fn closest_extensions(&self, f: usize, exact: Vec<DefRef>) -> Vec<DefRef> {
        let Some(home) = (*self.cur.borrow())
            .filter(|(cf, _)| *cf == f)
            .and_then(|(cf, ri)| self.files[cf].refs[ri].from_def)
        else {
            return exact;
        };
        let Some(mine) = self.cs_namespace_of(f, home) else { return exact };
        let rank = |r: &DefRef| -> usize {
            match self.cs_namespace_of(r.0, r.1) {
                // Declarations in this namespace, then namespaces it imports,
                // then declarations in enclosing namespaces (§12.8.10.3).
                Some(ns) if mine == ns => 10_000 + ns.split('.').count(),
                Some(_) if self.uses_namespace_of(f, r.0) => 5_000,
                Some(ns) if mine.strip_prefix(ns.as_str()).is_some_and(|x| x.starts_with('.')) => {
                    ns.split('.').count()
                }
                None => 1,
                _ => 0,
            }
        };
        let best = exact.iter().map(rank).max().unwrap_or(0);
        exact.into_iter().filter(|r| rank(r) == best).collect()
    }

    fn extension_method(
        &self,
        f: usize,
        name: &str,
        on: Option<&str>,
    ) -> Option<(Target, Confidence)> {
        let fam = self.family[f];
        // Java has no extensions: a Kotlin one is a static method there,
        // never `latch.await()`
        if self.files.decl(f).lang() == Some(crate::lang::Lang::Java) {
            return None;
        }
        let here = dir_of(self.files.decl(f).path());
        let pkg = self.files.decl(f).package().as_deref();
        let spaces =
            if fam == Some(Family::CSharp) { self.csharp_namespaces(f) } else { Vec::new() };
        // Rust: a method of an `impl Trait for` a type the project does not
        // define (`impl RequestExt for http::Request<()>`) extends that type
        let mut pool: Vec<DefRef> =
            self.extensions.get(name).into_iter().flatten().copied().collect();
        if matches!(fam, Some(Family::Rust | Family::Swift)) {
            pool.extend(self.by_name.get(name).into_iter().flatten().copied().filter(|r| {
                let d = self.def(*r);
                d.kind.is_callable()
                    && !d.decl_only
                    && !d.blanket
                    && self.extended_type(*r).is_some()
            }));
        }
        let seen: Vec<DefRef> = pool
            .into_iter()
            .filter(|r| self.family[r.0] == fam && self.node_id(*r).is_some())
            .filter(|r| {
                fam != Some(Family::Rust)
                    || self
                        .rust_impl_trait(*r)
                        .is_none_or(|tr| self.rust_trait_in_scope(f, *r, &tr))
            })
            .filter(|r| {
                r.0 == f
                    || self.scopes[f].imported.contains(&r.0)
                    || dir_of(self.files.decl(r.0).path()) == here
                    || (pkg.is_some() && self.files.decl(r.0).package().as_deref() == pkg)
                    // C#: a namespace sees what the ones around it declare
                    // (`RestSharp.Tests` sees `RestSharp`'s extensions),
                    // written as a block or for the whole file
                    || (fam == Some(Family::CSharp) && {
                        let its = self.csharp_namespaces(r.0);
                        spaces.iter().any(|mine| {
                            its.iter().any(|its| {
                                mine == its
                                    || mine.strip_prefix(its.as_str()).is_some_and(|rest| rest.starts_with('.'))
                            })
                        })
                    })
                    || self.uses_namespace_of(f, r.0)
                    || self.csharp_using_static_extension(f, *r)
            })
            .collect();
        // C# extension receivers permit identity, reference and boxing
        // conversions, not numeric ones: `int` reaches `object`, never `long`.
        let seen = if fam == Some(Family::CSharp) && on.is_some_and(|o| primitive(o).is_some()) {
            let on = on.unwrap_or_default();
            seen.into_iter()
                .filter(|r| {
                    self.def(*r)
                        .rare()
                        .receiver
                        .clone()
                        .or_else(|| self.extended_type(*r))
                        .is_some_and(|t| {
                            t.eq_ignore_ascii_case(on)
                                || matches!(t.as_str(), "object" | "System.Object")
                        })
                })
                .collect()
        } else {
            seen
        };
        if let Some(on) = on {
            let exact: Vec<DefRef> = seen
                .iter()
                .copied()
                .filter(|r| {
                    let written =
                        self.def(*r).rare().receiver.clone().or_else(|| self.extended_type(*r));
                    written.is_some_and(|t| {
                        t.eq_ignore_ascii_case(on)
                            // (Kotlin `fun Outer.Inner.x()`: written by its
                            // path, asked by its name; a companion's never by
                            // the class's)
                            || (fam == Some(Family::Jvm)
                                && !on.contains('.')
                                && t.rsplit('.').next() == Some(on)
                                && t.split('.').nth(1).is_some())
                    })
                })
                .collect();
            // C#: of several, those of the closest namespace around the use
            // (an imported one ranks below every enclosing one: §12.8.10.3)
            let exact = if fam == Some(Family::CSharp) && exact.len() > 1 {
                self.closest_extensions(f, exact)
            } else if self.files.decl(f).lang() == Some(crate::lang::Lang::Kotlin)
                && exact.len() > 1
            {
                self.kotlin_extension_order(f, exact)
            } else {
                exact
            };
            let mine: Vec<DefRef> = exact.iter().copied().filter(|r| r.0 == f).collect();
            match (mine.as_slice(), exact.as_slice()) {
                ([one], _) | (_, [one]) => return Some((Target::Def(*one), Confidence::Extracted)),
                // the overloads of one extension written for the type:
                // `pick_overload` says which
                (_, [first, ..])
                    if fam.is_some_and(Family::overloads)
                        && exact.iter().all(|r| {
                            r.0 == first.0 && self.def(*r).parent == self.def(*first).parent
                        }) =>
                {
                    return Some((Target::Def(*first), Confidence::Extracted));
                }
                _ => {}
            }
        }
        // a receiver of a type the project does not define, or of none the
        // walk knows: a name .NET's own strings, lists and types answer to
        // (`items.ForEach(…)`, `text.Split(' ')`) is theirs before an
        // extension's
        let known = on.is_some_and(|o| self.type_named(f, o).is_some());
        if fam == Some(Family::CSharp) && !known && CSHARP_CORE_METHODS.contains(&name) {
            return None;
        }
        // A literal receiver has no project type name for the exact-receiver
        // pass above; namespace order still decides between its extensions.
        let seen = if fam == Some(Family::CSharp) && seen.len() > 1 {
            self.closest_extensions(f, seen)
        } else {
            seen
        };
        let mine: Vec<DefRef> = seen.iter().copied().filter(|r| r.0 == f).collect();
        match (mine.as_slice(), seen.as_slice()) {
            ([one], _) | (_, [one]) => {
                self.guessed.set(true);
                Some((Target::Def(*one), Confidence::Inferred))
            }
            // the overloads of one extension (`asAFError(or:)`,
            // `asAFError(orFailWith:)`): `pick_overload` says which
            (_, [first, ..])
                if fam.is_some_and(Family::overloads)
                    && seen.iter().all(|r| {
                        r.0 == first.0
                            && self.def(*r).parent == self.def(*first).parent
                            && self.def(*r).rare().receiver == self.def(*first).rare().receiver
                    }) =>
            {
                Some((Target::Def(*first), Confidence::Inferred))
            }
            // one declaration written once per source set (Kotlin `expect` /
            // `actual`): the one nearest the caller
            (_, [first, ..])
                if seen.iter().all(|r| {
                    self.def(*r).rare().receiver == self.def(*first).rare().receiver
                        && self.def(*r).plist.len() == self.def(*first).plist.len()
                        && self.files.decl(r.0).package() == self.files.decl(first.0).package()
                        && r.0 != first.0
                        || r == first
                }) =>
            {
                self.narrow(f, seen.clone()).map(|(r, _)| (Target::Def(r), Confidence::Inferred))
            }
            _ => None,
        }
    }

    /// `<Type as Trait>::member` names the member of that trait's impl for
    /// that type, not an inherent member or another trait's implementation.
    fn rust_qualified_trait_member(
        &self,
        f: usize,
        d: Option<usize>,
        path: &[String],
    ) -> Option<(Target, Confidence)> {
        let at = path.iter().position(|segment| segment == "as")?;
        if at == 0 || at + 2 >= path.len() {
            return None;
        }
        let Some(Target::Def(owner)) = self.resolve_path(f, d, &path[..at], true).map(|x| x.0)
        else {
            return None;
        };
        let Some(Target::Def(tr)) =
            self.resolve_path(f, d, &path[at + 1..path.len() - 1], true).map(|x| x.0)
        else {
            return None;
        };
        let owner_name = &self.def(owner).name;
        let candidates: Vec<DefRef> = self
            .by_name
            .get(path.last()?)
            .into_iter()
            .flatten()
            .copied()
            .filter(|r| {
                self.family[r.0] == Some(Family::Rust)
                    && self.def(*r).rare().owner.as_deref().is_some_and(|written| {
                        written.split('<').next().unwrap_or(written).rsplit(['.', ':']).next()
                            == Some(owner_name)
                    })
                    && self.files.decl(r.0).decl_refs().any(|reference| {
                        reference.kind == RefKind::Implements
                            && reference.byte <= self.def(*r).start_byte
                            && self
                                .resolve_path(r.0, None, &reference.path, true)
                                .is_some_and(|(target, _)| target == Target::Def(tr))
                    })
            })
            .collect();
        let implementation = self.best(candidates)?;
        Some((Target::Def(implementation), Confidence::Extracted))
    }

    /// The trait a method declares or its `impl Trait for Type` belongs to.
    fn rust_impl_trait(&self, r: DefRef) -> Option<String> {
        if self.family[r.0] != Some(Family::Rust) {
            return None;
        }
        let d = self.def(r);
        if let Some(parent) = d.parent.filter(|p| self.def((r.0, *p)).kind == DefKind::Interface) {
            return Some(self.def((r.0, parent)).name.clone());
        }
        // (an inherent `impl Type` below an `impl Trait for Type` is no part
        // of the trait's)
        if !d.trait_impl {
            return None;
        }
        let owner = d.rare().owner.as_deref()?;
        let owner = owner.split('<').next()?.rsplit(['.', ':']).next()?.trim();
        self.files
            .decl(r.0)
            .decl_refs()
            .filter(|reference| {
                reference.kind == RefKind::Implements
                    && reference.rare().from_owner.as_deref() == Some(owner)
                    && reference.byte <= d.start_byte
            })
            .max_by_key(|reference| reference.byte)
            .and_then(|reference| reference.path.last().cloned())
    }

    /// A method of a trait declared in an inline module is represented by the
    /// trait's declaration; its impl remains the dispatch target.
    fn rust_inline_trait_declaration(&self, method: DefRef) -> Option<DefRef> {
        let name = self.rust_impl_trait(method)?;
        let d = self.def(method);
        let owner = d
            .rare()
            .owner
            .as_deref()
            .map(|o| o.split('<').next().unwrap_or(o).rsplit(['.', ':']).next().unwrap_or(o));
        // When an inaccessible inherent method was skipped, the selected impl
        // is the answer; do not replace it with the trait's declaration.
        if self.files.decl(method.0).defs().iter().enumerate().any(|(i, other)| {
            other.name == d.name
                && other.private
                && other.rare().owner.as_deref().map(|o| {
                    o.split('<').next().unwrap_or(o).rsplit(['.', ':']).next().unwrap_or(o)
                }) == owner
                && self.rust_impl_trait((method.0, i)).is_none()
        }) {
            return None;
        }
        let tr = self.by_name.get(&name).into_iter().flatten().copied().find(|tr| {
            tr.0 == method.0
                && self.def(*tr).kind == DefKind::Interface
                && self.def(*tr).parent.is_some()
        })?;
        self.best(self.members(tr, &self.def(method).name))
    }

    /// A trait's methods are candidates where the trait itself is in scope.
    /// `as _` imports it without introducing a name; an inner block's import
    /// applies only at sites within that block.
    fn rust_trait_in_scope(&self, f: usize, method: DefRef, name: &str) -> bool {
        let current = (*self.cur.borrow()).filter(|(cf, _)| *cf == f);
        // Operators resolve through their language trait whether or not a
        // `use` names it. Default and PartialEq are also in Rust's prelude.
        if current.is_some_and(|(cf, ri)| self.files[cf].refs[ri].context.starts_with("operator")) {
            return true;
        }
        let project_trait = self.by_name.get(name).into_iter().flatten().any(|tr| {
            self.family[tr.0] == Some(Family::Rust) && self.def(*tr).kind == DefKind::Interface
        });
        if !project_trait && RUST_PRELUDE_TRAITS.contains(&name) {
            return true;
        }
        let d = current.and_then(|(cf, ri)| self.files[cf].refs[ri].from_def);
        let defs = &self.files.decl(f).defs();
        let mut home = d;
        while home.is_some_and(|i| defs[i].kind != DefKind::Namespace) {
            home = home.and_then(|i| defs[i].parent);
        }
        let local = self.by_name.get(name).into_iter().flatten().copied().any(|tr| {
            tr.0 == method.0
                && tr.0 == f
                && self.def(tr).kind == DefKind::Interface
                && self.def(tr).parent == home
        });
        if local {
            return true;
        }
        let at = (*self.site.borrow()).filter(|(sf, _)| *sf == f).map(|(_, at)| at);
        let named = self.files.decl(f).imports().iter().enumerate().any(|(i, imp)| {
            self.rust_import_in_scope(f, d, i)
                && imp.scope.is_none_or(|(lo, hi)| at.is_some_and(|at| lo <= at && at < hi))
                && imp.names.iter().any(|(imported, _)| imported == name)
        });
        // … or a glob in scope brings the trait (`use super::*;` in `mod
        // tests`, a prelude module of the project)
        named
            || self.scopes[f].stars.iter().any(|(star, imp)| {
                !matches!(star, Target::Ext(..))
                    && self.rust_import_in_scope(f, d, *imp)
                    && self.star_brings(f, *imp, name)
                    && self
                        .files
                        .decl(f)
                        .imports()
                        .get(*imp)
                        .and_then(|imp| imp.scope)
                        .is_none_or(|(lo, hi)| at.is_some_and(|at| lo <= at && at < hi))
                    && matches!(
                        self.member(star, name, 2),
                        Some(Target::Def(tr)) if self.def(tr).kind == DefKind::Interface
                    )
            })
    }

    /// The bare name of the type a Rust method is written for, when the
    /// project does not define that type (`http::Request<()>` -> `Request`).
    fn extended_type(&self, r: DefRef) -> Option<String> {
        // (and a method of a Swift `extension Error { … }`)
        if !matches!(self.family[r.0], Some(Family::Rust | Family::Swift)) {
            return None;
        }
        let owner = self.def(r).rare().owner.as_deref()?;
        let bare = owner.split('<').next()?.rsplit(['.', ':']).next()?.trim();
        (!bare.is_empty() && self.type_named(r.0, bare).is_none()).then(|| bare.to_string())
    }

    /// Whether file `f` imports a whole namespace or package that file `g` is
    /// in (`using App.Extensions;`, `import app.specs.*`).
    fn uses_namespace_of(&self, f: usize, g: usize) -> bool {
        let Some(fam) = self.family[f] else { return false };
        self.scopes[f].stars.iter().any(|(star, _)| match star {
            Target::Ns(ns) => {
                self.pkg_files.get(&(fam, ns.clone())).is_some_and(|fs| fs.contains(&g))
            }
            Target::Module(fs) => fs.contains(&g),
            // (a namespace written as a block, `namespace N { … }`: every
            // file that opens it)
            Target::Def(c) if self.def(*c).kind == DefKind::Namespace => {
                let ns = self.def(*c).qualname.replace("::", ".");
                c.0 == g || self.pkg_files.get(&(fam, ns)).is_some_and(|fs| fs.contains(&g))
            }
            _ => false,
        })
    }

    /// The type a local is declared with, bare (`string`, `KmProperty`).
    fn local_written_type(&self, f: usize, d: Option<usize>, name: &str) -> Option<String> {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            if let Some(&li) = self.local_index(&(f, x, name)) {
                let l = &self.local_at(f, li);
                return l.path.last().filter(|_| l.declared).cloned();
            }
            cur = defs[x].parent;
        }
        None
    }

    /// The one name a local's value is built from (`var m = new Message()`),
    /// where no type is written: a hint for an extension written for it.
    fn local_built_type(&self, f: usize, d: Option<usize>, name: &str) -> Option<String> {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            if let Some(&li) = self.local_index(&(f, x, name)) {
                return match self.local_at(f, li).path.as_slice() {
                    [one] => Some(one.clone()),
                    _ => None,
                };
            }
            cur = defs[x].parent;
        }
        None
    }

    /// `self.name()` in a method whose type the project does not define: the
    /// method of that name written for the same type in this file.
    fn owner_sibling(&self, f: usize, d: Option<usize>, name: &str) -> Option<DefRef> {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        let owner = loop {
            let x = cur?;
            if let Some(o) = &defs[x].rare().owner {
                break o.clone();
            }
            cur = defs[x].parent;
        };
        let cands: Vec<DefRef> = defs
            .iter()
            .enumerate()
            .filter(|(_, x)| x.name == name && x.rare().owner.as_deref() == Some(owner.as_str()))
            .map(|(i, _)| (f, i))
            // not the caller itself: `(**self).is_open()` in `impl Transport
            // for Box<T>` forwards to another type's method
            .filter(|r| self.node_id(*r).is_some() && Some(r.1) != d)
            .collect();
        match cands.as_slice() {
            [one] => Some(*one),
            _ => None,
        }
    }

    /// `x.name()` on a receiver of unknown type: a method that only one type
    /// of the project has, and not a name every type has.
    fn fallback_method(&self, f: usize, name: &str) -> Option<DefRef> {
        let lower = name.to_lowercase();
        let fam = self.family[f];
        // A short name can still be the default method of a trait in scope
        // (`use foo::Zoo as _; z.zoo()`), including a blanket impl's method.
        let short_trait = fam == Some(Family::Rust)
            && self.by_name.get(name).into_iter().flatten().any(|r| {
                self.rust_impl_trait(*r).is_some_and(|tr| self.rust_trait_in_scope(f, *r, &tr))
            });
        if COMMON_METHODS.iter().any(|c| c.to_lowercase() == lower)
            || self.builtin(f, name)
            || (name.len() < 4 && !short_trait)
        {
            return None;
        }
        // (nor a name the language's own types answer to: Node's `once`,
        // Rust's `Mutex::lock`, C++'s `c_str`)
        let core: &[&str] = match fam {
            Some(Family::Ecma) => ECMA_CORE_METHODS,
            Some(Family::Rust) => RUST_CORE_METHODS,
            Some(Family::C) => CPP_CORE_METHODS,
            _ => &[],
        };
        if core.contains(&name) {
            return None;
        }
        let trait_in_scope = fam == Some(Family::Rust)
            && self.by_name.get(name).into_iter().flatten().any(|r| {
                self.family[r.0] == fam
                    && self
                        .rust_impl_trait(*r)
                        .is_some_and(|tr| self.rust_trait_in_scope(f, *r, &tr))
            });
        let cands: Vec<DefRef> = self
            .by_name
            .get(name)?
            .iter()
            .copied()
            .filter(|r| self.family[r.0] == fam)
            .filter(|r| {
                // (with no trait of the name in scope, the trait's own
                // declaration answers: a `dyn Trait` or a bounded type
                // parameter needs no `use` of it)
                fam != Some(Family::Rust)
                    || self
                        .rust_impl_trait(*r)
                        .is_none_or(|tr| self.rust_trait_in_scope(f, *r, &tr))
                    || (!trait_in_scope
                        && self
                            .def(*r)
                            .parent
                            .is_some_and(|p| self.def((r.0, p)).kind == DefKind::Interface))
            })
            .filter(|r| {
                let d = self.def(*r);
                // (a function assigned to an object is that object's
                // method: `res.sendFile = function sendFile() {}`; one
                // assigned to `exports` is the module's function)
                d.kind.is_callable()
                    && (d.kind == DefKind::Method
                        || d.rare().owner.is_some()
                        || d.rare().object.as_deref().is_some_and(|o| o != "exports"))
                    && !d.decl_only
                    // A blanket method needs its receiver's bounds checked;
                    // `rust_blanket_member` does that for a known type.
                    && !d.blanket
                    && d.rare().scope_lines.is_none()
            })
            .collect();
        if cands.len() != 1 {
            return None;
        }
        let c = cands[0];
        // evidence: the caller imports the method's file, or shares its
        // directory (Ruby and Swift see every type of their module)
        let open_world = matches!(fam, Some(Family::Ruby) | Some(Family::Swift));
        let evident = open_world
            || c.0 == f
            || self.scopes[f].imported.contains(&c.0)
            || dir_of(self.files.decl(c.0).path()) == dir_of(self.files.decl(f).path());
        if evident {
            self.guessed.set(true);
        }
        evident.then_some(c)
    }

    /// The node a use is made from: the innermost enclosing definition that
    /// is a node (an extension's type, an impl's type), else the file.
    /// Whether the callable around `d` is a constructor (`__init__`, `init`,
    /// `constructor`, a Java / C# / C++ constructor, Ruby `initialize`).
    fn constructs(&self, f: usize, d: Option<usize>) -> bool {
        let defs = &self.files.decl(f).defs();
        let mut cur = d;
        while let Some(x) = cur {
            if defs[x].kind.is_callable() {
                return defs[x].kind == DefKind::Constructor
                    || matches!(
                        defs[x].name.as_str(),
                        "__init__" | "init" | "constructor" | "initialize"
                    );
            }
            cur = defs[x].parent;
        }
        false
    }

    /// The table a call reads or writes through an ORM: `User.objects.filter()`,
    /// `Article::where()`, `user.save()`, `db.Items.Add(x)`, when what the
    /// method is called on is a data model (`Def::table`).
    fn orm_use(&self, f: usize, r: &RefFact) -> Option<(String, bool)> {
        if self.files.decl(f).lang() == Some(crate::lang::Lang::Scala) {
            return self.slick_use(f, r);
        }
        if r.kind != RefKind::Call || r.path.len() < 2 {
            return None;
        }
        if self.family[f] == Some(Family::Go) {
            return self.gorm_use(f, r);
        }
        if self.family[f] == Some(Family::Rust) {
            return self.sea_orm_use(f, r);
        }
        if self.files.decl(f).lang() == Some(crate::lang::Lang::Cpp) {
            return self.cpp_orm_use(f, r);
        }
        let method = r.path.last()?.as_str();
        let write = if ORM_WRITES.contains(&method) {
            true
        } else if ORM_READS.contains(&method) {
            false
        } else if method == "query" && self.family[f] == Some(Family::Swift) {
            // Fluent `Todo.query(on: db)…`: what the chain ends with on the
            // line (Swift writes the links after a call as `()`, name)
            self.files[f].refs.iter().any(|x| {
                x.line == r.line
                    && x.path.len() == 2
                    && x.path[0] == "()"
                    && ORM_WRITES.contains(&x.path[1].as_str())
            })
        } else {
            return None;
        };
        let mut prefix = r.path[..r.path.len() - 1].to_vec();
        // Django `User.objects`, Flask-SQLAlchemy `User.query`
        while prefix.len() > 1
            && matches!(prefix.last().map(String::as_str), Some("objects" | "query" | "()"))
        {
            prefix.pop();
        }
        if prefix.iter().any(|s| s == "()") {
            return None;
        }
        let (target, _) = self.resolve_path(f, r.from_def, &prefix, true)?;
        let Target::Def(t) = target else { return None };
        self.def(t).rare().table.clone().map(|table| (table, write))
    }

    /// C++, in a file that includes sqlite_orm or ODB (or includes a file of
    /// the project that does): `storage.get_all<User>()`, `storage.insert(u)`,
    /// `db->load<person>(id)`, `db->persist(p)`: the model is the type argument,
    /// else the type of the first argument, a class of the project. Its table
    /// is the one ODB's `#pragma db object` gives it (`Def::table`), else the
    /// one a sqlite_orm `make_table` is made of it (`FileFacts::orm_tables`).
    fn cpp_orm_use(&self, f: usize, r: &RefFact) -> Option<(String, bool)> {
        let method = r.path.last()?.as_str();
        let write = if CPP_ORM_WRITES.contains(&method) {
            true
        } else if CPP_ORM_READS.contains(&method) {
            false
        } else {
            return None;
        };
        let orm = |g: usize| {
            self.files
                .decl(g)
                .imports()
                .iter()
                .any(|i| i.module.starts_with("sqlite_orm/") || i.module.starts_with("odb/"))
        };
        if !orm(f) && !self.scopes[f].imported.iter().any(|&g| g != f && orm(g)) {
            return None;
        }
        let t = if !r.rare().path_targs.is_empty() {
            self.type_of_path(f, r.from_def, &r.rare().path_targs, true)?
        } else {
            let arg = match r.hints.first().map(|a| &a.kind) {
                Some(crate::facts::Arg::Path(p)) => p.clone(),
                _ => return None,
            };
            self.value_type_of(f, r.from_def, &arg)?
        };
        let td = self.def(t);
        if !td.kind.is_class_like() {
            return None;
        }
        if let Some(table) = td.rare().table.clone() {
            return Some((table, write));
        }
        let name = td.name.clone();
        for &g in self.orm_table_files.get(&name).into_iter().flatten() {
            for (ty, table) in self.files.decl(g).orm_tables() {
                if *ty == name
                    && self.type_of_path(g, None, std::slice::from_ref(ty), true) == Some(t)
                {
                    return Some((table.clone(), write));
                }
            }
        }
        None
    }

    /// SeaORM: `cake::Entity::find()`, `Cake::find()` under `use
    /// …::cake::Entity as Cake`, `Entity::insert(m)` in the entity's own
    /// module. The macro writes `Entity`, so the table is the one the module's
    /// `Model` declares (`#[sea_orm(table_name = "cake")]`, `Def::table`).
    fn sea_orm_use(&self, f: usize, r: &RefFact) -> Option<(String, bool)> {
        let method = r.path.last()?.as_str();
        let write = match method {
            "find" | "find_by_id" | "find_related" | "find_also_related" | "find_with_related" => {
                false
            }
            "insert" | "insert_many" | "update" | "update_many" | "delete" | "delete_by_id"
            | "delete_many" => true,
            _ => return None,
        };
        let owner = &r.path[..r.path.len() - 1];
        let module: Vec<String> = match owner {
            [.., last] if last == "Entity" => owner[..owner.len() - 1].to_vec(),
            [alias] => {
                let imports = self.files.decl(f).imports();
                let i = imports.iter().find(|i| {
                    i.names.iter().any(|(n, a)| n == "Entity" && a.as_deref() == Some(alias))
                })?;
                i.module.split("::").map(str::to_string).collect()
            }
            _ => return None,
        };
        let files = if module.is_empty() {
            vec![f]
        } else {
            match self.resolve_path(f, r.from_def, &module, false)? {
                (Target::Module(files), _) => files,
                _ => return None,
            }
        };
        files.into_iter().find_map(|g| {
            self.files
                .decl(g)
                .defs()
                .iter()
                .find(|d| d.name == "Model" && d.parent.is_none())
                .and_then(|d| d.rare().table.clone())
                .map(|t| (t, write))
        })
    }

    /// Slick: a `TableQuery[Users]` value (`Def::table` with `SLICK_QUERY`)
    /// read (`users.result`, `users.filter(…)`) or written (`users += u`,
    /// `users.insertOrUpdate(u)`); its table is the one `Users` declares.
    fn slick_use(&self, f: usize, r: &RefFact) -> Option<(String, bool)> {
        let (head, write) = match (r.kind, r.path.as_slice()) {
            (RefKind::Write, [h]) => (h, true),
            (RefKind::Attr, [h, m]) if m == "result" => (h, false),
            (RefKind::Call, [h, m]) => {
                let write =
                    matches!(m.as_str(), "insertOrUpdate" | "insertOrUpdateAll" | "forceInsert");
                if !write && !matches!(m.as_str(), "filter" | "filterOpt" | "sortBy" | "take") {
                    return None;
                }
                (h, write)
            }
            _ => return None,
        };
        let (target, _) = self.resolve_path(f, r.from_def, std::slice::from_ref(head), true)?;
        let Target::Def(q) = target else { return None };
        let qd = self.def(q);
        let class = qd.rare().table.as_ref()?.strip_prefix(crate::resources::SLICK_QUERY)?;
        let class: Vec<String> = class.split('.').map(String::from).collect();
        let t = self.type_of_path(q.0, qd.parent, &class, true)?;
        let table = self.def(t).rare().table.clone()?;
        (!table.starts_with(crate::resources::SLICK_QUERY)).then_some((table, write))
    }

    /// GORM, in a file that imports it: `db.Create(&u)`, `db.Find(&users)`,
    /// `db.Model(&User{}).Where(…).Update(…)`, the model the argument (or the
    /// `Model(…)` of the chain) is, a struct of the project. Its table is what
    /// its `TableName()` returns (`Def::table` of that method), else GORM's
    /// own name for it (`gorm_table`).
    fn gorm_use(&self, f: usize, r: &RefFact) -> Option<(String, bool)> {
        let imports = self.files.decl(f).imports();
        if !imports
            .iter()
            .any(|i| i.module == "gorm.io/gorm" || i.module == "github.com/jinzhu/gorm")
        {
            return None;
        }
        let method = r.path.last()?.as_str();
        let write = if GORM_WRITES.contains(&method) {
            true
        } else if GORM_READS.contains(&method) {
            false
        } else {
            return None;
        };
        let first = |hints: &[crate::facts::ArgFact]| match hints.first().map(|a| &a.kind) {
            Some(crate::facts::Arg::Path(p)) => Some(p.clone()),
            _ => None,
        };
        // the argument, else what `Model(…)` earlier in the chain is given
        // (`db.Model(&u).Where(…).Count(&n)`: `n` is no model)
        let model = |arg: Option<Vec<String>>| {
            let arg = arg?;
            self.value_type_of(f, r.from_def, &arg)
                .or_else(|| self.elem_of(f, r.from_def, &arg).map(|(t, _)| t))
                .filter(|t| self.def(*t).kind == DefKind::Struct)
        };
        let chained = || {
            let at = r.path.iter().position(|s| s == "Model")?;
            if r.path.get(at + 1).map(String::as_str) != Some("()") || at + 2 >= r.path.len() {
                return None;
            }
            let head = &r.path[..=at];
            self.files[f]
                .refs
                .iter()
                .find(|x| x.kind == RefKind::Call && x.line == r.line && x.path == head)
                .and_then(|x| first(&x.hints))
        };
        let t = model(first(&r.hints)).or_else(|| model(chained()))?;
        let td = self.def(t);
        if td.kind != DefKind::Struct {
            return None;
        }
        let named =
            self.class_member(t, "TableName", 1).and_then(|m| self.def(m).rare().table.clone());
        Some((named.unwrap_or_else(|| gorm_table(&td.name)), write))
    }

    /// Of the overloads of `c`, the one other than `c` whose result has a
    /// member `next`, when `c`'s own has none and exactly one does.
    fn overload_giving(&self, c: DefRef, next: Option<&String>) -> Option<DefRef> {
        let next = next.filter(|s| !s.starts_with('[') && *s != "()")?;
        if !self.def(c).kind.is_callable() {
            return None;
        }
        let all = self.overloads(c);
        if all.len() < 2 {
            return None;
        }
        let gives = |o: DefRef| {
            self.return_type(o).is_some_and(|(r, _)| self.class_member(r, next, 4).is_some())
        };
        if gives(c) {
            return None;
        }
        let mut fit = all.into_iter().filter(|o| *o != c && gives(*o));
        match (fit.next(), fit.next()) {
            (Some(o), None) => Some(o),
            _ => None,
        }
    }

    /// The project type a variable, field or constant is declared with.
    fn declared_state_type(&self, p: DefRef) -> Option<(DefRef, Confidence)> {
        let def = self.def(p);
        let ty = def.declared_type.as_ref()?;
        let t = self.type_of_path(p.0, def.parent, ty, true)?;
        self.is_type_like(t).then_some((t, Confidence::Extracted))
    }

    /// The type of a variable from what constructs its value
    /// (`settings = Settings()`).
    fn state_type(&self, p: DefRef) -> Option<(DefRef, Confidence)> {
        let d = self.def(p);
        let path = d.value_path.as_ref()?;
        if d.declared_type.is_some() && self.files.decl(p.0).lang() == Some(Lang::Kotlin) {
            return None;
        }
        let t = self.type_of_path(p.0, d.parent, path, false)?;
        // Kotlin: a property's type is its initializer's, so one the value
        // constructs (`var total = Money(0)`) is that class
        let built = self.files.decl(p.0).lang() == Some(Lang::Kotlin)
            && path.len() == 1
            && self.def(t).kind.is_class_like();
        let conf = if built { Confidence::Extracted } else { Confidence::Inferred };
        self.is_type_like(t).then_some((t, conf))
    }

    /// Whether a variable is assigned something of the project's that the
    /// walk could name the start of (`express()`, `makeStore().open()`): not
    /// a literal, not a library's value.
    fn holds_project_value(&self, p: DefRef) -> bool {
        let d = self.def(p);
        let Some(head) = d.value_path.as_ref().and_then(|v| v.first()) else { return false };
        if matches!(head.as_str(), "self" | "super" | "()") || head.starts_with('[') {
            return false;
        }
        matches!(self.resolve_name(p.0, d.parent, head), Some(Target::Def(_) | Target::Module(_)))
    }

    fn source_of(&self, f: usize, r: &RefFact) -> String {
        if let Some(owner) = &r.rare().from_owner {
            if let Some(t) = self.type_named(f, owner) {
                if let Some(id) = self.node_id(t) {
                    return id.to_string();
                }
            }
            return self.hubs[f].to_string();
        }
        let defs = &self.files.decl(f).defs();
        let mut cur = r.from_def;
        // a field's type, or what its initializer calls, is its type's use
        // (a Swift computed property's body is its own)
        let swift = self.family[f] == Some(Family::Swift);
        // (and a Go package's `const` / `var`)
        let rust = matches!(self.family[f], Some(Family::Rust | Family::Go));
        let rust_item = |x: usize| {
            rust && matches!(defs[x].kind, DefKind::Constant | DefKind::Variable)
                && defs[x].parent.is_none_or(|p| !defs[p].kind.is_class_like())
        };
        while let Some(x) = cur {
            // (an extra definition that is a callable, RSpec's `let`, is
            // the source of its own block's uses)
            // (and so is a C# property with a body)
            let own = (swift || defs[x].computed) && r.kind != RefKind::Type
                // A C# property's attribute is the property's own use, even
                // though the property itself is an extra definition.
                || (self.family[f] == Some(Family::CSharp)
                    && defs[x].kind == DefKind::Property
                    && (r.kind == RefKind::Decorator || r.context == "attribute_constructor"))
                // (and a Kotlin property's annotation, `@get:Tag val item`)
                || (r.kind == RefKind::Decorator
                    && defs[x].kind.is_state()
                    && self.files.decl(f).lang() == Some(Lang::Kotlin))
                // (a Rust `const` / `static` item of a module: its type and
                // what its value names are its own, there being no type
                // around to have them)
                || (rust_item(x) && defs[x].extra)
                // A C scalar variable's initializer is the variable's own
                // use (`static int (*fp)(void) = helper;`). Aggregate
                // initializers keep their slot/dispatch attribution.
                || (self.files.decl(f).lang() == Some(Lang::C)
                    && defs[x].extra
                    && defs[x].kind == DefKind::Variable
                    && defs[x].parent.is_none()
                    && defs[x].value_path.as_ref() == Some(&r.path))
                // (a Python type alias of a module: the types its value
                // names are its own, `type Items = list[Item]`)
                || (self.family[f] == Some(Family::Python)
                    && defs[x].kind == DefKind::TypeAlias
                    && defs[x].parent.is_none_or(|p| !defs[p].kind.is_class_like()));
            let skip = defs[x].extra && !defs[x].kind.is_callable() && !own;
            if skip {
                cur = defs[x].parent;
                continue;
            }
            if let Some(id) = self.node_id((f, x)) {
                return id.to_string();
            }
            if defs[x].kind == DefKind::Extension {
                if let Some(t) = self.type_named(f, &defs[x].name) {
                    if let Some(id) = self.node_id(t) {
                        return id.to_string();
                    }
                }
            }
            cur = defs[x].parent;
        }
        self.hubs[f].to_string()
    }

    /// Whether `m` can be what a call of `base` runs: a method, written for
    /// as many parameters where the language tells methods of one name apart
    /// by them.
    fn overrides(&self, m: DefRef, base: DefRef) -> bool {
        let (x, y) = (self.def(m), self.def(base));
        let method = |d: &Def| d.kind.is_callable() && d.kind != DefKind::Constructor;
        // (Python `__helper`: mangled with its class, `_Base__helper`, so a
        // subclass's of the name is another attribute, 6.2.1)
        let private = (self.family[m.0] == Some(Family::Python)
            && y.name.starts_with("__")
            && !y.name.ends_with("__"))
            // (JS `#hook`: a private name is its class's alone, never
            // inherited: PrivateEnvironment)
            || (self.family[m.0] == Some(Family::Ecma) && y.name.starts_with('#'));
        if m == base || private || !method(x) || !method(y) || x.anonymous || y.anonymous {
            return false;
        }
        // what builds an object is called on the class that is named, never
        // through its base: each language's constructor by its own name
        let builds = match self.files.decl(m.0).lang() {
            Some(Lang::Python) => matches!(x.name.as_str(), "__init__" | "__new__"),
            Some(Lang::Ruby) => x.name == "initialize",
            Some(Lang::Php) => x.name == "__construct",
            _ => false,
        };
        if builds {
            return false;
        }
        // (JS / TS: a static method and an instance one are of two tables,
        // the class's and its prototype's)
        if self.family[m.0] == Some(Family::Ecma) && x.is_static != y.is_static {
            return false;
        }
        let counted = self.family[m.0].is_some_and(Family::overloads);
        !counted || x.params.is_none() || y.params.is_none() || x.params == y.params
    }

    /// Whether `m` is written with the parameters of `base`, where a count
    /// that agrees does not say so. In Swift the labels are part of a method's
    /// name (`request(_:didParse:)` is not `request(_:didCreate:)`), always;
    /// the types as written tell overloads apart, and are asked only when
    /// either type has several such methods of the name (`contested`).
    fn same_signature(&self, m: DefRef, base: DefRef, contested: bool) -> bool {
        let (x, y) = (&self.def(m).plist, &self.def(base).plist);
        if self.files.decl(m.0).lang() == Some(Lang::Swift)
            && !(x.len() == y.len() && x.iter().zip(y).all(|(p, q)| p.name == q.name))
        {
            return false;
        }
        !contested || self.same_parameters(m, base)
    }

    /// Python: `(a Protocol's method, the method a class of the Protocol's
    /// shape has for it)`. A class need not name a `typing.Protocol` to be
    /// one (PEP 544): it is one when it has every member the Protocol
    /// declares, and a call through the Protocol reaches its method. The
    /// evidence asked for is the whole shape: every member by name, and each
    /// method with the Protocol's parameters, by name and in order (what is
    /// written after them has a default or takes the rest). A class that
    /// names the Protocol as a base is `dispatch_pairs`'; another Protocol
    /// declares, it does not implement.
    fn protocol_pairs(&self) -> Vec<(DefRef, DefRef)> {
        const DEPTH: usize = 6;
        // (`Protocol`, `typing.Protocol`, and with its type parameters,
        // `Protocol[T]`, which the reader gives an index segment)
        let is_protocol = |c: DefRef| {
            let outer = self.def(c).parent;
            self.files.decl(c.0).decl_refs().any(|r| {
                let path = match r.path.split_last() {
                    Some((last, rest)) if last.starts_with('[') => rest,
                    _ => &r.path[..],
                };
                r.from_def == Some(c.1)
                    && r.kind == RefKind::Inherits
                    && path.last().is_some_and(|n| n == "Protocol")
                    && !matches!(
                        self.resolve_path(c.0, outer, path, true),
                        Some((Target::Def(_), _))
                    )
            })
        };
        let mut out: Vec<(DefRef, DefRef)> = Vec::new();
        for (f, facts) in self.files.iter().enumerate() {
            if self.family[f] != Some(Family::Python) {
                continue;
            }
            for (ci, c) in facts.defs.iter().enumerate() {
                let p = (f, ci);
                if !c.kind.is_class_like() || !is_protocol(p) {
                    continue;
                }
                let mut members: Vec<DefRef> = self.children[f]
                    .get(&ci)
                    .into_iter()
                    .flat_map(|m| m.values().flatten().map(|&d| (f, d)))
                    .filter(|&m| {
                        let d = self.def(m);
                        (d.kind.is_callable() || d.kind.is_state())
                            && !matches!(d.name.as_str(), "__init__" | "__new__")
                    })
                    .collect();
                members.sort_unstable();
                members.dedup();
                let methods: Vec<DefRef> =
                    members.iter().copied().filter(|&m| self.def(m).kind.is_callable()).collect();
                let Some(&first) = methods.first() else { continue };
                let mut owners: Vec<DefRef> = self
                    .by_name
                    .get(&self.def(first).name)
                    .into_iter()
                    .flatten()
                    .filter(|k| self.family[k.0] == Some(Family::Python))
                    .filter_map(|k| self.def(*k).parent.map(|x| (k.0, x)))
                    .filter(|&o| o != p && self.def(o).kind.is_class_like())
                    .collect();
                owners.sort_unstable();
                owners.dedup();
                for owner in owners {
                    if is_protocol(owner) || self.derives_from(owner, p, DEPTH) {
                        continue;
                    }
                    let shape: Option<Vec<(DefRef, DefRef)>> = members
                        .iter()
                        .map(|&m| {
                            let d = self.def(m);
                            let found = self
                                .class_member(owner, &d.name, DEPTH)
                                .filter(|x| self.family[x.0] == Some(Family::Python));
                            if d.kind.is_callable() {
                                found
                                    .filter(|&x| {
                                        self.def(x).kind.is_callable()
                                            && self.takes_the_parameters_of(x, m)
                                    })
                                    .map(|x| (m, x))
                            } else {
                                // an attribute: a member of the name, or a
                                // field the class's methods assign
                                (found.is_some() || self.field_of(owner, &d.name).is_some())
                                    .then_some((m, m))
                            }
                        })
                        .collect();
                    for (m, x) in shape.into_iter().flatten() {
                        if m != x {
                            out.push((m, x));
                        }
                    }
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Whether class `c` has `base` among its bases, `depth` levels up.
    fn derives_from(&self, c: DefRef, base: DefRef, depth: usize) -> bool {
        depth > 0
            && self.bases(c).into_iter().any(|b| b == base || self.derives_from(b, base, depth - 1))
    }

    /// Whether `m` is written with the parameters of `of`, by name and in
    /// order, and what it writes after them need not be given.
    fn takes_the_parameters_of(&self, m: DefRef, of: DefRef) -> bool {
        let (x, y) = (&self.def(m).plist, &self.def(of).plist);
        x.len() >= y.len()
            && x.iter().zip(y).all(|(p, q)| p.name == q.name)
            && x[y.len()..].iter().all(|p| p.optional || p.variadic)
    }

    /// `(base method, the method written for it)`: a type's method of the
    /// name of a method its base, interface, trait or mixin declares. A call
    /// of the base's method is a call of whichever of these the object has,
    /// and no call names them.
    ///
    /// The nearest base that declares the name answers; what it overrides in
    /// turn is its own pair. Go is left out: its interfaces are satisfied by
    /// shape, no type says which it implements, and an embedded type's method
    /// of the same name is hidden, not dispatched to.
    fn dispatch_pairs(&self) -> Vec<(DefRef, DefRef)> {
        const DEPTH: usize = 8;
        let mut out: Vec<(DefRef, DefRef)> = Vec::new();
        for (f, facts) in self.files.iter().enumerate() {
            let Some(fam) = self.family[f] else { continue };
            if fam == Family::Go {
                continue;
            }
            if fam == Family::Rust {
                // `impl Trait for Type { fn m }`: the methods written under
                // the `impl`, which the type need not be the project's
                // (`impl AsBody for &File`)
                fn bare_owner(owner: &str) -> &str {
                    owner
                        .split('<')
                        .next()
                        .unwrap_or(owner)
                        .rsplit(['.', ':'])
                        .next()
                        .unwrap_or(owner)
                }
                let mut impls: Vec<(u32, &str, DefRef)> = Vec::new();
                for r in &facts.refs {
                    let Some(owner) = r.rare().from_owner.as_deref() else { continue };
                    if r.kind != RefKind::Implements {
                        continue;
                    }
                    // The trait path is resolved from the inline module that
                    // holds the impl (`mod one { impl Show for i32 { … } }`).
                    let scope = facts
                        .defs
                        .iter()
                        .enumerate()
                        .filter(|(_, d)| {
                            d.kind == DefKind::Namespace
                                && d.start_byte <= r.byte
                                && r.byte < d.end_byte
                        })
                        .min_by_key(|(_, d)| d.end_byte - d.start_byte)
                        .map(|(i, _)| i);
                    *self.types_only.borrow_mut() = true;
                    let found = self.resolve_path(f, scope, &r.path, true);
                    *self.types_only.borrow_mut() = false;
                    if let Some((Target::Def(b), _)) = found {
                        impls.push((r.line, bare_owner(owner), b));
                    }
                }
                if impls.is_empty() {
                    continue;
                }
                impls.sort_by_key(|i| i.0);
                for (di, d) in facts.defs.iter().enumerate() {
                    let Some(owner) = d.rare().owner.as_deref().map(&bare_owner) else { continue };
                    // the `impl` the method is written under: the last one
                    // for its type that starts above it
                    let Some(&(_, _, b)) =
                        impls.iter().rev().find(|i| i.1 == owner && i.0 <= d.def_line)
                    else {
                        continue;
                    };
                    for base in self.members(b, &d.name) {
                        if self.overrides((f, di), base) {
                            out.push((base, (f, di)));
                        }
                    }
                }
                continue;
            }
            for (ci, c) in facts.defs.iter().enumerate() {
                if !c.kind.is_class_like() || c.anonymous || c.misread || c.block {
                    continue;
                }
                let c = (f, ci);
                let first = self.bases(c);
                if first.is_empty() {
                    continue;
                }
                let mut own: Vec<DefRef> = self.children[f]
                    .get(&ci)
                    .into_iter()
                    .flat_map(|m| m.values().flatten().map(|&d| (f, d)))
                    .collect();
                let cname = &self.def(c).name;
                for &m in self.owner_methods.get(&(fam, cname.clone())).into_iter().flatten() {
                    if self.owner_scope_matches(c, m) {
                        own.push(m);
                    }
                }
                own.sort_unstable();
                own.dedup();
                let counted = fam.overloads();
                for &m in &own {
                    let name = &self.def(m).name;
                    // the type's other methods of the name and as many parameters
                    let rivals = counted
                        && own.iter().any(|&o| {
                            o != m
                                && self.def(o).name == *name
                                && self.def(o).params == self.def(m).params
                                && self.overrides(o, m)
                        });
                    let mut level = first.clone();
                    let mut seen: HashSet<DefRef> = HashSet::from([c]);
                    for _ in 0..DEPTH {
                        level.retain(|b| seen.insert(*b));
                        if level.is_empty() {
                            break;
                        }
                        let mut next: Vec<DefRef> = Vec::new();
                        for &b in &level {
                            let mut found: Vec<DefRef> = self
                                .members(b, name)
                                .into_iter()
                                .filter(|&x| self.overrides(m, x))
                                .collect();
                            if counted {
                                let contested = rivals || found.len() > 1;
                                found.retain(|&x| self.same_signature(m, x, contested));
                            }
                            if found.is_empty() {
                                next.extend(self.bases(b));
                            } else {
                                out.extend(
                                    found
                                        .into_iter()
                                        .filter(|_| {
                                            // C# `new` hides a class member without
                                            // overriding it. Re-listing an interface,
                                            // however, deliberately maps it afresh.
                                            !(fam == Family::CSharp
                                                && self.def(m).is_new
                                                && self.def(b).kind != DefKind::Interface)
                                        })
                                        .map(|x| (x, m)),
                                );
                            }
                        }
                        level = next;
                    }
                }
                if fam == Family::CSharp {
                    // Listing an interface on a derived class can use a public
                    // implementation inherited from its base class. An own
                    // member wins only when the interface is listed again.
                    let interfaces: Vec<DefRef> = first
                        .iter()
                        .copied()
                        .filter(|b| self.def(*b).kind == DefKind::Interface)
                        .collect();
                    let classes: Vec<DefRef> = first
                        .iter()
                        .copied()
                        .filter(|b| self.def(*b).kind != DefKind::Interface)
                        .collect();
                    for interface in interfaces {
                        let names: Vec<String> = self.children[interface.0]
                            .get(&interface.1)
                            .into_iter()
                            .flat_map(|m| m.keys().cloned())
                            .collect();
                        for name in names {
                            let mapped_here = own.iter().any(|m| self.def(*m).name == name);
                            if mapped_here {
                                continue;
                            }
                            for base in self.members(interface, &name) {
                                let inherited = classes.iter().find_map(|b| {
                                    self.class_member(*b, &name, DEPTH).filter(|m| {
                                        let d = self.def(*m);
                                        !d.private
                                            && !d.explicit_interface
                                            && d.parent.is_some_and(|p| {
                                                self.def((m.0, p)).kind != DefKind::Interface
                                            })
                                            && self.overrides(*m, base)
                                            && self.same_signature(*m, base, true)
                                    })
                                });
                                if let Some(m) = inherited {
                                    out.push((base, m));
                                }
                            }
                        }
                    }
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    fn ext_node_id(
        &self,
        e: usize,
        rest: &[String],
        symbol: bool,
    ) -> (String, String, &'static str) {
        let exts = self.exts.borrow();
        let base = &exts[e];
        let label = if symbol && !rest.is_empty() {
            let sep = match base.eco {
                "crate" => "::",
                "php" => "\\",
                _ => ".",
            };
            format!("{}{}{}", base.label, sep, rest.join(sep))
        } else {
            base.label.clone()
        };
        (format!("ext_{}_{}", base.eco, slug(&label)), label, base.eco)
    }
}

/// A definition's local names declared more than once, sorted, each with
/// its locals in the order they are declared (`index_locals`).
type Shadows<'a> = Vec<(&'a str, Vec<usize>)>;

/// An edge the resolver proves: the graph's own (`graph::links::TypedEdge`),
/// kept as it is from a file's resolution to the write.
use crate::graph::links::TypedEdge as EdgeOut;

/// One edge per (source, target, relation), in the order they are first
/// given: the first site, the earliest time an import runs, the surest
/// confidence. By a hash of the three, the kept edges' own strings deciding
/// a match (no key copied); the edges kept in place.
#[derive(Default)]
struct OneEach {
    first: HashMap<u64, u32>,
    /// For each edge kept, the next kept with the same hash (`u32::MAX`: none).
    next: Vec<u32>,
    given: usize,
}

impl OneEach {
    fn hash(e: &EdgeOut) -> u64 {
        let mut h = trace::Fnv::new();
        h.write(e.source.as_bytes());
        h.sep();
        h.write(e.target.as_bytes());
        h.sep();
        h.write(e.relation.as_bytes());
        h.0
    }

    /// The edge of `kept` that is `e`'s (source, target, relation), if any.
    fn find(&self, kept: &[EdgeOut], h: u64, e: &EdgeOut) -> Option<usize> {
        let mut at = *self.first.get(&h)?;
        while at != u32::MAX {
            let k = &kept[at as usize];
            if k.relation == e.relation && k.source == e.source && k.target == e.target {
                return Some(at as usize);
            }
            at = self.next[at as usize];
        }
        None
    }

    fn merge(k: &mut EdgeOut, e: &EdgeOut) {
        k.confidence = k.confidence.min(e.confidence);
        k.sync = crate::concurrency::merge(k.sync, e.sync);
        if let (Some(a), Some(b)) = (k.runs, e.runs) {
            k.runs = Some(a.min(b));
        }
    }

    fn kept(&mut self, h: u64, at: usize) {
        let before = self.first.insert(h, at as u32);
        self.next.push(before.unwrap_or(u32::MAX));
    }

    /// Keeps one of each of `edges`, in place.
    fn all(&mut self, edges: &mut Vec<EdgeOut>) {
        self.given += edges.len();
        let mut w = 0;
        for i in 0..edges.len() {
            let h = Self::hash(&edges[i]);
            match self.find(&edges[..w], h, &edges[i]) {
                Some(k) => {
                    let (kept, rest) = edges.split_at_mut(i);
                    Self::merge(&mut kept[k], &rest[0]);
                }
                None => {
                    edges.swap(w, i);
                    self.kept(h, w);
                    w += 1;
                }
            }
        }
        edges.truncate(w);
    }

    /// One more edge, after `all`.
    fn push(&mut self, edges: &mut Vec<EdgeOut>, e: EdgeOut) {
        self.given += 1;
        let h = Self::hash(&e);
        match self.find(edges, h, &e) {
            Some(k) => Self::merge(&mut edges[k], &e),
            None => {
                self.kept(h, edges.len());
                edges.push(e);
            }
        }
    }
}

/// What resolving one file's references gives, before the files' results
/// are put together.
#[derive(Default)]
struct FileOut {
    edges: Vec<EdgeOut>,
    left: Vec<Value>,
    orm: Vec<(String, String, usize, u32, bool)>,
    ext: Vec<(String, String, &'static str)>,
    stats: ResolveStats,
    /// What resolving the file read (`trace.rs`).
    frame: trace::Flat,
}

/// The order the files' references are resolved in: file order, or for a
/// check that the order leaves the graph as it is (tests, benchmarks)
/// `GRAPHLORE_RESOLVE_ORDER=reverse` or `shuffle:SEED`.
fn resolve_order(n: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..n).collect();
    match std::env::var("GRAPHLORE_RESOLVE_ORDER").as_deref() {
        Ok("reverse") => order.reverse(),
        Ok(v) if v.starts_with("shuffle:") => {
            let seed: u64 = v["shuffle:".len()..].parse().unwrap_or(1);
            let key = |i: usize| {
                let mut h = seed ^ 0x9e37_79b9_7f4a_7c15;
                h ^= i as u64;
                h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
                h ^ (h >> 31)
            };
            order.sort_by_key(|&i| key(i));
        }
        _ => {}
    }
    order
}

/// Resident memory now, on stderr with `what` (a measurement:
/// `GRAPHLORE_TRACE_STATS=1`; `crate::measure`).
fn rss(what: &str) {
    crate::measure::rss(what);
}

/// Sizes of what each file's resolution read, on stderr (a measurement).
fn trace_stats(per_file: &[FileOut]) {
    let mut files: Vec<usize> = per_file.iter().map(|o| o.frame.files.len()).collect();
    let mut keys: Vec<usize> = per_file.iter().map(|o| o.frame.keys.len()).collect();
    let all = per_file.iter().filter(|o| o.frame.all).count();
    files.sort_unstable();
    keys.sort_unstable();
    let q =
        |v: &[usize], x: f64| v.get(((v.len() as f64 - 1.0) * x) as usize).copied().unwrap_or(0);
    eprintln!(
        "trace: {} files; files read p50 {} p90 {} p99 {} max {}; keys p50 {} p90 {} p99 {} max {}; reading all {}",
        per_file.len(),
        q(&files, 0.5),
        q(&files, 0.9),
        q(&files, 0.99),
        files.last().unwrap_or(&0),
        q(&keys, 0.5),
        q(&keys, 0.9),
        q(&keys, 0.99),
        keys.last().unwrap_or(&0),
        all
    );
}

/// What incremental resolution is given (`reuse.rs`): the hash of each
/// file's content, the last build's cache, the key of what every file's
/// resolution depends on beside what it reads, and where this build's cache
/// is written. With no key, nothing is reused and no cache is made.
#[derive(Default)]
pub struct Incremental<'a> {
    pub content: &'a [u64],
    pub previous: Option<&'a reuse::Stored>,
    pub key: Option<u64>,
    pub store: Option<&'a Path>,
}

impl FileOut {
    /// A file's stored resolution, its ids those `ids` holds where it has them.
    fn from_stored(s: &reuse::StoredFile, ids: &IdAllocator) -> FileOut {
        let edges = s
            .edges
            .iter()
            .map(|e| EdgeOut {
                source: ids.shared(&e.source),
                target: ids.shared(&e.target),
                relation: e.relation,
                confidence: if e.inferred { Confidence::Inferred } else { Confidence::Extracted },
                file: e.file as usize,
                line: e.line,
                context: e.context,
                runs: e.runs,
                sync: e.sync,
            })
            .collect();
        let orm = s
            .orm
            .iter()
            .map(|(t, src, f, line, w)| (t.clone(), src.clone(), *f as usize, *line, *w))
            .collect();
        let ext = s
            .ext
            .iter()
            .map(|(id, label, eco)| (id.clone(), label.clone(), crate::cache::intern(eco)))
            .collect();
        let frame = trace::Flat {
            files: s.files.clone().into_boxed_slice(),
            keys: s.keys.clone().into_boxed_slice(),
            all: s.all,
            used: s.used.clone().into_boxed_slice(),
        };
        FileOut {
            edges,
            left: Vec::new(),
            orm,
            ext,
            stats: ResolveStats { unresolved: s.unresolved, ..Default::default() },
            frame,
        }
    }

    fn to_stored(&self) -> reuse::StoredFile {
        reuse::StoredFile {
            edges: self
                .edges
                .iter()
                .map(|e| reuse::StoredEdge {
                    source: e.source.to_string(),
                    target: e.target.to_string(),
                    relation: e.relation,
                    inferred: e.confidence == Confidence::Inferred,
                    file: e.file as u32,
                    line: e.line,
                    context: e.context,
                    runs: e.runs,
                    sync: e.sync,
                })
                .collect(),
            orm: self
                .orm
                .iter()
                .map(|(t, src, f, line, w)| (t.clone(), src.clone(), *f as u32, *line, *w))
                .collect(),
            ext: self.ext.iter().map(|(a, b, c)| (a.clone(), b.clone(), c.to_string())).collect(),
            unresolved: self.stats.unresolved,
            files: self.frame.files.to_vec(),
            keys: self.frame.keys.to_vec(),
            all: self.frame.all,
            used: self.frame.used.to_vec(),
        }
    }

    /// `to_stored`, borrowed: what the cache writes, without a copy of every
    /// edge's strings (on a large repository that copy was a gigabyte of the
    /// build's peak).
    fn stored_view(&self) -> StoredFileView<'_> {
        StoredFileView {
            edges: &self.edges,
            orm: &self.orm,
            ext: &self.ext,
            unresolved: self.stats.unresolved,
            files: &self.frame.files,
            keys: &self.frame.keys,
            all: self.frame.all,
            used: &self.frame.used,
        }
    }
}

/// A `reuse::StoredFile` borrowed from a `FileOut`: the same fields in the
/// same order, so it serializes to the same bytes (the cache is read back as
/// the owned structure).
#[derive(serde::Serialize)]
struct StoredFileView<'a> {
    #[serde(serialize_with = "stored_edges")]
    edges: &'a [EdgeOut],
    #[serde(serialize_with = "stored_orm")]
    orm: &'a [(String, String, usize, u32, bool)],
    ext: &'a [(String, String, &'static str)],
    unresolved: usize,
    files: &'a [u32],
    keys: &'a [u64],
    all: bool,
    used: &'a [(u32, u32, u32)],
}

/// A `reuse::Stored` borrowed from the resolution that makes it.
#[derive(serde::Serialize)]
struct StoredView<'a> {
    key: u64,
    files: Vec<Option<StoredFileView<'a>>>,
    prints: &'a [u64],
    decl: &'a [u64],
    keys: &'a HashMap<u64, u64>,
}

fn stored_edges<S: serde::Serializer>(edges: &&[EdgeOut], s: S) -> Result<S::Ok, S::Error> {
    // (a `reuse::StoredEdge`'s fields, in its order)
    #[derive(serde::Serialize)]
    struct Edge<'a> {
        source: &'a str,
        target: &'a str,
        relation: &'static str,
        inferred: bool,
        file: u32,
        line: u32,
        context: &'static str,
        runs: &'a Option<Runs>,
        sync: u8,
    }
    s.collect_seq(edges.iter().map(|e| Edge {
        source: &e.source,
        target: &e.target,
        relation: e.relation,
        inferred: e.confidence == Confidence::Inferred,
        file: e.file as u32,
        line: e.line,
        context: e.context,
        runs: &e.runs,
        sync: e.sync,
    }))
}

#[allow(clippy::type_complexity)]
fn stored_orm<S: serde::Serializer>(
    orm: &&[(String, String, usize, u32, bool)],
    s: S,
) -> Result<S::Ok, S::Error> {
    s.collect_seq(orm.iter().map(|(t, src, f, line, w)| (t, src, *f as u32, *line, *w)))
}

/// One file's resolution: what it gave, whether it was the last build's, and
/// for `GRAPHLORE_REUSE_VERIFY` whether it was checked and what came out
/// otherwise.
#[derive(Default)]
struct FileRun {
    out: FileOut,
    reused: bool,
    verified: bool,
    differed: Option<String>,
}

/// Resolve file `f`'s references with `p` (or take them from the last build).
/// The object the method `t` is called on at the call `ri`, as flags of
/// its `calls` edge: `RECEIVER_NEW` when it was made just before (`Builder()
/// .parse(…)`, a chain on one, a fresh local, what a function that makes new
/// objects gives back), `RECEIVER_SELF` when it is the caller's own (`host(s)`,
/// `this.host(s)` in a method of the same class), 0 when it may be anything.
fn receiver(
    p: &Project,
    f: usize,
    facts: &FileFacts,
    calls_at: &HashMap<(usize, usize), (usize, DefRef)>,
    ri: usize,
    t: DefRef,
) -> u8 {
    use crate::concurrency::{RECEIVER_NEW, RECEIVER_SELF};
    let r = &facts.refs[ri];
    let Some(class) = p.def(t).parent.map(|c| (t.0, c)) else { return 0 };
    if !p.def(class).kind.is_class_like() {
        return 0;
    }
    match r.path.as_slice() {
        // the caller's own object: a method of the same class calls it
        [_] | [_, _] if r.path.len() == 1 || matches!(r.path[0].as_str(), "self" | "this") => {
            let defs = facts.defs.as_slice();
            let mut cur = r.from_def;
            while let Some(x) = cur {
                if defs[x].kind.is_class_like() {
                    return if (f, x) == class { RECEIVER_SELF } else { 0 };
                }
                cur = defs[x].parent;
            }
            0
        }
        // a local holding a new object
        [_, _] => {
            if crate::concurrency::flags_at(&facts.sync_ranges, r.byte) & crate::concurrency::FRESH
                != 0
            {
                RECEIVER_NEW
            } else {
                0
            }
        }
        // what the call before it in the chain gives back
        path => {
            let Some(k) = path.iter().rposition(|s| s == "()") else { return 0 };
            let Some(&(pi, made)) = calls_at.get(&(r.byte, k)) else { return 0 };
            if facts.refs[pi].path[..] != path[..k] {
                return 0;
            }
            let m = p.def(made);
            if m.kind.is_class_like() || m.kind == DefKind::Constructor || m.rare().returns_new {
                RECEIVER_NEW
            } else if m.kind.is_callable() && m.parent.map(|c| (made.0, c)) == Some(class) {
                // (a method of the same class, chained: `Builder().scheme(s).host(h)`)
                receiver(p, f, facts, calls_at, pi, made)
            } else {
                0
            }
        }
    }
}

fn resolve_file(
    p: &Project,
    files: &[FileFacts],
    f: usize,
    reuse_ok: &[bool],
    verify: bool,
    diagnose: bool,
    incremental: &Incremental<'_>,
) -> FileRun {
    p.forget();
    // an external node, in the order first seen in the file
    let ext_in = |seen: &mut Vec<(String, String, &'static str)>,
                  e: usize,
                  rest: &[String],
                  symbol: bool| {
        let (id, label, eco) = p.ext_node_id(e, rest, symbol);
        if !seen.iter().any(|s| s.0 == id) {
            seen.push((id.clone(), label, eco));
        }
        id
    };
    let facts = &files[f];
    let mut run = FileRun::default();
    let Some(fam) = p.family[f] else { return run };
    p.trace.current.set(f as u32);
    if reuse_ok[f] && !verify {
        if let Some(Some(stored)) = incremental.previous.map(|s| &s.files[f]) {
            run.out = FileOut::from_stored(stored, p.ids);
            // (the import uses it noted, which the imports' edges read)
            let mut used = p.used.borrow_mut();
            for &(a, b, c) in &stored.used {
                used.entry((a as usize, b as usize)).or_default().insert(c as usize);
            }
            run.reused = true;
            return run;
        }
    }
    let out = &mut run.out;
    p.trace.open();
    p.trace.file(f);
    let st = &mut out.stats;
    let mut instance_operator_at: Option<usize> = None;
    // the closures a callee runs under its own lock, and each state and
    // call edge's byte, which they may hold (`concurrency::held_at`)
    let mut held: Vec<(usize, usize)> = Vec::new();
    let mut sites: Vec<(usize, usize)> = Vec::new();
    // what each call at a byte resolved to, by the length of its path (the
    // receiver of a chain's next call), and the method calls whose receiver
    // `receiver` reads once every call is resolved
    let mut calls_at: HashMap<(usize, usize), (usize, DefRef)> = HashMap::new();
    let mut methods: Vec<(usize, usize, DefRef)> = Vec::new();
    for (ri, r) in facts.refs.iter().enumerate() {
        let src = p.source_of(f, r);
        // a data model's table, read or written through the ORM
        if let Some((table, write)) = p.orm_use(f, r) {
            out.orm.push((table, src.clone(), f, r.line, write));
        }
        let heritage = matches!(
            r.kind,
            RefKind::Inherits
                | RefKind::Implements
                | RefKind::Base
                | RefKind::MixesIn
                | RefKind::Embeds
        );
        let base_type_arg = fam == Family::CSharp && r.context == "base_type_arg";
        // (Python: a def's decorators, annotations and defaults are evaluated
        // where the `def` is written, in the scope around it — a class body
        // too — except a name of its own PEP 695 type parameters)
        let python_header = fam == Family::Python
            && matches!(
                r.context,
                "decorator" | "parameter_type" | "return_type" | "default" | "default_call"
            )
            && r.from_def.is_some_and(|d| {
                facts.defs[d].kind.is_callable()
                    && !(matches!(r.context, "parameter_type" | "return_type")
                        && r.path
                            .first()
                            .is_some_and(|h| facts.defs[d].rare().type_params.contains(h)))
            });
        // (TS: a parameter's and the result's types are read where the
        // function is written: a type its body declares is no name there;
        // its own type parameters are, NameResolver's function-like case)
        let ts_header = fam == Family::Ecma
            && matches!(r.context, "parameter_type" | "return_type")
            && r.from_def.is_some_and(|d| {
                facts.defs[d].kind.is_callable()
                    && !r.path.first().is_some_and(|h| facts.defs[d].rare().type_params.contains(h))
            });
        // (TS: what a decorator uses is read where the decorated definition
        // is written, not in it: a class's type parameters are no names in
        // its decorator)
        let ts_decorator = fam == Family::Ecma
            && r.from_def.is_some()
            && facts.decorator_spans.iter().any(|&(a, b)| a <= r.byte && r.byte < b);
        // (Kotlin: a class header's values — a parameter's default, a
        // superclass constructor's arguments, a delegation expression — are
        // read outside the instance: the constructor's parameters, then the
        // scope around the class, never a member)
        *p.site.borrow_mut() = Some((f, r.byte));
        let kotlin_header = facts.lang == Some(Lang::Kotlin)
            && !heritage
            && r.kind != RefKind::Type
            && facts.header_spans.iter().any(|&(a, b)| a <= r.byte && r.byte < b)
            && r.from_def.is_some_and(|d| {
                let c =
                    if facts.defs[d].kind.is_class_like() { Some(d) } else { facts.defs[d].parent };
                c.is_some_and(|c| {
                    facts.defs[c].kind.is_class_like()
                        && !r
                            .path
                            .first()
                            .is_some_and(|h| p.kotlin_plain_parameter(f, c, h).is_some())
                })
            });
        let scope_def = if ts_decorator {
            // (… nor are its members: `@color('red')` beside a method
            // `color` is the module's)
            let mut up = r.from_def.and_then(|d| facts.defs[d].parent);
            while let Some(u) = up.filter(|&u| facts.defs[u].kind.is_class_like()) {
                up = facts.defs[u].parent;
            }
            up
        } else if heritage || base_type_arg || python_header || ts_header {
            r.from_def.and_then(|d| facts.defs[d].parent)
        } else if kotlin_header {
            let d = r.from_def.unwrap_or_default();
            let c = if facts.defs[d].kind.is_class_like() { Some(d) } else { facts.defs[d].parent };
            c.and_then(|c| facts.defs[c].parent)
        } else {
            r.from_def
        };
        // attribute reads, values and bare Ruby names never fall back
        // to a name guess
        let state = matches!(r.kind, RefKind::Read | RefKind::Write);
        let strict = heritage
            || base_type_arg
            || state
            || matches!(r.kind, RefKind::Attr)
            || r.context == "implicit_call"
            || (fam == Family::CSharp && r.path == ["nameof"]);
        // a bare Ruby name that is a local is the local, not a call
        // (typed or not: `s = stubs; s.match(x)` calls nothing at `s`)
        // (only once the local exists: in Ruby the first assignment
        // the parser meets makes it, so a use above it is a call)
        if r.context == "implicit_call"
            && r.path.len() == 1
            && p.is_local_name(f, scope_def, &r.path[0])
            && !p.ruby_local_starts_after(f, scope_def, &r.path[0], r.byte)
        {
            continue;
        }
        // (`typeof x` in a type names the value `x`: a value meaning)
        *p.types_only.borrow_mut() =
            heritage || (r.kind == RefKind::Type && r.context != "type_query");
        *p.calling.borrow_mut() = matches!(r.kind, RefKind::Call | RefKind::New);
        *p.recv.borrow_mut() = r.recv.map(|i| (f, i));
        *p.args.borrow_mut() = r.args;
        *p.self_arg.borrow_mut() = r.self_arg;
        let is_call = matches!(r.kind, RefKind::Call | RefKind::New);
        *p.cur.borrow_mut() = is_call.then_some((f, ri));
        *p.site.borrow_mut() = Some((f, r.byte));
        *p.ref_kind.borrow_mut() = Some(r.kind);
        p.guessed.set(false);
        p.embedded_hit.set(None);
        p.cpp_operator_hit.set(None);
        let found = if let Some(place) = &r.rare().implicit {
            // Swift `.status(301)`: a static member of the type the
            // place it stands in asks for
            let saved = p.suspend();
            let found = p.implicit_member(f, scope_def, r, place);
            p.restore(saved);
            found
        } else if r.rare().from_owner.is_some() && heritage {
            p.resolve_path(f, None, &r.path, true)
        } else if r.context == "case_label" && r.path.len() >= 2 {
            // Java `case RED:`: the constant of the selector's enum, else
            // the constant expression the bare name is
            p.resolve_path(f, scope_def, &r.path, strict)
                .filter(
                    |(t, _)| matches!(t, Target::Def(d) if p.def(*d).kind == DefKind::EnumMember),
                )
                .or_else(|| p.resolve_path(f, scope_def, &r.path[r.path.len() - 1..], strict))
        } else if fam == Family::CSharp
            && (r.kind == RefKind::Decorator || r.context == "attribute_constructor")
        {
            p.csharp_attribute(f, scope_def, &r.path, strict)
        } else if fam == Family::CSharp
            && r.context == "operator"
            && r.path.len() >= 3
            && matches!(r.path[r.path.len() - 1].as_str(), "operator true" | "operator false")
            && matches!(r.path[r.path.len() - 2].as_str(), "operator&" | "operator|")
        {
            // `a && b`: `operator false` of the type that declares the `&`
            // chosen, not of a's own type (Roslyn's
            // `IsValidUserDefinedConditionalLogicalOperator`)
            let through = &r.path[..r.path.len() - 1];
            match p.resolve_path(f, scope_def, through, strict) {
                Some((Target::Def(bit), Confidence::Extracted))
                    if p.def(bit).kind.is_callable() =>
                {
                    p.def(bit)
                        .parent
                        .and_then(|c| p.best(p.members((bit.0, c), &r.path[r.path.len() - 1])))
                        .map(|t| (Target::Def(t), Confidence::Extracted))
                }
                _ => None,
            }
        } else if fam == Family::CSharp
            && r.path.last().is_some_and(|s| s.starts_with("operator checked "))
        {
            // a `checked` context takes the checked operator, else the
            // plain one (the standard's 12.8.20)
            p.resolve_path(f, scope_def, &r.path, strict).or_else(|| {
                let mut plain = r.path.clone();
                if let Some(last) = plain.last_mut() {
                    *last = format!("operator{}", &last["operator checked ".len()..]);
                }
                p.resolve_path(f, scope_def, &plain, strict)
            })
        } else if fam == Family::Python
            && is_call
            && r.path.len() == 1
            && p.is_local_name(f, scope_def, &r.path[0])
        {
            // calling an instance calls its class's `__call__` (3.3.6)
            let q = [r.path[0].clone(), "__call__".to_string()];
            p.python_protocol(f, scope_def, &q, strict)
                .or_else(|| p.resolve_path(f, scope_def, &r.path, strict))
        } else if facts.lang == Some(crate::lang::Lang::Cpp)
            && r.kind == RefKind::Call
            && r.path.len() == 1
        {
            p.cpp_unqualified_call(f, scope_def, r, strict)
        } else if facts.lang == Some(crate::lang::Lang::Cpp)
            && matches!(r.context, "operator" | "operator_reversed")
        {
            // C++20: an ordinary candidate beats a rewritten one. A reversed
            // equality candidate is considered only when the ordinary form
            // at the same expression did not resolve.
            // (a function written `= delete` / `= default` is no operator
            // the source calls: `db = Open()` assigns a pointer of the class)
            let resolve = |candidate: &RefFact| {
                p.python_protocol(f, scope_def, &candidate.path, strict)
                    .or_else(|| p.cpp_operator_adl(f, scope_def, candidate))
                    .filter(|(t, _)| !matches!(t, Target::Def(x) if p.def(*x).deleted))
            };
            let taken = (r.context == "operator_reversed")
                .then(|| {
                    facts.refs[..ri]
                        .iter()
                        .rev()
                        .find(|before| before.byte == r.byte && before.context == "operator")
                })
                .flatten()
                .is_some_and(|before| {
                    matches!(
                        resolve(before),
                        Some((Target::Def(t), Confidence::Extracted)) if p.def(t).kind.is_callable()
                    )
                });
            if taken {
                None
            } else {
                resolve(r)
            }
        } else if facts.lang == Some(crate::lang::Lang::Kotlin)
            && r.context == "operator"
            && r.path.last().is_some_and(|s| s.contains('|'))
        {
            // Kotlin `a += b`: `plusAssign`, else `plus` (each only a method
            // or extension of a's type)
            p.python_protocol(f, scope_def, &r.path, strict)
        } else if matches!(fam, Family::Python | Family::Lua) && r.context.starts_with("operator") {
            // the names Python tries in turn (`__iadd__|__add__`), each only
            // a method of the operand's type; a reflected one only where the
            // operand before it has none (`b.__radd__` of `a + b`); Lua's
            // metamethods the same way, the second operand's where the
            // first's metatable has none (§2.4)
            let before = (r.context == "operator_reflected")
                .then(|| ri.checked_sub(1).map(|i| &facts.refs[i]))
                .flatten()
                .filter(|b| b.byte == r.byte && b.context == "operator");
            let taken = before.is_some_and(|b| {
                matches!(
                    p.python_protocol(f, scope_def, &b.path, strict),
                    Some((Target::Def(t), Confidence::Extracted)) if p.def(t).kind.is_callable()
                )
            });
            if taken {
                None
            } else {
                p.python_protocol(f, scope_def, &r.path, strict)
            }
        } else if fam == Family::CSharp
            && r.context == "language_call"
            && r.path == ["int", "GetAwaiter"]
        {
            // `await 3`: a literal has no project definition to walk to; its
            // predefined type selects the extension before any name fallback.
            p.extension_method(f, "GetAwaiter", Some(&r.path[0]))
        } else if fam == Family::Elixir {
            p.elixir_ref(f, scope_def, r)
        } else {
            p.resolve_path(f, scope_def, &r.path, strict)
        };
        // C# 14: an operator no operand type declares is the one an
        // `extension` block in sight declares for the operand's type
        // (Roslyn's `BinaryOperatorExtensionOverloadResolution`)
        let extension_operator = || {
            if fam != Family::CSharp || r.context != "operator" || r.path.len() < 2 {
                return None;
            }
            let (name, operand) = r.path.split_last()?;
            let ty = p.type_of_path(f, scope_def, operand, false)?;
            let on = p.def(ty).name.clone();
            match p.extension_method(f, name, Some(&on)) {
                Some((Target::Def(t), Confidence::Extracted)) if p.in_extension_block(t) => {
                    Some((Target::Def(t), Confidence::Extracted))
                }
                _ => None,
            }
        };
        // (the type's own operator that the operands cannot take leaves no
        // best candidate either: an operand of a project type against a
        // predefined parameter type the operand's type declares no
        // conversion to, `Vec + Vec` beside `operator +(Vec, int)`)
        let own_inapplicable = |t: DefRef| {
            fam == Family::CSharp
                && r.context == "operator"
                && !p.in_extension_block(t)
                && r.hints.iter().zip(p.def(t).plist.iter()).any(|(hint, param)| {
                    let crate::facts::Arg::Path(arg) = &hint.kind else { return false };
                    if !param.ty.is_empty() || primitive(&param.written).is_none() {
                        return false;
                    }
                    p.type_of_path(f, scope_def, arg, false).is_some_and(|c| {
                        p.def(c).kind.is_class_like()
                            && p.best(p.members(c, &format!("operator {}", param.written)))
                                .is_none()
                    })
                })
        };
        let found = match found {
            None => extension_operator(),
            Some((Target::Def(t), conf)) if own_inapplicable(t) => {
                extension_operator().or(Some((Target::Def(t), conf)))
            }
            other => other,
        };
        let found =
            found.or_else(|| p.csharp_method_group_extension(f, scope_def, r)).or_else(|| {
                (fam == Family::CSharp && is_call && r.path.len() == 1)
                    .then(|| p.csharp_delegate_local(f, scope_def, &r.path[0]))
                    .flatten()
                    .map(|t| (Target::Def(t), Confidence::Extracted))
            });
        // Kotlin: every class has `Any`'s `hashCode`, `toString` and
        // `equals`; a bare call of one inside a class (from an instance) is
        // the instance's, never a top-level function of the name
        let found = match &found {
            Some((Target::Def(t), _))
                if facts.lang == Some(crate::lang::Lang::Kotlin)
                    && is_call
                    && r.path.len() == 1
                    && matches!(r.path[0].as_str(), "hashCode" | "toString" | "equals")
                    && p.def(*t).parent.is_none()
                    && p.class_of(f, scope_def).is_some_and(|c| {
                        !p.def(c).is_static && p.class_member(c, &r.path[0], 4).is_none()
                    }) =>
            {
                None
            }
            _ => found,
        };
        // Kotlin `j.double()` beside `val double: Job.() -> Int`: the local
        // of extension-function type is nearer than an extension of the name
        // (an invoke of the local, which names nothing of the project)
        let found = match &found {
            Some((Target::Def(t), _))
                if facts.lang == Some(crate::lang::Lang::Kotlin)
                    && is_call
                    && r.path.len() >= 2
                    && p.def(*t).rare().receiver.is_some()
                    && r.path.last().is_some_and(|m| p.is_local_name(f, scope_def, m)) =>
            {
                None
            }
            _ => found,
        };
        // Kotlin's invoke convention: calling a value, an object, an
        // interface (its companion), `this` or a call's result calls the
        // `invoke` of its type (the specification's "Callables and
        // `invoke` convention")
        let found = if facts.lang == Some(crate::lang::Lang::Kotlin)
            && r.kind == RefKind::Call
            && r.context == "call"
        {
            let invoke = || {
                let mut q = r.path.clone();
                q.push("invoke".into());
                match p.resolve_path(f, scope_def, &q, strict) {
                    Some((Target::Def(m), Confidence::Extracted))
                        if p.def(m).kind.is_callable() =>
                    {
                        Some((Target::Def(m), Confidence::Extracted))
                    }
                    _ => None,
                }
            };
            match &found {
                Some((Target::Def(t), _)) if p.def(*t).kind.is_callable() => found,
                Some((Target::Def(t), _)) if p.def(*t).kind.is_class_like() => {
                    // (no constructor takes the arguments: an `object`, or an
                    // interface's companion)
                    let constructed = p.def(*t).kind != DefKind::Interface
                        && r.path != ["self"]
                        && (r.args.unwrap_or(0) == 0
                            || !p.def(*t).plist.is_empty()
                            || !p.constructors(*t).is_empty());
                    if constructed {
                        found
                    } else {
                        invoke().or(found)
                    }
                }
                _ => invoke().or(found),
            }
        } else {
            found
        };
        // (TypeScript `x: Repo | Other`: `x.find()` is each type's find)
        let mut union_rest: Vec<DefRef> = Vec::new();
        // (Python `x: Repo | Other`, `Union[Repo, Other]`: the same)
        let found = if matches!(fam, Family::Ecma | Family::Python)
            && matches!(r.kind, RefKind::Call | RefKind::Attr | RefKind::Read | RefKind::Write)
        {
            let members = p.union_members(f, scope_def, &r.path);
            match members.split_first() {
                Some((first, rest)) => {
                    union_rest = rest.to_vec();
                    Some((Target::Def(*first), Confidence::Extracted))
                }
                None => found,
            }
        } else {
            found
        };
        *p.types_only.borrow_mut() = false;
        *p.calling.borrow_mut() = false;
        *p.recv.borrow_mut() = None;
        // (Objective-C dot syntax `c.on`: a property is read and written
        // through its accessors, named by `getter=` / `setter=`,
        // SemaObjCProperty's ActOnProperty; a `setter` use that finds no
        // property is the `setOn:` beside it)
        let found = match found {
            Some((Target::Def(t), conf))
                if facts.lang == Some(Lang::ObjC)
                    && is_call
                    && (r.context == "setter" || r.path.last() != Some(&p.def(t).name)) =>
            {
                let setter = r.context == "setter";
                let prop = r.path.last().map(String::as_str).unwrap_or_default();
                match p.objc_accessor(t, prop, setter) {
                    Some(a) => Some((Target::Def(a), conf)),
                    None if setter => None,
                    None => Some((Target::Def(t), conf)),
                }
            }
            Some(_) if facts.lang == Some(Lang::ObjC) && r.context == "setter" => None,
            other => other,
        };
        // which of several overloads: the one the arguments are for
        let mut tied: Vec<DefRef> = Vec::new();
        let found = match found {
            Some((Target::Def(m), conf))
                if fam != Family::Elixir
                    && (is_call
                        || (fam == Family::CSharp
                            && r.kind == RefKind::Indirect
                            && (!r.rare().delegate_params.is_empty()
                                || r.rare().delegate_type.is_some())))
                    && p.def(m).kind.is_callable()
                    && r.path.last().is_some_and(|s| s != "()") =>
            {
                *p.recv.borrow_mut() = r.recv.map(|i| (f, i));
                let picked = p.pick_overload(f, scope_def, m, r);
                *p.recv.borrow_mut() = None;
                // (none can take it: Objective-C's class message to a class
                // whose methods of the name are all instance methods)
                let nothing = p.files.decl(f).lang() == Some(Lang::ObjC)
                    && !p.objc_message_fits(f, scope_def, picked[0], r);
                tied = picked[1..]
                    .iter()
                    .copied()
                    .filter(|other| {
                        fam != Family::CSharp
                            || p.def(m).rare().receiver.is_none()
                            || p.def(*other).rare().receiver == p.def(m).rare().receiver
                    })
                    .collect();
                // one of several that fit alike: each is a guess
                let conf = if tied.is_empty() { conf } else { Confidence::Inferred };
                // the one method of the name the arguments rule out, in a
                // class with a library's base: the library's overload is
                // the one called (Panache's `count(String, Object...)` beside
                // the project's `count(List, List, List)`)
                if nothing
                    || (tied.is_empty() && p.library_overload_meant(f, scope_def, picked[0], r))
                {
                    None
                } else {
                    Some((Target::Def(picked[0]), conf))
                }
            }
            other => other,
        };
        tied.extend(union_rest);
        let found = match found {
            Some((Target::Def(m), conf)) if fam == Family::Rust && is_call => {
                Some((Target::Def(p.rust_inline_trait_declaration(m).unwrap_or(m)), conf))
            }
            other => other,
        };
        // `io.Copy(&f.basicWriter, r)`: the embedded field itself,
        // no use of its type
        if let Some(e) = p.embedded_hit.take() {
            if matches!(&found, Some((Target::Def(t), _)) if *t == e)
                && matches!(r.kind, RefKind::Read | RefKind::Attr)
            {
                *p.args.borrow_mut() = None;
                *p.self_arg.borrow_mut() = false;
                *p.cur.borrow_mut() = None;
                *p.site.borrow_mut() = None;
                *p.ref_kind.borrow_mut() = None;
                continue;
            }
        }
        *p.args.borrow_mut() = None;
        *p.self_arg.borrow_mut() = false;
        *p.cur.borrow_mut() = None;
        *p.site.borrow_mut() = None;
        *p.ref_kind.borrow_mut() = None;
        // C# `Ensure.NotNull(x)`, `KnownHeaders.Accept`: the type a
        // static member is reached through is used too (as C and
        // C++'s scoped paths are)
        if fam == Family::CSharp
            && r.path.len() >= 2
            && matches!(r.kind, RefKind::Call | RefKind::Attr | RefKind::Read | RefKind::Write)
            && matches!(&found, Some((Target::Def(_), _)))
            && !matches!(r.path[0].as_str(), "self" | "super" | "base" | "()")
            && !p.is_local_name(f, scope_def, &r.path[0])
        {
            if let Some((Target::Def(c), Confidence::Extracted)) =
                p.resolve_path(f, scope_def, &r.path[..1], true)
            {
                // (written with no type argument: of `Maybe` and
                // `Maybe<T>`, the one that takes none)
                let c = if p.def(c).rare().type_params.is_empty() {
                    c
                } else {
                    p.fqn_of(c.0, c.1)
                        .and_then(|fq| {
                            p.fqn.get(&fq)?.iter().copied().find(|o| {
                                p.def(*o).kind.is_class_like()
                                    && p.def(*o).rare().type_params.is_empty()
                            })
                        })
                        .unwrap_or(c)
                };
                if p.def(c).kind.is_class_like() {
                    if let Some(id) = p.node_id(c).filter(|id| *id != src) {
                        out.edges.push(EdgeOut {
                            source: p.shared(&src),
                            target: p.shared(id),
                            relation: "references",
                            confidence: Confidence::Extracted,
                            file: f,
                            line: r.line,
                            context: "static",
                            runs: None,
                            sync: 0,
                        });
                    }
                }
            }
        }
        // C++ `h->Run()` of a smart pointer: its `operator->` is called too
        if let Some(op) = p.cpp_operator_hit.take() {
            if matches!(&found, Some((Target::Def(_), _))) {
                if let Some(id) = p.node_id(op).filter(|id| *id != src) {
                    out.edges.push(EdgeOut {
                        source: p.shared(&src),
                        target: p.shared(id),
                        relation: "calls",
                        confidence: Confidence::Extracted,
                        file: f,
                        line: r.line,
                        context: "operator",
                        runs: None,
                        sync: 0,
                    });
                }
            }
        }
        // Kotlin: a class and a function of one name in one file
        // (`class Cfg(val n: Int)`, `fun Cfg(s: String)`): the call is the
        // one whose parameters the arguments fit, the class on a tie
        let found = match found {
            Some((Target::Def(t), conf))
                if facts.lang == Some(crate::lang::Lang::Kotlin)
                    && r.kind == RefKind::Call
                    && r.path.len() == 1
                    && r.args.is_some()
                    && p.def(t).parent.is_none() =>
            {
                let name = p.def(t).name.clone();
                let cands: Vec<DefRef> = p.top[t.0]
                    .get(&name)
                    .into_iter()
                    .flatten()
                    .map(|&i| (t.0, i))
                    .filter(|c| {
                        let k = p.def(*c).kind;
                        (k.is_class_like() && p.def(*c).params.is_some()) || k.is_callable()
                    })
                    .collect();
                let mixed = cands.iter().any(|c| p.def(*c).kind.is_class_like())
                    && cands.iter().any(|c| p.def(*c).kind.is_callable());
                let best = mixed
                    .then(|| {
                        cands
                            .iter()
                            .filter_map(|c| p.fit(f, scope_def, *c, r).map(|s| (*c, s)))
                            .max_by_key(|(c, s)| (*s, p.def(*c).kind.is_class_like()))
                            .map(|(c, _)| c)
                    })
                    .flatten();
                Some((Target::Def(best.unwrap_or(t)), conf))
            }
            other => other,
        };
        // Kotlin `bar(::foo)`: of foo's overloads, the one the function type
        // bar's parameter is written with takes (`(Double) -> Double`)
        let found = match found {
            Some((Target::Def(t), conf))
                if facts.lang == Some(crate::lang::Lang::Kotlin)
                    && r.kind == RefKind::Indirect
                    && r.context == "argument"
                    && p.def(t).kind.is_callable() =>
            {
                let mut all = p.overloads(t);
                if !all.contains(&t) {
                    all.push(t);
                }
                let picked = (all.len() > 1)
                    .then(|| p.kotlin_reference_overload(f, scope_def, r, &all))
                    .flatten();
                Some((Target::Def(picked.unwrap_or(t)), conf))
            }
            other => other,
        };
        // Kotlin: a type alias called or written as a base is the class it
        // names (`Poly(4)`, `class Tri : Poly(3)`); the alias is used. C++:
        // a typedef constructed or named by a mem-initializer likewise
        // (C++ `static_cast<Kind>(c)`: an enumeration has no constructor)
        if r.context == "conversion"
            && matches!(&found, Some((Target::Def(t), _)) if p.def(*t).kind == DefKind::Enum)
        {
            continue;
        }
        let cpp_new = facts.lang == Some(crate::lang::Lang::Cpp) && r.kind == RefKind::New;
        // (Objective-C `@interface Sub : Alias`: a typedef or
        // @compatibility_alias names the class it stands for,
        // ActOnSuperClassOfClassInterface)
        let objc_super = facts.lang == Some(crate::lang::Lang::ObjC) && r.kind == RefKind::Inherits;
        // C++ `Holder() : part(1, 2)`: a member of class type is initialized
        // by the constructor of its class that fits the arguments
        if cpp_new
            && r.context == "mem_init"
            && r.path.len() == 1
            && !matches!(&found, Some((Target::Def(t), _)) if p.def(*t).kind.is_class_like())
        {
            let class = p.class_of(f, scope_def);
            let held = class
                .and_then(|c| p.class_member(c, &r.path[0], 4))
                .filter(|m| p.def(*m).kind.is_state())
                .and_then(|m| p.held_type(m))
                .filter(|c| p.def(*c).kind.is_class_like());
            if let Some(c) = held {
                let built = p.constructors(c);
                let scored: Vec<(DefRef, i32)> = built
                    .iter()
                    .filter_map(|k| p.fit(f, scope_def, *k, r).map(|s| (*k, s)))
                    .collect();
                let fits = p.exact_first(p.top_fits(&scored), r);
                let one = if built.len() == 1 {
                    built.first()
                } else if fits.len() == 1 {
                    fits.first()
                } else {
                    None
                };
                if let Some(id) = one.and_then(|k| p.node_id(*k)).filter(|id| *id != src) {
                    out.edges.push(EdgeOut {
                        source: p.shared(&src),
                        target: p.shared(id),
                        relation: "calls",
                        confidence: Confidence::Extracted,
                        file: f,
                        line: r.line,
                        context: "constructor",
                        runs: None,
                        sync: 0,
                    });
                }
                continue;
            }
        }
        let found = match found {
            Some((Target::Def(t), conf))
                if (facts.lang == Some(crate::lang::Lang::Kotlin) || cpp_new || objc_super)
                    && matches!(
                        r.kind,
                        RefKind::Call
                            | RefKind::New
                            | RefKind::Inherits
                            | RefKind::Implements
                            | RefKind::Base
                    )
                    && r.path.len() == 1 =>
            {
                let aliased =
                    if cpp_new || objc_super { p.c_aliased(t) } else { p.kotlin_aliased(t) };
                match aliased {
                    Some(a) => {
                        if let Some(id) = p.node_id(t).filter(|id| *id != src) {
                            out.edges.push(EdgeOut {
                                source: p.shared(&src),
                                target: p.shared(id),
                                relation: "references",
                                confidence: conf,
                                file: f,
                                line: r.line,
                                context: "alias",
                                runs: None,
                                sync: 0,
                            });
                        }
                        Some((Target::Def(a), conf))
                    }
                    None => Some((Target::Def(t), conf)),
                }
            }
            other => other,
        };
        // a guess by name alone on another object never links a
        // definition to itself: `base.evaluate()` inside `evaluate()`
        // is a wrapper handing on to what it wraps
        if p.guessed.get() && tied.is_empty() && r.path.len() >= 2 {
            if let Some((Target::Def(t), Confidence::Inferred)) = &found {
                if t.0 == f && r.from_def == Some(t.1) {
                    continue;
                }
            }
        }
        // C# 14: an instance operator (`void operator +=(T)`, `void operator
        // ++()`) found for the operand is the one the expression calls: the
        // static operator asked after it at the same place is not
        if fam == Family::CSharp && r.context == "operator" {
            if instance_operator_at == Some(r.byte) {
                continue;
            }
            let last = r.path.last().map(String::as_str).unwrap_or_default();
            let instance_form = matches!(last, "operator++" | "operator--") && r.args == Some(0)
                || (last.ends_with('=')
                    && !matches!(last, "operator==" | "operator!=" | "operator<=" | "operator>="));
            if instance_form {
                // Roslyn tries an instance compound operator only for an
                // assignable variable. A field qualifies; a property or an
                // indexer does not, so its static binary operator remains.
                let operand = &r.path[..r.path.len() - 1];
                let variable = !operand.last().is_some_and(|s| s == crate::refs::INDEXER)
                    && (operand.len() < 2
                        || !matches!(
                            p.resolve_path(f, scope_def, operand, true),
                            Some((Target::Def(v), _))
                                if p.def(v).kind.is_state() && !p.def(v).field
                        ));
                if !variable {
                    continue;
                }
                match &found {
                    Some((Target::Def(t), Confidence::Extracted))
                        if p.def(*t).kind.is_callable() && !p.def(*t).is_static =>
                    {
                        instance_operator_at = Some(r.byte);
                    }
                    _ => continue,
                }
            }
        }
        // C#: a method group is a method; a name that turns out to be a
        // value (`(Parsed<T>)result`, `var p = other;`) is none
        if fam == Family::CSharp
            && r.context == "method_group"
            && !matches!(&found, Some((Target::Def(t), _)) if p.def(*t).kind.is_callable())
        {
            continue;
        }
        // a Kotlin operator (`a + b`) is the operator of a's type, never
        // a guess by its name (`plus` of some other type)
        if (matches!(
            r.context,
            "operator" | "operator_reflected" | "operator_reversed" | "language_call"
        ) || r.context.starts_with("indexer"))
            && !matches!(
                &found,
                Some((Target::Def(t), Confidence::Extracted)) if p.def(*t).kind.is_callable()
            )
        {
            continue;
        }
        // Rust: of two impls of an operator's trait for one type (`impl Add
        // for Stats`, `impl Add<&Stats> for Stats`) the operand types pick,
        // which the facts do not say; and an impl for a library's type
        // (`impl Index<Match> for [u8]`) is one of its many indexings
        if r.context == "operator" && p.family[f] == Some(Family::Rust) {
            if let Some((Target::Def(t), _)) = &found {
                let key = qual_key(Family::Rust, &p.def(*t).qualname);
                let several = p.by_qual.get(&key).is_some_and(|v| v.len() > 1);
                if several || p.class_of(t.0, Some(t.1)).is_none() {
                    continue;
                }
            }
        }
        // a local called (`handler(x)`, `builder::add`) is the value
        // it holds being called, not its type being constructed
        if is_call && r.path.len() == 1 && p.is_local_name(f, scope_def, &r.path[0]) {
            if let Some((Target::Def(t), _)) = &found {
                if p.def(*t).kind.is_class_like() {
                    continue;
                }
            }
        }
        let built_type = match &found {
            Some((Target::Def(t), _)) if p.def(*t).kind.is_class_like() => Some(*t),
            _ => None,
        };
        // C#: a type is told from its namesakes by the number of type
        // arguments it is written with (`RestResponse` beside
        // `RestResponse<T>`); one written with arguments is never a
        // type that takes none (`List<string>` beside a class `List`)
        let found = match (found, r.arity) {
            (Some((Target::Def(m), conf)), Some(want))
                if fam == Family::CSharp && p.def(m).kind.is_callable() =>
            {
                let class = p.def(m).parent.map(|parent| (m.0, parent));
                let corrected = class.and_then(|c| {
                    if !p.def(c).kind.is_class_like()
                        || p.def(c).rare().type_params.len() == usize::from(want)
                    {
                        return Some(m);
                    }
                    let fq = p.fqn_of(c.0, c.1)?;
                    let other = p.fqn.get(&fq)?.iter().copied().find(|o| {
                        p.def(*o).kind.is_class_like()
                            && p.def(*o).rare().type_params.len() == usize::from(want)
                    })?;
                    p.best(p.members(other, &p.def(m).name))
                });
                Some((Target::Def(corrected.unwrap_or(m)), conf))
            }
            (Some((Target::Def(t), conf)), Some(want))
                if fam == Family::CSharp && p.def(t).kind.is_class_like() =>
            {
                let want = usize::from(want);
                let has = p.def(t).rare().type_params.len();
                let other = || {
                    let fq = p.fqn_of(t.0, t.1)?;
                    p.fqn.get(&fq)?.iter().copied().find(|o| {
                        p.def(*o).kind.is_class_like() && p.def(*o).rare().type_params.len() == want
                    })
                };
                if has == want {
                    Some((Target::Def(t), conf))
                } else if let Some(o) = other() {
                    Some((Target::Def(o), conf))
                } else if want > 0 && has == 0 {
                    None
                } else {
                    Some((Target::Def(t), conf))
                }
            }
            (found, _) => found,
        };
        // Rust: `self.proxy` with no call is the field, beside a method of
        // its name. C#'s expression-bodied properties have a callable body
        // definition beside their property definition; a read means the latter.
        let found = match found {
            Some((Target::Def(t), conf))
                if matches!(r.kind, RefKind::Attr | RefKind::Read | RefKind::Write)
                    && r.path.len() >= 2
                    && matches!(fam, Family::Rust | Family::CSharp)
                    && p.def(t).kind.is_callable() =>
            {
                let name = p.def(t).name.clone();
                let field = p.class_of(t.0, Some(t.1)).and_then(|c| {
                    p.members(c, &name).into_iter().find(|m| p.def(*m).kind == DefKind::Property)
                });
                Some((Target::Def(field.unwrap_or(t)), conf))
            }
            other => other,
        };
        // Java: fields and methods are names of two kinds (JLS 6.5.2): a name
        // used as a value is the field beside a method of its name, a name
        // called the method beside a field of its name
        // (Kotlin likewise: `r.name` read is the property beside `fun
        // name(…)`, a call of the name the function)
        let java = facts.lang == Some(crate::lang::Lang::Java);
        let kotlin_names = facts.lang == Some(crate::lang::Lang::Kotlin);
        let found = match found {
            Some((Target::Def(t), conf)) if java || kotlin_names => {
                // (a bare name passed as an argument is a value too; the
                // state walk reads it: a Kotlin one is a callable reference)
                let passed = java && r.kind == RefKind::Indirect && r.context == "argument";
                let value =
                    passed || matches!(r.kind, RefKind::Attr | RefKind::Read | RefKind::Write);
                let swap = if value && p.def(t).kind.is_callable() {
                    Some(true)
                } else if is_call && r.kind == RefKind::Call && p.def(t).kind.is_state() {
                    Some(false)
                } else {
                    None
                };
                let other = swap.and_then(|want_state| {
                    let name = p.def(t).name.clone();
                    let c = p.class_of(t.0, Some(t.1))?;
                    p.members(c, &name).into_iter().find(|m| {
                        let k = p.def(*m).kind;
                        if want_state {
                            k.is_state()
                        } else {
                            k.is_callable()
                        }
                    })
                });
                match other {
                    Some(_) if passed => None,
                    _ => Some((Target::Def(other.unwrap_or(t)), conf)),
                }
            }
            other => other,
        };
        // Go: a package variable of function type wins over a method of the
        // same name for a bare call (`handler()` is not `T.handler`).
        let found = if fam == Family::Go && is_call && r.path.len() == 1 {
            p.files
                .decl(f)
                .defs()
                .iter()
                .enumerate()
                .find(|(_, d)| d.kind.is_state() && d.parent.is_none() && d.name == r.path[0])
                .map(|(i, _)| (Target::Def((f, i)), Confidence::Extracted))
                .or(found)
        } else {
            found
        };
        // C: a tag is a name space of its own (C 6.2.3): a value named
        // `table` is the object, never `struct table`
        let found = match found {
            Some((Target::Def(t), _))
                if r.kind == RefKind::Read
                    && r.path.len() == 1
                    && p.def(t).kind.is_class_like()
                    && p.files.decl(f).lang() == Some(Lang::C) =>
            {
                p.files
                    .decl(f)
                    .defs()
                    .iter()
                    .enumerate()
                    .find(|(_, d)| d.kind.is_state() && d.parent.is_none() && d.name == r.path[0])
                    .map(|(i, _)| (Target::Def((f, i)), Confidence::Extracted))
            }
            other => other,
        };
        // a callable of the project's the use names (what a spawn runs)
        let mut runs_callable = false;
        let mut called: Option<DefRef> = None;
        let (target, relation, conf) = match found {
            Some((Target::Def(t), conf)) => {
                // `throw ParserError.noValue("x")`: a case built with
                // what it carries is a use of its enum, and so is a
                // case named as a value (`return Color.Red`)
                // (TS `kind: ShapeKind.Circle`: an enum member's literal type,
                // a use of the enum)
                let made = (matches!(
                    r.kind,
                    RefKind::Call | RefKind::New | RefKind::Attr | RefKind::Read | RefKind::Type
                ) && p.def(t).kind == DefKind::EnumMember
                    && r.context != "case_label"
                    // C++: keep the enumerator itself as the target. It is
                    // both a named member and a constant value, represented
                    // by a reference and a read below.
                    && p.files.decl(f).lang() != Some(Lang::Cpp)
                    // (C `RED`: a constant of the file, read below)
                    && !(r.kind == RefKind::Read
                        && r.path.len() == 1
                        && p.files.decl(f).lang() == Some(Lang::C)))
                .then(|| p.def(t).parent.map(|e| (t.0, e)))
                .flatten()
                .filter(|e| p.def(*e).kind.is_class_like());
                let (t, kind) = match made {
                    Some(e) => (e, RefKind::Type),
                    None => (t, r.kind),
                };
                // JS `this.find = function () { … }`, then `r.find()`: the
                // property called is the function its value is
                let t = if fam == Family::Ecma && kind == RefKind::Call && p.def(t).kind.is_state()
                {
                    let (line, end, name) =
                        (p.def(t).def_line, p.def(t).end_line, p.def(t).name.clone());
                    p.files
                        .decl(t.0)
                        .defs()
                        .iter()
                        .position(|d| {
                            d.kind.is_callable()
                                && d.def_line == line
                                && d.end_line == end
                                && d.name == name
                        })
                        .map_or(t, |i| (t.0, i))
                } else {
                    t
                };
                let Some(id) = p.node_id(t) else { continue };
                let tk = p.def(t).kind;
                let cpp_enum_initializer = p.files.decl(f).lang() == Some(Lang::Cpp)
                    && r.from_def.is_some_and(|d| p.def((f, d)).kind == DefKind::EnumMember);
                if tk == DefKind::EnumMember
                    && p.files.decl(f).lang() == Some(Lang::Cpp)
                    && !cpp_enum_initializer
                    && matches!(kind, RefKind::Attr | RefKind::Read)
                    && id != src
                {
                    out.edges.push(EdgeOut {
                        source: p.shared(&src),
                        target: p.shared(id),
                        relation: "references",
                        confidence: conf,
                        file: f,
                        line: r.line,
                        context: r.context,
                        runs: None,
                        sync: 0,
                    });
                }
                let rel = match kind {
                    RefKind::Call | RefKind::New => {
                        // a C# indexer: read, written, or named by an
                        // object initializer
                        if r.context.starts_with("indexer") {
                            if p.def(t).name != crate::refs::INDEXER {
                                continue;
                            }
                            match r.context {
                                "indexer=" => "writes",
                                "indexer{}" => "references",
                                _ => "reads",
                            }
                        // a Lombok accessor called: the field it reads
                        // or writes
                        } else if tk.is_state() && r.kind == RefKind::Call {
                            let called = r.path.last().map(String::as_str).unwrap_or("");
                            // (Go `s.run()` on a field of function type, and
                            // C# `handler()` on a delegate field: it is read)
                            let delegate = fam == Family::CSharp
                                && p.held_type(t)
                                    .is_some_and(|h| p.def(h).kind == DefKind::TypeAlias);
                            // (Kotlin `b.f()` on `val f: () -> Int`: the
                            // property is read and its value invoked)
                            let kotlin_value = facts.lang == Some(crate::lang::Lang::Kotlin)
                                && p.files.decl(t.0).lang() == Some(crate::lang::Lang::Kotlin)
                                && !p.kotlin_uninvocable(t);
                            if (fam == Family::Go || delegate || kotlin_value)
                                && called == p.def(t).name
                            {
                                "reads"
                            } else if called != p.def(t).name {
                                if called.starts_with("set") {
                                    "writes"
                                } else {
                                    "reads"
                                }
                            } else {
                                continue;
                            }
                        } else if !(tk.is_callable()
                            || tk.is_class_like()
                            || tk == DefKind::TypeAlias)
                        {
                            // a type alias called: a conversion (Go
                            // `HandlerFunc(f)`)
                            continue;
                        } else if r.context == "annotation_arg" && tk.is_class_like() {
                            "references"
                        } else if (fam == Family::Go
                            && r.kind == RefKind::Call
                            && p.is_type_like(t))
                            || (fam == Family::Rust && r.kind == RefKind::New && tk.is_class_like())
                        {
                            // Go: a type called is a conversion, a use of the
                            // type. Rust `T { … }` is a struct or union
                            // expression, not a function call.
                            "references"
                        } else {
                            "calls"
                        }
                    }
                    RefKind::Inherits => "inherits",
                    RefKind::Implements => "implements",
                    RefKind::Base => {
                        if tk == DefKind::Interface {
                            "implements"
                        } else {
                            "inherits"
                        }
                    }
                    RefKind::MixesIn => "mixes_in",
                    RefKind::Embeds => "embeds",
                    RefKind::Type => {
                        // (TS `typeof config`: the value is used)
                        let queried = r.context == "type_query"
                            && fam == Family::Ecma
                            && (tk.is_state() || tk.is_callable());
                        if !(tk.is_class_like() || tk == DefKind::TypeAlias || queried) {
                            continue;
                        }
                        "references"
                    }
                    RefKind::Decorator => "references",
                    // `nameof(Order.Total)` binds the property without
                    // evaluating or reading it.
                    RefKind::Attr if r.context == "nameof" => "references",
                    // A dependency of an enumerator's initializer is a
                    // declaration-level reference, not a function's state read.
                    RefKind::Attr | RefKind::Read if cpp_enum_initializer => "references",
                    // Elixir `&Mod.f/1` names a function and `%Mod{}` its
                    // module's struct, neither called
                    RefKind::Read
                        if p.family[f] == Some(Family::Elixir)
                            && matches!(r.context, "capture" | "struct" | "derive") =>
                    {
                        "references"
                    }
                    // C++: an enumerator is a constant value too. The named
                    // reference was emitted above; this is its value read.
                    RefKind::Attr
                        if tk == DefKind::EnumMember
                            && p.files.decl(f).lang() == Some(Lang::Cpp) =>
                    {
                        "reads"
                    }
                    // a member read on its own: state is read, a method
                    // taken as a value is referred to
                    RefKind::Attr if tk.is_state() => "reads",
                    // C++ `port::CondVar cv;`: a type named through
                    // its namespace (an enumerator named became a
                    // reference to its enum above)
                    RefKind::Attr
                        if tk.is_class_like()
                            && p.family[f] == Some(Family::C)
                            && !p
                                .def(t)
                                .parent
                                .is_some_and(|e| p.def((t.0, e)).kind == DefKind::Enum) =>
                    {
                        "references"
                    }
                    // a type named as a value through what holds it
                    // (`take(MyClass.Nested)`, `Sealed.A -> …`)
                    // (a generic method's bare name, `Maybe.Nothing<T>()`,
                    // reaches here alone: no type named through anything)
                    RefKind::Attr
                        if tk.is_class_like()
                                && conf == Confidence::Extracted
                                && r.path.len() >= 2
                                // (… which is the type or namespace it is
                                // declared in, or a module: `Maybe.Nothing`
                                // beside a class `Nothing` is the method)
                                && p.def(t).parent.is_none_or(|up| {
                                    p.def((t.0, up)).name == r.path[r.path.len() - 2]
                                }) =>
                    {
                        "references"
                    }
                    RefKind::Attr => {
                        if !tk.is_callable() {
                            continue;
                        }
                        // Scala `r.size`: a method that takes nothing
                        // is called by naming it
                        let scala = p.files.decl(f).lang() == Some(crate::lang::Lang::Scala);
                        if scala && p.def(t).params.is_none_or(|n| n == 0) {
                            "calls"
                        } else if p.family[f] == Some(Family::Rust) {
                            "indirect_call"
                        } else {
                            "references"
                        }
                    }
                    // Scala `f` alone: a method that takes nothing is called
                    // by naming it, as `r.size` is
                    RefKind::Read
                        if conf == Confidence::Extracted
                            && r.path.len() == 1
                            && r.context != "object"
                            && tk.is_callable()
                            && p.def(t).params.is_none_or(|n| n == 0)
                            && p.files.decl(f).lang() == Some(crate::lang::Lang::Scala) =>
                    {
                        "calls"
                    }
                    // a function named as a value (`const k = helper`,
                    // `cb = helper`, `exports.f = helper`), where a bare
                    // function name is one
                    RefKind::Read
                        if conf == Confidence::Extracted
                            && r.path.len() == 1
                            && r.context != "object"
                            && (tk.is_class_like()
                                || (tk.is_callable()
                                    && matches!(
                                        p.family[f],
                                        Some(
                                            Family::Ecma
                                                | Family::Python
                                                | Family::Go
                                                | Family::Rust
                                                | Family::Lua
                                        )
                                    ))) =>
                    {
                        "references"
                    }
                    // Java `case RED:`: the enum's constant, read
                    RefKind::Read if r.context == "case_label" && tk == DefKind::EnumMember => {
                        "reads"
                    }
                    // C `&helper`, `fp = helper`, `return helper;`: a
                    // function designator taken as a value
                    RefKind::Read
                        if tk.is_callable()
                            && conf == Confidence::Extracted
                            && r.path.len() == 1
                            && r.context != "object"
                            && p.files.decl(f).lang() == Some(Lang::C) =>
                    {
                        "indirect_call"
                    }
                    // C `RED`: an enumerator is a constant of the file scope
                    RefKind::Read
                        if tk == DefKind::EnumMember
                            && conf == Confidence::Extracted
                            && r.path.len() == 1
                            && p.files.decl(f).lang() == Some(Lang::C) =>
                    {
                        "reads"
                    }
                    RefKind::Read
                        if tk == DefKind::EnumMember
                            && p.files.decl(f).lang() == Some(Lang::Cpp) =>
                    {
                        "reads"
                    }
                    RefKind::Read | RefKind::Write => {
                        if !tk.is_state() {
                            continue;
                        }
                        // a mutating method's name means a change only
                        // on a collection or a builder
                        if r.context == "mutate" && !p.def(t).container {
                            continue;
                        }
                        // a member written through `.` writes the one around
                        // it only where that holds its value
                        if r.kind == RefKind::Write && r.context == "member" && !p.holds_by_value(t)
                        {
                            continue;
                        }
                        // A constructor setting its own object's fields builds
                        // it; it couples nothing. C# keeps the write: assigning
                        // an auto-property in a constructor is its declared use.
                        if r.kind == RefKind::Write
                            && tk == DefKind::Property
                            && p.family[f] != Some(Family::CSharp)
                            && p.constructs(f, r.from_def)
                        {
                            continue;
                        }
                        // (Kotlin `h.count = 5` on `var count by Cell()`:
                        // the delegate's `setValue` is called, `getValue`
                        // for a read)
                        if let Some(m) = p.kotlin_delegate_accessor(t, r.kind == RefKind::Write) {
                            if let Some(mid) = p.node_id(m) {
                                if mid != src {
                                    out.edges.push(EdgeOut {
                                        source: p.shared(&src),
                                        target: p.shared(mid),
                                        relation: "calls",
                                        confidence: Confidence::Extracted,
                                        file: f,
                                        line: r.line,
                                        context: "delegate",
                                        runs: None,
                                        sync: 0,
                                    });
                                }
                            }
                        }
                        if r.kind == RefKind::Read {
                            "reads"
                        } else {
                            "writes"
                        }
                    }
                    RefKind::Indirect => {
                        if conf != Confidence::Extracted {
                            continue;
                        }
                        if tk.is_callable() {
                            // (Python `merge(self.cookies, other)`: a
                            // property read is its value, not a method
                            // handed over; the member read says so)
                            if p.family[f] == Some(Family::Python)
                                && r.path.len() > 1
                                && p.is_property(t)
                            {
                                continue;
                            }
                            // (Kotlin `append(host)` beside `fun host(h)`:
                            // a name written alone is the property; a
                            // function value is `::host`)
                            if r.context == "value" {
                                continue;
                            }
                            // Ruby has no bare function values: a method
                            // named as an argument is called there
                            if p.family[f] == Some(Family::Ruby) {
                                "calls"
                            } else {
                                "indirect_call"
                            }
                        } else if tk.is_class_like() {
                            "uses" // a type handed over as a value
                        } else {
                            continue;
                        }
                    }
                };
                // a write known only from the method's name is a guess
                let conf =
                    if r.context == "mutate" { conf.max(Confidence::Inferred) } else { conf };
                runs_callable = tk.is_callable();
                called = Some(t);
                (id.to_string(), rel, conf)
            }
            Some((Target::Ext(e, rest), conf)) => match r.kind {
                RefKind::Call | RefKind::New => {
                    (ext_in(&mut out.ext, e, &rest, false), "calls", conf)
                }
                RefKind::Decorator => (ext_in(&mut out.ext, e, &rest, true), "references", conf),
                RefKind::Type
                | RefKind::Indirect
                | RefKind::Attr
                | RefKind::Read
                | RefKind::Write => continue,
                k => (ext_in(&mut out.ext, e, &rest, true), external_base(k, fam, &rest), conf),
            },
            Some(_) => continue,
            None => {
                if heritage || r.kind == RefKind::Decorator {
                    // a base or decorator the project does not define
                    let label = r.path.join(if fam == Family::Rust { "::" } else { "." });
                    let e = p.ext(&label, fam.ecosystem());
                    let id = ext_in(&mut out.ext, e, &[], false);
                    let rel = if r.kind == RefKind::Decorator {
                        "references"
                    } else {
                        external_base(r.kind, fam, &r.path)
                    };
                    (id, rel, Confidence::Extracted)
                } else {
                    // `Model.validate(x)`: the method comes from a base
                    // the project does not define; the use is still of
                    // `Model`
                    let head_type = (r.kind == RefKind::Call
                        && r.path.len() >= 2
                        && !matches!(r.path[0].as_str(), "self" | "super" | "()")
                        && !p.is_local_name(f, scope_def, &r.path[0]))
                    .then(|| p.resolve_path(f, scope_def, &r.path[..1], true))
                    .flatten();
                    if diagnose && is_call {
                        out.left.extend(p.explain_unresolved(f, scope_def, r));
                    }
                    if let Some((Target::Def(t), conf)) = head_type {
                        if p.def(t).kind.is_class_like() {
                            if let Some(id) = p.node_id(t) {
                                if id != src {
                                    out.edges.push(EdgeOut {
                                        source: p.shared(&src),
                                        target: p.shared(id),
                                        relation: "references",
                                        confidence: conf,
                                        file: f,
                                        line: r.line,
                                        context: "call",
                                        runs: None,
                                        sync: 0,
                                    });
                                }
                                continue;
                            }
                        }
                    }
                    // a name that is no state is most of what is read
                    if !matches!(r.kind, RefKind::Indirect | RefKind::Read | RefKind::Write) {
                        st.unresolved += 1;
                    }
                    continue;
                }
            }
        };
        if target == src && relation != "calls" {
            continue;
        }
        // constructing a type runs the constructor it declares
        let built = match built_type {
            Some(t) if relation == "calls" => p.constructors(t),
            _ => Vec::new(),
        };
        // of several overloads, the one that takes as many arguments
        // as the site passes; when that names none or several, no
        // constructor is named (the type still is). A Kotlin class has
        // a primary constructor that is no definition: there the
        // overload that fits is a guess
        // A Kotlin class's primary constructor is written in its
        // header and is no definition: its parameters are the
        // class's, and it competes with the secondary ones. When it
        // is the one called, the type is all there is to name; when
        // the class writes none (or the site does not decide), a
        // secondary constructor that fits is a guess
        let kotlin = facts.lang == Some(Lang::Kotlin);
        let primary =
            built_type.filter(|t| kotlin && !built.is_empty() && p.def(*t).params.is_some());
        *p.recv.borrow_mut() = r.recv.map(|i| (f, i));
        let scored: Vec<(DefRef, i32)> = built
            .iter()
            .chain(primary.iter())
            .filter_map(|c| p.fit(f, scope_def, *c, r).map(|s| (*c, s)))
            .collect();
        *p.recv.borrow_mut() = None;
        let fits = p.exact_first(p.top_fits(&scored), r);
        let implicit_struct = built_type.is_some_and(|t| {
            p.family[t.0] == Some(Family::CSharp)
                && p.def(t).kind == DefKind::Struct
                && r.args == Some(0)
                && fits.is_empty()
        });
        let one = if built.len() == 1 && !kotlin && !implicit_struct {
            built.first()
        } else if fits.len() == 1 && (r.args.is_some() || built.len() == 1) {
            fits.first().filter(|c| Some(**c) != primary)
        } else {
            None
        };
        let sure = !kotlin || primary.is_some();
        let picked = one.and_then(|c| p.node_id(*c));
        if let Some(id) = picked.filter(|id| *id != src) {
            out.edges.push(EdgeOut {
                source: p.shared(&src),
                target: p.shared(id),
                relation: "calls",
                confidence: if sure { conf } else { Confidence::Inferred },
                file: f,
                line: r.line,
                context: "constructor",
                runs: None,
                sync: 0,
            });
        }
        // where a state's site runs: on another thread, under a lock, in
        // unsafe code (`concurrency`)
        let sync =
            if matches!(relation, "reads" | "writes" | "calls") && !facts.sync_ranges.is_empty() {
                let f = crate::concurrency::flags_at(&facts.sync_ranges, r.byte);
                // (`fresh` says what a write touches; reads keep the other flags;
                // a call says only whether it holds a lock, which its callee's
                // accesses then hold)
                match relation {
                    "writes" => f,
                    "reads" => f & !crate::concurrency::FRESH,
                    _ if crate::concurrency::spawn_site_at(&facts.sync_ranges, r.byte) => 0,
                    _ => f & crate::concurrency::LOCKED,
                }
            } else {
                0
            };
        // the other overloads that fit the call as well as this one (run
        // where it runs, on what it is called on)
        if relation == "calls" {
            for other in &tied {
                let Some(id) = p.node_id(*other) else { continue };
                if id != target {
                    if !crate::concurrency::spawn_site_at(&facts.sync_ranges, r.byte) {
                        sites.push((out.edges.len(), r.byte));
                    }
                    if p.def(*other).kind.is_callable() {
                        methods.push((out.edges.len(), ri, *other));
                    }
                    out.edges.push(EdgeOut {
                        source: p.shared(&src),
                        target: p.shared(id),
                        relation,
                        confidence: Confidence::Inferred,
                        file: f,
                        line: r.line,
                        context: r.context,
                        runs: None,
                        sync,
                    });
                }
            }
        }
        // Kotlin `constructor() : super("abc")`: a secondary constructor
        // picked is what the delegation calls, not the class
        if kotlin
            && r.kind == RefKind::New
            && r.context == "constructor"
            && matches!(r.path.as_slice(), [h] if h == "super" || h == "self")
            && picked.is_some()
        {
            continue;
        }
        // a closure handed to a callee that runs it under its own lock
        if relation == "calls" && called.is_some_and(|t| p.def(t).rare().locks_closure) {
            let at = facts
                .closure_args
                .iter()
                .filter(|c| c.0 <= r.byte && r.byte < c.2)
                .map(|c| c.0)
                .max();
            held.extend(
                facts
                    .closure_args
                    .iter()
                    .filter(|c| Some(c.0) == at && c.2 > r.byte)
                    .map(|c| (c.2, c.3)),
            );
        }
        // a function handed to a spawn, or called in a spawned closure,
        // runs elsewhere: `spawns`, beside the call
        if runs_callable && matches!(relation, "calls" | "indirect_call") {
            if let Some(ctx) = crate::concurrency::spawn_at(&facts.sync_ranges, r.byte) {
                out.edges.push(EdgeOut {
                    source: p.shared(&src),
                    target: p.shared(&target),
                    relation: crate::concurrency::RELATION,
                    confidence: conf,
                    file: f,
                    line: r.line,
                    context: ctx,
                    runs: None,
                    sync: 0,
                });
            }
        }
        // (the edge's own index, past a `spawns` edge pushed beside it)
        if matches!(relation, "reads" | "writes" | "calls")
            && !crate::concurrency::spawn_site_at(&facts.sync_ranges, r.byte)
        {
            sites.push((out.edges.len(), r.byte));
        }
        if let Some(t) = called {
            calls_at.insert((r.byte, r.path.len()), (ri, t));
            if relation == "calls" && p.def(t).kind.is_callable() {
                methods.push((out.edges.len(), ri, t));
            }
        }
        out.edges.push(EdgeOut {
            source: p.shared(&src),
            target: p.shared(&target),
            relation,
            confidence: conf,
            file: f,
            line: r.line,
            context: if r.kind == RefKind::Decorator {
                "decorator"
            } else if matches!(r.kind, RefKind::Read | RefKind::Attr)
                && relation == "references"
                && r.context != "event_method_group"
                && r.context != "capture"
            {
                // An event subscription is both a method-group conversion and
                // a reference; its `indirect_call` does not replace the latter.
                "value"
            } else {
                r.context
            },
            runs: None,
            sync,
        });
    }
    // the object a method is called on: one made just before, or the
    // caller's own (`concurrency::RECEIVER_NEW`, `RECEIVER_SELF`)
    for (i, ri, t) in methods {
        out.edges[i].sync |= receiver(p, f, facts, &calls_at, ri, t);
    }
    if !held.is_empty() {
        for (i, byte) in sites {
            if crate::concurrency::held_at(&facts.sync_ranges, &held, byte) {
                out.edges[i].sync |= crate::concurrency::LOCKED;
            }
        }
    }
    out.frame = trace::Flat::of(&p.trace.close_file());
    if verify && reuse_ok[f] {
        if let Some(Some(stored)) = incremental.previous.map(|s| &s.files[f]) {
            run.verified = true;
            let now = out.to_stored();
            let same = now.edges.len() == stored.edges.len()
                && now.edges.iter().zip(&stored.edges).all(|(a, b)| {
                    (&a.source, &a.target, a.relation, a.inferred, a.file, a.line)
                        == (&b.source, &b.target, b.relation, b.inferred, b.file, b.line)
                        && (a.context, a.runs) == (b.context, b.runs)
                })
                && now.orm == stored.orm
                && now.ext == stored.ext
                && now.unresolved == stored.unresolved;
            if !same {
                let gone: Vec<String> = stored
                    .edges
                    .iter()
                    .filter(|b| {
                        !now.edges.iter().any(|a| {
                            a.source == b.source && a.target == b.target && a.relation == b.relation
                        })
                    })
                    .take(3)
                    .map(|b| format!("-{} {} {}", b.source, b.relation, b.target))
                    .chain(
                        now.edges
                            .iter()
                            .filter(|a| {
                                !stored.edges.iter().any(|b| {
                                    a.source == b.source
                                        && a.target == b.target
                                        && a.relation == b.relation
                                })
                            })
                            .take(3)
                            .map(|a| format!("+{} {} {}", a.source, a.relation, a.target)),
                    )
                    .collect();
                run.differed = Some(format!("{} {gone:?}", facts.path));
            }
        }
    }
    run
}

/// The import uses noted while resolving (`Project::used`).
type UsedNotes = HashMap<(usize, usize), HashSet<usize>>;

/// How many workers resolve the files' references: one when a measurement
/// counts reads per site (it reads one project's counters), else
/// `GRAPHLORE_RESOLVE_THREADS`, else rayon's number of threads and no more
/// than one per `FILES_PER_WORKER` files to resolve (a worker builds the
/// indexes again first), and no more than the memory left holds
/// (`workers_for_memory`; `memory`: what one set of indexes took, and what
/// the process can still take, in MB). With them, how many the cores and
/// files allowed when memory took that down.
fn resolve_workers(
    measuring: bool,
    to_resolve: usize,
    memory: Option<(u64, u64)>,
) -> (usize, Option<usize>) {
    if measuring {
        return (1, None);
    }
    // (asked for by number: that many, whatever the files, for a check)
    if let Some(n) = std::env::var("GRAPHLORE_RESOLVE_THREADS").ok().and_then(|v| v.parse().ok()) {
        return (std::cmp::max(n, 1), None);
    }
    let wanted = rayon::current_num_threads().min(to_resolve / FILES_PER_WORKER).max(1);
    let Some((set_mb, available_mb)) = memory else { return (wanted, None) };
    let workers = workers_for_memory(wanted, set_mb, available_mb);
    (workers, (workers < wanted).then_some(wanted))
}

/// What resolution holds beside the workers' indexes, in sets of indexes:
/// each file's edges, the passes after the main loop, and a margin (with one
/// worker, vscode 1.7 GB past its 0.6 GB set, roslyn 2.3 GB past 0.5 GB).
const RESERVE_SETS: u64 = 5;

/// The workers that fit: the calling thread's is the set already built, each
/// other worker builds one of `set_mb`, and `RESERVE_SETS` of it are kept for
/// the rest of resolution. Never fewer than one, never more than `wanted`.
fn workers_for_memory(wanted: usize, set_mb: u64, available_mb: u64) -> usize {
    let set_mb = set_mb.max(1);
    let room = available_mb.saturating_sub(set_mb * RESERVE_SETS) / set_mb;
    wanted.min(usize::try_from(room).unwrap_or(usize::MAX).saturating_add(1)).max(1)
}

const FILES_PER_WORKER: usize = 1000;

/// What `resolve` gives the build.
pub struct Resolution {
    /// The external, resource and route nodes.
    pub nodes: Vec<Value>,
    pub links: crate::graph::links::Resolved,
    pub stats: BTreeMap<String, ResolveStats>,
    /// The calls left without an edge (`BuildOptions::unresolved`).
    pub unresolved: Vec<Value>,
    /// Milliseconds of `resolve.index`, `resolve.main`, `resolve.post`.
    pub phases: Vec<(&'static str, u128)>,
    /// Whether the cache for the next update was written to
    /// `Incremental::store` (`None`: none was made, with no key, or the last
    /// one already this build's), and how many files' resolution was taken
    /// from the last one.
    pub cache_written: Option<bool>,
    pub reused: usize,
    /// How many workers resolved, and how many the cores and files allowed
    /// when the memory left took that down (`resolve_workers`).
    pub workers: usize,
    pub workers_wanted: Option<usize>,
    /// `GRAPHLORE_STOP_AFTER=indexes` ended it once the indexes were built
    /// (a measurement: nothing else is given).
    pub stopped: bool,
}

/// Every edge the files' facts prove, plus the external nodes they point at.
#[allow(clippy::too_many_arguments)]
pub fn resolve(
    root: &Path,
    files: &[FileFacts],
    asm: &mut Assembled,
    manifests: Vec<(String, PathBuf)>,
    repos: &[String],
    tables: &BTreeMap<String, String>,
    diagnose: bool,
    incremental: Incremental<'_>,
) -> Resolution {
    // milliseconds of its own phases: the indexes, the main loop, the rest
    let started = std::time::Instant::now();
    let mut timings: Vec<(&'static str, u128)> = Vec::new();
    let mut edges: Vec<EdgeOut> = Vec::new();
    let mut one = OneEach::default();
    let mut cache_written: Option<bool> = None;
    let (used_workers, wanted_workers);
    let mut reused = 0;
    // calls left without an edge whose name is one definition of the project
    let mut left: Vec<Value> = Vec::new();
    let mut stats: BTreeMap<String, ResolveStats> = BTreeMap::new();
    let mut ext_nodes: Vec<(String, String, &'static str)> = Vec::new();
    let mut resource_nodes: Vec<(String, String, ResourceKind)> = Vec::new();
    let route_nodes: Vec<http::RouteNode>;
    {
        rss("before the indexes");
        let worker_manifests = manifests.clone();
        let before = crate::memory_mb();
        let p = Project::new(root, files, asm, manifests, repos);
        rss("indexes");
        if crate::measure::stops_at(crate::measure::Stop::Indexes) {
            timings.push(("resolve.index", started.elapsed().as_millis()));
            return Resolution {
                nodes: Vec::new(),
                links: crate::graph::links::Resolved { edges: Vec::new(), paths: Vec::new() },
                stats,
                unresolved: Vec::new(),
                phases: timings,
                cache_written: None,
                reused: 0,
                workers: 0,
                workers_wanted: None,
                stopped: true,
            };
        }
        // what a set of indexes takes, and what is left for more of them
        let set_memory = match (before, crate::memory_mb(), crate::available_mb()) {
            (Some([was, _]), Some([now, _]), Some(left)) => Some((now.saturating_sub(was), left)),
            _ => None,
        };
        // what can be taken from the last build: a file whose reads are all
        // as they were (`reuse.rs`); never when the calls left unresolved
        // are asked for, which the cache does not keep
        let prints: Vec<u64> = match incremental.key {
            Some(_) => (0..files.len())
                .map(|f| p.file_print(f, incremental.content.get(f).copied().unwrap_or(0)))
                .collect(),
            None => Vec::new(),
        };
        let decl_prints: Vec<u64> = match incremental.key {
            Some(_) => (0..files.len())
                .map(|f| p.decl_print(f, incremental.content.get(f).copied().unwrap_or(0)))
                .collect(),
            None => Vec::new(),
        };
        let key_prints = if incremental.key.is_some() { p.key_prints() } else { HashMap::new() };
        let reuse_ok: Vec<bool> = match incremental.previous {
            Some(prev) if !diagnose => reuse::reusable(prev, &prints, &decl_prints, &key_prints),
            _ => vec![false; files.len()],
        };
        rss("prints");
        timings.push(("resolve.index", started.elapsed().as_millis()));
        let mut ext_seen: HashSet<String> = HashSet::new();
        let mut ext_target_id = |node: (String, String, &'static str)| {
            if ext_seen.insert(node.0.clone()) {
                ext_nodes.push(node);
            }
        };
        // each file's references resolved on their own, and their results
        // put together in file order (so that the order they are resolved
        // in leaves the graph as it is)
        let mut per_file: Vec<FileOut> = (0..files.len()).map(|_| FileOut::default()).collect();
        let order = resolve_order(files.len());
        let stats_on = std::env::var("GRAPHLORE_TRACE_STATS").is_ok_and(|v| v == "1");
        // the readers of one file, by the site that read it (a measurement)
        let watch = std::env::var("GRAPHLORE_TRACE_FILE")
            .ok()
            .and_then(|w| files.iter().position(|x| x.path == w));
        p.trace.watch.set(watch.map_or(u32::MAX, |w| w as u32));
        trace::PROFILE.store(stats_on || watch.is_some(), std::sync::atomic::Ordering::Relaxed);
        // resolve every file, and say which of those the last build's
        // resolution would have been taken for came out otherwise (a check)
        let verify = std::env::var("GRAPHLORE_REUSE_VERIFY").is_ok_and(|v| v == "1");
        let mut verified = 0usize;
        let mut differed: Vec<String> = Vec::new();
        trace::ENABLED.store(
            !std::env::var("GRAPHLORE_TRACE").is_ok_and(|v| v == "0"),
            std::sync::atomic::Ordering::Relaxed,
        );
        // (a worker builds the indexes again: worth it for many files only)
        let to_resolve =
            (0..files.len()).filter(|&f| p.family[f].is_some() && (verify || !reuse_ok[f])).count();
        let (workers, workers_wanted) =
            resolve_workers(stats_on || watch.is_some(), to_resolve, set_memory);
        (used_workers, wanted_workers) = (workers, workers_wanted);
        let timing = std::env::var("GRAPHLORE_RESOLVE_TIMES").is_ok_and(|v| v == "1");
        let runs: Vec<(usize, FileRun)> = if workers <= 1 {
            order
                .iter()
                .enumerate()
                .map(|(n, &f)| {
                    if n % 500 == 0 {
                        rss(&format!("file {n}"));
                    }
                    (f, resolve_file(&p, files, f, &reuse_ok, verify, diagnose, &incremental))
                })
                .collect()
        } else {
            // each worker resolves with a project of its own (the per-file
            // state is the worker's), taking the next file as it is done;
            // the results go back to their files' places. The calling thread
            // is one of them, with the project built above: a set of indexes
            // fewer (one is most of a gigabyte on a large repository).
            let next = std::sync::atomic::AtomicUsize::new(0);
            let shared: &Assembled = &*asm;
            // the largest files first, so that none is left for last while
            // the other workers wait (where they go back to is by file)
            let mut order = order.clone();
            order.sort_by_key(|&f| std::cmp::Reverse(files[f].refs.len()));
            let work = |wp: &Project| {
                let mut mine = Vec::new();
                loop {
                    let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(&f) = order.get(n) else { break };
                    let at = std::time::Instant::now();
                    let run = resolve_file(wp, files, f, &reuse_ok, verify, diagnose, &incremental);
                    if timing && at.elapsed().as_millis() >= 500 {
                        eprintln!(
                            "resolve worker: {} took {} ms ({} references)",
                            files[f].path,
                            at.elapsed().as_millis(),
                            files[f].refs.len()
                        );
                    }
                    mine.push((f, run));
                }
                mine
            };
            let done: Vec<(Vec<(usize, FileRun)>, UsedNotes)> = std::thread::scope(|scope| {
                let handles: Vec<_> = (1..workers)
                    .map(|_| {
                        let work = &work;
                        let manifests = worker_manifests.clone();
                        scope.spawn(move || {
                            let began = std::time::Instant::now();
                            let wp = Project::new(root, files, shared, manifests, repos);
                            let built = began.elapsed();
                            let mine = work(&wp);
                            let used = std::mem::take(&mut *wp.used.borrow_mut());
                            if timing {
                                eprintln!(
                                    "resolve worker: indexes {} ms, {} files in {} ms",
                                    built.as_millis(),
                                    mine.len(),
                                    (began.elapsed() - built).as_millis()
                                );
                            }
                            (mine, used)
                        })
                    })
                    .collect();
                // (what it notes is in the main project already)
                let mut done = vec![(work(&p), UsedNotes::default())];
                done.extend(handles.into_iter().map(|h| h.join().expect("a resolution worker")));
                done
            });
            let mut all = Vec::new();
            let mut used = p.used.borrow_mut();
            for (mine, notes) in done {
                all.extend(mine);
                for (k, v) in notes {
                    used.entry(k).or_default().extend(v);
                }
            }
            all
        };
        for (f, run) in runs {
            reused += usize::from(run.reused);
            verified += usize::from(run.verified);
            if let Some(d) = run.differed {
                differed.push(d);
            }
            per_file[f] = run.out;
        }
        differed.sort();
        if verify {
            eprintln!(
                "reuse verify: {} of {verified} files whose resolution would be reused came out otherwise",
                differed.len()
            );
            for d in differed.iter().take(50) {
                eprintln!("reuse verify: {d}");
            }
        }
        if let Some(w) = watch {
            let mut readers: Vec<u32> = (0..files.len())
                .filter(|&g| {
                    g != w && per_file[g].frame.files.iter().any(|&c| trace::part::of(c).0 == w)
                })
                .map(|g| g as u32)
                .collect();
            readers.sort_unstable();
            let sites = p.trace.watch_sites.borrow();
            let mut rows: Vec<(&(&str, u32), usize)> =
                sites.iter().map(|(k, v)| (k, v.len())).collect();
            rows.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
            let full = (0..files.len())
                .filter(|&g| {
                    g != w
                        && per_file[g]
                            .frame
                            .files
                            .contains(&trace::part::code(w, trace::part::FULL))
                })
                .count();
            eprintln!(
                "trace file: {} files read {} ({full} more than its declarations)",
                readers.len(),
                files[w].path
            );
            // the sites that read all of it first, then the declarations'
            let (whole, decls): (Vec<_>, Vec<_>) = rows.iter().partition(|(s, _)| s.1 % 2 == 0);
            for (site, n) in whole.iter().take(25).chain(decls.iter().take(15)) {
                let what = if site.1 % 2 == 1 { "decl" } else { "full" };
                eprintln!("trace file: {n:>6} readers at {}:{} ({what})", site.0, site.1 / 2);
            }
            // readers by the set of sites they read through
            let mut by_reader: HashMap<u32, Vec<u32>> = HashMap::new();
            for (k, v) in sites.iter() {
                for &r in v {
                    by_reader.entry(r).or_default().push(k.1);
                }
            }
            let mut sets: HashMap<Vec<u32>, usize> = HashMap::new();
            for (_, mut v) in by_reader {
                v.sort_unstable();
                *sets.entry(v).or_default() += 1;
            }
            let mut sets: Vec<(Vec<u32>, usize)> = sets.into_iter().collect();
            sets.sort_by_key(|x| std::cmp::Reverse(x.1));
            for (lines, n) in sets.iter().take(15) {
                let lines: Vec<String> = lines
                    .iter()
                    .map(|l| format!("{}{}", l / 2, if l % 2 == 1 { "d" } else { "" }))
                    .collect();
                eprintln!("trace file: {n:>6} readers through lines {lines:?}");
            }
        }
        rss("main loop");
        crate::measure::tables(&[
            crate::measure::table("used_on", p.used_on.borrow().len()),
            crate::measure::table("bases_memo", p.bases_memo.borrow().len()),
            crate::measure::table("used", p.used.borrow().len()),
            crate::measure::table("structural", p.structural.borrow().len()),
            crate::measure::table("local_types", p.local_types.borrow().len()),
            crate::measure::table("call_targets", p.call_targets.borrow().len()),
            crate::measure::table("recv_types", p.recv_types.borrow().len()),
            crate::measure::table(
                "edges in files",
                per_file.iter().map(|o| o.edges.len()).sum::<usize>(),
            ),
            crate::measure::table(
                "frame files",
                per_file.iter().map(|o| o.frame.files.len()).sum::<usize>(),
            ),
        ]);
        // the passes after the main loop start from no file's cached work
        // and no reference's state: which file was resolved last differs
        // between an update and a full build
        p.forget();
        p.neutral();
        if std::env::var("GRAPHLORE_TRACE_STATS").is_ok_and(|v| v == "1") {
            trace_stats(&per_file);
            let mut scans: Vec<(u32, usize)> =
                p.trace.scans.borrow().iter().map(|(k, v)| (*k, *v)).collect();
            scans.sort_by_key(|x| std::cmp::Reverse(x.1));
            eprintln!("trace: scans at line (0: unbalanced) {scans:?}");
            let mut sites: Vec<((&str, u32), usize)> =
                p.trace.sites.borrow().iter().map(|(k, v)| (*k, *v)).collect();
            sites.sort_by_key(|x| std::cmp::Reverse(x.1));
            sites.truncate(25);
            eprintln!("trace: reads by site {sites:?}");
            eprintln!(
                "trace: frames closed, empty, own files, own keys, parts {:?}",
                p.trace.counts.borrow()
            );
            eprintln!(
                "trace: kept as empty, its part, shared small, new small, new large, large entries {:?}",
                p.trace.kept.borrow()
            );
        }
        // every file's resolution was the last build's: the cache that build
        // wrote is the one this one would (each file's reads, and so the
        // prints of what they read, unchanged)
        let resolving = (0..files.len()).filter(|&f| p.family[f].is_some()).count();
        let cache_current = incremental.previous.is_some() && reused == resolving;
        // (written from the files' results as they are, before their edges
        // are put together: a copy of them for the cache would be held to
        // the end of the build)
        if let (Some(key), Some(path), false) = (incremental.key, incremental.store, cache_current)
        {
            let files_out: Vec<Option<StoredFileView>> = per_file
                .iter()
                .enumerate()
                .map(|(f, out)| p.family[f].map(|_| out.stored_view()))
                .collect();
            let asked: HashSet<u64> =
                files_out.iter().flatten().flat_map(|s| s.keys.iter().copied()).collect();
            let keys: HashMap<u64, u64> = asked
                .into_iter()
                .map(|k| (k, key_prints.get(&k).copied().unwrap_or(reuse::ABSENT)))
                .collect();
            let view = StoredView {
                key,
                files: files_out,
                prints: &prints,
                decl: &decl_prints,
                keys: &keys,
            };
            // (a cache that cannot be written costs the next update its speed)
            cache_written = Some(reuse::store(path, &view).is_ok());
            rss("cache written");
        }
        let mut orm_uses: Vec<(String, String, usize, u32, bool)> = Vec::new();
        edges.reserve_exact(per_file.iter().map(|o| o.edges.len()).sum());
        for (f, out) in per_file.into_iter().enumerate() {
            edges.extend(out.edges);
            left.extend(out.left);
            orm_uses.extend(out.orm);
            for id in out.ext {
                ext_target_id(id);
            }
            if let Some(fam) = p.family[f] {
                let st = stats.entry(fam.name().to_string()).or_default();
                st.unresolved += out.stats.unresolved;
            }
        }
        timings.push(("resolve.main", started.elapsed().as_millis()));
        rss("edges put together");
        // a name read as a value says nothing more where the same definition
        // already calls, builds or extends what it names (`new Foo()`, `class
        // A < B`)
        {
            let keep: Vec<bool> = {
                let stronger: HashSet<(&str, &str)> = edges
                    .iter()
                    .filter(|e| {
                        matches!(
                            e.relation,
                            "calls"
                                | "indirect_call"
                                | "inherits"
                                | "implements"
                                | "mixes_in"
                                | "embeds"
                        )
                    })
                    .map(|e| (&*e.source, &*e.target))
                    .collect();
                edges
                    .iter()
                    .map(|e| {
                        !(e.context == "value"
                            && e.relation == "references"
                            && stronger.contains(&(&*e.source, &*e.target)))
                    })
                    .collect()
            };
            let mut at = 0;
            edges.retain(|_| {
                at += 1;
                keep[at - 1]
            });
        }
        one.all(&mut edges);
        rss("edges kept");
        // C, C++: a function put in a slot of a struct is what a call through
        // the slot reaches (`dispatches_to`, an interface method to its
        // implementations)
        for (f, facts) in files.iter().enumerate() {
            for s in &facts.slots {
                let Some(slot) = p.slot_of(f, s) else { continue };
                let Some(Target::Def(v)) = p.resolve_name(f, s.from_def, &s.value) else {
                    continue;
                };
                if !p.def(v).kind.is_callable() {
                    continue;
                }
                let (Some(from), Some(to)) = (p.node_id(slot), p.node_id(v)) else { continue };
                if from != to {
                    one.push(
                        &mut edges,
                        EdgeOut {
                            source: p.shared(from),
                            target: p.shared(to),
                            relation: "dispatches_to",
                            confidence: Confidence::Extracted,
                            file: f,
                            line: s.line,
                            context: "slot",
                            runs: None,
                            sync: 0,
                        },
                    );
                }
            }
        }
        // a method written for a method of a base, an interface or a trait is
        // what a call of that method reaches, and no call names it
        for (base, m) in p.dispatch_pairs() {
            let node =
                |r: DefRef| p.node_id(r).or_else(|| p.definition_of(r).and_then(|d| p.node_id(d)));
            let (Some(from), Some(to)) = (node(base), node(m)) else { continue };
            if from != to {
                one.push(
                    &mut edges,
                    EdgeOut {
                        source: p.shared(from),
                        target: p.shared(to),
                        relation: "dispatches_to",
                        confidence: Confidence::Extracted,
                        file: m.0,
                        line: p.def(m).def_line,
                        context: "override",
                        runs: None,
                        sync: 0,
                    },
                );
            }
        }
        // Python: a class of a Protocol's shape is what a call through the
        // Protocol reaches, though it names no base (PEP 544)
        for (base, m) in p.protocol_pairs() {
            let (Some(from), Some(to)) = (p.node_id(base), p.node_id(m)) else { continue };
            if from != to {
                one.push(
                    &mut edges,
                    EdgeOut {
                        source: p.shared(from),
                        target: p.shared(to),
                        relation: "dispatches_to",
                        confidence: Confidence::Inferred,
                        file: m.0,
                        line: p.def(m).def_line,
                        context: "protocol",
                        runs: None,
                        sync: 0,
                    },
                );
            }
        }
        // resources: one node per (kind, key) that two definitions or more
        // touch; a file the project holds is its own node
        // (source, file, line, writes, context, certain)
        type Use = (String, usize, u32, bool, &'static str, bool);
        let mut groups: BTreeMap<(ResourceKind, String), Vec<Use>> = BTreeMap::new();
        for (f, facts) in files.iter().enumerate() {
            for u in &facts.resources {
                let probe = RefFact {
                    line: u.line,
                    kind: RefKind::Read,
                    path: Vec::new(),
                    context: "",
                    from_def: u.from_def,
                    rare: None,
                    args: None,
                    self_arg: false,
                    hints: Vec::new(),
                    targs: 0,
                    arity: None,
                    recv: None,
                    byte: u.byte,
                };
                let src = p.source_of(f, &probe);
                let entry = (src, f, u.line, u.write, u.context, u.certain);
                groups.entry((u.kind, u.key.clone())).or_default().push(entry);
            }
        }
        for (table, src, f, line, write) in orm_uses {
            let entry = (src, f, line, write, "orm", false);
            groups.entry((ResourceKind::Table, table)).or_default().push(entry);
        }
        let by_path: HashMap<&str, usize> =
            files.iter().enumerate().map(|(i, x)| (x.path.as_str(), i)).collect();
        for ((kind, key), uses) in groups {
            let touchers: HashSet<&str> = uses.iter().map(|u| u.0.as_str()).collect();
            let st = stats.entry("resources".into()).or_default();
            // a table a `.sql` file of the project defines is its node, each
            // use an edge to it (`sql.rs`)
            let schema = (kind == ResourceKind::Table).then(|| tables.get(&key)).flatten();
            // an event couples code only when the project both emits and
            // listens for it
            let one_sided = kind == ResourceKind::Event
                && (uses.iter().all(|u| u.3) || uses.iter().all(|u| !u.3));
            if schema.is_none() && (touchers.len() < 2 || one_sided) {
                st.unresolved += 1; // touched once, or from one side: no coupling to show
                continue;
            }
            if schema.is_some() {
                *st.edges.entry("schema".into()).or_default() += uses.len();
            }
            let target = if let Some(id) = schema {
                Some(id.clone())
            } else if kind == ResourceKind::File {
                let k = key.trim_start_matches("./");
                by_path.get(k).map(|&i| p.hubs[i].to_string())
            } else {
                None
            };
            let target = target.unwrap_or_else(|| {
                let id = format!("res_{}_{}", kind.as_str(), slug(&key));
                resource_nodes.push((id.clone(), key.clone(), kind));
                id
            });
            let target = p.shared(&target);
            for (src, f, line, write, context, certain) in uses {
                one.push(
                    &mut edges,
                    EdgeOut {
                        source: p.shared(&src),
                        target: target.clone(),
                        relation: if write { "writes" } else { "reads" },
                        confidence: if certain {
                            Confidence::Extracted
                        } else {
                            Confidence::Inferred
                        },
                        file: f,
                        line,
                        context,
                        runs: None,
                        sync: 0,
                    },
                );
            }
        }
        // routes, joined across files, and their handlers
        route_nodes = http::compose(&p, files);
        for (r, h) in route_nodes.iter().flat_map(|r| r.handlers.iter().map(move |h| (r, h))) {
            one.push(
                &mut edges,
                EdgeOut {
                    source: p.shared(&r.id),
                    target: p.shared(h),
                    relation: "handles",
                    confidence: Confidence::Extracted,
                    file: r.file,
                    line: r.line,
                    context: "route",
                    runs: None,
                    sync: 0,
                },
            );
        }
        // requests, to the routes they reach
        let (links, http) = http::link_calls(&p, files, &route_nodes);
        for l in links {
            one.push(
                &mut edges,
                EdgeOut {
                    source: p.shared(&l.source),
                    target: p.shared(&l.target),
                    relation: "http_calls",
                    confidence: l.confidence,
                    file: l.file,
                    line: l.line,
                    context: "http",
                    runs: None,
                    sync: 0,
                },
            );
        }
        let st = stats.entry("http".into()).or_default();
        for (k, v) in [
            ("client_calls", http.calls),
            ("linked", http.linked),
            ("unlinked", http.unlinked),
            ("test_calls", http.test_calls),
            ("external", http.external),
            ("dynamic", http.dynamic),
        ] {
            st.edges.insert(k.into(), v);
        }
        // imports, once the uses have said which files of a package each one
        // reaches
        for (f, facts) in files.iter().enumerate() {
            let Some(fam) = p.family[f] else { continue };
            for (i, imp) in facts.imports.iter().enumerate() {
                let res = &p.scopes[f].modules[i];
                let used = p.used.borrow().get(&(f, i)).cloned().unwrap_or_default();
                let out = modules::import_edges(&p, fam, f, imp, res, &used);
                if out.is_empty() && matches!(res, ModRes::Missing) {
                    stats.entry(fam.name().to_string()).or_default().unresolved_imports += 1;
                }
                for (target, relation, context) in out {
                    let id = match target {
                        Target::Def(t) => match p.node_id(t) {
                            Some(id) => id.to_string(),
                            None => continue,
                        },
                        Target::Module(fs) => {
                            for g in fs {
                                if g != f {
                                    one.push(
                                        &mut edges,
                                        EdgeOut {
                                            source: p.hubs[f].clone(),
                                            target: p.hubs[g].clone(),
                                            relation,
                                            confidence: Confidence::Extracted,
                                            file: f,
                                            line: imp.line,
                                            context,
                                            runs: Some(imp.runs),
                                            sync: 0,
                                        },
                                    );
                                }
                            }
                            continue;
                        }
                        Target::Ext(e, rest) => {
                            let (id, label, eco) = p.ext_node_id(e, &rest, true);
                            ext_target_id((id.clone(), label, eco));
                            id
                        }
                        _ => continue,
                    };
                    one.push(
                        &mut edges,
                        EdgeOut {
                            source: p.hubs[f].clone(),
                            target: p.shared(&id),
                            relation,
                            confidence: Confidence::Extracted,
                            file: f,
                            line: imp.line,
                            context,
                            runs: Some(imp.runs),
                            sync: 0,
                        },
                    );
                }
            }
        }
    }
    // (the indexes and every file's results, let go: handed back)
    crate::measure::trim();
    crate::measure::edges(
        one.given,
        edges.len(),
        edges.iter().map(|e| e.source.len() + e.target.len()).sum(),
    );
    drop(one);
    for e in &edges {
        let fam = files[e.file].lang.map(Family::of).map(|f| f.name()).unwrap_or("?");
        let st = stats.entry(fam.to_string()).or_default();
        *st.edges.entry(e.relation.to_string()).or_default() += 1;
        if e.confidence == Confidence::Inferred {
            st.inferred += 1;
        }
    }
    // external ids are claimed last; one that a project node already holds
    // gets a suffix, and its edges follow
    let mut renamed: HashMap<String, Arc<str>> = HashMap::new();
    resource_nodes.sort();
    resource_nodes.dedup();
    let mut nodes: Vec<Value> = resource_nodes
        .into_iter()
        .map(|(id, key, kind)| {
            let claimed = asm.ids.claim(id.clone());
            if *claimed != *id {
                renamed.insert(id, claimed.clone());
            }
            json!({
                "id": &*claimed,
                "label": key,
                "norm_label": key.to_lowercase(),
                "file_type": "concept",
                "type": "resource",
                "resource": kind.as_str(),
                "key": key,
                "source_file": "",
            })
        })
        .collect();
    let ext: Vec<Value> = ext_nodes
        .into_iter()
        .map(|(id, label, eco)| {
            let claimed = asm.ids.claim(id.clone());
            if *claimed != *id {
                renamed.insert(id, claimed.clone());
            }
            json!({
                "id": &*claimed,
                "label": label,
                "norm_label": label.to_lowercase(),
                "file_type": "concept",
                "type": "external",
                "external": true,
                "source_file": "",
                "ecosystem": eco,
            })
        })
        .collect();
    nodes.extend(ext);
    for r in route_nodes {
        let claimed = asm.ids.claim(r.id.clone());
        if *claimed != *r.id {
            renamed.insert(r.id.clone(), claimed.clone());
        }
        let mut v = json!({
            "id": &*claimed,
            "label": r.label,
            "norm_label": r.label.to_lowercase(),
            "file_type": "route",
            "type": "route",
            "method": r.method,
            "pattern": r.pattern,
            "key": r.key,
            "framework": r.framework,
            "source_file": files[r.file].path,
            "source_location": format!("L{}", r.line),
        });
        if r.unresolved {
            v["prefix_unresolved"] = json!(true);
        }
        nodes.push(v);
    }
    // (in place: the ids a project node already held, and every id as the
    // allocator holds it, so that an external name's edges share one)
    for e in edges.iter_mut() {
        let shared = |id: &Arc<str>| match renamed.get(&**id) {
            Some(to) => to.clone(),
            None => asm.ids.shared(id),
        };
        e.source = shared(&e.source);
        e.target = shared(&e.target);
    }
    edges.shrink_to_fit();
    rss("edges typed");
    let links = crate::graph::links::Resolved {
        edges,
        paths: files.iter().map(|f| f.path.clone()).collect(),
    };
    // each as the time it took
    timings.push(("resolve.post", started.elapsed().as_millis()));
    for i in (1..timings.len()).rev() {
        timings[i].1 -= timings[i - 1].1;
    }
    Resolution {
        nodes,
        links,
        stats,
        unresolved: left,
        phases: timings,
        cache_written,
        reused,
        workers: used_workers,
        workers_wanted: wanted_workers,
        stopped: false,
    }
}

/// ORM methods that read rows of a model's table, and that write them.
const ORM_READS: &[&str] = &[
    "get",
    "filter",
    "filter_by",
    "all",
    "first",
    "last",
    "find",
    "find_by",
    "findOne",
    "findById",
    "findAll",
    "findBy",
    "findMany",
    "findUnique",
    "findFirst",
    "where",
    "select",
    "count",
    "exists",
    "aggregate",
    "exclude",
    "order_by",
    "values",
    "pluck",
    "paginate",
    "Find",
    "FindAsync",
    "Where",
    "FirstOrDefault",
    "FirstOrDefaultAsync",
    "SingleOrDefault",
    "SingleOrDefaultAsync",
    "Any",
    "AnyAsync",
    "ToList",
    "ToListAsync",
    "CountAsync",
    "findAndCountAll",
    "fetch",
    "fetchAll",
    "fetchOne",
    "fetchCount",
    "fetchCursor",
];
/// sqlite_orm's and ODB's storage methods that write, and that read.
const CPP_ORM_WRITES: &[&str] = &[
    "insert",
    "replace",
    "update",
    "remove",
    "remove_all",
    "insert_range",
    "replace_range",
    "persist",
    "erase",
    "erase_query",
];
const CPP_ORM_READS: &[&str] = &[
    "get_all",
    "get",
    "get_pointer",
    "get_optional",
    "get_all_pointer",
    "get_all_optional",
    "count",
    "iterate",
    "load",
    "find",
    "query",
    "query_one",
    "query_value",
];

const ORM_WRITES: &[&str] = &[
    "create",
    "save",
    "update",
    "delete",
    "destroy",
    "insert",
    "update_or_create",
    "get_or_create",
    "bulk_create",
    "bulk_update",
    "persist",
    "remove",
    "upsert",
    "increment",
    "decrement",
    "updateOne",
    "updateMany",
    "deleteOne",
    "deleteMany",
    "insertMany",
    "findOneAndUpdate",
    "findByIdAndUpdate",
    "findOneAndDelete",
    "findByIdAndDelete",
    "Add",
    "AddAsync",
    "AddRange",
    "Remove",
    "RemoveRange",
    "Update",
    "UpdateRange",
    "Attach",
    "save!",
    "create!",
    "update!",
    "destroy!",
    "delete_all",
    "deleteAll",
    "update_all",
    "insert_all",
    "upsert_all",
    "forceDelete",
    "truncate",
];

/// GORM's methods that read rows of a model's table, and that write them.
const GORM_READS: &[&str] =
    &["First", "Find", "Take", "Last", "FindInBatches", "Count", "Pluck", "Scan"];
const GORM_WRITES: &[&str] = &[
    "Create",
    "CreateInBatches",
    "Save",
    "Delete",
    "Update",
    "Updates",
    "UpdateColumn",
    "UpdateColumns",
    "FirstOrCreate",
];

/// The table GORM names a model after: the struct's name in snake case,
/// made plural (`UserProfile` → `user_profiles`, `Category` → `categories`).
fn gorm_table(name: &str) -> String {
    let cs: Vec<char> = name.chars().collect();
    let mut snake = String::new();
    for (i, c) in cs.iter().enumerate() {
        if c.is_uppercase() && i > 0 {
            let prev = cs[i - 1];
            let next_lower = cs.get(i + 1).is_some_and(|n| n.is_lowercase());
            if prev.is_lowercase() || prev.is_ascii_digit() || (prev.is_uppercase() && next_lower) {
                snake.push('_');
            }
        }
        snake.extend(c.to_lowercase());
    }
    let consonant_y =
        snake.ends_with('y') && !snake[..snake.len() - 1].ends_with(['a', 'e', 'i', 'o', 'u']);
    if consonant_y {
        snake.pop();
        snake + "ies"
    } else if snake.ends_with(['s', 'x', 'z']) || snake.ends_with("ch") || snake.ends_with("sh") {
        snake + "es"
    } else {
        snake + "s"
    }
}

/// Names a type's constructor-like functions go by.
fn is_factory(name: &str) -> bool {
    matches!(
        name,
        "new"
            | "create"
            | "of"
            | "from"
            | "build"
            | "builder"
            | "default"
            | "instance"
            | "getInstance"
            | "get_instance"
            | "shared"
            | "init"
            | "make"
            | "open"
            | "parse"
    ) || name.starts_with("new_")
        || name.starts_with("New")
        || name.starts_with("from_")
        || name.starts_with("with_")
        || name.starts_with("create")
}

/// The relation to an external base: C# names its interfaces `IThing`.
fn external_base(kind: RefKind, fam: Family, path: &[String]) -> &'static str {
    match kind {
        RefKind::Implements => "implements",
        RefKind::MixesIn => "mixes_in",
        RefKind::Embeds => "embeds",
        RefKind::Base => {
            let last = path.last().map(String::as_str).unwrap_or("");
            let mut ch = last.chars();
            let iface = fam == Family::CSharp
                && ch.next() == Some('I')
                && ch.next().is_some_and(|c| c.is_uppercase());
            if iface {
                "implements"
            } else {
                "inherits"
            }
        }
        _ => "inherits",
    }
}

/// The reasons of an unresolved row whose receiver has no type the source
/// gives: any implementation of a library type could be it.
const UNTYPED_RECEIVER_REASONS: &[&str] = &[
    "untyped local or parameter",
    "closure parameter outside any definition",
    "local the walk cannot type",
    "head name not found",
    "field or variable: its type names nothing",
];

/// Library bases that declare no member a call would name: markers,
/// equality and ordering, serialization, the roots of errors.
const MARKER_BASES: &[&str] = &[
    "Sendable",
    "Equatable",
    "Hashable",
    "Comparable",
    "Codable",
    "Encodable",
    "Decodable",
    "Identifiable",
    "CustomStringConvertible",
    "CustomDebugStringConvertible",
    "Stringable",
    "JsonSerializable",
    "Serializable",
    "Cloneable",
    "Error",
    "Exception",
    "Throwable",
    "RuntimeException",
    "IllegalStateException",
    "IllegalArgumentException",
    "IEquatable",
    "IComparable",
    "Debug",
    "Clone",
    "Copy",
    "PartialEq",
    "Eq",
    "Hash",
    "Default",
    "Display",
    "Closeable",
    "AutoCloseable",
    "IDisposable",
    "IAsyncDisposable",
    "Disposable",
];

/// The template a C++ specialization's name specializes: `AsyncWrapper` of
/// `AsyncWrapper<T, true>`, `cpr.AsyncWrapper` of `cpr.AsyncWrapper<T, true>`.
fn specialized(name: &str) -> Option<&str> {
    let i = name.find('<')?;
    (i > 0 && name.ends_with('>')).then(|| &name[..i])
}

/// The arguments a C++ specialization's name writes: `T`, `true` of
/// `AsyncWrapper<T, true>` (top-level commas only).
fn specialization_args(name: &str) -> Vec<String> {
    let Some(i) = name.find('<') else { return Vec::new() };
    let inner = name[i + 1..].strip_suffix('>').unwrap_or(&name[i + 1..]);
    let (mut out, mut cur, mut depth) = (Vec::new(), String::new(), 0i32);
    for ch in inner.chars() {
        match ch {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push(cur.trim().to_string());
                cur.clear();
                continue;
            }
            _ => {}
        }
        cur.push(ch);
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// Whether a template argument is a value written out (`true`, `3`,
/// `'c'`): a specialization for it fits only that value.
fn literal_arg(a: &str) -> bool {
    matches!(a, "true" | "false" | "nullptr")
        || a.chars().next().is_some_and(|c| c.is_ascii_digit() || c == '\'' || c == '-')
}

/// A path in someone else's code or minified (`benchmarks/unresolved.py`'s
/// and the analysis scope's rule, by the path alone).
fn vendored_path(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    let name = parts.last().copied().unwrap_or("");
    name.contains(".min.")
        || parts[..parts.len().saturating_sub(1)].iter().any(|p| {
            matches!(
                *p,
                "vendor" | "node_modules" | "wwwroot" | "third_party" | "dist" | "bower_components"
            )
        })
}

/// The names an operator use tries in turn, written `a|b` (`__iadd__|__add__`,
/// `operator!=|operator==`). A C++ operator function's own name may hold a
/// `|` (`operator|`, `operator||`, `operator|=`): there each name starts with
/// `operator`.
fn alternatives(names: &str) -> Vec<&str> {
    if !names.starts_with("operator") {
        return names.split('|').collect();
    }
    let mut out = Vec::new();
    let mut start = 0;
    for (i, _) in names.match_indices("|operator") {
        if i > start {
            out.push(&names[start..i]);
            start = i + 1;
        }
    }
    out.push(&names[start..]);
    out
}

/// How a C++ argument converts to a parameter (`fit`).
enum CppRank {
    Fits(i32),
    No,
    Unknown,
}

/// A built-in arithmetic type of C / C++, as written.
fn cpp_arithmetic(t: &str) -> bool {
    !t.is_empty()
        && t.split_whitespace().all(|w| {
            matches!(
                w,
                "unsigned"
                    | "signed"
                    | "char"
                    | "short"
                    | "int"
                    | "long"
                    | "float"
                    | "double"
                    | "bool"
                    | "wchar_t"
                    | "char8_t"
                    | "char16_t"
                    | "char32_t"
            ) || (w.ends_with("_t") && !w.contains("::"))
        })
}

/// The conversion of a C++ argument `(base, shape, rvalue)` to a parameter
/// written `base|shape`, by [over.ics.rank]: identity 60, a qualification
/// added (or a `const&` taking a non-const object) 50, a promotion 40, a
/// conversion 30 (a derived class to its base is ranked by `fit`, between
/// 30 and 40), a pointer to `void*` 20, a pointer to `bool` 10; `No` where
/// none is allowed, and `Unknown` where the class types or values decide.
fn cpp_conversion_rank(given: &(String, String, bool), param: &str) -> CppRank {
    let Some((pb, ps)) = param.split_once('|') else { return CppRank::Unknown };
    let (gb, gs, rvalue) = (given.0.as_str(), given.1.as_str(), given.2);
    let parts = |s: &str| {
        let constant = s.starts_with("const");
        let rest = s.trim_start_matches("const");
        let ptrs = rest.chars().filter(|c| *c == '*').count();
        let reference = if rest.ends_with("&&") {
            2
        } else if rest.ends_with('&') {
            1
        } else {
            0
        };
        (constant, ptrs, reference)
    };
    let (gc, gp, _) = parts(gs);
    let (pc, pp, pr) = parts(ps);
    let last = |t: &str| t.rsplit("::").next().unwrap_or(t).trim().to_string();
    let same = last(gb) == last(pb);
    // a non-const lvalue reference binds no temporary and no const object
    if pr == 1 && !pc && pp == 0 && (rvalue || gc) {
        return CppRank::No;
    }
    // an rvalue reference binds no lvalue of its own type (a conversion would
    // make a temporary it binds)
    if pr == 2 && pp == 0 && !rvalue && (same || (cpp_arithmetic(gb) && cpp_arithmetic(pb))) {
        return CppRank::No;
    }
    // (any object pointer converts to `void*`)
    if gp > 0 && pp == 1 && pb == "void" && gb != "void" {
        return if gc && !pc { CppRank::No } else { CppRank::Fits(20) };
    }
    if gp != pp {
        if gp > 0 && pp == 0 && pr == 0 && pb == "bool" {
            return CppRank::Fits(10);
        }
        // (a literal `0` is a null pointer)
        if rvalue && pp > 0 {
            return CppRank::Unknown;
        }
        if cpp_arithmetic(gb) && cpp_arithmetic(pb) {
            return CppRank::No;
        }
        return CppRank::Unknown;
    }
    if gp > 0 {
        if !same {
            return if cpp_arithmetic(gb) && cpp_arithmetic(pb) {
                CppRank::No
            } else {
                CppRank::Unknown
            };
        }
        return match (gc, pc) {
            (true, false) => CppRank::No,
            (false, true) => CppRank::Fits(50),
            _ => CppRank::Fits(60),
        };
    }
    if same {
        // a reference: the less cv-qualified one binds better
        // and an rvalue binds an rvalue reference before a const one
        return if (pr == 1 && pc && !gc && !rvalue) || (pr == 1 && rvalue) {
            CppRank::Fits(50)
        } else {
            CppRank::Fits(60)
        };
    }
    if cpp_arithmetic(gb) && cpp_arithmetic(pb) {
        if pr == 1 && !pc {
            return CppRank::No;
        }
        let promoted = matches!(
            (gb, pb),
            (
                "bool"
                    | "char"
                    | "signed char"
                    | "unsigned char"
                    | "short"
                    | "unsigned short"
                    | "short int"
                    | "wchar_t"
                    | "char16_t"
                    | "char32_t",
                "int"
            ) | ("float", "double")
        );
        return CppRank::Fits(if promoted { 40 } else { 30 });
    }
    CppRank::Unknown
}

#[cfg(test)]
mod tests {
    use super::*;
    use bincode::Options;

    /// The cache written from the borrowed view has the bytes of the owned
    /// structure, which is what an update reads back.
    #[test]
    fn the_cache_view_writes_the_bytes_of_the_owned_cache() {
        let edge = |source: &str, target: &str, inferred: bool, runs: Option<Runs>| EdgeOut {
            source: Arc::from(source),
            target: Arc::from(target),
            relation: "calls",
            confidence: if inferred { Confidence::Inferred } else { Confidence::Extracted },
            file: 3,
            line: 17,
            context: "call",
            runs,
            sync: 0,
        };
        let out = FileOut {
            edges: vec![
                edge("a_f", "b_g", false, None),
                edge("a_f", "ext_h", true, Some(Runs::Deferred)),
            ],
            left: Vec::new(),
            orm: vec![("users".into(), "a_f".into(), 3, 9, true)],
            ext: vec![("ext_h".into(), "h".into(), "npm")],
            stats: ResolveStats { unresolved: 4, ..Default::default() },
            frame: trace::Flat {
                files: vec![1, 2].into_boxed_slice(),
                keys: vec![7, 8, 9].into_boxed_slice(),
                all: true,
                used: vec![(1, 2, 3)].into_boxed_slice(),
            },
        };
        let empty = FileOut::default();
        let keys: HashMap<u64, u64> = [(7, 70), (8, 80), (9, reuse::ABSENT)].into();
        let (prints, decl) = (vec![11, 12, 13], vec![21, 22, 23]);
        let owned = reuse::Stored {
            key: 5,
            files: vec![Some(out.to_stored()), None, Some(empty.to_stored())],
            prints: prints.clone(),
            decl: decl.clone(),
            keys: keys.clone(),
        };
        let view = StoredView {
            key: 5,
            files: vec![Some(out.stored_view()), None, Some(empty.stored_view())],
            prints: &prints,
            decl: &decl,
            keys: &keys,
        };
        let codec = bincode::DefaultOptions::new().with_fixint_encoding();
        assert_eq!(codec.serialize(&view).unwrap(), codec.serialize(&owned).unwrap());
        // and through the file an update reads
        let dir = std::env::temp_dir().join(format!("graphlore-view-{}", std::process::id()));
        let path = dir.join(reuse::FILE);
        reuse::store(&path, &view).unwrap();
        let back = reuse::load(&path, 5).expect("the cache reads back");
        let _ = std::fs::remove_dir_all(&dir);
        // (a map read back has an order of its own)
        assert_eq!(codec.serialize(&back.files).unwrap(), codec.serialize(&owned.files).unwrap());
        assert_eq!((back.key, &back.prints, &back.decl), (5, &prints, &decl));
        assert_eq!(back.keys, keys);
    }

    /// The workers that fit in the memory left: the calling thread's set is
    /// built, each other worker's is one more, and the reserve is kept.
    #[test]
    fn the_workers_are_as_many_as_the_memory_left_holds() {
        // room for the reserve (5 sets of 600) and 3 more sets: 4 workers
        assert_eq!(workers_for_memory(8, 600, 600 * (RESERVE_SETS + 3)), 4);
        // no fewer than one, whatever is left
        assert_eq!(workers_for_memory(8, 600, 0), 1);
        assert_eq!(workers_for_memory(8, 600, 600 * RESERVE_SETS - 1), 1);
        // no more than the cores and files allow
        assert_eq!(workers_for_memory(4, 600, 1 << 40), 4);
        // a set measured as nothing is not a division by zero
        assert_eq!(workers_for_memory(4, 0, 1000), 4);
        assert_eq!(workers_for_memory(1, 600, 1 << 40), 1);
    }
}
