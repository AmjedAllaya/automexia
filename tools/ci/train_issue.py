#!/usr/bin/env python3
"""The weekly train issue, the labels it uses and the release pull request it follows.

Every write is idempotent and narrow. The issue body keeps whatever a person wrote and
only the section between the train's two markers is replaced, comments the train writes
carry a marker and are updated in place, labels are created when missing and never edited
or deleted, and only the train's own issues are ever closed. `sync-labels` runs the label
step alone.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
import urllib.parse
from collections.abc import Callable, Mapping
from pathlib import Path
from typing import Any

import changelog_assemble as changelog
import github_state_audit as audit
import release_train
import train_prepare
from release_train import TrainError, clean

LABELS_FILE = ".github/release-labels.json"
BOT_LOGIN = "github-actions[bot]"
ISSUE_TITLE = "Release train {week}"
ISSUE_BODY = (
    "The release train keeps this issue for {week}. The section below is rebuilt from the "
    "repository's data on every run; anything written outside it is kept.\n"
)
SECTION_START = "<!-- automexia-train:report:start -->"
SECTION_END = "<!-- automexia-train:report:end -->"
# The two checks of a release pull request that the train reads, by their job names.
GATE_CHECK = "Train pull request gate"
NOTES_CHECK = "Release notes reviewed"
MAX_PAGES = 5
PAGE_SIZE = 100
MAX_BODY_CHARS = 60000
LABEL_NAME = re.compile(r"[a-z0-9][a-z0-9 ._-]{0,49}")
LABEL_COLOR = re.compile(r"[0-9a-f]{6}")
HTTPS_LINK = re.compile(r"https://[A-Za-z0-9./_?=&%#-]{1,300}")


class Github(train_prepare.Client):
    """The train's API client with the issue, label and read paths the report needs."""

    def __init__(self, api_url: str, token: str, repository: str, opener: Any = None) -> None:
        super().__init__(api_url, token, repository, opener)
        base = re.escape(f"/repos/{repository}")
        self._allowed = {
            "GET": re.compile(
                base + r"/(?:pulls\?[A-Za-z0-9=&:%._/-]+"
                r"|compare/[A-Za-z0-9._%-]+\.\.\.[0-9a-f]{40}"
                r"|releases\?[A-Za-z0-9=&_]+"
                r"|commits/[A-Za-z0-9._-]+"
                r"|issues/[0-9]+/events\?[A-Za-z0-9=&_]+"
                r"|actions/workflows/[a-z0-9._-]+\.yml/runs\?[A-Za-z0-9=&_%.-]+"
                r"|actions/runs/[0-9]+/jobs\?[A-Za-z0-9=&_]+"
                r"|commits/[0-9a-f]{40}/check-runs\?[A-Za-z0-9=&._-]+"
                r"|issues\?[A-Za-z0-9=&:%._,/+-]+"
                r"|issues/[0-9]+"
                r"|issues/[0-9]+/comments\?[A-Za-z0-9=&._-]+"
                r"|labels\?[A-Za-z0-9=&._-]+)"
            ),
            "POST": re.compile(base + r"/(?:issues|issues/[0-9]+/comments|labels)"),
            "PATCH": re.compile(base + r"/(?:issues/[0-9]+|issues/comments/[0-9]+)"),
        }


def get(client: train_prepare.Client, path: str, what: str) -> Any:
    return train_prepare.checked(client.request("GET", f"/repos/{client.repository}/{path}"), what)


def send(client: train_prepare.Client, method: str, path: str, body: dict, what: str) -> Any:
    return train_prepare.checked(client.request(method, f"/repos/{client.repository}/{path}", body), what)


def list_page(client: train_prepare.Client, path: str, what: str, page: int, size: int) -> list[Any]:
    """One page of a list, read in smaller requests when a single reply would be too large."""
    separator = "&" if "?" in path else "?"

    def read(number: int, per_page: int) -> list[Any]:
        body = get(client, f"{path}{separator}per_page={per_page}&page={number}", f"listing {what}")
        if not isinstance(body, list):
            raise TrainError(f"GitHub returned {what} in an unexpected shape")
        return body

    return audit.whole_page(read, page, size)


def pages(client: train_prepare.Client, path: str, what: str) -> list[Any]:
    """Every page of a list, or an error when it is longer than the train reads."""
    items: list[Any] = []
    for page in range(1, MAX_PAGES + 1):
        batch = list_page(client, path, what, page, PAGE_SIZE)
        items.extend(batch)
        if len(batch) < PAGE_SIZE:
            return items
    raise TrainError(f"{what} is longer than the train reads; close old issues or comments")


# ---------------------------------------------------------------------------------------
# The release pull request and its checks
# ---------------------------------------------------------------------------------------


