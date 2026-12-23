#!/usr/bin/env python3
"""Every live reference to the source repository names its current identity.

The source repository was renamed when it became public. GitHub redirects the
former name for now, but release authorization compares names exactly, so a
stale pin silently blocks a release channel, and a stale link breaks as soon as
anything else takes the former name. ``repository_protection.EXPECTED_REPOSITORY``
is the canonical identity: these tests keep every other pin in step with it and
reject the former owner-qualified name outside dated historical records.
"""

from __future__ import annotations

from pathlib import Path
import re
import subprocess
import tempfile
import tomllib
import unittest

import first_alpha_publish
import public_distribution
import release_trust
import repository_protection
from source_map import SourceTree


ROOT = SourceTree.at(Path(__file__).resolve().parents[2])
CANONICAL = repository_protection.EXPECTED_REPOSITORY
CANONICAL_URL = f"https://github.com/{CANONICAL}"
# Built from parts so this file does not match its own scan.
RETIRED = "AmjedAllaya/" + "automexia-terminal"
# Accepted ADRs and dated research audits keep their historical wording, and a
# link to a past workflow run is evidence that GitHub still resolves.
HISTORICAL_PREFIXES = ("docs/adr/", "docs/research/")
HISTORICAL_LINK = re.compile(r"/actions/runs/[0-9]+")
MAX_SCANNED_BYTES = 4 * 1024 * 1024


def retired_references(path: str, text: str) -> list[str]:
    """Return ``path:line`` for each live line that names the retired repository."""
    if path.startswith(HISTORICAL_PREFIXES):
        return []
    found = []
    for number, line in enumerate(text.splitlines(), start=1):
        if RETIRED in line and not HISTORICAL_LINK.search(line):
            found.append(f"{path}:{number}")
    return found


def tracked_files() -> list[str] | None:
    try:
        result = subprocess.run(
            ["git", "-C", str(ROOT), "ls-files", "-z"],
            capture_output=True, check=False, timeout=60,
        )
    except (OSError, subprocess.TimeoutExpired):
        return None
    if result.returncode != 0:
        return None
    return [name for name in result.stdout.decode("utf-8", "replace").split("\0") if name]


def read_text(path: Path) -> str | None:
    try:
        if not path.is_file() or path.is_symlink() or path.stat().st_size > MAX_SCANNED_BYTES:
            return None
        raw = path.read_bytes()
    except OSError:
        return None
    if b"\0" in raw:
        return None
    return raw.decode("utf-8", "replace")


class PinnedIdentityTests(unittest.TestCase):
    def test_release_tools_pin_the_canonical_repository(self) -> None:
        self.assertEqual(public_distribution.SOURCE_REPOSITORY, CANONICAL)
        self.assertEqual(first_alpha_publish.REPOSITORY, CANONICAL)
        self.assertEqual(release_trust.load_policy()["repository"], CANONICAL)

    def test_package_metadata_links_the_canonical_repository(self) -> None:
        with (ROOT / "Cargo.toml").open("rb") as handle:
            package = tomllib.load(handle)["workspace"]["package"]
        self.assertEqual(package["repository"], CANONICAL_URL)
        self.assertEqual(package["homepage"], CANONICAL_URL)
        self.assertEqual(package["documentation"], f"{CANONICAL_URL}/tree/main/docs")

    def test_user_facing_links_name_the_canonical_repository(self) -> None:
        documentation = f"{CANONICAL_URL}/tree/main/docs"
        for path in (
            "rio-backend/src/config/defaults.rs",
            "apps/automexia-terminal/src/screen/mod.rs",
        ):
            with self.subTest(path=path):
                self.assertIn(documentation, (ROOT / path).read_text(encoding="utf-8"))
        advisory = f"{CANONICAL_URL}/security/advisories/new"
        for path in (".github/ISSUE_TEMPLATE/config.yml", "SECURITY.md"):
            with self.subTest(path=path):
                self.assertIn(advisory, (ROOT / path).read_text(encoding="utf-8"))

    def test_the_retired_name_is_not_the_canonical_name(self) -> None:
        self.assertNotEqual(RETIRED, CANONICAL)
        self.assertFalse(CANONICAL_URL.startswith(f"https://github.com/{RETIRED}"))


class RetiredNameScanTests(unittest.TestCase):
    def test_no_live_file_names_the_retired_repository(self) -> None:
        names = tracked_files()
        if names is None:
            self.skipTest("git is not available to list tracked files")
        self.assertGreater(len(names), 100, "the tracked file list is implausibly small")
        stale = []
        for name in names:
            text = read_text(ROOT / name)
            if text is not None and RETIRED in text:
                stale.extend(retired_references(name, text))
        self.assertEqual(stale, [], "rename these references to " + CANONICAL)

    def test_scan_flags_live_lines_and_keeps_historical_records(self) -> None:
        live = f"see https://github.com/{RETIRED}/tree/main/docs\nunrelated\n"
        self.assertEqual(retired_references("docs/GUIDE.md", live), ["docs/GUIDE.md:1"])
        self.assertEqual(
            retired_references("tools/ci/tool.py", f'NAME = "{RETIRED}"\n'),
            ["tools/ci/tool.py:1"],
        )
        run = f"[1](https://github.com/{RETIRED}/actions/runs/123)\n"
        self.assertEqual(retired_references("docs/GUIDE.md", run), [])
        self.assertEqual(retired_references("docs/adr/0001-example.md", live), [])
        self.assertEqual(retired_references("docs/research/audit.md", live), [])
        # A release tag link is a live link, not run evidence.
        tag = f"https://github.com/{RETIRED}/releases/tag/v1.2.3\n"
        self.assertEqual(retired_references("README.md", tag), ["README.md:1"])
        # The package name alone is not the repository name.
        self.assertEqual(retired_references("Cargo.toml", 'name = "automexia-terminal"\n'), [])
        self.assertEqual(retired_references("docs/GUIDE.md", f"{CANONICAL}\n"), [])

    def test_binary_and_missing_files_are_skipped(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            binary = Path(temporary) / "image.bin"
            binary.write_bytes(b"\0" + RETIRED.encode())
            self.assertIsNone(read_text(binary))
            self.assertIsNone(read_text(Path(temporary) / "missing.txt"))
            text = Path(temporary) / "note.txt"
            text.write_text(RETIRED, encoding="utf-8")
            self.assertEqual(read_text(text), RETIRED)


if __name__ == "__main__":
    unittest.main()
