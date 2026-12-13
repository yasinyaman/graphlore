//! What one file yields: definitions with their spans, document headings, and
//! (from phase 2 on) imports and references. The graph is assembled from these.

use serde::{Deserialize, Serialize};

use crate::lang::Lang;

/// What a definition is. Decides its label (`name()`, `.name()`, bare), the
/// relation that links it to its parent, and whether it becomes a graph node.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum DefKind {
    Class,
    Struct,
    Interface,
    Enum,
    EnumMember,
    Function,
    Method,
    Constructor,
    /// A module that is a definition in its own right (Ruby `module`).
    Module,
    /// A scope that only prefixes names: C++/C#/PHP/TS namespaces, Rust inline
    /// `mod`, packages. No graph node.
    Namespace,
    /// Adds members to a type defined elsewhere (Swift `extension`). No graph
    /// node; its members belong to the type it extends.
    Extension,
    TypeAlias,
    /// A property or field of a type (C# / Swift / Kotlin properties, TS class
    /// fields). Not a span `spans.py` reports.
    Property,
    /// A module-level constant (`const X = …` in TS/JS, Rust `const`).
    Constant,
    /// A module-level or package-level variable: state that every function of
    /// the module can read and write (Python module assignments, Go `var`,
    /// JS `let`, C globals, Rust `static`).
    Variable,
    #[default]
    Other,
}

impl DefKind {
    pub fn is_callable(self) -> bool {
        matches!(self, DefKind::Function | DefKind::Method | DefKind::Constructor)
    }

    /// Kinds whose callables are methods and that `_callable_class` marks.
    pub fn is_class_like(self) -> bool {
        matches!(
            self,
            DefKind::Class | DefKind::Struct | DefKind::Interface | DefKind::Enum | DefKind::Module
        )
    }

    /// State a definition can read or write: a variable, a property, a constant.
    pub fn is_state(self) -> bool {
        matches!(self, DefKind::Property | DefKind::Constant | DefKind::Variable)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            DefKind::Class => "class",
            DefKind::Struct => "struct",
            DefKind::Interface => "interface",
            DefKind::Enum => "enum",
            DefKind::EnumMember => "enum_member",
            DefKind::Function => "function",
            DefKind::Method => "method",
            DefKind::Constructor => "constructor",
            DefKind::Module => "module",
            DefKind::Namespace => "namespace",
            DefKind::Extension => "extension",
            DefKind::TypeAlias => "type_alias",
            DefKind::Property => "property",
            DefKind::Constant => "constant",
            DefKind::Variable => "variable",
            DefKind::Other => "other",
        }
    }
}

/// One definition. Lines are 1-based and inclusive.
/// The fields few of them set are kept apart (`rare`); the facts are read
/// and written as they always were, every field in its place (`DefWire`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(from = "DefWire")]
pub struct Def {
    /// The bare name (`acquire`, `Get`), never qualified.
    pub name: String,
    /// The dotted chain of enclosing names, exactly as graphlore's `spans.py`
    /// builds it (`Fixed.acquire`, `Client.Get`, `tests.runs`).
    pub qualname: String,
    pub kind: DefKind,
    /// The first line of the definition's region: its leading doc comments,
    /// decorators and attributes included.
    pub region_start: u32,
    /// The line the definition itself starts on (what a node's line points at).
    pub def_line: u32,
    pub end_line: u32,
    /// Index of the lexically enclosing definition in the same `defs` list.
    pub parent: Option<usize>,
    /// C#: declared `private` (including `private protected`). Such a member is
    /// a candidate only where its containing type's body can see it.
    pub private: bool,
    /// C#: an explicit interface implementation, which is not a member of its
    /// class under the bare method name (`void I.M()`).
    pub explicit_interface: bool,
    /// C#: declared with `override`. Member lookup leaves it to the virtual
    /// member it overrides; dispatch still reaches its body.
    pub is_override: bool,
    /// C#: declared with `new`. It hides an inherited member but neither
    /// overrides it nor replaces an interface mapping supplied by a base class.
    pub is_new: bool,
    /// C#: declared with `static`; a receiver through a value cannot invoke it,
    /// and a receiver through a type cannot invoke an instance overload.
    pub is_static: bool,
    /// C++: a friend function defined in a class. It is not a class member for
    /// lookup, but argument-dependent lookup finds it through its arguments.
    pub friend: bool,
    /// C++: a function written `= delete`: overload resolution can pick one,
    /// but a program that calls it does not compile, so an operator
    /// expression is never read as a call of one (an assignment to a
    /// pointer of a class whose `operator=` is deleted).
    pub deleted: bool,
    /// C++: a member function written `const` after its parameters: the one
    /// a const object calls, and the worse one for another.
    pub const_method: bool,
    /// C++: an `enum class` or `enum struct`, whose enumerators are names of
    /// the enumeration scope only, not of the scope around it.
    pub enum_scoped: bool,
    /// Rust: the method's receiver is written `&mut self`.
    pub rust_mut_self: bool,
    /// Rust: a function written under `impl Trait for Type` (an inherent
    /// `impl Type` after it in the file is not that trait's).
    pub trait_impl: bool,
    /// A class with no name of its own (Java `new Callback<T>() { … }`, a
    /// Kotlin `object : Listener { … }`), which goes by the type it
    /// implements: no name lookup finds it.
    pub anonymous: bool,
    /// What the grammar took for a declaration but the source makes a
    /// variable (C++ `Pool pool(context);` beside a local `context`): kept
    /// for the spans, no node and no name.
    pub misread: bool,
    /// A misread declaration `spans.py`'s grammar reads as the variable it
    /// is (`Random rnd(seed());`): no span either.
    pub unspanned: bool,
    /// A closure no definition holds (`test('…', () => { … })`, an RSpec
    /// `it '…' do … end`): no node and no name, only the scope of the locals
    /// declared in it. Its parent is the block around it, if any.
    pub block: bool,
    /// Written in a closure that is called where it is written, as the value
    /// of a declaration of this name (`var Dataset = (function () { function
    /// Dataset() {} return Dataset })()`): the scope around that closure
    /// knows it by its name too.
    pub returned_out: bool,
    /// TypeScript: declared in `declare global { … }`, a name of every file
    /// whatever file writes it (a module's declarations are otherwise its own).
    pub global: bool,
    /// A C# field, rather than a property of the same `Property` kind: an
    /// assignable variable location for C# 14's instance compound operators.
    pub field: bool,
    /// A C# property with a body (`get { … }`, `set => …`, `=> expr`): what
    /// its body uses is the property's use, as a method's is the method's.
    pub computed: bool,
    /// Kotlin: a property declared `var` (no smart cast holds across a read
    /// of it).
    pub mutable: bool,
    /// A Kotlin function declared `operator` or `infix` (or `override`,
    /// which keeps what it overrides): only such a member answers an
    /// operator or infix call; otherwise the extension is meant.
    pub operator: bool,
    /// How many parameters a callable declares.
    pub params: Option<u8>,
    /// Those parameters, in order: what tells one overload from another.
    pub plist: Vec<ParamFact>,
    /// What a callable's `return`s and expression body construct or call
    /// (`return Foo()`, `fun f() = Builder(x)`, `return self`), as paths: the
    /// result of one that declares none.
    pub returns: Vec<Vec<String>>,
    /// Inside a test region of a source file (Rust `#[cfg(test)]`, `#[test]`).
    pub is_test: bool,
    /// Found by the reference walk (a property, a constant), not by the
    /// `spans.py` rule: left out of `file_spans`.
    pub extra: bool,
    /// A C/C++ prototype or a method declared in its class: a declaration
    /// whose body is elsewhere.
    pub decl_only: bool,
    /// A variable or field that holds a collection or a builder (`{}`, `[]`,
    /// `new Map()`, `mutableListOf()`, `List<T>`): a call of a mutating method
    /// on it (`add`, `set`, `clear`) changes it. On anything else such a name
    /// says nothing (`client.delete(url)` sends a request).
    pub container: bool,
    /// What constructs a variable's value (`settings = Settings()`: `Settings`),
    /// so `settings.API_V1_STR` resolves through it.
    pub value_path: Option<Vec<String>>,
    /// That collection is a map: `elem` is its values' type, and iterating it
    /// gives entries (or keys), not values.
    pub keyed: bool,
    /// A Rust function of an impl written for one of its own type parameters
    /// (`impl<'a, M: Matcher> Matcher for &'a M`): it is no method of a type
    /// the project or a library defines, so a library's value is not asked it.
    pub blanket: bool,
    /// The type a variable, field or constant is declared with, as written.
    pub declared_type: Option<Vec<String>>,
    /// The first name of the outer type that declaration writes, before a
    /// wrapper is taken off (`std` of `std::future<T>`): only the diagnostics
    /// read it.
    pub written_head: Option<String>,
    /// What the wrapper a field is declared as, or a callable declares it
    /// returns, holds: `Option<Foo>`, `Promise<Foo>`, `Box<dyn Foo>` → `Foo`.
    pub wraps: Option<Vec<String>>,
    /// That wrapper holds its value closed (`Option`, `Optional`, `Mutex`,
    /// `Promise`, `Task`): what is called on it is the wrapper's own method
    /// until it is opened (`unwrap()`, `get()`, `await`, `?`, `.Result`).
    pub sealed: bool,
    /// The tree-sitter node the definition came from (for attaching
    /// references while the file is read, never serialised), and its byte
    /// range, which resolution reads too (a struct's fields in source order,
    /// the bodies of anonymous structs and inline namespaces): kept in the
    /// facts cache, or an update would resolve otherwise than a full build.
    pub node_id: usize,
    pub start_byte: usize,
    pub end_byte: usize,
    /// What few have (`rare()`, `rare_mut()`); none when all of it is empty.
    pub rare: Option<Box<DefRare>>,
}

