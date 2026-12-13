//! Concurrency goldens: per language, a small project whose functions touch
//! state on another thread, under a lock or in unsafe code, built for real;
//! the keys the source proves on the `reads` / `writes` edges (`concurrent`,
//! `locked`, `unsafe`), the `spawns` edges, the `sync` / `guarded_by` of state
//! nodes, and what the source does not prove (a lock let go, a lock around a
//! spawn, a callback run where it is called).

use std::path::PathBuf;

use graphlore_engine::{build_graph, BuildOptions};
use serde_json::Value;

fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("graphlore-conc-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (rel, src) in files {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, src).unwrap();
    }
    dir
}

fn build(name: &str, files: &[(&str, &str)]) -> Value {
    let dir = project(name, files);
    let (g, _) = build_graph(&BuildOptions::new(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    g
}

fn label(g: &Value, id: &str) -> String {
    g["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == id)
        .map(|n| n["label"].as_str().unwrap().trim_start_matches('.').to_string())
        .unwrap_or_default()
}

/// The edge `source -relation-> target` by labels (`run()`, `counter`).
fn edge<'g>(g: &'g Value, source: &str, relation: &str, target: &str) -> Option<&'g Value> {
    g["links"].as_array().unwrap().iter().find(|e| {
        e["relation"] == relation
            && label(g, e["source"].as_str().unwrap()) == source
            && label(g, e["target"].as_str().unwrap()) == target
    })
}

#[track_caller]
fn keys(g: &Value, source: &str, relation: &str, target: &str) -> (Option<String>, bool, bool) {
    let e = edge(g, source, relation, target)
        .unwrap_or_else(|| panic!("no {source} -{relation}-> {target}"));
    (
        e.get("concurrent").and_then(Value::as_str).map(str::to_string),
        e.get("locked") == Some(&Value::Bool(true)),
        e.get("unsafe") == Some(&Value::Bool(true)),
    )
}

#[track_caller]
fn sync(g: &Value, state: &str) -> Option<String> {
    let n = g["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["label"] == state && n.get("kind").is_some())
        .unwrap_or_else(|| panic!("no state {state}"));
    n.get("sync").and_then(Value::as_str).map(str::to_string)
}

#[track_caller]
fn spawns(g: &Value, source: &str, target: &str) -> Option<String> {
    edge(g, source, "spawns", target).map(|e| e["context"].as_str().unwrap().to_string())
}

#[test]
fn go_goroutines_locks_and_synchronized_state() {
    let g = build(
        "go",
        &[(
            "a.go",
            "package main\n\nimport (\n\t\"sync\"\n\t\"sync/atomic\"\n)\n\n\
             var hits int\nvar total int\nvar after int\nvar outside int\nvar plain int\n\
             var mu sync.Mutex\nvar rw sync.RWMutex\nvar ops atomic.Int64\n\
             var jobs = make(chan int)\nvar seen sync.Map\nvar once sync.Once\n\n\
             type Server struct {\n\tmu    sync.Mutex\n\tcount int\n}\n\n\
             func worker(n int) { hits += n }\n\n\
             func (s *Server) serve() { s.count++ }\n\n\
             func spawnClosure() {\n\tgo func() {\n\t\thits++\n\t}()\n}\n\n\
             func spawnNamed(s *Server) {\n\tgo worker(1)\n\tgo s.serve()\n}\n\n\
             func lockPair() {\n\tmu.Lock()\n\ttotal = 1\n\tmu.Unlock()\n\tafter = 2\n}\n\n\
             func lockDefer() {\n\trw.RLock()\n\tdefer rw.RUnlock()\n\t_ = plain\n}\n\n\
             func lockAroundSpawn() {\n\tmu.Lock()\n\tgo func() {\n\t\toutside = 1\n\t}()\n\tmu.Unlock()\n}\n\n\
             func local() {\n\tgo func() {\n\t\tplain := 3\n\t\t_ = plain\n\t}()\n}\n",
        )],
    );
    // a write in a goroutine's closure, without a lock
    assert_eq!(
        keys(&g, "spawnClosure()", "writes", "hits"),
        (Some("goroutine".into()), false, false)
    );
    // a function run by `go`: a spawn beside the call; its own writes carry
    // no key (what runs it is the spawn edge's to say)
    assert_eq!(spawns(&g, "spawnNamed()", "worker()").as_deref(), Some("goroutine"));
    assert_eq!(spawns(&g, "spawnNamed()", "serve()").as_deref(), Some("goroutine"));
    assert!(edge(&g, "spawnNamed()", "calls", "worker()").is_some());
    assert_eq!(keys(&g, "worker()", "writes", "hits"), (None, false, false));
    // between Lock and Unlock; not after
    assert_eq!(keys(&g, "lockPair()", "writes", "total"), (None, true, false));
    assert_eq!(keys(&g, "lockPair()", "writes", "after"), (None, false, false));
    // `defer rw.RUnlock()` holds the read lock to the end of the block
    assert_eq!(keys(&g, "lockDefer()", "reads", "plain"), (None, true, false));
    // a lock around a spawn does not hold in the goroutine: it runs after
    assert_eq!(
        keys(&g, "lockAroundSpawn()", "writes", "outside"),
        (Some("goroutine".into()), false, false)
    );
    // a local of the closure is no state
    assert!(edge(&g, "local()", "reads", "plain").is_none());
    // the declarations that synchronize themselves
    assert_eq!(sync(&g, "mu").as_deref(), Some("mutex"));
    assert_eq!(sync(&g, "rw").as_deref(), Some("mutex"));
    assert_eq!(sync(&g, "ops").as_deref(), Some("atomic"));
    assert_eq!(sync(&g, "jobs").as_deref(), Some("channel"));
    assert_eq!(sync(&g, "seen").as_deref(), Some("concurrent"));
    assert_eq!(sync(&g, "once").as_deref(), Some("once"));
    assert_eq!(sync(&g, "hits"), None);
    assert_eq!(sync(&g, "count"), None);
}

#[test]
fn go_an_unlock_on_a_path_that_returns_keeps_the_lock_after_it() {
    let g = build(
        "go_early",
        &[(
            "a.go",
            "package main\n\nimport \"sync\"\n\nvar mu sync.Mutex\nvar n int\nvar after int\n\n\
             func put(err error) error {\n\tmu.Lock()\n\tif err != nil {\n\t\tmu.Unlock()\n\t\treturn err\n\t}\n\
             \tn = 1\n\tmu.Unlock()\n\tafter = 2\n\treturn nil\n}\n",
        )],
    );
    assert_eq!(keys(&g, "put()", "writes", "n"), (None, true, false));
    assert_eq!(keys(&g, "put()", "writes", "after"), (None, false, false));
}

#[test]
fn java_threads_executors_and_monitors() {
    let g = build(
        "java",
        &[(
            "app/Counter.java",
            "package app;\n\nimport java.util.concurrent.*;\nimport java.util.concurrent.atomic.AtomicInteger;\n\
             import java.util.concurrent.locks.ReentrantLock;\n\n\
             class Counter {\n\
             \x20 static int hits;\n  static int queued;\n  static int synced;\n  static int held;\n  static int later;\n  static int called;\n\
             \x20 @GuardedBy(\"this\") int guarded;\n  volatile boolean stop;\n  final AtomicInteger ops = new AtomicInteger();\n\
             \x20 final ConcurrentHashMap<String, Integer> seen = new ConcurrentHashMap<>();\n\
             \x20 final ReentrantLock lock = new ReentrantLock();\n  ExecutorService executor;\n  JdbcTemplate jdbcTemplate;\n\n\
             \x20 void inc() { hits++; }\n\
             \x20 void spawn() {\n    new Thread(() -> { hits++; }).start();\n    new Thread(this::inc).start();\n  }\n\
             \x20 void submit() { executor.submit(() -> queued++); }\n\
             \x20 void callback() { jdbcTemplate.execute(() -> called++); }\n\
             \x20 synchronized void syncMethod() { synced = 1; }\n\
             \x20 void syncBlock() { synchronized (this) { synced = 2; } }\n\
             \x20 void explicit() {\n    lock.lock();\n    try { held = 1; } finally { lock.unlock(); }\n    later = 1;\n  }\n\
             }\n",
        )],
    );
    assert_eq!(keys(&g, "spawn()", "writes", "hits"), (Some("thread".into()), false, false));
    assert_eq!(spawns(&g, "spawn()", "inc()").as_deref(), Some("thread"));
    assert_eq!(keys(&g, "submit()", "writes", "queued"), (Some("task".into()), false, false));
    // a template's `execute` runs its callback where it is called
    assert_eq!(keys(&g, "callback()", "writes", "called"), (None, false, false));
    assert_eq!(keys(&g, "syncMethod()", "writes", "synced"), (None, true, false));
    assert_eq!(keys(&g, "syncBlock()", "writes", "synced"), (None, true, false));
    // `lock()` then a `try` whose `finally` lets go: held inside, not after
    assert_eq!(keys(&g, "explicit()", "writes", "held"), (None, true, false));
    assert_eq!(keys(&g, "explicit()", "writes", "later"), (None, false, false));
    assert_eq!(sync(&g, "stop").as_deref(), Some("volatile"));
    assert_eq!(sync(&g, "ops").as_deref(), Some("atomic"));
    assert_eq!(sync(&g, "seen").as_deref(), Some("concurrent"));
    assert_eq!(sync(&g, "lock").as_deref(), Some("mutex"));
    assert_eq!(sync(&g, "hits"), None);
    let guarded = g["nodes"].as_array().unwrap().iter().find(|n| n["label"] == "guarded").unwrap();
    assert_eq!(guarded["guarded_by"], "this");
}

#[test]
fn csharp_tasks_locks_and_unsafe_code() {
    let g = build(
        "csharp",
        &[(
            "Counter.cs",
            "using System.Collections.Concurrent;\nusing System.Runtime.CompilerServices;\n\
             using System.Threading;\nusing System.Threading.Tasks;\n\n\
             class Counter {\n\
             \x20 static int hits;\n  static int locked;\n  static int marked;\n  static int gated;\n  static int waited;\n  static int raw;\n\
             \x20 [ThreadStatic] static int perThread;\n  static volatile bool stop;\n\
             \x20 static readonly ConcurrentDictionary<string, int> Seen = new ConcurrentDictionary<string, int>();\n\
             \x20 static readonly object Gate = new object();\n  static readonly SemaphoreSlim Sem = new SemaphoreSlim(1);\n\n\
             \x20 static void Work() { hits++; }\n\
             \x20 static void Spawn() {\n    Task.Run(() => { hits++; });\n    Task.Run(Work);\n    new Thread(Work).Start();\n    Parallel.For(0, 4, i => { hits += i; });\n  }\n\
             \x20 static void Locked() { lock (Gate) { locked = 1; } }\n\
             \x20 [MethodImpl(MethodImplOptions.Synchronized)]\n  static void Marked() { marked = 1; }\n\
             \x20 static async Task Gated() {\n    await Sem.WaitAsync();\n    try { gated = 1; } finally { Sem.Release(); }\n  }\n\
             \x20 static void Waited(Task t) {\n    t.Wait();\n    waited = 1;\n  }\n\
             \x20 static unsafe void Raw(int* p) { raw = *p; }\n\
             \x20 static void Block(int* p) { unsafe { raw = 2; } }\n\
             }\n",
        )],
    );
    assert_eq!(keys(&g, "Spawn()", "writes", "hits"), (Some("task".into()), false, false));
    assert_eq!(spawns(&g, "Spawn()", "Work()").as_deref(), Some("task"));
    assert_eq!(keys(&g, "Locked()", "writes", "locked"), (None, true, false));
    assert_eq!(keys(&g, "Marked()", "writes", "marked"), (None, true, false));
    assert_eq!(keys(&g, "Gated()", "writes", "gated"), (None, true, false));
    // a task waited for is no lock: nothing lets it go
    assert_eq!(keys(&g, "Waited()", "writes", "waited"), (None, false, false));
    assert_eq!(keys(&g, "Raw()", "writes", "raw"), (None, false, true));
    assert_eq!(keys(&g, "Block()", "writes", "raw"), (None, false, true));
    assert_eq!(sync(&g, "perThread").as_deref(), Some("thread_local"));
    assert_eq!(sync(&g, "stop").as_deref(), Some("volatile"));
    assert_eq!(sync(&g, "Seen").as_deref(), Some("concurrent"));
    assert_eq!(sync(&g, "Sem").as_deref(), Some("mutex"));
    assert_eq!(sync(&g, "Gate"), None);
}

#[test]
fn rust_spawns_guards_and_unsafe_statics() {
    let g = build(
        "rust",
        &[(
            "src/lib.rs",
            "use std::sync::atomic::AtomicUsize;\nuse std::sync::{Mutex, OnceLock};\nuse std::thread;\n\n\
             static mut COUNT: u32 = 0;\nstatic mut LATER: u32 = 0;\n\
             static TOTAL: Mutex<u32> = Mutex::new(0);\nstatic OPS: AtomicUsize = AtomicUsize::new(0);\n\
             static CONFIG: OnceLock<String> = OnceLock::new();\n\n\
             fn worker() {\n    unsafe {\n        COUNT += 1;\n    }\n}\n\n\
             unsafe fn raw() {\n    COUNT = 2;\n}\n\n\
             pub fn spawn() {\n    thread::spawn(worker);\n    thread::spawn(move || unsafe {\n        COUNT += 1;\n    });\n}\n\n\
             pub async fn tasks() {\n    tokio::spawn(async move {\n        unsafe { COUNT = 3; }\n    });\n}\n\n\
             pub fn guarded() {\n    let g = TOTAL.lock().unwrap();\n    unsafe { COUNT = 4; }\n    drop(g);\n    unsafe { LATER = 1; }\n}\n",
        )],
    );
    assert_eq!(spawns(&g, "spawn()", "worker()").as_deref(), Some("thread"));
    assert_eq!(keys(&g, "spawn()", "writes", "COUNT"), (Some("thread".into()), false, true));
    assert_eq!(keys(&g, "tasks()", "writes", "COUNT"), (Some("task".into()), false, true));
    assert_eq!(keys(&g, "worker()", "writes", "COUNT"), (None, false, true));
    assert_eq!(keys(&g, "raw()", "writes", "COUNT"), (None, false, true));
    // a guard holds its lock to `drop(g)`
    assert_eq!(keys(&g, "guarded()", "writes", "COUNT"), (None, true, true));
    assert_eq!(keys(&g, "guarded()", "writes", "LATER"), (None, false, true));
    assert_eq!(sync(&g, "TOTAL").as_deref(), Some("mutex"));
    assert_eq!(sync(&g, "OPS").as_deref(), Some("atomic"));
    assert_eq!(sync(&g, "CONFIG").as_deref(), Some("once"));
    assert_eq!(sync(&g, "COUNT"), None);
}

#[test]
fn c_pthreads_paired_locks_and_synchronized_state() {
    let g = build(
        "c",
        &[(
            "a.c",
            "#include <pthread.h>\n#include <stdatomic.h>\n\n\
             int hits;\nint total;\nint after;\nint spun;\nint early;\n\
             pthread_mutex_t mu;\natomic_int ops;\nstatic __thread int mine;\nvolatile int flag;\n\
             struct pool { int mutex_held; int jobs; };\nstruct pool p;\n\n\
             void *worker(void *arg) { hits++; return 0; }\n\n\
             void start(void) {\n    pthread_t t;\n    pthread_create(&t, NULL, worker, NULL);\n}\n\n\
             void start_cast(void) {\n    pthread_t t;\n    pthread_create(&t, 0, (void *(*)(void *)) worker, 0);\n}\n\n\
             void lock_pair(void) {\n    pthread_mutex_lock(&mu);\n    total = 1;\n    pthread_mutex_unlock(&mu);\n    after = 2;\n}\n\n\
             void spin_pair(int *l) {\n    ngx_spinlock(l, 1, 2048);\n    spun = 1;\n    ngx_unlock(l);\n}\n\n\
             void unpaired(void) {\n    pthread_mutex_lock(&mu);\n    early = 1;\n}\n\n\
             void clocked(void) {\n    clock_lock(&mu);\n    after = 3;\n}\n\n\
             int tl;\nint stamp;\nint late;\nint cached;\n\n\
             int qn;\nint qafter;\n\n\
             void *cycle(void *tp) {\n    if (ngx_thread_mutex_lock(&mu, 0) != 0) {\n        return 0;\n    }\n    while (qn == 0) {\n        if (wait(&mu) != 0) {\n            ngx_thread_mutex_unlock(&mu, 0);\n            return 0;\n        }\n    }\n    qn = 1;\n    if (ngx_thread_mutex_unlock(&mu, 0) != 0) {\n        return 0;\n    }\n    qafter = 1;\n    return 0;\n}\n\n\
             void timed(void) {\n    if (!ngx_trylock(&tl)) {\n        return;\n    }\n    if (cached) {\n        ngx_unlock(&tl);\n        return;\n    }\n    stamp = 1;\n    ngx_unlock(&tl);\n    late = 1;\n}\n",
        )],
    );
    assert_eq!(spawns(&g, "start()", "worker()").as_deref(), Some("thread"));
    assert_eq!(spawns(&g, "start_cast()", "worker()").as_deref(), Some("thread"));
    // between the lock and its release; not after it
    assert_eq!(keys(&g, "lock_pair()", "writes", "total"), (None, true, false));
    assert_eq!(keys(&g, "lock_pair()", "writes", "after"), (None, false, false));
    assert_eq!(keys(&g, "spin_pair()", "writes", "spun"), (None, true, false));
    // a call that names a lock counts only when its release follows
    assert_eq!(keys(&g, "unpaired()", "writes", "early"), (None, false, false));
    assert_eq!(keys(&g, "clocked()", "writes", "after"), (None, false, false));
    // past a trylock whose failure leaves, the lock is held; an unlock on a
    // path that returns does not let it go for what follows
    assert_eq!(keys(&g, "timed()", "writes", "stamp"), (None, true, false));
    assert_eq!(keys(&g, "timed()", "writes", "late"), (None, false, false));
    // a lock taken, and let go, in an `if` that leaves when it fails
    assert_eq!(keys(&g, "cycle()", "writes", "qn"), (None, true, false));
    assert_eq!(keys(&g, "cycle()", "writes", "qafter"), (None, false, false));
    assert_eq!(sync(&g, "mu").as_deref(), Some("mutex"));
    assert_eq!(sync(&g, "ops").as_deref(), Some("atomic"));
    assert_eq!(sync(&g, "mine").as_deref(), Some("thread_local"));
    assert_eq!(sync(&g, "flag").as_deref(), Some("volatile"));
    assert_eq!(sync(&g, "hits"), None);
    // a field whose name says mutex is no mutex
    assert_eq!(sync(&g, "mutex_held"), None);
}

#[test]
fn cpp_threads_guards_and_guarded_fields() {
    let g = build(
        "cpp",
        &[(
            "a.cpp",
            "#include <thread>\n#include <mutex>\n#include <atomic>\n#include <future>\n\n\
             int hits;\nint total;\nint after;\nint task_done;\nint deferred;\nint called;\n\
             std::mutex mu;\nstd::atomic<int> ops;\nthread_local int mine;\n\n\
             class Counter {\n  public:\n    void bump();\n    std::mutex mu_;\n    int n_ GUARDED_BY(mu_);\n};\n\n\
             void worker() { hits++; }\n\n\
             void start() {\n    std::thread t(worker);\n    t.join();\n}\n\n\
             void start_lambda() {\n    std::thread t([] { hits = 2; });\n    t.join();\n}\n\n\
             void start_async() {\n    auto f = std::async(std::launch::async, [] { task_done = 1; });\n}\n\n\
             void guard() {\n    std::lock_guard<std::mutex> g(mu);\n    total = 1;\n}\n\n\
             void method_pair() {\n    mu.lock();\n    total = 2;\n    mu.unlock();\n    after = 1;\n}\n\n\
             void defer() {\n    std::unique_lock<std::mutex> l(mu, std::defer_lock);\n    deferred = 1;\n}\n\n\
             void plain() {\n    called = 1;\n}\n",
        )],
    );
    assert_eq!(spawns(&g, "start()", "worker()").as_deref(), Some("thread"));
    assert_eq!(keys(&g, "start_lambda()", "writes", "hits"), (Some("thread".into()), false, false));
    assert_eq!(
        keys(&g, "start_async()", "writes", "task_done"),
        (Some("task".into()), false, false)
    );
    // a guard holds its lock to the block's end
    assert_eq!(keys(&g, "guard()", "writes", "total"), (None, true, false));
    assert_eq!(keys(&g, "method_pair()", "writes", "total"), (None, true, false));
    assert_eq!(keys(&g, "method_pair()", "writes", "after"), (None, false, false));
    // a guard made with `std::defer_lock` holds nothing yet
    assert_eq!(keys(&g, "defer()", "writes", "deferred"), (None, false, false));
    assert_eq!(keys(&g, "plain()", "writes", "called"), (None, false, false));
    assert_eq!(sync(&g, "mu").as_deref(), Some("mutex"));
    assert_eq!(sync(&g, "ops").as_deref(), Some("atomic"));
    assert_eq!(sync(&g, "mine").as_deref(), Some("thread_local"));
    let n = g["nodes"].as_array().unwrap().iter().find(|n| n["label"] == "n_").unwrap();
    assert_eq!(n["guarded_by"], "mu_");
}

#[test]
fn other_languages_carry_no_concurrency_keys() {
    let g = build(
        "python",
        &[(
            "app.py",
            "import threading\n\nhits = 0\nlock = threading.Lock()\n\n\
             def work():\n    global hits\n    with lock:\n        hits += 1\n\n\
             def spawn():\n    threading.Thread(target=work).start()\n",
        )],
    );
    for e in g["links"].as_array().unwrap() {
        assert!(e.get("concurrent").is_none() && e.get("locked").is_none(), "{e}");
        assert_ne!(e["relation"], "spawns");
    }
    assert!(g["nodes"].as_array().unwrap().iter().all(|n| n.get("sync").is_none()));
}

/// Whether `source -writes-> target` says `fresh`: it writes through a local
/// that holds an object made in its function and handed nowhere yet.
#[track_caller]
fn fresh(g: &Value, source: &str, target: &str) -> bool {
    let e = edge(g, source, "writes", target)
        .unwrap_or_else(|| panic!("no {source} -writes-> {target}"));
    e.get("fresh") == Some(&Value::Bool(true))
}

#[test]
fn writes_through_a_fresh_local_until_it_escapes() {
    let g = build(
        "fresh-go",
        &[(
            "p.go",
            "package p\n\ntype Host struct {\n\tName  string\n\tCount int\n\tTag   string\n\tPort  int\n\tMode  int\n}\n\n\
             func build() *Host {\n\th := new(Host)\n\th.Name = \"a\"\n\treturn h\n}\n\n\
             func copyOf(src *Host) *Host {\n\th := &Host{}\n\t*h = *src\n\th.Count = 1\n\treturn h\n}\n\n\
             func publish(list []*Host) []*Host {\n\th := &Host{}\n\tlist = append(list, h)\n\th.Tag = \"x\"\n\treturn list\n}\n\n\
             func spawned() {\n\th := Host{}\n\tgo func() {\n\t\th.Port = 1\n\t}()\n}\n\n\
             func viaParam(h *Host) {\n\th.Mode = 1\n}\n",
        )],
    );
    assert!(fresh(&g, "build()", "Name"));
    // (`*h = *src` writes through `h`, hands it nowhere)
    assert!(fresh(&g, "copyOf()", "Count"));
    // stored in a slice first, run in a goroutine, a parameter: shared
    assert!(!fresh(&g, "publish()", "Tag"));
    assert!(!fresh(&g, "spawned()", "Port"));
    assert!(!fresh(&g, "viaParam()", "Mode"));

    let g = build(
        "fresh-java",
        &[(
            "Use.java",
            "import java.util.List;\n\nclass Box { int a; int b; int c; }\n\nclass Use {\n\
             \x20 Box make() { Box x = new Box(); x.a = 1; return x; }\n\
             \x20 void give(List<Box> l) { var y = new Box(); l.add(y); y.b = 2; }\n\
             \x20 void param(Box z) { z.c = 3; }\n}\n",
        )],
    );
    assert!(fresh(&g, "make()", "a"));
    assert!(!fresh(&g, "give()", "b"));
    assert!(!fresh(&g, "param()", "c"));

    let g = build(
        "fresh-cs",
        &[(
            "Use.cs",
            "using System.Collections.Generic;\n\nclass Box { public int A; public int B; public int C; }\n\nclass Use {\n\
             \x20 Box Make() { var x = new Box(); x.A = 1; return x; }\n\
             \x20 void Give(List<Box> l) { Box y = new(); l.Add(y); y.B = 2; }\n\
             \x20 void Param(Box z) { z.C = 3; }\n}\n",
        )],
    );
    assert!(fresh(&g, "Make()", "A"));
    assert!(!fresh(&g, "Give()", "B"));
    assert!(!fresh(&g, "Param()", "C"));
}
