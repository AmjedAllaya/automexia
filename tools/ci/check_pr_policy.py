#!/usr/bin/env python3
"""Validate DCO, documentation, changelog, and protected-path review policy."""

from __future__ import annotations

import json
import os
import re
import subprocess
import sys


PROTECTED_PREFIXES = (
    ".github/workflows/",
    "packaging/",
    "assets/brand/ASSET-MANIFEST.toml",
    "SECURITY.md",
    "GOVERNANCE.md",
    "RELEASING.md",
    "NOTICE.md",
    "CODEOWNERS",
    "corcovado/",
    "librio/",
    "librio-wasm/",
    "rio-backend/",
    "rio-fonts/",
    "rio-graphics/",
    "rio-grapheme-width/",
    "rio-notifier/",
    "rio-vt/",
    "rio-window/",
    "sugarloaf/",
    "teletypewriter/",
    "apps/automexia-terminal/src/context/",
    "automexia-extension-api/",
    "automexia-extension-runtime/",
    "docs/adr/",
    "docs/project/adr/",
    "extensions/devops-ssh/",
    "tests/fixtures/session-launch/",
    "tests/assurance/",
)
PROTECTED_EXACT_PATHS = {
    ".github/BRANCH-PROTECTION.md",
    ".github/repository-protection.json",
    ".claude/settings.json",
    "tools/ci/check_attribution.py",
    "tools/ci/merge_gate.py",
    "tools/ci/test_merge_gate.py",
    "tools/ci/test_attribution.py",
    "docs/SESSION-LAUNCH-BROKER.md",
    "tools/ci/check_pr_policy.py",
    "tools/ci/repository_protection.py",
    "tools/ci/test_repository_protection.py",
    "tools/ci/test_pr_policy.py",
    "tools/ci/check_session_launch_d0.py",
    "tools/ci/test_session_launch_d0.py",
    "tools/ci/native_openssh_evidence.py",
    "tools/ci/test_native_openssh_evidence.py",
    "tools/ci/release_trust.py",
    "tools/ci/test_release_trust.py",
    "tools/ci/s1_assurance.py",
    "tools/ci/test_s1_assurance.py",
    "tools/ci/performance_assurance.py",
    "tools/ci/test_performance_assurance.py",
    "tools/ci/stable_release.py",
    "tools/ci/test_stable_release.py",
    "tools/xtask/src/main.rs",
}
ENGINE_PREFIXES = (
    "corcovado/",
    "librio/",
    "librio-wasm/",
    "rio-backend/",
    "rio-fonts/",
    "rio-graphics/",
    "rio-grapheme-width/",
    "rio-notifier/",
    "rio-vt/",
    "rio-window/",
    "sugarloaf/",
    "teletypewriter/",
    "apps/automexia-terminal/src/context/",
    "automexia-extension-api/",
    "automexia-extension-runtime/",
)
EXEMPT_LABELS = {"documentation", "tests-only", "internal-maintenance"}
# Protected-path review has two modes so the rule stays visible on a repository
# that cannot satisfy it yet. "report" annotates and summarizes every
# protected-path pull request that lacks the required independent approvals but
# does not fail; "enforce" fails it. The repository variables
# AUTOMEXIA_PROTECTED_PATH_REVIEW and AUTOMEXIA_PROTECTED_PATH_MIN_APPROVALS set
# them, so switching to enforcement needs no code change.
REVIEW_MODES = ("report", "enforce")
DEFAULT_REVIEW_MODE = "report"
DEFAULT_MIN_APPROVALS = 2
MAX_MIN_APPROVALS = 10
TITLE = re.compile(
    r"^(build|chore|ci|docs|feat|fix|perf|refactor|revert|style|test)"
    r"(?:\([a-z0-9._/-]+\))?!?: .+"
)
SIGNOFF = re.compile(r"(?im)^Signed-off-by:\s*.+\s+<[^<>\s]+@[^<>\s]+>$")
DOCUMENTATION_REQUIRED_SUFFIXES = (
    ".bash",
    ".cmd",
    ".fish",
    ".json",
    ".lock",
    ".ps1",
    ".py",
    ".rs",
    ".sh",
    ".toml",
    ".wgsl",
    ".wxs",
    ".xml",
    ".yaml",
    ".yml",
    ".zsh",
)
DOCUMENTATION_REQUIRED_PREFIXES = ("assets/", "packaging/")
# A pull request that only moves dependency manifests, lockfiles or supply-chain
# records has no behavior to document. It still needs the explicit
# "internal-maintenance" label, so the exemption is a visible choice.
DEPENDENCY_MAINTENANCE_FILES = ("Cargo.toml", "Cargo.lock", "deny.toml")
DEPENDENCY_MAINTENANCE_PREFIXES = ("supply-chain/", "changes/")
MAX_REVIEW_PAYLOAD_BYTES = 4 * 1024 * 1024
MAX_REVIEW_COUNT = 10_000
REVIEW_LOGIN = re.compile(r"[A-Za-z0-9](?:[A-Za-z0-9-]{0,38})\Z")
REVIEW_COMMIT = re.compile(r"(?:[0-9A-Fa-f]{40}|[0-9A-Fa-f]{64})\Z")