/// The fields of a `Def` that few set.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DefRare {
    /// The type this definition belongs to when that is not its lexical parent:
    /// a Go receiver, a Rust `impl` target, C++ `Session::Get`, a Swift extension.
    pub owner: Option<String>,
    /// The type an extension function or method is written for (Kotlin `fun
    /// Km.toSpec()`, C# `static R Name(this string s)`): a member of that type
    /// to its callers, a plain function where it is defined.
    pub receiver: Option<String>,
    /// C, C++: a field declared with an anonymous struct type (`struct {
    /// void *data; void (*addRead)(void *); } ev;`): the bytes of that body,
    /// whose members the grammar gives to the struct around.
    pub inline_body: Option<(usize, usize)>,
    /// JS `var req = Object.create(http.IncomingMessage.prototype)`: what the
    /// object is created from (`http.IncomingMessage.prototype`).
    pub created_from: Option<Vec<String>>,
    /// Python `class C(metaclass=Meta)`: the metaclass written, whose
    /// methods are attributes of the class (3.3.3.1).
    pub metaclass: Option<Vec<String>>,
    /// Python `__match_args__ = ("repo", "other")`: the attributes a class
    /// pattern's positional captures take, in order (8.6.4.9).
    pub match_args: Vec<String>,
    /// A Kotlin class's companion object, by its name (`Companion` when it
    /// has none): `C.Companion.make()` and `C.Factory.make()` are C's.
    pub companion: Option<String>,
    /// JS `const Article = mongoose.model('Article')`: the model it names.
    pub model_name: Option<String>,
    /// Names a type answers to without a definition of them: Ruby
    /// `attr_accessor :status`, the members of the `Struct.new(:a, :b)` it
    /// inherits, `def_delegators`.
    pub attrs: Vec<String>,
    /// The names of the type parameters a callable declares (`<T>`).
    pub type_params: Vec<String>,
    /// For each of `type_params`, the first type it is bound by (`<S: Sink>`,
    /// `where T : Foo`): what a member asked of the parameter is a member of.
    pub type_bounds: Vec<Option<Vec<String>>>,
    /// C#: every interface, class and type-parameter constraint of each type
    /// parameter (`where T : IShape, ISized`), in declaration order.
    pub type_bounds_all: Vec<Vec<Vec<String>>>,
    /// Rust: the default type of each type parameter (`<T = Config>`), used
    /// only when the corresponding written type argument is absent.
    pub type_defaults: Vec<Option<Vec<String>>>,
    /// Rust `where` predicates whose left side is a type, not necessarily a
    /// bare type parameter (`Wrapper<T>: Show`, `T::Item: Show`, `Self: Shape`).
    pub where_bounds: Vec<(String, Vec<String>)>,
    /// The type parameters of a type that are bound by the type itself
    /// (`interface Builder<T : Builder<T>>`): a method that returns one
    /// returns the type it was called on.
    pub self_params: Vec<String>,
    /// The receiver of the callable's last function-typed parameter (Kotlin
    /// `block: Builder.() -> Unit`): what `this` is in a lambda passed to it.
    pub lambda_receiver: Option<Vec<String>>,
    /// The object a function is assigned to as a property (JS `res.send =
    /// function`, `View.prototype.render = …`, `{ get() {} }` in `const app =
    /// {…}`): what `this` means inside it when no class encloses it.
    pub object: Option<String>,
    /// The database table a data model maps to: a class with `__tablename__`,
    /// `@Table`, `[Table]`, `$table`, or one an ORM base makes a model (the
    /// class name, lower-cased), an EF `DbSet<T> Users` property, a Mongoose
    /// `mongoose.model('User')`.
    pub table: Option<String>,
    /// A variable's or constant's value when it is a short string literal
    /// (`API_V1_STR = "/api/v1"`), for a route prefix that names it.
    pub value: Option<String>,
    /// The element type of the collection a field is declared as, or a
    /// callable declares it returns (of a map: its values').
    pub elem: Option<Vec<String>>,
    /// The type of that map's keys.
    pub key: Option<Vec<String>>,
    /// The names a callable returns as a tuple or array literal (`return
    /// [copiedText, copy]`), in order: what a part names when its type does
    /// not.
    pub returned_parts: Vec<String>,
    /// The members of an object literal a function returns, as `(key, the
    /// name its value is)`: `return { show, hide: close }` gives `(show,
    /// show)` and `(hide, close)`.
    pub returned_members: Vec<(String, String)>,
    /// The lines a name is seen in, when that is narrower than its parent:
    /// an RSpec `let(:conn)` is a name of the `describe` / `context` block
    /// it is written in.
    pub scope_lines: Option<(u32, u32)>,
    /// The bytes a name is seen in, when they are fewer than its parent's: a
    /// Lua `local function f` is a name from its declaration to the end of
    /// its block, a `local f = function … end` only past the statement.
    pub scope_bytes: Option<(usize, usize)>,
    /// The type arguments written on a field's declared type, or on the type a
    /// callable declares it returns (`Response<User>`: `[["User"]]`); a type
    /// parameter of the class around is written as its name.
    pub targs: Vec<Vec<String>>,
    /// A Rust function of `impl Type<A, B> { … }`: the last names of the type
    /// arguments the impl's type is written with (`impl RequestBuilder<WithBody>`:
    /// `["WithBody"]`). Of the impls of one generic type, the one a call's
    /// turbofish names (`RequestBuilder::<WithBody>::new()`).
    pub owner_targs: Vec<String>,
    /// For each of `targs`, the element type when it is a collection
    /// (`Call<List<Contributor>>`: `Contributor`).
    pub targ_elems: Vec<Option<Vec<String>>>,
    /// A class's bases written with type arguments (`class UserRepo :
    /// Repo<User>`: `(["Repo"], [["User"]])`).
    pub base_targs: Vec<(Vec<String>, Vec<Vec<String>>)>,
    /// The parts of the tuple a callable declares it returns (`-> (A, B)`,
    /// `Pair<A, B>`, Go `(A, B, error)`), or a Rust tuple struct's numbered
    /// fields, in order; an empty path for a part with no type to name.
    pub rets: Vec<Vec<String>>,
    /// C# tuple return element names (`(Repo left, Other right)`), aligned
    /// with `rets`; unnamed elements use `Item1`, `Item2`, … instead.
    pub ret_names: Vec<String>,
    /// Which of those parts is a closed wrapper (a Rust tuple struct's
    /// `Arc<Mutex<State>>` field); empty when none is recorded.
    pub part_sealed: Vec<bool>,
    /// The arguments a C++ alias or typedef writes for the template it names,
    /// as written (`Response`, `true` of `AsyncWrapper<Response, true>`):
    /// what picks one of the template's specializations.
    pub alias_args: Vec<String>,
    /// The synchronization a state's declaration writes
    /// (`mutex`, `atomic`, `channel`, `concurrent`, `once`, `thread_local`,
    /// `volatile`, `actor`; `concurrency::sync_of`).
    pub sync: Option<String>,
    /// Java `@GuardedBy("lock")`: the lock that guards the field.
    pub guarded_by: Option<String>,
    /// Go, Rust: a field or variable written as a pointer, a reference or
    /// a container (`*Inner`, `&mut Inner`, `map[string]Inner`): a member
    /// written through it is not stored in it.
    pub indirect: bool,
    /// A callable that calls a closure it takes inside a lock it takes
    /// itself (Swift `func write(_ c: …) { lock.around { c(&value) } }`,
    /// Ruby `@m.synchronize { yield }`): a closure handed to it runs locked.
    pub locks_closure: bool,
    /// A callable whose every return gives back an object made in it and
    /// handed nowhere else (`fun newBuilder() = Builder(this)`, `return b`
    /// of a fresh local): a call of one makes a new object.
    pub returns_new: bool,
    /// Objective-C: the property an accessor method is written for (`on`
    /// of `@property (getter=isOn) int on;`), the name dot syntax uses.
    pub property: Option<String>,
}

static NO_DEF_RARE: DefRare = DefRare {
    owner: None,
    receiver: None,
    inline_body: None,
    created_from: None,
    metaclass: None,
    match_args: Vec::new(),
    companion: None,
    model_name: None,
    attrs: Vec::new(),
    type_params: Vec::new(),
    type_bounds: Vec::new(),
    type_bounds_all: Vec::new(),
    type_defaults: Vec::new(),
    where_bounds: Vec::new(),
    sync: None,
    guarded_by: None,
    indirect: false,
    locks_closure: false,
    returns_new: false,
    self_params: Vec::new(),
    lambda_receiver: None,
    object: None,
    table: None,
    value: None,
    elem: None,
    key: None,
    returned_parts: Vec::new(),
    returned_members: Vec::new(),
    scope_lines: None,
    scope_bytes: None,
    targs: Vec::new(),
    owner_targs: Vec::new(),
    targ_elems: Vec::new(),
    base_targs: Vec::new(),
    rets: Vec::new(),
    ret_names: Vec::new(),
    part_sealed: Vec::new(),
    alias_args: Vec::new(),
    property: None,
};

impl Def {
    /// The fields few set, empty where this one sets none.
    pub fn rare(&self) -> &DefRare {
        self.rare.as_deref().unwrap_or(&NO_DEF_RARE)
    }

    /// The fields few set, to set one of them.
    pub fn rare_mut(&mut self) -> &mut DefRare {
        self.rare.get_or_insert_with(Box::default)
    }

    /// No box for fields that are all empty (`rare_mut` makes one).
    fn shrink_rare(&mut self) {
        if self.rare.as_deref().is_some_and(|r| *r == NO_DEF_RARE) {
            self.rare = None;
        }
        if let Some(r) = self.rare.as_deref_mut() {
            r.match_args.shrink_to_fit();
            r.attrs.shrink_to_fit();
            r.type_params.shrink_to_fit();
            r.type_bounds.shrink_to_fit();
            r.type_bounds_all.shrink_to_fit();
            r.type_defaults.shrink_to_fit();
            r.where_bounds.shrink_to_fit();
            r.self_params.shrink_to_fit();
            r.returned_parts.shrink_to_fit();
            r.returned_members.shrink_to_fit();
            r.targs.shrink_to_fit();
            r.owner_targs.shrink_to_fit();
            r.targ_elems.shrink_to_fit();
            r.base_targs.shrink_to_fit();
            r.rets.shrink_to_fit();
            r.ret_names.shrink_to_fit();
            r.part_sealed.shrink_to_fit();
            r.alias_args.shrink_to_fit();
        }
    }
}

impl DefRare {
    /// A box for these fields, none when they are all empty.
    pub fn boxed(self) -> Option<Box<DefRare>> {
        (self != NO_DEF_RARE).then(|| Box::new(self))
    }
}

impl From<DefWire> for Def {
    fn from(w: DefWire) -> Def {
        let rare = DefRare {
            owner: w.owner,
            receiver: w.receiver,
            inline_body: w.inline_body,
            created_from: w.created_from,
            metaclass: w.metaclass,
            match_args: w.match_args,
            companion: w.companion,
            model_name: w.model_name,
            attrs: w.attrs,
            type_params: w.type_params,
            type_bounds: w.type_bounds,
            type_bounds_all: w.type_bounds_all,
            type_defaults: w.type_defaults,
            where_bounds: w.where_bounds,
            sync: w.sync,
            guarded_by: w.guarded_by,
            indirect: w.indirect,
            locks_closure: w.locks_closure,
            returns_new: w.returns_new,
            self_params: w.self_params,
            lambda_receiver: w.lambda_receiver,
            object: w.object,
            table: w.table,
            value: w.value,
            elem: w.elem,
            key: w.key,
            returned_parts: w.returned_parts,
            returned_members: w.returned_members,
            scope_lines: w.scope_lines,
            scope_bytes: w.scope_bytes,
            targs: w.targs,
            owner_targs: w.owner_targs,
            targ_elems: w.targ_elems,
            base_targs: w.base_targs,
            rets: w.rets,
            ret_names: w.ret_names,
            part_sealed: w.part_sealed,
            alias_args: w.alias_args,
            property: w.property,
        };
        Def {
            name: w.name,
            qualname: w.qualname,
            kind: w.kind,
            region_start: w.region_start,
            def_line: w.def_line,
            end_line: w.end_line,
            parent: w.parent,
            private: w.private,
            explicit_interface: w.explicit_interface,
            is_override: w.is_override,
            is_new: w.is_new,
            is_static: w.is_static,
            friend: w.friend,
            deleted: w.deleted,
            const_method: w.const_method,
            enum_scoped: w.enum_scoped,
            rust_mut_self: w.rust_mut_self,
            trait_impl: w.trait_impl,
            anonymous: w.anonymous,
            misread: w.misread,
            unspanned: w.unspanned,
            block: w.block,
            returned_out: w.returned_out,
            global: w.global,
            field: w.field,
            computed: w.computed,
            mutable: w.mutable,
            operator: w.operator,
            params: w.params,
            plist: w.plist,
            returns: w.returns,
            is_test: w.is_test,
            extra: w.extra,
            decl_only: w.decl_only,
            container: w.container,
            value_path: w.value_path,
            keyed: w.keyed,
            blanket: w.blanket,
            declared_type: w.declared_type,
            written_head: w.written_head,
            wraps: w.wraps,
            sealed: w.sealed,
            node_id: w.node_id,
            start_byte: w.start_byte,
            end_byte: w.end_byte,
            rare: rare.boxed(),
        }
    }
}

