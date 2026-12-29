#!/usr/bin/env python3
"""Merge a pull request only when the Git flow allows it, then retest it.

``status`` says whether a pull request may merge. ``merge`` checks the same
conditions and squash-merges exactly the commit it checked, with a message that
carries no assistant attribution. ``verify`` reads the checks of the merged
result on the default branch and deletes the branch once they pass.

The conditions: the pull request is open, ready, free of conflicts and up to
date with the default branch; every required check passed on its head commit (a
skipped, cancelled, queued or missing required check has not passed); no other
check failed or is still running; and the default branch is not red.

The token comes from GH_TOKEN, GITHUB_TOKEN or ``gh auth token``. Exit codes:
0 done or passed, 1 blocked or failed, 2 still waiting for checks.
"""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time
from typing import Any, Callable, NamedTuple
import urllib.error
import urllib.parse
import urllib.request

import check_attribution as attribution
import github_state_audit as audit
import release_train


ROOT = Path(__file__).resolve().parents[2]
PASSED = "passed"
FAILED = "failed"
WAITING = "waiting"
EXIT_CODES = {PASSED: 0, FAILED: 1, WAITING: 2}
# Conclusions that are a real verdict against a commit. A cancelled or skipped
# run says nothing about the code.
BROKEN = frozenset({"failure", "timed_out", "startup_failure", "action_required"})
HISTORY_LIMIT = 15
PAGE_SIZE = 100
MAX_PAGES = 5
# Merging one of these branches starts a release, which this flow does not cover.
RELEASE_PREFIXES = ("release/", release_train.TRAIN_BRANCH_PREFIX)
SIGNOFF = re.compile(
    r"^Signed-off-by:\s*(?P<name>.+?)\s+<(?P<email>[^<>\s]+@[^<>\s]+)>\s*$",
    re.MULTILINE | re.IGNORECASE,
)
BREAKING = re.compile(r"^\s*(?:[-*]\s+)?BREAKING[ -]CHANGE:.*$", re.MULTILINE)
SECTION = re.compile(r"^##\s+Summary\s*$(?P<text>.*?)(?=^##\s|\Z)", re.MULTILINE | re.DOTALL)


class GateError(RuntimeError):
    """A failure that stops the command. Its message is safe to print."""


class Condition(NamedTuple):
    state: str
    text: str


class Client(audit.HttpTransport):
    """The audit's GitHub client, plus the two writes a merge needs."""

    def send(self, method: str, path: str, payload: dict[str, Any] | None = None) -> audit.Response:
        request = self._request(self._base + path)
        request.method = method
        if payload is not None:
            request.data = json.dumps(payload).encode("utf-8")
            request.add_header("Content-Type", "application/json")
        try:
            with self._opener.open(request, timeout=audit.REQUEST_TIMEOUT_SECONDS) as reply:
                raw = reply.read(audit.MAX_RESPONSE_BYTES)
                return audit.Response(reply.status, json.loads(raw) if raw else None, "")
        except urllib.error.HTTPError as error:
            try:
                body = json.loads(error.read(audit.MAX_RESPONSE_BYTES))
            except (OSError, ValueError):
                body = None
            return audit.Response(error.code, body, audit.response_message(body))
        except (urllib.error.URLError, TimeoutError, OSError) as error:
            raise GateError(f"could not reach the GitHub API: {audit.clean(error, 200)}") from None


def worst(states: list[str]) -> str:
    if FAILED in states:
        return FAILED
    return WAITING if WAITING in states else PASSED


def latest_runs(runs: list[dict[str, Any]]) -> dict[str, dict[str, Any]]:
    """The newest run of every check name."""
    latest: dict[str, dict[str, Any]] = {}
    for run in sorted(runs, key=lambda item: (item.get("started_at") or "", item.get("id") or 0)):
        latest[run["name"]] = run
    return latest


def check_conditions(runs: list[dict[str, Any]], required: list[str]) -> list[Condition]:
    """Judge the checks of one pull request head."""
    latest = latest_runs(runs)
    found = []
    for name in required:
        run = latest.get(name)
        if run is None:
            found.append(Condition(WAITING, f"required check '{name}' has not started"))
        elif run.get("status") != "completed":
            found.append(Condition(WAITING, f"required check '{name}' is still {run.get('status')}"))
        elif run.get("conclusion") != "success":
            found.append(Condition(FAILED, f"required check '{name}' ended as {run.get('conclusion')}"))
    for name, run in latest.items():
        if name in required:
            continue
        if run.get("status") != "completed":
            found.append(Condition(WAITING, f"check '{name}' is still {run.get('status')}"))
        elif run.get("conclusion") in BROKEN:
            found.append(Condition(FAILED, f"check '{name}' ended as {run.get('conclusion')}"))
    return found


