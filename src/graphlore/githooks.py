"""``graphlore git-hooks install|uninstall|status``: git hooks that keep the
graph up to date, and ``graphlore git-hooks run``, what they start.

Four hooks, each a marked block in the repository's own hook file, appended
after whatever the file already holds and never touching a line outside its
markers:

- ``post-commit``, skipped while a rebase replays commits;
- ``post-checkout``, only for a branch switch (its third argument is ``1``),
  skipped during a rebase;
- ``post-merge``;
- ``post-rewrite``, only after a rebase (an amend already ran post-commit).

The block runs in a subshell, so its own early ``exit`` never ends the rest of
the hook, and it starts ``graphlore git-hooks run`` in the background with the
interpreter that installed it, its output nowhere: the commit returns at once.
``run`` takes a lock under the output directory, builds with ``--update``, and
builds again if another hook asked while it ran; a second ``run`` meanwhile
only leaves that request. A linked worktree shares the hooks of its main
checkout and is skipped: the block names the checkout it was installed for.

``install(merge_driver=True)`` also registers ``graphlore merge-driver`` for a
committed ``graphlore-out/graph.json`` (and ``graph.html``): git's
``merge.graphlore`` driver in the repository's config and a marked block in
``.gitattributes``. The driver keeps this side of the file and exits 0, since
a union of two graphs is a graph no build writes; the ``post-merge`` hook then
builds the merged tree's own.

In a workspace (``config.workspace_repos``) every repository gets the hooks
and each rebuilds the workspace. Where ``core.hooksPath`` points outside the
repository (hooks shared between repositories) nothing is written.

Imports only ``config`` and the standard library: it never loads the server.
"""
from __future__ import annotations

import os
import re
import subprocess
import sys
import time
from dataclasses import dataclass
from pathlib import Path

from . import config

HOOKS = ("post-commit", "post-checkout", "post-merge", "post-rewrite")
BEGIN, END = "# >>> graphlore >>>", "# <<< graphlore <<<"
SKIP_ENV = "GRAPHLORE_SKIP_HOOK"
LOCK_NAME, PENDING_NAME, LOG_NAME = ".hook-build.lock", ".hook-build.pending", "hook-build.log"
# A lock older than this is a build that died: it is taken over.
STALE_LOCK_SECONDS = 30 * 60
# Characters a path baked into the shell block may not hold: inside double
# quotes each of these would end the string or expand.
_UNSAFE = re.compile(r'["$`\\\n\r]')
_BLOCK = re.compile(re.escape(BEGIN) + r".*?" + re.escape(END) + r"\n?", re.S)
_PYTHON_LINE = re.compile(r'^\s*"([^"]*)" -m graphlore git-hooks run --project "([^"]*)"', re.M)
# The merge driver: git's config section, and the block of .gitattributes.
DRIVER = "graphlore"
ATTR_BEGIN, ATTR_END = "# >>> graphlore merge driver >>>", "# <<< graphlore merge driver <<<"
_ATTR_BLOCK = re.compile(re.escape(ATTR_BEGIN) + r".*?" + re.escape(ATTR_END) + r"\n?", re.S)
# the generated files a committed graph brings
MERGED_FILES = ("graph.json", "graph.html")
# a .gitattributes pattern is not quoted here: a path with these is refused
_ATTR_UNSAFE = re.compile(r'[\s"\\#!*?\[\]]')

# What each hook checks before it starts a build.
_WHEN = {
    "post-commit": (
        "  # a rebase replays commits one by one: post-rewrite rebuilds once at its end\n"
        '  _gl_git=${GIT_DIR:-$(git rev-parse --git-dir 2>/dev/null)}\n'
        '  [ -d "$_gl_git/rebase-merge" ] && exit 0\n'
        '  [ -d "$_gl_git/rebase-apply" ] && exit 0\n'
    ),
    "post-checkout": (
        "  # $3 is 1 for a branch switch, 0 for a file checkout\n"
        '  [ "${3:-}" = "1" ] || exit 0\n'
        '  _gl_git=${GIT_DIR:-$(git rev-parse --git-dir 2>/dev/null)}\n'
        '  [ -d "$_gl_git/rebase-merge" ] && exit 0\n'
        '  [ -d "$_gl_git/rebase-apply" ] && exit 0\n'
    ),
    "post-merge": "",
    "post-rewrite": (
        "  # git writes the rewritten commits on stdin: read them so it never waits\n"
        "  [ -t 0 ] || cat >/dev/null\n"
        "  # $1 is rebase or amend; an amend already ran post-commit\n"
        '  [ "${1:-}" = "rebase" ] || exit 0\n'
    ),
}
_WHAT = {
    "post-commit": "a commit", "post-checkout": "a branch switch",
    "post-merge": "a merge", "post-rewrite": "a rebase",
}


