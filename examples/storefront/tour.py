#!/usr/bin/env python3
"""A guided tour of graphlore on the Storefront sample application.

    python examples/storefront/tour.py                      # the tour, as Markdown
    python examples/storefront/tour.py --markdown TOUR.md   # written to a file
    python examples/storefront/tour.py --workdir /tmp/shop  # keep the working copy there

The tour copies the application into a working directory, makes it a git
repository, builds its graph with graphlore's native engine and asks the
questions a developer or a coding agent asks of an unfamiliar codebase. Each
answer is the reply of the graphlore tool an MCP client would call, unedited
except for its length, with what it cost in tokens beside what reading the
same files costs. It ends with a pull request that `graphlore review` refuses.

Every step states what its reply must contain; the tour exits 1 when a reply
does not, so the tour is also a check that graphlore still finds what this
page says it finds. Nothing here reaches the network.
"""
from __future__ import annotations

import argparse
import os
import re
import shutil
import subprocess
import sys
import tempfile
from dataclasses import dataclass, field
from pathlib import Path

HERE = Path(__file__).resolve().parent
# What is copied: the application, not this script or its report.
APPLICATION = ("api", "web", "worker", "docs", ".graphlore-layers.json", ".gitignore")
SOURCE_SUFFIXES = (".py", ".ts", ".go", ".md")
# A reply longer than this is cut in the report; its cost is still the whole reply's.
SHOWN_LINES = 34
CHARS_PER_TOKEN = 3.5  # the server's own estimate for its budgets


def tokens(text: str) -> int:
    return max(1, int(len(text) / CHARS_PER_TOKEN))


@dataclass
class Step:
    title: str
    question: str
    tool: str
    args: tuple = ()
    kwargs: dict = field(default_factory=dict)
    # Substrings the reply must contain: what the step claims graphlore finds.
    expect: tuple[str, ...] = ()
    shows: str = ""
    # What answering by hand takes, at the least: "named", the files the reply
    # names; "project", every source file (a question about the whole codebase,
    # where no file can be skipped); a tuple of files and directories; or "grep",
    # when text search answers it as well and no comparison is made.
    by_hand: str | tuple[str, ...] = "named"
    by_hand_text: str = ""
    # Show the reply from the line that starts so (its cost is the whole reply's).
    show_from: str = ""

    def call(self) -> str:
        parts = [repr(a) for a in self.args] + [f"{k}={v!r}" for k, v in self.kwargs.items()]
        return f"{self.tool}({', '.join(parts)})"


