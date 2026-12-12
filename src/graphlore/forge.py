"""Post the review on the pull or merge request it is about: ``graphlore review --post``.

One comment per pull request, found again by the review's first line
(``change_review.MARKER``) and updated in place on each push, on three kinds of
forge:

- ``github``: GitHub, and the forges whose API is the same for comments:
  Gitea and Forgejo (``GET|POST /repos/{owner}/{repo}/issues/{n}/comments``,
  ``PATCH /repos/{owner}/{repo}/issues/comments/{id}``, a JSON ``body``; read
  from Gitea's own API description, ``templates/swagger/v1_json.tmpl``). The
  API root is ``GITHUB_API_URL``, which GitHub Actions sets, and so do the
  Gitea and Forgejo runners that run the same workflows; the repository is
  ``GITHUB_REPOSITORY`` and the pull request's number is read from the event
  file (``GITHUB_EVENT_PATH``).
- ``gitlab``: a merge request note (``/projects/:id/merge_requests/:iid/notes``,
  GitLab's notes API), from the variables of a merge request pipeline:
  ``CI_API_V4_URL``, ``CI_MERGE_REQUEST_PROJECT_ID`` (else ``CI_PROJECT_ID``),
  ``CI_MERGE_REQUEST_IID``. GitLab's job token may read notes and not write
  them, so a token with the ``api`` scope is needed (a project access token in
  a masked CI/CD variable). GitLab runs a line of a note that starts with ``/``
  as a quick action (``/merge``, ``/close``): such a line is escaped here, so
  nothing the review quotes can act on the merge request.
- ``auto`` (the default): ``gitlab`` in a GitLab job (``GITLAB_CI``), else
  ``github`` where ``GITHUB_API_URL`` is set.

``GRAPHLORE_FORGE_API``, ``GRAPHLORE_FORGE_REPO`` and ``GRAPHLORE_FORGE_PR``
name the API root, the repository (``owner/name``, or GitLab's project id or
path) and the request's number where no such variable is set (another CI
system). The token is ``GRAPHLORE_FORGE_TOKEN``, else ``GITHUB_TOKEN`` /
``GITEA_TOKEN`` for ``github``; it is read from the environment only and never
printed. The API root must be ``https`` (``http`` on the loopback only).

Posting reaches the network: ``GRAPHLORE_OFFLINE=1`` refuses it. Nothing here
changes a review's exit code: a comment that cannot be written (a pull
request from a fork has a read-only token) is a warning.

Imports only ``config`` and the standard library.
"""

from __future__ import annotations

import json
import os
import re
import urllib.error
import urllib.parse
import urllib.request
from collections.abc import Mapping
from dataclasses import dataclass
from typing import Any

from . import config

FORGES = ("auto", "github", "gitea", "gitlab")
_PAGES = 50          # comments read looking for our own, at 100 a page
_TIMEOUT = 30
_LOOPBACK = ("localhost", "127.0.0.1", "::1")


class ForgeError(Exception):
    """A comment that cannot be posted. The message names no token."""


@dataclass(frozen=True)
class Target:
    kind: str            # "github" (GitHub, Gitea, Forgejo) or "gitlab"
    api: str             # the API root, no trailing slash
    repo: str            # owner/name, or GitLab's project id or path
    number: str          # the pull request's number, the merge request's iid
    token: str

    def where(self) -> str:
        return f"{self.repo}!{self.number}" if self.kind == "gitlab" else f"{self.repo}#{self.number}"


def _pr_number(env: Mapping[str, str]) -> str:
    """The pull request's number from the event file, else from the ref."""
    path = env.get("GITHUB_EVENT_PATH", "")
    if path:
        try:
            with open(path, encoding="utf-8") as fh:
                event = json.load(fh)
            number = ((event.get("pull_request") or {}).get("number")
                      or (event.get("issue") or {}).get("number")
                      or event.get("number"))
            if number:
                return str(number)
        except (OSError, ValueError, AttributeError):
            pass
    m = re.match(r"refs/pull/(\d+)/", env.get("GITHUB_REF", ""))
    return m.group(1) if m else ""


def target(forge: str = "auto", env: Mapping[str, str] | None = None) -> Target:
    """Where the comment goes, read from the CI's variables. Raises
    ``ForgeError`` naming what is missing."""
    env = os.environ if env is None else env
    if forge not in FORGES:
        raise ForgeError(f"unknown forge {forge!r}: use {', '.join(FORGES)}")

    def own(name: str) -> str:
        return env.get(f"GRAPHLORE_{name}", "").strip()

    if forge == "auto":
        forge = "gitlab" if env.get("GITLAB_CI") else "github" if (
            env.get("GITHUB_API_URL") or own("FORGE_API")) else ""
        if not forge:
            raise ForgeError("no forge found: this is no GitLab job and GITHUB_API_URL is "
                             "not set; name it with --post github|gitea|gitlab and set "
                             "GRAPHLORE_FORGE_API, GRAPHLORE_FORGE_REPO and GRAPHLORE_FORGE_PR")
    if forge == "gitea":
        forge = "github"   # the same API for comments, under the forge's /api/v1
    if forge == "gitlab":
        api = own("FORGE_API") or env.get("CI_API_V4_URL", "")
        repo = (own("FORGE_REPO") or env.get("CI_MERGE_REQUEST_PROJECT_ID", "")
                or env.get("CI_PROJECT_ID", ""))
        number = own("FORGE_PR") or env.get("CI_MERGE_REQUEST_IID", "")
        token = own("FORGE_TOKEN")
        need = {"the API root (CI_API_V4_URL)": api, "the project (CI_PROJECT_ID)": repo,
                "the merge request (CI_MERGE_REQUEST_IID: a merge request pipeline)": number,
                "a token with the api scope in GRAPHLORE_FORGE_TOKEN (the job token "
                "cannot write notes)": token}
    else:
        api = own("FORGE_API") or env.get("GITHUB_API_URL", "")
        repo = own("FORGE_REPO") or env.get("GITHUB_REPOSITORY", "")
        number = own("FORGE_PR") or _pr_number(env)
        token = own("FORGE_TOKEN") or env.get("GITHUB_TOKEN", "") or env.get("GITEA_TOKEN", "")
        need = {"the API root (GITHUB_API_URL)": api, "the repository (GITHUB_REPOSITORY)": repo,
                "the pull request (a pull_request event)": number,
                "a token (GRAPHLORE_FORGE_TOKEN or GITHUB_TOKEN)": token}
    missing = [what for what, value in need.items() if not value]
    if missing:
        raise ForgeError(f"cannot post to {forge}: missing " + "; ".join(missing))
    parts = urllib.parse.urlsplit(api)
    if parts.scheme != "https" and not (parts.scheme == "http" and parts.hostname in _LOOPBACK):
        raise ForgeError(f"the API root must be https (http on the loopback only), not "
                         f"{parts.scheme or 'no scheme'}")
    return Target(forge, api.rstrip("/"), repo, str(number), token)


