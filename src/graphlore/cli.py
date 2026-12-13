"""The ``graphlore`` command.

With no arguments it runs the MCP server (stdio by default), exactly as before:
every client config, the Claude Code plugin and the MCP Registry entry start it
so. The subcommands are for setting a client up:

- ``graphlore setup <client>`` prints, or with ``--write`` merges, the block a
  client's MCP config needs (``clients.py``);
- ``graphlore clients`` lists the clients it knows;
- ``graphlore agents-md`` prints, or merges into a file, the usage guide for
  agents that read AGENTS.md / GEMINI.md and the like (``agents_md.py``);
- ``graphlore plugins`` lists the installed plugins, which ones
  ``GRAPHLORE_PLUGINS`` enables, and what each adds (``plugin.py``).

and the rest read the code graph with no client at all:

- ``graphlore review`` reports on a commit range (``change_review.py``);
- ``graphlore report`` writes the whole repository's audit as one document
  (``audit_report.py``);
- ``graphlore check`` gates the whole repository in CI, against a baseline of
  what is already known (``gate.py``);
- ``graphlore scip`` names, and with ``--run`` runs, the SCIP indexers that
  make the project's compiler index (``scip_index.py``);
- ``graphlore prs`` lists the open GitHub pull requests on the graph
  (``graphlore_prs``, through the ``gh`` CLI);
- ``graphlore git-hooks install|uninstall|status`` writes git hooks that rebuild
  the graph after a commit, a branch switch, a merge or a rebase (``githooks.py``);
- ``graphlore export graphml|cypher|mermaid|wiki|obsidian`` writes the graph in
  a format other tools read (``export.py``);
- ``graphlore def|callers|callees|chain|importers|tests|outline|query|path|explain``
  answer one question in the shape ``rg`` prints, with exit codes for scripts,
  and ``graphlore build`` builds or updates the graph (``lookup.py``).

The server module is imported only to run the server, to name its tools, or by
those.
"""
from __future__ import annotations

import argparse
import sys
from pathlib import Path
from typing import Any

from . import agents_md, clients


def _tools_of(toolset: str) -> list[str]:
    """The tools the server registers with ``toolset``, by name."""
    from . import server  # registers every tool; only here

    names = server._registered_tool_names()
    keep = server.TOOLSETS.get(toolset)
    return sorted(names if keep is None else names & keep)


def _write_guide(path: Path, block: str) -> str:
    old = path.read_text(encoding="utf-8") if path.is_file() else ""
    new = agents_md.merge(old, block)
    if new == old:
        return f"{path}: already up to date"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(new, encoding="utf-8")
    return f"{path}: {'updated' if old else 'written'}"


def _cmd_clients(_args: argparse.Namespace) -> int:
    for c in clients.CLIENTS.values():
        where = ", ".join(str(p) for p in (c.project_file, c.user_file) if p) or "(printed only)"
        print(f"{c.name:15} {c.title:28} {where}")
    return 0


def _cmd_setup(args: argparse.Namespace) -> int:
    client = clients.CLIENTS.get(args.client)
    if client is None:
        print(f"unknown client {args.client!r}; `graphlore clients` lists them",
              file=sys.stderr)
        return 2
    project = Path(args.project).expanduser().resolve()
    server_cfg = clients.server_config(project, args.toolset, args.command,
                                       absolute=client.absolute_command)
    target = clients.target(client, project, user=args.user)
    if not args.write or target is None:
        print(clients.render(client, server_cfg, project, user=args.user))
        if args.write and target is None:
            print(f"\n({client.title} keeps no config file graphlore writes: add the "
                  "block above by hand.)", file=sys.stderr)
            return 1
    else:
        try:
            note = clients.write(client, target, server_cfg)
        except clients.SetupError as e:
            print(f"ERROR: {e}", file=sys.stderr)
            return 1
        print(note)
    if args.with_hooks:
        if client.name not in clients.HOOK_MATCHERS:
            print("--with-hooks: hooks are known for "
                  + " and ".join(sorted(clients.HOOK_MATCHERS)) + " (docs/clients.md)",
                  file=sys.stderr)
            return 2
        settings = clients.hooks_file(client.name, project, user=args.user)
        try:
            print(clients.write_hooks(settings, server_cfg, client.name))
        except clients.SetupError as e:
            print(f"ERROR: {e}", file=sys.stderr)
            return 1
    if args.with_agents_md:
        guide = project / client.guide_file
        print(_write_guide(guide, agents_md.render(_tools_of(args.toolset))))
    return 0


