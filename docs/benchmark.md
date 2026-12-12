# graphlore benchmark

What `graphlore_locate` returns on real code, what a build of a large
repository costs, and how good the search behind `locate` is.

Back to the [README](../README.md) · [Tool reference](tools.md) ·
[Concepts](concepts.md) · [Configuration](configuration.md)

This page measures one tool, `graphlore_locate`, on six libraries, the build
and the node tools on [one large repository](#scale-kubernetes), and
[the search behind `locate`](#search-quality-built-in-index-and-semble) on 63.
For every tool on 45 repositories in 14 languages — what works in each
language and what does not — see the [polyglot audit](benchmark-polyglot.md);
for the engine's edges against each language's own compiler, the
[native engine](native-engine.md#the-compiler-as-the-judge) page; for
graphlore beside six other code-graph tools on the same 15 repositories, the
[comparison](benchmark-competitors.md).

## The span join, on six libraries

`graphlore_locate` answers a question in plain words with a map: the
definition a search hit lies in (its graph node, `file:line` and qualified
name), that node's neighbourhood, and the hits that are similar but not
connected to it (hidden links). The join from a hit to a node is by the
definition's real `start..end` span. Six HTTP-client libraries, one per
language family, six questions each (send · redirects · timeout / retry ·
headers / auth · body · configuration), on the graphs the native engine
builds:

| Language | Repository | Nodes | Span-join precision | Qualname | Hidden / q | locate vs grep + read | Calls (locate vs naive) |
|---|---|--:|---|---|--:|---|---|
| Python (`ast`) | `encode/httpx` | 2,149 | 98% (53/54) | 5 of 6 | 1.5 | 244 vs 33,727 tokens (138×) | 1 vs 10 |
| JS / TS | `sindresorhus/got` | 3,026 | 87% (47/54) | 6 of 6 | 2.5 | 296 vs 77,273 (261×) | 1 vs 8 |
| Go | `go-resty/resty` | 2,158 | 100% (54/54) | 6 of 6 | 1.0 | 231 vs 154,153 (667×) | 1 vs 19 |
| Java | `square/retrofit` | 8,112 | 100% (54/54) | 6 of 6 | 0.7 | 256 vs 32,360 (126×) | 1 vs 18 |
| Rust | `algesten/ureq` | 1,808 | 81% (44/54) | 6 of 6 | 1.8 | 234 vs 109,444 (468×) | 1 vs 26 |
| C++ | `libcpr/cpr` | 3,038 | 100% (54/54) | 6 of 6 | 1.2 | 235 vs 26,740 (114×) | 1 vs 18 |

- **Span-join precision** is the share of search hits (the top 3 of a query and
  6 related to the first: 54 per repository) whose resolved node's real span
  contains the hit. A hit in any overload of the node's qualified name counts
  (C++ and Java keep one graph node for overloads that each have a span). The
  misses: in got seven hits, six of them windows of a test file's top-level
  code (a `test('…', () => { … })` block is no graph node; the hit goes to the
  nearest definition above it); in ureq six hits whose resolved node has no
  span of its own (file-top chunks, and tests in `lib.rs`) and four that go to
  the definition before them.
- **Qualname** is how many of the six seeds come back with a qualified name
  from the span (`Service.fetch`), **hidden / q** the similar-but-unconnected
  hits a query returns.
- **locate vs grep + read** is one query per repository: the tokens of
  `locate`'s reply against the bytes of every file a `grep -rli` of one obvious
  word matches in the library's sources (chars or bytes / 4 on both sides; the
  server's own budgets divide by 3.5, so a runtime figure reads about 14%
  higher). The reply is a map (`file:line` and neighbourhood), not the code:
  the code is fetched only where needed. The baseline is a naive grep that
  opens every match, so read the ratio as an order of magnitude.
- **Calls**: `locate` is one tool call that reads no file, by construction; the
  naive side is one grep and one read per matching file, measured.

`graphlore_freshness`'s cosmetic-vs-structural check is right in all six (a
trailing comment is cosmetic, a renamed definition structural).

Measured 2026-12-04 with graphlore 0.9.0, graphlore-engine 0.5.82 (the
development version released as 0.5.83) and
tree-sitter-language-pack 1.25.2 on Python 3.13, with the search a default
install has (the built-in index's BM25 tier, no `[embed]` extra, the engine's
kernel): its chunks are the span engine's definitions, which is why most hits
land in a span. The repositories are six of the audit's, at its pinned commits
(`benchmarks/polyglot.py --setup`). Reproduce with
[`benchmarks/multilang.py`](../benchmarks/multilang.py);
[`benchmarks/results-multilang.json`](../benchmarks/results-multilang.json) is
this run.

**Sample bias:** every repository here is an HTTP-client library, a uniform
family chosen so the languages can be compared. Token savings and precision
will differ on other architectures (data pipelines, GUI applications,
monorepos): indicative, not a guarantee.

## Scale: kubernetes

One large repository, measured on 2026-11-26 on a 4-core, 15 GB machine with
engine 0.5.80 (`benchmarks/scale.py`): kubernetes at `3596eb6`. A build leaves
out the Go module's `vendor/` (4,394 files of other projects' code; `GRAPHLORE_VENDOR=1`
reads it), so it reads 13,989 files (4.2 million lines of Go), giving 263,363
nodes and 1.87 million edges.

