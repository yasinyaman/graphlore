#!/usr/bin/env python3
"""Index each repository with each tool, on its own copy, with a fresh HOME.

  timed    wall time, peak RSS of the waited-for process tree (getrusage),
           size of the index on disk (in the repository and under HOME)
  tree     peak of the summed RSS of every process that carries the run's
           HOME, sampled every 20 ms, and their CPU time: for a tool that hands
           the work to a detached daemon, which getrusage never sees
           (codebase-memory-mcp does). It counts shared pages once per process,
           so it overstates a tool that runs many processes
  offline  the build in a network namespace with no network (unshare -rnm)
           under strace, with a logging proxy and a logging DNS server on
           loopback: did it finish, which hosts did it try to reach
  quiet    as offline, with each tool's documented switches for telemetry and
           downloads set (QUIET)

  python index_bench.py MODE [TOOL ...] [REPO ...]

Runs land under WORK/runs/MODE/TOOL/REPO; results in results/index-MODE.json.
Linux only (unshare, strace, /proc).
"""

from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
import sys
import threading
import time
from pathlib import Path

from common import (
    CBM,
    CRG,
    GL_PY,
    GRAPHIFY,
    HERE,
    NPMBIN,
    REPO_DIR,
    REPOWISE,
    RESULTS,
    RUNS,
    WORK,
    repo_keys,
)

TOOLS: dict[str, dict] = {
    "graphlore": {
        "cmd": lambda d: [
            str(GL_PY),
            "-m",
            "graphlore_engine",
            "build",
            ".",
            "--out",
            "graphlore-out/graph.json",
            "--out-dir-name",
            "graphlore-out",
        ],
        "store": ["graphlore-out"],
    },
    "graphify": {"cmd": lambda d: [str(GRAPHIFY), "update", "."], "store": ["graphify-out"]},
    "code-review-graph": {
        "cmd": lambda d: [str(CRG), "build", "--repo", "."],
        "store": [".code-review-graph"],
    },
    "codegraph": {
        "cmd": lambda d: [str(NPMBIN / "codegraph"), "init", ".", "-y"],
        "store": [".codegraph"],
    },
    "gitnexus": {
        "cmd": lambda d: [str(NPMBIN / "gitnexus"), "analyze", ".", "--skip-agents-md"],
        "store": [".gitnexus"],
    },
    "codebase-memory-mcp": {
        "cmd": lambda d: [
            str(CBM),
            "cli",
            "--quiet",
            "index_repository",
            json.dumps({"repo_path": str(d)}),
        ],
        "store": [],  # under HOME
    },
    "repowise": {
        "cmd": lambda d: [str(REPOWISE), "init", ".", "--no-prose", "-y"],
        "store": [".repowise"],
    },
}

# each tool's documented switches for telemetry and downloads
QUIET: dict[str, dict[str, str]] = {
    "gitnexus": {"GITNEXUS_LBUG_EXTENSION_INSTALL": "load-only"},
    "codegraph": {"CODEGRAPH_TELEMETRY": "0"},
    "repowise": {"REPOWISE_OFFLINE": "1", "REPOWISE_TELEMETRY_DISABLED": "1", "DO_NOT_TRACK": "1"},
}

MEASURE = r"""
import json, resource, subprocess, sys, time
t = time.monotonic()
p = subprocess.run(sys.argv[2:], cwd=sys.argv[1], stdout=subprocess.PIPE,
                   stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)
wall = time.monotonic() - t
ru = resource.getrusage(resource.RUSAGE_CHILDREN)
print(json.dumps({"rc": p.returncode, "wall_s": round(wall, 2),
                  "maxrss_mb": round(ru.ru_maxrss / 1024, 1),
                  "cpu_s": round(ru.ru_utime + ru.ru_stime, 2),
                  "tail": p.stdout.decode("utf-8", "replace")[-1500:]}))
"""

