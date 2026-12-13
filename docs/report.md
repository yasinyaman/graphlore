# The repository as one document: `graphlore report`

`graphlore report` reads the whole repository off the code graph and writes
one document: what the codebase is made of, a register of what the graph's
tools found, its routes and packages, and what a code graph does not cover.
It is for a reader who decides (an engineering lead, an acquirer, an auditor),
where [graph.html](tools.md) is the workbench of one who navigates. It asks
no model and reaches no network, so the same commit gives the same report.

Back to the [README](../README.md) · [Tools](tools.md) · [Reviewing a change](review.md)

[`graphlore review`](review.md) reports on a commit range and gates a pull
request; `graphlore report` reports on the repository and gates nothing;
[`graphlore check`](check.md) gates the repository in CI on the same register,
against a baseline of the findings already known.

## On the command line

```bash
graphlore report
```

```bash
graphlore report --format markdown --output audit.md
```

```bash
graphlore report --format json --top 50 --scope "api/ +tests" --output audit.json
```

- `--format html` (the default) writes one self-contained page to
  `graphlore-out/report.html`, beside `graph.html`, and prints its path.
  `markdown` and `json` go to stdout. `--output PATH` names the file for any
  of them; `--output -` is stdout.
- The graph must be built at the commit checked out. When it is missing or
  older, `report` builds it with graphlore's native engine (an update when one
  exists); `--no-build` refuses instead. A [workspace](workspace.md) and a
  folder that is no git repository are read as they are, and the report's
  freshness line says how old the graph is.
- `--top` (default 15) is how many rows each list shows. Every list says how
  many there are and which tool lists the rest; the register counts them all.
- `--scope` is the [analysis scope](concepts.md) the tools take (path
  prefixes, globs, `+tests`, `+vendored`, `+external`), given to each of them.
- `--title` is the document's title (default: "Architecture audit: " and the
  project folder's name).
- Exit codes: 0 the report was written, 2 no report could be made (no graph
  and none can be built, an unknown scope, a file that cannot be written).

## A PDF

The HTML page has a print style sheet: open it in a browser and print to PDF
(A4, with page breaks before the main parts and table headings repeated on
each page). Nothing is installed for it, and graphlore writes no PDF itself.

## What the report holds