STEPS = [
    Step(
        "Orientation",
        "I have never seen this repository. What is in it?",
        "graphlore_overview",
        expect=("communities", "place_order()"),
        shows="The size of the graph, the definitions everything hangs off and where to go "
        "next, before a single file is opened.",
        by_hand="grep",
        by_hand_text="Nobody reads a repository to count its edges: no comparison.",
    ),
    Step(
        "Find code by what it does",
        "Where is a discount code applied to the cart total?",
        "graphlore_locate",
        ("where is the discount code applied to the cart total",),
        expect=("api/services/pricing.py", "apply_discount()", "web/src/api/client.ts"),
        shows="A question in plain words lands on `pricing.quote`, with `apply_discount` "
        "beside it, and on the TypeScript code that asks for the same quote: similar "
        "code the Python side has no import or call to.",
    ),
    Step(
        "The blast radius of a change, across languages",
        "I am about to change `apply_discount`. What depends on it?",
        "graphlore_impact",
        ("apply_discount",),
        {"hops": 6, "budget_tokens": 2500, "scope": "-tests"},
        expect=(
            "quote()",
            "POST /api/v1/orders/quote",
            "requestQuote()",
            "web/src/pages/checkout.ts",
            "docs/architecture.md",
        ),
        shows="The walk leaves Python through the route `quote_cart` serves, enters "
        "TypeScript at the `fetch` that requests it and ends at the checkout page. It "
        "also names the section of `docs/architecture.md` that describes the function. "
        "A language server stops at the first of these borders.",
    ),
    Step(
        "From a click to the database",
        "How does pressing Pay in the browser end up as a row in the orders table?",
        "graphlore_path",
        ("CheckoutPage.submit", "OrderRepository.save"),
        expect=("submitOrder()", "http_calls", "POST /api/v1/orders", "place_order()"),
        shows="One line: TypeScript method, HTTP request, FastAPI route (its prefix "
        "joined from two files), Python service, repository.",
        by_hand=(
            "web/src/pages/checkout.ts",
            "web/src/api/client.ts",
            "api/app.py",
            "api/routes/orders.py",
            "api/services/checkout.py",
            "api/repositories/orders.py",
        ),
        by_hand_text="the files the path runs through",
    ),
    Step(
        "Every endpoint, its handler and who calls it",
        "Which endpoints does the API serve, and which of them does anything in this "
        "repository use?",
        "graphlore_routes",
        expect=(
            "POST /api/v1/orders/{order_id}/ship -> ship_order()",
            "PUT /api/v1/products/{sku}/price -> put_price()",
            "requested by 1",
        ),
        shows="Eight routes with full paths. Six are requested from the web client or "
        "the Go worker; `PUT …/price` and `/healthz` have no caller in the repository.",
        by_hand=("api/app.py", "api/routes", "web/src/api/client.ts", "worker/fulfillment/api.go"),
        by_hand_text="the files that declare, mount or request a route",
    ),
    Step(
        "Coupling no call graph shows",
        "Which parts of the code affect each other without calling each other?",
        "graphlore_surprises",
        (),
        {"limit": 4},
        expect=("orders (table", ".Paid()", "PRICE_CACHE", "cart:changed (event"),
        show_from="Shared state:",
        shows="The reply's *Shared state* part: the Python API writes the `orders` table and the "
        "Go worker reads it; `change_price` and `unit_price` meet only in "
        "`PRICE_CACHE`; the cart badge hears the cart through an event. None of these "
        "pairs has a call path, in any direction.",
        by_hand="project",
    ),
    Step(
        "Follow a change through shared state",
        "If I change how `change_price` drops a cached price, who notices?",
        "graphlore_impact",
        ("change_price",),
        {"shared_state": True, "scope": "-tests"},
        expect=("PRICE_CACHE", "unit_price()", "couples_with", "quote()"),
        shows="With `shared_state=True` the walk goes through the variable to its other "
        "writer, `unit_price`, and from there to every quote.",
    ),
    Step(
        "One setting, two programs",
        "Who reads the tax rate?",
        "graphlore_neighbors",
        ("STOREFRONT_TAX_RATE",),
        expect=("tax_rate()", "taxRate()"),
        shows="The environment variable is a node: the API's `tax_rate` (Python) and the "
        "worker's `taxRate` (Go) both read it. Change the default in one and the "
        "invoices disagree with the orders.",
        by_hand="grep",
        by_hand_text="A grep for the name finds both lines as well: for an exact string, "
        "text search is the right tool. The graph adds that they are two definitions "
        "with dependents, each the start of the next question.",
    ),
    Step(
        "Import cycles, and when they bite",
        "Are there import cycles?",
        "graphlore_cycles",
        expect=(
            "Runtime import cycles",
            "api/services/checkout.py → api/services/inventory.py",
            "Deferred import cycles",
        ),
        shows="Two loops, told apart: `checkout` and `inventory` import each other at "
        "module level (it can fail at start-up); the loop through `notifications` needs "
        "an import written inside a function, so it cannot.",
        by_hand="project",
    ),
    Step(
        "Architecture rules, checked",
        "Do the routes keep to the layers?",
        "graphlore_layers",
        expect=("api/routes/health.py:L6", "api/repositories/db.py"),
        shows="`.graphlore-layers.json` says routes may import services only. One route "
        "reaches into the repositories, with the line of the import.",
        by_hand=("api/routes", "api/services", "api/repositories"),
        by_hand_text="every file of the three layers",
    ),
    Step(
        "Dead code",
        "What is never used?",
        "graphlore_unreferenced",
        expect=("export_orders()", "legacy_round()", "fetchProduct()"),
        shows="Definitions nothing in the graph refers to, in Python and TypeScript, "
        "each checked against the rest of the text for a mention. Read with step 9: "
        "`expire_unpaid` is the only reason `inventory` imports `checkout`, so the "
        "runtime import cycle is kept alive by a function nobody calls.",
        by_hand="project",
    ),
    Step(
        "Copies",
        "Is anything written twice?",
        "graphlore_duplication_scan",
        expect=("Identical bodies", "format_money()", "formatMoney()"),
        shows="Two Python `format_money` with the same body, and the TypeScript "
        "`formatMoney` that does the same in another language.",
        by_hand="project",
    ),
    Step(
        "Which tests to run",
        "I changed `quote`. Which tests cover it?",
        "graphlore_tests_for",
        ("quote",),
        expect=("test_quote_adds_tax_after_the_discount()",),
        shows="The tests that call it, and the ones that reach it through one caller.",
    ),
    Step(
        "Read only the code that matters",
        "Show me `apply_discount`.",
        "graphlore_fetch",
        (["apply_discount"],),
        expect=("api/services/pricing.py:21-24", "percent = DISCOUNTS.get"),
        shows="The definition's own span, four lines, instead of the file. The source is "
        "framed as data from the repository, so a comment in it cannot pass for an "
        "instruction.",
    ),
]

