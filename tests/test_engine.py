"""The native engine (graphlore_engine) end to end: a real build of the polyglot
fixture, read back through graphlore's own tools, and its spans compared with
spans.py's. Skipped when the engine is not installed (build it with
``maturin develop -m engine/Cargo.toml --release``)."""

import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

from graphlore import engine, server, spans

graphlore_engine = pytest.importorskip("graphlore_engine")

FIXTURES = Path(__file__).parent / "fixtures"


@pytest.fixture()
def native(tmp_path, monkeypatch):
    """A copy of fixtures/polyglot with no graph, the server pointed at it and
    GRAPHLORE_ENGINE=native."""
    root = tmp_path / "polyglot"
    shutil.copytree(FIXTURES / "polyglot", root, ignore=shutil.ignore_patterns("graph.json"))
    monkeypatch.setattr(server.config, "PROJECT_DIR", root)
    monkeypatch.setenv("GRAPHLORE_ENGINE", "native")
    server._GRAPH_CACHE.clear()
    server._SPAN_CACHE.clear()
    return root


def _graph(root):
    return json.loads((root / "graphlore-out" / "graph.json").read_text(encoding="utf-8"))


def test_native_build_is_read_by_the_tools(native):
    out = server.graphlore_build(".")
    assert out.startswith("native engine "), out
    assert "graph.json ready" in out
    page = native / "graphlore-out" / "graph.html"     # graphlore's own view of it
    assert "graph.html written" in out and server.viz.is_ours(page)
    graph = _graph(native)
    assert graph["graph"]["engine"] == "graphlore"
    assert graph["graph"]["schema_version"] == graphlore_engine.SCHEMA_VERSION

    overview = json.loads(server.graphlore_overview(as_json=True))
    assert overview["nodes"] == len(graph["nodes"])

    hits = json.loads(server.graphlore_search("acquire", as_json=True))
    assert [h["node"] for h in hits["matches"]] == [".acquire()", ".acquire()"]

    fetched = json.loads(server.graphlore_fetch(["core_src_lib_fixed_acquire"], as_json=True))
    (item,) = fetched["fetched"]
    assert item["qualname"] == "Fixed.acquire" and item["lines"] == "13-15"
    assert "fn acquire(&self) -> i32" in item["code"]

    skeleton = server.graphlore_skeleton(file="lib/shop/cart.rb")
    assert "def empty?" in skeleton and "@lines.empty?" not in skeleton

    details = json.loads(server.graphlore_node_details("Cart", as_json=True))
    assert details["id"] == "lib_shop_cart_shop_cart"
    assert details["extra"]["qualname"] == "Shop.Cart"
    neighbors = json.loads(server.graphlore_neighbors("lib_shop_cart_shop_cart", as_json=True))
    assert {(n["node"], n["relation"]) for n in neighbors["neighbors"]} >= {
        ("Shop", "contains"), (".add()", "method"), (".empty?()", "method")}

    lint = json.loads(server.graphlore_validate(as_json=True))
    assert lint["healthy"], lint["issues"]
    # the engine resolved the imports and calls itself: nothing left to add
    # nothing to resolve at read time, and no SCIP index in the fixture
    assert lint["resolved_edges"] == {}


def test_native_build_records_the_commit_freshness_reads(native):
    if shutil.which("git") is None:
        pytest.skip("git not available")

    def git(*a):
        subprocess.run(["git", *a], cwd=native, capture_output=True, check=True)

    git("init")
    git("config", "user.email", "t@e")
    git("config", "user.name", "t")
    git("add", ".")
    git("commit", "-m", "init")
    head = subprocess.run(["git", "rev-parse", "HEAD"], cwd=native, capture_output=True,
                          text=True).stdout.strip()
    server.graphlore_build(".")
    assert _graph(native)["built_at_commit"] == head
    data = json.loads(server.graphlore_freshness(as_json=True))
    assert data["recommended_action"] == "fresh"
    (native / "svc" / "store.py").write_text(
        "def load(item_id: int):\n    return None\n\n\ndef save():\n    pass\n", encoding="utf-8")
    data = json.loads(server.graphlore_freshness(as_json=True))
    assert data["recommended_action"] == "update"
    server.graphlore_build(".", update=True)            # a full rebuild under native
    ids = {n["id"] for n in _graph(native)["nodes"]}
    assert "svc_store_save" in ids and "svc_store_kind" not in ids


def test_an_update_that_changes_nothing_keeps_the_page_s_analysis(native, monkeypatch):
    """graph.html's analysis is worked out again after an update only when it read
    a file: one that parsed and removed none has the previous build's, with
    its freshness asked again."""
    server._VIZ_ANALYSIS.clear()
    server._VIZ_BUILT.clear()
    ran: list[str] = []
    real = server._viz_cycles
    monkeypatch.setattr(server, "_VIZ_SECTIONS", [
        ("cycles", lambda ctx: (ran.append("cycles"), real(ctx))),
        ("freshness", lambda ctx: (ran.append("freshness"), server._viz_freshness(ctx)))])
    server.graphlore_build(".")
    assert ran == ["cycles", "freshness"]
    page = native / "graphlore-out" / "graph.html"
    first = page.read_text(encoding="utf-8")
    ran.clear()
    asked = []
    monkeypatch.setattr(server, "_viz_freshness",
                        lambda ctx: (asked.append(1), ctx.out.update(freshness={"as_of": 1})))
    out = server.graphlore_build(".", update=True)
    assert "graph.html written" in out
    assert ran == [] and asked == [1]       # (the freshness of the moment, asked again)
    second = page.read_text(encoding="utf-8")
    assert second != first and '"as_of":1' in second
    assert '"cycles":' in second
    # a file read again: the analysis is worked out again
    (native / "svc" / "store.py").write_text(
        "def load(item_id: int):\n    return None\n\n\ndef save():\n    pass\n",
        encoding="utf-8")
    server.graphlore_build(".", update=True)
    assert ran == ["cycles", "freshness"]


def test_graph_html_is_written_unless_asked_not_to(native, monkeypatch):
    """viz=False builds without graph.html, GRAPHLORE_VIZ=0 for every build; the
    reply says so, and that the page there is an earlier build's."""
    page = native / "graphlore-out" / "graph.html"
    out = server.graphlore_build(".", viz=False)
    assert "graph.html not written (viz=False)." in out and not page.exists()
    assert (native / "graphlore-out" / "graph.json").is_file()
    server.graphlore_build(".")
    before = page.stat().st_mtime_ns
    monkeypatch.setenv("GRAPHLORE_VIZ", "0")
    out = server.graphlore_build(".", update=True)
    assert "graph.html not written (GRAPHLORE_VIZ=0). The graph.html there shows an " \
        "earlier build." in out
    out = server.graphlore_build(".", cluster_only=True)
    assert "graph.html not written (GRAPHLORE_VIZ=0)" in out
    assert page.stat().st_mtime_ns == before
    monkeypatch.setenv("GRAPHLORE_VIZ", "1")
    assert "graph.html written" in server.graphlore_build(".", update=True)


def test_native_code_only_skips_documents(native):
    server.graphlore_build(".", code_only=True)
    graph = _graph(native)
    assert not [n for n in graph["nodes"] if n.get("file_type") == "document"]
    server.graphlore_build(".")
    pages = [n for n in _graph(native)["nodes"] if n.get("node_kind") == "page"]
    assert [p["label"] for p in pages] == ["README.md"]


def test_engine_languages_are_source_extensions_graphlore_knows():
    exts = {"." + e for _name, es in graphlore_engine.languages() for e in es}
    # every extension graphlore treats as source and the engine reads is listed
    read = exts & server._SOURCE_EXTS
    assert read >= {".py", ".ts", ".tsx", ".go", ".java", ".kt", ".scala", ".cs", ".rs",
                    ".swift", ".c", ".h", ".cpp", ".rb", ".php"}
    assert {name for name, _ in graphlore_engine.languages()} >= {
        "python", "javascript", "typescript", "tsx", "go", "java", "kotlin", "scala",
        "csharp", "rust", "swift", "c", "cpp", "ruby", "php"}