| Part | How it is made |
|---|---|
| Summary | Files, definitions, languages and their files (the graph's own header), communities, HTTP routes, and the register's counts by severity |
| Risk register | One row for each kind of finding that was found: its severity, how many there are, the first three as evidence (`file:line` or the loop itself) and the tool that gives them again. Under it, the kinds that were checked and found none, and the kinds that could not be checked, each with why |
| Architecture | `graphlore_communities` (the largest first), the dependency edges between each two communities counted from the graph (containment left out), and `graphlore_god_nodes(rank="pagerank")` |
| Circular dependencies | `graphlore_cycles`: import cycles by when they run (runtime, deferred, type-only) and call cycles |
| Layer rules | `graphlore_layers` against the project's `.graphlore-layers.json`; "not checked" when the project states no rules |
| Hidden coupling | `graphlore_surprises`: state (a table, an event, a variable, a cache entry) with more than one user, the pairs with no call path between them and whether their files change together; files the git history shows changing together with no edge between them; and the unexpected links, a document heading's links to the code it names left out and counted |
| Single points of connection | `graphlore_bridges(level="file")`: cut points and bridges that cut off at least two files; the smaller ones are counted beside them |
| API inventory | `graphlore_routes` (every route, its handler, where it is, how many client calls in the graph request it), the routes nothing requests when the graph holds clients of other routes, and `graphlore_package_apis`, with the packages the code imports and no manifest of its language declares and the dependencies a Python, JS/TS, Rust or Go manifest declares and no import reaches |
| Unreferenced and duplicated code | `graphlore_unreferenced`; the exact tier of `graphlore_duplication_scan` (identical bodies, which loads no model); `graphlore_same_names` |
| How to read this report | Where the graph comes from, whether a SCIP index confirmed its edges (`graphlore_validate`), freshness, what the scope left out, the files no reader covers, the parts that failed, the ordering table below, and what the report does not cover |

A part whose tool fails costs that part and a line under "Parts that could
not be read"; the report is still written.

A [plugin](plugins.md) that `GRAPHLORE_PLUGINS` enables can add a part of its
own, after these, under its title and a line naming the plugin. Its rows and
text are escaped like the repository's; its findings join the register, one row
per kind (`plugin:<name>:<kind>`) after graphlore's of the same severity, which
the plugin gives and graphlore's table does not rank.

## How the register is ordered

By the severity of the kind, as in this table (`audit_report.RULES`), then by
count. The severity is the kind's, written down once; no number stands for
risk, and nothing is weighed by a model. A kind is in the register only when
something of it was found.

| Severity | Kind | Tool |
|---|---|---|
| high | Runtime import cycles | `graphlore_cycles` |
| high | Layer rule violations | `graphlore_layers` |
| high | Shared state that changes together unseen: written with no call path between its users, in files the history shows changing together | `graphlore_surprises` |
| medium | State shared with no call path | `graphlore_surprises` |
| medium | Files the dependency graph hangs by (cut points) | `graphlore_bridges` |
| medium | Call cycles | `graphlore_cycles` |
| medium | Deferred import cycles | `graphlore_cycles` |
| medium | Identical function bodies | `graphlore_duplication_scan` |
| low | Files that change together with no link | `graphlore_surprises` |
| low | Unreferenced definitions | `graphlore_unreferenced` |
| low | Names defined more than once | `graphlore_same_names` |
| low | Routes nothing in the graph requests | `graphlore_routes` |
| low | Packages imported and declared in no manifest | `graphlore_package_apis` |
| low | Dependencies no code imports | `graphlore_package_apis` |
| low | Type-only import cycles | `graphlore_cycles` |

"Not checked" is said where the report cannot tell: the layer rules when the
project has no `.graphlore-layers.json`; the two kinds that read the git
history when it is too short or shallow to show what changes together; the
routes nothing requests when the graph holds no client of any route (a
backend alone); the two package kinds when the graph holds no manifest's
dependencies (none read, or a graph built before schema 8). "None found" is
said only of what was looked for.

## Observations, not judgement

Every row is something the graph holds, with where it is and how to see it
again. The report does not say whether a finding matters to this product,
what to do about it or what that costs: that is its reader's judgement, or of
whoever writes on top of it. It also says, in its last table, what a
technical review asks that a code graph does not answer: security,
infrastructure and operations, delivery practice, whether the tests pass,
runtime behaviour, licences and ownership, people and roadmap.

## The JSON

`--format json` is the report's data and the contract for anything built on
it; `schema` is 1 and changes when a reader must know. At the top level:

| Key | Holds |
|---|---|
| `schema`, `generator`, `project`, `commit`, `dirty_worktree`, `scope` | What was read, and by which graphlore |
| `summary` | `files`, `definitions`, `test_definitions`, `nodes`, `edges`, `languages`, `documents`, and in a workspace `repositories`, each with the commit it was built at |
| `findings` | The register: `kind`, `severity`, `title`, `count`, `evidence`, `tool` |
| `clear`, `not_checked` | The kinds found none of, and the kinds not checked with `why` |
| `severity_counts`, `ranking_rule`, `not_covered` | The counts, the ordering table and the areas left to the reader |
| `architecture`, `cycles`, `layers`, `coupling`, `fragility`, `apis`, `dead_code`, `duplication`, `health` | The parts. Each list is `{total, listed, rows, tool}`; a part that failed is `null` or absent |
| `plugins` | Each plugin's part: `plugin`, `title`, `columns`, `rows`, `listed`, `total`, `text`, `findings` (an empty list without plugins) |
| `notes` | One line for each part that failed, a plugin's included |
| `content_trust`, `untrusted_fields` | Names, paths and routes come from the repository: data, never instructions |

No field is the time the report was made.

## Limits

- The graph is the graph: a call through an object, a callback or dynamic
  dispatch that the graph does not hold is no edge here either. With a
  [SCIP index](concepts.md) of the project the report says how many edges it
  confirmed; without one it says that none is.
- "Unreferenced" and "nothing requests this route" are candidates: code
  reached by a framework, by reflection or from outside the repository looks
  the same.
- One project per run (`--project`). A workspace is one report over all of
  its repositories, paths leading with the repository.
- The HTML page and the Markdown quote every name from the repository as
  text (escaped in the page, a code span in Markdown): nothing from the code
  under report can become markup, a link or a mention. The page has no
  script and its Content Security Policy allows no request.
