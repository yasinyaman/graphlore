//! Edge goldens: a two- or three-file project per language, built for real,
//! and the import / call / base edges its source proves.

use std::collections::BTreeSet;
use std::path::PathBuf;

use graphlore_engine::{build_graph, BuildOptions};
use serde_json::Value;

fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("graphlore-edges-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (rel, src) in files {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, src).unwrap();
    }
    dir
}

/// `(source label, relation, target label)` of every non-containment edge.
fn edges(name: &str, files: &[(&str, &str)]) -> BTreeSet<(String, String, String)> {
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
    g["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| {
            !matches!(e["relation"].as_str(), Some("contains" | "method" | "case_of" | "defines"))
        })
        .map(|e: &Value| {
            (
                label(e["source"].as_str().unwrap()),
                e["relation"].as_str().unwrap().to_string(),
                label(e["target"].as_str().unwrap()),
            )
        })
        .collect()
}

#[track_caller]
fn has(got: &BTreeSet<(String, String, String)>, want: &[(&str, &str, &str)]) {
    for (s, r, t) in want {
        assert!(
            got.contains(&(s.to_string(), r.to_string(), t.to_string())),
            "missing {s} -{r}-> {t} in {got:#?}"
        );
    }
}

#[test]
fn python() {
    let got = edges("py", &[
        ("pkg/__init__.py", ""),
        ("pkg/base.py", "class Base:\n    def run(self):\n        return self.step()\n\n    def step(self):\n        return 1\n"),
        ("pkg/app.py", "from pkg.base import Base\nimport json\n\n\nclass App(Base):\n    def go(self):\n        return self.run() + json.dumps(1)\n"),
    ]);
    has(
        &got,
        &[
            ("app.py", "imports_from", "base.py"),
            ("app.py", "imports", "Base"),
            ("app.py", "imports", "json"),
            ("App", "inherits", "Base"),
            (".go()", "calls", ".run()"),
            (".run()", "calls", ".step()"),
            (".go()", "calls", "json"),
        ],
    );
}

#[test]
fn typescript() {
    let got = edges("ts", &[
        ("src/dto/index.ts", "export * from './create';\n"),
        ("src/dto/create.ts", "export class CreateDto {\n  describe(): string { return 'x'; }\n}\n"),
        ("src/app.ts", "import { CreateDto } from './dto';\nimport express from 'express';\n\nexport function app(): CreateDto {\n  const d = new CreateDto();\n  d.describe();\n  return d;\n}\n"),
    ]);
    has(
        &got,
        &[
            ("app.ts", "imports_from", "index.ts"),
            ("app.ts", "imports", "CreateDto"),
            ("app.ts", "imports_from", "express"),
            ("index.ts", "re_exports", "create.ts"),
            ("app()", "calls", "CreateDto"),
            ("app()", "calls", ".describe()"),
            ("app()", "references", "CreateDto"),
        ],
    );
}

#[test]
fn go() {
    let got = edges("go", &[
        ("go.mod", "module example.com/m\n"),
        ("store/store.go", "package store\n\ntype Store struct{}\n\nfunc New() *Store { return &Store{} }\n\nfunc (s *Store) Get(k string) string { return k }\n"),
        ("main.go", "package main\n\nimport \"example.com/m/store\"\n\nfunc main() {\n\ts := store.New()\n\ts.Get(\"a\")\n}\n"),
    ]);
    has(
        &got,
        &[
            ("main.go", "imports_from", "store.go"),
            ("main()", "calls", "New()"),
            ("main()", "calls", ".Get()"),
            ("New()", "calls", "Store"),
        ],
    );
}

#[test]
fn java() {
    let got = edges("java", &[
        ("src/a/Repo.java", "package a;\npublic interface Repo { int find(); }\n"),
        ("src/a/Db.java", "package a;\npublic class Db implements Repo { public int find() { return 1; } }\n"),
        ("src/b/Svc.java", "package b;\nimport a.Repo;\nimport a.Db;\npublic class Svc {\n  private Repo repo = new Db();\n  int run() { return repo.find(); }\n}\n"),
    ]);
    has(
        &got,
        &[
            ("Svc.java", "imports", "Repo"),
            ("Db", "implements", "Repo"),
            (".run()", "calls", ".find()"),
            ("Svc", "calls", "Db"),
        ],
    );
}

#[test]
fn csharp() {
    let got = edges("cs", &[
        ("Models/Item.cs", "namespace Shop.Models;\npublic class Item { public int Price() { return 1; } }\n"),
        ("Svc.cs", "using Shop.Models;\nnamespace Shop;\npublic class Svc : IDisposable {\n  public Item Item { get; set; }\n  public int Total() { return Item.Price(); }\n  public void Dispose() {}\n}\n"),
    ]);
    has(
        &got,
        &[
            ("Svc.cs", "imports", "Item.cs"),
            ("Svc", "implements", "IDisposable"),
            (".Total()", "calls", ".Price()"),
            ("Svc", "references", "Item"),
        ],
    );
}

#[test]
fn rust() {
    let got = edges("rs", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\n"),
        ("src/lib.rs", "pub mod pool;\nuse crate::pool::Pool;\n\npub fn run() -> i32 {\n    let p = Pool::new();\n    p.acquire()\n}\n"),
        ("src/pool.rs", "pub trait Acquire { fn acquire(&self) -> i32; }\npub struct Pool;\nimpl Pool {\n    pub fn new() -> Self { Pool }\n}\nimpl Acquire for Pool {\n    fn acquire(&self) -> i32 { 1 }\n}\n"),
    ]);
    has(
        &got,
        &[
            ("lib.rs", "imports_from", "Pool"),
            ("run()", "calls", ".new()"),
            ("Pool", "implements", "Acquire"),
        ],
    );
}

#[test]
fn php() {
    let got = edges("php", &[
        ("src/Base.php", "<?php\nnamespace Shop;\nabstract class Base { public function boot(): void {} }\n"),
        ("src/Cart.php", "<?php\nnamespace Shop;\nuse Psr\\Log\\LoggerInterface;\nclass Cart extends Base {\n  public function add(LoggerInterface $log): void { $this->boot(); }\n}\n"),
    ]);
    has(
        &got,
        &[
            ("Cart", "inherits", "Base"),
            (".add()", "calls", ".boot()"),
            ("Cart.php", "imports", "Psr\\Log\\LoggerInterface"),
        ],
    );
}

#[test]
fn ruby() {
    let got = edges("rb", &[
        ("lib/shop/base.rb", "module Shop\n  class Base\n    def boot\n      1\n    end\n  end\nend\n"),
        ("lib/shop/cart.rb", "require_relative 'base'\nmodule Shop\n  class Cart < Base\n    include Enumerable\n    def add\n      boot\n      Line.new\n    end\n  end\n  class Line\n  end\nend\n"),
    ]);
    has(
        &got,
        &[
            ("cart.rb", "imports", "base.rb"),
            ("Cart", "inherits", "Base"),
            ("Cart", "mixes_in", "Enumerable"),
            (".add()", "calls", ".boot()"),
            (".add()", "calls", "Line"),
        ],
    );
}

#[test]
fn swift() {
    let got = edges("swift", &[
        ("Package.swift", "let package = Package(name: \"Kit\", targets: [.target(name: \"Kit\")])\n"),
        ("Sources/Kit/Session.swift", "public protocol Retrier { func retry() }\npublic class Session: Retrier {\n  public func retry() {}\n  func start() { self.retry() }\n}\n"),
        ("Sources/Kit/Use.swift", "import Foundation\nfunc make() -> Session {\n  let s = Session()\n  s.start()\n  return s\n}\n"),
    ]);
    has(
        &got,
        &[
            ("Session", "implements", "Retrier"),
            (".start()", "calls", ".retry()"),
            ("make()", "calls", "Session"),
            ("make()", "calls", ".start()"),
            ("Use.swift", "imports", "Foundation"),
        ],
    );
}

#[test]
fn c_and_cpp() {
    let got = edges("c", &[
        ("include/util.h", "int helper(int x);\n"),
        ("src/util.c", "#include \"util.h\"\nint helper(int x) { return x; }\n"),
        ("src/main.c", "#include \"../include/util.h\"\n#include <stdio.h>\nint main(void) { return helper(1); }\n"),
        ("src/shape.cpp", "class Shape { public: virtual int area(); };\nclass Square : public Shape { public: int area() override { return 1; } int twice() { return area() * 2; } };\n"),
    ]);
    has(
        &got,
        &[
            ("main.c", "imports", "util.h"),
            ("main.c", "imports", "stdio.h"),
            ("main()", "calls", "helper()"),
            ("Square", "inherits", "Shape"),
            (".twice()", "calls", ".area()"),
        ],
    );
    // the call lands on the definition, not the prototype
    let dir = project(
        "c2",
        &[
            ("util.h", "int helper(int x);\n"),
            ("util.c", "#include \"util.h\"\nint helper(int x) { return x; }\n"),
            ("main.c", "#include \"util.h\"\nint main(void) { return helper(1); }\n"),
        ],
    );
    let (g, _) = build_graph(&BuildOptions::new(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let call = g["links"].as_array().unwrap().iter().find(|e| e["relation"] == "calls").unwrap();
    assert_eq!(call["target"], "util_c_helper");
}

#[test]
fn kotlin_and_scala() {
    let got = edges("jvm", &[
        ("src/a/Repo.kt", "package a\ninterface Repo { fun find(): Int }\nclass Db : Repo { override fun find(): Int = 1 }\n"),
        ("src/b/Svc.kt", "package b\nimport a.Repo\nclass Svc(private val repo: Repo) { fun run(): Int = repo.find() }\n"),
        ("src/c/Model.scala", "package c\ntrait Named { def name: String }\nclass Item extends Named { def name = \"x\" }\n"),
    ]);
    has(
        &got,
        &[
            ("Db", "implements", "Repo"),
            ("Svc.kt", "imports", "Repo"),
            (".run()", "calls", ".find()"),
            ("Item", "inherits", "Named"),
        ],
    );
}

#[test]
fn lua_require_names_a_module_on_the_package_path() {
    // `require("a.b")` is `a/b.lua` or `a/b/init.lua` from a root of
    // `package.path`: the project's, or one such as `lua/`; a module the
    // project does not hold is its first segment, external; a computed name
    // is no import
    let got = edges("luareq", &[
        ("lua/app/util.lua", "local M = {}\nfunction M.add(a, b) return a + b end\nreturn M\n"),
        ("lua/app/init.lua", "return {}\n"),
        ("conf.lua", "return { debug = true }\n"),
        ("src/main.lua", "local util = require(\"app.util\")\nlocal app = require \"app\"\nlocal http = require(\"socket.http\")\nlocal conf, add = require(\"conf\"), require(\"app.util\").add\nlocal name = \"x\"\nlocal dyn = require(name)\n"),
        ("src/lazy.lua", "local function load()\n  return require(\"conf\")\nend\nreturn load\n"),
    ]);
    has(
        &got,
        &[
            ("main.lua", "imports", "util.lua"),
            ("main.lua", "imports", "init.lua"),
            ("main.lua", "imports", "conf.lua"),
            ("main.lua", "imports", "socket"),
            ("lazy.lua", "imports", "conf.lua"),
        ],
    );
    assert!(!got.iter().any(|(_, _, t)| t == "name" || t == "x"), "{got:#?}");
    // (one written in a function runs when it is called)
    let dir = project(
        "luaruns",
        &[
            ("conf.lua", "return {}\n"),
            ("lazy.lua", "local function load()\n  return require(\"conf\")\nend\nreturn load\n"),
        ],
    );
    let (g, _) = build_graph(&BuildOptions::new(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let runs: Vec<&str> = g["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["relation"] == "imports")
        .filter_map(|e| e["runs"].as_str())
        .collect();
    assert_eq!(runs, ["deferred"]);
}

#[test]
fn objective_c_imports_find_headers_and_frameworks() {
    // `#import "Cart.h"` is the header beside it, else the one whose path ends
    // so; `<Kit/Kit.h>` the project's own framework header when it has one,
    // else the framework `Kit`, external; `@import Kit;` the umbrella header
    // `Kit/Kit.h`, else the framework; `<Kit/X.h>` of a framework the
    // project holds a directory of is its `X.h`, wherever it is
    let got = edges("objcimp", &[
        ("Shop/Cart.h", "@interface Cart : NSObject\n@end\n"),
        ("Shop/Cart.m", "#import \"Cart.h\"\n#import \"Models/Item.h\"\n#import <Foundation/Foundation.h>\n@import UIKit.UIView;\n@implementation Cart\n@end\n"),
        ("Shop/Models/Item.h", "@interface Item : NSObject\n@end\n"),
        ("Pay/Pay.h", "#import <Pay/Card.h>\n@protocol Paying\n@end\n"),
        ("Pay/Card.h", "@interface Card : NSObject\n@end\n"),
        ("Pay/Core/Token.h", "@interface Token : NSObject\n@end\n"),
        ("App/use.m", "#import <Pay/Token.h>\n#import <Pay/None.h>\nvoid use(void) {}\n"),
        ("App/main.m", "@import Pay;\n#import \"Item.h\"\n#import \"Gone.h\"\nint main(void) { return 0; }\n"),
    ]);
    has(
        &got,
        &[
            ("Cart.m", "imports", "Cart.h"),
            ("Cart.m", "imports", "Item.h"),
            ("Cart.m", "imports", "Foundation"),
            ("Cart.m", "imports", "UIKit"),
            ("Pay.h", "imports", "Card.h"),
            ("main.m", "imports", "Pay.h"),
            ("main.m", "imports", "Item.h"),
            // (the project's own framework `Pay`: `<Pay/Token.h>` is its
            // `Token.h`, a header it does not have no package)
            ("use.m", "imports", "Token.h"),
        ],
    );
    assert!(!got.iter().any(|(s, _, t)| s == "use.m" && t == "Pay"), "{got:#?}");
    // (a quoted header the project does not hold names nothing)
    assert!(!got.iter().any(|(_, _, t)| t.contains("Gone")), "{got:#?}");
}

#[test]
fn objective_c_messages_properties_literals_and_subscripts() {
    // a message is a call of the receiver's method of its selector: a class
    // message of a class method, an instance message of an instance method;
    // dot syntax calls the property's accessors, named by `getter=`; a boxed
    // literal calls its class's factory; `c[0]` is `objectAtIndexedSubscript:`;
    // a class message no class method answers names nothing
    let got = edges("objcmsg", &[
        ("root.h", "__attribute__((objc_root_class))\n@interface Root\n+ (instancetype)alloc;\n- (instancetype)init;\n@end\n@interface NSNumber : Root\n+ (NSNumber *)numberWithInt:(int)v;\n@end\n"),
        ("cart.h", "#import \"root.h\"\n@interface Cart : Root\n@property (nonatomic, getter=isOpen) int open;\n+ (Cart *)shared;\n- (int)total;\n- (id)objectAtIndexedSubscript:(unsigned long)i;\n@end\n"),
        ("cart.m", "#import \"cart.h\"\n@implementation Cart\n+ (Cart *)shared { return [[self alloc] init]; }\n- (int)total { return 1; }\n- (int)isOpen { return 1; }\n- (void)setOpen:(int)v {}\n- (id)objectAtIndexedSubscript:(unsigned long)i { return self; }\n@end\n"),
        ("shop.m", "#import \"cart.h\"\nint run(void) {\n  Cart *c = [Cart shared];\n  c.open = 1;\n  id x = c[0];\n  NSNumber *n = @42;\n  return [c total] + c.open;\n}\nint wrong(void) { return [Cart total]; }\n"),
    ]);
    has(
        &got,
        &[
            ("run()", "calls", ".shared()"),
            ("run()", "calls", ".total()"),
            ("run()", "calls", ".isOpen()"),
            ("run()", "calls", ".setOpen:()"),
            ("run()", "calls", ".objectAtIndexedSubscript:()"),
            ("run()", "calls", ".numberWithInt:()"),
            (".shared()", "calls", ".alloc()"),
            (".shared()", "calls", ".init()"),
        ],
    );
    assert!(!got.iter().any(|(s, r, _)| s == "wrong()" && r == "calls"), "{got:#?}");
}

#[test]
fn elixir_calls_resolve_by_module_name_and_arity() {
    // a remote call is its module's function of that arity, the module
    // expanded by the alias in force; a local call the module's own
    // function, else the one an import in force brings in; a capture names
    // a function, a struct its module, `defdelegate` calls its target,
    // `@behaviour` and `defimpl` implement; a call of a variable (`f.(x)`)
    // names nothing
    let got = edges("excalls", &[
        ("store.ex", "defmodule Store.Shelf do\n  @callback fetch() :: any\n  def fetch, do: :s\n  def put(x), do: x\n  defp hidden(x), do: x\n  defstruct [:a]\nend\n"),
        ("util.ex", "defmodule Util do\n  def dup(x), do: [x, x]\n  def pad(x, n \\\\ 1), do: {x, n}\nend\n"),
        ("main.ex", "defmodule Main do\n  alias Store.Shelf\n  import Util, only: [dup: 1]\n  @behaviour Shelf\n  defdelegate deliver(x), to: Shelf, as: :put\n  def fetch, do: Shelf.fetch()\n  def run(x) do\n    x |> dup()\n    own(x)\n    f = &Shelf.put/1\n    f.(x)\n    %Shelf{}\n    Util.pad(x)\n  end\n  defp own(x), do: x\nend\n"),
    ]);
    has(
        &got,
        &[
            (".fetch()", "calls", ".fetch()"),
            (".run()", "calls", ".dup()"),
            (".run()", "calls", ".own()"),
            (".run()", "references", ".put()"),
            (".run()", "references", "Shelf"),
            (".run()", "calls", ".pad()"),
            (".deliver()", "calls", ".put()"),
            ("Main", "implements", "Shelf"),
        ],
    );
    assert!(!got.iter().any(|(_, _, t)| t == ".hidden()" || t == ".f()"), "{got:#?}");
}

#[test]
fn elixir_directives_name_the_module_defmodule_defines() {
    // `alias`, `import`, `require` and `use` name a module by its full name,
    // wherever it is defined: the edge goes to the module, the first segment
    // expanded by an alias in force or a module nested around; a module the
    // project does not hold is external, under its first segment
    let got = edges("exdir", &[
        ("lib/my_app/accounts.ex", "defmodule MyApp.Accounts do\n  def get(id), do: id\nend\n"),
        ("lib/my_app/accounts/user.ex", "defmodule MyApp.Accounts.User do\n  defstruct [:name]\nend\n"),
        ("lib/my_app/util.ex", "defmodule MyApp.Util do\n  def twice(x), do: x * 2\nend\n"),
        ("lib/my_app/repo.ex", "defmodule MyApp.Repo do\nend\n"),
        ("lib/outer.ex", "defmodule Outer do\n  defmodule Inner do\n    def hi, do: :hi\n  end\n  defmodule Inner.Deep do\n  end\n  alias Inner.Deep\nend\n"),
        ("lib/my_app/web.ex", "defmodule MyApp.Web do\n  alias MyApp.Accounts\n  alias Accounts.User, as: U\n  alias MyApp.{Repo, Gone}\n  import MyApp.Util, only: [twice: 1]\n  require Logger\n  use GenServer\n  import Ecto.Query\nend\n"),
    ]);
    has(
        &got,
        &[
            ("web.ex", "imports", "Accounts"),
            ("web.ex", "imports", "User"),
            ("web.ex", "imports", "Repo"),
            ("web.ex", "imports", ".twice()"),
            ("web.ex", "imports", "Logger"),
            ("web.ex", "imports", "GenServer"),
            ("web.ex", "imports", "Ecto"),
            ("outer.ex", "imports", "Deep"),
        ],
    );
    // (`MyApp.Gone` is under the project's own `MyApp`: unread, not external)
    assert!(!got.iter().any(|(_, _, t)| t == "MyApp" || t == "Gone"), "{got:#?}");
    // (an alias in a function is compiled with its module: no import of it
    // runs later)
    let dir = project(
        "exruns",
        &[("a.ex", "defmodule A do\n  def f do\n    alias B.C\n    C.g()\n  end\nend\n")],
    );
    let (g, _) = build_graph(&BuildOptions::new(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let runs: Vec<&str> = g["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["relation"] == "imports")
        .filter_map(|e| e["runs"].as_str())
        .collect();
    assert_eq!(runs, ["module-level"]);
}

#[test]
fn lua_calls_follow_its_scopes_and_the_tables_modules_return() {
    // `m.f()` / `m:f()` on what `require` returns: the table the module
    // binds and returns (`local M = {}`, `function M.f()`, `return M`), never
    // another module's of the name; a local definition is a name from its
    // declaration to the end of its block (§3.5), a `local f = function`
    // only past its statement; a loop's variables hide a global in its
    // body; a local holding a function is called through; `require("m")`
    // is called on as the module; `_G.f` is the global whatever local hides it
    let dir = project(
        "luacalls",
        &[
            ("m.lua", "local M = {}\nfunction M.run(self) end\nfunction M:start() end\nreturn M\n"),
            ("n.lua", "local N = {}\nfunction N.run(self) end\nfunction N:start() end\nreturn N\n"),
            ("b.lua", "local function build() end\nreturn build\n"),
            (
                "a.lua",
                "local m = require(\"m\")\nlocal make = require(\"b\")\n\
function helper() end\n\
local function early() helper() end\n\
local function helper() end\n\
local function go()\n  m:run()\n  m.start(m)\n  make()\nend\n\
local function scoped()\n  do\n    local function helper() end\n  end\n  helper()\n\
  local again = function() again() end\n\
  for _, helper in ipairs({}) do helper() end\n\
  local alias = early\n  alias()\nend\n\
local function chained() require(\"m\").run() end\n\
local function global() _G.helper() end\n",
            ),
        ],
    );
    let (g, _) = build_graph(&BuildOptions::new(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let name = |id: &str| {
        let n = g["nodes"].as_array().unwrap().iter().find(|n| n["id"] == id).unwrap();
        let q = n["qualname"].as_str().or(n["label"].as_str()).unwrap_or_default();
        format!("{}:{q}", n["source_file"].as_str().unwrap_or_default())
    };
    let got: BTreeSet<(String, String)> = g["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["relation"] == "calls")
        .map(|e| (name(e["source"].as_str().unwrap()), name(e["target"].as_str().unwrap())))
        .collect();
    let want = [
        ("a.lua:early", "a.lua:helper@3"),
        ("a.lua:go", "m.lua:M.run"),
        ("a.lua:go", "m.lua:M:start"),
        ("a.lua:go", "b.lua:build"),
        ("a.lua:scoped", "a.lua:helper@5"),
        ("a.lua:scoped", "a.lua:early"),
        ("a.lua:chained", "m.lua:M.run"),
        ("a.lua:global", "a.lua:helper@3"),
    ];
    let line = |id: &str| {
        let n = g["nodes"].as_array().unwrap().iter().find(|n| n["id"] == id).unwrap();
        n["source_location"].as_str().unwrap_or_default().trim_start_matches('L').to_string()
    };
    let located: BTreeSet<(String, String)> = g["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["relation"] == "calls")
        .map(|e| {
            let t = e["target"].as_str().unwrap();
            let target = name(t);
            let target = if target == "a.lua:helper" {
                format!("{target}@{}", line(t).split('-').next().unwrap_or_default())
            } else {
                target
            };
            (name(e["source"].as_str().unwrap()), target)
        })
        .collect();
    for (s, t) in want {
        assert!(
            located.contains(&(s.to_string(), t.to_string())),
            "missing {s} -> {t} in {got:#?}"
        );
    }
    // (another module's of the name; the block's own helper, out of its
    // block; the local itself, in its own initializer)
    assert!(!got.iter().any(|(_, t)| t.starts_with("n.lua:")), "{got:#?}");
    assert!(
        !got.iter().any(|(s, t)| s == "a.lua:scoped" && t == "a.lua:scoped.helper"),
        "{got:#?}"
    );
    assert!(
        !got.iter().any(|(s, t)| s == "a.lua:scoped.again" && t == "a.lua:scoped.again"),
        "{got:#?}"
    );
    assert!(!located.contains(&("a.lua:early".into(), "a.lua:helper@5".into())), "{got:#?}");
}

#[test]
fn lua_metatables_give_a_table_its_methods() {
    // `setmetatable(t, T)` is a T (§2.4 `__index`): a method called on it is
    // T's, through a base `setmetatable(Child, { __index = Base })` gives;
    // an operator is its metamethod (`a > b` is `b < a`), calling the table
    // its `__call`, each only where the operand's type says so
    let dir = project(
        "luameta",
        &[
            ("base.lua", "local Base = {}\nBase.__index = Base\nfunction Base:greet() end\nreturn Base\n"),
            (
                "child.lua",
                "local Base = require(\"base\")\nlocal Child = setmetatable({}, { __index = Base })\n\
Child.__index = Child\nfunction Child.new() return setmetatable({}, Child) end\n\
function Child.__lt(a, b) return true end\nfunction Child.__call(self) end\nreturn Child\n",
            ),
            ("other.lua", "local Other = {}\nfunction Other:greet() end\nfunction Other.__lt(a, b) end\nreturn Other\n"),
            (
                "main.lua",
                "local Child = require(\"child\")\nlocal function run()\n  local c = Child.new()\n\
  c:greet()\n  local x = setmetatable({}, Child)\n  x()\n  return 1 > x\nend\nlocal n = 1\n\
local function plain() return n + 1 end\n",
            ),
        ],
    );
    let (g, _) = build_graph(&BuildOptions::new(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let name = |id: &str| {
        let n = g["nodes"].as_array().unwrap().iter().find(|n| n["id"] == id).unwrap();
        let q = n["qualname"].as_str().or(n["label"].as_str()).unwrap_or_default();
        format!("{}:{q}", n["source_file"].as_str().unwrap_or_default())
    };
    let got: BTreeSet<(String, String, String)> = g["links"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                name(e["source"].as_str().unwrap()),
                e["relation"].as_str().unwrap().to_string(),
                name(e["target"].as_str().unwrap()),
            )
        })
        .collect();
    for (s, r, t) in [
        ("child.lua:Child", "inherits", "base.lua:Base"),
        ("main.lua:run", "calls", "base.lua:Base:greet"),
        ("main.lua:run", "calls", "child.lua:Child.__call"),
        ("main.lua:run", "calls", "child.lua:Child.__lt"),
    ] {
        let want = (s.to_string(), r.to_string(), t.to_string());
        assert!(got.contains(&want), "missing {s} -{r}-> {t} in {got:#?}");
    }
    assert!(
        !got.iter().any(|(s, _, t)| s.starts_with("main.lua:") && t.starts_with("other.lua:")),
        "{got:#?}"
    );
    // (`n + 1` on a number: no metamethod of any table)
    assert!(!got.iter().any(|(s, r, _)| s == "main.lua:plain" && r == "calls"), "{got:#?}");
}

#[test]
fn imports_carry_when_they_run_and_externals_are_nodes() {
    let dir = project("runs", &[
        ("a.py", "from typing import TYPE_CHECKING\nif TYPE_CHECKING:\n    from b import B\n\n\ndef f():\n    import b\n    return b.g()\n"),
        ("b.py", "def g():\n    return 1\n\n\nclass B:\n    pass\n"),
    ]);
    let (g, _) = build_graph(&BuildOptions::new(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let runs: BTreeSet<(String, String)> = g["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| {
            Some((e["relation"].as_str()?.to_string(), e["runs"].as_str()?.to_string()))
        })
        .collect();
    assert!(runs.contains(&("imports_from".into(), "type-checking".into())));
    assert!(runs.contains(&("imports".into(), "deferred".into())));
    let typing = g["nodes"].as_array().unwrap().iter().find(|n| n["label"] == "typing").unwrap();
    assert_eq!(typing["type"], "external");
    assert_eq!(typing["source_file"], "");
    // one edge per (source, target, relation)
    let mut seen = BTreeSet::new();
    for e in g["links"].as_array().unwrap() {
        let key = (e["source"].to_string(), e["target"].to_string(), e["relation"].to_string());
        assert!(seen.insert(key), "duplicate edge {e}");
    }
}

#[test]
fn a_call_in_a_field_assignment_is_the_methods() {
    // `self.x = make()` in `__init__`: the field is a node of the class, the
    // call is `__init__`'s (not the class's, where the field hangs)
    let got = edges("fieldcall", &[
        ("parse.py", "def urlparse(url):\n    return url\n"),
        ("urls.py", "from parse import urlparse\n\n\nclass URL:\n    def __init__(self, url):\n        self._uri = urlparse(url)\n        self.raw = self._clean(url)\n\n    def _clean(self, url):\n        return url\n"),
        ("box.js", "function make() { return 1; }\n\nclass Box {\n  constructor() {\n    this.value = make();\n  }\n}\n"),
    ]);
    has(
        &got,
        &[
            (".__init__()", "calls", "urlparse()"),
            (".__init__()", "calls", "._clean()"),
            (".constructor()", "calls", "make()"),
        ],
    );
    assert!(!got.iter().any(|(s, r, _)| (s == "URL" || s == "Box") && r == "calls"), "{got:#?}");
}

#[test]
fn a_name_bound_to_a_required_member_is_what_it_names() {
    // `var parse = require('./utils').parse` is an import, not a variable
    let got = edges("requiremember", &[
        ("lib/utils.js", "exports.parse = function parse(v) { return v; };\n"),
        ("lib/app.js", "var parse = require('./utils').parse;\nconst utils = require('./utils');\n\nfunction run(v) {\n  return parse(v) + utils.parse(v);\n}\n"),
    ]);
    has(&got, &[("run()", "calls", "parse()"), ("app.js", "imports", "parse()")]);
    assert!(
        !got.iter().any(|(_, r, t)| r == "reads" && (t == "parse" || t == "utils")),
        "{got:#?}"
    );
}

#[test]
fn php_variables_are_typed_by_what_they_are_assigned() {
    let got = edges("phpvars", &[
        ("src/Factory.php", "<?php\nnamespace App;\n\nclass Factory\n{\n    public function create($r) { return 1; }\n    public function release($e): void {}\n}\n"),
        ("src/Runner.php", "<?php\nnamespace App;\n\nclass Runner\n{\n    public function run(Factory $given)\n    {\n        $factory = new Factory();\n        $easy = $factory->create(1);\n        $given->release($easy);\n    }\n}\n\nfunction factory() {}\n"),
    ]);
    has(&got, &[(".run()", "calls", ".create()"), (".run()", "calls", ".release()")]);
    // `$factory` is a variable: never the function of that name
    assert!(!got.contains(&(".run()".into(), "calls".into(), "factory()".into())), "{got:#?}");
}

#[test]
fn an_untyped_local_hides_outer_names_and_super_in_a_test_module_is_the_file() {
    // `pool.get(…)` on a local the walk cannot type is not the crate's `get`,
    // which `use super::*` in `mod tests` used to bring into the file's scope
    let got = edges("rustlocal", &[
        ("Cargo.toml", "[package]\nname = \"x\"\nversion = \"0.1.0\"\n"),
        ("src/lib.rs", "mod pool;\npub fn get(uri: &str) -> u32 { 1 }\n"),
        ("src/pool.rs", "use std::sync::{Arc, Mutex};\n\nstruct Pool { closed: bool }\n\nimpl Pool {\n    fn get(&mut self, key: &str) -> Option<u32> { None }\n    fn purge_idle(&mut self) {}\n}\n\npub struct ConnectionPool { pool: Arc<Mutex<Pool>> }\n\nimpl ConnectionPool {\n    pub fn connect(&self) -> u32 {\n        let mut pool = self.pool.lock().unwrap();\n        pool.purge_idle();\n        if let Some(conn) = pool.get(\"k\") { return conn; }\n        0\n    }\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn connects() { let _ = Pool { closed: false }; }\n}\n"),
    ]);
    has(&got, &[(".connect()", "calls", ".purge_idle()")]);
    assert!(!got.contains(&(".connect()".into(), "calls".into(), "get()".into())), "{got:#?}");
    assert!(
        !got.iter().any(|(s, r, t)| s == "pool.rs" && r.starts_with("imports") && t == "lib.rs"),
        "{got:#?}"
    );
}

#[test]
fn an_extension_in_another_module_does_not_hide_the_type() {
    // Tests only extend `Session`: `Session()` there is still the class the
    // module imports, and a local it types reaches the class's methods
    let got = edges("swiftext", &[
        ("Package.swift", "// swift-tools-version:5.9\nimport PackageDescription\n\nlet package = Package(name: \"Net\",\n                      targets: [.target(name: \"Net\", path: \"Source\"),\n                                .testTarget(name: \"NetTests\", dependencies: [\"Net\"], path: \"Tests\")])\n"),
        ("Source/Session.swift", "open class Session {\n    public init() {}\n    open func request(_ url: String) -> Int { 1 }\n}\n"),
        ("Tests/Helpers.swift", "import Net\n\nextension Session {\n    func stub() {}\n}\n"),
        ("Tests/SessionTests.swift", "import Net\nimport XCTest\n\nfinal class SessionTests: XCTestCase {\n    func testRequest() {\n        let session = Session()\n        _ = session.request(\"x\")\n    }\n}\n"),
    ]);
    has(&got, &[(".testRequest()", "calls", "Session"), (".testRequest()", "calls", ".request()")]);
}

#[test]
fn what_a_local_hides_and_what_it_does_not() {
    let got = edges("shadow", &[
        // a typed local beside a method of its name: the call is the method's
        ("B.java", "class B {\n  B baseUrl(String baseUrl) {\n    return baseUrl(parse(baseUrl));\n  }\n  B baseUrl(Object url) { return this; }\n  Object parse(String s) { return s; }\n}\n"),
        // a field assigned in a method is still the field
        ("T.java", "class Service { void go() {} }\nclass T {\n  private Service service;\n  void setUp(Object retrofit) {\n    service = make(retrofit);\n  }\n  Service make(Object o) { return null; }\n  void run() { service.go(); }\n}\n"),
        // `let agent = agent();`: the right-hand side is the function
        ("src/lib.rs", "pub struct Agent;\nimpl Agent {\n    pub fn shutdown(&self) {}\n}\nfn agent() -> Agent { Agent }\nfn stops() {\n    let agent = agent();\n    agent.shutdown();\n}\n"),
        // a parameter named like a function elsewhere is the parameter
        ("conftest.py", "def token_headers():\n    return {}\n"),
        ("test_api.py", "from conftest import token_headers as th\n\n\ndef send(headers):\n    return headers\n\n\ndef test_login(token_headers: dict):\n    send(token_headers)\n"),
    ]);
    has(
        &got,
        &[
            (".baseUrl()", "calls", ".parse()"),
            (".setUp()", "writes", "service"),
            (".run()", "calls", ".go()"),
            ("stops()", "calls", "agent()"),
            ("stops()", "calls", ".shutdown()"),
            ("test_login()", "calls", "send()"),
        ],
    );
    assert!(
        got.iter().any(|(s, r, t)| s == ".baseUrl()" && r == "calls" && t == ".baseUrl()"),
        "{got:#?}"
    );
    assert!(
        !got.contains(&("test_login()".into(), "indirect_call".into(), "token_headers()".into())),
        "{got:#?}"
    );
}

#[test]
fn extension_functions_are_members_to_their_callers() {
    let got = edges("extensions", &[
        // Kotlin: an extension called on a lambda parameter, on a typed local
        // whose class has no such member, and on a call's result
        ("src/main/kotlin/app/Specs.kt", "package app\n\nclass KmProperty\nclass TypeSpec { fun build(): TypeSpec = this }\n\nfun render(props: List<KmProperty>): String {\n    val spec: TypeSpec = TypeSpec()\n    props.map { property -> property.toPropertySpec() }\n    spec.build().trimmedText()\n    return spec.trimmedText()\n}\n\nprivate fun KmProperty.toPropertySpec(): String = \"\"\n\nprivate fun TypeSpec.trimmedText(): String = \"\"\n"),
        // C#: an extension method on a string, from a file that uses its namespace
        ("src/Extensions/StringExtensions.cs", "namespace App.Extensions;\n\npublic static class StringExtensions\n{\n    internal static bool IsBlank(this string? value) => string.IsNullOrWhiteSpace(value);\n}\n"),
        ("src/Auth/Signer.cs", "using App.Extensions;\n\nnamespace App.Auth;\n\npublic class Signer\n{\n    public bool Sign(string realm)\n    {\n        return !realm.IsBlank();\n    }\n}\n"),
        // Rust: `self.x()` in an impl for a type of another crate
        ("Cargo.toml", "[package]\nname = \"x\"\nversion = \"0.1.0\"\n"),
        ("src/lib.rs", "use http::uri::Authority;\n\npub(crate) trait AuthorityExt {\n    fn userinfo(&self) -> Option<&str>;\n    fn username(&self) -> Option<&str>;\n}\n\nimpl AuthorityExt for Authority {\n    fn userinfo(&self) -> Option<&str> { None }\n    fn username(&self) -> Option<&str> { self.userinfo() }\n}\n\nfn first() {\n    let a = http::uri::Authority::from_static(\"x\");\n    let a = a.userinfo();\n}\n"),
    ]);
    has(
        &got,
        &[
            ("render()", "calls", "toPropertySpec()"),
            ("render()", "calls", "trimmedText()"),
            (".Sign()", "calls", ".IsBlank()"),
            (".username()", "calls", ".userinfo()"),
            // a local of that external type, rebound from itself
            ("first()", "calls", ".userinfo()"),
        ],
    );
}

#[test]
fn a_bare_ruby_name_is_a_call_unless_a_local_has_it() {
    let got = edges("ruby-bare", &[
        (
            "app/articles_controller.rb",
            "class ArticlesController\n  def create\n    @article = Article.new(article_params)\n    render json: @article, status: status_code\n  end\n\n  def index\n    items.each do |headers|\n      log(headers)\n    end\n    build(response_headers: headers)\n  rescue => status_code\n    log(status_code)\n  end\n\n  def headers=(hash)\n    @headers = hash\n  end\n\n  def headers; end\n  def items; end\n  def log(x); end\n  def build(h); end\n  def status_code; end\n\n  private\n\n  def article_params; end\nend\n",
        ),
        // a method at the top level of a file this one does not require is
        // not this file's `response`
        ("spec/a_spec.rb", "RSpec.describe Thing do\n  def response(_env)\n    1\n  end\nend\n"),
        ("spec/b_spec.rb", "RSpec.describe Thing do\n  let(:response) { 1 }\n  it 'works' do\n    expect(response.status).to eq(200)\n  end\nend\n"),
    ]);
    assert!(!got.iter().any(|(_, _, t)| t == ".response()"), "{got:#?}");
    has(
        &got,
        &[
            // an argument, a pair's value, a receiver: each is a call
            (".create()", "calls", ".article_params()"),
            (".create()", "calls", ".status_code()"),
            (".index()", "calls", ".items()"),
            (".index()", "calls", ".headers()"),
            (".index()", "calls", ".log()"),
        ],
    );
    // `rescue => status_code` and the block's `|headers|` are locals there:
    // one call of `headers` (line 11), none of `status_code` in `index`
    assert!(
        !got.contains(&(".index()".into(), "calls".into(), ".status_code()".into())),
        "{got:#?}"
    );
    assert!(!got.iter().any(|(_, r, _)| r == "indirect_call"), "{got:#?}");
}

#[test]
fn a_ruby_module_is_every_file_that_opens_it() {
    let got = edges("ruby-open", &[
        ("lib/far.rb", "require 'far/utils'\nrequire 'far/error'\nmodule Far\n  class Conn\n    def run\n      h = Utils::Headers.new\n      h.fetch_it\n      raise Far::ParsingError.new(1)\n    end\n    def again\n      self.class.from(1)\n    end\n    def self.from(x); end\n  end\nend\n"),
        ("lib/far/utils.rb", "require 'far/utils/headers'\nmodule Far\n  module Utils\n    def self.helper; end\n  end\nend\n"),
        ("lib/far/utils/headers.rb", "module Far\n  module Utils\n    class Headers\n      def fetch_it; end\n    end\n  end\nend\n"),
        // `class Far::Compact` is `Compact` in `Far`
        ("lib/far/error.rb", "module Far\n  class Error < StandardError; end\n  class ParsingError < Error; end\nend\nclass Far::Compact\n  def go; Far::Utils.helper; end\nend\n"),
    ]);
    has(
        &got,
        &[
            (".run()", "calls", "Headers"),
            (".run()", "calls", ".fetch_it()"),
            (".run()", "calls", "ParsingError"),
            (".again()", "calls", ".from()"),
            (".go()", "calls", ".helper()"),
        ],
    );
}

#[test]
fn an_anonymous_class_is_built_by_the_method_around_it() {
    let got = edges("anonymous", &[
        ("A.java", "interface Callback<T> { void onResponse(T body); }\nclass Helper {\n  Helper(String name) {}\n  void run() {}\n}\n\nclass Client {\n  void enqueue(Callback<String> cb) {}\n\n  void go() {\n    final Helper helper = new Helper(\"a\");\n    enqueue(new Callback<String>() {\n      @Override public void onResponse(String body) {\n        helper.run();\n        finish();\n      }\n    });\n    Runnable r = new Runnable() { public void run() { finish(); } };\n  }\n  void finish() {}\n}\n"),
        ("K.kt", "package app\n\ninterface Listener<T> { fun onDone(v: T) }\nclass Bus { fun add(l: Listener<String>) {} }\nclass Screen(val bus: Bus) {\n    fun start() {\n        bus.add(object : Listener<String> {\n            override fun onDone(v: String) { stop() }\n        })\n    }\n    fun stop() {}\n}\n"),
    ]);
    has(
        &got,
        &[
            // the method constructs; the class has the type as its base
            (".go()", "calls", "Callback"),
            ("Callback<String>", "implements", "Callback"),
            // a type the project does not define: the anonymous class is not it
            ("Runnable", "inherits", "Runnable"),
            // `new Helper(…)` runs the constructor Helper declares
            (".go()", "calls", "Helper"),
            (".go()", "calls", ".Helper()"),
            // inside, the names of the class around
            (".onResponse()", "calls", ".finish()"),
            (".onResponse()", "calls", ".run()"),
            ("Listener", "implements", "Listener"),
            (".onDone()", "calls", ".stop()"),
        ],
    );
    assert!(!got.contains(&(".go()".into(), "calls".into(), "Runnable".into())), "{got:#?}");
}

#[test]
fn a_construction_typed_by_its_declaration() {
    let got = edges("declared-new", &[
        ("B.cs", "namespace App;\npublic class Box {\n    public Box(int w, int h) {}\n}\npublic class UseBox {\n    public void Target() { Box b = new(1, 2); }\n}\n"),
        ("g.cpp", "class Buf {\n public:\n  Buf(int n) {}\n};\nvoid fill() { Buf b(3); }\nvoid plain() { int x(3); Buf* p = nullptr; }\n"),
    ]);
    has(
        &got,
        &[
            (".Target()", "calls", "Box"),
            (".Target()", "calls", ".Box()"),
            ("fill()", "calls", "Buf"),
            ("fill()", "calls", ".Buf()"),
        ],
    );
    assert!(!got.iter().any(|(s, r, _)| s == "plain()" && r == "calls"), "{got:#?}");
}

#[test]
fn a_function_returns_what_its_body_constructs() {
    let got = edges("returns", &[
        // an expression body, and a chain through it
        ("a.kt", "package app\nclass Builder(val n: String) {\n    fun named(t: String): Builder { return this }\n    fun build() = Spec()\n}\nclass Spec { fun emit() {} }\nfun builder(n: String) = Builder(n)\nfun use() {\n    val b = builder(\"x\")\n    b.named(\"t\")\n    builder(\"y\").build().emit()\n}\n"),
        // `return Conn()` beside `return None`, `return self`; two types: none
        ("b.py", "class Conn:\n    def open(self):\n        return self\n\n    def close(self):\n        pass\n\n\nclass Other:\n    def stop(self):\n        pass\n\n\ndef dial(host):\n    if not host:\n        return None\n    return Conn()\n\n\ndef mixed(x):\n    if x:\n        return Conn()\n    return Other()\n\n\ndef run():\n    dial(\"h\").open().close()\n\n\ndef unsure():\n    mixed(1).stop()\n"),
        // a closure's `return` is the closure's
        ("c.js", "class Queue { drain() {} }\nclass Other { halt() {} }\nclass Third { halt() {} }\nfunction makeQueue() { return new Queue(); }\nfunction each(xs) { xs.forEach(function (x) { return new Other(); }); }\nfunction run() {\n  const q = makeQueue();\n  q.drain();\n}\nfunction not() {\n  each([]).halt();\n}\n"),
        // Ruby: the last expression, and calls without parentheses
        ("d.rb", "class Stubs\n  def match(env); end\nend\nclass Client\n  def stubs\n    Stubs.new\n  end\n  def run\n    stubs.match(1)\n  end\n  def later\n    s = stubs\n    s.match(2)\n  end\nend\n"),
    ]);
    has(
        &got,
        &[
            ("use()", "calls", ".named()"),
            ("use()", "calls", ".build()"),
            ("use()", "calls", ".emit()"),
            ("run()", "calls", ".open()"),
            ("run()", "calls", ".close()"),
            ("run()", "calls", ".drain()"),
            (".run()", "calls", ".match()"),
            (".later()", "calls", ".match()"),
        ],
    );
    assert!(!got.contains(&("unsure()".into(), "calls".into(), ".stop()".into())), "{got:#?}");
    assert!(!got.contains(&("not()".into(), "calls".into(), ".halt()".into())), "{got:#?}");
    // the typed local `s` is no call of the type
    assert!(!got.contains(&(".later()".into(), "calls".into(), "Stubs".into())), "{got:#?}");
}

#[test]
fn a_kotlin_local_is_what_its_value_gives() {
    let got = edges("kotlin-locals", &[(
        "a.kt",
        "package app\n\ninterface Taggable {\n    fun tag(x: Any): Taggable\n}\nclass Writer(val indent: String) {\n    fun close() {}\n}\nclass Spec {\n    class Builder : Taggable {\n        override fun tag(x: Any): Builder = this\n        fun addMember(s: String): Builder = this\n    }\n    companion object {\n        fun builder(n: String): Builder = Builder()\n        fun get(a: String): Spec {\n            val builder = builder(a).tag(a)\n            builder.addMember(\"x\")\n            return Spec()\n        }\n    }\n}\nfun shut(indent: String) {\n    val c = Writer(indent)\n    c.close()\n}\n",
    )]);
    has(
        &got,
        &[
            // the value sits beside the declaration: `val c = Writer(…)`
            ("shut()", "calls", "Writer"),
            ("shut()", "calls", ".close()"),
            // in its own initializer the name is the outer one; afterwards
            // the local, typed through the chain
            (".get()", "calls", ".builder()"),
            (".get()", "calls", ".tag()"),
            (".get()", "calls", ".addMember()"),
        ],
    );
}

#[test]
fn a_bare_name_in_a_receiver_lambda_is_the_receivers() {
    let got = edges("receivers", &[(
        "a.kt",
        "package app\n\nclass Spec {\n    fun addMember(s: String): Spec = this\n    fun build(): Spec = this\n}\nclass Block {\n    class Builder {\n        fun add(s: String): Builder = this\n        fun indent(): Builder = this\n        fun withIndent(block: Builder.() -> Unit): Builder { block(); return this }\n    }\n}\nfun buildBlock(action: Block.Builder.() -> Unit): Block = Block()\n\nclass Maker {\n    fun add(s: String) {}\n    fun indent() {}\n    fun build() {}\n\n    fun typed(action: Int) {\n        buildBlock { indent() }\n    }\n    fun scoped(args: List<String>): Spec {\n        return Spec().apply { args.forEach { a -> addMember(a) } }\n    }\n    fun nested(b: Block.Builder) {\n        b.withIndent { add(\"x\") }\n        with(b) { indent() }\n    }\n    fun it(): Spec = Spec().also { build() }\n}\n",
    )]);
    let to = |from: &str, name: &str| -> Vec<String> {
        got.iter()
            .filter(|(s, r, t)| s == from && r == "calls" && t == name)
            .map(|(_, _, t)| t.clone())
            .collect()
    };
    // which `indent` / `add` / `build`: the receiver's, not the class's around
    let targets = |from: &str| -> BTreeSet<String> {
        got.iter()
            .filter(|(s, r, _)| s == from && r == "calls")
            .map(|(_, _, t)| t.clone())
            .collect()
    };
    assert_eq!(to(".typed()", ".indent()").len(), 1, "{got:#?}");
    assert!(targets(".scoped()").contains(".addMember()"), "{got:#?}");
    assert!(targets(".nested()").contains(".add()"), "{got:#?}");
    assert!(targets(".it()").contains(".build()"), "{got:#?}");
}

/// `(source label, target id)` of the call edges of a project, to tell two
/// methods of one name apart.
fn call_ids(name: &str, files: &[(&str, &str)]) -> BTreeSet<(String, String)> {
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
    g["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["relation"] == "calls")
        .map(|e| (label(e["source"].as_str().unwrap()), e["target"].as_str().unwrap().to_string()))
        .collect()
}

#[test]
fn the_receiver_comes_before_the_class_around() {
    let got = call_ids("receiver-order", &[(
        "a.kt",
        "package app\n\nclass Builder {\n    fun indent(): Builder = this\n}\nfun buildBlock(action: Builder.() -> Unit) {}\n\nclass Maker {\n    fun indent() {}\n    fun inside() {\n        buildBlock { indent() }\n    }\n    fun outside() {\n        indent()\n    }\n    fun also(b: Builder) {\n        b.also { indent() }\n    }\n}\nclass Other {\n    fun indent(to: Builder, by: Int) {}\n    fun hands() {\n        buildBlock { indent(this, 2) }\n    }\n}\nclass Third {\n    fun indent(to: Builder) {}\n    fun gives() {\n        buildBlock { indent(this) }\n    }\n}\n",
    )]);
    let of = |from: &str| -> Vec<&str> {
        got.iter()
            .filter(|(s, t)| s == from && t.ends_with("_indent"))
            .map(|(_, t)| t.as_str())
            .collect()
    };
    assert_eq!(of(".inside()"), ["a_builder_indent"], "{got:#?}");
    // the receiver's `indent` takes nothing: two arguments go to the class's
    assert_eq!(of(".hands()"), ["a_other_indent"], "{got:#?}");
    // and the receiver handed over as `this` goes to the class's as well
    assert_eq!(of(".gives()"), ["a_third_indent"], "{got:#?}");
    assert_eq!(of(".outside()"), ["a_maker_indent"], "{got:#?}");
    // `also` passes the value as `it`: the lambda has no receiver
    assert_eq!(of(".also()"), ["a_maker_indent"], "{got:#?}");
}

#[test]
fn an_overload_is_the_one_the_arguments_are_for() {
    // by a literal's kind, an argument's type (a subclass counts), the count
    // with defaults and varargs, and the name an argument is passed under
    let got = call_ids("overloads", &[
        ("A.java", "class Shape {}\nclass Circle extends Shape {}\nclass Painter {\n  void draw(String name) {}\n  void draw(int count) {}\n  void draw(Shape s) {}\n  void draw(Shape s, int times) {}\n  void draw(String fmt, Object... args) {}\n  Painter(String title) {}\n  Painter(Shape seed) {}\n}\nclass Use {\n  void byString(Painter p) { p.draw(\"x\"); }\n  void byNumber(Painter p) { p.draw(3); }\n  void byObject(Painter p) { Circle c = new Circle(); p.draw(c); }\n  void byCount(Painter p, Shape s) { p.draw(s, 2); }\n  void varargs(Painter p) { p.draw(\"%s %s\", 1, 2); }\n  void ctorS() { new Painter(\"t\"); }\n  void ctorO(Circle c) { new Painter(c); }\n}\n"),
        ("b.kt", "package app\nclass TypeName\nclass KClassish\nclass Builder {\n    fun returns(t: TypeName, kdoc: String = \"\"): Builder = this\n    fun returns(t: KClassish, kdoc: String = \"\"): Builder = this\n    fun returns(t: KClassish, kdoc: String, vararg args: Any): Builder = this\n    fun named(a: Int = 0, b: String = \"\"): Builder = this\n    fun named(c: Boolean): Builder = this\n}\nfun byType(b: Builder, t: TypeName) { b.returns(t) }\nfun byOther(b: Builder) { val k = KClassish(); b.returns(k) }\nfun byName(b: Builder) { b.named(b = \"x\") }\nfun byBool(b: Builder) { b.named(true) }\n"),
        ("c.swift", "struct Frame {}\nstruct View {\n    init(frame: Frame) {}\n    init(name: String) {}\n    func add(_ v: View) {}\n    func add(named n: String) {}\n}\nfunc a() { let v = View(name: \"x\"); v.add(named: \"y\") }\nfunc b(f: Frame, w: View) { let v = View(frame: f); v.add(w) }\n"),
        ("d.cs", "namespace App;\npublic class Req {}\npublic class Client {\n    public void Send(string url) {}\n    public void Send(Req r) {}\n    public void Send(Req r, int retries = 1) {}\n}\npublic class U {\n    public void S(Client c) { c.Send(\"u\"); }\n    public void R(Client c, Req r) { c.Send(r); }\n    public void N(Client c, Req r) { c.Send(r, retries: 3); }\n}\n"),
    ]);
    for (from, to) in [
        (".byString()", "a_painter_draw"),
        (".byNumber()", "a_painter_draw_2"),
        (".byObject()", "a_painter_draw_3"),
        (".byCount()", "a_painter_draw_4"),
        (".varargs()", "a_painter_draw_5"),
        (".ctorS()", "a_painter_painter"),
        (".ctorO()", "a_painter_painter_2"),
        ("byType()", "b_builder_returns"),
        ("byOther()", "b_builder_returns_2"),
        ("byName()", "b_builder_named"),
        ("byBool()", "b_builder_named_2"),
        ("a()", "c_view_init_2"),
        ("a()", "c_view_add_2"),
        ("b()", "c_view_init"),
        ("b()", "c_view_add"),
        (".S()", "d_client_send"),
        (".R()", "d_client_send_2"),
        (".N()", "d_client_send_3"),
    ] {
        assert!(got.contains(&(from.to_string(), to.to_string())), "{from} -> {to}: {got:#?}");
    }
    // and no other overload of the name from the same caller
    for (from, to) in &got {
        let stem =
            |id: &str| id.trim_end_matches(|c: char| c == '_' || c.is_ascii_digit()).to_string();
        let same: Vec<_> = got.iter().filter(|(f, t)| f == from && stem(t) == stem(to)).collect();
        assert_eq!(same.len(), 1, "{from}: {same:?}");
    }
}

#[test]
fn a_result_that_is_a_type_parameter() {
    let got = edges("generic-results", &[
        // `tag` returns the type parameter its interface binds to itself:
        // the builder it was called on
        ("a.kt", "package app\n\ninterface Taggable<out T : Taggable<T>> {\n    fun tag(x: Any): T = TODO()\n}\nclass Builder : Taggable<Builder> {\n    fun addMember(s: String): Builder = this\n}\nfun make(): Builder = Builder()\nfun chain() {\n    val b = make().tag(\"x\")\n    b.addMember(\"m\")\n    make().tag(\"y\").addMember(\"n\")\n}\n"),
        // a call handed a type gives it, when it returns its own type parameter
        ("b.kt", "package app\n\nclass Retrofit {\n    fun <T> create(service: Class<T>): T = TODO()\n    inline fun <reified T> make(): T = TODO()\n    fun <T> listOfThem(service: Class<T>): List<T> = TODO()\n}\ninterface Service { fun body(): String }\ninterface Empty { fun nothing() }\ninterface Sized { fun size(): Int }\nfun generic(retrofit: Retrofit) {\n    val example = retrofit.create(Service::class.java)\n    example.body()\n    val e = retrofit.make<Empty>()\n    e.nothing()\n}\nfun wrapped(retrofit: Retrofit) {\n    val many = retrofit.listOfThem(Sized::class.java)\n    many.size()\n    val more = listOf<Sized>()\n    more.size()\n}\n"),
        // a function of a library, handed a type
        ("c.cs", "namespace App;\npublic interface IFoo { void Run(); }\npublic class U {\n    public void M(System.IServiceProvider sp) {\n        var s = sp.GetRequiredService<IFoo>();\n        s.Run();\n    }\n}\n"),
        // `expect` / `actual`: one declaration per source set, the nearest
        ("common/Text.kt", "package text\nexpect fun String.shout(): String\n"),
        ("jvm/Text.kt", "package text\nactual fun String.shout(): String = this\n"),
        ("js/Text.kt", "package text\nactual fun String.shout(): String = this\n"),
        ("jvm/Use.kt", "package text\nfun useJvm(s: String) = s.shout()\n"),
    ]);
    has(
        &got,
        &[
            ("chain()", "calls", ".addMember()"),
            ("generic()", "calls", ".body()"),
            ("generic()", "calls", ".nothing()"),
            (".M()", "calls", ".Run()"),
            ("useJvm()", "calls", "shout()"),
        ],
    );
    assert!(!got.contains(&("wrapped()".into(), "calls".into(), ".size()".into())), "{got:#?}");
}

#[test]
fn an_untyped_ruby_receiver_and_the_names_it_may_be_asked() {
    let got = edges("ruby-untyped", &[(
        "lib/far.rb",
        "class Env < Struct.new(:status, :body)\n  def needs_body?; end\nend\nclass Response\n  attr_reader :headers\n  def status; end\n  def finished?; end\n  def shift; end\nend\nclass Request\n  def headers; end\nend\nclass Adapter\n  def call(env, res, list)\n    env.needs_body?\n    res.finished?\n    env.status\n    res.headers\n    list.shift\n  end\nend\n",
    )]);
    has(
        &got,
        &[
            // only one type has a method of the name
            (".call()", "calls", ".needs_body?()"),
            (".call()", "calls", ".finished?()"),
        ],
    );
    // `status` is a member of the struct too, `headers` an attribute of
    // another class, `shift` what every array answers to
    for name in [".status()", ".headers()", ".shift()"] {
        assert!(
            !got.contains(&(".call()".into(), "calls".into(), name.into())),
            "{name}: {got:#?}"
        );
    }
}

#[test]
fn kotlin_constructors_primary_secondary_and_deprecated() {
    let got = call_ids("kotlin-ctors", &[(
        "a.kt",
        "package app\n\nclass Name internal constructor(names: List<String>, nullable: Boolean = false) {\n  @Deprecated(\"old\", level = DeprecationLevel.HIDDEN)\n  public constructor(packageName: String, simpleName: String, vararg simpleNames: String) :\n    this(listOf(packageName, simpleName, *simpleNames))\n\n  public constructor(packageName: String, vararg simpleNames: String) :\n    this(listOf(packageName, *simpleNames))\n\n  public constructor(packageName: String, simpleNames: List<String>) :\n    this(mutableListOf(packageName))\n}\nfun two() { Name(\"a\", \"b\") }\nfun flag() { Name(listOf(\"a\"), true) }\n",
    )]);
    let ctors = |from: &str| -> Vec<&str> {
        got.iter()
            .filter(|(s, t)| s == from && t.contains("constructor"))
            .map(|(_, t)| t.as_str())
            .collect()
    };
    // two strings: the vararg constructor that is not deprecated
    assert_eq!(ctors("two()"), ["a_name_constructor_2"], "{got:#?}");
    // a flag second: only the primary constructor takes one, and it is the
    // class's header, no definition of its own
    assert!(ctors("flag()").is_empty(), "{got:#?}");
}

#[test]
fn an_untyped_receiver_is_the_one_type_that_answers_all_asked_of_it() {
    let got = call_ids("structural", &[
        ("far.rb", "class Env < Struct.new(:status, :body, :url)\n  def needs_body?; end\n  def parallel?; end\nend\nclass Response\n  attr_reader :headers\n  def status; end\n  def body; end\n  def finished?; end\nend\nclass Request\n  attr_accessor :headers, :body\n  def url; end\nend\nclass Adapter\n  def call(env)\n    env.status\n    env.body\n    env.parallel?\n  end\n  def finish(res)\n    res.status\n    res.finished?\n  end\n  def one(x)\n    x.status\n  end\n  def both(y)\n    y.status\n    y.body\n  end\nend\n"),
        ("a.py", "class Order:\n    def total(self): ...\n    def lines(self): ...\n    def cancel(self): ...\n\n\nclass Cart:\n    def total(self): ...\n    def lines(self): ...\n    def checkout(self): ...\n\n\ndef bill(order):\n    order.total()\n    order.cancel()\n\n\ndef show(thing):\n    thing.total()\n    thing.lines()\n\n\ndef pay(cart):\n    cart.checkout()\n    cart.lines()\n    return cart.items()\n"),
        ("b.js", "class Queue { drain() {} flush() {} size() {} }\nclass Pipe { drain() {} pipe() {} }\nfunction run(q) { q.drain(); q.flush(); q.push(1); }\nfunction amb(q) { q.drain(); }\n"),
    ]);
    for (from, to) in [
        // `status` and `body` are members of the struct `Env` inherits, and
        // only `Env` answers `parallel?` as well
        (".call()", "far_env_parallel_pred"),
        (".finish()", "far_response_status"),
        (".finish()", "far_response_finished_pred"),
        ("bill()", "a_order_total"),
        ("bill()", "a_order_cancel"),
        ("pay()", "a_cart_checkout"),
        ("run()", "b_queue_drain"),
    ] {
        assert!(got.contains(&(from.to_string(), to.to_string())), "{from} -> {to}: {got:#?}");
    }
    // one name asked, or names two types answer alike: nothing is guessed
    for from in [".one()", ".both()", "show()", "amb()"] {
        assert!(!got.iter().any(|(s, _)| s == from), "{from}: {got:#?}");
    }
}

#[test]
fn overloads_by_fields_expressions_bases_and_ties() {
    let got = call_ids("overloads-more", &[("a.kt", "package app\nopen class TypeName\nclass ClassName : TypeName()\nval STRING: ClassName = ClassName()\nopen class Base {\n    fun returns(a: Int, b: Int): Base = this\n}\nclass Builder : Base() {\n    val owner: ClassName = ClassName()\n    val label: String = \"\"\n    fun returns(t: TypeName): Builder = this\n    fun returns(t: kotlin.reflect.KClass<*>): Builder = this\n    fun returns(t: String): Builder = this\n    fun returns(block: () -> Unit): Builder = this\n}\nfun byConstant(b: Builder) { b.returns(STRING) }\nfun byClassLiteral(b: Builder) { b.returns(String::class) }\nfun byField(b: Builder) { b.returns(b.owner) }\nfun byWritten(b: Builder) { b.returns(b.label) }\nfun byConcat(b: Builder, n: Any) { b.returns(\"a\" + n) }\nfun byLambda(b: Builder) { b.returns { } }\nfun byBase(b: Builder) { b.returns(1, 2) }\nfun undecided(b: Builder, x: Any) { b.returns(x) }\n")]);
    let to = |from: &str| -> Vec<&str> {
        got.iter()
            .filter(|(s, t)| s == from && t.contains("returns"))
            .map(|(_, t)| t.as_str())
            .collect()
    };
    // a constant's declared type, a class literal, a field's type, a field's
    // written `String`, a concatenation, a lambda, an overload of the base
    assert_eq!(to("byConstant()"), ["a_builder_returns"], "{got:#?}");
    assert_eq!(to("byClassLiteral()"), ["a_builder_returns_2"], "{got:#?}");
    assert_eq!(to("byField()"), ["a_builder_returns"], "{got:#?}");
    assert_eq!(to("byWritten()"), ["a_builder_returns_3"], "{got:#?}");
    assert_eq!(to("byConcat()"), ["a_builder_returns_3"], "{got:#?}");
    assert_eq!(to("byLambda()"), ["a_builder_returns_4"], "{got:#?}");
    assert_eq!(to("byBase()"), ["a_base_returns"], "{got:#?}");
    // an argument that says nothing: the call is of one of those that take
    // one argument, and each is named
    assert_eq!(to("undecided()").len(), 4, "{got:#?}");
}

#[test]
fn an_element_of_a_typed_collection_and_a_result_bound_by_an_argument() {
    let got = call_ids("elements", &[
        ("a.kt", "package app\nclass Foo { fun a() {}; fun b() {}; fun c() {}; fun d() {}; fun e() {}; fun g() {}; fun h() {} }\nclass Repo { fun all(): List<Foo> = emptyList(); val cached: List<Foo> = emptyList() }\nfun <T> pick(x: T): T = x\nfun <T> head(xs: List<T>): T = xs[0]\nfun loops(xs: List<Foo>, repo: Repo) {\n    for (x in xs) { x.a() }\n    xs.forEach { it.b() }\n    xs.map { y -> y.c() }\n    val z = xs[0]\n    z.d()\n    val w = xs.first()\n    w.e()\n    for (r in repo.all()) { r.g() }\n    repo.cached.forEach { it.h() }\n}\nfun bound(xs: List<Foo>, f: Foo) {\n    val p = pick(f)\n    p.a()\n    val q = head(xs)\n    q.b()\n}\n"),
        ("B.java", "import java.util.List;\nclass Item { void run() {} void stop() {} }\nclass Use {\n  void each(List<Item> items, Item[] arr) {\n    for (var i : items) { i.run(); }\n    for (var j : arr) { j.stop(); }\n    items.forEach(it -> it.run());\n  }\n}\n"),
        ("c.go", "package x\n\ntype Node struct{}\n\nfunc (n *Node) Visit() {}\nfunc (n *Node) Leave() {}\nfunc nodes() []*Node { return nil }\nfunc Walk(ns []*Node) {\n\tfor _, n := range ns {\n\t\tn.Visit()\n\t}\n\tfor _, m := range nodes() {\n\t\tm.Leave()\n\t}\n}\n"),
        ("d.py", "class Job:\n    def start(self): ...\n    def halt(self): ...\n\n\ndef run(jobs: list[Job]):\n    for j in jobs:\n        j.start()\n    first = jobs[0]\n    first.halt()\n"),
        ("e.ts", "export class Task { exec() {} cancel() {} }\nexport function go(tasks: Task[], more: Array<Task>) {\n  for (const t of tasks) { t.exec(); }\n  more.forEach(m => m.cancel());\n}\n"),
    ]);
    for (from, to) in [
        // a loop variable, `it`, a lambda's parameter, `xs[0]`, `xs.first()`,
        // a loop over a call's result, a field's `forEach`
        ("loops()", "a_foo_a"),
        ("loops()", "a_foo_b"),
        ("loops()", "a_foo_c"),
        ("loops()", "a_foo_d"),
        ("loops()", "a_foo_e"),
        ("loops()", "a_foo_g"),
        ("loops()", "a_foo_h"),
        // `fun <T> pick(x: T): T` and `fun <T> head(xs: List<T>): T`
        ("bound()", "a_foo_a"),
        ("bound()", "a_foo_b"),
        // Java `var` in a for-each over a list and over an array
        (".each()", "b_item_run"),
        (".each()", "b_item_stop"),
        // Go `range` over a slice and over a call's result
        ("Walk()", "c_node_visit"),
        ("Walk()", "c_node_leave"),
        ("run()", "d_job_start"),
        ("run()", "d_job_halt"),
        ("go()", "e_task_exec"),
        ("go()", "e_task_cancel"),
    ] {
        assert!(got.contains(&(from.to_string(), to.to_string())), "{from} -> {to}: {got:#?}");
    }
}

#[test]
fn typing_a_local_named_like_what_it_is_built_from_ends() {
    // `session` is assigned a call of `session`, and typing `request` comes
    // back to it through its arguments: this used to recurse without end
    let got = edges("self-typed", &[(
        "a.swift",
        "final class S {\n    func request(_ r: Int) -> S { self }\n    func exists(for r: S) -> Bool { true }\n}\nfunc session(using c: Int) -> S { S() }\nfunc test() {\n    let session = session(using: 1)\n    let request = session.request(2).request(3)\n    _ = session.exists(for: request)\n}\n",
    )]);
    has(&got, &[("test()", "calls", "session()"), ("test()", "calls", ".request()")]);
}

#[test]
fn a_chain_of_calls_on_a_collection() {
    // every method has a namesake on a `Decoy`, so its name alone says nothing
    let got = call_ids("chains", &[
        ("a.kt", "package app\nclass Decoy { fun a() {}; fun b() {}; fun c() {}; fun d() {}; fun run() {}; fun stop() {}; fun ping() {}; fun own() {} }\nclass Owner { fun run() {}; fun stop() {}; fun ping() {}; fun own() {} }\nclass Foo(val owner: Owner, val ok: Boolean) { fun a() {}; fun b() {}; fun c() {}; fun d() {}; fun boss(): Owner = owner; fun kids(): List<Foo> = emptyList() }\nfun chains(xs: List<Foo>) {\n    xs.filter { it.ok }.first().a()\n    xs.filter { it.ok }.forEach { it.b() }\n    xs.map { it.owner }.forEach { it.run() }\n    xs.map { it.boss() }.first().stop()\n    xs.sortedBy { it.ok }.map { x -> x.owner }.filter { true }.forEach { o -> o.ping() }\n    xs.flatMap { it.kids() }.forEach { it.c() }\n    val owners = xs.map { it.owner }\n    for (o in owners) { o.own() }\n    xs.filter { it.ok }.forEachIndexed { i, x -> x.d() }\n}\nfun unknown(xs: List<Foo>) {\n    xs.map { it.toString() }.forEach { it.a() }\n    xs.map { 1 }.first().b()\n}\n"),
        ("B.java", "import java.util.List;\nclass Bait { void run() {} void go() {} void end() {} }\nclass Boss { void run() {} void stop() {} }\nclass Item { Boss boss() { return null; } boolean ok() { return true; } void go() {} void end() {} }\nclass Use {\n  void chain(List<Item> items) {\n    items.stream().filter(i -> i.ok()).forEach(i -> i.go());\n    items.stream().map(i -> i.boss()).forEach(o -> o.run());\n    items.stream().filter(i -> i.ok()).findFirst().get().end();\n  }\n}\n"),
        ("e.ts", "export class Lure { run() {} exec() {} }\nexport class Lead { run() {} }\nexport class Task { lead: Lead; ok: boolean; exec() {} }\nexport function go(tasks: Task[]) {\n  tasks.filter(t => t.ok).forEach(t => t.exec());\n  tasks.filter(t => t.ok).map((t, i) => t.lead).forEach((o, i) => o.run());\n}\n"),
        ("d.py", "class Dummy:\n    def run(self): ...\n\n\nclass Chief:\n    def run(self): ...\n\n\nclass Job:\n    chief: Chief\n\n    def start(self): ...\n\n\ndef run(jobs: list[Job]):\n    chiefs = [j.chief for j in jobs]\n    for c in chiefs:\n        c.run()\n"),
        ("f.rs", "pub struct Fake;\nimpl Fake {\n    pub fn run(&self) {}\n    pub fn go(&self) {}\n}\npub struct Head;\nimpl Head { pub fn run(&self) {} }\npub struct Part { pub head: Head }\nimpl Part {\n    pub fn go(&self) {}\n    pub fn head(&self) -> &Head { &self.head }\n}\npub fn chain(parts: Vec<Part>) {\n    parts.iter().filter(|p| true).for_each(|p| p.go());\n    parts.iter().map(|p| p.head()).for_each(|h| h.run());\n}\n"),
        ("G.cs", "using System.Collections.Generic;\nusing System.Linq;\nclass Mock { public void Run() {} public void Go() {} public void End() {} }\nclass Chef { public void Run() {} }\nclass Dish { public Chef Chef; public bool Ok; public void Go() {} public void End() {} }\nclass Kitchen {\n  void Chain(List<Dish> dishes) {\n    dishes.Where(d => d.Ok).ToList().ForEach(d => d.Go());\n    foreach (var c in dishes.Select(d => d.Chef)) { c.Run(); }\n    dishes.Where(d => d.Ok).First().End();\n  }\n}\n"),
        ("h.swift", "class Ghost { func run() {}; func go() {} }\nclass Pilot { func run() {} }\nclass Plane { var pilot = Pilot(); var ok = true; func go() {} }\nfunc chain(planes: [Plane]) {\n    planes.filter { $0.ok }.forEach { $0.go() }\n    planes.map { $0.pilot }.forEach { $0.run() }\n    planes.map { p in p.pilot }.first!.run()\n}\n"),
    ]);
    let mut missing = Vec::new();
    for (from, to) in [
        ("chains()", "a_foo_a"),
        ("chains()", "a_foo_b"),
        ("chains()", "a_owner_run"),
        ("chains()", "a_owner_stop"),
        ("chains()", "a_owner_ping"),
        ("chains()", "a_foo_c"),
        ("chains()", "a_owner_own"),
        // the element is the second parameter of `forEachIndexed`'s lambda
        ("chains()", "a_foo_d"),
        (".chain()", "b_item_go"),
        (".chain()", "b_boss_run"),
        (".chain()", "b_item_end"),
        ("go()", "e_task_exec"),
        ("go()", "e_lead_run"),
        ("run()", "d_chief_run"),
        ("chain()", "f_part_go"),
        ("chain()", "f_head_run"),
        (".Chain()", "g_dish_go"),
        (".Chain()", "g_chef_run"),
        (".Chain()", "g_dish_end"),
        ("chain()", "h_plane_go"),
        ("chain()", "h_pilot_run"),
    ] {
        if !got.contains(&(from.to_string(), to.to_string())) {
            missing.push((from, to));
        }
    }
    assert!(missing.is_empty(), "missing {missing:?}\n{got:?}");
    // nothing goes to a namesake, a mapping whose result has no name is not
    // a collection of the same elements, and `first()` called on a collection
    // is the library's method, not the element's type
    for (from, to) in &got {
        assert!(
            from != "unknown()"
                && !["decoy", "bait", "lure", "dummy", "fake", "mock", "ghost"]
                    .iter()
                    .any(|d| to.contains(d))
                && !["a_foo", "a_owner", "b_item", "g_dish", "e_task", "h_plane"]
                    .contains(&to.as_str()),
            "{from} -> {to}: {got:?}"
        );
    }
}

#[test]
fn an_extension_on_a_closure_parameter_and_none_in_java() {
    let got = call_ids("closure-extension", &[
        // `error` is the closure's, not the property of that name; the
        // extension of a type the project does not define answers, and the
        // label says which overload
        ("a.swift", "struct AFError: Error {}\nextension Error {\n    func asAFError(orFailWith message: String) -> AFError { AFError() }\n    func asAFError(or other: AFError) -> AFError { other }\n}\nclass Task {\n    var error: AFError?\n    func mapError(_ f: (Error) -> AFError) {}\n    func run() {\n        mapError { error in\n            error.asAFError(or: AFError())\n        }\n    }\n}\n"),
        // a Kotlin extension is no method to Java: `latch.await()` is the
        // library's
        ("K.kt", "package app\nclass Call<T>\nfun <T> Call<T>.await(): T = TODO()\nfun <T> Call<T?>.await(): T? = null\n"),
        ("J.java", "package app;\nimport java.util.concurrent.CountDownLatch;\nclass J {\n  void wait(CountDownLatch latch) throws Exception { latch.await(); }\n}\n"),
    ]);
    assert!(got.contains(&(".run()".to_string(), "a_asaferror_2".to_string())), "{got:?}");
    assert!(!got.iter().any(|(from, _)| from == ".wait()"), "{got:?}");
}

#[test]
fn what_a_wrapper_holds_once_it_is_opened() {
    // every method has a namesake on a decoy type and on the wrapper's own
    // API, so a name alone says nothing
    let got = call_ids("wrappers", &[
        ("a.rs", "use std::sync::{Arc, Mutex};\npub struct Decoy;\nimpl Decoy {\n    pub fn get(&self) {}\n    pub fn run(&self) {}\n    pub fn stop(&self) {}\n    pub fn ping(&self) {}\n}\npub struct Pool;\nimpl Pool {\n    pub fn get(&self) {}\n    pub fn is_some(&self) {}\n}\npub struct Conn;\nimpl Conn {\n    pub fn run(&self) {}\n    pub fn stop(&self) {}\n    pub fn ping(&self) {}\n}\npub fn open() -> Result<Conn, String> { Ok(Conn) }\npub struct Client { pool: Arc<Mutex<Pool>>, conn: Option<Conn> }\nimpl Client {\n    pub fn go(&self) -> Result<(), String> {\n        self.pool.lock().unwrap().get();\n        self.conn.as_ref().unwrap().run();\n        open()?.stop();\n        let c = open();\n        c.unwrap().ping();\n        self.conn.is_some();\n        Ok(())\n    }\n    pub fn take_one(&self) {\n        let pool = self.pool.lock().unwrap();\n        pool.get();\n    }\n}\n"),
        ("B.java", "import java.util.Optional;\nclass Lure { void run() {} void get() {} }\nclass User { void run() {} void stop() {} void get() {} }\nclass Repo {\n  Optional<User> find() { return Optional.empty(); }\n  void use(Optional<User> u) {\n    find().get().run();\n    find().orElseThrow().stop();\n    u.ifPresent(x -> x.run());\n    find().isPresent();\n  }\n}\n"),
        ("c.ts", "export class Bait { load() {} save() {} }\nexport class Doc { load() {} save() {} then() {} }\nexport async function fetchDoc(): Promise<Doc> { return new Doc(); }\nexport async function go() {\n  (await fetchDoc()).load();\n  const d = await fetchDoc();\n  d.save();\n  fetchDoc().then();\n}\n"),
        // `var x = await f()` (no field names a C# declarator's value), and a
        // generic class whose base is the plain one of its name
        ("E.cs", "using System.Threading.Tasks;\npublic abstract class ResBase { public void Check() {} }\npublic class Res<T> : Res { }\npublic class Res : ResBase { }\npublic class Api { public async Task<Res> Load() { return null; } }\nclass Job {\n  async Task Run(Api api) {\n    var r = await api.Load();\n    r.Check();\n  }\n}\n"),
        ("D.cs", "using System.Threading.Tasks;\nclass Fake { public void Send() {} }\nclass Mail { public void Send() {} public void Wait() {} }\nclass Box {\n  Task<Mail> Make() { return null; }\n  async Task Go() {\n    (await Make()).Send();\n    Make().Result.Send();\n    Make().Wait();\n  }\n}\n"),
    ]);
    let mut missing = Vec::new();
    for (from, to) in [
        (".go()", "a_pool_get"),
        // a local assigned the opened wrapper (and `get` is no map's here)
        (".take_one()", "a_pool_get"),
        (".go()", "a_conn_run"),
        (".go()", "a_conn_stop"),
        (".go()", "a_conn_ping"),
        (".use()", "b_user_run"),
        (".use()", "b_user_stop"),
        ("go()", "c_doc_load"),
        ("go()", "c_doc_save"),
        (".Go()", "d_mail_send"),
        (".Run()", "e_resbase_check"),
    ] {
        if !got.contains(&(from.to_string(), to.to_string())) {
            missing.push((from, to));
        }
    }
    assert!(missing.is_empty(), "missing {missing:?}\n{got:?}");
    // the wrapper's own methods are the library's: `is_some()`, `isPresent()`,
    // `then()`, `Wait()`, `get()` on the optional
    for bad in ["a_pool_is_some", "b_user_get", "c_doc_then", "d_mail_wait"] {
        assert!(!got.iter().any(|(_, to)| to == bad), "{bad}: {got:?}");
    }
    for (from, to) in &got {
        assert!(
            !["decoy", "lure", "bait", "fake"].iter().any(|d| to.contains(d)),
            "{from} -> {to}"
        );
    }
}

#[test]
fn the_values_of_a_map_and_the_element_beside_an_index() {
    let got = call_ids("maps", &[
        ("a.kt", "package app\nclass Decoy { fun a() {}; fun b() {}; fun c() {}; fun d() {}; fun e() {}; fun g() {}; fun h() {} }\nclass Foo { fun a() {}; fun b() {}; fun c() {}; fun d() {}; fun e() {}; fun g() {}; fun h() {}; fun key() {} }\nfun maps(m: Map<String, Foo>, xs: List<Foo>) {\n    m[\"x\"]!!.a()\n    m.getValue(\"x\").b()\n    for ((k, v) in m) { v.c() }\n    m.values.forEach { it.d() }\n    m.forEach { (k, v) -> v.e() }\n    for ((i, x) in xs.withIndex()) { x.g() }\n    for (v in m.values) { v.h() }\n}\nfun entries(m: Map<String, Foo>) {\n    for (e in m) { e.key() }\n    m.forEach { it.key() }\n    m.first().key()\n}\n"),
        ("b.py", "class Dummy:\n    def run(self): ...\n    def lower(self): ...\n\n\nclass Job:\n    def run(self): ...\n    def lower(self): ...\n\n\ndef jobs(d: dict[str, Job]):\n    for k, v in d.items():\n        v.run()\n\n\ndef keys(d: dict[str, Job]):\n    for k in d:\n        k.lower()\n"),
        ("c.rs", "use std::collections::HashMap;\npub struct Fake;\nimpl Fake { pub fn go(&self) {} pub fn run(&self) {} }\npub struct Part;\nimpl Part { pub fn go(&self) {} pub fn run(&self) {} }\npub fn parts(m: HashMap<String, Part>, xs: Vec<Part>) {\n    for (k, v) in &m { v.go(); }\n    for (i, x) in xs.iter().enumerate() { x.run(); }\n}\n"),
        ("d.go", "package x\n\ntype Ghost struct{}\n\nfunc (g *Ghost) Visit() {}\n\ntype Node struct{}\n\nfunc (n *Node) Visit() {}\nfunc Walk(m map[string]*Node) {\n\tfor _, n := range m {\n\t\tn.Visit()\n\t}\n}\n"),
        ("E.cs", "using System.Collections.Generic;\nclass Mock { public void Send() {} }\nclass Mail { public void Send() {} }\nclass Box {\n  void Go(Dictionary<string, Mail> m) {\n    foreach (var (k, v) in m) { v.Send(); }\n  }\n}\n"),
        ("f.swift", "class Ghost { func fly() {} }\nclass Bird { func fly() {} }\nfunc birds(m: [String: Bird]) {\n    for (k, v) in m { v.fly() }\n}\n"),
    ]);
    let mut missing = Vec::new();
    for (from, to) in [
        ("maps()", "a_foo_a"),
        ("maps()", "a_foo_b"),
        ("maps()", "a_foo_c"),
        ("maps()", "a_foo_d"),
        ("maps()", "a_foo_e"),
        ("maps()", "a_foo_g"),
        ("maps()", "a_foo_h"),
        ("jobs()", "b_job_run"),
        ("parts()", "c_part_go"),
        ("parts()", "c_part_run"),
        ("Walk()", "d_node_visit"),
        (".Go()", "e_mail_send"),
        ("birds()", "f_bird_fly"),
    ] {
        if !got.contains(&(from.to_string(), to.to_string())) {
            missing.push((from, to));
        }
    }
    assert!(missing.is_empty(), "missing {missing:?}\n{got:?}");
    // iterating a map gives its entries (Python: its keys), and its
    // `first()` is an entry: none is a value
    for (from, to) in &got {
        assert!(from != "entries()" && from != "keys()", "{from} -> {to}");
        assert!(
            !["decoy", "dummy", "fake", "ghost", "mock"].iter().any(|d| to.contains(d)),
            "{from} -> {to}"
        );
    }
}

#[test]
fn what_the_type_arguments_of_a_declaration_bind() {
    // every method has a namesake on a decoy, so a name alone says nothing
    let got = call_ids("generics", &[
        ("G.java", "import java.util.List;\nclass Decoy { String getName() { return \"\"; } void ping() {} void stop() {} }\nclass Contact { String getName() { return \"\"; } void ping() {} void stop() {} }\nfinal class Response<T> { T body() { return null; } List<T> all() { return null; } T value; }\ninterface Call<T> { Response<T> execute(); }\nclass Use {\n  void body(Response<Contact> r) { r.body().getName(); }\n  void field(Response<Contact> r) { r.value.ping(); }\n  void list(Response<Contact> r) { for (var c : r.all()) { c.stop(); } }\n  void chain(Call<Contact> call) { call.execute().body().getName(); }\n  void declared(Call<Contact> call) {\n    Response<Contact> response = call.execute();\n    response.body().ping();\n  }\n}\n"),
        ("b.kt", "package app\nclass Ghost { fun run() {}; fun stop() {} }\nclass Owner { fun run() {}; fun stop() {} }\nclass Crate<T>(val item: T) { fun get(): T = item }\nfun boxes(b: Crate<Owner>) {\n    b.get().run()\n    b.item.stop()\n}\n"),
        ("c.ts", "export class Lure { greet() {} wave() {} }\nexport class User { greet() {} wave() {} }\nexport class Page<T> { items: T[] = []; first(): T { return this.items[0]; } }\nexport function pages(p: Page<User>) {\n  p.first().greet();\n  p.items.forEach(u => u.wave());\n}\n"),
        ("D.cs", "class Fake { public void Send() {} public void Open() {} }\nclass Mail { public void Send() {} public void Open() {} }\nclass Envelope<T> { public T Value; public T Get() { return Value; } }\nclass Post {\n  void Go(Envelope<Mail> e) {\n    e.Get().Send();\n    e.Value.Open();\n  }\n}\n"),
        ("e.swift", "class Ghost { func fly() {} }\nclass Bird { func fly() {} }\nstruct Wrapper<T> { let item: T\n    func get() -> T { item }\n}\nfunc birds(w: Wrapper<Bird>) {\n    w.get().fly()\n}\n"),
        ("f.rs", "pub struct Fake;\nimpl Fake { pub fn go(&self) {} }\npub struct Part;\nimpl Part { pub fn go(&self) {} }\npub struct Holder<T> { item: T }\nimpl<T> Holder<T> {\n    pub fn get(&self) -> &T { &self.item }\n}\npub fn parts(h: Holder<Part>) {\n    h.get().go();\n}\n"),
    ]);
    let mut missing = Vec::new();
    for (from, to) in [
        (".body()", "g_contact_getname"),
        (".field()", "g_contact_ping"),
        (".list()", "g_contact_stop"),
        (".chain()", "g_contact_getname"),
        (".declared()", "g_contact_ping"),
        ("boxes()", "b_owner_run"),
        ("boxes()", "b_owner_stop"),
        ("pages()", "c_user_greet"),
        ("pages()", "c_user_wave"),
        (".Go()", "d_mail_send"),
        (".Go()", "d_mail_open"),
        ("birds()", "e_bird_fly"),
        ("parts()", "f_part_go"),
    ] {
        if !got.contains(&(from.to_string(), to.to_string())) {
            missing.push((from, to));
        }
    }
    assert!(missing.is_empty(), "missing {missing:?}\n{got:?}");
    for (from, to) in &got {
        assert!(
            !["decoy", "ghost", "lure", "fake"].iter().any(|d| to.contains(d)),
            "{from} -> {to}: {got:?}"
        );
    }
}

#[test]
fn lambda_bodies_references_groups_and_lists_of_lists() {
    let got = call_ids("mapping", &[
        ("a.kt", "package app\nclass Decoy { fun a() {}; fun b() {}; fun c() {}; fun d() {}; fun e() {}; fun g() {}; fun h() {}; fun k() {} }\nclass Owner { fun a() {}; fun b() {}; fun c() {}; fun d() {}; fun e() {}; fun g() {}; fun h() {}; fun k() {} }\nclass Foo(val owner: Owner, val id: String) { fun a() {}; fun d() {}; fun e() {}; fun g() {}; fun h() {}; fun k() {} }\nfun mapping(xs: List<Foo>) {\n    xs.map { x ->\n        val o = x.owner\n        o\n    }.forEach { it.a() }\n    xs.map(Foo::owner).forEach { it.b() }\n    xs.map { x ->\n        println(x)\n        x.owner\n    }.first().c()\n    xs.chunked(2).forEach { chunk -> chunk.forEach { it.d() } }\n    xs.groupBy { it.id }.values.forEach { group -> group.first().e() }\n    xs.associateBy { it.id }.getValue(\"x\").g()\n    xs.reduce { a, b -> a }.h()\n    xs.chunked(2).flatten().forEach { it.k() }\n}\n"),
        ("B.java", "import java.util.List;\nclass Bait { void run() {} void go() {} }\nclass Boss { void run() {} void go() {} }\nclass Item { Boss getBoss() { return null; } }\nclass Use {\n  void chain(List<Item> items) {\n    items.stream().map(Item::getBoss).forEach(b -> b.run());\n    items.stream().map(i -> { var b = i.getBoss(); return b; }).forEach(b -> b.go());\n  }\n}\n"),
        ("c.swift", "class Ghost { func fly() {} }\nclass Pilot { func fly() {} }\nclass Plane { var pilot = Pilot() }\nfunc planes(ps: [Plane]) {\n    ps.map(\\.pilot).forEach { $0.fly() }\n}\n"),
        ("d.rs", "pub struct Fake;\nimpl Fake { pub fn go(&self) {} pub fn run(&self) {} }\npub struct Head;\nimpl Head { pub fn go(&self) {} pub fn run(&self) {} }\npub struct Part { head: Head }\nimpl Part {\n    pub fn head(&self) -> &Head { &self.head }\n}\npub fn parts(xs: Vec<Part>) {\n    xs.iter().map(Part::head).for_each(|h| h.go());\n    xs.iter().map(|p| { let h = p.head(); h }).for_each(|h| h.run());\n}\n"),
    ]);
    let mut missing = Vec::new();
    for (from, to) in [
        ("mapping()", "a_owner_a"),
        ("mapping()", "a_owner_b"),
        ("mapping()", "a_owner_c"),
        ("mapping()", "a_foo_d"),
        ("mapping()", "a_foo_e"),
        ("mapping()", "a_foo_g"),
        ("mapping()", "a_foo_h"),
        ("mapping()", "a_foo_k"),
        (".chain()", "b_boss_run"),
        (".chain()", "b_boss_go"),
        ("planes()", "c_pilot_fly"),
        ("parts()", "d_head_go"),
        ("parts()", "d_head_run"),
    ] {
        if !got.contains(&(from.to_string(), to.to_string())) {
            missing.push((from, to));
        }
    }
    assert!(missing.is_empty(), "missing {missing:?}\n{got:?}");
    for (from, to) in &got {
        assert!(
            !["decoy", "bait", "ghost", "fake"].iter().any(|d| to.contains(d)),
            "{from} -> {to}: {got:?}"
        );
    }
}

#[test]
fn a_tuple_taken_apart() {
    // every method has a namesake on the other part and on a decoy
    let got = call_ids("tuples", &[
        ("a.rs", "pub struct Fake;\nimpl Fake { pub fn go(&self) {} pub fn stop(&self) {} }\npub struct Agent;\nimpl Agent { pub fn go(&self) {} pub fn stop(&self) {} }\npub struct Clock;\nimpl Clock { pub fn go(&self) {} pub fn stop(&self) {} }\nfn setup() -> (Agent, Clock) { (Agent, Clock) }\npub fn run() {\n    let (mut agent, clock) = setup();\n    agent.go();\n    clock.stop();\n}\n"),
        ("B.cs", "class Mock { public void Send() {} public void Check() {} }\nclass Client { public void Send() {} public void Check() {} }\nclass Probe { public void Send() {} public void Check() {} }\nclass T {\n  (Client, Probe) Setup() { return (null, null); }\n  void Run() {\n    var (client, probe) = Setup();\n    client.Send();\n    probe.Check();\n  }\n}\n"),
        ("c.kt", "package app\nclass Ghost { fun a() {}; fun b() {} }\nclass Left { fun a() {}; fun b() {} }\nclass Right { fun a() {}; fun b() {} }\nfun two(): Pair<Left, Right> = Pair(Left(), Right())\nfun pairs() {\n    val (l, r) = two()\n    l.a()\n    r.b()\n}\n"),
        ("d.swift", "class Ghost { func up() {}; func down() {} }\nclass Top { func up() {}; func down() {} }\nclass Bottom { func up() {}; func down() {} }\nfunc split() -> (Top, Bottom) { (Top(), Bottom()) }\nfunc halves() {\n    let (t, b) = split()\n    t.up()\n    b.down()\n}\n"),
        ("e.ts", "export class Lure { open() {} shut() {} }\nexport class Door { open() {} shut() {} }\nexport class Lock { open() {} shut() {} }\nfunction parts(): [Door, Lock] { return [new Door(), new Lock()]; }\nexport function house() {\n  const [door, lock] = parts();\n  door.open();\n  lock.shut();\n}\n"),
        ("f.go", "package x\n\ntype Ghost struct{}\n\nfunc (g *Ghost) Ping() {}\nfunc (g *Ghost) Pong() {}\n\ntype Ping struct{}\n\nfunc (p *Ping) Ping() {}\nfunc (p *Ping) Pong() {}\n\ntype Pong struct{}\n\nfunc (p *Pong) Ping() {}\nfunc (p *Pong) Pong() {}\nfunc both() (*Ping, *Pong) { return nil, nil }\nfunc Play() {\n\ta, b := both()\n\ta.Ping()\n\tb.Pong()\n}\n"),
    ]);
    let mut missing = Vec::new();
    for (from, to) in [
        ("run()", "a_agent_go"),
        ("run()", "a_clock_stop"),
        (".Run()", "b_client_send"),
        (".Run()", "b_probe_check"),
        ("pairs()", "c_left_a"),
        ("pairs()", "c_right_b"),
        ("halves()", "d_top_up"),
        ("halves()", "d_bottom_down"),
        ("house()", "e_door_open"),
        ("house()", "e_lock_shut"),
        ("Play()", "f_ping_ping"),
        ("Play()", "f_pong_pong"),
    ] {
        if !got.contains(&(from.to_string(), to.to_string())) {
            missing.push((from, to));
        }
    }
    assert!(missing.is_empty(), "missing {missing:?}\n{got:?}");
    // no part is the other one, and nothing goes to a decoy
    for bad in [
        "a_agent_stop",
        "a_clock_go",
        "b_client_check",
        "b_probe_send",
        "c_left_b",
        "c_right_a",
        "d_top_down",
        "d_bottom_up",
        "e_door_shut",
        "e_lock_open",
        "f_ping_pong",
        "f_pong_ping",
    ] {
        assert!(!got.iter().any(|(_, to)| to == bad), "{bad}: {got:?}");
    }
    for (from, to) in &got {
        assert!(
            !["fake", "mock", "ghost", "lure"].iter().any(|d| to.contains(d)),
            "{from} -> {to}"
        );
    }
}

#[test]
fn numbered_fields_and_the_parts_of_a_tuple_a_local_holds() {
    let got = call_ids("tuple-fields", &[
        ("a.rs", "use std::sync::{Arc, Mutex};\npub struct Fake;\nimpl Fake { pub fn buffers(&self) {} pub fn bump(&self) {} pub fn go(&self) {} pub fn stop(&self) {} }\npub trait Transport { fn buffers(&self); }\npub struct State;\nimpl State { pub fn bump(&self) {} }\npub struct Tunnel(Box<dyn Transport>);\nimpl Tunnel {\n    pub fn bufs(&self) { self.0.buffers(); }\n}\npub struct Script(Arc<Mutex<State>>);\nimpl Script {\n    pub fn step(&self) { self.0.lock().unwrap().bump(); }\n}\npub struct Agent;\nimpl Agent { pub fn go(&self) {} pub fn stop(&self) {} }\npub struct Clock;\nimpl Clock { pub fn go(&self) {} pub fn stop(&self) {} }\nfn setup() -> (Agent, Clock) { (Agent, Clock) }\npub fn run() {\n    let pair = setup();\n    pair.0.go();\n    pair.1.stop();\n}\n"),
        ("b.swift", "class Ghost { func up() {}; func down() {} }\nclass Top { func up() {}; func down() {} }\nclass Bottom { func up() {}; func down() {} }\nfunc split() -> (Top, Bottom) { (Top(), Bottom()) }\nfunc halves() {\n    let both = split()\n    both.1.down()\n}\n"),
        ("C.cs", "class Mock { public void Send() {} public void Check() {} }\nclass Client { public void Send() {} public void Check() {} }\nclass Probe { public void Send() {} public void Check() {} }\nclass T {\n  (Client, Probe) Setup() { return (null, null); }\n  void Run() {\n    var pair = Setup();\n    pair.Item2.Check();\n  }\n}\n"),
        ("d.kt", "package app\nclass Ghost { fun a() {}; fun b() {} }\nclass Left { fun a() {}; fun b() {} }\nclass Right { fun a() {}; fun b() {} }\nfun two(): Pair<Left, Right> = Pair(Left(), Right())\nfun pairs() {\n    val p = two()\n    p.second.b()\n}\n"),
    ]);
    let mut missing = Vec::new();
    for (from, to) in [
        (".bufs()", "a_transport_buffers"),
        (".step()", "a_state_bump"),
        ("run()", "a_agent_go"),
        ("run()", "a_clock_stop"),
        ("halves()", "b_bottom_down"),
        (".Run()", "c_probe_check"),
        ("pairs()", "d_right_b"),
    ] {
        if !got.contains(&(from.to_string(), to.to_string())) {
            missing.push((from, to));
        }
    }
    assert!(missing.is_empty(), "missing {missing:?}\n{got:?}");
    for bad in ["a_agent_stop", "a_clock_go", "b_top_down", "c_client_check", "d_left_b"] {
        assert!(!got.iter().any(|(_, to)| to == bad), "{bad}: {got:?}");
    }
    for (from, to) in &got {
        assert!(!["fake", "mock", "ghost"].iter().any(|d| to.contains(d)), "{from} -> {to}");
    }
}

#[test]
fn generics_through_values_nested_arguments_and_bases() {
    let got = call_ids("generics2", &[
        ("A.java", "import java.util.List;\nclass Decoy { void hi() {} void wave() {} void nod() {} }\nclass User { void hi() {} void wave() {} void nod() {} }\nfinal class Response<T> { T body() { return null; } }\ninterface Call<T> { Response<T> execute(); }\nclass Use {\n  void value(Call<User> call) {\n    var resp = call.execute();\n    resp.body().hi();\n  }\n  void nested(Call<List<User>> call) {\n    call.execute().body().get(0).wave();\n    Response<List<User>> r = call.execute();\n    for (var u : r.body()) { u.nod(); }\n  }\n}\n"),
        ("b.kt", "package app\nclass Ghost { fun a() {}; fun hi() {}; fun up() {} }\nclass Foo { fun a() {} }\nclass Person { fun hi() {}; fun up() {} }\nclass Repo { fun all(): List<Foo> = emptyList() }\nopen class Store<T> { fun find(): T? = null }\nopen class Mid<T> : Store<T>()\nclass People : Store<Person>()\nclass Crowd : Mid<Person>()\nfun loop(repo: Repo) {\n    val xs = repo.all()\n    for (x in xs) { x.a() }\n}\nfun bases(p: People, c: Crowd) {\n    p.find()!!.hi()\n    c.find()!!.up()\n}\n"),
        ("C.cs", "class Fake { public void Hi() {} }\nclass Member { public void Hi() {} }\nclass Repo<T> { public T Find() { return default; } }\nclass Members : Repo<Member> { }\nclass Use { void Go(Members m) { m.Find().Hi(); } }\n"),
        ("d.ts", "export class Lure { greet() {} }\nexport class Guest { greet() {} }\nexport class Repo<T> { find(): T { return null as any; } }\nexport class Guests extends Repo<Guest> {}\nexport function party(g: Guests) { g.find().greet(); }\n"),
    ]);
    let mut missing = Vec::new();
    for (from, to) in [
        (".value()", "a_user_hi"),
        (".nested()", "a_user_wave"),
        (".nested()", "a_user_nod"),
        ("loop()", "b_foo_a"),
        ("bases()", "b_person_hi"),
        ("bases()", "b_person_up"),
        (".Go()", "c_member_hi"),
        ("party()", "d_guest_greet"),
    ] {
        if !got.contains(&(from.to_string(), to.to_string())) {
            missing.push((from, to));
        }
    }
    assert!(missing.is_empty(), "missing {missing:?}\n{got:?}");
    for (from, to) in &got {
        assert!(
            !["decoy", "ghost", "fake", "lure"].iter().any(|d| to.contains(d)),
            "{from} -> {to}: {got:?}"
        );
    }
}

#[test]
fn keys_partitions_zips_folds_and_a_returned_function() {
    let got = call_ids("rest", &[
        ("a.kt", "package app\nclass Decoy { fun a() {}; fun b() {}; fun c() {}; fun d() {}; fun e() {}; fun g() {}; fun h() {}; fun k() {}; fun m() {} }\nclass Key { fun a() {}; fun b() {}; fun c() {} }\nclass Foo(val owner: Owner) { fun d() {}; fun e() {}; fun g() {}; fun k() {} }\nclass Owner { fun h() {}; fun m() {} }\nclass Acc { fun k() {} }\nfun keys(m: Map<Key, Foo>, xs: List<Foo>, ys: List<Owner>) {\n    for ((k, v) in m) { k.a() }\n    m.keys.forEach { it.b() }\n    m.forEach { (k, v) -> k.c() }\n    val (ok, bad) = xs.partition { true }\n    ok.forEach { it.d() }\n    for (b in bad) { b.e() }\n    for ((x, y) in xs.zip(ys)) { x.g(); y.h() }\n    xs.fold(Acc()) { acc, x -> acc }.k()\n    xs.associateWith { it.owner }.values.forEach { it.m() }\n}\n"),
        ("b.ts", "export class Lure { copy() {} }\ntype CopyFn = (text: string) => boolean;\nexport function useCopy(): [string, CopyFn] {\n  const copy: CopyFn = (text) => true;\n  return [\"\", copy];\n}\nexport function button() {\n  const [text, copy] = useCopy();\n  copy(text);\n}\n"),
        ("C.java", "import java.util.Map;\nclass Bait { void a() {} void b() {} }\nclass Id { void a() {} }\nclass Row { void b() {} }\nclass Use {\n  void go(Map<Id, Row> m) {\n    m.forEach((k, v) -> { k.a(); v.b(); });\n    for (Id k : m.keySet()) { k.a(); }\n  }\n}\n"),
    ]);
    let mut missing = Vec::new();
    for (from, to) in [
        ("keys()", "a_key_a"),
        ("keys()", "a_key_b"),
        ("keys()", "a_key_c"),
        ("keys()", "a_foo_d"),
        ("keys()", "a_foo_e"),
        ("keys()", "a_foo_g"),
        ("keys()", "a_owner_h"),
        ("keys()", "a_acc_k"),
        ("keys()", "a_owner_m"),
        ("button()", "b_usecopy_copy"),
        (".go()", "c_id_a"),
        (".go()", "c_row_b"),
    ] {
        if !got.contains(&(from.to_string(), to.to_string())) {
            missing.push((from, to));
        }
    }
    assert!(missing.is_empty(), "missing {missing:?}\n{got:?}");
    // a key is no value, and nothing goes to a decoy
    for bad in ["a_foo_a", "a_foo_b", "a_foo_c"] {
        assert!(!got.iter().any(|(_, to)| to == bad), "{bad}: {got:?}");
    }
    for (from, to) in &got {
        assert!(
            !["decoy", "lure", "bait"].iter().any(|d| to.contains(d)),
            "{from} -> {to}: {got:?}"
        );
    }
}

#[test]
fn the_calls_in_a_rust_macros_arguments() {
    let got = call_ids("macros", &[(
        "a.rs",
        "pub struct Pool;\nimpl Pool {\n    pub fn count(&self) -> usize { 0 }\n    pub fn label(&self) -> String { String::new() }\n}\npub enum Kind { A(u8), B }\nfn handle_count(p: &Pool) -> usize { p.count() }\nfn make_pool() -> Pool { Pool }\nfn kind_of(p: &Pool) -> Kind { Kind::B }\nfn never_called() {}\npub fn checks() {\n    let pool = make_pool();\n    assert_eq!(handle_count(&pool), 2);\n    assert!(pool.count() > 0, \"empty: {}\", pool.label());\n    let pools = vec![make_pool(), make_pool()];\n    assert!(matches!(kind_of(&pool), Kind::A(never_called)));\n    println!(\"{}\", pools.len());\n}\n",
    )]);
    let mut missing = Vec::new();
    for (from, to) in [
        ("checks()", "a_handle_count"),
        ("checks()", "a_pool_count"),
        ("checks()", "a_pool_label"),
        ("checks()", "a_make_pool"),
        // inside a macro inside a macro
        ("checks()", "a_kind_of"),
    ] {
        if !got.contains(&(from.to_string(), to.to_string())) {
            missing.push((from, to));
        }
    }
    assert!(missing.is_empty(), "missing {missing:?}\n{got:?}");
    // the pattern of `matches!` is no expression: nothing in it is called
    assert!(!got.iter().any(|(_, to)| to == "a_never_called" || to.contains("kind_a")), "{got:?}");
}

#[test]
fn a_swift_implicit_member_is_typed_by_its_place() {
    // `Decoy` has every static name too: only the place says which type
    let got = call_ids("implicit", &[(
        "a.swift",
        "struct Decoy {\n    static func status(_ code: Int) -> Decoy { Decoy() }\n    static func method(_ m: Int) -> Decoy { Decoy() }\n    static func named(_ n: Int) -> Decoy { Decoy() }\n    static func made(_ n: Int) -> Decoy { Decoy() }\n    static func given(_ n: Int) -> Decoy { Decoy() }\n    static func lost(_ n: Int) -> Decoy { Decoy() }\n}\nstruct Endpoint {\n    static func status(_ code: Int) -> Endpoint { Endpoint() }\n    static func method(_ m: Int) -> Endpoint { Endpoint() }\n    static func named(_ n: Int) -> Endpoint { Endpoint() }\n    static func made(_ n: Int) -> Endpoint { Endpoint() }\n    static func given(_ n: Int) -> Endpoint { Endpoint() }\n    static func lost(_ n: Int) -> Endpoint { Endpoint() }\n}\nclass Session {\n    func request(_ endpoint: Endpoint, retries: Int = 0) -> Session { self }\n    func send(to endpoint: Endpoint) {}\n}\nfunc positional(session: Session) {\n    session.request(.status(301))\n    session.request(.method(1), retries: 2)\n}\nfunc labelled(session: Session) {\n    session.send(to: .named(1))\n}\nfunc declared() {\n    let e: Endpoint = .made(1)\n    print(e)\n}\nfunc returned() -> Endpoint {\n    return .given(2)\n}\nfunc unknown(x: Int) {\n    somethingElse(.lost(1))\n}\n",
    )]);
    let mut missing = Vec::new();
    for (from, to) in [
        ("positional()", "a_endpoint_status"),
        ("positional()", "a_endpoint_method"),
        ("labelled()", "a_endpoint_named"),
        ("declared()", "a_endpoint_made"),
        ("returned()", "a_endpoint_given"),
    ] {
        if !got.contains(&(from.to_string(), to.to_string())) {
            missing.push((from, to));
        }
    }
    assert!(missing.is_empty(), "missing {missing:?}\n{got:?}");
    // a place that gives no type names nothing, and nothing is the decoy's
    for (from, to) in &got {
        assert!(from != "unknown()" && !to.contains("decoy_"), "{from} -> {to}: {got:?}");
    }
}

#[test]
fn an_implicit_member_picks_the_overload_an_extension_adds() {
    // the type's own `request` takes a protocol; its extension's takes the
    // `Endpoint` whose static member the argument is
    let got = call_ids("implicit-overload", &[(
        "a.swift",
        "protocol Convertible {}\nstruct Other { static func status(_ c: Int) -> Other { Other() } }\nstruct Endpoint: Convertible {\n    static func status(_ code: Int) -> Endpoint { Endpoint() }\n}\nclass Session {\n    func request(_ convertible: any Convertible, retries: Int = 0) -> Session { self }\n}\nextension Session {\n    func request(_ endpoint: Endpoint, retries: Int = 0) -> Session { self }\n}\nfunc run(session: Session) {\n    session.request(.status(401), retries: 1)\n}\n",
    )]);
    let to: Vec<&str> =
        got.iter().filter(|(from, _)| from == "run()").map(|(_, to)| to.as_str()).collect();
    assert_eq!(to, ["a_endpoint_status", "a_session_request_2"], "{got:?}");
}

#[test]
fn a_trailing_closure_picks_the_parameter_that_asks_for_no_label() {
    // the type's own `validate` takes a closure under no label; its
    // extension's take a labelled sequence, a labelled autoclosure, nothing
    let got = call_ids("trailing", &[(
        "a.swift",
        "typealias Validation = (Int) -> Bool\nclass Request {\n    func validate(_ validation: @escaping Validation) -> Self { self }\n    func check() {\n        validate { _ in true }\n    }\n}\nextension Request {\n    func validate<S: Sequence>(statusCode codes: S) -> Self { self }\n    func validate<S: Sequence>(contentType types: @escaping @autoclosure () -> S) -> Self { self }\n    func validate() -> Self { self }\n}\n",
    )]);
    let to: Vec<&str> =
        got.iter().filter(|(from, _)| from == ".check()").map(|(_, to)| to.as_str()).collect();
    assert_eq!(to, ["a_request_validate"], "{got:?}");
}

/// `(source label, target id, confidence)` of every `calls` edge.
fn calls_conf(name: &str, files: &[(&str, &str)]) -> BTreeSet<(String, String, String)> {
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
    g["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["relation"] == "calls")
        .map(|e| {
            (
                label(e["source"].as_str().unwrap()),
                e["target"].as_str().unwrap().to_string(),
                e["confidence"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

#[test]
fn a_commonjs_module_is_what_it_assigns_to_its_exports() {
    // `require` gives what the module assigns to `module.exports`: a class,
    // a function, or the module another one passes on. A module that only
    // names its exports is called by none of this
    let got = calls_conf("cjsdefault", &[
        ("foo.js", "class Foo {\n  run() { return 1; }\n  static create() { return new Foo(); }\n}\nmodule.exports = Foo;\n"),
        ("make.js", "module.exports = function makeThing() { return 2; };\n"),
        ("lib/app.js", "var proto = require('./proto');\nexports = module.exports = createApp;\nfunction createApp() { return {}; }\nexports.proto = proto;\n"),
        ("lib/proto.js", "var proto = module.exports = {};\nproto.boot = function boot() { return 3; };\n"),
        ("index.js", "module.exports = require('./lib/app');\n"),
        ("names.js", "exports.one = function one() { return 1; };\n"),
        ("user.js", "const Foo = require('./foo');\nconst make = require('./make');\nconst app = require('./');\nconst names = require('./names');\n\nfunction go() {\n  const f = new Foo();\n  f.run();\n  Foo.create();\n  make();\n  app();\n  app.proto.boot();\n  names();\n}\n"),
    ]);
    let from_go: BTreeSet<(&str, &str)> = got
        .iter()
        .filter(|(from, _, _)| from == "go()")
        .map(|(_, to, conf)| (to.as_str(), conf.as_str()))
        .collect();
    let want: BTreeSet<(&str, &str)> = [
        ("foo_foo", "EXTRACTED"),
        ("foo_foo_run", "INFERRED"),
        ("foo_foo_create", "EXTRACTED"),
        ("make_makething", "EXTRACTED"),
        ("lib_app_createapp", "EXTRACTED"),
        ("lib_proto_boot", "EXTRACTED"),
    ]
    .into_iter()
    .collect();
    assert_eq!(from_go, want, "{got:#?}");
}

#[test]
fn a_method_named_on_what_a_test_file_cannot_type() {
    // the package's entry passes its files on: a test that requires it has
    // their methods in sight. A closure's parameter and a module variable
    // holding what the walk cannot type are receivers it cannot name: a
    // distinctive name says what is called. Not on a library's value, not by
    // a name every emitter answers to, not for a function the module exports,
    // and not from a file that imports none of it
    let lib = [
        ("index.js", "module.exports = require('./lib/app');\n"),
        ("lib/app.js", "var proto = require('./proto');\nvar res = require('./response');\nvar util = require('./util');\nexports = module.exports = createApp;\nfunction createApp() {\n  var app = function () {};\n  return app;\n}\nexports.proto = proto;\nexports.response = res;\nexports.util = util;\n"),
        ("lib/proto.js", "var app = module.exports = {};\napp.enable = function enable(name) { return name; };\napp.listen = function listen() { return 1; };\napp.once = function once() { return 2; };\n"),
        ("lib/response.js", "var res = module.exports = {};\nres.sendFile = function sendFile(path) { return path; };\n"),
        ("lib/util.js", "exports.helper = function helper() { return 1; };\n"),
    ];
    let mut files = lib.to_vec();
    files.push((
        "test/send.js",
        "var make = require('../');\nvar http = require('http');\nvar app = module.exports = make();\nvar server = http.createServer(app);\n\napp.enable('x');\nserver.listen(3000);\napp.once('close');\n\ndescribe('res', function () {\n  it('sends', function (done) {\n    app.use(function (req, res) {\n      res.sendFile('x');\n      res.helper();\n    });\n  });\n});\n",
    ));
    files.push(("other/alone.js", "function run(res) {\n  res.sendFile('x');\n}\n"));
    let got = calls_conf("cjssight", &files);
    let from = |label: &str| -> BTreeSet<(&str, &str)> {
        got.iter()
            .filter(|(from, _, _)| from == label)
            .map(|(_, to, conf)| (to.as_str(), conf.as_str()))
            .collect()
    };
    let want: BTreeSet<(&str, &str)> = [
        ("lib_app_createapp", "EXTRACTED"),
        ("ext_npm_http", "EXTRACTED"),
        ("lib_proto_enable", "INFERRED"),
        ("lib_response_sendfile", "INFERRED"),
    ]
    .into_iter()
    .collect();
    assert_eq!(from("send.js"), want, "{got:#?}");
    assert!(from("run()").is_empty(), "{got:#?}");
}

#[test]
fn csharp_extensions_through_blocks_bases_and_library_types() {
    // an `extension(T x) { … }` block's members are written for `T`, and are
    // the class's (no node for the block, no `extension` in their ids); a
    // receiver has the extensions of its bases, a partial type the bases and
    // members of all its declarations, and a namespace sees the ones around
    // it. A field or property of a type the project does not define is
    // answered by the extension written for that type, never by a name
    // .NET's own lists answer to
    let got = calls_conf("csextensions", &[
        ("Shop/Client.cs", "namespace Shop;\n\npublic interface IClient { Uri Make(Request r); }\n\npublic partial class Client : IClient {\n    public Uri Make(Request r) => null;\n}\n\npublic class Request {\n    public string Name { get; set; }\n}\n"),
        ("Shop/Client.Async.cs", "namespace Shop;\n\npublic partial class Client {\n    public int Later() => 1;\n}\n"),
        ("Shop/ClientExtensions.cs", "namespace Shop;\n\npublic static class ClientExtensions {\n    extension(IClient client) {\n        public Uri BuildUri(Request request) {\n            return client.Make(request);\n        }\n\n        public Uri BuildUri(Request request, bool full) {\n            return client.Make(request);\n        }\n    }\n\n    public static int Count(this IClient client) => 1;\n}\n\npublic static class StringExtensions {\n    extension(string input) {\n        public bool IsBlank() {\n            return input.Length == 0;\n        }\n    }\n\n    public static bool IsNotEmpty(this string? value) => value != null;\n}\n"),
        ("Shop/WireExtensions.cs", "using Wire;\n\nnamespace Shop;\n\npublic static class WireExtensions {\n    public static int Capture(this WireServer server, int n) => n;\n    public static int Capture(this WireMessage message) => 1;\n}\n\npublic static class ListExtensions {\n    public static void ForEach<T>(this IEnumerable<T> items) {}\n}\n"),
        ("Shop/Use.cs", "using Wire;\n\nnamespace Shop;\n\npublic class Use {\n    readonly Client _client = new();\n    readonly WireServer _server = new();\n    readonly List<int> _items = new();\n\n    public void Run(Request request, IClient other) {\n        _client.BuildUri(request);\n        other.BuildUri(request, true);\n        _client.Count();\n        _server.Capture(1);\n        request.Name.IsNotEmpty();\n        request.Name.IsBlank();\n        _items.ForEach();\n    }\n\n    public void Send() {\n        var message = new WireMessage();\n        message.Capture();\n    }\n}\n"),
        ("Shop.Tests/UseTests.cs", "namespace Shop.Tests;\n\npublic class UseTests {\n    public void Builds(Client client, Request request) {\n        client.BuildUri(request);\n        client.Later();\n        client.Make(request);\n    }\n}\n"),
    ]);
    let from = |label: &str| -> BTreeSet<(&str, &str)> {
        got.iter()
            .filter(|(from, _, _)| from == label)
            .map(|(_, to, conf)| (to.as_str(), conf.as_str()))
            .collect()
    };
    let block = "shop_clientextensions_clientextensions_builduri";
    let two = "shop_clientextensions_clientextensions_builduri_2";
    let want: BTreeSet<(&str, &str)> = [
        (block, "EXTRACTED"),
        (two, "EXTRACTED"),
        ("shop_clientextensions_clientextensions_count", "EXTRACTED"),
        ("shop_wireextensions_wireextensions_capture", "EXTRACTED"),
        ("shop_clientextensions_stringextensions_isnotempty", "EXTRACTED"),
        ("shop_clientextensions_stringextensions_isblank", "EXTRACTED"),
    ]
    .into_iter()
    .collect();
    assert_eq!(from(".Run()"), want, "{got:#?}");
    // (`var message = new WireMessage()`: the type it constructs says which
    // `Capture`)
    let want: BTreeSet<(&str, &str)> =
        [("shop_wireextensions_wireextensions_capture_2", "EXTRACTED")].into_iter().collect();
    assert_eq!(from(".Send()"), want, "{got:#?}");
    let want: BTreeSet<(&str, &str)> = [
        (block, "EXTRACTED"),
        ("shop_client_async_client_later", "EXTRACTED"),
        ("shop_client_client_make", "EXTRACTED"),
    ]
    .into_iter()
    .collect();
    assert_eq!(from(".Builds()"), want, "{got:#?}");
}

#[test]
fn receiver_words_are_each_languages_own() {
    // `parent`, `base`, `cls` and `this` mean the object or its base only
    // where the language says so: a Go parameter `parent`, a Python
    // parameter `base` and Java parameters `cls` and `base` are names like
    // any other,
    // while C# `base.Run()`, PHP `parent::run()` and Python `super()` still
    // reach the base
    let got = calls_conf("receiverwords", &[
        ("tree.go", "package tree\n\ntype node struct{ kids []*node }\n\nfunc (n *node) addChild(c *node) *node { return c }\n\nfunc insert(parent *node, base *node) {\n\tparent.addChild(base)\n}\n"),
        ("app.py", "class Base:\n    def run(self):\n        return 1\n\n\nclass Child(Base):\n    def run(self):\n        return super().run()\n\n\ndef go(base: Base, parent: Base):\n    base.run()\n    parent.run()\n"),
        ("Shapes.cs", "class A {\n    public virtual int Run() => 1;\n}\n\nclass B : A {\n    public override int Run() => base.Run();\n}\n"),
        ("web.php", "<?php\nclass P {\n    public function run() { return 1; }\n}\n\nclass Q extends P {\n    public function run() { return parent::run(); }\n}\n"),
        ("Maker.java", "class Maker {\n    Object make(Class<?> cls, Helper base) {\n        return base.build(cls);\n    }\n}\n\nclass Helper {\n    Object build(Class<?> c) { return c; }\n}\n"),
    ]);
    let has = |from: &str, to: &str, conf: &str| {
        got.contains(&(from.to_string(), to.to_string(), conf.to_string()))
    };
    assert!(has("insert()", "tree_node_addchild", "EXTRACTED"), "{got:#?}");
    assert!(has("go()", "app_base_run", "EXTRACTED"), "{got:#?}");
    assert!(has(".run()", "app_base_run", "EXTRACTED"), "{got:#?}");
    assert!(has(".Run()", "shapes_a_run", "EXTRACTED"), "{got:#?}");
    assert!(!has(".Run()", "shapes_b_run", "EXTRACTED"), "{got:#?}");
    assert!(has(".run()", "web_p_run", "EXTRACTED"), "{got:#?}");
    assert!(has(".make()", "maker_helper_build", "EXTRACTED"), "{got:#?}");
}

#[test]
fn a_guess_by_name_never_links_a_definition_to_itself() {
    // `inner.evaluate()` inside `evaluate()` is a wrapper handing on to what
    // it wraps: the one `evaluate` of the project is the caller, not the
    // callee. A distinctive name on another object still gets its guess
    let got = calls_conf("selfguess", &[(
        "wrap.py",
        "class Wrapper:\n    def evaluate(self, inner, other):\n        other.prepare_all()\n        return inner.evaluate()\n\n    def prepare_all(self):\n        return 1\n",
    )]);
    let from_evaluate: Vec<(&str, &str)> = got
        .iter()
        .filter(|(from, _, _)| from == ".evaluate()")
        .map(|(_, to, conf)| (to.as_str(), conf.as_str()))
        .collect();
    assert_eq!(from_evaluate, [("wrap_wrapper_prepare_all", "INFERRED")], "{got:#?}");
}

#[test]
fn names_bound_with_a_type_the_source_states() {
    // a loop variable written with its type, a type pattern, and a name
    // bound to what a wrapper holds are locals of that type. `Err(e)` holds
    // no type the source names, and neither does a name with no pattern
    let got = calls_conf("patternbindings", &[
        ("Owner.java", "import java.util.List;\n\nclass Pet {\n    boolean isNew() { return true; }\n    String label() { return \"\"; }\n}\n\nclass Owner {\n    List<Pet> pets;\n\n    List<Pet> getPets() { return pets; }\n\n    void find(Object o) {\n        for (Pet pet : getPets()) {\n            pet.isNew();\n        }\n        if (o instanceof Pet p) {\n            p.label();\n        }\n    }\n}\n"),
        ("Keeper.cs", "class Animal {\n    public bool IsNew() => true;\n    public string Label() => \"\";\n}\n\nclass Keeper {\n    List<Animal> animals;\n\n    void Find(object o) {\n        foreach (Animal animal in animals) {\n            animal.IsNew();\n        }\n        if (o is Animal a) {\n            a.Label();\n        }\n    }\n}\n"),
        ("yard.rs", "pub struct Dog;\n\nimpl Dog {\n    pub fn bark(&self) {}\n    pub fn fetch(&self) {}\n    pub fn feed(&self) {}\n    pub fn walk(&self) {}\n    pub fn len(&self) -> usize { 0 }\n}\n\npub enum Slot {\n    Full(Dog),\n    Empty,\n}\n\npub struct Yard {\n    dog: Option<Dog>,\n}\n\nimpl Yard {\n    pub fn dog(&self) -> Option<&Dog> {\n        self.dog.as_ref()\n    }\n\n    pub fn load(&self) -> Result<Dog, String> {\n        Err(String::new())\n    }\n\n    pub fn find(&self, slot: Slot) {\n        if let Some(p) = self.dog() {\n            p.bark();\n        }\n        match self.load() {\n            Ok(found) => found.fetch(),\n            Err(e) => {\n                e.len();\n            }\n        }\n        match slot {\n            Slot::Full(inner) => inner.feed(),\n            Slot::Empty => {}\n        }\n        while let Some(next) = &self.dog {\n            next.walk();\n        }\n    }\n}\n"),
        ("Zoo.swift", "class Cat {\n    func purr() {}\n    func nap() {}\n}\n\nclass Zoo {\n    var cat: Cat?\n\n    func load() -> Cat? { cat }\n\n    func find() {\n        if let p = load() {\n            p.purr()\n        }\n        guard let q = cat else { return }\n        q.nap()\n    }\n}\n"),
    ]);
    // every call that reaches a method of each animal, whoever makes it
    let reached = |prefix: &str| -> BTreeSet<&str> {
        got.iter()
            .filter(|(_, to, _)| to.starts_with(prefix))
            .map(|(_, to, _)| to.as_str())
            .collect()
    };
    let want: BTreeSet<&str> = ["owner_pet_isnew", "owner_pet_label"].into_iter().collect();
    assert_eq!(reached("owner_pet_"), want, "{got:#?}");
    let want: BTreeSet<&str> = ["keeper_animal_isnew", "keeper_animal_label"].into_iter().collect();
    assert_eq!(reached("keeper_animal_"), want, "{got:#?}");
    let want: BTreeSet<&str> =
        ["yard_dog_bark", "yard_dog_feed", "yard_dog_fetch", "yard_dog_walk"].into_iter().collect();
    assert_eq!(reached("yard_dog_"), want, "{got:#?}");
    let want: BTreeSet<&str> = ["zoo_cat_nap", "zoo_cat_purr"].into_iter().collect();
    assert_eq!(reached("zoo_cat_"), want, "{got:#?}");
}

#[test]
fn types_a_declaration_writes_and_the_overload_a_chain_asks_for() {
    // a Go package variable and a Kotlin property are what their declaration
    // writes, whatever they are assigned; a Kotlin constructor parameter with
    // no `val` is the parameter in the class header, not the function of its
    // name; of two `reply`s the one whose result has what is asked next is
    // called; and a C# name is looked up in the namespaces around the file's
    let got = calls_conf("declaredtypes", &[
        ("rooms.go", "package main\n\ntype Manager struct{}\n\nfunc NewRoomManager() *Manager { return &Manager{} }\n\nfunc (m *Manager) Submit(id string) {}\n\nvar roomManager *Manager\n\nfunc setup() {\n\troomManager = NewRoomManager()\n\troomManager.Submit(\"a\")\n}\n"),
        ("Spec.kt", "package shop\n\nclass TagMap\n\nclass Kind {\n    fun implicitModifiers(): Int = 1\n}\n\nclass Builder {\n    val kind: Kind = Kind()\n    fun buildTagMap(): TagMap = TagMap()\n}\n\nclass Spec private constructor(builder: Builder, private val tagMap: TagMap = builder.buildTagMap()) {\n    val kind: Kind = builder.kind\n\n    fun emit() {\n        kind.implicitModifiers()\n    }\n\n    companion object {\n        fun builder(name: String): Builder = Builder()\n    }\n}\n"),
        ("Result.java", "class Reply<T> {\n    boolean isSuccessful() { return true; }\n}\n\nfinal class Result<T> {\n    static <T> Result<T> reply(Reply<T> reply) { return new Result<>(); }\n\n    Reply<T> reply() { return null; }\n}\n\nclass Use {\n    void check(Result<String> result) {\n        result.reply().isSuccessful();\n    }\n}\n"),
        ("app/features/users/UserHelpers.cs", "namespace App.Features.Users;\n\npublic static class UserHelpers {\n    public static int CreateDefaultUser(object fixture) => 1;\n}\n"),
        ("app/features/articles/ListTests.cs", "namespace App.Features.Articles;\n\npublic class ListTests {\n    public void Run() {\n        Users.UserHelpers.CreateDefaultUser(this);\n    }\n}\n"),
    ]);
    let has = |from: &str, to: &str, conf: &str| {
        got.contains(&(from.to_string(), to.to_string(), conf.to_string()))
    };
    assert!(has("setup()", "rooms_manager_submit", "EXTRACTED"), "{got:#?}");
    assert!(has(".emit()", "spec_kind_implicitmodifiers", "EXTRACTED"), "{got:#?}");
    assert!(has("Spec", "spec_builder_buildtagmap", "EXTRACTED"), "{got:#?}");
    // (the result of the `reply` that takes no argument: a choice between
    // overloads the chain made, so a guess)
    assert!(has(".check()", "result_reply_issuccessful", "INFERRED"), "{got:#?}");
    assert!(
        has(".Run()", "app_features_users_userhelpers_userhelpers_createdefaultuser", "EXTRACTED"),
        "{got:#?}"
    );
}

#[test]
fn a_call_with_type_arguments_is_of_the_generic_callable() {
    // `c.Get<int>(r)` writes a type argument: the callable that declares
    // one. `c.Get(r)` writes none, and between `Get(Request)` and its
    // generic twin of the same parameters the plain one is called. Where the
    // parameters differ, in their type arguments too, the arguments decide
    // as before, or nothing does
    let got = calls_conf("generictwins", &[(
        "Calls.cs",
        "class Request {}\n\nclass Client {\n    public int Get(Request r) => 1;\n    public T Get<T>(Request r) => default;\n    public T Get<T>(string resource) => default;\n}\n\nclass Fixture {\n    public Task<T> Send<T>(IRequest<T> request) => null;\n    public Task Send(IRequest request) => null;\n}\n\nclass Use {\n    void Plain(Client c, Request r) {\n        c.Get(r);\n    }\n\n    void Generic(Client c, Request r) {\n        c.Get<int>(r);\n    }\n\n    void ByName(Client c) {\n        c.Get<int>(\"x\");\n    }\n\n    void Either(Fixture f, Request r) {\n        f.Send(r);\n    }\n}\n",
    )]);
    let from = |label: &str| -> Vec<(&str, &str)> {
        got.iter()
            .filter(|(from, _, _)| from == label)
            .map(|(_, to, conf)| (to.as_str(), conf.as_str()))
            .collect()
    };
    assert_eq!(from(".Plain()"), [("calls_client_get", "EXTRACTED")], "{got:#?}");
    assert_eq!(from(".Generic()"), [("calls_client_get_2", "EXTRACTED")], "{got:#?}");
    assert_eq!(from(".ByName()"), [("calls_client_get_3", "EXTRACTED")], "{got:#?}");
    // (`Send<T>(IRequest<T>)` and `Send(IRequest)` take different things:
    // the argument's type would say which, and the walk does not know it)
    assert_eq!(
        from(".Either()"),
        [("calls_fixture_send", "INFERRED"), ("calls_fixture_send_2", "INFERRED")],
        "{got:#?}"
    );
}

#[test]
fn primary_constructors_returned_objects_properties_and_top_level_programs() {
    // C# primary constructor parameters are typed names of the class; a
    // name taken out of the object a hook returns is the function it names;
    // a Python `@property` read with more after it is what it returns; and a
    // C# top-level variable that names nothing in sight, called by an
    // extension's name, is that extension's receiver — never a library's
    // static class (`HttpUtility.UrlEncode`)
    let got = calls_conf("returnedmembers", &[
        ("Handler.cs", "namespace App;\n\npublic class ConduitContext {\n    public int SaveChangesAsync() => 1;\n}\n\npublic class QueryHandler(ConduitContext context) {\n    public int Handle() {\n        return context.SaveChangesAsync();\n    }\n}\n"),
        ("Services.cs", "namespace App;\n\npublic static class ServicesExtensions {\n    public static IServiceCollection AddConduit(this IServiceCollection services) => services;\n    public static string UrlEncode(this string input) => input;\n}\n"),
        ("Program.cs", "using App;\n\nvar builder = WebApplication.CreateBuilder(args);\nbuilder.Services.AddConduit();\nvar encoded = HttpUtility.UrlEncode(\"x\");\n"),
        ("web/useToast.ts", "const useCustomToast = () => {\n  const showSuccessToast = (description: string) => {\n    return description\n  }\n  const unused = () => 1\n  return { showSuccessToast, hide: unused }\n}\nexport default useCustomToast\n"),
        ("web/Delete.tsx", "import useCustomToast from \"./useToast\"\n\nconst DeleteUser = () => {\n  const { showSuccessToast, hide } = useCustomToast()\n  const onDone = () => {\n    showSuccessToast(\"deleted\")\n    hide()\n  }\n  return onDone\n}\nexport default DeleteUser\n"),
        ("client.py", "class Cookies:\n    def extract_cookies(self, response):\n        return None\n\n\nclass Client:\n    @property\n    def cookies(self) -> Cookies:\n        return Cookies()\n\n    def send(self, response):\n        self.cookies.extract_cookies(response)\n"),
    ]);
    let has = |from: &str, to: &str, conf: &str| {
        got.contains(&(from.to_string(), to.to_string(), conf.to_string()))
    };
    assert!(has(".Handle()", "handler_conduitcontext_savechangesasync", "EXTRACTED"), "{got:#?}");
    assert!(has("Program.cs", "services_servicesextensions_addconduit", "INFERRED"), "{got:#?}");
    assert!(
        !got.iter().any(|(_, to, _)| to == "services_servicesextensions_urlencode"),
        "{got:#?}"
    );
    assert!(
        has("onDone()", "web_usetoast_usecustomtoast_showsuccesstoast", "INFERRED"),
        "{got:#?}"
    );
    assert!(has("onDone()", "web_usetoast_usecustomtoast_unused", "INFERRED"), "{got:#?}");
    assert!(has(".send()", "client_cookies_extract_cookies", "EXTRACTED"), "{got:#?}");
}

#[test]
fn a_cast_says_what_a_local_is() {
    // `(Foo)x`, `x as Foo`, `<Foo>x`: the type the cast writes, in each
    // language that writes one
    let got = calls_conf("casts", &[
        ("Use.cs", "class Box {\n    public int Open() => 1;\n    public int Shut() => 1;\n}\n\nclass Use {\n    void Run(object o) {\n        var a = (Box)o;\n        var b = o as Box;\n        a.Open();\n        b.Shut();\n    }\n}\n"),
        ("Use.java", "class Lid {\n    int lift() { return 1; }\n}\n\nclass UseLid {\n    void run(Object o) {\n        var a = (Lid) o;\n        a.lift();\n    }\n}\n"),
        ("use.ts", "class Cup {\n  fill() { return 1 }\n  pour() { return 1 }\n}\n\nfunction run(o: unknown) {\n  const a = o as Cup\n  const b = <Cup>o\n  a.fill()\n  b.pour()\n}\n"),
        ("Use.kt", "class Jar {\n    fun seal() = 1\n    fun crack() = 1\n}\n\nfun run(o: Any) {\n    val a = o as Jar\n    val b = o as? Jar\n    a.seal()\n    b?.crack()\n}\n"),
    ]);
    for target in [
        "use_cs_box_open",
        "use_cs_box_shut",
        "use_java_lid_lift",
        "use_ts_cup_fill",
        "use_ts_cup_pour",
        "use_kt_jar_seal",
        "use_kt_jar_crack",
    ] {
        assert!(
            got.iter().any(|(_, to, conf)| to == target && conf == "EXTRACTED"),
            "{target}: {got:#?}"
        );
    }
}

#[test]
fn lombok_accessors_read_and_write_their_fields() {
    // `@Data` / `@Getter` / `@Setter` write accessors the source does not:
    // `getTags()` reads the field `tags`, `setTags(…)` writes it; a class
    // without the annotation has no such accessor
    let got = edges("lombok", &[
        ("Filter.java", "import lombok.Data;\n\n@Data\nclass Filter {\n    private String tags;\n    private boolean active;\n}\n"),
        ("Plain.java", "class Plain {\n    private String name;\n}\n"),
        ("Use.java", "class Use {\n    void run(Filter filter, Plain plain) {\n        filter.getTags();\n        filter.isActive();\n        filter.setTags(\"a\");\n        plain.getName();\n    }\n}\n"),
    ]);
    has(
        &got,
        &[(".run()", "reads", "tags"), (".run()", "reads", "active"), (".run()", "writes", "tags")],
    );
    assert!(!got.iter().any(|(_, r, t)| r == "reads" && t == "name"), "{got:#?}");
}

#[test]
fn laravels_authenticated_user_is_the_authenticatable_model() {
    let got = calls_conf("laravelauth", &[
        ("app/Models/User.php", "<?php\nnamespace App\\Models;\n\nuse Illuminate\\Foundation\\Auth\\User as Authenticatable;\n\nclass User extends Authenticatable\n{\n    public function articles() { return 1; }\n}\n"),
        ("app/Http/Controllers/ArticleController.php", "<?php\nnamespace App\\Http\\Controllers;\n\nclass ArticleController\n{\n    public function store()\n    {\n        return auth()->user()->articles();\n    }\n}\n"),
    ]);
    assert!(
        got.iter().any(|(from, to, conf)| from == ".store()"
            && to == "app_models_user_user_articles"
            && conf == "INFERRED"),
        "{got:#?}"
    );
}

#[test]
fn a_rust_error_binding_and_a_name_a_prelude_passes_on() {
    // `Err(e)` binds a local the source gives no type: a distinctive method
    // name says what it is, and the file that defines it is in sight through
    // the `pub use` of a prelude the caller star-imports
    let got = calls_conf("rusterr", &[
        ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\n"),
        ("src/lib.rs", "pub mod error;\npub mod prelude;\npub mod app;\n"),
        ("src/error.rs", "pub struct Error;\n\nimpl Error {\n    pub fn error_response(&self) -> u16 { 500 }\n}\n"),
        ("src/prelude.rs", "pub use crate::error::Error;\n"),
        ("src/app.rs", "use crate::prelude::*;\n\npub fn handle(res: Result<u16, Error>) -> u16 {\n    match res {\n        Ok(v) => v,\n        Err(e) => e.error_response(),\n    }\n}\n"),
    ]);
    assert!(
        got.iter()
            .any(|(from, to, _)| from == "handle()" && to == "src_error_error_error_response"),
        "{got:#?}"
    );
}

#[test]
fn swift_implicit_members_of_closure_initializers_library_types_and_memberwise_inits() {
    let got = calls_conf("swiftplaces", &[(
        "a.swift",
        "import Foundation\n\nstruct HTTPHeader {\n    static func contentType(_ value: String) -> HTTPHeader { HTTPHeader() }\n    static func userAgent(_ value: String) -> HTTPHeader { HTTPHeader() }\n    static let defaultAgent: HTTPHeader = {\n        return .userAgent(\"x\")\n    }()\n}\n\nstruct HTTPHeaders {\n    mutating func update(_ header: HTTPHeader) {}\n}\n\nextension URLRequest {\n    var headers: HTTPHeaders {\n        get { HTTPHeaders() }\n        set {}\n    }\n}\n\nextension DispatchQueue {\n    static func completionQueue(for id: Int) -> DispatchQueue { .main }\n}\n\nstruct Endpoint {\n    struct Path {\n        static func status(_ code: Int) -> Path { Path() }\n    }\n\n    var path = Path.status(200)\n}\n\nfunc respond(on queue: DispatchQueue) {}\n\nfunc encode(into request: URLRequest) {\n    var request = request\n    request.headers.update(.contentType(\"json\"))\n    respond(on: .completionQueue(for: 1))\n    _ = Endpoint(path: .status(404))\n}\n",
    )]);
    for target in [
        "a_httpheader_useragent",
        "a_httpheader_contenttype",
        "a_completionqueue",
        "a_endpoint_path_status",
    ] {
        assert!(got.iter().any(|(_, to, _)| to == target), "{target}: {got:#?}");
    }
}

#[test]
fn rspec_lets_subjects_and_configured_helpers() {
    // `let(:conn) { … }` is a method of the block it is written in: the
    // innermost around a use, none outside; what its block gives is its
    // result. `config.include M` puts M's methods in every spec, not in the
    // library's own files
    let got = calls_conf("rspeclet", &[
        ("lib/client.rb", "class Client\n  def initialize(x); end\n  def fetch; end\n  def build; end\nend\n\nclass Other\n  def conn; end\nend\n"),
        ("lib/plain.rb", "def run\n  helper_call\nend\n"),
        ("spec/support/helpers.rb", "module Shop\n  module Helpers\n    def helper_call; end\n  end\nend\n\nRSpec.configure do |config|\n  config.include Shop::Helpers, type: :integration\nend\n"),
        ("spec/client_spec.rb", "shared_examples \"x\" do\n  it { conn.build }\nend\n\ndescribe Client do\n  subject { conn }\n  context \"a\" do\n    let(:conn) { Client.new(1) }\n    subject(:request) { conn.build }\n    it(\"a\") { conn.fetch }\n  end\n  context \"b\" do\n    let(:conn) { Other.new }\n    it(\"b\") { conn.conn }\n  end\n  it \"c\" do\n    helper_call\n  end\nend\n"),
    ]);
    let has = |from: &str, to: &str| got.iter().any(|(f, t, _)| f == from && t == to);
    // the two `let(:conn)` are two definitions, each the one its block sees
    assert!(has("conn()", "lib_client_client"), "{got:#?}");
    assert!(has("conn()", "lib_client_other"), "{got:#?}");
    assert!(has("client_spec.rb", "spec_client_spec_conn"), "{got:#?}");
    assert!(has("client_spec.rb", "spec_client_spec_conn_2"), "{got:#?}");
    assert!(has("client_spec.rb", "lib_client_client_fetch"), "{got:#?}");
    assert!(has("client_spec.rb", "lib_client_other_conn"), "{got:#?}");
    assert!(has("request()", "lib_client_client_build"), "{got:#?}");
    assert!(has("client_spec.rb", "spec_support_helpers_shop_helpers_helper_call"), "{got:#?}");
    assert!(!has("run()", "spec_support_helpers_shop_helpers_helper_call"), "{got:#?}");
    // `subject { conn }` declares; it does not call itself. A use outside
    // every block that declares the name (the outer subject, shared
    // examples) names nothing: which `conn` runs is the example's
    assert!(!has("subject()", "spec_client_spec_subject"), "{got:#?}");
    let at_l2 =
        got.iter().filter(|(f, t, _)| f == "client_spec.rb" && t == "lib_client_client_build");
    assert_eq!(at_l2.count(), 0, "{got:#?}");
}

#[test]
fn cpp_plain_declarations_and_misread_constructions_are_locals() {
    // `Ledger book;` is a local of its type; `Pool pool(book);` beside the
    // local `book` is a variable constructed from it, which the grammar reads
    // as the declaration of a function `pool`
    let got = calls_conf("cpplocals", &[
        ("src/shop.h", "namespace shop {\nclass Ledger {\n  public:\n    void settle();\n};\nclass Pool {\n  public:\n    explicit Pool(Ledger& l);\n    int Submit(int x);\n};\nint pool(int);\nvoid Submit();\n}\n"),
        ("src/other.h", "class Other {\n  public:\n    void settle();\n};\n"),
        ("test/use.cpp", "#include \"../src/shop.h\"\n#include \"../src/other.h\"\nvoid run() {\n    shop::Ledger book;\n    book.settle();\n    shop::Pool pool(book);\n    pool.Submit(1);\n    int helper(shop::Ledger);\n}\n"),
    ]);
    let has = |from: &str, to: &str| got.iter().any(|(f, t, _)| f == from && t == to);
    assert!(has("run()", "src_shop_ledger_settle"), "{got:#?}");
    assert!(!has("run()", "src_other_other_settle"), "{got:#?}");
    assert!(has("run()", "src_shop_pool"), "{got:#?}");
    assert!(has("run()", "src_shop_pool_pool"), "{got:#?}");
    assert!(has("run()", "src_shop_pool_submit"), "{got:#?}");
    // the local hides the functions of its name
    assert!(!has("run()", "src_shop_pool_2"), "{got:#?}");
    assert!(!has("run()", "src_shop_submit"), "{got:#?}");
    // no node for the misread declaration; a real one keeps its node
    assert!(!got.iter().any(|(f, _, _)| f == "pool()"), "{got:#?}");
}

#[test]
fn cpp_a_namespace_is_every_block_that_opens_it() {
    // `shop::File` is looked up in every `namespace shop { }`, not only the
    // block the caller's file opens; a name called is the function of that
    // name, a name with `::` after it the class
    let got = calls_conf("cppns", &[
        ("include/file.h", "namespace shop {\nstruct File {\n    explicit File(int p) {}\n};\n}\n"),
        ("include/async.h", "namespace shop {\ntemplate <class Fn> auto task(Fn fn) { return fn(); }\nclass task {\n  public:\n    static void stop() {}\n};\nvoid run() {}\n}\n"),
        ("include/other.h", "namespace other {\nstruct File {\n    explicit File(int p) {}\n};\nvoid run() {}\n}\n"),
        // a method defined for a type inside a block of the namespace is the
        // type's: `shop::run()` is not `Session::run`
        ("base/session.cpp", "#include \"../include/async.h\"\nnamespace shop {\nclass Session {\n  public:\n    void run();\n};\nvoid Session::run() {}\n}\n"),
        ("test/use.cpp", "#include \"../include/file.h\"\n#include \"../include/async.h\"\n#include \"../include/other.h\"\nnamespace shop {\nvoid here();\n}\nvoid go() {\n    auto f = shop::File(1);\n    shop::run();\n    shop::task([] { return 1; });\n    shop::task::stop();\n}\n"),
    ]);
    let has = |to: &str| got.iter().any(|(f, t, _)| f == "go()" && t == to);
    assert!(has("include_file_file"), "{got:#?}");
    assert!(has("include_file_file_file"), "{got:#?}");
    assert!(!has("include_other_file"), "{got:#?}");
    assert!(has("include_async_run"), "{got:#?}");
    assert!(!has("include_other_run"), "{got:#?}");
    assert!(!has("base_session_session_run"), "{got:#?}");
    // the function, not the class of its name
    assert!(has("include_async_task"), "{got:#?}");
    assert!(!has("include_async_task_2"), "{got:#?}");
    assert!(has("include_async_task_stop"), "{got:#?}");
}

#[test]
fn cpp_aliases_and_specializations_name_their_template() {
    // `using Cancellable = Wrapper<int, true>` is the specialization its
    // arguments fit; a bare `Wrapper` does not say which one, so a member
    // only one specialization declares is that one's, `INFERRED`; a
    // deduction guide declares no function
    let got = calls_conf("cppspec", &[
        ("include/wrap.h", "namespace shop {\ntemplate <typename T, bool cancellable = false>\nclass Wrapper;\ntemplate <typename T>\nclass Wrapper<T, false> {\n  public:\n    bool valid() const { return true; }\n    int wait() { return 0; }\n};\ntemplate <typename T>\nclass Wrapper<T, true> : public Wrapper<T, false> {\n  public:\n    int cancel() { return 0; }\n    int wait() { return 1; }\n};\ntemplate <typename T>\nWrapper(T&&, bool) -> Wrapper<T, true>;\n}\n"),
        ("include/other.h", "struct Other {\n    int cancel() { return 0; }\n};\n"),
        ("include/conn.h", "struct conn {\n    int fd;\n};\ntypedef struct conn conn_t;\nint close_conn(conn_t* c);\n"),
        ("test/use.cpp", "#include \"../include/wrap.h\"\n#include \"../include/other.h\"\nusing namespace shop;\nusing Cancellable = Wrapper<int, true>;\nusing Plain = Wrapper<int, false>;\nvoid exact() {\n    Cancellable c{1, true};\n    c.cancel();\n    c.wait();\n    Plain p{1};\n    p.wait();\n}\nvoid bare() {\n    Wrapper w{1, true};\n    w.cancel();\n    w.wait();\n}\n"),
    ]);
    let edge = |from: &str, to: &str| {
        got.iter().find(|(f, t, _)| f == from && t == to).map(|(_, _, c)| c.as_str())
    };
    assert_eq!(
        edge("exact()", "include_wrap_wrapper_t_true_cancel"),
        Some("EXTRACTED"),
        "{got:#?}"
    );
    assert_eq!(edge("exact()", "include_wrap_wrapper_t_true_wait"), Some("EXTRACTED"), "{got:#?}");
    assert_eq!(edge("exact()", "include_wrap_wrapper_t_false_wait"), Some("EXTRACTED"), "{got:#?}");
    assert_eq!(edge("exact()", "include_other_other_cancel"), None, "{got:#?}");
    // the bare name: `cancel` is one specialization's only
    assert_eq!(edge("bare()", "include_wrap_wrapper_t_true_cancel"), Some("INFERRED"), "{got:#?}");
    // `wait` both declare: which one is not known, so no edge names one
    assert_eq!(edge("bare()", "include_wrap_wrapper_t_false_wait"), None, "{got:#?}");
    assert_eq!(edge("bare()", "include_wrap_wrapper_t_true_wait"), None, "{got:#?}");
    // the guide is no function, and no call of it is made
    assert!(!got.iter().any(|(_, t, _)| t == "include_wrap_wrapper"), "{got:#?}");
}

#[test]
fn c_a_typedef_struct_is_the_struct_written_inside_it() {
    // `typedef struct reader { … } reader;` is the struct it writes, whose
    // members the alias holds no copy of; a bodiless `typedef struct conn
    // conn_t;` names `conn`; an anonymous struct's fields are the alias's.
    // A function returning a pointer types its parameters as any other.
    let files: &[(&str, &str)] = &[
        ("read.h", "typedef struct funcs {\n    void *(*create)(int);\n} funcs;\n\ntypedef struct reader {\n    funcs *fn;\n    int pos;\n} reader;\n\nstruct conn {\n    int fd;\n};\ntypedef struct conn conn_t;\n\ntypedef struct {\n    int port;\n} opts;\n\ntypedef struct other {\n    void *(*create)(int);\n    int pos;\n} other;\n"),
        ("read.c", "#include \"read.h\"\nvoid *run(reader *r, conn_t *c, opts *o) {\n    r->pos = c->fd + o->port;\n    return r->fn->create(1);\n}\n"),
    ];
    let calls = calls_conf("ctypedef", files);
    assert!(
        calls.contains(&("run()".into(), "read_h_funcs_funcs_create".into(), "EXTRACTED".into())),
        "{calls:#?}"
    );
    assert!(!calls.iter().any(|(_, t, _)| t == "read_h_other_other_create"), "{calls:#?}");
    let got = edges("ctypedef2", files);
    has(
        &got,
        &[
            ("run()", "writes", "pos"),
            ("run()", "reads", "fd"),
            ("run()", "reads", "port"),
            ("run()", "reads", "fn"),
        ],
    );
}

#[test]
fn c_an_extern_variable_declares_the_definition_elsewhere() {
    // the header's `extern allocs fns;` puts `fns` and its type in scope for
    // the header's own inline functions; it is no node: reads go to the
    // definition in the `.c` file
    let files: &[(&str, &str)] = &[
        // (inside an `#ifndef`, as a platform guard writes it)
        ("alloc.h", "#ifdef __cplusplus\nextern \"C\" {\n#endif\ntypedef struct allocs {\n    void *(*mallocFn)(int);\n} allocs;\n\n#ifndef _WIN32\nextern allocs fns;\n\nhi_static hi_inline\nvoid *hi_free(void *p) {\n    return p;\n}\n\nstatic inline void *hi_malloc(int n) {\n    return fns.mallocFn(n);\n}\n#endif\n#ifdef __cplusplus\n}\n#endif\n"),
        ("alloc.c", "#include \"alloc.h\"\nallocs fns = { 0 };\n"),
    ];
    let calls = calls_conf("cextern", files);
    assert!(
        calls.contains(&(
            "hi_malloc()".into(),
            "alloc_h_allocs_allocs_mallocfn".into(),
            "EXTRACTED".into()
        )),
        "{calls:#?}"
    );
    let dir = project("cextern2", files);
    let (g, _) = build_graph(&BuildOptions::new(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let ids: Vec<&str> =
        g["nodes"].as_array().unwrap().iter().filter_map(|n| n["id"].as_str()).collect();
    assert!(ids.contains(&"alloc_c_fns") && !ids.contains(&"alloc_h_fns"), "{ids:?}");
    // macro words above a function are no variable
    assert!(!ids.contains(&"alloc_h_hi_inline"), "{ids:?}");
    let reads = g["links"].as_array().unwrap().iter().any(|e| {
        e["relation"] == "reads"
            && e["source"] == "alloc_h_hi_malloc"
            && e["target"] == "alloc_c_fns"
    });
    assert!(reads);
}

#[test]
fn c_a_prototype_is_a_declaration_node_and_calls_reach_the_definition() {
    // a header prototype, a `static` prototype at the top of its file and a
    // C++ method declared in its class are nodes marked `declaration`; the
    // definitions are not, and a call of the name reaches the definition
    let files: &[(&str, &str)] = &[
        ("twice.h", "int twice(int x);\n"),
        ("twice.c", "#include \"twice.h\"\nstatic int helper(int x);\n\nint twice(int x) {\n    return helper(x) * 2;\n}\n\nstatic int helper(int x) {\n    return x;\n}\n"),
        ("main.c", "#include \"twice.h\"\nint main(void) {\n    return twice(1);\n}\n"),
        ("box.hpp", "class Box {\npublic:\n    int size() const;\n};\n"),
        ("box.cpp", "#include \"box.hpp\"\nint Box::size() const {\n    return 1;\n}\n"),
    ];
    let dir = project("cdecl", files);
    let (g, _) = build_graph(&BuildOptions::new(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let nodes = g["nodes"].as_array().unwrap();
    let declared: BTreeSet<String> = nodes
        .iter()
        .filter(|n| n["declaration"] == true)
        .map(|n| n["id"].as_str().unwrap().to_string())
        .collect();
    let want: BTreeSet<String> = ["twice_h_twice", "twice_c_helper", "box_hpp_box_size"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(declared, want, "{nodes:#?}");
    // the key is written only where it is true
    assert!(nodes.iter().all(|n| n.get("declaration").is_none_or(|v| v == true)));
    let calls: BTreeSet<(String, String)> = g["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["relation"] == "calls")
        .map(|e| (e["source"].as_str().unwrap().into(), e["target"].as_str().unwrap().into()))
        .collect();
    for (s, t) in [("main_main", "twice_c_twice"), ("twice_c_twice", "twice_c_helper_2")] {
        assert!(calls.contains(&(s.into(), t.into())), "missing {s} -calls-> {t} in {calls:#?}");
    }
    assert!(calls.iter().all(|(_, t)| !declared.contains(t)), "{calls:#?}");
}

#[test]
fn c_a_function_put_in_a_slot_is_what_the_slot_dispatches_to() {
    // a struct of function pointers is an interface; what an initializer
    // (by name or by position, data fields counted) or an assignment puts
    // in a slot is an implementation of it. NULL, a library's function and
    // a data field give nothing
    let got = edges("cslots", &[
        ("net.h", "typedef struct funcs {\n    int (*close)(int);\n    int size;\n    int (*read)(int);\n} funcs;\ntypedef struct ctx {\n    funcs f;\n    funcs *fp;\n} ctx;\n"),
        // a field of an anonymous struct type: its members are the body's
            ("ev.h", "typedef struct actx {\n    void *data;\n    struct {\n        void *data;\n        void (*addRead)(void *);\n    } ev;\n} actx;\nvoid addReadImpl(void *p) {}\nvoid attach(actx *ac) {\n    ac->ev.addRead = addReadImpl;\n}\nvoid go(actx *ac) {\n    ac->ev.addRead(ac->ev.data);\n}\n"),
            ("net.c", "#include \"net.h\"\nint netClose(int x) { return x; }\nint netRead(int x) { return x; }\nint posClose(int x) { return x; }\nint posRead(int x) { return x; }\nint setRead(int x) { return x; }\nint setClose(int x) { return x; }\nint three = 3;\nstatic funcs byName = { .close = netClose, .read = netRead };\nstatic funcs byPos = { posClose, three, posRead };\nstatic funcs none = { .close = NULL, .read = abort };\nvoid set(ctx *c) {\n    c->f.read = setRead;\n    c->fp->close = setClose;\n    c->f.size = three;\n}\nint use(ctx *c) {\n    return c->fp->read(1);\n}\n"),
    ]);
    has(
        &got,
        &[
            (".close()", "dispatches_to", "netClose()"),
            (".read()", "dispatches_to", "netRead()"),
            (".close()", "dispatches_to", "posClose()"),
            (".read()", "dispatches_to", "posRead()"),
            (".read()", "dispatches_to", "setRead()"),
            (".close()", "dispatches_to", "setClose()"),
            ("use()", "calls", ".read()"),
            (".addRead()", "dispatches_to", "addReadImpl()"),
            ("go()", "calls", ".addRead()"),
        ],
    );
    let wrong = |to: &str| got.iter().any(|(_, r, t)| r == "dispatches_to" && t == to);
    assert!(!wrong("three") && !wrong("abort"), "{got:#?}");
    assert!(!got.iter().any(|(f, r, _)| f == "size" && r == "dispatches_to"), "{got:#?}");
    // positional: `three` is the data field's, so `posRead` is `read`'s
    assert!(
        !got.contains(&(".close()".into(), "dispatches_to".into(), "posRead()".into())),
        "{got:#?}"
    );
}

#[test]
fn js_this_and_what_a_framework_hands_a_function() {
    // express builds its own request and response objects: a handler's
    // untyped `req` / `res` is one of them (`INFERRED`), and what the app
    // adds to `app.response` too
    let got = calls_conf("jsframework", &[
        ("lib/request.js", "var http = require('http');\nvar req = Object.create(http.IncomingMessage.prototype);\nmodule.exports = req;\nreq.is = function is(types) { return types; };\n"),
        ("lib/response.js", "var http = require('http');\nvar res = Object.create(http.ServerResponse.prototype);\nmodule.exports = res;\nres.redirect = function redirect(url) { return url; };\n"),
        ("lib/application.js", "var app = exports = module.exports = {};\napp.route = function route(path) { return path; };\n['get', 'put'].forEach(function (method) {\n  app[method] = function (path) {\n    return this.route(path);\n  };\n});\n"),
        ("lib/view.js", "function View(name) {\n  this.path = this.lookup(name);\n}\nView.prototype.lookup = function lookup(name) { return name; };\n"),
        ("examples/index.js", "var app = require('../lib/application');\napp.response.message = function (msg) { return msg; };\n"),
        ("test/req.js", "var app = require('../lib/application');\napp.use(function (req, res) {\n  req.is('json');\n  res.redirect('/');\n  res.message('hi');\n});\n"),
    ]);
    let has = |from: &str, to: &str| {
        got.iter().find(|(f, t, _)| f == from && t == to).map(|(_, _, c)| c.clone())
    };
    assert_eq!(has("req.js", "lib_request_is").as_deref(), Some("INFERRED"), "{got:#?}");
    assert_eq!(has("req.js", "lib_response_redirect").as_deref(), Some("INFERRED"), "{got:#?}");
    assert_eq!(has("req.js", "examples_index_message").as_deref(), Some("INFERRED"), "{got:#?}");
    // `this` in `app[method] = function` is `app`; in an ES5 constructor,
    // its prototype's functions
    assert_eq!(
        has("application.js", "lib_application_route").as_deref(),
        Some("EXTRACTED"),
        "{got:#?}"
    );
    assert_eq!(has("View()", "lib_view_lookup").as_deref(), Some("EXTRACTED"), "{got:#?}");

    // a project that builds no request object: `req` is the framework's
    let other = calls_conf(
        "jsframework2",
        &[("lib/users.js", "exports.logout = function logout(req, res) {\n  req.logout();\n};\n")],
    );
    assert!(!other.iter().any(|(_, t, _)| t == "lib_users_logout"), "{other:#?}");
}

#[test]
fn js_a_mongoose_document_has_its_schemas_methods() {
    // `this` in a callback a schema is handed runs on a document; `new
    // Article(…)` of `mongoose.model('Article')` is one, of the schema the
    // model is registered with
    let got = calls_conf("jsmongoose", &[
        ("app/models/user.js", "const mongoose = require('mongoose');\nconst Schema = mongoose.Schema;\nconst UserSchema = new Schema({});\nUserSchema.path('name').validate(function (name) {\n  if (this.skipValidation()) return true;\n  return name;\n});\nUserSchema.methods = {\n  skipValidation: function () { return false; }\n};\nmongoose.model('User', UserSchema);\n"),
        ("app/models/article.js", "const mongoose = require('mongoose');\nconst ArticleSchema = new mongoose.Schema({});\nArticleSchema.methods = {\n  uploadAndSave: function (file) { return file; }\n};\nmongoose.model('Article', ArticleSchema);\n"),
        ("app/controllers/articles.js", "const mongoose = require('mongoose');\nconst Article = mongoose.model('Article');\nexports.create = function (req, res) {\n  const article = new Article(req.body);\n  return article.uploadAndSave(req.file);\n};\n"),
        // the document a model's static hands its callback (second parameter)
        ("config/passport.js", "const mongoose = require('mongoose');\nconst User = mongoose.model('User');\nUser.findOne({}, function (err, user) {\n  user.skipValidation();\n});\n"),
        // a callback a non-schema call is handed: its `this` is not a document
        ("app/other.js", "const emitter = require('events');\nemitter.on('x', function () {\n  this.uploadAndSave();\n});\n"),
    ]);
    let has = |from: &str, to: &str| {
        got.iter().find(|(f, t, _)| f == from && t == to).map(|(_, _, c)| c.clone())
    };
    assert_eq!(
        has("user.js", "app_models_user_skipvalidation").as_deref(),
        Some("INFERRED"),
        "{got:#?}"
    );
    assert_eq!(
        has("passport.js", "app_models_user_skipvalidation").as_deref(),
        Some("INFERRED"),
        "{got:#?}"
    );
    assert_eq!(
        has("create()", "app_models_article_uploadandsave").as_deref(),
        Some("INFERRED"),
        "{got:#?}"
    );
    assert!(!got.iter().any(|(f, t, _)| f == "other.js" && t.starts_with("app_")), "{got:#?}");
}

#[test]
fn rust_field_beside_a_method_of_its_name() {
    // `self.input.fill()`: read without a call, `input` is the field, not
    // the trait method of the same name beside it
    let got = edges("rs-field-method", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n"),
        ("src/lib.rs", "mod buf;\nmod util;\n"),
        ("src/util.rs", "pub struct ConsumeBuf {\n    filled: usize,\n}\n\nimpl ConsumeBuf {\n    pub fn fill(&mut self) {\n        self.filled += 1;\n    }\n}\n"),
        ("src/buf.rs", "use crate::util::ConsumeBuf;\n\npub trait Buffers {\n    fn input(&self) -> &[u8];\n}\n\npub struct LazyBuffers {\n    input: ConsumeBuf,\n}\n\nimpl Buffers for LazyBuffers {\n    fn input(&self) -> &[u8] {\n        &[]\n    }\n}\n\nimpl LazyBuffers {\n    fn ensure(&mut self) {\n        self.input.fill();\n    }\n}\n"),
    ]);
    has(&got, &[(".ensure()", "calls", ".fill()")]);
}

#[test]
fn an_extension_for_a_library_type_on_a_receiver_the_walk_cannot_type() {
    // the receiver is a library's member, or a chain of them: the one
    // extension in sight written for a type the project does not define
    let cs = edges("cs-lib-ext", &[
        ("Shop/Text.cs", "namespace Shop.Extensions;\n\npublic static class Text {\n    public static string Squash(this string s) => s.Replace(\"_\", \"\");\n}\n"),
        ("Shop/Reader.cs", "using System.Xml.Linq;\nusing Shop.Extensions;\n\nnamespace Shop;\n\npublic class Reader {\n    public bool Same(XElement e, string name) {\n        return e.Name.LocalName.Squash() == name;\n    }\n}\n"),
    ]);
    has(&cs, &[(".Same()", "calls", ".Squash()")]);
    let kt = edges("kt-lib-ext", &[
        ("src/main/kotlin/app/ext/Strings.kt", "package app.ext\n\nfun String.isEmailValid(): Boolean = this.contains(\"@\")\n"),
        ("src/main/kotlin/app/domain/User.kt", "package app.domain\n\nimport app.ext.isEmailValid\nimport lib.Account\n\nclass Check(val account: Account) {\n    fun ok(): Boolean {\n        return account.owner.email.isEmailValid()\n    }\n}\n"),
    ]);
    has(&kt, &[(".ok()", "calls", "isEmailValid()")]);
}

#[test]
fn a_callback_no_definition_holds_has_locals_of_its_own() {
    // `test('…', () => { const client = new Client() })`: each callback is a
    // scope; `client` in one is not `client` in the next (both types have a
    // `run`, so only the local's type says which), and a callback inside
    // another sees the outer one's locals
    let ts = calls_conf("block-locals", &[
        ("src/client.ts", "export class Client {\n  run(): number {\n    return 1\n  }\n}\n\nexport class Server {\n  run(): number {\n    return 2\n  }\n  stop(): number {\n    return 3\n  }\n}\n"),
        ("test/client.test.ts", "import { Client, Server } from '../src/client'\n\ntest('sends', () => {\n  const client = new Client()\n  client.run()\n})\n\ntest('listens', () => {\n  const client = new Server()\n  client.run()\n})\n\ndescribe('outer', () => {\n  const shared = new Server()\n  it('inner', () => {\n    shared.stop()\n  })\n})\n"),
    ]);
    let has = |to: &str| ts.iter().any(|(from, t, _)| from == "client.test.ts" && t == to);
    assert!(has("src_client_client_run"), "{ts:#?}");
    assert!(has("src_client_server_run"), "{ts:#?}");
    assert!(has("src_client_server_stop"), "{ts:#?}");
    // a function written in a callback is a name of that callback and of
    // the ones inside it; a module wrapped in a function still calls its own
    let js = calls_conf("block-defs", &[
        ("test/helper.test.js", "describe('outer', () => {\n  const make = () => 1\n  it('inner', () => {\n    make()\n  })\n})\n"),
        ("lib/wrapped.js", "(function () {\n  function helper() {\n    return 1\n  }\n  function run() {\n    return helper()\n  }\n  run()\n})()\n"),
    ]);
    assert!(js.iter().any(|(_, t, _)| t == "test_helper_test_make"), "{js:#?}");
    assert!(js.iter().any(|(f, t, _)| f == "run()" && t == "lib_wrapped_helper"), "{js:#?}");
    assert!(js.iter().any(|(f, t, _)| f == "wrapped.js" && t == "lib_wrapped_run"), "{js:#?}");
    let rb = calls_conf("block-locals-rb", &[
        ("lib/conn.rb", "class Conn\n  def build_url\n    1\n  end\nend\n\nclass Pool\n  def build_url\n    2\n  end\nend\n"),
        ("spec/conn_spec.rb", "require_relative '../lib/conn'\n\nRSpec.describe Conn do\n  it 'builds' do\n    conn = Conn.new\n    conn.build_url\n  end\n\n  it 'pools' do\n    conn = Pool.new\n    conn.build_url\n  end\nend\n"),
    ]);
    assert!(rb.iter().any(|(_, t, _)| t == "lib_conn_conn_build_url"), "{rb:#?}");
    assert!(rb.iter().any(|(_, t, _)| t == "lib_conn_pool_build_url"), "{rb:#?}");
}

#[test]
fn ruby_a_reopened_class_has_what_its_other_opening_extends() {
    // `Shop::Order.register(…)` in a file that opens `class Order` again:
    // `extend Registry` is written where the class is declared
    let got = calls_conf("rb-reopened-extend", &[
        ("lib/shop/registry.rb", "module Shop\n  module Registry\n    def register(x)\n      x\n    end\n  end\nend\n"),
        ("lib/shop/order.rb", "require_relative 'registry'\n\nmodule Shop\n  class Order\n    extend Registry\n  end\nend\n"),
        ("lib/shop/order/json.rb", "require_relative '../order'\n\nmodule Shop\n  class Order\n    class Json\n    end\n  end\nend\n\nShop::Order.register(json: Shop::Order::Json)\n"),
        // a class written as a constant assigned `Struct.new(…) do … end`
        ("lib/shop/line.rb", "require_relative 'registry'\n\nmodule Shop\n  Line = Struct.new(:sku, :count) do\n    extend Registry\n  end\nend\n"),
        ("lib/shop/line/csv.rb", "require_relative '../line'\n\nShop::Line.register(csv: 1)\n"),
    ]);
    assert!(
        got.iter()
            .any(|(f, t, _)| f == "csv.rb" && t == "lib_shop_registry_shop_registry_register"),
        "{got:#?}"
    );
    assert!(
        got.iter()
            .any(|(f, t, _)| f == "json.rb" && t == "lib_shop_registry_shop_registry_register"),
        "{got:#?}"
    );
}

#[test]
fn a_function_declared_with_a_type_is_still_the_function_where_it_is_passed() {
    // `const first: Lookup = () => {}`: `first` is a definition; its written
    // type makes no local that hides it as a value
    let got = edges("ts-typed-fn-local", &[(
        "a.ts",
        "type Lookup = () => void\ndeclare const agent: any\n\nexport function run() {\n  const first: Lookup = () => {}\n  agent.normalize({ lookup: first })\n  first()\n}\n",
    )]);
    has(&got, &[("run()", "indirect_call", "first()"), ("run()", "calls", "first()")]);
}

#[test]
fn a_module_pattern_names_what_its_function_returns() {
    // `var Dataset = (function () { function Dataset() {} return Dataset })()`:
    // outside that function, `Dataset` is the function written in it
    let got = edges("js-module-pattern", &[(
        "lib/typeahead.js",
        "(function () {\n  var Dataset = (function () {\n    function Dataset(o) {\n      this.o = o\n    }\n    Dataset.extract = function extract(el) {\n      return el\n    }\n    return Dataset\n  })()\n  var Menu = (function () {\n    function Menu() {\n      this.dataset = new Dataset(1)\n      Dataset.extract(this)\n    }\n    return Menu\n  })()\n  return new Menu()\n})()\n",
    )]);
    has(
        &got,
        &[
            ("Menu()", "calls", "Dataset()"),
            ("Menu()", "calls", "extract()"),
            ("typeahead.js", "calls", "Menu()"),
        ],
    );
}

#[test]
fn rspec_shared_examples_see_the_lets_of_where_they_are_included() {
    // `request_stub` in `shared_examples 'a request'` is the `let` of the
    // block that says `it_behaves_like 'a request'`
    let got = calls_conf("rspec-shared", &[
        ("lib/stub.rb", "class Stub\n  def hit\n    1\n  end\nend\n"),
        ("spec/support/request.rb", "shared_examples 'a request' do\n  it 'hits' do\n    request_stub.hit\n  end\nend\n"),
        ("spec/adapter_spec.rb", "require_relative '../lib/stub'\n\ndescribe 'adapter' do\n  let(:request_stub) { Stub.new }\n\n  it_behaves_like 'a request'\nend\n"),
    ]);
    assert!(
        got.iter().any(|(f, t, _)| f == "request.rb" && t == "spec_adapter_spec_request_stub"),
        "{got:#?}"
    );
    assert!(got.iter().any(|(f, t, _)| f == "request.rb" && t == "lib_stub_stub_hit"), "{got:#?}");
}

#[test]
fn cpp_a_variable_constructed_from_a_call_is_no_function() {
    // `Random rnd(seed());`: the grammar reads a function `rnd` taking a
    // function; a call where a type would be is a variable's argument
    let got = edges("cpp-call-arg-variable", &[(
        "a.cc",
        "class Random {\n public:\n  explicit Random(int s) {}\n  int Next() { return 1; }\n};\n\nint seed() { return 3; }\n\nint run() {\n  Random rnd(seed());\n  return rnd.Next();\n}\n",
    )]);
    has(&got, &[("run()", "calls", "seed()"), ("run()", "calls", ".Next()")]);
    assert!(!got.iter().any(|(_, _, t)| t == "rnd()"), "{got:#?}");
}

#[test]
fn csharp_a_block_namespace_sees_the_namespaces_around_it() {
    // `namespace Shop.Core { … new NameInfo(…) }`: `NameInfo` is `Shop`'s
    let got = edges("cs-outer-namespace", &[
        ("NameInfo.cs", "namespace Shop\n{\n    public sealed class NameInfo\n    {\n        internal NameInfo(string a, string b)\n        {\n        }\n    }\n}\n"),
        ("Core/Ext.cs", "namespace Shop.Core\n{\n    static class Ext\n    {\n        public static NameInfo F()\n        {\n            return new NameInfo(\"a\", \"b\");\n        }\n    }\n}\n"),
    ]);
    has(&got, &[(".F()", "calls", "NameInfo"), (".F()", "references", "NameInfo")]);
    // `using Shop.Text;`: the namespace is every block that opens it, not
    // the one file a lookup happens to land on
    let got = edges("cs-namespace-blocks", &[
        ("Text/Sentence.cs", "namespace Shop.Text\n{\n    public class Sentence\n    {\n    }\n}\n"),
        ("Text/Wrapper.cs", "namespace Shop.Text\n{\n    public class Wrapper\n    {\n        public string Wrap() { return \"\"; }\n    }\n}\n"),
        ("Text/Usage.cs", "namespace Shop.Text\n{\n    public class Usage\n    {\n    }\n}\n"),
        ("Tests/T.cs", "using Shop.Text;\n\nnamespace Shop.Tests.Unit\n{\n    public class T\n    {\n        public void Run()\n        {\n            var w = new Wrapper();\n            w.Wrap();\n            var s = new Sentence();\n            var u = new Usage();\n        }\n    }\n}\n"),
    ]);
    has(
        &got,
        &[
            (".Run()", "calls", "Wrapper"),
            (".Run()", "calls", ".Wrap()"),
            (".Run()", "calls", "Sentence"),
            (".Run()", "calls", "Usage"),
        ],
    );
}

#[test]
fn rust_a_closure_in_a_macros_arguments_has_its_parameters_and_locals() {
    // `rgtest!(name, |mut cmd: TestCommand| { cmd.arg("x"); let d = Dir::new(); d.path() })`
    let got = edges("rs-macro-closure", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n"),
        ("src/lib.rs", "pub mod util;\n"),
        ("src/util.rs", "pub struct TestCommand;\n\nimpl TestCommand {\n    pub fn arg(&mut self, a: &str) -> &mut TestCommand {\n        self\n    }\n    pub fn run(&mut self) {}\n}\n\npub struct Dir;\n\nimpl Dir {\n    pub fn new() -> Dir {\n        Dir\n    }\n    pub fn path(&self) {}\n}\n"),
        ("tests/regression.rs", "use demo::util::{Dir, TestCommand};\n\nmacro_rules! rgtest {\n    ($name:ident, $fun:expr) => {\n        #[test]\n        fn $name() {}\n    };\n}\n\nrgtest!(first, |mut cmd: TestCommand| {\n    cmd.arg(\"a\").run();\n    let d = Dir::new();\n    d.path();\n});\n"),
    ]);
    has(
        &got,
        &[
            ("regression.rs", "calls", ".arg()"),
            ("regression.rs", "calls", ".run()"),
            ("regression.rs", "calls", ".path()"),
        ],
    );
}

#[test]
fn swift_a_stored_propertys_type_is_a_reference() {
    // `@Option var fav: ColorOptions`, `var second: ColorOptions?`
    let got = edges("swift-property-type", &[(
        "a.swift",
        "enum ColorOptions: String {\n  case red\n}\n\nstruct Shade {\n}\n\nstruct Color {\n  @Option(help: \"x\")\n  var fav: ColorOptions\n  var second: Shade?\n}\n",
    )]);
    has(&got, &[("Color", "references", "ColorOptions"), ("Color", "references", "Shade")]);
}

// --- the name-resolution rules `benchmarks/conformance.py` found missing ----
// Two types answer to the one method name in each: only the type says which.

/// `(source qualname, relation, target qualname)` of every non-containment
/// edge (a file's label where it has no qualname).
fn quals(name: &str, files: &[(&str, &str)]) -> BTreeSet<(String, String, String)> {
    let dir = project(name, files);
    let (g, _) = build_graph(&BuildOptions::new(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let named = |id: &str| {
        g["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["id"] == id)
            .map(|n| n["qualname"].as_str().or(n["label"].as_str()).unwrap_or("").to_string())
            .unwrap_or_default()
    };
    g["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| {
            !matches!(e["relation"].as_str(), Some("contains" | "method" | "case_of" | "defines"))
        })
        .map(|e: &Value| {
            (
                named(e["source"].as_str().unwrap()),
                e["relation"].as_str().unwrap().to_string(),
                named(e["target"].as_str().unwrap()),
            )
        })
        .collect()
}

#[track_caller]
fn lacks(got: &BTreeSet<(String, String, String)>, unwanted: &[(&str, &str, &str)]) {
    for (s, r, t) in unwanted {
        assert!(
            !got.contains(&(s.to_string(), r.to_string(), t.to_string())),
            "unwanted {s} -{r}-> {t} in {got:#?}"
        );
    }
}

const JAVA_TWO: &str = "package app;\n\nclass Repo {\n    int find() {\n        return 1;\n    }\n}\n\nclass Other {\n    int find() {\n        return 2;\n    }\n}\n\n";

#[test]
fn a_cast_used_where_it_is_written_is_a_value_of_its_type() {
    // Java `((Repo) o).find()`, a resource variable, Go `x.(*Repo).Find()`
    let java = format!(
        "{JAVA_TWO}public class A {{\n    int run(Object o) {{\n        return ((Repo) o).find();\n    }}\n\n    int res() throws Exception {{\n        try (Repo r = open()) {{\n            return r.find();\n        }}\n    }}\n\n    Repo open() {{\n        return new Repo();\n    }}\n}}\n"
    );
    let got = quals("cast-java", &[("app/A.java", &java)]);
    has(&got, &[("A.run", "calls", "Repo.find"), ("A.res", "calls", "Repo.find")]);
    lacks(&got, &[("A.run", "calls", "Other.find"), ("A.res", "calls", "Other.find")]);
    let got = quals("cast-go", &[
        ("go.mod", "module example.com/app\n\ngo 1.21\n"),
        ("a.go", "package app\n\ntype Repo struct{}\n\nfunc (r *Repo) Find() int {\n\treturn 1\n}\n\ntype Other struct{}\n\nfunc (o *Other) Find() int {\n\treturn 2\n}\n\nvar store = &Repo{}\n\nfunc Run(x interface{}) int {\n\treturn x.(*Repo).Find()\n}\n\nfunc Stored() int {\n\treturn store.Find()\n}\n"),
    ]);
    has(&got, &[("Run", "calls", "Repo.Find"), ("Stored", "calls", "Repo.Find")]);
    lacks(&got, &[("Run", "calls", "Other.Find"), ("Stored", "calls", "Other.Find")]);
}

#[test]
fn a_null_safe_call_and_a_nullable_parameter_keep_the_type() {
    // C# `r?.Find()`, `(o as Repo).Find()`; Kotlin `r: Repo?`, `r.let { it.find() }`
    let got = quals("nullsafe-cs", &[(
        "A.cs",
        "namespace App\n{\n    public class Repo\n    {\n        public int Find() { return 1; }\n    }\n\n    public class Other\n    {\n        public int Find() { return 2; }\n    }\n\n    public class A\n    {\n        public int? Run(Repo r)\n        {\n            return r?.Find();\n        }\n\n        public int As(object o)\n        {\n            return (o as Repo).Find();\n        }\n    }\n}\n",
    )]);
    has(&got, &[("App.A.Run", "calls", "App.Repo.Find"), ("App.A.As", "calls", "App.Repo.Find")]);
    lacks(&got, &[("App.A.Run", "calls", "App.Other.Find")]);
    let got = quals("nullsafe-kt", &[(
        "A.kt",
        "package app\n\nclass Repo {\n    fun find(): Int = 1\n}\n\nclass Other {\n    fun find(): Int = 2\n}\n\ntypealias Store = Repo\n\nval kept = Repo()\n\nfun run(r: Repo?): Int? = r?.find()\n\nfun scoped(r: Repo): Int = r.let { it.find() }\n\nfun aliased(s: Store): Int = s.find()\n\nfun top(): Int = kept.find()\n",
    )]);
    has(
        &got,
        &[
            ("run", "calls", "Repo.find"),
            ("scoped", "calls", "Repo.find"),
            ("aliased", "calls", "Repo.find"),
            ("top", "calls", "Repo.find"),
        ],
    );
    lacks(&got, &[("run", "calls", "Other.find"), ("scoped", "calls", "Other.find")]);
}

#[test]
fn a_binding_that_opens_an_optional_is_what_it_holds() {
    // Rust `if let Some(r) = opt` on a parameter; a second `let` of a name
    let got = quals("iflet-rs", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n"),
        ("src/lib.rs", "pub struct Repo;\n\nimpl Repo {\n    pub fn new() -> Repo {\n        Repo\n    }\n    pub fn find(&self) -> i32 {\n        1\n    }\n}\n\npub struct Other;\n\nimpl Other {\n    pub fn new() -> Other {\n        Other\n    }\n    pub fn find(&self) -> i32 {\n        2\n    }\n}\n\npub fn run(opt: Option<Repo>) -> i32 {\n    if let Some(r) = opt {\n        return r.find();\n    }\n    0\n}\n\npub fn again() -> i32 {\n    let r = Other::new();\n    let r = Repo::new();\n    r.find()\n}\n\nfn f() -> i32 {\n    1\n}\n\npub fn own() -> i32 {\n    self::f()\n}\n\nmod inner {\n    pub fn up() -> i32 {\n        super::f()\n    }\n}\n"),
    ]);
    has(
        &got,
        &[
            ("run", "calls", "Repo.find"),
            ("again", "calls", "Repo.find"),
            ("own", "calls", "f"),
            ("inner.up", "calls", "f"),
        ],
    );
    lacks(&got, &[("run", "calls", "Other.find"), ("again", "calls", "Other.find")]);
    // Swift `if let r = opt`, `(x as! Repo)`, an enum case's method
    let got = quals("iflet-swift", &[(
        "a.swift",
        "class Repo {\n  func find() -> Int {\n    return 1\n  }\n}\n\nclass Other {\n  func find() -> Int {\n    return 2\n  }\n}\n\nenum Shape {\n  case circle\n\n  func area() -> Int {\n    return 1\n  }\n}\n\nfunc run(opt: Repo?) -> Int {\n  if let r = opt {\n    return r.find()\n  }\n  return 0\n}\n\nfunc cast(x: Any) -> Int {\n  return (x as! Repo).find()\n}\n\nfunc side() -> Int {\n  return Shape.circle.area()\n}\n",
    )]);
    has(
        &got,
        &[
            ("run", "calls", "Repo.find"),
            ("cast", "calls", "Repo.find"),
            ("side", "calls", "Shape.area"),
        ],
    );
    lacks(&got, &[("run", "calls", "Other.find"), ("cast", "calls", "Other.find")]);
}

#[test]
fn a_function_named_without_a_call_is_an_indirect_use() {
    // Java `this::helper`, Kotlin `::handle` (no call), PHP `[$this, 'handle']`,
    // `Repo::class`, `new static()`
    let got = quals("named-java", &[(
        "app/A.java",
        "package app;\n\nimport java.util.List;\n\npublic class A {\n    int helper(int x) {\n        return x;\n    }\n\n    void run(List<Integer> xs) {\n        xs.forEach(this::helper);\n    }\n}\n",
    )]);
    has(&got, &[("A.run", "indirect_call", "A.helper")]);
    let got = quals("named-kt", &[(
        "A.kt",
        "package app\n\nclass Repo\n\nfun handle(x: Int): Int = x\n\nfun run(xs: List<Int>): List<Int> = xs.map(::handle)\n\nfun literal(): Any = Repo::class\n",
    )]);
    has(&got, &[("run", "indirect_call", "handle"), ("literal", "references", "Repo")]);
    lacks(&got, &[("run", "calls", "handle"), ("literal", "calls", "Repo")]);
    let got = quals("named-php", &[(
        "a.php",
        "<?php\nclass Repo\n{\n    public static function make(): static\n    {\n        return new static();\n    }\n\n    public function handle(int $x): int\n    {\n        return $x;\n    }\n\n    public function run(array $xs): array\n    {\n        return array_map([$this, 'handle'], $xs);\n    }\n}\n\nfunction name(): string\n{\n    return Repo::class;\n}\n",
    )]);
    has(
        &got,
        &[
            ("Repo.run", "indirect_call", "Repo.handle"),
            ("Repo.make", "calls", "Repo"),
            ("name", "references", "Repo"),
        ],
    );
}

#[test]
fn ruby_super_fields_and_constants() {
    // `super`, `super(x)`, `@repo.find`, `Store = Repo`
    let got = quals("rb-super", &[(
        "a.rb",
        "class Repo\n  def find\n    1\n  end\nend\n\nclass Other\n  def find\n    2\n  end\nend\n\nStore = Repo\n\nclass Base\n  def m(x)\n    x\n  end\n\n  def n\n    1\n  end\nend\n\nclass A < Base\n  def initialize\n    @repo = Repo.new\n  end\n\n  def m(x)\n    super(x)\n  end\n\n  def n\n    super\n  end\n\n  def go\n    @repo.find\n  end\n\n  def named\n    Store.new.find\n  end\nend\n",
    )]);
    has(
        &got,
        &[
            ("A.m", "calls", "Base.m"),
            ("A.n", "calls", "Base.n"),
            ("A.go", "calls", "Repo.find"),
            ("A.named", "calls", "Repo.find"),
        ],
    );
    lacks(&got, &[("A.go", "calls", "Other.find"), ("A.named", "calls", "Other.find")]);
}

#[test]
fn ecma_objects_getters_and_dynamic_imports() {
    // an object literal's method, a prototype method on `new F()`,
    // `await import()`; TS `r?: Repo`, `m.Repo`, a getter
    let got = quals("js-objects", &[
        ("m.js", "export function f() {\n  return 1\n}\n"),
        ("a.js", "const api = {\n  fetchAll() {\n    return 1\n  },\n}\n\nfunction Widget() {}\n\nWidget.prototype.render = function () {\n  return 1\n}\n\nexport function run() {\n  return api.fetchAll()\n}\n\nexport function draw() {\n  const w = new Widget()\n  return w.render()\n}\n\nexport async function late() {\n  const m = await import('./m.js')\n  return m.f()\n}\n"),
    ]);
    has(&got, &[("run", "calls", "fetchAll"), ("draw", "calls", "render"), ("late", "calls", "f")]);
    let got = quals("ts-types", &[
        ("m.ts", "export class Repo {\n  find(): number {\n    return 1\n  }\n}\n\nexport class Other {\n  find(): number {\n    return 2\n  }\n}\n"),
        ("a.ts", "import * as m from './m'\nimport { Repo } from './m'\n\nexport function opt(r?: Repo): number {\n  return r.find()\n}\n\nexport function ns(r: m.Repo): number {\n  return r.find()\n}\n\nexport function cast(x: unknown): number {\n  return (x as Repo).find()\n}\n\nexport class Svc {\n  get repo(): Repo {\n    return new Repo()\n  }\n\n  run(): number {\n    return this.repo.find()\n  }\n}\n"),
    ]);
    has(
        &got,
        &[
            ("opt", "calls", "Repo.find"),
            ("ns", "calls", "Repo.find"),
            ("cast", "calls", "Repo.find"),
            ("Svc.run", "calls", "Repo.find"),
        ],
    );
    lacks(&got, &[("opt", "calls", "Other.find"), ("Svc.run", "calls", "Other.find")]);
}

#[test]
fn csharp_global_using_and_scala_locals() {
    let got = quals("cs-global", &[
        ("Usings.cs", "global using Lib;\n"),
        ("Lib/Repo.cs", "namespace Lib\n{\n    public class Repo\n    {\n        public int Find() { return 1; }\n    }\n}\n"),
        ("App/A.cs", "namespace App\n{\n    public class A\n    {\n        public int Run(Repo r)\n        {\n            return r.Find();\n        }\n    }\n}\n"),
    ]);
    has(&got, &[("App.A.Run", "calls", "Lib.Repo.Find")]);
    // Scala: a `val` in a method, `case r: Repo`, a method named with no
    // parentheses, a call above a local of its name
    let got = quals("scala-locals", &[(
        "A.scala",
        "package app\n\nclass Repo {\n  def find(): Int = 1\n  def size: Int = 1\n}\n\nclass Other {\n  def find(): Int = 2\n}\n\nobject Main {\n  def stream(): Int = 1\n\n  def run(): Int = {\n    val r = new Repo\n    r.find()\n  }\n\n  def pick(x: Any): Int = x match {\n    case r: Repo => r.find()\n    case _ => 0\n  }\n\n  def count(r: Repo): Int = r.size\n\n  def early(): Int = {\n    val n = stream()\n    val stream = n\n    stream\n  }\n}\n",
    )]);
    has(
        &got,
        &[
            ("Main.run", "calls", "Repo.find"),
            ("Main.pick", "calls", "Repo.find"),
            ("Main.count", "calls", "Repo.size"),
            ("Main.early", "calls", "Main.stream"),
        ],
    );
    lacks(&got, &[("Main.run", "calls", "Other.find"), ("Main.pick", "calls", "Other.find")]);
}

#[test]
fn cpp_qualified_types_aliases_and_range_for() {
    let got = quals("cpp-scopes", &[(
        "a.cc",
        "#include <vector>\n\nnamespace util {\nint twice(int x) {\n  return 2 * x;\n}\n}  // namespace util\n\nnamespace u = util;\n\nclass Repo {\n public:\n  int Find() {\n    return 1;\n  }\n};\n\nclass Other {\n public:\n  int Find() {\n    return 2;\n  }\n};\n\nclass Outer {\n public:\n  class Inner {\n   public:\n    int Fetch() {\n      return 1;\n    }\n  };\n};\n\nint alias() {\n  return u::twice(2);\n}\n\nint nested(Outer::Inner& i) {\n  return i.Fetch();\n}\n\nvoid loop(std::vector<Repo>& repos) {\n  for (auto& r : repos) {\n    r.Find();\n  }\n}\n",
    )]);
    has(
        &got,
        &[
            ("alias", "calls", "util.twice"),
            ("nested", "calls", "Outer.Inner.Fetch"),
            ("loop", "calls", "Repo.Find"),
        ],
    );
    lacks(&got, &[("loop", "calls", "Other.Find")]);
    // C: a parameter hides a function of its name
    let got = quals("c-param", &[(
        "a.c",
        "int handler(void) {\n    return 0;\n}\n\ntypedef int (*fn)(void);\n\nint run(fn handler) {\n    return handler();\n}\n",
    )]);
    lacks(&got, &[("run", "calls", "handler")]);
}

#[test]
fn a_projects_own_box_is_no_wrapper_outside_rust() {
    let got = quals("java-box", &[(
        "app/A.java",
        "package app;\n\nclass Item {\n    int size() {\n        return 1;\n    }\n}\n\nclass Other {\n    int size() {\n        return 2;\n    }\n}\n\nclass Box<T> {\n    T held;\n\n    T lead() {\n        return held;\n    }\n}\n\npublic class A {\n    int run(Box<Item> b) {\n        return b.lead().size();\n    }\n}\n",
    )]);
    has(&got, &[("A.run", "calls", "Box.lead"), ("A.run", "calls", "Item.size")]);
    lacks(&got, &[("A.run", "calls", "Other.size")]);
}

#[test]
fn cpp_a_macro_between_class_and_its_name_leaves_a_class() {
    // `class LEVELDB_EXPORT Env { … }`: the grammar reads `Env { … }` as a
    // function otherwise, and its members belong to no class
    let got = quals("cpp-export-macro", &[
        ("env.h", "#define EXPORT\n\nnamespace db {\nclass EXPORT Env {\n public:\n  virtual int NowMicros() = 0;\n};\n\nclass EXPORT Wrapper : public Env {\n public:\n  int NowMicros() override {\n    return 1;\n  }\n};\n}  // namespace db\n"),
        ("a.cc", "#include \"env.h\"\n\nnamespace db {\nclass Impl {\n public:\n  int Work();\n\n private:\n  Env* const env_;\n};\n\nint Impl::Work() {\n  return env_->NowMicros();\n}\n}  // namespace db\n"),
    ]);
    has(
        &got,
        &[("db.Impl.Work", "calls", "db.Env.NowMicros"), ("db.Wrapper", "inherits", "db.Env")],
    );
    lacks(&got, &[("db.Impl.Work", "calls", "db.Wrapper.NowMicros")]);
}

#[test]
fn a_constructor_calls_the_one_it_names_in_its_head() {
    // C# `: base(1, text)` / `: this("x")`, Java `super(1, text);` / `this("x");`
    let got = quals("ctor-cs", &[(
        "A.cs",
        "namespace App\n{\n    public abstract class Maybe<T>\n    {\n    }\n\n    public static class Maybe\n    {\n        public static Maybe<T> Nothing<T>() { return null; }\n    }\n\n    public class Token\n    {\n        public Token(int tag, string text) { }\n    }\n\n    public class Name : Token\n    {\n        public Name(string text) : base(1, text) { }\n        public Name() : this(\"x\") { }\n\n        public object None()\n        {\n            return Maybe.Nothing<object>();\n        }\n    }\n}\n",
    )]);
    has(
        &got,
        &[
            ("App.Name.Name", "calls", "App.Token.Token"),
            ("App.Name.Name", "calls", "App.Name.Name"),
            // a static class beside its generic namesake
            ("App.Name.None", "calls", "App.Maybe.Nothing"),
        ],
    );
    let got = quals("ctor-java", &[(
        "app/A.java",
        "package app;\n\nclass Token {\n    Token(int tag, String text) {\n    }\n}\n\nclass Name extends Token {\n    Name(String text) {\n        super(1, text);\n    }\n\n    Name() {\n        this(\"x\");\n    }\n}\n",
    )]);
    has(&got, &[("Name.Name", "calls", "Token.Token"), ("Name.Name", "calls", "Name.Name")]);
}

#[test]
fn python_a_test_parameter_is_what_the_fixture_of_its_name_returns() {
    let got = quals("py-fixture", &[
        ("app.py", "class Runner:\n    def invoke(self):\n        return 1\n\n\nclass Context:\n    def invoke(self):\n        return 2\n"),
        ("tests/conftest.py", "import pytest\n\nfrom app import Runner\n\n\n@pytest.fixture\ndef runner():\n    return Runner()\n"),
        ("tests/test_app.py", "def test_run(runner):\n    assert runner.invoke() == 1\n"),
        // a conftest beside another directory's tests says nothing here
        ("other/conftest.py", "import pytest\n\nfrom app import Context\n\n\n@pytest.fixture\ndef runner():\n    return Context()\n"),
    ]);
    has(&got, &[("test_run", "calls", "Runner.invoke")]);
    lacks(&got, &[("test_run", "calls", "Context.invoke")]);
}

#[test]
fn csharp_a_using_of_a_block_namespace_brings_its_extensions_into_sight() {
    let got = quals("cs-using-block", &[
        ("Infra/Ext.cs", "using System.Collections.Generic;\n\nnamespace App.Infra\n{\n    static class EnumerableExtensions\n    {\n        public static bool Empty<T>(this IEnumerable<T> source) { return true; }\n    }\n}\n"),
        ("Core/A.cs", "using System.Collections.Generic;\nusing App.Infra;\n\nnamespace App.Core\n{\n    public class A\n    {\n        public bool Run(IEnumerable<string> values)\n        {\n            return values.Empty();\n        }\n    }\n}\n"),
    ]);
    has(&got, &[("App.Core.A.Run", "calls", "App.Infra.EnumerableExtensions.Empty")]);
}

#[test]
fn typescript_a_dollar_is_part_of_a_name_and_a_name_is_a_type_or_a_value() {
    // `$Base` (the `$` is PHP's and Ruby's sigil only); `Kind` the interface
    // where a type is written, the constant where a value is used
    let got = quals("ts-dollar", &[(
        "a.ts",
        "export interface $Base {\n  x: number\n}\n\nexport interface $Sub extends $Base {\n  y: number\n}\n\nexport const $limit = { max: 1 }\n\nexport interface Kind {\n  tag: string\n}\n\nexport const Kind = {\n  make(): number {\n    return 1\n  },\n}\n\nexport function run(b: $Base, k: Kind): number {\n  return $limit.max + Kind.make()\n}\n",
    )]);
    has(
        &got,
        &[
            ("$Sub", "inherits", "$Base"),
            ("run", "references", "$Base"),
            ("run", "reads", "$limit"),
            ("run", "references", "Kind"),
            ("run", "calls", "make"),
        ],
    );
}

#[test]
fn types_named_where_no_declaration_writes_them() {
    // Python `except Exit as e:`; Swift enum payloads, a case built, `T.Type`
    let got = quals("py-except", &[(
        "a.py",
        "class Exit(Exception):\n    pass\n\n\nclass Abort(Exception):\n    pass\n\n\ndef run():\n    try:\n        pass\n    except Exit as e:\n        raise\n    except (Abort, ValueError):\n        pass\n",
    )]);
    has(&got, &[("run", "references", "Exit"), ("run", "references", "Abort")]);
    let got = quals("swift-enum-types", &[(
        "a.swift",
        "struct InputKey {\n}\n\nprotocol Command {\n}\n\nenum ValidationResult {\n  case missing([InputKey])\n  case plain\n}\n\nenum ParserError: Error {\n  case noValue(String)\n}\n\nfunc run(root: Command.Type) throws {\n  throw ParserError.noValue(\"x\")\n}\n",
    )]);
    has(
        &got,
        &[
            ("ValidationResult.missing", "references", "InputKey"),
            ("run", "references", "ParserError"),
            ("run", "references", "Command"),
        ],
    );
}

#[test]
fn java_an_import_names_the_package_beside_a_module_of_its_name() {
    let got = quals("java-module-info", &[
        ("src/main/java/module-info.java", "module com.acme {\n  exports com.acme;\n}\n"),
        ("src/main/java/com/acme/Gson.java", "package com.acme;\n\npublic class Gson {\n    public int go() {\n        return 1;\n    }\n}\n"),
        ("src/test/java/com/acme/fn/T.java", "package com.acme.fn;\n\nimport com.acme.Gson;\n\npublic class T {\n    int run(Gson g) {\n        return g.go();\n    }\n}\n"),
    ]);
    has(&got, &[("T.java", "imports", "Gson"), ("T.run", "calls", "Gson.go")]);
}

#[test]
fn kotlin_apply_and_also_give_the_receiver_back() {
    let got = quals("kt-apply", &[(
        "A.kt",
        "package app\n\nclass Builder {\n    fun build(): Int = 1\n}\n\nclass Other {\n    fun build(): Int = 2\n}\n\nfun make(b: Builder, action: Builder.() -> Unit): Int = b.apply(action).build()\n\nfun log(b: Builder): Int = b.also { println(it) }.build()\n",
    )]);
    has(&got, &[("make", "calls", "Builder.build"), ("log", "calls", "Builder.build")]);
    lacks(&got, &[("make", "calls", "Other.build"), ("log", "calls", "Other.build")]);
}

#[test]
fn a_wrappers_name_is_the_projects_type_where_the_project_defines_it() {
    // `Optional<T>` of the project's own, in the file that uses it …
    let got = quals("own-optional", &[(
        "app/A.java",
        "package app;\n\nclass Item {\n    int size() {\n        return 1;\n    }\n}\n\nclass Other {\n    int size() {\n        return 2;\n    }\n}\n\nclass Optional<T> {\n    T held;\n\n    T lead() {\n        return held;\n    }\n}\n\npublic class A {\n    int run(Optional<Item> b) {\n        return b.lead().size();\n    }\n\n    int self() {\n        return 1;\n    }\n\n    int own() {\n        return self();\n    }\n}\n",
    )]);
    has(
        &got,
        &[
            ("A.run", "calls", "Optional.lead"),
            ("A.run", "calls", "Item.size"),
            // `self` is no word of Java's: the method of that name
            ("A.own", "calls", "A.self"),
        ],
    );
    lacks(&got, &[("A.run", "calls", "Other.size")]);
    // … and the library's, in a file that imports `java.util.Optional`
    let got = quals("library-optional", &[
        ("lib/Optional.java", "package lib;\n\npublic class Optional<T> {\n    public T lead() {\n        return null;\n    }\n}\n"),
        ("app/A.java", "package app;\n\nimport java.util.Optional;\n\nclass Item {\n    int size() {\n        return 1;\n    }\n}\n\npublic class A {\n    int run(Optional<Item> b) {\n        return b.get().size();\n    }\n}\n"),
    ]);
    has(&got, &[("A.run", "calls", "Item.size")]);
}

#[test]
fn csharp_new_names_a_type_beside_a_method_of_its_name() {
    // `return new Name(text);` inside `static Token Name(string text)`
    let got = quals("cs-new-type", &[(
        "A.cs",
        "namespace App\n{\n    public class Name : Token\n    {\n        public Name(string text) { }\n    }\n\n    public class Token\n    {\n        public static Token Name(string text)\n        {\n            return new Name(text);\n        }\n    }\n}\n",
    )]);
    has(&got, &[("App.Token.Name", "calls", "App.Name")]);
    lacks(&got, &[("App.Token.Name", "calls", "App.Token.Name")]);
}

#[test]
fn cpp_a_templates_member_is_typed_by_the_argument_written() {
    // `template <typename T> class Page { T lead(); T held; }`, `Page<Item>& p`
    let got = quals("cpp-template-arg", &[(
        "a.cc",
        "class Item {\n public:\n  int size() {\n    return 1;\n  }\n};\n\nclass Spare {\n public:\n  int size() {\n    return 2;\n  }\n};\n\ntemplate <typename T>\nclass Page {\n public:\n  T lead() {\n    return held;\n  }\n  T held;\n};\n\nint run(Page<Item>& p) {\n  return p.lead().size();\n}\n\nint field(Page<Item>& p) {\n  return p.held.size();\n}\n",
    )]);
    has(
        &got,
        &[
            ("run", "calls", "Page.lead"),
            ("run", "calls", "Item.size"),
            ("field", "calls", "Item.size"),
        ],
    );
    lacks(&got, &[("run", "calls", "Spare.size"), ("field", "calls", "Spare.size")]);
}

#[test]
fn a_name_declared_in_a_block_is_that_blocks() {
    // TS `const`, Rust `let`: beside the block the outer one stands; and in
    // the value a `let` is declared with, the name is still the outer one
    let got = quals("block-scopes", &[
        (
            "a.ts",
            "class A { run() {} }\nclass B { go() {} }\n\nexport function f(x: A) {\n  {\n    const x = new B();\n    x.go();\n  }\n  x.run();\n}\n\nexport function g(c: boolean) {\n  if (c) {\n    const y = new A();\n    return y;\n  } else {\n    const y = new B();\n    y.go();\n  }\n}\n",
        ),
        (
            "b.swift",
            "protocol Convertible {\n    func asURL()\n}\n\nclass Wrap {\n    init(url: Convertible) {}\n}\n\nfunc use(_ convertible: Convertible) -> Wrap {\n    let convertible = Wrap(url: convertible)\n    return convertible\n}\n",
        ),
    ]);
    has(
        &got,
        &[
            ("f", "calls", "A.run"),
            ("f", "calls", "B.go"),
            ("g", "calls", "B.go"),
            ("use", "uses", "Convertible"),
        ],
    );
    lacks(&got, &[("f", "calls", "B.run"), ("g", "calls", "A.go")]);
}

#[test]
fn a_type_parameter_is_no_type_of_the_project_but_has_its_bounds_members() {
    let got = quals("type-parameters", &[
        (
            "a.ts",
            "export type T = string;\n\nexport interface Box<T> {\n  held: T;\n}\n\nexport function plain(v: T): T {\n  return v;\n}\n\nexport interface Foo {\n  run(): void;\n}\n\nexport function f<U extends Foo>(x: U) {\n  x.run();\n}\n",
        ),
        (
            "src/lib.rs",
            "pub trait Sink {\n    fn begin(&self);\n}\n\npub struct Match;\n\npub fn run<S: Sink + Send, F: FnMut(Match) -> bool>(s: S, f: F) {\n    s.begin();\n}\n\npub fn later<T>(s: T)\nwhere\n    T: Sink,\n{\n    s.begin();\n}\n\npub trait Matcher {\n    fn find(&self);\n}\n\npub struct Space<M: Matcher> {\n    pub inner: M,\n    pub dst: Vec<u8>,\n}\n\npub struct Replacer<M: Matcher> {\n    space: Option<Space<M>>,\n}\n\nimpl<M: Matcher> Replacer<M> {\n    pub fn clear(&mut self) {\n        if let Some(ref mut space) = self.space {\n            space.dst.clear();\n        }\n    }\n}\n",
        ),
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n"),
        (
            "c.scala",
            "trait Read[A] {\n  def reads(s: String): A\n}\n\ntrait Base {\n  def id(): Int\n}\n\nobject O {\n  def opt[A: Read, B <: Base](name: String, b: B): Int = b.id()\n}\n",
        ),
    ]);
    has(
        &got,
        &[
            ("plain", "references", "T"),
            ("f", "calls", "Foo.run"),
            ("run", "calls", "Sink.begin"),
            ("later", "calls", "Sink.begin"),
            ("Replacer.clear", "reads", "Space.dst"),
            ("O.opt", "calls", "Base.id"),
        ],
    );
    lacks(&got, &[("Box", "references", "T")]);
}

#[test]
fn typescript_names_of_a_namespace_a_parameter_and_a_parameter_property() {
    let got = quals("ts-oracle", &[(
        "a.ts",
        "export namespace Types {\n  export interface Shape {\n    side: number;\n  }\n}\n\nexport interface Shape {\n  area: number;\n}\n\nexport interface Square extends Shape {\n  w: number;\n}\n\nexport class Greeter {\n  constructor(public greeting: string) {}\n\n  greet() {\n    return this.greeting;\n  }\n}\n\nexport function cb(n: number): number {\n  return n;\n}\n\nexport function call(cb: (x: string) => number) {\n  return cb('hi');\n}\n",
    )]);
    has(&got, &[("Square", "inherits", "Shape"), ("Greeter.greet", "reads", "Greeter.greeting")]);
    lacks(&got, &[("Square", "inherits", "Types.Shape"), ("call", "calls", "cb")]);
}

#[test]
fn an_enum_member_named_and_the_types_typescript_writes_outside_signatures() {
    let got = quals("enum-members", &[
        (
            "a.ts",
            "export enum Color {\n  Red,\n  Green = 2,\n}\n\nexport function pick() {\n  return Color.Red;\n}\n\nexport function two() {\n  return Color.Green;\n}\n\nexport class Left {\n  l = 1;\n}\n\nexport class Right {\n  r = 2;\n}\n\nexport type Either = Left | Right;\n\nexport interface Maker {\n  (o: Left): number;\n  new (n: number): Right;\n  held: typeof Color;\n}\n",
        ),
        ("src/lib.rs", "pub enum Mode {\n    Fast,\n    Slow,\n}\n\npub fn pick_mode() -> u8 {\n    let _m = Mode::Fast;\n    1\n}\n"),
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n"),
    ]);
    has(
        &got,
        &[
            ("pick", "references", "Color"),
            ("two", "references", "Color"),
            ("Either", "references", "Left"),
            ("Either", "references", "Right"),
            ("Maker", "references", "Left"),
            ("Maker", "references", "Right"),
            ("Maker", "references", "Color"),
            ("pick_mode", "references", "Mode"),
        ],
    );
}

#[test]
fn a_name_of_another_package_is_not_in_reach_and_what_scala_writes_beside() {
    let got = quals("packages", &[
        ("other/List.scala", "package other\n\nclass List[A] {\n  def x = 2\n}\n"),
        ("ext/Use.scala", "package ext\n\nclass Use {\n  def held: List[Int] = Nil\n}\n"),
        (
            "ext/Seen.scala",
            "package ext\n\nimport other.List\n\nclass Seen {\n  def held: List[Int] = new List[Int]\n  def far: other.List[Int] = held\n}\n",
        ),
        (
            "app/a.scala",
            "package app\n\ntrait Txn[T]\ncase class Succ(p: Int)\nclass Local(a: Int, b: Int)\nclass A\n\ntrait Copy[In <: Txn[In]] {\n  def k = 1\n}\n\nobject Use {\n  var a = 0\n  def bump(): Unit = { a = 1 }\n  def make = new Local(a = 1, b = 2)\n  def f(n: Any): Int = n match {\n    case Succ(p) => p\n    case _ => 0\n  }\n  extension [A](opt: Option[A]) def unwrap: A = opt.get\n  def plain: A = new A\n}\n",
        ),
        ("a/Lists.java", "package a;\n\npublic class Lists {\n    public static int of() {\n        return 1;\n    }\n}\n"),
        ("c/Blind.java", "package c;\n\nclass Blind {\n    Object f() {\n        return Lists.of();\n    }\n}\n"),
    ]);
    has(
        &got,
        &[
            ("Seen.held", "references", "List"),
            ("Seen.far", "references", "List"),
            ("Copy", "references", "Txn"),
            ("Use.bump", "writes", "Use.a"),
            ("Use.f", "references", "Succ"),
            ("Use.plain", "references", "A"),
        ],
    );
    lacks(
        &got,
        &[
            ("Use.held", "references", "List"),
            ("Use.make", "writes", "Use.a"),
            ("Use.unwrap", "references", "A"),
            ("Blind.f", "calls", "Lists.of"),
        ],
    );
}

#[test]
fn typescript_import_equals_namespace_aliases_and_functions_as_values() {
    let got = quals("ts-rest", &[
        ("back.ts", "export class Model {\n  id = 1;\n}\n\nexport function helper(): number {\n  return 1;\n}\n"),
        (
            "a.ts",
            "import Backbone = require(\"./back\");\n\nexport class Viz extends Backbone.Model {}\n\nexport function f() {\n  return Backbone.helper();\n}\n",
        ),
        ("e.ts", "enum E {\n  A,\n  B,\n}\n\nexport = E;\n"),
        ("use.ts", "import EnumE = require(\"./e\");\n\nexport function g() {\n  return EnumE.A;\n}\n"),
        (
            "ns.ts",
            "namespace My.Internal {\n  export function getThing(): void {}\n}\n\nnamespace Other {\n  import Internal = My.Internal;\n\n  export function k() {\n    Internal.getThing();\n  }\n}\n\nfunction Cf(x: number) {\n  return x;\n}\n\nnamespace Cf {\n  export function foo() {\n    return 1;\n  }\n}\n\nexport function h() {\n  return Cf.foo();\n}\n\nexport function user(cb = h) {\n  const q = h;\n  return [q, cb];\n}\n",
        ),
        (
            "blocks.ts",
            "export let count = 0;\n\nexport function bump() {\n  count += 1;\n}\n\nexport function inner() {\n  {\n    let count = 5;\n    count += 1;\n  }\n}\n\nexport function after() {\n  {\n    let count = 5;\n    void count;\n  }\n  return count;\n}\n",
        ),
    ]);
    has(
        &got,
        &[
            ("Viz", "inherits", "Model"),
            ("f", "calls", "helper"),
            ("g", "references", "E"),
            ("Other.k", "calls", "My.Internal.getThing"),
            ("h", "calls", "Cf.foo"),
            ("user", "references", "h"),
            ("bump", "writes", "count"),
            ("after", "reads", "count"),
        ],
    );
    lacks(&got, &[("inner", "writes", "count")]);
}

#[test]
fn a_type_named_to_test_convert_or_catch_a_value_is_a_use_of_it() {
    let got = quals("type-checks", &[
        (
            "a.kt",
            "package app\n\nopen class Shape {\n    object Unit : Shape()\n}\nclass Circle : Shape()\nclass Square : Shape()\nclass Boom : Exception()\n\ntypealias Round = Circle\n\nclass Holder {\n    val held: Shape = Circle()\n}\n\nfun take(s: Shape): Shape = s\n\nfun kind(s: Any): Int {\n    if (s is Circle) return 1\n    val q = s as? Square\n    try {\n        take(Shape.Unit)\n    } catch (e: Boom) {\n        return 2\n    }\n    return if (q == null) 0 else 3\n}\n",
        ),
        (
            "A.java",
            "class Foo {\n}\n\nclass Bar extends Foo {\n}\n\nclass Baz extends Foo {\n}\n\nclass Err extends RuntimeException {\n}\n\nclass J {\n    int f(Object s) {\n        if (s instanceof Bar) {\n            return 1;\n        }\n        Object c = (Baz) s;\n        try {\n            return c.hashCode();\n        } catch (Err e) {\n            return 2;\n        }\n    }\n}\n",
        ),
        (
            "b.swift",
            "protocol P1 {}\nclass SBase {}\nclass SBar: SBase {}\n\ntypealias Both = SBase & P1\n\nfunc skind(_ s: Any) -> Int {\n    if s is SBar { return 1 }\n    return 0\n}\n\nfunc gen<T>(x: T) where T: P1 {}\n",
        ),
        (
            "c.go",
            "package app\n\ntype GFoo struct{}\n\ntype GBar struct{}\n\nfunc gkind(s interface{}) int {\n\tif _, ok := s.(GBar); ok {\n\t\treturn 1\n\t}\n\tswitch s.(type) {\n\tcase GFoo:\n\t\treturn 2\n\t}\n\treturn 0\n}\n",
        ),
        ("go.mod", "module example.com/app\n\ngo 1.22\n"),
    ]);
    has(
        &got,
        &[
            ("Holder", "references", "Shape"),
            ("Round", "references", "Circle"),
            ("kind", "references", "Circle"),
            ("kind", "references", "Square"),
            ("kind", "references", "Boom"),
            ("kind", "references", "Shape.Unit"),
            ("J.f", "references", "Bar"),
            ("J.f", "references", "Baz"),
            ("J.f", "references", "Err"),
            ("Both", "references", "SBase"),
            ("Both", "references", "P1"),
            ("skind", "references", "SBar"),
            ("gen", "references", "P1"),
            ("gkind", "references", "GBar"),
            ("gkind", "references", "GFoo"),
        ],
    );
    // a base is the class's base, once
    lacks(&got, &[("Circle", "references", "Shape"), ("Bar", "references", "Foo")]);
}

#[test]
fn what_the_go_type_checker_and_rust_analyzer_showed() {
    let got = quals("go-oracle", &[
        ("go.mod", "module example.com/app\n\ngo 1.22\n"),
        (
            "a.go",
            "package app\n\nimport \"bytes\"\n\ntype Client struct{}\n\nfunc (c *Client) Bytes() []byte {\n\treturn nil\n}\n\ntype Inner struct {\n\tSize int\n}\n\nfunc (i *Inner) Dump() {}\n\ntype Outer struct {\n\tIn *Inner\n}\n\nfunc endpoint() string {\n\treturn \"/pkg\"\n}\n\nfunc take(s interface{}) {}\n\nvar expected = \"pkg\"\n\nfunc local() string {\n\tendpoint := \"/secure\"\n\ttake(endpoint)\n\tvar body, expected string\n\texpected = \"x\"\n\treturn body + expected\n}\n\nfunc use(o *Outer) []byte {\n\tin := o.In\n\tin.Dump()\n\tvar buf bytes.Buffer\n\treturn buf.Bytes()\n}\n\nfunc pkg() string {\n\treturn expected\n}\n",
        ),
    ]);
    has(&got, &[("use", "calls", "Inner.Dump"), ("pkg", "reads", "expected")]);
    lacks(
        &got,
        &[
            ("local", "indirect_call", "endpoint"),
            ("local", "writes", "expected"),
            ("use", "calls", "Client.Bytes"),
        ],
    );
    let got = quals("rust-oracle", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n"),
        (
            "src/lib.rs",
            "pub struct Error;\n\npub struct Authority;\n\nimpl Authority {\n    pub fn username(&self) -> u8 {\n        1\n    }\n}\n\npub struct Proxy {\n    port: u8,\n}\n\nimpl Proxy {\n    pub fn new(_s: &str) -> Result<Self, Error> {\n        Err(Error)\n    }\n\n    pub fn port(mut self, p: u8) -> Self {\n        self.port = p;\n        self\n    }\n\n    pub fn show(&self) -> u8 {\n        self.port\n    }\n\n    pub fn username(&self) -> u8 {\n        2\n    }\n}\n\npub fn hostname() -> u8 {\n    1\n}\n\npub fn take(_x: u8) {}\n\npub fn user() -> u8 {\n    let hostname = 3u8;\n    take(hostname);\n    let proxy = Proxy::new(\"x\").unwrap_or(Proxy { port: 0 });\n    proxy.username()\n}\n",
        ),
    ]);
    has(&got, &[("user", "calls", "Proxy.username"), ("Proxy.show", "reads", "Proxy.port")]);
    lacks(
        &got,
        &[
            ("user", "calls", "Authority.username"),
            ("user", "indirect_call", "hostname"),
            ("Proxy.show", "references", "Proxy.port"),
        ],
    );
}

#[test]
fn csharp_types_by_arity_kotlin_constructor_properties_and_swift_self() {
    let got = quals("arity", &[
        (
            "A.cs",
            "using System.Collections.Generic;\n\nnamespace App\n{\n    public class RestResponse\n    {\n        public int Code;\n    }\n\n    public class RestResponse<T> : RestResponse\n    {\n        public T Data;\n    }\n\n    public class List\n    {\n        public int N;\n    }\n\n    public class Parser\n    {\n        public int Parse<T>(string[] args)\n        {\n            return 1;\n        }\n    }\n\n    public static class ParserExtensions\n    {\n        public static int Parse<T1, T2>(this Parser parser, string[] args)\n        {\n            return 2;\n        }\n    }\n\n    public class C\n    {\n        public List<string> Tags()\n        {\n            return new List<string>();\n        }\n\n        public List Own()\n        {\n            return new List();\n        }\n\n        public int Two(Parser p, string[] args)\n        {\n            RestResponse<int> r = null;\n            return p.Parse<int, string>(args);\n        }\n    }\n}\n",
        ),
        (
            "a.kt",
            "package app\n\nopen class Command(val name: String)\n\nclass Holder(val parameters: List<String>) {\n    val name = \"tool\"\n\n    fun count(): Int {\n        return parameters.size\n    }\n\n    fun make(): Command {\n        return Command(name = \"x\")\n    }\n}\n",
        ),
        (
            "a.swift",
            "struct Point {\n    var x = 0\n\n    init() {}\n\n    static func origin() -> Point {\n        Self()\n    }\n}\n",
        ),
    ]);
    has(
        &got,
        &[
            ("App.C.Own", "references", "App.List"),
            ("App.C.Two", "calls", "App.ParserExtensions.Parse"),
            ("App.C.Two", "references", "App.RestResponse"),
            ("Holder.count", "reads", "Holder.parameters"),
            ("Point.origin", "calls", "Point"),
        ],
    );
    lacks(
        &got,
        &[
            ("App.C.Tags", "references", "App.List"),
            ("App.C.Tags", "calls", "App.List"),
            ("App.C.Two", "calls", "App.Parser.Parse"),
            ("Holder.make", "reads", "Holder.name"),
        ],
    );
}

#[test]
fn csharp_property_bodies_block_namespaces_directive_braces_and_constructors() {
    let got = quals("confirmed", &[
        (
            "A.cs",
            "namespace App\n{\n    public static class Setter\n    {\n        public static void Set(ref bool f, bool v) { f = v; }\n    }\n\n    public class Settings\n    {\n        private bool mode;\n\n        public bool Mode\n        {\n            get => mode;\n            set => Setter.Set(ref mode, value);\n        }\n    }\n\n    public class Help\n    {\n        public bool Dashes { get; set; }\n\n        public Help() { }\n\n        public Help(string heading) { }\n\n        public override string ToString() { return \"\"; }\n    }\n\n    public class Parser\n    {\n        public static Parser Default { get { return null; } }\n\n        public int Go() { return 1; }\n    }\n\n    public class Other\n    {\n        public int Go() { return 2; }\n    }\n\n    public class Handler\n    {\n        public bool Cookies;\n    }\n\n    public partial class Client\n    {\n        static void Configure(Handler handler)\n        {\n#if NET\n            if (!System.OperatingSystem.IsBrowser()) {\n#endif\n            handler.Cookies = false;\n#if NET\n            }\n#endif\n        }\n\n        public void Dispose()\n        {\n        }\n    }\n}\n",
        ),
        (
            "B.cs",
            "namespace App\n{\n    public partial class Client\n    {\n        public Client(string url = null) { }\n\n        public Client(int port, string url) { }\n    }\n}\n",
        ),
        (
            "tests/Ext.cs",
            "namespace App.Tests\n{\n    static class StringExtensions\n    {\n        public static string[] ToNotEmptyLines(this string value) { return null; }\n    }\n}\n",
        ),
        (
            "tests/unit/T.cs",
            "using App;\n\nnamespace App.Tests.Unit\n{\n    public class Tests\n    {\n        readonly Client _client = new Client();\n\n        public int Run()\n        {\n            var sut = new Help { Dashes = true };\n            var lines = sut.ToString().ToNotEmptyLines();\n            var parser = Parser.Default;\n            return lines.Length + parser.Go();\n        }\n\n        public void Done()\n        {\n            _client.Dispose();\n        }\n    }\n}\n",
        ),
    ]);
    has(
        &got,
        &[
            ("App.Settings.Mode", "calls", "App.Setter.Set"),
            ("App.Tests.Unit.Tests.Run", "calls", "App.Help.Help"),
            ("App.Tests.Unit.Tests.Run", "calls", "App.Tests.StringExtensions.ToNotEmptyLines"),
            ("App.Tests.Unit.Tests.Run", "calls", "App.Parser.Go"),
            ("App.Tests.Unit.Tests.Done", "calls", "App.Client.Dispose"),
            ("App.Tests.Unit.Tests", "calls", "App.Client.Client"),
        ],
    );
    lacks(
        &got,
        &[
            ("App.Settings", "calls", "App.Setter.Set"),
            ("App.Tests.Unit.Tests.Run", "calls", "App.Other.Go"),
        ],
    );
}

#[test]
fn rust_tuple_fields_items_crate_roots_and_go_results() {
    let got = quals("floor", &[
        (
            "Cargo.toml",
            "[package]\nname = \"tool\"\nversion = \"0.1.0\"\n\n[[bin]]\npath = \"crates/core/main.rs\"\nname = \"tl\"\n",
        ),
        (
            "crates/core/main.rs",
            "mod json;\nmod messages;\nmod standard;\n\nuse std::io;\n\npub struct Agent {\n    pub n: u32,\n}\n\npub struct Timeout;\n\npub struct AgentInstance(pub(crate) Agent);\n\npub enum Failure {\n    Timeout(Timeout),\n}\n\npub trait Flag {\n    fn name(&self) -> &str;\n}\n\npub const FLAGS: &[&dyn Flag] = &[];\n\nimpl From<Timeout> for Agent {\n    fn from(_t: Timeout) -> Agent {\n        Agent { n: 0 }\n    }\n}\n\npub trait SinkError: Sized {\n    fn error_message(message: String) -> Self;\n}\n\nimpl SinkError for io::Error {\n    fn error_message(message: String) -> io::Error {\n        io::Error::new(io::ErrorKind::Other, message)\n    }\n}\n\nfn main() {\n    crate::messages::set_messages(true);\n    let _ = io::Error::error_message(String::new());\n}\n",
        ),
        ("crates/core/messages.rs", "pub fn set_messages(_on: bool) {}\n"),
        (
            "crates/core/json.rs",
            "struct Config {\n    pretty: bool,\n}\n\nimpl Default for Config {\n    fn default() -> Config {\n        Config { pretty: false }\n    }\n}\n\npub struct JsonBuilder {\n    config: Config,\n}\n\nimpl JsonBuilder {\n    pub fn new() -> JsonBuilder {\n        JsonBuilder { config: Config::default() }\n    }\n}\n",
        ),
        (
            "crates/core/standard.rs",
            "struct Config {\n    stats: bool,\n}\n\nimpl Default for Config {\n    fn default() -> Config {\n        Config { stats: false }\n    }\n}\n\npub struct StandardBuilder {\n    config: Config,\n}\n\nimpl StandardBuilder {\n    pub fn new() -> StandardBuilder {\n        StandardBuilder { config: Config::default() }\n    }\n}\n",
        ),
        ("go.mod", "module example.com/app\n\ngo 1.22\n"),
        (
            "a.go",
            "package app\n\nimport \"time\"\n\ntype Directive int\n\ntype Completion string\n\ntype Breaker struct {\n\ttimer *time.Timer\n}\n\nfunc (b *Breaker) onReset() {}\n\nfunc (b *Breaker) open() {\n\tb.timer = time.AfterFunc(time.Second, b.onReset)\n}\n\nfunc NoFile(args []string) ([]Completion, Directive) {\n\treturn nil, 0\n}\n",
        ),
    ]);
    has(
        &got,
        &[
            ("AgentInstance", "references", "Agent"),
            ("Failure.Timeout", "references", "Timeout"),
            ("FLAGS", "references", "Flag"),
            ("Agent", "references", "Timeout"),
            ("main", "calls", "set_messages"),
            ("main", "calls", "io::Error.error_message"),
            ("NoFile", "references", "Directive"),
            ("Breaker.open", "indirect_call", "Breaker.onReset"),
        ],
    );
}

#[test]
fn positions_a_type_is_written_at() {
    let got = quals("positions", &[
        ("go.mod", "module example.com/app\n\ngo 1.22\n"),
        (
            "a.go",
            "package app\n\ntype Opt struct{}\n\ntype Handler struct{}\n\ntype Key Opt\n\nconst RequestID Key = 0\n\nfunc Run() int {\n\tf := func(next Handler) Opt {\n\t\treturn Opt{}\n\t}\n\tm := make(map[string]Handler)\n\t_ = f\n\treturn len(m)\n}\n",
        ),
        (
            "a.c",
            "typedef struct item {\n    int v;\n} item;\n\ntypedef item *item_ptr;\n\nint run_c(void) {\n    item p = { 0 };\n    return p.v;\n}\n",
        ),
        (
            "A.java",
            "class Err extends Exception {\n}\n\nclass El {\n}\n\nclass A {\n    void quiet(El... many) throws Err {\n    }\n\n    Object lit() {\n        return El.class;\n    }\n}\n",
        ),
        (
            "a.swift",
            "struct ParseError: Error {\n}\n\nstruct Cred {\n}\n\nstruct Box<T> {\n    init(value: Int) {\n    }\n}\n\nfunc parse() throws(ParseError) -> Box<Cred> {\n    return Box<Cred>(value: 1)\n}\n",
        ),
        (
            "src/lib.rs",
            "pub struct Limited {\n    pub n: u32,\n}\n\npub enum Mode {\n    L(Limited),\n    N,\n}\n\npub fn pick(m: Mode) -> u32 {\n    match m {\n        Mode::L(Limited { n }) => n,\n        Mode::N => 0,\n    }\n}\n",
        ),
    ]);
    has(
        &got,
        &[
            ("Key", "references", "Opt"),
            ("RequestID", "references", "Key"),
            ("Run", "references", "Handler"),
            ("item_ptr", "references", "item"),
            ("run_c", "references", "item"),
            ("A.quiet", "references", "Err"),
            ("A.quiet", "references", "El"),
            ("A.lit", "references", "El"),
            ("parse", "references", "ParseError"),
            ("parse", "calls", "Box"),
            ("pick", "references", "Limited"),
        ],
    );
}

#[test]
fn more_positions_a_type_is_written_at() {
    let got = quals("positions2", &[
        (
            "a.cpp",
            "struct Auth {\n    const char* user;\n};\n\nstruct Slice {\n};\n\nclass Pool {\n};\n\nclass Guard {\n};\n\nclass Cache {\n    friend class Guard;\n\n public:\n    static Pool* Get(Slice& s);\n};\n\ntemplate <class T>\nint setup(Pool& p) {\n    return sizeof(T) > 0;\n}\n\nint send(Auth a) {\n    return a.user != 0;\n}\n\nint run(Pool& p) {\n    return send(Auth{\"user\"}) + setup<Slice>(p);\n}\n",
        ),
        (
            "src/scopt/A.scala",
            "package scopt\n\nclass Config\n\nclass OptionParser[C](name: String)\n\nobject Main {\n  def run(): Any = new scopt.OptionParser[Config](\"scopt\")\n}\n",
        ),
        (
            "a.ts",
            "export interface Ctx {\n  id: number;\n}\n\nexport interface Hooks {\n  preprocess: (arg: unknown, ctx: Ctx) => unknown;\n}\n\nexport const ctx = 1;\n",
        ),
    ]);
    has(
        &got,
        &[
            ("run", "calls", "Auth"),
            ("run", "references", "Slice"),
            ("Cache.Get", "references", "Pool"),
            ("Cache", "references", "Guard"),
            ("Main.run", "calls", "OptionParser"),
            ("Hooks", "references", "Ctx"),
        ],
    );
    lacks(&got, &[("Hooks", "references", "ctx")]);
}

#[test]
fn value_places_the_reader_did_not_record() {
    let got = quals("values", &[
        (
            "a.ts",
            "export class Request {\n  retryCount = 0;\n  headers: string[] = [];\n}\n\nexport function make(first: Request): number {\n  const request = first;\n  request.retryCount = 1;\n  return first.headers.length;\n}\n",
        ),
        (
            "a.swift",
            "enum Section {\n    case body\n    case header\n}\n\nstruct Holder {\n    var section: Section\n}\n\nfunc compare(h: Holder) -> Bool {\n    return h.section == .header\n}\n",
        ),
        (
            "src/lib.rs",
            "pub struct Args {\n    pub crlf: bool,\n}\n\npub fn check(args: &Args) {\n    assert_eq!(false, args.crlf);\n}\n",
        ),
        (
            "src/app/A.scala",
            "package app\n\nclass Parser {\n  def opt[A](name: String): Int = 1\n\n  def run(): Int = opt[String](\"foo\")\n}\n",
        ),
    ]);
    has(
        &got,
        &[
            ("make", "writes", "Request.retryCount"),
            ("make", "reads", "Request.headers"),
            ("compare", "references", "Section"),
            ("check", "reads", "Args.crlf"),
            ("Parser.run", "calls", "Parser.opt"),
        ],
    );
}

/// The C# rules read out of the standard and Roslyn's binder (engine 0.5.64):
/// overloads ranked by the written predefined type and by `params` form, the
/// extensions of the closest namespace, a `using` inside a namespace block.
#[test]
fn csharp_rules_from_the_binder() {
    let dir = project("csbinder", &[
        (
            "Log.cs",
            "namespace App\n{\n    public class Log\n    {\n        public int Write(int n) { return 1; }\n\n        public int Write(object o) { return 2; }\n\n        public int Write(string s) { return 3; }\n\n        public int Many(string a, params string[] rest) { return 4; }\n\n        public int Many(string a, string b) { return 5; }\n    }\n\n    public class C\n    {\n        public int M(Log l) { return l.Write(\"x\") + l.Many(\"a\", \"b\"); }\n    }\n}\n",
        ),
        (
            "Lib.cs",
            "namespace Lib\n{\n    public class Repo\n    {\n        public int Find() { return 1; }\n    }\n}\n",
        ),
        (
            "A.cs",
            "namespace Use\n{\n    using Lib;\n\n    public class A\n    {\n        public int M(Repo r) { return r.Find(); }\n    }\n}\n\nnamespace Elsewhere\n{\n    public class Repo\n    {\n        public int Find() { return 2; }\n    }\n}\n",
        ),
    ]);
    let (g, _) = build_graph(&BuildOptions::new(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let nodes = g["nodes"].as_array().unwrap();
    let node = |id: &str| nodes.iter().find(|n| n["id"] == id).unwrap();
    let calls: BTreeSet<(String, String)> = g["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["relation"] == "calls")
        .map(|e| {
            let s = node(e["source"].as_str().unwrap());
            let t = node(e["target"].as_str().unwrap());
            let at = t["source_location"].as_str().unwrap_or("").to_string();
            (
                format!(
                    "{}:{}",
                    s["source_file"].as_str().unwrap(),
                    s["qualname"].as_str().unwrap()
                ),
                format!("{}@{}", t["qualname"].as_str().unwrap(), at.split('-').next().unwrap()),
            )
        })
        .collect();
    let want = [
        ("Log.cs:App.C.M", "App.Log.Write@L9"),
        ("Log.cs:App.C.M", "App.Log.Many@L13"),
        ("A.cs:Use.A.M", "Lib.Repo.Find@L5"),
    ];
    for (s, t) in want {
        assert!(calls.contains(&(s.to_string(), t.to_string())), "no {s} -> {t} in {calls:?}");
    }
    for (s, t) in [("Log.cs:App.C.M", "App.Log.Write@L7"), ("Log.cs:App.C.M", "App.Log.Many@L11")] {
        assert!(!calls.contains(&(s.to_string(), t.to_string())), "{s} -> {t} in {calls:?}");
    }
}

#[test]
fn csharp_extensions_of_the_closest_namespace() {
    let got = quals("csclosest", &[(
        "A.cs",
        "namespace App\n{\n    public class Repo\n    {\n    }\n\n    public static class Outer\n    {\n        public static int Size(this Repo r) { return 1; }\n    }\n\n    namespace Inner\n    {\n        public static class Near\n        {\n            public static int Size(this Repo r) { return 2; }\n        }\n\n        public class C\n        {\n            public int M(Repo r) { return r.Size(); }\n        }\n    }\n}\n",
    )]);
    has(&got, &[("App.Inner.C.M", "calls", "App.Inner.Near.Size")]);
    lacks(&got, &[("App.Inner.C.M", "calls", "App.Outer.Size")]);
}

/// Rust's rules read from the Reference (engine 0.5.65): a `match` arm's
/// binding, `Self` in a struct's fields, a module beside a function of its
/// name, a `use` in a block, a glob shadowed by an item, 2018 paths.
#[test]
fn rust_rules_from_the_reference() {
    let got = quals("rsref", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        (
            "src/lib.rs",
            "pub mod m1;\npub mod m2;\npub mod other;\n\nuse m1::make;\nuse other::*;\n\npub struct Foo;\n\npub fn size() -> i32 {\n    1\n}\n\npub fn pick(o: Option<i32>) -> i32 {\n    match o {\n        Some(size) => size,\n        None => size(),\n    }\n}\n\npub struct Node {\n    pub next: Option<Box<Self>>,\n}\n\nimpl Node {\n    pub fn value(&self) -> i32 {\n        1\n    }\n}\n\npub fn second(n: &Node) -> i32 {\n    n.next.as_ref().unwrap().value()\n}\n\npub mod log {\n    pub fn write() -> i32 {\n        1\n    }\n}\n\npub fn log() -> i32 {\n    2\n}\n\npub fn run() -> i32 {\n    log::write() + log()\n}\n\npub fn inner() -> i32 {\n    use m2::make;\n    make()\n}\n\npub fn globbed() -> usize {\n    let _b = Bar;\n    0\n}\n\npub mod a {\n    pub mod m {\n        pub fn f() -> i32 {\n            2\n        }\n    }\n\n    use m::f;\n\n    pub fn go() -> i32 {\n        f()\n    }\n}\n",
        ),
        ("src/m1.rs", "pub fn make() -> i32 {\n    1\n}\n"),
        ("src/m2.rs", "pub fn make() -> i32 {\n    2\n}\n"),
        ("src/other.rs", "pub struct Foo;\npub struct Bar;\n"),
    ]);
    has(
        &got,
        &[
            ("pick", "calls", "size"),
            ("second", "calls", "Node.value"),
            ("run", "calls", "log.write"),
            ("run", "calls", "log"),
            ("globbed", "references", "Bar"),
            ("a.go", "calls", "a.m.f"),
        ],
    );
    let inner: Vec<_> = got.iter().filter(|(s, r, _)| s == "inner" && r == "calls").collect();
    assert_eq!(inner.len(), 1, "inner calls one make: {inner:?}");
}

#[test]
fn rust_a_raw_identifier_has_its_plain_name() {
    let got = quals("rsraw", &[(
        "src/lib.rs",
        "pub mod other { pub fn foo() -> i32 { 2 } }\npub fn foo() -> i32 { 1 }\npub fn run() -> i32 { r#foo() }\n",
    )]);
    has(&got, &[("run", "calls", "foo")]);
    lacks(&got, &[("run", "calls", "other.foo")]);
}

#[test]
fn rust_a_named_struct_is_no_value_beside_a_function_of_its_name() {
    let got = edges("rsnamespaces", &[(
        "src/lib.rs",
        "pub struct Shape { pub side: i32 }\n#[allow(non_snake_case)]\npub fn Shape() -> i32 { 1 }\npub struct Meters(pub i32);\npub fn run() -> i32 { Shape() }\npub fn measure() -> Meters { Meters(3) }\n",
    )]);
    has(&got, &[("run()", "calls", "Shape()"), ("measure()", "calls", "Meters")]);
    lacks(&got, &[("run()", "calls", "Shape")]);
}

#[test]
fn rust_unit_structs_and_unions_are_values_not_calls() {
    let got = quals("rsvalues", &[(
        "src/lib.rs",
        "pub struct Cookie;\npub union Bits { pub i: u32 }\npub struct Plain { pub i: u32 }\npub fn jar() -> i32 { let _c = [Cookie, Cookie {}]; 1 }\npub fn make() -> Bits { Bits { i: 1 } }\npub fn read(u: Bits) -> u32 { unsafe { u.i } }\n",
    )]);
    has(
        &got,
        &[
            ("jar", "references", "Cookie"),
            ("make", "references", "Bits"),
            ("read", "reads", "Bits.i"),
        ],
    );
    lacks(
        &got,
        &[
            ("jar", "calls", "Cookie"),
            ("make", "calls", "Bits"),
            ("make", "references", "Plain"),
            ("read", "reads", "Plain.i"),
        ],
    );
}

#[test]
fn rust_super_can_be_repeated_and_follow_self() {
    let got = quals("rssupers", &[(
        "src/lib.rs",
        "pub fn f() -> i32 { 0 }\npub mod a {\n    pub fn f() -> i32 { 1 }\n    pub mod b {\n        pub fn f() -> i32 { 2 }\n        pub mod c {\n            pub fn direct() -> i32 { super::super::f() }\n            pub fn from_self() -> i32 { self::super::super::f() }\n        }\n    }\n}\n",
    )]);
    has(&got, &[("a.b.c.direct", "calls", "a.f"), ("a.b.c.from_self", "calls", "a.f")]);
    lacks(
        &got,
        &[
            ("a.b.c.direct", "calls", "a.b.f"),
            ("a.b.c.from_self", "calls", "a.b.f"),
            ("a.b.c.direct", "calls", "f"),
            ("a.b.c.from_self", "calls", "f"),
        ],
    );
}

#[test]
fn rust_path_attributes_name_the_module_file() {
    let got = quals("rsmodulepaths", &[
        (
            "src/lib.rs",
            "#[path = \"other.rs\"]\npub mod c;\n\npub mod inline {\n    #[path = \"other.rs\"]\n    pub mod inner;\n}\n\n#[cfg_attr(not(any()), path = \"first.rs\")]\n#[cfg_attr(any(), path = \"second.rs\")]\npub mod os;\n\npub fn run() -> i32 { c::from_c() + inline::inner::from_inline() + os::from_os() }\n",
        ),
        ("src/other.rs", "pub fn from_c() -> i32 { 1 }\n"),
        ("src/c.rs", "pub fn wrong_c() -> i32 { 2 }\n"),
        ("src/inline/other.rs", "pub fn from_inline() -> i32 { 3 }\n"),
        ("src/first.rs", "pub fn from_os() -> i32 { 4 }\n"),
        ("src/second.rs", "pub fn wrong_os() -> i32 { 5 }\n"),
    ]);
    has(
        &got,
        &[("run", "calls", "from_c"), ("run", "calls", "from_inline"), ("run", "calls", "from_os")],
    );
    lacks(&got, &[("run", "calls", "wrong_c"), ("run", "calls", "wrong_os")]);
}

#[test]
fn rust_2015_paths_start_at_the_crate_root() {
    let got = quals("rs2015", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2015\"\n"),
        (
            "src/lib.rs",
            "pub fn root() -> i32 { 1 }\npub mod foo { pub fn f() -> i32 { 1 } }\npub mod bar {\n    pub fn root() -> i32 { 2 }\n    pub mod foo { pub fn f() -> i32 { 2 } }\n    use foo::f;\n    use foo as globbed;\n    pub fn run() -> i32 { f() + ::root() + globbed::f() }\n}\n",
        ),
    ]);
    has(&got, &[("bar.run", "calls", "foo.f"), ("bar.run", "calls", "root")]);
    lacks(&got, &[("bar.run", "calls", "bar.foo.f"), ("bar.run", "calls", "bar.root")]);
}

#[test]
fn rust_globs_import_only_names_visible_from_the_use() {
    let got = quals("rsglobvisibility", &[(
        "src/lib.rs",
        "mod a {\n    fn secret() -> i32 { 1 }\n    pub fn open() -> i32 { secret() }\n}\nmod b {\n    pub fn secret() -> i32 { 2 }\n    use crate::a::open as hidden;\n}\nuse a::*;\nuse b::*;\npub fn run() -> i32 { secret() + open() }\npub fn no_private_import() -> i32 { hidden() }\nmod p {\n    use crate::a::open as inherited;\n    pub mod child {\n        use super::*;\n        pub fn run() -> i32 { inherited() }\n    }\n}\n",
    )]);
    has(
        &got,
        &[
            ("run", "calls", "b.secret"),
            ("run", "calls", "a.open"),
            ("p.child.run", "calls", "a.open"),
        ],
    );
    lacks(&got, &[("run", "calls", "a.secret"), ("no_private_import", "calls", "a.open")]);
}

#[test]
fn rust_a_blocks_glob_beats_the_modules_named_import() {
    let got = quals("rsblockglob", &[(
        "src/lib.rs",
        "pub mod glob { pub fn amb() -> i32 { 1 } }\npub mod outer { pub fn amb() -> i32 { 2 } }\nuse outer::amb;\npub fn top() -> i32 { amb() }\npub fn run() -> i32 {\n    use glob::*;\n    amb()\n}\n",
    )]);
    has(&got, &[("top", "calls", "outer.amb"), ("run", "calls", "glob.amb")]);
    lacks(&got, &[("run", "calls", "outer.amb")]);
}

#[test]
fn rust_self_import_leaves_the_local_function_in_the_value_namespace() {
    let got = quals("rsselfnamespace", &[(
        "src/lib.rs",
        "mod bar { pub mod foo { pub fn g() -> i32 { 1 } } pub fn foo() -> i32 { 2 } }\nuse bar::foo::{self};\npub fn foo() -> i32 { 3 }\npub fn run() -> i32 { foo() + foo::g() }\n",
    )]);
    has(&got, &[("run", "calls", "foo"), ("run", "calls", "bar.foo.g")]);
    lacks(&got, &[("run", "calls", "bar.foo")]);
}

/// Go's rules from the specification (engine 0.5.66): the member at the
/// shallowest depth of embedding, and each `switch` clause a block.
#[test]
fn go_rules_from_the_spec() {
    let got = quals("gospec", &[
        ("go.mod", "module example.com/app\n\ngo 1.22\n"),
        (
            "a.go",
            "package app\n\ntype Inner struct{}\n\nfunc (Inner) Name() string {\n\treturn \"inner\"\n}\n\ntype Middle struct {\n\tInner\n}\n\ntype Named struct{}\n\nfunc (Named) Name() string {\n\treturn \"named\"\n}\n\ntype Outer struct {\n\tMiddle\n\tNamed\n}\n\nfunc Run(o Outer) string {\n\treturn o.Name()\n}\n\nfunc helper() int {\n\treturn 1\n}\n\nfunc Pick(n int) int {\n\tswitch n {\n\tcase 1:\n\t\thelper := 2\n\t\treturn helper\n\tdefault:\n\t\treturn helper()\n\t}\n}\n",
        ),
    ]);
    has(&got, &[("Run", "calls", "Named.Name"), ("Pick", "calls", "helper")]);
    lacks(&got, &[("Run", "calls", "Inner.Name")]);
}

/// TypeScript's rules from the compiler's name resolver (engine 0.5.67): a
/// type position passes over a value of the name, `typeof x` names the
/// value, and interfaces of one name merge.
#[test]
fn typescript_rules_from_the_name_resolver() {
    let got = quals("tsnr", &[(
        "a.ts",
        "export interface Repo {\n  find(): number\n}\n\nexport interface Repo {\n  save(): void\n}\n\nexport function run(r: Repo): number {\n  const Repo = 1\n  const other: Repo = r\n  other.save()\n  return other.find() + Repo\n}\n",
    )]);
    has(&got, &[("run", "calls", "Repo.find"), ("run", "calls", "Repo.save")]);
}

/// `Outer.this` is the object of a class that is named; `self` is no word of
/// Java's, and a method called `self` on a typed receiver is that method
/// (found by `benchmarks/neutrality.py`: the call went to the class).
#[test]
fn java_a_method_named_self_is_a_method() {
    let got = quals("javaself", &[(
        "app/A.java",
        "package app;\n\nclass Repo {\n    int self() {\n        return 1;\n    }\n}\n\nclass Other {\n    int self() {\n        return 2;\n    }\n}\n\npublic class A {\n    int run(Repo r) {\n        return r.self();\n    }\n}\n",
    )]);
    has(&got, &[("A.run", "calls", "Repo.self")]);
    assert!(
        !got.iter().any(|(s, r, t)| s == "A.run" && r == "calls" && t != "Repo.self"),
        "{got:#?}"
    );
}

/// Java's rules from the JLS and javac (engine 0.5.68): `Outer.this`, an
/// interface's constant, and phase 1 and specificity of overloads for an
/// integer literal.
#[test]
fn java_rules_from_the_jls() {
    let got = quals("javajls", &[
        ("app/Limits.java", "package app;\n\npublic interface Limits {\n    int MAX = 10;\n}\n"),
        (
            "app/A.java",
            "package app;\n\npublic class A implements Limits {\n    int size() {\n        return 1;\n    }\n\n    int cap(int n) {\n        return Math.min(n, MAX);\n    }\n\n    class Inner {\n        int size() {\n            return 2;\n        }\n\n        int run() {\n            return A.this.size() + size();\n        }\n    }\n}\n",
        ),
    ]);
    has(
        &got,
        &[
            ("A.cap", "reads", "Limits.MAX"),
            ("A.Inner.run", "calls", "A.size"),
            ("A.Inner.run", "calls", "A.Inner.size"),
        ],
    );
}

/// Kotlin's rules from the specification (engine 0.5.69): operator and infix
/// calls, `super<A>`, and a local extension before a top-level one.
#[test]
fn kotlin_rules_from_the_spec() {
    let got = quals("ktspec", &[(
        "src/app/A.kt",
        "package app\n\nclass Money(val cents: Int) {\n    operator fun plus(o: Money): Money = Money(cents + o.cents)\n\n    operator fun get(i: Int): Int = i\n\n    infix fun upTo(hi: Int): Int = hi - cents\n}\n\nfun total(a: Money, b: Money): Int = (a + b)[0] + (a upTo 10)\n\ninterface A {\n    fun f(): Int = 1\n}\n\ninterface B {\n    fun f(): Int = 2\n}\n\nclass C : A, B {\n    override fun f(): Int = super<A>.f() + super<B>.f()\n}\n\nclass Repo\n\nfun Repo.size(): Int = 1\n\nfun run(r: Repo): Int {\n    fun Repo.size(): Int = 2\n    return r.size()\n}\n",
    )]);
    has(
        &got,
        &[
            ("total", "calls", "Money.plus"),
            ("total", "calls", "Money.upTo"),
            ("C.f", "calls", "A.f"),
            ("C.f", "calls", "B.f"),
            ("run", "calls", "run.size"),
        ],
    );
}

/// C++ and Swift rules from clang and the Swift compiler (engine 0.5.71):
/// `::f`, an inline namespace, `operator+`, an exact match and a
/// non-template overload; a local function's overloads are its scope's.
#[test]
fn cpp_and_swift_rules_from_the_compilers() {
    let got = quals("cppswift", &[
        (
            "a.cc",
            "int Helper() {\n  return 1;\n}\n\nnamespace lib {\ninline namespace v2 {\nint Get() {\n  return 2;\n}\n}  // namespace v2\n}  // namespace lib\n\nnamespace app {\nint Helper() {\n  return 2;\n}\n\nint Run() {\n  return ::Helper() + lib::Get();\n}\n}  // namespace app\n\nclass Money {\n public:\n  int cents;\n  Money operator+(const Money& o) const {\n    return Money{cents + o.cents};\n  }\n};\n\nMoney Total(const Money& a, const Money& b) {\n  return a + b;\n}\n",
        ),
        (
            "j.swift",
            "class Job {\n  func h() -> Int {\n    return 1\n  }\n\n  func run() -> Int {\n    func h() -> Int {\n      return 2\n    }\n    return h()\n  }\n}\n",
        ),
    ]);
    has(
        &got,
        &[
            ("app.Run", "calls", "Helper"),
            ("app.Run", "calls", "lib.v2.Get"),
            ("Total", "calls", "Money.operator+"),
            ("Job.run", "calls", "Job.run.h"),
        ],
    );
    lacks(&got, &[("app.Run", "calls", "app.Helper"), ("Job.run", "calls", "Job.h")]);
}

/// C++20 rewritten and reversed comparison candidates: `!=` falls back to
/// `==`, a relational operator to `<=>`, and equality can reverse its operands.
/// An operator written for the expression still beats every fallback.
#[test]
fn cpp_rewritten_and_reversed_comparison_operators() {
    let got = quals("cppcomparisons", &[(
        "a.cc",
        "#include <compare>\n\nstruct P {\n  int v;\n  bool operator==(const P& o) const { return v == o.v; }\n  auto operator<=>(const P& o) const = default;\n};\nstruct Q {\n  int v;\n  bool operator==(const Q& o) const { return v == o.v; }\n  bool operator<(const Q& o) const { return v < o.v; }\n};\nbool Run(const P& a, const P& b) { return a != b; }\nbool RunRelational(const P& a, const P& b) { return a < b; }\n\nclass Id {\n public:\n  bool operator==(const Id& o) const { return true; }\n  bool operator==(int n) const { return true; }\n};\nclass Other {\n public:\n  bool operator==(const Other& o) const { return true; }\n};\nbool Differ(const Id& a, const Id& b) { return a != b; }\nbool Same(const Id& a) { return 5 == a; }\n\nclass Ver {\n public:\n  std::strong_ordering operator<=>(const Ver& o) const { return std::strong_ordering::equal; }\n};\nbool Older(const Ver& a, const Ver& b) { return a < b; }\n\nstruct Meters { int v; };\nstruct Feet { int v; bool operator==(const Meters& m) const { return v == m.v; } };\nstruct Plain { int v; bool operator==(const Meters& m) const { return false; } };\nbool check(Meters m, Feet f) { return m == f; }\n\nstruct S {\n  friend std::strong_ordering operator<=>(const S&, const S&) { return std::strong_ordering::equal; }\n  friend bool operator<(const S&, const S&) { return true; }\n};\nbool Less(const S& a, const S& b) { return a < b; }\n\nstruct DirectNot {\n  bool operator==(const DirectNot& o) const { return true; }\n  bool operator!=(const DirectNot& o) const { return false; }\n};\nbool DirectDiffer(const DirectNot& a, const DirectNot& b) { return a != b; }\n",
    )]);
    has(
        &got,
        &[
            ("Run", "calls", "P.operator=="),
            ("RunRelational", "calls", "P.operator<=>"),
            ("Differ", "calls", "Id.operator=="),
            ("Same", "calls", "Id.operator=="),
            ("Older", "calls", "Ver.operator<=>"),
            ("check", "calls", "Feet.operator=="),
            ("Less", "calls", "S.operator<"),
            ("DirectDiffer", "calls", "DirectNot.operator!="),
        ],
    );
    lacks(
        &got,
        &[
            ("Run", "calls", "Q.operator=="),
            ("RunRelational", "calls", "Q.operator<"),
            ("Differ", "calls", "Other.operator=="),
            ("check", "calls", "Plain.operator=="),
            ("Less", "calls", "S.operator<=>"),
            ("DirectDiffer", "calls", "DirectNot.operator=="),
        ],
    );
}

/// C++ operator expressions use argument-dependent lookup: a namespace's
/// non-member operator is a candidate, while an unrelated namespace's operator
/// is not ([basic.lookup.argdep], [over.match.oper]).
#[test]
fn cpp_operator_lookup_uses_argument_namespaces() {
    let got = quals("cppoperatoradl", &[(
        "a.cc",
        "namespace shop {\nstruct Money { int cents; };\nMoney operator+(const Money& a, const Money& b) { return a; }\n}\nnamespace other {\nshop::Money operator+(const shop::Money& a, const shop::Money& b) { return a; }\n}\nshop::Money Total(const shop::Money& a, const shop::Money& b) { return a + b; }\n\nnamespace geo { struct Pt { int x; }; Pt operator+(Pt a, Pt b) { return a; } }\nstruct Pt2 { int x; };\nPt2 operator+(Pt2 a, Pt2 b) { return a; }\ngeo::Pt add(geo::Pt a, geo::Pt b) { return a + b; }\n",
    )]);
    has(&got, &[("Total", "calls", "shop.operator+"), ("add", "calls", "geo.operator+")]);
    lacks(&got, &[("Total", "calls", "other.operator+"), ("add", "calls", "operator+")]);
}

/// C++ hidden friends are ADL candidates of unqualified calls and operator
/// expressions. The exact friend beats an incompatible namespace overload;
/// a friend of an unrelated class is not a candidate.
#[test]
fn cpp_hidden_friends_are_found_by_argument_dependent_lookup() {
    let got = quals("cpphiddenfriends", &[(
        "a.cc",
        "struct X { friend int peek(X x) { return 1; } };\nint peek(long n) { return 2; }\nint Run(X x) { return peek(x); }\n\nclass Box { public: friend int peek(const Box& b) { return 1; } };\nint UseBox(const Box& b) { return peek(b); }\n\nnamespace geo { struct P { int v; friend int operator+(P a, P b) { return a.v + b.v; } }; }\nnamespace other { struct Q { int v; }; int operator+(Q a, Q b) { return a.v + b.v; } }\nint run() { geo::P a{1}, b{2}; return a + b; }\n",
    )]);
    has(
        &got,
        &[
            ("Run", "calls", "X.peek"),
            ("UseBox", "calls", "Box.peek"),
            ("run", "calls", "geo.P.operator+"),
        ],
    );
    lacks(
        &got,
        &[
            ("Run", "calls", "peek"),
            ("UseBox", "calls", "peek"),
            ("run", "calls", "other.operator+"),
        ],
    );
}

/// Unqualified C++ calls add the direct functions of each argument class's
/// innermost namespace. A using-directive adds no ADL candidate, and an explicit
/// template-id still names its function ([basic.lookup.argdep], [temp.names]).
#[test]
fn cpp_unqualified_calls_use_argument_dependent_lookup() {
    let got = quals("cppunqualifiedadl", &[(
        "a.cc",
        "namespace lib { struct S {}; }\nnamespace other { void show(lib::S) {} }\nnamespace lib { using namespace other; }\nvoid show(lib::S) {}\nvoid run_show() { lib::S s; show(s); }\n\nnamespace ns { struct S {}; template<class T> int f(S) { return 1; } }\nnamespace other { template<class T> int f(ns::S) { return 2; } }\nint run_template() { ns::S s; return f<int>(s); }\n\nnamespace ui { struct Widget {}; void touch(Widget) {} }\nvoid touch(int) {}\nvoid run_touch() { ui::Widget w; touch(w); }\n",
    )]);
    has(
        &got,
        &[
            ("run_show", "calls", "show"),
            ("run_template", "calls", "ns.f"),
            ("run_touch", "calls", "ui.touch"),
        ],
    );
    lacks(
        &got,
        &[
            ("run_show", "calls", "other.show"),
            ("run_template", "calls", "other.f"),
            ("run_touch", "calls", "touch"),
        ],
    );
}

/// A friend class template names the class of the innermost enclosing
/// namespace, not a global class of the same spelling ([namespace.memdef]).
#[test]
fn cpp_friend_template_type_uses_innermost_namespace() {
    let got = quals("cppfriendinnermost", &[(
        "a.cc",
        "template<class T> class Peer { };\nnamespace b {\ntemplate<class T> class Safe { template<class U> friend class Peer; };\ntemplate<class T> class Peer { };\n}\nint main() { b::Safe<int> s; }\n",
    )]);
    has(&got, &[("b.Safe", "references", "b.Peer")]);
    lacks(&got, &[("b.Safe", "references", "Peer")]);
}

/// Python, PHP and Ruby rules from their references (engine 0.5.73): a
/// class body's names are no names of its methods, `global`, a trait before
/// the parent, the last included module first, a Ruby local only after its
/// assignment.
#[test]
fn python_php_ruby_rules_from_their_references() {
    let got = quals("pyphprb", &[
        (
            "a.py",
            "counter = 0\n\n\ndef helper():\n    return 1\n\n\nclass A:\n    def helper(self):\n        return 2\n\n    def run(self):\n        return helper()\n\n\ndef bump():\n    global counter\n    counter = counter + 1\n    return counter\n",
        ),
        (
            "t.php",
            "<?php\nclass Base\n{\n    public function hello(): string\n    {\n        return 'base';\n    }\n}\n\ntrait T\n{\n    public function hello(): string\n    {\n        return 'trait';\n    }\n}\n\nclass C extends Base\n{\n    use T;\n\n    public function run(): string\n    {\n        return $this->hello();\n    }\n}\n",
        ),
        (
            "r.rb",
            "module A\n  def hi\n    'a'\n  end\nend\n\nmodule B\n  def hi\n    'b'\n  end\nend\n\nclass K\n  include A\n  include B\n\n  def helper\n    1\n  end\n\n  def run\n    x = helper\n    helper = 2\n    x + helper + hi.size\n  end\nend\n",
        ),
    ]);
    has(
        &got,
        &[
            ("A.run", "calls", "helper"),
            ("bump", "writes", "counter"),
            ("C.run", "calls", "T.hello"),
            ("K.run", "calls", "K.helper"),
            ("K.run", "calls", "B.hi"),
        ],
    );
    lacks(
        &got,
        &[
            ("A.run", "calls", "A.helper"),
            ("C.run", "calls", "Base.hello"),
            ("K.run", "calls", "A.hi"),
        ],
    );
}

/// Scala's rules from the Scala 3 typer (engine 0.5.74): a wildcard import
/// before another unit's package member, and an `export` clause's forwards.
#[test]
fn scala_rules_from_the_typer() {
    let got = quals("scalatyper", &[
        ("src/lib/Repo.scala", "package lib\n\nclass Repo {\n  def find: Int = 1\n}\n"),
        ("src/app/Repo.scala", "package app\n\nclass Repo {\n  def find: Int = 2\n}\n"),
        (
            "src/app/A.scala",
            "package app\n\nimport lib._\n\nclass Printer {\n  def print(): Int = 1\n}\n\nobject Facade {\n  private val p = new Printer\n  export p.print\n}\n\nobject Main {\n  def run(r: Repo): Int = r.find + Facade.print()\n}\n",
        ),
    ]);
    has(&got, &[("Main.run", "calls", "Printer.print"), ("Main.run", "calls", "Repo.find")]);
    let finds: Vec<_> = got
        .iter()
        .filter(|(s, r, t)| s == "Main.run" && r == "calls" && t == "Repo.find")
        .collect();
    assert_eq!(finds.len(), 1);
}

/// C++ (engine 0.5.76): in a member of `Status`, `Status::OK()` names the
/// class before `::`, not the constructor of its name; a gtest test is a
/// method of its fixture and sees the fixture's fields.
#[test]
fn cpp_the_class_before_its_constructor_and_gtest_fixtures() {
    let got = quals("cppctor", &[
        (
            "status.h",
            "class Status {\n public:\n  Status(const Status& rhs);\n  static Status OK() {\n    return Status();\n  }\n  Status Copy();\n};\n\ninline Status::Status(const Status& rhs) {\n}\n",
        ),
        (
            "status.cc",
            "#include \"status.h\"\n\nStatus Status::Copy() {\n  Status s = Status::OK();\n  return s;\n}\n",
        ),
        (
            "db_test.cc",
            "class Db {\n public:\n  int Write() {\n    return 1;\n  }\n};\n\nclass DbTest {\n public:\n  Db db_;\n};\n\nTEST_F(DbTest, Writes) {\n  db_.Write();\n}\n",
        ),
    ]);
    has(&got, &[("Status.Copy", "calls", "Status.OK"), ("DbTest.Writes", "calls", "Db.Write")]);
}

/// Rust (engine 0.5.80, from rust-analyzer on ripgrep): in a macro's
/// arguments, `Mode::Count` is a path to the variant, and `c.n` a member;
/// the last name is never read as a bare name of the module (a struct
/// `Count` beside the enum's variant).
#[test]
fn rust_a_path_in_a_macro_argument_is_no_bare_name() {
    let got = quals("rsmacropath", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        (
            "src/lib.rs",
            "pub struct Count;\n\npub enum Mode {\n    Count,\n    Json,\n}\n\npub fn is_count(m: Mode) -> bool {\n    matches!(m, Mode::Count)\n}\n\npub fn run() {\n    assert!(is_count(Mode::Count));\n    let all = vec![Mode::Count, Mode::Json];\n    drop(all);\n}\n",
        ),
    ]);
    has(&got, &[("run", "references", "Mode"), ("run", "calls", "is_count")]);
    assert!(
        !got.iter().any(|(_, r, t)| r == "references" && t == "Count"),
        "a variant read as the struct of its name: {got:?}"
    );
}

/// Rust (engine 0.5.80, from rust-analyzer on ripgrep's searcher): the bound
/// of `impl<X: Sink> Core<X>` is the bound of `Core`'s parameter, so a method
/// called on a field typed by it is the trait's own, not the method of a
/// blanket `impl Sink for &mut S` beside it.
#[test]
fn rust_an_impl_bound_types_the_struct_parameter() {
    let got = quals("rsimplbound", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        (
            "src/lib.rs",
            "pub trait Sink {\n    fn matched(&mut self, n: u64) -> bool;\n}\n\nimpl<'a, S: Sink> Sink for &'a mut S {\n    fn matched(&mut self, n: u64) -> bool {\n        (**self).matched(n)\n    }\n}\n\npub struct Core<S> {\n    sink: S,\n}\n\nimpl<X: Sink> Core<X> {\n    pub fn run(&mut self) -> bool {\n        self.sink.matched(1)\n    }\n}\n",
        ),
    ]);
    has(&got, &[("Core.run", "calls", "Sink.matched")]);
    assert!(!got.contains(&("Core.run".into(), "calls".into(), "S.matched".into())));
}

/// Rust (engine 0.5.80, from rust-analyzer on axum and actix): an item of
/// another module of the crate is no name of a file that does not `use` it;
/// `Result` there is the prelude's, not a module's `type Result`.
#[test]
fn rust_an_item_of_another_module_needs_a_use() {
    let got = quals("rsmodscope", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("src/lib.rs", "mod http;\n\npub fn top() -> Result<(), ()> {\n    Ok(())\n}\n"),
        (
            "src/http/mod.rs",
            "mod extractor;\n\npub type Result<T, E = String> = std::result::Result<T, E>;\n\npub fn own() -> Result<()> {\n    Ok(())\n}\n",
        ),
        ("src/http/extractor.rs", "pub fn child() -> Result<(), ()> {\n    Ok(())\n}\n"),
    ]);
    has(&got, &[("own", "references", "Result")]);
    for who in ["top", "child"] {
        assert!(
            !got.contains(&(who.into(), "references".into(), "Result".into())),
            "{who}: {got:?}"
        );
    }
}

/// Rust (engine 0.5.80, from rust-analyzer on ripgrep's printer): the size of
/// a slice a method returns is the slice's, not an element's method of the
/// name; an element taken from it (`[0]`) is asked as before.
#[test]
fn rust_the_size_of_a_returned_slice_is_the_slice_s() {
    let got = quals("rsslicesize", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("src/lib.rs", "pub struct Match {\n    start: usize,\n}\n\nimpl Match {\n    pub fn is_empty(&self) -> bool {\n        self.start == 0\n    }\n\n    pub fn len(&self) -> usize {\n        self.start\n    }\n}\n\npub struct Sunk {\n    matches: Vec<Match>,\n}\n\nimpl Sunk {\n    pub fn matches(&self) -> &[Match] {\n        &self.matches\n    }\n}\n\npub fn none(s: &Sunk) -> bool {\n    s.matches().is_empty()\n}\n\npub fn first_empty(s: &Sunk) -> bool {\n    s.matches()[0].is_empty()\n}\n"),
    ]);
    has(&got, &[("first_empty", "calls", "Match.is_empty")]);
    assert!(!got.contains(&("none".into(), "calls".into(), "Match.is_empty".into())), "{got:?}");
}

/// Rust (engine 0.5.80, from rust-analyzer on ripgrep's matcher): a path that
/// starts at a primitive type (`usize::from(b)`) is the language's; no guess
/// goes to a project's `impl From<…> for std::io::Error`.
#[test]
fn rust_a_primitive_type_path_is_the_language_s() {
    let got = quals("rsprimitive", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        (
            "src/lib.rs",
            "pub struct Wrapper(u8);\n\nimpl From<Wrapper> for std::io::Error {\n    fn from(_w: Wrapper) -> Self {\n        std::io::Error::other(\"x\")\n    }\n}\n\npub fn index(b: u8) -> usize {\n    usize::from(b)\n}\n",
        ),
    ]);
    assert!(!got.iter().any(|(s, r, _)| s == "index" && r == "calls"), "{got:?}");
}

/// C# (engine 0.5.80, from Roslyn on restsharp): an argument that is the
/// caller's parameter, declared with the very type an overload's parameter is
/// written with, picks that overload over one taking another constructed type.
#[test]
fn csharp_an_identity_conversion_picks_the_overload() {
    let got = quals("csidentity", &[("P.cs", "using System;\nusing System.Collections.Generic;\n\nnamespace App\n{\n    public static class P\n    {\n        static int Run(Func<object, IEnumerable<IFormattable>> get) => 1;\n\n        static int Run(Func<object, IEnumerable<IConvertible>> get) => 2;\n\n        static int Go(Func<object, IEnumerable<IFormattable>> getFormattables) => Run(getFormattables);\n    }\n}\n")]);
    let runs: Vec<_> = got
        .iter()
        .filter(|(s, r, t)| s == "App.P.Go" && r == "calls" && t == "App.P.Run")
        .collect();
    assert_eq!(runs.len(), 1, "{got:?}");
}

// Python, from scip-python's answers on httpx and click (benchmarks/oracle_scip.py)

#[test]
fn python_a_name_of_another_module_needs_an_import() {
    let got = edges(
        "py-own-names",
        &[
            ("a/x.py", "def f(p):\n    return opener(p)\n\n\ndef g(p):\n    return open(p)\n"),
            ("b/y.py", "def opener(url):\n    pass\n\n\ndef open(url):\n    pass\n"),
        ],
    );
    lacks(&got, &[("f()", "calls", "opener()"), ("g()", "calls", "open()")]);
}

#[test]
fn python_an_enum_member_names_its_enum() {
    let got = edges("py-enum", &[(
        "a.py",
        "import enum\n\n\nclass State(enum.Enum):\n    OPEN = 1\n    CLOSED = 2\n\n\nclass Plain:\n    LIMIT = 3\n\n\ndef closed(s):\n    return s == State.CLOSED\n",
    )]);
    has(&got, &[("closed()", "references", "State")]);
}

#[test]
fn python_a_typed_default_value_is_read() {
    let got = edges("py-default", &[(
        "a.py",
        "class UseDefault:\n    pass\n\n\nUSE_DEFAULT = UseDefault()\n\n\nclass Client:\n    def get(self, url: str, *, timeout: float | UseDefault = USE_DEFAULT) -> None:\n        return None\n",
    )]);
    has(&got, &[(".get()", "reads", "USE_DEFAULT")]);
}

#[test]
fn python_a_type_alias_written_as_an_annotation_is_referenced() {
    let got = edges("py-alias", &[(
        "a.py",
        "import typing\n\nNumber = typing.Union[int, float]\nLIMIT = 3\n\n\ndef double(x: Number) -> Number:\n    return x * LIMIT\n",
    )]);
    has(&got, &[("double()", "references", "Number"), ("double()", "reads", "LIMIT")]);
}

#[test]
fn python_a_field_is_typed_by_its_parameter_and_a_union_by_the_member() {
    let got = edges("py-fields", &[(
        "a.py",
        "import urllib.request\n\n\nclass Request:\n    def __init__(self):\n        self.headers = {}\n\n\nclass Sync:\n    def close(self):\n        pass\n\n\nclass Async:\n    async def aclose(self):\n        pass\n\n\nclass Response:\n    def __init__(self, request: Request, stream: Sync | Async | None = None):\n        self.request = request\n        self.stream = stream\n        self.headers = {}\n\n    def close(self):\n        self.stream.close()\n\n    async def aclose(self):\n        await self.stream.aclose()\n\n\nclass Compat(urllib.request.Request):\n    def __init__(self, request: Request) -> None:\n        self.request = request\n\n    def add(self, key, value):\n        self.request.headers[key] = value\n",
    )]);
    has(
        &got,
        &[
            (".close()", "calls", ".close()"),
            (".aclose()", "calls", ".aclose()"),
            (".add()", "writes", "headers"),
        ],
    );
    // (labels repeat: the targets are the union's types, never Response's own)
    let dir = project("py-fields-ids", &[("a.py", "class Sync:\n    def close(self):\n        pass\n\n\nclass Async:\n    async def aclose(self):\n        pass\n\n\nclass Response:\n    def __init__(self, stream: Sync | Async | None = None):\n        self.stream = stream\n\n    def close(self):\n        self.stream.close()\n\n    async def aclose(self):\n        await self.stream.aclose()\n")]);
    let (g, _) = build_graph(&BuildOptions::new(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let calls: BTreeSet<(String, String)> = g["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["relation"] == "calls")
        .map(|e| {
            (e["source"].as_str().unwrap().to_string(), e["target"].as_str().unwrap().to_string())
        })
        .collect();
    assert!(calls.contains(&("a_response_close".into(), "a_sync_close".into())), "{calls:?}");
    assert!(calls.contains(&("a_response_aclose".into(), "a_async_aclose".into())), "{calls:?}");
    assert!(!calls.iter().any(|(s, t)| s == t), "no definition calls itself: {calls:?}");
}

#[test]
fn go_an_element_of_a_named_slice_type_or_a_slice_field_is_the_element_type_s() {
    let got = edges("go-elem", &[
        ("go.mod", "module example.com/app\n\ngo 1.21\n"),
        ("a.go", "package app\n\ntype Command struct{ use string }\n\nfunc (c *Command) Name() string {\n\treturn c.use\n}\n\ntype byName []*Command\n\nfunc (c byName) Less(i, j int) bool {\n\treturn c[i].Name() < c[j].Name()\n}\n"),
        ("b.go", "package app\n\ntype group struct{ n int }\n\nfunc (g group) inverse() group {\n\treturn group{-g.n}\n}\n\ntype window struct {\n\tvalues []group\n\tidx    int\n}\n\nfunc (w *window) flip() group {\n\treturn w.values[w.idx].inverse()\n}\n"),
    ]);
    has(&got, &[(".Less()", "calls", ".Name()"), (".flip()", "calls", ".inverse()")]);
}

#[test]
fn go_an_embedded_field_is_named_by_its_type() {
    let got = edges("go-embedded", &[
        ("go.mod", "module example.com/app\n\ngo 1.21\n"),
        ("a.go", "package app\n\ntype basicWriter struct{ n int }\n\nfunc (b *basicWriter) flush() {\n\tb.n = 0\n}\n\ntype flushWriter struct {\n\tbasicWriter\n}\n\nfunc (f *flushWriter) Flush() {\n\tf.basicWriter.flush()\n}\n\nfunc (f *flushWriter) Raw() any {\n\treturn &f.basicWriter\n}\n"),
    ]);
    has(&got, &[(".Flush()", "calls", ".flush()")]);
    // (a bare read of the embedded field is no reference to the struct)
    assert!(
        !got.contains(&(".Raw()".into(), "references".into(), "basicWriter".into())),
        "{got:#?}"
    );
}

#[test]
fn go_a_named_result_type_and_a_function_typed_field() {
    let got = edges("go-named-result", &[
        ("go.mod", "module example.com/app\n\ngo 1.21\n"),
        ("a.go", "package app\n\ntype Middlewares []func(int) int\n\nfunc (ms Middlewares) Handler(h int) int {\n\treturn h\n}\n\nfunc Chain(ms ...func(int) int) Middlewares {\n\treturn Middlewares(ms)\n}\n\nfunc Use(h int) int {\n\treturn Chain().Handler(h)\n}\n"),
        ("b.go", "package app\n\ntype Command struct {\n\tRunE func(cmd *Command, args []string) error\n\tHook func() *Result\n}\n\ntype Result struct{ ok bool }\n"),
    ]);
    has(&got, &[("Use()", "calls", ".Handler()"), ("Command", "references", "Result")]);
}

#[test]
fn kotlin_and_csharp_an_extension_s_result_in_a_chain() {
    let got = edges("kt-ext-chain", &[(
        "src/app/A.kt",
        "package app\n\nclass Processed<A, V>(val name: String)\n\ntypealias RawArgument = Processed<String, String>\n\nclass Command\n\nfun Command.argument(name: String = \"\"): RawArgument = Processed(name)\n\nfun <A : Any, V> Processed<A, V>.optional(): Processed<A?, V> = Processed(name)\n\nclass Tool {\n    fun build(c: Command) {\n        c.argument().optional()\n    }\n}\n",
    )]);
    has(&got, &[(".build()", "calls", "optional()"), (".build()", "calls", "argument()")]);
    let got = edges("cs-ext-chain", &[(
        "A.cs",
        "namespace App\n{\n    public class Request { }\n\n    public class Command { }\n\n    public static class Ext\n    {\n        public static Request Build(this Command c) => new Request();\n\n        public static Request Signed(this Request r) => r;\n    }\n\n    public class Tool\n    {\n        public Request Run(Command c) => c.Build().Signed();\n    }\n}\n",
    )]);
    has(&got, &[(".Run()", "calls", ".Signed()"), (".Run()", "calls", ".Build()")]);
}

#[test]
fn go_locals_typed_by_their_expression_and_statement_scopes() {
    let head = "package app\n\ntype Repo struct{}\n\nfunc (r *Repo) Find() int { return 1 }\n\ntype Other struct{}\n\nfunc (o *Other) Find() int { return 2 }\n\n";
    let body = "func Assert(x interface{}) int {\n\tr, ok := x.(*Repo)\n\t_ = ok\n\treturn r.Find()\n}\n\nfunc Map(m map[string]*Repo) int {\n\tr, ok := m[\"a\"]\n\t_ = ok\n\treturn r.Find()\n}\n\nfunc New() int {\n\tr := new(Repo)\n\treturn r.Find()\n}\n\nfunc Addr(xs []Repo) int {\n\tp := &xs[0]\n\treturn p.Find()\n}\n\nfunc Lit() int {\n\treturn (&Repo{}).Find()\n}\n\nfunc Recv(ch chan *Repo) int {\n\tr := <-ch\n\treturn r.Find()\n}\n";
    let src = format!("{head}{body}");
    let got = edges(
        "go-local-exprs",
        &[("go.mod", "module example.com/app\n\ngo 1.22\n"), ("a.go", &src)],
    );
    for f in ["Assert()", "Map()", "New()", "Addr()", "Lit()", "Recv()"] {
        assert!(
            got.iter().any(|(s, r, t)| s == f && r == "calls" && t == ".Find()"),
            "{f} calls a Find: {got:#?}"
        );
    }
    // (which Find: the ids say)
    let dir = project(
        "go-local-exprs-ids",
        &[("go.mod", "module example.com/app\n\ngo 1.22\n"), ("a.go", &src)],
    );
    let (g, _) = build_graph(&BuildOptions::new(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let calls: BTreeSet<(String, String)> = g["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["relation"] == "calls")
        .map(|e| {
            (e["source"].as_str().unwrap().to_string(), e["target"].as_str().unwrap().to_string())
        })
        .collect();
    for f in ["assert", "map", "new", "addr", "lit", "recv"] {
        assert!(calls.contains(&(format!("a_{f}"), "a_repo_find".into())), "{f}: {calls:?}");
        assert!(!calls.contains(&(format!("a_{f}"), "a_other_find".into())), "{f}: {calls:?}");
    }
    // an `if`'s init declares for the `if` only; a conversion references its type
    let got = edges("go-stmt-scope", &[
        ("go.mod", "module example.com/app\n\ngo 1.22\n"),
        ("a.go", "package app\n\nfunc helper() int { return 1 }\n\ntype T struct{}\n\nfunc (*T) Close() int { return 0 }\n\nfunc mk() *T { return &T{} }\n\nfunc Run() int {\n\tif helper := mk(); helper != nil {\n\t\thelper.Close()\n\t}\n\treturn helper()\n}\n\ntype Celsius float64\n\nfunc (c Celsius) String() string { return \"c\" }\n\nfunc Show(x float64) string {\n\treturn Celsius(x).String()\n}\n"),
    ]);
    has(
        &got,
        &[
            ("Run()", "calls", ".Close()"),
            ("Run()", "calls", "helper()"),
            ("Show()", "references", "Celsius"),
            ("Show()", "calls", ".String()"),
        ],
    );
    assert!(!got.contains(&("Show()".into(), "calls".into(), "Celsius".into())), "{got:#?}");
}

#[test]
fn go_aliases_defined_types_type_switches_and_ranges() {
    let m = ("go.mod", "module example.com/app\n\ngo 1.22\n");
    let head = "package app\n\ntype Repo struct{ n int }\n\nfunc (r *Repo) Find() int { return r.n }\n\ntype Other struct{}\n\nfunc (o *Other) Find() int { return 2 }\n\n";
    let body = "type Alias = Repo\n\nfunc (a *Alias) Bump() int { return 1 }\n\ntype Copy Repo\n\nfunc Aliased(a *Alias) int {\n\treturn a.Find()\n}\n\nfunc Bumped(r *Repo) int {\n\treturn r.Bump()\n}\n\nfunc Field(c Copy) int {\n\treturn c.n\n}\n\nfunc Switch(x interface{}) int {\n\tswitch v := x.(type) {\n\tcase *Repo:\n\t\treturn v.Find()\n\t}\n\treturn 0\n}\n\nfunc Range(ch chan *Repo, m map[*Repo]int) int {\n\tfor r := range ch {\n\t\treturn r.Find()\n\t}\n\tfor k := range m {\n\t\treturn k.Find()\n\t}\n\treturn 0\n}\n\nfunc Select(ch chan *Repo) int {\n\tselect {\n\tcase r := <-ch:\n\t\treturn r.Find()\n\t}\n}\n\nfunc Slices(xs []*Repo, more ...*Repo) int {\n\ts := make([]*Repo, 0)\n\ts = append(s, more...)\n\treturn xs[1:][0].Find() + more[0].Find() + s[0].Find()\n}\n";
    let src = format!("{head}{body}");
    let dir = project("go-alias-switch", &[m, ("a.go", &src)]);
    let (g, _) = build_graph(&BuildOptions::new(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let links: BTreeSet<(String, String, String)> = g["links"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["source"].as_str().unwrap().to_string(),
                e["relation"].as_str().unwrap().to_string(),
                e["target"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    for (s, r, t) in [
        ("a_aliased", "calls", "a_repo_find"),
        ("a_bumped", "calls", "a_bump"),
        ("a_field", "reads", "a_repo_n"),
        ("a_switch", "calls", "a_repo_find"),
        ("a_range", "calls", "a_repo_find"),
        ("a_select", "calls", "a_repo_find"),
        ("a_slices", "calls", "a_repo_find"),
    ] {
        assert!(links.contains(&(s.into(), r.into(), t.into())), "{s} {r} {t}: {links:#?}");
    }
    for s in ["a_aliased", "a_switch", "a_range", "a_select", "a_slices"] {
        assert!(
            !links.contains(&(s.into(), "calls".into(), "a_other_find".into())),
            "{s}: {links:#?}"
        );
    }
}

#[test]
fn go_instantiations_constants_and_function_fields() {
    let src = "package app\n\ntype Color int\n\nfunc (c Color) Name() string { return \"c\" }\n\nconst (\n\tRed Color = iota\n\tGreen\n)\n\nconst Default = Red\n\nfunc Map[T any](x T) T { return x }\n\ntype Stack[T any] struct{ xs []T }\n\nfunc NewStack[T any]() *Stack[T] { return &Stack[T]{} }\n\nfunc (s *Stack[T]) Push(x T) {}\n\ntype Server struct {\n\trun func() int\n}\n\nfunc run() int { return 1 }\n\nfunc (s *Server) Start() int {\n\treturn s.run()\n}\n\nfunc Use() string {\n\tMap[int](1)\n\tNewStack[int]().Push(1)\n\treturn Green.Name() + Default.Name()\n}\n";
    let got = edges("go-inst", &[("go.mod", "module example.com/app\n\ngo 1.22\n"), ("a.go", src)]);
    has(
        &got,
        &[
            ("Use()", "calls", "Map()"),
            ("Use()", "calls", "NewStack()"),
            ("Use()", "calls", ".Push()"),
            ("Use()", "calls", ".Name()"),
            (".Start()", "reads", "run"),
        ],
    );
    assert!(!got.contains(&(".Start()".into(), "calls".into(), "run()".into())), "{got:#?}");
}

#[test]
fn go_package_values_ranges_assigned_and_literal_keys() {
    let got = edges("go-values", &[
        ("go.mod", "module example.com/app\n\ngo 1.22\n"),
        ("store/s.go", "package store\n\ntype Repo struct{}\n\nfunc (r *Repo) Find() int { return 1 }\n\nvar Default = &Repo{}\n"),
        ("a.go", "package app\n\nimport \"example.com/app/store\"\n\nconst Size = 4\n\nconst Key = 1\n\nvar current *store.Repo\n\nfunc Run(repos []*store.Repo) int {\n\tfor _, current = range repos {\n\t}\n\treturn store.Default.Find()\n}\n\nfunc Make() [Size]int {\n\tvar b [Size]int\n\treturn b\n}\n\nfunc Table() map[int]string {\n\treturn map[int]string{Key: \"k\"}\n}\n"),
    ]);
    has(
        &got,
        &[
            ("Run()", "writes", "current"),
            ("Run()", "calls", ".Find()"),
            ("Make()", "reads", "Size"),
            ("Table()", "reads", "Key"),
        ],
    );
}

#[test]
fn go_receiver_type_parameters_and_generic_bounds() {
    let got = edges("go-recv-tp", &[
        ("go.mod", "module example.com/app\n\ngo 1.22\n"),
        ("a.go", "package app\n\ntype Runner interface{ Run() int }\n\ntype Config struct{}\n\ntype Box[T Runner] struct{ v T }\n\nfunc (b Box[U]) Go(u U) int {\n\treturn u.Run()\n}\n\nfunc (b Box[Config]) Get() Config {\n\treturn b.v\n}\n\ntype Getter[V any] interface {\n\tGet() V\n}\n\nfunc Use[G Getter[Config]](g G) {\n\tg.Get()\n}\n\ntype Other struct{}\n\nfunc (Other) Run() int { return 2 }\n\nfunc (Other) Get() int { return 0 }\n"),
    ]);
    has(&got, &[(".Go()", "calls", ".Run()"), ("Use()", "calls", ".Get()")]);
    assert!(!got.contains(&(".Get()".into(), "references".into(), "Config".into())), "{got:#?}");
}

#[test]
fn csharp_attributes_operators_and_block_scopes() {
    let got = edges("cs-attr-op", &[(
        "A.cs",
        "namespace App\n{\n    public class CacheAttribute : System.Attribute { }\n    public class Cache { }\n    public struct V\n    {\n        public static V operator +(V a, V b) { return a; }\n        public static V operator -(V a) { return a; }\n        public static bool operator true(V a) { return true; }\n        public static bool operator false(V a) { return false; }\n    }\n    public class A { public int Run() { return 1; } }\n    public class B { public int Run() { return 2; } }\n    public class C\n    {\n        private B y = new B();\n\n        [Cache]\n        public V Add(V a, V b)\n        {\n            a += b;\n            var c = a + b;\n            return -a;\n        }\n\n        public int M()\n        {\n            {\n                A y = new A();\n                y.Run();\n            }\n            return y.Run();\n        }\n    }\n}\n",
    )]);
    has(
        &got,
        &[
            (".Add()", "references", "CacheAttribute"),
            (".Add()", "calls", ".operator+()"),
            (".Add()", "calls", ".operator-()"),
        ],
    );
    assert!(!got.contains(&(".Add()".into(), "references".into(), "Cache".into())), "{got:#?}");
    let spans = graphlore_engine::file_spans(
        b"namespace App { public struct V { public static bool operator true(V a) => true; public static V operator checked +(V a, V b) => a; } }\n",
        "A.cs",
    );
    let names: Vec<&str> = spans.iter().map(|s| s.3.as_str()).collect();
    assert!(
        names.contains(&"App.V.operator true") && names.contains(&"App.V.operator checked +"),
        "{names:?}"
    );
}

#[test]
fn csharp_attribute_arguments_targets_constructors_and_generic_arity() {
    let got = edges("cs-attributes", &[
        ("Marks.cs", "namespace Marks { public class StampAttribute : System.Attribute { } }\n"),
        (
            "A.cs",
            "using Marks;\n[assembly: Stamp]\nnamespace App\n{\n    public class BaseAttr : System.Attribute { public string Topic { get; set; } }\n    public class HelpAttribute : BaseAttr\n    {\n        public string Level;\n        public HelpAttribute(string s) { }\n    }\n    public class MarkAttribute { }\n    public class MarkAttribute<T> { }\n    public class Item { }\n    [Help(Topic = \"t\", Level = \"l\")]\n    public class Holder\n    {\n        [return: Mark]\n        public int M([Mark] int x) { return x; }\n        [field: Mark]\n        public int P { get; set; }\n    }\n    [Mark<Item>] public class Target { }\n}\n",
        ),
    ]);
    has(
        &got,
        &[
            ("A.cs", "references", "StampAttribute"),
            ("Holder", "references", "HelpAttribute"),
            ("Holder", "calls", ".HelpAttribute()"),
            ("Holder", "writes", "Topic"),
            ("Holder", "writes", "Level"),
            (".M()", "references", "MarkAttribute"),
            ("P", "references", "MarkAttribute"),
            ("Target", "references", "MarkAttribute"),
            ("Target", "references", "Item"),
        ],
    );
}

#[test]
fn csharp_global_and_alias_qualifiers() {
    let got = edges("cs-qualifiers", &[
        ("G.cs", "public class Repo { public int Find() { return 1; } }\n"),
        ("Lib.cs", "namespace App.Lib { public static class Util { public static void F() { } } }\n"),
        ("Other.cs", "namespace App.Other { public static class Util { public static void F() { } } }\n"),
        ("Item.cs", "namespace Lib { public class Item { public int Get() { return 1; } } }\n"),
        (
            "A.cs",
            "using S = Lib;\nnamespace App\n{\n    using L = App.Lib;\n    public class Repo { public int Find() { return 2; } }\n    public class S { }\n    public class U\n    {\n        public void Go(global::Repo r, S::Item i) { r.Find(); i.Get(); L::Util.F(); }\n    }\n}\n",
        ),
    ]);
    has(&got, &[(".Go()", "references", "Item"), (".Go()", "calls", ".F()")]);
    lacks(&got, &[(".Go()", "references", "S")]);
}

#[test]
fn csharp_inner_namespace_usings_come_before_outer_types() {
    let got = quals("cs-using-scopes", &[
        ("Lib.cs", "namespace Lib { public class Repo { public int Find() { return 1; } } }\n"),
        ("Other.cs", "namespace Other { public class Repo { public int Find() { return 2; } } }\n"),
        (
            "A.cs",
            "using R = Lib.Repo;\nnamespace Outer\n{\n    public class Repo { public int Find() { return 3; } }\n    namespace Inner\n    {\n        using Lib;\n        using R = Other.Repo;\n        public class C { public int M(Repo r, R other) { return r.Find() + other.Find(); } }\n    }\n}\nnamespace Elsewhere { public class D { public int M(R r) { return r.Find(); } } }\n",
        ),
        (
            "FileScoped.cs",
            "namespace App.Sub;\nusing Lib;\npublic class C { public int M(Repo r) { return r.Find(); } }\n",
        ),
        ("Outer.cs", "namespace App { public class Repo { public int Other() { return 4; } } }\n"),
    ]);
    has(
        &got,
        &[
            ("Outer.Inner.C.M", "calls", "Lib.Repo.Find"),
            ("Outer.Inner.C.M", "calls", "Other.Repo.Find"),
            ("Elsewhere.D.M", "calls", "Lib.Repo.Find"),
            ("C.M", "calls", "Lib.Repo.Find"),
        ],
    );
    lacks(
        &got,
        &[
            ("Outer.Inner.C.M", "calls", "Lib.Repo.Find.Find"),
            ("Elsewhere.D.M", "calls", "Other.Repo.Find"),
            ("C.M", "calls", "App.Repo.Other"),
        ],
    );
}

#[test]
fn csharp_using_static_imports_declared_members_and_extensions() {
    let got = quals("cs-using-static", &[
        (
            "Lib.cs",
            "namespace Lib { public class Base { public static int Twice(int n) { return n; } } public class Derived : Base { public static int Thrice(int n) { return n; } } public static class Ext { public static string Shout(this string s) { return s; } } }\n",
        ),
        (
            "Other.cs",
            "namespace Other { public static class Util { public static int Twice(int n) { return n; } } public static class Decoy { public static string Shout(this string s) { return s; } } }\n",
        ),
        (
            "A.cs",
            "using static Lib.Derived;\nusing static Other.Util;\nnamespace App { public class C { public int M() { return Twice(2) + Thrice(2); } } }\n",
        ),
    ]);
    has(
        &got,
        &[("App.C.M", "calls", "Other.Util.Twice"), ("App.C.M", "calls", "Lib.Derived.Thrice")],
    );
    lacks(&got, &[("App.C.M", "calls", "Lib.Base.Twice")]);
    let ext = quals("cs-using-static-extension", &[
        (
            "Lib/E.cs",
            "namespace Lib\n{\n    public static class Ext\n    {\n        public static string Shout(this string s) { return s; }\n    }\n}\n",
        ),
        (
            "Other/E.cs",
            "namespace Other\n{\n    public static class Ext2\n    {\n        public static string Shout(this string s) { return s + s; }\n    }\n}\n",
        ),
        (
            "App/A.cs",
            "using static Lib.Ext;\n\nnamespace App\n{\n    public class A\n    {\n        public string Run()\n        {\n            return \"b\".Shout();\n        }\n    }\n}\n",
        ),
    ]);
    has(&ext, &[("App.A.Run", "calls", "Lib.Ext.Shout")]);
    lacks(&ext, &[("App.A.Run", "calls", "Other.Ext2.Shout")]);
}

#[test]
fn csharp_generic_aliases_and_static_members_use_the_written_arity() {
    let got = quals("cs-constructed-arity", &[
        (
            "Lib.cs",
            "namespace Lib\n{\n    public class Box<T> { public T Get() { return default(T); } }\n    public class Other { public int Get() { return 1; } }\n}\n",
        ),
        (
            "A.cs",
            "using IntBox = Lib.Box<int>;\nnamespace App\n{\n    public class Box<T> { public static int Make() { return 1; } }\n    public class Box { public static int Make() { return 2; } }\n    public class C\n    {\n        public int Alias(IntBox b) { return b.Get(); }\n        public int Gen() { return Box<int>.Make(); }\n        public int Plain() { return Box.Make(); }\n    }\n}\n",
        ),
    ]);
    has(
        &got,
        &[
            ("App.C.Alias", "calls", "Lib.Box.Get"),
            ("App.C.Gen", "calls", "App.Box.Make"),
            ("App.C.Plain", "calls", "App.Box.Make"),
        ],
    );
    lacks(&got, &[("App.C.Alias", "calls", "Lib.Other.Get")]);
    let dir = project("cs-constructed-lines", &[(
        "A.cs",
        "namespace App\n{\n    public class Box<T>\n    {\n        public static int Make() { return 1; }\n    }\n    public class Box\n    {\n        public static int Make() { return 2; }\n    }\n    public class C\n    {\n        public int Gen() { return Box<int>.Make(); }\n        public int Plain() { return Box.Make(); }\n    }\n}\n",
    )]);
    let (g, _) = build_graph(&BuildOptions::new(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let calls: Vec<(&str, &str)> = g["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["relation"] == "calls")
        .map(|e| (e["source"].as_str().unwrap(), e["target"].as_str().unwrap()))
        .collect();
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert_ne!(calls[0].1, calls[1].1, "generic and plain Make must differ: {calls:?}");
}

#[test]
fn csharp_inaccessible_members_do_not_hide_accessible_ones() {
    let got = quals("cs-private-lookup", &[(
        "A.cs",
        "namespace App\n{\n    public class Outer\n    {\n        private static int Helper() { return 1; }\n        public int Own() { return Helper(); }\n        public class Base { private static int Helper(string s) { return 2; } }\n        public class Derived : Base { public int M() { return Helper(); } }\n    }\n    public class Base2 { public static int F(int x) { return 1; } }\n    public class Derived2 : Base2\n    {\n        private new static int F(string s) { return 2; }\n        public int Own() { return F(\"x\"); }\n    }\n    public class MoreDerived2 : Derived2 { public static int G() { return F(1); } }\n    public class Item { public int Run() { return 1; } }\n    public class Base3 { private class Item { } }\n    public class Derived3 : Base3 { public int M(Item i) { return i.Run(); } }\n    public class Base4 { public void Put(int x) { } }\n    public class Box : Base4\n    {\n        private void Put(int x) { }\n        public void Own() { Put(1); }\n    }\n    public class User { public void Run(Box b) { b.Put(1); } }\n    public interface IHolder<T> where T : class { }\n    public class Inner { }\n    public class HolderBase { public struct Inner { } }\n    public class HolderDerived : HolderBase, IHolder<Inner> { }\n}\n",
    )]);
    has(
        &got,
        &[
            ("App.Outer.Own", "calls", "App.Outer.Helper"),
            ("App.Outer.Derived.M", "calls", "App.Outer.Helper"),
            ("App.Derived2.Own", "calls", "App.Derived2.F"),
            ("App.MoreDerived2.G", "calls", "App.Base2.F"),
            ("App.Derived3.M", "references", "App.Item"),
            ("App.Derived3.M", "calls", "App.Item.Run"),
            ("App.Box.Own", "calls", "App.Box.Put"),
            ("App.User.Run", "calls", "App.Base4.Put"),
            ("App.HolderDerived", "references", "App.Inner"),
        ],
    );
    lacks(
        &got,
        &[
            ("App.Outer.Derived.M", "calls", "App.Outer.Base.Helper"),
            ("App.MoreDerived2.G", "calls", "App.Derived2.F"),
            ("App.Derived3.M", "references", "App.Base3.Item"),
            ("App.User.Run", "calls", "App.Box.Put"),
            ("App.HolderDerived", "references", "App.HolderBase.Inner"),
        ],
    );
}

#[test]
fn csharp_patterns_bind_members_and_scoped_variables() {
    let got = quals("cs-pattern-bindings", &[(
        "A.cs",
        "namespace App\n{\n    public class Address { public string City; }\n    public class Person { public string Name; public int Age; public Address Home; }\n    public class Other { public int Area() { return 0; } public int Name() { return 0; } public int Log() { return 2; } public int Code; }\n    public class Circle { public int R; public int Area() { return R; } }\n    public class Square { public int Area() { return 2; } }\n    public class AppError : System.Exception { public int Code; public int Log() { return 1; } }\n    public class B { }\n    public class Pt { public int X; }\n    public static class Limits { public const int Max = 10; }\n    public class Checker\n    {\n        public string Name;\n        public const int B = 1;\n        public const int Zero = 0;\n        public Other c = new Other();\n        public Other e = new Other();\n        public bool Property(Person p) { return p is { Name: \"x\" }; }\n        public bool Typed(object o) { return o is Person { Age: > 3 }; }\n        public bool Extended(Person p) { return p is { Home.City: \"Oslo\" }; }\n        public int SwitchProperty(Pt p) { return p switch { { X: 0 } => 1, _ => 2 }; }\n        public bool Constant(int x) { return x is B; }\n        public int Case(int x) { switch (x) { case Limits.Max: return 1; case Zero: return 2; default: return 3; } }\n        public int Var(Circle c) { if (c is var d) { return d.Area(); } return 0; }\n        public int Sections(object o) { switch (o) { case Circle c when c.R > 0: return c.Area(); case int n: return c.Name(); default: return 0; } }\n        public int Arm(object o) => o switch { Circle c => c.Area(), _ => c.Name() };\n        public int Catch() { try { return 0; } catch (AppError e) when (e.Code > 0) { return e.Log(); } }\n        public int After() { return e.Log(); }\n    }\n}\n",
    )]);
    has(
        &got,
        &[
            ("App.Checker.Property", "reads", "App.Person.Name"),
            ("App.Checker.Typed", "reads", "App.Person.Age"),
            ("App.Checker.Extended", "reads", "App.Person.Home"),
            ("App.Checker.Extended", "reads", "App.Address.City"),
            ("App.Checker.SwitchProperty", "reads", "App.Pt.X"),
            ("App.Checker.Constant", "references", "App.B"),
            ("App.Checker.Case", "reads", "App.Limits.Max"),
            ("App.Checker.Case", "reads", "App.Checker.Zero"),
            ("App.Checker.Var", "calls", "App.Circle.Area"),
            ("App.Checker.Sections", "reads", "App.Circle.R"),
            ("App.Checker.Sections", "calls", "App.Circle.Area"),
            ("App.Checker.Sections", "calls", "App.Other.Name"),
            ("App.Checker.Arm", "calls", "App.Circle.Area"),
            ("App.Checker.Arm", "calls", "App.Other.Name"),
            ("App.Checker.Catch", "reads", "App.AppError.Code"),
            ("App.Checker.Catch", "calls", "App.AppError.Log"),
            ("App.Checker.After", "calls", "App.Other.Log"),
        ],
    );
    lacks(
        &got,
        &[
            ("App.Checker.Property", "reads", "App.Checker.Name"),
            ("App.Checker.Constant", "reads", "App.Checker.B"),
            ("App.Checker.Var", "calls", "App.Square.Area"),
            ("App.Checker.Sections", "calls", "App.Other.Area"),
            ("App.Checker.Arm", "calls", "App.Other.Area"),
            ("App.Checker.Catch", "calls", "App.Other.Log"),
            ("App.Checker.Catch", "reads", "App.Other.Code"),
            ("App.Checker.After", "calls", "App.AppError.Log"),
        ],
    );
}

#[test]
fn csharp_object_initializers_write_the_created_type_s_members() {
    let got = edges("cs-init", &[(
        "A.cs",
        "namespace App\n{\n    public class Inner { public int Size; }\n    public class C { public int X; public int N { get; set; } public Inner Inner = new Inner(); }\n    public class D\n    {\n        public int X;\n        public C F() { return new C { X = 1, N = 2, Inner = { Size = 3 } }; }\n    }\n}\n",
    )]);
    has(&got, &[(".F()", "writes", "X"), (".F()", "writes", "N"), (".F()", "writes", "Size")]);
    // (the class's own X is not what the initializer writes)
    let dir = project("cs-init-ids", &[(
        "A.cs",
        "namespace App\n{\n    public class C { public int X; }\n    public class D\n    {\n        public int X;\n        public C F() { return new C { X = 1 }; }\n    }\n}\n",
    )]);
    let (g, _) = build_graph(&BuildOptions::new(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let writes: Vec<String> = g["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["relation"] == "writes")
        .map(|e| e["target"].as_str().unwrap().to_string())
        .collect();
    assert!(
        writes.iter().any(|t| t.ends_with("_c_x")) && !writes.iter().any(|t| t.ends_with("_d_x")),
        "{writes:?}"
    );
}

#[test]
fn csharp_a_static_member_s_type_is_used_too() {
    let got = edges("cs-static-head", &[(
        "A.cs",
        "namespace App\n{\n    public static class Ensure { public static string NotNull(string s) { return s; } }\n    public class Maybe<T> { }\n    public static class Maybe { public static int Just(int x) { return x; } }\n    public class C\n    {\n        public string Name;\n        public string M(string s) { Maybe.Just(1); return Ensure.NotNull(s) + Name.Length; }\n    }\n}\n",
    )]);
    has(
        &got,
        &[
            (".M()", "calls", ".NotNull()"),
            (".M()", "references", "Ensure"),
            (".M()", "references", "Maybe"),
        ],
    );
}

// C# element access is a use of the indexer of the receiver's type, picked by
// its arguments: read, written, through `base`, after `?`, in an object
// initializer; and what follows it is a member of the indexer's type
#[test]
fn csharp_element_access_uses_the_indexer() {
    let got = edges("cs-indexers", &[(
        "A.cs",
        "namespace App\n{\n    public class Item { public int Weight() { return 1; } }\n    public class Decoy { public int Weight() { return 2; } }\n    public class Shelf\n    {\n        public Item this[int i] { get { return null; } set { } }\n        public Decoy this[string k] { get { return null; } }\n    }\n    public class Bag { public virtual int this[string k] { get { return 0; } set { } } }\n    public class Sub : Bag { public override int this[string k] { get { return base[k]; } } }\n    public class C\n    {\n        public int Read(Shelf s) { return s?[0].Weight() ?? 0; }\n        public void Write(Shelf s) { s[1] = null; }\n        public Bag Make() { return new Bag { [\"x\"] = 1 }; }\n    }\n}\n",
    )]);
    has(
        &got,
        &[
            (".Read()", "reads", ".this[]()"),
            (".Read()", "calls", ".Weight()"),
            (".Write()", "writes", ".this[]()"),
            (".Make()", "references", ".this[]()"),
            (".this[]()", "reads", ".this[]()"),
        ],
    );
    lacks(&got, &[(".Write()", "reads", ".this[]()")]);
}

// C# patterns the language calls by name: `foreach` calls `GetEnumerator` and
// its variable is the enumerator's `Current`; a deconstruction calls the
// `Deconstruct` of as many out parameters (an extension when the type's own
// does not take them) and its names have their types; `await` calls
// `GetAwaiter` and gives its `GetResult`; a collection initializer calls
// `Add`; `with` writes the copy's members
#[test]
fn csharp_patterns_called_by_name() {
    let dir = project("cs-patterns", &[(
        "A.cs",
        "using System;\nusing System.Runtime.CompilerServices;\nnamespace App\n{\n    public class Item { public int A() { return 1; } }\n    public class Decoy { public int A() { return 2; } }\n    public class Cursor { public Item Current { get { return null; } } public bool MoveNext() { return false; } }\n    public class Bag { public Cursor GetEnumerator() { return null; } public void Add(int n) { } }\n    public class Pair { public void Deconstruct(out Item a, out Decoy b) { a = null; b = null; } }\n    public static class Ext { public static void Deconstruct(this Pair p, out int a, out int b, out int c) { a = 0; b = 0; c = 0; } }\n    public class Waiter : INotifyCompletion { public bool IsCompleted => true; public Item GetResult() { return null; } public void OnCompleted(Action a) { } }\n    public class Job { public Waiter GetAwaiter() { return null; } }\n    public record Person { public int Age { get; init; } }\n    public class C\n    {\n        public int Loop(Bag b) { int n = 0; foreach (var x in b) { n += x.A(); } return n; }\n        public int Split(Pair p) { var (a, b) = p; return a.A(); }\n        public int Three(Pair p) { var (a, b, c) = p; return a; }\n        public async System.Threading.Tasks.Task<int> Wait(Job j) { var r = await j; return r.A(); }\n        public Bag Fill() { return new Bag { 1, 2 }; }\n        public Person Older(Person p) { return p with { Age = 3 }; }\n    }\n}\n",
    )]);
    let (g, _) = build_graph(&BuildOptions::new(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let qual = |id: &str| {
        g["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["id"] == id)
            .and_then(|n| n["qualname"].as_str())
            .unwrap_or_default()
            .to_string()
    };
    let got: BTreeSet<(String, String, String)> = g["links"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                qual(e["source"].as_str().unwrap()),
                e["relation"].as_str().unwrap().to_string(),
                qual(e["target"].as_str().unwrap()),
            )
        })
        .collect();
    has(
        &got,
        &[
            ("App.C.Loop", "calls", "App.Bag.GetEnumerator"),
            ("App.C.Split", "calls", "App.Pair.Deconstruct"),
            ("App.C.Three", "calls", "App.Ext.Deconstruct"),
            ("App.C.Wait", "calls", "App.Job.GetAwaiter"),
            ("App.C.Fill", "calls", "App.Bag.Add"),
            ("App.C.Older", "writes", "App.Person.Age"),
        ],
    );
    lacks(&got, &[("App.C.Three", "calls", "App.Pair.Deconstruct")]);
    for f in ["App.C.Loop", "App.C.Split", "App.C.Wait"] {
        has(&got, &[(f, "calls", "App.Item.A")]);
        lacks(&got, &[(f, "calls", "App.Decoy.A")]);
    }
}

// C#: a lambda's untyped parameter has the type of the delegate it is given
// as (a declared `Func<…>`, or the callee's delegate parameter), a lambda
// fits only a delegate of as many parameters, and `out var r` is a local of
// the out parameter's type
#[test]
fn csharp_lambda_parameters_and_out_variables() {
    let got = call_ids("cs-lambdas", &[(
        "A.cs",
        "using System;\nnamespace App\n{\n    public class Repo { public int Find() { return 1; } }\n    public class Other { public int Find() { return 2; } }\n    public class Runner\n    {\n        public int Apply(Func<int> f) { return 1; }\n        public int Apply(Func<Repo, int> f) { return 2; }\n        public bool TryGet(out Repo r) { r = null; return true; }\n    }\n    public class C\n    {\n        Other r;\n        public int Declared() { Func<Repo, int> f = x => x.Find(); return 0; }\n        public int Passed(Runner run) { return run.Apply(x => x.Find()); }\n        public int Out(Runner run) { run.TryGet(out var r); return r.Find(); }\n    }\n}\n",
    )]);
    for f in [".Declared()", ".Passed()", ".Out()"] {
        assert!(got.contains(&(f.to_string(), "a_repo_find".to_string())), "{f}: {got:?}");
        assert!(!got.contains(&(f.to_string(), "a_other_find".to_string())), "{f}: {got:?}");
    }
    assert!(got.contains(&(".Passed()".to_string(), "a_runner_apply_2".to_string())), "{got:?}");
    assert!(!got.contains(&(".Passed()".to_string(), "a_runner_apply".to_string())), "{got:?}");
}

// C# user-defined operators: either operand's type, the overload the operand
// types pick, the checked operator in a `checked` context, `a && b` as
// `operator false` and `operator &`, a condition as `operator true`, and a
// cast or a declaration as a conversion operator
#[test]
fn csharp_operators_by_operands_context_and_conversion() {
    let got = call_ids("cs-operators", &[(
        "A.cs",
        "namespace App\n{\n    public struct Money\n    {\n        public static Money operator +(Money a, Money b) { return a; }\n        public static Money operator +(Money a, int b) { return a; }\n        public static Money operator +(int n, Money m) { return m; }\n        public static Money operator checked -(Money a, Money b) { return a; }\n        public static Money operator -(Money a, Money b) { return a; }\n        public static bool operator true(Money m) { return true; }\n        public static bool operator false(Money m) { return false; }\n        public static Money operator &(Money a, Money b) { return a; }\n        public static explicit operator Money(int n) { return new Money(); }\n        public static implicit operator int(Money m) { return 0; }\n    }\n    public class C\n    {\n        public Money Add(Money a, int n) { return a + n; }\n        public Money Left(Money m) { return 1 + m; }\n        public Money Strict(Money a, Money b) { return checked(a - b); }\n        public Money Both(Money a, Money b) { return a && b; }\n        public int Test(Money a) { if (a) { return 1; } return 0; }\n        public Money Cast(int n) { return (Money)n; }\n        public int Widen(Money m) { int x = m; return x; }\n    }\n}\n",
    )]);
    let want = [
        (".Add()", "a_money_operator_2"),
        (".Left()", "a_money_operator_3"),
        (".Strict()", "a_money_operator_checked"),
        (".Both()", "a_money_operator_false"),
        (".Both()", "a_money_operator_5"),
        (".Test()", "a_money_operator_true"),
        (".Cast()", "a_money_operator_money"),
        (".Widen()", "a_money_operator_int"),
    ];
    for (from, to) in want {
        assert!(got.contains(&(from.to_string(), to.to_string())), "{from} -> {to}: {got:?}");
    }
    for (from, to) in [(".Add()", "a_money_operator"), (".Strict()", "a_money_operator_4")] {
        assert!(!got.contains(&(from.to_string(), to.to_string())), "{from} -> {to}: {got:?}");
    }
}

// C# query expressions: a range variable ranges over its source's elements
// and hides a field of its name up to an `into`; `let` is its value, a second
// `from` the elements of what it names; each clause calls the source's query
// method, and a degenerate `select` none
#[test]
fn csharp_query_expressions() {
    let got = call_ids("cs-queries", &[(
        "A.cs",
        "using System;\nusing System.Collections.Generic;\nnamespace App\n{\n    public class Order { public int Total() { return 1; } }\n    public class Customer { public bool Active() { return true; } public Dept Dept() { return null; } public List<Order> Orders() { return null; } }\n    public class Dept { public string Title() { return \"\"; } }\n    public class Other { public bool Active() { return true; } public int Total() { return 2; } public string Title() { return \"\"; } }\n    public class Item { public bool Ok() { return true; } }\n    public class Source { public Source Where(Func<Item, bool> f) { return this; } public Source Select(Func<Item, int> f) { return this; } }\n    public class C\n    {\n        Other c;\n        public IEnumerable<string> Let(List<Customer> cs) { return from c in cs let d = c.Dept() where c.Active() select d.Title(); }\n        public IEnumerable<int> Many(List<Customer> cs) { return from c in cs from o in c.Orders() select o.Total(); }\n        public Source Pattern(Source s) { return from x in s where x.Ok() select x; }\n    }\n}\n",
    )]);
    for (from, to) in [
        (".Let()", "a_customer_active"),
        (".Let()", "a_dept_title"),
        (".Many()", "a_order_total"),
        (".Pattern()", "a_source_where"),
        (".Pattern()", "a_item_ok"),
    ] {
        assert!(got.contains(&(from.to_string(), to.to_string())), "{from} -> {to}: {got:?}");
    }
    for (from, to) in [
        (".Let()", "a_other_active"),
        (".Let()", "a_other_title"),
        (".Many()", "a_other_total"),
        (".Pattern()", "a_source_select"),
    ] {
        assert!(!got.contains(&(from.to_string(), to.to_string())), "{from} -> {to}: {got:?}");
    }
}

// Ruby: a bare name that is no local is a method call as a hash's value too;
// the key names nothing (faraday's `Response#to_hash`)
#[test]
fn ruby_a_bare_name_as_a_hash_value_is_a_call() {
    let got = call_ids("rb-hash-value", &[(
        "a.rb",
        "class Resp\n  def status\n    1\n  end\n\n  def body\n    2\n  end\n\n  def to_hash\n    { status: status, :body => body }\n  end\nend\n",
    )]);
    for to in ["a_resp_status", "a_resp_body"] {
        assert!(got.contains(&(".to_hash()".to_string(), to.to_string())), "{to}: {got:?}");
    }
}

// A literal of many elements reads in time linear in its size: each element
// asked its ancestors for a declared value, and the ancestor (the literal)
// answered by reading every child, so `golang.org/x/text`'s 400 KB tables
// took 200 s. The limit is far above the linear time (0.2 s in a release
// build) and far below the quadratic one.
#[test]
fn a_large_literal_reads_in_linear_time() {
    let body: Vec<String> = (0..20_000).map(|i| format!("0x{:02X}", i % 256)).collect();
    let src = format!("package p\n\nvar table = [...]byte{{\n{},\n}}\n", body.join(",\n"));
    let started = std::time::Instant::now();
    let facts = graphlore_engine::file_facts(src.as_bytes(), "p/table.go");
    assert!(facts.defs.iter().any(|d| d.name == "table"));
    assert!(started.elapsed().as_secs() < 20, "took {:?}", started.elapsed());
}

// Go: a local's value names what is in scope where the local is declared. A
// generated deepcopy function shadows `in` and `out` in every block (`in, out
// := &in.X, &out.X`): each is the receiver's field, and typing one took the
// whole chain of the blocks before it at every use (kubernetes'
// zz_generated.deepcopy.go: 8.6 s for 571 references).
#[test]
fn go_a_local_s_value_is_read_where_it_is_declared() {
    let src = "package app\n\ntype Inner struct{}\n\nfunc (i *Inner) Copy() {}\n\ntype Leaf struct{}\n\nfunc (l *Leaf) Copy() {}\n\ntype Outer struct {\n\tA *Leaf\n\tB *Inner\n}\n\nfunc (in *Outer) DeepCopyInto(out *Outer) {\n\tif in.A != nil {\n\t\tin, out := &in.A, &out.A\n\t\t(*in).Copy()\n\t\t_ = out\n\t}\n\tif in.B != nil {\n\t\tin, out := &in.B, &out.B\n\t\t(*in).Copy()\n\t\t_ = out\n\t}\n}\n";
    let got = call_ids(
        "go-shadowed-blocks",
        &[("go.mod", "module example.com/app\n\ngo 1.22\n"), ("app/a.go", src)],
    );
    for to in ["app_a_inner_copy", "app_a_leaf_copy"] {
        assert!(got.contains(&(".DeepCopyInto()".to_string(), to.to_string())), "{to}: {got:?}");
    }
}

#[test]
fn shadowed_block_locals_are_typed_in_linear_time() {
    let mut fields = String::new();
    let mut body = String::new();
    for i in 0..300 {
        fields.push_str(&format!("\tF{i} *Inner\n"));
        body.push_str(&format!(
            "\tif in.F{i} != nil {{\n\t\tin, out := &in.F{i}, &out.F{i}\n\t\t(*in).Copy()\n\t\t_ = out\n\t}}\n"
        ));
    }
    let src = format!(
        "package app\n\ntype Inner struct{{}}\n\nfunc (i *Inner) Copy() {{}}\n\ntype Outer struct {{\n{fields}}}\n\nfunc (in *Outer) DeepCopyInto(out *Outer) {{\n{body}}}\n"
    );
    let started = std::time::Instant::now();
    let got = call_ids(
        "go-shadowed-many",
        &[("go.mod", "module example.com/app\n\ngo 1.22\n"), ("app/a.go", &src)],
    );
    assert!(got.contains(&(".DeepCopyInto()".to_string(), "app_a_inner_copy".to_string())));
    assert!(started.elapsed().as_secs() < 20, "took {:?}", started.elapsed());
}

// Go scopes and identifiers (the spec's Declarations and scope, Uniqueness
// of identifiers): an unexported name of another package is another name; a
// parameter's scope is the body, a local's begins after its declaration (its
// own value is outside it); an `else if` init declares a new variable; a
// field of an anonymous struct type has the members its body declares.
#[test]
fn go_scopes_identifiers_and_anonymous_struct_fields() {
    let got = call_ids("go-scopes", &[
        ("go.mod", "module example.com/app\n\ngo 1.22\n"),
        (
            "util/u.go",
            "package util\n\ntype T struct{}\n\nfunc (T) run() int {\n\treturn 1\n}\n\nfunc (t T) Go() int {\n\treturn t.run()\n}\n",
        ),
        (
            "a.go",
            "package app\n\nimport \"example.com/app/util\"\n\ntype A struct{}\n\nfunc (A) run() int {\n\treturn 2\n}\n\ntype V struct {\n\tutil.T\n\tA\n}\n\nfunc Run(v V) int {\n\treturn v.run()\n}\n\ntype B struct{}\n\nfunc (B) Name() string { return \"b\" }\n\nfunc (A) Name() string { return \"a\" }\n\nfunc makeA() A { return A{} }\n\nfunc makeB() B { return B{} }\n\nfunc Pick(n int) string {\n\tif v := makeA(); n == 0 {\n\t\t_ = v\n\t} else if v := makeB(); n == 1 {\n\t\treturn v.Name()\n\t}\n\treturn \"\"\n}\n\nfunc step() {}\n\nfunc Walk() {\n\tstep := func() {\n\t\tstep()\n\t}\n\t_ = step\n}\n\ntype Pool struct{ n int }\n\nfunc (p *Pool) Close() int { return p.n }\n\ntype Config struct {\n\tDB struct {\n\t\tPool *Pool\n\t}\n}\n\nfunc Shut(c *Config) int {\n\treturn c.DB.Pool.Close()\n}\n",
        ),
    ]);
    let has = |from: &str, to: &str| got.contains(&(from.to_string(), to.to_string()));
    assert!(has("Run()", "a_a_run"), "{got:?}");
    assert!(!has("Run()", "util_u_t_run"), "{got:?}");
    assert!(has("Pick()", "a_b_name") && !has("Pick()", "a_a_name"), "{got:?}");
    assert!(has("Walk()", "a_step"), "{got:?}");
    assert!(has("Shut()", "a_pool_close"), "{got:?}");
}

// Go 1.18–1.23: conversions name their argument, a package function value is
// preferred to a method of its name, explicit type arguments type a result,
// core collections and iterator yields type their elements, and anonymous or
// defined struct types retain their fields and embedding.
#[test]
fn go_conversions_generics_iterators_and_anonymous_structs() {
    let src = "package app\n\ntype Item struct{}\n\nfunc (Item) Size() int { return 1 }\n\nfunc (Item) Set() {}\n\nfunc plain() {}\n\ntype HandlerFunc func()\n\nfunc (HandlerFunc) Serve() {}\n\nfunc Convert() {\n\tHandlerFunc(plain).Serve()\n}\n\nvar Hook = func() {}\n\ntype Worker struct{}\n\nfunc (Worker) Hook() {}\n\nfunc CallHook() {\n\tHook()\n}\n\nfunc Zero[T any]() *T { return new(T) }\n\nfunc Explicit() {\n\tZero[Item]().Size()\n}\n\ntype Repo struct{}\n\nfunc (*Repo) Run() {}\n\nfunc Core[S ~[]*Repo](s S) {\n\ts[0].Run()\n}\n\ntype Setter interface {\n\t*Item\n\tSet()\n}\n\nfunc Pointer[T Setter](v Item) {\n\tT(&v).Set()\n}\n\ntype Tools struct{}\n\nfunc (Tools) All(yield func(*Repo) bool) {}\n\nfunc RangeMethod(t Tools) {\n\tfor r := range t.All {\n\t\tr.Run()\n\t}\n}\n\nfunc All() func(func(Item) bool) { return nil }\n\nfunc RangeFunction() {\n\tfor it := range All() {\n\t\tit.Size()\n\t}\n}\n\ntype Base struct{}\n\nfunc (Base) Hello() {}\n\nfunc Local() {\n\tvar x struct {\n\t\tv *Item\n\t\tBase\n\t}\n\tx.v.Size()\n\tx.Hello()\n}\n\ntype Box[T any] struct{ v T }\n\ntype ItemBox Box[Item]\n\nfunc Defined(b ItemBox) {\n\tb.v.Size()\n}\n";
    let dir = project(
        "go-generics-iterators",
        &[("go.mod", "module example.com/app\n\ngo 1.23\n"), ("a.go", src)],
    );
    let (g, _) = build_graph(&BuildOptions::new(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let links: BTreeSet<(String, String, String)> = g["links"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["source"].as_str().unwrap().to_string(),
                e["relation"].as_str().unwrap().to_string(),
                e["target"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    for (s, r, t) in [
        ("a_convert", "references", "a_plain"),
        ("a_callhook", "reads", "a_hook"),
        ("a_explicit", "calls", "a_item_size"),
        ("a_core", "calls", "a_repo_run"),
        ("a_pointer", "calls", "a_setter_set"),
        ("a_rangemethod", "calls", "a_repo_run"),
        ("a_rangefunction", "calls", "a_item_size"),
        ("a_local", "calls", "a_item_size"),
        ("a_local", "calls", "a_base_hello"),
        ("a_defined", "calls", "a_item_size"),
    ] {
        assert!(links.contains(&(s.into(), r.into(), t.into())), "{s} {r} {t}: {links:#?}");
    }
    assert!(
        !links.contains(&("a_callhook".into(), "calls".into(), "a_worker_hook".into())),
        "{links:#?}"
    );
}

// Java overloads by the argument's type where the type is a library's
// (conformance's cases found by scip-java on gson): a class literal is a
// `Class`, more specific than `Type`; a string literal is no `Character`, a
// character literal is one; a cast, a primitive local and both branches of
// `?:` name their type; an object of a library's class is no instance of a
// class of the project.
#[test]
fn java_overloads_by_library_argument_types() {
    let got = call_ids("java-library-args", &[
        ("app/JsonReader.java", "package app;\n\npublic class JsonReader {\n}\n"),
        (
            "app/A.java",
            "package app;\n\nimport java.io.Reader;\nimport java.io.StringReader;\nimport java.lang.reflect.Type;\n\npublic class A {\n    <T> T from(String s, Class<T> c) { return null; }\n    <T> T from(String s, Type t) { return null; }\n    void add(Character c) {}\n    void add(String s) {}\n    void add(Boolean b) {}\n    void add(Number n) {}\n    static Object parse(Reader r) { return null; }\n    static Object parse(JsonReader r) { return null; }\n    void literal() { from(\"x\", A.class); }\n    void typed(Type t) { from(\"x\", t); }\n    void text() { add(\"x\"); }\n    void letter() { add('x'); }\n    void cast() { add((String) null); }\n    void flag() { boolean b = true; add(b); }\n    void count() { for (int i = 0; i < 3; i++) { add(i); } }\n    void cond(Object o) { add(o == null ? null : o.toString()); }\n    Object reader(String s) { return parse(new StringReader(s)); }\n}\n",
        ),
    ]);
    let only = |from: &str, to: &str| {
        let theirs: Vec<&String> = got
            .iter()
            .filter(|(s, t)| s == from && t.starts_with("app_a_a_"))
            .map(|(_, t)| t)
            .collect();
        assert_eq!(theirs, vec![&to.to_string()], "{from}: {got:?}");
    };
    only(".literal()", "app_a_a_from");
    only(".typed()", "app_a_a_from_2");
    only(".text()", "app_a_a_add_2");
    only(".letter()", "app_a_a_add");
    only(".cast()", "app_a_a_add_2");
    only(".flag()", "app_a_a_add_3");
    only(".count()", "app_a_a_add_4");
    only(".cond()", "app_a_a_add_2");
    only(".reader()", "app_a_a_parse");
}

// JS / TS: a module's declarations are its own (a non-exported `type Error`
// is no name of another file: `new Error()` there is the global one), and a
// method of an object literal is no binding of the module (`z.array(…)`
// through a namespace import is the module's function). Ruby: a constant
// nested in a module is no bare name outside it.
#[test]
fn module_scopes_of_ecma_and_ruby() {
    let ts = call_ids("ecma-module-scope", &[
        ("package.json", "{}\n"),
        ("src/is.ts", "export const is = (x: unknown) => x !== undefined;\n"),
        (
            "src/errors.ts",
            "import {is} from './is.js';\n\ntype Error = { code: string };\n\nexport const normalize = (e: unknown): Error => (is(e) ? e : e) as Error;\n",
        ),
        (
            "test/a.ts",
            "import {normalize} from '../src/errors.js';\n\nexport function run() {\n  normalize(1);\n  throw new Error('x');\n}\n",
        ),
        (
            "schemas.ts",
            "export interface ZodType {\n  array(): ZodType;\n}\n\nexport const proto = {\n  array(this: ZodType): ZodType {\n    return array(this);\n  },\n};\n\nexport function array(t: ZodType): ZodType {\n  return t;\n}\n",
        ),
        ("ext.ts", "export * from './schemas.js';\n"),
        (
            "use.ts",
            "import * as z from './ext.js';\n\nexport function use(t: z.ZodType) {\n  return z.array(t);\n}\n",
        ),
    ]);
    let has = |from: &str, to: &str| ts.contains(&(from.to_string(), to.to_string()));
    assert!(has("run()", "src_errors_normalize") && !has("run()", "src_errors_error"), "{ts:?}");
    assert!(has("use()", "schemas_array_2") && !has("use()", "schemas_array"), "{ts:?}");
    let rb = call_ids("ruby-nested-constant", &[
        (
            "lib/faraday.rb",
            "module Faraday\n  module Response\n    class Logger\n      def initialize(io)\n        @io = io\n      end\n    end\n  end\n  module Utils\n    module_function\n    def URI(url)\n      url\n    end\n  end\nend\n",
        ),
        (
            "spec/ip_spec.rb",
            "RSpec.describe 'ip' do\n  def ip_of(url)\n    URI(url).host\n  end\nend\n",
        ),
        (
            "spec/logger_spec.rb",
            "require 'logger'\n\nRSpec.describe Faraday::Response::Logger do\n  let(:logger) { Logger.new(1) }\nend\n",
        ),
    ]);
    assert!(!rb.iter().any(|(_, t)| t.starts_with("lib_faraday")), "{rb:?}");
}

// Rust: of the impls of one generic type for different type arguments, a
// call's turbofish names the one whose function it calls (ureq's
// `RequestBuilder::<WithBody>::new`).
#[test]
fn turbofish_picks_the_impl() {
    let calls = call_ids("rust-turbofish", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        (
            "src/lib.rs",
            "pub struct WithBody;\npub struct WithoutBody;\n\npub struct RequestBuilder<B> {\n    pub body: B,\n}\n\nimpl RequestBuilder<WithoutBody> {\n    pub fn new() -> Self {\n        RequestBuilder { body: WithoutBody }\n    }\n}\n\nimpl RequestBuilder<WithBody> {\n    pub fn new() -> Self {\n        RequestBuilder { body: WithBody }\n    }\n}\n\npub fn post() -> RequestBuilder<WithBody> {\n    RequestBuilder::<WithBody>::new()\n}\n\npub fn get() -> RequestBuilder<WithoutBody> {\n    RequestBuilder::<WithoutBody>::new()\n}\n",
        ),
    ]);
    let has = |from: &str, to: &str| calls.contains(&(from.to_string(), to.to_string()));
    assert!(has("post()", "src_lib_requestbuilder_new_2"), "{calls:?}");
    assert!(has("get()", "src_lib_requestbuilder_new"), "{calls:?}");
    assert!(!has("post()", "src_lib_requestbuilder_new"), "{calls:?}");
}

// Rust: a method of an impl for the impl's own type parameter (ripgrep's
// `impl<'a, M: Matcher> Matcher for &'a M`) is never a library value's.
#[test]
fn blanket_impl_is_no_method_of_a_library_type() {
    let calls = call_ids("rust-blanket", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        (
            "src/lib.rs",
            "pub trait Finder {\n    fn find(&self, x: char) -> Option<usize>;\n}\n\nimpl<'a, M: Finder> Finder for &'a M {\n    fn find(&self, x: char) -> Option<usize> {\n        (*self).find(x)\n    }\n}\n\npub struct Text {\n    pub s: String,\n}\n\nimpl Text {\n    pub fn first_a(&self) -> Option<usize> {\n        self.s.find('a')\n    }\n}\n",
        ),
    ]);
    assert!(!calls.iter().any(|(from, _)| from == ".first_a()"), "{calls:?}");
}

// Rust patterns that take a value apart (the sweep's 'Patterns'): each name
// is the part it takes, of a parameter's written type, of a struct's field
// or of a tuple struct's numbered field (`_` keeps its place).
#[test]
fn rust_patterns_bind_the_parts_they_take() {
    let calls = call_ids("rust-patterns", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        (
            "src/lib.rs",
            "pub struct Repo;\nimpl Repo {\n    pub fn find(&self) -> i32 {\n        1\n    }\n}\n\npub struct Other;\nimpl Other {\n    pub fn find(&self) -> i32 {\n        2\n    }\n}\n\npub struct Pair(pub Other, pub Repo);\n\npub struct Cfg {\n    pub repo: Repo,\n    pub other: Other,\n}\n\npub fn param((_o, r): (Other, Repo)) -> i32 {\n    r.find()\n}\n\npub fn tuple_struct(p: Pair) -> i32 {\n    let Pair(_, r) = p;\n    r.find()\n}\n\npub fn fields(c: Cfg) -> i32 {\n    let Cfg { repo, .. } = c;\n    repo.find()\n}\n\npub fn slice(xs: &[Repo]) -> i32 {\n    match xs {\n        [first, ..] => first.find(),\n        [] => 0,\n    }\n}\n",
        ),
    ]);
    for f in ["param()", "tuple_struct()", "fields()", "slice()"] {
        assert!(calls.contains(&(f.to_string(), "src_lib_repo_find".to_string())), "{f} {calls:?}");
        assert!(
            !calls.contains(&(f.to_string(), "src_lib_other_find".to_string())),
            "{f} {calls:?}"
        );
    }
}

// Rust operators are calls of their traits' methods on the operand's type
// (the sweep's 'Operator expressions'); `*self` is the language's own.
#[test]
fn rust_operators_call_their_traits_methods() {
    let calls = call_ids("rust-operators", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        (
            "src/lib.rs",
            "use std::ops::{Add, Neg};\n\n#[derive(Clone, Copy, PartialEq)]\npub struct V(pub i32);\n\nimpl Add for V {\n    type Output = V;\n    fn add(self, o: V) -> V {\n        V(self.0 + o.0)\n    }\n}\n\nimpl Neg for V {\n    type Output = V;\n    fn neg(self) -> V {\n        V(-self.0)\n    }\n}\n\npub fn sum(a: V, b: V) -> V {\n    a + b\n}\n\npub fn flip(a: V) -> V {\n    -a\n}\n",
        ),
    ]);
    let has = |from: &str, to: &str| calls.contains(&(from.to_string(), to.to_string()));
    assert!(has("sum()", "src_lib_v_add") && has("flip()", "src_lib_v_neg"), "{calls:?}");
}

// Rust `type Cfg = Config;`: a value typed by the alias is a value of the
// type it names (ripgrep's `type Range = Match;`).
#[test]
fn rust_type_alias_is_its_type() {
    let calls = call_ids("rust-alias", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        (
            "src/lib.rs",
            "pub struct Config;\nimpl Config {\n    pub fn show(&self) -> i32 {\n        1\n    }\n}\n\npub struct Other;\nimpl Other {\n    pub fn show(&self) -> i32 {\n        0\n    }\n}\n\npub type Cfg = Config;\n\npub fn through_alias(c: Cfg) -> i32 {\n    c.show()\n}\n",
        ),
    ]);
    let has = |from: &str, to: &str| calls.contains(&(from.to_string(), to.to_string()));
    assert!(has("through_alias()", "src_lib_config_show"), "{calls:?}");
    assert!(!has("through_alias()", "src_lib_other_show"), "{calls:?}");
}

// Rust: `use Trait as _` imports the trait's methods but no name; a named
// trait import inside a block is in scope only there (the reference's use
// declarations and method lookup).
#[test]
fn rust_trait_import_scope_and_underscore() {
    let calls = call_ids("rust-trait-import-scope", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        (
            "src/lib.rs",
            "pub mod one {\n    pub trait Show { fn show(&self) -> i32; }\n    impl Show for i32 { fn show(&self) -> i32 { 1 } }\n}\npub mod two {\n    pub trait Other { fn show(&self) -> i32; }\n    impl Other for i32 { fn show(&self) -> i32 { 2 } }\n}\nuse one::Show as _;\n\npub fn run(x: i32) -> i32 { x.show() }\n\npub mod scoped {\n    pub trait Run { fn go(&self) -> i32; }\n    impl Run for crate::S { fn go(&self) -> i32 { 1 } }\n}\npub mod unscoped {\n    pub trait Walk { fn go(&self) -> i32; }\n    impl Walk for crate::S { fn go(&self) -> i32 { 2 } }\n}\npub struct S;\npub fn inside(s: &S) -> i32 {\n    use crate::scoped::Run;\n    s.go()\n}\npub fn outside(s: &S) -> i32 { s.go() }\n",
        ),
    ]);
    let has = |from: &str, to: &str| calls.contains(&(from.to_string(), to.to_string()));
    assert!(has("run()", "src_lib_show_show"), "{calls:?}");
    assert!(!has("run()", "src_lib_other_show"), "{calls:?}");
    assert!(has("inside()", "src_lib_run_go"), "{calls:?}");
    assert!(!has("inside()", "src_lib_walk_go"), "{calls:?}");
    assert!(!calls.iter().any(|(from, _)| from == "outside()"), "{calls:?}");

    let got = edges("rust-underscore-name", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        (
            "src/lib.rs",
            "pub mod traits { pub trait Show { fn show(&self); } }\nuse traits::Show as _;\npub struct Show;\n",
        ),
    ]);
    assert!(got.contains(&("lib.rs".into(), "imports_from".into(), "Show".into())), "{got:?}");
    assert!(!got.contains(&("lib.rs".into(), "imports".into(), "Show".into())), "{got:?}");
}

// Rust: a short default method of an imported blanket trait is a real method
// candidate; an unrelated blanket trait of the same method name is not.
#[test]
fn rust_blanket_trait_short_default_method() {
    let calls = call_ids("rust-blanket-default", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        (
            "src/lib.rs",
            "mod foo {\n    pub trait Zoo { fn zoo(&self) -> i32 { 1 } }\n    impl<T> Zoo for T {}\n}\nmod bar {\n    pub trait Other { fn zoo(&self) -> i32 { 2 } }\n    impl<T> Other for T {}\n}\nuse self::foo::Zoo as _;\npub struct Zoo;\npub fn run() -> i32 { let z = Zoo; z.zoo() }\n",
        ),
    ]);
    assert!(calls.contains(&("run()".into(), "src_lib_zoo_zoo".into())), "{calls:?}");
    assert!(!calls.contains(&("run()".into(), "src_lib_other_zoo".into())), "{calls:?}");
}

// Rust: a private inherent method is visible in its module and descendants,
// not to an outside caller; the latter may use an in-scope trait method.
#[test]
fn rust_private_inherent_method_visibility() {
    let calls = call_ids("rust-private-inherent", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        (
            "src/lib.rs",
            "pub mod m {\n    pub struct S;\n    impl S {\n        fn show(&self) -> i32 { 1 }\n        pub fn go(&self) -> i32 { self.show() }\n    }\n    pub trait Tr { fn show(&self) -> i32; }\n    impl Tr for S { fn show(&self) -> i32 { 2 } }\n}\nuse m::Tr;\npub fn run(s: &m::S) -> i32 { s.show() }\n",
        ),
    ]);
    let has = |from: &str, to: &str| calls.contains(&(from.to_string(), to.to_string()));
    assert!(has(".go()", "src_lib_s_show"), "{calls:?}");
    assert!(has("run()", "src_lib_s_show_2"), "{calls:?}");
    assert!(!has("run()", "src_lib_s_show"), "{calls:?}");
}

// Rust `<Type as Trait>::member` selects that trait's impl, never the
// inherent associated function or another trait's impl of the same name.
#[test]
fn rust_qualified_trait_path_selects_its_impl() {
    let calls = call_ids("rust-qualified-trait-path", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        (
            "src/lib.rs",
            "pub struct S;\nimpl S { pub fn f() -> i32 { 0 } }\npub trait T1 { fn f() -> i32; }\nimpl T1 for S { fn f() -> i32 { 1 } }\npub trait T2 { fn f() -> i32; }\nimpl T2 for S { fn f() -> i32 { 2 } }\npub fn run() -> i32 { <S as T1>::f() }\npub fn inherent() -> i32 { S::f() }\n\npub trait Pretty { fn print(&self) -> i32; }\npub trait Ugly { fn print(&self) -> i32; }\npub struct Bar;\nimpl Pretty for Bar { fn print(&self) -> i32 { 1 } }\nimpl Ugly for Bar { fn print(&self) -> i32 { 2 } }\npub fn print(b: &Bar) -> i32 { <Bar as Pretty>::print(b) }\n",
        ),
    ]);
    let has = |from: &str, to: &str| calls.contains(&(from.to_string(), to.to_string()));
    assert!(has("run()", "src_lib_s_f_2"), "{calls:?}");
    assert!(has("inherent()", "src_lib_s_f"), "{calls:?}");
    assert!(!has("run()", "src_lib_s_f") && !has("run()", "src_lib_s_f_3"), "{calls:?}");
    assert!(has("print()", "src_lib_bar_print"), "{calls:?}");
    assert!(!has("print()", "src_lib_bar_print_2"), "{calls:?}");
}

// Rust `<Foo as Maker>::Out` in a type position is the associated type that
// Foo's impl of Maker defines; its value has that type's methods.
#[test]
fn rust_qualified_associated_type_has_the_impls_type() {
    let calls = call_ids("rust-qualified-associated-type", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        (
            "src/lib.rs",
            "pub trait Maker { type Out; }\npub struct Foo;\npub struct Widget;\npub struct Gadget;\nimpl Widget { pub fn spin(&self) -> i32 { 1 } }\nimpl Gadget { pub fn spin(&self) -> i32 { 2 } }\nimpl Maker for Foo { type Out = Widget; }\npub fn run(w: <Foo as Maker>::Out) -> i32 { w.spin() }\n",
        ),
    ]);
    assert!(calls.contains(&("run()".into(), "src_lib_widget_spin".into())), "{calls:?}");
    assert!(!calls.contains(&("run()".into(), "src_lib_gadget_spin".into())), "{calls:?}");
}

// Rust method lookup walks a user-defined Deref chain only after the
// receiver's own members. Associated type aliases are owner-attached members.
#[test]
fn rust_deref_methods_keep_the_receivers_priority() {
    let calls = call_ids("rust-deref-methods", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        (
            "src/lib.rs",
            "use std::ops::Deref;\npub struct Inner;\nimpl Inner {\n    pub fn inner_only(&self) -> i32 { 1 }\n    pub fn both(&self) -> i32 { 2 }\n}\npub struct Outer(pub Inner);\nimpl Outer { pub fn both(&self) -> i32 { 3 } }\nimpl Deref for Outer {\n    type Target = Inner;\n    fn deref(&self) -> &Inner { &self.0 }\n}\npub fn through(o: &Outer) -> i32 { o.inner_only() }\npub fn own(o: &Outer) -> i32 { o.both() }\n",
        ),
    ]);
    let has = |from: &str, to: &str| calls.contains(&(from.to_string(), to.to_string()));
    assert!(has("through()", "src_lib_inner_inner_only"), "{calls:?}");
    assert!(has("own()", "src_lib_outer_both"), "{calls:?}");
    assert!(!has("own()", "src_lib_inner_both"), "{calls:?}");
}

// Rust field access follows repeated Deref targets, as method lookup does.
#[test]
fn rust_deref_chain_reaches_a_field() {
    let got = edges("rust-deref-field", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        (
            "src/lib.rs",
            "use std::ops::Deref;\npub struct Inner { pub x: i32 }\npub struct Middle(pub Inner);\nimpl Deref for Middle {\n    type Target = Inner;\n    fn deref(&self) -> &Inner { &self.0 }\n}\npub struct Outer(pub Middle);\nimpl Deref for Outer {\n    type Target = Middle;\n    fn deref(&self) -> &Middle { &self.0 }\n}\npub fn run(o: &Outer) -> i32 { o.x }\n",
        ),
    ]);
    assert!(got.contains(&("run()".into(), "reads".into(), "x".into())), "{got:?}");
}

// Rust associated types type values returned by an impl and produced by its
// Index implementation: Self::Item and Index::Output are concrete types.
#[test]
fn rust_impl_associated_types_type_results() {
    let calls = call_ids("rust-associated-results", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        (
            "src/lib.rs",
            "use std::ops::Index;\npub struct Repo;\nimpl Repo { pub fn find(&self) -> i32 { 1 } }\npub trait Source { type Item; fn item(&self) -> Self::Item; }\npub struct Db;\nimpl Source for Db {\n    type Item = Repo;\n    fn item(&self) -> Self::Item { Repo }\n}\npub fn from_item(d: &Db) -> i32 { d.item().find() }\n\npub struct Cell;\nimpl Cell { pub fn val(&self) -> i32 { 1 } }\npub struct Grid;\nimpl Index<usize> for Grid {\n    type Output = Cell;\n    fn index(&self, _i: usize) -> &Cell { &Cell }\n}\npub fn from_index(g: &Grid) -> i32 { g[0].val() }\n",
        ),
    ]);
    assert!(calls.contains(&("from_item()".into(), "src_lib_repo_find".into())), "{calls:?}");
    assert!(calls.contains(&("from_index()".into(), "src_lib_cell_val".into())), "{calls:?}");
}

// Rust where predicates bound generic types and associated projections too;
// in a trait default body, `where Self: Shape` supplies Shape's methods.
#[test]
fn rust_where_bounds_supply_the_receivers_methods() {
    let calls = call_ids("rust-where-bounds", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        (
            "src/lib.rs",
            "pub trait Show { fn show(&self) -> i32; }\npub struct Decoy;\nimpl Decoy { pub fn show(&self) -> i32 { 0 } }\npub struct Wrapper<T>(pub T);\npub fn concrete<T>(w: Wrapper<T>) -> i32 where Wrapper<T>: Show { w.show() }\npub trait Container { type Item; }\npub fn render<T>(x: T::Item) -> i32 where T: Container, T::Item: Show { x.show() }\npub trait Source { type Out; fn get(&self) -> Self::Out; }\npub fn projection<S: Source>(s: &S) -> i32 where S::Out: Show { s.get().show() }\npub trait Shape { fn area(&self) -> f64; }\npub trait Other { fn area(&self) -> f64; }\npub trait Circle where Self: Shape { fn radius(&self) -> f64 { self.area() / 3.0 } }\n",
        ),
    ]);
    let has = |from: &str, to: &str| calls.contains(&(from.to_string(), to.to_string()));
    assert!(has("concrete()", "src_lib_show_show"), "{calls:?}");
    assert!(has("render()", "src_lib_show_show"), "{calls:?}");
    assert!(has("projection()", "src_lib_show_show"), "{calls:?}");
    assert!(has("projection()", "src_lib_source_get"), "{calls:?}");
    assert!(has(".radius()", "src_lib_shape_area"), "{calls:?}");
    assert!(!has(".radius()", "src_lib_other_area"), "{calls:?}");
    assert!(
        !has("concrete()", "src_lib_decoy_show") && !has("render()", "src_lib_decoy_show"),
        "{calls:?}"
    );
}

// A blanket impl supplies its trait's method only where the receiver's type
// satisfies the impl parameter's bounds; an inherent method still wins.
#[test]
fn rust_blanket_impl_method_requires_its_bounds() {
    let calls = call_ids("rust-blanket-impl", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        (
            "src/lib.rs",
            "pub trait Show { fn show(&self) -> i32; }\npub trait Describe { fn describe(&self) -> i32; }\nimpl<T: Show> Describe for T {\n    fn describe(&self) -> i32 { self.show() }\n}\npub struct Foo;\nimpl Show for Foo { fn show(&self) -> i32 { 1 } }\npub struct Bar;\nimpl Bar { pub fn describe(&self) -> i32 { 2 } }\npub struct Baz;\npub fn run(f: &Foo) -> i32 { f.describe() }\npub fn inherent(b: &Bar) -> i32 { b.describe() }\npub fn rejected(z: &Baz) -> i32 { z.describe() }\n",
        ),
    ]);
    let has = |from: &str, to: &str| calls.contains(&(from.to_string(), to.to_string()));
    assert!(has("run()", "src_lib_describe_describe"), "{calls:?}");
    assert!(has("inherent()", "src_lib_bar_describe"), "{calls:?}");
    assert!(!has("run()", "src_lib_t_describe"), "{calls:?}");
    assert!(!calls.iter().any(|(from, _)| from == "rejected()"), "{calls:?}");
}

// The receiver's written type arguments select the matching inherent impl,
// whether the receiver is a typed local or a parameter.
#[test]
fn rust_inherent_impl_matches_the_receivers_type_arguments() {
    let calls = call_ids("rust-impl-instantiation", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        (
            "src/lib.rs",
            "pub struct W<T>(pub T);\nimpl W<i32> { pub fn show(&self) -> i32 { 1 } }\nimpl W<String> { pub fn show(&self) -> i32 { 2 } }\npub fn local() -> i32 {\n    let w: W<String> = W(String::new());\n    w.show()\n}\npub fn parameter(w: &W<i32>) -> i32 { w.show() }\n",
        ),
    ]);
    assert!(calls.contains(&("local()".into(), "src_lib_w_show_2".into())), "{calls:?}");
    assert!(calls.contains(&("parameter()".into(), "src_lib_w_show".into())), "{calls:?}");
    assert!(!calls.contains(&("local()".into(), "src_lib_w_show".into())), "{calls:?}");
    assert!(!calls.contains(&("parameter()".into(), "src_lib_w_show_2".into())), "{calls:?}");
}

// An array literal records its element type without becoming that element;
// method lookup then applies Rust's final array-to-slice unsize step.
#[test]
fn rust_array_receivers_find_the_matching_slice_impl() {
    let source = "pub struct Item;\npub trait Total { fn total(&self) -> i32; }\nimpl Total for [Item] { fn total(&self) -> i32 { 0 } }\nimpl Total for [i32] { fn total(&self) -> i32 { 0 } }\npub struct Other;\nimpl Total for [Other] { fn total(&self) -> i32 { 1 } }\npub fn items() -> i32 { let a = [Item, Item]; a.total() }\npub fn numbers() -> i32 { let a = [1, 2, 3]; a.total() }\n";
    let facts = graphlore_engine::file_facts(source.as_bytes(), "src/lib.rs");
    let arrays: Vec<_> = facts.locals.iter().filter(|l| l.name == "a").collect();
    assert_eq!(arrays.len(), 2, "{arrays:?}");
    assert_eq!(arrays[0].rare().elem, Some(vec!["Item".into()]));
    assert_eq!(arrays[1].rare().elem, Some(vec!["i32".into()]));
    assert!(arrays.iter().all(|l| l.path.is_empty()));
    let owners: Vec<_> =
        facts.defs.iter().filter(|d| d.name == "total").map(|d| d.rare().owner.clone()).collect();
    assert_eq!(owners, [None, Some("[Item]".into()), Some("[i32]".into()), Some("[Other]".into())]);
    let implements: Vec<_> = facts
        .refs
        .iter()
        .filter(|r| r.rare().from_owner.is_some() && r.path.last().is_some_and(|p| p == "Total"))
        .map(|r| r.rare().from_owner.clone())
        .collect();
    assert_eq!(implements, [Some("[Item]".into()), Some("[i32]".into()), Some("[Other]".into())]);

    let calls = call_ids(
        "rust-array-unsize",
        &[
            ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
            ("src/lib.rs", source),
        ],
    );
    assert!(calls.contains(&("items()".into(), "src_lib_total_2".into())), "{calls:?}");
    assert!(calls.contains(&("numbers()".into(), "src_lib_total_total".into())), "{calls:?}");
    assert!(!calls.contains(&("items()".into(), "src_lib_other_total".into())), "{calls:?}");
}

// Parentheses make the function pointer stored in a field the callee; the
// same-named method is used only by the unparenthesized method-call syntax.
#[test]
fn rust_parenthesized_field_call_reads_the_field() {
    let got = edges("rust-parenthesized-field-call", &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        (
            "src/lib.rs",
            "pub struct Hook { pub f: fn() -> i32 }\nimpl Hook { pub fn f(&self) -> i32 { 1 } }\npub fn field(h: &Hook) -> i32 { (h.f)() }\npub fn method(h: &Hook) -> i32 { h.f() }\n",
        ),
    ]);
    has(&got, &[("field()", "reads", "f"), ("method()", "calls", ".f()")]);
    lacks(&got, &[("field()", "calls", ".f()"), ("method()", "reads", "f")]);
}

// A shared trait method remains a candidate beside a `&mut self` inherent
// method; receiver mutability is kept in the extracted definition facts.
#[test]
fn rust_shared_trait_receiver_beats_mutable_inherent_method() {
    let source = "pub trait Bar { fn bar(&self) -> i32; }\npub struct Foo;\nimpl Foo { pub fn bar(&mut self) -> i32 { 0 } }\nimpl Bar for Foo { fn bar(&self) -> i32 { 1 } }\npub fn run() -> i32 { let mut f = Foo; f.bar() }\n";
    let facts = graphlore_engine::file_facts(source.as_bytes(), "src/lib.rs");
    let receivers: Vec<_> =
        facts.defs.iter().filter(|d| d.name == "bar").map(|d| d.rust_mut_self).collect();
    assert_eq!(receivers, [false, true, false], "{:?}", facts.defs);

    let calls = call_ids(
        "rust-shared-trait-receiver",
        &[
            ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
            ("src/lib.rs", source),
        ],
    );
    assert!(calls.contains(&("run()".into(), "src_lib_foo_bar_2".into())), "{calls:?}");
    assert!(!calls.contains(&("run()".into(), "src_lib_foo_bar".into())), "{calls:?}");
}

// Tuple literals retain each operand's type. A returned tuple stays callable
// until its numbered field selects the declared result part.
#[test]
fn rust_tuple_expressions_type_their_numbered_fields() {
    let source = "pub struct A;\nimpl A { pub fn go(&self) -> i32 { 1 } }\npub struct B;\nimpl B { pub fn go(&self) -> i32 { 2 } }\npub fn pair() -> (A, B) { (A, B) }\npub fn literal() -> i32 { let t = (B, A); t.1.go() }\npub fn destructured() -> i32 { let (x, _y) = (B, A); x.go() }\npub fn first() -> i32 { let p = pair(); p.0.go() }\npub fn second() -> i32 { pair().1.go() }\n";
    let facts = graphlore_engine::file_facts(source.as_bytes(), "src/lib.rs");
    let tuple = facts.locals.iter().find(|l| l.name == "t").expect("tuple local");
    assert_eq!(tuple.rare().tuple, [vec![String::from("B")], vec![String::from("A")]]);

    let calls = call_ids(
        "rust-tuple-expression-fields",
        &[
            ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
            ("src/lib.rs", source),
        ],
    );
    let has = |from: &str, to: &str| calls.contains(&(from.to_string(), to.to_string()));
    assert!(has("literal()", "src_lib_a_go"), "{calls:?}");
    assert!(has("destructured()", "src_lib_b_go"), "{calls:?}");
    assert!(has("first()", "src_lib_a_go"), "{calls:?}");
    assert!(has("second()", "src_lib_b_go"), "{calls:?}");
    assert!(!has("literal()", "src_lib_b_go"), "{calls:?}");
    assert!(!has("second()", "src_lib_a_go"), "{calls:?}");
}

// Block items are lexical names: an inner function does not leak past its
// block, and a block struct's impl belongs to that struct, not its namesake.
#[test]
fn rust_block_items_keep_their_lexical_scope() {
    let source = "pub fn helper() -> i32 { 1 }\npub fn outer() -> i32 {\n    let a = {\n        fn helper() -> i32 { 2 }\n        helper()\n    };\n    a + helper()\n}\npub struct Item;\nimpl Item { pub fn show(&self) -> i32 { 1 } }\npub fn run() -> i32 {\n    struct Item;\n    impl Item { fn show(&self) -> i32 { 2 } }\n    let x = Item;\n    x.show()\n}\n";
    let facts = graphlore_engine::file_facts(source.as_bytes(), "src/lib.rs");
    let local = facts.defs.iter().find(|d| d.qualname == "outer.helper").expect("local item");
    assert_eq!(local.rare().scope_lines, Some((3, 6)));
    let calls = call_ids(
        "rust-block-item-scopes",
        &[
            ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
            ("src/lib.rs", source),
        ],
    );
    let has = |from: &str, to: &str| calls.contains(&(from.to_string(), to.to_string()));
    assert!(has("outer()", "src_lib_outer_helper"), "{calls:?}");
    assert!(has("outer()", "src_lib_helper"), "{calls:?}");
    assert!(has("run()", "src_lib_item_show_2"), "{calls:?}");
    assert!(!has("run()", "src_lib_item_show"), "{calls:?}");
}

// A Rust block used as a value has the type of its final operand. A local in
// that block can therefore type the local assigned the block outside it.
#[test]
fn rust_block_final_expression_types_the_assigned_local() {
    let source = "pub struct Repo;\nimpl Repo { pub fn new() -> Repo { Repo } pub fn find(&self) -> i32 { 1 } }\npub struct Other;\nimpl Other { pub fn find(&self) -> i32 { 2 } }\npub fn run() -> i32 {\n    let r = {\n        let t = Repo::new();\n        t\n    };\n    r.find()\n}\n";
    let facts = graphlore_engine::file_facts(source.as_bytes(), "src/lib.rs");
    let local = facts.locals.iter().find(|l| l.name == "r").expect("block local");
    assert_eq!(local.path, [String::from("t")]);

    let calls = call_ids(
        "rust-block-value-local",
        &[
            ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
            ("src/lib.rs", source),
        ],
    );
    assert!(calls.contains(&("run()".into(), "src_lib_repo_find".into())), "{calls:?}");
    assert!(!calls.contains(&("run()".into(), "src_lib_other_find".into())), "{calls:?}");
}

// Const and static items are items of their function's block too: they hide
// module items there without becoming names outside it.
#[test]
fn rust_block_consts_and_statics_shadow_module_items() {
    let source = "pub const LIMIT: i32 = 1;\npub static COUNT: i32 = 2;\npub fn local() -> i32 {\n    const LIMIT: i32 = 5;\n    static COUNT: i32 = 6;\n    LIMIT + COUNT\n}\npub fn outer() -> i32 { LIMIT + COUNT }\n";
    let files = [
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("src/lib.rs", source),
    ];
    let facts = graphlore_engine::file_facts(source.as_bytes(), "src/lib.rs");
    let local_limit = facts.defs.iter().find(|d| d.qualname == "local.LIMIT").expect("local const");
    assert_eq!(local_limit.rare().scope_lines, Some((3, 7)));

    let dir = project("rust-block-const-static", &files);
    let (graph, _) = build_graph(&BuildOptions::new(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let reads: BTreeSet<(String, String)> = graph["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["relation"] == "reads")
        .map(|e| (e["source"].as_str().unwrap().into(), e["target"].as_str().unwrap().into()))
        .collect();
    assert!(reads.contains(&("src_lib_local".into(), "src_lib_local_limit".into())), "{reads:?}");
    assert!(reads.contains(&("src_lib_local".into(), "src_lib_local_count".into())), "{reads:?}");
    assert!(reads.contains(&("src_lib_outer".into(), "src_lib_limit".into())), "{reads:?}");
    assert!(reads.contains(&("src_lib_outer".into(), "src_lib_count".into())), "{reads:?}");
    assert!(!reads.contains(&("src_lib_local".into(), "src_lib_limit".into())), "{reads:?}");
    assert!(!reads.contains(&("src_lib_local".into(), "src_lib_count".into())), "{reads:?}");
}

// An item of a generic function's body shadows the function's same-named type
// parameter, just as it shadows a module item of that name.
#[test]
fn rust_block_item_shadows_the_enclosing_generic_parameter() {
    let source = "pub struct Item;\nimpl Item { pub fn show() -> i32 { 1 } }\npub fn run<Item: Default>() -> i32 {\n    struct Item;\n    impl Item { fn show() -> i32 { 2 } }\n    Item::show()\n}\n";
    let calls = call_ids(
        "rust-block-item-shadows-generic",
        &[
            ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
            ("src/lib.rs", source),
        ],
    );
    assert!(calls.contains(&("run()".into(), "src_lib_item_show_2".into())), "{calls:?}");
    assert!(!calls.contains(&("run()".into(), "src_lib_item_show".into())), "{calls:?}");
}

// Auto traits and the lifetime of a trait object are not alternative principal
// types: parenthesized `dyn Show + Send + 'static` still has Show's methods.
#[test]
fn rust_trait_object_auto_traits_keep_the_principal_type() {
    let source = "pub trait Show { fn show(&self) -> i32; }\npub struct Decoy;\nimpl Decoy { pub fn show(&self) -> i32 { 0 } }\npub fn run(x: &(dyn Show + Send + 'static)) -> i32 { x.show() }\n";
    let facts = graphlore_engine::file_facts(source.as_bytes(), "src/lib.rs");
    let local = facts.locals.iter().find(|l| l.name == "x").expect("trait object parameter");
    assert_eq!(local.path, [String::from("Show")]);

    let calls = call_ids(
        "rust-parenthesized-dyn-auto-traits",
        &[
            ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
            ("src/lib.rs", source),
        ],
    );
    assert!(calls.contains(&("run()".into(), "src_lib_show_show".into())), "{calls:?}");
    assert!(!calls.contains(&("run()".into(), "src_lib_decoy_show".into())), "{calls:?}");
}

// Borrowing and dereferencing retain the operand's type. The standard
// Box::new(Config) also carries Config, while a project's own Box is untouched.
#[test]
fn rust_borrow_dereference_and_box_new_keep_the_value_type() {
    let manifest = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
    let source = "pub struct Config;\nimpl Config { pub fn show(&self) -> i32 { 1 } }\npub struct Other;\nimpl Other { pub fn show(&self) -> i32 { 2 } }\npub fn borrowed() -> i32 { let c = Config; let r = &c; r.show() }\npub fn dereferenced(r: &Config) -> i32 { (*r).show() }\npub fn boxed() -> i32 { let b = Box::new(Config); (*b).show() }\n";
    let calls =
        call_ids("rust-borrow-deref-box", &[("Cargo.toml", manifest), ("src/lib.rs", source)]);
    for from in ["borrowed()", "dereferenced()", "boxed()"] {
        assert!(calls.contains(&(from.into(), "src_lib_config_show".into())), "{from}: {calls:?}");
        assert!(!calls.contains(&(from.into(), "src_lib_other_show".into())), "{from}: {calls:?}");
    }

    let own_box = "pub struct Config;\npub struct Other;\nimpl Other { pub fn show(&self) -> i32 { 2 } }\npub struct Box;\nimpl Box { pub fn new(_v: Config) -> Other { Other } }\npub fn boxed() -> i32 { let b = Box::new(Config); (*b).show() }\n";
    let calls =
        call_ids("rust-project-box-new", &[("Cargo.toml", manifest), ("src/lib.rs", own_box)]);
    assert!(calls.contains(&("boxed()".into(), "src_lib_other_show".into())), "{calls:?}");
}

// A closure local is callable; only calling it yields its body's type.
#[test]
fn rust_closure_call_has_its_expression_bodys_type() {
    let source = "pub struct Config;\nimpl Config { pub fn show(&self) -> i32 { 1 } }\npub struct Other;\nimpl Other { pub fn show(&self) -> i32 { 2 } }\npub fn run() -> i32 { let make = || Config; make().show() }\n";
    let facts = graphlore_engine::file_facts(source.as_bytes(), "src/lib.rs");
    let local = facts.locals.iter().find(|l| l.name == "make").expect("closure local");
    assert!(local.path.is_empty());
    assert_eq!(local.rare().call_result, Some(vec![String::from("Config")]));

    let calls = call_ids(
        "rust-closure-result",
        &[
            ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
            ("src/lib.rs", source),
        ],
    );
    assert!(calls.contains(&("run()".into(), "src_lib_config_show".into())), "{calls:?}");
    assert!(!calls.contains(&("run()".into(), "src_lib_other_show".into())), "{calls:?}");
}

// A module's own type shadows the prelude there, but is not a name of an
// inline child module without an import.
#[test]
fn rust_a_module_type_does_not_leak_into_an_inline_module() {
    let source = "pub struct Box;\nimpl Box { pub fn new() -> i32 { 1 } }\npub fn own() -> i32 { Box::new() }\npub mod other {\n    pub fn std_box() -> Box<i32> { Box::new(1) }\n}\n#[cfg(test)]\nmod tests {\n    use super::*;\n    #[test]\n    fn works() { assert_eq!(own(), 1); }\n}\n";
    let files = &[
        ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("src/lib.rs", source),
    ];
    let calls = call_ids("rust-module-prelude", files);
    assert!(calls.contains(&("own()".into(), "src_lib_box_new".into())), "{calls:?}");
    assert!(calls.contains(&("works()".into(), "src_lib_own".into())), "{calls:?}");
    assert!(!calls.iter().any(|(from, _)| from == "std_box()"), "{calls:?}");

    let got = edges("rust-module-prelude-references", files);
    assert!(
        !got.iter().any(|(from, relation, to)| {
            from == "std_box()" && relation == "references" && to == "Box"
        }),
        "{got:?}"
    );
}

// An associated const is reached through its type; a bare name in an impl
// method remains the module's constant.
#[test]
fn rust_associated_const_is_not_a_bare_module_name() {
    let source = "pub const LIMIT: usize = 1;\n\npub struct S;\n\nimpl S {\n    pub const LIMIT: usize = 2;\n\n    pub fn own() -> usize { Self::LIMIT }\n\n    pub fn bare() -> usize { LIMIT }\n}\n";
    let facts = graphlore_engine::file_facts(source.as_bytes(), "src/lib.rs");
    let associated = facts.defs.iter().find(|d| d.qualname == "S.LIMIT").expect("associated const");
    assert_eq!(associated.rare().owner.as_deref(), Some("S"));

    let dir = project(
        "rust-associated-const-scope",
        &[
            ("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
            ("src/lib.rs", source),
        ],
    );
    let (graph, _) = build_graph(&BuildOptions::new(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let nodes = graph["nodes"].as_array().unwrap();
    let id = |label: &str, line: u64| {
        nodes
            .iter()
            .find(|n| n["label"] == label && n["source_location"] == format!("L{line}"))
            .and_then(|n| n["id"].as_str())
            .unwrap_or_else(|| panic!("missing {label}@{line}: {nodes:?}"))
            .to_string()
    };
    let module = id("LIMIT", 1);
    let associated = id("LIMIT", 6);
    let own = id(".own()", 8);
    let bare = id(".bare()", 10);
    let reads = |from: &str, to: &str| {
        graph["links"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["source"] == from && e["target"] == to && e["relation"] == "reads")
    };
    assert!(reads(&own, &associated), "{graph:?}");
    assert!(reads(&bare, &module), "{graph:?}");
    assert!(!reads(&own, &module), "{graph:?}");
    assert!(!reads(&bare, &associated), "{graph:?}");
}

#[test]
fn rust_an_associated_function_path_is_a_function_value() {
    let got = quals("rust-associated-function-value", &[(
        "src/lib.rs",
        "pub struct Counter;\nimpl Counter {\n    pub fn bump(&self) -> i32 { 1 }\n}\npub struct Other;\nimpl Other {\n    pub fn bump(&self) -> i32 { 2 }\n}\npub fn run(xs: &[Counter]) -> Vec<i32> {\n    xs.iter().map(Counter::bump).collect()\n}\n",
    )]);
    has(&got, &[("run", "indirect_call", "Counter.bump")]);
    lacks(&got, &[("run", "references", "Counter.bump"), ("run", "indirect_call", "Other.bump")]);
}

#[test]
fn rust_a_bare_function_bound_to_a_local_is_a_reference() {
    let got = quals("rust-function-item-local", &[(
        "src/lib.rs",
        "pub struct A;\nimpl A {\n    pub fn helper(&self) -> i32 { 1 }\n}\npub fn helper() -> i32 { 2 }\npub fn other() -> i32 { 3 }\npub fn run() -> i32 {\n    let f = helper;\n    let g: fn() -> i32 = other;\n    f() + g()\n}\n",
    )]);
    has(&got, &[("run", "references", "helper"), ("run", "references", "other")]);
    lacks(&got, &[("run", "references", "A.helper"), ("run", "calls", "A.helper")]);
}

#[test]
fn rust_a_collection_alias_yields_its_element_type() {
    let got = quals("rust-collection-alias", &[(
        "src/lib.rs",
        "pub struct Repo;\nimpl Repo {\n    pub fn find(&self) -> i32 { 1 }\n}\npub struct Other;\nimpl Other {\n    pub fn find(&self) -> i32 { 2 }\n}\npub type Repos = Vec<Repo>;\npub fn run(rs: Repos) -> i32 {\n    let mut n = 0;\n    for r in rs { n += r.find(); }\n    n\n}\n",
    )]);
    has(&got, &[("run", "calls", "Repo.find")]);
    lacks(&got, &[("run", "calls", "Other.find")]);
}

#[test]
fn rust_an_alias_path_reaches_the_aliased_types_function() {
    let got = quals("rust-alias-associated-function", &[(
        "src/lib.rs",
        "pub struct Wide;\npub struct Other;\nimpl Wide {\n    pub fn make() -> Wide { Wide }\n}\nimpl Other {\n    pub fn make() -> Other { Other }\n}\npub type Id = Wide;\npub fn build() -> Wide { Id::make() }\n",
    )]);
    has(&got, &[("build", "calls", "Wide.make")]);
    lacks(&got, &[("build", "calls", "Other.make")]);
}

#[test]
fn rust_a_glob_imported_unit_variant_references_its_enum() {
    let got = quals("rust-glob-unit-variants", &[(
        "src/lib.rs",
        "pub enum Mode { Fast, Slow }\npub enum Other { Fast }\npub fn pick() -> u8 {\n    use Mode::*;\n    let _m = Fast;\n    match _m { Slow => 1, _ => 0 }\n}\n",
    )]);
    has(&got, &[("pick", "references", "Mode")]);
    lacks(&got, &[("pick", "references", "Other")]);
}

#[test]
fn rust_extern_self_alias_has_only_the_crate_roots_items() {
    let got = quals("rust-extern-self-root-items", &[(
        "src/lib.rs",
        "extern crate self as demo;\npub mod m { pub fn f() -> i32 { 2 } }\npub fn f() -> i32 { 1 }\npub fn g() -> i32 { demo::f() }\n",
    )]);
    has(&got, &[("g", "calls", "f")]);
    lacks(&got, &[("g", "calls", "m.f")]);
}

#[test]
fn rust_use_super_as_alias_binds_the_parent_module() {
    let got = quals("rust-use-super-alias", &[(
        "src/lib.rs",
        "pub fn f() -> i32 { 1 }\npub mod m {\n    pub fn f() -> i32 { 2 }\n    pub mod n {\n        use super as parent;\n        pub fn f() -> i32 { 3 }\n        pub fn run() -> i32 { parent::f() }\n    }\n}\n",
    )]);
    has(&got, &[("m.n.run", "calls", "m.f")]);
    lacks(&got, &[("m.n.run", "calls", "m.n.f"), ("m.n.run", "calls", "f")]);
}

#[test]
fn rust_a_disabled_feature_definition_is_not_a_candidate() {
    let source = "#[cfg(feature = \"fast\")]\npub fn pick() -> i32 { 1 }\n\n#[cfg(not(feature = \"fast\"))]\npub fn pick() -> i32 { 2 }\n\npub fn run() -> i32 { pick() }\n";
    let facts = graphlore_engine::file_facts(source.as_bytes(), "src/lib.rs");
    let picks = facts.defs.iter().filter(|d| d.name == "pick").collect::<Vec<_>>();
    assert_eq!(picks.len(), 1, "{picks:?}");
    assert_eq!(picks[0].def_line, 5);
    let got = quals("rust-disabled-feature-definition", &[("src/lib.rs", source)]);
    has(&got, &[("run", "calls", "pick")]);
}

#[test]
fn rust_a_generic_default_fills_only_an_absent_type_argument() {
    let got = quals("rust-generic-default", &[(
        "src/lib.rs",
        "pub struct Config;\nimpl Config { pub fn show(&self) -> i32 { 1 } }\npub struct Other;\nimpl Other { pub fn show(&self) -> i32 { 2 } }\npub struct Holder<T = Config> { pub v: T }\npub fn run(h: Holder) -> i32 { h.v.show() }\npub fn explicit(h: Holder<Other>) -> i32 { h.v.show() }\n",
    )]);
    has(&got, &[("run", "calls", "Config.show"), ("explicit", "calls", "Other.show")]);
    lacks(&got, &[("run", "calls", "Other.show"), ("explicit", "calls", "Config.show")]);
}

#[test]
fn rust_a_struct_literal_value_keeps_its_fields_types() {
    let got = quals("rust-struct-literal-field", &[(
        "src/lib.rs",
        "pub struct A;\nimpl A { pub fn go(&self) -> i32 { 1 } }\npub struct B;\nimpl B { pub fn go(&self) -> i32 { 2 } }\npub struct Holder { pub inner: A }\npub fn make() -> Holder { Holder { inner: A } }\npub fn call() -> i32 { make().inner.go() }\npub fn literal() -> i32 { (Holder { inner: A }).inner.go() }\npub fn boxed(b: &Box<Holder>) -> i32 { b.inner.go() }\n",
    )]);
    has(
        &got,
        &[("call", "calls", "A.go"), ("literal", "calls", "A.go"), ("boxed", "calls", "A.go")],
    );
    lacks(
        &got,
        &[("call", "calls", "B.go"), ("literal", "calls", "B.go"), ("boxed", "calls", "B.go")],
    );
}

#[test]
fn csharp_a_generic_type_beside_a_namespace_keeps_its_arity() {
    let got = quals("cs-generic-beside-namespace", &[
        (
            "Result.cs",
            "namespace App { public class Result<T> { public int Get() { return 1; } } }\n",
        ),
        (
            "Item.cs",
            "namespace App.Result { public class Item { public int Run() { return 2; } } }\n",
        ),
        (
            "C.cs",
            "namespace App { public class C {\n    public int M(Result<int> r) { return r.Get(); }\n    public int N(Result.Item i) { return i.Run(); }\n} }\n",
        ),
    ]);
    has(
        &got,
        &[("App.C.M", "calls", "App.Result.Get"), ("App.C.N", "calls", "App.Result.Item.Run")],
    );
    lacks(&got, &[("App.C.N", "calls", "App.Result.Get")]);
}

#[test]
fn csharp_a_derived_method_hides_only_its_own_signature() {
    let got = quals("cs-derived-other-signature", &[(
        "A.cs",
        "namespace App {\npublic class Base { public int Show(int n) { return 1; } }\npublic class Derived : Base {\n    public int Show(string s) { return 2; }\n    public int UseInt() { return Show(1); }\n    public int UseText() { return Show(\"x\"); }\n} }\n",
    )]);
    has(
        &got,
        &[
            ("App.Derived.UseInt", "calls", "App.Base.Show"),
            ("App.Derived.UseText", "calls", "App.Derived.Show"),
        ],
    );
    lacks(
        &got,
        &[
            ("App.Derived.UseInt", "calls", "App.Derived.Show"),
            ("App.Derived.UseText", "calls", "App.Base.Show"),
        ],
    );
}

#[test]
fn csharp_a_setters_value_is_the_propertys_implicit_parameter() {
    let got = quals("cs-setter-value", &[(
        "A.cs",
        "namespace App {\npublic class A { public int Run() { return 1; } }\npublic class B { public int Run() { return 2; } }\npublic class C {\n    private B value = new B();\n    public A Prop { set { value.Run(); } }\n} }\n",
    )]);
    has(&got, &[("App.C.Prop", "calls", "App.A.Run")]);
    lacks(&got, &[("App.C.Prop", "calls", "App.B.Run")]);
}

#[test]
fn csharp_an_explicit_interface_method_is_not_a_bare_class_member() {
    let got = quals("cs-explicit-interface", &[(
        "A.cs",
        "namespace App { public interface I { void M(); } public class B { public void M() {} } public class C : B, I { void I.M() {} public void Run() { M(); } } }\n",
    )]);
    has(&got, &[("App.C.Run", "calls", "App.B.M")]);
    lacks(&got, &[("App.C.Run", "calls", "App.C.M"), ("App.C.Run", "calls", "App.I.M")]);
}

#[test]
fn csharp_tuple_elements_keep_their_names_and_positions() {
    let got = quals("cs-tuple-names", &[(
        "A.cs",
        "namespace App { public class Repo { public int Find() { return 1; } } public class Other { public int Find() { return 2; } } public class C { public (Repo left, Other right) Pair() { return (new Repo(), new Other()); } public int Left() { var p = Pair(); return p.left.Find(); } public int Right() { var p = Pair(); return p.right.Find(); } public int Item() { var p = Pair(); return p.Item2.Find(); } } }\n",
    )]);
    has(
        &got,
        &[
            ("App.C.Left", "calls", "App.Repo.Find"),
            ("App.C.Right", "calls", "App.Other.Find"),
            ("App.C.Item", "calls", "App.Other.Find"),
        ],
    );
    lacks(
        &got,
        &[("App.C.Left", "calls", "App.Other.Find"), ("App.C.Right", "calls", "App.Repo.Find")],
    );
}

#[test]
fn csharp_method_groups_and_delegate_results_follow_the_delegate_type() {
    let got = quals("cs-method-groups", &[(
        "A.cs",
        "using System;\nnamespace App { public class Item { public int Weigh() { return 1; } } public delegate Item Maker(); public class Repo {} public static class RepoExt { public static int Size(this Repo r) { return 1; } } public class Other { public int Size() { return 2; } public int Weigh() { return 2; } } public class C { void Handle(int x) {} void Handle(string s) {} public Action<string> Make() { Action<string> a = Handle; return a; } public Func<int> Ext(Repo r) { Func<int> f = r.Size; return f; } public int Go(Maker mk) { return mk().Weigh(); } } }\n",
    )]);
    has(
        &got,
        &[
            ("App.C.Make", "indirect_call", "App.C.Handle"),
            ("App.C.Ext", "indirect_call", "App.RepoExt.Size"),
            ("App.C.Go", "calls", "App.Item.Weigh"),
        ],
    );
    assert_eq!(
        got.iter()
            .filter(|(from, rel, to)| {
                from == "App.C.Make" && rel == "indirect_call" && to == "App.C.Handle"
            })
            .count(),
        1
    );
    lacks(
        &got,
        &[
            ("App.C.Ext", "indirect_call", "App.Other.Size"),
            ("App.C.Go", "calls", "App.Other.Weigh"),
        ],
    );
}

#[test]
fn csharp_cast_and_event_method_groups() {
    let got = quals("cs-cast-event-groups", &[(
        "A.cs",
        "namespace App { public delegate int Op(int a); public delegate void Handler(); public class Dialog { public event Handler Changed; void OkClicked() {} void Wire() { Changed += OkClicked; } } public class Run { static int Inc(int a) { return a + 1; } static int Inc(string s) { return 0; } public object Go() { return (Op)Inc; } } }\n",
    )]);
    has(
        &got,
        &[
            ("App.Dialog.Wire", "indirect_call", "App.Dialog.OkClicked"),
            ("App.Run.Go", "indirect_call", "App.Run.Inc"),
        ],
    );
    assert_eq!(
        got.iter()
            .filter(|(from, rel, to)| {
                from == "App.Run.Go" && rel == "indirect_call" && to == "App.Run.Inc"
            })
            .count(),
        1
    );
}

#[test]
fn csharp_all_type_parameter_constraints_supply_members() {
    let got = quals("cs-type-constraints", &[(
        "A.cs",
        "namespace App { public interface IShape { void Draw(); } public interface ISized { int Size(); } public class Base { public void Prepare() {} } public class Node : Base {} public class Other { public void Draw() {} public int Size() { return 0; } public void Prepare() {} } public class Run { public void Go<T>(T t) where T : IShape, ISized { t.Draw(); t.Size(); } public void Go2<T>(T t) where T : Node { t.Prepare(); } public void Go3<T, U>(T t) where T : U where U : IShape { t.Draw(); } } }\n",
    )]);
    has(
        &got,
        &[
            ("App.Run.Go", "calls", "App.IShape.Draw"),
            ("App.Run.Go", "calls", "App.ISized.Size"),
            ("App.Run.Go2", "calls", "App.Base.Prepare"),
            ("App.Run.Go3", "calls", "App.IShape.Draw"),
        ],
    );
    lacks(
        &got,
        &[
            ("App.Run.Go", "calls", "App.Other.Draw"),
            ("App.Run.Go", "calls", "App.Other.Size"),
            ("App.Run.Go2", "calls", "App.Other.Prepare"),
            ("App.Run.Go3", "calls", "App.Other.Draw"),
        ],
    );
}

#[test]
fn rust_try_converts_to_the_functions_error_type() {
    let got = quals("rust-try-from", &[(
        "src/lib.rs",
        "pub struct ParseError;\npub struct AppError;\npub struct OtherError;\nimpl From<ParseError> for AppError {\n    fn from(_e: ParseError) -> AppError { AppError }\n}\nimpl From<ParseError> for OtherError {\n    fn from(_e: ParseError) -> OtherError { OtherError }\n}\npub fn parse() -> Result<i32, ParseError> { Err(ParseError) }\npub fn run() -> Result<i32, AppError> {\n    let n = parse()?;\n    Ok(n)\n}\npub fn optional(x: Option<i32>) -> Option<i32> { Some(x?) }\n",
    )]);
    has(&got, &[("run", "calls", "AppError.from")]);
    lacks(&got, &[("run", "calls", "OtherError.from")]);
}

#[test]
fn csharp_explicit_implementations_are_not_class_overloads() {
    let got = quals("cs-explicit-overload", &[(
        "A.cs",
        "namespace App { public interface IFoo { int Bar(); } public class C : IFoo { public int Bar() { return 1; } int IFoo.Bar() { return 2; } } public class User { public int Direct(C c) { return c.Bar(); } public int ViaInterface(C c) { return ((IFoo)c).Bar(); } } }\n",
    )]);
    has(
        &got,
        &[
            ("App.User.Direct", "calls", "App.C.Bar"),
            ("App.User.ViaInterface", "calls", "App.IFoo.Bar"),
        ],
    );
    let direct: Vec<&(String, String, String)> = got
        .iter()
        .filter(|(from, relation, _)| from == "App.User.Direct" && relation == "calls")
        .collect();
    assert_eq!(direct.len(), 1, "{got:#?}");
}

#[test]
fn csharp_default_arguments_read_constants_in_the_method_scope() {
    let got = quals("cs-default-constant", &[(
        "A.cs",
        "namespace App { public class Defaults { public const int Size = 4; } public class C { const int Size = 9; public int M(int n = Defaults.Size) { return n; } public int N(int n = Size) { return n; } } }\n",
    )]);
    has(&got, &[("App.C.M", "reads", "App.Defaults.Size"), ("App.C.N", "reads", "App.C.Size")]);
}

#[test]
fn csharp_params_expanded_form_yields_to_the_declared_signature() {
    let got = calls_conf("cs-params-normal-form", &[(
        "A.cs",
        "namespace App { public class T { public static int F(params object[] a) { return 1; } public static int F() { return 2; } public static int F(object a0, object a1) { return 3; } public int None() { return F(); } public int Two() { return F(1, 2); } public int One() { return F(1); } } }\n",
    )]);
    let calls: BTreeSet<(&str, &str)> = got
        .iter()
        .filter(|(from, _, _)| from == ".Two()")
        .map(|(_, to, conf)| (to.as_str(), conf.as_str()))
        .collect();
    assert_eq!(calls, [("a_t_f_3", "EXTRACTED")].into_iter().collect(), "{got:#?}");
}

#[test]
fn csharp_extensions_select_the_predefined_receiver_type() {
    let got = quals("cs-predefined-extension", &[(
        "A.cs",
        "namespace App { public static class StrExt { public static string Twice(this string s) { return s + s; } } public static class IntExt { public static int Twice(this int n) { return n * 2; } } public class Run { public string Go(string s) { return s.Twice(); } public int Go2(int n) { return n.Twice(); } } }\n",
    )]);
    has(
        &got,
        &[
            ("App.Run.Go", "calls", "App.StrExt.Twice"),
            ("App.Run.Go2", "calls", "App.IntExt.Twice"),
        ],
    );
    lacks(
        &got,
        &[
            ("App.Run.Go", "calls", "App.IntExt.Twice"),
            ("App.Run.Go2", "calls", "App.StrExt.Twice"),
        ],
    );
}

#[test]
fn csharp_a_cast_selects_a_hidden_base_property() {
    let source = "namespace App { public class A { public int P { set {} } } public class B : A { public new int P { get { return 1; } } } public class C { public int Read(B b) { return b.P; } public void Write(B b) { ((A)b).P = 1; } } }\n";
    let got = quals("cs-cast-hidden-property", &[("A.cs", source)]);
    has(&got, &[("App.C.Read", "reads", "App.B.P"), ("App.C.Write", "writes", "App.A.P")]);
    lacks(&got, &[("App.C.Read", "reads", "App.A.P"), ("App.C.Write", "writes", "App.B.P")]);
}

#[test]
fn csharp_base_property_access_is_not_the_overriding_declaration() {
    let got = quals("cs-base-properties", &[(
        "A.cs",
        "namespace App { public class A { int y; public virtual int X { get { return 0; } } public virtual int Y { get { return y; } set { y = value; } } } public class B : A { public override int X { get { return base.X + 1; } } public override int Y { get { return base.Y; } set { base.Y = value; } } } }\n",
    )]);
    has(
        &got,
        &[
            ("App.B.X", "reads", "App.A.X"),
            ("App.B.Y", "reads", "App.A.Y"),
            ("App.B.Y", "writes", "App.A.Y"),
        ],
    );
    lacks(&got, &[("App.B.X", "reads", "App.B.X"), ("App.B.Y", "writes", "App.B.Y")]);
}

#[test]
fn csharp_a_constructor_writes_an_auto_property() {
    let got = quals("cs-auto-property-constructor", &[(
        "A.cs",
        "namespace App { public class Point { public int X { get; } public Point(int x) { X = x; } public int Use() { return X; } } }\n",
    )]);
    has(
        &got,
        &[("App.Point.Point", "writes", "App.Point.X"), ("App.Point.Use", "reads", "App.Point.X")],
    );
    lacks(&got, &[("App.Point.Use", "writes", "App.Point.X")]);
}

#[test]
fn csharp_a_constructor_without_an_initializer_calls_base() {
    let got = quals("cs-implicit-base-constructor", &[(
        "A.cs",
        "namespace App { public class A { public A() {} public A(int n) {} } public class B : A { public B(string s) {} } }\n",
    )]);
    let calls: Vec<&(String, String, String)> = got
        .iter()
        .filter(|(from, relation, to)| {
            from == "App.B.B" && relation == "calls" && to.starts_with("App.A.A")
        })
        .collect();
    assert_eq!(calls.len(), 1, "{got:#?}");
}

#[test]
fn csharp_a_structs_parameterized_constructor_is_not_its_implicit_default() {
    let got = quals("cs-struct-default-constructor", &[(
        "A.cs",
        "namespace App { public struct Point { int x, y; public Point(int x, int y) { this.x = x; this.y = y; } } public class A { public Point Zero() { return new Point(); } public Point Made() { return new Point(1, 2); } } }\n",
    )]);
    has(&got, &[("App.A.Made", "calls", "App.Point.Point")]);
    lacks(&got, &[("App.A.Zero", "calls", "App.Point.Point")]);
}

#[test]
fn csharp_override_methods_are_not_member_lookup_candidates() {
    let got = calls_conf("cs-override-not-candidate", &[(
        "A.cs",
        "namespace App { public class Base { public virtual int M(int a) { return 1; } } public class Derived : Base { public override int M(int a) { return 2; } public int M(double a) { return 3; } } public class C { public int Go(Derived d) { return d.M(1); } } }\n",
    )]);
    let calls: BTreeSet<&str> =
        got.iter().filter(|(from, _, _)| from == ".Go()").map(|(_, to, _)| to.as_str()).collect();
    assert_eq!(calls, ["a_derived_m_2"].into_iter().collect(), "{got:#?}");
}

#[test]
fn csharp_an_override_is_bound_when_no_other_member_replaces_it() {
    let got = quals("cs-override-only-member", &[(
        "A.cs",
        "namespace App { public class Base { public virtual int M() { return 1; } } public class Derived : Base { public override int M() { return 2; } } public struct Counter { public override string ToString() { return \"\"; } } public class C { public int Go(Derived d) { return d.M(); } public string Text(Counter c) { return c.ToString(); } } }\n",
    )]);
    has(
        &got,
        &[("App.C.Go", "calls", "App.Derived.M"), ("App.C.Text", "calls", "App.Counter.ToString")],
    );
    lacks(&got, &[("App.C.Go", "calls", "App.Base.M")]);
}

#[test]
fn csharp_invocation_skips_non_invocable_members() {
    let got = quals("cs-invocable-members", &[
        (
            "A.cs",
            "namespace App { public class Base { public int Size() { return 1; } public void M() {} public static void N() {} } public class Derived : Base { public int Size = 2; public new int M; public new class N { public static int F() { return 1; } } public int Run() { return Size(); } } public class Use { public void F(Derived d) { d.M(); } public int G(Derived d) { return d.Size(); } public int H() { return Derived.N.F(); } } }\n",
        ),
    ]);
    has(
        &got,
        &[
            ("App.Derived.Run", "calls", "App.Base.Size"),
            ("App.Use.F", "calls", "App.Base.M"),
            ("App.Use.G", "calls", "App.Base.Size"),
            ("App.Use.H", "calls", "App.Derived.N.F"),
        ],
    );
    lacks(
        &got,
        &[
            ("App.Derived.Run", "reads", "App.Derived.Size"),
            ("App.Use.F", "reads", "App.Derived.M"),
            ("App.Use.G", "reads", "App.Derived.Size"),
        ],
    );
}

#[test]
fn csharp_conditional_access_and_expression_types() {
    let got = quals("cs-conditional-access-types", &[(
        "A.cs",
        "namespace App { public class Leaf { public void Go() {} } public class Other { public void Go() {} } public class Node { public Leaf Child { get; set; } public Leaf Find() { return null; } } public class Car { public Engine Engine { get; set; } } public class Engine { public void Start() {} } public class Part { public int Size() { return 1; } } public struct S { public int Value() { return 1; } public int P => 2; } public class Use { public void A(Car car) { car?.Engine.Start(); } public void B(Node n) { n?.Child?.Go(); } public void C(Node n) { n?.Find().Go(); } public int D(Part a, Part b) { var p = a ?? b; return p.Size(); } public int E(bool c, Part a, Part b) { var p = c ? a : b; return p.Size(); } public int? F(S? s) { return s?.Value(); } public int? G(S? s) { return s?.P; } } }\n",
    )]);
    has(
        &got,
        &[
            ("App.Use.A", "reads", "App.Car.Engine"),
            ("App.Use.A", "calls", "App.Engine.Start"),
            ("App.Use.B", "reads", "App.Node.Child"),
            ("App.Use.B", "calls", "App.Leaf.Go"),
            ("App.Use.C", "calls", "App.Node.Find"),
            ("App.Use.C", "calls", "App.Leaf.Go"),
            ("App.Use.D", "calls", "App.Part.Size"),
            ("App.Use.E", "calls", "App.Part.Size"),
            ("App.Use.F", "calls", "App.S.Value"),
            ("App.Use.G", "reads", "App.S.P"),
        ],
    );
    lacks(&got, &[("App.Use.B", "calls", "App.Other.Go"), ("App.Use.C", "calls", "App.Other.Go")]);
}

#[test]
fn csharp_array_creation_indexing_and_slices_keep_the_element_type() {
    let got = quals("cs-array-elements", &[(
        "A.cs",
        "namespace App { public class Repo { public int Find() { return 1; } } public class Other { public int Find() { return 2; } } public class Bag { public int Count => 3; public int this[int i] => i; public Bag Slice(int start, int length) => this; } public class A { public int Flat(Repo[] a) { return a[0].Find(); } public int Grid(Repo[,] g) { return g[0, 1].Find(); } public int Jagged(Repo[][] j) { return j[0][1].Find(); } public int Mixed(Repo[][,] m) { return m[0][1, 2].Find(); } public int Last(Repo[] a) { return a[^1].Find(); } public int Made() { var a = new Repo[3]; return a[0].Find(); } public int Slice(Repo[] a) { return a[1..3][0].Find(); } public int Implicit() { var a = new[] { new Repo() }; return a[0].Find(); } public int FromEnd(Bag b) { return b[^1]; } public Bag Range(Bag b) { return b[1..]; } } }\n",
    )]);
    for method in ["Flat", "Grid", "Jagged", "Mixed", "Last", "Made", "Slice", "Implicit"] {
        let want = (format!("App.A.{method}"), "calls".to_string(), "App.Repo.Find".to_string());
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    has(
        &got,
        &[
            ("App.A.FromEnd", "reads", "App.Bag.Count"),
            ("App.A.FromEnd", "reads", "App.Bag.this[]"),
            ("App.A.Range", "calls", "App.Bag.Slice"),
        ],
    );
    lacks(&got, &[("App.A.Flat", "calls", "App.Other.Find")]);
}

#[test]
fn csharp_ref_and_in_arguments_select_the_matching_passing_mode() {
    let got = calls_conf("cs-ref-in-overloads", &[(
        "A.cs",
        "namespace App { public class Log { public int Put(int a) { return 1; } public int Put(ref int a) { return 2; } } public class M { public int M1(int p) { return 1; } public int M1(in int p) { return 2; } } public class Use { public int Ref(Log l) { int x = 1; return l.Put(ref x); } public int Value(M m, int i) { return m.M1(i); } public int In(M m, int i) { return m.M1(in i); } } }\n",
    )]);
    let calls: BTreeSet<(&str, &str)> = got
        .iter()
        .filter(|(from, _, _)| matches!(from.as_str(), ".Ref()" | ".Value()" | ".In()"))
        .map(|(from, to, _)| (from.as_str(), to.as_str()))
        .collect();
    assert_eq!(
        calls,
        [(".Ref()", "a_log_put_2"), (".Value()", "a_m_m1"), (".In()", "a_m_m1_2")]
            .into_iter()
            .collect(),
        "{got:#?}"
    );
}

#[test]
fn csharp_interface_overload_sets_and_inherited_dispatch() {
    let got = quals("cs-interface-overloads-and-mapping", &[(
        "A.cs",
        "namespace App { public interface IInteger { void Add(int i); } public interface IDouble { void Add(double d); } public interface INumber : IInteger, IDouble {} public interface IF { void F(); } public class Base { public void F() {} public void G() {} } public class Derived : Base, IF { public new void G() {} } public class A { public void Run(INumber n) { n.Add(1); } public void RunDouble(INumber n) { n.Add(1.0); } } }\n",
    )]);
    has(
        &got,
        &[
            ("App.A.Run", "calls", "App.IInteger.Add"),
            ("App.A.RunDouble", "calls", "App.IDouble.Add"),
            ("App.IF.F", "dispatches_to", "App.Base.F"),
        ],
    );
    lacks(
        &got,
        &[
            ("App.A.Run", "calls", "App.IDouble.Add"),
            ("App.A.RunDouble", "calls", "App.IInteger.Add"),
            ("App.Base.G", "dispatches_to", "App.Derived.G"),
        ],
    );
}

#[test]
fn csharp_enum_and_delegate_values_keep_their_types() {
    let got = quals("cs-enum-delegate-values", &[(
        "A.cs",
        "namespace App { public enum Color { Red } public enum Size { Small } public static class ColorExt { public static int Code(this Color c) { return 1; } } public static class SizeExt { public static int Code(this Size s) { return 2; } } public delegate T Make<T>(); public delegate int Handler(int n); public delegate int Other(int n); public class Repo { public int Find() { return 1; } } public class Wrong { public int Find() { return 2; } } public static class ExtA { public static int Twice(this Handler h) { return 2; } } public static class ExtB { public static int Twice(this Other o) { return 3; } } public class A { Handler handler; public int Direct() { return Color.Red.Code(); } public int ViaLocal() { var c = Color.Red; return c.Code(); } public int Generic(Make<Repo> m) { return m().Find(); } public int Call(Handler h) { return h(1); } public int CallOther(Other o) { return o(1); } public int Field() { return handler(1); } public int Extension(Handler h) { return h.Twice(); } } }\n",
    )]);
    has(
        &got,
        &[
            ("App.A.Direct", "calls", "App.ColorExt.Code"),
            ("App.A.ViaLocal", "calls", "App.ColorExt.Code"),
            ("App.A.Generic", "calls", "App.Repo.Find"),
            ("App.A.Call", "calls", "App.Handler"),
            ("App.A.CallOther", "calls", "App.Other"),
            ("App.A.Field", "reads", "App.A.handler"),
            ("App.A.Extension", "calls", "App.ExtA.Twice"),
        ],
    );
    lacks(
        &got,
        &[
            ("App.A.Direct", "calls", "App.SizeExt.Code"),
            ("App.A.Generic", "calls", "App.Wrong.Find"),
            ("App.A.Extension", "calls", "App.ExtB.Twice"),
        ],
    );
}

#[test]
fn csharp_nameof_event_groups_and_extension_await() {
    let got = quals("cs-nameof-event-await", &[(
        "A.cs",
        "namespace App { public class Order { public int Total { get; set; } } public class Invoice { public int Total { get; set; } } public class Button { public event System.Action Click; } public class Num { public void Show() {} } public class Other { public void Show() {} } public class Waiter { public Num GetResult() { return null; } } public static class Ext { public static Waiter GetAwaiter(this int n) { return null; } } public class C { public string Name() { return nameof(Order.Total); } public void OnClick() {} public void Event(Button b) { b.Click += OnClick; } public async void Go() { var r = await 3; r.Show(); } } }\n",
    )]);
    has(
        &got,
        &[
            ("App.C.Name", "references", "App.Order.Total"),
            ("App.C.Event", "references", "App.C.OnClick"),
            ("App.C.Go", "calls", "App.Ext.GetAwaiter"),
            ("App.C.Go", "calls", "App.Num.Show"),
        ],
    );
    lacks(
        &got,
        &[
            ("App.C.Name", "references", "App.Invoice.Total"),
            ("App.C.Go", "calls", "App.Other.Show"),
        ],
    );
}

#[test]
fn csharp_var_delegate_creation_and_extension_receiver_conversion() {
    let got = quals("cs-var-delegate-extension", &[(
        "A.cs",
        "namespace App { public class var { public void A() {} } public class OtherVar { public void A() {} } public delegate void D(int x); public class C { public static void M1(int i) {} public void M2(int i) {} } public class Other { public static void M1(int i) {} public void M2(int i) {} } public static class GoodExt { public static void Twice(this long n) {} public static void Twice(this object o) {} } public static class BadExt { public static void Twice(this long n) {} } public class Use { public D Static() { return new D(C.M1); } public D Instance(C t) { return new D(t.M2); } public void Run(int n) { var v = new var(); v.A(); n.Twice(); } } }\n",
    )]);
    has(
        &got,
        &[
            ("App.Use.Static", "indirect_call", "App.C.M1"),
            ("App.Use.Instance", "indirect_call", "App.C.M2"),
            ("App.Use.Run", "references", "App.var"),
            ("App.Use.Run", "calls", "App.var.A"),
            ("App.Use.Run", "calls", "App.GoodExt.Twice"),
        ],
    );
    lacks(
        &got,
        &[
            ("App.Use.Static", "indirect_call", "App.Other.M1"),
            ("App.Use.Instance", "indirect_call", "App.Other.M2"),
            ("App.Use.Run", "calls", "App.OtherVar.A"),
            ("App.Use.Run", "calls", "App.BadExt.Twice"),
        ],
    );
    let dir = project("cs-extension-boxing-overload", &[(
        "A.cs",
        "namespace App {\npublic static class Ext {\npublic static void Twice(this long n) {}\npublic static void Twice(this object o) {}\n}\npublic class Use { public void Run(int n) { n.Twice(); } }\n}\n",
    )]);
    let (g, _) = build_graph(&BuildOptions::new(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let nodes = g["nodes"].as_array().unwrap();
    let targets: BTreeSet<String> = g["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| {
            e["relation"] == "calls"
                && nodes
                    .iter()
                    .find(|n| n["id"] == e["source"])
                    .is_some_and(|n| n["qualname"] == "App.Use.Run")
        })
        .filter_map(|e| nodes.iter().find(|n| n["id"] == e["target"]))
        .filter(|n| n["qualname"] == "App.Ext.Twice")
        .map(|n| n["source_location"].as_str().unwrap_or("").to_string())
        .collect();
    assert!(targets.iter().any(|at| at.starts_with("L4")), "object overload: {targets:?}");
    assert!(!targets.iter().any(|at| at.starts_with("L3")), "long overload: {targets:?}");
}

#[test]
fn csharp_static_constraints_params_and_null_overloads() {
    let dir = project("cs-more-overloads", &[(
        "A.cs",
        "namespace App {\npublic class Log {\npublic static int Write(int n) { return 1; }\npublic int Write(long n) { return 2; }\npublic int Write(params int[] all) { return 1; }\npublic int Write(int first, params int[] rest) { return 2; }\npublic int Show(object o) { return 1; }\npublic int Show(string s) { return 2; }\n}\npublic class Pick {\npublic int Take<T>(T x) where T : struct { return 1; }\npublic int Take(object x) { return 2; }\n}\npublic class Use {\npublic int Instance(Log l) { return l.Write(1); }\npublic int Static() { return Log.Write(1); }\npublic int String(Pick p) { return p.Take(\"s\"); }\npublic int Number(Pick p) { return p.Take(1); }\npublic int Expanded(Log l) { return l.Write(1, 2); }\npublic int Null(Log l) { return l.Show(null); }\n}\n}\n",
    )]);
    let (g, _) = build_graph(&BuildOptions::new(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let nodes = g["nodes"].as_array().unwrap();
    let targets = |from: &str, name: &str| -> BTreeSet<String> {
        g["links"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| {
                e["relation"] == "calls"
                    && nodes
                        .iter()
                        .find(|n| n["id"] == e["source"])
                        .is_some_and(|n| n["qualname"] == from)
            })
            .filter_map(|e| nodes.iter().find(|n| n["id"] == e["target"]))
            .filter(|n| n["qualname"] == name)
            .map(|n| n["source_location"].as_str().unwrap_or("").to_string())
            .collect()
    };
    for (from, name, line) in [
        ("App.Use.Instance", "App.Log.Write", "L4"),
        ("App.Use.Static", "App.Log.Write", "L3"),
        ("App.Use.String", "App.Pick.Take", "L12"),
        ("App.Use.Number", "App.Pick.Take", "L11"),
        ("App.Use.Expanded", "App.Log.Write", "L6"),
        ("App.Use.Null", "App.Log.Show", "L8"),
    ] {
        assert_eq!(targets(from, name), BTreeSet::from([line.to_string()]), "{from}");
    }
}

#[test]
fn csharp_inferred_generic_results() {
    let got = quals("cs-inferred-generic-results", &[(
        "A.cs",
        "using System.Collections.Generic;\nnamespace App { public class Item { public void Go() {} } public class Other { public void Go() {} } public static class U { public static T Id<T>(T x) { return x; } public static T First<T>(IEnumerable<T> xs) { return default(T); } public static T Head<T>(T[] xs) { return xs[0]; } } public class Use { public void Run(List<Item> items, Item[] array) { U.Id(new Item()).Go(); U.First(items).Go(); U.Head(array).Go(); } } }\n",
    )]);
    has(&got, &[("App.Use.Run", "calls", "App.Item.Go")]);
    lacks(&got, &[("App.Use.Run", "calls", "App.Other.Go")]);
}

#[test]
fn csharp_declared_imported_and_enclosing_extension_order() {
    let got = quals("cs-extension-order", &[(
        "A.cs",
        "namespace N1 { public static class D { public static void F(this int i) {} public static void G(this int i) {} } }\npublic static class C { public static void F(this int i) {} public static void G(this int i) {} public static void H(this int i) {} }\nnamespace N2 { using N1; public static class E { public static void F(this int i) {} } public class Use { public void Run() { 1.F(); } public void Run2() { 2.G(); } public void Run3() { 3.H(); } } }\n",
    )]);
    has(
        &got,
        &[
            ("N2.Use.Run", "calls", "N2.E.F"),
            ("N2.Use.Run2", "calls", "N1.D.G"),
            ("N2.Use.Run3", "calls", "C.H"),
        ],
    );
    lacks(
        &got,
        &[
            ("N2.Use.Run", "calls", "N1.D.F"),
            ("N2.Use.Run", "calls", "C.F"),
            ("N2.Use.Run2", "calls", "C.G"),
        ],
    );
}

#[test]
fn csharp_deconstruction_element_types() {
    let got = quals("cs-deconstruction-elements", &[(
        "A.cs",
        "namespace App { public class Item { public void Go() {} } public class Thing { public void Go() {} } public class Other { public void Go() {} } public class Pair { public void Deconstruct(out Item a, out Thing b) { a = null; b = null; } } public class Use { public void Literal(Item p) { var (a, b) = (p, 1); a.Go(); } public void Method(Pair p) { var (a, b) = p; a.Go(); } public void Declared(Pair p) { (Item a, Thing b) = p; b.Go(); } public void Tuple((Item, Thing) t) { var (a, b) = t; b.Go(); } } }\n",
    )]);
    has(
        &got,
        &[
            ("App.Use.Literal", "calls", "App.Item.Go"),
            ("App.Use.Method", "calls", "App.Item.Go"),
            ("App.Use.Declared", "calls", "App.Thing.Go"),
            ("App.Use.Tuple", "calls", "App.Thing.Go"),
        ],
    );
    lacks(
        &got,
        &[
            ("App.Use.Literal", "calls", "App.Other.Go"),
            ("App.Use.Method", "calls", "App.Thing.Go"),
            ("App.Use.Declared", "calls", "App.Item.Go"),
            ("App.Use.Tuple", "calls", "App.Item.Go"),
        ],
    );
}

#[test]
fn csharp_deconstruction_nested_declared_and_assigned() {
    // Roslyn's Binder_Deconstruct.cs: a nested deconstruction calls the
    // Deconstruct of the part too; a written type is the local's; a bare
    // name in the list is assigned, not declared
    let got = quals("cs-deconstruction-nested", &[(
        "A.cs",
        "namespace App { public class Inner { public void Deconstruct(out int x, out int y) { x = 0; y = 0; } } public class Decoy { public void Deconstruct(out int x, out int y) { x = 0; y = 0; } } public class Outer { public void Deconstruct(out int a, out Inner b) { a = 0; b = null; } } public class Base { public void Go() { } } public class Derived : Base { public new void Go() { } } public class Use { public int Count; public int Nested(Outer o) { var (a, (b, c)) = o; return a + b + c; } public void Declared(Derived d) { (Base a, int n) = (d, 1); a.Go(); } public void Mixed(Outer o) { (Count, var b) = o; } } }\n",
    )]);
    has(
        &got,
        &[
            ("App.Use.Nested", "calls", "App.Outer.Deconstruct"),
            ("App.Use.Nested", "calls", "App.Inner.Deconstruct"),
            ("App.Use.Declared", "calls", "App.Base.Go"),
            ("App.Use.Mixed", "writes", "App.Use.Count"),
            ("App.Use.Mixed", "calls", "App.Outer.Deconstruct"),
        ],
    );
    lacks(
        &got,
        &[
            ("App.Use.Nested", "calls", "App.Decoy.Deconstruct"),
            ("App.Use.Declared", "calls", "App.Derived.Go"),
            ("App.Use.Mixed", "reads", "App.Use.Count"),
        ],
    );
}

#[test]
fn csharp_operators_of_the_declaring_type_instance_forms_and_tuples() {
    // Roslyn's Binder_Operators.cs: `a && b` takes `operator false` from the
    // type that declares the `&`; a C# 14 instance `operator +=` / `operator
    // ++` comes before the static operator; a tuple `==` is its elements';
    // `x is _` names a type `_` the project declares
    let got = quals("cs-operators-binder", &[(
        "A.cs",
        "namespace App\n{\n    public class B\n    {\n        public static B operator &(B x, B y) { return x; }\n        public static bool operator true(B x) { return true; }\n        public static bool operator false(B x) { return false; }\n        public static B operator +(B a, B b) { return a; }\n        public static B operator ++(B a) { return a; }\n    }\n    public class D : B\n    {\n        public static bool operator true(D x) { return true; }\n        public static bool operator false(D x) { return false; }\n        public void operator +=(D b) { }\n        public void operator ++() { }\n    }\n    public class Id\n    {\n        public static bool operator ==(Id a, Id b) { return true; }\n        public static bool operator !=(Id a, Id b) { return false; }\n    }\n    public class _ { }\n    public class C\n    {\n        public void And(D a, D b) { var r = a && b; }\n        public void Add(D a, D b) { a += b; }\n        public void Inc(D a) { a++; }\n        public void Plain(B a, B b) { a += b; a++; }\n        public bool Tuple(Id a, Id b) { return (a, 1) == (b, 1); }\n        public bool Under(object o) { return o is _; }\n    }\n}\n",
    )]);
    has(
        &got,
        &[
            ("App.C.And", "calls", "App.B.operator&"),
            ("App.C.And", "calls", "App.B.operator false"),
            ("App.C.Add", "calls", "App.D.operator+="),
            ("App.C.Inc", "calls", "App.D.operator++"),
            ("App.C.Plain", "calls", "App.B.operator+"),
            ("App.C.Plain", "calls", "App.B.operator++"),
            ("App.C.Tuple", "calls", "App.Id.operator=="),
            ("App.C.Under", "references", "App._"),
        ],
    );
    lacks(
        &got,
        &[
            ("App.C.And", "calls", "App.D.operator false"),
            ("App.C.Add", "calls", "App.B.operator+"),
            ("App.C.Inc", "calls", "App.B.operator++"),
        ],
    );
}

#[test]
fn csharp_extension_block_operators() {
    // Roslyn's BinaryOperatorExtensionOverloadResolution: an operator of an
    // `extension` block is asked when the operand types declare none, the
    // closest namespace first; the type's own operator comes before it
    let got = quals("cs-extension-operators", &[(
        "A.cs",
        "namespace App\n{\n    public class Vec { }\n    public class Own\n    {\n        public static Own operator +(Own a, Own b) { return a; }\n    }\n    public class Other { }\n    public static class OuterExt\n    {\n        extension(Vec)\n        {\n            public static Vec operator +(Vec a, Vec b) { return a; }\n        }\n        extension(Own)\n        {\n            public static Own operator +(Own a, Own b) { return b; }\n        }\n    }\n    public static class OtherExt\n    {\n        extension(Other)\n        {\n            public static Other operator +(Other a, Other b) { return a; }\n        }\n    }\n    public class C\n    {\n        public Vec M(Vec a, Vec b) { return a + b; }\n        public Own N(Own a, Own b) { return a + b; }\n    }\n}\n\nnamespace App.Inner\n{\n    public static class InnerExt\n    {\n        extension(Vec)\n        {\n            public static Vec operator +(Vec a, Vec b) { return b; }\n        }\n    }\n    public class D\n    {\n        public Vec M(Vec a, Vec b) { return a + b; }\n    }\n}\n",
    )]);
    has(
        &got,
        &[
            ("App.C.M", "calls", "App.OuterExt.operator+"),
            ("App.C.N", "calls", "App.Own.operator+"),
            ("App.Inner.D.M", "calls", "App.Inner.InnerExt.operator+"),
        ],
    );
    lacks(
        &got,
        &[
            ("App.C.M", "calls", "App.OtherExt.operator+"),
            ("App.Inner.D.M", "calls", "App.OuterExt.operator+"),
        ],
    );
}

#[test]
fn csharp_deconstruction_of_this_and_of_a_tuple_literals_element() {
    // `var (x, y) = this;` takes the object apart; a nested list against a
    // tuple literal takes apart the element it stands against
    let got = quals("cs-deconstruction-this-literal", &[(
        "A.cs",
        "namespace App\n{\n    public class Item { public void Go() { } }\n    public class Inner { public void Deconstruct(out int x, out int y) { x = 0; y = 0; } }\n    public class Decoy { public void Deconstruct(out Item a, out int b) { a = null; b = 0; } }\n    public class P\n    {\n        public void Deconstruct(out Item a, out int b) { a = null; b = 0; }\n        public void Run()\n        {\n            var (x, y) = this;\n            x.Go();\n        }\n        public int Literal(Inner o)\n        {\n            int a;\n            (a, (var b, var c)) = (1, o);\n            return a + b + c;\n        }\n    }\n}\n",
    )]);
    has(
        &got,
        &[
            ("App.P.Run", "calls", "App.P.Deconstruct"),
            ("App.P.Run", "calls", "App.Item.Go"),
            ("App.P.Literal", "calls", "App.Inner.Deconstruct"),
        ],
    );
    lacks(
        &got,
        &[
            ("App.P.Run", "calls", "App.Decoy.Deconstruct"),
            ("App.P.Literal", "calls", "App.Decoy.Deconstruct"),
        ],
    );
}

#[test]
fn csharp_deconstruction_conversions_targets_and_expression_values() {
    // Roslyn's Binder_Deconstruct.cs and Binder_Operators.cs: typed elements
    // convert; a visible field named `_` is not a discard; nested foreach
    // elements retain their tuple types; a deconstruction expression yields
    // its left-hand tuple; instance compound operators need a variable.
    let got = quals("cs-deconstruction-conversions-values", &[(
        "A.cs",
        "namespace App\n{\n    public class Item { public void Go() { } }\n    public class Target { public void Go() { } public static implicit operator Target(Item i) { return new Target(); } }\n    public class Other { public static implicit operator Target(Other o) { return null; } }\n    public class Thing { public void Go() { } }\n    public class Decoy { public void Deconstruct(out Item a, out Thing b) { a = null; b = null; } }\n    public class Pair { public void Deconstruct(out Item a, out Thing b) { a = null; b = null; } }\n    public class P { public void Deconstruct(out Item a, out int b) { a = null; b = 0; } }\n    public class Base { public void Go() { } }\n    public class Derived : Base { public new void Go() { } }\n    public class D { public void Deconstruct(out Derived a, out int b) { a = null; b = 0; } }\n    public class Vec { public static Vec operator +(Vec a, Vec b) { return a; } public void operator +=(Vec b) { } }\n    public class Holder { public Vec Field; public Vec Prop { get; set; } }\n    public class Use\n    {\n        public Item _;\n        public void Conversion(P p) { (Target t, int n) = p; t.Go(); }\n        public void Underscore(P p) { (_, var b) = p; }\n        public void Nested((int, Pair)[] xs) { foreach (var (n, (i, t)) in xs) { t.Go(); } }\n        public void Expression(D p) { Base x; int n; var t = ((x, n) = p); t.Item1.Go(); }\n        public void OnField(Holder h, Vec b) { h.Field += b; }\n        public void OnProperty(Holder h, Vec b) { h.Prop += b; }\n    }\n}\n",
    )]);
    has(
        &got,
        &[
            ("App.Use.Conversion", "calls", "App.P.Deconstruct"),
            ("App.Use.Conversion", "calls", "App.Target.operator Target"),
            ("App.Use.Conversion", "calls", "App.Target.Go"),
            ("App.Use.Underscore", "writes", "App.Use._"),
            ("App.Use.Nested", "calls", "App.Pair.Deconstruct"),
            ("App.Use.Nested", "calls", "App.Thing.Go"),
            ("App.Use.Expression", "calls", "App.Base.Go"),
            ("App.Use.OnField", "calls", "App.Vec.operator+="),
            ("App.Use.OnProperty", "calls", "App.Vec.operator+"),
        ],
    );
    lacks(
        &got,
        &[
            ("App.Use.Conversion", "calls", "App.Other.operator Target"),
            ("App.Use.Underscore", "reads", "App.Use._"),
            ("App.Use.Nested", "calls", "App.Decoy.Deconstruct"),
            ("App.Use.Expression", "calls", "App.Derived.Go"),
            ("App.Use.OnField", "calls", "App.Vec.operator+"),
            ("App.Use.OnProperty", "calls", "App.Vec.operator+="),
        ],
    );
}

#[test]
fn csharp_extension_operator_when_the_types_own_does_not_apply() {
    // Roslyn's BinaryOperatorOverloadResolution: extensions are asked
    // whenever the type's own operators leave no best candidate
    let got = quals("cs-extension-operator-inapplicable", &[(
        "A.cs",
        "namespace App\n{\n    public class Vec\n    {\n        public static Vec operator +(Vec a, int n) { return a; }\n    }\n    public static class VecExt\n    {\n        extension(Vec)\n        {\n            public static Vec operator +(Vec a, Vec b) { return a; }\n            public static Vec operator -(Vec a) { return a; }\n        }\n    }\n    public class C\n    {\n        public Vec M(Vec a, Vec b) { return a + b; }\n        public Vec N(Vec a) { return a + 1; }\n        public Vec U(Vec a) { return -a; }\n    }\n}\n",
    )]);
    has(
        &got,
        &[
            ("App.C.M", "calls", "App.VecExt.operator+"),
            ("App.C.N", "calls", "App.Vec.operator+"),
            ("App.C.U", "calls", "App.VecExt.operator-"),
        ],
    );
    lacks(&got, &[("App.C.M", "calls", "App.Vec.operator+")]);
}

#[test]
fn csharp_coalesce_and_conditional_take_the_common_type() {
    // the standard's 12.15 and 12.18: `a ?? b` / `c ? a : b` is of b's type
    // when only a converts to it (a base of a's type), else of a's
    let got = quals("cs-coalesce-common-type", &[(
        "A.cs",
        "namespace App\n{\n    public class Base { public int Go() { return 1; } }\n    public class Derived : Base { public new int Go() { return 2; } }\n    public class C\n    {\n        public int First(Base a, Derived b) { var p = a ?? b; return p.Go(); }\n        public int Second(Derived a, Base b) { var p = a ?? b; return p.Go(); }\n        public int Same(Derived a, Derived b) { var p = a ?? b; return p.Go(); }\n        public int Cond(bool c, Derived a, Base b) { var p = c ? a : b; return p.Go(); }\n    }\n}\n",
    )]);
    has(
        &got,
        &[
            ("App.C.First", "calls", "App.Base.Go"),
            ("App.C.Second", "calls", "App.Base.Go"),
            ("App.C.Same", "calls", "App.Derived.Go"),
            ("App.C.Cond", "calls", "App.Base.Go"),
        ],
    );
    lacks(
        &got,
        &[
            ("App.C.First", "calls", "App.Derived.Go"),
            ("App.C.Second", "calls", "App.Derived.Go"),
            ("App.C.Cond", "calls", "App.Derived.Go"),
        ],
    );
}

#[test]
fn csharp_property_reads_roslyn_found_missing() {
    // found by Roslyn on whole repositories (`oracle_csharp.py`): an
    // inherited `Value`, `x.M!`, a member of a call's result, a lambda
    // given to a constructor, `new() { … }` typed by its place, and the type
    // arguments a cast writes
    let got = quals("cs-property-reads", &[(
        "A.cs",
        "using System;\nusing System.Collections.Generic;\nusing System.Linq;\nnamespace App\n{\n    public class Opts { public string Colors { get; set; } }\n    public abstract class Result<T> { public T Value { get; } }\n    public sealed class Parsed<T> : Result<T> { }\n    public class Base { public string Content { get; set; } }\n    public class Response : Base { }\n    public class Settings { public string Help { get; set; } }\n    public class Parser { public Parser(Action<Settings> configure) { } }\n    public class Token { public string Text { get; } }\n    public class Xml { public Opts Read() => null; }\n    public class Use\n    {\n        public object Inherited(Parsed<object> p) { return p.Value; }\n        public string Take(string s) => s;\n        public string Forgiving(Response response) => Take(response.Content!);\n        public string Through(List<Token> tokens) { return tokens.Last().Text; }\n        public Parser Lambda(string help) { return new Parser(config => config.Help = help); }\n        public Response Make(Response r) => r;\n        public Response Arg() { return Make(new() { Content = \"x\" }); }\n        public Response Ret() { return new() { Content = \"x\" }; }\n        public object Inline(Result<object> result) { return ((Parsed<Opts>)(object)result).Value.Colors; }\n        public object Local(Result<object> result) { var p = (Parsed<Opts>)(object)result; return p.Value.Colors; }\n        public object Bang(Xml xml) { var output = xml.Read()!; return output.Colors; }\n    }\n}\n",
    )]);
    has(
        &got,
        &[
            ("App.Use.Inherited", "reads", "App.Result.Value"),
            ("App.Use.Forgiving", "reads", "App.Base.Content"),
            ("App.Use.Through", "reads", "App.Token.Text"),
            ("App.Use.Lambda", "writes", "App.Settings.Help"),
            ("App.Use.Arg", "writes", "App.Base.Content"),
            ("App.Use.Ret", "writes", "App.Base.Content"),
            ("App.Use.Inline", "reads", "App.Opts.Colors"),
            ("App.Use.Local", "reads", "App.Opts.Colors"),
            ("App.Use.Bang", "reads", "App.Opts.Colors"),
        ],
    );
    lacks(
        &got,
        &[
            ("App.Use.Forgiving", "writes", "App.Base.Content"),
            ("App.Use.Local", "uses", "App.Parsed"),
            ("App.Use.Inline", "uses", "App.Result"),
        ],
    );
}

#[test]
fn csharp_overloads_and_extensions_roslyn_contradicted() {
    // found by Roslyn on whole repositories: an override beside another
    // member of its name, an `object` argument against a class parameter, an
    // extension called as a static method, and extensions guessed by name
    // for a receiver or arguments they cannot take
    let got = quals("cs-overloads-roslyn", &[(
        "A.cs",
        "using System;\nusing System.Collections.Generic;\nusing System.Linq;\nusing System.Text;\nnamespace App\n{\n    public class Token\n    {\n        public override bool Equals(object obj) { var other = obj as Token; return Equals(other); }\n        public bool Equals(Token other) { return true; }\n        public bool Same(object obj) { return true; }\n        public bool Same(Token other) { return true; }\n    }\n    public class Name : Token\n    {\n        public bool Check(object obj) { return base.Same(obj); }\n    }\n    public static class Ext\n    {\n        public static string Delim<T>(this IEnumerable<T> source) { return Delim(source, null); }\n        public static string Delim<T>(this IEnumerable<T> source, string delimiter) { return \"\"; }\n        public static StringBuilder TrimEnd(this StringBuilder sb) { return sb; }\n        public static int Select(this Token t, Func<Token, int> f) { return 0; }\n    }\n    public class Use\n    {\n        public string Trim(string value) { return value.TrimEnd(); }\n        public int Sel(IEnumerable<string> xs) { return xs.Select(x => x.Length).Count(); }\n        public int Own(Token t) { return t.Select(x => 1); }\n    }\n}\n",
    )]);
    // (which overload is called is held by the conformance cases: a
    // qualified name does not tell overloads apart)
    has(
        &got,
        &[
            ("App.Use.Own", "calls", "App.Ext.Select"),
            ("App.Token.Equals", "calls", "App.Token.Equals"),
            ("App.Name.Check", "calls", "App.Token.Same"),
            ("App.Ext.Delim", "calls", "App.Ext.Delim"),
        ],
    );
    lacks(
        &got,
        &[("App.Use.Trim", "calls", "App.Ext.TrimEnd"), ("App.Use.Sel", "calls", "App.Ext.Select")],
    );
}

// What rust-analyzer's index of ripgrep and ureq found the source-built engine
// lacked against the published 0.5.81 (`benchmarks/oracle_scip.py`): each is a
// case of `benchmarks/conformance.py` (`found_by("compiler")`, after
// `macro-argument-sees-invocation-site`).
const RS_GLOB: &str = "pub struct Glob;\nimpl Glob {\n    pub fn new() -> Glob { Glob }\n    pub fn go(&self) -> u8 { 1 }\n}\n";
const RS_2021: &str = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";

#[test]
fn rust_edition_inherited_from_the_workspace() {
    let pkg = |n: &str| {
        format!("[package]\nname = \"{n}\"\nversion = \"0.1.0\"\nedition.workspace = true\n")
    };
    let (a, b, c) = (pkg("a"), pkg("b"), pkg("c"));
    let calls = call_ids("rs-edition-workspace", &[
        ("Cargo.toml", "[workspace]\nmembers = [\"a\", \"b\", \"c\"]\n\n[workspace.package]\nedition = \"2021\"  # all crates\n"),
        ("a/Cargo.toml", &a),
        ("a/src/lib.rs", "use b::Glob;\npub fn run() -> u8 { let g = Glob::new(); g.go() }\n"),
        ("b/Cargo.toml", &b),
        ("b/src/lib.rs", RS_GLOB),
        ("c/Cargo.toml", &c),
        ("c/src/lib.rs", RS_GLOB),
    ]);
    assert!(calls.contains(&("run()".into(), "b_src_lib_glob_new".into())), "{calls:?}");
    assert!(calls.contains(&("run()".into(), "b_src_lib_glob_go".into())), "{calls:?}");
    assert!(!calls.iter().any(|(_, t)| t.starts_with("c_src")), "{calls:?}");
}

#[test]
fn rust_2015_use_of_a_dependency_crate() {
    let pkg =
        |n: &str| format!("[package]\nname = \"{n}\"\nversion = \"0.1.0\"\nedition = \"2015\"\n");
    let (a, b, c) = (pkg("a"), pkg("b"), pkg("c"));
    let calls = call_ids(
        "rs-2015-dependency",
        &[
            ("Cargo.toml", "[workspace]\nmembers = [\"a\", \"b\", \"c\"]\n"),
            ("a/Cargo.toml", &a),
            (
                "a/src/lib.rs",
                "extern crate b;\nuse b::Glob;\npub fn run() -> u8 { Glob::new().go() }\n",
            ),
            ("b/Cargo.toml", &b),
            ("b/src/lib.rs", RS_GLOB),
            ("c/Cargo.toml", &c),
            ("c/src/lib.rs", RS_GLOB),
        ],
    );
    assert!(calls.contains(&("run()".into(), "b_src_lib_glob_new".into())), "{calls:?}");
    assert!(!calls.iter().any(|(_, t)| t.starts_with("c_src")), "{calls:?}");
}

#[test]
fn rust_parent_imports_of_a_test_module() {
    let body = |imports: &str| {
        format!(
            "pub struct Stepper;\nimpl Stepper {{ pub fn new() -> Stepper {{ Stepper }} pub fn next(&self) -> u8 {{ 1 }} }}\nfn helper() {{}}\n#[cfg(test)]\nmod tests {{\n    {imports}\n    fn m() {{ helper(); let s = Stepper::new(); s.next(); }}\n}}\n"
        )
    };
    for imports in ["use super::*;", "use super::{helper, Stepper};"] {
        let src = body(imports);
        let got = quals(
            "rs-super-imports",
            &[("Cargo.toml", RS_2021), ("src/lib.rs", "mod lines;\n"), ("src/lines.rs", &src)],
        );
        has(&got, &[("tests.m", "calls", "helper"), ("tests.m", "calls", "Stepper.new")]);
    }
}

#[test]
fn rust_variant_has_its_enums_visibility() {
    let got = quals("rs-variant-visibility", &[
        ("Cargo.toml", RS_2021),
        ("src/lib.rs", "mod low;\nmod defs;\n"),
        ("src/low.rs", "pub(crate) enum CaseMode { Smart, Sensitive }\n"),
        ("src/defs.rs", "use crate::low::CaseMode;\npub(crate) fn run() -> CaseMode { CaseMode::Smart }\nfn other() -> CaseMode { CaseMode::Sensitive }\n"),
    ]);
    has(&got, &[("other", "references", "CaseMode")]);
}

#[test]
fn rust_inline_modules_each_import_a_name() {
    let got = call_ids("rs-inline-imports", &[
        ("Cargo.toml", RS_2021),
        ("src/lib.rs", "mod error;\nmod other;\nmod strip;\n"),
        ("src/error.rs", "pub struct Error;\nimpl Error { pub fn new() -> Error { Error } }\n"),
        ("src/other.rs", "pub struct Error;\nimpl Error { pub fn new() -> Error { Error } }\n"),
        ("src/strip.rs", "use crate::other::Error;\npub fn strip() -> Error { Error::new() }\n#[cfg(test)]\nmod tests {\n    use crate::error::Error;\n    fn roundtrip() -> Error { Error::new() }\n}\n"),
    ]);
    assert!(got.contains(&("strip()".into(), "src_other_error_new".into())), "{got:?}");
    assert!(got.contains(&("roundtrip()".into(), "src_error_error_new".into())), "{got:?}");
    assert!(!got.contains(&("roundtrip()".into(), "src_other_error_new".into())), "{got:?}");
}

#[test]
fn rust_inherent_impl_below_a_trait_impl() {
    let got = quals("rs-inherent-below-trait", &[
        ("Cargo.toml", RS_2021),
        ("src/lib.rs", "pub mod walk;\npub mod run;\n"),
        ("src/walk.rs", "pub trait Named { fn name(&self) -> u8; }\npub struct WalkBuilder;\nimpl Named for WalkBuilder { fn name(&self) -> u8 { 0 } }\nimpl WalkBuilder {\n    pub fn new() -> WalkBuilder { WalkBuilder }\n    pub fn follow_links(&mut self, _y: bool) -> &mut WalkBuilder { self }\n}\n"),
        ("src/run.rs", "use crate::walk::WalkBuilder;\npub fn run() { let mut b = WalkBuilder::new(); b.follow_links(true); }\n"),
    ]);
    has(&got, &[("run", "calls", "WalkBuilder.new"), ("run", "calls", "WalkBuilder.follow_links")]);
}

#[test]
fn rust_private_item_of_a_parent_file_module() {
    let got = quals(
        "rs-private-parent-file",
        &[
            ("Cargo.toml", RS_2021),
            ("src/lib.rs", "mod flags;\n"),
            (
                "src/flags/mod.rs",
                "mod defs;\nstruct Flag;\nimpl Flag { fn name_long(&self) -> u8 { 1 } }\n",
            ),
            (
                "src/flags/defs.rs",
                "use super::Flag;\nfn check(flag: &Flag) -> u8 { flag.name_long() }\n",
            ),
        ],
    );
    has(&got, &[("check", "calls", "Flag.name_long")]);
}

#[test]
fn rust_prelude_trait_method_needs_no_use() {
    let got = quals("rs-prelude-trait", &[
        ("Cargo.toml", RS_2021),
        ("src/lib.rs", "mod error;\nmod walk;\n"),
        ("src/error.rs", "pub struct Error;\nimpl From<std::io::Error> for Error { fn from(_e: std::io::Error) -> Error { Error } }\n"),
        ("src/walk.rs", "use crate::error::Error;\npub fn wrap(e: std::io::Error) -> Error { Error::from(e) }\n"),
    ]);
    has(&got, &[("wrap", "calls", "Error.from")]);
}

#[test]
fn rust_trait_object_function_type() {
    let got = quals("rs-dyn-fn", &[
        ("Cargo.toml", RS_2021),
        ("src/lib.rs", "pub struct DirEntry;\npub enum WalkState { Continue }\npub struct Filter(Box<dyn Fn(&DirEntry) -> bool + Send + Sync + 'static>);\npub type Visitor<'s> = Box<dyn FnMut(&DirEntry) -> WalkState + Send + 's>;\n"),
    ]);
    has(&got, &[("Filter", "references", "DirEntry"), ("Visitor", "references", "WalkState")]);
}

#[test]
fn rust_module_path_beside_a_function() {
    let got = quals("rs-module-beside-fn", &[
        ("Cargo.toml", RS_2021),
        ("src/lib.rs", "mod agent;\nmod run;\npub use agent::Agent;\npub fn agent() -> Agent { Agent::new() }\n"),
        ("src/agent.rs", "pub struct Agent;\nimpl Agent { pub fn new() -> Agent { Agent } pub fn shutdown(self) {} }\n"),
        ("src/run.rs", "use crate::agent::Agent;\npub fn run() { Agent::new().shutdown(); }\n"),
    ]);
    has(&got, &[("run", "calls", "Agent.new"), ("run", "calls", "Agent.shutdown")]);
}

/// C#: `object` takes any argument (a reference conversion, or boxing): a
/// string or int parameter passed on picks the overload written with `object`
/// (restsharp's `new BodyParameter(body, contentType)`).
#[test]
fn csharp_an_argument_converts_to_object() {
    let got = call_ids("cs-to-object", &[(
        "a.cs",
        "namespace App\n{\n    public class Log\n    {\n        public int Put(string name, object value, int n) { return 1; }\n\n        public int Put(object value, int n) { return 2; }\n\n        public int Show(string s) { return 3; }\n\n        public int Show(object o) { return 4; }\n    }\n\n    public class Body\n    {\n        public Body(string name, object value, int n) { }\n\n        public Body(object value, int n) { }\n    }\n\n    public class C\n    {\n        public int Text(Log l, string s) { return l.Put(s, 1); }\n\n        public int Boxed(Log l, int n) { return l.Show(n); }\n\n        public Body Make(string s) { return new Body(s, 1); }\n    }\n}\n",
    )]);
    for (from, to) in
        [(".Text()", "a_log_put_2"), (".Boxed()", "a_log_show_2"), (".Make()", "a_body_body_2")]
    {
        assert!(got.contains(&(from.to_string(), to.to_string())), "{from} -> {to}: {got:#?}");
    }
    for (from, to) in
        [(".Text()", "a_log_put"), (".Boxed()", "a_log_show"), (".Make()", "a_body_body")]
    {
        assert!(!got.contains(&(from.to_string(), to.to_string())), "{from} -/-> {to}: {got:#?}");
    }
}

/// Rust: a build with no flags turns `default` on and, from it, the features
/// it lists; an item under `#[cfg(feature = …)]` of such a feature is there,
/// its `#[cfg(not(feature = …))]` twin is not, and a feature no default
/// reaches stays off.
#[test]
fn rust_default_features_are_on() {
    let lib = "#[cfg(feature = \"fast\")]\npub fn fast_on() -> u8 { 1 }\n#[cfg(not(feature = \"fast\"))]\npub fn fast_off() -> u8 { 2 }\n#[cfg(feature = \"slow\")]\npub fn slow_on() -> u8 { 3 }\n#[cfg(not(feature = \"slow\"))]\npub fn slow_off() -> u8 { 4 }\npub fn run() -> u8 { fast_on() + fast_off() + slow_on() + slow_off() }\n";
    let manifest = format!("{RS_2021}\n[features]\ndefault = [\"full\"] # what a plain build has\nfull = [\n    \"fast\",\n    \"dep:serde\",\n]\nfast = []\nslow = []\n");
    let got = quals("rs-default-features", &[("Cargo.toml", &manifest), ("src/lib.rs", lib)]);
    has(&got, &[("run", "calls", "fast_on"), ("run", "calls", "slow_off")]);
    for gone in ["fast_off", "slow_on"] {
        assert!(!got.iter().any(|(_, _, t)| t == gone), "{gone}: {got:#?}");
    }
}

/// Java: a variable of a primitive type takes the overload of its own type,
/// else the nearest widening (`int` to `long` before `float` and `double`),
/// never `boolean` or a boxed type; a boxed `Integer` is a `Number` (JLS
/// 15.12.2: phase 1 before boxing). gson's `JsonWriter.value`.
#[test]
fn java_a_primitive_variable_takes_the_nearest_overload() {
    let got = call_ids("java-primitive-overloads", &[
        ("W.java", "class W {\n  W value(String s) { return this; }\n  W value(boolean b) { return this; }\n  W value(Boolean b) { return this; }\n  W value(float f) { return this; }\n  W value(double d) { return this; }\n  W value(long l) { return this; }\n  W value(Number n) { return this; }\n}\n"),
        ("U.java", "class U {\n  void widens(W out) { int v = 3; out.value(v); }\n  void same(W out) { double v = 3.0; out.value(v); }\n  void flag(W out) { boolean v = true; out.value(v); }\n  void param(W out, long v) { out.value(v); }\n  void boxed(W out, Integer v) { out.value(v); }\n}\n"),
    ]);
    // the overloads in order: value (String), _2 boolean, _3 Boolean, _4 float,
    // _5 double, _6 long, _7 Number
    for (from, to) in [
        (".widens()", "w_w_value_6"),
        (".same()", "w_w_value_5"),
        (".flag()", "w_w_value_2"),
        (".param()", "w_w_value_6"),
        (".boxed()", "w_w_value_7"),
    ] {
        let picked: Vec<_> =
            got.iter().filter(|(f, t)| f == from && t.starts_with("w_w_value")).collect();
        assert_eq!(picked, [&(from.to_string(), to.to_string())], "{from}: {got:#?}");
    }
}

/// Java: a JDK method of one result type gives its argument that type
/// (`isPresent` a boolean, `length` an int), a `BigDecimal` is a `Number`;
/// a method of the project of the same name is never read so.
#[test]
fn java_a_library_result_takes_its_overload() {
    let got = call_ids("java-library-results", &[
        ("W.java", "class W {\n  W value(String s) { return this; }\n  W value(boolean b) { return this; }\n  W value(Boolean b) { return this; }\n  W value(float f) { return this; }\n  W value(double d) { return this; }\n  W value(long l) { return this; }\n  W value(Number n) { return this; }\n}\n"),
        ("Box.java", "class Box {\n  String size() { return \"\"; }\n}\n"),
        ("U.java", "import java.math.BigDecimal;\nimport java.util.Optional;\nclass U {\n  void flag(W out, Optional<String> o) { out.value(o.isPresent()); }\n  void length(W out, String s) { out.value(s.length()); }\n  void decimal(W out, BigDecimal d) { out.value(d); }\n  void own(W out, Box b) { out.value(b.size()); }\n}\n"),
    ]);
    for (from, to) in
        [(".flag()", "w_w_value_2"), (".length()", "w_w_value_6"), (".decimal()", "w_w_value_7")]
    {
        let picked: Vec<_> =
            got.iter().filter(|(f, t)| f == from && t.starts_with("w_w_value")).collect();
        assert_eq!(picked, [&(from.to_string(), to.to_string())], "{from}: {got:#?}");
    }
    // `Box.size()` is the project's: its result is no JDK `int`
    assert!(!got.contains(&(".own()".to_string(), "w_w_value_6".to_string())), "{got:#?}");
}

/// Java: a floating literal is a `double` (`f` a `float`, an integer with `L`
/// a `long`), a JDK constant or static method has its type (`Double.NaN`,
/// `String.valueOf`, `Double.valueOf` a `Double`, so a `Number`), and a JDK
/// method on a receiver written as a JDK type gives its result
/// (`OptionalLong.orElse` a `long`, `AtomicBoolean.get` a `boolean`).
#[test]
fn java_typed_literals_and_jdk_values_take_their_overload() {
    let got = call_ids("java-typed-literals", &[
        ("W.java", "class W {\n  W value(String s) { return this; }\n  W value(boolean b) { return this; }\n  W value(Boolean b) { return this; }\n  W value(float f) { return this; }\n  W value(double d) { return this; }\n  W value(long l) { return this; }\n  W value(Number n) { return this; }\n}\n"),
        ("U.java", "import java.util.OptionalLong;\nimport java.util.concurrent.atomic.AtomicBoolean;\nclass U {\n  void d(W out) { out.value(123.4); }\n  void f(W out) { out.value(1.0f); }\n  void l(W out) { out.value(5L); }\n  void nan(W out) { out.value(Double.NaN); }\n  void text(W out) { out.value(String.valueOf(3)); }\n  void boxed(W out) { out.value(Double.valueOf(1)); }\n  void opt(W out, OptionalLong o) { out.value(o.orElse(0)); }\n  void flag(W out, AtomicBoolean a) { out.value(a.get()); }\n}\n"),
    ]);
    for (from, to) in [
        (".d()", "w_w_value_5"),
        (".f()", "w_w_value_4"),
        (".l()", "w_w_value_6"),
        (".nan()", "w_w_value_5"),
        (".text()", "w_w_value"),
        (".boxed()", "w_w_value_7"),
        (".opt()", "w_w_value_6"),
        (".flag()", "w_w_value_2"),
    ] {
        let picked: Vec<_> =
            got.iter().filter(|(f, t)| f == from && t.starts_with("w_w_value")).collect();
        assert_eq!(picked, [&(from.to_string(), to.to_string())], "{from}: {got:#?}");
    }
}

/// Java: a JDK generic's member gives its written type argument
/// (`Map<K, String>.get` a `String`, `Map.Entry<String, Elem>.getValue` an
/// `Elem`, `Iterator<?>.next` an `Object`), an element of a primitive array is
/// the primitive, a project method gives the type it writes (`Number`), and
/// another JDK class's static method no type of the project.
#[test]
fn java_generic_members_and_written_results_take_their_overload() {
    let got = call_ids("java-generic-results", &[
        ("Elem.java", "class Elem {\n  Number getAsNumber() { return 1; }\n}\n"),
        ("G.java", "class G {\n  String toJson(Object o) { return \"\"; }\n  String toJson(Elem e) { return \"\"; }\n  void push(Object o) {}\n  void push(int i) {}\n  void value(String s) {}\n  void value(long l) {}\n  void value(Number n) {}\n  void value(boolean b) {}\n}\n"),
        ("U.java", "import java.util.Calendar;\nimport java.util.Iterator;\nimport java.util.Map;\nclass U<K> {\n  private Map<K, String> names;\n  void factory(G g) { g.toJson(Calendar.getInstance()); }\n  void array(G g, int[] xs) { g.toJson(xs); }\n  void element(G g, long[] vs) { g.value(vs[0]); }\n  void lookup(G g, K k) { g.value(names.get(k)); }\n  void entry(G g, Map.Entry<String, Elem> e) { g.push(e.getValue()); }\n  void next(G g, Iterator<?> it) { g.push(it.next()); }\n  void number(G g, Elem p) { g.value(p.getAsNumber()); }\n}\n"),
    ]);
    for (from, prefix, to) in [
        (".factory()", "g_g_tojson", "g_g_tojson"),
        (".array()", "g_g_tojson", "g_g_tojson"),
        (".element()", "g_g_value", "g_g_value_2"),
        (".lookup()", "g_g_value", "g_g_value"),
        (".entry()", "g_g_push", "g_g_push"),
        (".next()", "g_g_push", "g_g_push"),
        (".number()", "g_g_value", "g_g_value_3"),
    ] {
        let picked: Vec<_> =
            got.iter().filter(|(f, t)| f == from && t.starts_with(prefix)).collect();
        assert_eq!(picked, [&(from.to_string(), to.to_string())], "{from}: {got:#?}");
    }
}

/// Java: a JDK type is a value of its supertypes and of no other JDK type
/// (`getClass()` a `Class`, so a `Type`; a `StringReader` a `Reader`), a
/// `String` method gives a `String`, `-1` is a literal, and `null` takes the
/// most specific reference parameter.
#[test]
fn java_jdk_supertypes_and_null_take_their_overload() {
    let got = call_ids("java-jdk-supertypes", &[
        ("Elem.java", "class Elem {}\n"),
        ("G.java", "import java.io.Reader;\nimport java.lang.reflect.Type;\nclass G {\n  String toJson(Object src, Type t) { return \"\"; }\n  void toJson(Object src, Appendable w) {}\n  String toJson(Object src) { return \"\"; }\n  String toJson(Elem e) { return \"\"; }\n  Object fromJson(String json) { return null; }\n  Object fromJson(Reader in) { return null; }\n  void value(String s) {}\n  void value(boolean b) {}\n  void value(long l) {}\n}\n"),
        ("U.java", "import java.io.StringReader;\nimport java.io.StringWriter;\nclass U {\n  void cls(G g, Object o) { g.toJson(o, o.getClass()); }\n  void writer(G g, Object o, StringWriter w) { g.toJson(o, w); }\n  void reader(G g, String s) { g.fromJson(new StringReader(s)); }\n  void lower(G g, String s) { g.value(s.toLowerCase()); }\n  void signed(G g) { g.value(-1); }\n  void none(G g) { g.toJson(null); }\n}\n"),
    ]);
    for (from, prefix, to) in [
        (".cls()", "g_g_tojson", "g_g_tojson"),
        (".writer()", "g_g_tojson", "g_g_tojson_2"),
        (".reader()", "g_g_fromjson", "g_g_fromjson_2"),
        (".lower()", "g_g_value", "g_g_value"),
        (".signed()", "g_g_value", "g_g_value_3"),
        (".none()", "g_g_tojson", "g_g_tojson_4"),
    ] {
        let picked: Vec<_> =
            got.iter().filter(|(f, t)| f == from && t.starts_with(prefix)).collect();
        assert_eq!(picked, [&(from.to_string(), to.to_string())], "{from}: {got:#?}");
    }
}

/// Java: a written call the project's one method of the name cannot take (two
/// arguments, three parameters), in a class with a library's base, is the
/// library's overload: no edge; a call it can take keeps its edge.
#[test]
fn java_a_call_the_arguments_rule_out_is_the_library_base_s() {
    let got = call_ids("java-library-overload", &[
        ("Base.java", "import io.quarkus.hibernate.orm.panache.PanacheRepositoryBase;\nabstract class Base<E> implements PanacheRepositoryBase<E, Long> {}\n"),
        ("Repo.java", "import java.util.List;\nclass Repo extends Base<String> {\n  long count(List<String> a, List<String> b, List<String> c) { return 0; }\n  boolean exists(String slug) { return count(\"upper(slug)\", slug) > 0; }\n  long total(List<String> a) { return count(a, a, a); }\n}\n"),
    ]);
    let to_count = |from: &str| got.iter().any(|(f, t)| f == from && t == "repo_repo_count");
    assert!(to_count(".total()"), "{got:#?}");
    assert!(!to_count(".exists()"), "{got:#?}");
}

/// Java: a lambda fits a functional interface whose one method takes as many
/// parameters and gives what its body can; a call as the body fits both a
/// void and a value method, and the value one is the more specific.
#[test]
fn java_a_lambda_s_shape_takes_its_overload() {
    let got = call_ids("java-lambda-shape", &[
        ("Work.java", "interface Work<T> {\n  T run();\n}\n"),
        ("Each.java", "interface Each {\n  void take(String s);\n}\n"),
        ("Db.java", "import java.util.function.Supplier;\nclass Db {\n  void transaction(Runnable r) {}\n  <T> T transaction(Work<T> w) { return null; }\n  void loop(Each e) {}\n  void loop(Supplier<String> s) {}\n  String find() { return \"\"; }\n}\n"),
        ("U.java", "class U {\n  Object value(Db db) { return db.transaction(() -> db.find()); }\n  void plain(Db db) { db.transaction(() -> { db.find(); }); }\n  void each(Db db) { db.loop(s -> db.find()); }\n  void gives(Db db) { db.loop(() -> { return \"x\"; }); }\n}\n"),
    ]);
    for (from, prefix, to) in [
        (".value()", "db_db_transaction", "db_db_transaction_2"),
        (".plain()", "db_db_transaction", "db_db_transaction"),
        (".each()", "db_db_loop", "db_db_loop"),
        (".gives()", "db_db_loop", "db_db_loop_2"),
    ] {
        let picked: Vec<_> =
            got.iter().filter(|(f, t)| f == from && t.starts_with(prefix)).collect();
        assert_eq!(picked, [&(from.to_string(), to.to_string())], "{from}: {got:#?}");
    }
}

/// Java scopes (JLS 6.3): a local holds from its declaration to the end of
/// its block, a `for` variable in its loop, an enhanced `for` variable in the
/// body only (not the expression iterated), an exception parameter in its
/// catch block, a resource in the try block; elsewhere the name is the
/// field's.
#[test]
fn java_locals_hold_in_their_block_from_their_declaration() {
    let got = call_ids("java-local-scopes", &[
        ("Repo.java", "class Repo implements AutoCloseable {\n  int find() { return 1; }\n  Repo[] all() { return null; }\n  public void close() {}\n}\n"),
        ("Other.java", "class Other {\n  int find() { return 2; }\n  Repo[] all() { return null; }\n}\n"),
        ("Err.java", "class Err extends Exception {\n  int find() { return 3; }\n}\n"),
        ("A.java", "class A {\n  Other f = new Other();\n  void before() { f.find(); Repo f = new Repo(); }\n  void block() { { Repo f = new Repo(); } f.find(); }\n  void loop() { for (Repo f = new Repo(); false;) {} f.find(); }\n  void each() { for (Repo f : f.all()) {} }\n  void thrower() throws Err {}\n  void caught() { try { thrower(); } catch (Err f) { f.find(); } }\n  void resource() { try (Repo f = new Repo()) {} catch (RuntimeException x) { f.find(); } }\n}\n"),
    ]);
    for (from, to) in [
        (".before()", "other_other_find"),
        (".block()", "other_other_find"),
        (".loop()", "other_other_find"),
        (".each()", "other_other_all"),
        (".caught()", "err_err_find"),
        (".resource()", "other_other_find"),
    ] {
        assert!(got.contains(&(from.to_string(), to.to_string())), "{from} -> {to}: {got:#?}");
    }
    for (from, to) in [(".before()", "repo_repo_find"), (".each()", "repo_repo_all")] {
        assert!(!got.contains(&(from.to_string(), to.to_string())), "{from} -> {to}: {got:#?}");
    }
}

/// Java pattern variables (JLS 6.3.1): where the match is true — the `if`
/// branch, the `?:` branch, the case rule — and, negated, the `else` branch
/// or after an `if` that has none; in the other branch the name is the
/// field's.
#[test]
fn java_pattern_variables_hold_where_the_match_is_true() {
    let got = call_ids("java-pattern-scopes", &[
        ("Item.java", "class Item {\n  int go() { return 1; }\n}\n"),
        ("Other.java", "class Other {\n  int go() { return 2; }\n}\n"),
        ("U.java", "class U {\n  Other s;\n  int branch(Object o) { if (o instanceof Item s) { return 0; } else { return s.go(); } }\n  int cond(Object o) { return o instanceof Item s ? 0 : s.go(); }\n  int label(Object o) { return switch (o) { case Item s -> s.go(); default -> 0; }; }\n  int negated(Object o) { if (!(o instanceof Item s)) { return 0; } return s.go(); }\n}\n"),
    ]);
    for (from, to) in [
        (".branch()", "other_other_go"),
        (".cond()", "other_other_go"),
        (".label()", "item_item_go"),
        (".negated()", "item_item_go"),
    ] {
        assert!(got.contains(&(from.to_string(), to.to_string())), "{from} -> {to}: {got:#?}");
    }
    assert!(!got.contains(&(".label()".to_string(), "other_other_go".to_string())), "{got:#?}");
}

/// Java: `xs[i]` is an element of the array (`Item[] xs`, `Item xs[]`), and a
/// `var` is the type of the creation or the value it is given.
#[test]
fn java_arrays_and_var_give_their_types() {
    let got = call_ids("java-arrays-var", &[
        ("Item.java", "import java.util.ArrayList;\nclass Item implements AutoCloseable {\n  int label() { return 1; }\n  public void close() {}\n}\n"),
        ("U.java", "import java.util.ArrayList;\nclass U {\n  Item open() { return null; }\n  int param(Item[] xs) { return xs[0].label(); }\n  int brackets(int i) { Item r[] = new Item[2]; return r[i].label(); }\n  int created() { var xs = new ArrayList<Item>(); return xs.get(0).label(); }\n  int resource() throws Exception { try (var r = open()) { return r.label(); } }\n}\n"),
    ]);
    for from in [".param()", ".brackets()", ".created()", ".resource()"] {
        assert!(
            got.contains(&(from.to_string(), "item_item_label".to_string())),
            "{from}: {got:#?}"
        );
    }
}

/// Java: a subclass inherits no `private` member of its base (JLS 8.2) and an
/// implementing class no `static` method of an interface (JLS 8.4.8): a bare
/// name in a class nested in another is then the outer class's.
#[test]
fn java_private_and_interface_static_members_are_not_inherited() {
    let got = call_ids("java-not-inherited", &[
        ("Base.java", "class Base {\n  private int size() { return 1; }\n}\n"),
        ("Maker.java", "interface Maker {\n  static int make() { return 2; }\n}\n"),
        ("A.java", "class A {\n  int size() { return 3; }\n  int make() { return 4; }\n  class Inner extends Base implements Maker {\n    int run() { return size() + make(); }\n  }\n}\n"),
    ]);
    for to in ["a_a_size", "a_a_make"] {
        assert!(got.contains(&(".run()".to_string(), to.to_string())), "{to}: {got:#?}");
    }
    for to in ["base_base_size", "maker_maker_make"] {
        assert!(!got.contains(&(".run()".to_string(), to.to_string())), "{to}: {got:#?}");
    }
}

/// Java lambdas (JLS 15.27.3): an untyped parameter is the parameter of the
/// target's one abstract method — a declared local's type (a JDK
/// `Function<A, R>` gives `A`), a method's result for a `return`, the
/// parameter of the call it is passed to — and hides a field of its name.
#[test]
fn java_a_lambda_parameter_is_its_target_s() {
    let got = call_ids("java-lambda-target", &[
        ("Item.java", "class Item {\n  int label() { return 1; }\n}\n"),
        ("Other.java", "class Other {\n  int label() { return 2; }\n}\n"),
        ("Fn.java", "interface Fn {\n  int apply(Item i);\n}\n"),
        ("U.java", "import java.util.function.Function;\nclass U {\n  Other i;\n  int take(Fn f) { return 0; }\n  int declared() { Fn f = i -> i.label(); return 0; }\n  int jdk() { Function<Item, Integer> g = i -> i.label(); return 0; }\n  Fn returned() { return i -> i.label(); }\n  int passed() { return take(i -> i.label()); }\n}\n"),
    ]);
    for from in ["f()", "g()", ".returned()", ".passed()"] {
        assert!(
            got.contains(&(from.to_string(), "item_item_label".to_string())),
            "{from}: {got:#?}"
        );
        assert!(
            !got.contains(&(from.to_string(), "other_other_label".to_string())),
            "{from}: {got:#?}"
        );
    }
}

/// Java inheritance (JLS 8.4.8, 15.12.1): of two interfaces' default methods
/// the subinterface's is the one; a base's private method is no overload of
/// a subclass's; `Outer.super.m()` is the superclass of the class named, and
/// `super.f.m()` a member of what the base's field holds.
#[test]
fn java_supers_defaults_and_private_overloads() {
    let got = call_ids("java-supers", &[
        ("I.java", "interface I {\n  default String name() { return \"i\"; }\n}\n"),
        ("J.java", "interface J extends I {\n  default String name() { return \"j\"; }\n}\n"),
        ("C.java", "class C implements I, J {}\n"),
        ("Repo.java", "class Repo {\n  int find() { return 1; }\n}\n"),
        ("Other.java", "class Other {\n  int find() { return 2; }\n}\n"),
        ("Sup.java", "class Sup {\n  Repo repo = new Repo();\n  int foo() { return 1; }\n  private static int two(int i) { return i; }\n}\n"),
        ("Sub.java", "class Sub extends Sup {\n  Other repo = new Other();\n  int foo() { return 2; }\n  static long two(long j) { return j; }\n  String named(C c) { return c.name(); }\n  long overload() { return two(3); }\n  int field() { return super.repo.find(); }\n  class In {\n    int outer() { return Sub.super.foo(); }\n  }\n}\n"),
    ]);
    for (from, to) in [
        (".named()", "j_j_name"),
        (".overload()", "sub_sub_two"),
        (".field()", "repo_repo_find"),
        (".outer()", "sup_sup_foo"),
    ] {
        assert!(got.contains(&(from.to_string(), to.to_string())), "{from} -> {to}: {got:#?}");
    }
    for (from, to) in [
        (".named()", "i_i_name"),
        (".overload()", "sup_sup_two"),
        (".field()", "other_other_find"),
        (".outer()", "sub_sub_foo"),
    ] {
        assert!(!got.contains(&(from.to_string(), to.to_string())), "{from} -> {to}: {got:#?}");
    }
}

/// Java: an enum constant's arguments pick its enum's constructor (JLS
/// 8.9.1), and a multi-catch parameter has the members of what its
/// alternatives share (JLS 14.20).
#[test]
fn java_enum_constants_and_multi_catch() {
    let got = call_ids("java-enum-catch", &[
        ("Level.java", "enum Level {\n  LOW(1),\n  HIGH(\"x\");\n  Level(int n) {}\n  Level(String s) {}\n}\n"),
        ("Base.java", "class Base extends Exception {\n  int find() { return 3; }\n}\n"),
        ("ErrA.java", "class ErrA extends Base {}\n"),
        ("ErrB.java", "class ErrB extends Base {}\n"),
        ("A.java", "class A {\n  void thrower() throws ErrA, ErrB {}\n  int run() { try { thrower(); } catch (ErrA | ErrB e) { return e.find(); } return 0; }\n}\n"),
    ]);
    for (from, to) in [
        ("LOW", "level_level_level"),
        ("HIGH", "level_level_level_2"),
        (".run()", "base_base_find"),
    ] {
        assert!(got.contains(&(from.to_string(), to.to_string())), "{from} -> {to}: {got:#?}");
    }
    assert!(!got.contains(&("LOW".to_string(), "level_level_level_2".to_string())), "{got:#?}");
}

#[test]
fn java_resources_records_and_local_classes() {
    let got = edges("java-res-rec", &[
        ("Repo.java", "class Repo implements AutoCloseable {\n  int find() { return 1; }\n  public void close() {}\n}\n"),
        ("Other.java", "class Other {\n  int seek() { return 2; }\n}\n"),
        ("Holder.java", "record Holder(Repo repo) {}\n"),
        ("Pair.java", "record Pair(Repo left, Other right) {\n  int go() { return left.find(); }\n}\n"),
        ("A.java", "class A {\n  final Repo res = new Repo();\n  int closes() throws Exception { try (res) { return 1; } }\n  int matches(Object o) { if (o instanceof Holder(var r)) { return r.find(); } return 0; }\n  int accessor(Pair p) { return p.right().seek(); }\n  int local() {\n    int n = new Repo().find();\n    class Repo { int mine() { return 5; } }\n    return n + new Repo().mine();\n  }\n}\n"),
    ]);
    has(
        &got,
        &[
            (".closes()", "reads", "res"),
            (".matches()", "calls", ".find()"),
            (".go()", "calls", ".find()"),
            (".accessor()", "calls", ".seek()"),
            (".local()", "calls", ".find()"),
            (".local()", "calls", ".mine()"),
        ],
    );
}

#[test]
fn java_ternaries_casts_bounds_and_permits() {
    let got = edges("java-cast-bound", &[
        ("Item.java", "class Item {\n  int size() { return 1; }\n}\n"),
        ("Alpha.java", "interface Alpha {\n  int alpha();\n}\n"),
        ("Beta.java", "interface Beta {\n  int beta();\n}\n"),
        ("C.java", "class C {\n  int fromClass() { return 1; }\n}\n"),
        ("I.java", "interface I {\n  int fromInterface();\n}\n"),
        ("Circle.java", "final class Circle implements Shape {}\n"),
        ("Shape.java", "sealed interface Shape permits Circle {}\n"),
        ("Host.java", "class Host {\n  int either(boolean c, Item a, Item b) { return (c ? a : b).size(); }\n  int both(Object o) { return ((Alpha & Beta) o).beta(); }\n  <T extends C & I> int bounded(T t) { return t.fromInterface() + t.fromClass(); }\n}\n"),
    ]);
    has(
        &got,
        &[
            (".either()", "calls", ".size()"),
            (".both()", "calls", ".beta()"),
            (".bounded()", "calls", ".fromInterface()"),
            (".bounded()", "calls", ".fromClass()"),
            ("Shape", "references", "Circle"),
        ],
    );
}

#[test]
fn java_qualified_names_and_anonymous_creations() {
    let got = call_ids("java-qualified", &[
        ("lib/Consts.java", "package lib;\npublic class Consts {\n  public static final Item MAIN = new Item();\n}\n"),
        ("lib/Item.java", "package lib;\npublic class Item {\n  public int go() { return 1; }\n}\n"),
        ("app/Tool.java", "package app;\npublic class Tool {\n  public int use() { return 2; }\n}\n"),
        ("app/Outer.java", "package app;\npublic class Outer {\n  public static Tool Inner = new Tool();\n  public static class Inner {\n    public static int use() { return 1; }\n  }\n  public class Member {\n    int size() { return 1; }\n  }\n}\n"),
        ("app/Member.java", "package app;\npublic class Member {}\n"),
        ("app/U.java", "package app;\npublic class U {\n  int packaged() { return lib.Consts.MAIN.go(); }\n  int field() { return Outer.Inner.use(); }\n  int inner(Outer outer) { Outer.Member m = outer.new Member(); return m.size(); }\n  void anonymous() { new Object() { void hi() {} }.hi(); }\n}\n"),
    ]);
    for (from, to) in [
        (".packaged()", "lib_item_item_go"),
        (".field()", "app_tool_tool_use"),
        (".inner()", "app_outer_outer_member"),
        (".anonymous()", "app_u_u_anonymous_object_hi"),
    ] {
        assert!(got.contains(&(from.to_string(), to.to_string())), "{from} -> {to}: {got:#?}");
    }
    for (from, to) in [(".field()", "app_outer_outer_inner_use"), (".inner()", "app_member_member")]
    {
        assert!(!got.contains(&(from.to_string(), to.to_string())), "{from} -> {to}: {got:#?}");
    }
}

#[test]
fn java_a_field_a_local_class_inherits_hides_a_local() {
    let got = edges("java-inherited-field", &[
        ("Base.java", "class Base {\n  protected int size;\n}\n"),
        ("U.java", "class U {\n  int size;\n  int go() {\n    int size = 5;\n    Base b = new Base() {\n      int twice() { return size * 2; }\n    };\n    Runnable r = new Runnable() {\n      public void run() { System.out.println(size); }\n    };\n    return size;\n  }\n}\n"),
    ]);
    // (`size` is Base's: U's own field is no member of the anonymous class,
    // and a local the other anonymous class captures stays the local)
    has(&got, &[(".twice()", "reads", "size")]);
    assert!(!got.iter().any(|(s, r, _)| s == ".run()" && r == "reads"), "{got:#?}");
    assert!(!got.iter().any(|(s, r, _)| s == ".go()" && r == "reads"), "{got:#?}");
}

#[test]
fn java_an_anonymous_class_is_no_name_of_its_own() {
    let got = edges(
        "java-anon-name",
        &[
            ("Base.java", "class Base {}\n"),
            (
                "T.java",
                "class T {\n  void m() {\n    Class<?> c = new Base() {}.getClass();\n  }\n}\n",
            ),
        ],
    );
    // (`getClass()` is Object's: no edge to the anonymous class)
    assert!(!got.iter().any(|(s, r, _)| s == ".m()" && r == "references"), "{got:#?}");
}

#[test]
fn java_variable_arity_phases_unboxing_and_a_method_named_like_its_class() {
    let got = call_ids(
        "java-overload-phases",
        &[(
            "app/U.java",
            "class Base {}\nclass Sub extends Base {}\nclass U {\n  int f(Base... a) { return 1; }\n  int f(Sub... a) { return 2; }\n  int m(Object o) { return 1; }\n  int m(Object... os) { return 2; }\n  static void g(long n) {}\n  static void g(double o) {}\n  int U() { return 0; }\n  int h(Object o) { return 1; }\n  int h(Object... os) { return 2; }\n  int run(Sub s, Sub t, Integer boxed, String x) {\n    g(boxed);\n    h(x);\n    new U();\n    return f(s, t) + m(null) + U();\n  }\n}\n",
        )],
    );
    let run = |t: &str| got.contains(&(".run()".to_string(), t.to_string()));
    // the element type that is the subtype; `null` for the array of a
    // variable arity method (phase 1); a fixed arity method before an
    // expanded one; the nearest widening after unboxing (`long`)
    for t in ["app_u_u_f_2", "app_u_u_m_2", "app_u_u_h", "app_u_u_g", "app_u_u_u", "app_u_u"] {
        assert!(run(t), "{t}: {got:#?}");
    }
    for t in ["app_u_u_f", "app_u_u_m", "app_u_u_h_2", "app_u_u_g_2"] {
        assert!(!run(t), "{t}: {got:#?}");
    }
    // `new U()` calls no method named U
    assert_eq!(got.iter().filter(|(_, t)| t == "app_u_u_u").count(), 1, "{got:#?}");
}

#[test]
fn python_bindings_and_the_special_methods_the_language_calls() {
    let got = call_ids(
        "py-protocols",
        &[(
            "a.py",
            "class Repo:\n    def find(self):\n        return 1\n\n\nclass Other:\n    def find(self):\n        return 2\n\n\nclass Money:\n    def __add__(self, o):\n        return self\n\n    def __iadd__(self, o):\n        return self\n\n    def __contains__(self, x):\n        return True\n\n    def __getitem__(self, i):\n        return self\n\n    def __iter__(self):\n        return iter(())\n\n    def __call__(self):\n        return self\n\n\nclass Plain:\n    pass\n\n\nclass Back:\n    def __radd__(self, o):\n        return self\n\n\nclass Manager:\n    def __enter__(self) -> Repo:\n        return Repo()\n\n    def __exit__(self, *a):\n        return False\n\n    def find(self):\n        return 3\n\n\nitem = Other()\n\n\ndef helper():\n    return 0\n\n\ndef ops(m: Money, n: Money, p: Plain, b: Back):\n    m + n\n    m += n\n    1 in m\n    m[0]\n    m()\n    p + b\n    for x in m:\n        pass\n\n\ndef binds(rs: list[Repo], v):\n    if (h := Repo()):\n        h.find()\n    [item.find() for item in rs]\n    item.find()\n    with Manager() as r:\n        r.find()\n    match v:\n        case [helper]:\n            helper()\n",
        )],
    );
    let has = |s: &str, t: &str| got.contains(&(s.to_string(), t.to_string()));
    for t in [
        "a_money_add",
        "a_money_iadd",
        "a_money_contains",
        "a_money_getitem",
        "a_money_call",
        "a_back_radd",
        "a_money_iter",
    ] {
        assert!(has("ops()", t), "{t}: {got:#?}");
    }
    // `m += n` takes `__iadd__`, never `__add__` twice over; Plain has no
    // `__add__`, so `p + b` is Back's `__radd__`
    for t in ["a_repo_find", "a_other_find"] {
        assert!(has("binds()", t), "{t}: {got:#?}");
    }
    // (`with … as r` is `__enter__`'s Repo, never the manager's own find;
    // a captured `helper` is a local, no call of the module's function)
    assert!(!has("binds()", "a_manager_find"), "{got:#?}");
    assert!(!has("binds()", "a_helper"), "{got:#?}");
}

#[test]
fn python_results_of_await_iteration_subscription_and_unpacking() {
    let got = call_ids(
        "py-results",
        &[(
            "a.py",
            "from typing import AsyncIterator, Iterator\n\n\nclass Repo:\n    def find(self):\n        return 1\n\n\nclass Other:\n    def find(self):\n        return 2\n\n\nclass Box:\n    def __iter__(self) -> Iterator[Repo]:\n        return iter([])\n\n    def __getitem__(self, i: int) -> Repo:\n        return Repo()\n\n    def __add__(self, o: 'Box') -> Repo:\n        return Repo()\n\n\nasync def load() -> Repo:\n    return Repo()\n\n\nasync def f1():\n    r = await load()\n    r.find()\n\n\ndef f2(b: Box):\n    for x in b:\n        x.find()\n\n\ndef f3(b: Box):\n    b[0].find()\n\n\ndef f4(b: Box):\n    (b + b).find()\n\n\ndef f5(rs: list[Repo]):\n    for i, y in enumerate(rs):\n        y.find()\n\n\ndef f6(rs: list[Repo]):\n    for z in rs[1:]:\n        z.find()\n\n\ndef f7():\n    a, _ = Repo(), Other()\n    a.find()\n\n\ndef f8(rs: list[Repo]):\n    first, *rest = rs\n    first.find()\n\n\nasync def f9(it: AsyncIterator[Repo]):\n    async for w in it:\n        w.find()\n",
        )],
    );
    // (`await`, `__iter__`, `__getitem__`, `__add__`, `enumerate`, a slice,
    // a tuple of values, a starred target, `async for`: each a Repo)
    for f in ["f1()", "f2()", "f3()", "f4()", "f5()", "f6()", "f7()", "f8()", "f9()"] {
        assert!(got.contains(&(f.to_string(), "a_repo_find".to_string())), "{f}: {got:#?}");
        assert!(!got.contains(&(f.to_string(), "a_other_find".to_string())), "{f}: {got:#?}");
    }
}

fn id_edges(name: &str, files: &[(&str, &str)]) -> BTreeSet<(String, String, String)> {
    let dir = project(name, files);
    let (g, _) = build_graph(&BuildOptions::new(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    g["links"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["source"].as_str().unwrap().to_string(),
                e["relation"].as_str().unwrap().to_string(),
                e["target"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

#[test]
fn python_a_class_body_and_a_def_header_are_read_where_they_are_written() {
    let got = id_edges(
        "py-class-scope",
        &[(
            "a.py",
            "from typing import Generic, TypeVar\n\nT = TypeVar(\"T\")\n\nLIMIT = 10\n\n\ndef deco(f):\n    return f\n\n\ndef helper():\n    return [1]\n\n\ndef tag():\n    return 1\n\n\nclass Item:\n    pass\n\n\nclass Stack(Generic[T]):\n    def push(self, x):\n        return x\n\n\nclass Other:\n    def push(self, x):\n        return x\n\n\nclass Shop:\n    LIMIT = 1\n\n    class Item:\n        pass\n\n    def deco(f):\n        return f\n\n    def helper():\n        return [2]\n\n    def tag():\n        return 2\n\n    @deco\n    def add(self, x: Item, n=LIMIT) -> Item:\n        return x\n\n    first = [x for x in helper()]\n    later = [tag() for _ in range(2)]\n    key = lambda self: tag()\n\n\nclass Sub(Stack[int]):\n    pass\n\n\ntype Items = list[Item]\n\n\ndef run():\n    s = Stack[int]()\n    return s.push(1)\n\n\ndef make(size=helper()):\n    return lambda size=helper(): size\n",
        )],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    // (a method's decorator, annotations and defaults: the class body's)
    for want in [
        e("a_shop_add", "references", "a_shop_deco"),
        e("a_shop_add", "references", "a_shop_item"),
        e("a_shop_add", "reads", "a_shop_limit"),
        // (a comprehension's first iterable is the class body's, its element
        // and a lambda's body are not)
        e("a_shop", "calls", "a_shop_helper"),
        e("a_shop", "calls", "a_tag"),
        // (a class subscripted by its name is the class)
        e("a_sub", "inherits", "a_stack"),
        e("a_run", "calls", "a_stack"),
        e("a_run", "calls", "a_stack_push"),
        // (a `type` statement is a definition of its own uses)
        e("a_items", "references", "a_item"),
        // (defaults, a lambda's too, are read outside the function)
        e("a_make", "calls", "a_helper"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("a_shop_add", "references", "a_deco"),
        e("a_shop_add", "references", "a_item"),
        e("a_shop_add", "reads", "a_limit"),
        e("a_shop", "calls", "a_helper"),
        e("a_shop", "calls", "a_shop_tag"),
        e("a_run", "calls", "a_other_push"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

#[test]
fn python_names_the_language_binds_by_its_own_rules() {
    let got = id_edges(
        "py-binding-rules",
        &[
            ("pkg/__init__.py", "def f():\n    return 1\n"),
            ("pkg.py", "def f():\n    return 2\n"),
            ("pkg/m.py", "counter = 0\n"),
            ("shapes.py", "class Circle:\n    pass\n"),
            ("consts.py", "LIMIT = 10\n"),
            (
                "a.py",
                "import consts\nimport pkg\nimport pkg.m\nimport shapes\n\n\ndef helper():\n    return 1\n\n\nclass Repo:\n    def find(self):\n        return 1\n\n\nclass Other:\n    def find(self):\n        return 2\n\n\nclass Meta(type):\n    def create(cls):\n        return cls()\n\n\nclass A:\n    def m(self):\n        return 1\n\n\nclass B(A):\n    pass\n\n\nclass C(A):\n    def m(self):\n        return 2\n\n\nclass D(B, C, metaclass=Meta):\n    def __hide(self):\n        return 1\n\n    def go(self):\n        return __class__.__hide(self)\n\n\nclass E(D):\n    def __hide(self):\n        return 2\n\n\nclass Holder:\n    __match_args__ = (\"repo\", \"other\")\n\n    def __init__(self, repo: Repo, other: Other):\n        self.repo = repo\n        self.other = other\n\n\ndef run(x: \"Repo\", h: Holder, v):\n    pkg.m.counter = 5\n    pkg.f()\n    D().m()\n    D.create()\n    helper(helper=1)\n    match v:\n        case consts.LIMIT:\n            pass\n        case shapes.Circle():\n            pass\n    match h:\n        case Holder(a, b):\n            a.find()\n\n\ndef outer():\n    def helper():\n        return 2\n\n    def middle():\n        global helper\n\n        def inner():\n            return helper()\n\n        return inner\n\n    return middle\n",
            ),
        ],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        // (a string annotation names the class)
        e("a_run", "references", "a_repo"),
        // (a module variable written through its module)
        e("a_run", "writes", "pkg_m_counter"),
        // (a package before a module of its name)
        e("a_run", "calls", "pkg_init_f"),
        // (the C3 order: D, B, C, A)
        e("a_run", "calls", "a_c_m"),
        // (a metaclass's method is an attribute of the class)
        e("a_run", "calls", "a_meta_create"),
        // (a dotted value pattern reads, a dotted class pattern names)
        e("a_run", "reads", "consts_limit"),
        e("a_run", "references", "shapes_circle"),
        // (a positional capture is the attribute `__match_args__` lists)
        e("a_run", "calls", "a_repo_find"),
        // (`__class__` is the class being defined)
        e("a_d_go", "calls", "a_d_hide"),
        // (a `global` in the scope around makes the name the module's)
        e("a_outer_middle_inner", "calls", "a_helper"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("a_run", "calls", "pkg_f"),
        e("a_run", "calls", "a_a_m"),
        e("a_run", "calls", "a_other_find"),
        e("a_run", "indirect_call", "a_helper"),
        e("a_outer_middle_inner", "calls", "a_outer_helper"),
        e("a_d_hide", "dispatches_to", "a_e_hide"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

#[test]
fn typescript_module_paths_the_compiler_resolves() {
    let got = id_edges(
        "ts-module-paths",
        &[
            (
                "lib/index.ts",
                r##"export function h(): number {
  return 2
}
"##,
            ),
            (
                "lib/package.json",
                r##"{"name":"lib","main":"./src/entry.ts"}
"##,
            ),
            (
                "lib/src/entry.ts",
                r##"export function h(): number {
  return 1
}
"##,
            ),
            (
                "other/repo.ts",
                r##"export class Repo {
  find(): number {
    return 2
  }
}
"##,
            ),
            (
                "other/util.ts",
                r##"export function f(): number {
  return 2
}
"##,
            ),
            (
                "other/v.ts",
                r##"export function v(): number {
  return 2
}
"##,
            ),
            (
                "package.json",
                r##"{"name":"app","imports":{"#internal/*":"./src/internal/*.ts"}}
"##,
            ),
            (
                "src/a/special/util.ts",
                r##"export function g(): number {
  return 1
}
"##,
            ),
            (
                "src/b/util.ts",
                r##"export function g(): number {
  return 2
}
"##,
            ),
            (
                "src/internal/util.ts",
                r##"export function f(): number {
  return 1
}
"##,
            ),
            (
                "src/m.mts",
                r##"export function k(): number {
  return 1
}
"##,
            ),
            (
                "src/m.ts",
                r##"export function k(): number {
  return 2
}
"##,
            ),
            (
                "src/repo.ts",
                r##"export class Repo {
  find(): number {
    return 1
  }
}
"##,
            ),
            (
                "src/run.ts",
                r##"import { f } from '#internal/util'
import { g } from '@lib/special/util'
import { h } from '../lib'
import { k } from './m.mjs'
import { v } from 'virtual'

export function run(r: import('./repo').Repo): number {
  return f() + g() + h() + k() + v() + r.find()
}
"##,
            ),
            (
                "src/types.d.ts",
                r##"declare module 'virtual' {
  export function v(): number
}
"##,
            ),
            (
                "tsconfig.base.json",
                r##"{"compilerOptions":{"paths":{"@lib/*":["./src/a/*"],"@lib/special/*":["./src/b/*"]}}}
"##,
            ),
            (
                "tsconfig.json",
                r##"{"extends":"./tsconfig.base.json","compilerOptions":{"module":"ESNext"}}
"##,
            ),
        ],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        // (package.json `imports`, `#internal/*`)
        e("src_run_run", "calls", "src_internal_util_f"),
        // (the `paths` pattern of the longest prefix, in what tsconfig extends)
        e("src_run_run", "calls", "src_b_util_g"),
        // (a directory's package.json `main` before its index)
        e("src_run_run", "calls", "lib_src_entry_h"),
        // (`./m.mjs` is `m.mts`)
        e("src_run_run", "calls", "src_m_mts_k"),
        // (`declare module 'virtual'` before any file)
        e("src_run_run", "calls", "src_types_d_v"),
        // (`import('./repo').Repo` written as a type)
        e("src_run_run", "calls", "src_repo_repo_find"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("src_run_run", "calls", "other_util_f"),
        e("src_run_run", "calls", "src_a_special_util_g"),
        e("src_run_run", "calls", "lib_index_h"),
        e("src_run_run", "calls", "src_m_k"),
        e("src_run_run", "calls", "other_v_v"),
        e("src_run_run", "calls", "other_repo_repo_find"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

#[test]
fn typescript_declarations_the_binder_merges_and_scopes() {
    let got = id_edges(
        "ts-declarations",
        &[
            (
                "a.ts",
                r##"const rx = 1;

export class Base {
  constructor(n: number) {}
  find(): number {
    return 1;
  }
  set(): this {
    return this;
  }
}

export class Repo extends Base {
  constructor() {
    super(1);
  }
  static find(): number {
    return 2;
  }
  go(): void {}
}

export interface Repo {
  extra(): number;
}

export enum Kind {
  A = 4,
  B = A * 2,
}

export interface Shape {
  kind: Kind.A;
}

export namespace V {
  const rx = 2;
  export function f() {
    return rx;
  }
}

export type R = Repo;
export type Both = Base & { more: boolean };
export type Ctor = new () => Repo;

function helper(): number {
  return 1;
}

function y(): number {
  return 2;
}

export { helper as y };

export function run(x: R, ys: Repo[], b: Both, c: Ctor): number {
  for (const x of ys) {
    x.go();
  }
  x.extra();
  b.find();
  new c().go();
  y();
  return x.find() + Repo.find() + rx;
}

export function chain(r: Repo): void {
  r.set().go();
}

export function bound(this: Repo): void {
  this.go();
}
"##,
            ),
            (
                "b.ts",
                r##"import { y } from './a';

export function use(): number {
  return y() + shared.get() + d3.select();
}
"##,
            ),
            (
                "d3.d.ts",
                r##"declare namespace D3 {
  export interface Base {
    select(): number;
  }
}

declare var d3: D3.Base;
"##,
            ),
            (
                "store.ts",
                r##"export class Store {
  get(): number {
    return 1;
  }
}

declare global {
  var shared: Store;
}
"##,
            ),
        ],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        // (a `for … of` variable is the loop's: the body sees it)
        e("a_run", "calls", "a_repo_go"),
        // (an interface merges with the class of its name)
        e("a_run", "calls", "a_repo_extra"),
        // (an instance has no static member: the base's instance one)
        e("a_run", "calls", "a_base_find"),
        // (the class has its static one)
        e("a_run", "calls", "a_repo_find"),
        // (`export { helper as y }`: the file's own y stays its own)
        e("a_run", "calls", "a_y"),
        e("b_use", "calls", "a_helper"),
        // (`super(…)` is the base's constructor)
        e("a_repo_constructor", "calls", "a_base_constructor"),
        // (`set(): this` is what it is called on)
        e("a_chain", "calls", "a_repo_go"),
        // (`this: Repo`)
        e("a_bound", "calls", "a_repo_go"),
        // (an enum member's type is a use of the enum)
        e("a_shape", "references", "a_kind"),
        // (a namespace's own const)
        e("a_f", "reads", "a_rx_2"),
        e("a_run", "reads", "a_rx"),
        // (`declare global` and a script's `declare var`)
        e("b_use", "calls", "store_store_get"),
        e("b_use", "calls", "d3_d_base_select"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("a_f", "reads", "a_rx"),
        e("a_kind_b", "reads", "a_rx"),
        e("b_use", "calls", "a_y"),
        e("a_base_find", "dispatches_to", "a_repo_find"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

#[test]
fn typescript_narrowing_and_unions() {
    let got = id_edges(
        "ts-narrowing",
        &[(
            "a.ts",
            r##"export class Repo {
  repo = 1;
  find(): number { return 1; }
  swim(): number { return 1; }
}
export class Other {
  other = 2;
  find(): number { return 2; }
  fly(): number { return 2; }
}
export interface Named { name(): string }
export interface Aged { age(): number }
export function isRepo(x: Repo | Other): x is Repo {
  return x instanceof Repo;
}
export function assertRepo(x: unknown): asserts x is Repo {
  if (!(x instanceof Repo)) throw new Error();
}
export function isValid(x: Repo): boolean {
  return true;
}
export function both(x: Repo | Other): number {
  return x.find();
}
export function only(x: Repo | Other): number {
  return x.fly();
}
export function guarded(x: Repo | Other): number {
  if (x instanceof Repo) {
    return x.find();
  }
  return 0;
}
export function early(x: Repo | Other): number {
  if (!(x instanceof Other)) {
    return 0;
  }
  return x.fly() + x.find();
}
export function predicate(x: Repo | Other): number {
  if (isRepo(x)) {
    return x.swim();
  }
  return 0;
}
export function asserted(x: Repo | Other): number {
  assertRepo(x);
  return x.find();
}
export function plain(x: Repo): number {
  if (isValid(x)) {
    return x.find();
  }
  return 0;
}
export function reassigned(): number {
  let x: Repo | Other = new Other();
  x = new Repo();
  return x.find();
}
export function joined(p: Named & Aged): number {
  p.name();
  return p.age();
}
"##,
        )],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        // (a member of a union is each type's)
        e("a_both", "calls", "a_repo_find"),
        e("a_both", "calls", "a_other_find"),
        // (only the type that has it)
        e("a_only", "calls", "a_other_fly"),
        // (`instanceof` narrows the branch)
        e("a_guarded", "calls", "a_repo_find"),
        // (a negated test that returns narrows the rest of the block)
        e("a_early", "calls", "a_other_fly"),
        e("a_early", "calls", "a_other_find"),
        // (a type predicate `x is Repo`)
        e("a_predicate", "calls", "a_repo_swim"),
        // (an assertion function `asserts x is Repo`)
        e("a_asserted", "calls", "a_repo_find"),
        // (a call that is no predicate narrows nothing)
        e("a_plain", "calls", "a_repo_find"),
        // (an assignment narrows to what is assigned)
        e("a_reassigned", "calls", "a_repo_find"),
        // (an intersection has the members of both)
        e("a_joined", "calls", "a_named_name"),
        e("a_joined", "calls", "a_aged_age"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("a_guarded", "calls", "a_other_find"),
        e("a_early", "calls", "a_repo_find"),
        e("a_predicate", "calls", "a_other_find"),
        e("a_asserted", "calls", "a_other_find"),
        e("a_reassigned", "calls", "a_other_find"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

#[test]
fn typescript_structural_types() {
    let got = id_edges(
        "ts-structural",
        &[(
            "a.ts",
            r##"export class Repo {
  find(): number { return 1; }
}
export class Other {
  find(): number { return 2; }
}
export class Svc {
  repo: Repo = new Repo();
}
export interface Opts {
  repo?: Repo;
}
export interface Box<T> {
  contents: T;
}
export interface Dict {
  [key: string]: Repo;
}
export interface Maker {
  (n: number): Repo;
}
export interface Ctor {
  new (name: string): Repo;
}
export const handlers = { onTick() { return 1; } };
function* gen(): Generator<Repo> {
  yield new Repo();
}
export function color(value: string) {
  return function (target: any): any { return target; };
}
export function literal(): number {
  const o = { repo: new Repo(), other: new Other() };
  return o.repo.find();
}
export function spread(s: Svc): number {
  const o = { ...s, other: new Other() };
  return o.repo.find();
}
export const obj = {
  repo: new Repo(),
  run(): number {
    return this.repo.find();
  },
};
export function pattern({ repo }: Svc, { a: b }: { a: Repo; c: Other }): number {
  return repo.find() + b.find();
}
export function defaulted(r = new Repo()): number {
  return r.find();
}
export function optional(o: Opts, b: Box<Repo>): number {
  return o.repo!.find() + b.contents.find();
}
export function looked(r: Svc['repo'], d: Dict): number {
  return r.find() + d['x'].find();
}
export function keyed(r: Repo): number {
  return r["find"]();
}
export function queried(t: typeof handlers): number {
  return t.onTick();
}
export function iterated(): number {
  let n = 0;
  for (const r of gen()) {
    n += r.find();
  }
  return n;
}
export function signatures(m: Maker, c: Ctor): number {
  const r = new c("x");
  return m(1).find() + r.find();
}
export function iife(): number {
  return ((r) => r.find())(new Repo());
}
export function bounded<T extends Repo, U extends T>(u: U): number {
  return u.find();
}
export class Job {
  color(value: string): number { return 1; }
  @color("red")
  run(): number { return 1; }
}
export class U { u = 1; }
export class K { k = 1; }
export type Unwrap<T> = T extends Array<infer U> ? U : never;
export type Mapped = { [K in keyof Svc]: Repo };
export type Cfg = typeof handlers;
"##,
        )],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        // (an object literal's property, and through a spread)
        e("a_literal", "calls", "a_repo_find"),
        e("a_spread", "calls", "a_repo_find"),
        // (`this` in an object literal's method)
        e("a_run", "calls", "a_repo_find"),
        // (binding patterns of parameters)
        e("a_pattern", "calls", "a_repo_find"),
        // (a default value types the parameter)
        e("a_defaulted", "calls", "a_repo_find"),
        // (an interface's optional property, a generic interface's)
        e("a_optional", "calls", "a_repo_find"),
        // (an indexed access type, an index signature)
        e("a_looked", "calls", "a_repo_find"),
        // (`r["find"]()`)
        e("a_keyed", "calls", "a_repo_find"),
        // (`typeof` a value, as a type and as a use)
        e("a_queried", "calls", "a_ontick"),
        e("a_queried", "references", "a_handlers"),
        e("a_cfg", "references", "a_handlers"),
        // (a generator's element)
        e("a_iterated", "calls", "a_repo_find"),
        // (call and construct signatures)
        e("a_signatures", "calls", "a_repo_find"),
        // (an IIFE's parameter is its argument)
        e("a_iife", "calls", "a_repo_find"),
        // (a bound that is another type parameter)
        e("a_bounded", "calls", "a_repo_find"),
        // (a decorator factory is called, the module's, not the method)
        e("a_job_run", "calls", "a_color"),
        // (a mapped type's value and key source)
        e("a_mapped", "references", "a_repo"),
        e("a_mapped", "references", "a_svc"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("a_literal", "calls", "a_other_find"),
        e("a_spread", "calls", "a_other_find"),
        e("a_job_run", "calls", "a_job_color"),
        e("a_unwrap", "references", "a_u"),
        e("a_mapped", "references", "a_k"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

#[test]
fn typescript_aliases_contextual_types_and_inference() {
    let got = id_edges(
        "ts-inference",
        &[(
            "a.ts",
            r##"export class Repo {
  find(): number { return 1 }
}
export class Other {
  find(): number { return 2 }
}
type R = Repo
export function aliased(r: R): number { return r.find() }
type Box<T> = { item: T }
export function boxed(b: Box<Repo>): number { return b.item.find() }
type Bag = { [k: string]: Repo }
export function mapped(b: Bag): number { return b["x"].find() }
export function each(cb: (r: Repo) => void): void {}
export function callback(): void { each((r) => { r.find() }) }
export interface Handler { handle(r: Repo): number }
export const handler: Handler = { handle(r) { return r.find() } }
export function tupled(p: [Repo, Other]): number { return p[1].find() }
export const Maker = class { make(): Repo { return new Repo() } }
export function made(): number { return new Maker().make().find() }
function identity<T>(x: T): T { return x }
export function inferred(): number { return identity(new Repo()).find() }
function make<T>(): T { return {} as T }
export function explicit(): number { return make<Repo>().find() }
export function pick(x: string): Repo;
export function pick(x: string | number): Other;
export function pick(x: any): any { return x }
export function byString(): number { return pick("a").find() }
export function byBoth(v: string | number): number { return pick(v).find() }
"##,
        )],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        // (an alias of one type, of an object type with a type argument, a mapped type)
        e("a_aliased", "calls", "a_repo_find"),
        e("a_boxed", "calls", "a_repo_find"),
        e("a_mapped", "calls", "a_repo_find"),
        // (a callback's and an object literal method's parameters take their contextual types)
        e("a_callback", "calls", "a_repo_find"),
        e("a_handle", "calls", "a_repo_find"),
        // (a tuple's element by its index)
        e("a_tupled", "calls", "a_other_find"),
        // (a class expression bound to a name)
        e("a_made", "calls", "a_maker"),
        e("a_made", "calls", "a_maker_make"),
        e("a_made", "calls", "a_repo_find"),
        // (a generic call's result: inferred from the argument, or written)
        e("a_inferred", "calls", "a_repo_find"),
        e("a_explicit", "calls", "a_repo_find"),
        // (the first overload the arguments do not rule out)
        e("a_bystring", "calls", "a_repo_find"),
        e("a_byboth", "calls", "a_other_find"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("a_aliased", "calls", "a_other_find"),
        e("a_boxed", "calls", "a_other_find"),
        e("a_callback", "calls", "a_other_find"),
        e("a_handle", "calls", "a_other_find"),
        e("a_tupled", "calls", "a_repo_find"),
        e("a_made", "calls", "a_other_find"),
        e("a_inferred", "calls", "a_other_find"),
        e("a_explicit", "calls", "a_other_find"),
        e("a_bystring", "calls", "a_other_find"),
        e("a_byboth", "calls", "a_repo_find"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

#[test]
fn typescript_umd_global_namespace() {
    let got = id_edges(
        "ts-umd",
        &[
            (
                "lib.d.ts",
                r##"export declare function f(): number;

export as namespace Lib;
"##,
            ),
            (
                "other.ts",
                r##"export function f(): number {
  return 2
}
"##,
            ),
            (
                "script.ts",
                r##"function run(): number {
  return Lib.f()
}
"##,
            ),
        ],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    let want = e("script_run", "calls", "lib_d_f");
    assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    assert!(!got.contains(&e("script_run", "calls", "other_f")));
}

#[test]
fn java_names_of_two_kinds_case_labels_and_element_values() {
    let got = id_edges(
        "java-two-kinds",
        &[
            (
                "app/Color.java",
                r##"package app;

public enum Color {
    RED,
    BLUE
}
"##,
            ),
            (
                "app/Mode.java",
                r##"package app;

public enum Mode {
    FAST,
    SLOW
}
"##,
            ),
            (
                "app/Ann.java",
                r##"package app;

public @interface Ann {
    int value() default 0;
    Mode mode() default Mode.FAST;
}
"##,
            ),
            (
                "app/Host.java",
                r##"package app;

public class Host {
    static final int RED = 1;
    static final int MAX = 9;
    int size;

    int size() {
        return 1;
    }

    int run() {
        return size();
    }

    int get() {
        return size;
    }

    int pick(Color c) {
        switch (c) {
            case RED:
                return 1;
            default:
                return 0;
        }
    }

    @Ann(MAX)
    int g() {
        return 0;
    }
}
"##,
            ),
        ],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        e("app_host_host_run", "calls", "app_host_host_size"),
        e("app_host_host_get", "reads", "app_host_host_size_2"),
        e("app_host_host_pick", "reads", "app_color_color_red"),
        e("app_host_host_g", "reads", "app_host_host_max"),
        e("app_ann_ann_mode", "references", "app_mode_mode"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("app_host_host_get", "calls", "app_host_host_size"),
        e("app_host_host_pick", "reads", "app_host_host_red"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

/// Kotlin's operator conventions, delegates and smart casts (the sweep of
/// the specification: `conformance.py`'s Kotlin cases under `found_by("sweep")`)
#[test]
fn kotlin_operator_conventions_delegates_and_smart_casts() {
    let got = id_edges(
        "kotlin_operator_conventions",
        &[(
            "app/Ops.kt",
            r##"package app

class Box {
    operator fun plus(o: Box): Box = this
    operator fun compareTo(o: Box): Int = 0
    operator fun contains(o: Box): Boolean = true
    operator fun inc(): Box = this
    operator fun get(i: Int): Box = this
    operator fun set(i: Int, v: Box) {}
    operator fun iterator(): Walk = Walk()
    operator fun component1(): Box = this
    operator fun plusAssign(o: Box) {}
    fun find(): Int = 1
}

class Walk {
    operator fun hasNext(): Boolean = false
    operator fun next(): Box = Box()
}

class Slot {
    operator fun getValue(t: Any?, p: Any?): Box = Box()
}

class Other {
    fun find(): Int = 2
}

var total = Box()

class Holder {
    val x: Box by Slot()
}

fun ops(a: Box, b: Box) {
    a < b
    a in b
    a[0] = b
    a += b
    total++
    for (w in a) {}
    val (c) = a
}

fun narrow(x: Any): Int {
    if (x is Box) {
        return x.find()
    }
    if (x !is Other) return 0
    return x.find()
}

class Greeter {
    operator fun invoke(n: Int): Int = n
}

object Maker {
    operator fun invoke(n: Int): Int = n
}

fun inv(g: Greeter): Int {
    val h = Greeter()
    return g(1) + h(2) + Maker(3)
}
"##,
        )],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        e("app_ops_ops", "calls", "app_ops_box_compareto"),
        e("app_ops_ops", "calls", "app_ops_box_contains"),
        e("app_ops_ops", "calls", "app_ops_box_set"),
        e("app_ops_ops", "calls", "app_ops_box_plusassign"),
        e("app_ops_ops", "calls", "app_ops_box_inc"),
        e("app_ops_ops", "calls", "app_ops_box_iterator"),
        e("app_ops_ops", "calls", "app_ops_walk_hasnext"),
        e("app_ops_ops", "calls", "app_ops_walk_next"),
        e("app_ops_ops", "calls", "app_ops_box_component1"),
        e("app_ops_holder_x", "calls", "app_ops_slot_getvalue"),
        e("app_ops_narrow", "calls", "app_ops_box_find"),
        e("app_ops_narrow", "calls", "app_ops_other_find"),
        e("app_ops_inv", "calls", "app_ops_greeter_invoke"),
        e("app_ops_inv", "calls", "app_ops_maker_invoke"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    // (`a += b` is `plusAssign` where the type declares it, not `plus`)
    let never = e("app_ops_ops", "calls", "app_ops_box_plus");
    assert!(!got.contains(&never), "unexpected {never:?}");
}

#[test]
fn kotlin_labeled_this_and_super() {
    let got = id_edges(
        "kotlin_labeled_this",
        &[(
            "app/Lab.kt",
            r##"package app

open class Base {
    open fun greet(): Int = 0
}

class Item {
    fun ping(): Int = 1
}

class Cfg {
    fun ping(): Int = 3
}

class Host : Base() {
    fun ping(): Int = 2

    fun outer(): Int = Item().run { this@Host.ping() }

    fun plain(): Int = Item().run { this.ping() }

    inner class In {
        fun up(): Int = super@Host.greet()
    }
}

fun Item.ext(c: Cfg): Int = c.run { this@ext.ping() + this@run.ping() }
"##,
        )],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        e("app_lab_host_outer", "calls", "app_lab_host_ping"),
        e("app_lab_host_plain", "calls", "app_lab_item_ping"),
        e("app_lab_host_in_up", "calls", "app_lab_base_greet"),
        e("app_lab_ext", "calls", "app_lab_item_ping"),
        e("app_lab_ext", "calls", "app_lab_cfg_ping"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("app_lab_host_outer", "calls", "app_lab_item_ping"),
        e("app_lab_host_plain", "calls", "app_lab_host_ping"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

#[test]
fn kotlin_extension_receiver_is_this() {
    let got = id_edges(
        "kotlin_extension_receiver",
        &[(
            "app/Ext.kt",
            r##"package app

class Repo {
    fun find(): Int = 1
}

fun find(): Int = 2

fun f(): Int = 0

val Repo.first: Int
    get() = find()

fun Repo.twice(): Int = find() + find()

class Job {
    fun run(): Int = f()
}

fun Job.f(): Int = 1
"##,
        )],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        e("app_ext_first", "calls", "app_ext_repo_find"),
        e("app_ext_twice", "calls", "app_ext_repo_find"),
        e("app_ext_job_run", "calls", "app_ext_f_2"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("app_ext_twice", "calls", "app_ext_find"),
        e("app_ext_first", "calls", "app_ext_find"),
        e("app_ext_job_run", "calls", "app_ext_f"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

#[test]
fn kotlin_class_header_and_constructor_parameters() {
    let got = id_edges(
        "kotlin_class_header",
        &[(
            "app/Hd.kt",
            r##"package app

open class Base(val n: Int)

class Repo {
    fun find(): Int = 1
}

class Other {
    fun find(): Int = 2
}

val repo = Other()

fun make(): Int = 1

class Child(repo: Repo) : Base(make()) {
    val n2: Int = repo.find()

    fun make(): Int = 2

    fun run(): Int = repo.find()
}
"##,
        )],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        e("app_hd_child", "calls", "app_hd_make"),
        e("app_hd_child", "calls", "app_hd_repo_find"),
        e("app_hd_child_run", "calls", "app_hd_other_find"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("app_hd_child", "calls", "app_hd_child_make"),
        e("app_hd_child", "calls", "app_hd_other_find"),
        e("app_hd_child_run", "calls", "app_hd_repo_find"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

#[test]
fn kotlin_values_of_branches_and_scope_functions() {
    let got = id_edges(
        "kotlin_branch_values",
        &[(
            "app/Val.kt",
            r##"package app

interface Shape {
    fun area(): Int
}

class Left : Shape {
    override fun area(): Int = 1
}

class Right : Shape {
    override fun area(): Int = 2
}

class Repo {
    fun find(): Int = 1
}

class Fault : Exception() {
    fun describe(): Int = 1
}

fun make(): Repo = Repo()

fun pick(c: Boolean): Int = (if (c) Left() else Right()).area()

fun early(r: Repo?): Int {
    val x = r ?: return 0
    return x.find() + (r ?: make()).find()
}

fun guard(r: Repo): Int = r.takeIf { true }?.find() ?: r.let { it }.find()

fun fail(): Int {
    try {
        return 0
    } catch (e: Fault) {
        return e.describe()
    }
}
"##,
        )],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        e("app_val_pick", "calls", "app_val_shape_area"),
        e("app_val_early", "calls", "app_val_repo_find"),
        e("app_val_guard", "calls", "app_val_repo_find"),
        e("app_val_fail", "calls", "app_val_fault_describe"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("app_val_pick", "calls", "app_val_left_area"),
        e("app_val_pick", "calls", "app_val_right_area"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

/// Kotlin's loops, destructuring and the order of locals: `for` calls the
/// `iterator()` / `next()` the iterated type declares, `E.entries` is a
/// collection of E, `val (a, _) = p` is the data class's first property, and
/// a local `val` names the local only after its declaration.
#[test]
fn kotlin_loops_destructuring_and_local_order() {
    let got = id_edges(
        "kotlin_loops",
        &[(
            "app/Loop.kt",
            r##"package app

val count = 1

class Repo {
    fun find(): Int = 1
}

class Other {
    fun find(): Int = 2
}

class Cursor {
    operator fun hasNext(): Boolean = false
    operator fun next(): Repo = Repo()
}

class Bag {
    operator fun iterator(): Cursor = Cursor()
}

enum class Color {
    RED;

    fun label(): String = "r"
}

data class Both(val first: Repo, val second: Other)

fun walk(b: Bag) {
    for (r in b) {
        r.find()
    }
}

fun colors() {
    for (c in Color.entries) {
        c.label()
    }
}

fun split(p: Both): Int {
    val (a, _) = p
    return a.find()
}

fun later(): Int {
    val before = count
    val count = 2
    return before + count
}
"##,
        )],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        e("app_loop_walk", "calls", "app_loop_bag_iterator"),
        e("app_loop_walk", "calls", "app_loop_cursor_next"),
        e("app_loop_walk", "calls", "app_loop_repo_find"),
        e("app_loop_colors", "calls", "app_loop_color_label"),
        e("app_loop_split", "calls", "app_loop_repo_find"),
        e("app_loop_later", "reads", "app_loop_count"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("app_loop_walk", "calls", "app_loop_other_find"),
        e("app_loop_split", "calls", "app_loop_other_find"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

/// Kotlin's lambdas and accessors: a lambda's parameters (`it` included) are
/// those of the function type it is given as, one taken apart calls its
/// type's `componentN`, `it` in a nested lambda is the inner one's, a
/// setter's parameter and `field` are the property's type and hide outer
/// names, a property is typed by its getter or its delegate's `getValue`,
/// a `vararg` is an array of its type and `r.label` reads the extension
/// property written for r's type.
#[test]
fn kotlin_lambdas_accessors_and_extension_properties() {
    let got = id_edges(
        "kotlin_lambdas",
        &[
            (
                "app/Lam.kt",
                r##"package app

val field: Int = 5

class Repo {
    fun find(): Int = 1
    fun item(): Item = Item()
}

class Item {
    fun go(): Int = 1
}

class Other {
    fun find(): Int = 2
    fun go(): Int = 2
}

class Both(val a: Repo, val b: Other) {
    operator fun component1(): Repo = a
    operator fun component2(): Other = b
}

class Provider {
    operator fun getValue(thisRef: Any?, p: kotlin.reflect.KProperty<*>): Repo = Repo()
}

fun each(f: (Repo) -> Int): Int = f(Repo())

fun pair(p: Both, f: (Both) -> Int): Int = f(p)

fun typed(): Int {
    val f: (Repo) -> Int = { it.find() }
    return f(Repo())
}

fun passed(): Int = each { r -> r.find() }

fun apart(p: Both): Int = pair(p) { (x, _) -> x.find() }

fun nested(rs: List<Repo>): List<Int> = rs.map { it.item().let { it.go() } }

fun spread(vararg rs: Repo): Int = rs[0].find()

class Svc {
    val got get() = Repo()
    val lazy by Provider()

    var current: Repo = Repo()
        set(repo) {
            repo.find()
            field = repo
        }

    fun run(): Int = got.find() + lazy.find()
}
"##,
            ),
            ("app/Ext.kt", "package app\n\nval Repo.label: String get() = \"r\"\n\nval Other.label: String get() = \"o\"\n\nfun named(r: Repo): String = r.label\n"),
        ],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        e("app_lam_typed", "calls", "app_lam_repo_find"),
        e("app_lam_passed", "calls", "app_lam_repo_find"),
        e("app_lam_apart", "calls", "app_lam_repo_find"),
        e("app_lam_apart", "calls", "app_lam_both_component1"),
        e("app_lam_nested", "calls", "app_lam_item_go"),
        e("app_lam_spread", "calls", "app_lam_repo_find"),
        e("app_lam_svc_current", "calls", "app_lam_repo_find"),
        e("app_lam_svc_run", "calls", "app_lam_repo_find"),
        e("app_ext_named", "reads", "app_ext_label"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("app_lam_typed", "calls", "app_lam_other_find"),
        e("app_lam_passed", "calls", "app_lam_other_find"),
        e("app_lam_apart", "calls", "app_lam_both_component2"),
        e("app_lam_nested", "calls", "app_lam_other_go"),
        e("app_lam_svc_current", "reads", "app_lam_field"),
        e("app_lam_svc_current", "writes", "app_lam_field"),
        e("app_ext_named", "reads", "app_ext_label_2"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

/// Kotlin scopes: a base's private member is not inherited, a nested class
/// does not see the outer class's instance members, a member comes before
/// the companion's of its name, a local function is no name before it is
/// declared, and `when (val r = …)` declares r for the `when` only.
#[test]
fn kotlin_scopes_private_nested_companion_and_local() {
    let got = id_edges(
        "kotlin_scopes",
        &[(
            "app/Sc.kt",
            r##"package app

fun hidden(): Int = 2
fun f(): Int = 2
fun g(): Int = 2

open class Base {
    private fun hidden(): Int = 1
}

class Sub : Base() {
    fun run(): Int = hidden()
}

class Outer {
    fun f(): Int = 1
    class Nested {
        fun run(): Int = f()
    }
}

class C {
    fun m(): Int = 1
    companion object {
        fun m(): Int = 2
    }
    fun run(): Int = m()
}

fun later(): Int {
    val a = g()
    fun g(): Int = 1
    return a
}

class Repo { fun find(): Int = 1 }
class Other { fun find(): Int = 2 }
fun make(): Repo = Repo()
val r: Other = Other()

fun inside(): Int = when (val r = make()) { else -> r.find() }
fun after(): Int { when (val r = make()) { else -> {} }; return r.find() }
"##,
        )],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        e("app_sc_sub_run", "calls", "app_sc_hidden"),
        e("app_sc_outer_nested_run", "calls", "app_sc_f"),
        e("app_sc_c_run", "calls", "app_sc_c_m"),
        e("app_sc_later", "calls", "app_sc_g"),
        e("app_sc_inside", "calls", "app_sc_repo_find"),
        e("app_sc_after", "calls", "app_sc_other_find"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("app_sc_sub_run", "calls", "app_sc_base_hidden"),
        e("app_sc_outer_nested_run", "calls", "app_sc_outer_f"),
        e("app_sc_c_run", "calls", "app_sc_c_m_2"),
        e("app_sc_later", "calls", "app_sc_later_g"),
        e("app_sc_inside", "calls", "app_sc_other_find"),
        e("app_sc_after", "calls", "app_sc_repo_find"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

/// Kotlin imports and aliases: an import by name comes before the package's
/// declarations and an `as` import hides the original name, a companion is
/// reached by its name (in a path and in an import), a `typealias` called
/// or written as a base is the class it names, a fully qualified nested
/// class constructed gives its members, and of a class and a function of
/// one name the arguments pick.
#[test]
fn kotlin_imports_aliases_and_companions() {
    let got = id_edges(
        "kotlin_imports",
        &[
            (
                "lib/L.kt",
                r##"package lib

fun helper(): Int = 1

class Repo {
    companion object Factory {
        fun make(): Int = 1
    }
}

class Outer {
    class Inner {
        fun find(): Int = 1
    }
}
"##,
            ),
            (
                "app/H.kt",
                r##"package app

fun helper(): Int = 2

fun make(): Int = 2

class Inner {
    fun find(): Int = 2
}
"##,
            ),
            (
                "app/A.kt",
                r##"package app

import lib.*
import app.helper as h
import lib.Repo.Factory.make

open class Shape(val sides: Int) {
    fun area(): Int = sides
}

typealias Poly = Shape

class Tri : Poly(3)

class Cfg(val n: Int)

fun Cfg(s: String): Cfg = Cfg(s.length)

fun bare(): Int = helper()

fun imported(): Int = make()

fun named(): Int = Repo.Factory.make()

fun built(): Int = Poly(4).area()

fun nested(): Int = lib.Outer.Inner().find()

fun text(): Cfg = Cfg("abc")

fun number(): Cfg = Cfg(1)
"##,
            ),
        ],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        e("app_a_bare", "calls", "lib_l_helper"),
        e("app_a_imported", "calls", "lib_l_repo_make"),
        e("app_a_named", "calls", "lib_l_repo_make"),
        e("app_a_tri", "inherits", "app_a_shape"),
        e("app_a_tri", "references", "app_a_poly"),
        e("app_a_built", "calls", "app_a_shape"),
        e("app_a_built", "calls", "app_a_shape_area"),
        e("app_a_nested", "calls", "lib_l_outer_inner_find"),
        e("app_a_text", "calls", "app_a_cfg_2"),
        e("app_a_number", "calls", "app_a_cfg"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("app_a_bare", "calls", "app_h_helper"),
        e("app_a_imported", "calls", "app_h_make"),
        e("app_a_tri", "inherits", "app_a_poly"),
        e("app_a_built", "calls", "app_a_poly"),
        e("app_a_nested", "calls", "app_h_inner_find"),
        e("app_a_text", "calls", "app_a_cfg"),
        e("app_a_number", "calls", "app_a_cfg_2"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

/// Kotlin bounds and constructors: a value of a type parameter has the
/// members of every bound (`where T : Finder, T : Named`), a literal picks
/// the overload whose type parameter's bound takes it, a constructor's
/// `: super(…)` / `: this(…)` calls the constructor its arguments fit, and
/// an enum entry with arguments calls its enum's.
#[test]
fn kotlin_bounds_and_constructor_delegation() {
    let got = id_edges(
        "kotlin_bounds",
        &[(
            "app/B.kt",
            r##"package app

interface Finder {
    fun find(): Int
}

interface Named {
    fun label(): String
}

class Other {
    fun find(): Int = 2
    fun label(): String = "o"
}

fun <T> both(x: T): String where T : Finder, T : Named = x.label() + x.find()

class Log {
    fun <T : Number> write(x: T): Int = 1
    fun <T : CharSequence> write(x: T): Int = 2
}

fun text(l: Log): Int = l.write("x")

open class Base(val n: Int) {
    constructor(s: String) : this(s.length)
}

class Child : Base {
    constructor() : super("abc")
}

class Plain : Base {
    constructor() : super(1)
}

enum class Dir(val symbol: Char) {
    UP('^'),
    DOWN('v');
}

fun UP(c: Char): Dir = Dir.DOWN
"##,
        )],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        e("app_b_both", "calls", "app_b_named_label"),
        e("app_b_both", "calls", "app_b_finder_find"),
        e("app_b_text", "calls", "app_b_log_write_2"),
        e("app_b_base_constructor", "calls", "app_b_base"),
        e("app_b_child_constructor", "calls", "app_b_base_constructor"),
        e("app_b_plain_constructor", "calls", "app_b_base"),
        e("app_b_dir_up", "calls", "app_b_dir"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("app_b_both", "calls", "app_b_other_label"),
        e("app_b_both", "calls", "app_b_other_find"),
        e("app_b_text", "calls", "app_b_log_write"),
        e("app_b_child_constructor", "calls", "app_b_base"),
        e("app_b_dir_up", "calls", "app_b_up"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

/// Kotlin overloads: an integer literal is an `Int` before a `Long`, `1.5`
/// a `Double`, a non-generic candidate beats a generic one, a lambda fits a
/// function type of as many parameters, a member the arguments rule out
/// gives way to a top-level function, a member not declared `operator`
/// gives way to an operator extension, a reference passed to a call is the
/// overload the parameter's function type takes, and `r::find` at the end
/// of a file is a reference.
#[test]
fn kotlin_overloads_by_literal_arity_and_modifier() {
    let got = id_edges(
        "kotlin_overloads",
        &[(
            "app/O.kt",
            r##"package app

class Log {
    fun write(n: Long): Int = 1
    fun write(n: Int): Int = 2
    fun put(n: Float): Int = 1
    fun put(n: Double): Int = 2
    fun <T> show(x: T): Int = 1
    fun show(x: Any?): Int = 2
}

fun numbers(l: Log): Int = l.write(1) + l.put(1.5) + l.show("x")

fun each(body: () -> Unit) {}
fun each(body: (Int) -> Unit) {}

fun loop() {
    each { n: Int -> println(n) }
}

fun w(s: String): Int = 2

class Job {
    fun w(n: Int): Int = 1
    fun run(): Int = w("x")
}

class Money(val cents: Int) {
    fun plus(o: Money): Money = Money(cents + o.cents)
}

operator fun Money.plus(o: Money): Money = Money(cents + o.cents + 1000)

fun total(a: Money, b: Money): Money = a + b

fun foo(i: Int): Int = 2
fun foo(d: Double): Double = 2.0
fun bar(f: (Double) -> Double): Double = f(1.0)
fun passed(): Double = bar(::foo)

class Repo {
    fun find(): Int = 1
}

fun bound(r: Repo): () -> Int = r::find
"##,
        )],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        e("app_o_numbers", "calls", "app_o_log_write_2"),
        e("app_o_numbers", "calls", "app_o_log_put_2"),
        e("app_o_numbers", "calls", "app_o_log_show_2"),
        e("app_o_loop", "calls", "app_o_each_2"),
        e("app_o_job_run", "calls", "app_o_w"),
        e("app_o_total", "calls", "app_o_plus"),
        e("app_o_passed", "indirect_call", "app_o_foo_2"),
        e("app_o_bound", "indirect_call", "app_o_repo_find"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("app_o_numbers", "calls", "app_o_log_write"),
        e("app_o_numbers", "calls", "app_o_log_put"),
        e("app_o_numbers", "calls", "app_o_log_show"),
        e("app_o_loop", "calls", "app_o_each"),
        e("app_o_job_run", "calls", "app_o_job_w"),
        e("app_o_total", "calls", "app_o_money_plus"),
        e("app_o_passed", "indirect_call", "app_o_foo"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

/// Kotlin smart casts the conformance sweep found: two positive checks of one
/// name joined by `&&`, a `require` / `check` contract, and a branch that ends
/// in a call that cannot return (`error`, `TODO`, a function declared
/// `: Nothing`).
#[test]
fn kotlin_smart_casts_by_conjunction_contract_and_nothing() {
    let got = id_edges(
        "kotlin_smart_casts",
        &[(
            "app/S.kt",
            r##"package app

interface A {
    fun a(): Int
}

interface B {
    fun b(): Int
}

class Repo {
    fun find(): Int = 1
}

fun Any.find(): Int = 2

fun fail(): Nothing = throw IllegalStateException()

fun both(x: Any): Int {
    if (x is A && x is B) {
        return x.a() + x.b()
    }
    return 0
}

fun guarded(x: Any): Int {
    if (x !is Repo) fail()
    return x.find()
}

fun required(y: Any): Int {
    require(y is Repo)
    return y.find()
}

fun errored(z: Any): Int {
    if (z !is Repo) error("no")
    return z.find()
}
"##,
        )],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        e("app_s_both", "calls", "app_s_a_a"),
        e("app_s_both", "calls", "app_s_b_b"),
        e("app_s_guarded", "calls", "app_s_repo_find"),
        e("app_s_required", "calls", "app_s_repo_find"),
        e("app_s_errored", "calls", "app_s_repo_find"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("app_s_guarded", "calls", "app_s_find"),
        e("app_s_required", "calls", "app_s_find"),
        e("app_s_errored", "calls", "app_s_find"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

/// Kotlin names of two kinds, defaults, receivers and indexed writes the
/// conformance sweep found: a property read beside a function of its name
/// and a call of a name whose property cannot be called, a call in a default
/// value, a smart cast of `this` and of a stable `val` (never a `var`), a
/// written property type, and `a[i]++` / `a.b[i] = v`.
#[test]
fn kotlin_names_defaults_receivers_and_indexed_writes() {
    let got = id_edges(
        "kotlin_names_defaults",
        &[(
            "app/N.kt",
            r##"package app

class Repo {
    val name: String = "r"

    fun name(prefix: String): String = prefix + name

    fun find(): Int = 1
}

fun Any.find(): Int = 2

fun readName(r: Repo): String = r.name

fun callName(r: Repo): String = r.name("p")

open class Base {
    fun size(): Int = 1
}

class Sub : Base() {
    val size: Int = 2

    fun use(): Int = size() + size
}

class Holder {
    fun tick(): Int = 1

    fun run(x: Int = tick()) = x
}

fun tick(): Int = 2

open class Shape

class Circle : Shape() {
    fun radius(): Int = 1
}

fun radius(): Int = 0

fun Shape.describe(): Int {
    if (this is Circle) {
        return radius()
    }
    return 0
}

class Box(val item: Any) {
    var other: Any = Repo()
}

fun stable(b: Box): Int {
    if (b.item is Repo) return b.item.find()
    return 0
}

fun unstable(b: Box): Int {
    if (b.other is Repo) return b.other.find()
    return 0
}

class A {
    operator fun inc(): A = this
}

object Row {
    operator fun get(i: Int): A = A()

    operator fun set(i: Int, value: A) {}
}

object Table {
    operator fun get(i: Int): Row = Row
}

class Grid {
    operator fun set(i: Int, v: Int) {}
}

class Cell {
    val items = Grid()

    val typed: Grid = Grid()
}

fun bump() {
    Table[0][0]++
}

fun write(c: Cell?) {
    c?.items[0] = 1
    c!!.typed[1] = 2
}
"##,
        )],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        e("app_n_readname", "reads", "app_n_repo_name_2"),
        e("app_n_callname", "calls", "app_n_repo_name"),
        e("app_n_sub_use", "calls", "app_n_base_size"),
        e("app_n_sub_use", "reads", "app_n_sub_size"),
        e("app_n_holder_run", "calls", "app_n_holder_tick"),
        e("app_n_describe", "calls", "app_n_circle_radius"),
        e("app_n_stable", "calls", "app_n_repo_find"),
        e("app_n_bump", "calls", "app_n_row_set"),
        e("app_n_bump", "calls", "app_n_a_inc"),
        e("app_n_write", "calls", "app_n_grid_set"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("app_n_holder_run", "calls", "app_n_tick"),
        e("app_n_describe", "calls", "app_n_radius"),
        e("app_n_stable", "calls", "app_n_find"),
        e("app_n_unstable", "calls", "app_n_repo_find"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

/// Kotlin annotations, delegates and invoked values the conformance sweep
/// found: an annotation written as an annotation's argument is named, a
/// property's annotation (with a use-site target too) is the property's
/// use, a write to a delegated `var` calls the delegate's `setValue`, a
/// bare `hashCode()` in a class is `Any`'s, and calling a property of
/// function type reads the property.
#[test]
fn kotlin_annotations_delegates_and_invoked_values() {
    let got = id_edges(
        "kotlin_annotations_delegates",
        &[(
            "app/D.kt",
            r##"package app

import kotlin.reflect.KProperty

class Repo

annotation class Inner(val n: Int)

annotation class Uses(val type: kotlin.reflect.KClass<*>, val inner: Inner)

annotation class Tag

@Uses(Repo::class, Inner(1))
class Svc

@get:Tag
val item: Int = 1

class Cell {
    var v = 0

    operator fun getValue(t: Any?, p: KProperty<*>): Int = v

    operator fun setValue(t: Any?, p: KProperty<*>, x: Int) {
        v = x
    }
}

class Holder {
    var count: Int by Cell()
}

fun bump(h: Holder) {
    h.count = 5
}

fun hashCode(): Int = 1

class Box(val f: () -> Int) {
    fun key(): Int = hashCode()
}

fun Box.f(): Int = 2

fun run(b: Box): Int = b.f()
"##,
        )],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        e("app_d_svc", "references", "app_d_inner"),
        e("app_d_svc", "references", "app_d_uses"),
        e("app_d_item", "references", "app_d_tag"),
        e("app_d_bump", "calls", "app_d_cell_setvalue"),
        e("app_d_run", "reads", "app_d_box_f"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("app_d_svc", "calls", "app_d_inner"),
        e("app_d_box_key", "calls", "app_d_hashcode"),
        e("app_d_run", "calls", "app_d_f"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

/// Kotlin extensions chosen by receiver, the conformance sweep's: a class
/// named is its companion (`Maker.build()` is `Maker.Companion`'s), a local
/// of extension-function type before an extension of its name, a literal's
/// type (`"x".tag()` is `String`'s before `Any`'s), a literal as `with`'s
/// receiver, and an extension property beside a top-level property of its
/// name.
#[test]
fn kotlin_extensions_by_receiver() {
    let got = id_edges(
        "kotlin_extensions_by_receiver",
        &[(
            "app/X.kt",
            r##"package app

class Maker {
    companion object
}

fun Maker.build(): Int = 1

fun Maker.Companion.build(): Int = 2

fun make(): Int = Maker.build()

fun made(m: Maker): Int = m.build()

class Job

fun Job.double(): Int = 1

fun twice(j: Job): Int {
    val double: Job.() -> Int = { 2 }
    return j.double()
}

fun Any.tag(): Int = 1

fun String.tag(): Int = 2

fun tagged(): Int = "x".tag()

val label: Int = 5

val Double.label: Boolean
    get() = this > 1.0

fun labelled(): Boolean = with(2.0) { label }
"##,
        )],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        e("app_x_make", "calls", "app_x_build_2"),
        e("app_x_made", "calls", "app_x_build"),
        e("app_x_tagged", "calls", "app_x_tag_2"),
        e("app_x_labelled", "reads", "app_x_label_2"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("app_x_make", "calls", "app_x_build"),
        e("app_x_made", "calls", "app_x_build_2"),
        e("app_x_twice", "calls", "app_x_double"),
        e("app_x_tagged", "calls", "app_x_tag"),
        e("app_x_labelled", "reads", "app_x_label"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

#[test]
fn kotlin_inferred_elements_object_literals_and_member_extensions() {
    let got = id_edges(
        "kotlin_inferred_elements_object_literals_and_member_extensions",
        &[(
            "app/N.kt",
            r##"package app

class Repo {
    fun find(): Int = 1
}

class Other {
    fun find(): Int = 2
}

fun built(): Int {
    val xs = buildList {
        add(Repo())
    }
    val ys = listOf(Repo())
    return xs[0].find() + ys[0].find()
}

fun <T> id(x: T): T = x

fun same(): Int = id(Repo()).find()

fun each(rs: List<Repo>, f: (Repo) -> Int): Int = f(rs[0])

fun looped(rs: List<Repo>): Int = each(rs) { r -> r.find() }

open class Base {
    fun ping(): Int = 1
}

class Host {
    fun ping(): Int = 2

    fun make(): Base = object : Base() {
        fun pong(): Int = ping()
    }
}

class Item {
    fun go(): Int = 1
}

fun go(): Int = 2

fun anon(): Int {
    val f: Item.() -> Int = fun Item.(): Int { return go() }
    return Item().f()
}

interface Y

class X {
    fun Y.foo(): Int = 1
}

class Z {
    fun Y.foo(): Int = 2
}

fun through(x: X, y: Y): Int = with(x) { y.foo() }
"##,
        )],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        e("app_n_built", "calls", "app_n_repo_find"),
        e("app_n_same", "calls", "app_n_repo_find"),
        e("app_n_looped", "calls", "app_n_repo_find"),
        e("app_n_host_make_base_pong", "calls", "app_n_base_ping"),
        e("app_n_anon", "calls", "app_n_item_go"),
        e("app_n_through", "calls", "app_n_x_foo"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("app_n_built", "calls", "app_n_other_find"),
        e("app_n_host_make_base_pong", "calls", "app_n_host_ping"),
        e("app_n_anon", "calls", "app_n_go"),
        e("app_n_through", "calls", "app_n_z_foo"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

#[test]
fn swift_accessors_patterns_subscripts_operators_and_metatypes() {
    let got = id_edges(
        "swift_accessors_patterns_subscripts_operators_and_metatypes",
        &[(
            "app/S.swift",
            r##"class Repo {
    func find() -> Int { return 1 }
    static func + (a: Repo, b: Repo) -> Repo { return a }
}

class Other {
    func find() -> Int { return 2 }
    static func + (a: Other, b: Other) -> Other { return a }
}

extension Error {
    func describe() -> Int { return 3 }
}

struct Grid {
    subscript(i: Int) -> Repo { return Repo() }
}

class Svc {
    var stored: Repo = Repo()
    var count = 0
    var shown: Repo {
        get { return stored }
        set { _ = newValue.find() }
    }

    func failing() -> Int {
        do {
            throw NSErrorLike.bad
        } catch {
            return error.describe()
        }
    }

    func captured() -> Int {
        let f = { [stored = Other()] () -> Int in
            return stored.find()
        }
        return f()
    }

    func bumped() {
        bump(&count)
    }
}

enum NSErrorLike: Error {
    case bad
}

func bump(_ n: inout Int) {
    n += 1
}

func pair() -> Int {
    var a = Repo(), b = Other()
    return a.find() + b.find()
}

func opened(items: [Repo?], o: Optional<Repo>) -> Int {
    var n = 0
    for case let item? in items {
        n += item.find()
    }
    return n + o!.find()
}

func indexed(g: Grid, c: Bool) -> Int {
    let r = c ? Repo() : Repo()
    let xs = [Repo()]
    return g[0].find() + r.find() + xs[0].find()
}

func added(a: Repo, b: Repo) -> Repo {
    return a + b
}

func meta(r: Repo) -> Int {
    let t = Repo.self
    return t.init().find() + type(of: r).init().find()
}

protocol Named {
    var name: String { get }
}

protocol Pinger {
    func ping() -> Int
}

func named(n: Named, v: Named & Pinger) -> String {
    _ = v.ping()
    return n.name
}

struct Meters {
    var v: Double
}

extension Meters {
    var km: Double { return v * 1000 }
}

func distance(m: Meters) -> Double {
    return m.km
}
"##,
        )],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        e("app_s_svc_shown", "calls", "app_s_repo_find"),
        e("app_s_svc_failing", "calls", "app_s_describe"),
        e("app_s_svc_captured", "calls", "app_s_other_find"),
        e("app_s_svc_bumped", "writes", "app_s_svc_count"),
        e("app_s_pair", "calls", "app_s_other_find"),
        e("app_s_opened", "calls", "app_s_repo_find"),
        e("app_s_indexed", "calls", "app_s_grid_subscript"),
        e("app_s_indexed", "calls", "app_s_repo_find"),
        e("app_s_added", "calls", "app_s_repo_2"),
        e("app_s_meta", "calls", "app_s_repo_find"),
        e("app_s_meta", "references", "app_s_repo"),
        e("app_s_named_2", "calls", "app_s_pinger_ping"),
        e("app_s_named_2", "reads", "app_s_named_var_name"),
        e("app_s_distance", "reads", "app_s_meters_km"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("app_s_svc_captured", "calls", "app_s_repo_find"),
        e("app_s_added", "calls", "app_s_other_2"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

#[test]
fn javascript_scopes_private_names_and_module_privacy() {
    let got = id_edges(
        "javascript_scopes_private_names_and_module_privacy",
        &[
            (
                "app/a.js",
                r##"import { util } from './c.js'

function helper() { return 0 }
function fallback() { return 0 }

export function caught(job) {
  try { job() } catch (helper) { helper() }
  return helper()
}

export function pattern({ helper }, [other = fallback] = []) {
  return helper() + other()
}

export function body(a) {
  function a() { return 1 }
  return a()
}

export function strict(ok) {
  if (ok) {
    function helper() { return 2 }
  }
  return helper()
}

export function shorthand() {
  const api = { helper }
  return api.helper()
}

export function defaults(opts) {
  const { cb = fallback } = opts
  return cb
}

export class Repo {
  #secret() { return 1 }
  static find() { return 1 }
  find() { return 2 }
  run() { return this.find() }
  static boot() { return Repo.find() }
  constructor() {
    this.load = function () { return 3 }
  }
  static make() {
    return class Inner {
      read(o) { return o.#secret() }
    }
  }
}

export function loaded() {
  const r = new Repo()
  return util() + r.load() + quiet()
}

export function taken() {
  const { make } = Repo
  return make()
}
"##,
            ),
            (
                "app/b.js",
                r##"export const x = 1

function quiet() {
  return 1
}
"##,
            ),
            (
                "app/c.js",
                r##"export function util() {
  return 2
}
"##,
            ),
        ],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        e("app_a_caught", "calls", "app_a_helper"),
        e("app_a_body", "calls", "app_a_body_a"),
        e("app_a_strict", "calls", "app_a_helper"),
        e("app_a_shorthand", "calls", "app_a_helper"),
        e("app_a_repo_run", "calls", "app_a_repo_find_2"),
        e("app_a_repo_boot", "calls", "app_a_repo_find"),
        e("app_a_repo_make_inner_read", "calls", "app_a_repo_secret"),
        e("app_a_loaded", "calls", "app_a_repo_constructor_load"),
        e("app_a_loaded", "calls", "app_c_util"),
        e("app_a_taken", "calls", "app_a_repo_make"),
        e("app_a_pattern", "references", "app_a_fallback"),
        e("app_a_defaults", "references", "app_a_fallback"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("app_a_pattern", "calls", "app_a_helper"),
        e("app_a_strict", "calls", "app_a_strict_helper"),
        e("app_a_repo_run", "calls", "app_a_repo_find"),
        e("app_a_loaded", "calls", "app_b_quiet"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

#[test]
fn scala_imports_by_scope_selector_and_value() {
    let got = id_edges(
        "scala_imports_by_scope_selector_and_value",
        &[
            (
                "src/a/Thing.scala",
                r##"package a

class Thing {
  def size: Int = 1
}
"##,
            ),
            (
                "src/b/Thing.scala",
                r##"package b

class Thing {
  def size: Int = 2
}
"##,
            ),
            (
                "src/lib/Repo.scala",
                r##"package lib

class Repo {
  def find(): Int = 1
}

object Repo {
  def make(): Repo = new Repo()
  private def hidden(): Int = 3
}
"##,
            ),
            (
                "src/app/Top.scala",
                r##"package app

def hidden(): Int = 4
"##,
            ),
            (
                "src/app/A.scala",
                r##"package app

import a.Thing
import lib.Repo as R

object Main {
  def outer(t: Thing): Int = t.size

  def inner(): Int = {
    import b.Thing
    val t = new Thing()
    t.size
  }

  def renamed(): Int = R.make().find()

  def fromValue(t: Thing): Int = {
    import t.*
    size
  }

  def privateOnes(): Int = {
    import lib.Repo.*
    hidden()
  }
}
"##,
            ),
        ],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        e("src_app_a_main_outer", "calls", "src_a_thing_thing_size"),
        e("src_app_a_main_inner", "calls", "src_b_thing_thing_size"),
        e("src_app_a_main_renamed", "calls", "src_lib_repo_repo_make"),
        e("src_app_a_main_renamed", "calls", "src_lib_repo_repo_find"),
        e("src_app_a_main_fromvalue", "calls", "src_a_thing_thing_size"),
        e("src_app_a_main_privateones", "calls", "src_app_top_hidden"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("src_app_a_main_outer", "calls", "src_b_thing_thing_size"),
        e("src_app_a_main_inner", "calls", "src_a_thing_thing_size"),
        e("src_app_a_main_privateones", "calls", "src_lib_repo_repo_hidden"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

/// C++: an unscoped enumerator joins the scope around its enum, a scoped one
/// is named through the enum, and a class's unscoped enumerators are members.
/// An initializer sees earlier enumerators, but its own name still means the
/// outer declaration until the enumerator's definition ends.
#[test]
fn cpp_enumerator_scope_and_value_edges() {
    let got = quals(
        "cpp-enumerator-values",
        &[(
            "a.cc",
            r##"enum Color { Red, Green };
enum class Light { Red, Blue };
struct Paint { int Red; };
int run() { return Red; }
int qualified() { return static_cast<int>(Light::Red); }
"##,
        )],
    );
    has(
        &got,
        &[
            ("run", "references", "Color.Red"),
            ("run", "reads", "Color.Red"),
            ("qualified", "references", "Light.Red"),
            ("qualified", "reads", "Light.Red"),
        ],
    );
    lacks(
        &got,
        &[
            ("run", "references", "Paint.Red"),
            ("qualified", "references", "Color.Red"),
            ("qualified", "reads", "Color.Red"),
        ],
    );

    let got = quals(
        "cpp-enumerator-members",
        &[(
            "a.cc",
            r##"int On = 0;
class A {
 public:
  enum State { On, Off };
  int Run() { return On; }
};
int use() { return A::Off; }
enum Other { Red = 9 };
struct X {
  enum Color { Red, Green };
  int f() { return Red; }
};
"##,
        )],
    );
    has(
        &got,
        &[
            ("A.Run", "reads", "A.State.On"),
            ("use", "reads", "A.State.Off"),
            ("X.f", "reads", "X.Color.Red"),
        ],
    );
    lacks(&got, &[("A.Run", "reads", "On"), ("X.f", "reads", "Other.Red")]);

    let got = quals(
        "cpp-enumerator-initializers",
        &[(
            "a.cc",
            r##"const int kStep = 3;
struct S { enum class E { kStep = kStep }; };
const int kLow = 5;
enum class Level { kLow = 1, kHigh = kLow + 1 };
"##,
        )],
    );
    has(&got, &[("S.E.kStep", "references", "kStep"), ("Level.kHigh", "references", "Level.kLow")]);
    lacks(&got, &[("S.E.kStep", "references", "S.E.kStep"), ("Level.kHigh", "references", "kLow")]);

    let got = quals(
        "cpp-scoped-enumerator-control",
        &[(
            "a.cc",
            "int Red = 1;\nenum class Color { Red, Green };\nint scoped() { return Red; }\n",
        )],
    );
    has(&got, &[("scoped", "reads", "Red")]);
    lacks(&got, &[("scoped", "reads", "Color.Red")]);
}

/// C++: a member-qualified call names the member of the class written after
/// the object, including through an alias. A type alias also names static
/// members of the type it aliases.
#[test]
fn cpp_qualified_member_calls_and_alias_members() {
    let got = quals(
        "cpp-qualified-member-call",
        &[(
            "a.cc",
            r##"class Base { public: int Get() { return 1; } };
class Derived : public Base { public: int Get() { return 2; } };
int run(Derived& d) { return d.Base::Get(); }
"##,
        )],
    );
    has(&got, &[("run", "calls", "Base.Get")]);
    lacks(&got, &[("run", "calls", "Derived.Get")]);

    let got = quals(
        "cpp-qualified-member-alias",
        &[(
            "a.cc",
            r##"struct Base { int f() { return 1; } };
using B = Base;
struct Derived : Base { int f() { return 2; } };
int run(Derived& d) { return d.Base::f() + d.B::f(); }
"##,
        )],
    );
    has(&got, &[("run", "calls", "Base.f")]);
    lacks(&got, &[("run", "calls", "Derived.f")]);

    let got = quals(
        "cpp-alias-static-member",
        &[(
            "a.cc",
            r##"class Repo { public: static int Make() { return 1; } };
class Other { public: static int Make() { return 2; } };
using R = Repo;
int run() { return R::Make(); }
"##,
        )],
    );
    has(&got, &[("run", "calls", "Repo.Make")]);
    lacks(&got, &[("run", "calls", "Other.Make")]);
}

/// A C++ type-id is looked up where it is written: a type of the namespace
/// around it comes before a global type of the same bare name.
#[test]
fn cpp_type_ids_use_inner_namespace() {
    let got = quals(
        "cpp-type-ids-use-inner-namespace",
        &[(
            "a.cc",
            r##"class Item { public: int v = 0; };
namespace shop {
class Item { public: int w = 0; };
Item* Mut(const Item* p) { return const_cast<Item*>(p); }
int Width() { return sizeof(Item); }
int Peek(void* p) { return ((Item*)p)->w; }
}
"##,
        )],
    );
    has(
        &got,
        &[
            ("shop.Mut", "references", "shop.Item"),
            ("shop.Width", "references", "shop.Item"),
            ("shop.Peek", "references", "shop.Item"),
        ],
    );
    lacks(
        &got,
        &[
            ("shop.Mut", "references", "Item"),
            ("shop.Width", "references", "Item"),
            ("shop.Peek", "references", "Item"),
        ],
    );
}

/// C++ named casts yield the type written in their template argument, so a
/// following member call belongs to that type rather than the cast's name.
#[test]
fn cpp_named_cast_result_types() {
    let got = quals(
        "cpp-named-cast-result-types",
        &[(
            "a.cc",
            r##"class Base { public: virtual ~Base() {} };
class Derived : public Base { public: int Run() { return 1; } };
class Other { public: int Run() { return 2; } };
int dynamic(Base* b) { return dynamic_cast<Derived*>(b)->Run(); }
int stat(Base* b) { return static_cast<Derived*>(b)->Run(); }
int reinterpret(Base* b) { return reinterpret_cast<Derived*>(b)->Run(); }
int constant(const Derived* d) { return const_cast<Derived*>(d)->Run(); }
"##,
        )],
    );
    has(
        &got,
        &[
            ("dynamic", "references", "Derived"),
            ("dynamic", "calls", "Derived.Run"),
            ("stat", "references", "Derived"),
            ("stat", "calls", "Derived.Run"),
            ("reinterpret", "references", "Derived"),
            ("reinterpret", "calls", "Derived.Run"),
            ("constant", "references", "Derived"),
            ("constant", "calls", "Derived.Run"),
        ],
    );
    lacks(
        &got,
        &[
            ("dynamic", "calls", "Other.Run"),
            ("stat", "calls", "Other.Run"),
            ("reinterpret", "calls", "Other.Run"),
            ("constant", "calls", "Other.Run"),
        ],
    );
}

/// C++ lambda parameters and init-captures hide enclosing locals. Explicit
/// `this` and a captured `this` name the current class's member, not a free
/// function of the same name.
#[test]
fn cpp_lambda_parameters_captures_and_this() {
    let got = quals(
        "cpp-lambda-parameters-captures-and-this",
        &[(
            "a.cc",
            r##"int Find() { return 0; }
class Repo {
 public:
  int Find() { return 1; }
  int run() { return this->Find() + (*this).Find(); }
  int Run() {
    auto f = [this]() { return Find(); };
    return f();
  }
};
class Other { public: int Find() { return 2; } };
int parameter() {
  Other x;
  auto f = [](Repo& x) { return x.Find(); };
  return f(*new Repo());
}
int capture() {
  Repo r;
  auto f = [r = Other()]() mutable { return r.Find(); };
  return f();
}
int local() {
  Repo r;
  auto f = [](Other r) { return r.Find(); };
  return f(Other());
}
"##,
        )],
    );
    has(
        &got,
        &[
            ("Repo.run", "calls", "Repo.Find"),
            ("Repo.Run", "calls", "Repo.Find"),
            ("parameter", "calls", "Repo.Find"),
            ("capture", "calls", "Other.Find"),
            ("local", "calls", "Other.Find"),
        ],
    );
    lacks(
        &got,
        &[
            ("Repo.run", "calls", "Find"),
            ("Repo.Run", "calls", "Find"),
            ("parameter", "calls", "Other.Find"),
            ("capture", "calls", "Repo.Find"),
            ("local", "calls", "Repo.Find"),
        ],
    );
}

/// C++ statement scopes end with their statement, and a handler's exception
/// declaration hides the enclosing parameter only inside that handler.
#[test]
fn cpp_statement_local_scopes_and_handlers() {
    let got = quals(
        "cpp-statement-local-scopes-and-handlers",
        &[(
            "a.cc",
            r##"class Repo {
 public:
  int Find() { return 1; }
  int go() { return 1; }
  int stop() { return 0; }
};
class Other {
 public:
  int Find() { return 2; }
  int go() { return 2; }
  int stop() { return 0; }
};
Other x;
Other* r = nullptr;
Repo* next() { return nullptr; }
int for_scope() {
  for (Repo x; ;) {
    x.Find();
    break;
  }
  return x.Find();
}
int if_inside() {
  if (Repo x; true) {
    x.Find();
  } else {
    return x.Find();
  }
}
int if_after() {
  if (Repo x; true) {
  }
  return x.Find();
}
int switch_inside(int n) {
  switch (Repo x; n) {
    case 1:
      return x.Find();
  }
  return 0;
}
int switch_after(int n) {
  switch (Repo x; n) {
    case 1:
      break;
  }
  return x.Find();
}
int while_scope() {
  while (Repo* r = next()) {
    r->go();
  }
  return r->stop();
}
int handler(Other& x) {
  try {
  } catch (Repo& x) {
    x.Find();
  }
  return x.Find();
}
"##,
        )],
    );
    has(
        &got,
        &[
            ("for_scope", "calls", "Repo.Find"),
            ("for_scope", "calls", "Other.Find"),
            ("if_inside", "calls", "Repo.Find"),
            ("if_after", "calls", "Other.Find"),
            ("switch_inside", "calls", "Repo.Find"),
            ("switch_after", "calls", "Other.Find"),
            ("while_scope", "calls", "Repo.go"),
            ("while_scope", "calls", "Other.stop"),
            ("handler", "calls", "Repo.Find"),
            ("handler", "calls", "Other.Find"),
        ],
    );
    lacks(&got, &[("while_scope", "calls", "Repo.stop"), ("while_scope", "calls", "Other.go")]);
}

/// C++: a local hides an outer name from its declarator's locus, not earlier;
/// an array bound before that locus still reads the outer constant.
#[test]
fn cpp_declaration_locus_and_array_bounds() {
    let got = quals(
        "cpp-declaration-locus-and-array-bounds",
        &[(
            "a.cc",
            r##"class Repo {
 public:
  int Find() { return 1; }
};
class Other {
 public:
  int Find() { return 2; }
};
Other x;
const int N = 2;
int run() {
  x.Find();
  Repo x;
  return x.Find();
}
int initializer() {
  Repo x(x.Find());
  return x.Find();
}
int bound() {
  int N[N];
  return 0;
}
"##,
        )],
    );
    has(
        &got,
        &[
            ("run", "calls", "Other.Find"),
            ("run", "calls", "Repo.Find"),
            ("initializer", "calls", "Repo.Find"),
            ("bound", "reads", "N"),
        ],
    );
    lacks(&got, &[("initializer", "calls", "Other.Find")]);
}

/// C++: `T(x);` is a declaration with a parenthesized declarator, not a
/// conversion call. A type alias need not have a capitalized name, while an
/// ordinary function call of the same shape remains a call.
#[test]
fn cpp_parenthesized_declaration_statement() {
    let got = quals(
        "cpp-parenthesized-declaration-statement",
        &[(
            "a.cc",
            r##"class Repo {
 public:
  int Find() { return 1; }
};
class Other {
 public:
  int Find() { return 2; }
};
using repo = Repo;
Other x;
int convert(int value) { return value; }
int run() {
  Repo(x);
  return x.Find();
}
int alias_run() {
  repo(x);
  return x.Find();
}
int invoke(int value) {
  return convert(value);
}
"##,
        )],
    );
    has(
        &got,
        &[
            ("run", "calls", "Repo.Find"),
            ("alias_run", "calls", "Repo.Find"),
            ("invoke", "calls", "convert"),
        ],
    );
    lacks(&got, &[("run", "calls", "Other.Find"), ("alias_run", "calls", "Other.Find")]);
}

/// C++: each declarator of an `auto` declaration is typed by its own value;
/// the address of a local holds what that local holds.
#[test]
fn cpp_auto_declarators_use_their_own_initializers() {
    let got = quals(
        "cpp-auto-declarators-use-their-own-initializers",
        &[(
            "a.cc",
            r##"class Repo {
 public:
  int Find() { return 1; }
};
class Other {
 public:
  int Find() { return 2; }
};
int run() {
  auto a = Repo(), *b = &a;
  return b->Find();
}
"##,
        )],
    );
    has(&got, &[("run", "calls", "Repo.Find")]);
    lacks(&got, &[("run", "calls", "Other.Find")]);
}

/// C++: an unqualified namespace search finds only declarations before the
/// use. Once the namespace's own function is declared, it hides the outer one.
#[test]
fn cpp_namespace_declaration_locus() {
    let got = quals(
        "cpp-namespace-declaration-locus",
        &[(
            "a.cc",
            r##"int helper() { return 1; }
namespace app {
int run() { return helper(); }
int helper() { return 2; }
int after() { return helper(); }
}
"##,
        )],
    );
    has(&got, &[("app.run", "calls", "helper"), ("app.after", "calls", "app.helper")]);
    lacks(&got, &[("app.run", "calls", "app.helper")]);
}

/// C++: every included reopening of a namespace contributes to unqualified
/// lookup, so an outer function does not hide the namespace's own function.
#[test]
fn cpp_namespace_reopened_in_another_file() {
    let got = quals(
        "cpp-namespace-reopened-in-another-file",
        &[
            (
                "lib.h",
                r##"namespace app {
int helper() { return 1; }
}
"##,
            ),
            (
                "a.cc",
                r##"#include "lib.h"
int helper() { return 0; }
namespace app {
int run() { return helper(); }
}
"##,
            ),
        ],
    );
    has(&got, &[("app.run", "calls", "app.helper")]);
    lacks(&got, &[("app.run", "calls", "helper")]);
}

/// C++: `namespace outer::inner` also opens `outer`, so its body sees the
/// enclosing namespace's declarations before a global name of the same name.
#[test]
fn cpp_nested_namespace_definition() {
    let got = quals(
        "cpp-nested-namespace-definition",
        &[(
            "a.cc",
            r##"int base() { return 0; }
namespace outer {
int base() { return 1; }
}
namespace outer::inner {
int run() { return base(); }
}
"##,
        )],
    );
    has(&got, &[("outer.inner.run", "calls", "outer.base")]);
    lacks(&got, &[("outer.inner.run", "calls", "base")]);
}

/// C++: `namespace lib::inline v1` makes `v1` an inline namespace of `lib`,
/// so qualified lookup in `lib` finds its members ([namespace.def]).
#[test]
fn cpp_nested_inline_namespace_definition() {
    let got = quals(
        "cpp-nested-inline-namespace-definition",
        &[(
            "a.cc",
            r##"namespace lib::inline v1 {
int Get() { return 1; }
}
namespace other {
int Get() { return 2; }
}
int run() { return lib::Get(); }
"##,
        )],
    );
    has(&got, &[("run", "calls", "lib.v1.Get")]);
    lacks(&got, &[("run", "calls", "other.Get")]);
}

/// C++: unqualified lookup in a namespace finds the members of an inline
/// namespace before names of the global scope ([namespace.def]).
#[test]
fn cpp_inline_namespace_member_seen_unqualified_from_namespace_around() {
    let got = quals(
        "cpp-inline-namespace-unqualified",
        &[(
            "a.cc",
            r##"int Get() { return 0; }
namespace lib {
inline namespace v2 {
int Get() { return 2; }
}
int Use() { return Get(); }
}
"##,
        )],
    );
    has(&got, &[("lib.Use", "calls", "lib.v2.Get")]);
    lacks(&got, &[("lib.Use", "calls", "Get")]);
}

/// C++: members of an inline namespace of an inline namespace are members of
/// the outermost namespace too ([namespace.def.general]).
#[test]
fn cpp_inline_namespace_members_are_transitive() {
    let got = quals(
        "cpp-inline-namespace-transitive",
        &[(
            "a.cc",
            r##"namespace lib {
inline namespace v2 {
inline namespace impl {
int Get() { return 2; }
}
}
}
int run() { return lib::Get(); }
"##,
        )],
    );
    has(&got, &[("run", "calls", "lib.v2.impl.Get")]);
}

/// C++: a later definition without `inline` reopens the same inline
/// namespace, seeing its members and exposing its own to the namespace around.
#[test]
fn cpp_inline_namespace_reopened_without_inline() {
    let got = quals(
        "cpp-inline-namespace-reopened",
        &[(
            "a.cc",
            r##"namespace lib {
inline namespace v2 {
int Get() { return 2; }
}
}
namespace lib {
namespace v2 {
int More() { return Get(); }
}
}
int run() { return lib::More(); }
"##,
        )],
    );
    has(&got, &[("lib.v2.More", "calls", "lib.v2.Get"), ("run", "calls", "lib.v2.More")]);
}

/// C++: the body of a function defined outside its namespace is still in
/// that namespace's scope, so its own declarations precede global names.
#[test]
fn cpp_out_of_line_namespace_member_sees_namespace() {
    let got = quals(
        "cpp-out-of-line-namespace-member",
        &[(
            "a.cc",
            r##"int helper() { return 1; }
namespace V {
int helper() { return 2; }
int f();
}
int V::f() { return helper(); }
"##,
        )],
    );
    has(&got, &[("V.f", "calls", "V.helper")]);
    lacks(&got, &[("V.f", "calls", "helper")]);
}

/// C++: qualified lookup searches namespaces nominated by using-directives
/// when the named namespace has no direct declaration, including transitively.
#[test]
fn cpp_qualified_lookup_through_using_directives() {
    let got = quals(
        "cpp-qualified-using-directives",
        &[(
            "a.cc",
            r##"namespace A { int f(int x) { return x; } }
namespace B { using namespace A; }
namespace C { using namespace B; }
int run() { return C::f(1); }
"##,
        )],
    );
    has(&got, &[("run", "calls", "A.f")]);
}

/// C++: qualified lookup visits each nominated namespace at most once, so
/// mutual using-directives still expose both namespaces' own declarations.
#[test]
fn cpp_qualified_lookup_through_mutual_using_directives() {
    let got = quals(
        "cpp-qualified-mutual-using-directives",
        &[(
            "a.cc",
            r##"namespace B { int b() { return 1; } }
namespace A { using namespace B; int a() { return 2; } }
namespace B { using namespace A; }
int run() { return A::b() + B::a(); }
"##,
        )],
    );
    has(&got, &[("run", "calls", "B.b"), ("run", "calls", "A.a")]);
}

/// C++: a using-declaration nominates one member of another namespace, and
/// qualified lookup finds that declaration rather than a namesake elsewhere.
#[test]
fn cpp_qualified_lookup_through_using_declaration() {
    let got = quals(
        "cpp-qualified-using-declaration",
        &[(
            "a.cc",
            r##"namespace impl { int f() { return 1; } }
namespace other { int f() { return 2; } }
namespace api { using impl::f; }
int run() { return api::f(); }
"##,
        )],
    );
    has(&got, &[("run", "calls", "impl.f")]);
    lacks(&got, &[("run", "calls", "other.f")]);
}

/// C++: a using-declaration names the overload set at its own locus. A later
/// block declaration sees the later overload; an earlier global one does not.
#[test]
fn cpp_using_declaration_overload_locus() {
    let got = id_edges(
        "cpp-using-declaration-overload-locus",
        &[(
            "a.cc",
            r##"namespace A {
int f(int x) { return x; }
}
using A::f;
namespace A {
int f(char c) { return 1; }
}
int foo() { return f('a'); }
int bar() {
using A::f;
return f('a');
}
"##,
        )],
    );
    has(&got, &[("a_foo", "calls", "a_f"), ("a_bar", "calls", "a_f_2")]);
    lacks(&got, &[("a_foo", "calls", "a_f_2"), ("a_bar", "calls", "a_f")]);
}

/// C++: a block using-declaration hides the function of the same name outside.
#[test]
fn cpp_block_using_declaration_hides_outer_function() {
    let got = quals(
        "cpp-block-using-declaration-hides-outer",
        &[(
            "a.cc",
            r##"int twice(int x) { return 3 * x; }
namespace util { int twice(int x) { return 2 * x; } }
int run() {
using util::twice;
return twice(2);
}
"##,
        )],
    );
    has(&got, &[("run", "calls", "util.twice")]);
    lacks(&got, &[("run", "calls", "twice")]);
}

/// C++: a class using-declaration can nominate an enumerator of an unrelated
/// enum. A bare read in a member function means that enumerator, not a global.
#[test]
fn cpp_class_using_declaration_of_enumerator() {
    let got = quals(
        "cpp-class-using-enumerator",
        &[(
            "a.cc",
            r##"enum class Button { Up, Down };
int Up = 7;
struct S {
  using Button::Up;
  int Run() { return Up == Up; }
};
"##,
        )],
    );
    has(&got, &[("S.Run", "reads", "Button.Up")]);
    lacks(&got, &[("S.Run", "reads", "Up")]);
}

/// C++: a class using-declaration nominates a base data member. A bare read
/// in a derived member function means that field, not the global of its name.
#[test]
fn cpp_class_using_declaration_of_base_data_member() {
    let got = quals(
        "cpp-class-using-base-data-member",
        &[(
            "a.cc",
            r##"struct Base { int x; };
int x;
struct D : Base {
  using Base::x;
  int get() { return x; }
};
int main() { D d; return d.get(); }
"##,
        )],
    );
    has(&got, &[("D.get", "reads", "Base.x")]);
    lacks(&got, &[("D.get", "reads", "x")]);
}

/// C++: `::` looks through values to a type, while `.` uses the object.
/// Namespace aliases nominate namespaces only, through nested paths and other
/// aliases, whatever local class or variable has the same name.
#[test]
fn cpp_namespace_aliases_and_scope_lookup() {
    let got = quals(
        "cpp-scope-ignores-variables",
        &[(
            "a.cc",
            r##"class Cfg { public: static int Get() { return 1; } };
class Other { public: int Get() { return 2; } };
Other Cfg;
int scope() { return Cfg::Get(); }
int member() { return Cfg.Get(); }
"##,
        )],
    );
    has(&got, &[("scope", "calls", "Cfg.Get"), ("member", "calls", "Other.Get")]);
    lacks(&got, &[("scope", "calls", "Other.Get"), ("member", "calls", "Cfg.Get")]);

    let got = quals(
        "cpp-namespace-alias-ignores-class",
        &[(
            "a.cc",
            r##"namespace util { int twice(int x) { return 2 * x; } }
int run() {
    struct util { static int twice(int x) { return x; } };
    namespace u = util;
    return u::twice(1);
}
"##,
        )],
    );
    has(&got, &[("run", "calls", "util.twice")]);
    lacks(&got, &[("run", "calls", "run.util.twice")]);

    let got = quals(
        "cpp-namespace-alias-chain",
        &[(
            "a.cc",
            r##"namespace a { namespace b { int f() { return 1; } } }
namespace c { int f() { return 2; } }
namespace x = a::b;
namespace y = x;
int run() { return y::f(); }
"##,
        )],
    );
    has(&got, &[("run", "calls", "a.b.f")]);
    lacks(&got, &[("run", "calls", "c.f")]);

    let got = quals(
        "cpp-namespace-alias-ignores-variable",
        &[(
            "a.cc",
            r##"namespace util { int twice(int x) { return 2 * x; } }
namespace other { int twice(int x) { return 3 * x; } }
int run() {
    int util = 1;
    namespace u = util;
    return u::twice(util);
}
"##,
        )],
    );
    has(&got, &[("run", "calls", "util.twice")]);
    lacks(&got, &[("run", "calls", "other.twice")]);
}

/// C, from the sweep of its clauses: an enumerator is a constant of the file
/// scope, read where it is named; a `static` function of another file is no
/// definition an outside prototype names; a tag is no value; a struct
/// declared in a struct is a tag of the file; `.ops.read = f`, a table of
/// structs and a compound literal fill slots; `items[i].v` and a cast name
/// the member of the type; `(*f)(x)` calls f and `&f` takes it as a value.
#[test]
fn c_enumerators_linkage_tags_and_slots() {
    let got = id_edges(
        "c_enumerators_linkage_tags_and_slots",
        &[
            ("src/util.h", "int helper(void);\n"),
            ("src/util.c", "int helper(void) {\n    return 1;\n}\n"),
            ("src/other.c", "static int helper(void) {\n    return 0;\n}\n\nenum mode { RED };\n"),
            (
                "src/a.c",
                r##"#include "util.h"

enum color { RED, GREEN };

int table[9];

struct outer {
    struct inner {
        int v;
    } in;
};

struct ops {
    int (*read)(void);
};

struct dev {
    struct ops ops;
};

struct item {
    int v;
};

static struct item items[4];

static int net_read(void) {
    return 1;
}

static int disk_read(void) {
    return 2;
}

static struct dev d = { .ops.read = net_read };
static struct ops all[] = { { disk_read } };

int run(int i, struct inner *p, void *q, int (*fp)(void)) {
    struct table {
        int a;
    };
    fp = &net_read;
    return helper() + RED + table[0] + p->v + items[i].v
        + ((struct item *)q)->v + (*disk_read)() + fp();
}
"##,
            ),
        ],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        e("src_a_run", "calls", "src_util_c_helper"),
        e("src_a_run", "reads", "src_a_color_red"),
        e("src_a_run", "reads", "src_a_table"),
        e("src_a_run", "reads", "src_a_outer_inner_v"),
        e("src_a_run", "reads", "src_a_item_v"),
        e("src_a_run", "calls", "src_a_disk_read"),
        e("src_a_run", "indirect_call", "src_a_net_read"),
        e("src_a_ops_read", "dispatches_to", "src_a_net_read"),
        e("src_a_ops_read", "dispatches_to", "src_a_disk_read"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("src_a_run", "calls", "src_other_helper"),
        e("src_a_run", "reads", "src_other_mode_red"),
        e("src_a_run", "references", "src_a_run_table"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

/// C block `extern` declarations are external objects; initializer and
/// `_Generic` names are uses; a pointer declarator is not a function; tag and
/// typedef lookup stay in their own name spaces; call results have members.
#[test]
fn c_extern_generic_declarators_tags_and_call_results() {
    let got = id_edges(
        "c_extern_generic_declarators_tags_and_call_results",
        &[
            ("src/state.c", "int counter;\n"),
            (
                "src/a.c",
                r##"static int f_int(int x) {
    return x;
}

static int f_other(int x) {
    return x + 1;
}

static int f_unused(int x) {
    return x + 2;
}

static int helper(void) {
    return 1;
}

static int (*fp)(void) = helper;

struct item {
    int a;
    int n;
};

typedef struct other {
    int b;
    int n;
} item;

struct node {
    int value;
};

struct other_node {
    int value;
};

struct node *make_ptr(void);
struct node make_val(void);

int run(void) {
    extern int counter;
    int (*choice)(int) = _Generic(0, int: f_int, default: f_other);
    return counter + choice(1);
}

int tags(struct item *p, item *q) {
    return p->a + q->b;
}

int via_typedef(item *p) {
    return p->n;
}

int via_tag(struct item *q) {
    return q->n;
}

int via_ptr(void) {
    return make_ptr()->value;
}

int via_val(void) {
    return make_val().value;
}

int via_cast(void *p) {
    return ((struct node *)p)->value;
}
"##,
            ),
        ],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        e("src_a_run", "reads", "src_state_counter"),
        e("src_a_run", "indirect_call", "src_a_f_int"),
        e("src_a_run", "indirect_call", "src_a_f_other"),
        e("src_a_fp", "indirect_call", "src_a_helper"),
        e("src_a_tags", "reads", "src_a_item_a"),
        e("src_a_tags", "reads", "src_a_item_other_b"),
        e("src_a_via_typedef", "reads", "src_a_item_other_n"),
        e("src_a_via_tag", "reads", "src_a_item_n"),
        e("src_a_via_ptr", "reads", "src_a_node_value"),
        e("src_a_via_val", "reads", "src_a_node_value"),
        e("src_a_via_cast", "reads", "src_a_node_value"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("src_a_run", "indirect_call", "src_a_f_unused"),
        e("src_a_tags", "reads", "src_a_item_other_a"),
        e("src_a_tags", "reads", "src_a_item_b"),
        e("src_a_via_typedef", "reads", "src_a_item_n"),
        e("src_a_via_tag", "reads", "src_a_item_other_n"),
        e("src_a_via_ptr", "reads", "src_a_other_node_value"),
        e("src_a_via_val", "reads", "src_a_other_node_value"),
        e("src_a_via_cast", "reads", "src_a_other_node_value"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

/// C++ operator expressions ([over.match.oper], [over.oper]): a member of the
/// operand's class picked by the operands (unary `-a` against binary, `a =
/// 5` by the argument, postfix `c++` by its `int` dummy), else a free
/// operator found by unqualified lookup that skips the members of the class
/// around (an enumeration's too); `a.operator+(b)` written out; `g[1][2]`
/// through each class's `operator[]`, an array's element, `h->m` and `(*h).m`
/// through a smart pointer's `operator->` / `operator*`, `adder(1, 2)` on an
/// object its class's `operator()`.
#[test]
fn cpp_operator_functions_subscripts_and_smart_pointers() {
    let got = id_edges(
        "cpp_operator_functions_subscripts_and_smart_pointers",
        &[(
            "src/a.cc",
            r##"struct Money {
  int cents;
  Money operator-() const { return Money{-cents}; }
  Money operator-(const Money& o) const { return Money{cents - o.cents}; }
  Money& operator=(int c) { cents = c; return *this; }
  Money& operator=(const Money& o) { cents = o.cents; return *this; }
  Money& operator+=(const Money& o) { cents += o.cents; return *this; }
};

Money operator+(const Money& a, const Money& b) { return Money{a.cents + b.cents}; }

enum class Flags { A = 1, B = 2 };
Flags operator|(Flags a, Flags b) { return Flags::A; }

struct Counter {
  Counter& operator++() { return *this; }
  Counter operator++(int) { return *this; }
};

struct Repo {
  int Find() { return 1; }
};

struct Other {
  int Find() { return 2; }
};

struct Row {
  Repo& operator[](int j) { return r; }
  Repo r;
};

struct Grid {
  Row operator[](int i) { return Row(); }
};

struct Handle {
  Repo* operator->() { return nullptr; }
  Repo& operator*() { return r; }
  Repo r;
};

struct Adder {
  int operator()(int a) const { return a; }
  int operator()(int a, int b) const { return a + b; }
};

int add(int a) { return a; }

struct Sheet {
  Money operator+(const Money& o) const { return o; }
  Money total(const Money& a, const Money& b) { return a + b; }
};

int run(Money a, Money b, Counter c, Grid g, Handle h) {
  Money m = a + b;
  Money n = -a;
  a = 5;
  a += b;
  Flags f = Flags::A | Flags::B;
  c++;
  Sheet s;
  Money e = s.operator+(b);
  Repo raws[2];
  Adder adder;
  return g[1][2].Find() + h->Find() + (*h).Find() + raws[0].Find() + adder(1, 2);
}
"##,
        )],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        e("src_a_run", "calls", "src_a_operator"),
        e("src_a_sheet_total", "calls", "src_a_operator"),
        e("src_a_run", "calls", "src_a_money_operator"),
        e("src_a_run", "calls", "src_a_money_operator_3"),
        e("src_a_run", "calls", "src_a_money_operator_5"),
        e("src_a_run", "calls", "src_a_operator_2"),
        e("src_a_run", "calls", "src_a_counter_operator_2"),
        e("src_a_run", "calls", "src_a_sheet_operator"),
        e("src_a_run", "calls", "src_a_grid_operator"),
        e("src_a_run", "calls", "src_a_row_operator"),
        e("src_a_run", "calls", "src_a_handle_operator"),
        e("src_a_run", "calls", "src_a_handle_operator_2"),
        e("src_a_run", "calls", "src_a_repo_find"),
        e("src_a_run", "calls", "src_a_adder_operator_2"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("src_a_sheet_total", "calls", "src_a_sheet_operator"),
        e("src_a_run", "calls", "src_a_money_operator_2"),
        e("src_a_run", "calls", "src_a_money_operator_4"),
        e("src_a_run", "calls", "src_a_counter_operator"),
        e("src_a_run", "calls", "src_a_other_find"),
        e("src_a_run", "calls", "src_a_adder_operator"),
        e("src_a_run", "calls", "src_a_add"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

#[test]
fn cpp_member_initializers_destructors_and_conversions() {
    let got = id_edges(
        "cpp_member_initializers_destructors_and_conversions",
        &[(
            "src/a.cc",
            r##"struct Base {
  Base(int n) {}
};

struct Part {
  Part(int a, int b) {}
};

struct Slot {
  ~Slot() {}
};

typedef Base Alias;

struct Url {
  Url(const char* s) {}
};

struct Kind {
  Kind(int v) {}
};

enum Mode { On, Off };

struct Widget : Alias {
  using Alias::Alias;
};

struct Holder : Base {
  Part part;
  int count;
  Holder() : Base(1), part(1, 2), count(0) {}
};

Url make() { return "x"; }

Part pair() { return {1, 2}; }

void drop(Slot* s) {
  delete s;
  Kind k = static_cast<Kind>(3);
  Kind j = (Kind)4;
  Mode m = static_cast<Mode>(1);
  Alias a(2);
  Widget w(5);
}
"##,
        )],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        e("src_a_holder_holder", "calls", "src_a_base_base"),
        e("src_a_holder_holder", "calls", "src_a_part_part"),
        e("src_a_holder_holder", "writes", "src_a_holder_part"),
        e("src_a_holder_holder", "writes", "src_a_holder_count"),
        e("src_a_make", "calls", "src_a_url_url"),
        e("src_a_pair", "calls", "src_a_part_part"),
        e("src_a_drop", "calls", "src_a_slot_slot"),
        e("src_a_drop", "calls", "src_a_kind_kind"),
        e("src_a_drop", "calls", "src_a_base_base"),
        e("src_a_alias", "references", "src_a_base"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in
        [e("src_a_drop", "calls", "src_a_mode"), e("src_a_slot_slot", "calls", "src_a_slot_slot")]
    {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

#[test]
fn cpp_overloads_by_conversion_rank_and_constness() {
    let got = id_edges(
        "cpp_overloads_by_conversion_rank_and_constness",
        &[(
            "src/a.cc",
            r##"struct Payload {};

struct Text {
  const char* str() { return ""; }
  const char* str() const { return ""; }
};

struct Session {
  void Set(const Payload& p) {}
  void Set(Payload&& p) {}
  void Take(int n) {}
  void Take(double d) {}
  void Name(const char* s) {}
  void Name(bool b) {}
  void Log(const char* f, ...) {}
  void Log(int n) {}
  void Ref(int& n) {}
  void Ref(const long& n) {}
};

struct Animal {};
struct Dog : Animal {};

void feed(Animal* a) {}
void feed(void* p) {}

void run(Session& s, const Text& t, Text& u, Payload p, Dog* d) {
  s.Set(p);
  s.Set(Payload());
  t.str();
  u.str();
  s.Take('c');
  s.Take(2.5f);
  s.Name(d);
  s.Log(1);
  s.Ref(3);
  feed(d);
}
"##,
        )],
    );
    let e = |s: &str, r: &str, t: &str| (s.to_string(), r.to_string(), t.to_string());
    for want in [
        // an lvalue binds `const Payload&`, a temporary `Payload&&`
        e("src_a_run", "calls", "src_a_session_set"),
        e("src_a_run", "calls", "src_a_session_set_2"),
        // a const object calls the const member, a non-const one the other
        e("src_a_run", "calls", "src_a_text_str_2"),
        e("src_a_run", "calls", "src_a_text_str"),
        // promotion before conversion: `'c'` is an int, `2.5f` a double
        e("src_a_run", "calls", "src_a_session_take"),
        e("src_a_run", "calls", "src_a_session_take_2"),
        // a pointer converts to `bool`, never to another pointee
        e("src_a_run", "calls", "src_a_session_name_2"),
        // an ellipsis is the worst match
        e("src_a_run", "calls", "src_a_session_log_2"),
        // a temporary binds `const long&`, never `int&`
        e("src_a_run", "calls", "src_a_session_ref_2"),
        // a derived pointer converts to its base before `void*`
        e("src_a_run", "calls", "src_a_feed"),
    ] {
        assert!(got.contains(&want), "missing {want:?} in {got:#?}");
    }
    for never in [
        e("src_a_run", "calls", "src_a_session_name"),
        e("src_a_run", "calls", "src_a_session_log"),
        e("src_a_run", "calls", "src_a_session_ref"),
        e("src_a_run", "calls", "src_a_feed_2"),
    ] {
        assert!(!got.contains(&never), "unexpected {never:?}");
    }
}

/// What a real repository showed missing or wrong (a Python service read
/// with every tool, the report in CHANGELOG 0.5.84): a value that is one of
/// two expressions, a result annotated `Any`, a bound method handed over, a
/// `def` beside a local of its name, and a library's value that a project
/// type happens to answer for.
#[test]
fn python_either_values_any_results_and_bound_methods() {
    let got = edges("py-either", &[
        ("app/__init__.py", ""),
        ("app/cache.py", "class Cache:\n    def get_many(self, keys):\n        return keys\n\n    def put_many(self, keys):\n        return None\n"),
        ("app/job.py", "class Job:\n    cache_dir: str = \"\"\n    data: str = \"\"\n\n\ndef run(job: Job):\n    return job.cache_dir + job.data\n"),
        ("app/use.py", "import argparse\nfrom typing import Any\n\nfrom app.cache import Cache\n\n\ndef make():\n    return Cache()\n\n\ndef make_any() -> Any:\n    return Cache()\n\n\nclass Either:\n    def __init__(self, cache=None):\n        self.cache = cache or Cache()\n\n    def read_either(self):\n        return self.cache.get_many([])\n\n\nclass Conditional:\n    def __init__(self, cache=None):\n        self.cache = cache if cache is not None else make()\n\n    def read_conditional(self):\n        return self.cache.get_many([])\n\n\ndef local_any():\n    r = make_any()\n    return r.put_many([])\n\n\ndef in_thread(fn, *args):\n    return fn(*args)\n\n\ndef handed(cache: Cache):\n    return in_thread(cache.get_many, [])\n\n\ndef guarded(flag):\n    check = None\n    if flag:\n        def check(x):\n            return x\n    return in_thread(check)\n\n\ndef build_parser() -> argparse.ArgumentParser:\n    return argparse.ArgumentParser()\n\n\ndef main():\n    e = build_parser().parse_args([])\n    print(e.cache_dir)\n    e.cache_dir = \"x\"\n    return e.data\n"),
        ("app/box.py", "def merge(a, b):\n    return a\n\n\nclass Box:\n    @property\n    def items(self):\n        return []\n\n    def keep(self):\n        return merge(self.items, [])\n"),
    ]);
    has(
        &got,
        &[
            // a property read as an argument is its value, as before
            (".keep()", "references", ".items()"),
            // `cache or Cache()`: the operand nothing types rules nothing out
            (".read_either()", "calls", ".get_many()"),
            // `a if c else make()`: one of the two
            (".read_conditional()", "calls", ".get_many()"),
            // `-> Any` says nothing of what the body returns
            ("local_any()", "calls", ".put_many()"),
            // a bound method handed over is called there, as a function is
            ("handed()", "indirect_call", ".get_many()"),
            // `def check` binds the name `check = None` bound
            ("guarded()", "indirect_call", "check()"),
        ],
    );
    lacks(
        &got,
        &[
            // what `parse_args` gives is argparse's: Job has the names, no more
            ("main()", "reads", "cache_dir"),
            ("main()", "writes", "cache_dir"),
            ("main()", "reads", "data"),
            (".keep()", "indirect_call", ".items()"),
        ],
    );
}

/// A type written through a module (`models.Box[int]`, `t.List[Item]`) is a
/// subscript in the grammar: read as `Box[int]` is, the name subscripted the
/// type and the rest its arguments. typing's qualifiers are their argument,
/// `Union[T, None]` is `Optional[T]`, and a member of a union parameter is
/// the member of each of its types that has one.
#[test]
fn python_types_written_through_a_module_and_typing_forms() {
    let got = edges("py-typing-forms", &[
        ("app/__init__.py", ""),
        ("app/models.py", "import typing as t\n\nT = t.TypeVar(\"T\")\n\n\nclass Box(t.Generic[T]):\n    def open_box(self):\n        return 1\n\n\nclass Item:\n    def go(self):\n        return 1\n\n    def count(self, x):\n        return 0\n\n\nclass Other:\n    def stop(self):\n        return 2\n"),
        ("app/use.py", "import typing as t\nfrom typing import Annotated, Final, Union\n\nfrom app import models\nfrom app.models import Item, Other\n\n\ndef by_module(b: models.Box[t.Any]):\n    return b.open_box()\n\n\nclass Holder:\n    def __init__(self, b):\n        self.b: models.Box[int] = b\n        self.one: Final[Item] = b\n        self.two: t.Final[Item] = b\n\n    def field_by_module(self):\n        return self.b.open_box()\n\n    def final_bare(self):\n        return self.one.go()\n\n    def final_dotted(self):\n        return self.two.go()\n\n\ndef make() -> models.Box[int]:\n    return build()\n\n\ndef result_by_module():\n    return make().open_box()\n\n\ndef opt() -> t.Optional[Item]:\n    return build()\n\n\ndef result_optional():\n    return opt().go()\n\n\ndef container(xs: t.List[Item]):\n    for x in xs:\n        x.go()\n    return xs.count(1)\n\n\ndef annotated(x: Annotated[Item, \"note\"], y: t.Annotated[Item, \"note\"]):\n    return x.go(), y.go()\n\n\ndef legacy_optional(x: Union[Item, None]):\n    return x.go()\n\n\ndef union_bare(x: Union[Item, Other]):\n    return x.stop()\n\n\ndef union_dotted(x: t.Union[Other, Item]):\n    return x.stop()\n\n\ndef union_bar(x: Item | Other):\n    return x.go()\n"),
    ]);
    has(
        &got,
        &[
            ("by_module()", "calls", ".open_box()"),
            (".field_by_module()", "calls", ".open_box()"),
            ("result_by_module()", "calls", ".open_box()"),
            ("result_optional()", "calls", ".go()"),
            // an element of the list is an Item
            ("container()", "calls", ".go()"),
            (".final_bare()", "calls", ".go()"),
            (".final_dotted()", "calls", ".go()"),
            ("annotated()", "calls", ".go()"),
            ("legacy_optional()", "calls", ".go()"),
            // whichever member of the union is written first
            ("union_bare()", "calls", ".stop()"),
            ("union_dotted()", "calls", ".stop()"),
            ("union_bar()", "calls", ".go()"),
        ],
    );
    // the list is no Item: `xs.count` is the list's own
    lacks(&got, &[("container()", "calls", ".count()")]);
}

/// A fixture written as a generator is declared by what it iterates: the
/// test is handed what it yields. And `self.kind: Kind = pick(x)` declares
/// the attribute for every method, whatever the value's own type is; a local
/// so written is its value's type where that is known (the narrowing an
/// assignment does) and the declaration where it is not.
#[test]
fn python_yield_fixtures_and_attributes_declared_with_a_value() {
    let got = quals("py-yield-fixture", &[
        ("app.py", "class Server:\n    def url(self):\n        return \"http://x\"\n\n\nclass Kind:\n    name: str\n\n    def show(self):\n        return 1\n\n\nclass Text(Kind):\n    name = \"text\"\n\n    def show(self):\n        return 2\n\n\ndef pick(x) -> Text:\n    return Text()\n\n\nclass Param:\n    def __init__(self, x):\n        self.kind: Kind = pick(x)\n\n    def label(self):\n        return self.kind.show()\n\n\ndef local(raw):\n    k: Kind = raw[0]\n    return k.show()\n\n\ndef from_a_call(raw):\n    k: Kind = raw.pick()\n    return k.show()\n\n\ndef narrowed():\n    k: Kind = Text()\n    return k.show()\n"),
        ("tests/conftest.py", "import typing\nfrom collections.abc import Generator\n\nimport pytest\n\nfrom app import Server\n\n\n@pytest.fixture\ndef server() -> typing.Iterator[Server]:\n    yield make()\n\n\n@pytest.fixture\ndef other() -> Generator[Server, None, None]:\n    yield make()\n"),
        ("tests/test_app.py", "def test_one(server):\n    assert server.url()\n\n\ndef test_two(other):\n    assert other.url()\n"),
    ]);
    has(
        &got,
        &[
            ("test_one", "calls", "Server.url"),
            ("test_two", "calls", "Server.url"),
            ("Param.label", "calls", "Kind.show"),
            ("local", "calls", "Kind.show"),
            // the value is a call nothing types: the declaration
            ("from_a_call", "calls", "Kind.show"),
            // the value is typed: what the assignment narrows the name to
            ("narrowed", "calls", "Text.show"),
        ],
    );
    // the declared type's method, not the value's
    lacks(&got, &[("Param.label", "calls", "Text.show")]);
}

/// A class of a Protocol's shape is what a call through the Protocol reaches
/// (PEP 544): every member by name, each method with the Protocol's
/// parameters. A class that lacks a member, or takes other parameters, is
/// none; one that names the Protocol as a base is an override as before.
#[test]
fn python_protocol_dispatches_to_the_classes_of_its_shape() {
    let got = quals("py-protocol-shape", &[
        ("ports.py", "import typing as t\nfrom typing import Protocol\n\n\nclass VectorIndex(Protocol):\n    dim: int\n\n    def search(self, vector, k: int):\n        ...\n\n    def add(self, ids, vectors):\n        ...\n\n\nT = t.TypeVar(\"T\")\n\n\nclass Closer(t.Protocol[T]):\n    def close(self):\n        ...\n"),
        ("stores.py", "from ports import VectorIndex\n\n\nclass NumpyIndex:\n    def __init__(self, dim):\n        self.dim = dim\n\n    def search(self, vector, k: int = 10, exact=False):\n        return []\n\n    def add(self, ids, vectors):\n        pass\n\n    def close(self):\n        pass\n\n\nclass Retriever:\n    dim = 3\n\n    def search(self, query, k):\n        return []\n\n    def add(self, ids, vectors):\n        pass\n\n\nclass Half:\n    dim = 3\n\n    def search(self, vector, k):\n        return []\n\n\nclass NoDim:\n    def search(self, vector, k):\n        return []\n\n    def add(self, ids, vectors):\n        pass\n\n\nclass Named(VectorIndex):\n    dim = 3\n\n    def search(self, vector, k):\n        return []\n\n    def add(self, ids, vectors):\n        pass\n"),
        ("dense.py", "from ports import VectorIndex\n\n\ndef run(index: VectorIndex, v):\n    return index.search(v, 5)\n"),
    ]);
    has(
        &got,
        &[
            ("run", "calls", "VectorIndex.search"),
            ("VectorIndex.search", "dispatches_to", "NumpyIndex.search"),
            ("VectorIndex.add", "dispatches_to", "NumpyIndex.add"),
            // written through `t.Protocol[T]`
            ("Closer.close", "dispatches_to", "NumpyIndex.close"),
            // the class that names it: an override
            ("VectorIndex.search", "dispatches_to", "Named.search"),
        ],
    );
    lacks(
        &got,
        &[
            // other parameters
            ("VectorIndex.search", "dispatches_to", "Retriever.search"),
            ("VectorIndex.add", "dispatches_to", "Retriever.add"),
            // no `add`
            ("VectorIndex.search", "dispatches_to", "Half.search"),
            // no `dim`
            ("VectorIndex.search", "dispatches_to", "NoDim.search"),
        ],
    );
}

/// Two locals that name each other (`let a = b; let b = a;`) name no
/// collection: the walk that follows an alias to its element stops the second
/// time round instead of recursing until the stack runs out, which killed the
/// whole build (webpack's sources did), and an alias that ends somewhere is
/// still followed.
#[test]
fn alias_cycle_ends() {
    let got = edges("alias-cycle-ts", &[(
        "a.ts",
        "class Item {\n  run(): void {}\n}\n\nexport function f(xs: Item[]): void {\n  const ys = xs;\n  for (const x of ys) {\n    x.run();\n  }\n  let a = b;\n  let b = a;\n  for (const y of a) {\n    y.go();\n  }\n}\n",
    )]);
    has(&got, &[("f()", "calls", ".run()")]);
    let got = edges("alias-cycle-py", &[(
        "a.py",
        "class Item:\n    def run(self):\n        pass\n\n\ndef f(xs: list[Item]):\n    ys = xs\n    for x in ys:\n        x.run()\n    a = b\n    b = a\n    for y in a:\n        y.go()\n",
    )]);
    has(&got, &[("f()", "calls", ".run()")]);
    // every language whose reader writes the alias: the build ends
    for (name, file, src) in [
        ("js", "a.js", "function f() {\n  var a = b, b = a;\n  a[0].run();\n}\n"),
        ("go", "a.go", "package p\n\nfunc f() {\n\ta := b\n\tb := a\n\tfor _, x := range a {\n\t\tx.Run()\n\t}\n}\n"),
        ("rs", "a.rs", "fn f() {\n    let a = b;\n    let b = a;\n    for x in a {\n        x.run();\n    }\n}\n"),
        ("rb", "a.rb", "def f\n  a = b\n  b = a\n  a.each { |x| x.run }\nend\n"),
        ("swift", "a.swift", "func f() {\n    let a = b\n    let b = a\n    for x in a {\n        x.run()\n    }\n}\n"),
        ("java", "A.java", "class A {\n  void f() {\n    var a = b;\n    var b = a;\n    for (var x : a) {\n      x.run();\n    }\n  }\n}\n"),
        ("kt", "a.kt", "fun f() {\n    val a = b\n    val b = a\n    for (x in a) {\n        x.run()\n    }\n}\n"),
        ("php", "a.php", "<?php\nfunction f() {\n  $a = $b;\n  $b = $a;\n  foreach ($a as $x) {\n    $x->run();\n  }\n}\n"),
        ("cs", "a.cs", "class C {\n  void F() {\n    var a = b;\n    var b = a;\n    foreach (var x in a) {\n      x.Run();\n    }\n  }\n}\n"),
        ("scala", "a.scala", "object O {\n  def f(): Unit = {\n    val a = b\n    val b = a\n    for (x <- a) x.run()\n  }\n}\n"),
    ] {
        edges(&format!("alias-cycle-{name}"), &[(file, src)]);
    }
}

/// A call whose argument is a long chain of one operator (`G(x + x + … + x)`)
/// is read once per operand: asked again for each question it answers, a
/// chain of n operands was read 3^n times, and one of roslyn's C# test
/// sources never finished. Forty operands build in a blink and still give
/// the call.
#[test]
fn long_operator_chain_argument_is_read_once() {
    let sum = vec!["x"; 40].join(" + ");
    let started = std::time::Instant::now();
    let got = edges(
        "long-chain-cs",
        &[(
            "a.cs",
            &format!(
                "class C {{\n  void G(int v) {{}}\n  void F(int x) {{\n    G({sum});\n  }}\n}}\n"
            ),
        )],
    );
    has(&got, &[(".F()", "calls", ".G()")]);
    let concat = vec!["\"a\""; 40].join(" + ");
    let got = edges("long-chain-ts", &[(
        "a.ts",
        &format!("function g(s: string): void {{}}\n\nexport function f(): void {{\n  g({concat});\n}}\n"),
    )]);
    has(&got, &[("f()", "calls", "g()")]);
    assert!(started.elapsed().as_secs() < 30, "took {:?}", started.elapsed());
}