impl Serialize for Def {
    /// `DefWire`'s fields, in its order (`node_id` not written).
    fn serialize<Z: serde::Serializer>(&self, s: Z) -> Result<Z::Ok, Z::Error> {
        use serde::ser::SerializeStruct;
        let rare = self.rare();
        let mut m = s.serialize_struct("Def", 83)?;
        m.serialize_field("name", &self.name)?;
        m.serialize_field("qualname", &self.qualname)?;
        m.serialize_field("kind", &self.kind)?;
        m.serialize_field("region_start", &self.region_start)?;
        m.serialize_field("def_line", &self.def_line)?;
        m.serialize_field("end_line", &self.end_line)?;
        m.serialize_field("parent", &self.parent)?;
        m.serialize_field("owner", &rare.owner)?;
        m.serialize_field("private", &self.private)?;
        m.serialize_field("explicit_interface", &self.explicit_interface)?;
        m.serialize_field("is_override", &self.is_override)?;
        m.serialize_field("is_new", &self.is_new)?;
        m.serialize_field("is_static", &self.is_static)?;
        m.serialize_field("friend", &self.friend)?;
        m.serialize_field("deleted", &self.deleted)?;
        m.serialize_field("const_method", &self.const_method)?;
        m.serialize_field("enum_scoped", &self.enum_scoped)?;
        m.serialize_field("receiver", &rare.receiver)?;
        m.serialize_field("rust_mut_self", &self.rust_mut_self)?;
        m.serialize_field("trait_impl", &self.trait_impl)?;
        m.serialize_field("anonymous", &self.anonymous)?;
        m.serialize_field("misread", &self.misread)?;
        m.serialize_field("unspanned", &self.unspanned)?;
        m.serialize_field("block", &self.block)?;
        m.serialize_field("returned_out", &self.returned_out)?;
        m.serialize_field("global", &self.global)?;
        m.serialize_field("field", &self.field)?;
        m.serialize_field("computed", &self.computed)?;
        m.serialize_field("mutable", &self.mutable)?;
        m.serialize_field("inline_body", &rare.inline_body)?;
        m.serialize_field("created_from", &rare.created_from)?;
        m.serialize_field("metaclass", &rare.metaclass)?;
        m.serialize_field("match_args", &rare.match_args)?;
        m.serialize_field("companion", &rare.companion)?;
        m.serialize_field("operator", &self.operator)?;
        m.serialize_field("model_name", &rare.model_name)?;
        m.serialize_field("params", &self.params)?;
        m.serialize_field("plist", &self.plist)?;
        m.serialize_field("attrs", &rare.attrs)?;
        m.serialize_field("type_params", &rare.type_params)?;
        m.serialize_field("type_bounds", &rare.type_bounds)?;
        m.serialize_field("type_bounds_all", &rare.type_bounds_all)?;
        m.serialize_field("type_defaults", &rare.type_defaults)?;
        m.serialize_field("where_bounds", &rare.where_bounds)?;
        m.serialize_field("self_params", &rare.self_params)?;
        m.serialize_field("lambda_receiver", &rare.lambda_receiver)?;
        m.serialize_field("returns", &self.returns)?;
        m.serialize_field("is_test", &self.is_test)?;
        m.serialize_field("object", &rare.object)?;
        m.serialize_field("extra", &self.extra)?;
        m.serialize_field("decl_only", &self.decl_only)?;
        m.serialize_field("container", &self.container)?;
        m.serialize_field("table", &rare.table)?;
        m.serialize_field("value", &rare.value)?;
        m.serialize_field("value_path", &self.value_path)?;
        m.serialize_field("elem", &rare.elem)?;
        m.serialize_field("keyed", &self.keyed)?;
        m.serialize_field("key", &rare.key)?;
        m.serialize_field("returned_parts", &rare.returned_parts)?;
        m.serialize_field("returned_members", &rare.returned_members)?;
        m.serialize_field("scope_lines", &rare.scope_lines)?;
        m.serialize_field("scope_bytes", &rare.scope_bytes)?;
        m.serialize_field("targs", &rare.targs)?;
        m.serialize_field("owner_targs", &rare.owner_targs)?;
        m.serialize_field("blanket", &self.blanket)?;
        m.serialize_field("targ_elems", &rare.targ_elems)?;
        m.serialize_field("base_targs", &rare.base_targs)?;
        m.serialize_field("rets", &rare.rets)?;
        m.serialize_field("ret_names", &rare.ret_names)?;
        m.serialize_field("part_sealed", &rare.part_sealed)?;
        m.serialize_field("declared_type", &self.declared_type)?;
        m.serialize_field("written_head", &self.written_head)?;
        m.serialize_field("alias_args", &rare.alias_args)?;
        m.serialize_field("property", &rare.property)?;
        m.serialize_field("wraps", &self.wraps)?;
        m.serialize_field("sealed", &self.sealed)?;
        m.serialize_field("start_byte", &self.start_byte)?;
        m.serialize_field("end_byte", &self.end_byte)?;
        m.serialize_field("sync", &rare.sync)?;
        m.serialize_field("guarded_by", &rare.guarded_by)?;
        m.serialize_field("indirect", &rare.indirect)?;
        m.serialize_field("locks_closure", &rare.locks_closure)?;
        m.serialize_field("returns_new", &rare.returns_new)?;
        m.end()
    }
}