class HookError(Exception):
    """A repository or a hook file graphlore will not write."""


@dataclass
class _Repo:
    path: Path       # the checkout
    hooks: Path      # where git looks for its hooks


def _git(repo: Path, *args: str) -> str | None:
    try:
        r = subprocess.run(["git", *args], cwd=repo, capture_output=True, text=True,
                           timeout=30, check=False)
    except (OSError, subprocess.SubprocessError):
        return None
    return r.stdout.strip() if r.returncode == 0 else None


def _quoted(p: Path, what: str) -> str:
    s = p.as_posix()
    if _UNSAFE.search(s):
        raise HookError(f"{what} {s!r} holds a quote, '$', a backtick, a backslash or a "
                        "line break, which a hook cannot quote safely")
    return s


def _repos(project: Path) -> list[_Repo]:
    """The repositories whose hooks rebuild ``project``: each of a workspace's,
    or the one holding the project."""
    names = config.workspace_repos(project)
    dirs = [project / n for n in names] if names else [project]
    found: list[_Repo] = []
    for d in dirs:
        top = _git(d, "rev-parse", "--show-toplevel")
        if top is None:
            raise HookError(f"{d} is not in a git repository")
        repo = Path(top).resolve()
        hooks_raw = _git(repo, "rev-parse", "--git-path", "hooks")
        if hooks_raw is None:
            raise HookError(f"git could not say where the hooks of {repo} are")
        hooks = Path(hooks_raw)
        hooks = (hooks if hooks.is_absolute() else repo / hooks).resolve()
        git_dir = Path(_git(repo, "rev-parse", "--git-common-dir") or ".git")
        git_dir = (git_dir if git_dir.is_absolute() else repo / git_dir).resolve()
        if not (hooks.is_relative_to(repo) or hooks.is_relative_to(git_dir)):
            raise HookError(
                f"core.hooksPath of {repo} is {hooks}, outside the repository: hooks "
                "there are shared with other repositories, so graphlore writes none. "
                "Add the command of `graphlore git-hooks status` to them yourself.")
        found.append(_Repo(repo, hooks))
    return found


def block(hook: str, repo: Path, project: Path, python: str | None = None) -> str:
    """The marked block for one hook of ``repo``, rebuilding ``project``."""
    py = _quoted(Path(python or sys.executable), "the interpreter")
    return (
        f"{BEGIN}\n"
        f"# Rebuilds graphlore's code graph in the background after {_WHAT[hook]}.\n"
        "# Written by `graphlore git-hooks install`; `graphlore git-hooks uninstall` "
        "removes it.\n"
        "(\n"
        f'  [ "${{{SKIP_ENV}:-}}" = "1" ] && exit 0\n'
        + _WHEN[hook]
        + "  # a linked worktree shares these hooks: only the checkout they are for\n"
        f'  [ "$(git rev-parse --show-toplevel 2>/dev/null)" = '
        f'"{_quoted(repo, "the repository path")}" ] || exit 0\n'
        f'  "{py}" -m graphlore git-hooks run --project '
        f'"{_quoted(project, "the project path")}" </dev/null >/dev/null 2>&1 &\n'
        ")\n"
        f"{END}\n"
    )


def _with_block(text: str, new: str) -> str:
    """``text`` with its graphlore block replaced by ``new``, or ``new`` appended."""
    if _BLOCK.search(text):
        return _BLOCK.sub(lambda _m: new, text, count=1)
    if not text.strip():
        return "#!/bin/sh\n" + new
    return text + ("" if text.endswith("\n") else "\n") + "\n" + new


def _check_shell(path: Path, text: str) -> None:
    first = text.splitlines()[0] if text.strip() else ""
    if first.startswith("#!") and not re.search(r"\b(sh|bash|dash|zsh|ksh)\b", first):
        raise HookError(f"{path} is not a shell script ({first}): add "
                        "`graphlore git-hooks run --project <dir>` to it yourself")


def _exits_early(text: str) -> bool:
    """Whether the part of a hook before graphlore's block ends the script."""
    before = _BLOCK.split(text, maxsplit=1)[0]
    return bool(re.search(r"^exit\b", before, re.M))


def _attr_lines(repo: Path, project: Path) -> str:
    """The marked .gitattributes block for ``project``'s output in ``repo``."""
    try:
        rel = project.relative_to(repo).as_posix()
    except ValueError:
        raise HookError(f"{project} is not inside the repository {repo}") from None
    out = config.OUT_DIR_NAME if rel in ("", ".") else f"{rel}/{config.OUT_DIR_NAME}"
    if _ATTR_UNSAFE.search(out):
        raise HookError(f"the output path {out!r} holds a space or a pattern character, "
                        "which .gitattributes would read as a pattern: add the lines "
                        "yourself")
    rows = "".join(f"/{out}/{name} merge={DRIVER}\n" for name in MERGED_FILES)
    return (f"{ATTR_BEGIN}\n"
            "# graphlore's generated graph: a merge keeps this side and the post-merge\n"
            "# hook rebuilds it. `graphlore git-hooks uninstall` removes this block.\n"
            f"{rows}{ATTR_END}\n")