PROXY = r"""
import socket, sys, threading
log = open(sys.argv[1], "a", buffering=1)
s = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.bind(("127.0.0.1", 18080)); s.listen(64)
def h(c):
    try:
        log.write(c.recv(4096).decode("latin-1", "replace").split("\r\n", 1)[0] + "\n")
        c.sendall(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")
    except Exception:
        pass
    finally:
        c.close()
while True:
    c, _ = s.accept(); threading.Thread(target=h, args=(c,), daemon=True).start()
"""


def du(paths: list[Path]) -> int:
    total = 0
    for p in paths:
        if p.is_file():
            total += p.stat().st_size
        elif p.is_dir():
            total += sum(
                f.stat().st_size for f in p.rglob("*") if f.is_file() and not f.is_symlink()
            )
    return total


def prep(tool: str, repo: str, tag: str) -> tuple[Path, Path]:
    run = RUNS / tag / tool
    work, home = run / repo, run / f"home-{repo}"
    for p in (work, home):
        if p.exists():
            shutil.rmtree(p)
    shutil.copytree(REPO_DIR / repo, work, symlinks=True)
    home.mkdir(parents=True)
    return work, home


def env_for(home: Path, offline: bool, extra: dict[str, str] | None = None) -> dict[str, str]:
    env = dict(os.environ)
    env.update(
        HOME=str(home),
        XDG_CACHE_HOME=str(home / ".cache"),
        XDG_CONFIG_HOME=str(home / ".config"),
        XDG_DATA_HOME=str(home / ".local/share"),
    )
    env["PATH"] = f"{NPMBIN}:{env['PATH']}"
    env.pop("VIRTUAL_ENV", None)
    if offline:
        for k in ("NO_PROXY", "no_proxy", "GLOBAL_AGENT_HTTP_PROXY"):
            env.pop(k, None)
        for k in (
            "HTTPS_PROXY",
            "HTTP_PROXY",
            "https_proxy",
            "http_proxy",
            "ALL_PROXY",
            "all_proxy",
        ):
            env[k] = "http://127.0.0.1:18080"
    env.update(extra or {})
    return env


def timed(tool: str, repo: str) -> dict:
    work, home = prep(tool, repo, "timed")
    spec = TOOLS[tool]
    out = subprocess.run(
        [sys.executable, "-c", MEASURE, str(work), *spec["cmd"](work)],
        env=env_for(home, False),
        capture_output=True,
        text=True,
        timeout=3600,
    )
    try:
        res = json.loads(out.stdout.strip().splitlines()[-1])
    except (ValueError, IndexError):
        res = {"rc": -1, "tail": (out.stdout + out.stderr)[-1500:]}
    res["store_bytes"] = du([work / s for s in spec["store"]]) + du([home])
    return res


def _scan(tag: bytes) -> dict[str, tuple[float, float]]:
    tck = os.sysconf("SC_CLK_TCK")
    rows = {}
    for pid in os.listdir("/proc"):
        if not pid.isdigit():
            continue
        try:
            if tag not in Path(f"/proc/{pid}/environ").read_bytes():
                continue
            st = Path(f"/proc/{pid}/status").read_text()
            rss = int(next(x for x in st.splitlines() if x.startswith("VmRSS")).split()[1]) / 1024
            f = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
            rows[pid] = (rss, (int(f[11]) + int(f[12])) / tck)
        except (OSError, StopIteration, IndexError):
            pass
    return rows


def tree(tool: str, repo: str) -> dict:
    work, home = prep(tool, repo, "tree")
    tag = f"HOME={home}".encode()
    peak, cpu, stop = [0.0], {}, [False]

    def poll() -> None:
        while not stop[0]:
            rows = _scan(tag)
            peak[0] = max(peak[0], sum(r for r, _ in rows.values()))
            for pid, (_, c) in rows.items():
                cpu[pid] = max(cpu.get(pid, 0.0), c)
            time.sleep(0.02)

    th = threading.Thread(target=poll)
    th.start()
    p = subprocess.Popen(
        TOOLS[tool]["cmd"](work),
        cwd=work,
        env=env_for(home, False),
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        stdin=subprocess.DEVNULL,
    )
    p.wait()
    time.sleep(0.2)
    stop[0] = True
    th.join()
    left = _scan(tag)
    for pid in left:  # only the processes this run started (its HOME)
        try:
            os.kill(int(pid), 15)
        except OSError:
            pass
    return {
        "rc": p.returncode,
        "peak_rss_mb_tree": round(peak[0], 1),
        "cpu_s_sampled": round(sum(cpu.values()), 2),
        "procs": len(cpu),
        "left_running": len(left),
    }