# The pull request of the last part, "Pricing: cap discounts, drop a changed
# price from the cache". It changes `apply_discount`, and makes the product
# repository import the pricing service (which imports the repository: an import
# cycle, and a layer the rules forbid), with no test for the method it changes.
# Each entry is (file, text to find, text to put there).
PULL_REQUEST = [
    (
        "api/services/pricing.py",
        "    return subtotal_cents * percent // 100\n",
        "    return subtotal_cents * min(percent, MAX_DISCOUNT) // 100\n",
    ),
    (
        "api/services/pricing.py",
        'DISCOUNTS = {"WELCOME10": 10, "BULK25": 25}\n',
        'DISCOUNTS = {"WELCOME10": 10, "BULK25": 25}\nMAX_DISCOUNT = 50\n',
    ),
    (
        "api/repositories/products.py",
        "from ..models import Product\n",
        "from ..models import Product\nfrom ..services.pricing import PRICE_CACHE\n",
    ),
    (
        "api/repositories/products.py",
        """(price_cents, sku)
        )
        self.connection.commit()
""",
        """(price_cents, sku)
        )
        self.connection.commit()
        PRICE_CACHE.pop(sku, None)
""",
    ),
    # A comment only: graphlore_freshness must not call this file changed.
    (
        "api/utils/money.py",
        "def format_money(",
        "# Cents in, text out.\ndef format_money(",
    ),
]
REVIEW = ["review", "--base", "HEAD~1", "--hops", "5", "--fail-on", "cycle,layer,untested"]


def git(workdir: Path, *args: str) -> str:
    """Run git in the working copy with a fixed identity and date, whatever the
    machine's own configuration says: the commits are the same everywhere."""
    env = {
        **os.environ,
        "GIT_CONFIG_GLOBAL": os.devnull,
        "GIT_CONFIG_SYSTEM": os.devnull,
        "GIT_AUTHOR_NAME": "Storefront Tour",
        "GIT_AUTHOR_EMAIL": "tour@example.invalid",
        "GIT_COMMITTER_NAME": "Storefront Tour",
        "GIT_COMMITTER_EMAIL": "tour@example.invalid",
        "GIT_AUTHOR_DATE": "2026-01-01T12:00:00+00:00",
        "GIT_COMMITTER_DATE": "2026-01-01T12:00:00+00:00",
    }
    done = subprocess.run(
        ["git", *args], cwd=workdir, env=env, capture_output=True, text=True, check=True
    )
    return done.stdout


