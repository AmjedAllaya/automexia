#!/usr/bin/env python3
"""Tests for the release train pull request gate: allowed paths, generator equality and real git history."""

from __future__ import annotations

import contextlib
import io
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

import release_train as train
import train_fixture as fixture
import train_gate as gate
import train_prepare as prepare
from train_fixture import AFTER, NEW, OLD_TAGS, PREVIOUS_TAG

NOTES = f"docs/public-release/notes/{NEW}.md"
DEBIAN = "packaging/linux/changelog.Debian"


class Case(unittest.TestCase):
    """A prepared pull request as two directories, which each test then damages in one way."""

    fragments: dict[str, str] | None = None

    def setUp(self) -> None:
        self.base = fixture.make_base(self, self.fragments)
        self.prepared = prepare.build(self.base, fixture.make_plan(), OLD_TAGS, PREVIOUS_TAG)
        self.head = fixture.copy_tree(self.base, self)
        fixture.apply_files(self.prepared.files, self.prepared.deletions, self.head)

    def check(self, branch: str | None = None, tags: list[str] | None = None) -> list[str]:
        return gate.check(self.base, fixture.DirectorySource(self.base, self.head, tags), branch or f"train/{NEW}")

    def edit(self, relative: str, old: str, new: str, root: Path | None = None) -> None:
        path = (root or self.head) / relative
        text = path.read_text(encoding="utf-8")
        self.assertIn(old, text, f"{relative} has no {old!r}")
        path.write_text(text.replace(old, new, 1), encoding="utf-8", newline="\n")

    def write(self, relative: str, text: str = "x\n") -> None:
        path = self.head / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8", newline="\n")

    def assertProblem(self, problems: list[str], *fragments: str) -> None:
        self.assertTrue(any(all(piece in item for piece in fragments) for item in problems),
                        f"no problem mentions {fragments}: {problems}")


class AcceptedChangeTests(Case):
    def test_a_pristine_preparation_passes_with_no_problem(self) -> None:
        self.assertEqual(self.check(), [])

    def test_the_change_is_exactly_the_files_the_preparation_writes_and_the_fragments_it_consumes(self) -> None:
        changed = {path: status for status, path in fixture.DirectorySource(self.base, self.head).changed()}
        self.assertEqual({path for path, status in changed.items() if status != "D"}, set(self.prepared.files))
        self.assertEqual({path for path, status in changed.items() if status == "D"}, set(self.prepared.deletions))

    def test_rewriting_the_highlights_in_the_notes_and_the_debian_bullets_is_the_reviewers_job_and_passes(self) -> None:
        text = (self.head / NOTES).read_text(encoding="utf-8")
        reviewed = "\n".join(line.replace("- DRAFT: ", "- ") for line in text.split("\n") if not line.startswith("<!-- DRAFT"))
        (self.head / NOTES).write_text(reviewed, encoding="utf-8", newline="\n")
        self.edit(DEBIAN, "  * Add the tab strip.", "  * Add a scrolling tab strip.")
        self.assertEqual(self.check(), [])

    def test_editing_only_the_known_issues_passes(self) -> None:
        text = (self.head / NOTES).read_text(encoding="utf-8")
        self.assertIn("## Known issues", text)
        self.edit(NOTES, "## Known issues\n", "## Known issues\n\nThe tab strip does not scroll on Wayland yet.\n")
        self.assertEqual(self.check(), [])

    def test_the_gate_reads_the_base_the_branch_was_cut_from_not_whatever_the_head_holds(self) -> None:
        self.edit("changes/add-tab-strip.md", "- Add the tab strip.", "- Add a different tab strip.", self.base)
        self.assertProblem(self.check(), "CHANGELOG.md differs")


