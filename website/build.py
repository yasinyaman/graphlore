"""Builds graphlore's website, the pages GitHub Pages serves.

    python website/build.py --out _site          # the landing page and the documentation
    python website/build.py --out _site --demo   # and the viewer, with the sample's graph

The site has no text of its own to keep in step: the landing page (index.html)
is a layout around README.md's sections, and every page under docs/ is a file
of the repository's docs/ (and the sample application's README and tour),
rendered. A link between them becomes a link between pages, a link to any other
file of the repository goes to GitHub, and a link or an anchor that leads
nowhere is a problem the build reports and fails on.

Needs markdown-it-py (in the `dev` extra); `--demo` needs graphlore installed,
with its engine. `.github/workflows/pages.yml` runs both and publishes the
result.
"""

from __future__ import annotations

import argparse
import html
import json
import posixpath
import re
import shutil
import sys
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parent.parent
HERE = Path(__file__).resolve().parent
REPO_URL = "https://github.com/yasinyaman/graphlore"
SITE_URL = "https://yasinyaman.github.io/graphlore/"
BRANCH = "master"

# The pages, in the order the sidebar lists them: (group, [(source, page, label)]).
# README.md is the landing page; every file of docs/ must be listed (the build
# says which is not).
NAV: list[tuple[str, list[tuple[str, str, str]]]] = [
    ("Start", [
        ("README.md", "index.html", "Overview"),
        ("examples/storefront/README.md", "docs/storefront.html", "Sample application"),
        ("examples/storefront/TOUR.md", "docs/storefront-tour.html", "A tour of its answers"),
    ]),
    ("Guides", [
        ("docs/tools.md", "docs/tools.html", "Tool reference"),
        ("docs/clients.md", "docs/clients.html", "MCP clients"),
        ("docs/configuration.md", "docs/configuration.html", "Configuration"),
        ("docs/concepts.md", "docs/concepts.html", "How graphlore works"),
        ("docs/review.md", "docs/review.html", "Reviewing a change"),
        ("docs/workspace.md", "docs/workspace.html", "Workspaces"),
    ]),
    ("Measured", [
        ("docs/benchmark.md", "docs/benchmark.html", "Benchmark"),
        ("docs/benchmark-polyglot.md", "docs/benchmark-polyglot.html", "45 repositories"),
        ("docs/benchmark-agents.md", "docs/benchmark-agents.html", "Coding agents"),
        ("docs/comparison.md", "docs/comparison.html", "Comparison"),
    ]),
    ("Engine", [
        ("docs/native-engine.md", "docs/native-engine.html", "Native engine"),
        ("docs/resolution-rules.md", "docs/resolution-rules.html", "Resolution rules"),
        ("docs/open-cases.md", "docs/open-cases.html", "Open cases"),
        ("docs/rule-sources.md", "docs/rule-sources.html", "Where the rules come from"),
    ]),
]
PAGE_OF = {source: page for _, rows in NAV for source, page, _ in rows}
LANDING = "README.md"
# README sections the landing page shows under ids of its own.
LANDING_IDS = ("quick-start", "tools", "benchmark", "faq", "known-limits")
# A page with more headings than this lists only its `##` ones beside the text.
TOC_MAX = 40


def slug(text: str) -> str:
    """GitHub's anchor of a heading: lower case, punctuation dropped, spaces
    to hyphens (so the anchors the Markdown files link to are the pages')."""
    return re.sub(r"[^\w\- ]", "", text.strip().lower()).replace(" ", "-")


def plain(children: list[Any] | None) -> str:
    """The text of an inline token, without its markup."""
    out = []
    for child in children or []:
        if child.type in ("text", "code_inline"):
            out.append(child.content)
        elif child.type in ("softbreak", "hardbreak"):
            out.append(" ")
    return "".join(out)


class Doc:
    """One Markdown file: its tokens, its headings and the anchors they give."""

    def __init__(self, md: Any, source: str) -> None:
        self.source = source
        self.page = PAGE_OF[source]
        self.tokens = md.parse((ROOT / source).read_text(encoding="utf-8"))
        self.title = ""
        self.headings: list[tuple[int, str, str]] = []   # (level, text, id)
        seen: dict[str, int] = {}
        for at, token in enumerate(self.tokens):
            if token.type != "heading_open":
                continue
            text = plain(self.tokens[at + 1].children)
            base = slug(text)
            count = seen.get(base, 0)
            seen[base] = count + 1
            anchor = base if not count else f"{base}-{count}"
            token.attrSet("id", anchor)
            level = int(token.tag[1])
            self.headings.append((level, text, anchor))
            if level == 1 and not self.title:
                self.title = text
        self.anchors = {anchor for _, _, anchor in self.headings}

    def description(self) -> str:
        """The first paragraph, as the page's description."""
        for at, token in enumerate(self.tokens):
            if token.type == "paragraph_open" and token.level == 0:
                text = " ".join(plain(self.tokens[at + 1].children).split())
                if text and not text.startswith(("[", "<", "!")):
                    return text if len(text) <= 200 else text[:197].rsplit(" ", 1)[0] + "…"
        return ""


