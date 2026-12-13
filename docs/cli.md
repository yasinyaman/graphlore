# The command line

`graphlore` with no arguments runs the MCP server, as every client starts it.
With a subcommand it does something else: set a client up (`setup`,
`clients`, `agents-md`, [MCP clients](clients.md)), install git hooks that
rebuild the graph (`git-hooks`), export it for other tools (`export`), review a change
(`review`, [Reviewing a change](review.md)), list the open pull requests on
the graph (`prs`, [the same page](review.md#the-open-pull-requests-graphlore-prs)),
write the audit report
(`report`, [The audit report](report.md)), answer an agent's command hook
(`hook`), or read the graph from a shell, which is this page.

The read commands answer one question each from `graphlore-out/graph.json`,
for a script, a CI job, or an agent that has no MCP client. They call the same
functions as the tools, so an answer here is the tool's answer.

## Building the graph

```bash
graphlore build                 # the folder you are in
```

```bash
graphlore build --update        # parse only the files that changed
```

`graphlore build [PATH]` is `graphlore_build`: the native engine reads `PATH`
(default `.`) and writes `graphlore-out/` there. `--update` parses only what
changed, `--code-only` leaves documents out, `--no-viz` skips `graph.html`,
`--verbose` lists every language, file and phase. A build from here records
the build's working tree in `build_state.json` as the tool does, so
[freshness](concepts.md#keeping-the-graph-fresh) reads it the same way. Exit
`0` built, `1` not (the reason on stderr).

To rebuild after every commit, branch switch, merge and rebase, without
thinking about it:

```bash
graphlore git-hooks install
```

`graphlore git-hooks status` says what is installed and `uninstall` takes it
out again; what each hook does and when it does nothing is in
[Keeping the graph fresh](concepts.md#keeping-the-graph-fresh).
`--merge-driver` also registers `graphlore merge-driver`, which keeps this
side of a conflicted, committed `graphlore-out/graph.json` for the hook to
rebuild ([committing the graph](concepts.md#keeping-the-graph-fresh)).

## Reading it

| Command | Answers | One line per |
|---|---|---|
| `graphlore def NAME` | where a name is defined: every definition | `file:line  the definition's line` |
| `graphlore callers NAME [--hops N]` | the call sites of a definition (`graphlore_impact`, calls only) | `file:line  caller` |
| `graphlore callees NAME [--hops N]` | what a definition calls | `file:line  callee` |
| `graphlore chain FROM TO` | the shortest call path from one definition to another | `file:line  name`, in order |
| `graphlore importers TARGET` | the files that import a file, a module or a package, and when each import runs (`module-level`, `deferred`, `type-checking`, `unclassified`) | `file:line  runs` |
| `graphlore tests NAME` | the tests that reach a definition (`graphlore_tests_for`): the direct ones, then each further tier under a heading on stderr | `file:line  test` |
| `graphlore outline FILE` | a file's definitions in line order | `line  kind  name` |
| `graphlore query "QUESTION"` | `graphlore_query`'s reply | the tool's text |
| `graphlore path A B` | `graphlore_path`'s reply: any edge, either way | the tool's text |
| `graphlore explain NAME` | `graphlore_explain`'s reply | the tool's text |

```bash
graphlore callers Client.send --hops 2
```

```bash
graphlore importers src/app/db.py
```

```bash
graphlore outline src/app/db.py --json
```

A name is resolved as the tools resolve it: an id, a label, a bare name or a
qualified one (`Client.send`), a path for a file. With `--hops` above 1 a row
further away is indented one step per hop.

### Output and exit codes

stdout holds the answer and nothing else, in the shape `rg` prints, so it
pipes into `cut`, `sort` or an editor's quickfix list. Everything else goes to
stderr: which of several nodes a name was taken to mean, a cut (`truncated`,
with the count left out), an empty answer's note. `--json` prints one JSON
document on stdout instead, on every path, errors included: the tool's own
payload for the commands built on one tool, and `{"error", "code", …}` for an
error.

| Exit | Means |
|---|---|
| `0` | an answer, an empty one included |
| `1` | no graph, or the tool failed (the message on stderr) |
| `2` | a usage error |
| `3` | the name matches several definitions: the candidates are on stderr with their ids; pass an id, a qualified name, or `--first` |
| `4` | the name matches nothing: the closest names are on stderr |

`def` lists every definition of a name and exits `0`: several definitions are
its answer. A heading or another document node that shares a definition's name
does not make the name ambiguous. `--first` takes the node the tools would
take and says which on stderr.

`--project DIR` reads another project than the one you are in, and `--scope`
(on `callers`, `callees`, `chain`, `tests`, `query`, `path`) narrows the part of
the graph read as the tools' `scope` does: path prefixes or globs, `!pattern`,
`-tests`, `-external`, `-vendored`.

An empty answer means no such edge is in the index, which is not proof the
code has none: a call through an object, a callback or dynamic dispatch may
not be recorded. `rg` finds the text; these commands find what the graph
resolved.

## Exporting it

`graphlore export FORMAT` writes the graph in a format another tool reads,
under `graphlore-out/` unless `--output` names a file or folder:

| Format | Writes | For |
|---|---|---|
| `graphml` | `graph.graphml` | Gephi, yEd, Cytoscape, networkx |
| `cypher` | `graph.cypher` | Neo4j or another Cypher database: `cypher-shell -f graphlore-out/graph.cypher` |
| `mermaid` | `architecture.md` | a page GitHub and most editors draw: the communities and the dependency edges between them, then each community's most connected nodes |
| `wiki` | `wiki/` | Markdown pages joined by relative links: an index, a page per community, a page per most connected node |
| `obsidian` | `obsidian/` | the same pages as an Obsidian vault, with `[[links]]` and front matter |

```bash
graphlore export mermaid
```

```bash
graphlore export cypher --output - | cypher-shell
```

Every node and edge goes into GraphML and Cypher, with its file, line, kind,
community and, for an edge, relation, confidence and the line it was found on;
an edge whose end is no node is left out and counted. Communities are named
as the tools name them: the names saved by `graphlore_set_labels` first. The
Mermaid page and the wiki say what they cut (the largest communities, the most
connected nodes, each list's length). The output is the same, byte for byte,
for the same graph.

Text from the repository is escaped for the format it goes into: a label never
becomes XML, Cypher, Mermaid or Markdown markup, and a Cypher label or
relationship type is made of letters, digits and `_` only. graphlore pushes
nothing to a database; the file is the hand-off.

`--scope` keeps part of the graph, as above. `--output -` prints a one-file
format on stdout. A `wiki` or `obsidian` folder is written only where every
file in it is one an earlier export wrote (its `.graphlore-export.json` lists
them, and pages the graph no longer has are taken out); a folder holding
anything else is refused unless `--force`. Exit `0` written, `1` no graph, a
bad scope or a folder it did not write, `2` a usage error.
