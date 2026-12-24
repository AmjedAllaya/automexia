#!/usr/bin/env python3
"""Prepare the weekly release pull request.

`build` computes, in memory and from the head of the default branch, every file of
the release preparation with the repository's own generators and checks each result
with that generator's checker: the release notes draft, the version bump (manifests,
lockfiles, the Debian changelog and the AppStream release list) and the assembled
changelog. `publish` then writes exactly that result through the GitHub Git Data API
as one commit on the bot-owned branch `train/<version>` and opens or refreshes one
pull request. Nothing here runs a shell, evaluates repository text or reads a
working tree beyond the files the generators read.

Preparation is deterministic: the same default-branch head and the same fragments give
the same tree. A refresh that finds the branch already at that tree and parent writes no
commit, no reference update and no pull request edit. The branch is replaced only when
its head commit is one this tool made for the same version, so nobody else's history is
rewritten. The API client below can call only the few paths this module needs.
"""

from __future__ import annotations

import argparse
import base64
import datetime
import json
import os
import re
import sys
import urllib.error
import urllib.parse
import urllib.request
from collections.abc import Callable, Mapping
from dataclasses import dataclass
from pathlib import Path
from typing import Any

import changelog_assemble as changelog
import github_state_audit as audit
import release_notes
import release_train
import version_bump
from release_identity import split_version
from release_train import TrainError, clean, code_span

SCHEMA = 1
BRANCH_PREFIX = release_train.TRAIN_BRANCH_PREFIX
LABEL = release_train.TRAIN_LABEL
TRAILER = "Release-Train"
MAX_FILE_BYTES = 8 * 1024 * 1024
MAX_TOTAL_BYTES = 32 * 1024 * 1024
MAX_FILES = 200
MAX_DELETIONS = 5000
MAX_BODY_CHARS = 60000
MAX_RESPONSE_BYTES = 2 * 1024 * 1024
REQUEST_TIMEOUT_SECONDS = 30
SAFE_PATH = re.compile(r"[A-Za-z0-9._@+-]+(?:/[A-Za-z0-9._@+-]+)*")


# ---------------------------------------------------------------------------------------
# Building the preparation in memory
# ---------------------------------------------------------------------------------------


@dataclass(frozen=True)
class Prepared:
    version: str
    date: str
    base: str
    previous_tag: str | None
    files: dict[str, str]
    deletions: tuple[str, ...]
    categories: dict[str, int]
    flags: tuple[str, ...]

    @property
    def branch(self) -> str:
        return BRANCH_PREFIX + self.version

    @property
    def title(self) -> str:
        return f"chore(release): {self.version}"


def safe_paths(paths: list[str]) -> None:
    """The preparation writes only plain relative repository paths, never a hidden or parent path."""
    for path in paths:
        if SAFE_PATH.fullmatch(path) is None or ".." in path.split("/") or path.startswith("."):
            raise TrainError(f"refusing to write the unexpected path {clean(path, 80)!r}")