class Site:
    def __init__(self) -> None:
        from markdown_it import MarkdownIt

        self.md = MarkdownIt("commonmark", {"html": True}).enable(["table", "strikethrough"])
        self.problems: list[str] = []
        self.assets: dict[str, str] = {}    # repository file -> path in the site
        self.docs = {source: Doc(self.md, source) for source in PAGE_OF}
        listed = set(PAGE_OF)
        for path in sorted((ROOT / "docs").glob("*.md")):
            if f"docs/{path.name}" not in listed:
                self.problems.append(f"docs/{path.name} is in no group of NAV (website/build.py)")
        # the landing page's anchors: its own sections, and the questions of the FAQ
        landing = self.docs[LANDING]
        faq = [anchor for _, _, anchor in self._under(landing, "faq")]
        self.landing_anchors = set(LANDING_IDS) | set(faq) | {"demo", "top"}

    @staticmethod
    def _under(doc: Doc, section: str) -> list[tuple[int, str, str]]:
        """The `###` headings under one `##` section of a document."""
        out, inside = [], False
        for level, text, anchor in doc.headings:
            if level == 2:
                inside = anchor == section
            elif inside and level == 3:
                out.append((level, text, anchor))
        return out

    # -- links ---------------------------------------------------------------

    def _repo_path(self, href: str, source: str) -> tuple[str, str] | None:
        """The repository file a link means, with its fragment; None for a link
        that leaves the repository."""
        target, _, fragment = href.partition("#")
        for kind in ("blob", "tree"):
            prefix = f"{REPO_URL}/{kind}/{BRANCH}/"
            if target.startswith(prefix):
                return target[len(prefix):].rstrip("/"), fragment
        if target.startswith(SITE_URL) or re.match(r"[a-z][a-z0-9+.-]*:", target, re.I):
            return None
        if not target:
            return source, fragment
        if target.startswith("/"):
            return None
        joined = posixpath.normpath(posixpath.join(posixpath.dirname(source), target))
        return joined, fragment

    def link(self, href: str, source: str, image: bool = False) -> str:
        """What a link of `source` is on its page."""
        page = PAGE_OF[source]
        if href.startswith(SITE_URL):       # the viewer and its demo: pages of this site
            return self._relative(page, href[len(SITE_URL):] or "index.html")
        found = self._repo_path(href, source)
        if found is None:
            return href
        path, fragment = found
        if path.startswith(".."):
            self.problems.append(f"{source}: {href} leaves the repository")
            return href
        tail = f"#{fragment}" if fragment else ""
        if path in PAGE_OF and not image:
            target = self.docs[path]
            if path == LANDING:
                if fragment and fragment not in self.landing_anchors:
                    if fragment not in target.anchors:
                        self.problems.append(f"{source}: no heading #{fragment} in README.md")
                    return f"{REPO_URL}/blob/{BRANCH}/README.md{tail}"
            elif fragment and fragment not in target.anchors:
                self.problems.append(f"{source}: no heading #{fragment} in {path}")
            if path == source:
                return tail or self._relative(page, page)
            return self._relative(page, PAGE_OF[path]) + tail
        file = ROOT / path
        if not file.exists():
            self.problems.append(f"{source}: {href} names no file of the repository")
            return href
        if image:
            kept = self.assets.setdefault(path, f"assets/img/{path.replace('/', '-')}")
            return self._relative(page, kept)
        return f"{REPO_URL}/{'tree' if file.is_dir() else 'blob'}/{BRANCH}/{path}{tail}"

    @staticmethod
    def _relative(page: str, target: str) -> str:
        return posixpath.relpath(target, posixpath.dirname(page) or ".")

    def _relink(self, tokens: list[Any], source: str) -> None:
        for token in tokens:
            for child in token.children or []:
                if child.type == "link_open":
                    child.attrSet("href", self.link(str(child.attrGet("href") or ""), source))
                elif child.type == "image":
                    child.attrSet("src", self.link(str(child.attrGet("src") or ""), source, True))

    # -- rendering -----------------------------------------------------------

    def render(self, tokens: list[Any], source: str) -> str:
        self._relink(tokens, source)
        out = str(self.md.renderer.render(tokens, self.md.options, {}))
        # a column's alignment as a class: the pages' policy takes no inline style
        out = re.sub(r' style="text-align:(left|right|center)"', r' class="align-\1"', out)
        # a wide table scrolls in its own box, never the page
        return out.replace("<table>", '<div class="table"><table>').replace(
            "</table>", "</table></div>")

    def nav(self, page: str) -> str:
        out = []
        for group, rows in NAV:
            out.append(f'<p class="nav-group">{html.escape(group)}</p>\n<ul>')
            for _, target, label in rows:
                here = ' aria-current="page"' if target == page else ""
                out.append(f'<li><a href="{self._relative(page, target)}"{here}>'
                           f"{html.escape(label)}</a></li>")
            out.append("</ul>")
        return "\n".join(out)

    @staticmethod
    def toc(doc: Doc) -> str:
        rows = [(level, text, anchor) for level, text, anchor in doc.headings if level in (2, 3)]
        if len(rows) > TOC_MAX:
            rows = [row for row in rows if row[0] == 2]
        if len(rows) < 2:
            return ""
        items = "\n".join(f'<li class="h{level}"><a href="#{anchor}">{html.escape(text)}</a></li>'
                          for level, text, anchor in rows)
        return f'<p class="nav-group">On this page</p>\n<ul>\n{items}\n</ul>'

    def page(self, doc: Doc, template: str) -> str:
        root = self._relative(doc.page, "index.html")[:-len("index.html")]
        return fill(template, {
            "title": html.escape(doc.title),
            "description": html.escape(doc.description(), quote=True),
            "canonical": SITE_URL + doc.page,
            "root": root,
            "nav": self.nav(doc.page),
            "toc": self.toc(doc),
            "content": self.render(doc.tokens, doc.source),
            "source": f"{REPO_URL}/blob/{BRANCH}/{doc.source}",
            "source_name": html.escape(doc.source),
        })

    # -- the landing page: README.md's sections in a layout of its own -----------

    def _section(self, doc: Doc, anchor: str) -> list[Any]:
        """The tokens under one `##` heading of a document, the heading left out."""
        start = end = None
        for at, token in enumerate(doc.tokens):
            if token.type == "heading_open" and token.tag == "h2":
                if start is not None:
                    end = at
                    break
                if token.attrGet("id") == anchor:
                    start = at + 3
        if start is None:
            self.problems.append(f"{doc.source}: no section #{anchor} for the landing page")
            return []
        return doc.tokens[start:end]

    @staticmethod
    def _block(tokens: list[Any], kind: str, pick: Any = None) -> list[Any]:
        """The first top-level block of a kind (`paragraph`, `bullet_list`, `fence`)."""
        for at, token in enumerate(tokens):
            if token.level or token.type not in (f"{kind}_open", kind):
                continue
            if token.type == kind:
                if pick is None or pick(token):
                    return [token]
                continue
            if pick is not None and not pick(tokens[at + 1]):
                continue
            for end in range(at + 1, len(tokens)):
                if tokens[end].type == f"{kind}_close" and not tokens[end].level:
                    return tokens[at:end + 1]
        return []

    def _faq(self, doc: Doc) -> tuple[str, str]:
        """The FAQ as question / answer blocks, and as schema.org FAQPage data."""
        tokens = self._section(doc, "faq")
        items: list[tuple[str, str, list[Any]]] = []
        at = 0
        while at < len(tokens):
            token = tokens[at]
            if token.type == "heading_open" and token.tag == "h3":
                items.append((plain(tokens[at + 1].children), str(token.attrGet("id")), []))
                at += 3     # the heading's text and its close
                continue
            if items:
                items[-1][2].append(token)
            at += 1
        blocks, data = [], []
        for question, anchor, body in items:
            answer = self.render(body, doc.source)
            blocks.append(f'<div class="qa" id="{anchor}">\n<h3>{html.escape(question)}</h3>\n'
                          f"{answer}</div>")
            text = " ".join(html.unescape(re.sub(r"<[^>]+>", " ", answer)).split())
            data.append({"@type": "Question", "name": question,
                         "acceptedAnswer": {"@type": "Answer", "text": text}})
        page = {"@context": "https://schema.org", "@type": "FAQPage", "mainEntity": data}
        return "\n".join(blocks), json.dumps(page, ensure_ascii=False).replace("</", "<\\/")

    def landing(self, template: str) -> str:
        doc = self.docs[LANDING]
        first = next((at for at, t in enumerate(doc.tokens)
                      if t.type == "heading_open" and t.tag == "h2"), len(doc.tokens))
        preamble = doc.tokens[:first]
        lead = self._block(preamble, "paragraph", lambda t: t.content.startswith("**graphlore is"))
        if not lead:
            self.problems.append("README.md: its first paragraph no longer starts '**graphlore is'")
        example = self._block(self._section(doc, "quick-start"), "fence",
                              lambda t: t.info.strip() == "text")
        if not example:
            self.problems.append("README.md: no ```text example under Quick start")
        faq, faq_data = self._faq(doc)
        description = " ".join(plain(lead[1].children).split()) if lead else ""
        return fill(template, {
            "description": html.escape(description.split(". ")[0] + ".", quote=True),
            "canonical": SITE_URL,
            "nav": self.nav(doc.page),
            "lead": self.render(lead, doc.source),
            "features": self.render(self._block(preamble, "bullet_list"), doc.source),
            "example": html.escape(example[0].content.rstrip()) if example else "",
            "tools": self.render(self._section(doc, "tools"), doc.source),
            "benchmark": self.render(self._section(doc, "benchmark"), doc.source),
            "limits": self.render(self._section(doc, "known-limits"), doc.source),
            "faq": faq,
            "faq_data": faq_data,
        })

    # -- writing ---------------------------------------------------------------

    def write(self, out: Path) -> None:
        template = (HERE / "page.html").read_text(encoding="utf-8")
        pages = {"index.html": self.landing((HERE / "index.html").read_text(encoding="utf-8"))}
        for source, doc in self.docs.items():
            if source != LANDING:
                pages[doc.page] = self.page(doc, template)
        for page, text in pages.items():
            target = out / page
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(text, encoding="utf-8")
        shutil.copytree(HERE / "assets", out / "assets", dirs_exist_ok=True)
        for path, kept in self.assets.items():
            (out / kept).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(ROOT / path, out / kept)
        missing = fill((HERE / "404.html").read_text(encoding="utf-8"), {"site": SITE_URL})
        (out / "404.html").write_text(missing, encoding="utf-8")
        urls = "\n".join(f"  <url><loc>{SITE_URL}{'' if page == 'index.html' else page}</loc></url>"
                         for page in pages)
        (out / "sitemap.xml").write_text(
            '<?xml version="1.0" encoding="UTF-8"?>\n'
            '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n'
            f"{urls}\n  <url><loc>{SITE_URL}viewer/</loc></url>\n"
            f"  <url><loc>{SITE_URL}viewer/demo.html</loc></url>\n</urlset>\n", encoding="utf-8")