# One snippet per language, from the golden span tests in test_tools.py and the
# polyglot fixture: the native engine must answer exactly as spans.py does.
_SNIPPETS = {
    "a.js": "const fetchUser = (id) => {\n  return get(id);\n};\n"
            "exports.normalize = function (type) {\n  return type;\n};\n"
            "class Service { handler = (req) => { return req; }; fetch(u) { return u; } }\n",
    "client.ts": "interface Fetcher {\n  fetch(url: string): number;\n}\nclass Api {\n"
                 "  async send(url: string): Promise<number> {\n    return get(url);\n  }\n}\n",
    "form.tsx": "function FormMessage({ className }: React.ComponentProps<\"p\">) {\n"
                "  return null\n}\n",
    "c.go": "package m\n\n// Client talks.\ntype Client struct{}\n"
            "func (c *Client) Get(u string) error { return nil }\n"
            "var hashes = map[string]func() int{\n\t\"a\": f,\n}\n",
    "Api.java": "class Api {\n    int fetch(String u) {\n        return get(u);\n    }\n}\n",
    "Greeter.kt": "package demo\n\nclass Greeter(val name: String) {\n  @JvmStatic\n"
                  "  fun greet(): String {\n    return name\n  }\n}\n\nobject Registry {\n}\n",
    # a KDoc block before a declaration with modifiers, and a `//` line after it
    "Doc.kt": "package a\n\n/**\n * Doc.\n */\nabstract class C(\n    val x: Int,\n) {\n}\n\n"
              "/**\n * Doc.\n */\n// note\ninterface O<A> : D<A> {\n}\n\n"
              "val y = 1 // trailing\nclass E\n",
    "Model.scala": "class ResponseBlob(val bytes: Array[Byte]) {\n  def size = bytes.length\n}\n",
    "Parameter.cs": "namespace Shop {\npublic record Parameter(string Name) {\n"
                    "  public int Size() {\n    return 1;\n  }\n}\n}\n",
    # a callback no definition holds is a scope to the resolver, never a span
    "a.test.js": "describe('x', () => {\n  const a = 1\n  it('y', () => {\n    a\n  })\n})\n"
                 "function f() {\n  return 1\n}\n",
    # a macro between `class` and the name is blanked: a class, not a function
    "env.h": "class LEVELDB_EXPORT Env {\n public:\n  Env();\n"
             "  virtual int NowMicros() = 0;\n  int Twice() {\n    return 2;\n  }\n};\n",
    # an `#if` inside an expression is parsed once: the class keeps its methods
    "Ext.cs": "static class Ext {\n    static int F(bool a)\n        => a\n            ? 1\n"
              "#if NET\n            : 2;\n#else\n            : 3;\n#endif\n"
              "    static int G() => 4;\n    static int H(bool a) =>\n#if NET\n"
              "        a ? 5 :\n#endif\n"
              "        6;\n    static int I() => 7;\n}\n",
    # a brace an `#if` opens and a later `#if` closes: the members after it stay
    "Client.cs": "class Client {\n    static void Configure(Handler h) {\n#if NET\n"
                 "        if (!OperatingSystem.IsBrowser()) {\n#endif\n        h.Cookies = false;\n"
                 "#if NET\n        }\n#endif\n    }\n    public void Dispose() {\n    }\n}\n",
    "lib.rs": (FIXTURES / "polyglot" / "core" / "src" / "lib.rs").read_text(encoding="utf-8"),
    "Retrier.swift": "protocol DataDecoder {\n  func decode(_ data: Data) -> Value\n}\n"
                     "class OfflineRetrier {\n  init(monitor: Monitor) {\n  }\n}\n",
    "test.c": "struct config { int port; };\n"
              "static int do_connect(struct config config) {\n  return config.port;\n}\n",
    "session.h": "namespace cpr {\nclass Session {\n public:\n  void SetUrl(const Url& url);\n"
                 "};\n}\n",
    "cookies.cpp": "const std::string& Cookie::GetDomain() const {\n  return domain_;\n}\n",
    "api.h": "namespace cpr {\nusing Header = std::map<std::string, std::string>;\n"
             "using AsyncResponse = AsyncWrapper<Response>;\n}\n",
    # an `#if` whose branches each leave a brace open is read once
    "pool.cpp": "namespace m {\nvoid Pool::Run() {\n#if NEW_API\n    if (poll(1)) {\n#else\n"
                "    if (wait(1)) {\n#endif\n        return;\n    }\n}\n"
                "void Pool::Stop() {\n}\n}\n",
    # definitions whose node type has no hint word, or no name: a delegate, a
    # conversion and an arithmetic operator, an indexer
    "Ops.cs": "public delegate void Cb(int x);\npublic class C\n{\n"
              "    public static implicit operator string(C c) => \"\";\n"
              "    public static C operator +(C a, C b) => a;\n"
              "    public int this[int i] => i;\n}\n",
    # a macro is `name!`; a subscript is named by its keyword; one `case` line
    # declares each of its names
    "macros.rs": "macro_rules! ext {\n    () => {};\n}\nfn ext() {}\n",
    "Kinds.swift": "enum K {\n    case a, b, c\n    case d\n}\n"
                   "struct H {\n    subscript(_ name: String) -> String? { nil }\n}\n",
    # a lock annotation after a declarator is blanked: the field and the
    # function keep their names; a function named in parentheses
    "locks.cc": "class S {\n  int num GUARDED_BY(mu);\n  int stats_[4] GUARDED_BY(mu);\n"
                "  void f() EXCLUSIVE_LOCKS_REQUIRED(mu);\n"
                "  int Recover(int* edit,\n      bool* save)\n      EXCLUSIVE_LOCKS_REQUIRED(mu);\n"
                "  void g() const LOCKS_EXCLUDED(mu) {\n  }\n"
                "  explicit Lock(int* mu) LOCK_FUNCTION(mu) : mu_(mu) {\n  }\n};\n"
                "int ADD(int a, int b) {\n  return ADD2(a);\n}\n"
                "typedef void (Cb)(int);\n",
    # a gtest test is named by its two names; a macro alone on a line before a
    # call is no type of a declaration
    "gtest.cc": "class Fix {\n};\nTEST(Suite, Works) {\n  int x = 1;\n}\n"
                "TEST_F(Fix, Reads) { Do(1); }\n",
    "unity.c": "void testA(void)\n{\n    EXPECT_ABORT_BEGIN\n    TEST_ASSERT(0);\n"
               "    VERIFY_FAILS_END\n}\nvoid testB(void)\n{\n}\n",
    "util.ts": "export namespace util {\n  export const keys: number = 1;\n"
               "  export const f = () => 1;\n}\n",
    # a macro inside a function pointer's parentheses, and a pointer to member
    "hooks.c": "typedef struct H\n{\n    void *(CDECL *allocate)(int n);\n"
               "    void (CDECL *release)(void *p);\n} H;\n",
    # `this` passed: a variable, not a function declaration; a pointer-to-member field
    "bench.cc": "struct Arg {\n  void (Bench::*method)(State*);\n};\n"
                "void Env::Schedule() {\n  std::thread worker(Env::Entry, this);\n"
                "  worker.detach();\n}\n",
    # an out-of-line `= default` definition, also two scopes deep
    "env.cc": "namespace leveldb {\nEnv::Env() = default;\n\nEnv::~Env() = default;\n\n"
              "log::Reader::Reporter::~Reporter() = default;\n\nvoid Env::Run() {\n}\n}\n",
    # a variable whose brace initializer is a lambda
    "async.h": "template <typename T>\nvoid setup(T&& parameters) {\n"
               "    std::shared_ptr<std::atomic_bool> state =\n"
               "        std::make_shared<std::atomic_bool>(false);\n"
               "    std::function<Response(T)> execFn{[state](T params) {\n"
               "        if (state->load()) {\n            return Response{};\n        }\n"
               "        return Response{};\n    }};\n    run(std::move(execFn));\n}\n",
    # `external` among the modifiers of two declarations in a row
    "Util.kt": "internal external interface RegExpMatch {\n  val index: Int\n}\n\n"
               "internal external class RegExp(pattern: String) : JsAny {\n"
               "  fun exec(str: String): RegExpMatch?\n}\n",
    "cart.rb": (FIXTURES / "polyglot" / "lib" / "shop" / "cart.rb").read_text(encoding="utf-8"),
    "Stack.php": (FIXTURES / "polyglot" / "php" / "src" / "Stack.php").read_text(encoding="utf-8"),
    # annotations inside a definition's node: its line is the one it is written on
    "Profile.java": "@Getter\n@Setter\n@JsonRootName(\"profile\")\n@RegisterForReflection\n"
                    "public class Profile {\n  @Override\n"
                    "  public String toString() { return \"\"; }\n}\n",
    "Annotated.kt": "@Deprecated(\"x\")\n@JvmInline\nvalue class A(val v: Int) {\n"
                    "  @JvmStatic\n  fun f() {}\n}\n",
    "Attributed.cs": "[Serializable]\n[Obsolete]\npublic class A {\n"
                     "  [Obsolete]\n  public void F() {}\n}\n",
    "Attributed.php": "<?php\n#[Attr]\n#[Other]\nclass A {\n"
                      "  #[Attr]\n  public function f() {}\n}\n",
    "Annotated.swift": "@available(iOS 13, *)\n@MainActor\nclass A {\n  @objc\n  func f() {}\n}\n",
    "Annotated.scala": "@deprecated(\"x\")\n@inline\nclass A {\n  @inline\n  def f() = 1\n}\n",
    # a function value in parentheses or under a cast is the function it holds
    "cast.ts": "type Make = (n: number) => number\nexport const make = ((n: number) =>\n"
               "  n + 1) as Make\nconst other = ((n: number) => n) satisfies Make\n"
               "const plain = (() => 1)\nexport const VALUE = (1) as number\n",
    # a Vue component is its `<script>`, in the language its `lang` names
    "Books.vue": "<template>\n  <button @click=\"load\">Load</button>\n</template>\n\n"
                 "<script>\nimport axios from 'axios'\n\nexport default {\n  methods: {\n"
                 "    load() {\n      return axios.get('/books')\n    },\n  },\n}\n</script>\n\n"
                 "<style scoped>\n.b { color: red; }\n</style>\n",
    "Form.vue": "<script setup lang=\"ts\">\nconst load = (n: number): number => n\n"
                "function run(): number {\n  return load(1)\n}\n</script>\n\n"
                "<template>\n  <p>{{ run() }}</p>\n</template>\n",
}


