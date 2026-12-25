#!/usr/bin/env python3
"""Golden, mutation and real-data tests for the per-version release notes tool."""

from __future__ import annotations

import contextlib
import io
import json
import shutil
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import release_notes as notes
from release_downloads import download_guide, notes_path

REPOSITORY = Path(__file__).resolve().parents[2]
VERSION = "0.0.7-alpha"
PREVIOUS = "0.0.6-alpha"

FRAGMENTS = {
    "a-theme.md": "Added\n\n- Add the Aurora theme. It is a new dark palette.\n- Add a second palette.\n",
    "b-fix.md": "Fixed\n\n- Fix the resize crash. Panes no longer vanish.\n",
    "c-secure.md": "Security\n\n- Reject hostile paths in imports. Nothing outside the folder is read.\n",
    "d-change.md": "Changed\n\n- Read the [guide](../docs/guide.md) before upgrading. The default changed.\n",
    "e-removed.md": "Removed\n\n- Drop the old flag.\n  BREAKING CHANGE: use --new instead.\n",
    "f-more.md": "Fixed\n\n- Fix a second bug.\n- Fix a third bug.\n",
}


class Root:
    """A throwaway repository root holding the real template, a legacy previous note and fragments."""

    def __init__(self, test: unittest.TestCase, fragments: dict[str, str] | None = None) -> None:
        directory = tempfile.TemporaryDirectory()
        test.addCleanup(directory.cleanup)
        self.path = Path(directory.name)
        folder = self.path / notes.NOTES_DIRECTORY
        folder.mkdir(parents=True)
        shutil.copyfile(REPOSITORY / notes.NOTES_DIRECTORY / notes.TEMPLATE, folder / notes.TEMPLATE)
        legacy = sorted(path for path in (REPOSITORY / notes.NOTES_DIRECTORY).glob("[0-9]*.md"))[0]
        self.legacy_version = legacy.name[:-3]
        shutil.copyfile(legacy, folder / legacy.name)
        (self.path / "changes").mkdir()
        for name, text in (FRAGMENTS if fragments is None else fragments).items():
            (self.path / "changes" / name).write_text(text, encoding="utf-8", newline="\n")

    def render(self, version: str = VERSION) -> str:
        return notes.render(self.path, version, "v" + self.legacy_version)

    def write(self, text: str, version: str = VERSION) -> None:
        path = self.path / notes_path(version)
        path.write_bytes(text.encode("utf-8"))

    def run(self, *arguments: str) -> tuple[int, str, str]:
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = notes.main(["--root", str(self.path), *arguments])
        return code, out.getvalue(), err.getvalue()


def reviewed(text: str) -> str:
    """What a person leaves after reviewing the highlights: no draft comment, no draft prefix."""
    return "\n".join(
        line.replace("- DRAFT: ", "- ") for line in text.split("\n") if not line.startswith("<!-- DRAFT")
    )


def problems(text: str, **options: object) -> list[str]:
    return notes.check_text(text, VERSION, **options)  # type: ignore[arg-type]


