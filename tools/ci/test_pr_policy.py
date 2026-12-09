#!/usr/bin/env python3
"""Unit tests for pull-request documentation update policy."""

from __future__ import annotations

import importlib.util
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


MODULE_PATH = Path(__file__).with_name("check_pr_policy.py")
SPEC = importlib.util.spec_from_file_location("automexia_pr_policy", MODULE_PATH)
if SPEC is None or SPEC.loader is None:
    raise RuntimeError("could not load pull-request policy checker")
POLICY = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(POLICY)


class PullRequestDocumentationPolicyTests(unittest.TestCase):
    def test_session_launch_and_policy_authorities_are_protected(self) -> None:
        changed = {
            ".github/BRANCH-PROTECTION.md",
            ".github/repository-protection.json",
            "apps/automexia-terminal/src/context/launch_broker.rs",
            "automexia-extension-api/src/lib.rs",
            "automexia-extension-runtime/src/lib.rs",
            "docs/SESSION-LAUNCH-BROKER.md",
            "docs/adr/0012-first-party-ssh-and-session-launch-boundary.md",
            "docs/project/adr/0012-first-party-ssh-and-session-launch-boundary.md",
            "extensions/devops-ssh/src/lib.rs",
            "tests/fixtures/session-launch/d0-d3-contract-v2.json",
            "tests/fixtures/session-launch/d0-d3-contract-v3.json",
            "tests/fixtures/session-launch/d0-d3-contract-v4.json",
            "tests/fixtures/session-launch/d0-d3-contract-v7.json",
            "tests/fixtures/session-launch/native-openssh-evidence-synthetic-v2.json",
            "tests/assurance/release-trust-policy-v1.json",
            "tests/assurance/s1-assurance-policy-v1.json",
            "tests/assurance/performance-ratchet-policy-v1.json",
            "tests/assurance/stable-release-policy-v1.json",
            "tools/ci/check_pr_policy.py",
            "tools/ci/repository_protection.py",
            "tools/ci/test_repository_protection.py",
            "tools/ci/check_session_launch_d0.py",
            "tools/ci/native_openssh_evidence.py",
            "tools/ci/test_native_openssh_evidence.py",
            "tools/ci/release_trust.py",
            "tools/ci/test_release_trust.py",
            "tools/ci/s1_assurance.py",
            "tools/ci/test_s1_assurance.py",
            "tools/ci/performance_assurance.py",
            "tools/ci/test_performance_assurance.py",
            "tools/ci/stable_release.py",
            "tools/ci/test_stable_release.py",
            "tools/xtask/src/main.rs",
        }

        self.assertEqual(POLICY.protected_paths(changed), sorted(changed))

    def test_non_authoritative_roadmap_prose_is_not_a_protected_path(self) -> None:
        changed = {"docs/ROADMAP.md", "docs/user-guide/connection-hub-and-ssh.md"}

        self.assertEqual(POLICY.protected_paths(changed), [])

    def test_independent_approvals_require_the_exact_head_commit(self) -> None:
        old = "a" * 40
        head = "b" * 40
        self.assertEqual(
            POLICY.independent_approval_logins(
                f"Alice|{head},alice|{head.upper()},PR-Author|{head},"
                f"dependabot[bot]|{head},Bob|{head},Carol|{old},"
                f"Mallory\nAPPROVAL_LOGINS=owned|{head},malformed",
                "pr-author",
                head.upper(),
            ),
            {"alice", "bob"},
        )

    def test_stale_or_missing_commit_approvals_do_not_count(self) -> None:
        old = "a" * 40
        head = "b" * 40
        self.assertEqual(
            POLICY.independent_approval_logins(
                f"Alice|{old},Bob|,Carol", "pr-author", head
            ),
            set(),
        )

    def test_release_collects_only_exact_head_approvals(self) -> None:
        workflow = (
            MODULE_PATH.parents[2] / ".github" / "workflows" / "release.yml"
        ).read_text(encoding="utf-8")

        self.assertIn("pull-requests: read", workflow)
        self.assertIn("PR_HEAD_SHA:", workflow)
        self.assertRegex(
            workflow,
            r'gh api --paginate --slurp "[^"]+/reviews" \|\s*\n'
            r'\s+python3 tools/ci/check_pr_policy.py --count-approvals',
        )
        self.assertIn(
            'python3 tools/ci/check_pr_policy.py --count-approvals "$PR_AUTHOR" "$PR_HEAD_SHA"',
            workflow,
        )
        self.assertNotIn("--slurp --jq", workflow)

    def test_review_pages_keep_only_each_humans_latest_approval_record(self) -> None:
        old = "a" * 40
        current = "b" * 40
        pages = [
            [
                {
                    "id": 1,
                    "submitted_at": "2026-08-21T10:00:00Z",
                    "state": "APPROVED",
                    "commit_id": old,
                    "user": {"login": "Alice", "type": "User"},
                },
                {
                    "id": 2,
                    "submitted_at": "2026-08-21T11:00:00Z",
                    "state": "DISMISSED",
                    "commit_id": current,
                    "user": {"login": "Alice", "type": "User"},
                },
                {
                    "id": 3,
                    "submitted_at": "2026-08-21T12:00:00Z",
                    "state": "APPROVED",
                    "commit_id": current,
                    "user": {"login": "build-bot", "type": "Bot"},
                },
            ],
            [
                {
                    "id": 4,
                    "submitted_at": "2026-08-21T13:00:00Z",
                    "state": "APPROVED",
                    "commit_id": old,
                    "user": {"login": "Bob", "type": "User"},
                },
                {
                    "id": 5,
                    "submitted_at": "2026-08-21T14:00:00Z",
                    "state": "APPROVED",
                    "commit_id": current,
                    "user": {"login": "Carol", "type": "User"},
                },
                {
                    "id": 6,
                    "submitted_at": "2026-08-21T15:00:00Z",
                    "state": "APPROVED",
                    "commit_id": current,
                    "user": {"login": "Mallory\nINJECTED=1", "type": "User"},
                },
                {
                    "id": 7,
                    "submitted_at": "2026-08-21T16:00:00Z",
                    "state": "APPROVED",
                    "commit_id": current + "\nINJECTED=1",
                    "user": {"login": "David", "type": "User"},
                },
                {"malformed": True},
            ],
        ]

        self.assertEqual(
            POLICY.approval_records_from_review_pages(pages),
            f"Bob|{old},Carol|{current}",
        )
        self.assertEqual(
            POLICY.approval_count_from_review_pages(pages, "author", current),
            1,
        )
        self.assertEqual(
            POLICY.approval_count_from_review_pages(pages, "author", old),
            1,
        )

    def test_approval_count_rejects_stale_or_invalid_head(self) -> None:
        head = "a" * 40
        pages = [
            [
                {
                    "id": 1,
                    "submitted_at": "2026-08-21T10:00:00Z",
                    "state": "APPROVED",
                    "commit_id": head,
                    "user": {"login": "Alice", "type": "User"},
                }
            ]
        ]

        self.assertEqual(
            POLICY.approval_count_from_review_pages(pages, "author", "b" * 40),
            0,
        )
        self.assertEqual(
            POLICY.approval_count_from_review_pages(pages, "author", "not-a-sha"),
            0,
        )

    def test_review_page_count_is_bounded(self) -> None:
        pages = [[{}] * (POLICY.MAX_REVIEW_COUNT + 1)]

        with self.assertRaisesRegex(ValueError, "bounded review count"):
            POLICY.approval_records_from_review_pages(pages)

    def test_source_change_without_documentation_is_rejected(self) -> None:
        self.assertEqual(
            POLICY.missing_documentation_for({"apps/automexia-terminal/src/main.rs"}),
            ["apps/automexia-terminal/src/main.rs"],
        )

    def test_documentation_in_same_change_satisfies_policy(self) -> None:
        self.assertEqual(
            POLICY.missing_documentation_for(
                {
                    "apps/automexia-terminal/src/main.rs",
                    "docs/CLI-REFERENCE.md",
                    "changes/feature.md",
                }
            ),
            [],
        )

    def test_test_workflow_and_configuration_changes_require_docs(self) -> None:
        changed = {
            ".github/workflows/ci.yml",
            "Cargo.lock",
            "tests/fixtures/example.json",
            "tools/ci/check_example.py",
        }
        self.assertEqual(
            POLICY.missing_documentation_for(changed),
            sorted(changed),
        )

    def test_assets_and_packaging_changes_require_docs(self) -> None:
        changed = {"assets/brand/icon.svg", "packaging/windows/main.wxs"}
        self.assertEqual(
            POLICY.missing_documentation_for(changed),
            sorted(changed),
        )

    def test_changelog_and_documentation_only_changes_do_not_require_more_docs(
        self,
    ) -> None:
        self.assertEqual(
            POLICY.missing_documentation_for(
                {"changes/docs.md", "docs/DOCUMENTATION.md"}
            ),
            [],
        )



