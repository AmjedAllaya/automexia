#!/usr/bin/env python3
"""Golden, mutation and real-data tests for the changelog assembly tool."""

from __future__ import annotations

import contextlib
import hashlib
import io
import json
import os
import pathlib
import re
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import changelog_assemble as tool

REPOSITORY = Path(__file__).resolve().parents[2]

CHANGELOG = """\
# Changelog

All notable changes are documented here.

## [Unreleased]

## [0.0.6-alpha] - 2026-12-20

### Added

- An older entry.
"""

FRAGMENTS = {
    "b-fix-one.md": "Fixed\n\n- Fix the first thing.\n",
    "a-new-pane.md": "Added\n\n- Add panes\n  that wrap onto a second line.\n- Add tabs.\n",
    "c-secure.md": "Security\n\n- Reject hostile paths.\n",
    "d-two-categories.md": (
        "Added\n\n- A colon-joined path list reads as one path.\n\nFixed\n\n- `env` no longer colors a whole assignment.\n"
    ),
    "e-changed.md": "Changed\n- Tight list straight after the heading.\n",
}

GOLDEN_SECTION = """\
## [0.0.7-alpha] - 2026-12-27

### Added

- Add panes
  that wrap onto a second line.
- Add tabs.
- A colon-joined path list reads as one path.

### Changed

- Tight list straight after the heading.

### Fixed

- Fix the first thing.
- `env` no longer colors a whole assignment.

### Security

- Reject hostile paths.
"""

GOLDEN_CHANGELOG = """\
# Changelog

All notable changes are documented here.

## [Unreleased]

""" + GOLDEN_SECTION + """
## [0.0.6-alpha] - 2026-12-20

### Added

- An older entry.
"""


def fragments(**overrides: str | None) -> list[tool.Fragment]:
    merged = {**FRAGMENTS, **{name.replace("_", "-") + ".md": text for name, text in overrides.items() if text is not None}}
    return [tool.Fragment(name, text) for name, text in merged.items()]


def assemble(changelog: str = CHANGELOG, items: list[tool.Fragment] | None = None, version: str = "0.0.7-alpha",
             date: str = "2026-12-27") -> tool.Plan:
    return tool.assemble(changelog, tool.scan(fragments() if items is None else items), version, date)


def problems_of(text: str, name: str = "x.md") -> list[str]:
    return tool.parse_fragment(name, text)[2]


class Workspace:
    """A throwaway repository root with a changelog and a changes folder."""

    def __init__(self, test: unittest.TestCase, changelog: str | None = CHANGELOG,
                 files: dict[str, str | bytes] | None = None) -> None:
        directory = tempfile.TemporaryDirectory()
        test.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        (self.root / "changes").mkdir()
        (self.root / "changes" / "README.md").write_text("# Changelog fragments\n", encoding="utf-8")
        if changelog is not None:
            (self.root / "CHANGELOG.md").write_text(changelog, encoding="utf-8", newline="\n")
        for name, content in (FRAGMENTS if files is None else files).items():
            path = self.root / "changes" / name
            path.parent.mkdir(parents=True, exist_ok=True)
            if isinstance(content, bytes):
                path.write_bytes(content)
            else:
                path.write_text(content, encoding="utf-8", newline="\n")

    def run(self, *arguments: str) -> tuple[int, str, str]:
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            try:
                code = tool.main(["--root", str(self.root), *arguments])
            except SystemExit as exit_:
                code = int(exit_.code or 0)
        return code, out.getvalue(), err.getvalue()

    def changelog(self) -> str:
        return (self.root / "CHANGELOG.md").read_text(encoding="utf-8")

    def fragment_names(self) -> list[str]:
        return sorted(path.name for path in (self.root / "changes").glob("*.md"))

    def snapshot(self) -> dict[str, str]:
        return {
            str(path.relative_to(self.root)): hashlib.sha256(path.read_bytes()).hexdigest()
            for path in sorted(self.root.rglob("*")) if path.is_file()
        }


