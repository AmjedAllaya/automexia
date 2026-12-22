#!/usr/bin/env python3
"""Gate for a release train pull request.

A pull request from `train/<version>` may change only what the release preparation
writes, and each file must equal what the repository's own generators produce from
the commit the branch was cut from: the version bump (manifests, lockfiles, the
Debian changelog and the AppStream release list), the assembled changelog, the
fragments it consumed, and the release notes of this version. A workflow, a tool,
packaging implementation or shell integration file can never ride along, so a
reviewer who approves the train approves only the release. Edits a reviewer makes
to the notes highlights, and the matching Debian changelog bullets, are the one
deliberate difference from a fresh preparation.

The gate runs from a trusted checkout of the default branch and reads the pull
request only as git objects, so a pull request cannot change the gate that judges it.
It reports every problem, not only the first.
"""

from __future__ import annotations

import argparse
import contextlib
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
from collections.abc import Iterator
from pathlib import Path
from typing import Protocol

import changelog_assemble as changelog
import release_notes
import release_train
import version_bump
from release_downloads import notes_path
from release_identity import assert_newer, split_version

BRANCH_PREFIX = release_train.TRAIN_BRANCH_PREFIX
MAX_FILE_BYTES = 8 * 1024 * 1024
MAX_PATHS = 6000
GIT_TIMEOUT_SECONDS = 120
SHA_SHAPE = release_train.SHA_SHAPE
BULLET = re.compile(r"(?m)^  \* (?P<text>.+)$")
FRAGMENTS = changelog.FRAGMENTS
STATUS_WORDS = {"A": "added", "M": "modified", "D": "deleted", "T": "retyped", "C": "copied", "R": "renamed"}
MAX_PROBLEMS_SHOWN = 50


class Source(Protocol):
    """The pull request as the gate sees it: which paths changed and what the head holds."""

    def changed(self) -> list[tuple[str, str]]: ...
    def head_text(self, path: str) -> str | None: ...
    def tags(self) -> list[str]: ...


class GitSource:
    """`Source` over a checkout whose object store holds the base and head commits."""

    def __init__(self, root: Path, base: str, head: str) -> None:
        for value in (base, head):
            if SHA_SHAPE.fullmatch(value) is None:
                raise release_train.TrainError("base and head must be full 40-character commit hashes")
        self.root = root
        self.head = head
        self.origin = self._git("merge-base", base, head).decode("ascii", "replace").strip()
        if SHA_SHAPE.fullmatch(self.origin) is None:
            raise release_train.TrainError("the branch shares no history with the base")

    def _git(self, *args: str) -> bytes:
        try:
            done = subprocess.run(["git", "-C", str(self.root), *args], capture_output=True,
                                  timeout=GIT_TIMEOUT_SECONDS, check=False)
        except (OSError, subprocess.SubprocessError) as error:
            raise release_train.TrainError(f"git could not run: {release_train.clean(error, 100)}") from None
        if done.returncode != 0:
            detail = release_train.clean(done.stderr.decode("utf-8", "replace"), 150)
            raise release_train.TrainError(f"git {args[0]} failed: {detail}")
        if len(done.stdout) > 4 * MAX_FILE_BYTES:
            raise release_train.TrainError(f"git {args[0]} printed too much")
        return done.stdout

    def changed(self) -> list[tuple[str, str]]:
        raw = self._git("diff", "--name-status", "-z", "--no-renames", "--no-ext-diff", "--no-textconv",
                        self.origin, self.head).decode("utf-8", "replace")
        parts = raw.split("\0")
        if parts and parts[-1] == "":
            parts.pop()
        if len(parts) % 2 or len(parts) // 2 > MAX_PATHS:
            raise release_train.TrainError("the list of changed files is malformed or too long")
        return [(parts[index], parts[index + 1]) for index in range(0, len(parts), 2)]

    def head_text(self, path: str) -> str | None:
        try:
            text = self._git("show", f"{self.head}:{path}")
        except release_train.TrainError:
            return None
        if len(text) > MAX_FILE_BYTES:
            return None
        try:
            return text.decode("utf-8")
        except UnicodeDecodeError:
            return None

    def tags(self) -> list[str]:
        return version_bump.published_tags(self.root, [], True)

    @contextlib.contextmanager
    def base_checkout(self) -> Iterator[Path]:
        """A temporary checkout of the commit the branch was cut from, removed afterwards."""
        parent = Path(tempfile.mkdtemp(prefix="train-gate-"))
        target = parent / "base"
        try:
            self._git("worktree", "add", "--detach", "--force", str(target), self.origin)
            yield target
        finally:
            with contextlib.suppress(release_train.TrainError):
                self._git("worktree", "remove", "--force", str(target))
            shutil.rmtree(parent, ignore_errors=True)
            with contextlib.suppress(release_train.TrainError):
                self._git("worktree", "prune")