class ForbiddenPathTests(Case):
    def test_any_file_outside_the_release_preparation_is_rejected_by_name(self) -> None:
        refused = "may not change"
        for path, reason in ((".github/workflows/ci.yml", refused), ("tools/ci/check_pr_policy.py", refused),
                             ("tools/xtask/src/main.rs", refused), ("shell-integration/bash.sh", refused),
                             ("packaging/linux/postinst", refused), ("src/lib.rs", refused),
                             ("docs/INSTALLATION.md", refused), ("changes/sub/deep.md", refused),
                             ("docs/public-release/notes/9.9.9-alpha.md", refused),
                             ("changes/README.md", "may only be deleted")):
            with self.subTest(path=path):
                self.write(path)
                self.assertProblem(self.check(), path, reason)
                (self.head / path).unlink()

    def test_a_modified_version_free_document_or_workflow_cannot_ride_along(self) -> None:
        self.edit("README.md", "\n", "\n\nHidden change.\n")
        problems = self.check()
        self.assertProblem(problems, "README.md", "may not change")

    def test_a_fragment_may_only_be_deleted_never_added(self) -> None:
        self.write("changes/new-late-fragment.md", "Fixed\n\n- Fix something late.\n")
        self.assertProblem(self.check(), "changes/new-late-fragment.md", "may only be deleted")

    def test_wrong_statuses_are_named(self) -> None:
        (self.base / NOTES).parent.mkdir(parents=True, exist_ok=True)
        (self.base / NOTES).write_text("older\n", encoding="utf-8", newline="\n")
        self.assertProblem(self.check(), NOTES, "must be added, not modified")
        (self.head / "CHANGELOG.md").unlink()
        self.assertProblem(self.check(), "CHANGELOG.md", "must be modified, not deleted")
        (self.head / "Cargo.lock").unlink()
        self.assertProblem(self.check(), "Cargo.lock", "must be modified, not deleted")

    def test_every_problem_is_reported_not_only_the_first(self) -> None:
        self.write(".github/workflows/ci.yml")
        self.write("tools/ci/evil.py")
        self.edit("CHANGELOG.md", "Add the tab strip.", "Add the tab strip. Also more.")
        problems = self.check()
        self.assertProblem(problems, ".github/workflows/ci.yml")
        self.assertProblem(problems, "tools/ci/evil.py")
        self.assertProblem(problems, "CHANGELOG.md differs")
        self.assertGreaterEqual(len(problems), 3)


