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

and two read the code graph with no client at all:

- ``graphlore review`` reports on a commit range (``change_review.py``);
- ``graphlore report`` writes the whole repository's audit as one document
  (``audit_report.py``);
- ``graphlore check`` gates the whole repository in CI, against a baseline of
  what is already known (``gate.py``);
- ``graphlore scip`` names, and with ``--run`` runs, the SCIP indexers that
  make the project's compiler index (``scip_index.py``).

The server module is imported only to run the server, to name its tools, or by
those two.
"""
from __future__ import annotations

import argparse
import sys
from pathlib import Path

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


def _cmd_hook(args: argparse.Namespace) -> int:
    from . import hooks

    return hooks.main([args.event])


def _parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(
        prog="graphlore",
        description="With no arguments: run the graphlore MCP server (stdio). "
                    "The subcommands set an MCP client up for it, review a change, "
                    "write the repository's audit report, or gate it in CI.")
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
