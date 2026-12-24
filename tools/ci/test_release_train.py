#!/usr/bin/env python3
"""Tests for the weekly release train decision tool: rules, versions, collection and the command line."""

from __future__ import annotations

import contextlib
import copy
import datetime
import io
import json
import os
import re
import shutil
import subprocess
import tempfile
import unittest
import urllib.parse
from pathlib import Path
from unittest import mock

import github_state_audit as audit
import release_train as train
from release_identity import cargo_version, release_tag

REPOSITORY_ROOT = Path(__file__).resolve().parents[2]
FIXTURES = REPOSITORY_ROOT / "tests" / "fixtures" / "release-train"
REPOSITORY = "example/terminal"
NOW = "2026-12-25T14:41:00Z"  # the Friday cut of ISO week 2026-W52
HEAD = "9f3c2a1b7d5e4f60a8b9c0d1e2f3a4b5c6d7e8f9"
ALPHA_TAGS = ["0.0.1_alpha", "v0.0.2-alpha", "v0.0.3-alpha", "v0.0.4-alpha", "v0.0.5-alpha", "v0.0.6-alpha"]
FRAGMENTS = {
    "add-tab-strip.md": "Added\n\n- Add the tab strip. It scrolls.\n",
    "fix-resize.md": "Fixed\n\n- Fix the resize crash.\n",
}
UPDATE = os.environ.get("AUTOMEXIA_UPDATE_GOLDEN") == "1"


def load_recording() -> dict:
    return json.loads((FIXTURES / "recording.json").read_text(encoding="utf-8"))


def make_root(test: unittest.TestCase, version: str = "0.0.6-alpha", fragments: dict[str, str] | None = None) -> Path:
    directory = tempfile.TemporaryDirectory()
    test.addCleanup(directory.cleanup)
    root = Path(directory.name)
    (root / "Cargo.toml").write_text(f'[workspace.package]\nversion = "{version}"\n', encoding="utf-8")
    (root / ".github").mkdir()
    shutil.copyfile(REPOSITORY_ROOT / train.PROTECTION_FILE, root / train.PROTECTION_FILE)
    (root / "changes").mkdir()
    for name, text in (FRAGMENTS if fragments is None else fragments).items():
        (root / "changes" / name).write_text(text, encoding="utf-8", newline="\n")
    return root


def collect_with(recording: dict, root: Path, environ: dict | None = None, head: str = HEAD, now: str = NOW):
    replay = audit.ReplayTransport(recording)
    state = train.collect(replay, REPOSITORY, train.parse_time(now), root, environ or {}, lambda _root: head)
    return state, replay


def baseline(test: unittest.TestCase) -> dict:
    state, _ = collect_with(load_recording(), make_root(test))
    return state


def reasons_of(result: dict) -> set[tuple[str, str]]:
    return {(item["rule"], item["status"]) for item in result["reasons"]}


class GoldenMixin:
    def golden(self, name: str, text: str) -> None:
        path = FIXTURES / name
        if UPDATE:
            path.write_text(text, encoding="utf-8", newline="\n")
        self.assertEqual(path.read_text(encoding="utf-8"), text, f"{name} differs; set AUTOMEXIA_UPDATE_GOLDEN=1 to refresh")


class TimeAndWeekTests(unittest.TestCase):
    def test_iso_weeks_and_the_sunday_that_ends_them_around_the_year_boundaries(self) -> None:
        table = [
            ("2026-12-25", "2026-W52", "2026-12-27"),  # the Friday cut of the first train
            ("2026-12-27", "2026-W52", "2026-12-27"),  # Sunday belongs to the week it ends
            ("2026-12-28", "2026-W53", "2027-01-03"),  # 2026 has 53 ISO weeks
            ("2027-01-01", "2026-W53", "2027-01-03"),  # January 1st can still be last year's week 53
            ("2027-01-03", "2026-W53", "2027-01-03"),
            ("2027-01-04", "2027-W01", "2027-01-10"),
            ("2024-12-30", "2025-W01", "2025-01-05"),  # December days can belong to next year's week 1
            ("2025-12-29", "2026-W01", "2026-01-04"),
            ("2026-01-01", "2026-W01", "2026-01-04"),
            ("2024-02-29", "2024-W09", "2024-03-03"),  # a leap day
        ]
        for day, week, sunday in table:
            with self.subTest(day=day):
                value = datetime.date.fromisoformat(day)
                self.assertEqual((train.week_label(value), train.train_sunday(value).isoformat()), (week, sunday))

    def test_week_labels_must_be_real_iso_weeks(self) -> None:
        for label in ("2026-W52", "2026-W53", "2027-W01", "2026-W01"):
            self.assertTrue(train.valid_week(label), label)
        for label in ("2027-W53", "2026-W00", "2026-W54", "2026-52", "2026-W5", "26-W52", "2026-w52", "", " 2026-W52",
                      "2026-W52\n", "1999-W10", "3000-W10"):
            self.assertFalse(train.valid_week(label), label)

    def test_times_are_strict_utc(self) -> None:
        self.assertEqual(train.parse_time(NOW).isoformat(), "2026-12-25T14:41:00+00:00")
        for value in ("2026-12-25 14:41:00", "2026-12-25T14:41:00", "2026-12-25T14:41:00+00:00", "2026-12-25T14:41Z",
                      "2026-12-25T14:41:00z", "2026-13-25T14:41:00Z", "2026-02-30T14:41:00Z", "2026-12-25T24:00:00Z",
                      "1999-12-25T14:41:00Z", "3000-12-25T14:41:00Z", "", None, 5, "2026-12-25T14:41:00Z\n"):
            with self.subTest(value=value), self.assertRaises(train.TrainError):
                train.parse_time(value)

    def test_skip_marks(self) -> None:
        self.assertEqual(train.parse_skip_mark(None).kind, "none")
        self.assertEqual(train.parse_skip_mark("  ").kind, "none")
        self.assertEqual(train.parse_skip_mark("off").kind, "all")
        self.assertEqual(train.parse_skip_mark(" OFF ").kind, "all")
        self.assertEqual(train.parse_skip_mark("2026-W52"), train.SkipMark("weeks", ("2026-W52",)))
        self.assertEqual(train.parse_skip_mark("2027-W01, 2026-W52\n2026-W52"), train.SkipMark("weeks", ("2026-W52", "2027-W01")))
        for value in ("next week", "2026-W52 and more", "2027-W53", "2026-W52;2026-W51", "on", "0", "false", "2026-W5",
                      ",".join(f"2026-W{n:02d}" for n in range(1, 22))):
            with self.subTest(value=value):
                self.assertEqual(train.parse_skip_mark(value).kind, "invalid")


class TextSafetyTests(unittest.TestCase):
    def test_a_code_span_cannot_be_closed_or_formatted_from_inside(self) -> None:
        self.assertEqual(train.code_span("plain"), "` plain `")
        self.assertEqual(train.code_span("a `b` c"), "`` a `b` c ``")
        self.assertEqual(train.code_span("``x``"), "``` ``x`` ```")
        self.assertEqual(train.code_span("line\none\x1b[31m red"), "` line one [31m red `")
        self.assertEqual(train.code_span(""), "` (empty) `")
        self.assertLessEqual(len(train.code_span("x" * 5000)), train.MAX_TEXT + 6)

    def test_untrusted_titles_reach_the_summary_only_inside_code_spans(self) -> None:
        state = baseline(self)
        hostile = "[click](https://evil.example/x) `tick` @everyone\n# heading <script>alert(1)</script> | a |\x1b[31m"
        state["issues"]["release_blockers"] = [{"number": 7, "title": train.clean(hostile)}]
        state["issues"]["train_issues"] = [{"number": 8, "title": train.clean("Release train [x](https://evil.example)")}]
        result = train.plan(state)
        summary = result["summary"]
        outside = re.sub(r"(`+) .*? \1", "", summary)
        for dangerous in ("[", "](", "<", ">", "@", "|", "\x1b", "evil.example"):
            self.assertNotIn(dangerous, outside)
        self.assertEqual(summary.count("\n# "), 0)
        self.assertIn("release-blocker issue #7 is open", summary)
        self.assertNotIn("\x1b", json.dumps(result, ensure_ascii=True).replace("\\u001b", ""))


