#!/usr/bin/env python3
"""Tests for the shared workspace lint opt-in check."""

from __future__ import annotations

import tempfile
import unittest
from pathlib import Path

import check_workspace_lints as lints


def make(root: Path, members: dict[str, str], workspace_lints: str = "[workspace.lints.clippy]\ndbg_macro = \"deny\"\n") -> None:
    names = ", ".join(f'"{name}"' for name in members)
    (root / "Cargo.toml").write_text(f"[workspace]\nmembers = [{names}]\n{workspace_lints}", encoding="utf-8")
    for name, extra in members.items():
        directory = root / name
        directory.mkdir(parents=True, exist_ok=True)
        (directory / "Cargo.toml").write_text(
            f'[package]\nname = "{Path(name).name}"\nversion = "0.1.0"\n{extra}', encoding="utf-8"
        )


OPTED_IN = "\n[lints]\nworkspace = true\n"


class WorkspaceLintTests(unittest.TestCase):
    def run_check(self, members: dict[str, str], **kwargs) -> int:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            make(root, members, **kwargs)
            return lints.validate(root)

    def test_members_that_opt_in_pass(self) -> None:
        self.assertEqual(self.run_check({"a": OPTED_IN, "tools/b": OPTED_IN}), 2)

    def test_a_member_without_the_table_fails_and_is_named(self) -> None:
        with self.assertRaisesRegex(ValueError, "a, c"):
            self.run_check({"a": "", "b": OPTED_IN, "c": "\n[lints]\nworkspace = false\n"})

    def test_a_member_with_its_own_lints_instead_of_the_shared_table_fails(self) -> None:
        own = '\n[lints.rust]\nunsafe_code = "forbid"\n'
        with self.assertRaisesRegex(ValueError, "do not opt in"):
            self.run_check({"a": own})

    def test_vendored_crates_are_exempt(self) -> None:
        self.assertEqual(self.run_check({"a": OPTED_IN, "third-party/x": ""}), 1)

    def test_an_empty_workspace_table_fails(self) -> None:
        with self.assertRaisesRegex(ValueError, "workspace.lints"):
            self.run_check({"a": OPTED_IN}, workspace_lints="")

    def test_the_repository_opts_in(self) -> None:
        self.assertGreater(lints.validate(lints.ROOT), 0)


if __name__ == "__main__":
    unittest.main()