@pytest.mark.parametrize("name", sorted(_SNIPPETS))
def test_native_spans_match_spans_py(name, monkeypatch):
    src = _SNIPPETS[name].encode("utf-8")
    spans._TS_PARSERS.clear()
    parser, _lang = spans._ts_parser_for(name, src)
    if parser is None:
        pytest.skip("Python tree-sitter (the [treesitter] extra) is not installed")
    assert graphlore_engine.file_spans(src, name) == spans._spans_treesitter(src, name)
    if hasattr(graphlore_engine, "definition_spans"):  # engine 0.5.80: spans alone
        fast = graphlore_engine.definition_spans(src, name)
        assert fast == graphlore_engine.file_spans(src, name)


def test_python_spans_of_source_this_python_cannot_parse(monkeypatch):
    """Python 3.14's `except A, B:` is a syntax error to an older `ast`: the file's
    definitions come from the engine's reading of Python, not from nothing."""
    src = (b"def get_db():\n    yield 1\n\n\ndef current(token):\n    try:\n        return 1\n"
           b"    except KeyError, ValueError:\n        return 2\n")
    import ast
    try:
        ast.parse(src)
    except SyntaxError:
        pass
    else:
        pytest.skip("this Python parses PEP 758")
    assert spans._spans_python(src) == [(1, 2, 1, "get_db"), (5, 9, 5, "current")]
    # graphify is no engine any more: the setting leaves the fallback in place
    monkeypatch.setenv("GRAPHLORE_ENGINE", "graphify")
    assert spans._spans_python(src) == [(1, 2, 1, "get_db"), (5, 9, 5, "current")]
    monkeypatch.setattr(spans.engine, "file_spans", lambda src, rel: None)
    assert spans._spans_python(src) == []             # no engine: no spans, no error


def test_native_python_spans_match_ast():
    src = (b"import functools\n\n# not part of f\n@functools.cache\ndef f():\n"
           b"    return 1\n    # trailing\n\nclass A:\n    def m(self):\n        pass\n")
    assert graphlore_engine.file_spans(src, "m.py") == spans._spans_python(src)


def test_spans_are_read_from_the_graph_until_a_file_changes(native, monkeypatch):
    assert server.graphlore_build(".").startswith("native engine")
    assert not isinstance(server._load_graph(), str)
    files = sorted({server._node_file(n) for n in _graph(native)["nodes"] if server._node_file(n)})
    read: set[str] = set()
    real = spans._graph_spans

    def spy(rel, mtime):
        got = real(rel, mtime)
        if got is not None:
            read.add(rel)
        return got

    monkeypatch.setattr(spans, "_graph_spans", spy)
    server._SPAN_CACHE.clear()
    from_graph = {f: spans._spans_for_file(f) for f in files}
    assert {Path(f).suffix for f in read} >= {".py", ".ts", ".php", ".rb", ".rs"}
    monkeypatch.setattr(spans, "_graph_spans", lambda *a: None)
    server._SPAN_CACHE.clear()
    assert {f: spans._spans_for_file(f) for f in files} == from_graph

    # a file written after the build is parsed; so is every file of a graph
    # another engine version wrote
    monkeypatch.setattr(spans, "_graph_spans", spy)
    server._SPAN_CACHE.clear()
    some = sorted(read)[0]
    full = native / some
    later = (native / "graphlore-out" / "graph.json").stat().st_mtime + 5
    os.utime(full, (later, later))
    read.clear()
    spans._spans_for_file(some)
    assert some not in read
    server._SPAN_CACHE.clear()
    monkeypatch.setattr(graphlore_engine, "__version__", "0.0.0")
    assert all(real(f, 0.0) is None for f in files)


def test_bodies_meet_the_golden_contract():
    """`tests/fixtures/body_golden.json`, the contract `engine/tests/bodies_golden.rs`
    holds the engine to: the same answers from Python, and from Python's own
    tree-sitter for the samples its grammars read alike."""
    from graphlore import review
    golden = json.loads((FIXTURES / "body_golden.json").read_text(encoding="utf-8"))
    assert golden["min_tokens"] == review._BODY_MIN_TOKENS
    for case in golden["cases"]:
        src, rel = case["source"].encode(), case["rel"]
        want = {line: (digest, lines) for line, digest, lines in case["bodies"]}
        assert engine.body_fingerprints(src, rel) == want, rel
        if case["tree_sitter_agrees"] and review._ts_parser_for(rel, src)[0] is not None:
            assert review._treesitter_bodies(src, rel) == want, rel


def test_mentions_meet_the_golden_contract(tmp_path, monkeypatch):
    """`tests/fixtures/mention_golden.json`, the contract `engine/tests/mentions_golden.rs`
    holds the engine to: Python's scan gives its answers, and `_count_mentions`
    counts the same with the engine and without it, on those samples and on
    text made of what the two patterns turn on, under the file cap and past it."""
    import random

    from graphlore import review
    golden = json.loads((FIXTURES / "mention_golden.json").read_text(encoding="utf-8"))
    names = set(golden["names"])
    raws = [bytes.fromhex(c["hex"]) for c in golden["cases"]]
    want = [None if c["mentions"] is None else
            ([tuple(p) for p in c["mentions"][0]], [tuple(p) for p in c["mentions"][1]])
            for c in golden["cases"]]
    assert [review._file_mentions(raw, names) for raw in raws] == want
    pieces = [b".", b" ", b"\t", b"\x1c", b"\xc2\xa0", b"\xe3\x80\x80", b"\xe2\x80\x8b",
              b"\xff", b"\xc2", b"\0", b"9", b"$", b"_", *(n.encode() for n in sorted(names))]
    rng = random.Random(7)
    raws += [b"".join(rng.choice(pieces) for _ in range(rng.randrange(1, 60))) for _ in range(400)]
    for i, raw in enumerate(raws):
        (tmp_path / f"{i:03}.txt").write_bytes(raw)
    monkeypatch.setattr(review.config, "PROJECT_DIR", tmp_path)
    listing = review._mention_listing()
    real = review.engine.count_mentions
    for cap in (100_000, 50):
        monkeypatch.setattr(review, "_MENTION_MAX_FILES", cap)
        got = []
        for count in (real, lambda *a: None):
            monkeypatch.setattr(review.engine, "count_mentions", count)
            review._MENTION_CACHE.clear()
            counts, attrs, scanned, capped = review._count_mentions(names, listing)
            got.append(([(k, list(v.items())) for k, v in counts.items()],
                         [(k, list(v.items())) for k, v in attrs.items()], scanned, capped))
        assert got[0] == got[1] and got[0][3] == (cap == 50)


def test_bodies_are_read_from_the_graph_until_a_file_changes(native, monkeypatch):
    from graphlore import review
    assert server.graphlore_build(".").startswith("native engine")
    graph = server._load_graph()
    assert not isinstance(graph, str) and graph["graph"].get("body_digests") is True
    hubs = [n for n in graph["nodes"] if n.get("kind") == "file" and n.get("language")]
    files = sorted(server._node_file(n) for n in hubs
                   if not server._node_file(n).endswith((".py", ".pyi")))
    read: set[str] = set()
    real = review._graph_bodies

    def spy(rel, mtime):
        got = real(rel, mtime)
        if got is not None:
            read.add(rel)
        return got

    monkeypatch.setattr(review, "_graph_bodies", spy)
    review._BODY_CACHE.clear()
    from_graph = {f: review._body_fingerprints(f) for f in files}
    assert set(read) == set(files) and any(from_graph.values())
    # what the graph lists is what the engine reads from the file
    assert from_graph == {f: engine.body_fingerprints((native / f).read_bytes(), f)
                          for f in files}
    # Python files are read by `ast`, never from the graph
    py = next(server._node_file(n) for n in hubs if server._node_file(n).endswith(".py"))
    read.clear()
    review._body_fingerprints(py)
    assert not read

    # a file written after the build is read again; so is every file of a
    # graph another engine version wrote
    review._BODY_CACHE.clear()
    some = files[0]
    later = (native / "graphlore-out" / "graph.json").stat().st_mtime + 5
    os.utime(native / some, (later, later))
    read.clear()
    assert review._body_fingerprints(some) == from_graph[some]
    assert some not in read
    monkeypatch.setattr(graphlore_engine, "__version__", "0.0.0")
    assert all(real(f, 0.0) is None for f in files)


def test_native_cli_reports_and_fails_cleanly(native, tmp_path):
    import sys
    run = subprocess.run([sys.executable, "-m", "graphlore_engine", "build", str(native),
                          "--out", str(tmp_path / "g.json")], capture_output=True, text=True)
    assert run.returncode == 0, run.stderr
    assert json.loads(run.stdout)["nodes"] > 0
    run = subprocess.run([sys.executable, "-m", "graphlore_engine", "build",
                          str(tmp_path / "missing")], capture_output=True, text=True)
    assert run.returncode == 1 and run.stderr.startswith("ERROR: cannot read")