def clean_message(body: str) -> str:
    """The squash commit body: the summary and breaking changes, without attribution."""
    text = attribution.APPENDED_FOOTER.sub("", attribution.HTML_COMMENT.sub("", body))
    text = text.replace("\r\n", "\n")
    section = SECTION.search(text)
    if section and section["text"].strip():
        kept = section["text"].strip()
        extra = [line.strip() for line in BREAKING.findall(text) if line.strip() not in kept]
        text = "\n\n".join([kept, *extra])
    lines = [line.rstrip() for line in text.split("\n") if attribution.line_problem(line) is None]
    return re.sub(r"\n{3,}", "\n\n", "\n".join(lines)).strip()


def human_signoffs(messages: list[str]) -> list[str]:
    found: dict[str, str] = {}
    for message in messages:
        for match in SIGNOFF.finditer(message):
            if not attribution.is_assistant(match["name"], match["email"]):
                line = f"Signed-off-by: {match['name']} <{match['email']}>"
                found.setdefault(match["email"].casefold(), line)
    return list(found.values())


def git_identity(
    which: Callable[[str], str | None] = shutil.which,
    run: Callable[..., Any] = subprocess.run,
) -> tuple[str, str] | None:
    """The name and email the person running the gate commits with."""
    git = which("git")
    if not git:
        return None
    values = []
    for key in ("user.name", "user.email"):
        completed = run([git, "-C", str(ROOT), "config", "--get", key],
                        capture_output=True, text=True, timeout=10, check=False)
        values.append((completed.stdout or "").strip())
    return (values[0], values[1]) if all(values) else None


