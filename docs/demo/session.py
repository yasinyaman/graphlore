"""Turns a recorded agent session into the script of one of docs/demo's videos:
session.json (Claude Code, the README's: three questions) or session-omp.json
(omp: a feature added to the sample application, in three turns).

Claude Code, one stream-json file per turn:

    claude -p "QUESTION" --model sonnet --output-format stream-json --verbose \
        --append-system-prompt "$(cat system.txt)" \
        --allowedTools mcp__plugin_graphlore_graphlore Read Grep Glob > q1.jsonl
    claude -p "NEXT" --resume SESSION --fork-session ... > q2.jsonl
    python docs/demo/session.py q1.jsonl q2.jsonl q3.jsonl --root /path/to/storefront \
        --question "QUESTION" --question "NEXT" --question ...

omp, one JSON-mode file per turn, the later turns resuming the first's session:

    omp -p --mode json --model anthropic/claude-sonnet-5-5 --auto-approve --no-title \
        --append-system-prompt "$(cat system.txt)" "QUESTION" > q1.jsonl < /dev/null
    omp -p --mode json ... --resume SESSION "NEXT" > q2.jsonl < /dev/null
    python docs/demo/session.py --client omp q1.jsonl q2.jsonl q3.jsonl --root ... --question ...

Each file is one turn of a session run in a copy of examples/storefront with the
graphlore plugin installed from this repository (`GRAPHLORE_OFFLINE=1`), and
system.txt appended to the system prompt:

    Answer in at most six lines of plain text, each under 170 characters: no
    headings, no tables, no preamble and no closing remarks, so the answer fits a
    terminal window. Name code as file:line.

(one line in the file). Nothing here is written by hand: the question, the tool
calls with their arguments and the answer are the transcript's, and the one line
under each tool call is `summary()` of the reply's own fields. What the client
does to load a tool's schema before its first call is left out: Claude Code's
ToolSearch, and omp's `--help` of a tool's command. omp runs an MCP tool as a
command of its shell tool, several to one shell call; each of them is a step
here, with the arguments and the reply omp records for it. A string argument
over 110 characters (a patch, a file's content, a long command) is cut, with
"…" where it was cut.
"""

from __future__ import annotations

import argparse
import json
import re
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
PREFIX = "mcp__plugin_graphlore_graphlore__"        # Claude Code's name of a plugin tool
OMP_PREFIX = "mcp__graphlore_graphlore_"           # omp's name of the plugin's tool command
HARNESS_TOOLS = {"ToolSearch"}
ARG_MAX = 110                                       # characters of a string argument kept
# what omp's shell tool appends to a command's output: "[exit code 1]", "[took 1.86s]"
OMP_FOOTER = re.compile(r"^\[(exit code|took|next call)\b.*\]$")
PYTEST_TOTAL = re.compile(r"^\d+ (passed|failed).* in [\d.]+s$")
CLIENTS = {"claude-code": ("Claude Code", "session.json"), "omp": ("omp", "session-omp.json")}


