#!/usr/bin/env python3
"""The signed update information is exact, bounded and built from the notes."""
from __future__ import annotations

import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest

import release_notes
import update_info

ROOT = Path(__file__).resolve().parents[2]
NOTES_DIRECTORY = ROOT / release_notes.NOTES_DIRECTORY
COMMIT = "a" * 40
SAMPLE = """# Automexia Terminal 1.2.3

A small [release](https://example.invalid/x) of
two lines.

**New themes.** Adds `obsidian` and
**bold** text.

**Fixes.** One fix.

Housekeeping about older releases stays out.

## Choose your download

**Not a change.** Below the first section.
"""
GENERATED = f"""# Automexia Terminal 1.2.3

{release_notes.FORMAT_MARKER}

An alpha for
testing.

## Highlights

- Adds `obsidian` [themes](https://example.invalid/t).
- Fixes one crash.

## Changes by category

- Not a highlight.
"""


def build(notes: str = SAMPLE, **overrides) -> bytes:
    arguments = {"version": "1.2.3", "commit": COMMIT, "notes": notes, "linux_glibc": "2.35", "macos": "11.0"}
    arguments.update(overrides)
    return update_info.build(**arguments)


class NotesTests(unittest.TestCase):
    def test_changes_and_summary_become_plain_text(self):
        notes = update_info.parse_notes(SAMPLE, "1.2.3")
        self.assertEqual(notes["summary"], "A small release of two lines.")
        self.assertEqual(notes["sections"], [
            {"title": "New themes", "text": "Adds obsidian and bold text."},
            {"title": "Fixes", "text": "One fix."},
        ])

    def test_windows_line_endings_give_the_same_result(self):
        self.assertEqual(update_info.parse_notes(SAMPLE.replace("\n", "\r\n"), "1.2.3"),
                         update_info.parse_notes(SAMPLE, "1.2.3"))

    def test_every_published_notes_file_parses(self):
        files = [path for path in NOTES_DIRECTORY.glob("*.md") if path.name != release_notes.TEMPLATE]
        self.assertGreater(len(files), 0)
        for path in files:
            with self.subTest(path=path.name):
                text, version = path.read_text(encoding="utf-8"), path.name.removesuffix(".md")
                notes = update_info.parse_notes(text, version, strict_title=False)
                self.assertGreater(len(notes["sections"]), 0)
                self.assertNotIn("](", json.dumps(notes))
                update_info.validate(build(text, version=version, strict_title=False),
                                     version=version, commit=COMMIT)

    def test_generated_notes_give_their_highlights(self):
        notes = update_info.parse_notes(GENERATED, "1.2.3")
        self.assertEqual(notes, {"summary": "An alpha for testing.", "sections": [
            {"title": None, "text": "Adds obsidian themes."},
            {"title": None, "text": "Fixes one crash."},
        ]})
        update_info.validate(build(GENERATED), version="1.2.3", commit=COMMIT)

    def test_draft_highlights_fail_a_release_and_warn_a_rehearsal(self):
        draft = GENERATED.replace("- Fixes", "- DRAFT: Fixes")
        with self.assertRaisesRegex(update_info.UpdateInfoError, "drafts"):
            update_info.parse_notes(draft, "1.2.3")
        notes = update_info.parse_notes(draft, "1.2.3", strict_title=False)
        self.assertEqual(notes["sections"][1]["text"], "Fixes one crash.")

    def test_generated_notes_without_a_highlight_are_refused(self):
        empty = GENERATED.replace("- Adds `obsidian` [themes](https://example.invalid/t).\n- Fixes one crash.\n", "")
        with self.assertRaises(update_info.UpdateInfoError):
            update_info.parse_notes(empty, "1.2.3")

    def test_a_title_for_another_version_fails_a_release_and_warns_a_rehearsal(self):
        with self.assertRaises(update_info.UpdateInfoError):
            update_info.parse_notes(SAMPLE, "1.2.4")
        self.assertEqual(len(update_info.parse_notes(SAMPLE, "1.2.4", strict_title=False)["sections"]), 2)

    def test_negative_and_boundary_notes_are_refused(self):
        too_many = "# Automexia Terminal 1.2.3\n\nSummary.\n\n" + "\n\n".join(
            f"**Change {index}.** Text." for index in range(update_info.MAX_SECTIONS + 1))
        cases = {
            "no title": "Just text.",
            "no summary": "# Automexia Terminal 1.2.3\n\n**Change.** Text.",
            "empty change": "# Automexia Terminal 1.2.3\n\nSummary.\n\n**Change.**",
            "control character": "# Automexia Terminal 1.2.3\n\nSum\x1bmary.",
            "invisible override": "# Automexia Terminal 1.2.3\n\nSum\u202emary.",
            "long summary": "# Automexia Terminal 1.2.3\n\n" + "a" * (update_info.MAX_SUMMARY + 1),
            "long change": "# Automexia Terminal 1.2.3\n\nSummary.\n\n**T.** " + "a" * (update_info.MAX_TEXT + 1),
            "too many changes": too_many,
        }
        for name, text in cases.items():
            with self.subTest(name=name), self.assertRaises(update_info.UpdateInfoError):
                update_info.parse_notes(text, "1.2.3")