_PY_PROJECT = {
    "pkg/__init__.py": "from .core import Engine\n",
    "pkg/core.py": (
        "from typing import TYPE_CHECKING\nfrom pkg import util\nif TYPE_CHECKING:\n"
        "    from pkg.cli import Cli\n\n\nclass Engine:\n    def run(self, n: int) -> int:\n"
        "        return util.double(n) + self.step()\n\n    def step(self) -> int:\n"
        "        return 1\n"),
    "pkg/util.py": (
        "def double(n):\n    from pkg.core import Engine\n    return n * 2\n\n\n"
        "def unused_helper():\n    return 3\n"),
    "pkg/cli.py": (
        "from pkg import Engine\n\n\nclass Cli:\n    pass\n\n\ndef main():\n"
        "    e = Engine()\n    return e.run(2)\n"),
    "tests/test_core.py": (
        "from pkg.core import Engine\n\n\ndef test_run():\n    assert Engine().run(1) == 3\n"),
}


@pytest.fixture()
def py_project(tmp_path, monkeypatch):
    for rel, text in _PY_PROJECT.items():
        (tmp_path / rel).parent.mkdir(parents=True, exist_ok=True)
        (tmp_path / rel).write_text(text, encoding="utf-8")
    monkeypatch.setattr(server.config, "PROJECT_DIR", tmp_path)
    monkeypatch.setenv("GRAPHLORE_ENGINE", "native")
    server._GRAPH_CACHE.clear()
    server._SPAN_CACHE.clear()
    assert server.graphlore_build(".").startswith("native engine")
    return tmp_path


def _edges(root):
    g = _graph(root)
    return {(e["source"], e["relation"], e["target"]): e for e in g["links"]}


def test_native_imports_say_when_they_run(py_project):
    edges = _edges(py_project)
    runs = {(s, t): e.get("runs") for (s, rel, t), e in edges.items() if rel.startswith("imports")}
    assert runs[("pkg_core", "pkg_cli")] == "type-checking"
    assert runs[("pkg_util", "pkg_core")] == "deferred"
    assert runs[("pkg_core", "pkg_util")] == "module-level"
    # a name imported through a package's re-export lands on its definition
    assert ("pkg_cli", "imports", "pkg_core_engine") in edges
    assert edges[("pkg_core", "imports_from", "pkg_util")]["context"] == "submodule_import"
    ext = [n for n in _graph(py_project)["nodes"] if n.get("external")]
    assert {n["label"] for n in ext} == {"typing"}


def test_native_calls_and_the_tools_that_walk_them(py_project):
    edges = _edges(py_project)
    assert edges[("pkg_core_engine_run", "calls", "pkg_util_double")]["confidence"] == "EXTRACTED"
    assert ("pkg_core_engine_run", "calls", "pkg_core_engine_step") in edges
    # `e = Engine(); e.run(2)`: the receiver's type comes from what it was assigned
    assert edges[("pkg_cli_main", "calls", "pkg_core_engine_run")]["confidence"] == "INFERRED"

    cycles = json.loads(server.graphlore_cycles(as_json=True))
    assert cycles["runtime_import_cycle_count"] == 0
    assert cycles["deferred_import_cycle_count"] == 1
    assert cycles["type_only_import_cycle_count"] == 1

    tests = json.loads(server.graphlore_tests_for("Engine.run", as_json=True))
    assert [t["test"] for t in tests["direct"]] == ["test_run()"]
    impact = json.loads(server.graphlore_impact("double", as_json=True))
    assert ".run()" in {r["node"] for r in impact["impacted"]}
    dead = json.loads(server.graphlore_unreferenced(as_json=True))
    assert {d["node"] for d in dead["unreferenced"]} == {"unused_helper()", "main()"}


def test_native_communities_are_read_kept_and_reclustered(native):
    server.graphlore_build(".")
    first = {n["id"]: n["community"] for n in _graph(native)["nodes"]}
    assert all(isinstance(c, int) for c in first.values())
    assert _graph(native)["graph"]["communities"]["count"] == len(set(first.values()))
    comms = json.loads(server.graphlore_communities(as_json=True))
    assert comms["total"] == len(set(first.values())) and comms["communities"][0]["name"]
    # a saved name survives a rebuild, and so do the ids
    top = comms["communities"][0]["id"]
    server.graphlore_set_labels({str(top): "The core"}, regenerate=False)
    server.graphlore_build(".")
    assert {n["id"]: n["community"] for n in _graph(native)["nodes"]} == first
    comms = json.loads(server.graphlore_communities(as_json=True))
    assert comms["communities"][0]["name"] == "The core"
    # cluster_only detects them again from the graph on disk, the same way
    out = server.graphlore_build(".", cluster_only=True)
    assert out.startswith("native engine: communities: "), out
    assert "graph.html written" in out
    assert {n["id"]: n["community"] for n in _graph(native)["nodes"]} == first
    labels = json.loads((native / "graphlore-out" / ".graphlore_labels.json").read_text())
    assert labels[str(top)] == "The core"
    skeleton = json.loads(server.graphlore_skeleton(community=str(top), as_json=True))
    assert skeleton["sections"]


def test_derived_community_names_are_the_engine_s(native):
    """graphlore names a graphify graph's communities by the rule the engine
    names its own with: on a native graph with its names taken off, the Python
    rule gives back every one of them."""
    server.graphlore_build(".")
    graph = _graph(native)
    nodes, edges = graph["nodes"], graph.get("links", graph.get("edges", []))
    engine = {n["community"]: n["community_name"] for n in nodes}
    bare = [{k: v for k, v in n.items() if k != "community_name"} for n in nodes]
    assert server._derived_community_names(bare, edges, sorted(engine)) == engine


def test_native_update_parses_only_what_changed(py_project):
    cache = py_project / "graphlore-out" / "cache" / "graphlore-native.bin"
    assert cache.is_file()
    before = _graph(py_project)
    out = server.graphlore_build(".", update=True)
    assert "0 files parsed" in out, out
    (py_project / "pkg" / "util.py").write_text(
        "def double(x):\n    return x + x\n\ndef halve(x):\n    return x / 2\n", encoding="utf-8")
    out = server.graphlore_build(".", update=True)
    assert "update: 1 file parsed" in out, out
    ids = {n["id"] for n in _graph(py_project)["nodes"]}
    assert "pkg_util_halve" in ids and "pkg_util_unused_helper" not in ids
    # the communities keep their ids through the update
    after = {n["id"]: n["community"] for n in _graph(py_project)["nodes"]}
    kept = sum(after.get(n["id"]) == n["community"] for n in before["nodes"])
    assert kept >= 0.9 * len(before["nodes"]) - 2


def test_native_shared_state_end_to_end(tmp_path, monkeypatch):
    # put() writes CACHE, get() in another package reads it; no call between them
    files = {
        "pkg/__init__.py": "",
        "pkg/cache.py": "CACHE = {}\n",
        "pkg/a.py": "from pkg.cache import CACHE\n\n\ndef put(k, v):\n    CACHE[k] = v\n",
        "web/__init__.py": "",
        "web/b.py": "from pkg.cache import CACHE\n\n\ndef get(k):\n    return CACHE.get(k)\n",
    }
    for rel, text in files.items():
        (tmp_path / rel).parent.mkdir(parents=True, exist_ok=True)
        (tmp_path / rel).write_text(text, encoding="utf-8")
    monkeypatch.setattr(server.config, "PROJECT_DIR", tmp_path)
    monkeypatch.setenv("GRAPHLORE_ENGINE", "native")
    server._GRAPH_CACHE.clear()
    assert server.graphlore_build(".").startswith("native engine")
    nb = json.loads(server.graphlore_neighbors("CACHE", as_json=True))
    assert {(r["node"], r["relation"], r["direction"]) for r in nb["neighbors"]} >= {
        ("put()", "writes", "in"), ("get()", "reads", "in")}
    plain = json.loads(server.graphlore_impact("put", as_json=True))
    assert "get()" not in {r["node"] for r in plain["impacted"]}
    shared = json.loads(server.graphlore_impact("put", shared_state=True, as_json=True))
    assert "get()" in {r["node"] for r in shared["impacted"]}
    sp = json.loads(server.graphlore_surprises(as_json=True))
    assert [r["state"] for r in sp["shared_state"]] == ["CACHE"]
    # no call joins put() and get(): the pair is hidden
    (pair,) = sp["shared_state"][0]["pairs"]
    assert (pair["writer"], pair["other"], pair["call_path"]) == ("put()", "get()", None)
    details = json.loads(server.graphlore_node_details("put", as_json=True))
    assert details["state"]["shared_with"][0]["node"] == "get()"