def summary(tool: str, reply: str, root: str) -> tuple[str, bool]:
    """One line for a tool's reply, and whether the reply is an error."""
    reply = reply.replace(root.rstrip("/") + "/", "").replace(root, ".")
    if not reply.lstrip().startswith("{"):
        lines = reply.strip().splitlines()
        first = lines[0] if lines else ""
        if first.startswith(("ERROR", "Error:")):
            # "ERROR: graphlore-out/graph.json not found. Run the graphlore_build tool first (…)"
            return first.removeprefix("Error: ").split(" (project directory")[0], True
        if first.startswith("[Skill file:"):
            # omp's read of a skill: "[Skill file: …/skills/graphlore-explore/SKILL.md]"
            return f"the {Path(first[:-1]).parent.name} skill, {len(lines) - 1} lines", False
        if tool == "edit":
            # omp's edit: a "[path]" line, then the changed lines, per file
            files = [line[1:-1] for line in lines if re.fullmatch(r"\[[\w./-]+\]", line)]
            return (f"{len(files)} file(s) changed: {', '.join(files)}" if files else first), False
        if tool == "bash":
            said = [line for line in lines if line.strip() and not OMP_FOOTER.match(line)]
            total = [line for line in said if PYTEST_TOTAL.match(line)]
            first = total[-1] if total else said[0] if said else "(no output)"
            more = len(said) - 1
            return first.strip() + (f" (+{more} more lines)" if more > 0 else ""), False
        if len(lines) > 1 and tool[:1].isupper():     # a client's own tool: Grep, Glob, Read
            return f"{first} (+{len(lines) - 1} more lines)", False
        return first, False
    data: dict[str, Any] = json.loads(reply)
    if isinstance(data.get("error"), str):
        return data["error"].split(" (project directory")[0], True
    if tool == "graphlore_build":
        return str(data.get("output", "")).splitlines()[0], False
    if tool == "graphlore_impact":
        node, count, hops = data.get("node"), data.get("count"), data.get("hops")
        direction = data.get("direction")
        if direction == "dependencies":
            line = f"{node} depends on {count} node(s) within {hops} hops"
        elif direction == "both":
            line = f"{count} node(s) within {hops} hops of {node}, both ways"
        else:
            line = f"{count} node(s) depend on {node} within {hops} hops"
        counts = data.get("relation_counts") or {}
        crossing = [f"{name} {counts[name]}" for name in ("calls", "http_calls", "handles",
                                                         "writes", "documents") if counts.get(name)]
        if crossing:
            line += " · " + ", ".join(crossing)
        chokepoints = data.get("chokepoints") or []
        if chokepoints:
            line += f" · chokepoint {chokepoints[0].get('node')}"
        return line, False
    if tool == "graphlore_locate":
        seed = data.get("seed") or {}
        nodes = (data.get("structure") or {}).get("nodes")
        where = f"{seed.get('file')}:{seed.get('line')}"
        line = f"seed {seed.get('node')} {where} · {nodes} nodes around it"
        hidden = data.get("hidden_link_count")
        if hidden:
            line += f" · {hidden} hidden link(s)"
        return line, False
    if tool == "graphlore_search":
        matches = data.get("matches") or []
        if not matches:
            return str(data.get("note") or "no match"), False
        names = ", ".join(str(m.get("node")) for m in matches[:4])
        more = data.get("total", len(matches)) - min(len(matches), 4)
        tail = f" +{more} more" if more > 0 else ""
        return f"{data.get('total')} match(es): {names}{tail}", False
    if tool == "graphlore_routes":
        routes = data.get("routes") or []
        named = ", ".join(f"{r.get('method')} {r.get('pattern')}" for r in routes[:3])
        more = f" +{len(routes) - 3} more" if len(routes) > 3 else ""
        return f"{data.get('count', len(routes))} route(s): {named}{more}", False
    if tool == "graphlore_overview":
        gods = ", ".join(str(g.get("node")) for g in (data.get("god_nodes") or [])[:3])
        return (f"{data.get('nodes')} nodes, {data.get('edges')} edges, "
                f"{data.get('communities')} communities · most connected: {gods}"), False
    if tool == "graphlore_path":
        if not data.get("found"):
            return f"no path from {data.get('from')} to {data.get('to')}", False
        steps = data.get("path") or []
        chain = " → ".join([str(steps[0].get("from"))] + [str(x.get("to")) for x in steps]
                           ) if steps else f"{data.get('from')} → {data.get('to')}"
        inferred = data.get("inferred_steps")
        return f"{data.get('hops')} hop(s): {chain}" + (f" · {inferred} inferred" if inferred
                                                        else ""), False
    if tool == "graphlore_neighbors":
        rows = data.get("neighbors") or []
        named = ", ".join(f"{r.get('relation')} {r.get('node')}" for r in rows[:3])
        more = f" +{len(rows) - 3} more" if len(rows) > 3 else ""
        total = data.get("total", len(rows))
        return f"{total} neighbor(s) of {data.get('node')}: {named}{more}", False
    if tool == "graphlore_tests_for":
        counts = ", ".join(f"{data.get(key + '_count', 0)} {key.replace('_', ' ')}"
                           for key in ("direct", "through_one_caller", "weak"))
        return f"tests for {data.get('node')}: {counts}", False
    if tool == "graphlore_surprises":
        states = data.get("shared_state") or []
        named = ", ".join(f"{s.get('state')} ({s.get('kind')})" for s in states)
        return (f"{data.get('total')} surprising links · {data.get('shared_state_total')} shared "
                f"state(s) with no call path: {named}"), False
    return reply[:120], False


def unrooted(value: Any, root: str) -> Any:
    """An argument with the session's project directory left out of its paths,
    and a long string cut."""
    if isinstance(value, str):
        value = value.replace(root.rstrip("/") + "/", "").replace(root, ".")
        return value if len(value) <= ARG_MAX else value[:ARG_MAX].rstrip() + "…"
    if isinstance(value, dict):
        return {key: unrooted(item, root) for key, item in value.items()}
    if isinstance(value, list):
        return [unrooted(item, root) for item in value]
    return value