def driver_command(python: str | None = None) -> str:
    """The command git runs for the driver (``%O %A %B`` filled in by git)."""
    py = _quoted(Path(python or sys.executable), "the interpreter")
    return f'"{py}" -m graphlore merge-driver %O %A %B'


def _install_driver(repo: Path, project: Path, python: str | None) -> list[str]:
    lines = []
    cmd = driver_command(python)
    had = _git(repo, "config", "--local", f"merge.{DRIVER}.driver")
    for key, value in (("name", "graphlore: keep this side, the post-merge hook rebuilds"),
                       ("driver", cmd)):
        if _git(repo, "config", "--local", f"merge.{DRIVER}.{key}", value) is None:
            raise HookError(f"git could not set merge.{DRIVER}.{key} in {repo}")
    lines.append(f"{repo}: merge driver {'unchanged' if had == cmd else 'registered'} "
                 "(.git/config: each clone runs install itself)")
    attrs = repo / ".gitattributes"
    old = attrs.read_text(encoding="utf-8") if attrs.exists() else ""
    block_ = _attr_lines(repo, project)
    if _ATTR_BLOCK.search(old):
        new = _ATTR_BLOCK.sub(lambda _m: block_, old, count=1)
    else:
        new = old + ("" if not old or old.endswith("\n") else "\n") + block_
    if new != old:
        attrs.write_text(new, encoding="utf-8", newline="\n")
    state = "unchanged" if new == old else "updated" if old else "written"
    lines.append(f"{repo}: .gitattributes {state} (a tracked file: commit it)")
    return lines


def _uninstall_driver(repo: Path) -> list[str]:
    lines = []
    if _git(repo, "config", "--local", f"merge.{DRIVER}.driver") is not None:
        _git(repo, "config", "--local", "--remove-section", f"merge.{DRIVER}")
        lines.append(f"{repo}: merge driver removed")
    attrs = repo / ".gitattributes"
    text = attrs.read_text(encoding="utf-8") if attrs.exists() else ""
    if _ATTR_BLOCK.search(text):
        rest = _ATTR_BLOCK.sub("", text, count=1)
        if rest.strip():
            attrs.write_text(rest, encoding="utf-8", newline="\n")
            lines.append(f"{repo}: .gitattributes block removed, the rest kept")
        else:
            attrs.unlink()
            lines.append(f"{repo}: .gitattributes removed")
    return lines


def merge_driver(base: str, ours: str, theirs: str) -> int:
    """What git runs for a conflicted graph file: keep ``ours`` as it is.

    A union of two graphs is a graph no build writes, and a build is
    deterministic: the post-merge hook builds the merged tree's own graph."""
    del base, theirs  # the other sides are not read
    if not Path(ours).is_file():
        print(f"graphlore merge-driver: {ours} is not a file", file=sys.stderr)
        return 1
    print("graphlore merge-driver: kept this side of the graph; the post-merge hook "
          "rebuilds it (or run `graphlore build --update`)", file=sys.stderr)
    return 0


def install(project: Path | None = None, python: str | None = None,
            merge_driver: bool = False) -> list[str]:
    """Write the four hooks in every repository of the project; one line each.
    With ``merge_driver``, also register the merge driver for the graph files."""
    proj = Path(project or config.PROJECT_DIR).resolve()
    _quoted(proj, "the project path")
    if merge_driver and config.workspace_repos(proj):
        raise HookError("a workspace's graph lives in its folder, outside every one of "
                        "its repositories: there is no committed graph.json to merge")
    lines: list[str] = []
    for repo in _repos(proj):
        if merge_driver:
            lines += _install_driver(repo.path, proj, python)
        repo.hooks.mkdir(parents=True, exist_ok=True)
        for hook in HOOKS:
            path = repo.hooks / hook
            old = path.read_text(encoding="utf-8") if path.exists() else ""
            _check_shell(path, old)
            new = _with_block(old, block(hook, repo.path, proj, python))
            state = "unchanged" if new == old else ("updated" if BEGIN in old else
                                                    "added" if old else "written")
            if new != old:
                path.write_text(new, encoding="utf-8", newline="\n")
            path.chmod(path.stat().st_mode | 0o111)
            note = ("; WARNING: the hook exits before graphlore's block, which will "
                    "not run" if _exits_early(new) else "")
            lines.append(f"{repo.path}: {hook} {state}{note}")
    return lines