| Build | seconds | peak memory | of which |
|---|--:|--:|---|
| full | 67 | 6.3 GB | parse 32 s, resolve 17 s (four workers), communities 7 s |
| update, nothing changed | 19 | 4.7 GB | resolve 6 s (0 of 13,989 files resolved again), communities 2 s (kept) |
| update, a function added to a file no other reads | 28 | 5.2 GB | resolve 8 s (1 file), communities 5 s (two partitions) |
| update, a line added to a function body of `pkg/kubelet/kubelet.go` | 23 | 5.2 GB | resolve 8 s (126 files), communities 3 s (kept) |
| update, a method added to `pkg/kubelet/kubelet.go` | 35 | 5.3 GB | resolve 18 s (770 files), communities 4 s |

(Peak memory from the engine's report, `memory_mb`, which reads
`/proc/self/status` after each phase.) The full build took 117 s before three
changes: resolution runs in workers, one per thousand files to resolve (each
builds the indexes again, which is the 0.7 GB more: `GRAPHLORE_RESOLVE_THREADS=1`
gives 96 s and 5.5 GB); a local's value is read where the local is declared
(a generated deepcopy file shadows `in` in every block, and typing each took
the chain of the ones before at every use: 8.6 s for one file of 571
references); and reading a file looks a field's id and a kind's name up once
per language (tree-sitter's own lookups were half the time spent reading). An update parses only what changed and
resolves again only the files whose resolution read something that changed
([native-engine.md](native-engine.md#incremental-updates)); the graph is the
one a full build of the same tree writes, byte for byte (checked on these
edits and by `benchmarks/incremental_check.py` on the audit repositories:
with engine 0.5.82, 225 seeded updates of the 45, each the same graph).
When detection's input is the one the previous communities came from (no
node, edge or weight changed: nothing, a comment, a function body that calls
what it called) they are kept as they are; otherwise detection runs, and
settles in two partitions from the previous communities (2.2 s on kubernetes;
seven, 8.1 s, before Leiden started from the groups the communities were
split out of: [native-engine.md](native-engine.md#communities)). `kubelet.go` is read by
the 876 files of its package and of those that use its types. A body edited
or a comment added changes none of its declarations, and only the 126 files
that read its bodies resolve again (74 s before declarations were a part of
their own); a method added is a declaration, and all 876 do. Before incremental resolution
an update resolved every file: 67 s for each of the updates above, and the
full build took 118 s and 5.0 GB; recording what each file reads costs the
full build about a tenth of its time and 0.6 GB.

With `vendor/` read, as before 0.9.0 (18,946 files, 508,099 nodes,
2.44 million edges, a 1.1 GB `graph.json`):

| | full build | peak memory |
|---|--:|--:|
| before | 236 s | 11.4 GB |
| now | 167 s | 7.6 GB |

Memory after each phase of that full build, resident (peak so far), in GB:

| Phase | before | now |
|---|--:|--:|
| parse | 3.5 | 3.4 |
| assemble | 5.9 | 5.9 |
| resolve | 10.6 (11.0) | 7.0 (7.6) |
| coupling | 10.9 | 7.0 |
| communities | 11.2 | 7.2 |
| write, cache | 11.1 (11.4) | 7.2 (7.6) |

The facts of every file (3.5 GB here) were kept to the end of the build for
the cache; they are written to it right after resolution now and let go. And
the resolver's 2.4 million edges were JSON objects from resolution on, about
1.6 KB each (`serde_json` keeps an object's keys in order): they stay typed to
the write now (`engine/src/graph/links.rs`), which writes the same bytes. The
graph is the same (byte for byte on the 45 audit repositories; on kubernetes
apart from the communities of a warm start). What remains is the facts while
resolution runs and the nodes as JSON objects.

Before this measurement the full build took 736 s, 619 s of it parsing: a
literal of many elements was read in quadratic time (each element asked its
ancestors for a declared value, and the literal answered by reading every
child), so `vendor/golang.org/x/text/unicode/norm/tables15.0.0.go` (395 KB)
alone took 211 s and gnostic's `OpenAPIv3.pb.go` 120 s; they take 1.4 s and
0.5 s now.

Reading the graph takes 6.7 s and 3.7 GB in the server (13 s and 7.2 GB with
`vendor/`). Query latency, over 39 definitions sampled with a fixed seed after
one call that fills the per-graph caches:

| Tool | first call | p50 | p95 |
|---|--:|--:|--:|
| `graphlore_neighbors` | 6.1 s | 1 ms | 83 ms |
| `graphlore_subgraph` | 0.00 s | 3 ms | 24 ms |
| `graphlore_node_details` | 1.1 s | 2 ms | 13 ms |
| `graphlore_impact` | 8.4 s | 87 ms | 111 ms |
| `graphlore_tests_for` | 1.3 s | 243 ms | 279 ms |

and the tools that read the whole graph, a second time: `graphlore_god_nodes`
1.1 s, `graphlore_overview` 1.3 s, `graphlore_cycles` 8.7 s. Before this
measurement every call of the node tools asked every node of the graph whether
it is test code, and `node_details` and `tests_for` indexed every edge again:
`neighbors` took 1.7 s at p50, `subgraph` 1.6 s, `node_details` 2.1 s and
`tests_for` 5.2 s (with `vendor/`). Those indexes are now kept per graph, as
the adjacency already was.

What this says: a graph of this size is served, the node tools answer in well
under a second, and what costs is the build: an edit to a file many files read
resolves all of those again, an update that changes the graph runs community
detection again (11 s), and the caches, indexes and passes over the whole
graph take about 20 s whatever changed. `graph.json` itself is not the bottleneck
(seconds to read once per server); a change of storage is not called for by
these numbers.

```bash
python benchmarks/scale.py /path/to/kubernetes --out /tmp/scale-out --touch pkg/kubelet/kubelet.go --json /tmp/scale.json
```

## Search quality: built-in index and semble

`graphlore_locate` runs on graphlore's own index
([how it works](concepts.md#the-built-in-index)); semble, a separate code
search, is the reference it is measured against. This section measures the
search alone — which chunks come back for a query — on the query set semble
publishes for its own benchmark: 1,251 queries over 63 repositories in 19
languages (703 semantic, 344 architecture, 204 symbol), with the files that
answer each one. The queries and labels were written and checked by an LLM
(Claude Sonnet 4.6) for semble's authors, and semble's ranking was developed
against them.

Scoring is semble's own (`benchmarks/run_benchmark.py` at v0.7.3): the top 10
chunks per query; a target file counts at the rank of the first chunk inside
it; binary relevance over primary and secondary targets; NDCG@10 averaged per
repository, then per language, then over languages. semble scores 0.852 here
against the 0.855 it publishes, so the harness reproduces its setup.

| System | NDCG@10 | held-out 44 | recall@10 | semantic | architecture | symbol | index (median) | query p50 (median) |
|---|---|---|---|---|---|---|---|---|
| **built-in, BM25** (no extra) | **0.814** | 0.799 | 0.952 | 0.802 | 0.785 | 0.901 | 630 ms | 1.1 ms |
| built-in, hybrid (`[embed]`) | 0.809 | 0.797 | 0.959 | 0.809 | 0.757 | 0.901 | 1,120 ms | 1.6 ms |
| semble 0.7.3 | 0.852 | 0.842 | 0.967 | 0.847 | 0.808 | 0.947 | 708 ms | 2.3 ms |
| _semble's published figures_ | _0.855_ | | | | | | | |
| _its BM25 alone, its BM25 + its ranking_ | _0.686, 0.838_ | | | | | | | |

The ranking constants (fusion weights, per-file decay, file coherence, the
exact-name bonus) were chosen on 19 of the repositories, the first of each
language in semble's `repos.json`; "held-out 44" is the mean over the other 44,
which played no part in the choice. Index time is a cold build (the span engine
parses every file); query p50 is the median over a repository's queries on a
warm index, then the median over repositories. 4 CPU cores, no GPU, measured
2026-11-18 with semble 0.7.3 and model2vec 0.10.0.

**What this says.**

- The BM25 tier, with no model and no extra, is within 0.04 of semble and well
  above BM25 run plainly (semble's own BM25 ablation: 0.686). The gain comes
  from what graphlore already knows: one chunk per definition, the definition's
  name as its own field, the file path, and a prior that ranks tests and
  examples below the implementation.
- **On this query set the dense tier does not pay for itself**: hybrid and BM25
  are level overall. It helps semantic queries (0.809 against 0.802) and some
  languages (C++ 0.86 against 0.79, JavaScript 0.90 against 0.85), and hurts
  others (PHP 0.75 against 0.86, bash 0.81 against 0.85). semble's lead is in
  ranking more than in the embedding: the same model, fused differently.
- Symbol lookups (`Engine`, `Client._send`) are where semble is furthest ahead
  (0.947 against 0.901).
- A cold index of a large repository is slow in both: the slowest builds were
  18 s (BM25) and 21 s (hybrid) against semble's 18 s; most of graphlore's time
  is the span engine's tree-sitter walk, which later tools reuse. The index is
  then kept and refreshed per file, so this is paid once per session. These
  index times were measured before the span walk was made 3–5× faster
  (CHANGELOG, 0.7.0); the built-in index builds faster now than this table
  says, and its rankings are unchanged, since the spans are the same.
- The graph overlay (docstrings, call-neighbour names) is not measured here: the
  benchmark repositories had no graph built for them.

Per language, NDCG@10 (BM25 / hybrid / semble):

| Language | BM25 | hybrid | semble | Language | BM25 | hybrid | semble |
|---|---|---|---|---|---|---|---|
| bash | 0.85 | 0.81 | 0.84 | lua | 0.84 | 0.83 | 0.84 |
| c | 0.72 | 0.71 | 0.75 | php | 0.86 | 0.75 | 0.86 |
| cpp | 0.79 | 0.86 | 0.88 | python | 0.86 | 0.84 | 0.88 |
| csharp | 0.84 | 0.82 | 0.87 | ruby | 0.75 | 0.78 | 0.91 |
| elixir | 0.84 | 0.85 | 0.91 | rust | 0.79 | 0.78 | 0.83 |
| go | 0.85 | 0.87 | 0.91 | scala | 0.85 | 0.85 | 0.92 |
| haskell | 0.76 | 0.78 | 0.78 | swift | 0.80 | 0.77 | 0.85 |
| java | 0.78 | 0.78 | 0.83 | typescript | 0.76 | 0.72 | 0.73 |
| javascript | 0.85 | 0.90 | 0.91 | zig | 0.88 | 0.87 | 0.90 |
| kotlin | 0.77 | 0.78 | 0.80 | | | | |

**Duplication floors.** `--calibrate` takes 719 definitions from the 19 tuning
repositories and scores each against a near-clone of itself (a fifth of its
lines dropped, three identifiers renamed) and against an unrelated definition
of a similar size in another file. On the embedding cosine, 0.7 keeps 89% of the
clones and 0.7% of the unrelated pairs; on the BM25 tier's tf-idf cosine, 0.5
keeps 86% of the clones and 0.3% of the unrelated pairs. Those are the
duplication scan's default floors on the built-in index.

Reproduce (a venv with `graphlore[treesitter,embed]` and, installed on its own, `semble==0.7.3`):

```bash
python benchmarks/search.py --setup --root /tmp/searchbench          # semble's labels and the 63 pinned repositories (1.4 GB)
python benchmarks/search.py --root /tmp/searchbench --json benchmarks/results-search.json
python benchmarks/search.py --root /tmp/searchbench --calibrate --repos aiohttp,axios,gin
```

The labels are fetched from semble's repository at the pinned tag, never copied
here; `benchmarks/results-search.json` holds every per-repository row.
