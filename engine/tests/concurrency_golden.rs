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
fn python_threads_executors_tasks_and_locks() {
    let g = build(
        "python",
        &[(
            "app.py",
            "import asyncio\nimport queue\nimport threading\n\n\
             hits = 0\ntotal = 0\nafter = 0\nticks = 0\nseen = 0\n\
             lock = threading.Lock()\nrlock = threading.RLock()\njobs = queue.Queue()\n\
             local = threading.local()\n\n\
             def work():\n    global hits\n    hits += 1\n\n\
             def spawn(ex):\n    threading.Thread(target=work).start()\n    ex.submit(work)\n\n\
             def closure():\n    threading.Thread(target=lambda: print(ticks)).start()\n\n\
             def guarded():\n    global total\n    with lock:\n        total = 1\n\n\
             def paired():\n    global after, seen\n    rlock.acquire()\n    seen = 1\n    rlock.release()\n    after = 2\n\n\
             async def tick():\n    global ticks\n    ticks += 1\n\n\
             async def main():\n    asyncio.create_task(tick())\n",
        )],
    );
    // the target of a thread and a function handed to an executor
    assert_eq!(spawns(&g, "spawn()", "work()").as_deref(), Some("thread"));
    // a lambda handed to a thread runs on it
    assert_eq!(keys(&g, "closure()", "reads", "ticks"), (Some("thread".into()), false, false));
    // `with lock:` and acquire … release
    assert_eq!(keys(&g, "guarded()", "writes", "total"), (None, true, false));
    assert_eq!(keys(&g, "paired()", "writes", "seen"), (None, true, false));
    assert_eq!(keys(&g, "paired()", "writes", "after"), (None, false, false));
    // an asyncio task: one thread runs every task in turn
    assert_eq!(spawns(&g, "main()", "tick()").as_deref(), Some("coroutine"));
    assert_eq!(sync(&g, "lock").as_deref(), Some("mutex"));
    assert_eq!(sync(&g, "rlock").as_deref(), Some("mutex"));
    assert_eq!(sync(&g, "jobs").as_deref(), Some("channel"));
    assert_eq!(sync(&g, "local").as_deref(), Some("thread_local"));
    assert_eq!(sync(&g, "hits"), None);
}

#[test]
fn kotlin_threads_coroutines_and_synchronized() {
    let g = build(
        "kotlin",
        &[(
            "A.kt",
            "import java.util.concurrent.atomic.AtomicInteger\n\
             import java.util.concurrent.locks.ReentrantLock\n\
             import kotlin.concurrent.thread\n\n\
             class Counter {\n    var hits = 0\n    var total = 0\n    var after = 0\n    var seen = 0\n    var step = 0\n\
             \x20   @Volatile var flag = false\n    val ops = AtomicInteger()\n    val lock = ReentrantLock()\n\
             \x20   val config by lazy { 1 }\n\n\
             \x20   fun spawn() {\n        thread { hits++ }\n    }\n\n\
             \x20   fun launchIt(scope: CoroutineScope) {\n        scope.launch { step++ }\n    }\n\n\
             \x20   fun guarded() {\n        synchronized(this) { total = 1 }\n    }\n\n\
             \x20   fun withIt() {\n        lock.withLock { seen = 1 }\n    }\n\n\
             \x20   fun paired() {\n        lock.lock()\n        try {\n            after = 1\n        } finally {\n            lock.unlock()\n        }\n        step = 2\n    }\n\n\
             \x20   @Synchronized\n    fun whole() {\n        hits = 3\n    }\n}\n",
        )],
    );
    assert_eq!(keys(&g, "spawn()", "writes", "hits"), (Some("thread".into()), false, false));
    assert_eq!(keys(&g, "launchIt()", "writes", "step"), (Some("task".into()), false, false));
    assert_eq!(keys(&g, "guarded()", "writes", "total"), (None, true, false));
    assert_eq!(keys(&g, "withIt()", "writes", "seen"), (None, true, false));
    assert_eq!(keys(&g, "paired()", "writes", "after"), (None, true, false));
    assert_eq!(keys(&g, "paired()", "writes", "step"), (None, false, false));
    assert_eq!(keys(&g, "whole()", "writes", "hits"), (None, true, false));
    assert_eq!(sync(&g, "flag").as_deref(), Some("volatile"));
    assert_eq!(sync(&g, "ops").as_deref(), Some("atomic"));
    assert_eq!(sync(&g, "lock").as_deref(), Some("mutex"));
    assert_eq!(sync(&g, "config").as_deref(), Some("once"));
    assert_eq!(sync(&g, "hits"), None);
}