class VersionRuleTests(unittest.TestCase):
    FIXED = {"Fixed": 1}

    def choose(self, channel: str, cargo: str, tags: list[str], categories: dict | None = None, breaking: int = 0):
        return train.choose_version(channel, cargo, tags, categories or self.FIXED, breaking)

    def test_the_alpha_train_adds_one_to_the_patch_number(self) -> None:
        for cargo, tags, expected in (
            ("0.0.6-alpha", ALPHA_TAGS, "0.0.7-alpha"),
            ("0.0.1-alpha", ["0.0.1_alpha"], "0.0.2-alpha"),  # the legacy tag counts as 0.0.1-alpha
            ("1.4.9-alpha", ["v1.4.9-alpha", "v1.4.8-alpha"], "1.4.10-alpha"),
        ):
            with self.subTest(cargo=cargo):
                choice = self.choose("alpha", cargo, tags)
                self.assertEqual((choice.version, choice.bump, choice.reasons), (expected, "patch", ()))

    def test_a_workspace_version_ahead_of_every_release_is_the_prepared_version(self) -> None:
        for cargo in ("0.0.7-alpha", "0.0.9-alpha", "0.1.0-alpha"):
            with self.subTest(cargo=cargo):
                choice = self.choose("alpha", cargo, ALPHA_TAGS)
                self.assertEqual((choice.version, choice.bump), (cargo, "prepared"))
        self.assertEqual(self.choose("alpha", "0.0.6-alpha", []).version, "0.0.6-alpha")  # nothing is published yet

    def test_tags_that_are_not_releases_are_ignored(self) -> None:
        for noise in ("nightly", "v1", "vfoo", "0.0.6-alpha", "v0.0.06-alpha", "V0.0.9-alpha", "latest", "v0.0.9-beta", ""):
            with self.subTest(noise=noise):
                choice = self.choose("alpha", "0.0.6-alpha", [*ALPHA_TAGS, noise])
                self.assertEqual((choice.version, choice.bump), ("0.0.7-alpha", "patch"))

    def test_a_workspace_version_that_disagrees_with_the_releases_is_refused(self) -> None:
        for cargo, expected in (
            ("0.0.5-alpha", "does not match the newest alpha release 0.0.6-alpha"),
            ("0.0.6", "is not a alpha version"),
            ("1.0.0", "is not a alpha version"),
        ):
            with self.subTest(cargo=cargo):
                choice = self.choose("alpha", cargo, ALPHA_TAGS)
                self.assertIsNone(choice.version)
                self.assertIn(expected, choice.reasons[0]["detail"])
        self.assertIn("is not a stable version", self.choose("stable", "0.0.6-alpha", ALPHA_TAGS).reasons[0]["detail"])
        self.assertIn("channel must be", self.choose("nightly", "0.0.6-alpha", ALPHA_TAGS).reasons[0]["detail"])
        self.assertIn("not a release version", self.choose("alpha", "latest", ALPHA_TAGS).reasons[0]["detail"])

    def test_the_alpha_train_never_releases_below_a_published_stable_version(self) -> None:
        for stable in ("v1.0.0", "v0.0.9"):
            with self.subTest(stable=stable):
                choice = self.choose("alpha", "0.0.6-alpha", [*ALPHA_TAGS, stable])
                self.assertIsNone(choice.version)
                self.assertIn("is not newer than the published", choice.reasons[0]["detail"])

    def test_the_native_installer_limits_are_respected(self) -> None:
        choice = self.choose("alpha", "0.0.65535-alpha", ["v0.0.65535-alpha"])
        self.assertIsNone(choice.version)
        self.assertIn("exceeds native installer limits", choice.reasons[0]["detail"])

    def test_the_stable_channel_follows_the_semantic_version_table(self) -> None:
        tags = ["v1.2.2", "v1.2.3"]
        table = [
            ({"Fixed": 2}, 0, "1.2.4", "patch", ()),
            ({"Security": 1, "Changed": 4}, 0, "1.2.4", "patch", ()),
            ({"Added": 1}, 0, "1.3.0", "minor", ()),
            ({"Added": 1, "Fixed": 3}, 0, "1.3.0", "minor", ()),
            ({"Deprecated": 1}, 0, "1.3.0", "minor", ()),
            ({"Removed": 1}, 0, "2.0.0", "major", ("removed",)),
            ({"Added": 2, "Removed": 1}, 0, "2.0.0", "major", ("removed",)),
            ({"Fixed": 1}, 1, "2.0.0", "major", ("breaking",)),
            ({"Added": 1, "Removed": 1}, 2, "2.0.0", "major", ("removed", "breaking")),
        ]
        for categories, breaking, expected, bump, flags in table:
            with self.subTest(categories=categories, breaking=breaking):
                choice = self.choose("stable", "1.2.3", tags, categories, breaking)
                self.assertEqual((choice.version, choice.bump, choice.flags, choice.reasons), (expected, bump, flags, ()))

    def test_the_alpha_train_flags_removals_and_breaking_changes_but_still_adds_one_to_the_patch(self) -> None:
        choice = self.choose("alpha", "0.0.6-alpha", ALPHA_TAGS, {"Removed": 1}, 1)
        self.assertEqual((choice.version, choice.bump, choice.flags), ("0.0.7-alpha", "patch", ("removed", "breaking")))

    def test_the_stable_channel_needs_a_stable_base_or_a_prepared_version(self) -> None:
        self.assertEqual(self.choose("stable", "1.0.0", ALPHA_TAGS).version, "1.0.0")  # prepared above every alpha
        refused = self.choose("stable", "0.0.5", ALPHA_TAGS)
        self.assertIsNone(refused.version)
        self.assertIn("no stable release is published to count from", refused.reasons[0]["detail"])
        self.assertIn("does not match the newest stable release", self.choose("stable", "1.2.3", ["v1.2.5"]).reasons[0]["detail"])
        self.assertIsNone(self.choose("stable", "1.2.3", ["v1.2.3", "v1.3.0-alpha"]).version)

    def test_this_repository_would_release_the_next_patch_after_its_own_workspace_version(self) -> None:
        cargo = cargo_version(REPOSITORY_ROOT)
        choice = self.choose("alpha", cargo, [release_tag(cargo)])
        major, minor, patch = (int(part) for part in cargo.removesuffix("-alpha").split("."))
        self.assertEqual(choice.version, f"{major}.{minor}.{patch + 1}-alpha")


