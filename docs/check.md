# The quality gate: `graphlore check`

`graphlore check` gates the whole repository in CI on what
[`graphlore report`](report.md) finds: import cycles, broken layer rules,
unreferenced code, identical bodies and the rest of the report's register. A
kind it is told to fail on fails the job when it is found; with a baseline,
only a finding the baseline does not hold does, so a codebase that already has
cycles can still stop a new one. It asks no model and reaches no network: the
same commit gives the same answer.

Back to the [README](../README.md) · [Reviewing a change](review.md) · [The audit report](report.md)

[`graphlore review`](review.md) gates the lines one pull request changes;
`check` gates the repository as it stands. The two go together: `review` on
each pull request, `check` on each pull request and on the default branch.

## On the command line

```bash
graphlore check
```

```bash
graphlore check --fail-on runtime_import_cycle,layer_violation,unreferenced
```

```bash
graphlore check --update-baseline
```

On the [sample application](../examples/storefront/README.md), with no
baseline:

```text
graphlore check: 3 new finding(s) fail the gate: runtime_import_cycle, layer_violation
  commit c637ccb3257f; gate: runtime_import_cycle, layer_violation, co_changing_hidden_state
  no baseline: every finding counts as new (`graphlore check --update-baseline` writes one)
FAIL high   Runtime import cycles: 1  [graphlore_cycles]
       api/services/checkout.py → api/services/inventory.py → api/services/checkout.py
FAIL high   Layer rule violations: 2  [graphlore_layers]
       api/routes/health.py:L6 imports api/repositories/__init__.py
       api/routes/health.py:L6 imports api/repositories/db.py
     medium State shared with no call path: 4  [graphlore_surprises]
...
not checked: Shared state that changes together unseen: only 1 commit(s) of history: too few to tell which files change together
```

- `--fail-on` (default `high`) takes the kinds of the report's register by
  name, a severity (`high`, `medium`, `low`: every kind of it), `all` or
  `none` (report only). The kinds, by severity:

  | Severity | Kinds |
  |---|---|
  | high | `runtime_import_cycle`, `layer_violation`, `co_changing_hidden_state` |
  | medium | `hidden_shared_state`, `cut_point`, `call_cycle`, `deferred_import_cycle`, `identical_bodies` |
  | low | `hidden_co_change`, `unreferenced`, `same_names`, `unrequested_route`, `type_only_import_cycle` |

  Each is the finding the report describes under the same name; `graphlore
  report --format json` lists them under `ranking_rule`.
- `--baseline` (default `.graphlore-baseline.json`, relative to the project)
  is the findings already known. A missing file means none is: every finding
  counts as new.
- `--update-baseline` writes every finding of this commit into the baseline
  and exits 0. Commit the file.
- `--format`: `text` (default), `json`, `sarif` or `codequality` (below).
  `--output` writes the result to a file; the text summary then goes to
  stderr.
- `--scope` is the analysis scope the tools take (path prefixes or globs,
  `+tests`, `+vendored`, `+external`; see [Concepts](concepts.md)).
- The graph must be at the commit checked out. When it is missing or older,
  `check` builds it with the native engine; `--no-build` refuses instead.
- Exit codes: 0 passed, 1 a new finding of a gated kind, 2 no check could be
  made, or a kind named in `--fail-on` cannot be checked in this project.

## What a finding is, and the baseline

A finding is named by what it is, never by a line number: an import cycle by
its files, a layer violation by the importing and the imported file, an
unreferenced definition by its file and name, a route by its method and path.
An edit that moves code keeps it the same finding. The baseline holds these
names, sorted by kind, and nothing that changes from run to run (no date, no
commit), so it is the same file for the same findings:

```json
{
  "schema": 1,
  "about": "graphlore check: findings already known; only one missing here fails the gate. Written by `graphlore check --update-baseline`.",
  "findings": {
    "cut_point": [
      "api/models.py",
      "api/routes/orders.py"
    ],
    "deferred_import_cycle": [
      "api/services/checkout.py | api/services/notifications.py"
    ]
  }
}
```

