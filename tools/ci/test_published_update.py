#!/usr/bin/env python3
"""Which releases and which package the published update check fetches."""
from __future__ import annotations

from types import SimpleNamespace
import unittest

import published_update
import release_downloads

SLOT = "Linux x64 tarball"


def release(version: str, *, draft: bool = False, without: str | None = None) -> dict:
    names = [*published_update.SIGNED_FILES, *release_downloads.package_names(version).values()]
    return {
        "tag_name": "v" + version,
        "draft": draft,
        "assets": [{"name": name} for name in names if name != without],
    }


class PublishedUpdateTests(unittest.TestCase):
    def test_every_system_the_updater_supports_has_its_package(self):
        names = release_downloads.package_names("1.2.3")
        expected = {
            ("Linux", "x86_64"): "automexia-1.2.3-linux-x64-portable.tar.gz",
            ("Linux", "aarch64"): "automexia-1.2.3-linux-arm64-portable.tar.gz",
            ("Windows", "AMD64"): "automexia-1.2.3-windows-x64-portable.zip",
            ("Windows", "ARM64"): "automexia-1.2.3-windows-arm64-portable.zip",
            ("Darwin", "arm64"): "automexia-1.2.3-macos-apple-silicon-and-intel.dmg",
        }
        for (system, machine), package in expected.items():
            with self.subTest(system=system, machine=machine):
                self.assertEqual(names[published_update.package_slot(system, machine)], package)
        with self.assertRaises(ValueError):
            published_update.package_slot("FreeBSD", "amd64")

    def test_the_two_newest_complete_releases_are_chosen(self):
        package = release_downloads.package_names("1.4.0")[SLOT]
        listing = [
            release("1.2.0-alpha"),
            release("1.5.0", draft=True),
            release("1.4.0", without=package),
            release("1.3.0-alpha"),
            release("1.1.0"),
            {"tag_name": "nightly", "draft": False, "assets": []},
        ]
        chosen = published_update.newest_two(listing, SLOT)
        self.assertEqual([tag for tag, _ in chosen], ["v1.3.0-alpha", "v1.2.0-alpha"])
        self.assertEqual(chosen[0][1], "automexia-1.3.0-alpha-linux-x64-portable.tar.gz")

    def test_one_release_is_not_enough(self):
        with self.assertRaises(ValueError):
            published_update.newest_two([release("1.0.0")], SLOT)

    def test_an_unchanged_updater_is_the_only_reason_to_skip(self):
        def git(difference):
            return lambda command, **_: SimpleNamespace(
                returncode=difference if command[1] == "diff" else 0, stdout="")

        self.assertFalse(published_update.updater_changed("a" * 40, git(0)))
        self.assertTrue(published_update.updater_changed("a" * 40, git(1)))
        # A commit that cannot be compared, and a new branch, both run the check.
        self.assertTrue(published_update.updater_changed("a" * 40, git(128)))
        self.assertTrue(published_update.updater_changed("0" * 40, git(0)))
        self.assertTrue(published_update.updater_changed("", git(0)))

    def test_only_a_shallow_checkout_is_fetched_shallow(self):
        def fetches(*, present: bool, shallow: bool) -> list[list[str]]:
            made = []

            def run(command, **_):
                if command[1] == "fetch":
                    made.append(command)
                return SimpleNamespace(
                    returncode=0 if present or command[1] != "cat-file" else 1,
                    stdout="true\n" if shallow else "false\n")

            published_update.updater_changed("a" * 40, run)
            return made

        self.assertEqual(fetches(present=True, shallow=True), [])
        self.assertIn("--depth=1", fetches(present=False, shallow=True)[0])
        self.assertNotIn("--depth=1", fetches(present=False, shallow=False)[0])


if __name__ == "__main__":
    unittest.main()
