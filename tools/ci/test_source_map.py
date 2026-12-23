#!/usr/bin/env python3
"""A source file the checks name must be movable by editing the source map alone."""

from __future__ import annotations

import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path

import source_map
from source_map import (
    ROOT,
    SourceTree,
    copy_tree,
    find,
    locate,
    logical_name,
    logical_path,
    validate,
)

FOLLOWS_MOVES = sys.version_info >= (3, 12)
# Sources that several checks read, and that Rust also accepts as `<name>/mod.rs`.
TRIAL_MOVES = (
    "apps/automexia-terminal/src/automexia/quick_actions/worker.rs",
    "apps/automexia-terminal/src/context/launch_broker.rs",
    "automexia-extension-api/src/context_decode.rs",
    "rio-vt/src/crosswords/command_actions.rs",
    "tools/xtask/src/completion.rs",
)


class Fixture(unittest.TestCase):
    def setUp(self) -> None:
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()

    def write(self, name: str, text: str = "") -> None:
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")

    def record(self, *pairs: tuple[str, str]) -> None:
        lines = "".join(f'"{name}" = "{target}"\n' for name, target in pairs)
        self.write(source_map.MAP_RELATIVE, "[moved]\n" + lines)


class ResolutionTests(Fixture):
    def test_a_tree_without_a_map_resolves_every_name_to_itself(self) -> None:
        self.write("crate/src/a.rs", "a")
        tree = SourceTree.at(self.root)
        self.assertEqual(tree / "crate/src/a.rs", self.root / "crate/src/a.rs")
        self.assertEqual(locate(self.root, "crate/src/a.rs"), self.root / "crate/src/a.rs")
        self.assertEqual(logical_name(self.root, "crate/src/a.rs"), "crate/src/a.rs")
        self.assertEqual(validate(self.root), 0)

    @unittest.skipUnless(FOLLOWS_MOVES, "following a move needs Python 3.12")
    def test_a_move_is_followed_however_the_name_is_joined(self) -> None:
        self.write("shared/src/moved.rs", "moved")
        self.record(("crate/src/a.rs", "shared/src/moved.rs"))
        tree = SourceTree.at(self.root)
        for path in (
            tree / "crate/src/a.rs",
            tree / "crate" / "src" / "a.rs",
            tree / Path("crate/src/a.rs"),
            tree.joinpath("crate", "src/a.rs"),
            (tree / "crate").resolve() / "src/a.rs",
            (tree / "crate/src/other.rs").parent / "a.rs",
        ):
            self.assertEqual(path.read_text(encoding="utf-8"), "moved", path)
        # A fixture copied elsewhere has no map and keeps the checked names.
        self.assertEqual(Path("elsewhere") / "crate/src/a.rs", Path("elsewhere/crate/src/a.rs"))

    def test_listed_files_translate_back_to_the_checked_name(self) -> None:
        self.write("crate/benches/kept.rs")
        self.write("shared/benches/renamed.rs")
        self.record(("crate/benches/old.rs", "shared/benches/renamed.rs"))
        listed = self.root / "shared/benches/renamed.rs"
        self.assertEqual(logical_path(self.root, listed), self.root / "crate/benches/old.rs")
        self.assertEqual(logical_path(self.root, Path("outside.rs")), Path("outside.rs"))
        self.assertEqual(
            find(self.root, "crate/benches/*.rs"),
            ["crate/benches/kept.rs", "crate/benches/old.rs"],
        )
        self.assertEqual(find(self.root, "shared/benches/*.rs"), [])

    def test_a_copied_source_directory_uses_the_checked_names(self) -> None:
        self.write("crate/src/renamed.rs", "moved")
        self.record(("crate/src/nested/old.rs", "crate/src/renamed.rs"))
        destination = self.root / "copy"
        copy_tree(self.root, "crate", destination)
        self.assertEqual((destination / "crate/src/nested/old.rs").read_text(encoding="utf-8"), "moved")
        self.assertFalse((destination / "crate/src/renamed.rs").exists())

    @unittest.skipUnless(FOLLOWS_MOVES, "a recorded move needs Python 3.12")
    def test_mistakes_in_the_map_are_rejected(self) -> None:
        self.write("kept.rs")
        self.write("new.rs")
        cases = (
            ([("kept.rs", "new.rs")], "stale or ambiguous"),
            ([("old.rs", "missing.rs")], "no file at the new path"),
            ([("old.rs", "old.rs")], "maps to itself"),
            ([("../old.rs", "new.rs")], "relative, with forward slashes"),
            ([("old.rs", "new.rs"), ("older.rs", "new.rs")], "both"),
            ([("older.rs", "old.rs"), ("old.rs", "new.rs")], "has moved again"),
        )
        for number, (pairs, message) in enumerate(cases):
            with self.subTest(message=message):
                # A different size each time, so the cached read is never reused.
                self.record(*pairs)
                path = self.root / source_map.MAP_RELATIVE
                path.write_text(path.read_text(encoding="utf-8") + "#" * number, encoding="utf-8")
                with self.assertRaisesRegex(ValueError, message):
                    validate(self.root)
        self.write(source_map.MAP_RELATIVE, "[renamed]\n")
        with self.assertRaisesRegex(ValueError, "unknown table renamed"):
            validate(self.root)