class GeneratorEqualityTests(Case):
    def test_a_changed_dependency_pin_a_lock_entry_or_the_workspace_version_is_caught(self) -> None:
        for relative, old, new in (
            ("librio-wasm/Cargo.toml", f'version = "{NEW}"', 'version = "0.0.1-alpha"'),
            ("Cargo.lock", f'version = "{NEW}"', f'version = "{AFTER}"'),
            ("fuzz/Cargo.lock", f'version = "{NEW}"', f'version = "{AFTER}"'),
        ):
            with self.subTest(file=relative):
                text = (self.head / relative).read_text(encoding="utf-8")
                (self.head / relative).write_text(text.replace(old, new, 1), encoding="utf-8", newline="\n")
                self.assertTrue(self.check(), relative)
                (self.head / relative).write_text(text, encoding="utf-8", newline="\n")
        self.assertEqual(self.check(), [])

    def test_a_branch_whose_cargo_version_disagrees_with_its_name_is_rejected(self) -> None:
        self.assertProblem(self.check(branch=f"train/{AFTER}"), f"names {AFTER}", f"Cargo.toml says {NEW}")

    def test_a_manifest_the_version_bump_does_not_touch_cannot_be_edited_at_all(self) -> None:
        import version_bump

        untouched = [path for path in version_bump.Tree(self.base).manifests if path not in self.prepared.files]
        self.assertTrue(untouched, "the fixture needs a manifest without a version pin")
        for path in untouched[:3]:
            with self.subTest(file=path):
                text = (self.head / path).read_text(encoding="utf-8")
                (self.head / path).write_text(text + '\n[dependencies]\nevil = "1"\n', encoding="utf-8", newline="\n")
                self.assertProblem(self.check(), path, "does not change it")
                (self.head / path).write_text(text, encoding="utf-8", newline="\n")

    def test_a_version_file_that_was_left_unchanged_is_named(self) -> None:
        shutil.copyfile(self.base / "Cargo.lock", self.head / "Cargo.lock")
        self.assertProblem(self.check(), "Cargo.lock", "must change with the version bump")

    def test_an_edited_older_debian_entry_or_a_second_new_entry_is_rejected(self) -> None:
        self.edit(DEBIAN, "unstable; urgency=medium", "unstable; urgency=high", self.head)
        text = (self.head / DEBIAN).read_text(encoding="utf-8")
        older = (self.base / DEBIAN).read_text(encoding="utf-8")
        (self.head / DEBIAN).write_text(text.replace(older, older.replace("  * ", "  * Edited: ", 1)), encoding="utf-8", newline="\n")
        self.assertProblem(self.check(), DEBIAN, "only by one new entry")

    def test_a_debian_entry_without_bullets_is_rejected(self) -> None:
        text = (self.head / DEBIAN).read_text(encoding="utf-8")
        head, rest = text.split("\n\n -- ", 1)
        (self.head / DEBIAN).write_text(head.split("\n\n")[0] + "\n\n\n -- " + rest, encoding="utf-8", newline="\n")
        self.assertProblem(self.check(), "no bullet")

    def test_a_metainfo_date_that_differs_from_the_debian_date_is_rejected(self) -> None:
        metainfo = next(path for path in self.prepared.files if path.endswith(".metainfo.xml"))
        self.edit(metainfo, f'date="{fixture.DATE}"', 'date="2099-01-03"')
        self.assertProblem(self.check(), "differs from what the version bump writes")

    def test_a_changed_changelog_is_rejected_with_the_assemblers_name(self) -> None:
        self.edit("CHANGELOG.md", f"## [{NEW}] - {fixture.DATE}", f"## [{NEW}] - 2099-01-03")
        self.assertProblem(self.check(), "CHANGELOG.md differs from the changelog the assembler writes")

    def test_an_unconsumed_fragment_or_a_deleted_extra_file_is_named(self) -> None:
        (self.head / "changes").mkdir(exist_ok=True)
        self.write("changes/fix-resize.md", (self.base / "changes" / "fix-resize.md").read_text(encoding="utf-8"))
        self.assertProblem(self.check(), "changes/fix-resize.md", "should be consumed but is not deleted")


class FragmentFolderTests(Case):
    fragments = {**fixture.FRAGMENTS, "README.md": "# Fragments\n\nWrite one per change.\n"}

    def test_the_folder_readme_survives_and_deleting_it_is_rejected(self) -> None:
        self.assertEqual(self.check(), [])
        (self.head / "changes" / "README.md").unlink()
        self.assertProblem(self.check(), "changes/README.md", "is deleted but is not a consumed fragment")


class BranchAndVersionTests(Case):
    def test_only_a_train_branch_with_a_release_version_is_a_release_pull_request(self) -> None:
        self.assertEqual(self.check(branch="feature/x"), [f"the branch must start with {gate.BRANCH_PREFIX}"])
        self.assertEqual(self.check(branch="release/" + NEW), [f"the branch must start with {gate.BRANCH_PREFIX}"])
        self.assertProblem(self.check(branch="train/latest"), "not a release version")
        self.assertProblem(self.check(branch="train/1.2"), "not a release version")
        self.assertProblem(self.check(branch="train/"), "not a release version")

    def test_a_version_that_is_not_newer_than_a_published_tag_is_rejected(self) -> None:
        self.assertProblem(self.check(tags=[*OLD_TAGS, f"v{AFTER}"]), "not newer")

    def test_a_missing_or_malformed_workspace_version_is_reported_not_raised(self) -> None:
        (self.head / "Cargo.toml").write_text("[workspace]\n", encoding="utf-8")
        self.assertProblem(self.check(), "[workspace.package] version")
        (self.head / "Cargo.toml").write_text("not = toml = [", encoding="utf-8")
        self.assertProblem(self.check(), "[workspace.package] version")
        (self.head / "Cargo.toml").unlink()
        self.assertProblem(self.check(), "Cargo.toml is missing")