def _cmd_agents_md(args: argparse.Namespace) -> int:
    block = agents_md.render(_tools_of(args.toolset))
    if args.write:
        print(_write_guide(Path(args.write), block))
    else:
        sys.stdout.write(block)
    return 0


def _cmd_plugins(args: argparse.Namespace) -> int:
    """The installed plugins and the ones GRAPHLORE_PLUGINS names: each enabled
    one is loaded, to say what it adds or why it was not loaded."""
    import os

    from . import plugin

    if args.enable is not None:
        os.environ["GRAPHLORE_PLUGINS"] = args.enable
    installed = plugin.entry_points()
    asked, missing = plugin.wanted()
    if asked or missing:
        from . import server  # registers graphlore's own tools first

        server._load_plugins()
    print(f"GRAPHLORE_PLUGINS={os.environ.get('GRAPHLORE_PLUGINS', '')!r}")
    if not installed and not asked and not missing:
        print("No plugin installed (entry point group graphlore.plugins), and none named.")
        return 0
    names = list(dict.fromkeys([*sorted(installed), *(n for n, _o, _l in asked), *missing]))
    failed = False
    for name in names:
        origin = (f"entry point {name} ({installed[name].value})" if name in installed
                  else next((o for n, o, _l in asked if n == name), "not found"))
        if name in plugin.LOADED:
            info = plugin.LOADED[name].summary()
            print(f"{name:20} loaded       {origin}")
            for key in ("tools", "prompts", "resources", "report_sections", "review_sections"):
                if info[key]:
                    print(f"{'':20}   {key.replace('_', ' ')}: {', '.join(info[key])}")
            if info["edge_providers"]:
                print(f"{'':20}   edge providers: {info['edge_providers']}")
        elif name in plugin.SKIPPED:
            failed = True
            print(f"{name:20} NOT LOADED   {origin}\n{'':20}   {plugin.SKIPPED[name]}")
        else:
            print(f"{name:20} installed    {origin} (not in GRAPHLORE_PLUGINS)")
    return 1 if failed else 0


def _use_project(project: str) -> None:
    """Make ``--project`` the directory the tools read, before they are loaded."""
    if not project:
        return
    import os

    os.environ["GRAPHLORE_PROJECT_DIR"] = str(Path(project).resolve())
    from . import config

    config.PROJECT_DIR = Path(project).resolve()


def _cmd_review(args: argparse.Namespace) -> int:
    _use_project(args.project)
    from . import change_review

    fail_on = tuple(x.strip() for x in args.fail_on.split(",") if x.strip())
    return change_review.run(args.base, args.head, fmt=args.format, fail_on=fail_on,
                             build=not args.no_build, hops=args.hops, output=args.output,
                             repo=args.repo, post=args.post)


def _cmd_prs(args: argparse.Namespace) -> int:
    """``graphlore prs``: the open pull requests on the graph (``graphlore_prs``)."""
    _use_project(args.project)
    from . import lookup

    return lookup.cmd_tool("graphlore_prs", args.number, conflicts=args.conflicts,
                           base=args.base, limit=args.limit, repo=args.repo,
                           as_json=args.format == "json")


def _cmd_report(args: argparse.Namespace) -> int:
    _use_project(args.project)
    from . import audit_report

    return audit_report.run(fmt=args.format, output=args.output, build=not args.no_build,
                            top=args.top, scope=args.scope, title=args.title)


def _cmd_check(args: argparse.Namespace) -> int:
    _use_project(args.project)
    from . import gate

    return gate.run(fail_on=args.fail_on, baseline=args.baseline, fmt=args.format,
                    output=args.output, build=not args.no_build, scope=args.scope,
                    update_baseline=args.update_baseline)