def uninstall(project: Path | None = None) -> list[str]:
    """Take graphlore's block out of each hook; a file left with nothing but its
    first line is removed."""
    proj = Path(project or config.PROJECT_DIR).resolve()
    lines: list[str] = []
    for repo in _repos(proj):
        lines += _uninstall_driver(repo.path)
        for hook in HOOKS:
            path = repo.hooks / hook
            text = path.read_text(encoding="utf-8") if path.exists() else ""
            if not _BLOCK.search(text):
                lines.append(f"{repo.path}: {hook} had no graphlore block")
                continue
            rest = _BLOCK.sub("", text, count=1)
            rest = re.sub(r"\n\n+\Z", "\n", rest)
            if not rest.strip() or rest.strip() == "#!/bin/sh":
                path.unlink()
                lines.append(f"{repo.path}: {hook} removed")
            else:
                path.write_text(rest, encoding="utf-8", newline="\n")
                lines.append(f"{repo.path}: {hook} block removed, the rest kept")
    return lines


def status(project: Path | None = None) -> list[str]:
    """Per repository and hook: installed, absent, or installed for another
    interpreter or project (and whether that interpreter still exists)."""
    proj = Path(project or config.PROJECT_DIR).resolve()
    lines: list[str] = []
    for repo in _repos(proj):
        for hook in HOOKS:
            path = repo.hooks / hook
            text = path.read_text(encoding="utf-8") if path.exists() else ""
            m = _BLOCK.search(text)
            if not m:
                lines.append(f"{repo.path}: {hook} absent")
                continue
            got = _PYTHON_LINE.search(m.group(0))
            if not got:
                lines.append(f"{repo.path}: {hook} installed, but its block was edited")
                continue
            py, for_project = got.group(1), got.group(2)
            notes = []
            if Path(py) != Path(sys.executable):
                notes.append(f"by another interpreter: {py}")
            if not Path(py).exists():
                notes.append("which no longer exists: run install again")
            if Path(for_project) != proj:
                notes.append(f"for another project: {for_project}")
            if not os.access(path, os.X_OK):
                notes.append("not executable")
            if _exits_early(text):
                notes.append("the hook exits before it")
            lines.append(f"{repo.path}: {hook} installed" + (
                f" ({'; '.join(notes)})" if notes else ""))
        cmd = _git(repo.path, "config", "--local", f"merge.{DRIVER}.driver")
        attrs = repo.path / ".gitattributes"
        attr = attrs.is_file() and bool(_ATTR_BLOCK.search(attrs.read_text(encoding="utf-8")))
        if cmd is not None or attr:
            lines.append(f"{repo.path}: merge driver " + (
                "registered" if cmd is not None and attr else
                "registered, but .gitattributes names no graph file" if cmd is not None else
                ".gitattributes names it, but this clone has not registered it: run "
                "install --merge-driver"))
    return lines


def _take_lock(lock: Path) -> bool:
    try:
        fd = os.open(lock, os.O_CREAT | os.O_EXCL | os.O_WRONLY)
    except FileExistsError:
        try:
            if time.time() - lock.stat().st_mtime < STALE_LOCK_SECONDS:
                return False
            lock.unlink()  # a build that died: take it over
        except OSError:
            return False
        return _take_lock(lock)
    except OSError:
        return False
    with os.fdopen(fd, "w") as f:
        f.write(str(os.getpid()))
    return True


def run(project: Path | None = None, *, command: list[str] | None = None) -> int:
    """What a hook starts: build the project with ``--update``, once at a time.

    A request is a file (``.hook-build.pending``); the build that holds the lock
    takes requests until none is left, so a commit made during a build is built
    after it. Its output goes to ``hook-build.log`` in the output directory."""
    proj = Path(project or config.PROJECT_DIR).resolve()
    out = config.out_dir(proj)
    try:
        out.mkdir(parents=True, exist_ok=True)
        (out / PENDING_NAME).touch()
    except OSError:
        return 1
    lock = out / LOCK_NAME
    if not _take_lock(lock):
        return 0  # a build is running: it will see the request
    argv = command or [sys.executable, "-m", "graphlore", "build", "--update",
                       "--project", str(proj)]
    code = 0
    try:
        while (out / PENDING_NAME).exists():
            (out / PENDING_NAME).unlink(missing_ok=True)
            os.utime(lock)  # still alive
            with open(out / LOG_NAME, "w", encoding="utf-8") as log:
                try:
                    code = subprocess.run(argv, cwd=proj, stdout=log, stderr=subprocess.STDOUT,
                                          stdin=subprocess.DEVNULL, check=False).returncode
                except OSError as e:
                    log.write(f"graphlore git-hooks run: {e}\n")
                    code = 1
    finally:
        lock.unlink(missing_ok=True)
    return code