class MalformedSourceTests(Case):
    def test_a_change_that_lists_one_path_twice_is_reported(self) -> None:
        class Doubled(fixture.DirectorySource):
            def changed(self) -> list[tuple[str, str]]:
                return [*super().changed(), ("M", "CHANGELOG.md")]

        problems = gate.check(self.base, Doubled(self.base, self.head), f"train/{NEW}")
        self.assertProblem(problems, "listed twice")


class MalformedBaseTests(Case):
    def test_malformed_fragments_in_the_cut_commit_are_reported_as_such(self) -> None:
        (self.base / "changes" / "oops.md").write_text("Everything\n\n- Add something.\n", encoding="utf-8")
        self.assertProblem(self.check(), "fragments of the commit the branch was cut from are malformed")


class ReleaseNotesTests(Case):
    def test_missing_notes_are_reported(self) -> None:
        (self.head / NOTES).unlink()
        self.assertProblem(self.check(), NOTES, "is missing")

    def test_notes_that_break_their_own_check_are_reported_with_the_file_name(self) -> None:
        self.edit(NOTES, f"# Automexia Terminal {NEW}", "# Automexia Terminal 9.9.9-alpha")
        self.assertProblem(self.check(), NOTES, "first line")
        self.edit(NOTES, "9.9.9-alpha", NEW)
        self.edit(NOTES, "## Upgrade", "## Upgrade and more")
        self.assertProblem(self.check(), NOTES, "sections must be")

    def test_notes_with_a_link_that_is_not_https_or_with_a_local_path_are_reported(self) -> None:
        self.edit(NOTES, "## Known issues\n", "## Known issues\n\nSee [x](http://example.invalid/a) and /home/someone/file.\n")
        problems = self.check()
        self.assertProblem(problems, "http://example.invalid/a")
        self.assertProblem(problems, "local path")