def turn(path: Path, root: str) -> dict[str, Any]:
    """One turn of a Claude Code session, from its stream-json transcript."""
    events = [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines() if line]
    calls: dict[str, dict[str, Any]] = {}
    steps: list[dict[str, Any]] = []
    answer: list[str] = []
    out: dict[str, Any] = {}
    for event in events:
        kind = event.get("type")
        if kind == "system" and event.get("subtype") == "init":
            out["model"] = event.get("model")
        elif kind == "assistant":
            for part in event["message"]["content"]:
                if part["type"] == "tool_use" and part["name"] not in HARNESS_TOOLS:
                    step = {"tool": part["name"].removeprefix(PREFIX),
                            "args": unrooted(part["input"], root),
                            "plugin": part["name"].startswith(PREFIX)}
                    calls[part["id"]] = step
                    steps.append(step)
                elif part["type"] == "text" and part["text"].strip():
                    answer = [part["text"].strip()]     # the last text is the answer
        elif kind == "user":
            for part in event["message"]["content"]:
                if isinstance(part, dict) and part.get("type") == "tool_result":
                    step = calls.get(part.get("tool_use_id", ""))
                    if step is None:
                        continue
                    body = part.get("content")
                    if isinstance(body, list):
                        texts = [str(x.get("text", "")) for x in body if isinstance(x, dict)]
                        body = "\n".join(texts)
                    step["result"], step["error"] = summary(step["tool"], str(body or ""), root)
        elif kind == "result":
            out["seconds"] = round(event.get("duration_ms", 0) / 1000, 1)
    out["steps"] = steps
    out["answer"] = answer[0] if answer else ""
    return out


def _omp_text(content: Any) -> str:
    return "\n".join(str(x.get("text", "")) for x in content or [] if isinstance(x, dict))


def _omp_command_steps(details: dict[str, Any], output: str, root: str) -> list[dict[str, Any]]:
    """The plugin's tool commands one omp shell call ran, a step each."""
    steps = []
    for command in details.get("toolCommands") or []:
        if command.get("mode") != "execute":       # `--help`: the schema, read before a call
            continue
        name = str(command.get("tool", ""))
        tool = name.removeprefix(OMP_PREFIX)
        inner = command.get("inner") or {}
        if inner.get("structuredContent") is not None:
            reply = json.dumps(inner["structuredContent"])
        elif inner:
            reply = _omp_text(inner.get("rawContent"))
        else:
            # refused before it ran: the shell printed why, as "NAME: unexpected argument …"
            said = [line for line in output.splitlines() if line.startswith(name + ": ")]
            reply = "ERROR: " + (said[0].removeprefix(name + ": ") if said else "refused")
        result, error = summary(tool, reply, root)
        steps.append({"tool": tool, "args": unrooted(command.get("args") or {}, root),
                      "plugin": name.startswith(OMP_PREFIX),
                      "result": result, "error": error or command.get("exitCode", 0) != 0})
    return steps


def turn_omp(path: Path, root: str) -> dict[str, Any]:
    """One turn of an omp session, from its `--mode json` transcript."""
    events = [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines() if line]
    started: dict[str, dict[str, Any]] = {}
    steps: list[dict[str, Any]] = []
    out: dict[str, Any] = {}
    asked = ended = None
    answer = ""
    for event in events:
        kind = event.get("type")
        message = event.get("message") or {}
        if kind == "message_end" and message.get("role") == "user" and asked is None:
            asked = message.get("timestamp")
        elif kind == "message_end" and message.get("role") == "assistant":
            out["model"] = message.get("model")
            ended = message.get("timestamp", 0) + (message.get("duration") or 0)
            texts = [p["text"].strip() for p in message.get("content", [])
                     if p.get("type") == "text" and p["text"].strip()]
            if texts:
                answer = texts[-1]                    # the last text is the answer
        elif kind == "tool_execution_start":
            started[event["toolCallId"]] = event
        elif kind == "tool_execution_end":
            result = event.get("result") or {}
            details = result.get("details") or {}
            output = _omp_text(result.get("content"))
            if details.get("toolCommands"):
                steps.extend(_omp_command_steps(details, output, root))
                continue
            name = event.get("toolName", "")
            args = (started.get(event["toolCallId"]) or {}).get("args") or {}
            line, error = summary(name, output, root)
            steps.append({"tool": name, "args": unrooted(args, root),
                          "plugin": str(args.get("path", "")).startswith("skill://graphlore"),
                          "result": line, "error": error or bool(event.get("isError"))})
    if asked is not None and ended is not None:
        out["seconds"] = round((ended - asked) / 1000, 1)
    out["steps"] = steps
    out["answer"] = answer
    return out


def main() -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").split("\n\n")[0])
    parser.add_argument("turns", nargs="+", type=Path, help="one transcript file per turn")
    parser.add_argument("--client", choices=sorted(CLIENTS), default="claude-code",
                        help="the agent the session was recorded in (default: claude-code)")
    parser.add_argument("--question", action="append", default=[],
                        help="the question of each turn, in order (the transcript holds no prompt)")
    parser.add_argument("--root", required=True, help="the project directory of the session")
    parser.add_argument("--out", type=Path, help="default: session.json, or session-omp.json")
    args = parser.parse_args()
    if len(args.question) != len(args.turns):
        parser.error("one --question per turn")
    client, default_out = CLIENTS[args.client]
    read = turn_omp if args.client == "omp" else turn
    turns = []
    for path, question in zip(args.turns, args.question, strict=True):
        turns.append({"question": question, **read(path, args.root)})
    session = {"project": "examples/storefront", "client": client, "turns": turns}
    out = args.out or HERE / default_out
    out.write_text(json.dumps(session, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"{out}: {len(turns)} turn(s)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