def release_pull_requests(client: train_prepare.Client, default_branch: str) -> tuple[list[dict[str, Any]], bool]:
    """The open train/ pull requests of this repository, and whether GitHub's list was cut short."""
    query = urllib.parse.urlencode({"state": "open", "base": default_branch})
    found = list_page(client, f"pulls?{query}", "the open pull requests", 1, PAGE_SIZE)
    result = []
    for item in found:
        head = item.get("head") if isinstance(item, dict) else None
        ref = head.get("ref") if isinstance(head, dict) else None
        repo = (head.get("repo") or {}).get("full_name") if isinstance(head, dict) else None
        if isinstance(ref, str) and ref.startswith(release_train.TRAIN_BRANCH_PREFIX) and repo == client.repository \
                and isinstance(item.get("number"), int):
            result.append({"number": item["number"], "ref": ref, "head": head.get("sha")})
    return result, len(found) >= PAGE_SIZE


def check_result(client: train_prepare.Client, sha: str, name: str) -> dict[str, str | None]:
    """The latest attempt of one check on a commit: success, failure, pending, missing or unlisted."""
    body = get(client, f"commits/{sha}/check-runs?per_page={PAGE_SIZE}", "reading the checks of the release branch")
    runs = body.get("check_runs") if isinstance(body, dict) else None
    if not isinstance(runs, list):
        return {"state": "unlisted", "url": None}
    matching = sorted((run for run in runs if isinstance(run, dict) and run.get("name") == name
                       and isinstance(run.get("id"), int)), key=lambda run: run["id"])
    if not matching:
        return {"state": "missing", "url": None}
    latest = matching[-1]
    link = latest.get("html_url")
    url = link if isinstance(link, str) and HTTPS_LINK.fullmatch(link) else None
    if latest.get("status") != "completed":
        return {"state": "pending", "url": url}
    return {"state": "success" if latest.get("conclusion") == "success" else "failure", "url": url}


# ---------------------------------------------------------------------------------------
# The issue
# ---------------------------------------------------------------------------------------


def find_issue(client: train_prepare.Client, title: str) -> int | None:
    """The train issue with this exact title, open or closed."""
    query = urllib.parse.urlencode({"state": "all", "labels": release_train.TRAIN_LABEL})
    for item in pages(client, f"issues?{query}", "the train issues"):
        if isinstance(item, dict) and item.get("title") == title and "pull_request" not in item \
                and isinstance(item.get("number"), int):
            return item["number"]
    return None


def ensure_issue(client: train_prepare.Client, week: str) -> tuple[int, bool]:
    """The number of this week's train issue, creating it when it does not exist."""
    title = ISSUE_TITLE.format(week=week)
    number = find_issue(client, title)
    if number is not None:
        return number, False
    created = send(client, "POST", "issues", {"title": title, "body": ISSUE_BODY.format(week=week),
                                              "labels": [release_train.TRAIN_LABEL]}, "creating the train issue")
    number = created.get("number") if isinstance(created, dict) else None
    if not isinstance(number, int):
        raise TrainError("GitHub did not return the new train issue's number")
    return number, True


def upsert_comment(client: train_prepare.Client, number: int, marker: str, body: str, what: str) -> str | None:
    """Write or update the one comment that begins with `marker`; None when nothing changed.

    Only a comment written by the workflow's own bot counts, so a person who copies the
    marker cannot capture the update.
    """
    existing = None
    for item in pages(client, f"issues/{number}/comments", "the train issue comments"):
        user = item.get("user") if isinstance(item, dict) else None
        if isinstance(item, dict) and isinstance(item.get("body"), str) and item["body"].startswith(marker) \
                and isinstance(user, dict) and user.get("login") == BOT_LOGIN and isinstance(item.get("id"), int):
            existing = item
            break
    if existing is None:
        send(client, "POST", f"issues/{number}/comments", {"body": body}, f"writing the {what} comment")
        return f"wrote the {what} comment"
    if existing["body"] == body:
        return None
    send(client, "PATCH", f"issues/comments/{existing['id']}", {"body": body}, f"updating the {what} comment")
    return f"updated the {what} comment"


def merge_section(body: str, content: str) -> str:
    """The issue body with `content` between the train's markers, keeping everything else."""
    block = f"{SECTION_START}\n{content.rstrip()}\n{SECTION_END}"
    starts, ends = body.count(SECTION_START), body.count(SECTION_END)
    if starts == 0 and ends == 0:
        head = body.rstrip()
        return f"{head}\n\n{block}\n" if head else f"{block}\n"
    start, end = body.find(SECTION_START), body.find(SECTION_END)
    if starts != 1 or ends != 1 or end < start:
        raise TrainError("the train issue body has broken report markers; restore or remove both of them")
    return body[:start] + block + body[end + len(SECTION_END):]