#[test]
fn scala_futures_threads_and_synchronized() {
    let g = build(
        "scala",
        &[(
            "A.scala",
            "import java.util.concurrent.atomic.AtomicLong\nimport scala.collection.concurrent.TrieMap\n\n\
             class Counter {\n  var hits = 0\n  var total = 0\n  var after = 0\n  var step = 0\n\
             \x20 @volatile var flag = false\n  val ops = new AtomicLong()\n  val seen = TrieMap.empty[String, Int]\n\
             \x20 lazy val config = 1\n\n\
             \x20 def spawn(): Unit = {\n    Future { hits += 1 }\n  }\n\n\
             \x20 def thread(): Unit = {\n    new Thread(() => step += 1).start()\n  }\n\n\
             \x20 def guarded(): Unit = {\n    this.synchronized { total = 1 }\n  }\n\n\
             \x20 def paired(lock: java.util.concurrent.locks.Lock): Unit = {\n    lock.lock()\n    after = 1\n    lock.unlock()\n    step = 2\n  }\n}\n",
        )],
    );
    assert_eq!(keys(&g, "spawn()", "writes", "hits"), (Some("task".into()), false, false));
    assert_eq!(keys(&g, "thread()", "writes", "step"), (Some("thread".into()), false, false));
    assert_eq!(keys(&g, "guarded()", "writes", "total"), (None, true, false));
    assert_eq!(keys(&g, "paired()", "writes", "after"), (None, true, false));
    assert_eq!(sync(&g, "flag").as_deref(), Some("volatile"));
    assert_eq!(sync(&g, "ops").as_deref(), Some("atomic"));
    assert_eq!(sync(&g, "seen").as_deref(), Some("concurrent"));
    assert_eq!(sync(&g, "config").as_deref(), Some("once"));
    assert_eq!(sync(&g, "hits"), None);
}

#[test]
fn swift_dispatch_tasks_locks_and_actors() {
    let g = build(
        "swift",
        &[(
            "A.swift",
            "import Foundation\n\n\
             final class Counter {\n    var hits = 0\n    var total = 0\n    var after = 0\n    var seen = 0\n    var step = 0\n\
             \x20   let lock = NSLock()\n    let queue = DispatchQueue(label: \"q\")\n\n\
             \x20   func spawn() {\n        DispatchQueue.global().async { self.hits += 1 }\n    }\n\n\
             \x20   func task() {\n        Task { self.step += 1 }\n    }\n\n\
             \x20   func guarded() {\n        lock.withLock { self.total = 1 }\n    }\n\n\
             \x20   func onQueue() {\n        queue.sync { self.seen = 1 }\n    }\n\n\
             \x20   func around() {\n        try? lock.around { self.total = 2 }\n    }\n\n\
             \x20   func deferred() {\n        lock.lock()\n        defer { lock.unlock() }\n        self.after = 1\n    }\n\n\
             \x20   func paired() {\n        lock.lock()\n        self.seen = 2\n        lock.unlock()\n        self.step = 2\n    }\n}\n\n\
             actor Store {\n    var items = 0\n}\n",
        )],
    );
    assert_eq!(keys(&g, "spawn()", "writes", "hits"), (Some("thread".into()), false, false));
    assert_eq!(keys(&g, "task()", "writes", "step"), (Some("task".into()), false, false));
    assert_eq!(keys(&g, "guarded()", "writes", "total"), (None, true, false));
    assert_eq!(keys(&g, "onQueue()", "writes", "seen"), (None, true, false));
    // a closure handed to a method of a lock runs under it
    assert_eq!(keys(&g, "around()", "writes", "total"), (None, true, false));
    assert_eq!(keys(&g, "deferred()", "writes", "after"), (None, true, false));
    assert_eq!(keys(&g, "paired()", "writes", "seen"), (None, true, false));
    assert_eq!(keys(&g, "paired()", "writes", "step"), (None, false, false));
    assert_eq!(sync(&g, "lock").as_deref(), Some("mutex"));
    assert_eq!(sync(&g, "items").as_deref(), Some("actor"));
    assert_eq!(sync(&g, "hits"), None);
}