def copy_application(workdir: Path) -> None:
    if workdir.exists() and any(workdir.iterdir()):
        raise SystemExit(f"{workdir} is not empty: the tour wants a directory of its own")
    workdir.mkdir(parents=True, exist_ok=True)
    for name in APPLICATION:
        source = HERE / name
        if source.is_dir():
            shutil.copytree(source, workdir / name, ignore=shutil.ignore_patterns("__pycache__"))
        else:
            shutil.copy(source, workdir / name)
    git(workdir, "init", "-q", "-b", "main")
    git(workdir, "add", "-A")
    git(workdir, "commit", "-q", "-m", "Storefront: API, web client and fulfillment worker")


def source_files(workdir: Path) -> dict[str, int]:
    """Every file a reader would open, by its path in the project, with its tokens."""
    sizes = {}
    for name in APPLICATION:
        root = workdir / name
        for path in sorted(root.rglob("*")) if root.is_dir() else []:
            if path.is_file() and path.suffix in SOURCE_SUFFIXES and path.stat().st_size:
                sizes[path.relative_to(workdir).as_posix()] = tokens(path.read_text("utf-8"))
    return sizes


def steady(reply: str, workdir: Path) -> str:
    """The reply as the report shows it: the random marker around repository text,
    the working copy's path, the build's time and its memory are the only things
    that differ between two runs."""
    reply = re.sub(r"\b[0-9a-f]{8}( markers| ===)", r"<nonce>\1", reply)
    reply = reply.replace(str(workdir), "<working copy>")
    reply = re.sub(r"\n  peak memory: \d+ MB(?=\n)", "", reply)
    return re.sub(r" in \d+\.\d+s\b", "", reply)


def shown(reply: str, head: int = SHOWN_LINES, tail: int = 0, start: str = "") -> str:
    """The first `head` lines and the last `tail`, with the count of what is between;
    with `start`, from the line that begins so."""
    lines = reply.rstrip().splitlines()
    first = next((i for i, line in enumerate(lines) if start and line.startswith(start)), 0)
    if first:
        lines = [f"… ({first} lines above)", *lines[first:]]
    if len(lines) <= head + tail:
        return "\n".join(lines)
    cut = [f"… ({len(lines) - head - tail} more lines)"]
    return "\n".join(lines[:head] + cut + (lines[-tail:] if tail else []))


def fenced(text: str) -> str:
    return f"```text\n{text}\n```"


def times(by_hand: int, reply: int) -> str:
    return f"{by_hand / reply:.0f}×" if by_hand >= 10 * reply else f"{by_hand / reply:.1f}×"


def run_steps(server, workdir: Path, failures: list[str]) -> tuple[list[str], list[tuple]]:
    sizes = source_files(workdir)
    project = sum(sizes.values())
    sections, rows = [], []
    for number, step in enumerate(STEPS, 1):
        reply = steady(getattr(server, step.tool)(*step.args, **step.kwargs), workdir)
        for claim in step.expect:
            if claim not in reply:
                failures.append(f"step {number} ({step.call()}): the reply lacks {claim!r}")
        cost = tokens(reply)
        if step.by_hand == "grep":
            hand, hand_text = 0, step.by_hand_text
        elif step.by_hand == "project":
            hand, hand_text = project, f"every source file ({len(sizes)})"
        else:
            if step.by_hand == "named":
                files = [path for path in sizes if path in reply]
                hand_text = f"the {len(files)} file(s) the reply names"
            else:
                files = [
                    path for path in sizes
                    if any(path == at or path.startswith(at + "/") for at in step.by_hand)
                ]
                hand_text = f"{step.by_hand_text} ({len(files)})"
            hand = sum(sizes[path] for path in files)
            if not files:
                failures.append(f"step {number} ({step.call()}): no file to compare with")
        rows.append((number, step.title, cost, hand))
        compared = (
            f"By hand: {hand_text}, {hand:,} tokens ({times(hand, cost)})." if hand else hand_text
        )
        sections.append(
            f"## {number}. {step.title}\n\n"
            f"> {step.question}\n\n"
            f"{fenced(step.call())}\n\n"
            f"{fenced(shown(reply, start=step.show_from))}\n\n"
            f"{step.shows}\n\n"
            f"**Cost:** {cost:,} tokens, one call. {compared}"
        )
    return sections, rows