class Gate:
    def __init__(self, client: Any, repository: str, required: list[str]) -> None:
        self.client = client
        self.base = f"/repos/{repository}"
        self.repository = repository
        # `required` holds the pull request checks and the main policy check.
        self.head_checks = [name for name in required if name != release_train.MAIN_POLICY_CHECK]
        self.main_checks = [
            name for name in required if name not in release_train.PULL_REQUEST_ONLY_CHECKS
        ]

    def get(self, path: str) -> Any:
        response = self.client.get(self.base + path)
        if response.status != 200:
            raise GateError(f"GitHub answered {response.status} for {path.split('?')[0]}: "
                            f"{audit.clean(response.message, 200)}")
        return response.body

    def page(self, path: str, number: int = 1, key: str | None = None) -> list[Any]:
        """One page of a list, read in smaller parts when the reply is too large."""
        separator = "&" if "?" in path else "?"

        def read(page: int, size: int) -> list[Any]:
            body = self.get(f"{path}{separator}per_page={size}&page={page}")
            return body[key] if key else body

        return audit.whole_page(read, number, PAGE_SIZE)

    def pages(self, path: str, key: str | None = None) -> list[Any]:
        items: list[Any] = []
        for number in range(1, MAX_PAGES + 1):
            batch = self.page(path, number, key)
            items.extend(batch)
            if len(batch) < PAGE_SIZE:
                return items
        raise GateError(f"{path.split('?')[0]} has more entries than the gate reads")

    def runs(self, sha: str) -> list[dict[str, Any]]:
        return self.pages(f"/commits/{sha}/check-runs", "check_runs")

    def default_branch(self) -> str:
        return self.get("")["default_branch"]

    def pull(self, number: int) -> dict[str, Any]:
        return self.get(f"/pulls/{number}")

    def red_checks(self, branch: str) -> list[str]:
        """Checks whose newest real verdict on the branch is a failure."""
        verdicts: dict[str, str] = {}
        for commit in self.get(f"/commits?sha={urllib.parse.quote(branch)}&per_page={HISTORY_LIMIT}"):
            latest = latest_runs(self.runs(commit["sha"]))
            for name in self.main_checks:
                run = latest.get(name)
                if name in verdicts or run is None or run.get("status") != "completed":
                    continue
                if run.get("conclusion") == "success" or run.get("conclusion") in BROKEN:
                    verdicts[name] = run["conclusion"]
            if len(verdicts) == len(self.main_checks):
                break
        return sorted(name for name, conclusion in verdicts.items() if conclusion in BROKEN)

    def conditions(self, pull: dict[str, Any], repairs_main: bool = False) -> list[Condition]:
        branch = self.default_branch()
        found = []
        if pull["state"] != "open":
            return [Condition(FAILED, "the pull request is not open")]
        if pull.get("draft"):
            found.append(Condition(FAILED, "the pull request is a draft"))
        if pull["base"]["ref"] != branch:
            found.append(Condition(FAILED, f"the pull request does not target {branch}"))
        if pull.get("mergeable") is False:
            found.append(Condition(FAILED, "the branch has conflicts"))
        elif pull.get("mergeable") is None:
            found.append(Condition(WAITING, "GitHub has not finished computing conflicts"))
        if pull["head"]["ref"].startswith(RELEASE_PREFIXES):
            found.append(Condition(
                FAILED, "merging this branch starts a release; the repository owner decides that"
            ))
        head = pull["head"]["sha"]
        behind = self.get(f"/compare/{urllib.parse.quote(branch)}...{head}?per_page=1")["behind_by"]
        if behind:
            found.append(Condition(
                FAILED, f"the branch is {behind} commit(s) behind {branch}; update it and let the checks pass"
            ))
        found += check_conditions(self.runs(head), self.head_checks)
        red = self.red_checks(branch)
        if red and not repairs_main:
            found.append(Condition(
                FAILED, f"{branch} is red ({', '.join(red)}); fix or revert it first "
                "(--repairs-main merges the pull request that does)"
            ))
        return found

    def merge(
        self,
        number: int,
        *,
        repairs_main: bool = False,
        signoff: tuple[str, str] | None = None,
    ) -> str:
        pull = self.pull(number)
        blocked = self.conditions(pull, repairs_main)
        if blocked:
            raise GateError("not merged:\n" + "\n".join(f"- {item.text}" for item in blocked))
        commits = self.pages(f"/pulls/{number}/commits")
        signoffs = human_signoffs([item["commit"]["message"] for item in commits])
        if not signoffs and not pull["user"]["login"].endswith("[bot]"):
            if signoff is None or attribution.is_assistant(*signoff):
                raise GateError(
                    "no person signed off these commits; set git user.name and user.email "
                    "or pass --signoff 'Name <email>'"
                )
            signoffs = [f"Signed-off-by: {signoff[0]} <{signoff[1]}>"]
        title = f"{pull['title']} (#{number})"
        if attribution.line_problem(title):
            raise GateError("the pull request title carries assistant attribution")
        message = "\n\n".join(
            part for part in (clean_message(pull.get("body") or ""), "\n".join(signoffs)) if part
        )
        response = self.client.send("PUT", f"{self.base}/pulls/{number}/merge", {
            "merge_method": "squash",
            # GitHub refuses the merge if the branch moved after it was checked.
            "sha": pull["head"]["sha"],
            "commit_title": title,
            "commit_message": message,
        })
        if response.status != 200:
            raise GateError(f"GitHub refused the merge ({response.status}): "
                            f"{audit.clean(response.message, 200)}")
        return response.body["sha"]

    def merge_commit(self, number: int) -> str:
        """The commit a merged pull request became.

        Pull request objects stopped naming it in REST API 2026-03-10.
        """
        for event in self.pages(f"/issues/{number}/events"):
            if event.get("event") == "merged" and event.get("commit_id"):
                return event["commit_id"]
        raise GateError("GitHub does not say which commit the pull request was merged as")

    def retest(self, merged: str, branch: str) -> list[Condition]:
        """Judge the merged commit, using a later commit where its run was cancelled."""
        history = self.page(f"/commits?sha={urllib.parse.quote(branch)}")
        shas = [commit["sha"] for commit in history]
        if merged not in shas:
            raise GateError(f"the merged commit is not among the newest {PAGE_SIZE} on {branch}")
        # Oldest first: the merge itself, then every commit that contains it.
        chain = list(reversed(shas[: shas.index(merged) + 1]))[:HISTORY_LIMIT]
        verdict: dict[str, Condition] = {}
        for sha in chain:
            latest = latest_runs(self.runs(sha))
            for name in self.main_checks:
                run = latest.get(name)
                if name in verdict or run is None or run.get("status") != "completed":
                    continue
                conclusion = run.get("conclusion")
                if conclusion == "success":
                    verdict[name] = Condition(PASSED, f"'{name}' passed on {sha[:12]}")
                elif conclusion == "skipped" and name == release_train.MAIN_POLICY_CHECK:
                    # A repository variable turns this extra check off.
                    verdict[name] = Condition(PASSED, f"'{name}' is turned off")
                elif conclusion in BROKEN:
                    verdict[name] = Condition(FAILED, f"'{name}' ended as {conclusion} on {sha[:12]}")
            if len(verdict) == len(self.main_checks):
                break
        return [
            verdict.get(name, Condition(WAITING, f"'{name}' has no result yet"))
            for name in self.main_checks
        ]

    def delete_branch(self, pull: dict[str, Any]) -> str:
        head = pull["head"]
        ref = head["ref"]
        if not head.get("repo") or head["repo"]["full_name"].casefold() != self.repository.casefold():
            return "the branch is in another repository and was left alone"
        if ref == self.default_branch():
            return "the default branch is never deleted"
        quoted = urllib.parse.quote(ref)
        response = self.client.get(f"{self.base}/git/ref/heads/{quoted}")
        if response.status == 404:
            return f"branch {ref} is already deleted"
        if response.status != 200 or response.body["object"]["sha"] != head["sha"]:
            return f"branch {ref} has moved since the merge and was kept"
        if self.pages(f"/pulls?state=open&base={quoted}"):
            return f"branch {ref} is the base of an open pull request and was kept"
        response = self.client.send("DELETE", f"{self.base}/git/refs/heads/{quoted}")
        if response.status != 204:
            raise GateError(f"could not delete branch {ref} ({response.status})")
        return f"deleted branch {ref}"

    def verify(
        self,
        number: int,
        *,
        wait_minutes: int = 0,
        sleep: Callable[[float], None] = time.sleep,
        report: Callable[[str], None] = print,
    ) -> str:
        pull = self.pull(number)
        if not pull.get("merged"):
            raise GateError("the pull request is not merged")
        merged = self.merge_commit(number)
        for waited in range(wait_minutes + 1):
            results = self.retest(merged, pull["base"]["ref"])
            state = worst([item.state for item in results])
            if state != WAITING or waited == wait_minutes:
                break
            sleep(60)
        for item in results:
            report(f"{item.state.upper():8} {item.text}")
        if state == PASSED:
            report(self.delete_branch(pull))
        elif state == FAILED:
            report("The default branch is red: stop merging, then fix or revert this merge.")
        return state