class PlanTests(unittest.TestCase, GoldenMixin):
    def setUp(self) -> None:
        self.state = baseline(self)

    def plan(self, mutate=None, **options):
        state = copy.deepcopy(self.state)
        if mutate is not None:
            mutate(state)
        return train.plan(state, **options)

    def test_a_clean_week_prepares_the_next_alpha_for_sunday(self) -> None:
        result = self.plan()
        self.assertEqual(
            (result["decision"], result["version"], result["bump"], result["train"], result["release_date"], result["head"]),
            ("prepare", "0.0.7-alpha", "patch", "2026-W52", "2026-12-27", HEAD),
        )
        self.assertEqual(result["reasons"], [])
        self.assertEqual(result["facts"]["previous_release"],
                         {"version": "0.0.6-alpha", "tag": "v0.0.6-alpha", "published_at": "2026-12-21T10:37:00Z"})
        self.golden("plan-prepare.json", train.render(result))
        self.assertIn("**Train 2026-W52: prepare 0.0.7-alpha** (patch bump)", result["summary"])

    def test_the_decision_is_repeatable_and_names_the_exact_state_it_came_from(self) -> None:
        self.assertEqual(self.plan(), self.plan())
        other = self.plan(lambda s: s["issues"].update(release_blockers=[{"number": 1, "title": "x"}]))
        self.assertNotEqual(self.plan()["state_digest"], other["state_digest"])
        self.assertTrue(self.plan()["state_digest"].startswith("sha256:"))

    def test_the_plan_does_not_modify_the_state_it_reads(self) -> None:
        before = copy.deepcopy(self.state)
        train.plan(self.state)
        train.next_version(self.state)
        self.assertEqual(before, self.state)

    def test_every_input_that_can_block_the_week_flips_the_decision(self) -> None:
        def check_edit(name, **changes):
            def apply(state):
                next(item for item in state["checks"]["required"] if item["name"] == name).update(changes)
            return apply

        def no_fragments(state):
            state["fragments"].update(fragments=0, entries=0, user_visible=False,
                                      categories={key: 0 for key in state["fragments"]["categories"]})

        cases = {
            "no fragments": (no_fragments, ("fragments", "fail")),
            "fragments without a user-visible entry": (lambda s: s["fragments"].update(entries=0, user_visible=False), ("fragments", "fail")),
            "malformed fragment": (lambda s: s["fragments"].update(problems=["changes/x.md: bad"]), ("fragments", "fail")),
            "failed check": (check_edit("Rust quality and tests", conclusion="failure"), ("main-checks", "fail")),
            "cancelled check": (check_edit("macOS compile check", conclusion="cancelled"), ("main-checks", "fail")),
            "timed out check": (check_edit("Dependency security", conclusion="timed_out"), ("main-checks", "fail")),
            "neutral check": (check_edit("Dependency security", conclusion="neutral"), ("main-checks", "fail")),
            "check without a conclusion": (check_edit("Dependency security", conclusion=None), ("main-checks", "fail")),
            "pending check": (check_edit("Windows compile check", status="in_progress", conclusion=None), ("main-checks", "fail")),
            "queued check": (check_edit("Windows compile check", status="queued", conclusion=None), ("main-checks", "fail")),
            "missing check": (check_edit("Linux visual baseline", status=None, conclusion=None), ("main-checks", "fail")),
            "main policy skipped": (check_edit(train.MAIN_POLICY_CHECK, conclusion="skipped"), ("main-checks", "fail")),
            "pull-request-only check failing": (check_edit("Pull request policy", conclusion="failure"), ("main-checks", "fail")),
            "required check skipped": (check_edit("Rust quality and tests", conclusion="skipped"), ("main-checks", "fail")),
            "no required checks read": (lambda s: s["checks"].update(required=[]), ("main-checks", "unknown")),
            "release blocker": (lambda s: s["issues"].update(release_blockers=[{"number": 5, "title": "Crash"}]), ("release-blockers", "fail")),
            "dependency watch": (lambda s: s["issues"].update(dependency_watch=[{"number": 6, "title": train.DEPENDENCY_WATCH_TITLE}]), ("dependency-watch", "fail")),
            "owner marked this week": (lambda s: s["variables"].update({train.SKIP_VARIABLE: "2026-W52"}), ("owner-skip", "fail")),
            "owner marked this week in a list": (lambda s: s["variables"].update({train.SKIP_VARIABLE: "2026-W51, 2026-W52"}), ("owner-skip", "fail")),
            "owner paused every train": (lambda s: s["variables"].update({train.SKIP_VARIABLE: "off"}), ("owner-skip", "fail")),
            "unreadable skip mark": (lambda s: s["variables"].update({train.SKIP_VARIABLE: "next week"}), ("owner-skip", "unknown")),
            "previous train issue": (lambda s: s["issues"].update(train_issues=[{"number": 9, "title": "Release train 2026-W51"}]), ("previous-train", "fail")),
            "train issue with an unreadable title": (lambda s: s["issues"].update(train_issues=[{"number": 9, "title": "Release train soon"}]), ("previous-train", "fail")),
            "previous train pull request": (lambda s: s["pull_requests"].update(train=[{"number": 3, "head": "train/0.0.7-alpha", "created_at": "2026-12-18T09:00:00Z"}]), ("previous-train", "fail")),
            "workspace version behind the releases": (lambda s: s.update(cargo_version="0.0.5-alpha"), ("version", "fail")),
            "workspace version is stable on the alpha channel": (lambda s: s.update(cargo_version="0.1.0"), ("version", "fail")),
            "a newer stable release exists": (lambda s: s["tags"]["items"].append({"name": "v1.0.0", "published_at": None}), ("version", "fail")),
            "tag list cut short": (lambda s: s["tags"].update(truncated=True), ("version", "unknown")),
            "issue list cut short": (lambda s: s["issues"].update(truncated=True), ("release-blockers", "unknown")),
            "check list cut short with a check missing": (lambda s: (s["checks"].update(truncated=True), check_edit("Linux visual baseline", status=None, conclusion=None)(s)), ("main-checks", "unknown")),
            "pull request list cut short": (lambda s: s["pull_requests"].update(truncated=True), ("previous-train", "unknown")),
            "no tags read": (lambda s: s.update(tags=None), ("version", "unknown")),
            "no main read": (lambda s: s.update(main=None), ("main-checks", "unknown")),
            "no checks read": (lambda s: s.update(checks=None), ("main-checks", "unknown")),
            "no issues read": (lambda s: s.update(issues=None), ("release-blockers", "unknown")),
            "no pull requests read": (lambda s: s.update(pull_requests=None), ("previous-train", "unknown")),
            "no variables read": (lambda s: s.update(variables=None), ("owner-skip", "unknown")),
            "no fragments read": (lambda s: s.update(fragments=None), ("fragments", "unknown")),
        }
        self.assertEqual(self.plan()["decision"], "prepare")
        for name, (mutate, expected) in cases.items():
            with self.subTest(name):
                result = self.plan(mutate)
                self.assertEqual(result["decision"], "skip")
                self.assertIsNone(result["version"])
                self.assertIn(expected, reasons_of(result))

    def test_a_check_that_has_not_finished_is_reported_as_pending_not_as_failed(self) -> None:
        def pending(state):
            next(item for item in state["checks"]["required"] if item["name"] == "macOS compile check").update(
                status="queued", conclusion="success")  # a stale conclusion must not make it pass
        result = self.plan(pending)
        self.assertEqual(result["decision"], "skip")
        self.assertEqual(result["reasons"][0]["detail"], "a required check has not finished (queued)")
        self.assertEqual(result["reasons"][0]["subject"], "macOS compile check")

    def test_inputs_that_must_not_block_the_week_do_not(self) -> None:
        cases = {
            "the train issue of this week": lambda s: s["issues"].update(train_issues=[{"number": 9, "title": "Release train 2026-W52"}]),
            "the train pull request of this week": lambda s: s["pull_requests"].update(train=[{"number": 3, "head": "train/0.0.7-alpha", "created_at": "2026-12-21T00:00:00Z"}]),
            "another week marked": lambda s: s["variables"].update({train.SKIP_VARIABLE: "2026-W51,2027-W01"}),
            "the skip mark empty": lambda s: s["variables"].update({train.SKIP_VARIABLE: None}),
            "the train switch off": lambda s: s["variables"].update({"AUTOMEXIA_RELEASE_TRAIN": "off"}),
            "performance and deep assurance not run": lambda s: s.update(runs=None),
            "a stale deep assurance run": lambda s: s["runs"]["deep_assurance"] and s["runs"]["deep_assurance"].update(latest={"id": 1, "conclusion": "failure", "created_at": "2026-01-01T00:00:00Z", "head_sha": None, "url": None}),
            "extra fields in the state": lambda s: s.update(future_field={"a": 1}),
            "a non-release tag": lambda s: s["tags"]["items"].append({"name": "nightly-2", "published_at": None}),
        }
        for name, mutate in cases.items():
            with self.subTest(name):
                self.assertEqual(self.plan(mutate)["decision"], "prepare")
        found = self.plan(lambda s: s["issues"].update(truncated=True, release_blockers=[{"number": 5, "title": "x"}]))
        self.assertEqual(reasons_of(found) & {("release-blockers", "fail"), ("release-blockers", "unknown")}, {("release-blockers", "fail")})

    def test_every_reason_is_collected_in_a_fixed_order_not_only_the_first(self) -> None:
        def many(state):
            state["fragments"].update(fragments=0, entries=0, user_visible=False)
            next(item for item in state["checks"]["required"] if item["name"] == "Rust quality and tests").update(conclusion="failure")
            state["issues"].update(release_blockers=[{"number": 5, "title": "Crash"}],
                                   dependency_watch=[{"number": 6, "title": train.DEPENDENCY_WATCH_TITLE}],
                                   train_issues=[{"number": 9, "title": "Release train 2026-W51"}])
            state["variables"][train.SKIP_VARIABLE] = "2026-W52"
            state["cargo_version"] = "0.0.5-alpha"
        result = self.plan(many)
        self.assertEqual([item["rule"] for item in result["reasons"]],
                         ["fragments", "main-checks", "release-blockers", "dependency-watch", "owner-skip",
                          "previous-train", "version"])
        self.golden("plan-skip-many.json", train.render(result))
        self.assertIn("Reasons:", result["summary"])
        self.assertEqual(result["summary"].count("\n- "), 7)

    def test_no_fragments_skips_with_the_documented_reason(self) -> None:
        result = self.plan(lambda s: s["fragments"].update(
            fragments=0, entries=0, user_visible=False, categories={key: 0 for key in s["fragments"]["categories"]}))
        self.assertEqual([item["detail"] for item in result["reasons"]], ["changes/ holds no fragment since the last release"])
        self.assertEqual(result["candidate_version"], "0.0.7-alpha")
        self.golden("plan-skip-no-fragments.json", train.render(result))

    def test_unknown_data_is_a_skip_and_never_a_pass(self) -> None:
        def lost(state):
            for key in ("checks", "issues", "variables", "fragments", "tags"):
                state[key] = None
        result = self.plan(lost)
        self.assertEqual(result["decision"], "skip")
        self.assertTrue(result["reasons"])
        self.assertTrue(all(item["status"] == "unknown" for item in result["reasons"]))
        self.assertIn("- unknown:", result["summary"])
        self.golden("plan-skip-unknown.json", train.render(result))

    def test_a_prepared_workspace_version_is_the_train_version(self) -> None:
        result = self.plan(lambda s: s.update(cargo_version="0.0.9-alpha"))
        self.assertEqual((result["decision"], result["version"], result["bump"]), ("prepare", "0.0.9-alpha", "prepared"))

    def test_the_week_follows_the_time_passed_in_not_the_clock(self) -> None:
        simulated = {"2026-12-25T14:41:00Z": ("2026-W52", "2026-12-27"), "2026-12-27T23:59:59Z": ("2026-W52", "2026-12-27"),
                     "2026-12-28T00:00:00Z": ("2026-W53", "2027-01-03"), "2027-01-01T12:00:00Z": ("2026-W53", "2027-01-03"),
                     "2027-01-04T00:00:00Z": ("2027-W01", "2027-01-10")}
        for moment, (week, sunday) in simulated.items():
            with self.subTest(moment=moment):
                result = self.plan(now=train.parse_time(moment))
                self.assertEqual((result["train"], result["release_date"], result["now"]), (week, sunday, moment))
        source = Path(train.__file__).read_text(encoding="utf-8")
        for call in ("datetime.now(", "utcnow(", "time.time(", "date.today(", "datetime.today("):
            self.assertNotIn(call, source)

    def test_the_owner_mark_applies_to_the_simulated_week(self) -> None:
        marked = lambda s: s["variables"].update({train.SKIP_VARIABLE: "2026-W53"})  # noqa: E731
        self.assertEqual(self.plan(marked)["decision"], "prepare")
        self.assertEqual(self.plan(marked, now=train.parse_time("2026-12-29T09:00:00Z"))["decision"], "skip")

    def test_next_version_is_the_version_rule_alone(self) -> None:
        state = copy.deepcopy(self.state)
        state["fragments"].update(fragments=0, entries=0, user_visible=False)
        state["issues"]["release_blockers"] = [{"number": 1, "title": "x"}]
        result = train.next_version(state)
        self.assertEqual((result["version"], result["bump"], result["reasons"]), ("0.0.7-alpha", "patch", []))
        state["cargo_version"] = "0.0.5-alpha"
        refused = train.next_version(state)
        self.assertIsNone(refused["version"])
        self.assertIn("No alpha version can be chosen", refused["summary"])
        self.assertEqual(train.next_version(self.state, "stable")["version"], None)

    def test_a_summary_never_lists_more_than_the_cap(self) -> None:
        def noisy(state):
            state["issues"]["release_blockers"] = [{"number": n, "title": f"Issue {n}"} for n in range(1, 41)]
        result = self.plan(noisy)
        self.assertEqual(len(result["reasons"]), 40)
        self.assertIn(f"- and {40 - train.MAX_REASONS_SHOWN} more", result["summary"])
        self.assertEqual(result["summary"].count("\n- "), train.MAX_REASONS_SHOWN + 1)


