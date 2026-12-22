"""A throwaway repository for the release train tests.

It holds copies of the real version-bearing files, the real release notes template and the
real changelog, so a check that passes here passes on the shapes the weekly release uses.
The next version and its date are derived from the checkout, so the tests stay valid after
every real release. Nothing here is a test; the test modules import it.
"""

from __future__ import annotations

import datetime
import shutil
import tempfile
import unittest
from pathlib import Path

import release_identity as identity
import release_notes
import version_bump as bump

REPOSITORY_ROOT = Path(__file__).resolve().parents[2]
HEAD = "9f3c2a1b7d5e4f60a8b9c0d1e2f3a4b5c6d7e8f9"
FRAGMENTS = {
    "add-tab-strip.md": "Added\n\n- Add the tab strip. It scrolls.\n",
    "fix-resize.md": "Fixed\n\n- Fix the resize crash. Panes no longer vanish.\n",
    "harden-imports.md": "Security\n\n- Reject hostile paths in imports. Nothing outside the folder is read.\n",
}
TAGS = ["0.0.1_alpha", "v0.0.2-alpha", "v0.0.3-alpha", "v0.0.4-alpha", "v0.0.5-alpha", "v0.0.6-alpha"]


def next_release() -> tuple[str, str, str]:
    """The next alpha, its Sunday after the newest recorded release, and the tag of the previous one."""
    tree = bump.Tree(REPOSITORY_ROOT)
    major, minor, patch = (int(part) for part in identity.native_version(bump.Workspace(tree).version).split("."))
    _, releases = bump.metainfo_releases(tree)
    newest = datetime.date.fromisoformat(releases[0].get("date"))
    return (f"{major}.{minor}.{patch + 1}-alpha", (newest + datetime.timedelta(days=7)).isoformat(),
            identity.release_tag(bump.Workspace(tree).version))


NEW, DATE, PREVIOUS_TAG = next_release()
AFTER = f"{NEW.split('.')[0]}.{NEW.split('.')[1]}.{int(NEW.split('.')[2].split('-')[0]) + 1}-alpha"
OLD_TAGS = list(dict.fromkeys([*TAGS, PREVIOUS_TAG]))


def copy_files(destination: Path) -> None:
    tree = bump.Tree(REPOSITORY_ROOT)
    packaging = [path.relative_to(REPOSITORY_ROOT).as_posix()
                 for path in (REPOSITORY_ROOT / bump.METAINFO_DIRECTORY).iterdir()
                 if path.name.endswith(bump.METAINFO_SUFFIX) or path.name == "changelog.Debian"]
    notes = [path.relative_to(REPOSITORY_ROOT).as_posix()
             for path in (REPOSITORY_ROOT / release_notes.NOTES_DIRECTORY).glob("*.md")]
    for relative in [*tree.manifests, *tree.locks, *packaging, *bump.VERSION_FREE_DOCUMENTS, *notes, "CHANGELOG.md"]:
        target = destination / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(REPOSITORY_ROOT / relative, target)


def write_fragments(root: Path, fragments: dict[str, str]) -> None:
    folder = root / "changes"
    folder.mkdir(exist_ok=True)
    for name, text in fragments.items():
        (folder / name).write_text(text, encoding="utf-8", newline="\n")


def make_base(test: unittest.TestCase, fragments: dict[str, str] | None = None) -> Path:
    """The repository as the default branch has it on the Friday cut."""
    directory = tempfile.TemporaryDirectory()
    test.addCleanup(directory.cleanup)
    root = Path(directory.name) / "repo"
    root.mkdir()
    copy_files(root)
    write_fragments(root, FRAGMENTS if fragments is None else fragments)
    return root


def make_plan(version: str = NEW, date: str = DATE, head: str = HEAD, previous_tag: str | None = None) -> dict:
    previous = PREVIOUS_TAG if previous_tag is None else previous_tag
    return {"schema": 1, "kind": "plan", "decision": "prepare", "version": version, "release_date": date,
            "head": head, "facts": {"previous_release": {"version": previous.removeprefix("v"), "tag": previous,
                                                         "published_at": "2026-12-21T10:37:00Z"}}}


def apply_files(files: dict[str, str], deletions: tuple[str, ...] | list[str], root: Path) -> None:
    for relative, text in files.items():
        target = root / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(text.encode("utf-8"))
    for relative in deletions:
        (root / relative).unlink()


def copy_tree(source: Path, test: unittest.TestCase) -> Path:
    directory = tempfile.TemporaryDirectory()
    test.addCleanup(directory.cleanup)
    destination = Path(directory.name) / "repo"
    shutil.copytree(source, destination)
    return destination


def listing(root: Path) -> dict[str, bytes]:
    return {path.relative_to(root).as_posix(): path.read_bytes()
            for path in sorted(root.rglob("*")) if path.is_file() and ".git" not in path.relative_to(root).parts}


class DirectorySource:
    """The pull request as two directories: the commit the branch was cut from and the branch head."""

    def __init__(self, base: Path, head: Path, tags: list[str] | None = None) -> None:
        self.base, self.head, self._tags = base, head, list(OLD_TAGS if tags is None else tags)

    def changed(self) -> list[tuple[str, str]]:
        before, after = listing(self.base), listing(self.head)
        found = [("A", path) for path in after if path not in before]
        found += [("D", path) for path in before if path not in after]
        found += [("M", path) for path in after if path in before and after[path] != before[path]]
        return sorted(found, key=lambda item: item[1])

    def head_text(self, path: str) -> str | None:
        target = self.head / path
        return target.read_text(encoding="utf-8") if target.is_file() else None

    def tags(self) -> list[str]:
        return list(self._tags)
