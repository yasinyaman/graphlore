# Reviewing a change: `graphlore review`, the GitHub Action, GitLab and Gitea

`graphlore review` reads a commit range off the code graph and writes one
report for a pull request: the definitions the change touches, what depends
on them, the tests that reach them, and the import cycles and layer rules it
brings in. It asks no model and reaches no network, so the same commit gives
the same report every time, on a laptop or in CI.

Back to the [README](../README.md) · [Tools](tools.md) · [Concepts](concepts.md)

For the whole repository instead of one change, [`graphlore report`](report.md)
writes the audit as one document, and [`graphlore check`](check.md) gates it in
CI.

## On the command line

```bash
graphlore review --base origin/main
```

```bash
graphlore review --base HEAD~3 --format json --output review.json
```

- `--base` (default `HEAD~1`) is compared through its **merge base** with
  `--head` (default `HEAD`): what the branch changed, not what the target
  branch did since. `--head` must be the commit checked out, because the graph
  and the definitions' spans are read from the files.
- The graph must be built at the head commit. When it is missing or older,
  `review` builds it with graphlore's native engine (an update when one
  exists); `--no-build` refuses instead (exit 2).
- `--hops` (default 3) is how far dependents are followed.
- `--repo` names the repository of a [workspace](workspace.md) whose range it
  is: git reads that repository, the dependents and tests are the whole
  workspace graph's.
- `--fail-on` takes gates that make the command exit 1:
  - `cycle`: a runtime import loop the change closed: an import between two
    files of a runtime cycle group, itself one that runs at import time, is
    written on a changed line. A group that was cyclic before fails the gate
    too when the change adds a loop to it or makes it larger; an import inside
    a function or under `if TYPE_CHECKING:` never does;
  - `layer`: a rule of `.graphlore-layers.json` broken on a changed line (see
    `graphlore_layers` in the [tool reference](tools.md));
  - `untested`: a changed definition that no test reaches, directly or through
    one caller. This one is a heuristic: a call through an object the engine
    cannot type, or through a callback, can be missing from the graph;
  - `unreferenced`: a definition the change writes (its own line is a changed
    line) that nothing refers to: `graphlore_unreferenced` lists it, so no
    edge of the graph reaches it and the repository's text does not name it.
    A candidate, not proof, for the same reason as `untested`. The report
    then holds a section "New definitions nothing refers to".
- `--post` writes the report as a comment on the pull or merge request and
  updates that comment on the next run (below). It never changes the exit
  code: a comment that cannot be written is a warning.
- Exit codes: 0 clean, 1 a `--fail-on` gate failed, 2 no review could be made
  (not a repository, an unknown ref, a shallow clone without the base commit,
  another commit checked out).

## What the report holds

| Part | How it is made |
|---|---|
| Files | `graphlore_diff`'s changeset: added, removed, renamed and structurally modified files. Cosmetic-only files (comments, formatting) are counted and left out |
| Changed | Each changed line of a source file (`git diff -U0`), blank lines left out, given to the innermost definition around it; a line no definition holds is the file's top level. A definition deleted from a file shows as a change to what held it. Documents and configuration files are listed with the files only |
| What depends on it | One walk from all changed definitions over the graph's edges plus the ones a SCIP index of the project adds, as `graphlore_impact(relations="all")` walks: nearest first, production code before tests, the most connected first; the first 60 rows, the rest counted. Shared state, docstrings and documents (a heading naming the code) are not walked; containment is walked, so the files importing a changed file are reached, but the file or class holding a changed definition is not listed |
| Removed | The definitions the base had and the head has not, by qualified name, read from both commits' sources with the span engine; a rename shows as the old name removed. The first 40, the rest counted |
| Tests | `graphlore_tests_for` on each changed production function, method or type (the first 40; a variable, constant or field is read, not called, and is not looked up): tests that call it, or call something that calls it; and the ones no test reaches |
| Import cycles | The cycle groups (files that import each other, directly or through others) that hold a changed file, each with when its imports run (runtime, deferred, type-only). A group is `introduced` when the change wrote an import that lies on one of its loops: an import between two of its files, of a kind the group's tier counts (module-level for `runtime`), with every such import from the one file to the other on a changed line, and not already a loop of a more serious tier (that group says so). The loop shown is then one through that import, with where it is written (`sites` in the JSON); otherwise it is a loop that was already there. A group the base already had is `introduced` as well when the change closes another loop in it |
| Layer rules | With a `.graphlore-layers.json`, the violations in changed files, `introduced` when the import is on a changed line |