/// `Def` as the cache, `facts_hash` and the Python API read and write it:
/// every field in this order (`Def` writes the same itself).
#[derive(Deserialize)]
#[cfg_attr(test, derive(Serialize))]
struct DefWire {
    /// The bare name (`acquire`, `Get`), never qualified.
    name: String,
    /// The dotted chain of enclosing names, exactly as graphlore's `spans.py`
    /// builds it (`Fixed.acquire`, `Client.Get`, `tests.runs`).
    qualname: String,
    kind: DefKind,
    /// The first line of the definition's region: its leading doc comments,
    /// decorators and attributes included.
    region_start: u32,
    /// The line the definition itself starts on (what a node's line points at).
    def_line: u32,
    end_line: u32,
    /// Index of the lexically enclosing definition in the same `defs` list.
    parent: Option<usize>,
    /// The type this definition belongs to when that is not its lexical parent:
    /// a Go receiver, a Rust `impl` target, C++ `Session::Get`, a Swift extension.
    owner: Option<String>,
    /// C#: declared `private` (including `private protected`). Such a member is
    /// a candidate only where its containing type's body can see it.
    #[serde(default)]
    private: bool,
    /// C#: an explicit interface implementation, which is not a member of its
    /// class under the bare method name (`void I.M()`).
    #[serde(default)]
    explicit_interface: bool,
    /// C#: declared with `override`. Member lookup leaves it to the virtual
    /// member it overrides; dispatch still reaches its body.
    #[serde(default)]
    is_override: bool,
    /// C#: declared with `new`. It hides an inherited member but neither
    /// overrides it nor replaces an interface mapping supplied by a base class.
    #[serde(default)]
    is_new: bool,
    /// C#: declared with `static`; a receiver through a value cannot invoke it,
    /// and a receiver through a type cannot invoke an instance overload.
    #[serde(default)]
    is_static: bool,
    /// C++: a friend function defined in a class. It is not a class member for
    /// lookup, but argument-dependent lookup finds it through its arguments.
    #[serde(default)]
    friend: bool,
    /// C++: a function written `= delete`: overload resolution can pick one,
    /// but a program that calls it does not compile, so an operator
    /// expression is never read as a call of one (an assignment to a
    /// pointer of a class whose `operator=` is deleted).
    #[serde(default)]
    deleted: bool,
    /// C++: a member function written `const` after its parameters: the one
    /// a const object calls, and the worse one for another.
    #[serde(default)]
    const_method: bool,
    /// C++: an `enum class` or `enum struct`, whose enumerators are names of
    /// the enumeration scope only, not of the scope around it.
    #[serde(default)]
    enum_scoped: bool,
    /// The type an extension function or method is written for (Kotlin `fun
    /// Km.toSpec()`, C# `static R Name(this string s)`): a member of that type
    /// to its callers, a plain function where it is defined.
    #[serde(default)]
    receiver: Option<String>,
    /// Rust: the method's receiver is written `&mut self`.
    #[serde(default)]
    rust_mut_self: bool,
    /// Rust: a function written under `impl Trait for Type` (an inherent
    /// `impl Type` after it in the file is not that trait's).
    #[serde(default)]
    trait_impl: bool,
    /// A class with no name of its own (Java `new Callback<T>() { … }`, a
    /// Kotlin `object : Listener { … }`), which goes by the type it
    /// implements: no name lookup finds it.
    #[serde(default)]
    anonymous: bool,
    /// What the grammar took for a declaration but the source makes a
    /// variable (C++ `Pool pool(context);` beside a local `context`): kept
    /// for the spans, no node and no name.
    #[serde(default)]
    misread: bool,
    /// A misread declaration `spans.py`'s grammar reads as the variable it
    /// is (`Random rnd(seed());`): no span either.
    #[serde(default)]
    unspanned: bool,
    /// A closure no definition holds (`test('…', () => { … })`, an RSpec
    /// `it '…' do … end`): no node and no name, only the scope of the locals
    /// declared in it. Its parent is the block around it, if any.
    #[serde(default)]
    block: bool,
    /// Written in a closure that is called where it is written, as the value
    /// of a declaration of this name (`var Dataset = (function () { function
    /// Dataset() {} return Dataset })()`): the scope around that closure
    /// knows it by its name too.
    #[serde(default)]
    returned_out: bool,
    /// TypeScript: declared in `declare global { … }`, a name of every file
    /// whatever file writes it (a module's declarations are otherwise its own).
    #[serde(default)]
    global: bool,
    /// A C# field, rather than a property of the same `Property` kind: an
    /// assignable variable location for C# 14's instance compound operators.
    #[serde(default)]
    field: bool,
    /// A C# property with a body (`get { … }`, `set => …`, `=> expr`): what
    /// its body uses is the property's use, as a method's is the method's.
    #[serde(default)]
    computed: bool,
    /// Kotlin: a property declared `var` (no smart cast holds across a read
    /// of it).
    #[serde(default)]
    mutable: bool,
    /// C, C++: a field declared with an anonymous struct type (`struct {
    /// void *data; void (*addRead)(void *); } ev;`): the bytes of that body,
    /// whose members the grammar gives to the struct around.
    #[serde(default)]
    inline_body: Option<(usize, usize)>,
    /// JS `var req = Object.create(http.IncomingMessage.prototype)`: what the
    /// object is created from (`http.IncomingMessage.prototype`).
    #[serde(default)]
    created_from: Option<Vec<String>>,
    /// Python `class C(metaclass=Meta)`: the metaclass written, whose
    /// methods are attributes of the class (3.3.3.1).
    #[serde(default)]
    metaclass: Option<Vec<String>>,
    /// Python `__match_args__ = ("repo", "other")`: the attributes a class
    /// pattern's positional captures take, in order (8.6.4.9).
    #[serde(default)]
    match_args: Vec<String>,
    /// A Kotlin class's companion object, by its name (`Companion` when it
    /// has none): `C.Companion.make()` and `C.Factory.make()` are C's.
    #[serde(default)]
    companion: Option<String>,
    /// A Kotlin function declared `operator` or `infix` (or `override`,
    /// which keeps what it overrides): only such a member answers an
    /// operator or infix call; otherwise the extension is meant.
    #[serde(default)]
    operator: bool,
    /// JS `const Article = mongoose.model('Article')`: the model it names.
    #[serde(default)]
    model_name: Option<String>,
    /// How many parameters a callable declares.
    #[serde(default)]
    params: Option<u8>,
    /// Those parameters, in order: what tells one overload from another.
    #[serde(default)]
    plist: Vec<ParamFact>,
    /// Names a type answers to without a definition of them: Ruby
    /// `attr_accessor :status`, the members of the `Struct.new(:a, :b)` it
    /// inherits, `def_delegators`.
    #[serde(default)]
    attrs: Vec<String>,
    /// The names of the type parameters a callable declares (`<T>`).
    #[serde(default)]
    type_params: Vec<String>,
    /// For each of `type_params`, the first type it is bound by (`<S: Sink>`,
    /// `where T : Foo`): what a member asked of the parameter is a member of.
    #[serde(default)]
    type_bounds: Vec<Option<Vec<String>>>,
    /// C#: every interface, class and type-parameter constraint of each type
    /// parameter (`where T : IShape, ISized`), in declaration order.
    #[serde(default)]
    type_bounds_all: Vec<Vec<Vec<String>>>,
    /// Rust: the default type of each type parameter (`<T = Config>`), used
    /// only when the corresponding written type argument is absent.
    #[serde(default)]
    type_defaults: Vec<Option<Vec<String>>>,
    /// Rust `where` predicates whose left side is a type, not necessarily a
    /// bare type parameter (`Wrapper<T>: Show`, `T::Item: Show`, `Self: Shape`).
    #[serde(default)]
    where_bounds: Vec<(String, Vec<String>)>,
    /// The type parameters of a type that are bound by the type itself
    /// (`interface Builder<T : Builder<T>>`): a method that returns one
    /// returns the type it was called on.
    #[serde(default)]
    self_params: Vec<String>,
    /// The receiver of the callable's last function-typed parameter (Kotlin
    /// `block: Builder.() -> Unit`): what `this` is in a lambda passed to it.
    #[serde(default)]
    lambda_receiver: Option<Vec<String>>,
    /// What a callable's `return`s and expression body construct or call
    /// (`return Foo()`, `fun f() = Builder(x)`, `return self`), as paths: the
    /// result of one that declares none.
    #[serde(default)]
    returns: Vec<Vec<String>>,
    /// Inside a test region of a source file (Rust `#[cfg(test)]`, `#[test]`).
    is_test: bool,
    /// The object a function is assigned to as a property (JS `res.send =
    /// function`, `View.prototype.render = …`, `{ get() {} }` in `const app =
    /// {…}`): what `this` means inside it when no class encloses it.
    object: Option<String>,
    /// Found by the reference walk (a property, a constant), not by the
    /// `spans.py` rule: left out of `file_spans`.
    extra: bool,
    /// A C/C++ prototype or a method declared in its class: a declaration
    /// whose body is elsewhere.
    decl_only: bool,
    /// A variable or field that holds a collection or a builder (`{}`, `[]`,
    /// `new Map()`, `mutableListOf()`, `List<T>`): a call of a mutating method
    /// on it (`add`, `set`, `clear`) changes it. On anything else such a name
    /// says nothing (`client.delete(url)` sends a request).
    #[serde(default)]
    container: bool,
    /// The database table a data model maps to: a class with `__tablename__`,
    /// `@Table`, `[Table]`, `$table`, or one an ORM base makes a model (the
    /// class name, lower-cased), an EF `DbSet<T> Users` property, a Mongoose
    /// `mongoose.model('User')`.
    #[serde(default)]
    table: Option<String>,
    /// A variable's or constant's value when it is a short string literal
    /// (`API_V1_STR = "/api/v1"`), for a route prefix that names it.
    #[serde(default)]
    value: Option<String>,
    /// What constructs a variable's value (`settings = Settings()`: `Settings`),
    /// so `settings.API_V1_STR` resolves through it.
    #[serde(default)]
    value_path: Option<Vec<String>>,
    /// The element type of the collection a field is declared as, or a
    /// callable declares it returns (of a map: its values').
    #[serde(default)]
    elem: Option<Vec<String>>,
    /// That collection is a map: `elem` is its values' type, and iterating it
    /// gives entries (or keys), not values.
    #[serde(default)]
    keyed: bool,
    /// The type of that map's keys.
    #[serde(default)]
    key: Option<Vec<String>>,
    /// The names a callable returns as a tuple or array literal (`return
    /// [copiedText, copy]`), in order: what a part names when its type does
    /// not.
    #[serde(default)]
    returned_parts: Vec<String>,
    /// The members of an object literal a function returns, as `(key, the
    /// name its value is)`: `return { show, hide: close }` gives `(show,
    /// show)` and `(hide, close)`.
    #[serde(default)]
    returned_members: Vec<(String, String)>,
    /// The lines a name is seen in, when that is narrower than its parent:
    /// an RSpec `let(:conn)` is a name of the `describe` / `context` block
    /// it is written in.
    #[serde(default)]
    scope_lines: Option<(u32, u32)>,
    #[serde(default)]
    scope_bytes: Option<(usize, usize)>,
    /// The type arguments written on a field's declared type, or on the type a
    /// callable declares it returns (`Response<User>`: `[["User"]]`); a type
    /// parameter of the class around is written as its name.
    #[serde(default)]
    targs: Vec<Vec<String>>,
    /// A Rust function of `impl Type<A, B> { … }`: the last names of the type
    /// arguments the impl's type is written with (`impl RequestBuilder<WithBody>`:
    /// `["WithBody"]`). Of the impls of one generic type, the one a call's
    /// turbofish names (`RequestBuilder::<WithBody>::new()`).
    #[serde(default)]
    owner_targs: Vec<String>,
    /// A Rust function of an impl written for one of its own type parameters
    /// (`impl<'a, M: Matcher> Matcher for &'a M`): it is no method of a type
    /// the project or a library defines, so a library's value is not asked it.
    #[serde(default)]
    blanket: bool,
    /// For each of `targs`, the element type when it is a collection
    /// (`Call<List<Contributor>>`: `Contributor`).
    #[serde(default)]
    targ_elems: Vec<Option<Vec<String>>>,
    /// A class's bases written with type arguments (`class UserRepo :
    /// Repo<User>`: `(["Repo"], [["User"]])`).
    #[serde(default)]
    base_targs: Vec<(Vec<String>, Vec<Vec<String>>)>,
    /// The parts of the tuple a callable declares it returns (`-> (A, B)`,
    /// `Pair<A, B>`, Go `(A, B, error)`), or a Rust tuple struct's numbered
    /// fields, in order; an empty path for a part with no type to name.
    #[serde(default)]
    rets: Vec<Vec<String>>,
    /// C# tuple return element names (`(Repo left, Other right)`), aligned
    /// with `rets`; unnamed elements use `Item1`, `Item2`, … instead.
    #[serde(default)]
    ret_names: Vec<String>,
    /// Which of those parts is a closed wrapper (a Rust tuple struct's
    /// `Arc<Mutex<State>>` field); empty when none is recorded.
    #[serde(default)]
    part_sealed: Vec<bool>,
    /// The type a variable, field or constant is declared with, as written.
    #[serde(default)]
    declared_type: Option<Vec<String>>,
    /// The first name of the outer type that declaration writes, before a
    /// wrapper is taken off (`std` of `std::future<T>`): only the diagnostics
    /// read it.
    #[serde(default)]
    written_head: Option<String>,
    /// The arguments a C++ alias or typedef writes for the template it names,
    /// as written (`Response`, `true` of `AsyncWrapper<Response, true>`):
    /// what picks one of the template's specializations.
    #[serde(default)]
    alias_args: Vec<String>,
    /// Objective-C: the property an accessor method is written for.
    #[serde(default)]
    property: Option<String>,
    /// What the wrapper a field is declared as, or a callable declares it
    /// returns, holds: `Option<Foo>`, `Promise<Foo>`, `Box<dyn Foo>` → `Foo`.
    #[serde(default)]
    wraps: Option<Vec<String>>,
    /// That wrapper holds its value closed (`Option`, `Optional`, `Mutex`,
    /// `Promise`, `Task`): what is called on it is the wrapper's own method
    /// until it is opened (`unwrap()`, `get()`, `await`, `?`, `.Result`).
    #[serde(default)]
    sealed: bool,
    /// The tree-sitter node the definition came from (for attaching
    /// references while the file is read, never serialised), and its byte
    /// range, which resolution reads too (a struct's fields in source order,
    /// the bodies of anonymous structs and inline namespaces): kept in the
    /// facts cache, or an update would resolve otherwise than a full build.
    #[serde(skip)]
    node_id: usize,
    start_byte: usize,
    end_byte: usize,
    /// See `Def::rare().sync`.
    #[serde(default)]
    sync: Option<String>,
    /// See `Def::rare().guarded_by`.
    #[serde(default)]
    guarded_by: Option<String>,
    /// See `Def::rare().indirect`.
    #[serde(default)]
    indirect: bool,
    /// See `Def::rare().locks_closure`.
    #[serde(default)]
    locks_closure: bool,
    /// See `Def::rare().returns_new`.
    #[serde(default)]
    returns_new: bool,
}

/// A document heading (Markdown, reStructuredText).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Heading {
    pub level: u32,
    pub text: String,
    pub line: u32,
    pub end_line: u32,
}

/// A name of code written in a document: a Markdown code span (`` `Client` ``),
/// a reStructuredText role (``:class:`Client` ``), inline literal
/// (``` ``Client`` ```) or object directive (`.. class:: Client`). `docs::link`
/// turns the ones that name one project definition into `documents` edges.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocMention {
    /// As written, without decoration: `httpx.Client.send`, `Model.save`.
    pub name: String,
    pub line: u32,
    pub form: MentionForm,
    /// reST: the module a `.. module::` / `.. currentmodule::` above it names,
    /// which a name relative to it is read under first.
    pub module: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MentionForm {
    /// A code span or inline literal: something written as code.
    Literal,
    /// A role naming an object (`:func:`, `:class:`, `:meth:` …).
    Role,
    /// A directive describing an object (`.. class::`, `.. autofunction::`).
    Directive,
}

impl MentionForm {
    pub fn context(self) -> &'static str {
        match self {
            MentionForm::Literal => "literal",
            MentionForm::Role => "role",
            MentionForm::Directive => "directive",
        }
    }
}

/// When an import runs: what graphlore's `ImportChecker` calls its kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Runs {
    #[serde(rename = "module-level")]
    ModuleLevel,
    #[serde(rename = "deferred")]
    Deferred,
    #[serde(rename = "type-checking")]
    TypeChecking,
}

impl Runs {
    pub fn as_str(self) -> &'static str {
        match self {
            Runs::ModuleLevel => "module-level",
            Runs::Deferred => "deferred",
            Runs::TypeChecking => "type-checking",
        }
    }
}

/// The shape of an import statement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportForm {
    /// The whole module, bound to `alias` (or to its own first name when
    /// `alias` is `None`): Python `import a.b`, JS `import * as ns`, Go, Swift,
    /// a C `#include`, a Ruby `require`.
    Module,
    /// Names out of `module`: Python `from m import a`, JS named imports, Java
    /// `import a.b.C` (module `a.b`, name `C`), Rust `use a::b::C`, PHP `use`.
    From,
    /// Every public name of `module`: `from m import *`, Java `a.b.*`, Rust
    /// `use m::*`, Kotlin `x.*`, Scala `x._`, C# `using N;`.
    Wildcard,
    /// `export … from` in JS/TS: `names`, or everything when `names` is empty.
    ReExport,
    /// `import()` in JS/TS.
    Dynamic,
}