def build(root: Path, plan: Mapping[str, Any], tags: list[str], previous_tag: str | None) -> Prepared:
    """Every file of the release preparation, each verified by its generator's own checker."""
    if plan.get("kind") != "plan" or plan.get("decision") != "prepare":
        raise TrainError("the plan does not decide to prepare a release")
    version, head, sunday = plan.get("version"), plan.get("head"), plan.get("release_date")
    try:
        split_version(version if isinstance(version, str) else "")
        date = datetime.date.fromisoformat(sunday if isinstance(sunday, str) else "")
    except ValueError:
        raise TrainError("the plan names no valid version or release date") from None
    if not isinstance(head, str) or release_train.SHA_SHAPE.fullmatch(head) is None:
        raise TrainError("the plan names no head commit")

    try:
        notes = release_notes.render(root, version, previous_tag)
    except (release_notes.NotesError, ValueError) as error:
        raise TrainError(f"could not draft the release notes: {error}") from None
    problems = release_notes.check_text(notes, version, allow_draft=True)
    if problems:
        raise TrainError("the drafted release notes fail their own check: " + "; ".join(problems))

    try:
        tree = version_bump.Tree(root)
        changes = version_bump.plan(tree, version, date, release_notes.highlights_of(notes), tags)
    except (version_bump.VersionError, ValueError) as error:
        raise TrainError(f"could not bump the version: {error}") from None

    loaded, load_problems, load_warnings = changelog.load_fragments(root)
    scanned = changelog.scan(loaded, load_problems, load_warnings)
    if scanned.problems or scanned.warnings:
        raise TrainError("a changelog fragment is malformed: " + clean((scanned.problems + scanned.warnings)[0], 200))
    try:
        assembled = changelog.assemble(changelog.read_changelog(root), scanned, version, date.isoformat())
    except changelog.ChangelogError as error:
        raise TrainError(f"could not assemble the changelog: {error}") from None
    if assembled.already_assembled:
        raise TrainError(f"CHANGELOG.md already has a section for {version}")

    files = dict(changes)
    files["CHANGELOG.md"] = assembled.text
    files[release_notes_path(version)] = notes
    deletions = tuple(sorted(assembled.consumed))
    paths = [*files, *deletions]
    if len(files) > MAX_FILES or len(deletions) > MAX_DELETIONS:
        raise TrainError("the preparation touches more files than the train allows")
    safe_paths(paths)
    total = 0
    for path, text in files.items():
        size = len(text.encode("utf-8"))
        total += size
        if size > MAX_FILE_BYTES or "\r" in text or "\x00" in text or not text.endswith("\n"):
            raise TrainError(f"{path} is not a bounded LF text file")
    if total > MAX_TOTAL_BYTES:
        raise TrainError("the preparation is larger than the train allows")
    report = changelog.report(scanned, version, date.isoformat(), False)
    flags = tuple(
        flag for flag, present in (("removed", report["categories"].get("Removed", 0) > 0),
                                   ("breaking", bool(report["breaking"]))) if present
    )
    return Prepared(version, date.isoformat(), head, previous_tag, files, deletions, dict(report["categories"]), flags)


def release_notes_path(version: str) -> str:
    from release_downloads import notes_path

    return notes_path(version)


def commit_message(prepared: Prepared) -> str:
    return (
        f"{prepared.title}\n\n"
        f"Prepare {prepared.version} for Sunday {prepared.date}: the version bump, the assembled changelog and "
        f"the draft release notes, built from {prepared.base[:12]} by the release train. Review the highlights "
        "and remove every DRAFT marker before merging.\n\n"
        f"{TRAILER}: {prepared.version}\n"
    )


def pull_request_body(prepared: Prepared, repository: str, tree: str) -> str:
    counts = ", ".join(f"{name} {count}" for name, count in prepared.categories.items() if count) or "none"
    flagged = f" It is flagged {', '.join(prepared.flags)} in the notes." if prepared.flags else ""
    notes = release_notes_path(prepared.version)
    body = f"""## Summary

Prepares {prepared.version} for Sunday {prepared.date}: the version bump, the assembled changelog and the draft release notes. Merging this pull request is the go decision for this scope; it does not publish anything by itself.

## Ownership and impact

- Ownership domain: the release train. The branch `{prepared.branch}` is owned by the release bot and is refreshed in place until it merges.
- User-visible impact: {counts}.{flagged}
- Platforms affected: every release platform.

## Verification

- Candidate: default branch commit {code_span(prepared.base[:12])}, release tree {code_span(tree[:12])}.
- The required checks run on this pull request like on any other. The `Train pull request gate` check confirms that only the allowed files changed and that each one equals its generator's output; `Release notes reviewed` stays red while a `DRAFT` marker remains, which means the highlights still need a person.
- The go/no-go report in the train issue reads both checks and the rehearsal evidence.

## Security and capabilities

None. The commit is created through the Git Data API with a one-hour token limited to this repository, and it touches no workflow, tool, packaging implementation or shell integration file.

## Migration and rollback

Close this pull request to cancel the train; set `AUTOMEXIA_RELEASE_TRAIN` to `plan-only` to stop further preparation. Nothing else depends on the branch.

## Reviewer checklist

- [ ] Rewrite the highlights in [`{notes}`](https://github.com/{repository}/blob/{prepared.branch}/{notes}) and remove every `DRAFT` marker.
- [ ] Check the known issues carried forward from the previous release.
- [ ] Give the independent approval the packaging files need.
- [ ] Merge only after the go/no-go report says go.
"""
    if len(body) > MAX_BODY_CHARS:
        raise TrainError("the pull request description would exceed GitHub's limit")
    return body