def test_native_implicit_coupling_matches_the_python_reading(tmp_path, monkeypatch):
    # put() and warm() write CACHE, and nothing joins the two. get() reads it
    # and nothing joins it to either: hidden.
    # refresh() calls put(): joined. Disk.load() is reached from warm() only
    # through the method of the base it is written for: joined by dispatch.
    files = {
        "pkg/__init__.py": "",
        "pkg/cache.py": "CACHE = {}\n",
        "pkg/a.py": "from pkg.cache import CACHE\n\n\ndef put(k, v):\n    CACHE[k] = v\n",
        "pkg/store.py": (
            "from pkg.cache import CACHE\n\n\nclass Store:\n    def load(self):\n"
            "        return None\n\n\nclass Disk(Store):\n    def load(self):\n"
            "        return CACHE.get('disk')\n"),
        "web/__init__.py": "",
        "web/b.py": "from pkg.cache import CACHE\n\n\ndef get(k):\n    return CACHE.get(k)\n",
        "web/c.py": (
            "from pkg.a import put\nfrom pkg.cache import CACHE\nfrom pkg.store import Store\n\n\n"
            "def refresh():\n    put('k', 1)\n    return CACHE.get('k')\n\n\n"
            "def warm(store: Store):\n    CACHE['warm'] = 1\n    return store.load()\n"),
    }
    for rel, text in files.items():
        (tmp_path / rel).parent.mkdir(parents=True, exist_ok=True)
        (tmp_path / rel).write_text(text, encoding="utf-8")
    monkeypatch.setattr(server.config, "PROJECT_DIR", tmp_path)
    monkeypatch.setenv("GRAPHLORE_ENGINE", "native")
    server._GRAPH_CACHE.clear()
    out = server.graphlore_build(".")
    assert "implicit coupling: 7 pairs of definitions share state, 5 with no call path" in out, out
    graph = _graph(tmp_path)
    assert graph["graph"]["schema_version"] >= 6  # coupling pairs arrived in 6
    label = {n["id"]: n["label"] for n in graph["nodes"]}
    qual = {n["id"]: n.get("qualname") for n in graph["nodes"]}
    rel = lambda name: {(qual[e["source"]], qual[e["target"]])  # noqa: E731
                        for e in graph["links"] if e["relation"] == name}
    assert rel("dispatches_to") == {("Store.load", "Disk.load")}
    # from the definition that sees the state to the one that writes it
    assert rel("couples_with") == {
        ("get", "put"), ("Disk.load", "put"), ("warm", "put"), ("get", "warm"),
        ("refresh", "warm")}
    assert all(e["via"] == ["pkg_cache_cache"] and e["context"] == "shared_state"
               for e in graph["links"] if e["relation"] == "couples_with")
    cache = next(n for n in graph["nodes"] if n["label"] == "CACHE")
    assert (cache["coupling"]["pairs"], cache["coupling"]["hidden"]) == (7, 5)
    listed = {(label[w], label[o]): (n, fwd) for w, o, n, fwd in cache["coupling"]["listed"]}
    assert listed[("put()", "refresh()")] == (1, False)
    assert listed[("warm()", ".load()")] == (2, True)

    # the same rows whether the reader takes the engine's pairs or looks itself
    nodes, edges = server._nodes_edges(graph)
    bare = [{k: v for k, v in n.items() if k != "coupling"} for n in nodes]
    (given,), (looked,) = server._shared_state(nodes, edges), server._shared_state(bare, edges)
    assert given == looked and given["hidden_pairs"] == 5

    plain = json.loads(server.graphlore_impact("put", as_json=True))
    assert "get()" not in {r["node"] for r in plain["impacted"]}
    # a call of the base's method reaches the method written for it
    reached = json.loads(server.graphlore_impact("Disk.load", as_json=True))
    assert "warm()" in {r["node"] for r in reached["impacted"]}


def test_native_routes_and_requests_end_to_end(tmp_path, monkeypatch):
    # a FastAPI route under two prefixes from two other files, and a generated
    # TypeScript client that requests it: the tools cross the wire
    files = {
        "backend/app/core/config.py": (
            "class Settings:\n    API_V1_STR: str = \"/api/v1\"\n\n\nsettings = Settings()\n"),
        "backend/app/api/users.py": (
            "from fastapi import APIRouter\n\nrouter = APIRouter(prefix=\"/users\")\n\n\n"
            "@router.get(\"/{user_id}\")\ndef read_user(user_id: int):\n    return user_id\n"),
        "backend/app/main.py": (
            "from fastapi import FastAPI\n\nfrom app.api import users\n"
            "from app.core.config import settings\n\napp = FastAPI()\n"
            "app.include_router(users.router, prefix=settings.API_V1_STR)\n"),
        "frontend/src/sdk.gen.ts": (
            "import { client } from './client';\n\nexport function readUserById(options: any) {\n"
            "  return client.get({ url: '/api/v1/users/{user_id}', ...options });\n}\n"),
        "frontend/src/page.ts": (
            "import { readUserById } from './sdk.gen';\n\n"
            "export function UserPage() {\n  return readUserById({});\n}\n"),
    }
    for rel, text in files.items():
        (tmp_path / rel).parent.mkdir(parents=True, exist_ok=True)
        (tmp_path / rel).write_text(text, encoding="utf-8")
    monkeypatch.setattr(server.config, "PROJECT_DIR", tmp_path)
    monkeypatch.setenv("GRAPHLORE_ENGINE", "native")
    server._GRAPH_CACHE.clear()
    assert server.graphlore_build(".").startswith("native engine")
    routes = json.loads(server.graphlore_routes(as_json=True))
    assert routes["source"] == "graph"
    (row,) = routes["routes"]
    assert (row["method"], row["pattern"], row["handler"]) == (
        "GET", "/api/v1/users/{user_id}", "read_user()")
    assert row["callers"] == ["readUserById()"]
    impact = json.loads(server.graphlore_impact("read_user", as_json=True))
    assert {"GET /api/v1/users/{user_id}", "readUserById()", "UserPage()"} <= {
        r["node"] for r in impact["impacted"]}
    details = json.loads(server.graphlore_node_details("read_user", as_json=True))
    assert details["http"]["called_by"] == ["readUserById()"]


def test_native_documents_name_code_end_to_end(tmp_path, monkeypatch):
    """A document's names of code are `documents` edges (Sphinx `.txt` sources
    too); they are no dependency to the review tools, the impact walk lists the
    page that describes a definition, and graph.html draws a page's outline."""
    files = {
        "pkg/_client.py": (
            "class Client:\n    def send(self, request):\n        return request\n\n\n"
            "def unused_helper():\n    return 1\n"),
        "README.md": "# Usage\n\nCreate a `pkg.Client` and call `Client.send()`.\n",
        "docs/conf.py": "source_suffix = '.txt'\n",
        "docs/api.txt": ("API\n===\n\n.. currentmodule:: pkg\n\n.. autofunction:: unused_helper\n"),
    }
    for rel, text in files.items():
        (tmp_path / rel).parent.mkdir(parents=True, exist_ok=True)
        (tmp_path / rel).write_text(text, encoding="utf-8")
    monkeypatch.setattr(server.config, "PROJECT_DIR", tmp_path)
    monkeypatch.setenv("GRAPHLORE_ENGINE", "native")
    server._GRAPH_CACHE.clear()
    out = server.graphlore_build(".")
    assert "documents: 2 headings, 3 links" in out, out
    graph = _graph(tmp_path)
    assert graph["graph"]["schema_version"] >= 7  # documents: schema 7 on
    label = {n["id"]: n["label"] for n in graph["nodes"]}
    docs = {(label[e["source"]], label[e["target"]], e["confidence"], e["context"])
            for e in graph["links"] if e["relation"] == "documents"}
    assert docs == {
        ("Usage", "Client", "INFERRED", "literal"),
        ("Usage", ".send()", "INFERRED", "literal"),
        ("API", "unused_helper()", "EXTRACTED", "directive"),
    }
    # a document naming a function keeps no graph reference to it alive: its
    # name in the text is counted as a mention, as before
    unref = json.loads(server.graphlore_unreferenced(include_mentioned=True, as_json=True))
    row = next(r for r in unref["unreferenced"] if r["node"] == "unused_helper()")
    assert row["mentions"] >= 1
    # the page describing a definition is part of what changing it touches
    impact = json.loads(server.graphlore_impact("Client", as_json=True))
    assert "Usage" in {r["node"] for r in impact["impacted"]}
    # graph.html: the documents group, and document nodes flagged as such
    data = server.viz.page_data(graph)
    assert "documents" in data["groups"]
    flagged = {row[1] for row in data["nodes"] if row[6] & 8}
    assert {"README.md", "Usage", "api.txt", "API"} <= flagged
    assert "Client" not in flagged