/// An import statement, as written. One statement can yield several facts
/// (Python `import a, b`; Rust `use a::{b, c}`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImportFact {
    pub line: u32,
    pub form: ImportForm,
    /// The module as written, separators kept (`..pkg.mod`, `./m`,
    /// `github.com/x/y`, `crate::a`, `A\B`, `x/y.h`).
    pub module: String,
    /// `(name, alias)` pairs for `From` and `ReExport`; JS default imports are
    /// `("default", local)`.
    pub names: Vec<(String, Option<String>)>,
    pub alias: Option<String>,
    pub runs: Runs,
    /// Java/Kotlin `import static`, C# `using static`.
    pub is_static: bool,
    /// A C `<system>` include, a Ruby `require` (not `require_relative`).
    pub system: bool,
    /// Rust `pub use`: what it imports, the module passes on.
    #[serde(default)]
    pub public: bool,
    /// Where the import is written: resolution reads it (the inline module a
    /// Rust `use` belongs to), so it is kept in the facts cache.
    pub byte: usize,
    /// Rust: the block a `use` is written in (`fn f() { use m::g; … }`), whose
    /// names only it sees; `None` for a `use` of the module.
    #[serde(default)]
    pub scope: Option<(usize, usize)>,
    /// Rust 2018 paths: the inline modules around a `use` whose path starts at
    /// a plain name, which is looked up in the innermost of them first.
    #[serde(default)]
    pub within: Vec<String>,
    /// JS / TS: the module is loaded by `require` (CommonJS), which picks
    /// the `require` condition of a package's `exports` / `imports`.
    #[serde(default)]
    pub require: bool,
    /// Elixir `import`: the functions `only:` lists, each `(name, arity)`
    /// (`only: :functions`, `:macros`, `:sigils` as `(":functions", 0)`).
    #[serde(default)]
    pub only: Vec<(String, u8)>,
    /// Elixir `import`: the functions `except:` lists, each `(name, arity)`.
    #[serde(default)]
    pub except: Vec<(String, u8)>,
}

/// What a reference is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefKind {
    /// A call; a call of a class is a construction.
    #[default]
    Call,
    /// `new X()`, `X { … }`, `X{}`: a construction of the type named.
    New,
    Inherits,
    Implements,
    /// A base in a list that does not say which (C#, Kotlin, Swift): an
    /// interface target makes it `implements`, anything else `inherits`.
    Base,
    MixesIn,
    Embeds,
    /// A type written in a signature or a field.
    Type,
    Decorator,
    /// A function passed as a value: an argument, an element of a collection.
    Indirect,
    /// `obj.name` read without a call: a property, or a method taken as a value.
    Attr,
    /// A bare name read as a value: a module variable, a constant, a field
    /// seen without `this`.
    Read,
    /// A name or member assigned to, or changed in place (`x += 1`,
    /// `x[k] = v`, `x.append(v)`).
    Write,
}

/// A name with a known type: a typed parameter, a typed field, a variable
/// assigned a construction (`x = Foo()`, `let x = Foo::new()`). The fields
/// few locals set are kept apart (`rare`); the facts are read and written as
/// they always were, every field in its place (`LocalWire`).
#[derive(Clone, Debug, Deserialize)]
#[serde(from = "LocalWire")]
pub struct Local {
    pub name: String,
    /// The type's path, or the constructor call's (`["Foo", "new"]`).
    pub path: Vec<String>,
    /// Written as the variable's type (parameter, field, `Foo x`), not
    /// guessed from what it is assigned.
    pub declared: bool,
    /// A field of a type (`this.x` / `self.x`), not a local variable.
    pub field: bool,
    /// From a plain assignment where assigning declares nothing (`service =
    /// retrofit.create(…)` in Java): a hint of what the assigned variable
    /// holds, not a local of its own, so it hides no outer name.
    pub assigned: bool,
    /// Declared as a map (`elem` is its values' type; see `Def::keyed`).
    pub keyed: bool,
    /// The arguments of the call the value is, as far as the site shows
    /// (at most 4): what binds a type parameter the function returns.
    pub value_args: Vec<ArgFact>,
    /// Declared as a wrapper that holds its value closed (`opt: Optional<Foo>`,
    /// `Arc<Mutex<Pool>>`): the path is what it holds (see `Def::sealed`).
    pub sealed: bool,
    pub from_def: Option<usize>,
    /// Where it is declared: a use written before it is no use of it, and of
    /// two of one name the one declared last before a use is meant.
    pub byte: usize,
    /// Where the block it is declared in ends (0: the whole definition, or a
    /// language without block scopes): of two of one name, a use has the one
    /// whose block it is written in.
    pub until: usize,
    /// Where the block `until` ends begins: two of one name in two blocks
    /// that end together (Go's `if v := a(); … {} else if v := b(); … {}`)
    /// are two. Read only while the facts are read (not in the cache).
    pub scope: usize,
    /// Where its declaration ends, for one declared with a value (0: none):
    /// inside its own value the name is still the outer one.
    pub after: usize,
    /// What few locals have (`rare()`, `rare_mut()`); none when all of it
    /// is empty.
    pub rare: Option<Box<LocalRare>>,
}

/// The fields of a local that few locals set.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocalRare {
    /// Rust: what a closure assigned to this local returns when called. This
    /// is deliberately not `path`: the local holds a callable, not its result.
    pub call_result: Option<Vec<String>>,
    /// Rust: the operand types of the tuple literal assigned to this local.
    pub tuple: Vec<Vec<String>>,
    /// Python: the type an annotated assignment writes beside a value the
    /// walk types (`x: Kind = pick()`): `path` is the value, which is what
    /// the name is narrowed to, and this what the name is where the value
    /// says nothing.
    pub annotated: Option<Vec<String>>,
    /// The element type of the collection the local is declared as (`xs:
    /// List<Foo>`, `Foo[] xs`, `xs []Foo`): what a loop over it, a lambda
    /// given to its `forEach`, `xs.first()` and `xs[0]` have.
    pub elem: Option<Vec<String>>,
    /// The type of that map's keys.
    pub key: Option<Vec<String>>,
    /// The type arguments its declared type is written with (see
    /// `Def::targs`): what the class's type parameters stand for here.
    pub targs: Vec<Vec<String>>,
    /// For each of `targs`, the element type when it is a collection.
    pub targ_elems: Vec<Option<Vec<String>>>,
    /// The type the value's call is handed explicitly: its one type argument
    /// (`mock<Foo>()`, `GetService<IFoo>()`) or a class literal among its
    /// arguments (`create(Service::class.java)`, `typeof(Bar)`).
    pub given: Option<Vec<String>>,
    /// The first name of the type its declaration writes, as written (see
    /// `Def::written_head`): only the diagnostics read it.
    pub written_head: Option<String>,
    /// C / C++: the declared type, `base|shape` (see `ParamFact::cpp_type`).
    pub cpp_type: Option<String>,
}

static NO_LOCAL_RARE: LocalRare = LocalRare {
    call_result: None,
    tuple: Vec::new(),
    annotated: None,
    elem: None,
    key: None,
    targs: Vec::new(),
    targ_elems: Vec::new(),
    given: None,
    written_head: None,
    cpp_type: None,
};

impl Local {
    /// The fields few locals set, empty where this one sets none.
    pub fn rare(&self) -> &LocalRare {
        self.rare.as_deref().unwrap_or(&NO_LOCAL_RARE)
    }

    /// The fields few locals set, to set one of them.
    pub fn rare_mut(&mut self) -> &mut LocalRare {
        self.rare.get_or_insert_with(Box::default)
    }

    /// No box for fields that are all empty (`rare_mut` makes one).
    fn shrink_rare(&mut self) {
        if self.rare.as_deref().is_some_and(|r| *r == NO_LOCAL_RARE) {
            self.rare = None;
        }
        if let Some(r) = self.rare.as_deref_mut() {
            r.tuple.shrink_to_fit();
            r.targs.shrink_to_fit();
            r.targ_elems.shrink_to_fit();
        }
    }
}

impl LocalRare {
    /// A box for these fields, none when they are all empty.
    pub fn boxed(self) -> Option<Box<LocalRare>> {
        (self != NO_LOCAL_RARE).then(|| Box::new(self))
    }
}

impl From<LocalWire> for Local {
    fn from(w: LocalWire) -> Local {
        let rare = LocalRare {
            call_result: w.call_result,
            tuple: w.tuple,
            annotated: w.annotated,
            elem: w.elem,
            key: w.key,
            targs: w.targs,
            targ_elems: w.targ_elems,
            given: w.given,
            written_head: w.written_head,
            cpp_type: w.cpp_type,
        };
        Local {
            name: w.name,
            path: w.path,
            declared: w.declared,
            field: w.field,
            assigned: w.assigned,
            keyed: w.keyed,
            value_args: w.value_args,
            sealed: w.sealed,
            from_def: w.from_def,
            byte: w.byte,
            until: w.until,
            scope: w.scope,
            after: w.after,
            rare: (rare != NO_LOCAL_RARE).then(|| Box::new(rare)),
        }
    }
}

impl Serialize for Local {
    /// `LocalWire`'s fields, in its order (`scope` is not written).
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let rare = self.rare();
        let mut m = s.serialize_struct("Local", 22)?;
        m.serialize_field("name", &self.name)?;
        m.serialize_field("path", &self.path)?;
        m.serialize_field("call_result", &rare.call_result)?;
        m.serialize_field("tuple", &rare.tuple)?;
        m.serialize_field("declared", &self.declared)?;
        m.serialize_field("annotated", &rare.annotated)?;
        m.serialize_field("field", &self.field)?;
        m.serialize_field("assigned", &self.assigned)?;
        m.serialize_field("elem", &rare.elem)?;
        m.serialize_field("keyed", &self.keyed)?;
        m.serialize_field("key", &rare.key)?;
        m.serialize_field("targs", &rare.targs)?;
        m.serialize_field("targ_elems", &rare.targ_elems)?;
        m.serialize_field("value_args", &self.value_args)?;
        m.serialize_field("given", &rare.given)?;
        m.serialize_field("sealed", &self.sealed)?;
        m.serialize_field("written_head", &rare.written_head)?;
        m.serialize_field("cpp_type", &rare.cpp_type)?;
        m.serialize_field("from_def", &self.from_def)?;
        m.serialize_field("byte", &self.byte)?;
        m.serialize_field("until", &self.until)?;
        m.serialize_field("after", &self.after)?;
        m.end()
    }
}

/// `Local` as the cache, `facts_hash` and the Python API read and write it:
/// every field in this order (`Local` writes the same itself).
#[derive(Deserialize)]
#[cfg_attr(test, derive(Serialize))]
struct LocalWire {
    name: String,
    /// The type's path, or the constructor call's (`["Foo", "new"]`).
    path: Vec<String>,
    /// Rust: what a closure assigned to this local returns when called. This
    /// is deliberately not `path`: the local holds a callable, not its result.
    #[serde(default)]
    call_result: Option<Vec<String>>,
    /// Rust: the operand types of the tuple literal assigned to this local.
    #[serde(default)]
    tuple: Vec<Vec<String>>,
    /// Written as the variable's type (parameter, field, `Foo x`), not
    /// guessed from what it is assigned.
    declared: bool,
    /// Python: the type an annotated assignment writes beside a value the
    /// walk types (`x: Kind = pick()`): `path` is the value, which is what
    /// the name is narrowed to, and this what the name is where the value
    /// says nothing.
    #[serde(default)]
    annotated: Option<Vec<String>>,
    /// A field of a type (`this.x` / `self.x`), not a local variable.
    field: bool,
    /// From a plain assignment where assigning declares nothing (`service =
    /// retrofit.create(…)` in Java): a hint of what the assigned variable
    /// holds, not a local of its own, so it hides no outer name.
    #[serde(default)]
    assigned: bool,
    /// The element type of the collection the local is declared as (`xs:
    /// List<Foo>`, `Foo[] xs`, `xs []Foo`): what a loop over it, a lambda
    /// given to its `forEach`, `xs.first()` and `xs[0]` have.
    #[serde(default)]
    elem: Option<Vec<String>>,
    /// Declared as a map (`elem` is its values' type; see `Def::keyed`).
    #[serde(default)]
    keyed: bool,
    /// The type of that map's keys.
    #[serde(default)]
    key: Option<Vec<String>>,
    /// The type arguments its declared type is written with (see
    /// `Def::targs`): what the class's type parameters stand for here.
    #[serde(default)]
    targs: Vec<Vec<String>>,
    /// For each of `targs`, the element type when it is a collection.
    #[serde(default)]
    targ_elems: Vec<Option<Vec<String>>>,
    /// The arguments of the call the value is, as far as the site shows
    /// (at most 4): what binds a type parameter the function returns.
    #[serde(default)]
    value_args: Vec<ArgFact>,
    /// The type the value's call is handed explicitly: its one type argument
    /// (`mock<Foo>()`, `GetService<IFoo>()`) or a class literal among its
    /// arguments (`create(Service::class.java)`, `typeof(Bar)`).
    #[serde(default)]
    given: Option<Vec<String>>,
    /// Declared as a wrapper that holds its value closed (`opt: Optional<Foo>`,
    /// `Arc<Mutex<Pool>>`): the path is what it holds (see `Def::sealed`).
    #[serde(default)]
    sealed: bool,
    /// The first name of the type its declaration writes, as written (see
    /// `Def::written_head`): only the diagnostics read it.
    #[serde(default)]
    written_head: Option<String>,
    /// C / C++: the declared type, `base|shape` (see `ParamFact::cpp_type`).
    #[serde(default)]
    cpp_type: Option<String>,
    from_def: Option<usize>,
    /// Where it is declared: a use written before it is no use of it, and of
    /// two of one name the one declared last before a use is meant.
    #[serde(default)]
    byte: usize,
    /// Where the block it is declared in ends (0: the whole definition, or a
    /// language without block scopes): of two of one name, a use has the one
    /// whose block it is written in.
    #[serde(default)]
    until: usize,
    /// Where the block `until` ends begins: two of one name in two blocks
    /// that end together (Go's `if v := a(); … {} else if v := b(); … {}`)
    /// are two. Read only while the facts are read (not in the cache).
    #[serde(skip)]
    scope: usize,
    /// Where its declaration ends, for one declared with a value (0: none):
    /// inside its own value the name is still the outer one.
    #[serde(default)]
    after: usize,
}