class StateValidationTests(unittest.TestCase):
    def setUp(self) -> None:
        self.state = baseline(self)

    def refuses(self, mutate, expected: str) -> None:
        state = copy.deepcopy(self.state)
        mutate(state)
        with self.assertRaises(train.TrainError) as raised:
            train.validate_state(state)
        self.assertIn(expected, str(raised.exception))

    def test_the_recorded_baseline_is_valid_and_returned_unchanged(self) -> None:
        self.assertIs(train.validate_state(self.state), self.state)

    def test_wrong_schemas_and_shapes_are_refused(self) -> None:
        for value in (2, "1", True, None):
            self.refuses(lambda s, v=value: s.update(schema=v), "this tool reads schema 1")
        for value in ([], "state", 1, None):
            with self.assertRaises(train.TrainError):
                train.validate_state(value)
        self.refuses(lambda s: s.update(collected_at="yesterday"), "collected_at")
        self.refuses(lambda s: s.update(cargo_version="latest"), "cargo_version")
        self.refuses(lambda s: s.update(repository=5), "repository")
        self.refuses(lambda s: s["main"].update(sha="HEAD"), "main.sha")
        self.refuses(lambda s: s["main"].update(sha="A" * 40), "main.sha")
        self.refuses(lambda s: s["checks"].update(sha="1" * 40), "checks.sha")
        self.refuses(lambda s: s["checks"].update(truncated="no"), "checks.truncated")
        self.refuses(lambda s: s["checks"]["required"].append(5), "checks.required[")
        self.refuses(lambda s: s["issues"].update(release_blockers=[{"number": True, "title": "x"}]), "number")
        self.refuses(lambda s: s["issues"].update(release_blockers={"a": 1}), "issues.release_blockers")
        self.refuses(lambda s: s["pull_requests"]["train"].append({"number": 1, "head": "train/x", "created_at": "soon"}), "created_at")
        self.refuses(lambda s: s["fragments"].update(entries=-1), "fragments.entries")
        self.refuses(lambda s: s["fragments"]["categories"].update(Mystery=1), "fragments.categories")
        self.refuses(lambda s: s["fragments"].update(user_visible=1), "fragments.user_visible")
        self.refuses(lambda s: s["variables"].update(AUTOMEXIA_TRAIN_SKIP=5), "variables.")
        self.refuses(lambda s: s["tags"]["items"].append({"name": 5, "published_at": None}), "tags.items[")
        self.refuses(lambda s: s["tags"]["items"].append({"name": "v1", "published_at": "2026-12-25"}), "published_at")
        self.refuses(lambda s: s.update(runs={"performance_trend": {"latest": {"created_at": "x"}}}), "created_at")

    def test_lists_are_bounded(self) -> None:
        self.refuses(lambda s: s["tags"].update(items=[{"name": f"v{n}", "published_at": None} for n in range(train.MAX_LIST + 1)]),
                     "at most")
        self.refuses(lambda s: s["fragments"].update(problems=["x"] * (train.MAX_LIST + 1)), "at most")

    def test_the_error_names_every_problem_up_to_a_bound(self) -> None:
        state = copy.deepcopy(self.state)
        state["main"]["sha"] = "bad"
        state["cargo_version"] = "bad"
        state["fragments"]["entries"] = "many"
        with self.assertRaises(train.TrainError) as raised:
            train.validate_state(state)
        for name in ("main.sha", "cargo_version", "fragments.entries"):
            self.assertIn(name, str(raised.exception))
        state["tags"]["items"] = [{"name": 1, "published_at": 2}] * 40
        with self.assertRaises(train.TrainError) as raised:
            train.validate_state(state)
        self.assertLessEqual(str(raised.exception).count(";"), 20)

    def test_reading_a_state_file_is_strict_and_bounded(self) -> None:
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        path = Path(directory.name) / "state.json"
        path.write_text(train.render(self.state), encoding="utf-8")
        self.assertEqual(train.read_state(path), self.state)
        duplicate = train.render(self.state).replace('"schema": 1', '"schema": 1,\n  "schema": 1', 1)
        for name, data in (("duplicate keys", duplicate.encode()), ("not UTF-8", b"\xff\xfe{}"), ("not JSON", b"{"),
                           ("a list", b"[]"), ("too large", b" " * (train.MAX_STATE_BYTES + 1))):
            with self.subTest(name):
                path.write_bytes(data)
                with self.assertRaises(train.TrainError):
                    train.read_state(path)
        with self.assertRaises(train.TrainError):
            train.read_state(Path(directory.name) / "missing.json")