class GenerateTests(unittest.TestCase):
    def setUp(self) -> None:
        self.root = Root(self)
        self.text = self.root.render()

    def test_the_draft_has_the_fixed_sections_in_order_and_a_title_for_the_version(self) -> None:
        self.assertTrue(self.text.startswith(f"# Automexia Terminal {VERSION}\n"))
        self.assertEqual([name for name, _ in notes.sections_of(self.text)[0]], list(notes.SECTIONS))
        self.assertIn(notes.FORMAT_MARKER, self.text)
        self.assertTrue(self.text.endswith("\n"))
        self.assertNotIn("{{", self.text)

    def test_the_highlights_start_with_security_then_breaking_then_added_fixed_changed(self) -> None:
        body = dict(notes.sections_of(self.text)[0])["Highlights"]
        self.assertTrue(body.startswith(notes.DRAFT_COMMENT))
        self.assertEqual(
            [line for line in body.split("\n") if line.startswith("- ")],
            [
                "- DRAFT: Reject hostile paths in imports.",
                "- DRAFT: Drop the old flag.",
                "- DRAFT: Add the Aurora theme.",
                "- DRAFT: Fix the resize crash.",
                "- DRAFT: Fix a second bug.",
            ],
        )

    def test_one_large_fragment_cannot_fill_the_list_and_there_are_never_more_than_five(self) -> None:
        many = {"big.md": "Added\n\n" + "".join(f"- Add feature number {n}. More text.\n" for n in range(12)),
                "small.md": "Fixed\n\n- Fix the one bug.\n"}
        lines = notes.draft_highlights(notes.changelog.scan([notes.changelog.Fragment(k, v) for k, v in many.items()]))
        self.assertEqual(len(lines), 5)
        self.assertIn("- DRAFT: Fix the one bug.", lines)
        self.assertEqual(lines[0], "- DRAFT: Add feature number 0.")

    def test_a_highlight_is_one_sentence_without_links_and_never_longer_than_a_debian_bullet(self) -> None:
        long = "Add " + "word " * 120 + "end. Second sentence."
        lines = notes.draft_highlights(notes.changelog.scan([notes.changelog.Fragment("x.md", f"Added\n\n- {long}\n")]))
        self.assertLessEqual(len(lines[0]) - 2, notes.MAX_HIGHLIGHT_CHARACTERS)
        self.assertTrue(lines[0].endswith("..."))
        self.assertEqual(notes.first_sentence("See [the guide](../docs/a.md) now. Next."), "See the guide now.")
        self.assertEqual(notes.first_sentence("Wrapped\n  over two lines."), "Wrapped over two lines.")

    def test_the_download_section_is_the_generated_guide_for_the_version(self) -> None:
        self.assertEqual(dict(notes.sections_of(self.text)[0])["Choose your download"],
                         download_guide(VERSION).split("\n", 1)[1].strip("\n"))

    def test_the_changes_by_category_use_absolute_links_at_the_release_tag(self) -> None:
        body = dict(notes.sections_of(self.text)[0])["Changes by category"]
        self.assertIn("[guide](https://github.com/AmjedAllaya/automexia/blob/v0.0.7-alpha/docs/guide.md)", body)
        self.assertNotIn("](../", body)
        self.assertEqual([line for line in body.split("\n") if line.startswith("### ")],
                         ["### Added", "### Changed", "### Fixed", "### Security", "### Removed"])

    def test_the_compare_link_names_the_previous_and_the_new_tag(self) -> None:
        self.assertEqual(
            dict(notes.sections_of(self.text)[0])["Full changelog"],
            "Compare with the previous release: https://github.com/AmjedAllaya/automexia/compare/v0.0.6-alpha...v0.0.7-alpha",
        )
        self.assertEqual(notes.compare_text(VERSION, None), "No earlier release is published, so there is nothing to compare with.")

    def test_the_previous_release_is_found_from_the_published_tags_when_none_is_given(self) -> None:
        tags = ["0.0.1_alpha", "v0.0.5-alpha", "v0.0.6-alpha", "v0.0.8-alpha", "nightly", "v1.0.0-rc"]
        with mock.patch("version_bump.published_tags", return_value=tags):
            self.assertEqual(notes.previous_version(self.root.path, VERSION, None), "0.0.6-alpha")
            self.assertEqual(notes.previous_version(self.root.path, "0.0.1-alpha", None), None)
        with self.assertRaises(notes.NotesError):
            notes.previous_version(self.root.path, VERSION, "latest")

    def test_known_issues_are_carried_forward_from_the_previous_notes_and_default_when_there_are_none(self) -> None:
        self.assertIn("WSL support does not certify every WSL version", dict(notes.sections_of(self.text)[0])["Known issues"])
        self.assertEqual(notes.known_issues_seed(self.root.path, None), notes.KNOWN_ISSUES_DEFAULT)
        self.assertEqual(notes.known_issues_seed(self.root.path, "9.9.9-alpha"), notes.KNOWN_ISSUES_DEFAULT)
        self.root.write(reviewed(self.text), "0.0.8-alpha")
        self.root.write(reviewed(self.text).replace("## Known issues\n\n", "## Known issues\n\nCarried note.\n\n", 1), "0.0.8-alpha")
        self.assertTrue(notes.known_issues_seed(self.root.path, "0.0.8-alpha").startswith("Carried note."))

    def test_generation_is_repeatable(self) -> None:
        self.assertEqual(self.text, self.root.render())

    def test_there_is_nothing_to_generate_without_fragments_or_with_a_malformed_one(self) -> None:
        with self.assertRaisesRegex(notes.NotesError, "no fragment"):
            Root(self, fragments={}).render()
        with self.assertRaises(notes.NotesError):
            Root(self, fragments={"bad.md": "Wrong\n\n- x\n"}).render()

    def test_an_unknown_placeholder_or_a_missing_template_is_refused(self) -> None:
        template = self.root.path / notes.NOTES_DIRECTORY / notes.TEMPLATE
        template.write_text(template.read_text(encoding="utf-8") + "\n{{surprise}}\n", encoding="utf-8")
        with self.assertRaisesRegex(notes.NotesError, "unknown placeholders"):
            self.root.render()
        template.unlink()
        with self.assertRaisesRegex(notes.NotesError, "could not read"):
            self.root.render()

    def test_a_stable_version_has_no_signing_disclosure_yet(self) -> None:
        with self.assertRaisesRegex(notes.NotesError, "no signing disclosure"):
            self.root.render("1.0.0")

    def test_a_malformed_version_is_refused(self) -> None:
        for version in ("", "0.0.7", "latest", "../x", "0.0.7-alpha/.."):
            with self.subTest(version=version), self.assertRaises(ValueError):
                self.root.render(version)


