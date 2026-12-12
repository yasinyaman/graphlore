//! Span goldens: the cases graphlore's `tests/test_tools.py` holds for
//! `spans.py`, so both engines answer them the same. Each is a real repository's
//! failure cut down to a few lines (see docs/benchmark-polyglot.md).

use std::collections::BTreeSet;

use graphlore_engine::{definition_spans, file_facts, DefKind};

/// `file_spans`, checked against `definition_spans` (the same answer without
/// the rest of the facts) on every golden.
fn file_spans(src: &[u8], rel: &str) -> Vec<(u32, u32, u32, String)> {
    let spans = graphlore_engine::file_spans(src, rel);
    assert_eq!(definition_spans(src, rel), spans, "definition_spans differs on {rel}");
    spans
}

fn quals(rel: &str, src: &str) -> BTreeSet<String> {
    file_spans(src.as_bytes(), rel).into_iter().map(|s| s.3).collect()
}

fn span(rel: &str, src: &str, qual: &str) -> (u32, u32, u32) {
    file_spans(src.as_bytes(), rel)
        .into_iter()
        .find(|s| s.3 == qual)
        .map(|s| (s.0, s.1, s.2))
        .unwrap_or_else(|| panic!("no span {qual} in {rel}"))
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

#[track_caller]
fn has_all(got: &BTreeSet<String>, want: &[&str]) {
    let missing: Vec<_> = want.iter().filter(|w| !got.contains(**w)).collect();
    assert!(missing.is_empty(), "missing {missing:?} in {got:?}");
}

#[test]
fn python_is_decorator_aware_and_ends_on_code() {
    let src =
        "import functools\n@functools.cache\ndef decorated():\n    return 1\n    # trailing\n";
    assert_eq!(span("u.py", src, "decorated"), (2, 4, 3));
    // a comment above an undecorated def is not part of it (stdlib ast agrees)
    assert_eq!(span("v.py", "# doc\ndef f():\n    pass\n", "f"), (2, 3, 2));
    // a lambda bound to a name is no definition
    assert_eq!(
        quals("w.py", "f = lambda: 1\nclass A:\n    def m(self): pass\n"),
        set(&["A", "A.m"])
    );
}

#[test]
fn rust_excludes_type_params_and_prefixes_impl_methods() {
    let got = quals(
        "x.rs",
        "type Alias = u32;\n\
        fn parse<T: Clone>(x: T) -> impl Iterator<Item = T> { std::iter::once(x) }\n\
        struct S;\nimpl S { fn run(&self) {} }\n",
    );
    has_all(&got, &["Alias", "parse", "S", "S.run"]);
    assert!(!got.iter().any(|q| ["T", "Item"].contains(&q.rsplit('.').next().unwrap())));
    let got = quals(
        "lib.rs",
        "use std::io;\nstruct Pool { size: i32 }\n\
        fn make() -> io::Result<Pool> {\n    Ok(Pool { size: 1 })\n}\n",
    );
    assert_eq!(got, set(&["Pool", "make"]));
}

#[test]
fn rust_test_regions_and_modules() {
    let src = "pub fn acquire() -> i32 {\n    1\n}\nmod helpers;\n#[cfg(not(test))]\nmod real {\n    \
        pub fn used() { super::acquire(); }\n}\n#[cfg(test)]\nmod tests {\n    use super::*;\n    \
        fn setup() -> i32 { acquire() }\n    #[test]\n    fn it_acquires() {\n        \
        assert_eq!(setup(), 1);\n    }\n}\n#[tokio::test]\nasync fn top_level_test() { acquire(); }\n\
        #[cfg(test)]\npub fn only_for_tests() -> i32 { 2 }\n";
    let got = quals("src/pool.rs", src);
    has_all(
        &got,
        &[
            "acquire",
            "real",
            "real.used",
            "tests",
            "tests.setup",
            "tests.it_acquires",
            "top_level_test",
        ],
    );
    assert!(!got.contains("helpers"));
    let facts = file_facts(src.as_bytes(), "src/pool.rs");
    // (`#[cfg(test)] fn`: a helper only the tests are compiled with)
    assert_eq!(facts.test_regions, vec![(10, 17), (19, 19), (21, 21)]);
    let tests: BTreeSet<_> =
        facts.defs.iter().filter(|d| d.is_test).map(|d| d.qualname.as_str()).collect();
    assert_eq!(
        tests,
        ["only_for_tests", "tests", "tests.it_acquires", "tests.setup", "top_level_test"].into()
    );
    assert!(facts.defs.iter().all(|d| d.name != "tests" || d.kind == DefKind::Namespace));
}

#[test]
fn go_doc_comments_receivers_and_types() {
    assert_eq!(
        span(
            "x.go",
            "package m\n\n// Handler does the thing.\nfunc Handler() int {\n\treturn 1\n}\n",
            "Handler"
        ),
        (3, 6, 4)
    );
    let src =
        "package m\ntype Client struct{}\nfunc (c *Client) Get(u string) error { return nil }\n\
               func Helper() int { return 1 }\ntype Doer interface { Do() }\n";
    has_all(&quals("c.go", src), &["Client", "Client.Get", "Helper", "Doer", "Doer.Do"]);
    // a function type written in a map type names nothing
    let map = "package m\nvar hashes = map[string]func() int{\n\t\"a\": f,\n}\n";
    assert!(quals("m.go", map).is_empty());
    let facts = file_facts(src.as_bytes(), "c.go");
    let kind = |n: &str| facts.defs.iter().find(|d| d.name == n).unwrap().kind;
    assert_eq!(kind("Client"), DefKind::Struct);
    assert_eq!(kind("Doer"), DefKind::Interface);
    assert_eq!(kind("Get"), DefKind::Method);
    assert_eq!(
        facts.defs.iter().find(|d| d.name == "Get").unwrap().rare().owner.as_deref(),
        Some("Client")
    );
}

#[test]
fn js_bound_and_member_assigned_functions() {
    has_all(
        &quals(
            "a.js",
            "const fetchUser = (id) => {\n  return get(id);\n};\n\
                        const retry = async function () {\n  return 1;\n};\n",
        ),
        &["fetchUser", "retry"],
    );
    has_all(
        &quals(
            "z.js",
            "const obj = { arrowProp: (x) => x + 1, shorthand() { return 1; } };\n\
                        class Service { handler = (req) => { return req; }; }\n",
        ),
        &["arrowProp", "shorthand", "Service", "Service.handler"],
    );
    has_all(&quals("z.js", "const x = function bar() {\n  return 1;\n};\n"), &["bar"]);
    assert_eq!(
        quals(
            "response.js",
            "exports.normalize = function (type) {\n  return type;\n};\n\
               res.accepts = function () {\n  return true;\n};\nvar x = 1;\nx = 2;\n"
        ),
        set(&["normalize", "accepts"])
    );
    let src = "class Service {\n  fetch(u) {\n    return get(u);\n  }\n}\nfunction helper() {\n  return 1;\n}\n";
    assert_eq!(span("app.js", src, "Service.fetch").2, 2);
    assert_eq!(span("app.js", src, "helper").2, 6);
}

#[test]
fn typescript_interfaces_and_signature_types() {
    has_all(
        &quals(
            "client.ts",
            "interface Fetcher {\n  fetch(url: string): number;\n}\nclass Api {\n  \
               async send(url: string): Promise<number> {\n    return get(url);\n  }\n}\n",
        ),
        &["Fetcher", "Api", "Api.send"],
    );
    assert_eq!(
        quals(
            "form.tsx",
            "function FormMessage({ className }: React.ComponentProps<\"p\">) {\n  \
               return null\n}\n"
        ),
        set(&["FormMessage"])
    );
}

#[test]
fn java_kotlin_scala_csharp() {
    let src = "class Api {\n    int fetch(String u) {\n        return get(u);\n    }\n}\n";
    assert_eq!(span("Api.java", src, "Api.fetch").2, 2);
    let kt = quals(
        "Greeter.kt",
        "package demo\n\nclass Greeter(val name: String) {\n  @JvmStatic\n  \
        fun greet(): String {\n    return name\n  }\n}\n\nfun String.shout(): String {\n  \
        return uppercase()\n}\n\nobject Registry {\n}\n",
    );
    has_all(&kt, &["Greeter", "Greeter.greet", "shout", "Registry"]);
    assert!(!kt.contains("demo"));
    assert_eq!(
        quals(
            "Model.scala",
            "class ResponseBlob(val bytes: Array[Byte]) {\n  def size = bytes.length\n}\n"
        ),
        set(&["ResponseBlob", "ResponseBlob.size"])
    );
    has_all(
        &quals("Parameter.cs", "public record Parameter(string Name) {\n  public int Size() {\n    return 1;\n  }\n}\n"),
        &["Parameter", "Parameter.Size"],
    );
}

#[test]
fn swift_types_inits_protocols_and_extensions() {
    let src = "protocol DataDecoder {\n  func decode(_ data: Data) -> Value\n}\n\
        class OfflineRetrier {\n  let monitor: Monitor = Monitor()\n  init(monitor: Monitor) {\n    \
        self.monitor = monitor\n  }\n  func retry(request: Request) -> Outcome {\n    return Outcome()\n  }\n}\n\
        extension OfflineRetrier {\n  func reset() {}\n}\n";
    let got = quals("Retrier.swift", src);
    has_all(
        &got,
        &["DataDecoder", "OfflineRetrier", "OfflineRetrier.init", "OfflineRetrier.retry"],
    );
    assert!(got.iter().all(
        |q| !["Monitor", "Request", "Outcome", "Data"].contains(&q.rsplit('.').next().unwrap())
    ));
    let facts = file_facts(src.as_bytes(), "Retrier.swift");
    let ext = facts.defs.iter().find(|d| d.kind == DefKind::Extension).expect("extension");
    assert_eq!(ext.name, "OfflineRetrier");
    let reset = facts.defs.iter().find(|d| d.name == "reset").unwrap();
    assert_eq!(
        (reset.kind, reset.rare().owner.as_deref()),
        (DefKind::Method, Some("OfflineRetrier"))
    );
}

#[test]
fn php_signature_types_are_no_spans() {
    assert_eq!(
        quals("Stack.php", "<?php\nclass Stack {\n  public function push(callable $middleware, string $name) {\n    \
               return 1;\n  }\n}\n"),
        set(&["Stack", "Stack.push"])
    );
}

#[test]
fn c_family_declarators_headers_and_prototypes() {
    let got = quals(
        "t.cpp",
        "namespace cpr {\nResponse Session::Get() {\n  return holds_alternative<int>(r);\n}\n\
                              int helper(int x){ return x; }\n}\n",
    );
    has_all(&got, &["cpr.Session.Get", "cpr.helper"]);
    assert!(!got.iter().any(|q| q.contains("holds_alternative") || q.ends_with("Get.Session.Get")));
    let cpp = quals("session.h", "namespace cpr {\nclass Session {\n public:\n  void SetUrl(const Url& url);\n  \
        const std::string& GetUrl() const {\n    return url_;\n  }\n private:\n  std::string url_;\n};\n}\n");
    has_all(&cpp, &["cpr", "cpr.Session", "cpr.Session.SetUrl", "cpr.Session.GetUrl"]);
    let c = quals(
        "hiredis.h",
        "typedef struct {\n  int type;\n} redisOptions;\ntypedef int redisFD;\n\
                               redisContext *redisConnect(const char *ip, int port);\n",
    );
    has_all(&c, &["redisOptions", "redisFD", "redisConnect"]);
    has_all(
        &quals("cookies.cpp", "const std::string& Cookie::GetDomain() const {\n  return domain_;\n}\n\
                               Cookie& Cookie::operator=(const Cookie& other) {\n  return *this;\n}\n"),
        &["Cookie.GetDomain", "Cookie.operator="],
    );
    assert_eq!(
        quals(
            "test.c",
            "struct config { int port; };\nstatic int do_connect(struct config config) {\n  \
               return config.port;\n}\n"
        ),
        set(&["config", "do_connect"])
    );
}

#[test]
fn ruby_modules_classes_and_struct_blocks() {
    let src = "module Shop\n  Line = Struct.new(:sku, :qty) do\n    def total(price)\n      qty * price\n    end\n  end\n\n  \
               class Cart\n    def empty?\n      @lines.empty?\n    end\n  end\nend\n";
    has_all(
        &quals("cart.rb", src),
        &["Shop", "Shop.Line", "Shop.Line.total", "Shop.Cart", "Shop.Cart.empty?"],
    );
}

#[test]
fn lua_functions_by_their_written_names() {
    let src = "local M = {}\n\n--- Doubles.\n-- @param x number\nlocal function helper(x)\n  \
               return x * 2\nend\n\nfunction M.add(a, b)\n  return helper(a) + b\nend\n\n\
               function M:method(y)\n  return self.v + y\nend\n\nM.mul = function(a, b) return a * b end\n\
               local square = function(n) return n * n end\n\n\
               function global_fn()\n  local inner = function() return 1 end\n  return inner()\nend\n\n\
               return M\n";
    // `M.mul = function` is a field written, not a definition (as in spans.py)
    assert_eq!(
        quals("m.lua", src),
        set(&["helper", "M.add", "M:method", "square", "global_fn", "global_fn.inner"])
    );
    // a doc comment's lines belong to the function under them
    assert_eq!(span("m.lua", src, "helper"), (3, 7, 5));
    // `M.add` and `M:method` are methods of `M`, by their bare names
    let facts = file_facts(src.as_bytes(), "m.lua");
    let of = |q: &str| facts.defs.iter().find(|d| d.qualname == q).unwrap();
    for q in ["M.add", "M:method"] {
        let d = of(q);
        assert_eq!((d.rare().owner.as_deref(), d.kind), (Some("M"), DefKind::Method), "{q}");
    }
    assert_eq!(of("M:method").name, "method");
    assert_eq!(of("helper").kind, DefKind::Function);
}

#[test]
fn objective_c_definitions_are_classes_protocols_and_selectors() {
    let header = "NS_ASSUME_NONNULL_BEGIN\n@class Item;\n@protocol Pricing;\n\n\
                  // A cart.\n@interface Cart : NSObject {\n  int _count;\n}\n\
                  @property (nonatomic) NSArray *items;\n\
                  - (instancetype)init NS_DESIGNATED_INITIALIZER;\n\
                  - (void)addItem:(id)item;\n+ (instancetype)cart;\n@end\n\n\
                  @interface Cart (Totals)\n- (double)total;\n@end\n\n\
                  @protocol Pricing <NSObject>\n- (double)priceOf:(id)i withTax:(BOOL)t;\n@end\n\
                  NS_ASSUME_NONNULL_END\n";
    // a `.h` with `@interface` is Objective-C; a forward declaration, a
    // property and the instance variables define nothing; a method is its
    // selector, a macro after it (`NS_DESIGNATED_INITIALIZER`) no part of it
    assert_eq!(
        quals("Cart.h", header),
        set(&[
            "Cart",
            "Cart.init",
            "Cart.addItem:",
            "Cart.cart",
            "Cart.total",
            "Pricing",
            "Pricing.priceOf:withTax:",
        ])
    );
    assert_eq!(span("Cart.h", header, "Pricing.priceOf:withTax:"), (20, 20, 20));
    let facts = file_facts(header.as_bytes(), "Cart.h");
    let kinds: Vec<(&str, DefKind)> =
        facts.defs.iter().map(|d| (d.qualname.as_str(), d.kind)).collect();
    assert!(kinds.contains(&("Cart", DefKind::Class)), "{kinds:?}");
    // (a category adds to the class: no node of its own)
    assert!(kinds.contains(&("Cart", DefKind::Extension)), "{kinds:?}");
    assert!(kinds.contains(&("Pricing", DefKind::Interface)), "{kinds:?}");
    let of = |q: &str| facts.defs.iter().find(|d| d.qualname == q).unwrap();
    assert!(of("Cart.cart").is_static && !of("Cart.addItem:").is_static);
    // an `@implementation`'s method takes in the comment above it
    let body = "@implementation Cart\n/// Adds one.\n- (void)addItem:(id)item {\n  \
                [self.items addObject:item];\n}\n- (void)foo:(int)a :(int)b {}\n@end\n";
    assert_eq!(quals("Cart.m", body), set(&["Cart", "Cart.addItem:", "Cart.foo::"]));
    assert_eq!(span("Cart.m", body, "Cart.addItem:"), (2, 5, 3));
}

#[test]
fn elixir_definitions_are_the_calls_of_their_definers() {
    let src = "defmodule MyApp.Accounts do\n  @moduledoc \"Accounts.\"\n\n  @doc \"Gets one.\"\n  \
               @spec get(integer) :: map\n  def get(id), do: id\n\n  def count([]), do: 0\n  \
               def count([_ | t]) do\n    1 + count(t)\n  end\n\n  defp check(x) when is_map(x), do: x\n\n  \
               def unquote(:dyn)(), do: 1\n\n  defmodule Inner do\n    def run, do: :ok\n  end\nend\n\n\
               defprotocol Size do\n  def size(data)\nend\n\n\
               defimpl Size, for: Map do\n  def size(m), do: map_size(m)\nend\n";
    // a head that is no name (`def unquote(:dyn)()`) defines nothing
    assert_eq!(
        quals("a.ex", src),
        set(&[
            "MyApp.Accounts",
            "MyApp.Accounts.get",
            "MyApp.Accounts.count",
            "MyApp.Accounts.check",
            "MyApp.Accounts.Inner",
            "MyApp.Accounts.Inner.run",
            "Size",
            "Size.size",
            "Size.Map",
            "Size.Map.size",
        ])
    );
    // `@doc` and `@spec` above a function are its region, as a doc comment is
    assert_eq!(span("a.ex", src, "MyApp.Accounts.get"), (4, 6, 6));
    let facts = file_facts(src.as_bytes(), "a.ex");
    let of = |q: &str| facts.defs.iter().find(|d| d.qualname == q).unwrap();
    assert_eq!(of("MyApp.Accounts").kind, DefKind::Module);
    assert_eq!(of("Size").kind, DefKind::Interface);
    assert_eq!(of("Size.Map").kind, DefKind::Module);
    // a function of a module, `defp` private to it; each clause a definition
    assert_eq!(of("MyApp.Accounts.get").kind, DefKind::Method);
    assert!(of("MyApp.Accounts.check").private && !of("MyApp.Accounts.get").private);
    assert_eq!(facts.defs.iter().filter(|d| d.qualname == "MyApp.Accounts.count").count(), 2);
}

#[test]
fn properties_and_constants_are_extra_definitions() {
    let cs = "class A { public Svc Svc { get; set; } public int M() { return 1; } }\n";
    let facts = file_facts(cs.as_bytes(), "A.cs");
    let prop = facts.defs.iter().find(|d| d.name == "Svc").expect("property");
    assert!(prop.extra && prop.kind == DefKind::Property);
    // spans.py does not report them, so file_spans leaves them out
    assert_eq!(quals("A.cs", cs), set(&["A", "A.M"]));
    let ts = "export const ICON_MAP = { a: 1 };\nconst helper = () => 1;\nclass K { x = 1; f = () => 2; }\n";
    let facts = file_facts(ts.as_bytes(), "k.ts");
    let extra: BTreeSet<(&str, DefKind)> =
        facts.defs.iter().filter(|d| d.extra).map(|d| (d.name.as_str(), d.kind)).collect();
    assert_eq!(extra, [("ICON_MAP", DefKind::Constant), ("x", DefKind::Property)].into());
    let rs = "const MAX: usize = 3;\nfn f() { const LOCAL: u8 = 1; }\n";
    let facts = file_facts(rs.as_bytes(), "a.rs");
    let extra: Vec<&str> = facts.defs.iter().filter(|d| d.extra).map(|d| d.name.as_str()).collect();
    assert_eq!(extra, ["MAX", "LOCAL"]);
}

#[test]
fn cpp_an_if_written_once_per_configuration_is_read_once() {
    // each branch opens `if (code) {`, closed once after `#endif`: the
    // parser is given the first branch, so the methods after are the
    // class's, not the first method's; a balanced `#if` and a one-branch
    // `#ifdef` (an `extern "C" {` guard) are read as before
    let src = "namespace m {\nvoid Pool::Run() {\n    int code = 0;\n#if NEW_API\n    code = poll(1);\n    if (code) {\n        log(\"poll\");\n#else\n    code = wait(1);\n    if (code) {\n        log(\"wait\");\n#endif\n        return;\n    }\n}\n#if FAST\nvoid fast() {}\n#else\nvoid slow() {}\n#endif\nvoid Pool::Stop() {\n}\n}\n";
    let got = quals("pool.cpp", src);
    has_all(&got, &["m.Pool.Run", "m.Pool.Stop", "m.fast", "m.slow"]);
    assert!(!got.iter().any(|q| q.starts_with("m.Pool.Run.")), "{got:?}");
    assert_eq!(span("pool.cpp", src, "m.Pool.Run"), (2, 15, 2));
    assert_eq!(span("pool.cpp", src, "m.Pool.Stop"), (21, 22, 21));
}

#[test]
fn cpp_an_alias_declaration_is_a_definition() {
    // `using X = …;` has no hint word in its node type: it is named exactly
    let src = "namespace cpr {\nusing Header = std::map<std::string, std::string>;\nusing AsyncResponse = AsyncWrapper<Response>;\n}\n";
    has_all(&quals("api.h", src), &["cpr.Header", "cpr.AsyncResponse"]);
    assert_eq!(span("api.h", src, "cpr.AsyncResponse"), (3, 3, 3));
}

#[test]
fn definitions_with_no_hint_word_or_no_name() {
    // a C# delegate and a Rust macro carry no hint word in their node type;
    // C# operators and indexers and a Swift subscript carry no name of their
    // own; a Rust macro is `name!`, never the function `name`
    let cs = "public delegate void Cb(int x);\npublic class C\n{\n    public static implicit operator string(C c) => \"\";\n    public static C operator +(C a, C b) => a;\n    public int this[int i] => i;\n}\n";
    assert_eq!(
        quals("Ops.cs", cs),
        set(&["Cb", "C", "C.operator string", "C.operator+", "C.this[]"])
    );
    let facts = file_facts(cs.as_bytes(), "Ops.cs");
    let kind = |n: &str| facts.defs.iter().find(|d| d.name == n).map(|d| d.kind);
    assert_eq!(kind("Cb"), Some(DefKind::TypeAlias));
    assert_eq!(kind("operator+"), Some(DefKind::Method));
    let rs = "macro_rules! ext {\n    () => {};\n}\nfn ext() {}\n";
    assert_eq!(quals("m.rs", rs), set(&["ext!", "ext"]));
    let swift = "struct H {\n    subscript(_ name: String) -> String? { nil }\n}\n";
    assert_eq!(quals("H.swift", swift), set(&["H", "H.subscript"]));
}

#[test]
fn swift_one_case_line_declares_each_name() {
    let src = "enum K {\n    case a, b, c\n    case d\n}\n";
    assert_eq!(quals("K.swift", src), set(&["K", "K.a", "K.b", "K.c", "K.d"]));
    assert_eq!(span("K.swift", src, "K.b"), (2, 2, 2));
}

#[test]
fn cpp_a_lock_annotation_is_no_declarator() {
    // `int num GUARDED_BY(mu);` is a field, `void f() REQUIRES(mu);` the
    // function f, and so before a constructor's mem-initializers: the macro
    // is blanked; a function in capitals and a call statement stay
    let src = "class S {\n  int num GUARDED_BY(mu);\n  int stats_[4] GUARDED_BY(mu);\n  void f() EXCLUSIVE_LOCKS_REQUIRED(mu);\n  int Recover(int* edit,\n              bool* save)\n      EXCLUSIVE_LOCKS_REQUIRED(mu);\n  void g() const LOCKS_EXCLUDED(mu) {\n  }\n  explicit Lock(int* mu) LOCK_FUNCTION(mu) : mu_(mu) {\n  }\n};\nint ADD(int a, int b) {\n  if (a) LOG(b);\n  return ADD2(a);\n}\n";
    assert_eq!(quals("s.cc", src), set(&["S", "S.f", "S.Recover", "S.g", "S.Lock", "ADD"]));
    let facts = file_facts(src.as_bytes(), "s.cc");
    assert!(facts.defs.iter().any(|d| d.name == "num" && d.kind == DefKind::Property));
    assert!(facts.defs.iter().any(|d| d.name == "stats_" && d.kind == DefKind::Property));
    let calls: BTreeSet<String> =
        facts.refs.iter().filter_map(|r| r.path.last().cloned()).collect();
    assert!(calls.contains("LOG") && calls.contains("ADD2"), "{calls:?}");
}

#[test]
fn c_a_typedef_named_in_parentheses() {
    let src = "typedef void (Cb)(int);\ntypedef void (*Cb2)(int);\n";
    assert_eq!(quals("a.h", src), set(&["Cb", "Cb2"]));
}

#[test]
fn cpp_a_gtest_test_is_named_by_its_two_names() {
    // `TEST(Suite, Name) { … }`: a function with no return type, named in
    // capitals, given two bare names; a method of the fixture for `TEST_F`
    let src = "class Fix {\n};\nTEST(Suite, Works) {\n  int x = 1;\n}\nTEST_F(Fix, Reads) { Do(1); }\nALPN(bool on) {\n}\n";
    assert_eq!(quals("a_test.cc", src), set(&["Fix", "Suite.Works", "Fix.Reads", "ALPN"]));
    let facts = file_facts(src.as_bytes(), "a_test.cc");
    let reads = facts.defs.iter().find(|d| d.name == "Reads").expect("the test");
    assert_eq!(reads.rare().owner.as_deref(), Some("Fix"));
    assert_eq!(reads.kind, DefKind::Method);
}

#[test]
fn c_a_macro_alone_on_a_line_is_no_type() {
    // `EXPECT_ABORT_BEGIN` / `TEST_ASSERT(0);` is two statements: the macro is
    // blanked, the assert is a call and the functions after are found
    let src = "void testA(void)\n{\n    EXPECT_ABORT_BEGIN\n    TEST_ASSERT(0);\n    VERIFY_FAILS_END\n}\nvoid testB(void)\n{\n}\n";
    assert_eq!(quals("t.c", src), set(&["testA", "testB"]));
    let facts = file_facts(src.as_bytes(), "t.c");
    assert!(facts.refs.iter().any(|r| r.path.last().is_some_and(|n| n == "TEST_ASSERT")));
}

#[test]
fn c_a_declarator_macro_does_not_swallow_the_functions_after_it() {
    // nginx's ngx_string.c: an empty calling-convention macro between the
    // return type and the name, then a clean function after three such headers.
    let src = "u_char * ngx_cdecl\nngx_sprintf(u_char *buf, const char *fmt, ...)\n{\n    return ngx_vslprintf(buf, fmt);\n}\nu_char * ngx_cdecl\nngx_snprintf(u_char *buf, const char *fmt, ...)\n{\n    return ngx_vslprintf(buf, fmt);\n}\nu_char * ngx_cdecl\nngx_slprintf(u_char *buf, const char *fmt, ...)\n{\n    return ngx_vslprintf(buf, fmt);\n}\nu_char *\nngx_vslprintf(u_char *buf, const char *fmt)\n{\n    u_char *p;\n    int d;\n    p = buf;\n    d = 1;\n    return p + d;\n}\n";
    assert_eq!(
        quals("ngx_string.c", src),
        set(&["ngx_sprintf", "ngx_snprintf", "ngx_slprintf", "ngx_vslprintf"])
    );
    assert_eq!(span("ngx_string.c", src, "ngx_vslprintf"), (16, 24, 16));
    let facts = file_facts(src.as_bytes(), "ngx_string.c");
    assert!(!facts.parse.has_error);
    assert!(!facts
        .defs
        .iter()
        .any(|d| matches!(d.name.as_str(), "p" | "d") && d.kind == DefKind::Variable));
    assert!(facts.refs.iter().any(|r| {
        r.path.last().is_some_and(|n| n == "ngx_vslprintf")
            && r.from_def.is_some_and(|i| facts.defs[i].name == "ngx_sprintf")
    }));
}

#[test]
fn c_a_macro_word_on_a_prototype_s_line_is_no_call() {
    // nginx's ngx_regex.c and ngx_json_parse.c: the macro word stands between
    // the type and the name on one line; the prototypes are declarations,
    // never calls made at file level, and the type stays the type.
    let src = "static void ngx_libc_cdecl ngx_regex_free(void *p, void *data);\nstatic ngx_inline ngx_json_state_e ngx_json_after_value(ngx_json_ctx_t *ctx);\nu_char * ngx_cdecl ngx_sprintf(u_char *buf, const char *fmt, ...);\nstatic void ngx_libc_cdecl\nngx_regex_free(void *p, void *data)\n{\n    return;\n}\n";
    assert_eq!(
        quals("ngx_regex.c", src),
        set(&["ngx_regex_free", "ngx_json_after_value", "ngx_sprintf"])
    );
    assert_eq!(span("ngx_regex.c", src, "ngx_json_after_value"), (2, 2, 2));
    let facts = file_facts(src.as_bytes(), "ngx_regex.c");
    assert!(!facts.parse.has_error);
    assert!(!facts
        .refs
        .iter()
        .any(|r| r.from_def.is_none() && r.path.last().is_some_and(|n| n.starts_with("ngx_"))));
    let blanked = graphlore_engine::parse::blank_declarator_macros(src.as_bytes()).unwrap();
    let line2 = String::from_utf8(blanked).unwrap().lines().nth(1).unwrap().to_owned();
    assert_eq!(
        line2,
        "static            ngx_json_state_e ngx_json_after_value(ngx_json_ctx_t *ctx);"
    );
}

#[test]
fn c_words_before_a_call_or_a_constructor_stay() {
    // a call, a statement and a C++ member are no header with a macro word
    let src = "void f(void)\n{\n    return g(x);\n}\nclass A {\n    explicit A(int n);\n    Foo bar(int n);\n};\n";
    assert!(graphlore_engine::parse::blank_declarator_macros(src.as_bytes()).is_none());
}

#[test]
fn c_a_comment_inside_a_define_does_not_end_it() {
    // nginx's ngx_syslog.c: `+ 1 /* space */ \` inside a #define; the
    // prototype after the macro is a declaration, not swallowed by its body
    let src = "#define MAX_STR                 \\\n    MAX_ERROR + 1 /* space */   \\\n    + 32 /* tag */ + 2 /* colon */\n\n\nstatic char *parse_args(conf_t *cf, peer_t *peer);\nstatic int init_peer(peer_t *peer);\n";
    assert_eq!(quals("ngx_syslog.c", src), set(&["parse_args", "init_peer"]));
    assert_eq!(span("ngx_syslog.c", src, "parse_args"), (6, 6, 6));
}

#[test]
fn c_a_preprocessor_branch_inside_parameters_keeps_the_function() {
    // nginx's ngx_ssl_parse_time: the directive lines go, the first branch
    // (`const`) stays; declarations in the body are locals, never file state.
    let src = "static time_t\nngx_ssl_parse_time(\n#if OPENSSL_VERSION_NUMBER > 0x10100000L\n    const\n#endif\n    ASN1_TIME *asn1time, ngx_log_t *log)\n{\n    int len;\n    long time;\n    len = 0;\n    time = len;\n    return time;\n}\nstatic int after(void)\n{\n    return 1;\n}\n";
    assert_eq!(quals("ngx_event_openssl.c", src), set(&["ngx_ssl_parse_time", "after"]));
    assert_eq!(span("ngx_event_openssl.c", src, "ngx_ssl_parse_time"), (1, 13, 1));
    let facts = file_facts(src.as_bytes(), "ngx_event_openssl.c");
    assert!(!facts.parse.has_error);
    assert!(!facts
        .defs
        .iter()
        .any(|d| matches!(d.name.as_str(), "asn1time" | "len" | "time")
            && d.kind == DefKind::Variable));
    assert!(facts.locals.iter().any(|l| l.name == "asn1time"
        && l.from_def.is_some_and(|i| facts.defs[i].name == "ngx_ssl_parse_time")));
}

#[test]
fn c_preprocessor_braces_split_across_two_groups_keep_the_function() {
    // One #if opens the brace and a later, independent #if closes it.
    let src = "static peer_t *\nget_peer(int which)\n{\n    peer_t *peer;\n    peer = 0;\n#if (NGX_HTTP_UPSTREAM_SID)\n    if (which) {\n#endif\n        peer = (peer_t *) 1;\n#if (NGX_HTTP_UPSTREAM_SID)\n    }\n#endif\n    return peer;\n}\nstatic int after(void)\n{\n    return 1;\n}\n";
    assert_eq!(quals("round_robin.c", src), set(&["get_peer", "after"]));
    assert_eq!(span("round_robin.c", src, "get_peer"), (1, 14, 1));
    let facts = file_facts(src.as_bytes(), "round_robin.c");
    assert!(!facts.parse.has_error);
    assert!(!facts.defs.iter().any(|d| d.name == "peer" && d.kind == DefKind::Variable));
}

#[test]
fn c_a_preprocessor_branch_inside_an_assignment_keeps_the_function() {
    // nginx's ngx_epoll_init: keep the first value of the conditional
    // expression and the continuation after #endif.
    let src = "static ngx_int_t\nngx_epoll_init(void)\n{\n    int flags;\n    flags = 0;\n#if (NGX_HAVE_CLEAR_EVENT)\n    flags = NGX_USE_CLEAR_EVENT\n#else\n    flags = NGX_USE_LEVEL_EVENT\n#endif\n                  | NGX_USE_GREEDY_EVENT;\n    return flags;\n}\n";
    assert_eq!(quals("ngx_epoll_module.c", src), set(&["ngx_epoll_init"]));
    assert_eq!(span("ngx_epoll_module.c", src, "ngx_epoll_init"), (1, 13, 1));
    assert!(!file_facts(src.as_bytes(), "ngx_epoll_module.c").parse.has_error);
}

#[test]
fn c_preprocessor_continuations_and_labels_keep_the_functions() {
    // nginx's resolver and least-conn/least-time upstream modules. A condition
    // can continue with an operator after the conditional group, and a label
    // alone inside #if still belongs to the statement after #endif.
    let src = "static int\nresolver_like(int a, int b, int c)\n{\n    return a\n#if (NGX_HAVE_INET6)\n           && b\n#endif\n           && c;\n}\nstatic void\nlabelled(int again)\n{\n#if (NGX_HTTP_UPSTREAM_SID)\nretry:\n#endif\n    if (again) {\n        goto retry;\n    }\n}\nstatic int after(void)\n{\n    return 1;\n}\n";
    assert_eq!(quals("resolver.c", src), set(&["resolver_like", "labelled", "after"]));
    assert_eq!(span("resolver.c", src, "resolver_like"), (1, 9, 1));
    assert_eq!(span("resolver.c", src, "labelled"), (10, 19, 10));
    assert!(!file_facts(src.as_bytes(), "resolver.c").parse.has_error);
}

#[test]
fn c_error_regions_and_unrecovered_definitions_are_counted_separately() {
    // A comment inside an unknown lower-case declarator macro puts it outside
    // the masking rules. The source scan still sees the function, so the report
    // names it. A parse error inside another body does not itself count as loss.
    let src = "u_char * ngx_/**/cdecl\nlost(u_char *buf, const char *fmt, ...)\n{\n    return buf;\n}\n#if VARIADIC\nvoid\nsame(int x)\n#else\nvoid\nsame(long x)\n#endif\n{\n}\nint\nkept(void)\n{\n    int x = ;\n    return x;\n}\n";
    let facts = file_facts(src.as_bytes(), "broken.c");
    assert!(facts.parse.has_error);
    assert!(quals("broken.c", src).contains("kept"));
    let missing: Vec<(&str, u32)> =
        facts.parse.not_recovered.iter().map(|d| (d.name.as_str(), d.line)).collect();
    assert_eq!(missing, [("lost", 2)], "conditional headers share one body");
    // The report's source-level measurement covers .c files, not inline header
    // definitions (whose layout follows different rules).
    assert!(file_facts(src.as_bytes(), "broken.h").parse.not_recovered.is_empty());
}

#[test]
fn ts_a_namespace_constant_is_a_definition() {
    let src = "export namespace util {\n  export const keys: number = 1;\n  let count = 0;\n  export const f = () => 1;\n}\n";
    let facts = file_facts(src.as_bytes(), "util.ts");
    let extra: BTreeSet<(&str, DefKind)> =
        facts.defs.iter().filter(|d| d.extra).map(|d| (d.qualname.as_str(), d.kind)).collect();
    assert_eq!(extra, [("util.keys", DefKind::Constant), ("util.count", DefKind::Variable)].into());
}

#[test]
fn cpp_a_this_among_the_arguments_makes_a_variable() {
    // `std::thread worker(Env::Entry, this);`: the grammar reads a function
    // declaration, but `this` is no parameter type (leveldb's `env_posix.cc`)
    let src =
        "void Env::Schedule() {\n  std::thread worker(Env::Entry, this);\n  worker.detach();\n}\n";
    assert_eq!(quals("env.cc", src), set(&["Env.Schedule"]));
    let facts = file_facts(src.as_bytes(), "env.cc");
    let worker = facts.defs.iter().find(|d| d.name == "worker").expect("the misread");
    assert!(worker.misread && worker.unspanned);
    assert!(facts.refs.iter().any(|r| r.path == ["Env", "Entry"]));
}

#[test]
fn cpp_a_lambda_held_in_braces_is_no_function() {
    // `std::function<R(T)> f{[…](T x) { … }};` (cpr's `api.h`): a variable
    let src = "void setup() {\n    std::function<R(int)> execFn{[s](int p) {\n        return R{};\n    }};\n}\n";
    assert_eq!(quals("api.h", src), set(&["setup"]));
}

#[test]
fn c_a_macro_in_a_function_pointer_field_is_looked_past() {
    // cJSON's `void *(CJSON_CDECL *allocate)(size_t size);`
    let src = "typedef struct H\n{\n    void *(CDECL *allocate)(int n);\n    void (CDECL *release)(void *p);\n} H;\n";
    has_all(&quals("hooks.c", src), &["H.H.allocate", "H.H.release"]);
}

#[test]
fn kotlin_an_external_declaration_keeps_its_name() {
    // kotlinpoet's `Util.wasmJs.kt`: the grammar reads `internal external
    // interface A { … }` before another such declaration as infix expressions;
    // `external` is blanked
    let src = "internal external interface RegExpMatch {\n  val index: Int\n}\n\ninternal external class RegExp(pattern: String) : JsAny {\n  fun exec(str: String): RegExpMatch?\n}\n";
    assert_eq!(quals("Util.kt", src), set(&["RegExpMatch", "RegExp", "RegExp.exec"]));
    let blanked = graphlore_engine::parse::blank_kotlin_external(src.as_bytes()).expect("blanked");
    assert_eq!(blanked.len(), src.len());
    assert!(!String::from_utf8(blanked).unwrap().contains("external"));
}

#[test]
fn csharp_an_extension_block_is_a_scope_of_the_class() {
    // C# 14 `extension(RestRequest request) { … }` (restsharp): the members
    // are the class's, written for the block's parameter, which their bodies
    // use; the block is no definition (the grammar reads a constructor)
    let src = "static class BodyExtensions {\n    extension(RestRequest request) {\n        public bool HasFiles() => request.Files.Count > 0;\n        public static int Zero() => 0;\n    }\n}\n";
    assert_eq!(
        quals("BodyExtensions.cs", src),
        set(&["BodyExtensions", "BodyExtensions.HasFiles", "BodyExtensions.Zero"])
    );
    let facts = file_facts(src.as_bytes(), "BodyExtensions.cs");
    let has = facts.defs.iter().find(|d| d.name == "HasFiles").expect("the member");
    assert_eq!(has.rare().receiver.as_deref(), Some("RestRequest"));
    assert!(facts.defs[has.parent.expect("in the block")].block);
    assert!(facts.locals.iter().any(|l| l.name == "request" && l.path == ["RestRequest"]));
}

/// A definition's line is the one it is written on, past the annotations its
/// grammar puts inside its node, as Python's `def` line is past its
/// decorators; the region still starts at the first annotation. A `modifiers`
/// group with a word in it starts where the word is.
#[test]
fn annotated_definitions_start_on_their_own_line() {
    let cases = [
        ("A.java", "@Getter\n@Setter\n@JsonRootName(\"profile\")\n@RegisterForReflection\npublic class A {\n  @Override\n  public String toString() { return \"\"; }\n}\n", "A", (1, 8, 5), "A.toString", (6, 7, 7)),
        ("A.kt", "@Deprecated(\"x\")\n@JvmInline\nvalue class A(val v: Int) {\n  @JvmStatic\n  fun f() {}\n}\n", "A", (1, 6, 3), "A.f", (4, 5, 5)),
        ("A.cs", "[Serializable]\n[Obsolete]\npublic class A {\n  [Obsolete]\n  public void F() {}\n}\n", "A", (1, 6, 3), "A.F", (4, 5, 5)),
        ("A.php", "<?php\n#[Attr]\n#[Other]\nclass A {\n  #[Attr]\n  public function f() {}\n}\n", "A", (2, 7, 4), "A.f", (5, 6, 6)),
        ("A.swift", "@available(iOS 13, *)\n@MainActor\nclass A {\n  @objc\n  func f() {}\n}\n", "A", (1, 6, 3), "A.f", (4, 5, 5)),
        ("A.scala", "@deprecated(\"x\")\n@inline\nclass A {\n  @inline\n  def f() = 1\n}\n", "A", (1, 6, 3), "A.f", (4, 5, 5)),
        // (no annotation: the node's own first line, as before)
        ("B.java", "public class B {\n  void g() {}\n}\n", "B", (1, 3, 1), "B.g", (2, 2, 2)),
    ];
    for (rel, src, outer, want_outer, inner, want_inner) in cases {
        assert_eq!(span(rel, src, outer), want_outer, "{rel} {outer}");
        assert_eq!(span(rel, src, inner), want_inner, "{rel} {inner}");
    }
}

#[test]
fn ecma_function_values_under_casts_and_vue_scripts() {
    // `((n) => …) as T`, `… satisfies T`, `(() => 1)`: the function they hold
    let src = "type Make = (n: number) => number\nexport const make = ((n: number) =>\n  n + 1) as Make\n\
        const other = ((n: number) => n) satisfies Make\nconst plain = (() => 1)\n\
        export const VALUE = (1) as number\n";
    let got = quals("m.ts", src);
    has_all(&got, &["make", "other", "plain"]);
    assert!(!got.contains("VALUE"), "{got:?}");
    assert_eq!(span("m.ts", src, "make"), (2, 3, 2));
    // a Vue component is its `<script>`, read at the file's own lines
    let vue = "<template>\n  <p>{{ n }}</p>\n</template>\n\n<script setup lang=\"ts\">\n\
        const load = (n: number): number => n\nfunction run() {\n  return load(1)\n}\n</script>\n\n\
        <style>\np { color: red; }\n</style>\n";
    // (and the component itself, spanning the file: `component.rs`)
    assert_eq!(quals("C.vue", vue), set(&["C", "load", "run"]));
    assert_eq!(span("C.vue", vue, "run"), (7, 9, 7));
    // a `<script>` inside the template is markup, no block: only the component
    assert_eq!(
        quals("D.vue", "<template><p>x <script>function f() {}</script></p></template>\n"),
        set(&["D"])
    );
    // (nested `<template>` tags counted: the block ends at its own close)
    let nested =
        "<template>\n  <template v-if=\"a\"><script>function no() {}</script></template>\n\
        <script>function no2() {}</script>\n</template>\n<script>\nfunction yes() {}\n</script>\n";
    assert_eq!(quals("E.vue", nested), set(&["E", "yes"]));
}