def git(*args: str) -> str:
    result = subprocess.run(
        ["git", *args], check=True, text=True, stdout=subprocess.PIPE
    )
    return result.stdout


def protected_paths(changed: set[str]) -> list[str]:
    return sorted(
        path
        for path in changed
        if path in PROTECTED_EXACT_PATHS
        or any(path.startswith(prefix) for prefix in PROTECTED_PREFIXES)
    )


def review_policy(mode: str | None, minimum: str | None) -> tuple[str, int]:
    """Parse the protected-path review settings; reject anything ambiguous."""
    mode_text = (mode or "").strip().lower() or DEFAULT_REVIEW_MODE
    if mode_text not in REVIEW_MODES:
        raise ValueError(
            "AUTOMEXIA_PROTECTED_PATH_REVIEW must be one of: " + ", ".join(REVIEW_MODES)
        )
    minimum_text = (minimum or "").strip() or str(DEFAULT_MIN_APPROVALS)
    if not minimum_text.isascii() or not minimum_text.isdigit():
        raise ValueError("AUTOMEXIA_PROTECTED_PATH_MIN_APPROVALS must be a whole number")
    count = int(minimum_text)
    if not 1 <= count <= MAX_MIN_APPROVALS:
        raise ValueError(
            "AUTOMEXIA_PROTECTED_PATH_MIN_APPROVALS must be between 1 and "
            f"{MAX_MIN_APPROVALS}"
        )
    return mode_text, count


def independent_approval_logins(raw: str, author: str, head: str) -> set[str]:
    author_login = author.strip().casefold()
    head_commit = head.strip().casefold()
    if not REVIEW_COMMIT.fullmatch(head_commit):
        return set()

    approvals: set[str] = set()
    for value in raw.split(","):
        login_value, separator, commit_value = value.strip().partition("|")
        login = login_value.strip().casefold()
        commit = commit_value.strip().casefold()
        if (
            separator
            and REVIEW_LOGIN.fullmatch(login)
            and commit == head_commit
            and login != author_login
            and not login.endswith("[bot]")
        ):
            approvals.add(login)
    return approvals


def approval_records_from_review_pages(pages: object) -> str:
    if not isinstance(pages, list):
        raise ValueError("review payload must contain a list of pages")

    latest: dict[str, tuple[tuple[str, int], str, str, str, str]] = {}
    review_count = 0
    for page in pages:
        if not isinstance(page, list):
            raise ValueError("each review page must be a list")
        for review in page:
            review_count += 1
            if review_count > MAX_REVIEW_COUNT:
                raise ValueError("review payload exceeds the bounded review count")
            if not isinstance(review, dict) or not isinstance(review.get("user"), dict):
                continue
            user = review["user"]
            login = user.get("login")
            user_type = user.get("type")
            state = review.get("state")
            commit = review.get("commit_id")
            submitted_at = review.get("submitted_at")
            review_id = review.get("id")
            if not (
                isinstance(login, str)
                and REVIEW_LOGIN.fullmatch(login)
                and isinstance(user_type, str)
                and isinstance(state, str)
                and isinstance(commit, str)
                and REVIEW_COMMIT.fullmatch(commit)
                and isinstance(submitted_at, str)
                and submitted_at
                and isinstance(review_id, int)
            ):
                continue
            order = (submitted_at, review_id)
            key = login.casefold()
            current = latest.get(key)
            if current is None or order > current[0]:
                latest[key] = (order, login, user_type, state, commit)

    records = [
        f"{login}|{commit}"
        for _, login, user_type, state, commit in latest.values()
        if user_type == "User" and state == "APPROVED"
    ]
    return ",".join(sorted(records, key=str.casefold))