def _cmd_scip(args: argparse.Namespace) -> int:
    _use_project(args.project)
    from . import scip_index

    return scip_index.main(do_run=args.run, langs=args.lang, fmt=args.format)


def _cmd_lookup(args: argparse.Namespace) -> int:
    """def, callers, callees, chain, importers, tests, outline, query, path,
    explain, build: the graph read from a shell (``lookup.py``)."""
    _use_project(args.project)
    try:
        return _lookup(args)
    except BrokenPipeError:
        # the reader stopped (`| head`): what it took is the answer. Point stdout
        # at nothing so the interpreter's own flush at exit does not fail again.
        import os

        try:
            os.dup2(os.open(os.devnull, os.O_WRONLY), sys.stdout.fileno())
        except (OSError, ValueError):  # a stdout with no descriptor (captured)
            pass
        return 0


def _lookup(args: argparse.Namespace) -> int:
    from . import lookup

    j, cmd = args.json, args.cmd
    if cmd == "def":
        return lookup.cmd_def(args.name, as_json=j)
    if cmd in ("callers", "callees"):
        walk = lookup.cmd_callers if cmd == "callers" else lookup.cmd_callees
        return walk(args.name, hops=args.hops, as_json=j, first=args.first, scope=args.scope)
    if cmd == "chain":
        return lookup.cmd_chain(args.source, args.target, as_json=j, first=args.first,
                                scope=args.scope)
    if cmd == "importers":
        return lookup.cmd_importers(args.target, as_json=j, first=args.first)
    if cmd == "tests":
        return lookup.cmd_tests(args.name, as_json=j, first=args.first, scope=args.scope)
    if cmd == "outline":
        return lookup.cmd_outline(args.file, as_json=j)
    if cmd == "query":
        return lookup.cmd_tool("graphlore_query", args.question, as_json=j, scope=args.scope)
    if cmd == "path":
        return lookup.cmd_tool("graphlore_path", args.source, args.target, as_json=j,
                               scope=args.scope)
    if cmd == "explain":
        return lookup.cmd_tool("graphlore_explain", args.name, as_json=j)
    return lookup.cmd_tool("graphlore_build", args.path, update=args.update,
                           code_only=args.code_only, verbose=args.verbose, viz=not args.no_viz)


def _lookup_parsers(sub: Any) -> None:
    """The read commands' parsers: each takes --project and --json; the ones that
    resolve a name take --first, the ones whose tool takes a scope --scope."""
    common = argparse.ArgumentParser(add_help=False)
    common.add_argument("--project", default="", help="the project directory (default: here)")
    common.add_argument("--json", action="store_true",
                        help="one JSON document on stdout instead of lines")
    first = argparse.ArgumentParser(add_help=False)
    first.add_argument("--first", action="store_true",
                       help="when the name matches several definitions, take the one the "
                            "tools would (said on stderr) instead of exiting 3")
    scope = argparse.ArgumentParser(add_help=False)
    scope.add_argument("--scope", default="",
                       help="the part of the graph to read: path prefixes or globs, "
                            "'!pattern', -tests, -external, -vendored")
    tail = ("Exit 0 an answer, 1 no graph or an error, 3 an ambiguous name, 4 no such "
            "node.")

    def add(name: str, help_: str, parents: list[argparse.ArgumentParser]) -> Any:
        p = sub.add_parser(name, help=help_, description=f"{help_[0].upper()}{help_[1:]}. "
                           + tail, parents=[common, *parents])
        p.set_defaults(fn=_cmd_lookup)
        return p

    add("def", "where a name is defined: every definition, file:line and its line",
        []).add_argument("name")
    for name, what in (("callers", "the call sites of a definition"),
                       ("callees", "what a definition calls")):
        p = add(name, what, [first, scope])
        p.add_argument("name")
        p.add_argument("--hops", type=int, default=1, help="how many calls away (default 1)")
    p = add("chain", "the shortest call path from one definition to another", [first, scope])
    p.add_argument("source")
    p.add_argument("target")
    add("importers", "the files importing a file, a module or a package, and when each "
        "import runs", [first]).add_argument("target", help="a path, a module or a package")
    add("tests", "the tests that reach a definition", [first, scope]).add_argument("name")
    add("outline", "a file's definitions in line order", []).add_argument(
        "file", help="a path relative to the project")
    add("query", "graphlore_query's answer: the part of the graph a question names",
        [scope]).add_argument("question")
    p = add("path", "graphlore_path: how two nodes are connected, any edge, either way",
            [scope])
    p.add_argument("source")
    p.add_argument("target")
    add("explain", "graphlore_explain: one node and what it is connected to",
        []).add_argument("name")
    p = sub.add_parser("build", help="build or update the graph (graphlore_build)",
                       description="Build or update the project's graph with the native "
                                   "engine, as graphlore_build does. Exit 0 built, 1 not.",
                       parents=[common])
    p.add_argument("path", nargs="?", default=".", help="the folder to read (default: .)")
    p.add_argument("--update", action="store_true", help="parse only what changed")
    p.add_argument("--code-only", action="store_true", help="leave documents out")
    p.add_argument("--verbose", action="store_true", help="every language, file and phase")
    p.add_argument("--no-viz", action="store_true", help="do not write graph.html")
    p.set_defaults(fn=_cmd_lookup)