A finding in the baseline that is no longer found is counted as fixed, and
the text output says to run `--update-baseline`; it never fails the gate.

## What cannot be checked is said

A kind the project gives no way to check is never passed in silence:

- named by name in `--fail-on`, it is exit 2. `layer_violation` needs a
  `.graphlore-layers.json` (see `graphlore_layers` in the
  [tool reference](tools.md)); `co_changing_hidden_state` and
  `hidden_co_change` need a history long enough to tell which files change
  together (a shallow clone is too short: check out with `fetch-depth: 0`);
- reached through a severity, it is listed under "not checked" and does not
  change the exit code.

`unreferenced` is the report's dead-code candidate list: nothing in the graph
refers to the definition and the repository's text does not mention it. Any
file in the project that names a definition counts as a mention, so **write
the outputs of CI jobs under `graphlore-out/`** (the examples below do): a
report written to the project's root names every finding and hides the
definitions it names from the next run. The baseline file itself is not read
as a mention.

## Outputs

| `--format` | What it is |
|---|---|
| `text` | One line per kind with its count and up to 20 rows of new findings; gated kinds marked `FAIL` |
| `json` | Every finding with `kind`, `severity`, `title`, `tool`, `evidence`, `key`, `fingerprint`, `file`, `line`, `new` and `gates`; `counts`, `baseline` (`known`, `fixed`), `failed`, `not_checked`, `cannot_check`, `exit_code` (`schema: 1`) |
| `sarif` | SARIF 2.1.0: one rule per kind, one result per finding with `partialFingerprints` (`graphlore/v1`) and `baselineState` (`new` or `unchanged`), placed at the finding's file and line when it has one |
| `codequality` | GitLab's Code Quality report (`description`, `check_name`, `fingerprint`, `severity`, `location.path`, `location.lines.begin`), which the merge request widget shows. A finding with no file (shared state no definition of the graph places) cannot be placed and is left out; the count left out goes to stderr |

Text from the repository (names, paths) stays text: it is a JSON string in
every format, and the JSON carries `content_trust`.

## In GitHub Actions

The [Action](review.md#in-github-actions) runs it after the review with
`check: "true"`, and hands the SARIF file on for code scanning:

```yaml
permissions:
  contents: read
  pull-requests: write
  security-events: write     # only for the SARIF upload
jobs:
  review:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
        with:
          fetch-depth: 0
      - id: graphlore
        uses: yasinyaman/graphlore@master   # pin a release after 0.13.0
        with:
          fail-on: cycle,layer
          check: "true"
          check-fail-on: high
      - if: always() && steps.graphlore.outputs.sarif != ''
        uses: github/codeql-action/upload-sarif@v3
        with:
          sarif_file: ${{ steps.graphlore.outputs.sarif }}
          category: graphlore
```

Outputs: `check-exit-code` and `sarif` (the file's path). The step fails when
the review's gate or the check's does.

## In GitLab CI

`--format codequality` writes the report the merge request widget reads, on
every tier; no token is needed:

```yaml
graphlore-check:
  image: python:3.12
  rules:
    - if: $CI_PIPELINE_SOURCE == "merge_request_event"
    - if: $CI_COMMIT_BRANCH == $CI_DEFAULT_BRANCH
  script:
    - pip install "graphlore[engine]"
    - graphlore check --fail-on high --format codequality
        --output graphlore-out/gl-code-quality-report.json
  artifacts:
    when: always
    reports:
      codequality: graphlore-out/gl-code-quality-report.json
```

The whole file, with the review job, is
[`examples/ci/gitlab-ci.yml`](../examples/ci/gitlab-ci.yml). The report's
format was read from GitLab's own documentation
(`doc/ci/testing/code_quality.md` in `gitlab-org/gitlab`, read on 2026-12-12).

## Limits

- It finds what the [report](report.md) finds, with the same tools and the
  same limits: an edge the graph does not hold is not there for the gate
  either, so `unreferenced` lists candidates, not proof.
- One project per run (`--project`).