def offline(tool: str, repo: str, tag: str, extra: dict[str, str] | None = None) -> dict:
    work, home = prep(tool, repo, tag)
    trace, plog, dlog = (home.parent / f"{n}-{repo}.txt" for n in ("strace", "proxy", "dns"))
    for f in (trace, plog, dlog):
        f.unlink(missing_ok=True)
    resolv = WORK / "resolv.conf"
    resolv.write_text("nameserver 127.0.0.1\n")
    py = sys.executable
    script = (
        f"mount --bind {resolv} /etc/resolv.conf; {py} {HERE / 'lo_up.py'}; "
        f"{py} {HERE / 'dnslog.py'} {dlog} & DP=$!; "
        f"{py} -c '{PROXY}' {plog} & PP=$!; sleep 0.3; "
        f"cd {work} && strace -f -qq -e trace=connect -o {trace} "
        + " ".join(_q(a) for a in TOOLS[tool]["cmd"](work))
        + "; RC=$?; kill $PP $DP; exit $RC"
    )
    t = time.monotonic()
    p = subprocess.run(
        ["unshare", "-rnm", "bash", "-c", script],
        env=env_for(home, True, extra),
        capture_output=True,
        text=True,
        timeout=3600,
    )
    wall = time.monotonic() - t
    hosts: set[str] = set()
    addrs: set[str] = set()
    if plog.exists():
        for line in plog.read_text().splitlines():
            m = re.match(r"(?:CONNECT|GET|POST|HEAD|PUT) (\S+)", line)
            if m:
                hosts.add(m.group(1))
    if dlog.exists():
        hosts |= {"dns:" + x.strip() for x in dlog.read_text().splitlines() if x.strip()}
    if trace.exists():
        for m in re.finditer(
            r'sin6?_addr=inet_(?:addr|pton)\((?:AF_INET6, )?"([^"]+)"\)',
            trace.read_text(errors="replace"),
        ):
            if m.group(1) not in ("127.0.0.1", "::1"):
                addrs.add(m.group(1))
    return {
        "rc": p.returncode,
        "wall_s": round(wall, 2),
        "hosts": sorted(hosts),
        "addrs": sorted(addrs),
        "env": extra or {},
        "tail": (p.stdout + p.stderr)[-800:],
    }


def _q(a: str) -> str:
    return "'" + a.replace("'", "'\\''") + "'"


def main() -> None:
    mode = sys.argv[1]
    if mode not in ("timed", "tree", "offline", "quiet"):
        sys.exit(__doc__)
    tools = [t for t in sys.argv[2:] if t in TOOLS] or (
        list(QUIET) if mode == "quiet" else list(TOOLS)
    )
    repos = [r for r in sys.argv[2:] if r not in TOOLS] or repo_keys()
    RESULTS.mkdir(exist_ok=True)
    out = RESULTS / f"index-{mode}.json"
    results = json.loads(out.read_text()) if out.exists() else {}
    for tool in tools:
        for repo in repos:
            print(f"[{mode}] {tool} {repo} ...", flush=True)
            try:
                if mode == "timed":
                    r = timed(tool, repo)
                elif mode == "tree":
                    r = tree(tool, repo)
                else:
                    r = offline(tool, repo, mode, QUIET.get(tool) if mode == "quiet" else None)
            except subprocess.TimeoutExpired:
                r = {"rc": "timeout"}
            results.setdefault(tool, {})[repo] = r
            print("   ", {k: v for k, v in r.items() if k != "tail"}, flush=True)
            out.write_text(json.dumps(results, indent=1, sort_keys=True))


if __name__ == "__main__":
    main()