#[test]
fn ruby_threads_and_synchronize() {
    let g = build(
        "ruby",
        &[(
            "a.rb",
            "class Counter\n  def initialize\n    @hits = 0\n    @total = 0\n    @after = 0\n    @step = 0\n\
             \x20   @mutex = Mutex.new\n    @jobs = Queue.new\n    @ops = Concurrent::AtomicFixnum.new\n  end\n\n\
             \x20 def spawn\n    Thread.new { @hits += 1 }\n  end\n\n\
             \x20 def guarded\n    @mutex.synchronize { @total = 1 }\n  end\n\n\
             \x20 def helper\n    with_mutex do\n      @total = 2\n    end\n  end\n\n\
             \x20 def paired\n    @mutex.lock\n    @after = 1\n    @mutex.unlock\n    @step = 2\n  end\nend\n",
        )],
    );
    assert_eq!(keys(&g, "spawn()", "writes", "@hits"), (Some("thread".into()), false, false));
    assert_eq!(keys(&g, "guarded()", "writes", "@total"), (None, true, false));
    // a block handed to a method named after a lock
    assert_eq!(keys(&g, "helper()", "writes", "@total"), (None, true, false));
    assert_eq!(keys(&g, "paired()", "writes", "@after"), (None, true, false));
    assert_eq!(keys(&g, "paired()", "writes", "@step"), (None, false, false));
    assert_eq!(sync(&g, "@mutex").as_deref(), Some("mutex"));
    assert_eq!(sync(&g, "@jobs").as_deref(), Some("channel"));
    assert_eq!(sync(&g, "@ops").as_deref(), Some("atomic"));
    assert_eq!(sync(&g, "@hits"), None);
}

#[test]
fn javascript_locks_and_no_spawn_for_a_worker() {
    let g = build(
        "javascript",
        &[(
            "a.js",
            "let hits = 0;\nlet total = 0;\n\n\
             function start() {\n  const w = new Worker('./w.js');\n  hits++;\n}\n\n\
             async function guarded() {\n  await navigator.locks.request('x', async () => { total = 1; });\n}\n",
        )],
    );
    // a Worker runs a file in its own memory: no spawn of this file's code
    assert!(g["links"].as_array().unwrap().iter().all(|e| e["relation"] != "spawns"));
    assert_eq!(keys(&g, "start()", "writes", "hits"), (None, false, false));
    assert_eq!(keys(&g, "guarded()", "writes", "total"), (None, true, false));
}