def update_section(client: train_prepare.Client, number: int, content: str) -> str | None:
    """Replace the report section of the issue; None when nothing changed."""
    issue = get(client, f"issues/{number}", "reading the train issue")
    body = issue.get("body") if isinstance(issue, dict) else None
    if body is None:
        body = ""
    if not isinstance(body, str):
        raise TrainError("GitHub returned the train issue body in an unexpected shape")
    merged = merge_section(body, content)
    if len(merged) > MAX_BODY_CHARS:
        raise TrainError("the train issue body would exceed its size limit")
    if merged.strip() == body.strip():
        return None
    send(client, "PATCH", f"issues/{number}", {"body": merged}, "updating the train issue")
    return "updated the train report in the issue"


def close_finished(client: train_prepare.Client, week: str, open_pulls_weeks: set[str]) -> list[int]:
    """Close the train's own issues of earlier weeks whose release pull request is gone.

    Without this, a week's open issue would make the next week skip for good. Only an issue
    the workflow's bot created, with the train's title and label, from an earlier week and
    with no release pull request of that week still open, is closed.
    """
    query = urllib.parse.urlencode({"state": "open", "labels": release_train.TRAIN_LABEL})
    closed = []
    for item in pages(client, f"issues?{query}", "the open train issues"):
        if not isinstance(item, dict) or "pull_request" in item or not isinstance(item.get("number"), int):
            continue
        match = release_train.TRAIN_TITLE.fullmatch(item.get("title") or "")
        user = item.get("user")
        if match is None or not isinstance(user, dict) or user.get("login") != BOT_LOGIN:
            continue
        other = match["week"]
        # ISO week labels order as text: the year first, then the zero-padded week.
        if other >= week or other in open_pulls_weeks:
            continue
        send(client, "PATCH", f"issues/{item['number']}", {"state": "closed", "state_reason": "completed"},
             "closing a finished train issue")
        closed.append(item["number"])
    return closed


# ---------------------------------------------------------------------------------------
# Labels
# ---------------------------------------------------------------------------------------


def load_labels(root: Path) -> list[dict[str, str]]:
    """The labels the train uses, from the repository's own file."""
    try:
        data = json.loads((root / LABELS_FILE).read_text(encoding="utf-8"))
        entries = data["labels"]
        if data["schema"] != 1 or not isinstance(entries, list) or not entries:
            raise ValueError
        names = []
        for entry in entries:
            if set(entry) != {"name", "color", "description"} or not LABEL_NAME.fullmatch(entry["name"]) \
                    or not LABEL_COLOR.fullmatch(entry["color"]) or not isinstance(entry["description"], str) \
                    or not 0 < len(entry["description"]) <= 100:
                raise ValueError
            names.append(entry["name"].casefold())
        if len(set(names)) != len(names):
            raise ValueError
    except (OSError, ValueError, KeyError, TypeError, AttributeError):
        raise TrainError(f"{LABELS_FILE} is missing or invalid: each label needs a name, a six-digit color and a "
                         "description, with no name twice") from None
    return entries


def sync_labels(client: train_prepare.Client, labels: list[dict[str, str]]) -> list[str]:
    """Create the labels that do not exist yet. Existing ones are never edited or deleted."""
    present = {str(item.get("name", "")).casefold()
               for item in pages(client, "labels", "the repository labels") if isinstance(item, dict)}
    created = []
    for entry in labels:
        if entry["name"].casefold() in present:
            continue
        send(client, "POST", "labels", {"name": entry["name"], "color": entry["color"],
                                        "description": entry["description"]}, f"creating the {entry['name']} label")
        created.append(entry["name"])
    return created


# ---------------------------------------------------------------------------------------
# Command line
# ---------------------------------------------------------------------------------------


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    command = commands.add_parser("sync-labels", help="create the train's labels that do not exist yet")
    command.add_argument("--repo", help="OWNER/NAME (default: GITHUB_REPOSITORY)")
    command.add_argument("--api-url", help="the API address (default: GITHUB_API_URL or the public one)")
    command.add_argument("--root", type=Path, default=release_train.ROOT, help="the checkout that holds the label file")
    return parser


def main(argv: list[str] | None = None, environ: Mapping[str, str] | None = None,
         client_factory: Callable[..., Github] = Github) -> int:
    changelog.use_utf8_output()
    env = os.environ if environ is None else environ
    try:
        args = build_parser().parse_args(argv)
        api_url = args.api_url or env.get("GITHUB_API_URL") or audit.DEFAULT_API_URL
        repository = audit.resolve_repository(args.repo, env)
        token = env.get("GH_TOKEN", "").strip()
        if not token:
            raise TrainError("GH_TOKEN must hold a token")
        labels = load_labels(args.root)
        created = sync_labels(client_factory(api_url, token, repository), labels)
        print(f"Created labels: {', '.join(created)}." if created else "Every label already exists.")
        return 0
    except (audit.AuditError, TrainError, OSError) as error:
        print(f"train_issue: error: {clean(error, 300)}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