class GoldenTests(unittest.TestCase):
    def test_a_small_changelog_and_fragments_produce_the_exact_expected_file(self) -> None:
        plan = assemble()
        self.assertEqual(plan.text, GOLDEN_CHANGELOG)
        self.assertEqual(plan.section, GOLDEN_SECTION)
        self.assertEqual(plan.notes, GOLDEN_SECTION.split("\n", 2)[2])
        self.assertEqual(
            plan.consumed,
            tuple(f"changes/{name}" for name in sorted(FRAGMENTS)),
        )
        self.assertFalse(plan.already_assembled)

    def test_the_result_does_not_depend_on_the_order_the_fragments_arrive_in(self) -> None:
        shuffled = list(reversed(fragments()))
        self.assertEqual(assemble(items=shuffled).text, GOLDEN_CHANGELOG)

    def test_the_six_categories_keep_their_fixed_order(self) -> None:
        items = [tool.Fragment(f"{index}.md", f"{category}\n\n- {category} entry.\n")
                 for index, category in enumerate(reversed(tool.CATEGORIES))]
        notes = assemble(items=items).notes
        headings = [line for line in notes.splitlines() if line.startswith("### ")]
        self.assertEqual(headings, [f"### {category}" for category in tool.CATEGORIES])

    def test_a_fragment_that_covers_two_categories_is_split_instead_of_leaking_a_bare_heading(self) -> None:
        plan = assemble(items=[tool.Fragment("two.md", FRAGMENTS["d-two-categories.md"])])
        self.assertNotIn("\nFixed\n", plan.section)
        self.assertIn("### Added\n\n- A colon-joined", plan.section)
        self.assertIn("### Fixed\n\n- `env` no longer", plan.section)

    def test_the_section_is_inserted_when_unreleased_is_the_last_heading(self) -> None:
        plan = assemble("# Changelog\n\n## [Unreleased]\n")
        self.assertTrue(plan.text.startswith("# Changelog\n\n## [Unreleased]\n\n## [0.0.7-alpha] - 2026-12-27\n"))
        self.assertTrue(plan.text.endswith("- Reject hostile paths.\n"))
        self.assertFalse(plan.text.endswith("\n\n"))

    def test_blank_lines_under_unreleased_are_tolerated_and_normalised(self) -> None:
        plan = assemble(CHANGELOG.replace("## [Unreleased]\n", "## [Unreleased]\n\n\n  \n"))
        self.assertEqual(plan.text, GOLDEN_CHANGELOG)

    def test_an_unreleased_heading_with_trailing_spaces_is_still_the_heading(self) -> None:
        self.assertEqual(assemble(CHANGELOG.replace("## [Unreleased]", "## [Unreleased]  ")).section, GOLDEN_SECTION)

    def test_another_second_level_heading_ends_the_unreleased_body(self) -> None:
        plan = assemble("## [Unreleased]\n\n## Older notes\n\ntext\n")
        self.assertIn("## [0.0.7-alpha]", plan.text.split("## Older notes")[0])

    def test_a_historical_label_is_accepted(self) -> None:
        plan = assemble(version="0.0.1-alpha through 0.0.6-alpha", date="2026-12-20")
        self.assertIn("## [0.0.1-alpha through 0.0.6-alpha] - 2026-12-20\n", plan.text)

    def test_the_inputs_are_not_mutated_and_the_result_is_repeatable(self) -> None:
        items = fragments()
        changelog = CHANGELOG
        first = assemble(changelog, items)
        self.assertEqual((changelog, items), (CHANGELOG, fragments()))
        self.assertEqual(first, assemble(changelog, items))


class LinkTests(unittest.TestCase):
    """Fragments sit one folder below the root, so their `../` links must follow the text."""

    def test_links_written_relative_to_changes_are_rewritten_for_the_changelog_at_the_root(self) -> None:
        text = "See [guide](../docs/user-guide/readable-output.md#top) and ![shot](../assets/a.png)."
        self.assertEqual(tool.relink(text), "See [guide](docs/user-guide/readable-output.md#top) and ![shot](assets/a.png).")

    def test_a_prefix_points_the_links_at_the_page_that_shows_them(self) -> None:
        self.assertEqual(tool.relink("[a](../docs/a.md)", "../../../"), "[a](../../../docs/a.md)")

    def test_other_links_are_left_alone(self) -> None:
        for text in ("[a](docs/a.md)", "[a](https://example.test/x/../y)", "[a](#anchor)", "[a](./a.md)",
                     "[a](/abs/a.md)", "plain ../docs/a.md text", "[a](..docs/a.md)"):
            with self.subTest(text=text):
                self.assertEqual(tool.relink(text), text)
        self.assertEqual(tool.relink("[a](../../outside.md)"), "[a](../outside.md)")

    def test_the_assembled_changelog_and_notes_use_the_rewritten_links(self) -> None:
        items = [tool.Fragment("l.md", "Fixed\n\n- Read [the guide](../docs/guide.md).\n")]
        plan = tool.assemble(CHANGELOG, tool.scan(items), "0.0.7-alpha", "2026-12-27")
        self.assertIn("[the guide](docs/guide.md)", plan.text)
        self.assertNotIn("](../", plan.text)
        plan = tool.assemble(CHANGELOG, tool.scan(items), "0.0.7-alpha", "2026-12-27", "../../../")
        self.assertIn("[the guide](../../../docs/guide.md)", plan.notes)

    def test_the_cli_applies_the_prefix_to_the_notes_and_refuses_a_malformed_one(self) -> None:
        workspace = Workspace(self, files={"l.md": "Fixed\n\n- Read [the guide](../docs/guide.md).\n"})
        code, out, _ = workspace.run("--notes-section", "--link-prefix", "../../../")
        self.assertEqual((code, out), (0, "### Fixed\n\n- Read [the guide](../../../docs/guide.md).\n"))
        code, out, _ = workspace.run("--notes-section")
        self.assertEqual(out, "### Fixed\n\n- Read [the guide](docs/guide.md).\n")
        for prefix in ("../x/", "..", "/", "../../../../../../../../../", "docs/"):
            with self.subTest(prefix=prefix):
                self.assertEqual(workspace.run("--notes-section", "--link-prefix", prefix)[0], 2)
        with self.assertRaises(tool.ChangelogError):
            tool.assemble(CHANGELOG, tool.scan(fragments()), "0.0.7-alpha", "2026-12-27", "../x/")

    def test_writing_rewrites_the_links_in_the_file_that_is_committed(self) -> None:
        workspace = Workspace(self, files={"l.md": "Fixed\n\n- Read [the guide](../docs/guide.md).\n"})
        self.assertEqual(workspace.run("--version", "0.0.7-alpha", "--date", "2026-12-27")[0], 0)
        self.assertIn("- Read [the guide](docs/guide.md).", workspace.changelog())