class ScriptTests(unittest.TestCase):
    def test_scripts_that_name_source_files_take_their_root_from_the_map(self) -> None:
        own_root = re.compile(r"^(?:ROOT|REPO\w*) = (?:pathlib\.)?(?:Path\(__file__\)|HERE\b)", re.M)
        names_source = re.compile(r"""\.rs["']""")
        offenders = []
        for directory in ("tools/ci", "tools/renderer-benchmarks/application"):
            for path in sorted((ROOT / directory).glob("*.py")):
                text = path.read_text(encoding="utf-8")
                if path.name.startswith("test_") or path.name == "source_map.py":
                    continue
                if own_root.search(text) and names_source.search(text) and "source_map" not in text:
                    offenders.append(path.relative_to(ROOT).as_posix())
        self.assertEqual(offenders, [], "use source_map.SourceTree so a moved file is followed")


@unittest.skipUnless(FOLLOWS_MOVES, "a recorded move needs Python 3.12")
class TrialMoveTests(Fixture):
    """Move real, referenced sources and change nothing but the map."""

    def copy_repository(self) -> list[str]:
        """Copy the checkout and return the names that git does not track in it."""
        def listed(*selection: str) -> list[str]:
            output = subprocess.run(
                ["git", "ls-files", "-z", *selection],
                cwd=ROOT, check=True, capture_output=True, timeout=120,
            ).stdout.decode("utf-8")
            return [name for name in output.split("\0") if name]

        untracked = listed("--others", "--exclude-standard")
        for name in listed("--cached") + untracked:
            source = ROOT / name
            # The screenshot references are large and no structural check reads them.
            if name.startswith("tests/fixtures/visual-baselines/images/") or not source.is_file():
                continue
            target = self.root / name
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source, target)
        return untracked

    def validate_copy(self) -> subprocess.CompletedProcess:
        return subprocess.run(
            [sys.executable, str(self.root / "tools/ci/validate_repository.py")],
            cwd=self.root, capture_output=True, text=True, timeout=600,
        )

    def test_repository_checks_follow_five_moved_files(self) -> None:
        untracked = self.copy_repository()
        map_path = self.root / source_map.MAP_RELATIVE
        entries = tomllib.loads(map_path.read_text(encoding="utf-8")).get("moved", {})
        for name in TRIAL_MOVES:
            current = self.root / entries.get(name, name)
            moved = current.with_suffix("") / "mod.rs"
            moved.parent.mkdir(parents=True, exist_ok=True)
            current.rename(moved)
            entries[name] = moved.relative_to(self.root).as_posix()
        for command in (["git", "init", "--quiet"], ["git", "add", "--all"]):
            subprocess.run(command, cwd=self.root, check=True, capture_output=True, timeout=120)
        if untracked:
            # A download or a build leftover stays untracked, as in the checkout.
            subprocess.run(
                ["git", "rm", "--cached", "--quiet", "--ignore-unmatch",
                 "--pathspec-from-file=-", "--pathspec-file-nul"],
                input="\0".join(f":(literal){name}" for name in untracked).encode("utf-8"),
                cwd=self.root, check=True, capture_output=True, timeout=120,
            )

        unrecorded = self.validate_copy()
        self.assertNotEqual(unrecorded.returncode, 0, "the moved files are not checked at all")

        self.record(*entries.items())
        recorded = self.validate_copy()
        self.assertEqual(recorded.returncode, 0, recorded.stdout[-2000:] + recorded.stderr[-4000:])
        self.assertIn(f"recorded source moves={len(entries)}", recorded.stdout)


if __name__ == "__main__":
    unittest.main()