def pull_request(server, workdir: Path, failures: list[str]) -> list[str]:
    """Edit the working copy, ask what changed, commit, and let `graphlore review` judge."""
    for name, old, new in PULL_REQUEST:
        path = workdir / name
        text = path.read_text("utf-8")
        if old not in text:
            raise SystemExit(f"the tour's pull request no longer applies to {name}")
        path.write_text(text.replace(old, new, 1), "utf-8")

    fresh = steady(server.graphlore_freshness(), workdir)
    for claim in ("2 file(s) changed structurally", "1 cosmetic"):
        if claim not in fresh:
            failures.append(f"graphlore_freshness(): the reply lacks {claim!r}")

    git(workdir, "add", "-A")
    git(workdir, "commit", "-q", "-m", "Pricing: cap discounts, drop a stale cached price")
    done = subprocess.run(
        [sys.executable, "-m", "graphlore", *REVIEW], cwd=workdir, capture_output=True, text=True
    )
    review = steady(done.stdout, workdir)
    if done.returncode != 1:
        failures.append(
            f"graphlore review: exit {done.returncode}, expected 1 (a gate failed)\n{done.stderr}"
        )
    for claim in (
        "`apply_discount()`",
        "`requestQuote()`",
        "**introduced**, runtime",
        "`api/repositories/products.py`",
    ):
        if claim not in review:
            failures.append(f"graphlore review: the report lacks {claim!r}")

    return [
        "## 15. Is the graph still true?\n\n"
        "A pull request arrives: *cap discounts at 50%, and drop a changed price from "
        "the cache*. It edits `apply_discount`, makes `ProductRepository.set_price` clear "
        "`PRICE_CACHE` by importing it from the pricing service, and adds a comment to "
        "`utils/money.py`. Before the graph is rebuilt:\n\n"
        f"{fenced('graphlore_freshness()')}\n\n{fenced(shown(fresh))}\n\n"
        "Three files were edited; two changed. The comment is told apart from a change "
        "of structure, so a reformat or a typo fix never sends an agent to rebuild.",
        "## 16. The pull request, reviewed without a model\n\n"
        f"{fenced('graphlore ' + ' '.join(REVIEW))}\n\n"
        f"{fenced(shown(review, head=22, tail=30))}\n\n"
        f"Exit code **{done.returncode}**. The new import closes a loop between the "
        "repository and the service that already imports it, on a line this change wrote; "
        "it crosses a layer the rules forbid; and no test reaches `set_price`. The "
        "dependents of the discount change run through the HTTP route to the TypeScript "
        "client. It is the command the "
        "[GitHub Action](../../docs/review.md) runs on every pull request: deterministic, "
        "offline, no API key.",
    ]