# ---------------------------------------------------------------------------------------
# A small REST client that can call only the paths this module needs
# ---------------------------------------------------------------------------------------


class _NoRedirects(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args: Any, **kwargs: Any) -> None:  # a redirect on a write is an error
        return None


class ResponseTooLarge(TrainError, audit.ResponseTooLarge):
    """The train's client met a reply over its byte limit."""


class Client:
    """JSON requests to one repository on the GitHub API. Any other path or method is refused."""

    def __init__(self, api_url: str, token: str, repository: str, opener: Any | None = None) -> None:
        parts = urllib.parse.urlsplit(api_url)
        if parts.scheme != "https" or not parts.hostname or parts.query or parts.fragment:
            raise TrainError("the GitHub API URL must be a plain https:// URL")
        if audit.TOKEN_SHAPE.fullmatch(token) is None:
            raise TrainError("the GitHub token contains spaces or control characters")
        if audit.REPOSITORY_NAME.fullmatch(repository) is None:
            raise TrainError("the repository must look like OWNER/NAME")
        self.repository = repository
        self._base = api_url.rstrip("/")
        self._token = token
        self._opener = opener or urllib.request.build_opener(_NoRedirects)
        base = re.escape(f"/repos/{repository}")
        self._allowed = {
            "GET": re.compile(
                base + r"/(?:branches/[^/?]+|git/commits/[0-9a-f]{40}|git/ref/heads/train/[A-Za-z0-9._-]+"
                r"|pulls\?[A-Za-z0-9=&:%._/-]+)"
            ),
            "POST": re.compile(base + r"/(?:git/blobs|git/trees|git/commits|git/refs|pulls|issues/[0-9]+/labels)"),
            "PATCH": re.compile(base + r"/(?:git/refs/heads/train/[A-Za-z0-9._-]+|pulls/[0-9]+)"),
        }

    def request(self, method: str, path: str, body: Mapping[str, Any] | None = None) -> audit.Response:
        pattern = self._allowed.get(method)
        if pattern is None or pattern.fullmatch(path) is None:
            raise TrainError(f"internal error: the release train may not {method} {clean(path, 80)}")
        return self.send(method, path, body)

    def send(self, method: str, path: str, body: Mapping[str, Any] | None) -> audit.Response:
        data = json.dumps(body, ensure_ascii=True).encode("ascii") if body is not None else None
        request = urllib.request.Request(
            self._base + path, data=data, method=method,
            headers={"Accept": "application/vnd.github+json", "User-Agent": "automexia-release-train",
                     "X-GitHub-Api-Version": audit.API_VERSION,
                     **({"Content-Type": "application/json"} if data is not None else {})},
        )
        request.add_unredirected_header("Authorization", "Bearer " + self._token)
        try:
            with self._opener.open(request, timeout=REQUEST_TIMEOUT_SECONDS) as reply:
                status, raw = int(getattr(reply, "status", 200)), reply.read(MAX_RESPONSE_BYTES + 1)
        except urllib.error.HTTPError as error:
            status, raw = error.code, error.read(MAX_RESPONSE_BYTES + 1) if error.fp else b""
        except (urllib.error.URLError, TimeoutError, OSError) as error:
            raise TrainError(f"could not reach the GitHub API: {clean(getattr(error, 'reason', error), 120)}") from None
        if len(raw) > MAX_RESPONSE_BYTES:
            raise ResponseTooLarge(f"a GitHub API response was too large: {method} {clean(path.split('?')[0], 120)}")
        try:
            parsed = json.loads(raw.decode("utf-8")) if raw else None
        except (UnicodeDecodeError, ValueError):
            parsed = None
        message = parsed.get("message") if isinstance(parsed, dict) else None
        return audit.Response(status, parsed, clean(message, 120) if isinstance(message, str) else "")