#[test]
fn php_parallel_coroutines_and_locks() {
    let g = build(
        "php",
        &[(
            "a.php",
            "<?php\nclass Counter {\n    public int $hits = 0;\n    public int $total = 0;\n    public int $after = 0;\n\n\
             \x20   public function spawn($runtime) {\n        $runtime->run(function () { $this->hits++; });\n    }\n\n\
             \x20   public function coroutine() {\n        go(function () { $this->total++; });\n    }\n\n\
             \x20   public function paired($lock) {\n        $lock->lock();\n        $this->after = 1;\n        $lock->unlock();\n        $this->hits = 2;\n    }\n}\n",
        )],
    );
    assert_eq!(keys(&g, "spawn()", "writes", "hits"), (Some("thread".into()), false, false));
    assert_eq!(
        keys(&g, "coroutine()", "writes", "total"),
        (Some("coroutine".into()), false, false)
    );
    assert_eq!(keys(&g, "paired()", "writes", "after"), (None, true, false));
    assert_eq!(keys(&g, "paired()", "writes", "hits"), (None, false, false));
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

#[test]
fn fresh_locals_in_every_other_language() {
    // Python: a call of the file's own class, or of a name in CapWords, makes
    // a new object; a lowercase factory does not say so
    let g = build(
        "fresh-py",
        &[(
            "a.py",
            "class Box:\n    a: int = 0\n    b: int = 0\n    c: int = 0\n    d: int = 0\n\n\n\
             def make_box() -> Box:\n    return Box()\n\n\n\
             def make():\n    x = Box()\n    x.a = 1\n    return x\n\n\n\
             def give(items: list):\n    y = Box()\n    items.append(y)\n    y.b = 2\n\n\n\
             def param(z: Box):\n    z.c = 3\n\n\n\
             def factory():\n    w = make_box()\n    w.d = 4\n",
        )],
    );
    assert!(fresh(&g, "make()", "a"));
    assert!(!fresh(&g, "give()", "b"));
    assert!(!fresh(&g, "param()", "c"));
    assert!(!fresh(&g, "factory()", "d"));

    let g = build(
        "fresh-kt",
        &[(
            "A.kt",
            "class Box {\n    var a = 0\n    var b = 0\n    var c = 0\n    var d = 0\n}\n\n\
             fun makeBox(): Box = Box()\n\n\
             fun make(): Box {\n    val x = Box()\n    x.a = 1\n    return x\n}\n\n\
             fun give(items: MutableList<Box>) {\n    val y = Box()\n    items.add(y)\n    y.b = 2\n}\n\n\
             fun param(z: Box) {\n    z.c = 3\n}\n\n\
             fun factory() {\n    val w = makeBox()\n    w.d = 4\n}\n",
        )],
    );
    assert!(fresh(&g, "make()", "a"));
    assert!(!fresh(&g, "give()", "b"));
    assert!(!fresh(&g, "param()", "c"));
    assert!(!fresh(&g, "factory()", "d"));

    let g = build(
        "fresh-swift",
        &[(
            "A.swift",
            "class Box {\n    var a = 0\n    var b = 0\n    var c = 0\n    var d = 0\n}\n\n\
             func makeBox() -> Box {\n    return Box()\n}\n\n\
             func make() -> Box {\n    let x = Box()\n    x.a = 1\n    return x\n}\n\n\
             func give(items: inout [Box]) {\n    let y = Box()\n    items.append(y)\n    y.b = 2\n}\n\n\
             func param(z: Box) {\n    z.c = 3\n}\n\n\
             func factory() {\n    let w = makeBox()\n    w.d = 4\n}\n",
        )],
    );
    assert!(fresh(&g, "make()", "a"));
    assert!(!fresh(&g, "give()", "b"));
    assert!(!fresh(&g, "param()", "c"));
    assert!(!fresh(&g, "factory()", "d"));

    let g = build(
        "fresh-scala",
        &[(
            "A.scala",
            "class Box {\n  var a = 0\n  var b = 0\n  var c = 0\n}\n\n\
             object Use {\n  def make(): Box = {\n    val x = new Box()\n    x.a = 1\n    x\n  }\n\n\
             \x20 def give(items: scala.collection.mutable.Buffer[Box]): Unit = {\n    val y = new Box()\n    items += y\n    y.b = 2\n  }\n\n\
             \x20 def param(z: Box): Unit = {\n    z.c = 3\n  }\n}\n",
        )],
    );
    assert!(fresh(&g, "make()", "a"));
    assert!(!fresh(&g, "give()", "b"));
    assert!(!fresh(&g, "param()", "c"));

    let g = build(
        "fresh-js",
        &[(
            "a.js",
            "class Box {\n  a = 0;\n  b = 0;\n  c = 0;\n}\n\n\
             function make() {\n  const x = new Box();\n  x.a = 1;\n  return x;\n}\n\n\
             function give(items) {\n  const y = new Box();\n  items.push(y);\n  y.b = 2;\n}\n\n\
             /** @param {Box} z */\nfunction param(z) {\n  z.c = 3;\n}\n",
        )],
    );
    assert!(fresh(&g, "make()", "a"));
    assert!(!fresh(&g, "give()", "b"));

    let g = build(
        "fresh-php",
        &[(
            "a.php",
            "<?php\nclass Box {\n    public $a = 0;\n    public $b = 0;\n    public $c = 0;\n}\n\n\
             function make() {\n    $x = new Box();\n    $x->a = 1;\n    return $x;\n}\n\n\
             function give(array &$items) {\n    $y = new Box();\n    $items[] = $y;\n    $y->b = 2;\n}\n\n\
             function param(Box $z) {\n    $z->c = 3;\n}\n",
        )],
    );
    assert!(fresh(&g, "make()", "a"));
    assert!(!fresh(&g, "give()", "b"));
    assert!(!fresh(&g, "param()", "c"));
}

#[test]
fn a_local_held_by_a_closure_is_not_fresh() {
    // A closure written after the declaration can be stored and run once the
    // object has been handed on; the write before it is still fresh
    let g = build(
        "fresh-closure-swift",
        &[(
            "A.swift",
            "class Box {\n    var a = 0\n    var b = 0\n}\n\n\
             class Monitor {\n    var hook: () -> Void = {}\n}\n\n\
             func later(m: Monitor) -> Box {\n    let x = Box()\n    x.a = 1\n    m.hook = { x.b = 2 }\n    return x\n}\n",
        )],
    );
    assert!(fresh(&g, "later()", "a"));
    assert!(!fresh(&g, "later()", "b"));

    let g = build(
        "fresh-closure-js",
        &[(
            "a.js",
            "class Box {\n  a = 0;\n  b = 0;\n}\n\n\
             function later(hooks) {\n  const x = new Box();\n  x.a = 1;\n  hooks.push(() => { x.b = 2; });\n  return x;\n}\n",
        )],
    );
    assert!(fresh(&g, "later()", "a"));
    assert!(!fresh(&g, "later()", "b"));

    let g = build(
        "fresh-closure-go",
        &[(
            "a.go",
            "package a\n\ntype Box struct {\n\tA int\n\tB int\n}\n\n\
             func later(hooks *[]func()) *Box {\n\tx := &Box{}\n\tx.A = 1\n\t*hooks = append(*hooks, func() { x.B = 2 })\n\treturn x\n}\n",
        )],
    );
    assert!(fresh(&g, "later()", "A"));
    assert!(!fresh(&g, "later()", "B"));

    // Kotlin: a scope function (`let`, `apply`, `forEach`, …) runs its
    // closure in place and holds nothing; a nested class's constructor
    // (`Outer.Box()`) makes a new object
    let g = build(
        "fresh-closure-kt",
        &[(
            "A.kt",
            "class Outer {
    class Box {
        var a = 0
        var b = 0
        var c = 0
    }
}

             class Monitor {
    var hook: () -> Unit = {}
}

             fun later(m: Monitor, n: Int?): Outer.Box {
    val x = Outer.Box()
    n?.let { x.a = it }
    x.b = 1
    m.hook = { x.c = 2 }
    return x
}
",
        )],
    );
    assert!(fresh(&g, "later()", "a"));
    assert!(fresh(&g, "later()", "b"));
    assert!(!fresh(&g, "later()", "c"));
}