def report(
    server, engine_version: str, files: int, sections: list[str], rows: list[tuple]
) -> str:
    compared = [row for row in rows if row[3]]
    total_reply = sum(row[2] for row in compared)
    total_hand = sum(row[3] for row in compared)
    table = "\n".join(
        f"| {number} | {title} | {cost:,} | {hand:,} | {times(hand, cost)} |"
        if hand
        else f"| {number} | {title} | {cost:,} | | |"
        for number, title, cost, hand in rows
    )
    return "\n\n".join(
        [
            "# Storefront tour",
            "What graphlore answers about the [Storefront sample application](README.md): "
            "a FastAPI backend, a TypeScript web client and a Go worker that share one "
            "HTTP API, one database and one environment. Each reply below is a graphlore "
            "tool's own, cut to its first lines where long. Written by "
            "`python examples/storefront/tour.py --markdown examples/storefront/TOUR.md` "
            f"with graphlore {server.__version__} and its native engine {engine_version}; "
            "the script fails when a reply stops containing what its step claims.",
            "## 0. Build the graph\n\n"
            f"{fenced('graphlore_build()')}\n\n{fenced(sections[0])}\n\n"
            "One call, no configuration, no network: three languages, the routes, the "
            "shared state and the documentation in one graph.",
            *sections[1:],
            "## What it cost\n\n"
            "Tokens are the server's own estimate (characters / 3.5) on both sides. "
            "*By hand* is the least a reader opens for the same answer: the files the "
            "reply names or the answer runs through, or every source file where the "
            "question is about the whole codebase (dead code or a pair of functions "
            "sharing state is not found by reading part of it). It leaves out the "
            "searching that finds those files, and it is a floor, not a measurement of "
            "an agent at work. Two questions are not compared: one nobody answers by "
            "reading, one a grep answers.\n\n"
            "| # | Question | graphlore | By hand | Ratio |\n|--:|---|--:|--:|--:|\n"
            f"{table}\n"
            f"| | **The {len(compared)} compared** | **{total_reply:,}** | "
            f"**{total_hand:,}** | **{times(total_hand, total_reply)}** |\n\n"
            f"This application is {files} small files, so the ratios are small too: by "
            "hand grows with the repository, a reply stays under its budget. On httpx "
            "`graphlore_locate` averages 235 tokens against 61,836 for grep and read "
            "([benchmark](../../docs/benchmark.md)), and agents were measured on 16 "
            "checked questions in [benchmark-agents](../../docs/benchmark-agents.md).",
            "## See it\n\n"
            "Every build writes `graphlore-out/graph.html` beside the graph: one offline "
            "page with the communities, each node's neighbourhood, impact, and the "
            "findings above. Run the tour with `--workdir DIR` and open "
            "`DIR/graphlore-out/graph.html`.",
        ]
    ) + "\n"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--markdown", metavar="FILE", help="write the tour there, not to stdout")
    parser.add_argument(
        "--workdir", metavar="DIR", help="where to copy the application (default: a temp directory)"
    )
    options = parser.parse_args(argv)

    os.environ["GRAPHLORE_OFFLINE"] = "1"  # the tour reaches no network, and says so
    os.environ.pop("GRAPHLORE_PROJECT_FROM_CLIENT", None)
    try:
        import graphlore_engine

        from graphlore import server
    except ImportError as error:
        print(f"the tour needs graphlore: pip install graphlore ({error})", file=sys.stderr)
        return 2

    # A directory of the application's name: graph.html is titled after it.
    workdir = Path(
        options.workdir or Path(tempfile.mkdtemp(prefix="graphlore-tour-"), "storefront")
    ).resolve()
    copy_application(workdir)
    server.graphlore_project(str(workdir))

    failures: list[str] = []
    build = steady(server.graphlore_build(), workdir)
    if "3 languages" not in build:
        failures.append(f"graphlore_build(): expected three languages\n{build}")
    # The counts; the lines after them say where the files were written.
    counts = "\n".join(
        line for line in build.splitlines() if "<working copy>" not in line
    ).strip()
    sections, rows = run_steps(server, workdir, failures)
    sections = [counts, *sections, *pull_request(server, workdir, failures)]
    server.graphlore_build(update=True)  # graph.html of the tree as the tour leaves it

    files = len(source_files(workdir))
    text = report(server, graphlore_engine.__version__, files, sections, rows)
    if options.markdown:
        Path(options.markdown).write_text(text, "utf-8")
    else:
        sys.stdout.write(text)
    print(f"working copy: {workdir}", file=sys.stderr)
    print(f"the graph, as a page: {workdir / 'graphlore-out' / 'graph.html'}", file=sys.stderr)
    for failure in failures:
        print(f"FAILED: {failure}", file=sys.stderr)
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