class ChangelogRuleTests(unittest.TestCase):
    def refused(self, changelog: str, *, items: list[tool.Fragment] | None = None, version: str = "0.0.7-alpha") -> str:
        with self.assertRaises(tool.ChangelogError) as caught:
            assemble(changelog, items, version)
        return str(caught.exception)

    def test_text_under_unreleased_must_move_to_fragments_first(self) -> None:
        message = self.refused(CHANGELOG.replace("## [Unreleased]\n", "## [Unreleased]\n\n- Hand-written note.\n"))
        self.assertIn("move Unreleased changelog text into reviewed fragments", message)

    def test_a_missing_or_repeated_unreleased_heading_is_refused(self) -> None:
        self.assertIn("missing the '## [Unreleased]' heading", self.refused(CHANGELOG.replace("## [Unreleased]\n", "")))
        self.assertIn("2 '## [Unreleased]' headings", self.refused(CHANGELOG + "\n## [Unreleased]\n"))
        self.assertIn("missing", self.refused("## [Unreleased] extra\n\n## [0.0.6-alpha] - 2026-12-20\n"))
        self.assertIn("missing", self.refused("text ## [Unreleased]\n"))

    def test_a_version_that_is_already_assembled_while_fragments_remain_is_refused(self) -> None:
        message = self.refused(CHANGELOG.replace("## [0.0.6-alpha]", "## [0.0.7-alpha]"))
        self.assertIn("already assembled", message)
        self.assertIn("unconsumed fragments remain", message)

    def test_a_version_prefix_or_a_different_heading_is_not_a_duplicate(self) -> None:
        self.assertEqual(assemble(version="0.0.6").section.splitlines()[0], "## [0.0.6] - 2026-12-27")
        self.assertEqual(assemble(version="0.0.7").section.splitlines()[0], "## [0.0.7] - 2026-12-27")
        self.assertEqual(assemble(CHANGELOG + "\n- mentions ## [0.0.7-alpha] in text\n").text.count("## [0.0.7-alpha]"), 2)

    def test_without_fragments_the_version_must_already_exist(self) -> None:
        plan = assemble(items=[], version="0.0.6-alpha")
        self.assertTrue(plan.already_assembled)
        self.assertEqual((plan.text, plan.consumed), (CHANGELOG, ()))
        self.assertIn("neither changelog fragments nor an assembled [0.0.7-alpha] section",
                      self.refused(CHANGELOG, items=[]))

    def test_a_byte_order_mark_or_windows_line_endings_in_the_changelog_are_refused(self) -> None:
        self.assertIn("byte-order mark", self.refused("\ufeff" + CHANGELOG))
        self.assertIn("LF line endings", self.refused(CHANGELOG.replace("\n", "\r\n")))

    def test_every_fragment_problem_is_reported_not_only_the_first(self) -> None:
        items = [tool.Fragment("one.md", "Improved\n\n- x\n"), tool.Fragment("two.md", "Added\n\nplain\n"),
                 tool.Fragment("three.md", "Fixed\n\n- fine\n")]
        message = self.refused(CHANGELOG, items=items)
        self.assertIn("one.md", message)
        self.assertIn("two.md", message)
        self.assertNotIn("three.md", message)

    def test_a_missing_or_malformed_date_is_refused(self) -> None:
        for date in ("", "2026-2-3", "20261227", "2026-13-40", "2026-02-30", "tomorrow", "2026-12-27\n", "٢٠٢٦-١٢-٢٧"):
            with self.subTest(date=date):
                with self.assertRaises(tool.ChangelogError):
                    assemble(date=date)

    def test_a_label_that_could_change_the_heading_is_refused(self) -> None:
        for version in ("", " 0.0.7", "0.0.7]\n## [x", "0.0.7`", "a" * 81, "0.0.7\n", "[0.0.7]", "0.0.7/../x"):
            with self.subTest(version=version):
                with self.assertRaises(tool.ChangelogError):
                    assemble(version=version)


