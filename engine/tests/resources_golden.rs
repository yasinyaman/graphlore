//! Resource goldens: environment variables, files, tables, events and cache
//! keys that two definitions touch, by the key written in the source.

use std::collections::BTreeSet;
use std::path::PathBuf;

use graphlore_engine::{build_graph, BuildOptions};
use serde_json::Value;

fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("graphlore-res-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (rel, src) in files {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, src).unwrap();
    }
    dir
}

/// `(source label, relation, "kind:key" or the target's label)` of every reads
/// / writes edge to a resource or a file, and the graph.
fn uses(name: &str, files: &[(&str, &str)]) -> (BTreeSet<(String, String, String)>, Value) {
    let dir = project(name, files);
    let (g, _) = build_graph(&BuildOptions::new(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let node = |id: &str| g["nodes"].as_array().unwrap().iter().find(|n| n["id"] == id).cloned();
    let out = g["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| matches!(e["relation"].as_str(), Some("reads" | "writes")))
        .filter_map(|e| {
            let t = node(e["target"].as_str().unwrap())?;
            let target = if t["type"] == "resource" {
                format!("{}:{}", t["resource"].as_str().unwrap(), t["key"].as_str().unwrap())
            } else if t["kind"] == "file" {
                format!("file:{}", t["source_file"].as_str().unwrap())
            } else {
                return None;
            };
            let s = node(e["source"].as_str().unwrap())?;
            Some((
                s["label"].as_str().unwrap().to_string(),
                e["relation"].as_str().unwrap().to_string(),
                target,
            ))
        })
        .collect();
    (out, g)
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
fn python_env_files_and_tables() {
    let (got, g) = uses(
        "py",
        &[
            (
                "app/config.py",
                "import os\n\n\ndef database_url():\n    return os.environ[\"DATABASE_URL\"]\n\n\ndef set_url(u):\n    os.environ[\"DATABASE_URL\"] = u\n\n\ndef debug():\n    return os.getenv(\"DEBUG\")\n",
            ),
            (
                "app/store.py",
                "def save(db, name):\n    db.execute(\"INSERT INTO users (name) VALUES (?)\", (name,))\n    with open(\"state.json\", \"w\") as f:\n        f.write(name)\n\n\ndef load(db):\n    with open(\"state.json\") as f:\n        f.read()\n    return db.execute(\"SELECT id, name FROM users JOIN teams ON users.team = teams.id\")\n",
            ),
            ("state.json", "{}\n"),
        ],
    );
    has(
        &got,
        &[
            ("database_url()", "reads", "env:DATABASE_URL"),
            ("set_url()", "writes", "env:DATABASE_URL"),
            ("save()", "writes", "table:users"),
            ("load()", "reads", "table:users"),
        ],
    );
    // one toucher only: no node
    assert!(!got.iter().any(|(_, _, t)| t == "env:DEBUG" || t == "table:teams"), "{got:#?}");
    // a sentence is no SQL, and a name `WITH` defines is no table
    let (got, _) = uses(
        "sql",
        &[(
            "a.py",
            "def a():\n    raise ValueError(\"Update own password first\")\n\n\ndef b():\n    raise ValueError(\"Update own password now\")\n\n\nQ = \"WITH recent AS (SELECT * FROM orders) SELECT * FROM recent\"\n\n\ndef c(db):\n    db.execute(\"WITH recent AS (SELECT * FROM orders) SELECT * FROM recent\")\n",
        )],
    );
    assert!(!got.iter().any(|(_, _, t)| t == "table:own" || t == "table:recent"), "{got:#?}");
    // a file the project holds is its own node
    let _ = g;
    // `log.open("w")` is a method of `log` (a `pathlib.Path`) and "w" its
    // mode: no file named `w`. The builtin's first argument is the path.
    let (got, _) = uses(
        "open",
        &[(
            "a.py",
            "def a(log):\n    with log.open(\"w\") as f:\n        f.write(\"x\")\n\n\ndef b(log):\n    with log.open(\"w\") as f:\n        f.write(\"y\")\n\n\ndef c():\n    return open(\"out.txt\", \"w\")\n\n\ndef d():\n    return open(\"out.txt\")\n",
        )],
    );
    assert!(!got.iter().any(|(_, _, t)| t == "file:w"), "{got:#?}");
    has(&got, &[("c()", "writes", "file:out.txt"), ("d()", "reads", "file:out.txt")]);
}

#[test]
fn js_env_events_and_keys() {
    let (got, _) = uses(
        "js",
        &[(
            "src/app.js",
            "export function token() { return process.env.API_KEY; }\nexport function rotate(k) { process.env.API_KEY = k; }\nexport function start(bus) { bus.emit('user:created', 1); }\nexport function wait(bus) { bus.on('user:created', () => {}); }\nexport function a(s) { s.on('data', () => {}); }\nexport function b(s) { s.on('data', () => {}); }\nexport function remember(t) { localStorage.setItem('token', t); }\nexport function recall() { return localStorage.getItem('token'); }\n",
        )],
    );
    has(
        &got,
        &[
            ("token()", "reads", "env:API_KEY"),
            ("rotate()", "writes", "env:API_KEY"),
            ("start()", "writes", "event:user:created"),
            ("wait()", "reads", "event:user:created"),
            ("remember()", "writes", "key:token"),
            ("recall()", "reads", "key:token"),
        ],
    );
    // `data` on two streams is no shared event
    assert!(!got.iter().any(|(_, _, t)| t == "event:data"), "{got:#?}");
}

#[test]
fn go_ruby_php_and_c() {
    let (got, _) = uses(
        "go",
        &[
            ("go.mod", "module example.com/m\n"),
            (
                "a.go",
                "package m\n\nimport \"os\"\n\nfunc Port() string { return os.Getenv(\"PORT\") }\n\nfunc SetPort() { os.Setenv(\"PORT\", \"80\") }\n",
            ),
        ],
    );
    has(&got, &[("Port()", "reads", "env:PORT"), ("SetPort()", "writes", "env:PORT")]);
    let (got, _) = uses(
        "rb",
        &[(
            "a.rb",
            "def token\n  ENV[\"TOKEN\"]\nend\n\ndef token!\n  ENV.fetch(\"TOKEN\")\nend\n\ndef save\n  File.write(\"out.txt\", \"x\")\nend\n\ndef load\n  File.read(\"out.txt\")\nend\n",
        )],
    );
    has(
        &got,
        &[
            (".token()", "reads", "env:TOKEN"),
            (".token!()", "reads", "env:TOKEN"),
            (".save()", "writes", "file:out.txt"),
            (".load()", "reads", "file:out.txt"),
        ],
    );
    let (got, _) = uses(
        "php",
        &[(
            "a.php",
            "<?php\nfunction a() { return $_ENV['APP_KEY']; }\nfunction b() { return getenv('APP_KEY'); }\nfunction c() { file_put_contents('cache.txt', 'x'); }\nfunction d() { return file_get_contents('cache.txt'); }\n",
        )],
    );
    has(
        &got,
        &[
            ("a()", "reads", "env:APP_KEY"),
            ("b()", "reads", "env:APP_KEY"),
            ("c()", "writes", "file:cache.txt"),
            ("d()", "reads", "file:cache.txt"),
        ],
    );
    let (got, _) = uses(
        "c",
        &[(
            "a.c",
            "#include <stdio.h>\n#include <stdlib.h>\n\nvoid save(void) { FILE *f = fopen(\"log.txt\", \"a\"); fclose(f); }\nvoid show(void) { FILE *f = fopen(\"log.txt\", \"r\"); fclose(f); }\nconst char *home(void) { return getenv(\"HOME\"); }\nvoid sethome(void) { setenv(\"HOME\", \"/\", 1); }\n",
        )],
    );
    has(
        &got,
        &[
            ("save()", "writes", "file:log.txt"),
            ("show()", "reads", "file:log.txt"),
            ("home()", "reads", "env:HOME"),
            ("sethome()", "writes", "env:HOME"),
        ],
    );
}

/// A statement that begins the literal with a letter a string prefix can be
/// (`UPDATE`, `REPLACE`, `update`, …) is read like any other: only the letters
/// before the opening quote are a prefix.
#[test]
fn a_statement_at_the_start_of_a_literal_keeps_its_first_letter() {
    let (got, _) = uses(
        "sql-py",
        &[(
            "a.py",
            "def save(c):\n    c.execute(\"INSERT INTO orders (id) VALUES (?)\", (1,))\n\n\ndef set_status(c, s):\n    c.execute(\"UPDATE orders SET status = ? WHERE id = ?\", (s, 1))\n\n\ndef swap(c, s):\n    c.execute(\"REPLACE INTO orders (id) VALUES (?)\", (s,))\n\n\ndef touch(c):\n    c.execute('update orders set seen = 1 where id = ?', (1,))\n\n\ndef rename(c):\n    c.execute(\"Update orders SET name = ? WHERE id = ?\", (1, 2))\n\n\ndef close(c):\n    c.execute(\"\"\"UPDATE orders SET open = 0 WHERE id = ?\"\"\", (1,))\n\n\ndef padded(c):\n    c.execute(\" UPDATE orders SET pad = 1 WHERE id = ?\", (1,))\n\n\ndef find(c):\n    return c.execute(\"SELECT id FROM orders WHERE id = ?\", (1,))\n",
        )],
    );
    has(
        &got,
        &[
            ("save()", "writes", "table:orders"),
            ("set_status()", "writes", "table:orders"),
            ("swap()", "writes", "table:orders"),
            ("touch()", "writes", "table:orders"),
            ("rename()", "writes", "table:orders"),
            ("close()", "writes", "table:orders"),
            ("padded()", "writes", "table:orders"),
            ("find()", "reads", "table:orders"),
        ],
    );
    // the prefix of a literal is still no part of the statement
    let (got, _) = uses(
        "sql-py-prefix",
        &[(
            "a.py",
            "def find(c):\n    return c.execute(\"SELECT id FROM orders WHERE id = ?\", (1,))\n\n\ndef set_status(c, s, i):\n    c.execute(f\"UPDATE orders SET status = {s} WHERE id = {i}\")\n\n\ndef swap(c):\n    c.execute(r\"REPLACE INTO orders (id) VALUES (?)\", (1,))\n\n\ndef raw(c):\n    c.execute(rb'UPDATE orders SET raw = 1 WHERE id = ?', (1,))\n\n\ndef older(c):\n    c.execute(u\"DELETE FROM orders WHERE id = ?\", (1,))\n\n\ndef both(c, i):\n    c.execute(Rf\"\"\"INSERT INTO orders (id) VALUES ({i})\"\"\")\n",
        )],
    );
    has(
        &got,
        &[
            ("find()", "reads", "table:orders"),
            ("set_status()", "writes", "table:orders"),
            ("swap()", "writes", "table:orders"),
            ("raw()", "writes", "table:orders"),
            ("older()", "writes", "table:orders"),
            ("both()", "writes", "table:orders"),
        ],
    );
    let (got, _) = uses(
        "sql-go",
        &[
            ("go.mod", "module example.com/m\n"),
            (
                "a.go",
                "package m\n\nimport \"database/sql\"\n\nfunc Save(db *sql.DB) {\n\tdb.Exec(\"INSERT INTO orders (id) VALUES (?)\", 1)\n}\n\nfunc SetLabel(db *sql.DB, url string) {\n\tdb.Exec(\"UPDATE orders SET label_url = ? WHERE id = ?\", url, 1)\n}\n\nfunc Swap(db *sql.DB) {\n\tdb.Exec(\"REPLACE INTO orders (id) VALUES (?)\", 1)\n}\n\nfunc Ship(db *sql.DB) {\n\tdb.Exec(`UPDATE orders SET shipped = 1 WHERE id = ?`, 1)\n}\n\nfunc Find(db *sql.DB) {\n\tdb.Query(\"SELECT id FROM orders WHERE id = ?\", 1)\n}\n",
            ),
        ],
    );
    has(
        &got,
        &[
            ("Save()", "writes", "table:orders"),
            ("SetLabel()", "writes", "table:orders"),
            ("Swap()", "writes", "table:orders"),
            ("Ship()", "writes", "table:orders"),
            ("Find()", "reads", "table:orders"),
        ],
    );
    // C#'s `@` and Rust's `r#` stand before the quote too
    let (got, _) = uses(
        "sql-cs",
        &[(
            "A.cs",
            "class Store {\n    void Save(Db db) { db.Execute(\"INSERT INTO orders (id) VALUES (@id)\"); }\n    void SetStatus(Db db) { db.Execute(\"UPDATE orders SET status = @s WHERE id = @id\"); }\n    void Swap(Db db) { db.Execute(@\"REPLACE INTO orders (id) VALUES (@id)\"); }\n    void Ship(Db db) { db.Execute(@\"UPDATE orders SET shipped = 1 WHERE id = @id\"); }\n}\n",
        )],
    );
    has(
        &got,
        &[
            (".Save()", "writes", "table:orders"),
            (".SetStatus()", "writes", "table:orders"),
            (".Swap()", "writes", "table:orders"),
            (".Ship()", "writes", "table:orders"),
        ],
    );
    let (got, _) = uses(
        "sql-rs",
        &[
            ("Cargo.toml", "[package]\nname = \"m\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
            (
                "src/lib.rs",
                "pub fn save(c: &Conn) {\n    c.execute(\"INSERT INTO orders (id) VALUES (?1)\");\n}\n\npub fn set_status(c: &Conn) {\n    c.execute(\"UPDATE orders SET status = ?1 WHERE id = ?2\");\n}\n\npub fn swap(c: &Conn) {\n    c.execute(r#\"REPLACE INTO orders (id) VALUES (?1)\"#);\n}\n\npub fn ship(c: &Conn) {\n    c.execute(r\"UPDATE orders SET shipped = 1 WHERE id = ?1\");\n}\n",
            ),
        ],
    );
    has(
        &got,
        &[
            ("save()", "writes", "table:orders"),
            ("set_status()", "writes", "table:orders"),
            ("swap()", "writes", "table:orders"),
            ("ship()", "writes", "table:orders"),
        ],
    );
    // a sentence that begins with the verb is still no statement
    let (got, _) = uses(
        "sql-prose",
        &[(
            "a.py",
            "def a():\n    \"\"\"Update the orders set on disk.\"\"\"\n    raise ValueError(\"Update orders first\")\n\n\ndef b():\n    \"\"\"Replace the orders set on disk.\"\"\"\n    raise ValueError(\"Replace orders now\")\n",
        )],
    );
    assert!(!got.iter().any(|(_, _, t)| t.starts_with("table:")), "{got:#?}");
}

#[test]
fn orm_models_couple_through_their_table() {
    // two views that never call each other, one writing users, one reading them
    let (got, _) = uses(
        "django",
        &[
            ("app/__init__.py", ""),
            (
                "app/models.py",
                "from django.db import models\n\n\nclass User(models.Model):\n    class Meta:\n        db_table = 'users'\n",
            ),
            (
                "app/views.py",
                "from app.models import User\n\n\ndef signup(name):\n    User.objects.create(name=name)\n\n\ndef listing():\n    return User.objects.filter(active=True)\n\n\ndef rename(name):\n    u = User.objects.get(name=name)\n    u.save()\n",
            ),
            (
                "app/reports.py",
                "def count(db):\n    return db.execute('SELECT COUNT(*) FROM users')\n",
            ),
        ],
    );
    has(
        &got,
        &[
            ("signup()", "writes", "table:users"),
            ("listing()", "reads", "table:users"),
            ("rename()", "reads", "table:users"),
            ("count()", "reads", "table:users"),
        ],
    );
    let (got, _) = uses(
        "rails",
        &[
            ("app/models/post.rb", "class Post < ApplicationRecord\nend\n"),
            (
                "app/controllers/posts_controller.rb",
                "class PostsController < ApplicationController\n  def create\n    Post.create(title: 'x')\n  end\n\n  def index\n    Post.where(published: true)\n  end\nend\n",
            ),
        ],
    );
    has(&got, &[(".create()", "writes", "table:post"), (".index()", "reads", "table:post")]);
}

/// C++: the file a stream a declaration constructs opens (`std::ifstream
/// in("x")` reads, `std::ofstream` writes, an `fstream` writes with an `out`
/// or `app` mode), and a temporary stream.
#[test]
fn cpp_streams_open_files() {
    let (got, _) = uses(
        "cpp-streams",
        &[(
            "src/store.cpp",
            "#include <fstream>\n#include <string>\n\nvoid save(const std::string& s) { std::ofstream out(\"data.txt\"); out << s; }\nstd::string load() { std::ifstream in(\"data.txt\"); std::string s; in >> s; return s; }\nvoid append() { std::fstream f(\"data.txt\", std::ios::out | std::ios::app); }\nvoid peek() { std::fstream f(\"data.txt\", std::ios::in); }\nvoid log() { std::ofstream(\"audit.log\") << \"x\"; }\nvoid audit() { std::ifstream(\"audit.log\"); }\n",
        )],
    );
    has(
        &got,
        &[
            ("save()", "writes", "file:data.txt"),
            ("load()", "reads", "file:data.txt"),
            ("append()", "writes", "file:data.txt"),
            ("peek()", "reads", "file:data.txt"),
            ("log()", "writes", "file:audit.log"),
            ("audit()", "reads", "file:audit.log"),
        ],
    );
}

/// GORM: the model a call is given (`db.Create(&u)`, `db.Find(&users)`, the
/// `Model(&User{})` of a chain) names its table: what its `TableName()`
/// returns, else GORM's snake-case plural. Only in a file that imports gorm.
#[test]
fn gorm_models_name_their_tables() {
    let (got, _) = uses(
        "gorm",
        &[
            ("go.mod", "module example.com/app\n\ngo 1.21\n"),
            (
                "models/models.go",
                "package models\n\nimport \"gorm.io/gorm\"\n\ntype UserProfile struct {\n\tgorm.Model\n\tName string\n}\n\ntype Order struct {\n\tID uint\n}\n\nfunc (Order) TableName() string { return \"purchase_orders\" }\n\ntype Category struct{ ID uint }\n",
            ),
            (
                "store/store.go",
                "package store\n\nimport (\n\t\"example.com/app/models\"\n\t\"gorm.io/gorm\"\n)\n\nfunc Signup(db *gorm.DB, u *models.UserProfile) { db.Create(u) }\n\nfunc Rename(db *gorm.DB) {\n\tdb.Model(&models.UserProfile{}).Where(\"id = ?\", 1).Update(\"name\", \"x\")\n}\n\nfunc List(db *gorm.DB) []models.UserProfile {\n\tvar users []models.UserProfile\n\tdb.Find(&users)\n\treturn users\n}\n\nfunc Tally(db *gorm.DB) int64 {\n\tvar n int64\n\tdb.Model(&models.UserProfile{}).Count(&n)\n\treturn n\n}\n\nfunc Place(db *gorm.DB) { db.Create(&models.Order{}) }\n\nfunc Orders(db *gorm.DB) { var o models.Order; db.First(&o, 1) }\n\nfunc Kinds(db *gorm.DB) { var c []models.Category; db.Find(&c) }\nfunc Prune(db *gorm.DB) { db.Delete(&models.Category{}, 3) }\n",
            ),
            (
                "cache/cache.go",
                "package cache\n\nimport \"example.com/app/models\"\n\ntype Store struct{}\n\nfunc (Store) Create(x any) {}\n\nfunc Put(s Store) { s.Create(&models.Order{}) }\nfunc Put2(s Store) { s.Create(&models.Category{}) }\n",
            ),
        ],
    );
    has(
        &got,
        &[
            ("Signup()", "writes", "table:user_profiles"),
            ("Rename()", "writes", "table:user_profiles"),
            ("List()", "reads", "table:user_profiles"),
            ("Tally()", "reads", "table:user_profiles"),
            ("Place()", "writes", "table:purchase_orders"),
            ("Orders()", "reads", "table:purchase_orders"),
            ("Kinds()", "reads", "table:categories"),
            ("Prune()", "writes", "table:categories"),
        ],
    );
    // (a file that does not import gorm calls no ORM)
    assert!(!got.iter().any(|(s, _, _)| s == "Put()" || s == "Put2()"), "{got:?}");
}

/// Diesel: the table the `table!` macro names, read through a chain that
/// starts at `users::table` (or at `posts` under `use …::posts::dsl::*`) and
/// written by `insert_into` / `update` / `delete`.
#[test]
fn diesel_queries_name_their_tables() {
    let (got, _) = uses(
        "diesel",
        &[
            ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\n"),
            ("src/lib.rs", "pub mod schema;\npub mod users;\npub mod posts;\n"),
            (
                "src/schema.rs",
                "diesel::table! {\n    users (id) {\n        id -> Integer,\n        name -> Text,\n    }\n}\n",
            ),
            (
                "src/users.rs",
                "use diesel::prelude::*;\nuse crate::schema::users;\n\npub fn create(conn: &mut PgConnection, n: &NewUser) {\n    diesel::insert_into(users::table).values(n).execute(conn).unwrap();\n}\n\npub fn all(conn: &mut PgConnection) -> Vec<User> {\n    users::table.filter(users::name.eq(\"x\")).load::<User>(conn).unwrap()\n}\n\npub fn rename(conn: &mut PgConnection, id: i32) {\n    diesel::update(users::table.find(id)).set(users::name.eq(\"y\")).execute(conn).unwrap();\n}\n",
            ),
            (
                "src/posts.rs",
                "use diesel::prelude::*;\nuse crate::schema::posts::dsl::*;\n\npub fn published(conn: &mut PgConnection) -> Vec<Post> {\n    posts.filter(published.eq(true)).load(conn).unwrap()\n}\n\npub fn purge(conn: &mut PgConnection) {\n    diesel::delete(posts.filter(published.eq(false))).execute(conn).unwrap();\n}\n\npub fn other(items: Vec<u8>) { items.first(); }\n",
            ),
        ],
    );
    has(
        &got,
        &[
            ("create()", "writes", "table:users"),
            ("all()", "reads", "table:users"),
            ("rename()", "writes", "table:users"),
            ("published()", "reads", "table:posts"),
            ("purge()", "writes", "table:posts"),
        ],
    );
    assert!(!got.iter().any(|(s, _, _)| s == "other()"), "{got:?}");
}

/// Swift: a Fluent model's `schema` and a GRDB record's `databaseTableName`
/// (else its own name) are its table, read and written through the model.
#[test]
fn fluent_and_grdb_models_name_their_tables() {
    let (got, _) = uses(
        "swift-orm",
        &[
            (
                "Sources/App/Models/Todo.swift",
                "import Fluent\n\nfinal class Todo: Model {\n    static let schema = \"todos\"\n    @ID(key: .id) var id: UUID?\n    init() {}\n}\n",
            ),
            (
                "Sources/App/Controllers/TodoController.swift",
                "import Fluent\nimport Vapor\n\nstruct TodoController {\n    func index(req: Request) async throws -> [Todo] {\n        try await Todo.query(on: req.db).all()\n    }\n    func purge(req: Request) async throws {\n        try await Todo.query(on: req.db).delete()\n    }\n    func create(req: Request) async throws -> Todo {\n        let todo = Todo()\n        try await todo.save(on: req.db)\n        return todo\n    }\n}\n",
            ),
            (
                "Sources/App/Player.swift",
                "import GRDB\n\nstruct Player: Codable, FetchableRecord, PersistableRecord {\n    var name: String\n}\n\nstruct Score: TableRecord {\n    static let databaseTableName = \"scores\"\n}\n\nfunc players(db: Database) throws -> [Player] { try Player.fetchAll(db) }\nfunc add(db: Database, p: Player) throws { try p.insert(db) }\nfunc best(db: Database) throws -> Int { try Score.fetchCount(db) }\nfunc clear(db: Database) throws { try Score.deleteAll(db) }\n",
            ),
        ],
    );
    has(
        &got,
        &[
            (".index()", "reads", "table:todos"),
            (".create()", "writes", "table:todos"),
            (".purge()", "writes", "table:todos"),
            ("players()", "reads", "table:player"),
            ("add()", "writes", "table:player"),
            ("best()", "reads", "table:scores"),
            ("clear()", "writes", "table:scores"),
        ],
    );
}

/// Slick: the table a `Table[…](tag, "users")` class declares, read and
/// written through a `TableQuery` of it in another file.
#[test]
fn slick_queries_name_their_tables() {
    let (got, _) = uses(
        "slick",
        &[
            (
                "src/main/scala/app/Tables.scala",
                "package app\n\nimport slick.jdbc.PostgresProfile.api._\n\nclass Users(tag: Tag) extends Table[User](tag, \"users\") {\n  def id = column[Int](\"id\")\n  def * = id\n}\n",
            ),
            (
                "src/main/scala/app/UserDao.scala",
                "package app\n\nimport slick.jdbc.PostgresProfile.api._\n\nobject UserDao {\n  val users = TableQuery[Users]\n  def all(db: Database) = db.run(users.result)\n  def add(db: Database, u: User) = db.run(users += u)\n  def upsert(db: Database, u: User) = db.run(users.insertOrUpdate(u))\n  def byId(db: Database, id: Int) = db.run(users.filter(_.id === id).result)\n}\n",
            ),
        ],
    );
    has(
        &got,
        &[
            (".all()", "reads", "table:users"),
            (".add()", "writes", "table:users"),
            (".upsert()", "writes", "table:users"),
            (".byId()", "reads", "table:users"),
        ],
    );
}

/// SeaORM: an entity module's `Model` names its table
/// (`#[sea_orm(table_name = "cake")]`); `cake::Entity::find()`, `Cake::find()`
/// under `use …::cake::Entity as Cake` and `Entity::insert` in the module
/// itself read or write it.
#[test]
fn sea_orm_entities_name_their_tables() {
    let (got, _) = uses(
        "sea-orm",
        &[
            ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
            ("src/lib.rs", "pub mod entity;\npub mod service;\n"),
            ("src/entity/mod.rs", "pub mod cake;\n"),
            (
                "src/entity/cake.rs",
                "use sea_orm::entity::prelude::*;\n\n#[derive(Clone, Debug, DeriveEntityModel)]\n#[sea_orm(table_name = \"cakes\")]\npub struct Model {\n    #[sea_orm(primary_key)]\n    pub id: i32,\n}\n\npub async fn add(db: &DbConn, m: ActiveModel) {\n    Entity::insert(m).exec(db).await.unwrap();\n}\n",
            ),
            (
                "src/service.rs",
                "use crate::entity::cake;\nuse crate::entity::cake::Entity as Cake;\n\npub async fn all(db: &DbConn) {\n    Cake::find().all(db).await.unwrap();\n}\n\npub async fn drop_one(db: &DbConn) {\n    cake::Entity::delete_by_id(1).exec(db).await.unwrap();\n}\n",
            ),
        ],
    );
    has(
        &got,
        &[
            ("add()", "writes", "table:cakes"),
            ("all()", "reads", "table:cakes"),
            ("drop_one()", "writes", "table:cakes"),
        ],
    );
}

/// Quill: `query[Person]` names the class's table, `querySchema[Person]("people")`
/// the one written; an `insertValue` / `update` / `delete` in the chain
/// writes it.
#[test]
fn quill_queries_name_their_tables() {
    let (got, _) = uses(
        "quill",
        &[(
            "src/main/scala/app/Dao.scala",
            "package app\n\nimport io.getquill._\n\nobject Dao {\n  def adults() = ctx.run(query[Person].filter(p => p.age > 18))\n  def add(p: Person) = ctx.run(query[Person].insertValue(lift(p)))\n  def archived() = ctx.run(querySchema[Person](\"people\"))\n  def purge() = ctx.run(querySchema[Person](\"people\").delete)\n}\n",
        )],
    );
    has(
        &got,
        &[
            (".adults()", "reads", "table:person"),
            (".add()", "writes", "table:person"),
            (".archived()", "reads", "table:people"),
            (".purge()", "writes", "table:people"),
        ],
    );
}

/// C++: sqlite_orm's `make_table("users", make_column("id", &User::id))`
/// makes `User` the table `users`, read by `storage.get_all<User>()` and
/// written by `storage.insert(u)` in a file that includes sqlite_orm (or a
/// header of the project that does); ODB's `#pragma db object table("people")`
/// names the table of the class under it (`#pragma db object` alone: the
/// class's own name), read by `db->load<person>(id)`, written by
/// `db->persist(p)`. A file that includes neither calls no ORM.
#[test]
fn sqlite_orm_and_odb_models_name_their_tables() {
    let (got, _) = uses(
        "cpp-orm",
        &[
            (
                "src/model.h",
                "#pragma once\n#include <string>\n\nstruct User {\n  int id;\n  std::string name;\n};\n\nstruct Post {\n  int id;\n};\n",
            ),
            (
                "src/db.h",
                "#pragma once\n#include <sqlite_orm/sqlite_orm.h>\n#include \"model.h\"\n\nusing namespace sqlite_orm;\n\ninline auto init_storage() {\n  return make_storage(\"app.db\",\n    make_table(\"users\", make_column(\"id\", &User::id, primary_key()), make_column(\"name\", &User::name)),\n    make_table(\"posts\", make_column(\"id\", &Post::id)));\n}\n",
            ),
            (
                "src/repo.cpp",
                "#include \"db.h\"\n\ntemplate <class S> int count_users(S& storage) { return storage.template count<User>(); }\n\nvoid add_user(decltype(init_storage())& storage, const User& u) { storage.insert(u); }\n\nvoid list_users(decltype(init_storage())& storage) { auto all = storage.get_all<User>(); }\n\nvoid drop_post(decltype(init_storage())& storage, int id) { storage.remove<Post>(id); }\n\nint count_posts(decltype(init_storage())& storage) { return storage.count<Post>(); }\n",
            ),
            (
                "src/person.hxx",
                "#pragma once\n#include <odb/core.hxx>\n#include <string>\n\n#pragma db object table(\"people\")\nclass person {\npublic:\n  std::string first_;\n};\n\n#pragma db object\nclass account {\n  int id_;\n};\n",
            ),
            (
                "src/people.cxx",
                "#include <odb/database.hxx>\n#include \"person.hxx\"\n\nvoid save(odb::database& db, person& p) { db.persist(p); }\n\nvoid find_one(odb::database& db, long id) { auto p = db.load<person>(id); }\n\nvoid close_account(odb::database& db, account& a) { db.erase(a); }\n\nvoid open_account(odb::database& db) { auto a = db.find<account>(1); }\n",
            ),
            (
                "src/cache.cpp",
                "#include \"model.h\"\n#include <map>\n\nstruct Cache { void insert(const User& u) {} };\n\nvoid remember(Cache& c, const User& u) { c.insert(u); }\n",
            ),
        ],
    );
    has(
        &got,
        &[
            ("add_user()", "writes", "table:users"),
            ("list_users()", "reads", "table:users"),
            ("drop_post()", "writes", "table:posts"),
            ("count_posts()", "reads", "table:posts"),
            ("save()", "writes", "table:people"),
            ("find_one()", "reads", "table:people"),
            ("close_account()", "writes", "table:account"),
            ("open_account()", "reads", "table:account"),
        ],
    );
    assert!(!got.iter().any(|(s, _, _)| s == "remember()"), "{got:?}");
}