/// A reference's context. An alias, not `&'static str` written out, so that
/// serde does not take the field as borrowed from what it deserializes.
pub type Context = &'static str;

/// A use of a name. The fields few uses set are kept apart (`rare`), so that
/// a use costs about half of what it did; the facts are read and written as
/// they always were, every field in its place (`RefFactWire`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(from = "RefFactWire")]
pub struct RefFact {
    pub line: u32,
    pub kind: RefKind,
    /// The name as a path: `["g"]`, `["mod", "f"]`, `["self", "n"]`,
    /// `["a", "b", "k"]`. `self` stands for `this`/`self`/`$this`, `super`
    /// for `super`/`base`/`parent`; `()` marks a receiver that is the result
    /// of a call or another expression the walk cannot name.
    pub path: Vec<String>,
    /// `call`, `parameter_type`, `return_type`, `field`, `generic_arg`,
    /// `decorator`, `constructor`, `type`.
    pub context: Context,
    /// The innermost definition the use sits in.
    pub from_def: Option<usize>,
    /// The innermost lambda with a receiver the use sits in (an index into
    /// `FileFacts::receivers`): there a bare name is the receiver's member.
    pub recv: Option<u16>,
    /// How many arguments a call or construction passes, where the site
    /// shows them: what picks one of several constructors.
    pub args: Option<u8>,
    /// One of those arguments is `this` / `self`.
    pub self_arg: bool,
    /// What each argument is, as far as the site shows (at most 8).
    pub hints: Vec<ArgFact>,
    /// How many type arguments a call writes for what it calls
    /// (`client.Get<User>(id)`: 1); 0 when it writes none.
    pub targs: u8,
    /// C#, for a type written: how many type arguments it is written with
    /// (`RestResponse` is 0, `RestResponse<T>` 1). C# tells types of one
    /// name apart by it.
    pub arity: Option<u8>,
    pub byte: usize,
    /// What few uses have (`rare()`, `rare_mut()`); none when all of it is
    /// empty.
    pub rare: Option<Box<RefRare>>,
}

/// The fields of a use that few uses set.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RefRare {
    /// The type a use belongs to when no definition encloses it: a Rust
    /// `impl Trait for Type` (the use is `Type`'s).
    pub from_owner: Option<String>,
    /// Where a Swift implicit member (`.status(301)`) takes its type from.
    pub implicit: Option<Implicit>,
    /// Rust `Type::<A>::f()`: the last names of the type arguments written on
    /// the type before the called name (`["A"]`).
    pub path_targs: Vec<String>,
    /// JS `this.x` in a function expression no definition holds: what the
    /// function is attached to, `app` of `app[method] = function () {…}`, or
    /// the call it is passed to, `UserSchema.path.().validate` of
    /// `UserSchema.path('name').validate(function () {…})`.
    pub this_of: Option<Vec<String>>,
    /// C# method group: the parameter types of the delegate it converts to.
    pub delegate_params: Vec<Vec<String>>,
    /// C# method group: a project delegate type it is cast or assigned to.
    pub delegate_type: Option<Vec<String>>,
}

static NO_RARE: RefRare = RefRare {
    from_owner: None,
    implicit: None,
    path_targs: Vec::new(),
    this_of: None,
    delegate_params: Vec::new(),
    delegate_type: None,
};

impl RefRare {
    fn is_empty(&self) -> bool {
        *self == NO_RARE
    }
}

impl RefFact {
    /// The fields few uses set, empty where this one sets none.
    pub fn rare(&self) -> &RefRare {
        self.rare.as_deref().unwrap_or(&NO_RARE)
    }

    /// The fields few uses set, to set one of them.
    pub fn rare_mut(&mut self) -> &mut RefRare {
        self.rare.get_or_insert_with(Box::default)
    }

    /// No box for fields that are all empty (`rare_mut` makes one).
    fn shrink_rare(&mut self) {
        if self.rare.as_deref().is_some_and(RefRare::is_empty) {
            self.rare = None;
        }
        if let Some(r) = self.rare.as_deref_mut() {
            r.path_targs.shrink_to_fit();
            r.delegate_params.shrink_to_fit();
        }
    }
}

impl From<RefFactWire> for RefFact {
    fn from(w: RefFactWire) -> RefFact {
        let rare = RefRare {
            from_owner: w.from_owner,
            implicit: w.implicit,
            path_targs: w.path_targs,
            this_of: w.this_of,
            delegate_params: w.delegate_params,
            delegate_type: w.delegate_type,
        };
        RefFact {
            line: w.line,
            kind: w.kind,
            path: w.path,
            context: w.context,
            from_def: w.from_def,
            recv: w.recv,
            args: w.args,
            self_arg: w.self_arg,
            hints: w.hints,
            targs: w.targs,
            arity: w.arity,
            byte: w.byte,
            rare: (!rare.is_empty()).then(|| Box::new(rare)),
        }
    }
}

impl Serialize for RefFact {
    /// `RefFactWire`'s fields, in its order.
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let rare = self.rare();
        let mut m = s.serialize_struct("RefFact", 18)?;
        m.serialize_field("line", &self.line)?;
        m.serialize_field("kind", &self.kind)?;
        m.serialize_field("path", &self.path)?;
        m.serialize_field("context", &self.context)?;
        m.serialize_field("from_def", &self.from_def)?;
        m.serialize_field("from_owner", &rare.from_owner)?;
        m.serialize_field("recv", &self.recv)?;
        m.serialize_field("args", &self.args)?;
        m.serialize_field("self_arg", &self.self_arg)?;
        m.serialize_field("hints", &self.hints)?;
        m.serialize_field("implicit", &rare.implicit)?;
        m.serialize_field("targs", &self.targs)?;
        m.serialize_field("path_targs", &rare.path_targs)?;
        m.serialize_field("arity", &self.arity)?;
        m.serialize_field("this_of", &rare.this_of)?;
        m.serialize_field("byte", &self.byte)?;
        m.serialize_field("delegate_params", &rare.delegate_params)?;
        m.serialize_field("delegate_type", &rare.delegate_type)?;
        m.end()
    }
}

/// `RefFact` as the cache, `facts_hash` and the Python API read and write it:
/// every field in this order (`RefFact` writes the same itself).
#[derive(Deserialize)]
#[cfg_attr(test, derive(Serialize))]
struct RefFactWire {
    line: u32,
    kind: RefKind,
    /// The name as a path: `["g"]`, `["mod", "f"]`, `["self", "n"]`,
    /// `["a", "b", "k"]`. `self` stands for `this`/`self`/`$this`, `super`
    /// for `super`/`base`/`parent`; `()` marks a receiver that is the result
    /// of a call or another expression the walk cannot name.
    path: Vec<String>,
    /// `call`, `parameter_type`, `return_type`, `field`, `generic_arg`,
    /// `decorator`, `constructor`, `type`.
    #[serde(deserialize_with = "crate::cache::static_str")]
    context: Context,
    /// The innermost definition the use sits in.
    from_def: Option<usize>,
    /// The type a use belongs to when no definition encloses it: a Rust
    /// `impl Trait for Type` (the use is `Type`'s).
    from_owner: Option<String>,
    /// The innermost lambda with a receiver the use sits in (an index into
    /// `FileFacts::receivers`): there a bare name is the receiver's member.
    #[serde(default)]
    recv: Option<u16>,
    /// How many arguments a call or construction passes, where the site
    /// shows them: what picks one of several constructors.
    #[serde(default)]
    args: Option<u8>,
    /// One of those arguments is `this` / `self`.
    #[serde(default)]
    self_arg: bool,
    /// What each argument is, as far as the site shows (at most 8).
    #[serde(default)]
    hints: Vec<ArgFact>,
    /// Where a Swift implicit member (`.status(301)`) takes its type from.
    #[serde(default)]
    implicit: Option<Implicit>,
    /// How many type arguments a call writes for what it calls
    /// (`client.Get<User>(id)`: 1); 0 when it writes none.
    #[serde(default)]
    targs: u8,
    /// Rust `Type::<A>::f()`: the last names of the type arguments written on
    /// the type before the called name (`["A"]`).
    #[serde(default)]
    path_targs: Vec<String>,
    /// C#, for a type written: how many type arguments it is written with
    /// (`RestResponse` is 0, `RestResponse<T>` 1). C# tells types of one
    /// name apart by it.
    #[serde(default)]
    arity: Option<u8>,
    /// JS `this.x` in a function expression no definition holds: what the
    /// function is attached to, `app` of `app[method] = function () {…}`, or
    /// the call it is passed to, `UserSchema.path.().validate` of
    /// `UserSchema.path('name').validate(function () {…})`.
    #[serde(default)]
    this_of: Option<Vec<String>>,
    #[serde(default)]
    byte: usize,
    /// C# method group: the parameter types of the delegate it converts to.
    #[serde(default)]
    delegate_params: Vec<Vec<String>>,
    /// C# method group: a project delegate type it is cast or assigned to.
    #[serde(default)]
    delegate_type: Option<Vec<String>>,
}

/// What types a Swift implicit member expression (`.name(…)`, the path
/// `[refs::IMPLICIT, name]`): the type is not written, the place is.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Implicit {
    /// An argument of a call: the index of that call among the file's
    /// references, the argument's position and its label.
    Arg { call: u32, index: u8, label: Option<String> },
    /// The value of a declaration that writes its type (`let e: Endpoint =
    /// .status(1)`).
    Typed(Vec<String>),
    /// The value a function returns: its declared result.
    Return,
    /// Beside a value whose type it takes: the other side of `==`, the target
    /// of an assignment, the subject of a `switch` (`b == .body`, `case
    /// .body:`). The value's path.
    Value(Vec<String>),
}