class FragmentFormatTests(unittest.TestCase):
    def assertRefused(self, text: str, expected: str) -> None:
        problems = problems_of(text)
        self.assertTrue(problems, f"accepted {text!r}")
        self.assertTrue(any(expected in problem for problem in problems), problems)

    def test_the_first_line_must_be_exactly_one_known_category(self) -> None:
        for first in ("", "added", "Improved", "Added and Fixed", "# Added", "Added:", " Added", "- Added", "Fixes"):
            with self.subTest(first=first):
                self.assertRefused(f"{first}\n\n- entry\n", "must start with exactly one category")
        self.assertEqual(problems_of("Added  \n\n- trailing spaces after the category are invisible\n"), [])

    def test_a_missing_body_or_a_body_that_does_not_start_with_a_bullet_is_refused(self) -> None:
        for text in ("Added\n", "Added\n\n", "Added\n\nA paragraph instead of a list.\n", "Added\n\n* star bullet\n",
                     "Added\n\n1. numbered\n", "Added\n\n-no space\n", "Added\n\n  - indented first bullet\n"):
            with self.subTest(text=text):
                self.assertRefused(text, "must contain Markdown bullet entries")

    def test_text_that_falls_out_of_the_bullet_list_is_refused(self) -> None:
        self.assertRefused("Added\n\n- one\n\nA stray paragraph.\n", "text outside a '- ' bullet list")
        self.assertRefused("Added\n\n- one\n\n* star bullet\n", "text outside a '- ' bullet list")
        self.assertRefused("Added\n\n- one\n\n1. numbered\n", "text outside a '- ' bullet list")
        self.assertEqual(problems_of("Added\n\n- one\n\n  an indented second paragraph\n\n- two\n"), [])

    def test_a_continuation_line_directly_under_a_bullet_is_accepted_like_markdown_does(self) -> None:
        self.assertEqual(problems_of("Fixed\n\n- one that continues\nwithout indentation\n- two\n"), [])

    def test_an_empty_second_section_is_refused(self) -> None:
        self.assertRefused("Added\n\n- one\n\nFixed\n", "must contain Markdown bullet entries ('- ') under Fixed")
        self.assertRefused("Added\n\n- one\n\nFixed\n\nplain\n", "must contain Markdown bullet entries ('- ') under Fixed")

    def test_a_category_word_inside_a_bullet_is_not_a_new_section(self) -> None:
        text = "Fixed\n\n- one\nFixed\n- two\n"
        entries = tool.parse_fragment("x.md", text)[0]
        self.assertEqual([(e.category, e.bullets) for e in entries], [("Fixed", 2)])
        entries = tool.parse_fragment("x.md", "Fixed\n\n- one\n  Added\n\n  Added\n")[0]
        self.assertEqual([e.category for e in entries], ["Fixed"])

    def test_windows_line_endings_a_byte_order_mark_and_hostile_characters_are_refused(self) -> None:
        self.assertRefused("Added\r\n\r\n- entry\r\n", "LF line endings")
        self.assertRefused("\ufeffAdded\n\n- entry\n", "byte-order mark")
        for character, code in (("\x00", "0000"), ("\x1b", "001B"), ("\x7f", "007F"), ("\x85", "0085"),
                                ("\u2028", "2028"), ("\u202e", "202E"), ("\u2066", "2066"), ("\ufeff", "FEFF"),
                                ("\x08", "0008"), ("\x0b", "000B"), ("\x0c", "000C")):
            with self.subTest(code=code):
                self.assertRefused(f"Added\n\n- en{character}try\n", f"U+{code}")
        self.assertRefused("Added\n\n- ok\n- bad \u202e\n", "x.md:4 contains")
        self.assertEqual(problems_of("Added\n\n- tab\tseparated and accented caf\u00e9 and \u00fcber\n"), [])

    def test_headings_inside_a_body_are_copied_with_a_warning_and_never_start_a_category(self) -> None:
        text = "Added\n\n- one\n\n### Fixed\n\n- two\n"
        entries, _, problems, warnings = tool.parse_fragment("x.md", text)
        self.assertEqual((problems, [e.category for e in entries]), ([], ["Added"]))
        self.assertEqual(len(warnings), 1)
        self.assertIn("### Fixed", entries[0].text)

    def test_breaking_changes_are_found_on_a_line_that_starts_with_the_marker(self) -> None:
        text = ("Changed\n\n- Rename the setting.\n  BREAKING CHANGE: the old key is no longer read.\n"
                "- BREAKING CHANGE: the config version is 2.\n- This is not a BREAKING CHANGE: it is prose.\n"
                "- breaking change: lowercase is not the marker.\n")
        breaking = tool.parse_fragment("x.md", text)[1]
        self.assertEqual([item["category"] for item in breaking], ["Changed", "Changed"])
        self.assertEqual(breaking[0]["fragment"], "x.md")
        self.assertTrue(breaking[0]["text"].startswith("BREAKING CHANGE: the old key"))
        self.assertTrue(breaking[1]["text"].startswith("BREAKING CHANGE: the config version"))

    def test_the_breaking_marker_stays_visible_in_the_changelog_text(self) -> None:
        plan = assemble(items=[tool.Fragment("x.md", "Removed\n\n- Drop the flag.\n  BREAKING CHANGE: use --new instead.\n")])
        self.assertIn("BREAKING CHANGE: use --new instead.", plan.text)

    def test_bullets_are_counted_at_the_top_level_only(self) -> None:
        entries = tool.parse_fragment("x.md", "Added\n\n- one\n  - nested\n- two\n")[0]
        self.assertEqual(entries[0].bullets, 2)

    def test_the_message_never_echoes_more_than_a_short_excerpt_of_hostile_text(self) -> None:
        problems = problems_of("Added" + "A" * 5000 + "\n\n- x\n")
        self.assertLess(max(len(problem) for problem in problems), 400)


