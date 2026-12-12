"""`graphlore scip`: which SCIP indexer makes this project's compiler index, and running it.

``scip.py`` reads an index and never runs one. This module says, for each
build unit of the project (a Go module, a Cargo workspace, a Maven or Gradle
build, a .NET solution, a TypeScript project, ...), which indexer makes its
index, whether it is installed, the exact command and where it runs; with
``--run`` it runs the ones that are installed and writes each index to
``graphlore-out/scip/<name>.scip``, where ``scip.index_files`` finds it with
no setting.

The commands are the ones ``docs/concepts.md`` documents and the benchmarks
ran (``benchmarks/conformance.py --scip``, ``benchmarks/competitors/setup.sh``).
Where there is no command a project can run as it is (Kotlin's SemanticDB
plugin loads only into the embeddable compiler; scip-php writes ``index.scip``
at the root and nowhere else), the unit is listed with what to read instead,
and nothing is made up.

An indexer runs the project's build (Maven, Gradle, ``dotnet restore``,
``npm``-resolved types): it executes the project's own build code and may
fetch dependencies. So it runs only from the command line, never from an MCP
tool an agent could call; it runs with an argument list and no shell; and
``GRAPHLORE_OFFLINE=1`` refuses ``--run``. ``GRAPHLORE_SCIP_TIMEOUT`` (seconds,
default 1800) bounds each one.

Imports only ``config`` and the standard library.
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from . import config

SUBDIR = "scip"
DOCS = "docs/concepts.md#a-compilers-answer-scip-indexes"
# directories never looked in for build files
_SKIP = {"node_modules", "vendor", "target", "dist", "build", "out", "bin", "obj",
         "testdata", "__pycache__", "venv", "env", "site-packages"}
_DEPTH = 4


@dataclass
class Unit:
    """One index to make: which language(s), where the indexer runs, and how."""
    lang: str
    indexer: str
    directory: str               # relative to the project, "." for its root
    argv: list[str]              # the command; "{out}" stands for the index file
    install: str
    binary: str
    note: str = ""
    runnable: bool = True        # False: a command to read, not one graphlore runs
    extra: dict[str, Any] = field(default_factory=dict)

    def name(self) -> str:
        slug = "" if self.directory == "." else "-" + self.directory.replace("/", "-")
        return f"{self.lang}{slug}"

    def output(self, project: Path) -> Path:
        return config.out_dir(project) / SUBDIR / f"{self.name()}.scip"

    def command(self, project: Path) -> list[str]:
        out = str(self.output(project))
        return [a.replace("{out}", out) for a in self.argv]

    def installed(self, project: Path) -> bool:
        if os.sep in self.binary or "/" in self.binary:
            return (project / self.directory / self.binary).is_file()
        return shutil.which(self.binary) is not None


def _walk(root: Path) -> list[tuple[str, list[str]]]:
    """(directory relative to root, its file names), a few levels down, leaving
    out hidden, dependency, build and output directories."""
    out: list[tuple[str, list[str]]] = []
    skip = _SKIP | set(config.out_dir_names())
    base = len(root.parts)
    for dirpath, dirnames, filenames in os.walk(root):
        here = Path(dirpath)
        depth = len(here.parts) - base
        dirnames[:] = sorted(d for d in dirnames if not d.startswith(".") and d not in skip
                             and not (here / d).is_symlink()) if depth < _DEPTH else []
        rel = here.relative_to(root).as_posix()
        out.append((rel or ".", sorted(filenames)))
    return out


def _topmost(dirs: list[str]) -> list[str]:
    """The directories no other of them holds."""
    keep: list[str] = []
    for d in sorted(dirs, key=lambda x: (x != ".", x.count("/"), x)):
        if not any(k == "." or d == k or d.startswith(k + "/") for k in keep):
            keep.append(d)
    return sorted(keep)


def _graph_languages(project: Path) -> dict[str, int]:
    path = config.out_dir(project) / "graph.json"
    try:
        with open(path, encoding="utf-8") as fh:
            header = json.load(fh).get("graph") or {}
        langs = header.get("languages") or {}
    except (OSError, ValueError, AttributeError):
        return {}
    if isinstance(langs, dict):
        return {str(k): int(v) for k, v in langs.items() if isinstance(v, int)}
    if isinstance(langs, list):
        return {str(x): 0 for x in langs}
    return {}


def units(project: Path | None = None) -> tuple[list[Unit], list[dict[str, str]]]:
    """The indexes this project can have, from its build files; and the
    languages its graph holds that no unit covers, each with why."""
    root = Path(project or config.PROJECT_DIR).resolve()
    seen = _walk(root)
    has = {d: set(files) for d, files in seen}

    def where(*names: str, suffix: str = "") -> list[str]:
        return [d for d, files in has.items()
                if any(n in files for n in names) or (suffix and any(f.endswith(suffix)
                                                                     for f in files))]

    out: list[Unit] = []
    # Python: one index of the whole project (scip-python follows its imports)
    if where("pyproject.toml", "setup.py", "setup.cfg", "requirements.txt") or \
            any(f.endswith(".py") for f in has.get(".", set())):
        out.append(Unit("python", "scip-python", ".",
                        ["scip-python", "index", ".", "--project-name", root.name,
                         "--output", "{out}"],
                        "npm install -g @sourcegraph/scip-python", "scip-python"))
    # TypeScript / JavaScript: each topmost tsconfig.json, else the root inferred
    ts = _topmost(where("tsconfig.json"))
    for d in ts:
        out.append(Unit("typescript", "scip-typescript", d,
                        ["scip-typescript", "index", "--output", "{out}"],
                        "npm install -g @sourcegraph/scip-typescript", "scip-typescript",
                        note="it reads the project's own names without node_modules; a "
                             "library's are then left unbound"))
    graph_langs = _graph_languages(root)
    js = "javascript" if "javascript" in graph_langs and "typescript" not in graph_langs \
        else "typescript"
    for d in ([] if ts else _topmost(where("package.json"))):
        out.append(Unit(js, "scip-typescript", d,
                        ["scip-typescript", "index", "--infer-tsconfig", "--output", "{out}"],
                        "npm install -g @sourcegraph/scip-typescript", "scip-typescript",
                        note="no tsconfig.json: it infers one"))
    # Go: one index per module
    for d in sorted(where("go.mod")):
        out.append(Unit("go", "scip-go", d, ["scip-go", "--output", "{out}"],
                        "go install github.com/scip-code/scip-go/cmd/scip-go@latest", "scip-go",
                        note="one module per index"))
    # Rust: at each topmost Cargo.toml (a workspace's root)
    for d in _topmost(where("Cargo.toml")):
        out.append(Unit("rust", "rust-analyzer", d,
                        ["rust-analyzer", "scip", ".", "--output", "{out}"],
                        "rustup component add rust-analyzer", "rust-analyzer",
                        note="it loads the Cargo workspace (cargo metadata)"))
    # JVM: scip-java runs the build with its compiler plugin
    for d in _topmost(where("pom.xml", "build.gradle", "build.gradle.kts", "settings.gradle",
                            "settings.gradle.kts", "build.sbt")):
        files = has[d]
        maven = "pom.xml" in files
        tool = "Maven" if maven else "sbt" if "build.sbt" in files else "Gradle"
        out.append(Unit("scala" if tool == "sbt" else "java", "scip-java", d,
                        ["scip-java", "index", "--output", "{out}",
                         *(["--", "test-compile", "-DskipTests"] if maven else [])],
                        "coursier install scip-java (or its jar from Maven Central)",
                        "scip-java",
                        note=f"runs the {tool} build: it has to succeed (a build failing on a "
                             "warning, -Werror or failOnWarning, gives no index). Kotlin "
                             "sources of the build are not indexed by it"))
    # .NET: each topmost solution, else each topmost project
    sln = _topmost(where(suffix=".sln") + where(suffix=".slnx"))
    for d in sln or _topmost(where(suffix=".csproj")):
        out.append(Unit("csharp", "scip-dotnet", d,
                        ["scip-dotnet", "index", "--output", "{out}"],
                        "dotnet tool install --global scip-dotnet", "scip-dotnet",
                        note="it runs dotnet restore and needs the SDK the projects target; "
                             "a project it cannot load is left out of the index"))
    # C / C++: a compilation database
    compdb = next((d for d in (".", "build") if "compile_commands.json" in has.get(d, set())
                   or (root / d / "compile_commands.json").is_file()), None)
    if compdb is not None:
        db = "compile_commands.json" if compdb == "." else f"{compdb}/compile_commands.json"
        out.append(Unit("cpp", "scip-clang", ".",
                        ["scip-clang", f"--compdb-path={db}", "--index-output-path={out}"],
                        "a release binary of sourcegraph/scip-clang", "scip-clang"))
    elif where("CMakeLists.txt") or where(suffix=".c") or where(suffix=".cpp") \
            or where(suffix=".cc"):
        out.append(Unit("cpp", "scip-clang", ".", [], "a release binary of sourcegraph/scip-clang",
                        "scip-clang", runnable=False,
                        note="needs a compilation database first: cmake -S . -B build "
                             "-DCMAKE_EXPORT_COMPILE_COMMANDS=ON (or any build that writes "
                             "compile_commands.json), then graphlore scip again"))
    # PHP: scip-php writes index.scip at the root, which is read as it is
    if "composer.json" in has.get(".", set()):
        out.append(Unit("php", "scip-php", ".", ["vendor/bin/scip-php"],
                        "composer require --dev davidrjenni/scip-php", "vendor/bin/scip-php",
                        runnable=False,
                        note="it writes index.scip at the project's root, which graphlore "
                             "reads as it is: run it there after composer install"))

    covered = {u.lang for u in out}
    if any(u.indexer == "scip-typescript" for u in out):
        covered |= {"javascript", "typescript"}
    if any(u.lang == "cpp" for u in out):
        covered |= {"c", "cpp"}
    if any(u.lang == "java" for u in out):
        covered |= {"java", "scala"}
    why = {
        "kotlin": "no command to run as it is: semanticdb-kotlinc 0.6.0 loads only into the "
                  "embeddable compiler 2.2.0 (K2JVMCompiler), then scip-java index-semanticdb; "
                  f"the steps are in {DOCS}",
        "scala": f"scalac -Xsemanticdb, then scip-java index-semanticdb ({DOCS})",
        "ruby": "graphlore reads no Ruby indexer's index yet",
        "swift": "graphlore reads no Swift indexer's index yet",
        "php": "no composer.json at the root: scip-php needs one",
    }
    uncovered = [{"language": lang, "why": why.get(lang, f"no build file of it was found ({DOCS})")}
                 for lang in sorted(graph_langs) if lang not in covered]
    return out, uncovered


def status(project: Path | None = None, langs: set[str] | None = None) -> dict[str, Any]:
    """What ``graphlore scip`` prints: each unit, installed or not, its command
    and whether its index is there; the languages left uncovered."""
    root = Path(project or config.PROJECT_DIR).resolve()
    found, uncovered = units(root)
    if langs:
        found = [u for u in found if u.lang in langs or (u.lang == "cpp" and "c" in langs)]
    rows = []
    for u in found:
        out = u.output(root)
        rows.append({
            "name": u.name(), "language": u.lang, "indexer": u.indexer,
            "directory": u.directory, "runnable": u.runnable,
            "installed": u.installed(root),
            "command": u.command(root) if u.runnable else u.argv,
            "install": u.install, "note": u.note,
            "index": out.relative_to(root).as_posix() if out.is_file() else "",
        })
    return {"project": str(root), "units": rows, "uncovered": uncovered,
            "output_dir": (config.out_dir(root) / SUBDIR).relative_to(root).as_posix(),
            "docs": DOCS}


def _shown(argv: list[str], cwd: Path) -> str:
    """The command as typed in ``cwd``: its own paths relative to it."""
    out = []
    for a in argv:
        head, sep, path = a.rpartition("=") if "=" in a and os.sep in a else ("", "", a)
        if os.path.isabs(path):
            path = os.path.relpath(path, cwd)
        out.append(head + sep + path)
    return " ".join(out)


def render_text(s: dict[str, Any]) -> str:
    root = Path(s["project"])
    lines = [f"graphlore scip: {len(s['units'])} index(es) this project can have; "
             f"each is written to {s['output_dir']}/ and read with no setting"]
    for u in s["units"]:
        state = ("index present: " + u["index"]) if u["index"] else "no index yet"
        inst = "installed" if u["installed"] else f"not installed ({u['install']})"
        lines.append(f"- {u['name']}: {u['indexer']} in {u['directory']}, {inst}; {state}")
        if u["runnable"]:
            here = root / u["directory"]
            go = "" if u["directory"] == "." else f"cd {u['directory']} && "
            lines.append(f"    {go}{_shown(u['command'], here)}")
        elif u["command"]:
            go = "" if u["directory"] == "." else f"cd {u['directory']} && "
            lines.append(f"    by hand: {go}{' '.join(u['command'])}")
        if u["note"]:
            lines.append(f"    {u['note']}")
    for x in s["uncovered"]:
        lines.append(f"- {x['language']}: {x['why']}")
    if not s["units"] and not s["uncovered"]:
        lines.append("  no build file of a language with an indexer was found")
    lines.append("`graphlore scip --run` runs the installed ones (it runs the project's build).")
    return "\n".join(lines) + "\n"


def run(project: Path | None = None, langs: set[str] | None = None) -> dict[str, Any]:
    """Run each installed indexer of a runnable unit. Each writes to a temporary
    file renamed onto its index when it succeeds, so a failed run leaves the
    index there before it as it was. Raises ``RuntimeError`` offline."""
    if config.offline():
        raise RuntimeError("GRAPHLORE_OFFLINE=1: an indexer runs the project's build, which "
                           "may fetch dependencies, so none was run")
    root = Path(project or config.PROJECT_DIR).resolve()
    s = status(root, langs)
    try:
        limit = float(config.env("SCIP_TIMEOUT", "1800") or 1800)
    except ValueError:
        limit = 1800.0
    found = {u.name(): u for u in units(root)[0]}
    results = []
    for row in s["units"]:
        u = found[row["name"]]
        if not u.runnable or not row["installed"]:
            results.append({"name": u.name(), "ran": False,
                            "why": "not runnable as it is" if not u.runnable else
                                   f"{u.indexer} is not installed ({u.install})"})
            continue
        final = u.output(root)
        final.parent.mkdir(parents=True, exist_ok=True)
        # beside it, under a directory the reader does not look in, with the
        # name the indexer wants (scip-java takes only a `.scip` file)
        part = final.parent / ".part" / final.name
        part.parent.mkdir(exist_ok=True)
        part.unlink(missing_ok=True)
        argv = [a.replace("{out}", str(part)) for a in u.argv]
        cwd = (root / u.directory).resolve()
        try:
            cwd.relative_to(root)
        except ValueError:
            results.append({"name": u.name(), "ran": False, "why": "outside the project"})
            continue
        print(f"graphlore scip: {u.name()}: {_shown(argv, cwd)} (in {u.directory})",
              file=sys.stderr)
        try:
            sys.stderr.flush()
            sys.stderr.fileno()
            streamed = True     # the indexer's own output goes straight to the log
        except (AttributeError, OSError, ValueError):
            streamed = False    # stderr is no file (a test's capture): pass it on after
        try:
            done = subprocess.run(argv, cwd=cwd, timeout=limit, check=False,
                                  stdout=sys.stderr if streamed else subprocess.PIPE,
                                  stderr=sys.stderr if streamed else subprocess.STDOUT)
            if not streamed and done.stdout:
                sys.stderr.write(done.stdout.decode("utf-8", "replace"))
            code: int | str = done.returncode
        except subprocess.TimeoutExpired:
            code = f"stopped after {limit:g} s (GRAPHLORE_SCIP_TIMEOUT)"
        except OSError as e:
            code = f"could not start: {e}"
        if code == 0 and part.is_file() and part.stat().st_size > 0:
            os.replace(part, final)
            results.append({"name": u.name(), "ran": True, "ok": True,
                            "index": final.relative_to(root).as_posix()})
        else:
            part.unlink(missing_ok=True)
            why = code if isinstance(code, str) else (
                f"exit {code}" if code else "it wrote no index")
            results.append({"name": u.name(), "ran": True, "ok": False, "why": why})
    return {**s, "results": results}


def main(project: str = "", do_run: bool = False, langs: str = "", fmt: str = "text") -> int:
    """The CLI's entry: 0 done, 1 an indexer failed, 2 nothing could be done
    (offline with --run, or no unit to index)."""
    root = Path(project).resolve() if project else config.PROJECT_DIR
    want = {x.strip() for x in langs.split(",") if x.strip()} or None
    if not do_run:
        s = status(root, want)
        sys.stdout.write(json.dumps(s, indent=2) + "\n" if fmt == "json" else render_text(s))
        return 0 if s["units"] or s["uncovered"] else 2
    try:
        r = run(root, want)
    except RuntimeError as e:
        print(f"graphlore scip: {e}", file=sys.stderr)
        return 2
    if fmt == "json":
        sys.stdout.write(json.dumps(r, indent=2) + "\n")
    for x in r["results"]:
        if x.get("ok"):
            print(f"graphlore scip: {x['name']}: written {x['index']}", file=sys.stderr)
        else:
            print(f"graphlore scip: {x['name']}: {'failed' if x['ran'] else 'skipped'}: "
                  f"{x['why']}", file=sys.stderr)
    if not r["results"]:
        print("graphlore scip: no build file of a language with an indexer was found",
              file=sys.stderr)
        return 2
    return 1 if any(x["ran"] and not x.get("ok") for x in r["results"]) else 0