/// A parameter of a callable.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ParamFact {
    /// The name a caller writes for it (Swift's external label; `_` for none).
    pub name: String,
    /// Its written type as a path; empty when it has none.
    pub ty: Vec<String>,
    /// The element type, when that type is a collection's.
    #[serde(default)]
    pub elem: Option<Vec<String>>,
    /// That type is a map's (see `Def::keyed`).
    #[serde(default)]
    pub keyed: bool,
    /// The type of that map's keys.
    #[serde(default)]
    pub key: Option<Vec<String>>,
    /// It has a default value.
    pub optional: bool,
    /// It takes any number of arguments (`vararg`, `...`, `params`).
    pub variadic: bool,
    /// C#: the argument-passing mode written on it (`ref` or `in`).
    #[serde(default)]
    pub passing: Option<String>,
    /// Its type exactly as written, type arguments and all, without spaces
    /// (`IRequest<TResponse>`); empty where the grammar has no `type` field.
    #[serde(default)]
    pub written: String,
    /// The types of the union it is written with, `None` left out (Python
    /// `A | B | None`, `Union[A, B]`): what a member asked of it may be of.
    #[serde(default)]
    pub alts: Vec<Vec<String>>,
    /// C / C++: the type as written, `base|shape` (`char|const*`, `Cfg|&`,
    /// `int|`): the overload ranks read the qualifiers, pointers and
    /// references `written` leaves out.
    #[serde(default)]
    pub cpp_type: Option<String>,
}

/// What an argument of a call is.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Arg {
    Unknown,
    Str,
    Num,
    /// A number written as an integer literal (`3`, `0x1F`; not `3L`, `1.5`,
    /// `2f`): Java ranks `int` over `long`, `float`, `double` for it.
    Int,
    Bool,
    Null,
    /// A lambda or function literal.
    Func,
    /// A class literal: `Foo::class`, `Foo.class`, `typeof(Foo)`.
    Class,
    /// A name, a member or a call: the resolver says what type that gives.
    Path(Vec<String>),
    /// A Swift implicit member (`.post`, `.status(301)`): a static member of
    /// the parameter's own type, so only a type that has one of that name
    /// takes it.
    Implicit(String),
    /// A C# lambda or anonymous method, with how many parameters it writes:
    /// only a delegate of as many fits it.
    Lambda(u8),
    /// A Java character literal (`'x'`): a `char`, boxed to `Character`, never
    /// a `String` (a string literal is `Str`).
    Char,
    /// Java: a value whose type the source fixes and the project defines no
    /// type of: a floating or long literal (`1.5` a `double`, `1.5f` a
    /// `float`, `3L` a `long`) or a cast to a primitive (`(char) 111`).
    Written(String),
    /// A Java lambda: how many parameters it writes, and what its body can
    /// give (`JAVA_LAMBDA_VOID`: a block with no `return x;`;
    /// `JAVA_LAMBDA_VALUE`: an expression no statement can be, or a block
    /// that returns a value; `JAVA_LAMBDA_EITHER`: a call, an assignment, a
    /// construction). JLS 15.27.2–3.
    JavaLambda(u8, u8),
}

pub const JAVA_LAMBDA_VOID: u8 = 0;
pub const JAVA_LAMBDA_VALUE: u8 = 1;
pub const JAVA_LAMBDA_EITHER: u8 = 2;

/// An argument: the name it is passed under, if any, and what it is.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ArgFact {
    pub label: Option<String>,
    pub kind: Arg,
    /// C#: `ref` or `in` written before the argument.
    #[serde(default)]
    pub passing: Option<String>,
}

/// Where the implicit receiver of a lambda comes from.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum ReceiverOf {
    /// `x.apply { … }`, `x.run { … }`, `with(x) { … }`: the value, as a path.
    Value(Vec<String>),
    /// `withIndent { … }`: the function called; its last parameter says the
    /// receiver when it is typed `T.() -> R` (`Def::lambda_receiver`).
    Callee(Vec<String>),
}

/// A lambda with a receiver, and the one around it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReceiverScope {
    pub of: ReceiverOf,
    pub outer: Option<u16>,
}