class FileLayerTests(unittest.TestCase):
    def test_the_default_mode_writes_the_changelog_then_removes_exactly_the_consumed_fragments(self) -> None:
        workspace = Workspace(self)
        code, out, err = workspace.run("--version", "0.0.7-alpha", "--date", "2026-12-27")
        self.assertEqual((code, err), (0, ""), out)
        self.assertEqual(workspace.changelog(), GOLDEN_CHANGELOG)
        self.assertEqual(workspace.fragment_names(), ["README.md"])
        self.assertIn("PASS: assembled [0.0.7-alpha] - 2026-12-27 from 5 fragment(s)", out)
        self.assertEqual([p.name for p in workspace.root.iterdir() if p.name.startswith(".")], [])
        self.assertEqual(sorted(p.name for p in workspace.root.iterdir()), ["CHANGELOG.md", "changes"])

    def test_running_it_twice_is_safe_and_changes_nothing_the_second_time(self) -> None:
        workspace = Workspace(self)
        arguments = ("--version", "0.0.7-alpha", "--date", "2026-12-27")
        self.assertEqual(workspace.run(*arguments)[0], 0)
        before = workspace.snapshot()
        code, out, _ = workspace.run(*arguments)
        self.assertEqual(code, 0)
        self.assertIn("already assembled", out)
        self.assertEqual(workspace.snapshot(), before)

    def test_a_dry_run_prints_the_section_and_the_fragment_list_and_writes_nothing(self) -> None:
        workspace = Workspace(self)
        before = workspace.snapshot()
        code, out, _ = workspace.run("--dry-run", "--version", "0.0.7-alpha", "--date", "2026-12-27")
        self.assertEqual(code, 0)
        self.assertIn("would consume 5 fragment(s) (Added 3, Changed 1, Fixed 2, Security 1)", out)
        self.assertIn("  changes/a-new-pane.md", out)
        self.assertIn(GOLDEN_SECTION, out)
        self.assertEqual(workspace.snapshot(), before)

    def test_check_succeeds_only_for_an_assembled_version_with_no_fragments_left(self) -> None:
        assembled = Workspace(self, files={})
        self.assertEqual(assembled.run("--check", "--version", "0.0.6-alpha")[0], 0)
        missing = assembled.run("--check", "--version", "0.0.7-alpha")
        self.assertEqual(missing[0], 1)
        self.assertIn("[0.0.7-alpha] is not assembled", missing[2])
        remaining = Workspace(self, changelog=CHANGELOG.replace("## [0.0.6-alpha]", "## [0.0.7-alpha]"))
        code, _, err = remaining.run("--check", "--version", "0.0.7-alpha")
        self.assertEqual(code, 1)
        self.assertIn("5 fragment(s) remain", err)
        self.assertEqual(Workspace(self).run("--check", "--version", "0.0.7-alpha")[0], 1)

    def test_check_never_writes(self) -> None:
        workspace = Workspace(self)
        before = workspace.snapshot()
        workspace.run("--check", "--version", "0.0.7-alpha")
        self.assertEqual(workspace.snapshot(), before)

    def test_json_reports_the_counts_without_a_version_or_a_changelog(self) -> None:
        workspace = Workspace(self, changelog=None)
        code, out, _ = workspace.run("--json")
        report = json.loads(out)
        self.assertEqual(code, 0)
        self.assertEqual(report["schema"], 1)
        self.assertEqual(report["categories"], {"Added": 3, "Changed": 1, "Fixed": 2, "Security": 1,
                                                "Deprecated": 0, "Removed": 0})
        self.assertEqual((report["fragments"], report["entries"], report["user_visible"], report["ok"]), (5, 7, True, True))
        self.assertEqual((report["version"], report["assembled"], report["breaking"]), (None, None, []))
        self.assertEqual(report["consumed"], [f"changes/{name}" for name in sorted(FRAGMENTS)])

    def test_json_says_nothing_is_user_visible_when_no_fragment_exists(self) -> None:
        workspace = Workspace(self, files={})
        code, out, _ = workspace.run("--json")
        report = json.loads(out)
        self.assertEqual((code, report["ok"], report["user_visible"], report["entries"]), (0, True, False, 0))

    def test_json_lists_breaking_changes_for_the_version_bump(self) -> None:
        workspace = Workspace(self, files={"x.md": "Removed\n\n- Drop it.\n  BREAKING CHANGE: gone.\n"})
        report = json.loads(workspace.run("--json")[1])
        self.assertEqual([(b["fragment"], b["category"]) for b in report["breaking"]], [("x.md", "Removed")])

    def test_json_with_a_version_tells_whether_it_is_assembled_and_what_would_fail(self) -> None:
        workspace = Workspace(self)
        report = json.loads(workspace.run("--json", "--version", "0.0.7-alpha", "--date", "2026-12-27")[1])
        self.assertEqual((report["ok"], report["assembled"]), (True, False))
        code, out, _ = workspace.run("--json", "--version", "0.0.6-alpha", "--date", "2026-12-27")
        report = json.loads(out)
        self.assertEqual((code, report["ok"], report["assembled"]), (1, False, True))
        self.assertIn("already assembled", report["problems"][0])

    def test_json_with_a_malformed_fragment_is_not_ok_and_exits_nonzero(self) -> None:
        workspace = Workspace(self, files={"good.md": "Added\n\n- ok\n", "bad.md": "Wrong\n\n- x\n"})
        code, out, _ = workspace.run("--json")
        report = json.loads(out)
        self.assertEqual((code, report["ok"]), (1, False))
        self.assertIn("bad.md", report["problems"][0])

    def test_the_notes_section_is_only_the_category_groups(self) -> None:
        workspace = Workspace(self)
        code, out, _ = workspace.run("--notes-section")
        self.assertEqual((code, out), (0, GOLDEN_SECTION.split("\n", 2)[2]))

    def test_usage_errors_are_exit_code_two_and_change_nothing(self) -> None:
        workspace = Workspace(self)
        before = workspace.snapshot()
        for arguments in ((), ("--version", "0.0.7-alpha"), ("--date", "2026-12-27"), ("--dry-run",),
                          ("--dry-run", "--version", "0.0.7-alpha"), ("--check",),
                          ("--check", "--dry-run", "--version", "0.0.7-alpha"),
                          ("--check", "--json", "--version", "0.0.7-alpha")):
            with self.subTest(arguments=arguments):
                self.assertEqual(workspace.run(*arguments)[0], 2)
        self.assertEqual(workspace.snapshot(), before)

    def test_a_missing_date_or_a_malformed_one_writes_nothing(self) -> None:
        workspace = Workspace(self)
        before = workspace.snapshot()
        code, _, err = workspace.run("--version", "0.0.7-alpha", "--date", "2026-02-30")
        self.assertEqual(code, 1)
        self.assertIn("not a real calendar date", err)
        self.assertEqual(workspace.snapshot(), before)

    def test_a_malformed_fragment_blocks_the_whole_assembly(self) -> None:
        workspace = Workspace(self, files={**FRAGMENTS, "bad.md": "Added\n\nnot a list\n"})
        before = workspace.snapshot()
        code, _, err = workspace.run("--version", "0.0.7-alpha", "--date", "2026-12-27")
        self.assertEqual(code, 1)
        self.assertIn("bad.md must contain Markdown bullet entries", err)
        self.assertEqual(workspace.snapshot(), before)

    def test_a_missing_changelog_is_a_clear_error(self) -> None:
        workspace = Workspace(self, changelog=None)
        code, _, err = workspace.run("--dry-run", "--version", "0.0.7-alpha", "--date", "2026-12-27")
        self.assertEqual(code, 1)
        self.assertIn("could not read CHANGELOG.md", err)

    def test_a_missing_changes_folder_is_a_clear_error(self) -> None:
        workspace = Workspace(self, files={})
        (workspace.root / "changes" / "README.md").unlink()
        (workspace.root / "changes").rmdir()
        code, _, err = workspace.run("--json")
        self.assertEqual(code, 1)
        self.assertIn("could not read changes/", err + json.dumps(json.loads(workspace.run("--json")[1])["problems"]))

    def test_only_top_level_markdown_files_other_than_the_readme_count(self) -> None:
        workspace = Workspace(self, files={**FRAGMENTS, ".gitkeep": "", "notes.txt": "x", "unreleased/stray.md": "No category\n"})
        fragments, problems, warnings = tool.load_fragments(workspace.root)
        self.assertEqual(sorted(f.name for f in fragments), sorted(FRAGMENTS))
        self.assertEqual(problems, [])
        self.assertEqual(len(warnings), 2)
        self.assertTrue(any("changes/unreleased/ is a folder with 1 Markdown file(s)" in w for w in warnings), warnings)
        self.assertTrue(any("changes/notes.txt is not a Markdown fragment" in w for w in warnings), warnings)

    def test_a_fragment_in_a_subfolder_is_reported_and_strict_mode_turns_it_into_a_failure(self) -> None:
        workspace = Workspace(self, files={**FRAGMENTS, "unreleased/stray.md": "No category\n"})
        code, _, err = workspace.run("--dry-run", "--version", "0.0.7-alpha", "--date", "2026-12-27")
        self.assertEqual(code, 0)
        self.assertIn("warning: changes/unreleased/ is a folder", err)
        code, _, err = workspace.run("--strict", "--dry-run", "--version", "0.0.7-alpha", "--date", "2026-12-27")
        self.assertEqual(code, 1)
        self.assertIn("(--strict)", err)

    def test_a_symbolic_link_is_not_followed(self) -> None:
        workspace = Workspace(self)
        target = workspace.root / "outside.md"
        target.write_text("Added\n\n- outside\n", encoding="utf-8")
        try:
            os.symlink(target, workspace.root / "changes" / "link.md")
        except (OSError, NotImplementedError):
            self.skipTest("symbolic links are not available here")
        code, _, err = workspace.run("--json")
        self.assertEqual(code, 1)
        self.assertIn("link.md is a symbolic link", json.loads(workspace.run("--json")[1])["problems"][0])

    def test_invalid_utf8_and_oversized_fragments_are_refused(self) -> None:
        workspace = Workspace(self, files={"ok.md": "Added\n\n- ok\n", "binary.md": b"Added\n\n- \xff\xfe\n"})
        problems = json.loads(workspace.run("--json")[1])["problems"]
        self.assertEqual(problems, ["changes/binary.md is not strict UTF-8"])
        with mock.patch.object(tool, "MAX_FRAGMENT_BYTES", 10):
            problems = json.loads(workspace.run("--json")[1])["problems"]
        self.assertTrue(all("is larger than" in problem for problem in problems), problems)

    def test_the_number_of_fragments_is_bounded(self) -> None:
        workspace = Workspace(self, files={f"f{n}.md": "Added\n\n- x\n" for n in range(6)})
        with mock.patch.object(tool, "MAX_FRAGMENTS", 3):
            problems = json.loads(workspace.run("--json")[1])["problems"]
        self.assertEqual(problems, ["changes/ holds more than 3 fragments"])

    def test_the_total_size_of_the_fragments_is_bounded(self) -> None:
        workspace = Workspace(self, files={f"f{n}.md": "Added\n\n- " + "x" * 40 + "\n" for n in range(4)})
        with mock.patch.object(tool, "MAX_TOTAL_FRAGMENT_BYTES", 100):
            problems = json.loads(workspace.run("--json")[1])["problems"]
        self.assertEqual(problems, ["changes/ holds more than 0 MiB of fragments"])

    def test_output_is_forced_to_utf8_where_the_stream_allows_it(self) -> None:
        class Stream(io.StringIO):
            settings: dict[str, str] = {}

            def reconfigure(self, **settings: str) -> None:
                self.settings = settings

        out, err = Stream(), Stream()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            tool.use_utf8_output()
        self.assertEqual((out.settings, err.settings), ({"encoding": "utf-8", "errors": "replace"},) * 2)

    def test_an_interrupted_earlier_assembly_is_explained_when_fragments_remain(self) -> None:
        workspace = Workspace(self, changelog=CHANGELOG.replace("## [0.0.6-alpha]", "## [0.0.7-alpha]"))
        code, _, err = workspace.run("--version", "0.0.7-alpha", "--date", "2026-12-27")
        self.assertEqual(code, 1)
        self.assertIn("restore CHANGELOG.md from git", err)

    def test_the_messages_are_bounded(self) -> None:
        workspace = Workspace(self, files={f"bad{n:03d}.md": "Nope\n" for n in range(80)})
        code, _, err = workspace.run("--dry-run", "--version", "0.0.7-alpha", "--date", "2026-12-27")
        self.assertEqual(code, 1)
        self.assertLessEqual(len(err.splitlines()), tool.MAX_MESSAGES + 1)
        self.assertIn("... and 30 more", err)
        report = json.loads(workspace.run("--json")[1])
        self.assertEqual(len(report["problems"]), tool.MAX_MESSAGES + 1)
        self.assertEqual(report["problems"][-1], "... and 30 more")