def status_word(status: str) -> str:
    return STATUS_WORDS.get(status, "changed")


def workspace_version(text: str | None) -> str:
    if text is None:
        raise ValueError("Cargo.toml is missing from the branch")
    try:
        value = tomllib.loads(text)["workspace"]["package"]["version"]
    except (tomllib.TOMLDecodeError, KeyError, TypeError):
        raise ValueError("Cargo.toml has no [workspace.package] version") from None
    if not isinstance(value, str):
        raise ValueError("Cargo.toml has no [workspace.package] version")
    split_version(value)
    return value


def classify(path: str, status: str, version: str, debian: str, metainfo: str | None, is_manifest: bool) -> str | None:
    """Why this changed path may not be in a release pull request, or None when it may."""
    if path == notes_path(version):
        return None if status == "A" else f"{path} must be added, not {status_word(status)}"
    if path == "CHANGELOG.md" or path == debian or path == metainfo or is_manifest:
        return None if status == "M" else f"{path} must be modified, not {status_word(status)}"
    if path.startswith(FRAGMENTS + "/") and path.count("/") == 1:
        return None if status == "D" else f"{path} may only be deleted; the release consumes fragments and adds none"
    return (f"{release_train.clean(path, 120)} may not change in a release pull request "
            "(only versions, the changelog, consumed fragments and this version's notes may)")


def check(root: Path, source: Source, branch: str) -> list[str]:
    """Every reason this pull request cannot be a release train pull request; empty when it can.

    `root` is a checkout of the commit the branch was cut from.
    """
    if not branch.startswith(BRANCH_PREFIX):
        return [f"the branch must start with {BRANCH_PREFIX}"]
    version = branch[len(BRANCH_PREFIX):]
    try:
        split_version(version)
    except ValueError:
        return [f"the branch suffix {release_train.clean(version, 40)!r} is not a release version such as 1.4.9-alpha"]

    problems: list[str] = []
    changed = source.changed()
    statuses = {path: status for status, path in changed}
    if len(statuses) != len(changed):
        problems.append("the same path is listed twice in the change")
    try:
        head_version = workspace_version(source.head_text("Cargo.toml"))
        if head_version != version:
            problems.append(f"the branch names {version} but Cargo.toml says {head_version}")
    except ValueError as error:
        problems.append(str(error))
    tags = source.tags()
    try:
        assert_newer(version, tags)
    except ValueError as error:
        problems.append(str(error))

    tree = version_bump.Tree(root)
    debian = version_bump.CHANGELOG
    try:
        metainfo: str | None = tree.metainfo()
    except version_bump.VersionError as error:
        problems.append(str(error))
        metainfo = None
    manifests = set(tree.manifests) | set(tree.locks)
    for path, status in sorted(statuses.items()):
        reason = classify(path, status, version, debian, metainfo, path in manifests)
        if reason:
            problems.append(reason)

    notes_file = notes_path(version)
    head_notes = source.head_text(notes_file)
    if head_notes is None:
        problems.append(f"{notes_file} is missing")
    else:
        problems.extend(f"{notes_file}: {item}" for item in release_notes.check_text(head_notes, version, allow_draft=True))

    date = bullets = None
    if metainfo is not None:
        try:
            releases = version_bump.metainfo_releases(version_bump.Tree(root, {metainfo: source.head_text(metainfo) or ""}))[1]
            date = version_bump.parse_date(releases[0].get("date", ""), "the newest AppStream release date")
        except (version_bump.VersionError, IndexError) as error:
            problems.append(f"could not read the release date from {metainfo}: {release_train.clean(error, 100)}")
        try:
            base_debian = tree.read(debian)
        except version_bump.VersionError as error:
            problems.append(str(error))
            base_debian = ""
        head_debian = source.head_text(debian)
        if head_debian is None or not head_debian.endswith(base_debian) or head_debian == base_debian:
            problems.append(f"{debian} must change only by one new entry at its top")
        else:
            bullets = [match["text"] for match in BULLET.finditer(head_debian[: len(head_debian) - len(base_debian)])]
            if not bullets:
                problems.append(f"the new {debian} entry has no bullet")
    if date is not None and bullets:
        problems.extend(version_problems(tree, source, statuses, version, date, bullets, tags, debian, metainfo, manifests))
    if date is not None:
        problems.extend(changelog_problems(root, source, statuses, version, date))
    return problems