def gitlab_safe(body: str) -> str:
    """The body with no line GitLab would run as a quick action: a line that
    starts with ``/`` gets a backslash, which Markdown shows as nothing."""
    out = []
    for line in body.split("\n"):
        lead = len(line) - len(line.lstrip())
        out.append(line[:lead] + "\\" + line[lead:] if line[lead:].startswith("/") else line)
    return "\n".join(out)


def _request(t: Target, method: str, path: str, payload: dict[str, Any] | None = None,
             query: dict[str, Any] | None = None) -> Any:
    url = t.api + path + (("?" + urllib.parse.urlencode(query)) if query else "")
    headers = {"Accept": "application/json", "User-Agent": "graphlore-review"}
    if t.kind == "gitlab":
        headers["PRIVATE-TOKEN"] = t.token
    else:
        headers["Authorization"] = f"token {t.token}"
    data = None
    if payload is not None:
        data = json.dumps(payload).encode("utf-8")
        headers["Content-Type"] = "application/json"
    req = urllib.request.Request(url, data=data, method=method, headers=headers)
    try:
        with urllib.request.urlopen(req, timeout=_TIMEOUT) as resp:  # noqa: S310 (checked above)
            raw = resp.read()
    except urllib.error.HTTPError as e:
        hint = {401: "the token was refused", 403: "the token may not write here (a pull "
                "request from a fork has a read-only token)", 404: "not found, or the token "
                "may not see it"}.get(e.code, e.reason)
        raise ForgeError(f"{method} {urllib.parse.urlsplit(url).path}: HTTP {e.code} ({hint})"
                         ) from None
    except (urllib.error.URLError, OSError) as e:
        raise ForgeError(f"{method} {urllib.parse.urlsplit(url).path}: {e}") from None
    return json.loads(raw) if raw.strip() else None


def _paths(t: Target) -> tuple[str, str]:
    """(the request's comment list, the prefix of one comment by id)."""
    if t.kind == "gitlab":
        base = (f"/projects/{urllib.parse.quote(t.repo, safe='')}"
                f"/merge_requests/{urllib.parse.quote(t.number)}/notes")
        return base, base + "/"
    owner_repo = "/".join(urllib.parse.quote(p, safe="") for p in t.repo.split("/", 1))
    return (f"/repos/{owner_repo}/issues/{urllib.parse.quote(t.number)}/comments",
            f"/repos/{owner_repo}/issues/comments/")


def _find_own(t: Target, marker: str) -> Any:
    """The id of our earlier comment, or None."""
    listing, _one = _paths(t)
    seen: set[Any] = set()
    for page in range(1, _PAGES + 1):
        query: dict[str, Any] = {"per_page": 100, "page": page}
        if t.kind == "gitlab":
            query.update(sort="asc", order_by="created_at")
        else:
            query["limit"] = 100      # Gitea's name for per_page
        got = _request(t, "GET", listing, query=query)
        if not isinstance(got, list) or not got:
            return None
        fresh = [c for c in got if isinstance(c, dict) and c.get("id") not in seen]
        if not fresh:
            return None               # a forge that does not page gives the same list again
        for c in fresh:
            seen.add(c.get("id"))
            if str(c.get("body") or "").startswith(marker):
                return c.get("id")
        if len(got) < 100:
            return None
    return None


def post(body: str, marker: str, forge: str = "auto",
         env: Mapping[str, str] | None = None) -> str:
    """Post ``body`` on the request, or update the comment of ours that starts
    with ``marker``. Returns a line saying which; raises ``ForgeError``."""
    if config.offline():
        raise ForgeError("GRAPHLORE_OFFLINE=1: posting the review reaches the network, "
                         "so it was not posted")
    t = target(forge, env)
    if t.kind == "gitlab":
        body = gitlab_safe(body)
    listing, one = _paths(t)
    found = _find_own(t, marker)
    if found is not None:
        _request(t, "PUT" if t.kind == "gitlab" else "PATCH",
                 one + urllib.parse.quote(str(found)), {"body": body})
        return f"review comment updated on {t.where()}"
    _request(t, "POST", listing, {"body": body})
    return f"review comment posted on {t.where()}"