@unittest.skipUnless(shutil.which("git"), "git is required for the history tests")
class GitHistoryTests(Case):
    """The same checks over real git objects, including a default branch that moved after the cut."""

    def git(self, root: Path, *args: str) -> str:
        done = subprocess.run(["git", "-C", str(root), "-c", "user.name=Example Author",
                               "-c", "user.email=author@example.invalid", "-c", "commit.gpgsign=false",
                               "-c", "core.autocrlf=false", *args], capture_output=True, text=True, check=False)
        self.assertEqual(done.returncode, 0, done.stderr)
        return done.stdout.strip()

    def setUp(self) -> None:
        super().setUp()
        self.repo = fixture.copy_tree(self.base, self)
        self.git(self.repo, "init", "-q", "-b", "main")
        self.git(self.repo, "add", "-A")
        self.git(self.repo, "commit", "-q", "-m", "base")
        self.cut = self.git(self.repo, "rev-parse", "HEAD")
        for tag in OLD_TAGS:
            self.git(self.repo, "tag", tag)
        self.git(self.repo, "checkout", "-q", "-b", f"train/{NEW}")
        fixture.apply_files(self.prepared.files, self.prepared.deletions, self.repo)
        self.git(self.repo, "add", "-A")
        self.git(self.repo, "commit", "-q", "-m", f"chore(release): {NEW}")
        self.tip = self.git(self.repo, "rev-parse", "HEAD")
        self.git(self.repo, "checkout", "-q", "main")

    def advance_main(self) -> str:
        (self.repo / "later.txt").write_text("a later change\n", encoding="utf-8")
        self.git(self.repo, "add", "later.txt")
        self.git(self.repo, "commit", "-q", "-m", "a later change on main")
        return self.git(self.repo, "rev-parse", "HEAD")

    def run_gate(self, base: str, head: str, branch: str | None = None) -> tuple[int, str, str]:
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = gate.main(["--root", str(self.repo), "--base", base, "--head", head,
                              "--branch", branch or f"train/{NEW}"])
        return code, out.getvalue(), err.getvalue()

    def test_the_source_reports_the_cut_the_changed_paths_the_head_text_and_the_published_tags(self) -> None:
        source = gate.GitSource(self.repo, self.cut, self.tip)
        self.assertEqual(source.origin, self.cut)
        directory = fixture.DirectorySource(self.base, self.head)
        self.assertEqual(sorted(source.changed(), key=lambda item: item[1]), directory.changed())
        self.assertEqual(source.head_text("CHANGELOG.md"), self.prepared.files["CHANGELOG.md"])
        self.assertIsNone(source.head_text("no/such/file"))
        self.assertEqual(set(OLD_TAGS) - set(source.tags()), set())

    def test_a_clean_preparation_passes_the_command_line_gate(self) -> None:
        code, out, err = self.run_gate(self.cut, self.tip)
        self.assertEqual((code, err), (0, ""))
        self.assertIn(f"for {NEW} changes only what the release preparation writes", out)

    def test_a_default_branch_that_moved_after_the_cut_does_not_fail_the_gate(self) -> None:
        later = self.advance_main()
        code, _, err = self.run_gate(later, self.tip)
        self.assertEqual((code, err), (0, ""))
        self.assertEqual(gate.GitSource(self.repo, later, self.tip).origin, self.cut)

    def test_a_commit_that_adds_a_workflow_fails_the_gate_and_names_it(self) -> None:
        self.git(self.repo, "checkout", "-q", f"train/{NEW}")
        (self.repo / ".github" / "workflows").mkdir(parents=True)
        (self.repo / ".github" / "workflows" / "evil.yml").write_text("name: evil\n", encoding="utf-8")
        self.git(self.repo, "add", "-A")
        self.git(self.repo, "commit", "-q", "-m", "extra")
        evil = self.git(self.repo, "rev-parse", "HEAD")
        code, _, err = self.run_gate(self.cut, evil)
        self.assertEqual(code, 1)
        self.assertIn(".github/workflows/evil.yml", err)
        self.assertIn("The release train gate found problems", err)

    def test_a_reviewers_follow_up_commit_that_only_edits_the_notes_passes(self) -> None:
        self.git(self.repo, "checkout", "-q", f"train/{NEW}")
        path = self.repo / NOTES
        text = path.read_text(encoding="utf-8").replace("- DRAFT: ", "- ")
        path.write_text(text, encoding="utf-8", newline="\n")
        self.git(self.repo, "commit", "-q", "-am", "Review the highlights")
        reviewed = self.git(self.repo, "rev-parse", "HEAD")
        self.assertEqual(self.run_gate(self.cut, reviewed)[0], 0)

    def test_the_temporary_checkout_and_its_worktree_registration_are_removed(self) -> None:
        source = gate.GitSource(self.repo, self.cut, self.tip)
        with source.base_checkout() as base:
            self.assertTrue((base / "Cargo.toml").is_file())
            self.assertFalse((base / "docs" / "public-release" / "notes" / f"{NEW}.md").exists())
            self.assertTrue((base / "changes" / "fix-resize.md").is_file())
            location = base.parent
        self.assertFalse(location.exists())
        self.assertEqual(self.git(self.repo, "worktree", "list", "--porcelain").count("worktree "), 1)

    def test_bad_arguments_and_unrelated_histories_are_errors_with_status_2(self) -> None:
        for base, head in (("main", self.tip), (self.cut, "HEAD"), ("1" * 40, self.tip)):
            with self.subTest(base=base, head=head):
                code, _, err = self.run_gate(base, head)
                self.assertEqual(code, 2)
                self.assertIn("train_gate: error:", err)
        self.git(self.repo, "checkout", "-q", "--orphan", "other")
        self.git(self.repo, "commit", "-q", "--allow-empty", "-m", "unrelated")
        unrelated = self.git(self.repo, "rev-parse", "HEAD")
        code, _, err = self.run_gate(unrelated, self.tip)
        self.assertEqual(code, 2)
        self.assertIn("merge-base failed", err)

    def test_a_directory_that_is_not_a_repository_is_an_error(self) -> None:
        with tempfile.TemporaryDirectory() as empty:
            out, err = io.StringIO(), io.StringIO()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                code = gate.main(["--root", empty, "--base", self.cut, "--head", self.tip, "--branch", f"train/{NEW}"])
        self.assertEqual(code, 2)
        self.assertIn("train_gate: error:", err.getvalue())
        self.assertNotIn(empty, err.getvalue())

    def test_a_long_list_of_problems_is_cut_off_with_a_count(self) -> None:
        self.git(self.repo, "checkout", "-q", f"train/{NEW}")
        for index in range(gate.MAX_PROBLEMS_SHOWN + 5):
            (self.repo / f"stray-{index}.txt").write_text("x\n", encoding="utf-8")
        self.git(self.repo, "add", "-A")
        self.git(self.repo, "commit", "-q", "-m", "many")
        many = self.git(self.repo, "rev-parse", "HEAD")
        code, _, err = self.run_gate(self.cut, many)
        self.assertEqual(code, 1)
        self.assertIn("and 5 more", err)
        self.assertEqual(sum(1 for line in err.splitlines() if line.startswith("- ")), gate.MAX_PROBLEMS_SHOWN + 1)