class FailureSafetyTests(unittest.TestCase):
    """A failure at any step must leave the repository exactly as it was."""

    arguments = ("--version", "0.0.7-alpha", "--date", "2026-12-27")

    def test_a_failed_changelog_write_leaves_every_fragment_and_the_changelog_in_place(self) -> None:
        workspace = Workspace(self)
        before = workspace.snapshot()
        with mock.patch.object(tool.os, "replace", side_effect=PermissionError(13, "Permission denied")):
            code, _, err = workspace.run(*self.arguments)
        self.assertEqual(code, 1)
        self.assertIn("could not write CHANGELOG.md", err)
        self.assertIn("no fragment was removed", err)
        self.assertEqual(workspace.snapshot(), before)
        self.assertEqual([p.name for p in workspace.root.iterdir() if p.name.startswith(".")], [])

    def test_a_failure_while_writing_the_temporary_file_leaves_no_temporary_file(self) -> None:
        workspace = Workspace(self)
        before = workspace.snapshot()
        with mock.patch.object(tool.os, "fsync", side_effect=OSError(28, "No space left on device")):
            code, _, err = workspace.run(*self.arguments)
        self.assertEqual(code, 1)
        self.assertIn("No space left on device", err)
        self.assertEqual(workspace.snapshot(), before)
        self.assertEqual([p.name for p in workspace.root.iterdir() if p.name.startswith(".")], [])

    def test_a_fragment_that_cannot_be_removed_restores_the_changelog_and_the_fragments_already_removed(self) -> None:
        workspace = Workspace(self)
        before = workspace.snapshot()
        original = pathlib.Path.unlink

        def unlink(path: Path, *args: object, **kwargs: object) -> None:
            if path.name == "c-secure.md":
                raise PermissionError(13, "Permission denied")
            return original(path, *args, **kwargs)

        with mock.patch.object(pathlib.Path, "unlink", unlink):
            code, _, err = workspace.run(*self.arguments)
        self.assertEqual(code, 1)
        self.assertIn("could not remove changes/c-secure.md", err)
        self.assertIn("were restored", err)
        self.assertEqual(workspace.snapshot(), before)

    def test_when_the_restore_also_fails_the_message_names_the_way_back(self) -> None:
        workspace = Workspace(self)
        original = pathlib.Path.unlink
        replaced = {"count": 0}
        real_replace = os.replace

        def unlink(path: Path, *args: object, **kwargs: object) -> None:
            if path.name == "c-secure.md":
                raise PermissionError(13, "Permission denied")
            return original(path, *args, **kwargs)

        def replace(source: object, destination: object) -> None:
            replaced["count"] += 1
            if replaced["count"] > 1:
                raise OSError(5, "Input/output error")
            real_replace(source, destination)

        with mock.patch.object(pathlib.Path, "unlink", unlink), mock.patch.object(tool.os, "replace", replace):
            code, _, err = workspace.run(*self.arguments)
        self.assertEqual(code, 1)
        self.assertIn("restoring also failed", err)
        self.assertIn("git checkout -- CHANGELOG.md changes", err)

    def test_a_fragment_edited_after_it_was_read_aborts_before_anything_changes(self) -> None:
        workspace = Workspace(self)
        fragments, problems, warnings = tool.load_fragments(workspace.root)
        result = tool.scan(fragments, problems, warnings)
        plan = tool.assemble(CHANGELOG, result, "0.0.7-alpha", "2026-12-27")
        (workspace.root / "changes" / "a-new-pane.md").write_text("Added\n\n- Edited meanwhile.\n", encoding="utf-8")
        before = workspace.snapshot()
        with self.assertRaises(tool.ChangelogError) as caught:
            tool.write_plan(workspace.root, plan, fragments, CHANGELOG)
        self.assertIn("changed while the changelog was being assembled", str(caught.exception))
        self.assertEqual(workspace.snapshot(), before)

    def test_a_fragment_removed_after_it_was_read_aborts_before_anything_changes(self) -> None:
        workspace = Workspace(self)
        fragments, problems, warnings = tool.load_fragments(workspace.root)
        plan = tool.assemble(CHANGELOG, tool.scan(fragments, problems, warnings), "0.0.7-alpha", "2026-12-27")
        (workspace.root / "changes" / "a-new-pane.md").unlink()
        before = workspace.snapshot()
        with self.assertRaises(tool.ChangelogError):
            tool.write_plan(workspace.root, plan, fragments, CHANGELOG)
        self.assertEqual(workspace.snapshot(), before)

    def test_the_changelog_file_mode_is_preserved(self) -> None:
        workspace = Workspace(self)
        path = workspace.root / "CHANGELOG.md"
        path.chmod(0o640)
        self.assertEqual(workspace.run(*self.arguments)[0], 0)
        self.assertEqual(path.stat().st_mode & 0o777, 0o640 if os.name != "nt" else path.stat().st_mode & 0o777)