def parse_signoff(value: str) -> tuple[str, str]:
    match = SIGNOFF.fullmatch("Signed-off-by: " + value.strip())
    if not match:
        raise argparse.ArgumentTypeError("use 'Name <email>'")
    return match["name"], match["email"]


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("command", choices=("status", "merge", "verify"))
    parser.add_argument("number", type=int, help="pull request number")
    parser.add_argument("--repo", help="OWNER/NAME; read from the origin remote when omitted")
    parser.add_argument("--repairs-main", action="store_true",
                        help="merge the pull request that fixes or reverts a red default branch")
    parser.add_argument("--signoff", type=parse_signoff,
                        help="who signs off when no commit carries a person's sign-off")
    parser.add_argument("--wait", type=int, default=0, metavar="MINUTES",
                        help="verify: keep checking for this long")
    args = parser.parse_args(argv)
    try:
        repository = audit.resolve_repository(args.repo, os.environ)
        api = os.environ.get("GITHUB_API_URL", "").strip() or audit.DEFAULT_API_URL
        token, _ = audit.resolve_token(os.environ, api)
        gate = Gate(Client(api, token), repository, release_train.required_check_names(ROOT))
        if args.command == "verify":
            return EXIT_CODES[gate.verify(args.number, wait_minutes=args.wait)]
        if args.command == "merge":
            merged = gate.merge(
                args.number,
                repairs_main=args.repairs_main,
                signoff=args.signoff or git_identity(),
            )
            print(f"Merged as {merged}. Now retest it: "
                  f"python3 tools/ci/merge_gate.py verify {args.number}")
            return 0
        conditions = gate.conditions(gate.pull(args.number), args.repairs_main)
        for item in conditions:
            print(f"{item.state.upper():8} {item.text}")
        state = worst([item.state for item in conditions])
        if state == PASSED:
            print("Ready to merge.")
        return EXIT_CODES[state]
    except (GateError, audit.AuditError, release_train.TrainError) as error:
        print(error, file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