class ClientVectorTests(unittest.TestCase):
    """The installed program's tests read a file this tool wrote; keep them one."""

    def test_the_client_fixture_is_what_this_tool_writes(self):
        notes = (
            "# Automexia Terminal 1.2.3-alpha\n\n"
            "A small release for testing the notes.\n\n"
            "**Themes.** Adds `obsidian` and more.\n\n"
            "**Fixes.** One fix, with a [link](https://example.invalid/x).\n"
        )
        written = update_info.build(
            version="1.2.3-alpha", commit="0123456789abcdef0123456789abcdef01234567", notes=notes,
            linux_glibc="2.35", macos="11.0", urgency="security",
        )
        fixture = ROOT / "automexia-update/tests/fixtures/update-info.json"
        self.assertEqual(written, fixture.read_bytes())


class FileTests(unittest.TestCase):
    def test_the_same_inputs_give_the_same_bytes_and_validate(self):
        data = build()
        self.assertEqual(data, build())
        document = update_info.validate(data, version="1.2.3", commit=COMMIT)
        self.assertEqual(document["tag"], "v1.2.3")
        self.assertEqual(document["urgency"], "normal")
        self.assertEqual(document["requires"],
                         {"previous_version": None, "linux_glibc": "2.35", "macos": "11.0"})

    def test_bad_inputs_are_refused(self):
        for overrides in ({"commit": "a" * 39}, {"commit": "A" * 40}, {"urgency": "now"},
                          {"linux_glibc": "two"}, {"macos": ""}, {"version": "1.2"}):
            with self.subTest(**overrides), self.assertRaises(ValueError):
                build(**overrides)

    def test_another_release_or_a_changed_shape_is_refused(self):
        document = json.loads(build())
        changes = {
            "version": "1.2.4", "tag": "v1.2.4", "source_commit": "b" * 40, "schema": 2,
            "product": "other", "urgency": "now", "extra": True,
            "requires": {"previous_version": None}, "notes": {"summary": "x"},
        }
        for key, value in changes.items():
            altered = {**document, key: value}
            with self.subTest(key=key), self.assertRaises(update_info.UpdateInfoError):
                update_info.validate(json.dumps(altered).encode(), version="1.2.3", commit=COMMIT)
        bad_section = {**document, "notes": {"summary": "s", "sections": [{"title": "t\n", "text": "x"}]}}
        for data in (json.dumps(bad_section).encode(), b"\xff", b"[]", b'{"schema":1,"schema":1}',
                     b" " * (update_info.MAX_BYTES + 1)):
            with self.assertRaises(update_info.UpdateInfoError):
                update_info.validate(data, version="1.2.3", commit=COMMIT)

    def test_the_command_writes_once_and_never_replaces_a_file(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            notes = root / "notes.md"
            notes.write_text(SAMPLE, encoding="utf-8")
            output = root / update_info.NAME
            command = [sys.executable, str(ROOT / "tools/ci/update_info.py"), "build",
                       "--version", "1.2.3", "--commit", COMMIT, "--notes", str(notes),
                       "--linux-glibc", "2.35", "--output", str(output)]
            subprocess.run(command, check=True, capture_output=True)
            first = output.read_bytes()
            update_info.validate(first, version="1.2.3", commit=COMMIT)
            self.assertEqual(json.loads(first)["requires"]["macos"], update_info.macos_minimum())
            self.assertNotEqual(subprocess.run(command, capture_output=True).returncode, 0)
            self.assertEqual(output.read_bytes(), first)


class WorkflowTests(unittest.TestCase):
    def setUp(self):
        self.workflow = (ROOT / ".github/workflows/first-alpha.yml").read_text(encoding="utf-8")

    def test_the_file_is_built_before_the_checksums_that_sign_it(self):
        built = self.workflow.index("update_info.py build")
        self.assertLess(built, self.workflow.index("xargs -0 sha256sum"))

    def test_the_file_travels_with_both_bundles(self):
        for path in ("release-assets/update-info.json", "bundle/update-info.json"):
            self.assertIn(path, self.workflow)


if __name__ == "__main__":
    unittest.main()