class RepositoryValidationTests(unittest.TestCase):
    """A malformed fragment fails its own pull request, not the Friday release."""

    def validate(self, files: dict[str, str | bytes]) -> int:
        import validate_repository

        workspace = Workspace(self, files=files)
        with mock.patch.object(validate_repository, "ROOT", workspace.root):
            return validate_repository.validate_changelog_fragments()

    def test_well_formed_fragments_pass_and_are_counted(self) -> None:
        self.assertEqual(self.validate(FRAGMENTS), len(FRAGMENTS))

    def test_a_malformed_fragment_fails_the_repository_validation(self) -> None:
        for name, text in (("unknown.md", "Improved\n\n- x\n"), ("nolist.md", "Added\n\nplain\n"),
                           ("crlf.md", "Added\r\n\r\n- x\r\n"), ("bom.md", "\ufeffAdded\n\n- x\n"),
                           ("empty.md", "")):
            with self.subTest(name=name):
                with self.assertRaises(tool.ChangelogError) as caught:
                    self.validate({**FRAGMENTS, name: text})
                self.assertIn(name, str(caught.exception))

    def test_a_warning_fails_the_validation_because_nothing_is_grandfathered_any_more(self) -> None:
        for name, text in (("unreleased/stray.md", "No category\n"), ("notes.txt", "x"),
                           ("heading.md", "Added\n\n- one\n\n### Fixed\n\n- two\n")):
            with self.subTest(name=name):
                with self.assertRaises(tool.ChangelogError) as caught:
                    self.validate({**FRAGMENTS, name: text})
                self.assertIn(name.split("/")[0], str(caught.exception))