def version_problems(tree: version_bump.Tree, source: Source, statuses: dict[str, str], version: str, date,
                     bullets: list[str], tags: list[str], debian: str, metainfo: str | None,
                     manifests: set[str]) -> list[str]:
    problems: list[str] = []
    try:
        expected = version_bump.plan(tree, version, date, bullets, tags)
    except (version_bump.VersionError, ValueError) as error:
        return [f"the version files do not match a version bump: {release_train.clean(error, 200)}"]
    changed = {path for path in statuses if path in manifests or path in (debian, metainfo)}
    for path in sorted(changed - set(expected)):
        problems.append(f"{path} changed but the version bump does not change it")
    for path in sorted(set(expected) - changed):
        problems.append(f"{path} must change with the version bump but does not")
    for path in sorted(changed & set(expected)):
        if source.head_text(path) != expected[path]:
            problems.append(f"{path} differs from what the version bump writes")
    return problems


def changelog_problems(root: Path, source: Source, statuses: dict[str, str], version: str, date) -> list[str]:
    fragments, load_problems, load_warnings = changelog.load_fragments(root)
    scanned = changelog.scan(fragments, load_problems, load_warnings)
    if scanned.problems or scanned.warnings:
        return ["the fragments of the commit the branch was cut from are malformed: "
                + release_train.clean((scanned.problems + scanned.warnings)[0], 150)]
    try:
        assembled = changelog.assemble(changelog.read_changelog(root), scanned, version, date.isoformat())
    except (changelog.ChangelogError, OSError) as error:
        return [f"the changelog cannot be assembled: {release_train.clean(error, 150)}"]
    problems: list[str] = []
    if source.head_text("CHANGELOG.md") != assembled.text:
        problems.append("CHANGELOG.md differs from the changelog the assembler writes from the consumed fragments")
    deleted = {path for path, status in statuses.items() if status == "D"}
    expected = set(assembled.consumed)
    for label, names in (("should be consumed but is not deleted", sorted(expected - deleted)),
                         ("is deleted but is not a consumed fragment", sorted(deleted - expected))):
        if names:
            more = f" (and {len(names) - 1} more)" if len(names) > 1 else ""
            problems.append(f"{release_train.clean(names[0], 100)} {label}{more}")
    return problems


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--root", type=Path, default=Path("."), help="a checkout holding the base and head commits")
    parser.add_argument("--base", required=True, help="the pull request's base commit")
    parser.add_argument("--head", required=True, help="the pull request's head commit")
    parser.add_argument("--branch", required=True, help="the pull request's head branch, train/<version>")
    args = parser.parse_args(argv)
    changelog.use_utf8_output()
    try:
        source = GitSource(args.root, args.base, args.head)
        with source.base_checkout() as base_root:
            problems = check(base_root, source, args.branch)
    except (release_train.TrainError, version_bump.VersionError) as error:
        print(f"train_gate: error: {error}", file=sys.stderr)
        return 2
    if problems:
        print("The release train gate found problems:", file=sys.stderr)
        for item in problems[:MAX_PROBLEMS_SHOWN]:
            print(f"- {item}", file=sys.stderr)
        if len(problems) > MAX_PROBLEMS_SHOWN:
            print(f"- and {len(problems) - MAX_PROBLEMS_SHOWN} more", file=sys.stderr)
        return 1
    print(f"The release train pull request for {args.branch.removeprefix(BRANCH_PREFIX)} changes only what the "
          "release preparation writes.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