def test_review_builds_the_graph_at_the_head_commit(tmp_path, monkeypatch):
    """With no graph, `graphlore review` builds one with the native engine at the
    commit checked out, then reads the change off it."""
    from graphlore import change_review

    def git(*args):
        subprocess.run(["git", *args], cwd=tmp_path, check=True, capture_output=True)

    (tmp_path / "pkg").mkdir()
    (tmp_path / "pkg" / "core.py").write_text(
        "def helper(x):\n    return x + 1\n\n\ndef compute(x):\n    return helper(x) * 2\n")
    (tmp_path / "pkg" / "api.py").write_text(
        "from pkg.core import compute\n\n\ndef handle(x):\n    return compute(x)\n")
    (tmp_path / ".gitignore").write_text("graphlore-out/\n")
    git("init", "-q")
    git("config", "user.email", "t@example.com")
    git("config", "user.name", "Test")
    git("add", ".")
    git("commit", "-qm", "base")
    (tmp_path / "pkg" / "core.py").write_text(
        "def helper(x):\n    return x + 2\n\n\ndef compute(x):\n    return helper(x) * 2\n")
    git("commit", "-qam", "change")
    monkeypatch.setattr(server.config, "PROJECT_DIR", tmp_path)
    monkeypatch.setenv("GRAPHLORE_ENGINE", "native")
    server._GRAPH_CACHE.clear()
    server._SPAN_CACHE.clear()

    r = change_review.analyze("HEAD~1", "HEAD")
    assert _graph(tmp_path)["built_at_commit"].startswith(r["head_commit"])
    assert [c["node"] for c in r["changed"]] == ["helper()"]
    deps = {d["node"] for d in r["dependents"]["rows"]}
    assert {"compute()", "handle()"} <= deps


def test_report_builds_the_graph_it_lacks_and_reads_the_sample_application(tmp_path, monkeypatch):
    """With no graph, `graphlore report` builds one with the native engine, then
    reads the whole repository off it: on the storefront sample, the import
    cycle, the broken layer rule, the table two services share with no call
    between them, and the routes nothing in the graph requests."""
    from graphlore import audit_report

    sample = Path(__file__).resolve().parent.parent / "examples" / "storefront"
    for name in ("api", "web", "worker", "docs", ".graphlore-layers.json", ".gitignore"):
        source = sample / name
        if source.is_dir():
            shutil.copytree(source, tmp_path / name,
                            ignore=shutil.ignore_patterns("__pycache__"))
        else:
            shutil.copy(source, tmp_path / name)
    for args in (("init", "-q"), ("config", "user.email", "t@example.com"),
                 ("config", "user.name", "Test"), ("add", "."), ("commit", "-qm", "base")):
        subprocess.run(["git", *args], cwd=tmp_path, check=True, capture_output=True)
    monkeypatch.setattr(server.config, "PROJECT_DIR", tmp_path)
    monkeypatch.setenv("GRAPHLORE_ENGINE", "native")
    monkeypatch.setenv("GRAPHLORE_OFFLINE", "1")
    server._GRAPH_CACHE.clear()
    server._SPAN_CACHE.clear()

    out = tmp_path / "audit.json"
    assert audit_report.run(fmt="json", output=str(out)) == 0
    r = json.loads(out.read_text(encoding="utf-8"))
    assert _graph(tmp_path)["built_at_commit"].startswith(r["commit"])
    assert not (tmp_path / "graphlore-out" / "graph.html").exists()   # a report reads no page
    assert r["notes"] == []
    assert [x["language"] for x in r["summary"]["languages"]] == ["python", "typescript", "go"]

    found = {f["kind"]: f for f in r["findings"]}
    assert [f["severity"] for f in r["findings"]][:2] == ["high", "high"]
    assert found["runtime_import_cycle"]["count"] == 1
    assert found["layer_violation"]["evidence"][0].startswith("api/routes/health.py:L6 imports ")
    assert any(e.startswith("table orders: ") for e in found["hidden_shared_state"]["evidence"])
    assert found["unrequested_route"]["count"] == 2
    assert {(x["method"], x["pattern"]) for x in r["apis"]["unrequested"]["rows"]} == {
        ("PUT", "/api/v1/products/{sku}/price"), ("GET", "/healthz")}
    assert r["apis"]["routes"]["total"] == 8 and r["apis"]["routes"]["clients_in_graph"]
    # one commit of history says nothing of what changes together, and the report says so
    assert {x["title"] for x in r["not_checked"]} == {
        "Shared state that changes together unseen", "Files that change together with no link"}
    assert r["health"]["compiler_index"] == {}

    page = audit_report.render_html(r)
    assert "No compiler index (SCIP) of the project was read" in page
    assert "<script" not in page


def test_a_workspace_of_two_repositories_builds_as_one_graph(tmp_path, monkeypatch):
    """A folder of git repositories: each repository's commit in the header, a
    request to a host the workspace file gives a repository linked to its route,
    and freshness answered per repository."""
    files = {
        "web/client.py": ("import httpx\n\n\ndef list_users():\n"
                          "    return httpx.get(\"https://api.internal/users\")\n"),
        "api/app.py": ("from fastapi import FastAPI\n\napp = FastAPI()\n\n\n"
                       "@app.get(\"/users\")\ndef users():\n    return []\n"),
        ".graphlore-workspace.json": json.dumps(
            {"repos": {"web": {}, "api": {"hosts": ["api.internal"]}}}),
    }
    for rel, text in files.items():
        (tmp_path / rel).parent.mkdir(parents=True, exist_ok=True)
        (tmp_path / rel).write_text(text, encoding="utf-8")
    for repo in ("web", "api"):
        def git(*args, repo=repo):
            subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.com",
                            *args], cwd=tmp_path / repo, check=True, capture_output=True)
        git("init", "-q")
        git("add", ".")
        git("commit", "-qm", "one")
    monkeypatch.setattr(server.config, "PROJECT_DIR", tmp_path)
    monkeypatch.setenv("GRAPHLORE_ENGINE", "native")
    server._GRAPH_CACHE.clear()
    assert not server.graphlore_build(".").startswith("ERROR")
    g = _graph(tmp_path)
    assert set(g["graph"]["repos"]) == {"api", "web"}
    assert "built_at_commit" not in g
    calls = [(e["source"], e["target"]) for e in g["links"] if e["relation"] == "http_calls"]
    assert calls == [("web_client_list_users", "route_api_get_users")]
    fresh = json.loads(server.graphlore_freshness(as_json=True))
    assert fresh["workspace"] and fresh["recommended_action"] == "fresh", fresh
    o = json.loads(server.graphlore_overview(as_json=True))
    assert o["workspace"]["cross_repo_edges"].get("http_calls") == 1


def test_a_scip_index_of_the_project_checks_the_native_graph(tmp_path, monkeypatch):
    """scip-python's index of a small project, read with graphlore's own reader:
    every edge it has an answer for is confirmed, none contradicted."""
    indexer = shutil.which("scip-python")
    if indexer is None:
        pytest.skip("scip-python is not installed (npm install -g @sourcegraph/scip-python)")
    files = {
        "pkg/__init__.py": "",
        "pkg/store.py": ("class Store:\n    def save(self, x):\n        return x\n\n\n"
                         "def make():\n    return Store()\n"),
        "pkg/app.py": ("from pkg.store import make\n\n\ndef run(x):\n    s = make()\n"
                       "    return s.save(x)\n"),
    }
    for rel, text in files.items():
        (tmp_path / rel).parent.mkdir(parents=True, exist_ok=True)
        (tmp_path / rel).write_text(text, encoding="utf-8")
    # scip-python asks git for the project's version
    for args in (["init", "-q"], ["add", "-A"], ["commit", "-qm", "one"]):
        subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.com", *args],
                       cwd=tmp_path, check=True, capture_output=True)
    done = subprocess.run([indexer, "index", ".", "--project-name", "demo", "--output",
                           "index.scip"], cwd=tmp_path, capture_output=True, text=True)
    if done.returncode != 0:
        pytest.skip(f"scip-python failed: {done.stderr[-300:]}")
    monkeypatch.setattr(server.config, "PROJECT_DIR", tmp_path)
    monkeypatch.setenv("GRAPHLORE_ENGINE", "native")
    monkeypatch.delenv("GRAPHLORE_SCIP", raising=False)
    server._GRAPH_CACHE.clear()
    assert not server.graphlore_build(".").startswith("ERROR")
    imp = json.loads(server.graphlore_impact("save", direction="dependents", as_json=True))
    p = imp["resolved_edges"]["precision"]
    assert p["tools"] == ["scip-python"] and p["confirmed"] >= 3 and p["contradicted"] == 0


def test_the_storefront_tour_finds_what_it_says(tmp_path):
    """examples/storefront/tour.py builds the sample application and checks each
    step's reply for what the step claims: it exits 1 when one no longer holds."""
    root = Path(__file__).parent.parent
    tour = root / "examples" / "storefront" / "tour.py"
    env = {**os.environ, "PYTHONPATH": str(root / "src")}
    for name in ("GRAPHLORE_PROJECT_DIR", "GRAPHLORE_TOOLSET", "GRAPHLORE_ENGINE"):
        env.pop(name, None)
    done = subprocess.run(
        [sys.executable, str(tour), "--workdir", str(tmp_path / "storefront"),
         "--markdown", str(tmp_path / "TOUR.md")],
        capture_output=True, text=True, env=env)
    assert done.returncode == 0, done.stderr
    written = (tmp_path / "TOUR.md").read_text(encoding="utf-8")
    assert "Exit code **1**" in written          # the pull request fails its gates
    assert str(tmp_path) not in written          # nothing of the machine in the report
    assert server.viz.is_ours(tmp_path / "storefront" / "graphlore-out" / "graph.html")
    # the page a reader sees was written by this script
    committed = (tour.parent / "TOUR.md").read_text(encoding="utf-8")
    assert [line for line in committed.splitlines() if line.startswith("## ")] == [
        line for line in written.splitlines() if line.startswith("## ")]