# ---------------------------------------------------------------------------------------
# Publishing through the Git Data API
# ---------------------------------------------------------------------------------------


def checked(response: audit.Response, what: str) -> Any:
    if response.status not in (200, 201):
        hint = ""
        if response.status in (401, 403):
            hint = " The release bot token needs Contents, Pull requests and Issues write access."
        raise TrainError(f"GitHub answered {response.status} while {what}: {response.message or 'no message'}.{hint}")
    return response.body


def hash_of(body: Any, *keys: str) -> str:
    value: Any = body
    for key in keys:
        value = value.get(key) if isinstance(value, dict) else None
    if not isinstance(value, str) or release_train.SHA_SHAPE.fullmatch(value) is None:
        raise TrainError("GitHub returned an object without the expected hash")
    return value


def owns(commit: Any, prepared: Prepared) -> bool:
    """True when the release train itself made this commit for this version."""
    message = commit.get("message") if isinstance(commit, dict) else None
    return (isinstance(message, str) and message.startswith(prepared.title + "\n")
            and f"\n{TRAILER}: {prepared.version}\n" in message)


def find_pulls(client: Client, branch: str) -> list[dict[str, Any]]:
    """Every pull request, open or closed, whose head is the train branch of this repository."""
    owner = client.repository.split("/")[0]
    query = urllib.parse.urlencode({"state": "all", "head": f"{owner}:{branch}", "per_page": 100})
    found = checked(client.request("GET", f"/repos/{client.repository}/pulls?{query}"), "looking for the pull request")
    if not isinstance(found, list):
        return []
    return [item for item in found
            if isinstance(item, dict) and isinstance(item.get("number"), int)
            and (item.get("head") or {}).get("ref") == branch
            and ((item.get("head") or {}).get("repo") or {}).get("full_name") == client.repository]


def dropped_in_an_earlier_week(pulls: list[dict[str, Any]], date: str) -> bool:
    """True when every pull request of this version was closed unmerged and opened before this week.

    Closing one drops the version for its week, and a later week starts fresh. A merged one,
    or one whose age is unknown, stays final.
    """
    week = release_train.week_label(datetime.date.fromisoformat(date))
    for item in pulls:
        try:
            created = release_train.parse_time(item.get("created_at"), "a pull request's creation time")
        except (TrainError, TypeError):
            return False
        if item.get("merged_at") is not None or release_train.week_label(created.date()) >= week:
            return False
    return True


def outcome(prepared: Prepared, number: int | None, tree: str | None, commit: str | None, actions: list[str],
            note: str = "") -> dict[str, Any]:
    where = f"#{number}" if number is not None else "(none)"
    said = ", ".join(actions) if actions else "already up to date, nothing changed"
    summary = f"**Release pull request {where} for {prepared.version}**: {said}.{note}"
    if tree:
        summary += f" Candidate {code_span(prepared.base[:12])}, tree {code_span(tree[:12])}."
    return {"schema": SCHEMA, "kind": "prepare", "version": prepared.version, "branch": prepared.branch,
            "base": prepared.base, "tree": tree, "commit": commit, "pull_request": number, "actions": actions,
            "summary": summary + "\n"}