class CollectTests(unittest.TestCase, GoldenMixin):
    def setUp(self) -> None:
        self.recording = load_recording()
        self.root = make_root(self)
        self.base = f"/repos/{REPOSITORY}"

    def collect(self, **options):
        return collect_with(self.recording, options.pop("root", self.root), **options)

    def edit(self, path: str, body=None, status: int = 200) -> None:
        self.recording["responses"][path] = {"status": status, "body": body}

    def test_the_recorded_repository_collects_into_the_expected_state_using_every_recorded_response(self) -> None:
        state, replay = self.collect(environ={"AUTOMEXIA_TRAIN_SKIP": "  2027-W01  ", "UNRELATED": "x"})
        self.assertEqual((replay.missing, replay.unused), ([], []))
        self.golden("state.json", train.render(state))
        self.assertEqual(state["variables"], {"AUTOMEXIA_RELEASE_TRAIN": None, "AUTOMEXIA_TRAIN_SKIP": "2027-W01"})

    def test_lists_too_large_for_one_reply_are_read_in_smaller_pages(self) -> None:
        class SmallPagesOnly:
            """Refuses a list reply of more than 25 items, as the byte limit does to large ones."""

            def __init__(self, inner):
                self.inner, self.refused = inner, 0

            def get(self, path):
                route, _, query = path.partition("?")
                arguments = dict(urllib.parse.parse_qsl(query))
                if "per_page" not in arguments:
                    return self.inner.get(path)
                size, page = int(arguments["per_page"]), int(arguments.get("page", 1))
                if size > 25:
                    self.refused += 1
                    raise audit.ResponseTooLarge("too large")
                start = (page - 1) * size
                arguments.update(per_page=100, page=start // 100 + 1)
                if "/actions/workflows/" in route:
                    del arguments["page"]
                reply = self.inner.get(f"{route}?{urllib.parse.urlencode(arguments)}")
                body, key = reply.body, next((key for key in ("check_runs", "workflow_runs")
                                              if isinstance(reply.body, dict) and key in reply.body), None)
                items = (body[key] if key else body)[start % 100: start % 100 + size]
                return reply._replace(body={**body, key: items} if key else items)

        narrow = SmallPagesOnly(audit.ReplayTransport(self.recording))
        state = train.collect(narrow, REPOSITORY, train.parse_time(NOW), self.root, {}, lambda _: HEAD)
        self.assertEqual(state, self.collect()[0])
        self.assertGreater(narrow.refused, 0)

    def test_the_collector_only_reads(self) -> None:
        class Reads:
            def __init__(self, inner):
                self.inner, self.calls = inner, []
            def get(self, path):
                self.calls.append(path)
                return self.inner.get(path)
        reads = Reads(audit.ReplayTransport(self.recording))
        train.collect(reads, REPOSITORY, train.parse_time(NOW), self.root, {}, lambda _: HEAD)
        self.assertTrue(reads.calls and all(path.startswith("/repos/") for path in reads.calls))

    def test_the_latest_run_of_a_check_wins_over_an_earlier_attempt(self) -> None:
        state, _ = self.collect()
        macos = next(item for item in state["checks"]["required"] if item["name"] == "macOS compile check")
        self.assertEqual((macos["status"], macos["conclusion"]), ("completed", "success"))
        runs = self.recording["responses"][f"{self.base}/commits/{HEAD}/check-runs?per_page=100&page=1"]["body"]["check_runs"]
        newest = next(run for run in runs if run["name"] == "macOS compile check" and run["id"] != 50)
        newest.update(conclusion="failure")
        state, _ = self.collect()
        self.assertEqual(next(i for i in state["checks"]["required"] if i["name"] == "macOS compile check")["conclusion"], "failure")

    def test_checks_that_are_not_required_are_not_part_of_the_state(self) -> None:
        state, _ = self.collect()
        names = [item["name"] for item in state["checks"]["required"]]
        self.assertEqual(names, train.required_check_names(self.root))
        self.assertNotIn("Release candidate gate", names)

    def test_a_missing_required_check_is_recorded_as_having_no_run(self) -> None:
        path = f"{self.base}/commits/{HEAD}/check-runs?per_page=100&page=1"
        runs = self.recording["responses"][path]["body"]["check_runs"]
        self.recording["responses"][path]["body"]["check_runs"] = [r for r in runs if r["name"] != "Dependency security"]
        state, _ = self.collect()
        item = next(i for i in state["checks"]["required"] if i["name"] == "Dependency security")
        self.assertEqual((item["status"], item["conclusion"], item["url"]), (None, None, None))
        self.assertIn(("main-checks", "fail"), reasons_of(train.plan(state)))

    def test_tags_come_from_git_and_dates_from_published_releases_only(self) -> None:
        state, _ = self.collect()
        items = {item["name"]: item["published_at"] for item in state["tags"]["items"]}
        self.assertEqual(items["v0.0.6-alpha"], "2026-12-21T10:37:00Z")
        self.assertIsNone(items["nightly-preview"])
        self.assertNotIn("v0.0.7-alpha", items)  # only a draft release names it
        self.assertFalse(state["tags"]["truncated"])

    def test_open_issues_are_sorted_by_label_and_pull_requests_are_ignored(self) -> None:
        issues = [
            {"number": 1, "title": "Blocker", "labels": [{"name": "release-blocker"}, {"name": "p1"}]},
            {"number": 2, "title": train.DEPENDENCY_WATCH_TITLE, "labels": []},
            {"number": 3, "title": "Release train 2026-W51", "labels": [{"name": "release-train"}]},
            {"number": 4, "title": "A pull request", "labels": [{"name": "release-blocker"}], "pull_request": {}},
            {"number": 5, "title": "Odd labels", "labels": ["release-blocker", 5, None]},
            {"number": "6", "title": "Number is text", "labels": [{"name": "release-blocker"}]},
            {"number": 7, "title": "Labels are not a list", "labels": 5},
            {"number": 8, "title": "Labels are a mapping", "labels": {"name": "release-blocker"}},
            "junk",
        ]
        self.edit(f"{self.base}/issues?state=open&per_page=100&page=1", issues)
        state, _ = self.collect()
        self.assertEqual(state["issues"]["release_blockers"], [{"number": 1, "title": "Blocker"}])
        self.assertEqual(state["issues"]["dependency_watch"], [{"number": 2, "title": train.DEPENDENCY_WATCH_TITLE}])
        self.assertEqual(state["issues"]["train_issues"], [{"number": 3, "title": "Release train 2026-W51"}])

    def test_only_train_branches_of_this_repository_count_as_open_trains(self) -> None:
        pulls = [
            {"number": 1, "created_at": "2026-12-21T09:00:00Z", "head": {"ref": "train/0.0.7-alpha", "repo": {"full_name": REPOSITORY}}},
            {"number": 2, "created_at": "2026-12-21T09:00:00Z", "head": {"ref": "train/0.0.7-alpha", "repo": {"full_name": "fork/terminal"}}},
            {"number": 3, "created_at": "2026-12-21T09:00:00Z", "head": {"ref": "release/0.0.7", "repo": {"full_name": REPOSITORY}}},
            {"number": 4, "created_at": "2026-12-21T09:00:00Z", "head": {"ref": "train/x", "repo": None}},
            {"number": 5, "created_at": "yesterday", "head": {"ref": "train/y", "repo": {"full_name": REPOSITORY}}},
            {"number": 6, "created_at": "2026-12-21T09:00:00Z", "head": {"ref": "train/z", "repo": ["not", "a", "mapping"]}},
            {"number": 7, "created_at": "2026-12-21T09:00:00Z", "head": "train/w"},
            "junk",
        ]
        self.edit(f"{self.base}/pulls?state=open&per_page=100&page=1", pulls)
        state, _ = self.collect()
        self.assertEqual(state["pull_requests"]["train"],
                         [{"number": 1, "head": "train/0.0.7-alpha", "created_at": "2026-12-21T09:00:00Z"}])

    def test_the_latest_workflow_runs_and_a_missing_workflow(self) -> None:
        state, _ = self.collect()
        self.assertEqual(state["runs"]["performance_trend"]["latest_success"]["created_at"], "2026-12-22T04:23:00Z")
        self.assertEqual(state["runs"]["deep_assurance"], {"workflow": "nightly.yml", "latest": None, "latest_success": None})
        query = "branch=main&status=completed&exclude_pull_requests=true&per_page=100"
        self.edit(f"{self.base}/actions/workflows/nightly.yml/runs?{query}", {"message": "Not Found"}, 404)
        state, _ = self.collect()
        self.assertIsNone(state["runs"]["deep_assurance"])
        self.assertEqual(train.plan(state)["decision"], "prepare")  # reported later, never a skip rule
        self.edit(f"{self.base}/actions/workflows/nightly.yml/runs?{query}", {"message": "Server Error"}, 500)
        with self.assertRaisesRegex(train.TrainError, "answered 500"):
            self.collect()

    def test_pages_are_followed_and_a_full_last_page_is_reported_as_truncated(self) -> None:
        names = [f"v0.1.{n}-alpha" for n in range(100)]
        self.edit(f"{self.base}/tags?per_page=100&page=1", [{"name": name} for name in names])
        self.edit(f"{self.base}/tags?per_page=100&page=2", [{"name": "v0.2.0-alpha"}])
        state, replay = self.collect()
        names = {item["name"] for item in state["tags"]["items"]}
        self.assertTrue(set(names) >= {*[f"v0.1.{n}-alpha" for n in range(100)], "v0.2.0-alpha", "v0.0.6-alpha"})
        self.assertEqual(replay.unused, [])
        self.assertFalse(state["tags"]["truncated"])
        with mock.patch.object(train, "MAX_TAG_PAGES", 1):
            state, _ = self.collect()
        self.assertTrue(state["tags"]["truncated"])
        self.assertIn(("version", "unknown"), reasons_of(train.plan(state)))

    def test_a_cut_short_check_list_is_recorded(self) -> None:
        path = f"{self.base}/commits/{HEAD}/check-runs?per_page=100&page=1"
        body = self.recording["responses"][path]["body"]
        body["check_runs"] = (body["check_runs"] * 20)[:100]
        with mock.patch.object(train, "MAX_CHECK_PAGES", 1):
            state, _ = self.collect()
        self.assertTrue(state["checks"]["truncated"])

    def test_the_default_branch_comes_from_the_repository_not_from_a_constant(self) -> None:
        recording = json.loads(json.dumps(self.recording).replace("/branches/main", "/branches/trunk").replace('"default_branch": "main"', '"default_branch": "trunk"').replace("branch=main", "branch=trunk"))
        state, replay = collect_with(recording, self.root)
        self.assertEqual((state["default_branch"], replay.missing), ("trunk", []))

    def test_hostile_text_from_the_api_is_cleaned_and_bounded(self) -> None:
        hostile = "Crash \x1b[31mred\x1b[0m\n# heading " + "x" * 500
        self.edit(f"{self.base}/issues?state=open&per_page=100&page=1",
                  [{"number": 1, "title": hostile, "labels": [{"name": "release-blocker"}]}])
        state, _ = self.collect()
        title = state["issues"]["release_blockers"][0]["title"]
        self.assertLessEqual(len(title), train.MAX_TEXT)
        self.assertTrue(title.isprintable() and "\n" not in title)
        self.assertTrue(title.startswith("Crash"))

    def test_the_fragment_summary_uses_the_changelog_tool_and_reports_problems(self) -> None:
        (self.root / "changes" / "bad.md").write_text("Wrong\n\n- x\n", encoding="utf-8")
        (self.root / "changes" / "breaking.md").write_text("Removed\n\n- Remove the flag.\n  BREAKING CHANGE: use the new one.\n", encoding="utf-8")
        summary = train.fragment_summary(self.root)
        self.assertEqual((summary["fragments"], summary["breaking"]), (4, 1))
        self.assertTrue(summary["problems"])
        self.assertIn(("fragments", "fail"), reasons_of(train.plan(self.collect()[0])))

    def test_failures_to_collect_are_errors_not_skips(self) -> None:
        cases = {
            "the repository is not found": (self.base, {"message": "Not Found"}, 404, "answered 404"),
            "the token is refused": (self.base, {"message": "Bad credentials"}, 401, "needs read access"),
            "rate limited": (f"{self.base}/tags?per_page=100&page=1", {"message": "rate limit exceeded"}, 403, "rate limited"),
            "GitHub fails": (f"{self.base}/releases?per_page=100&page=1", {"message": "boom"}, 500, "answered 500"),
            "the default branch is not named": (self.base, {"full_name": REPOSITORY}, 200, "default branch"),
            "the branch has no commit": (f"{self.base}/branches/main", {"name": "main"}, 200, "head commit"),
            "the commit hash is odd": (f"{self.base}/branches/main", {"commit": {"sha": "abc", "commit": {"committer": {"date": None}}}}, 200, "40-character"),
            "a list is not a list": (f"{self.base}/issues?state=open&per_page=100&page=1", {"items": []}, 200, "unexpected body"),
            "check runs are not a list": (f"{self.base}/commits/{HEAD}/check-runs?per_page=100&page=1", {"check_runs": "none"}, 200, "unexpected body"),
        }
        for name, (path, body, status, expected) in cases.items():
            with self.subTest(name):
                recording = copy.deepcopy(self.recording)
                recording["responses"][path] = {"status": status, "body": body}
                with self.assertRaisesRegex(train.TrainError, expected):
                    collect_with(recording, self.root)
        with self.assertRaisesRegex(train.TrainError, "answered 404"):
            collect_with({"responses": {}}, self.root)

    def test_a_checkout_that_is_not_the_head_commit_is_refused_before_anything_else_is_read(self) -> None:
        for head in (None, "1" * 40):
            with self.subTest(head=head), self.assertRaisesRegex(train.TrainError, "checkout is at"):
                collect_with(self.recording, self.root, head=head)
        replay = audit.ReplayTransport(self.recording)
        with self.assertRaises(train.TrainError):
            train.collect(replay, REPOSITORY, train.parse_time(NOW), self.root, {}, lambda _: "2" * 40)
        self.assertEqual(len(replay.requests), 2)

    def test_the_repository_files_the_collector_needs_must_be_readable(self) -> None:
        (self.root / train.PROTECTION_FILE).write_text("{", encoding="utf-8")
        with self.assertRaisesRegex(train.TrainError, "required checks"):
            self.collect()
        (self.root / train.PROTECTION_FILE).write_text(json.dumps({"ordinary_ci": {"required_checks": []}}), encoding="utf-8")
        with self.assertRaisesRegex(train.TrainError, "required checks"):
            self.collect()
        (self.root / train.PROTECTION_FILE).unlink()
        with self.assertRaisesRegex(train.TrainError, "required checks"):
            self.collect()
        broken = make_root(self, version="soon")
        with self.assertRaisesRegex(train.TrainError, "workspace version"):
            self.collect(root=broken)
        (broken / "Cargo.toml").unlink()
        with self.assertRaisesRegex(train.TrainError, "workspace version"):
            self.collect(root=broken)

    def test_the_main_policy_check_is_read_once_even_if_the_policy_lists_it(self) -> None:
        policy = {"ordinary_ci": {"required_checks": ["A", train.MAIN_POLICY_CHECK]}}
        (self.root / train.PROTECTION_FILE).write_text(json.dumps(policy), encoding="utf-8")
        self.assertEqual(train.required_check_names(self.root), ["A", train.MAIN_POLICY_CHECK])


class CommandLineTests(unittest.TestCase):
    def setUp(self) -> None:
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.work = Path(directory.name)
        self.root = make_root(self)
        self.state_path = self.work / "state.json"

    def run_cli(self, *argv: str, environ: dict | None = None, recording: dict | None = None, head: str = HEAD):
        replay = audit.ReplayTransport(recording or load_recording())
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            try:
                code = train.run(list(argv), environ or {"GITHUB_REPOSITORY": REPOSITORY}, lambda _url: replay, lambda _root: head)
            except (train.TrainError, audit.AuditError) as error:
                print(f"release_train: error: {error}", file=err)
                code = 2
        return code, out.getvalue(), err.getvalue()

    def collect(self) -> None:
        code, out, err = self.run_cli("collect", "--now", NOW, "--state-out", str(self.state_path), "--root", str(self.root))
        self.assertEqual((code, err), (0, ""))
        self.assertIn("Collected the state of example/terminal at 9f3c2a1b7d5e", out)

    def test_collect_then_plan_then_next_version(self) -> None:
        self.collect()
        out_path = self.work / "plan.json"
        code, out, _ = self.run_cli("plan", "--state", str(self.state_path), "--out", str(out_path))
        result = json.loads(out)
        self.assertEqual((code, result["decision"], result["version"]), (0, "prepare", "0.0.7-alpha"))
        self.assertEqual(out_path.read_text(encoding="utf-8"), out)
        self.assertTrue(out.endswith("}\n") and out.isascii())
        code, out, _ = self.run_cli("plan", "--state", str(self.state_path), "--text")
        self.assertEqual((code, out.splitlines()[0]), (0, "**Train 2026-W52: prepare 0.0.7-alpha** (patch bump) from ` 9f3c2a1 `, the head of the default branch, for Sunday 2026-12-27."))
        code, out, _ = self.run_cli("next-version", "--state", str(self.state_path))
        self.assertEqual((code, json.loads(out)["version"]), (0, "0.0.7-alpha"))
        code, out, _ = self.run_cli("next-version", "--state", str(self.state_path), "--channel", "stable", "--text")
        self.assertEqual(code, 1)
        self.assertIn("No stable version can be chosen", out)

    def test_a_skipped_week_still_exits_zero_and_says_why(self) -> None:
        self.collect()
        code, out, _ = self.run_cli("plan", "--state", str(self.state_path), "--now", "2026-12-28T09:00:00Z")
        result = json.loads(out)
        self.assertEqual((code, result["train"]), (0, "2026-W53"))
        state = json.loads(self.state_path.read_text(encoding="utf-8"))
        state["variables"]["AUTOMEXIA_TRAIN_SKIP"] = "2026-W52"
        self.state_path.write_text(train.render(state), encoding="utf-8")
        code, out, _ = self.run_cli("plan", "--state", str(self.state_path))
        self.assertEqual((code, json.loads(out)["decision"]), (0, "skip"))

    def test_collection_reads_the_variables_from_the_environment(self) -> None:
        environ = {"GITHUB_REPOSITORY": REPOSITORY, "AUTOMEXIA_TRAIN_SKIP": "2026-W52"}
        code, _, _ = self.run_cli("collect", "--now", NOW, "--state-out", str(self.state_path), "--root", str(self.root), environ=environ)
        self.assertEqual(code, 0)
        code, out, _ = self.run_cli("plan", "--state", str(self.state_path))
        self.assertEqual(json.loads(out)["reasons"][0]["rule"], "owner-skip")

    def test_errors_exit_two_with_one_line_and_never_print_a_traceback(self) -> None:
        cases = {
            "a time without the Z": ("collect", "--now", "2026-12-25 14:41", "--state-out", str(self.state_path)),
            "a missing state": ("plan", "--state", str(self.work / "missing.json")),
            "a missing state for next-version": ("next-version", "--state", str(self.work / "missing.json")),
            "a bad simulated time": ("plan", "--state", str(self.state_path), "--now", "tomorrow"),
        }
        self.collect()
        for name, argv in cases.items():
            with self.subTest(name):
                code, out, err = self.run_cli(*argv)
                self.assertEqual((code, out), (2, ""))
                self.assertTrue(err.startswith("release_train: error:") and err.count("\n") == 1, err)
        code, _, err = self.run_cli("collect", "--now", NOW, "--state-out", str(self.work / "x.json"), "--root", str(self.root), head="3" * 40)
        self.assertEqual(code, 2)
        self.assertIn("checkout is at", err)
        self.assertFalse((self.work / "x.json").exists())

    def test_the_state_file_is_replaced_whole_or_not_at_all(self) -> None:
        self.collect()
        before = self.state_path.read_bytes()
        with mock.patch.object(os, "replace", side_effect=OSError("disk full")), self.assertRaises(OSError):
            train.write_atomic(self.state_path, "{}")
        self.assertEqual(self.state_path.read_bytes(), before)
        self.assertEqual([path.name for path in self.work.iterdir() if path.suffix == ".tmp"], [])

    def test_an_unwritable_output_is_an_error_not_a_traceback(self) -> None:
        self.collect()
        missing = self.work / "no-such-folder" / "plan.json"
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err), mock.patch.object(
                train, "run", side_effect=lambda *a, **k: train.write_atomic(missing, "{}")):
            code = train.main(["plan", "--state", str(self.state_path)])
        self.assertEqual(code, 2)
        self.assertTrue(err.getvalue().startswith("release_train: error: could not write the output"))

    def test_the_simulated_time_may_carry_any_offset_but_is_reported_in_utc(self) -> None:
        self.collect()
        state = train.read_state(self.state_path)
        plus_two = datetime.datetime(2026, 12, 25, 16, 41, tzinfo=datetime.timezone(datetime.timedelta(hours=2)))
        self.assertEqual(train.plan(state, plus_two)["now"], "2026-12-25T14:41:00Z")
        late = datetime.datetime(2026, 12, 28, 0, 30, tzinfo=datetime.timezone(datetime.timedelta(hours=2)))
        self.assertEqual(train.plan(state, late)["train"], "2026-W52")  # still Sunday evening in UTC

    def test_unknown_commands_and_missing_arguments_are_usage_errors(self) -> None:
        for argv in ((), ("decide",), ("plan",), ("collect", "--now", NOW), ("plan", "--state", "s", "--channel", "nightly")):
            with self.subTest(argv=argv), contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit) as raised:
                train.run(list(argv), {})
            self.assertEqual(raised.exception.code, 2)

    @unittest.skipUnless(shutil.which("git"), "git is not installed")
    def test_the_checkout_head_is_read_with_git(self) -> None:
        repository = make_root(self)
        environment = {**os.environ, "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@example.test",
                       "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": "t@example.test"}
        for argv in (["init", "-q"], ["add", "-A"], ["commit", "-q", "-m", "x", "--no-gpg-sign"]):
            subprocess.run(["git", "-C", str(repository), *argv], check=True, env=environment, capture_output=True)
        head = train.git_head(repository)
        self.assertRegex(head or "", r"[0-9a-f]{40}")
        self.assertIsNone(train.git_head(self.work))
        with mock.patch("subprocess.run", side_effect=OSError("no git")):
            self.assertIsNone(train.git_head(repository))


