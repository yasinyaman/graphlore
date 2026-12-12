"""Paths and the pinned repositories shared by the competitor benchmark.

Everything the scripts download, build or write lands under ``WORK``
(``COMPETITORS_WORK``, default ``/tmp/graphlore-competitors``); the summaries
that are kept go to ``results/`` next to this file. ``setup.sh`` installs the
tools at the versions in ``TOOL_VERSIONS`` and clones ``REPOS``.
"""

from __future__ import annotations

import json
import os
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent  # the graphlore checkout
RESULTS = HERE / "results"
WORK = Path(os.environ.get("COMPETITORS_WORK", "/tmp/graphlore-competitors"))

REPO_DIR = WORK / "repos"  # the clones every tool reads a copy of
TRUTH_DIR = WORK / "truth"  # a separate copy per repository, holding index.scip
TRUTH_JSON = WORK / "truthjson"
EDGES = WORK / "edges"
RUNS = (WORK / "runs").resolve()  # tools record resolved paths: compare against those

GL_PY = Path(os.environ.get("GRAPHLORE_PYTHON", sys.executable))  # has graphlore + graphlore_engine
NPMBIN = WORK / "npm/node_modules/.bin"
CBM = WORK / "cbm/node_modules/.bin/codebase-memory-mcp"
CBM_BIN = WORK / "cbm/node_modules/codebase-memory-mcp/bin/codebase-memory-mcp"
GRAPHIFY = WORK / "v-graphifyy/bin/graphify"
CRG = WORK / "v-code-review-graph/bin/code-review-graph"
REPOWISE = WORK / "v-repowise/bin/repowise"

TOOLS = [
    "graphlore",
    "codebase-memory-mcp",
    "gitnexus",
    "codegraph",
    "code-review-graph",
    "graphify",
    "repowise",
]

_REPOS = json.loads((HERE / "repos.json").read_text())
TOOL_VERSIONS: dict[str, str] = _REPOS["tools"]
REPOS: list[dict] = _REPOS["repos"]


def repo_keys(kind: str | None = None) -> list[str]:
    """Repository keys; ``kind`` picks "corpus" (also in graphlore's own
    audits), "held-out" (in none of graphlore's benchmarks or tests) or
    "xlang" (the cross-language checks)."""
    return [r["key"] for r in REPOS if kind is None or r["set"] == kind]


sys.path.insert(0, str(ROOT / "src"))  # graphlore.scip: a protobuf reader, no graph logic
sys.path.insert(0, str(ROOT / "benchmarks"))