def publish(client: Client, prepared: Prepared, default_branch: str) -> dict[str, Any]:
    """Write the preparation to GitHub, changing nothing when it is already there.

    A pull request closed in this week's train stays closed, and a branch with commits the
    train did not make is left alone, so a person's decision or edit is never undone by the
    next run.
    """
    repository, base, branch = client.repository, prepared.base, prepared.branch
    root = f"/repos/{repository}"
    actions: list[str] = []

    head = hash_of(checked(client.request("GET", f"{root}/branches/{urllib.parse.quote(default_branch, safe='')}"),
                    "reading the default branch"), "commit", "sha")
    if head != base:
        raise TrainError(f"the default branch moved from {base[:12]} to {head[:12]} since the plan; run the plan again")

    pulls = find_pulls(client, branch)
    open_pulls = [item for item in pulls if item.get("state") == "open"]
    if pulls and not open_pulls and not dropped_in_an_earlier_week(pulls, prepared.date):
        return outcome(prepared, pulls[0]["number"], None, None, [],
                       " The pull request was closed, so the train leaves it closed; reopen it to resume.")

    existing = client.request("GET", f"{root}/git/ref/heads/{branch}")
    existing_commit = None
    if existing.status == 200:
        existing_commit = hash_of(existing.body, "object", "sha")
        details = checked(client.request("GET", f"{root}/git/commits/{existing_commit}"), "reading the train branch")
        if not owns(details, prepared):
            if open_pulls:
                return outcome(prepared, open_pulls[0]["number"], None, existing_commit, [],
                               " The branch holds commits the train did not make, so it was left as it is.")
            raise TrainError(f"{branch} exists but is not a release train branch; remove it before the train can continue")
    elif existing.status != 404:
        checked(existing, "reading the train branch")
        raise TrainError("GitHub answered unexpectedly while reading the train branch")
    else:
        details = None

    base_tree = hash_of(checked(client.request("GET", f"{root}/git/commits/{base}"), "reading the base commit"), "tree", "sha")
    entries: list[dict[str, Any]] = []
    for path in sorted(prepared.files):
        blob = hash_of(checked(client.request("POST", f"{root}/git/blobs", {
            "content": base64.b64encode(prepared.files[path].encode("utf-8")).decode("ascii"), "encoding": "base64"}),
            f"creating the file {path}"), "sha")
        entries.append({"path": path, "mode": "100644", "type": "blob", "sha": blob})
    entries.extend({"path": path, "mode": "100644", "type": "blob", "sha": None} for path in prepared.deletions)
    tree = hash_of(checked(client.request("POST", f"{root}/git/trees", {"base_tree": base_tree, "tree": entries}),
                    "creating the release tree"), "sha")

    commit = existing_commit
    parents = [item.get("sha") for item in details.get("parents", []) if isinstance(item, dict)] if details else []
    unchanged = details is not None and parents == [base] and hash_of(details, "tree", "sha") == tree
    if not unchanged:
        commit = hash_of(checked(client.request("POST", f"{root}/git/commits", {
            "message": commit_message(prepared), "tree": tree, "parents": [base]}), "creating the release commit"), "sha")
        if existing_commit is not None:
            checked(client.request("PATCH", f"{root}/git/refs/heads/{branch}", {"sha": commit, "force": True}),
                "refreshing the train branch")
            actions.append("refreshed the branch")
        else:
            checked(client.request("POST", f"{root}/git/refs", {"ref": f"refs/heads/{branch}", "sha": commit}),
                "creating the train branch")
            actions.append("created the branch")

    description = pull_request_body(prepared, repository, tree)
    if open_pulls:
        pull = open_pulls[0]
        number = pull["number"]
        edits: dict[str, str] = {}
        if pull.get("title") != prepared.title:
            edits["title"] = prepared.title
        if not unchanged and pull.get("body") != description:  # a person's ticks survive a refresh that changes nothing
            edits["body"] = description
        if edits:
            checked(client.request("PATCH", f"{root}/pulls/{number}", edits), "updating the pull request")
            actions.append("updated the pull request")
        labels = {item.get("name") for item in pull.get("labels", []) if isinstance(item, dict)}
    else:
        created = checked(client.request("POST", f"{root}/pulls", {
            "title": prepared.title, "head": branch, "base": default_branch, "body": description}),
            "opening the pull request")
        number = created.get("number") if isinstance(created, dict) else None
        if not isinstance(number, int):
            raise TrainError("GitHub did not return the new pull request's number")
        actions.append("opened the pull request")
        labels = set()
    if LABEL not in labels:
        checked(client.request("POST", f"{root}/issues/{number}/labels", {"labels": [LABEL]}), "labeling the pull request")
        actions.append("labeled the pull request")
    return outcome(prepared, number, tree, commit, actions)


# ---------------------------------------------------------------------------------------
# Command line
# ---------------------------------------------------------------------------------------