def _cmd_git_hooks(args: argparse.Namespace) -> int:
    from . import githooks

    project = Path(args.project).resolve() if args.project else None
    if args.action == "run":
        return githooks.run(project)
    try:
        if args.action == "install":
            lines = githooks.install(project, merge_driver=args.merge_driver)
        else:
            lines = {"uninstall": githooks.uninstall, "status": githooks.status}[
                args.action](project)
    except githooks.HookError as e:
        print(f"graphlore git-hooks: {e}", file=sys.stderr)
        return 1
    print("\n".join(lines))
    return 0


def _cmd_merge_driver(args: argparse.Namespace) -> int:
    from . import githooks

    return githooks.merge_driver(args.base, args.ours, args.theirs)


def _cmd_export(args: argparse.Namespace) -> int:
    from . import export

    _use_project(args.project)
    if args.output == "-" and args.format in export.FOLDER_FORMATS:
        print(f"graphlore export: {args.format} writes a folder; --output names it",
              file=sys.stderr)
        return 2
    try:
        lines, _where = export.run(args.format, output=args.output, scope=args.scope,
                                   force=args.force, title=args.title)
    except export.ExportError as e:
        print(f"graphlore export: {e}", file=sys.stderr)
        return 1
    if args.output == "-":
        sys.stdout.write(lines[0])
    else:
        print("\n".join(lines))
    return 0


def _cmd_hook(args: argparse.Namespace) -> int:
    from . import hooks

    return hooks.main([args.event])