def approval_count_from_review_pages(pages: object, author: str, head: str) -> int:
    records = approval_records_from_review_pages(pages)
    return len(independent_approval_logins(records, author, head))


def format_approvals_from_stdin() -> int:
    payload = sys.stdin.buffer.read(MAX_REVIEW_PAYLOAD_BYTES + 1)
    if len(payload) > MAX_REVIEW_PAYLOAD_BYTES:
        print("approval review payload exceeds the byte limit", file=sys.stderr)
        return 1
    try:
        pages = json.loads(payload)
        print(approval_records_from_review_pages(pages))
    except (json.JSONDecodeError, UnicodeDecodeError, ValueError) as error:
        print(f"invalid approval review payload: {error}", file=sys.stderr)
        return 1
    return 0


def count_approvals_from_stdin(author: str, head: str) -> int:
    payload = sys.stdin.buffer.read(MAX_REVIEW_PAYLOAD_BYTES + 1)
    if len(payload) > MAX_REVIEW_PAYLOAD_BYTES:
        print("approval review payload exceeds the byte limit", file=sys.stderr)
        return 1
    try:
        pages = json.loads(payload)
        print(approval_count_from_review_pages(pages, author, head))
    except (json.JSONDecodeError, UnicodeDecodeError, ValueError) as error:
        print(f"invalid approval review payload: {error}", file=sys.stderr)
        return 1
    return 0


def is_automation_author(author: str) -> bool:
    """GitHub App accounts end in [bot]; a person's login cannot contain brackets."""
    return author.strip().casefold().endswith("[bot]")


def is_dependency_maintenance(changed: set[str]) -> bool:
    return bool(changed) and all(
        path.rsplit("/", 1)[-1] in DEPENDENCY_MAINTENANCE_FILES
        or path.startswith(DEPENDENCY_MAINTENANCE_PREFIXES)
        for path in changed
    )


def missing_documentation_for(changed: set[str]) -> list[str]:
    if any(
        path.startswith("docs/") and path.endswith(".md") for path in changed
    ):
        return []
    return sorted(
        path
        for path in changed
        if not path.startswith(("docs/", "changes/"))
        and (
            path.endswith(DOCUMENTATION_REQUIRED_SUFFIXES)
            or path.startswith(DOCUMENTATION_REQUIRED_PREFIXES)
        )
    )