#[track_caller]
fn locked(g: &Value, source: &str, relation: &str, target: &str) -> bool {
    keys(g, source, relation, target).1
}

#[test]
fn a_call_under_a_lock_is_locked() {
    // A `calls` edge is `locked` when every site holds a lock, so what the
    // callee touches holds it too (`graphlore_race_candidates`: `caller_locked`)
    let g = build(
        "call-locked-go",
        &[(
            "a.go",
            "package a\n\nimport \"sync\"\n\ntype Pool struct {\n\tmu sync.Mutex\n\tn  int\n}\n\n\
             func (p *Pool) grow() {\n\tp.n++\n}\n\n\
             func (p *Pool) Add() {\n\tp.mu.Lock()\n\tp.grow()\n\tp.mu.Unlock()\n}\n\n\
             func (p *Pool) Free() {\n\tp.grow()\n}\n\n\
             func (p *Pool) shrink() {\n\tp.n--\n}\n\n\
             func (p *Pool) Start() {\n\tp.mu.Lock()\n\tgo p.shrink()\n\tp.mu.Unlock()\n}\n",
        )],
    );
    assert!(locked(&g, "Add()", "calls", "grow()"));
    assert!(!locked(&g, "Free()", "calls", "grow()"));
    // (the goroutine a function is handed to holds no lock taken around it)
    assert!(!locked(&g, "Start()", "calls", "shrink()"));

    let g = build(
        "call-locked-ruby",
        &[(
            "a.rb",
            "class Pool\n  def initialize\n    @mutex = Mutex.new\n    @spawned = 0\n  end\n\n\
             \x20 def add\n    @mutex.synchronize do\n      spawn_thread\n    end\n  end\n\n\
             \x20 def spawn_thread\n    @spawned += 1\n  end\n  private :spawn_thread\nend\n",
        )],
    );
    assert!(locked(&g, "add()", "calls", "spawn_thread()"));

    let g = build(
        "call-locked-java",
        &[(
            "A.java",
            "class Pool {\n    private int n;\n\n    private void grow() {\n        n++;\n    }\n\n\
             \x20   synchronized void add() {\n        grow();\n    }\n\n\
             \x20   void free() {\n        grow();\n    }\n}\n",
        )],
    );
    assert!(locked(&g, "add()", "calls", "grow()"));
    assert!(!locked(&g, "free()", "calls", "grow()"));
}