def fill(template: str, values: dict[str, str]) -> str:
    """`{{name}}` in a template, replaced; a name the template has and the
    values do not is left as it is written, so it shows."""
    return re.sub(r"\{\{(\w+)\}\}", lambda m: values.get(m.group(1), m.group(0)), template)


def build(out: Path) -> list[str]:
    """Write the landing page and the documentation into `out`; the problems
    found (a link or an anchor that leads nowhere), none when all is well."""
    site = Site()
    site.write(out)
    return site.problems


def build_demo(out: Path) -> None:
    """viewer/: graphlore's graph viewer, bare (it opens a graph.json the
    visitor picks) and as the sample application's graph.html, built here."""
    import os

    project = ROOT / "examples" / "storefront"
    os.environ["GRAPHLORE_PROJECT_DIR"] = str(project)
    from graphlore import server, viz

    viewer = out / "viewer"
    viewer.mkdir(parents=True, exist_ok=True)
    shutil.copy(viz.TEMPLATE, viewer / "index.html")
    # Built in place, so the page links each node to its lines on GitHub.
    print(server.graphlore_build(path="."))
    page = project / "graphlore-out" / "graph.html"
    if not page.is_file():
        sys.exit("the build wrote no graph.html")
    shutil.copy(page, viewer / "demo.html")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").split("\n\n")[0])
    parser.add_argument("--out", type=Path, default=ROOT / "_site", help="the directory to write")
    parser.add_argument("--demo", action="store_true",
                        help="also build viewer/ and the sample application's graph")
    args = parser.parse_args(argv)
    problems = build(args.out)
    if args.demo:
        build_demo(args.out)
    for problem in problems:
        print(f"problem: {problem}", file=sys.stderr)
    found = f", {len(problems)} problem(s)" if problems else ""
    print(f"{args.out}: {len(PAGE_OF)} pages{found}")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