def test_package_apis_leave_out_the_storefront_worker_s_own_go_packages(tmp_path, monkeypatch):
    """The sample's Go worker imports its own packages by their module path,
    which `worker/go.mod` gives and no `go.mod` at the root: they are the
    project's, and what it really depends on is still listed."""
    root = tmp_path / "storefront"
    shutil.copytree(FIXTURES.parent.parent / "examples" / "storefront", root,
                    ignore=shutil.ignore_patterns("graphlore-out"))
    monkeypatch.setattr(server.config, "PROJECT_DIR", root)
    monkeypatch.setenv("GRAPHLORE_ENGINE", "native")
    server._GRAPH_CACHE.clear()
    server._API_CACHE.clear()
    assert server.graphlore_build(".").startswith("native engine")
    data = json.loads(server.graphlore_package_apis(limit=1000, as_json=True))
    listed = {p["package"]: p for p in data["packages"]}
    own = {"example.com/storefront/worker/store", "example.com/storefront/worker/fulfillment"}
    assert not [p for p in listed if p.startswith("example.com/")]
    assert own | {"api"} == set(data["first_party_skipped"])
    assert {"fastapi", "pytest", "net/http", "database/sql", "sqlite3"} <= set(listed)
    assert listed["net/http"]["stdlib"] and "stdlib" not in listed["fastapi"]
    refused = json.loads(server.graphlore_package_apis(
        package="example.com/storefront/worker/store", as_json=True))
    assert refused["code"] == "first_party"


def test_a_c_prototype_is_judged_by_its_definition(tmp_path, monkeypatch):
    """nginx: a function with a prototype in its header resolved to the
    prototype by name (no edge but `contains`), and the prototype was listed as
    unreferenced and as a second definition of its name."""
    root = tmp_path / "proj"
    root.mkdir()
    (root / "twice.h").write_text("int twice(int x);\nint orphan(void);\n", encoding="utf-8")
    (root / "twice.c").write_text(
        "#include \"twice.h\"\nstatic int helper(int x);\n\n"
        "int twice(int x) {\n    return helper(x) * 2;\n}\n\n"
        "static int helper(int x) {\n    return x;\n}\n", encoding="utf-8")
    (root / "main.c").write_text(
        "#include \"twice.h\"\nint run(void) {\n    return twice(1);\n}\n", encoding="utf-8")
    monkeypatch.setattr(server.config, "PROJECT_DIR", root)
    monkeypatch.setenv("GRAPHLORE_ENGINE", "native")
    server._GRAPH_CACHE.clear()
    assert server.graphlore_build(".").startswith("native engine")
    declared = {n["id"] for n in _graph(root)["nodes"] if n.get("declaration")}
    assert declared == {"twice_h_twice", "twice_h_orphan", "twice_c_helper"}
    impact = json.loads(server.graphlore_impact("twice", as_json=True))
    assert impact["matched"]["using"] == "twice_c_twice"
    assert "run()" in {r["node"] for r in impact["impacted"]}
    rows = json.loads(server.graphlore_unreferenced(as_json=True))["unreferenced"]
    assert {(r["node"], r["file"]) for r in rows} == {("run()", "main.c"), ("orphan()", "twice.h")}
    assert json.loads(server.graphlore_same_names(as_json=True))["names"] == []


def test_package_apis_read_a_rust_file_with_its_crates_default_features(tmp_path, monkeypatch):
    """A Rust file's imports under `#[cfg(feature = …)]` count when its crate's
    `default` turns the feature on, as a build reads them, and not otherwise."""
    from graphlore import apis

    monkeypatch.setattr(server.config, "PROJECT_DIR", tmp_path)
    manifest = ('[package]\nname = "demo"\nversion = "0.1.0"\nedition = "2021"\n\n'
                '[features]\ndefault = [{on}]\njson = []\n')
    (tmp_path / "src").mkdir()
    (tmp_path / "Cargo.toml").write_text(manifest.format(on='"json"'), encoding="utf-8")
    (tmp_path / "src" / "lib.rs").write_text(
        '#[cfg(feature = "json")]\nuse serde_json::Value;\n\n'
        '#[cfg(feature = "json")]\n'
        'pub fn parse(s: &str) -> Value { serde_json::from_str(s).unwrap() }\n',
        encoding="utf-8")
    assert graphlore_engine.default_features(manifest.format(on='"json"')) == ["default", "json"]
    packages, _symbols, _paths = apis._api_uses_for_file("src/lib.rs")
    assert "serde_json" in packages
    # the default list changed: the file is read again with every feature off
    cargo = tmp_path / "Cargo.toml"
    cargo.write_text(manifest.format(on=""), encoding="utf-8")
    stat = cargo.stat()
    os.utime(cargo, (stat.st_atime, stat.st_mtime + 5))
    packages, _symbols, _paths = apis._api_uses_for_file("src/lib.rs")
    assert "serde_json" not in packages


def test_load_json_reads_what_json_loads_reads(tmp_path):
    """graph.json read by the engine a piece at a time is the object
    `json.loads` makes of it: key order, a repeated key, numbers, escapes."""
    if not hasattr(graphlore_engine, "load_json"):
        pytest.skip("engine before 0.5.85")
    texts = [
        (FIXTURES / "graph.json").read_text(encoding="utf-8"),
        '{"b": 1, "a": [1, -2, 2.5, 0.1, 1e-07, 1e300, 5e-324, 18446744073709551615,'
        ' -9223372036854775808, 0.30000000000000004, 2.2250738585072014e-308],'
        ' "c": {"d": null, "e": true, "f": false, "g": [], "h": {}},'
        ' "s": "\\u015f\\u00e7 \\ud83d\\ude00 \\"q\\" \\\\ \\n", "t": "şç", "b": 3}',
        '{"deep": ' + "[" * 100 + "]" * 100 + "}",
    ]
    for i, text in enumerate(texts):
        path = tmp_path / f"{i}.json"
        path.write_text(text, encoding="utf-8")
        got, want = graphlore_engine.load_json(str(path)), json.loads(text)
        assert got == want and json.dumps(got) == json.dumps(want)
        assert server.engine.load_json(path) == want
    for bad in ('{"a":', '{"a": 1} x', '{"a": NaN}', ""):
        path = tmp_path / "bad.json"
        path.write_text(bad, encoding="utf-8")
        with pytest.raises(ValueError):
            graphlore_engine.load_json(str(path))
        assert server.engine.load_json(path) is None     # the caller reads it itself
    assert server.engine.load_json(tmp_path / "missing.json") is None


def test_the_graph_is_loaded_by_the_engine_and_its_errors_stay(project, monkeypatch):
    if not hasattr(graphlore_engine, "load_json"):
        pytest.skip("engine before 0.5.85")
    gp = project / "graphlore-out" / "graph.json"
    read = []
    real = graphlore_engine.load_json
    monkeypatch.setattr(graphlore_engine, "load_json", lambda p: read.append(p) or real(p))
    server._GRAPH_CACHE.clear()
    graph = server._load_graph()
    assert read == [str(gp)]
    assert graph == json.loads(gp.read_text(encoding="utf-8"))
    for text, error in (("{not json", "ERROR: failed to parse graph.json: "),
                        ("[1, 2]", "ERROR: graph.json must be a JSON object, not list")):
        gp.write_text(text, encoding="utf-8")
        server._GRAPH_CACHE.clear()
        assert server._load_graph().startswith(error)


def _random_graphs():
    """Seeded random directed graphs: dense and sparse, with repeated edges,
    self-edges, nodes only ever named as a target, and ids out of sorted order."""
    import random
    for seed in range(30):
        rnd = random.Random(seed)
        n = rnd.choice([1, 2, 5, 12, 40, 120])
        ids = [f"n{rnd.randrange(10**6)}_{i}" for i in range(n)]
        rnd.shuffle(ids)
        extra = [f"ext{i}" for i in range(rnd.randrange(3))]
        succ = {}
        for nid in ids:
            k = rnd.choice([0, 1, 2, 3, 6]) if seed % 3 else rnd.randrange(n + 1)
            succ[nid] = [rnd.choice(ids + extra) for _ in range(k)]
        yield seed, ids, succ


def _bits(scores):
    import struct
    return [(k, struct.pack("<d", v)) for k, v in scores.items()]


def test_native_graph_algorithms_match_the_python_ones(monkeypatch):
    """Each port in engine/src/algo.rs gives the Python body's answer: the same
    keys in the same order, and floats equal bit for bit. (A root that is
    also a key, and targets that are no key, are numbered once.)"""
    if not hasattr(graphlore_engine, "dominators"):
        pytest.skip("engine before 0.5.85")
    from graphlore import algorithms

    def both(fn, *args):
        monkeypatch.setattr(algorithms, "_NATIVE", True)
        native = fn(*args)
        monkeypatch.setattr(algorithms, "_NATIVE", False)
        return native, fn(*args)

    fixture = json.loads((FIXTURES / "graph.json").read_text(encoding="utf-8"))
    fixture_ids = [n["id"] for n in fixture["nodes"]]
    fixture_succ = {nid: [] for nid in fixture_ids}
    for e in fixture.get("links", fixture.get("edges", [])):
        fixture_succ.setdefault(e["source"], []).append(e["target"])
    cases = [*_random_graphs(), ("fixture", fixture_ids, fixture_succ)]
    for name in ("pagerank", "betweenness", "dominators"):
        assert algorithms._native(name) is not None          # the ports do run
    for seed, ids, succ in cases:
        nat, py = both(algorithms.pagerank, ids, succ)
        assert _bits(nat) == _bits(py), seed
        for samples in (0, 3):
            nat, py = both(algorithms.betweenness, ids, succ, samples)
            assert nat[1:] == py[1:] and _bits(nat.scores) == _bits(py.scores), seed
        for root in ids[:3]:
            nat, py = both(algorithms.dominators, root, succ)
            assert list(nat.items()) == list(py.items()), seed