class ProtectedPathReviewSettingsTests(unittest.TestCase):
    def test_defaults_report_with_two_approvals(self) -> None:
        self.assertEqual(POLICY.review_policy(None, None), ("report", 2))
        self.assertEqual(POLICY.review_policy("", "  "), ("report", 2))

    def test_modes_and_counts_are_normalized(self) -> None:
        self.assertEqual(POLICY.review_policy(" Enforce ", "3"), ("enforce", 3))
        self.assertEqual(POLICY.review_policy("report", "1"), ("report", 1))
        self.assertEqual(POLICY.review_policy("enforce", "10"), ("enforce", 10))

    def test_ambiguous_settings_are_rejected_instead_of_defaulted(self) -> None:
        for mode in ("block", "on", "1", "enforced"):
            with self.subTest(mode=mode), self.assertRaisesRegex(
                ValueError, "AUTOMEXIA_PROTECTED_PATH_REVIEW"
            ):
                POLICY.review_policy(mode, None)
        for minimum in ("0", "11", "-1", "two", "2.5", "\u0662", "1;2"):
            with self.subTest(minimum=minimum), self.assertRaisesRegex(
                ValueError, "AUTOMEXIA_PROTECTED_PATH_MIN_APPROVALS"
            ):
                POLICY.review_policy("enforce", minimum)