def audit_report(name: str) -> dict:
    """The JSON report of the settings audit replayed from a recorded fixture."""
    out = io.StringIO()
    code = audit.main(["--replay", str(REPOSITORY_ROOT / "tests" / "fixtures" / "github-audit" / name), "--json"],
                      environ={}, stdout=out, stderr=io.StringIO())
    assert code in (audit.EXIT_COMPLETE, audit.EXIT_INCOMPLETE)
    return json.loads(out.getvalue())


class PlanExpectationAndSmokeTests(unittest.TestCase):
    def setUp(self) -> None:
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.work = Path(directory.name)
        self.state = baseline(self)
        self.state_path = self.work / "state.json"
        self.state_path.write_text(train.render(self.state), encoding="utf-8")

    def run_cli(self, *argv: str):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = train.main(list(argv))
        return code, out.getvalue(), err.getvalue()

    def test_an_expected_version_must_be_exactly_what_the_plan_prepares(self) -> None:
        code, out, err = self.run_cli("plan", "--state", str(self.state_path), "--expect-version", "0.0.7-alpha")
        self.assertEqual((code, err, json.loads(out)["version"]), (0, "", "0.0.7-alpha"))
        code, out, err = self.run_cli("plan", "--state", str(self.state_path), "--expect-version", "0.0.8-alpha")
        self.assertEqual(code, 1)
        self.assertEqual(json.loads(out)["decision"], "prepare")  # the plan is still printed in full
        self.assertIn("does not prepare 0.0.8-alpha (decision: prepare, version: 0.0.7-alpha)", err)
        skipped = json.loads(self.state_path.read_text(encoding="utf-8"))
        skipped["variables"]["AUTOMEXIA_TRAIN_SKIP"] = "off"
        self.state_path.write_text(train.render(skipped), encoding="utf-8")
        code, _, err = self.run_cli("plan", "--state", str(self.state_path), "--expect-version", "0.0.7-alpha")
        self.assertEqual(code, 1)
        self.assertIn("(decision: skip, version: none)", err)

    def test_a_malformed_expected_version_is_a_usage_error(self) -> None:
        for value in ("latest", "0.0.7-beta", "../x", ""):
            with self.subTest(value=value):
                code, out, err = self.run_cli("plan", "--state", str(self.state_path), "--expect-version", value)
                self.assertEqual((code, out), (2, ""))
                self.assertIn("--expect-version must be a release version", err)

    def test_a_token_that_reads_administration_settings_passes_the_smoke_check(self) -> None:
        result = train.app_smoke(audit_report("public-administrator.json"))
        self.assertTrue(result["ok"])
        self.assertEqual([item["status"] for item in result["checked"]], ["read", "read"])
        self.assertIn("can read the administration settings (2 of 2", result["summary"])

    def test_a_metadata_only_token_fails_the_smoke_check_and_says_what_to_check(self) -> None:
        result = train.app_smoke(audit_report("public-metadata-only-token.json"))
        self.assertFalse(result["ok"])
        self.assertEqual([item["status"] for item in result["checked"]], ["unreadable", "unreadable"])
        self.assertIn("cannot read the administration settings", result["summary"])
        self.assertIn("Administration read permission", result["summary"])

    def test_a_missing_row_is_never_a_pass(self) -> None:
        report = audit_report("public-administrator.json")
        for section in report["sections"]:
            section["rows"] = [row for row in section["rows"] if row["setting"] != "Classic branch protection on main"]
        result = train.app_smoke(report)
        self.assertEqual((result["ok"], result["checked"][1]), (False, {"setting": "Classic branch protection on main", "status": "missing"}))

    def test_a_malformed_audit_report_is_an_error(self) -> None:
        for report in (None, [], {}, {"sections": "x"}, {"sections": [5]}, {"sections": [{"rows": "x"}]},
                       {"sections": [{"rows": []}] * (train.MAX_LIST + 1)}):
            with self.subTest(report=str(report)[:30]), self.assertRaises(train.TrainError):
                train.app_smoke(report)
        self.assertFalse(train.app_smoke({"sections": [{"rows": [5, {"setting": 1}]}]})["ok"])

    def test_the_smoke_command_exits_zero_only_when_the_token_could_read(self) -> None:
        for name, expected in (("public-administrator.json", 0), ("public-metadata-only-token.json", 1)):
            with self.subTest(name):
                path = self.work / name
                path.write_text(json.dumps(audit_report(name)), encoding="utf-8")
                code, out, _ = self.run_cli("app-smoke", "--audit", str(path))
                self.assertEqual((code, json.loads(out)["ok"]), (expected, expected == 0))
                code, out, _ = self.run_cli("app-smoke", "--audit", str(path), "--text")
                self.assertEqual(code, expected)
                self.assertTrue(out.startswith("The release bot token"))
        code, out, err = self.run_cli("app-smoke", "--audit", str(self.work / "missing.json"))
        self.assertEqual((code, out), (2, ""))
        (self.work / "big.json").write_bytes(b" " * (train.MAX_AUDIT_BYTES + 1))
        self.assertEqual(self.run_cli("app-smoke", "--audit", str(self.work / "big.json"))[0], 2)
        (self.work / "bad.json").write_text("{", encoding="utf-8")
        self.assertEqual(self.run_cli("app-smoke", "--audit", str(self.work / "bad.json"))[0], 2)