class ProtectionConsistencyTests(unittest.TestCase):
    def test_the_train_branch_prefix_matches_the_plan_and_never_collides_with_a_release_branch(self) -> None:
        self.assertEqual(gate.BRANCH_PREFIX, train.TRAIN_BRANCH_PREFIX)
        self.assertEqual(prepare.BRANCH_PREFIX, train.TRAIN_BRANCH_PREFIX)
        self.assertFalse(gate.BRANCH_PREFIX.startswith("release/"))

    def test_no_workflow_but_the_gate_treats_a_train_branch_as_a_release_or_other_special_branch(self) -> None:
        sample = f"train/{NEW}"
        pattern = re.compile(r"startsWith\(github\.(?:head_ref|event\.pull_request\.head\.ref),\s*'([^']*)'\)")
        found = 0
        for path in sorted((fixture.REPOSITORY_ROOT / ".github" / "workflows").glob("*.yml")):
            for literal in pattern.findall(path.read_text(encoding="utf-8")):
                found += 1
                if sample.startswith(literal):
                    self.assertEqual(path.name, "train-pr-gate.yml", f"{path.name} would match {sample}")
        self.assertGreaterEqual(found, 5, "the scan found too few branch tests to mean anything")

    def test_a_train_pull_request_by_the_release_bot_is_automation_with_a_conventional_title(self) -> None:
        import importlib.util

        path = Path(__file__).with_name("check_pr_policy.py")
        spec = importlib.util.spec_from_file_location("automexia_pr_policy_for_train", path)
        policy = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(policy)
        self.assertTrue(policy.is_automation_author("automexia-release-bot[bot]"))
        self.assertFalse(policy.is_automation_author("automexia-release-bot"))
        self.assertIsNotNone(policy.TITLE.fullmatch(f"chore(release): {NEW}"))

    def test_the_gate_and_prepare_workflows_name_the_tools_that_exist(self) -> None:
        workflows = fixture.REPOSITORY_ROOT / ".github" / "workflows"
        text = (workflows / "train-pr-gate.yml").read_text(encoding="utf-8")
        self.assertIn("trusted/tools/ci/train_gate.py", text)
        self.assertIn("trusted/tools/ci/release_notes.py", text)
        self.assertIn("code/tools/ci/train_prepare.py", (workflows / "release-train.yml").read_text(encoding="utf-8"))
        for tool in ("train_gate.py", "train_prepare.py", "release_notes.py"):
            self.assertTrue((fixture.REPOSITORY_ROOT / "tools" / "ci" / tool).is_file(), tool)


if __name__ == "__main__":
    unittest.main()