The Markdown starts with `<!-- graphlore-review -->` (the Action finds its own
comment by it), quotes every name from the repository as a code span, so no
name from the code under review can become a link, markup or a mention, and
stops at 20,000 characters with a line saying so (`--format json` has
everything). An empty "what depends on it" means no edge was indexed, not that
nothing depends on the code.

A [plugin](plugins.md) that `GRAPHLORE_PLUGINS` enables can add a section,
printed after these as `#### <title> (plugin `name`)` with each line a code
span; in the JSON it is under `plugins`, and one that failed is named in
`plugin_errors`. A plugin adds no `--fail-on` gate.

## In GitHub Actions

```yaml
name: graphlore review
on: pull_request
permissions:
  contents: read
  pull-requests: write
jobs:
  review:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
        with:
          fetch-depth: 0          # the base commit's history
      - uses: yasinyaman/graphlore@v0.10.1
        with:
          fail-on: cycle,layer    # optional; empty reports only
```

The Action installs graphlore from its own copy with the `engine` extra,
builds the graph, runs `graphlore review` against the pull request's base
commit, writes the report to the job summary and posts it on the pull request,
updating its own earlier comment on each push. A pull request from a fork gets
a read-only token: the report is then in the job summary only. Don't switch to
`pull_request_target` to get around that; it runs with write access on code
from the fork. Inputs: `base`, `fail-on`, `hops`, `project` (a directory inside
the repository), `comment` (`"false"`: the summary only), `graphlore-version`
(a release from PyPI instead of the Action's own copy), `python-version`,
`token`. Outputs: `exit-code`, `report` (the Markdown file).

More inputs: `scip` (`"true"`: run `graphlore scip --run` before the review,
so the indexers installed on the runner make a [SCIP index](concepts.md#a-compilers-answer-scip-indexes);
a missing one is skipped, a failing one is a warning), `check` (`"true"`: run
[`graphlore check`](check.md) on the whole repository after the review),
`check-fail-on` (default `high`) and `baseline` (default
`.graphlore-baseline.json`). More outputs: `check-exit-code` and `sarif` (the
check's SARIF file, for `github/codeql-action/upload-sarif`). The step fails
when the review's gate or the check's does. `scip`, `check` and the comment
through `graphlore review --post` are in the releases after 0.13.0.

Pin the Action to a release tag: the tag decides which graphlore runs.

## Posting the report: `--post`

```bash
graphlore review --base origin/main --post
```

`--post` (or `--post auto`, `github`, `gitea`, `gitlab`) writes one comment on
the pull or merge request and finds it again by the report's first line
(`<!-- graphlore-review -->`), so each push updates it instead of adding
another. It reads where to write from the CI's own variables:

| Forge | Chosen | API root, project, request | Token |
|---|---|---|---|
| GitHub | `auto` where `GITHUB_API_URL` is set | `GITHUB_API_URL`, `GITHUB_REPOSITORY`, the number from the event file (`GITHUB_EVENT_PATH`) | `GRAPHLORE_FORGE_TOKEN`, else `GITHUB_TOKEN` |
| Gitea, Forgejo | the same: their runners set the same variables, and their comment API has GitHub's paths under `/api/v1` | as GitHub | `GRAPHLORE_FORGE_TOKEN`, else `GITHUB_TOKEN`, else `GITEA_TOKEN` |
| GitLab | `auto` in a GitLab job (`GITLAB_CI`) | `CI_API_V4_URL`, `CI_MERGE_REQUEST_PROJECT_ID` (else `CI_PROJECT_ID`), `CI_MERGE_REQUEST_IID` | `GRAPHLORE_FORGE_TOKEN` only |

On another CI system, `GRAPHLORE_FORGE_API`, `GRAPHLORE_FORGE_REPO` and
`GRAPHLORE_FORGE_PR` name the API root, the repository (`owner/name`, or
GitLab's project id or path) and the request's number; they win over the CI's
variables wherever they are set.

- The token is read from the environment only, never from the command line,
  and no message prints it. The API root must be `https` (`http` on the
  loopback only).
- GitLab's job token (`CI_JOB_TOKEN`) can read a merge request's notes but not
  write them: the note needs a token with the `api` scope, a project access
  token in a masked CI/CD variable named `GRAPHLORE_FORGE_TOKEN`.
- GitLab runs a line of a note that starts with `/` as a quick action
  (`/merge`, `/close`). A line of the report that starts with `/` is escaped,
  so nothing the review quotes from the code can act on the merge request.
- A pull request from a fork gets a read-only token: the post is refused
  (HTTP 403), the warning says so, and the report stays in the job's output.
- Posting reaches the network: `GRAPHLORE_OFFLINE=1` refuses it.

What each forge's API takes was read from its own pages on 2026-12-12: GitLab's
`doc/api/notes.md`, `doc/ci/jobs/ci_job_token.md` and
`doc/ci/variables/predefined_variables.md` (in `gitlab-org/gitlab`), and
Gitea's API description `templates/swagger/v1_json.tmpl` (release 1.24 of
`go-gitea/gitea`).

## In GitLab CI

```yaml
graphlore-review:
  image: python:3.12
  rules:
    - if: $CI_PIPELINE_SOURCE == "merge_request_event"
  variables:
    GIT_DEPTH: 0                      # the base commit's history
  script:
    - pip install "graphlore[engine]"
    - git fetch origin "$CI_MERGE_REQUEST_TARGET_BRANCH_NAME"
    - graphlore review --base "origin/$CI_MERGE_REQUEST_TARGET_BRANCH_NAME"
        --output review.md --post gitlab --fail-on cycle,layer
  artifacts:
    when: always
    paths: [review.md]
```

The note needs `GRAPHLORE_FORGE_TOKEN` (above); without it the report is still
in `review.md` and the job log, and the note is skipped with a warning. The
whole file, with a [`graphlore check`](check.md) job whose Code Quality
report the merge request widget shows, is
[`examples/ci/gitlab-ci.yml`](../examples/ci/gitlab-ci.yml). `--post` is in the
releases after 0.13.0: pin one once it is out.

## In Gitea and Forgejo Actions

Their runners run the same Action: put
[`examples/ci/gitea-workflow.yml`](../examples/ci/gitea-workflow.yml) at
`.gitea/workflows/graphlore.yml` (Gitea) or `.forgejo/workflows/graphlore.yml`
(Forgejo). The Action is named by its full URL
(`https://github.com/yasinyaman/graphlore@<tag>`), and the comment goes to the
forge's own API (`GITHUB_API_URL`, which the runner sets) with the job's token,
or a token of your own given as `token` where the job's may not comment.

## The open pull requests: `graphlore prs`

`graphlore review` reads one range that is checked out. `graphlore prs` (and
the `graphlore_prs` tool, in the `full` toolset) reads the queue: the open
pull requests of the repository on GitHub, through the
[`gh` CLI](https://cli.github.com) (`gh auth login` first), with their checks
and review decision, and each one's changed files looked up on the graph that
is built here.

```bash
graphlore prs                     # the queue
```

```bash
graphlore prs --conflicts         # and the pairs of PRs that overlap
```

```bash
graphlore prs 42 --format json    # one PR in full
```

Each PR gets the definitions in its files, the communities they are in, and
the files that depend on them within two hops (the impact walk of
`graphlore_impact`). A file the graph does not hold (a new file, a document)
is counted as not in the graph; in a project that is a folder of a larger
repository, a file outside it is counted apart. This is the PR's files on the
graph of the branch you built, not its diff: a changed signature it brings is
not seen. For that, check the PR out and run `graphlore review`.

The queue is a table sorted by columns it names, never by a score: ready
before draft, then checks (passing, pending, none, failing), then review
(approved, awaiting review, changes requested), then fewer dependent files,
then fewer changed files. `--conflicts` adds the pairs of PRs that change a
file in common, or whose changed files and dependent files meet (`#7 × #9: 3
files both reach`), most shared files first. No model is asked to rank them.

`--base BRANCH` keeps PRs into one branch, `--limit` (30, at most 100) caps
how many are read, and in a [workspace](workspace.md) each repository is
asked in turn (`--repo` for one; a PR number needs it). Titles and branch
names are the PR author's text: the tool frames them as repository text, and
the Markdown escapes a `|`. It is GitHub only, it needs the network (refused
under `GRAPHLORE_OFFLINE=1`), and it says so when `gh` is missing, not signed
in or fails. Exit codes: 0 an answer, 1 an error.

## Limits

- The graph is the graph: a call through an object, a callback or dynamic
  dispatch that the graph does not hold is not a dependent, and a test that
  reaches the code that way is not found.
- A definition is mapped by its span at the head commit. A removed one (a
  definition deleted or renamed, every definition of a removed file) is named
  from the two commits' sources under "Removed", but its former callers are
  not: the head graph has no node for it, so nothing depends on it there.
- One project per run (`--project`); a monorepo with several graphs runs it
  once per project.
- `--post` writes the report; it does not read or answer review threads.