def main() -> int:
    base = os.environ["BASE_SHA"]
    head = os.environ.get("HEAD_SHA", "HEAD")
    title = os.environ.get("PR_TITLE", "")
    labels = {
        label.strip() for label in os.environ.get("PR_LABELS", "").split(",") if label
    }
    author = os.environ.get("PR_AUTHOR", "")
    approvals = independent_approval_logins(
        os.environ.get("APPROVAL_LOGINS", ""),
        author,
        head,
    )
    # An automation account such as Dependabot cannot certify the Developer
    # Certificate of Origin or write a changelog fragment. Its pull requests
    # still need a Conventional Commits title and the protected-path review.
    automation = is_automation_author(author)

    failures: list[str] = []
    notices: list[str] = []
    try:
        review_mode, review_minimum = review_policy(
            os.environ.get("PROTECTED_REVIEW_MODE"),
            os.environ.get("PROTECTED_MIN_APPROVALS"),
        )
    except ValueError as error:
        failures.append(str(error))
        review_mode, review_minimum = "enforce", DEFAULT_MIN_APPROVALS
    if not TITLE.fullmatch(title):
        failures.append("PR title is not Conventional Commits compatible")

    changed = set(git("diff", "--name-only", f"{base}...{head}").splitlines())
    has_fragment = any(
        path.startswith("changes/") and path != "changes/README.md" for path in changed
    )
    if not has_fragment and not automation and not labels.intersection(EXEMPT_LABELS):
        failures.append("PR needs a changes/ fragment or an explicit exempt label")
    dependency_only = "internal-maintenance" in labels and is_dependency_maintenance(changed)
    undocumented = [] if automation or dependency_only else missing_documentation_for(changed)
    if undocumented:
        failures.append(
            "behavior/configuration/test changes require an affected docs/*.md "
            "update in the same pull request: " + ", ".join(undocumented)
        )

    messages = git(
        "log", "--no-merges", "--format=%H%x00%B%x00", f"{base}..{head}"
    ).split("\x00")
    for index in range(0, len(messages) - 1, 2):
        commit = messages[index].strip()
        body = messages[index + 1]
        if commit and not automation and not SIGNOFF.search(body):
            failures.append(f"commit {commit[:12]} lacks a valid DCO Signed-off-by line")

    protected = protected_paths(changed)
    if protected and len(approvals) < review_minimum:
        message = (
            f"protected paths require {review_minimum} distinct approving reviewers "
            f"bound to the exact head commit (found {len(approvals)}): "
            + ", ".join(protected)
        )
        if review_mode == "enforce":
            failures.append(message)
        else:
            notices.append(message)

    engine_sources = {
        path
        for path in changed
        if path.endswith(".rs")
        and any(path.startswith(prefix) for prefix in ENGINE_PREFIXES)
        and "/tests/" not in path
    }
    if engine_sources:
        diff = git("diff", "--unified=0", f"{base}...{head}", "--", "*.rs")
        changed_test_file = any(
            "/tests/" in path or path.endswith("/tests.rs") for path in changed
        )
        added_inline_test = any(
            line.startswith("+") and not line.startswith("+++") and "#[test]" in line
            for line in diff.splitlines()
        )
        if not changed_test_file and not added_inline_test:
            failures.append(
                "engine Rust changes require a focused integration test or a newly added inline test: "
                + ", ".join(sorted(engine_sources))
            )

    write_summary(
        review_mode, review_minimum, protected, len(approvals), failures, notices
    )
    for notice in notices:
        if os.environ.get("GITHUB_ACTIONS") == "true":
            print(f"::warning title=Protected-path review not satisfied::{notice}")
        else:
            print(f"NOTICE (report mode): {notice}")
    if failures:
        print("PR policy failed:", file=sys.stderr)
        for failure in failures:
            print(f"- {failure}", file=sys.stderr)
        return 1
    print("PASS: title, DCO, documentation, changelog, and protected-path review policy")
    return 0


def write_summary(
    mode: str,
    minimum: int,
    protected: list[str],
    approvals: int,
    failures: list[str],
    notices: list[str],
) -> None:
    """Append a short Markdown outcome to the job summary when GitHub provides one."""
    target = os.environ.get("GITHUB_STEP_SUMMARY")
    if not target:
        return
    lines = ["### Pull request policy", ""]
    lines.append(
        f"Protected-path review: **{mode}** mode, {minimum} independent "
        f"approval(s) required, {approvals} found on the exact head commit."
    )
    if protected:
        lines.append(f"Protected paths changed: {len(protected)}.")
    else:
        lines.append("No protected paths changed.")
    for notice in notices:
        lines.append(f"- Not blocking in report mode: {notice}")
    for failure in failures:
        lines.append(f"- Failed: {failure}")
    try:
        with open(target, "a", encoding="utf-8") as handle:
            handle.write("\n".join(lines) + "\n")
    except OSError:
        pass


if __name__ == "__main__":
    if sys.argv[1:] == ["--format-approvals"]:
        raise SystemExit(format_approvals_from_stdin())
    if len(sys.argv) == 4 and sys.argv[1] == "--count-approvals":
        raise SystemExit(count_approvals_from_stdin(sys.argv[2], sys.argv[3]))
    if sys.argv[1:]:
        print("unsupported arguments", file=sys.stderr)
        raise SystemExit(2)
    raise SystemExit(main())