def checkout_matches(root: Path, head: str, reader: Callable[[Path], str | None] = release_train.git_head) -> None:
    actual = reader(root)
    if actual != head:
        raise TrainError(f"the checkout is at {(actual or 'an unknown commit')[:12]}, not at the planned {head[:12]}")


def load(plan_path: Path, state_path: Path) -> tuple[dict, dict]:
    plan = release_train.read_json(plan_path, release_train.MAX_STATE_BYTES, "the plan")
    state = release_train.read_state(state_path)
    if not isinstance(plan, dict):
        raise TrainError("the plan must be a JSON object")
    if plan.get("state_digest") != release_train.digest(state):
        raise TrainError("the plan was not made from this state")
    return plan, state


def prepare_from_files(plan_path: Path, state_path: Path, root: Path,
                       reader: Callable[[Path], str | None] = release_train.git_head) -> Prepared:
    plan, state = load(plan_path, state_path)
    checkout_matches(root, str(plan.get("head")), reader)
    previous = (plan.get("facts") or {}).get("previous_release") if isinstance(plan.get("facts"), dict) else None
    previous_tag = previous.get("tag") if isinstance(previous, dict) else None
    tags = [item["name"] for item in state["tags"]["items"]] if state.get("tags") else []
    return build(root, plan, tags, previous_tag if isinstance(previous_tag, str) else None)


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    for name, text in (("build", "compute and check the preparation; write nothing to GitHub"),
                       ("publish", "write the preparation to GitHub and open or refresh the pull request")):
        command = commands.add_parser(name, help=text)
        command.add_argument("--plan", type=Path, required=True, help="train-plan.json from release_train.py plan")
        command.add_argument("--state", type=Path, required=True, help="the state.json the plan was made from")
        command.add_argument("--root", type=Path, required=True, help="a checkout at the planned head commit")
        command.add_argument("--out", type=Path, help="also write the JSON result here")
        command.add_argument("--text", action="store_true", help="print the Markdown summary, not JSON")
    publish_command = commands.choices["publish"]
    publish_command.add_argument("--repo", help="OWNER/NAME (default: GITHUB_REPOSITORY)")
    publish_command.add_argument("--api-url", help="the API address (default: GITHUB_API_URL or the public one)")
    return parser


def run(argv: list[str] | None, environ: Mapping[str, str], client_factory: Callable[..., Client] = Client,
        reader: Callable[[Path], str | None] = release_train.git_head) -> int:
    args = build_parser().parse_args(argv)
    prepared = prepare_from_files(args.plan, args.state, args.root, reader)
    if args.command == "build":
        result: dict[str, Any] = {
            "schema": SCHEMA, "kind": "build", "version": prepared.version, "branch": prepared.branch,
            "base": prepared.base, "files": sorted(prepared.files), "deletions": list(prepared.deletions),
            "categories": prepared.categories,
        }
        result["summary"] = (f"Prepared {prepared.version} from {code_span(prepared.base[:12])}: "
                             f"{len(prepared.files)} files written and {len(prepared.deletions)} fragments consumed.\n")
    else:
        api_url = args.api_url or environ.get("GITHUB_API_URL") or audit.DEFAULT_API_URL
        repository = audit.resolve_repository(args.repo, environ)
        token = environ.get("GH_TOKEN", "").strip()
        if not token:
            raise TrainError("GH_TOKEN must hold the release bot token")
        state = release_train.read_state(args.state)
        result = publish(client_factory(api_url, token, repository), prepared, state["default_branch"])
    release_train.emit(result, args.out, args.text)
    return 0


def main(argv: list[str] | None = None, environ: Mapping[str, str] | None = None,
         client_factory: Callable[..., Client] = Client,
         reader: Callable[[Path], str | None] = release_train.git_head) -> int:
    changelog.use_utf8_output()
    try:
        return run(argv, os.environ if environ is None else environ, client_factory, reader)
    except (TrainError, audit.AuditError) as error:
        print(f"train_prepare: error: {error}", file=sys.stderr)
        return 2
    except OSError as error:
        print(f"train_prepare: error: could not read or write a file: {clean(error.strerror or error, 120)}",
              file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