def _parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(
        prog="graphlore",
        description="With no arguments: run the graphlore MCP server (stdio). "
                    "The subcommands set an MCP client up for it, review a change, "
                    "write the repository's audit report, gate it in CI, export the graph, "
                    "or read it from a shell (def, callers, callees, chain, importers, tests, "
                    "outline, query, path, explain, build).")
    sub = p.add_subparsers(dest="cmd")
    s = sub.add_parser("setup", help="the MCP config block for a client, printed or merged")
    s.add_argument("client", help="see `graphlore clients`")
    s.add_argument("--project", default=".", help="the repository graphlore reads")
    s.add_argument("--toolset", default="lean", choices=("lean", "full", "locate"))
    s.add_argument("--command", default="graphlore",
                   help="how the client starts graphlore: graphlore (default, the "
                        "command on PATH), uvx (from PyPI) or a path")
    s.add_argument("--user", action="store_true",
                   help="the client's user-level config instead of the project's")
    s.add_argument("--write", action="store_true",
                   help="merge it into the config file (a backup is kept)")
    s.add_argument("--with-agents-md", action="store_true",
                   help="also write the usage guide into the file this client reads")
    s.add_argument("--with-hooks", action="store_true",
                   help="claude-code / codex: also merge graphlore's hooks into "
                        ".claude/settings.json or .codex/hooks.json (a pointer to the graph "
                        "on a search for a name, a note when the graph goes stale)")
    s.set_defaults(fn=_cmd_setup)
    c = sub.add_parser("clients", help="the clients `setup` knows")
    c.set_defaults(fn=_cmd_clients)
    a = sub.add_parser("agents-md", help="the usage guide for AGENTS.md and the like")
    a.add_argument("--toolset", default="lean", choices=("lean", "full", "locate"))
    a.add_argument("--write", metavar="PATH",
                   help="merge it into this file (between its graphlore markers)")
    a.set_defaults(fn=_cmd_agents_md)
    pl = sub.add_parser("plugins", help="the installed plugins, the enabled ones and what "
                                        "each adds (GRAPHLORE_PLUGINS)",
                        description="Lists the plugins installed (entry point group "
                                    "graphlore.plugins) and loads the ones GRAPHLORE_PLUGINS "
                                    "names, to show what each adds or why it was not loaded. "
                                    "Exit 1 when a named plugin did not load.")
    pl.add_argument("--enable", default=None, metavar="NAMES",
                    help="check these instead of GRAPHLORE_PLUGINS: names, "
                         "package.module:register specs, or all")
    pl.set_defaults(fn=_cmd_plugins)
    r = sub.add_parser("review", help="what a commit range changes, read off the code graph",
                       description="A deterministic report of a commit range: the definitions "
                                   "it touches, what depends on them, the tests that reach them, "
                                   "and the import cycles and layer rules it brings in. Exit 0 "
                                   "clean, 1 a --fail-on gate failed, 2 no review possible.")
    r.add_argument("--base", default="HEAD~1",
                   help="the commit the change is compared with, through its merge base")
    r.add_argument("--head", default="HEAD", help="the changed commit; it must be checked out")
    r.add_argument("--project", default="", help="the project directory (default: here)")
    r.add_argument("--repo", default="",
                   help="in a workspace of several repositories, the one whose range it is")
    r.add_argument("--format", default="markdown", choices=("markdown", "json"))
    r.add_argument("--fail-on", default="",
                   help="comma-separated gates that exit 1: cycle (a runtime import loop "
                        "closed on a changed line), layer (a layer rule broken on a changed "
                        "line), untested (a changed definition no test reaches), unreferenced "
                        "(a definition the change writes that nothing refers to)")
    r.add_argument("--hops", type=int, default=3, help="how far dependents are followed")
    r.add_argument("--no-build", action="store_true",
                   help="refuse instead of building the graph when it is not at the head commit")
    r.add_argument("--output", default="", help="write the report to this file")
    r.add_argument("--post", nargs="?", const="auto", default="",
                   choices=("auto", "github", "gitea", "gitlab"),
                   help="also post the report on the pull or merge request, updating "
                        "graphlore's earlier comment: auto (default when given) finds the "
                        "forge from the CI's variables; the token is GRAPHLORE_FORGE_TOKEN "
                        "(docs/review.md)")
    r.set_defaults(fn=_cmd_review)
    q = sub.add_parser("prs", help="open GitHub pull requests read against the graph",
                       description="The open pull requests (through the gh CLI) with their "
                                   "checks and review, each PR's changed files looked up on "
                                   "the graph: definitions, communities and dependent files. "
                                   "Sorted by stated columns, never a score; no model. Exit 0 "
                                   "an answer, 1 no graph, gh missing or failing, or "
                                   "GRAPHLORE_OFFLINE set.")
    q.add_argument("number", nargs="?", type=int, default=0,
                   help="one pull request in full (default: the list)")
    q.add_argument("--conflicts", action="store_true",
                   help="also the pairs of PRs whose files or dependents overlap")
    q.add_argument("--base", default="", help="only PRs into this branch")
    q.add_argument("--limit", type=int, default=30,
                   help="open PRs read per repository (at most 100)")
    q.add_argument("--repo", default="",
                   help="in a workspace of several repositories, the one to read")
    q.add_argument("--project", default="", help="the project directory (default: here)")
    q.add_argument("--format", default="markdown", choices=("markdown", "json"))
    q.set_defaults(fn=_cmd_prs)
    a = sub.add_parser("report", help="the whole repository as one audit document",
                       description="A deterministic report of the repository, read off the "
                                   "code graph: what it is made of, a register of what the "
                                   "graph's tools found (cycles, layer violations, state "
                                   "shared with no call path, cut points, unreferenced and "
                                   "duplicated code), its routes and packages, and what a "
                                   "code graph does not cover. Observations with their "
                                   "evidence, no model. Exit 0 written, 2 no report possible.")
    a.add_argument("--project", default="", help="the project directory (default: here)")
    a.add_argument("--format", default="html", choices=("html", "markdown", "json"),
                   help="html (default): one self-contained page that prints to PDF from "
                        "the browser; markdown; json, the report's data")
    a.add_argument("--output", default="",
                   help="write the report to this file ('-': stdout). Default: "
                        "graphlore-out/report.html for html, stdout otherwise")
    a.add_argument("--top", type=int, default=15,
                   help="rows each list shows; every list says how many there are")
    a.add_argument("--scope", default="",
                   help="the analysis scope the tools take: path prefixes or globs, "
                        "+tests, +vendored, +external")
    a.add_argument("--title", default="", help="the document's title")
    a.add_argument("--no-build", action="store_true",
                   help="refuse instead of building the graph when it is missing or not "
                        "at the commit checked out")
    a.set_defaults(fn=_cmd_report)
    k = sub.add_parser("check", help="the repository's quality gate for CI, against a baseline",
                       description="Gate the whole repository on the kinds of finding "
                                   "`graphlore report` registers (import cycles, layer rules, "
                                   "unreferenced code, ...). With a baseline only a finding it "
                                   "does not hold fails. Exit 0 passed, 1 a new finding of a "
                                   "gated kind, 2 no check possible, or a kind the gate names "
                                   "cannot be checked here.")
    k.add_argument("--project", default="", help="the project directory (default: here)")
    k.add_argument("--fail-on", default="high",
                   help="comma-separated: a kind (runtime_import_cycle, layer_violation, "
                        "unreferenced, ...; `graphlore report --format json` lists them under "
                        "ranking_rule), a severity (high, medium, low), all, or none. "
                        "Default: high")
    k.add_argument("--baseline", default=".graphlore-baseline.json",
                   help="the findings already known; a missing file means none is")
    k.add_argument("--update-baseline", action="store_true",
                   help="write every finding of this commit into the baseline and exit 0")
    k.add_argument("--format", default="text", choices=("text", "json", "sarif", "codequality"),
                   help="text (default); json; sarif (2.1.0, for GitHub code scanning); "
                        "codequality (GitLab's Code Quality report)")
    k.add_argument("--output", default="", help="write the result to this file "
                                                "(the text summary still goes to stderr)")
    k.add_argument("--scope", default="",
                   help="the analysis scope the tools take: path prefixes or globs, "
                        "+tests, +vendored, +external")
    k.add_argument("--no-build", action="store_true",
                   help="refuse instead of building the graph when it is missing or not "
                        "at the commit checked out")
    k.set_defaults(fn=_cmd_check)
    i = sub.add_parser("scip", help="which SCIP indexer makes this project's compiler index; "
                                    "--run runs them",
                       description="For each build unit (a Go module, a Cargo workspace, a "
                                   "Maven or Gradle build, a .NET solution, a TypeScript "
                                   "project...): the SCIP indexer, whether it is installed, the "
                                   "command and where it runs. With --run, the installed ones "
                                   "run and write graphlore-out/scip/<name>.scip, which the "
                                   "tools read with no setting. An indexer runs the project's "
                                   "build. Exit 0 done, 1 an indexer failed, 2 nothing to do.")
    i.add_argument("--project", default="", help="the project directory (default: here)")
    i.add_argument("--run", action="store_true",
                   help="run the installed indexers (refused under GRAPHLORE_OFFLINE=1)")
    i.add_argument("--lang", default="",
                   help="comma-separated languages to keep (python, typescript, go, java, ...)")
    i.add_argument("--format", default="text", choices=("text", "json"))
    i.set_defaults(fn=_cmd_scip)
    h = sub.add_parser("hook", help="a Claude Code or Codex command hook: the call's JSON on "
                                    "stdin, a note on stdout "
                                    "(`graphlore setup claude-code|codex --with-hooks`)")
    h.add_argument("event", choices=("pre", "post"),
                   help="pre: before a search (Grep, Glob, or a Bash rg / grep / git grep) "
                        "for one identifier; post: after a git command, an edit or a patch")
    h.set_defaults(fn=_cmd_hook)
    g = sub.add_parser("git-hooks", help="git hooks that rebuild the graph after a commit, "
                                         "a branch switch, a merge or a rebase",
                       description="install writes post-commit, post-checkout, post-merge "
                                   "and post-rewrite hooks (a marked block in each, the rest "
                                   "of the file kept) that rebuild the graph in the "
                                   "background with --update; uninstall takes the blocks out; "
                                   "status says what is there; run is what the hooks start. "
                                   "GRAPHLORE_SKIP_HOOK=1 skips them for one git command.")
    g.add_argument("action", choices=("install", "uninstall", "status", "run"))
    g.add_argument("--merge-driver", action="store_true",
                   help="install: also register git's merge driver for a committed "
                        "graphlore-out/graph.json (keeps this side; the post-merge hook "
                        "rebuilds), in .git/config and .gitattributes")
    g.add_argument("--project", default="", help="the project directory (default: here)")
    g.set_defaults(fn=_cmd_git_hooks)
    m = sub.add_parser("merge-driver", help="git's merge driver for a committed graph.json "
                                            "(git-hooks install --merge-driver registers it)",
                       description="Keeps this side (%%A) of a conflicted graphlore-out/"
                                   "graph.json or graph.html and exits 0: a union of two "
                                   "graphs is a graph no build writes, and the post-merge "
                                   "hook builds the merged tree's own.")
    m.add_argument("base", help="%%O, the common ancestor's version (not read)")
    m.add_argument("ours", help="%%A, this side's version, which is kept")
    m.add_argument("theirs", help="%%B, the other side's version (not read)")
    m.set_defaults(fn=_cmd_merge_driver)
    x = sub.add_parser("export", help="the graph as GraphML, Cypher, Mermaid, a Markdown "
                                      "wiki or an Obsidian vault",
                       description="Writes graph.json in a format other tools read, under "
                                   "graphlore-out/ by default: graphml (graph.graphml), "
                                   "cypher (graph.cypher, MERGE statements for Neo4j; nothing "
                                   "is pushed), mermaid (architecture.md), wiki (a folder of "
                                   "Markdown pages), obsidian (a vault). Exit 0 written, 1 no "
                                   "graph or a folder it did not write, 2 usage.")
    x.add_argument("format", choices=("graphml", "cypher", "mermaid", "wiki", "obsidian"))
    x.add_argument("--project", default="", help="the project directory (default: here)")
    x.add_argument("--output", default="",
                   help="the file or folder to write ('-': stdout, for the one-file "
                        "formats). Default: under graphlore-out/")
    x.add_argument("--scope", default="",
                   help="what to keep: path prefixes or globs, !pattern, -tests, "
                        "-external, -vendored (default: the whole graph)")
    x.add_argument("--title", default="", help="the title of the Markdown formats")
    x.add_argument("--force", action="store_true",
                   help="wiki / obsidian: write into a folder that holds other files")
    x.set_defaults(fn=_cmd_export)
    _lookup_parsers(sub)
    return p


def main(argv: list[str] | None = None) -> int | None:
    args_in = sys.argv[1:] if argv is None else argv
    if not args_in:
        from . import server

        server.main()
        return None
    args = _parser().parse_args(args_in)
    if not getattr(args, "fn", None):
        _parser().print_help()
        return 2
    return int(args.fn(args))


if __name__ == "__main__":  # pragma: no cover
    sys.exit(main())