class RepositoryConsistencyTests(unittest.TestCase):
    """The rules name checks, issues and workflows that live elsewhere; keep the names in step."""

    def workflows(self) -> dict[str, str]:
        return {path.name: path.read_text(encoding="utf-8") for path in (REPOSITORY_ROOT / ".github/workflows").glob("*.yml")}

    def test_every_required_check_and_the_main_policy_check_is_a_real_job_name(self) -> None:
        text = "\n".join(self.workflows().values())
        for name in train.required_check_names(REPOSITORY_ROOT):
            self.assertRegex(text, rf"(?m)^\s+name: {re.escape(name)}\s*$", name)
        self.assertEqual(train.required_check_names(REPOSITORY_ROOT)[-1], train.MAIN_POLICY_CHECK)

    def test_the_checks_that_may_be_skipped_on_main_are_gated_to_pull_requests(self) -> None:
        text = self.workflows()["ci.yml"]
        for name in train.PULL_REQUEST_ONLY_CHECKS:
            block = re.search(rf"(?m)^\s+name: {re.escape(name)}\n\s+if: (.+)$", text)
            self.assertIsNotNone(block, name)
            self.assertIn("github.event_name == 'pull_request'", block.group(1))

    def test_the_dependency_watch_issue_title_matches_the_workflow_that_opens_it(self) -> None:
        self.assertIn(f"title='{train.DEPENDENCY_WATCH_TITLE}'", self.workflows()["dependency-watch.yml"])

    def test_the_workflows_whose_latest_runs_are_recorded_exist(self) -> None:
        for workflow in train.WORKFLOW_RUNS.values():
            self.assertIn(workflow, self.workflows())

    def test_the_real_fragments_and_policy_collect_into_a_valid_shape(self) -> None:
        summary = train.fragment_summary(REPOSITORY_ROOT)
        self.assertEqual(summary["problems"], [])
        self.assertIsInstance(summary["user_visible"], bool)
        self.assertEqual(set(summary["categories"]), set(train.changelog.CATEGORIES))

    def test_the_variables_and_commands_are_documented(self) -> None:
        text = (REPOSITORY_ROOT / "docs/RELEASE-TRAIN.md").read_text(encoding="utf-8")
        for name in (*train.TRAIN_VARIABLES, "release_train.py", "collect", "next-version"):
            self.assertIn(name, text, name)


if __name__ == "__main__":
    unittest.main()
