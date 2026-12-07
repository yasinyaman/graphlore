"""Turns a recorded Claude Code session into docs/demo/session.json, the script
of the README's video.

    claude -p "QUESTION" --model sonnet --output-format stream-json --verbose \
        --allowedTools mcp__plugin_graphlore_graphlore Read Grep Glob > q1.jsonl
    claude -p "NEXT" --resume SESSION --fork-session ... > q2.jsonl
    python docs/demo/session.py q1.jsonl q2.jsonl q3.jsonl --root /path/to/storefront

Each file is one turn of a session run in a copy of examples/storefront with the
graphlore plugin installed (`GRAPHLORE_OFFLINE=1`, and a system prompt appended
that asks for answers of at most seven plain lines, so they fit the frame).
Nothing here is written by hand: the question, the tool calls with their
arguments and the answer are the transcript's, and the one line under each tool
call is `summary()` of the reply's own fields. Claude Code's own ToolSearch
calls (it loads a tool's schema before the first call) are left out.
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
PREFIX = "mcp__plugin_graphlore_graphlore__"
HARNESS_TOOLS = {"ToolSearch"}


def summary(tool: str, reply: str, root: str) -> tuple[str, bool]:
    """One line for a tool's reply, and whether the reply is an error."""
    reply = reply.replace(root.rstrip("/") + "/", "").replace(root, ".")
    if not reply.lstrip().startswith("{"):
        first = reply.strip().splitlines()[0] if reply.strip() else ""
        if first.startswith("ERROR"):
            # "ERROR: graphlore-out/graph.json not found. Run the graphlore_build tool first (…)"
            return first.split(" (project directory")[0], True
        return first, False
    data: dict[str, Any] = json.loads(reply)
    if tool == "graphlore_build":
        return str(data.get("output", "")).splitlines()[0], False
    if tool == "graphlore_impact":
        node, count, hops = data.get("node"), data.get("count"), data.get("hops")
        if data.get("direction") == "dependencies":
            line = f"{node} depends on {count} node(s) within {hops} hops"
        else:
            line = f"{count} node(s) depend on {node} within {hops} hops"
        counts = data.get("relation_counts") or {}
        crossing = [f"{name} {counts[name]}" for name in ("calls", "http_calls", "handles",
                                                         "documents") if counts.get(name)]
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
    if tool == "graphlore_surprises":
        states = data.get("shared_state") or []
        named = ", ".join(f"{s.get('state')} ({s.get('kind')})" for s in states)
        return (f"{data.get('total')} surprising links · {data.get('shared_state_total')} shared "
                f"state(s) with no call path: {named}"), False
    return reply[:120], False


def turn(path: Path, root: str) -> dict[str, Any]:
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
                    step = {"tool": part["name"].removeprefix(PREFIX), "args": part["input"],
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


def main() -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").split("\n\n")[0])
    parser.add_argument("turns", nargs="+", type=Path, help="one stream-json file per turn")
    parser.add_argument("--question", action="append", default=[],
                        help="the question of each turn, in order (the transcript holds no prompt)")
    parser.add_argument("--root", required=True, help="the project directory of the session")
    parser.add_argument("--out", type=Path, default=HERE / "session.json")
    args = parser.parse_args()
    if len(args.question) != len(args.turns):
        parser.error("one --question per turn")
    turns = []
    for path, question in zip(args.turns, args.question, strict=True):
        turns.append({"question": question, **turn(path, args.root)})
    session = {"project": "examples/storefront", "client": "Claude Code", "turns": turns}
    args.out.write_text(json.dumps(session, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"{args.out}: {len(turns)} turn(s)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
