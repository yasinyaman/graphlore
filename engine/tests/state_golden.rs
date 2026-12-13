//! Shared-state goldens: per language, a small project whose functions read
//! and write module variables, class-level fields and constants without
//! calling each other, built for real, and the `reads` / `writes` edges the
//! source proves (and the ones it does not: a local of the same name).

use std::collections::BTreeSet;
use std::path::PathBuf;

use graphlore_engine::{build_graph, BuildOptions};
use serde_json::Value;

fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("graphlore-state-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (rel, src) in files {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, src).unwrap();
    }
    dir
}

type Edges = BTreeSet<(String, String, String, String)>;

/// `(source label, relation, target label, confidence)` of every reads /
/// writes edge, and the graph.
fn state(name: &str, files: &[(&str, &str)]) -> (Edges, Value) {
    let dir = project(name, files);
    let (g, _) = build_graph(&BuildOptions::new(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let label = |id: &str| {
        g["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["id"] == id)
            .map(|n| n["label"].as_str().unwrap().to_string())
            .unwrap_or_default()
    };
    let edges = g["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| matches!(e["relation"].as_str(), Some("reads" | "writes")))
        .map(|e: &Value| {
            (
                label(e["source"].as_str().unwrap()),
                e["relation"].as_str().unwrap().to_string(),
                label(e["target"].as_str().unwrap()),
                e["confidence"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    (edges, g)
}

#[track_caller]
fn has(got: &Edges, want: &[(&str, &str, &str)]) {
    for (s, r, t) in want {
        assert!(
            got.iter().any(|(a, b, c, _)| a == s && b == r && c == t),
            "missing {s} -{r}-> {t} in {got:#?}"
        );
    }
}

#[track_caller]
fn lacks(got: &Edges, unwanted: &[(&str, &str, &str)]) {
    for (s, r, t) in unwanted {
        assert!(
            !got.iter().any(|(a, b, c, _)| a == s && b == r && c == t),
            "unexpected {s} -{r}-> {t} in {got:#?}"
        );
    }
}

#[track_caller]
fn kind(g: &Value, label: &str) -> String {
    g["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["label"] == label)
        .unwrap_or_else(|| panic!("no node {label}"))["kind"]
        .as_str()
        .unwrap_or("")
        .to_string()
}

#[track_caller]
fn confidence(got: &Edges, s: &str, r: &str, t: &str) -> String {
    got.iter()
        .find(|(a, b, c, _)| a == s && b == r && c == t)
        .unwrap_or_else(|| panic!("no {s} -{r}-> {t}"))
        .3
        .clone()
}

#[test]
fn python() {
    let (got, g) = state(
        "py",
        &[
            ("pkg/__init__.py", ""),
            (
                "pkg/store.py",
                "CACHE = {}\nMAX = 3\nhits = 0\n\nclass Counter:\n    total = 0\n\n    def bump(self):\n        Counter.total += 1\n\n\ndef put(k, v):\n    global hits\n    hits += 1\n    CACHE[k] = v\n\n\ndef reset():\n    CACHE.clear()\n\n\ndef shadow():\n    hits = 5\n    return hits\n",
            ),
            (
                "pkg/view.py",
                "from pkg.store import CACHE, MAX\nfrom pkg import store\n\n\ndef get(k):\n    return CACHE.get(k)\n\n\ndef limit():\n    return MAX + store.hits\n",
            ),
        ],
    );
    assert_eq!(kind(&g, "CACHE"), "variable");
    assert_eq!(kind(&g, "MAX"), "constant");
    assert_eq!(kind(&g, "total"), "property");
    has(
        &got,
        &[
            ("put()", "writes", "CACHE"),
            ("put()", "writes", "hits"),
            ("put()", "reads", "hits"),
            ("reset()", "writes", "CACHE"),
            ("get()", "reads", "CACHE"),
            ("limit()", "reads", "MAX"),
            ("limit()", "reads", "hits"),
            (".bump()", "writes", "total"),
        ],
    );
    // a name the function assigns without `global` is its own
    lacks(&got, &[("shadow()", "writes", "hits"), ("shadow()", "reads", "hits")]);
    // `CACHE[k] = v` is syntax; `CACHE.clear()` is a guess from the name
    assert_eq!(confidence(&got, "put()", "writes", "CACHE"), "EXTRACTED");
    assert_eq!(confidence(&got, "reset()", "writes", "CACHE"), "INFERRED");
    lacks(&got, &[("get()", "writes", "CACHE")]);
}

#[test]
fn go() {
    let (got, g) = state(
        "go",
        &[
            ("go.mod", "module example.com/m\n"),
            (
                "store/store.go",
                "package store\n\nvar hits = 0\nvar a, b = 1, 2\nconst Max = 3\n\nvar (\n\tcache = map[string]int{}\n)\n\nfunc Put(k string) {\n\thits++\n\tcache[k] = Max\n}\n",
            ),
            (
                "store/read.go",
                "package store\n\nfunc Hits() int {\n\treturn hits + a\n}\n\nfunc Local() int {\n\thits := 3\n\treturn hits\n}\n",
            ),
        ],
    );
    assert_eq!(kind(&g, "hits"), "variable");
    assert_eq!(kind(&g, "Max"), "constant");
    assert_eq!(kind(&g, "b"), "variable");
    has(
        &got,
        &[
            ("Put()", "writes", "hits"),
            ("Put()", "writes", "cache"),
            ("Put()", "reads", "Max"),
            ("Hits()", "reads", "hits"),
            ("Hits()", "reads", "a"),
        ],
    );
    lacks(&got, &[("Local()", "reads", "hits")]);
}

#[test]
fn typescript() {
    let (got, g) = state(
        "ts",
        &[
            (
                "src/store.ts",
                "export let hits = 0;\nexport const cache = new Map<string, number>();\nexport const MAX = 3;\n\nexport function put(k: string) {\n  hits++;\n  cache.set(k, MAX);\n}\n",
            ),
            (
                "src/view.ts",
                "import { hits, cache } from './store';\n\nexport function get(k: string) {\n  return cache.get(k);\n}\n\nexport function local() {\n  const hits = 2;\n  return hits;\n}\n",
            ),
        ],
    );
    assert_eq!(kind(&g, "hits"), "variable");
    has(
        &got,
        &[
            ("put()", "writes", "hits"),
            ("put()", "writes", "cache"),
            ("put()", "reads", "MAX"),
            ("get()", "reads", "cache"),
        ],
    );
    lacks(&got, &[("local()", "reads", "hits"), ("get()", "writes", "cache")]);
}

#[test]
fn rust() {
    let (got, g) = state(
        "rs",
        &[
            ("Cargo.toml", "[package]\nname = \"m\"\nversion = \"0.1.0\"\n"),
            (
                "src/lib.rs",
                "use std::sync::Mutex;\n\nstatic mut HITS: u32 = 0;\nstatic CACHE: Mutex<Vec<u32>> = Mutex::new(Vec::new());\nconst MAX: u32 = 3;\n\npub fn put() {\n    unsafe { HITS += 1; }\n    CACHE.lock().unwrap().push(MAX);\n}\n\npub fn count() -> usize {\n    CACHE.lock().unwrap().len()\n}\n",
            ),
        ],
    );
    assert_eq!(kind(&g, "HITS"), "variable");
    assert_eq!(kind(&g, "MAX"), "constant");
    has(
        &got,
        &[
            ("put()", "writes", "HITS"),
            ("put()", "writes", "CACHE"),
            ("put()", "reads", "MAX"),
            ("count()", "reads", "CACHE"),
        ],
    );
    lacks(&got, &[("count()", "writes", "CACHE")]);
}

#[test]
fn rust_struct_destructuring_assignment_writes_its_values() {
    let (got, _) = state(
        "rs-struct-destructuring",
        &[
            ("Cargo.toml", "[package]\nname = \"m\"\nversion = \"0.1.0\"\n"),
            (
                "src/lib.rs",
                "pub struct Position { pub x: u32, pub y: u32 }\n#[allow(non_upper_case_globals)]\npub static mut x: u32 = 0;\npub static mut LAST: u32 = 0;\npub fn run(p: Position) {\n    unsafe { Position { x: LAST, y: _ } = p; }\n}\n",
            ),
        ],
    );
    has(&got, &[("run()", "writes", "LAST")]);
    lacks(&got, &[("run()", "reads", "LAST"), ("run()", "writes", "x"), ("run()", "reads", "x")]);
}

#[test]
fn java() {
    let (got, g) = state(
        "java",
        &[(
            "src/K.java",
            "class K {\n  static int hits = 0;\n  static final int MAX = 3;\n  void put() { hits++; K.hits += MAX; }\n  int get() { int hits = 1; return hits; }\n}\nclass Other {\n  int read() { return K.hits; }\n}\n",
        )],
    );
    assert_eq!(kind(&g, "hits"), "property");
    assert_eq!(kind(&g, "MAX"), "constant");
    has(
        &got,
        &[(".put()", "writes", "hits"), (".put()", "reads", "MAX"), (".read()", "reads", "hits")],
    );
    lacks(&got, &[(".get()", "reads", "hits")]);
}

#[test]
fn csharp() {
    let (got, _) = state(
        "cs",
        &[(
            "K.cs",
            "class K {\n  static int hits = 0;\n  const int MAX = 3;\n  void Put() { hits++; K.hits += MAX; }\n}\nclass Other {\n  int Read() { return K.hits; }\n}\n",
        )],
    );
    has(
        &got,
        &[(".Put()", "writes", "hits"), (".Put()", "reads", "MAX"), (".Read()", "reads", "hits")],
    );
}

#[test]
fn kotlin_scala_swift() {
    let (got, _) = state(
        "kt",
        &[(
            "a.kt",
            "var hits = 0\nval MAX = 3\n\nfun put() {\n  hits++\n  hits += MAX\n}\n\nfun get(): Int = hits\n",
        )],
    );
    has(
        &got,
        &[("put()", "writes", "hits"), ("put()", "reads", "MAX"), ("get()", "reads", "hits")],
    );
    let (got, _) = state(
        "scala",
        &[(
            "a.scala",
            "object Store {\n  var hits = 0\n  val Max = 3\n  def put(): Unit = { hits += Max }\n  def get(): Int = hits\n}\n",
        )],
    );
    has(
        &got,
        &[(".put()", "writes", "hits"), (".put()", "reads", "Max"), (".get()", "reads", "hits")],
    );
    let (got, _) = state(
        "swift",
        &[(
            "a.swift",
            "var hits = 0\nlet maxHits = 3\n\nclass K {\n  static var total = 0\n  func put() {\n    hits += 1\n    K.total += maxHits\n  }\n}\n\nfunc get() -> Int { return hits }\n",
        )],
    );
    has(
        &got,
        &[
            (".put()", "writes", "hits"),
            (".put()", "writes", "total"),
            (".put()", "reads", "maxHits"),
            ("get()", "reads", "hits"),
        ],
    );
}

#[test]
fn c_and_cpp() {
    let (got, g) = state(
        "c",
        &[(
            "a.c",
            "static int hits = 0;\nconst int MAX = 3;\nextern int other;\nint level, b = 2;\n\nvoid put(void) { hits++; level = MAX; }\nint get(void) { int hits = 1; return hits + b; }\n",
        )],
    );
    assert_eq!(kind(&g, "hits"), "variable");
    assert!(!g["nodes"].as_array().unwrap().iter().any(|n| n["label"] == "other"));
    has(
        &got,
        &[
            ("put()", "writes", "hits"),
            ("put()", "writes", "level"),
            ("put()", "reads", "MAX"),
            ("get()", "reads", "b"),
        ],
    );
    lacks(&got, &[("get()", "reads", "hits")]);
    let (got, _) = state(
        "cpp",
        &[(
            "a.cpp",
            "int g = 0;\nclass K {\n  static int total;\n  void put() { total++; g = 2; }\n};\nint read() { return g; }\n",
        )],
    );
    has(
        &got,
        &[(".put()", "writes", "total"), (".put()", "writes", "g"), ("read()", "reads", "g")],
    );
}

/// A field declared with the typedef of an untagged struct or union (nginx's
/// `ngx_http_headers_in_t headers_in;`): its members are the alias's, read and
/// written through the field with `.`, from a pointer or a value.
#[test]
fn c_members_of_an_untagged_typedef_struct() {
    let (got, _) = state(
        "c_untagged",
        &[(
            "a.c",
            "typedef struct {\n    int used;\n} inner_t;\n\ntypedef union {\n    int i;\n} num_t;\n\nstruct outer {\n    inner_t st;\n    num_t v;\n};\n\nvoid put(struct outer *o) { o->st.used = 1; }\nint get(struct outer *o) { return o->st.used; }\nvoid set(void) { struct outer b; b.v.i = 2; }\n",
        )],
    );
    has(
        &got,
        &[
            ("put()", "writes", "used"),
            ("put()", "reads", "st"),
            ("get()", "reads", "used"),
            ("set()", "writes", "i"),
        ],
    );
}

#[test]
fn c_a_member_written_through_a_dot_writes_the_member_around_it() {
    let src = "struct str { int len; char *data; };\nstruct req { struct str path; struct str *uri; };\nstruct cfg { struct str name; };\nstruct cfg g;\n\nvoid set(struct req *r, char *p) { r->path.data = p; }\nvoid grow(struct req *r) { r->path.len += 1; }\nvoid through(struct req *r) { r->uri->len = 0; }\nvoid global(void) { g.name.len = 1; }\nvoid local(void) { struct req q; q.path.len = 2; }\n";
    for (name, file) in [("c_dot", "a.c"), ("cpp_dot", "a.cpp")] {
        let (got, g) = state(name, &[(file, src)]);
        has(
            &got,
            &[
                ("set()", "writes", "data"),
                ("set()", "writes", "path"),
                ("grow()", "writes", "path"),
                ("global()", "writes", "name"),
                ("global()", "writes", "g"),
                ("local()", "writes", "path"),
            ],
        );
        // through `->` the object is reached by a pointer: `uri` is not written
        lacks(&got, &[("through()", "writes", "uri"), ("set()", "writes", "r")]);
        let ctx = g["links"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["relation"] == "writes")
            .filter(|e| e["source_location"].as_str().is_some_and(|l| l.starts_with("L6")))
            .map(|e| e["context"].as_str().unwrap_or("").to_string())
            .collect::<BTreeSet<_>>();
        assert!(ctx.contains("member") && ctx.contains("assign"), "{ctx:?}");
    }
}

#[test]
fn python_members_through_a_field_declared_with_an_alias() {
    let (got, _) = state(
        "py_alias",
        &[(
            "a.py",
            "from typing import TypeAlias\n\n\nclass Inner:\n    n = 0\n    m = 0\n    k = 0\n\n\n\
             Alias = Inner\nAlias2: TypeAlias = Inner\ntype Alias3 = Inner\n\n\n\
             class Outer:\n    st: Alias\n    s2: Alias2\n    s3: Alias3\n\n\n\
             def put(o: Outer):\n    o.st.n = 1\n    o.s2.m = 2\n    o.s3.k = 3\n",
        )],
    );
    has(&got, &[("put()", "writes", "n"), ("put()", "writes", "m"), ("put()", "writes", "k")]);
}

#[test]
fn kotlin_a_member_written_through_a_chain_of_properties() {
    let (got, _) = state(
        "kt_chain",
        &[(
            "a.kt",
            "class Inner {\n    var n = 0\n}\n\nclass Outer {\n    val st: Inner = Inner()\n    val xs = listOf(Inner())\n}\n\n\
             fun put(o: Outer) { o.st.n = 1 }\nfun item(o: Outer) { o.xs[0].n = 2 }\n",
        )],
    );
    has(&got, &[("put()", "writes", "n")]);
    // (`o.xs[0].n`: the member's owner is the list's element, no path)
    lacks(&got, &[("item()", "writes", "n"), ("put()", "writes", "st")]);
}

#[test]
fn a_member_written_through_a_value_writes_the_member_around_it() {
    let (got, _) = state(
        "go_value",
        &[
            ("go.mod", "module m\n"),
            (
                "a.go",
                "package m\n\ntype Inner struct{ N int }\ntype Outer struct {\n\tSt  Inner\n\tPtr *Inner\n\tM   map[string]Inner\n}\n\n\
                 var G Outer\n\nfunc Put(o *Outer) { o.St.N = 1 }\nfunc Through(o *Outer) { o.Ptr.N = 2 }\nfunc Global() { G.St.N = 3 }\n",
            ),
        ],
    );
    has(
        &got,
        &[
            ("Put()", "writes", "N"),
            ("Put()", "writes", "St"),
            ("Global()", "writes", "St"),
            ("Global()", "writes", "G"),
        ],
    );
    lacks(&got, &[("Through()", "writes", "Ptr")]);
    let (got, _) = state(
        "cs_value",
        &[(
            "a.cs",
            "struct Inner { public int N; }\nclass Box { public int N; }\nclass Outer {\n    public Inner St;\n    public Box B = new Box();\n}\n\
             static class F {\n    static void Put(Outer o) { o.St.N = 1; }\n    static void Ref(Outer o) { o.B.N = 2; }\n}\n",
        )],
    );
    has(&got, &[(".Put()", "writes", "N"), (".Put()", "writes", "St")]);
    lacks(&got, &[(".Ref()", "writes", "B")]);
    let (got, _) = state(
        "swift_value",
        &[(
            "a.swift",
            "struct Inner {\n    var n = 0\n}\nclass Box {\n    var n = 0\n}\nclass Outer {\n    var st = Inner()\n    var b = Box()\n}\n\n\
             func put(o: Outer) { o.st.n = 1 }\nfunc ref(o: Outer) { o.b.n = 2 }\n",
        )],
    );
    has(&got, &[("put()", "writes", "n"), ("put()", "writes", "st")]);
    lacks(&got, &[("ref()", "writes", "b")]);
    let (got, _) = state(
        "rust_value",
        &[
            ("Cargo.toml", "[package]\nname = \"m\"\nversion = \"0.1.0\"\n"),
            (
                "src/lib.rs",
                "pub struct Inner { pub n: i32 }\npub struct Outer<'a> { pub st: Inner, pub r: &'a mut Inner }\n\n\
                 pub fn put(o: &mut Outer) { o.st.n = 1; }\npub fn through(o: &mut Outer) { o.r.n = 2; }\n",
            ),
        ],
    );
    has(&got, &[("put()", "writes", "n"), ("put()", "writes", "st")]);
    lacks(&got, &[("through()", "writes", "r")]);
    // Java reaches every object by reference
    let (got, _) = state(
        "java_ref",
        &[("A.java", "class Inner { int n; }\nclass Outer { Inner st = new Inner(); }\nclass F { static void put(Outer o) { o.st.n = 1; } }\n")],
    );
    has(&got, &[(".put()", "writes", "n")]);
    lacks(&got, &[(".put()", "writes", "st")]);
}

#[test]
fn ruby_and_php() {
    let (got, _) = state(
        "rb",
        &[(
            "a.rb",
            "$hits = 0\nMAX = 3\n\nclass K\n  @@total = 0\n\n  def put\n    $hits += 1\n    @@total += MAX\n  end\n\n  def get\n    @@total\n  end\nend\n",
        )],
    );
    has(
        &got,
        &[
            (".put()", "writes", "hits"),
            (".put()", "writes", "@@total"),
            (".put()", "reads", "MAX"),
            (".get()", "reads", "@@total"),
        ],
    );
    let (got, _) = state(
        "php",
        &[(
            "K.php",
            "<?php\nclass K {\n  public static $total = 0;\n  const MAX = 3;\n  function put() { self::$total++; static::$total += self::MAX; }\n  function get() { return self::$total; }\n}\n",
        )],
    );
    has(
        &got,
        &[(".put()", "writes", "total"), (".put()", "reads", "MAX"), (".get()", "reads", "total")],
    );
}

#[test]
fn what_is_not_a_write() {
    // a mutating method's name on something that is no collection, a call
    // further down the chain, a constructor building its own object
    let (got, g) = state(
        "notw",
        &[(
            "src/app.ts",
            "export let client = createClient();\nexport let seen = new Set<string>();\n\nexport function remove(u: string) {\n  client.delete(u);\n  seen.add(u);\n}\n\nexport function header(r: Req) {\n  return client.get(r).replace('a', 'b');\n}\n\nexport class Box {\n  size = 0;\n  constructor(n: number) { this.size = n; }\n  grow() { this.size += 1; }\n}\n",
        )],
    );
    has(
        &got,
        &[
            ("remove()", "writes", "seen"),
            ("remove()", "reads", "client"),
            ("header()", "reads", "client"),
            (".grow()", "writes", "size"),
        ],
    );
    lacks(
        &got,
        &[
            ("remove()", "writes", "client"),
            ("header()", "writes", "client"),
            (".constructor()", "writes", "size"),
        ],
    );
    let (got, g2) = state(
        "blank",
        &[
            ("go.mod", "module example.com/m\n"),
            ("a.go", "package m\n\nvar _ = 1\n\nfunc f() {\n\t_ = 2\n}\n"),
        ],
    );
    assert!(!g2["nodes"].as_array().unwrap().iter().any(|n| n["label"] == "_"));
    assert!(got.is_empty(), "{got:?}");
    let _ = g;
}

#[test]
fn instance_fields() {
    // set in the constructor (which builds, and couples nothing), changed and
    // read in the other methods
    let (got, g) = state(
        "pyfield",
        &[(
            "a.py",
            "class Conn:\n    def __init__(self):\n        self.open = False\n        self.sent = 0\n\n    def connect(self):\n        self.open = True\n\n    def send(self):\n        if self.open:\n            self.sent += 1\n",
        )],
    );
    assert_eq!(kind(&g, "open"), "property");
    has(
        &got,
        &[
            (".connect()", "writes", "open"),
            (".send()", "reads", "open"),
            (".send()", "writes", "sent"),
        ],
    );
    lacks(&got, &[(".__init__()", "writes", "open")]);
    let (got, _) = state(
        "jsfield",
        &[(
            "k.js",
            "class K {\n  constructor() { this.n = 0; }\n  inc() { this.n += 1; }\n  get() { return this.n; }\n}\n",
        )],
    );
    has(&got, &[(".inc()", "writes", "n"), (".get()", "reads", "n")]);
    let (got, _) = state(
        "rbfield",
        &[(
            "k.rb",
            "class K\n  def initialize\n    @n = 0\n  end\n\n  def inc\n    @n += 1\n  end\n\n  def get\n    @n\n  end\nend\n",
        )],
    );
    has(&got, &[(".inc()", "writes", "@n"), (".get()", "reads", "@n")]);
    let (got, _) = state(
        "gofield",
        &[
            ("go.mod", "module example.com/m\n"),
            (
                "s.go",
                "package m\n\ntype S struct {\n\tn int\n}\n\nfunc (s *S) Inc() { s.n++ }\n\nfunc (s *S) Get() int { return s.n }\n",
            ),
        ],
    );
    has(&got, &[(".Inc()", "writes", "n"), (".Get()", "reads", "n")]);
    let (got, _) = state(
        "golit",
        &[
            ("go.mod", "module example.com/m\n"),
            (
                "s.go",
                "package m\n\ntype S struct {\n\tn int\n}\n\nfunc New() S { return S{n: 1} }\n",
            ),
        ],
    );
    lacks(&got, &[("New()", "reads", "n")]);
    let (got, _) = state(
        "rsfield",
        &[
            ("Cargo.toml", "[package]\nname = \"m\"\nversion = \"0.1.0\"\n"),
            (
                "src/lib.rs",
                "pub struct S {\n    n: u32,\n}\n\nimpl S {\n    pub fn inc(&mut self) {\n        self.n += 1;\n    }\n\n    pub fn get(&self) -> u32 {\n        self.n\n    }\n}\n",
            ),
        ],
    );
    has(&got, &[(".inc()", "writes", "n"), (".get()", "reads", "n")]);
    let (got, _) = state(
        "javafield",
        &[(
            "K.java",
            "class K {\n  private int n;\n  K() { n = 0; }\n  void inc() { n++; this.n += 1; }\n  int get() { return n; }\n}\n",
        )],
    );
    has(&got, &[(".inc()", "writes", "n"), (".get()", "reads", "n")]);
}