#[test]
fn a_closure_run_under_the_callees_lock() {
    // A function that calls a closure it takes inside a lock it takes itself
    // (`locks_closure`): what a closure handed to it touches holds the lock
    let g = build(
        "closure-locked-swift",
        &[(
            "A.swift",
            "import Foundation\n\n\
             final class Protected<T> {\n    private let lock = NSLock()\n    private var value: T\n\n\
             \x20   init(_ value: T) {\n        self.value = value\n    }\n\n\
             \x20   func write<U>(_ closure: (inout T) -> U) -> U {\n        lock.lock()\n        defer { lock.unlock() }\n        return closure(&value)\n    }\n\n\
             \x20   func peek<U>(_ closure: (T) -> U) -> U {\n        return closure(value)\n    }\n}\n\n\
             final class Request {\n    let state: Protected<Int> = Protected(0)\n    var label = \"\"\n    var other = \"\"\n    var seen = \"\"\n\n\
             \x20   func finish() {\n        state.write { _ in\n            self.label = \"done\"\n        }\n        other = \"x\"\n    }\n\n\
             \x20   func look() {\n        state.peek { _ in\n            self.seen = \"y\"\n        }\n    }\n}\n",
        )],
    );
    assert!(locked(&g, "finish()", "writes", "label"));
    assert!(!locked(&g, "finish()", "writes", "other"));
    assert!(!locked(&g, "look()", "writes", "seen"));

    let g = build(
        "closure-locked-ruby",
        &[(
            "a.rb",
            "class Pool\n  def initialize\n    @mutex = Mutex.new\n    @todo = []\n    @waiting = 0\n  end\n\n\
             \x20 def with_lock\n    @mutex.synchronize { yield }\n  end\n\n\
             \x20 def push(x)\n    with_lock do\n      @waiting += 1\n    end\n  end\nend\n",
        )],
    );
    assert!(locked(&g, "push()", "writes", "@waiting"));

    let g = build(
        "closure-locked-python",
        &[(
            "a.py",
            "import threading\n\n\nclass Pool:\n    def __init__(self):\n        self._lock = threading.Lock()\n        self.n = 0\n        self.m = 0\n\n\
             \x20   def guarded(self, fn):\n        with self._lock:\n            return fn()\n\n\
             \x20   def plain(self, fn):\n        return fn()\n\n\
             \x20   def add(self):\n        self.guarded(lambda: self._bump())\n        self.plain(lambda: self._other())\n\n\
             \x20   def _bump(self):\n        self.n += 1\n\n\
             \x20   def _other(self):\n        self.m += 1\n",
        )],
    );
    assert!(locked(&g, "add()", "calls", "_bump()"));
    assert!(!locked(&g, "add()", "calls", "_other()"));

    // a call in a spawned closure, inside a closure run under the lock: the
    // `calls` edge holds it, the `spawns` edge beside it says nothing
    let g = build(
        "closure-locked-spawned",
        &[(
            "a.py",
            "import threading\n\n\nclass Pool:\n    def __init__(self):\n        self._lock = threading.Lock()\n        self.n = 0\n\n\
             \x20   def guarded(self, fn):\n        with self._lock:\n            return fn()\n\n\
             \x20   def start(self):\n        threading.Thread(target=lambda: self.guarded(lambda: self._bump())).start()\n\n\
             \x20   def _bump(self):\n        self.n += 1\n",
        )],
    );
    assert!(spawns(&g, "start()", "_bump()").is_some());
    assert!(locked(&g, "start()", "calls", "_bump()"));
    assert!(edge(&g, "start()", "spawns", "_bump()").unwrap().get("locked").is_none());

    let g = build(
        "closure-locked-go",
        &[(
            "a.go",
            "package a\n\nimport \"sync\"\n\ntype Pool struct {\n\tmu sync.Mutex\n\tn  int\n\tm  int\n}\n\n\
             func (p *Pool) locked(f func()) {\n\tp.mu.Lock()\n\tdefer p.mu.Unlock()\n\tf()\n}\n\n\
             func (p *Pool) Add() {\n\tp.locked(func() {\n\t\tp.n++\n\t})\n}\n\n\
             func (p *Pool) Other() {\n\tp.m++\n}\n",
        )],
    );
    assert!(locked(&g, "Add()", "writes", "n"));
    assert!(!locked(&g, "Other()", "writes", "m"));
}