class AutomationAndDependencyMaintenanceTests(unittest.TestCase):
    def test_only_github_app_logins_are_automation(self) -> None:
        self.assertTrue(POLICY.is_automation_author("dependabot[bot]"))
        self.assertTrue(POLICY.is_automation_author(" Renovate[BOT] "))
        for login in ("", "dependabot", "alice", "bot", "[bot", "my-bot"):
            with self.subTest(login=login):
                self.assertFalse(POLICY.is_automation_author(login))

    def test_dependency_maintenance_is_limited_to_manifests_lockfiles_and_supply_chain(self) -> None:
        self.assertTrue(
            POLICY.is_dependency_maintenance(
                {
                    "Cargo.lock",
                    "fuzz/Cargo.lock",
                    "rio-vt/Cargo.toml",
                    "supply-chain/config.toml",
                    "deny.toml",
                    "changes/bump.md",
                }
            )
        )
        self.assertFalse(POLICY.is_dependency_maintenance(set()))
        self.assertFalse(POLICY.is_dependency_maintenance({"Cargo.lock", "src/lib.rs"}))
        self.assertFalse(POLICY.is_dependency_maintenance({"Cargo.lock.bak"}))
        self.assertFalse(POLICY.is_dependency_maintenance({"notCargo.toml"}))


