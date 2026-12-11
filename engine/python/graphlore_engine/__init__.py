"""graphlore's native code-graph extractor.

``build`` walks a project and writes a graphify-compatible ``graph.json``;
``cluster`` detects its communities again;
``file_spans`` / ``definition_spans`` / ``body_fingerprints`` / ``file_facts``
read one file, ``count_mentions`` counts names in many
(``file_facts`` with the Cargo features ``default_features`` reads from a
crate's ``Cargo.toml``);
``load_json`` reads a JSON file (a graph.json) straight into Python objects;
``pagerank``, ``betweenness`` and ``dominators`` are graphlore's graph
algorithms over numbered nodes;
``SearchKernel`` is the kernel of graphlore's built-in search (``KERNEL_ABI``),
``SearchStore`` its term statistics and ``chunk_file`` how it cuts a file.
The tree-sitter grammars are compiled in: nothing is downloaded, nothing
reaches the network.
"""

from ._native import (
    KERNEL_ABI,
    SCHEMA_VERSION,
    SearchKernel,
    SearchStore,
    __version__,
    betweenness,
    body_fingerprints,
    build,
    chunk_file,
    cluster,
    count_mentions,
    default_features,
    definition_spans,
    dominators,
    file_facts,
    file_spans,
    languages,
    load_json,
    pagerank,
)

__all__ = [
    "KERNEL_ABI", "SCHEMA_VERSION", "SearchKernel", "SearchStore", "__version__",
    "body_fingerprints", "build", "chunk_file", "cluster", "count_mentions",
    "default_features", "definition_spans", "file_facts", "file_spans", "languages",
    "load_json", "pagerank", "betweenness", "dominators",
]