class CheckTests(unittest.TestCase):
    def setUp(self) -> None:
        self.draft = Root(self).render()
        self.final = reviewed(self.draft)

    def refused(self, text: str, expected: str, **options: object) -> None:
        found = problems(text, **options)
        self.assertTrue(any(expected in problem for problem in found), (expected, found))

    def test_a_draft_fails_until_a_person_removes_the_marker(self) -> None:
        self.refused(self.draft, "DRAFT marker")
        self.assertEqual(problems(self.draft, allow_draft=True), [])
        self.assertEqual(problems(self.final), [])

    def test_a_draft_marker_anywhere_in_the_file_counts(self) -> None:
        self.refused(self.final.replace("## Known issues\n\n", "## Known issues\n\nDRAFT text\n\n", 1), "DRAFT marker")
        self.assertEqual(problems(self.final.replace("## Known issues\n\n", "## Known issues\n\nA draft idea.\n\n", 1)), [])

    def test_a_change_that_only_names_the_marker_or_the_file_scheme_passes(self) -> None:
        root = Root(self, {"mentions.md": "Fixed\n\n- A draft with a `DRAFT` marker is refused, and a `file://` link "
                                          "or a file:// address opens no program.\n"})
        text = reviewed(root.render())
        self.assertIn("`file://` link", text)
        self.assertEqual(problems(text), [])
        for path in ("`file:///x`", "file://host/share", "`/home/someone/x`"):
            with self.subTest(path=path):
                self.refused(text.replace("## Known issues\n\n", f"## Known issues\n\nSee {path} now.\n\n", 1),
                             "local path")

    def test_a_release_too_large_to_quote_is_condensed_until_it_can_ship(self) -> None:
        detail = "More detail follows. " * 40
        for count, first, kept, gone in (
            (20, "Change {} is here.", "More detail follows.", "The full text of every change"),
            (120, "Change {} is here.", "- Change 7 is here.\n", "More detail follows."),
            (400, "Change {} is " + "very " * 40 + "long.", "- Added: 400\n", "### Added"),
        ):
            with self.subTest(count=count):
                root = Root(self, {f"change-{n:03}.md": f"Added\n\n- {first.format(n)} {detail}\n" for n in range(count)})
                text = reviewed(root.render())
                self.assertEqual(problems(text), [])
                changes = text.split("## Changes by category\n\n")[1].split("\n## ")[0]
                self.assertIn(kept, changes)
                self.assertNotIn(gone, changes)

    def test_a_missing_or_reordered_section_is_refused(self) -> None:
        for name in notes.SECTIONS:
            with self.subTest(missing=name):
                heading = f"## {name}\n"
                self.refused(self.final.replace(heading, "", 1), "download section" if name == "Choose your download"
                             else "the sections must be")
        swapped = self.final.replace("## Known issues", "## TMP").replace("## Upgrade and roll back", "## Known issues") \
            .replace("## TMP", "## Upgrade and roll back")
        self.refused(swapped, "the sections must be")
        self.refused(self.final + "\n## Extra\n\ntext\n", "the sections must be")

    def test_zero_or_six_highlights_are_refused(self) -> None:
        bullets = [line for line in self.final.split("\n") if line.startswith("- ") and "Reject" in line or "Drop" in line]
        highlights = dict(notes.sections_of(self.final)[0])["Highlights"]
        self.refused(self.final.replace(highlights, ""), "between 1 and 5 highlights")
        six = highlights + "\n- A sixth highlight."
        self.refused(self.final.replace(highlights, six), "between 1 and 5 highlights")
        self.assertTrue(bullets)

    def test_a_highlight_longer_than_a_debian_bullet_is_refused(self) -> None:
        highlights = dict(notes.sections_of(self.final)[0])["Highlights"]
        self.refused(self.final.replace(highlights, "- " + "x" * 301), "longer than 300")
        self.assertEqual(problems(self.final.replace(highlights, "- " + "x" * 300)), [])

    def test_a_wrong_download_link_or_changed_guide_text_is_refused(self) -> None:
        self.refused(self.final.replace("releases/download/v0.0.7-alpha/", "releases/download/v0.0.6-alpha/", 1),
                     "download section must equal")
        self.refused(self.final.replace("Check your processor", "Check your CPU", 1), "download section must equal")
        self.refused(self.final.replace("## Choose your download", "## Choose your download\n\nExtra.", 1), "download section")

    def test_an_oversized_file_is_refused(self) -> None:
        self.refused(self.final.replace("## Known issues\n\n", "## Known issues\n\n" + "filler line\n" * 6000, 1), "publisher rejects")

    def test_a_changed_signing_upgrade_or_key_section_is_refused(self) -> None:
        self.refused(self.final.replace("Windows packages are unsigned.", "Windows packages are signed.", 1), "signing section")
        self.refused(self.final.replace("**Windows packages are unsigned. macOS is not notarized.**", ""), "signing section")
        self.refused(self.final.replace("Updates are explicit downloads:", "Updates are automatic:", 1), "upgrade section")
        self.refused(self.final.replace(notes.PUBLIC_KEY, "RWAAAA" + notes.PUBLIC_KEY[6:], 1), "public key")
        self.assertEqual(problems(self.final, public_key=notes.PUBLIC_KEY), [])
        self.refused(self.final, "public key", public_key="RWBBBB" + notes.PUBLIC_KEY[6:])

    def test_a_declared_rollback_break_is_one_more_upgrade_paragraph(self) -> None:
        sentence = "Releases before this one cannot read the new list."
        declared = self.final.replace(notes.UPGRADE_TEXT, notes.UPGRADE_TEXT + notes.ROLLBACK_PREFIX + sentence, 1)
        self.assertEqual(problems(declared), [])
        for more in (notes.ROLLBACK_PREFIX, notes.ROLLBACK_PREFIX + "Two.\n\nParagraphs.",
                     "\n\nAnother claim that was never declared."):
            self.refused(self.final.replace(notes.UPGRADE_TEXT, notes.UPGRADE_TEXT + more, 1), "upgrade section")
        rewritten = "Nothing needs to be done when upgrading from any earlier release."
        self.refused(self.final.replace(notes.UPGRADE_TEXT, rewritten, 1), "upgrade section")

    def test_the_rollback_paragraph_comes_from_the_declaration_for_the_previous_release(self) -> None:
        root = Root(self)
        sentence = "Releases before this one cannot read the new list."
        compat = root.path / "tests/fixtures/config-roundtrip/compat.json"
        compat.parent.mkdir(parents=True)

        def declare(previous: str | None) -> None:
            compat.write_text(json.dumps({"schema": 1, "previous_release": previous, "removed_settings": [],
                                          "downgrade_breaks": sentence if previous else None}), encoding="utf-8")

        declare(root.legacy_version)
        self.assertIn(notes.UPGRADE_TEXT + notes.ROLLBACK_PREFIX + sentence + "\n", root.render())
        for previous in ("0.0.1-alpha", None):
            declare(previous)
            self.assertNotIn(sentence, root.render())
        compat.write_text("{}", encoding="utf-8")
        with self.assertRaises(notes.NotesError):
            root.render()

    def test_an_empty_known_issues_or_changes_section_is_refused(self) -> None:
        sections = dict(notes.sections_of(self.final)[0])
        self.refused(self.final.replace(sections["Known issues"], ""), "known issues section is empty")
        self.refused(self.final.replace(sections["Changes by category"], ""), "changes section is empty")

    def test_the_compare_line_must_end_at_this_releases_tag(self) -> None:
        self.refused(self.final.replace("...v0.0.7-alpha", "...v0.0.8-alpha"), "compare link")
        self.refused(self.final.replace("Compare with the previous release:", "See"), "compare link")
        no_earlier = self.final.replace(dict(notes.sections_of(self.final)[0])["Full changelog"], notes.compare_text(VERSION, None))
        self.assertEqual(problems(no_earlier), [])

    def test_links_must_be_absolute_https_or_anchors(self) -> None:
        for target in ("../docs/a.md", "docs/a.md", "http://example.test/a", "ftp://example.test/a",
                       "https://user:pass@example.test/a", "javascript:alert(1)"):
            with self.subTest(target=target):
                self.refused(self.final.replace("## Known issues\n\n", f"## Known issues\n\n[x]({target})\n\n", 1), "must be an absolute https link")
        self.assertEqual(problems(self.final.replace("## Known issues\n\n", "## Known issues\n\n[x](#known-issues) and [y](https://example.test/a)\n\n", 1)), [])

    def test_local_paths_and_leftover_placeholders_are_refused(self) -> None:
        for path in ("C:\\Users\\someone\\x", "/home/someone/x", "/Users/someone/x", "/tmp/x", "file:///x"):
            with self.subTest(path=path):
                self.refused(self.final.replace("## Known issues\n\n", f"## Known issues\n\nSee {path} now.\n\n", 1), "local path")
        self.refused(self.final.replace("## Known issues\n\n", "## Known issues\n\n{{highlights}}\n\n", 1), "placeholder")

    def test_encoding_and_framing_problems_are_refused(self) -> None:
        self.refused("\ufeff" + self.final, "byte-order mark")
        self.refused(self.final.replace("\n", "\r\n"), "LF line endings")
        self.refused(self.final.replace("## Known issues\n\n", "## Known issues\n\nbad\x1b[31m\n\n", 1), "control or bidirectional")
        self.refused(self.final.replace("## Known issues\n\n", "## Known issues\n\nbad \u202e\n\n", 1), "control or bidirectional")
        self.refused(self.final.rstrip("\n"), "end with a newline")
        self.refused(self.final.replace(f"# Automexia Terminal {VERSION}", "# Automexia Terminal 0.0.9-alpha", 1), "first line")

    def test_notes_without_the_current_format_pass_only_as_legacy(self) -> None:
        legacy = (REPOSITORY / notes_path(Root(self).legacy_version)).read_text(encoding="utf-8")
        version = Root(self).legacy_version
        self.assertTrue(notes.check_text(legacy, version))
        self.assertEqual(notes.check_text(legacy, version, allow_legacy=True), [])
        broken = legacy.replace("## Signing and verification", "## Signing")
        self.assertTrue(notes.check_text(broken, version, allow_legacy=True))
        wrong_guide = legacy.replace("Check your processor", "Check your CPU", 1)
        self.assertTrue(notes.check_text(wrong_guide, version, allow_legacy=True))

    def test_a_stable_version_cannot_pass_until_its_signing_disclosure_exists(self) -> None:
        self.assertTrue(notes.check_text(self.final.replace(VERSION, "1.0.0"), "1.0.0"))


