# graphlore beside other code-graph tools: the harness

The scripts and raw results behind [graphlore beside other code-graph tools](../../docs/benchmark-competitors.md): seven tools (graphlore, Graphify, code-review-graph, CodeGraph, GitNexus, codebase-memory-mcp, repowise) run on the same 15 repositories at pinned commits, measured on 2026-12-11. That page has the method, the results and what changed since; this one says how to run it again.

| file | what it holds |
|---|---|
| `repos.json` | the 15 repositories, their pinned commits and languages, and which are held out of graphlore's own audit corpus |
| `setup.sh` | installs each tool at its measured version, clones the repositories and makes the SCIP truth |
| `common.py` | paths, the pinned versions and the repositories every script shares |
| `index_bench.py` | indexing time and memory (`timed`, `tree`) and the no-network runs (`offline`, `quiet`), each tool with its own fresh `HOME` / `XDG_*` |
| `truth.py` | the SCIP truth: a project callable's references followed by a call, per (caller file, callee definition) |
| `extract.py` | each tool's call edges out of its own store |
| `score.py` | precision, recall and F1 against the truth, `results/accuracy.json` |
| `xlang.py` | front end ↔ back end edges, `results/xlang.json` |
| `query_bench.py` | "who calls X?" through each tool's own command, `results/query.json` |
| `dnslog.py`, `lo_up.py` | a logging DNS server and the loopback set-up for the no-network runs |
| `results/` | every raw result the page cites |

## Running it

```bash
bash setup.sh                      # tools, repositories and SCIP truth under $COMPETITORS_WORK
python index_bench.py timed        # also: tree | offline | quiet  [TOOL ...] [REPO ...]
python truth.py httpx got ...      # SCIP index -> truthjson/
python extract.py all httpx ...    # each tool's call edges -> edges/
python score.py                    # results/accuracy.json
python xlang.py
python query_bench.py              # python query_bench.py --summary prints the table
```

`setup.sh` needs uv, node/npm, go, a Rust toolchain with rust-analyzer, Java and Maven. Everything runs under `$COMPETITORS_WORK` (default `/tmp/graphlore-competitors`). The scripts read graphlore and graphlore-engine through `$GRAPHLORE_PYTHON` (default: the running interpreter). `offline` and `quiet` need `unshare` (unprivileged user namespaces) and `strace`. `dnslog.py` and `lo_up.py` are their helpers.

`results/index-offline-rc.json` is from a first offline pass in which loopback was down, so its proxy and DNS logs are empty. Only its exit codes are used here.