/// A source-level function header whose body the parser did not recover.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UnrecoveredDef {
    pub name: String,
    pub line: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ParseStatus {
    /// The tree has ERROR or MISSING nodes. This alone does not mean a
    /// definition was lost: the error can be confined to one expression.
    pub has_error: bool,
    /// The parse ran past its deadline and was abandoned.
    pub timed_out: bool,
    /// C functions found by the source-level header scan but not by the parser.
    #[serde(default)]
    pub not_recovered: Vec<UnrecoveredDef>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FileFacts {
    /// Root-relative, `/`-separated.
    pub path: String,
    pub lang: Option<Lang>,
    pub is_document: bool,
    pub lines: u32,
    /// The package or namespace the file declares for all of its contents:
    /// Go `package`, Java/Kotlin/Scala `package`, a C# file-scoped namespace,
    /// a PHP `namespace X;`. Block namespaces are definitions instead.
    pub package: Option<String>,
    pub defs: Vec<Def>,
    pub headings: Vec<Heading>,
    /// The names of code a document writes (`DocMention`).
    pub doc_mentions: Vec<DocMention>,
    pub test_regions: Vec<(u32, u32)>,
    pub imports: Vec<ImportFact>,
    /// Rust `mod name;` declarations: file-backed modules local to this file.
    #[serde(default)]
    pub local_modules: Vec<String>,
    /// Rust `#[path = "…"] mod name;`: the enclosing inline modules, declared
    /// name and explicit file path. An unknown `cfg_attr` condition adds none.
    #[serde(default)]
    pub module_paths: Vec<(Vec<String>, String, String)>,
    /// `(local name, exported name)` for names a module exports under another
    /// name or as its default (JS/TS `export { a as b }`, `export default X`,
    /// `module.exports = X`).
    pub exports: Vec<(String, String)>,
    /// C++ `namespace u = util;`: the alias and the namespace it names.
    #[serde(default)]
    pub ns_aliases: Vec<(String, Vec<String>)>,
    /// C++ `inline namespace v2 { … }`: the first byte of each, whose members
    /// are members of the namespace around ([namespace.def]).
    #[serde(default)]
    pub inline_namespaces: Vec<usize>,
    /// Scala `export p.print`, `export q.{a, b}`: the first byte of the
    /// clause and the path to each member it forwards (`["p", "print"]`).
    #[serde(default)]
    pub forwards: Vec<(usize, Vec<String>)>,
    /// Python comprehensions and lambdas written in a class body: the bytes
    /// of each and of the part of it read in the class scope (a
    /// comprehension's first iterable; none of a lambda's body).
    #[serde(default)]
    pub class_inner_scopes: Vec<(usize, usize, usize, usize)>,
    /// TypeScript decorators: the bytes of each, whose uses are read in the
    /// scope around the definition decorated (NameResolver's KindDecorator).
    #[serde(default)]
    pub decorator_spans: Vec<(usize, usize)>,
    /// Kotlin class headers: the bytes from the primary constructor (or the
    /// first supertype) to the body, whose values (a parameter's default, a
    /// superclass constructor's arguments, a delegation expression) are read
    /// outside the instance: the constructor's parameters, never a member.
    #[serde(default)]
    pub header_spans: Vec<(usize, usize)>,
    /// Python `global x` statements: the definition written with one and the
    /// name, which is the module's there and in the functions inside it.
    #[serde(default)]
    pub py_globals: Vec<(usize, String)>,
    pub refs: Vec<RefFact>,
    pub locals: Vec<Local>,
    /// Names a type answers to without a definition of that name: Ruby
    /// `attr_accessor :status`, `Struct.new(:headers)`, `def_delegators`.
    #[serde(default)]
    pub attrs: Vec<String>,
    /// RSpec `config.include Helpers`: the modules every spec has the
    /// methods of.
    #[serde(default)]
    pub spec_includes: Vec<Vec<String>>,
    /// RSpec `shared_examples 'an adapter' do … end`: its name and the lines
    /// of its block.
    #[serde(default)]
    pub shared_examples: Vec<(String, u32, u32)>,
    /// RSpec `it_behaves_like 'an adapter'`, `include_examples '…'`: the name
    /// and the line, where the examples run with the names in scope there.
    #[serde(default)]
    pub example_includes: Vec<(String, u32)>,
    /// C, C++: a function put in a slot of a struct (`.close = netClose` in
    /// an initializer, `c->funcs->read = netRead`).
    #[serde(default)]
    pub slots: Vec<SlotFact>,
    /// JS `mongoose.model('Article', ArticleSchema)`: the models this file
    /// registers, with the schema each is made of.
    #[serde(default)]
    pub models: Vec<(String, String)>,
    /// C++ sqlite_orm `make_table("users", make_column("id", &User::id), …)`:
    /// the type each table is made of (its last name, as written) and the table.
    #[serde(default)]
    pub orm_tables: Vec<(String, String)>,
    /// The byte ranges that run on another thread, under
    /// a lock or in unsafe code, and that name a function handed to a spawn
    /// (`concurrency::SPAWNED`, …), in the walk's order.
    #[serde(default)]
    pub sync_ranges: Vec<(usize, usize, u8)>,
    /// The closures handed to a call, as `(call start, call end, closure
    /// start, closure end)`: what runs under a lock its callee takes when the
    /// callee `locks_closure`.
    #[serde(default)]
    pub closure_args: Vec<(usize, usize, usize, usize)>,
    /// JS: a function passed to a call (`User.load(options, function (err,
    /// user) {…})`): the byte it starts at (what its parameters are renamed
    /// with, `user@483`), the call's path and its parameters in order.
    #[serde(default)]
    pub callbacks: Vec<(usize, Vec<String>, Vec<String>)>,
    /// JS: names of properties defined at run time
    /// (`Object.defineProperty(this, 'router', …)`, the keys of `Object.create(p,
    /// { app: … })`).
    #[serde(default)]
    pub runtime_props: Vec<String>,
    /// JS `req.article = …`: properties project code puts on a request.
    #[serde(default)]
    pub request_props: Vec<String>,
    /// JS `const article = req.article`: a name given a request's property
    /// (the name, the property).
    #[serde(default)]
    pub request_aliases: Vec<(String, String)>,
    /// Lambdas with a receiver (Kotlin `x.apply { … }`, `withIndent { … }`).
    #[serde(default)]
    pub receivers: Vec<ReceiverScope>,
    /// Environment variables, files, tables, events and keys the file uses.
    #[serde(default)]
    pub resources: Vec<crate::resources::ResourceUse>,
    /// Web routes, routers, mounts and global prefixes the file declares.
    #[serde(default)]
    pub http: crate::http::HttpFacts,
    /// Comments that state a reason (`# NOTE:`, `// TODO:`): `rationale.rs`.
    #[serde(default)]
    pub notes: Vec<crate::rationale::Note>,
    /// `ADR-12`, `RFC 7231` written in a comment or a docstring.
    #[serde(default)]
    pub citations: Vec<crate::rationale::Citation>,
    /// Each function whose body is long enough to compare: the line it
    /// starts on, the SHA-1 of its body's skeleton and the body's lines
    /// (`bodies::bodies`). None for Python, whose bodies are `ast`'s.
    #[serde(default)]
    pub bodies: Vec<(u32, [u8; 20], u32)>,
    pub parse: ParseStatus,
}

impl FileFacts {
    pub fn new(path: String, lang: Option<Lang>, is_document: bool, src: &[u8]) -> Self {
        FileFacts {
            path,
            lang,
            is_document,
            lines: count_lines(src),
            package: None,
            defs: Vec::new(),
            headings: Vec::new(),
            doc_mentions: Vec::new(),
            test_regions: Vec::new(),
            imports: Vec::new(),
            local_modules: Vec::new(),
            module_paths: Vec::new(),
            exports: Vec::new(),
            ns_aliases: Vec::new(),
            inline_namespaces: Vec::new(),
            forwards: Vec::new(),
            class_inner_scopes: Vec::new(),
            decorator_spans: Vec::new(),
            header_spans: Vec::new(),
            py_globals: Vec::new(),
            refs: Vec::new(),
            locals: Vec::new(),
            attrs: Vec::new(),
            spec_includes: Vec::new(),
            shared_examples: Vec::new(),
            example_includes: Vec::new(),
            slots: Vec::new(),
            models: Vec::new(),
            orm_tables: Vec::new(),
            sync_ranges: Vec::new(),
            closure_args: Vec::new(),
            callbacks: Vec::new(),
            runtime_props: Vec::new(),
            request_props: Vec::new(),
            request_aliases: Vec::new(),
            receivers: Vec::new(),
            resources: Vec::new(),
            http: Default::default(),
            notes: Vec::new(),
            citations: Vec::new(),
            bodies: Vec::new(),
            parse: ParseStatus::default(),
        }
    }

    /// Gives back the room the facts' vectors grew into and do not use (a
    /// vector doubles as it grows and is never cut back: a third of a large
    /// build's facts). What the facts say is unchanged; a build calls it on
    /// the thread that read the file, before the facts are kept.
    pub fn shrink(&mut self) {
        let FileFacts {
            path: _,
            lang: _,
            is_document: _,
            lines: _,
            package: _,
            defs,
            headings,
            doc_mentions,
            test_regions,
            imports,
            local_modules,
            module_paths,
            exports,
            ns_aliases,
            inline_namespaces,
            forwards,
            class_inner_scopes,
            decorator_spans,
            header_spans,
            py_globals,
            refs,
            locals,
            attrs,
            spec_includes,
            shared_examples,
            example_includes,
            slots,
            models,
            orm_tables,
            sync_ranges,
            closure_args,
            callbacks,
            runtime_props,
            request_props,
            request_aliases,
            receivers,
            resources,
            http,
            notes,
            citations,
            bodies,
            parse,
        } = self;
        for d in defs.iter_mut() {
            for p in d.plist.iter_mut() {
                p.ty.shrink_to_fit();
                p.alts.shrink_to_fit();
            }
            d.plist.shrink_to_fit();
            d.returns.shrink_to_fit();
            d.shrink_rare();
        }
        for r in refs.iter_mut() {
            r.path.shrink_to_fit();
            r.hints.shrink_to_fit();
            r.shrink_rare();
        }
        for l in locals.iter_mut() {
            l.path.shrink_to_fit();
            l.shrink_rare();
            l.value_args.shrink_to_fit();
        }
        for i in imports.iter_mut() {
            i.names.shrink_to_fit();
            i.within.shrink_to_fit();
        }
        defs.shrink_to_fit();
        bodies.shrink_to_fit();
        notes.shrink_to_fit();
        citations.shrink_to_fit();
        headings.shrink_to_fit();
        doc_mentions.shrink_to_fit();
        test_regions.shrink_to_fit();
        imports.shrink_to_fit();
        local_modules.shrink_to_fit();
        module_paths.shrink_to_fit();
        exports.shrink_to_fit();
        ns_aliases.shrink_to_fit();
        inline_namespaces.shrink_to_fit();
        forwards.shrink_to_fit();
        class_inner_scopes.shrink_to_fit();
        decorator_spans.shrink_to_fit();
        header_spans.shrink_to_fit();
        py_globals.shrink_to_fit();
        refs.shrink_to_fit();
        locals.shrink_to_fit();
        attrs.shrink_to_fit();
        spec_includes.shrink_to_fit();
        shared_examples.shrink_to_fit();
        example_includes.shrink_to_fit();
        slots.shrink_to_fit();
        models.shrink_to_fit();
        orm_tables.shrink_to_fit();
        sync_ranges.shrink_to_fit();
        closure_args.shrink_to_fit();
        callbacks.shrink_to_fit();
        runtime_props.shrink_to_fit();
        request_props.shrink_to_fit();
        request_aliases.shrink_to_fit();
        receivers.shrink_to_fit();
        resources.shrink_to_fit();
        http.routes.shrink_to_fit();
        http.routers.shrink_to_fit();
        http.mounts.shrink_to_fit();
        http.prefixes.shrink_to_fit();
        http.calls.shrink_to_fit();
        http.bases.shrink_to_fit();
        parse.not_recovered.shrink_to_fit();
    }
}

/// Lines as tree-sitter and Python's `splitlines` see a file ending in a newline:
/// a trailing newline does not open a new line.
pub fn count_lines(src: &[u8]) -> u32 {
    if src.is_empty() {
        return 0;
    }
    let n = src.iter().filter(|&&b| b == b'\n').count() as u32;
    if src.ends_with(b"\n") {
        n
    } else {
        n + 1
    }
}

/// A function put in a slot of a struct: what holds the struct (`byName` of
/// `static funcs byName = { .close = netClose }`, `c->f` of `c->f.read =
/// netRead`), the slot by name or by position in the initializer, and the
/// function's name.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SlotFact {
    pub holder: Vec<String>,
    pub field: Option<String>,
    pub position: Option<u32>,
    pub value: String,
    pub line: u32,
    pub from_def: Option<usize>,
    #[serde(skip)]
    pub byte: usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    use bincode::Options;

    /// A use read back writes what it was read from, its rare fields boxed
    /// or not: the JSON and the cache's bytes (`RefFactWire` derives what
    /// `RefFact` derived before its fields were split).
    #[test]
    fn a_use_writes_what_it_was_read_from() {
        let rare = r#"{"line":3,"kind":"call","path":["a","f"],"context":"call",
            "from_def":1,"from_owner":"[Item]","recv":2,"args":1,"self_arg":true,
            "hints":[],"implicit":{"Typed":["E"]},"targs":1,"path_targs":["A"],
            "arity":0,"this_of":["app"],"byte":40,"delegate_params":[["int"]],
            "delegate_type":["D"]}"#;
        let plain = r#"{"line":3,"kind":"read","path":["x"],"context":"",
            "from_def":null,"from_owner":null,"recv":null,"args":null,"self_arg":false,
            "hints":[],"implicit":null,"targs":0,"path_targs":[],"arity":null,
            "this_of":null,"byte":7,"delegate_params":[],"delegate_type":null}"#;
        let codec = || bincode::DefaultOptions::new().with_fixint_encoding();
        for (text, boxed) in [(rare, true), (plain, false)] {
            let r: RefFact = serde_json::from_str(text).unwrap();
            assert_eq!(r.rare.is_some(), boxed);
            let wire: RefFactWire = serde_json::from_str(text).unwrap();
            let want: serde_json::Value = serde_json::from_str(text).unwrap();
            assert_eq!(serde_json::to_string(&r).unwrap(), want.to_string());
            assert_eq!(codec().serialize(&r).unwrap(), codec().serialize(&wire).unwrap());
            let back: RefFact = codec().deserialize(&codec().serialize(&r).unwrap()).unwrap();
            assert_eq!(serde_json::to_string(&back).unwrap(), want.to_string());
        }
    }

    /// The same of a local, whose `scope` is not written.
    #[test]
    fn a_local_writes_what_it_was_read_from() {
        let rare = r#"{"name":"x","path":["Foo"],"call_result":["R"],"tuple":[["A"]],
            "declared":true,"annotated":["K"],"field":false,"assigned":true,"elem":["E"],
            "keyed":true,"key":["S"],"targs":[["T"]],"targ_elems":[null,["U"]],
            "value_args":[],"given":["G"],"sealed":true,"written_head":"std",
            "cpp_type":"int|","from_def":2,"byte":9,"until":30,"after":12}"#;
        let plain = r#"{"name":"y","path":[],"call_result":null,"tuple":[],
            "declared":false,"annotated":null,"field":true,"assigned":false,"elem":null,
            "keyed":false,"key":null,"targs":[],"targ_elems":[],"value_args":[],
            "given":null,"sealed":false,"written_head":null,"cpp_type":null,
            "from_def":null,"byte":0,"until":0,"after":0}"#;
        let codec = || bincode::DefaultOptions::new().with_fixint_encoding();
        for (text, boxed) in [(rare, true), (plain, false)] {
            let l: Local = serde_json::from_str(text).unwrap();
            assert_eq!(l.rare.is_some(), boxed);
            let wire: LocalWire = serde_json::from_str(text).unwrap();
            let want: serde_json::Value = serde_json::from_str(text).unwrap();
            assert_eq!(serde_json::to_string(&l).unwrap(), want.to_string());
            assert_eq!(codec().serialize(&l).unwrap(), codec().serialize(&wire).unwrap());
            let back: Local = codec().deserialize(&codec().serialize(&l).unwrap()).unwrap();
            assert_eq!(serde_json::to_string(&back).unwrap(), want.to_string());
        }
    }

    /// Every definition, use and local of real files writes the bytes its
    /// wire twin (what the struct derived before) writes, with their rare
    /// fields boxed.
    #[test]
    fn real_facts_write_what_their_wire_twins_write() {
        let samples: [(&str, &[u8], crate::lang::Lang); 4] = [
            (
                "a.rs",
                b"use std::fmt::Debug;\nstruct W<T: Debug> { x: T }\nimpl<T> W<T> where T: Clone + Debug {\n  fn get(&self) -> Option<T> { let y: Vec<T> = Vec::new(); y.first().cloned() }\n}\nimpl<T: Debug> Debug for W<T> { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { Ok(()) } }\n",
                crate::lang::Lang::Rust,
            ),
            (
                "b.py",
                b"from dataclasses import dataclass\nclass M(type): pass\n@dataclass\nclass P(metaclass=M):\n    __match_args__ = ('x',)\n    x: int = 0\n    def f(self) -> list[int]:\n        y: dict[str, int] = {}\n        return [1]\n",
                crate::lang::Lang::Python,
            ),
            (
                "C.java",
                b"import java.util.*;\n@Deprecated\nclass C<T extends Comparable<T>> {\n  Map<String, List<T>> m = new HashMap<>();\n  <U> U g(Class<U> c, T t) { List<T> xs = new ArrayList<>(); return null; }\n}\n",
                crate::lang::Lang::Java,
            ),
            (
                "d.ts",
                b"type F = (x: number) => string;\nclass D<K, V = string> { private m = new Map<K, V>(); get(k: K): V | undefined { const v = this.m.get(k); return v; } }\nexport const h = (d: D<string>) => d.get('a');\n",
                crate::lang::Lang::TypeScript,
            ),
        ];
        let codec = || bincode::DefaultOptions::new().with_fixint_encoding();
        let mut boxed = 0;
        for (path, src, lang) in samples {
            let facts = crate::parse::file_facts(path, src, Some(lang), None, None);
            for d in &facts.defs {
                let text = serde_json::to_string(d).unwrap();
                let wire: DefWire = serde_json::from_str(&text).unwrap();
                assert_eq!(serde_json::to_string(&wire).unwrap(), text, "{path}");
                assert_eq!(codec().serialize(d).unwrap(), codec().serialize(&wire).unwrap());
                boxed += usize::from(d.rare.is_some());
            }
            for r in &facts.refs {
                let text = serde_json::to_string(r).unwrap();
                let wire: RefFactWire = serde_json::from_str(&text).unwrap();
                assert_eq!(serde_json::to_string(&wire).unwrap(), text, "{path}");
                assert_eq!(codec().serialize(r).unwrap(), codec().serialize(&wire).unwrap());
            }
            for l in &facts.locals {
                let text = serde_json::to_string(l).unwrap();
                let wire: LocalWire = serde_json::from_str(&text).unwrap();
                assert_eq!(serde_json::to_string(&wire).unwrap(), text, "{path}");
                assert_eq!(codec().serialize(l).unwrap(), codec().serialize(&wire).unwrap());
            }
        }
        assert!(boxed > 0, "no definition of the samples has a rare field");
    }
}