@unittest.skipUnless(shutil.which("git"), "git is required for the end-to-end policy run")
class PullRequestPolicyEndToEndTests(unittest.TestCase):
    """Run the real checker against a real Git history, as the workflow does."""

    def setUp(self) -> None:
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.repo = Path(self.temp.name) / "repo"
        self.repo.mkdir()
        self.git("init", "-q", "-b", "main")
        self.git("config", "user.name", "Policy Test")
        self.git("config", "user.email", "policy@example.invalid")
        self.git("config", "commit.gpgsign", "false")
        self.write("README.md", "base\n")
        self.commit("chore: base", sign=True)
        self.base = self.git("rev-parse", "HEAD").strip()
        self.git("checkout", "-q", "-b", "topic")

    def git(self, *args: str) -> str:
        completed = subprocess.run(
            ["git", *args],
            cwd=self.repo,
            capture_output=True,
            text=True,
            check=True,
            timeout=60,
        )
        return completed.stdout

    def write(self, relative: str, text: str) -> None:
        target = self.repo / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(text, encoding="utf-8")

    def commit(self, message: str, *, sign: bool) -> None:
        self.git("add", "-A")
        self.git("commit", "-q", *(["-s"] if sign else []), "-m", message)

    def change_protected_path(self, *, sign: bool = True) -> str:
        self.write(".github/workflows/example.yml", "name: example\n")
        self.write("docs/EXAMPLE.md", "documented\n")
        self.write("changes/example.md", "Changed\n\n- Example.\n")
        self.commit("ci: change a protected workflow", sign=sign)
        return self.git("rev-parse", "HEAD").strip()

    def run_policy(self, head: str, **overrides: str) -> subprocess.CompletedProcess[str]:
        environment = {
            key: value
            for key, value in os.environ.items()
            if not key.startswith(("PR_", "PROTECTED_", "APPROVAL_", "GITHUB_"))
        }
        environment.update(
            {
                "BASE_SHA": self.base,
                "HEAD_SHA": head,
                "PR_TITLE": "ci: change a protected workflow",
                "PR_LABELS": "",
                "PR_AUTHOR": "carol",
                "APPROVAL_LOGINS": "",
            }
        )
        environment.update(overrides)
        return subprocess.run(
            [sys.executable, str(MODULE_PATH)],
            cwd=self.repo,
            env=environment,
            capture_output=True,
            text=True,
            timeout=60,
            check=False,
        )

    def test_report_mode_notes_missing_approvals_without_failing(self) -> None:
        head = self.change_protected_path()
        summary = Path(self.temp.name) / "summary.md"

        completed = self.run_policy(head, GITHUB_STEP_SUMMARY=str(summary))

        self.assertEqual(completed.returncode, 0, completed.stderr)
        self.assertIn("NOTICE (report mode)", completed.stdout)
        self.assertIn(".github/workflows/example.yml", completed.stdout)
        text = summary.read_text(encoding="utf-8")
        self.assertIn("**report** mode", text)
        self.assertIn("0 found", text)

    def test_report_mode_emits_an_annotation_on_github(self) -> None:
        head = self.change_protected_path()

        completed = self.run_policy(head, GITHUB_ACTIONS="true")

        self.assertEqual(completed.returncode, 0, completed.stderr)
        self.assertIn("::warning title=Protected-path review not satisfied::", completed.stdout)

    def test_enforce_mode_fails_without_enough_exact_head_approvals(self) -> None:
        head = self.change_protected_path()
        old = "a" * 40

        for approvals in ("", f"alice|{head}", f"alice|{head},bob|{old}", f"carol|{head},alice|{head}"):
            with self.subTest(approvals=approvals):
                completed = self.run_policy(
                    head, PROTECTED_REVIEW_MODE="enforce", APPROVAL_LOGINS=approvals
                )
                self.assertEqual(completed.returncode, 1)
                self.assertIn("protected paths require 2 distinct approving reviewers", completed.stderr)

    def test_enforce_mode_passes_with_two_independent_exact_head_approvals(self) -> None:
        head = self.change_protected_path()

        completed = self.run_policy(
            head,
            PROTECTED_REVIEW_MODE="enforce",
            APPROVAL_LOGINS=f"alice|{head},bob|{head}",
        )

        self.assertEqual(completed.returncode, 0, completed.stderr)
        self.assertNotIn("NOTICE", completed.stdout)

    def test_the_required_approval_count_is_configurable(self) -> None:
        head = self.change_protected_path()
        one = f"alice|{head}"

        passing = self.run_policy(
            head,
            PROTECTED_REVIEW_MODE="enforce",
            PROTECTED_MIN_APPROVALS="1",
            APPROVAL_LOGINS=one,
        )
        failing = self.run_policy(
            head,
            PROTECTED_REVIEW_MODE="enforce",
            PROTECTED_MIN_APPROVALS="3",
            APPROVAL_LOGINS=f"{one},bob|{head}",
        )

        self.assertEqual(passing.returncode, 0, passing.stderr)
        self.assertEqual(failing.returncode, 1)
        self.assertIn("protected paths require 3 distinct approving reviewers", failing.stderr)

    def test_invalid_review_settings_fail_closed(self) -> None:
        head = self.change_protected_path()

        for overrides, expected in (
            ({"PROTECTED_REVIEW_MODE": "maybe"}, "AUTOMEXIA_PROTECTED_PATH_REVIEW"),
            ({"PROTECTED_MIN_APPROVALS": "0"}, "AUTOMEXIA_PROTECTED_PATH_MIN_APPROVALS"),
        ):
            with self.subTest(overrides=overrides):
                completed = self.run_policy(head, **overrides)
                self.assertEqual(completed.returncode, 1)
                self.assertIn(expected, completed.stderr)

    def test_changes_without_protected_paths_need_no_approvals_even_when_enforced(self) -> None:
        self.write("docs/ONLY.md", "docs only\n")
        self.commit("docs: explain something", sign=True)
        head = self.git("rev-parse", "HEAD").strip()

        completed = self.run_policy(
            head,
            PR_TITLE="docs: explain something",
            PR_LABELS="documentation",
            PROTECTED_REVIEW_MODE="enforce",
        )

        self.assertEqual(completed.returncode, 0, completed.stderr)
        self.assertNotIn("NOTICE", completed.stdout)

    def test_dco_is_still_enforced_in_report_mode(self) -> None:
        head = self.change_protected_path(sign=False)

        completed = self.run_policy(head)

        self.assertEqual(completed.returncode, 1)
        self.assertIn("lacks a valid DCO Signed-off-by line", completed.stderr)

    def test_unsigned_merge_commits_from_updating_the_branch_are_not_authored_work(self) -> None:
        head = self.change_protected_path()
        self.git("checkout", "-q", "main")
        self.write("OTHER.md", "main moved\n")
        self.commit("chore: main moves on", sign=True)
        self.git("checkout", "-q", "topic")
        self.git("merge", "-q", "--no-ff", "--no-edit", "main")
        merged_head = self.git("rev-parse", "HEAD").strip()
        self.assertNotEqual(merged_head, head)

        completed = self.run_policy(merged_head)

        self.assertEqual(completed.returncode, 0, completed.stderr)

    def test_automation_accounts_skip_signoff_fragment_and_documentation_only(self) -> None:
        self.write("Cargo.lock", "# bumped\n")
        self.write(".github/workflows/example.yml", "name: bumped\n")
        self.commit("Bump the cargo group", sign=False)
        head = self.git("rev-parse", "HEAD").strip()

        automation = self.run_policy(
            head, PR_AUTHOR="dependabot[bot]", PR_TITLE="chore(deps): bump the cargo group"
        )
        untitled = self.run_policy(
            head, PR_AUTHOR="dependabot[bot]", PR_TITLE="Bump the cargo group"
        )
        person = self.run_policy(
            head, PR_AUTHOR="carol", PR_TITLE="chore(deps): bump the cargo group"
        )
        enforced = self.run_policy(
            head,
            PR_AUTHOR="dependabot[bot]",
            PR_TITLE="chore(deps): bump the cargo group",
            PROTECTED_REVIEW_MODE="enforce",
        )

        self.assertEqual(automation.returncode, 0, automation.stderr)
        self.assertEqual(untitled.returncode, 1)
        self.assertIn("not Conventional Commits compatible", untitled.stderr)
        self.assertEqual(person.returncode, 1)
        self.assertIn("lacks a valid DCO Signed-off-by line", person.stderr)
        self.assertEqual(enforced.returncode, 1)
        self.assertIn("protected paths require 2", enforced.stderr)

    def test_dependency_only_changes_need_the_maintenance_label_instead_of_documentation(self) -> None:
        self.write("Cargo.lock", "# bumped\n")
        self.write("fuzz/Cargo.lock", "# bumped\n")
        self.write("supply-chain/config.toml", "# audited\n")
        self.write("changes/bump.md", "Changed\n\n- Bump.\n")
        self.commit("fix(deps): move a yanked crate", sign=True)
        head = self.git("rev-parse", "HEAD").strip()

        unlabeled = self.run_policy(head, PR_TITLE="fix(deps): move a yanked crate")
        labeled = self.run_policy(
            head, PR_TITLE="fix(deps): move a yanked crate", PR_LABELS="internal-maintenance"
        )

        self.assertEqual(unlabeled.returncode, 1)
        self.assertIn("require an affected docs/*.md update", unlabeled.stderr)
        self.assertEqual(labeled.returncode, 0, labeled.stderr)

    def test_the_maintenance_label_does_not_excuse_source_changes_beside_a_lockfile(self) -> None:
        self.write("Cargo.lock", "# bumped\n")
        self.write("tools/new_tool.py", "print('x')\n")
        self.write("changes/bump.md", "Changed\n\n- Bump.\n")
        self.commit("fix(deps): move a crate and add a tool", sign=True)
        head = self.git("rev-parse", "HEAD").strip()

        completed = self.run_policy(
            head,
            PR_TITLE="fix(deps): move a crate and add a tool",
            PR_LABELS="internal-maintenance",
        )

        self.assertEqual(completed.returncode, 1)
        self.assertIn("tools/new_tool.py", completed.stderr)

    def test_title_changelog_and_documentation_rules_still_apply(self) -> None:
        self.write(".github/workflows/example.yml", "name: example\n")
        self.commit("fix it", sign=True)
        head = self.git("rev-parse", "HEAD").strip()

        completed = self.run_policy(head, PR_TITLE="fix it")

        self.assertEqual(completed.returncode, 1)
        self.assertIn("not Conventional Commits compatible", completed.stderr)
        self.assertIn("needs a changes/ fragment", completed.stderr)
        self.assertIn("require an affected docs/*.md update", completed.stderr)


if __name__ == "__main__":
    unittest.main(verbosity=2)