class RealRepositoryTests(unittest.TestCase):
    """The format is proven against the fragments this repository actually carries."""

    def test_every_top_level_fragment_parses_with_no_problem_and_no_warning(self) -> None:
        fragments, problems, warnings = tool.load_fragments(REPOSITORY)
        result = tool.scan(fragments, problems, warnings)
        self.assertEqual((result.problems, result.warnings), ([], []))
        listed = sorted(p.name for p in (REPOSITORY / "changes").glob("*.md") if p.name != "README.md")
        self.assertEqual(sorted(f.name for f in fragments), listed)

    def test_the_older_fragments_were_assembled_once_into_one_historical_section(self) -> None:
        text = (REPOSITORY / "CHANGELOG.md").read_text(encoding="utf-8")
        label = "0.0.1-alpha through 0.0.6-alpha"
        self.assertEqual(len(re.findall(rf"^## \[{re.escape(label)}\] - ", text, re.MULTILINE)), 1)
        self.assertLess(text.index("All notable changes"), text.index("## [Unreleased]"))
        self.assertLess(text.index("## [Unreleased]"), text.index(f"## [{label}]"))
        self.assertEqual(len(re.findall(r"^## ", text, re.MULTILINE)) - len(re.findall(r"^## \[", text, re.MULTILINE)), 0)

    def test_a_dry_run_on_the_real_folder_changes_nothing(self) -> None:
        before = {
            path: hashlib.sha256(path.read_bytes()).hexdigest()
            for path in [REPOSITORY / "CHANGELOG.md", *sorted((REPOSITORY / "changes").rglob("*.md"))]
        }
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = tool.main(["--dry-run", "--version", "0.0.0-test", "--date", "2000-01-01"])
        after = {path: hashlib.sha256(path.read_bytes()).hexdigest() for path in before}
        self.assertEqual(after, before)
        if before.keys() - {REPOSITORY / "CHANGELOG.md"} - {p for p in before if p.name == "README.md"}:
            self.assertEqual(code, 0, err.getvalue())
            self.assertIn("## [0.0.0-test] - 2000-01-01", out.getvalue())

    def test_the_real_changelog_has_exactly_one_unreleased_heading(self) -> None:
        text = (REPOSITORY / "CHANGELOG.md").read_text(encoding="utf-8")
        self.assertEqual(len(tool.UNRELEASED.findall(text)), 1)

    def test_every_real_fragment_is_consumed_exactly_once_by_a_real_assembly(self) -> None:
        fragments, problems, warnings = tool.load_fragments(REPOSITORY)
        if not fragments:
            self.skipTest("no fragments are pending")
        text = (REPOSITORY / "CHANGELOG.md").read_text(encoding="utf-8")
        result = tool.scan(fragments, problems, warnings)
        plan = tool.assemble(text, result, "0.0.0-test", "2000-01-01")
        self.assertEqual(set(plan.consumed), {f"changes/{f.name}" for f in fragments})
        # Every entry is copied verbatim, and removing the new section gives back the old changelog.
        for entry in result.entries:
            self.assertIn(tool.relink(entry.text), plan.text)
        self.assertEqual(plan.text.replace(plan.section + "\n", "", 1), text)


if __name__ == "__main__":
    unittest.main()