class FileAndCommandTests(unittest.TestCase):
    def test_generate_writes_the_file_and_never_overwrites_a_reviewed_one(self) -> None:
        root = Root(self)
        code, out, err = root.run("generate", "--version", VERSION, "--previous-tag", "v" + root.legacy_version)
        self.assertEqual((code, err), (0, ""))
        self.assertIn(f"Drafted {notes_path(VERSION)}", out)
        path = root.path / notes_path(VERSION)
        before = path.read_bytes()
        code, _, err = root.run("generate", "--version", VERSION, "--previous-tag", "v" + root.legacy_version)
        self.assertEqual(code, 1)
        self.assertIn("exists", err)
        self.assertEqual(path.read_bytes(), before)

    def test_a_synthetic_next_version_generates_fails_check_as_a_draft_and_passes_once_reviewed(self) -> None:
        root = Root(self)
        self.assertEqual(root.run("generate", "--version", VERSION, "--previous-tag", "v" + root.legacy_version)[0], 0)
        code, _, err = root.run("check", "--version", VERSION)
        self.assertEqual(code, 1)
        self.assertIn("DRAFT marker", err)
        self.assertEqual(root.run("check", "--version", VERSION, "--allow-draft")[0], 0)
        path = root.path / notes_path(VERSION)
        path.write_text(reviewed(path.read_text(encoding="utf-8")), encoding="utf-8", newline="\n")
        code, out, _ = root.run("check", "--version", VERSION)
        self.assertEqual(code, 0)
        self.assertIn(f"the release notes of {VERSION} are ready", out)

    def test_check_without_a_version_reads_the_workspace_version(self) -> None:
        root = Root(self)
        root.write(reviewed(root.render()))
        with mock.patch.object(notes, "workspace_version", return_value=VERSION):
            self.assertEqual(root.run("check")[0], 0)
        with mock.patch.object(notes, "workspace_version", return_value="0.0.9-alpha"):
            code, _, err = root.run("check")
        self.assertEqual(code, 1)
        self.assertIn("could not read", err)

    def test_a_missing_or_oversized_or_non_utf8_file_is_a_clear_error(self) -> None:
        root = Root(self)
        self.assertIn("could not read", root.run("check", "--version", VERSION)[2])
        (root.path / notes_path(VERSION)).write_bytes(b"x" * (notes.MAX_BYTES * 2 + 1))
        self.assertIn("far larger", root.run("check", "--version", VERSION)[2])
        (root.path / notes_path(VERSION)).write_bytes(b"\xff\xfe")
        self.assertIn("not strict UTF-8", root.run("check", "--version", VERSION)[2])

    def test_check_all_accepts_legacy_notes_and_drafts_and_names_every_bad_file(self) -> None:
        root = Root(self)
        root.write(root.render())
        code, out, err = root.run("check", "--all")
        self.assertEqual((code, err), (0, ""))
        self.assertIn("2 release notes files and the template are valid", out)
        root.write(root.render().replace("## Upgrade and roll back", "## Upgrade"), "0.0.8-alpha")
        (root.path / notes.NOTES_DIRECTORY / "random.md").write_text("# x\n", encoding="utf-8")
        code, _, err = root.run("check", "--all")
        self.assertEqual(code, 1)
        self.assertIn("0.0.8-alpha.md", err)
        self.assertIn("random.md is not named <version>.md", err)

    def test_the_template_must_keep_every_section_and_placeholder(self) -> None:
        root = Root(self)
        template = root.path / notes.NOTES_DIRECTORY / notes.TEMPLATE
        original = template.read_text(encoding="utf-8")
        for old, new, expected in (
            ("## Known issues\n\n{{known_issues}}\n\n", "", "sections"),
            ("{{download_guide}}", "", "placeholders"),
            (notes.FORMAT_MARKER, "", "must carry"),
        ):
            with self.subTest(removed=old[:20]):
                template.write_text(original.replace(old, new, 1), encoding="utf-8")
                with self.assertRaisesRegex(notes.NotesError, expected):
                    notes.check_template(root.path)
        template.unlink()
        self.assertEqual(root.run("check", "--all")[0], 1)

    def test_highlights_prints_the_lines_a_debian_changelog_takes(self) -> None:
        root = Root(self)
        root.write(root.render())
        code, out, _ = root.run("highlights", "--version", VERSION)
        self.assertEqual(code, 0)
        self.assertEqual(out.splitlines()[0], "Reject hostile paths in imports.")
        self.assertNotIn("DRAFT", out)
        self.assertEqual(len(out.splitlines()), 5)
        self.assertEqual(notes.highlights_of(reviewed(root.render())), out.splitlines())

    def test_a_malformed_version_on_the_command_line_is_an_error_not_a_traceback(self) -> None:
        root = Root(self)
        for arguments in (("generate", "--version", "../x"), ("check", "--version", "latest"), ("highlights", "--version", "")):
            with self.subTest(arguments=arguments):
                self.assertEqual(root.run(*arguments)[0], 1)


class RealRepositoryTests(unittest.TestCase):
    def test_every_notes_file_and_the_template_in_this_repository_are_valid(self) -> None:
        count = notes.check_all(REPOSITORY)
        self.assertGreaterEqual(count, 1)

    def test_the_old_single_notes_page_is_only_a_pointer(self) -> None:
        pointer = (REPOSITORY / "docs/public-release/FIRST-ALPHA-NOTES.md").read_text(encoding="utf-8")
        self.assertLess(len(pointer), 1500)
        self.assertNotIn("## Choose your download", pointer)
        self.assertIn("notes/", pointer)

    def test_the_repository_validation_runs_the_notes_check(self) -> None:
        import validate_repository

        text = Path(validate_repository.__file__).read_text(encoding="utf-8")
        self.assertIn("check_release_notes", text)


if __name__ == "__main__":
    unittest.main()
