# graphlore-engine

The code-graph extractor of [graphlore](https://github.com/yasinyaman/graphlore),
written in Rust. It is the engine every graphlore build runs: it walks a
project, parses every source file with a tree-sitter grammar compiled into the
wheel, resolves the names it reads and writes `graphlore-out/graph.json`.

What the graph holds:

- **Definitions with their real spans.** A node per file, per definition
  (`start..end` lines), property, constant and document heading, and the
  containment edges between them.
- **Resolved edges.** Imports, calls, bases and type references, each resolved
  from the source by the language's own scope rules (`EXTRACTED`) or, where the
  source does not say, by a guess that names itself (`INFERRED`); the methods
  written for a base's method (`dispatches_to`).
- **Shared state.** The variables, fields, constants, environment variables,
  files, database tables and events that definitions read and write, and the
  pairs of definitions they couple with no call between them.
- **HTTP.** Web routes with their full paths, and the requests the code makes
  to them (`handles` / `http_calls`), in all 14 languages.
- **Communities.** Leiden on edges weighted by kind, confidence and directory,
  stable across rebuilds.

Languages: Python, JavaScript, TypeScript (and TSX), Go, Java, Kotlin, Scala,
C#, Rust, Swift, C, C++, Ruby and PHP; plus Markdown and reStructuredText
headings; a Vue component (`.vue`) is read as its `<script>`. An update parses only the files that changed and writes the same
graph a full build would, byte for byte. Nothing is downloaded at run time and
nothing reaches the network.

How far the resolution goes is measured, not claimed: each language's
name-binding rules are read out of its specification and its compiler, one
small project per rule, and 3,189 of those 3,598 cases hold
([the rules](https://github.com/yasinyaman/graphlore/blob/master/docs/resolution-rules.md),
[the 409 open ones](https://github.com/yasinyaman/graphlore/blob/master/docs/open-cases.md)).
Its edges are checked against what the TypeScript, Scala, Kotlin and Swift
compilers' own tests bind, and against `go/types`, rust-analyzer, Roslyn and
SCIP indexes on whole repositories
([method and numbers](https://github.com/yasinyaman/graphlore/blob/master/docs/native-engine.md)).

`pip install graphlore` installs it; on its own:

```bash
pip install graphlore-engine      # prebuilt abi3 wheels: Linux (glibc, musl), macOS, Windows; Python 3.10+
```

```bash
python -m graphlore_engine build /path/to/repo      # writes graphlore-out/graph.json
python -m graphlore_engine build /path/to/repo --incremental   # parse only what changed
python -m graphlore_engine build /path/to/repo --unresolved left.json   # the calls left without an edge, with the reason
python -m graphlore_engine cluster graphlore-out/graph.json     # detect its communities again
python -m graphlore_engine cluster graphlore-out/graph.json --resolution 2   # more, smaller communities (0.1-10, kept by later builds)
python -m graphlore_engine spans src/app.ts         # one file's definitions
python -m graphlore_engine languages
```

## Developing

```bash
pip install maturin
maturin develop -m engine/Cargo.toml --release       # from the repository root
cargo test --manifest-path engine/Cargo.toml
```

Adding a language: add its grammar crate to `Cargo.toml`, a `Lang` variant and a
row in `SPECS` (`src/lang/mod.rs`), and a module in `src/lang/` that overrides
only what its grammar does differently from the generic walk (`src/generic.rs`).
Then add golden snippets to `tests/spans_golden.rs`, a small project to
`tests/edges_golden.rs`, and the language's module paths to
`src/resolve/modules.rs`.