def test_native_betweenness_leaves_huge_path_counts_to_python(monkeypatch):
    """Past 2^53 shortest paths a float cannot hold the count exactly: the
    engine says so and the Python body, with its exact integers, answers."""
    if not hasattr(graphlore_engine, "betweenness"):
        pytest.skip("engine before 0.5.85")
    from graphlore import algorithms
    # 60 diamonds in a row: 2^60 shortest paths from the first node to the last
    ids, succ = ["s0"], {}
    for i in range(60):
        succ[f"s{i}"] = [f"a{i}", f"b{i}"]
        succ[f"a{i}"] = succ[f"b{i}"] = [f"s{i + 1}"]
        ids += [f"a{i}", f"b{i}", f"s{i + 1}"]
    out = [[ids.index(v) for v in succ.get(nid, ())] for nid in ids]
    assert graphlore_engine.betweenness(out, [0]) is None
    got = algorithms.betweenness(ids, succ)
    monkeypatch.setattr(algorithms, "_NATIVE", False)
    assert got == algorithms.betweenness(ids, succ)
    with pytest.raises(ValueError):
        graphlore_engine.pagerank([[5]], 0.85, 1e-10, 10)


_STORE_QUERIES = [
    "acquire", "Fixed.acquire", "cart total", "how is an item added to the cart",
    "push pop stack", "create dto", "handler for the order request", "store",
    "fn acquire(&self) -> i32", "def handle(request):", "readme",
]


def _index_answers(idx, search):
    """Everything a reader of the index sees: hits with their scores, the
    related chunks to four places, the hit of each chunk's span and info()."""
    def row(h):
        c = h.chunk
        return (c.file_path, c.start_line, c.end_line, c.def_line, c.qualname, c.kind)
    out = {"info": {k: v for k, v in idx.info().items() if k != "kernel"},
           "chunks": sorted(row(search.Hit(c, 0.0)) for c in idx.chunks.values())}
    for q in _STORE_QUERIES:
        out[q] = [(row(h), h.score) for h in idx.search(q, top_k=10)]
    for c in sorted(idx.chunks.values(), key=lambda c: (c.file_path, c.start_line, c.end_line)):
        hit = idx.hit_for_span(c.file_path, c.start_line, c.end_line)
        out[("span", row(search.Hit(c, 0.0)))] = hit and row(hit)
        out[("related", row(search.Hit(c, 0.0)))] = [
            (row(h), round(h.score, 4)) for h in idx.find_related(search.Hit(c, 0.0), top_k=5)]
    return out


def _both_indexes(root, monkeypatch, nodes, edges):
    from graphlore import search
    monkeypatch.setenv("GRAPHLORE_SEARCH_KERNEL", "python")
    ref = search.CodeIndex(str(root), "off")
    ref.refresh(nodes, edges)
    monkeypatch.delenv("GRAPHLORE_SEARCH_KERNEL")
    eng = search.CodeIndex(str(root), "off")
    eng.refresh(nodes, edges)
    assert isinstance(ref.store, search._PyStore)
    assert type(eng.store).__name__ == "SearchStore"
    return ref, eng


@pytest.mark.parametrize("cap", [None, 9])
def test_the_engines_search_store_answers_as_the_reference(native, monkeypatch, cap):
    """The index built on the engine's store answers every query, related
    chunk and span as the one on `_PyStore`, also after a file changes, and
    with a cap that stops the index part way (and batches of two files)."""
    from graphlore import search
    assert server.graphlore_build(".").startswith("native engine ")
    if cap is not None:
        monkeypatch.setattr(search, "_SEARCH_MAX_CHUNKS", cap)
        monkeypatch.setattr(search, "_ADD_BATCH", 2)
    graph = server._load_graph()
    nodes, edges = server._nodes_edges(graph)
    ref, eng = _both_indexes(native, monkeypatch, nodes, edges)
    assert _index_answers(ref, search) == _index_answers(eng, search)
    assert bool(ref.capped) == (cap is not None)

    cart = native / "lib" / "shop" / "cart.rb"
    cart.write_text(cart.read_text(encoding="utf-8")
                    + "\nclass Basket\n  def total_with_tax(rate)\n    total * rate\n  end\nend\n",
                    encoding="utf-8")
    (native / "svc" / "store.py").unlink()
    for idx in (ref, eng):
        idx.refresh(nodes, edges)
    assert _index_answers(ref, search) == _index_answers(eng, search)


def test_a_path_that_is_not_utf8_leaves_the_index_to_the_reference(native, monkeypatch):
    """The engine's store holds UTF-8 only: a file name with a byte that is not
    (read with surrogateescape) sends the whole index back to `_PyStore`."""
    from graphlore import search
    assert server.graphlore_build(".").startswith("native engine ")
    os.makedirs(os.fsencode(native / "svc"), exist_ok=True)
    with open(os.fsencode(native / "svc") + b"/odd\xff.py", "wb") as f:
        f.write(b"def odd_helper(x):\n    return x * 2\n")
    graph = server._load_graph()
    nodes, edges = server._nodes_edges(graph)
    monkeypatch.setenv("GRAPHLORE_SEARCH_KERNEL", "python")
    ref = search.CodeIndex(str(native), "off")
    ref.refresh(nodes, edges)
    monkeypatch.delenv("GRAPHLORE_SEARCH_KERNEL")
    eng = search.CodeIndex(str(native), "off")
    eng.refresh(nodes, edges)
    assert isinstance(eng.store, search._PyStore)
    assert any("\udcff" in c.file_path for c in eng.chunks.values())
    assert _index_answers(ref, search) == _index_answers(eng, search)


def test_native_concurrency_reaches_the_race_candidates(tmp_path, monkeypatch):
    """A Go package variable written in a goroutine and under a lock elsewhere is a
    candidate; one written under its mutex everywhere, or declared with a type that
    synchronizes itself, is not. The engine writes the keys the tool reads."""
    files = {
        "go.mod": "module example.com/app\n\ngo 1.22\n",
        "main.go": (
            "package main\n\nimport (\n\t\"sync\"\n\t\"sync/atomic\"\n)\n\n"
            "var hits int\nvar safe int\nvar ops atomic.Int64\nvar mu sync.Mutex\n\n"
            "func worker() {\n\thits++\n\tops.Add(1)\n}\n\n"
            "func run() {\n\tgo worker()\n"
            "\tgo func() {\n\t\tmu.Lock()\n\t\tsafe++\n\t\tmu.Unlock()\n\t}()\n"
            "\tmu.Lock()\n\thits = 0\n\tsafe = 0\n\tmu.Unlock()\n}\n"),
    }
    for rel, text in files.items():
        (tmp_path / rel).write_text(text, encoding="utf-8")
    monkeypatch.setattr(server.config, "PROJECT_DIR", tmp_path)
    monkeypatch.setenv("GRAPHLORE_ENGINE", "native")
    server._GRAPH_CACHE.clear()
    server.graphlore_build(".")
    graph = _graph(tmp_path)
    label = {n["id"]: n["label"] for n in graph["nodes"]}
    spawns = {(label[e["source"]], label[e["target"]], e["context"])
              for e in graph["links"] if e["relation"] == "spawns"}
    assert spawns == {("run()", "worker()", "goroutine")}
    assert {n["label"]: n.get("sync") for n in graph["nodes"]
            if n["label"] in ("ops", "mu", "hits")} == {
        "ops": "atomic", "mu": "mutex", "hits": None}

    got = json.loads(server.graphlore_race_candidates(as_json=True))
    assert [c["state"] for c in got["candidates"]] == ["hits"]
    (hits,) = got["candidates"]
    sites = {(s["node"], s["access"]): s for s in hits["sites"]}
    assert sites[("worker()", "writes")]["concurrent"] == "goroutine"
    assert sites[("worker()", "writes")]["via"]["by"] == "run()"
    assert sites[("run()", "writes")]["locked"] is True
    assert got["left_out"] == {"all_locked": 1}
    # where what worker() writes goes, on the real build
    flow = json.loads(server.graphlore_impact("worker", relations="dataflow", as_json=True))
    hits_row = next(r for r in flow["impacted"] if r["node"] == "hits")
    assert hits_row["relation"] == "written_by" and hits_row["access"] == "augmented"
    # the spawn is no dependency of its own: the call beside it is
    assert "spawns" in server._NON_DEPENDENCY_RELATIONS