/// The object a `calls` edge's method is called on (`new`, `self`), if the
/// edge says.
#[track_caller]
fn receiver(g: &Value, source: &str, target: &str) -> Option<String> {
    let e =
        edge(g, source, "calls", target).unwrap_or_else(|| panic!("no {source} -calls-> {target}"));
    e.get("receiver").and_then(Value::as_str).map(str::to_string)
}

#[test]
fn a_call_on_a_new_object_or_on_its_own() {
    let g = build(
        "receiver-kt",
        &[(
            "b.kt",
            r#"class Builder {
    var scheme: String? = null
    var host: String? = null
    fun scheme(s: String) = apply { this.scheme = s }
    fun host(h: String): Builder { host = h; return this }
    fun parse(s: String): Builder { scheme(s); this.host(s); return this }
    fun build(): Url = Url(host)
}
class Url(val host: String?) {
    fun newBuilder(): Builder { val b = Builder(); b.host = host; return b }
    fun cached(): Builder = shared
    fun show() {}
}
val shared = Builder()
fun made() { Builder().parse("x") }
fun chained() { Builder().scheme("a").host("b") }
fun local() { val b = Builder(); b.host("c") }
fun param(b: Builder) { b.scheme("d") }
fun built() { Builder().build().show() }
fun factory(u: Url) { u.newBuilder().host("e") }
fun notNew(u: Url) { u.cached().host("f") }
"#,
        )],
    );
    let new = Some("new".to_string());
    let own = Some("self".to_string());
    assert_eq!(receiver(&g, "made()", "parse()"), new);
    assert_eq!(receiver(&g, "chained()", "scheme()"), new);
    assert_eq!(receiver(&g, "chained()", "host()"), new);
    assert_eq!(receiver(&g, "local()", "host()"), new);
    assert_eq!(receiver(&g, "factory()", "host()"), new);
    assert_eq!(receiver(&g, "parse()", "scheme()"), own);
    assert_eq!(receiver(&g, "parse()", "host()"), own);
    // (`build()` gives back a `Url` it makes)
    assert_eq!(receiver(&g, "built()", "show()"), new);
    // (a parameter, a shared object a method gives back)
    assert_eq!(receiver(&g, "param()", "scheme()"), None);
    assert_eq!(receiver(&g, "notNew()", "host()"), None);

    // overloads the call fits alike: each is called on the same object
    let g = build(
        "receiver-kt-tied",
        &[(
            "b.kt",
            r#"class Builder {
    var url: String? = null
    fun url(u: Int): Builder = apply { url = "i" }
    fun url(u: Long): Builder = apply { url = "l" }
    private fun pick(s: String) = when { s.isEmpty() -> 1 else -> 2L }
    fun go(s: String): Builder = url(pick(s))
}
"#,
        )],
    );
    let tied: Vec<&Value> = g["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| {
            e["relation"] == "calls"
                && label(&g, e["source"].as_str().unwrap()) == "go()"
                && label(&g, e["target"].as_str().unwrap()) == "url()"
        })
        .collect();
    assert_eq!(tied.len(), 2);
    assert!(tied.iter().all(|e| e["receiver"] == "self"));

    let g = build(
        "receiver-java",
        &[(
            "B.java",
            r#"class Builder {
    String host;
    Builder host(String h) { this.host = h; return this; }
    Builder parse(String s) { host(s); return this; }
    static Builder of() { return new Builder(); }
}
class Use {
    void made() { new Builder().parse("x"); }
    void local() { Builder b = new Builder(); b.host("c"); }
    void param(Builder b) { b.host("d"); }
    void factory() { Builder.of().host("e"); }
}
"#,
        )],
    );
    assert_eq!(receiver(&g, "made()", "parse()"), new);
    assert_eq!(receiver(&g, "local()", "host()"), new);
    assert_eq!(receiver(&g, "factory()", "host()"), new);
    assert_eq!(receiver(&g, "parse()", "host()"), own);
    assert_eq!(receiver(&g, "param()", "host()"), None);

    let g = build(
        "receiver-py",
        &[(
            "b.py",
            r#"class Builder:
    def host(self, h):
        self.h = h
        return self

    def parse(self, s):
        self.host(s)
        return self


def make():
    b = Builder()
    return b


def made():
    Builder().parse("x")


def factory():
    make().host("e")


def param(b):
    b.host("d")
"#,
        )],
    );
    assert_eq!(receiver(&g, "made()", "parse()"), new);
    assert_eq!(receiver(&g, "factory()", "host()"), new);
    assert_eq!(receiver(&g, "parse()", "host()"), own);
    assert_eq!(receiver(&g, "param()", "host()"), None);

    let g = build(
        "receiver-swift",
        &[(
            "b.swift",
            r#"final class Builder {
    var h = ""
    func host(_ x: String) -> Builder { h = x; return self }
    func parse(_ s: String) -> Builder { _ = self.host(s); return self }
}
func made() { _ = Builder().parse("x") }
func param(b: Builder) { _ = b.host("d") }
"#,
        )],
    );
    assert_eq!(receiver(&g, "made()", "parse()"), new);
    assert_eq!(receiver(&g, "parse()", "host()"), own);
    assert_eq!(receiver(&g, "param()", "host()"), None);
}
