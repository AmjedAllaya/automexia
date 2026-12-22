#!/usr/bin/env python3
"""Tests for the release train preparation tool: the in-memory build and the Git Data API publisher.

The publisher is exercised against an in-memory GitHub that applies the same path allowlist as the
real client and refuses unknown objects, so a request the real API would reject fails here too.
"""

from __future__ import annotations

import base64
import contextlib
import dataclasses
import datetime
import hashlib
import io
import json
import re
import tempfile
import unittest
import urllib.error
import urllib.parse
from pathlib import Path
from unittest import mock

import github_state_audit as audit
import release_train as train
import test_release_train as support
import train_fixture as fixture
import train_prepare as prepare
from train_fixture import DATE, HEAD, NEW, PREVIOUS_TAG

REPOSITORY = "example/terminal"
REPOSITORY_ROOT = fixture.REPOSITORY_ROOT
BRANCH = f"train/{NEW}"


def sha_of(*parts: object) -> str:
    return hashlib.sha1(json.dumps(parts, sort_keys=True).encode("utf-8")).hexdigest()


class FakeGitHub(prepare.Client):
    """The few Git Data API routes the publisher uses, with GitHub's rules about unknown objects."""

    def __init__(self, base: str = HEAD, default_branch: str = "main") -> None:
        super().__init__("https://api.example.invalid", "token-for-tests", REPOSITORY)
        self.default_branch = default_branch
        self.base_tree = sha_of("base tree")
        self.commits = {base: {"message": "base", "tree": self.base_tree, "parents": []}}
        self.refs = {default_branch: base}
        self.blobs: dict[str, str] = {}
        self.trees: dict[str, list[dict]] = {}
        self.pulls: list[dict] = []
        self.log: list[tuple[str, str]] = []
        self.faults: list[tuple[str, str, int, str]] = []

    def fail(self, method: str, fragment: str, status: int, message: str = "boom") -> None:
        self.faults.append((method, fragment, status, message))

    def writes(self, fragment: str = "") -> list[tuple[str, str]]:
        return [item for item in self.log if item[0] != "GET" and fragment in item[1]]

    def reply(self, status: int, body: object) -> audit.Response:
        message = body.get("message", "") if isinstance(body, dict) else ""
        return audit.Response(status, body, message)

    def send(self, method: str, path: str, body: dict | None) -> audit.Response:
        self.log.append((method, path.split("?")[0].removeprefix(f"/repos/{REPOSITORY}/")))
        for fault_method, fragment, status, message in self.faults:
            if fault_method == method and fragment in path:
                return self.reply(status, {"message": message})
        root = f"/repos/{REPOSITORY}/"
        route, _, query = path.removeprefix(root).partition("?")
        if method == "GET" and route.startswith("branches/"):
            name = urllib.parse.unquote(route.removeprefix("branches/"))
            return self.reply(200, {"commit": {"sha": self.refs[name]}}) if name in self.refs else self.reply(404, {})
        if method == "GET" and route.startswith("git/commits/"):
            commit = self.commits.get(route.removeprefix("git/commits/"))
            if commit is None:
                return self.reply(404, {"message": "Not Found"})
            return self.reply(200, {"message": commit["message"], "tree": {"sha": commit["tree"]},
                                    "parents": [{"sha": parent} for parent in commit["parents"]]})
        if method == "GET" and route.startswith("git/ref/heads/"):
            name = route.removeprefix("git/ref/heads/")
            return self.reply(200, {"object": {"sha": self.refs[name]}}) if name in self.refs \
                else self.reply(404, {"message": "Not Found"})
        if method == "GET" and route == "pulls":
            wanted_query = urllib.parse.parse_qs(query)
            wanted = wanted_query["head"][0].split(":", 1)[1]
            state = wanted_query["state"][0]
            return self.reply(200, [pull for pull in self.pulls if pull["head"]["ref"] == wanted
                                    and state in ("all", pull["state"])])
        if method == "POST" and route == "git/blobs":
            if body["encoding"] != "base64":
                return self.reply(422, {"message": "bad encoding"})
            sha = hashlib.sha1(base64.b64decode(body["content"])).hexdigest()
            self.blobs[sha] = base64.b64decode(body["content"]).decode("utf-8")
            return self.reply(201, {"sha": sha})
        if method == "POST" and route == "git/trees":
            for entry in body["tree"]:
                if entry["sha"] is not None and entry["sha"] not in self.blobs:
                    return self.reply(422, {"message": "tree entry sha is unknown"})
            sha = sha_of(body["base_tree"], body["tree"])
            self.trees[sha] = body["tree"]
            return self.reply(201, {"sha": sha})
        if method == "POST" and route == "git/commits":
            if body["tree"] not in self.trees or any(parent not in self.commits for parent in body["parents"]):
                return self.reply(422, {"message": "unknown tree or parent"})
            if "author" in body or "committer" in body:
                return self.reply(422, {"message": "the release bot is the author"})
            sha = sha_of(body["message"], body["tree"], body["parents"])
            self.commits[sha] = {"message": body["message"], "tree": body["tree"], "parents": body["parents"]}
            return self.reply(201, {"sha": sha})
        if method == "POST" and route == "git/refs":
            name = body["ref"].removeprefix("refs/heads/")
            if name in self.refs or body["sha"] not in self.commits:
                return self.reply(422, {"message": "Reference already exists"})
            self.refs[name] = body["sha"]
            return self.reply(201, {"ref": body["ref"]})
        if method == "PATCH" and route.startswith("git/refs/heads/"):
            name = route.removeprefix("git/refs/heads/")
            if name not in self.refs or body["sha"] not in self.commits:
                return self.reply(422, {"message": "Reference does not exist"})
            if name == self.default_branch or body.get("force") is not True:
                return self.reply(422, {"message": "not a fast-forward"})
            self.refs[name] = body["sha"]
            return self.reply(200, {"ref": f"refs/heads/{name}"})
        if method == "POST" and route == "pulls":
            number = len(self.pulls) + 1
            self.pulls.append({"number": number, "state": "open", "title": body["title"], "body": body["body"],
                               "created_at": f"{fixture.DATE}T14:45:00Z", "merged_at": None,
                               "labels": [], "head": {"ref": body["head"], "repo": {"full_name": REPOSITORY}}})
            return self.reply(201, {"number": number})
        if method == "PATCH" and route.startswith("pulls/"):
            pull = self.pulls[int(route.removeprefix("pulls/")) - 1]
            pull.update({key: value for key, value in body.items() if key in ("title", "body")})
            return self.reply(200, {"number": pull["number"]})
        if method == "POST" and route.startswith("issues/") and route.endswith("/labels"):
            pull = self.pulls[int(route.split("/")[1]) - 1]
            pull["labels"] += [{"name": name} for name in body["labels"]]
            return self.reply(200, pull["labels"])
        raise AssertionError(f"the fake has no route for {method} {path}")


WEEK_BEFORE = f"{datetime.date.fromisoformat(fixture.DATE) - datetime.timedelta(days=7)}T14:45:00Z"


class Prepared:
    """The fixture repository and what the train prepares from it."""

    def __init__(self, test: unittest.TestCase, fragments: dict[str, str] | None = None) -> None:
        self.root = fixture.make_base(test, fragments)
        self.value = prepare.build(self.root, fixture.make_plan(), fixture.OLD_TAGS, PREVIOUS_TAG)


class BuildTests(unittest.TestCase):
    def setUp(self) -> None:
        self.prepared = Prepared(self, None)
        self.value = self.prepared.value

    def test_the_preparation_writes_every_version_file_the_changelog_and_the_notes_and_consumes_the_fragments(self) -> None:
        names = set(self.value.files)
        for expected in ("Cargo.toml", "Cargo.lock", "fuzz/Cargo.lock", "librio-wasm/Cargo.toml", "CHANGELOG.md",
                         "packaging/linux/changelog.Debian", f"docs/public-release/notes/{NEW}.md"):
            with self.subTest(file=expected):
                self.assertIn(expected, names)
        self.assertTrue(any(name.endswith(".metainfo.xml") for name in names))
        self.assertEqual(self.value.deletions, tuple(f"changes/{name}" for name in sorted(fixture.FRAGMENTS)))
        self.assertEqual((self.value.version, self.value.date, self.value.base), (NEW, DATE, HEAD))
        self.assertEqual(self.value.branch, BRANCH)
        self.assertEqual(self.value.title, f"chore(release): {NEW}")
        self.assertEqual(self.value.categories["Added"], 1)
        self.assertEqual(self.value.categories["Security"], 1)

    def test_every_written_file_is_bounded_lf_text_that_ends_with_a_newline(self) -> None:
        for path, text in self.value.files.items():
            with self.subTest(file=path):
                self.assertTrue(text.endswith("\n"))
                self.assertNotIn("\r", text)
                self.assertNotIn("\x00", text)
                self.assertLess(len(text.encode("utf-8")), prepare.MAX_FILE_BYTES)

    def test_the_notes_are_a_draft_that_the_review_check_still_rejects(self) -> None:
        text = self.value.files[f"docs/public-release/notes/{NEW}.md"]
        self.assertIn("DRAFT", text)
        self.assertTrue(text.startswith(f"# Automexia Terminal {NEW}\n"))

    def test_the_debian_entry_takes_its_bullets_from_the_draft_highlights_without_the_draft_prefix(self) -> None:
        text = self.value.files["packaging/linux/changelog.Debian"]
        entry = text.split("\n\n -- ", 1)[0]
        self.assertIn("  * Reject hostile paths in imports.", entry)
        self.assertNotIn("DRAFT", entry)

    def test_the_changelog_gains_a_dated_section_for_the_version(self) -> None:
        text = self.value.files["CHANGELOG.md"]
        self.assertIn(f"## [{NEW}] - {DATE}", text)
        self.assertIn("Add the tab strip.", text)

    def test_building_twice_gives_the_same_bytes(self) -> None:
        again = prepare.build(self.prepared.root, fixture.make_plan(), fixture.OLD_TAGS, PREVIOUS_TAG)
        self.assertEqual(again, self.value)

    def test_building_changes_nothing_in_the_checkout(self) -> None:
        before = fixture.listing(self.prepared.root)
        prepare.build(self.prepared.root, fixture.make_plan(), fixture.OLD_TAGS, PREVIOUS_TAG)
        self.assertEqual(fixture.listing(self.prepared.root), before)

    def test_a_removed_entry_or_a_breaking_change_is_flagged(self) -> None:
        root = fixture.make_base(self, {**fixture.FRAGMENTS,
                                        "drop-flag.md": "Removed\n\n- Drop the old flag.\n  BREAKING CHANGE: use --new.\n"})
        value = prepare.build(root, fixture.make_plan(), fixture.OLD_TAGS, PREVIOUS_TAG)
        self.assertEqual(value.flags, ("removed", "breaking"))
        body = prepare.pull_request_body(value, REPOSITORY, "a" * 40)
        self.assertIn("flagged removed, breaking", body)

    def test_a_plan_that_does_not_prepare_a_release_is_refused(self) -> None:
        for change in ({"decision": "skip"}, {"kind": "next-version"}):
            with self.subTest(change=change), self.assertRaisesRegex(train.TrainError, "does not decide to prepare"):
                prepare.build(self.prepared.root, {**fixture.make_plan(), **change}, fixture.OLD_TAGS, PREVIOUS_TAG)

    def test_a_plan_without_a_valid_version_date_or_head_is_refused(self) -> None:
        for change, pattern in (({"version": "1.2"}, "version or release date"), ({"version": None}, "version or release date"),
                                ({"release_date": "2026-02-30"}, "version or release date"),
                                ({"release_date": None}, "version or release date"),
                                ({"head": "main"}, "head commit"), ({"head": None}, "head commit")):
            with self.subTest(change=change), self.assertRaisesRegex(train.TrainError, pattern):
                prepare.build(self.prepared.root, {**fixture.make_plan(), **change}, fixture.OLD_TAGS, PREVIOUS_TAG)

    def test_a_version_that_is_not_newer_than_the_workspace_or_a_published_tag_is_refused(self) -> None:
        with self.assertRaisesRegex(train.TrainError, "could not bump the version"):
            prepare.build(self.prepared.root, fixture.make_plan(version=PREVIOUS_TAG.removeprefix("v")),
                          fixture.OLD_TAGS, PREVIOUS_TAG)
        with self.assertRaisesRegex(train.TrainError, "could not bump the version"):
            prepare.build(self.prepared.root, fixture.make_plan(), [*fixture.OLD_TAGS, f"v{fixture.AFTER}"], PREVIOUS_TAG)

    def test_a_release_date_before_the_newest_recorded_release_is_refused(self) -> None:
        with self.assertRaisesRegex(train.TrainError, "could not bump the version"):
            prepare.build(self.prepared.root, fixture.make_plan(date="2020-01-05"), fixture.OLD_TAGS, PREVIOUS_TAG)

    def test_a_malformed_fragment_or_no_fragment_stops_the_build_with_the_reason(self) -> None:
        bad = fixture.make_base(self, {"oops.md": "Everything\n\n- Add something.\n"})
        with self.assertRaises(train.TrainError):
            prepare.build(bad, fixture.make_plan(), fixture.OLD_TAGS, PREVIOUS_TAG)
        none = fixture.make_base(self, {})
        with self.assertRaisesRegex(train.TrainError, "release notes"):
            prepare.build(none, fixture.make_plan(), fixture.OLD_TAGS, PREVIOUS_TAG)

    def test_a_changelog_that_already_has_the_version_is_refused(self) -> None:
        root = self.prepared.root
        path = root / "CHANGELOG.md"
        text = path.read_text(encoding="utf-8")
        path.write_text(text.replace("## [Unreleased]\n", f"## [Unreleased]\n\n## [{NEW}] - {DATE}\n", 1), encoding="utf-8")
        with self.assertRaises(train.TrainError):
            prepare.build(root, fixture.make_plan(), fixture.OLD_TAGS, PREVIOUS_TAG)

    def test_a_stray_file_in_the_fragment_folder_is_a_warning_that_stops_the_build(self) -> None:
        root = fixture.make_base(self, {**fixture.FRAGMENTS, "stray.txt": "not a fragment\n"})
        with self.assertRaisesRegex(train.TrainError, "malformed"):
            prepare.build(root, fixture.make_plan(), fixture.OLD_TAGS, PREVIOUS_TAG)

    def test_a_changelog_the_assembler_calls_already_assembled_is_refused(self) -> None:
        real = prepare.changelog.assemble
        with mock.patch.object(prepare.changelog, "assemble",
                               lambda *args, **kwargs: dataclasses.replace(real(*args, **kwargs), already_assembled=True)):
            with self.assertRaisesRegex(train.TrainError, "already has a section"):
                prepare.build(self.prepared.root, fixture.make_plan(), fixture.OLD_TAGS, PREVIOUS_TAG)

    def test_a_consumed_path_that_escapes_the_repository_is_never_returned(self) -> None:
        real = prepare.changelog.assemble
        with mock.patch.object(prepare.changelog, "assemble",
                               lambda *args, **kwargs: dataclasses.replace(real(*args, **kwargs),
                                                                           consumed=("changes/../../escape.md",))):
            with self.assertRaisesRegex(train.TrainError, "unexpected path"):
                prepare.build(self.prepared.root, fixture.make_plan(), fixture.OLD_TAGS, PREVIOUS_TAG)

    def test_notes_that_fail_their_own_check_stop_the_build(self) -> None:
        with mock.patch.object(prepare.release_notes, "check_text", return_value=["a section is missing"]):
            with self.assertRaisesRegex(train.TrainError, "fail their own check: a section is missing"):
                prepare.build(self.prepared.root, fixture.make_plan(), fixture.OLD_TAGS, PREVIOUS_TAG)

    def test_unsafe_paths_are_never_written(self) -> None:
        for path in ("../escape.md", "/absolute.md", ".github/workflows/x.yml", "a b.md", "a//b.md", "a/../b.md"):
            with self.subTest(path=path), self.assertRaisesRegex(train.TrainError, "unexpected path"):
                prepare.safe_paths([path])
        prepare.safe_paths(["docs/public-release/notes/0.0.7-alpha.md", "changes/a-b_c.md", "Cargo.lock"])

    def test_a_preparation_that_is_too_large_is_refused(self) -> None:
        with mock.patch.object(prepare, "MAX_TOTAL_BYTES", 100), self.assertRaisesRegex(train.TrainError, "larger than the train allows"):
            prepare.build(self.prepared.root, fixture.make_plan(), fixture.OLD_TAGS, PREVIOUS_TAG)
        with mock.patch.object(prepare, "MAX_FILE_BYTES", 100), self.assertRaisesRegex(train.TrainError, "bounded LF text"):
            prepare.build(self.prepared.root, fixture.make_plan(), fixture.OLD_TAGS, PREVIOUS_TAG)
        with mock.patch.object(prepare, "MAX_DELETIONS", 1), self.assertRaisesRegex(train.TrainError, "more files"):
            prepare.build(self.prepared.root, fixture.make_plan(), fixture.OLD_TAGS, PREVIOUS_TAG)


class PullRequestTextTests(unittest.TestCase):
    def setUp(self) -> None:
        self.value = Prepared(self).value
        self.body = prepare.pull_request_body(self.value, REPOSITORY, "ab" * 20)

    def test_the_description_has_the_repository_template_headings_in_order_then_the_reviewer_checklist(self) -> None:
        template = (REPOSITORY_ROOT / ".github" / "pull_request_template.md").read_text(encoding="utf-8")
        wanted = re.findall(r"(?m)^## .+$", template)
        found = re.findall(r"(?m)^## .+$", self.body)
        self.assertEqual(found[: len(wanted)], wanted)
        self.assertEqual(found[len(wanted):], ["## Reviewer checklist"])

    def test_the_description_names_the_counts_the_candidate_and_the_notes_link_on_the_train_branch(self) -> None:
        self.assertIn("Added 1, Fixed 1, Security 1", self.body)
        self.assertIn(HEAD[:12], self.body)
        self.assertIn("abababababab", self.body)
        self.assertIn(f"https://github.com/{REPOSITORY}/blob/{BRANCH}/docs/public-release/notes/{NEW}.md", self.body)
        self.assertIn("Merging this pull request is the go decision", self.body)
        self.assertLess(len(self.body), prepare.MAX_BODY_CHARS)

    def test_the_description_is_the_same_for_the_same_preparation(self) -> None:
        self.assertEqual(prepare.pull_request_body(self.value, REPOSITORY, "ab" * 20), self.body)

    def test_an_oversized_description_is_refused(self) -> None:
        with mock.patch.object(prepare, "MAX_BODY_CHARS", 100), self.assertRaisesRegex(train.TrainError, "exceed"):
            prepare.pull_request_body(self.value, REPOSITORY, "ab" * 20)

    def test_the_commit_message_carries_the_ownership_marker_and_no_signature_claims(self) -> None:
        message = prepare.commit_message(self.value)
        self.assertTrue(message.startswith(f"chore(release): {NEW}\n\n"))
        self.assertTrue(message.endswith(f"\nRelease-Train: {NEW}\n"))
        self.assertNotIn("Signed-off-by", message)
        self.assertTrue(prepare.owns({"message": message}, self.value))
        self.assertFalse(prepare.owns({"message": message.replace(NEW, "9.9.9-alpha")}, self.value))
        self.assertFalse(prepare.owns({"message": f"chore(release): {NEW}\n\nbody\n"}, self.value))
        self.assertFalse(prepare.owns({"message": f"someone else\n\nRelease-Train: {NEW}\n"}, self.value))
        self.assertFalse(prepare.owns({}, self.value))


class PublishTests(unittest.TestCase):
    def setUp(self) -> None:
        self.value = Prepared(self).value
        self.api = FakeGitHub()

    def publish(self, value: prepare.Prepared | None = None) -> dict:
        return prepare.publish(self.api, value or self.value, "main")

    def test_the_first_run_creates_one_commit_one_branch_one_pull_request_and_one_label(self) -> None:
        result = self.publish()
        self.assertEqual(result["actions"], ["created the branch", "opened the pull request", "labeled the pull request"])
        self.assertEqual(result["pull_request"], 1)
        commit = self.api.commits[self.api.refs[BRANCH]]
        self.assertEqual(commit["parents"], [HEAD])
        self.assertEqual(commit["message"], prepare.commit_message(self.value))
        tree = self.api.trees[commit["tree"]]
        self.assertEqual([entry["path"] for entry in tree if entry["sha"] is not None], sorted(self.value.files))
        self.assertEqual([entry["path"] for entry in tree if entry["sha"] is None], sorted(self.value.deletions))
        for entry in tree:
            if entry["sha"] is not None:
                self.assertEqual(self.api.blobs[entry["sha"]], self.value.files[entry["path"]])
        pull = self.api.pulls[0]
        self.assertEqual((pull["title"], pull["head"]["ref"], [item["name"] for item in pull["labels"]]),
                         (f"chore(release): {NEW}", BRANCH, [train.TRAIN_LABEL]))
        self.assertEqual(pull["body"], prepare.pull_request_body(self.value, REPOSITORY, commit["tree"]))
        self.assertIn("created the branch", result["summary"])
        self.assertEqual(self.api.refs["main"], HEAD)

    def test_a_second_run_with_nothing_new_writes_no_commit_no_reference_and_no_pull_request_edit(self) -> None:
        first = self.publish()
        self.api.log.clear()
        second = self.publish()
        self.assertEqual(second["actions"], [])
        self.assertEqual((second["commit"], second["tree"], second["pull_request"]),
                         (first["commit"], first["tree"], first["pull_request"]))
        for fragment in ("git/commits", "git/refs", "pulls", "labels", "issues"):
            self.assertEqual(self.api.writes(fragment), [], fragment)
        self.assertIn("already up to date", second["summary"])
        self.assertEqual(len(self.api.pulls), 1)

    def test_changed_fragments_refresh_the_same_branch_with_a_forced_update_and_a_new_description(self) -> None:
        first = self.publish()
        root = fixture.make_base(self, {**fixture.FRAGMENTS, "late.md": "Fixed\n\n- Fix a late crash. It is rare.\n"})
        changed = prepare.build(root, fixture.make_plan(), fixture.OLD_TAGS, PREVIOUS_TAG)
        self.api.log.clear()
        second = self.publish(changed)
        self.assertEqual(second["actions"], ["refreshed the branch", "updated the pull request"])
        self.assertNotEqual(second["commit"], first["commit"])
        self.assertEqual(self.api.commits[second["commit"]]["parents"], [HEAD])
        self.assertEqual(self.api.writes("git/refs"), [("PATCH", f"git/refs/heads/{BRANCH}")])
        self.assertEqual(self.api.writes("git/commits"), [("POST", "git/commits")])
        self.assertIn("Fixed 2", self.api.pulls[0]["body"])
        self.assertEqual(len(self.api.pulls), 1)
        self.assertEqual(len(self.api.pulls[0]["labels"]), 1)

    def test_a_branch_commit_with_the_right_tree_but_another_parent_is_replaced(self) -> None:
        first = self.publish()
        self.api.commits[first["commit"]]["parents"] = [sha_of("an older default branch commit")]
        self.api.log.clear()
        second = self.publish()
        self.assertEqual(second["actions"][0], "refreshed the branch")
        self.assertEqual(self.api.commits[second["commit"]]["parents"], [HEAD])
        self.assertEqual(self.api.writes("git/commits"), [("POST", "git/commits")])

    def test_a_reviewers_ticked_checklist_survives_a_refresh_that_changes_nothing(self) -> None:
        self.publish()
        self.api.pulls[0]["body"] = self.api.pulls[0]["body"].replace("- [ ] Rewrite", "- [x] Rewrite")
        self.publish()
        self.assertIn("- [x] Rewrite", self.api.pulls[0]["body"])

    def test_a_pull_request_with_a_different_title_is_corrected_and_one_without_the_label_gets_it(self) -> None:
        self.publish()
        self.api.pulls[0]["title"] = "release stuff"
        self.api.pulls[0]["labels"] = []
        result = self.publish()
        self.assertEqual(result["actions"], ["updated the pull request", "labeled the pull request"])
        self.assertEqual(self.api.pulls[0]["title"], f"chore(release): {NEW}")

    def test_an_interrupted_run_that_left_the_branch_without_a_pull_request_is_completed(self) -> None:
        self.publish()
        self.api.pulls.clear()
        self.api.log.clear()
        result = self.publish()
        self.assertEqual(result["actions"], ["opened the pull request", "labeled the pull request"])
        self.assertEqual(self.api.writes("git/commits"), [])

    def test_the_default_branch_moving_since_the_plan_stops_everything_before_any_write(self) -> None:
        self.api.commits[sha_of("newer")] = {"message": "m", "tree": self.api.base_tree, "parents": [HEAD]}
        self.api.refs["main"] = sha_of("newer")
        with self.assertRaisesRegex(train.TrainError, "moved"):
            self.publish()
        self.assertEqual(self.api.writes(), [])

    def test_a_closed_pull_request_stays_closed_and_the_branch_is_not_touched(self) -> None:
        self.publish()
        self.api.pulls[0]["state"] = "closed"
        before = dict(self.api.refs)
        self.api.log.clear()
        result = self.publish()
        self.assertEqual(result["actions"], [])
        self.assertIn("closed", result["summary"])
        self.assertEqual(self.api.writes(), [])
        self.assertEqual(self.api.refs, before)

    def test_a_later_week_prepares_a_version_again_after_its_pull_request_was_closed(self) -> None:
        first = self.publish()
        self.api.pulls[0].update(state="closed", created_at=WEEK_BEFORE)
        self.api.log.clear()
        result = self.publish()
        self.assertEqual(result["actions"], ["opened the pull request", "labeled the pull request"])
        self.assertNotEqual(result["pull_request"], first["pull_request"])
        self.assertEqual(self.api.pulls[0]["state"], "closed")

    def test_a_merged_or_undated_old_pull_request_stays_final(self) -> None:
        self.publish()
        for change in ({"merged_at": "2026-12-20T09:00:00Z"}, {"created_at": None}):
            self.api.pulls[0].update(state="closed", created_at=WEEK_BEFORE, merged_at=None)
            self.api.pulls[0].update(change)
            self.api.log.clear()
            self.assertIn("closed", self.publish()["summary"], change)
            self.assertEqual(self.api.writes(), [], change)

    def test_a_branch_with_commits_the_train_did_not_make_is_left_alone_when_a_pull_request_is_open(self) -> None:
        self.publish()
        edited = sha_of("a reviewer's commit")
        self.api.commits[edited] = {"message": "Rewrite the highlights", "tree": sha_of("x"),
                                    "parents": [self.api.refs[BRANCH]]}
        self.api.refs[BRANCH] = edited
        self.api.log.clear()
        result = self.publish()
        self.assertEqual(result["actions"], [])
        self.assertIn("did not make", result["summary"])
        self.assertEqual(self.api.writes(), [])
        self.assertEqual(self.api.refs[BRANCH], edited)

    def test_a_foreign_branch_with_the_name_and_no_pull_request_is_an_error_not_an_overwrite(self) -> None:
        foreign = sha_of("somebody else")
        self.api.commits[foreign] = {"message": "wip", "tree": self.api.base_tree, "parents": [HEAD]}
        self.api.refs[BRANCH] = foreign
        with self.assertRaisesRegex(train.TrainError, "not a release train branch"):
            self.publish()
        self.assertEqual(self.api.writes(), [])
        self.assertEqual(self.api.refs[BRANCH], foreign)

    def test_a_pull_request_from_a_fork_with_the_same_branch_name_is_not_mistaken_for_ours(self) -> None:
        self.api.pulls.append({"number": 1, "state": "open", "title": "x", "body": "x", "labels": [],
                               "head": {"ref": BRANCH, "repo": {"full_name": "someone/fork"}}})
        result = self.publish()
        self.assertEqual(result["pull_request"], 2)
        self.assertIn("opened the pull request", result["actions"])

    def test_an_api_refusal_names_the_step_the_status_and_the_permission_to_check(self) -> None:
        for fragment, step in (("git/blobs", "creating the file"), ("git/trees", "creating the release tree"),
                               ("git/commits", "creating the release commit"), ("git/refs", "creating the train branch"),
                               ("/pulls", "opening the pull request"), ("labels", "labeling the pull request")):
            with self.subTest(step=step):
                api = FakeGitHub()
                api.fail("POST", fragment, 403, "Resource not accessible by integration")
                with self.assertRaises(train.TrainError) as raised:
                    prepare.publish(api, self.value, "main")
                text = str(raised.exception)
                self.assertIn(step, text)
                self.assertIn("403", text)
                self.assertIn("Contents, Pull requests and Issues write", text)

    def test_a_failed_read_stops_the_run_with_the_status(self) -> None:
        for fragment, step in (("branches/", "reading the default branch"), ("pulls?", "looking for the pull request"),
                               ("git/ref/heads", "reading the train branch")):
            with self.subTest(step=step):
                api = FakeGitHub()
                api.fail("GET", fragment, 500, "Server Error")
                with self.assertRaisesRegex(train.TrainError, step):
                    prepare.publish(api, self.value, "main")
                self.assertEqual(api.writes(), [])

    def test_a_reply_without_the_expected_hash_is_an_error_not_a_crash(self) -> None:
        for body in ({}, {"sha": "not-a-hash"}, {"sha": 7}, [], None):
            with self.subTest(body=body), self.assertRaisesRegex(train.TrainError, "expected hash"):
                prepare.hash_of(body, "sha")

    def test_a_missing_pull_request_number_is_an_error(self) -> None:
        with mock.patch.object(FakeGitHub, "reply", lambda self, status, body: audit.Response(
                status, {} if status == 201 and isinstance(body, dict) and "number" in body else body, "")):
            with self.assertRaises(train.TrainError):
                self.publish()


class ClientTests(unittest.TestCase):
    def client(self, opener: object | None = None) -> prepare.Client:
        return prepare.Client("https://api.example.invalid/", "token-for-tests", REPOSITORY, opener)

    def test_only_the_paths_and_methods_the_train_needs_are_allowed(self) -> None:
        client = self.client()
        root = f"/repos/{REPOSITORY}"
        sha = "a" * 40
        for method, path in (("GET", f"{root}/branches/main"), ("GET", f"{root}/git/commits/{sha}"),
                             ("GET", f"{root}/git/ref/heads/train/0.0.7-alpha"),
                             ("GET", f"{root}/pulls?state=all&head=example%3Atrain%2F1.0.0&per_page=100"),
                             ("POST", f"{root}/git/blobs"), ("POST", f"{root}/git/trees"), ("POST", f"{root}/git/commits"),
                             ("POST", f"{root}/git/refs"), ("POST", f"{root}/pulls"), ("POST", f"{root}/issues/7/labels"),
                             ("PATCH", f"{root}/git/refs/heads/train/0.0.7-alpha"), ("PATCH", f"{root}/pulls/7")):
            with self.subTest(method=method, path=path), mock.patch.object(client, "send") as send:
                client.request(method, path, {})
                send.assert_called_once()
        refused = (("DELETE", f"{root}/git/refs/heads/train/0.0.7-alpha"), ("PUT", f"{root}/pulls/7/merge"),
                   ("PATCH", f"{root}/git/refs/heads/main"), ("PATCH", f"{root}/git/refs/heads/train/../main"),
                   ("POST", f"{root}/releases"), ("POST", f"{root}/git/tags"), ("POST", f"{root}/actions/runs/1/rerun"),
                   ("POST", f"{root}/issues/7/comments"), ("GET", "/repos/other/project/branches/main"),
                   ("GET", f"{root}/contents/README.md"), ("GET", f"{root}/git/ref/heads/main"),
                   ("POST", f"{root}/pulls/7/reviews"), ("PATCH", f"{root}/issues/7"))
        for method, path in refused:
            with self.subTest(method=method, path=path), mock.patch.object(client, "send") as send:
                with self.assertRaisesRegex(train.TrainError, "may not"):
                    client.request(method, path, {})
                send.assert_not_called()

    def test_the_address_the_token_and_the_repository_are_validated(self) -> None:
        for args, pattern in ((("http://api.example.invalid", "token-for-tests", REPOSITORY), "https"),
                              (("https://api.example.invalid?x=1", "token-for-tests", REPOSITORY), "https"),
                              (("https://api.example.invalid", "bad token", REPOSITORY), "token"),
                              (("https://api.example.invalid", "", REPOSITORY), "token"),
                              (("https://api.example.invalid", "token-for-tests", "not a repo"), "OWNER/NAME")):
            with self.subTest(args=args), self.assertRaisesRegex(train.TrainError, pattern):
                prepare.Client(*args)

    def test_a_request_carries_the_token_only_in_the_authorization_header_and_a_compact_ascii_body(self) -> None:
        seen: dict = {}

        class Reply:
            status = 201

            def __enter__(self) -> "Reply":
                return self

            def __exit__(self, *args: object) -> None:
                return None

            def read(self, limit: int) -> bytes:
                return b'{"sha": "' + b"a" * 40 + b'", "message": "ok"}'

        class Opener:
            def open(self, request, timeout):  # noqa: ANN001
                seen["request"], seen["timeout"] = request, timeout
                return Reply()

        client = self.client(Opener())
        response = client.request("POST", f"/repos/{REPOSITORY}/git/blobs", {"content": "é", "encoding": "utf-8"})
        request = seen["request"]
        self.assertEqual(response.status, 201)
        self.assertEqual(response.body["sha"], "a" * 40)
        self.assertEqual(request.full_url, f"https://api.example.invalid/repos/{REPOSITORY}/git/blobs")
        self.assertEqual(request.get_header("Authorization"), "Bearer token-for-tests")
        self.assertNotIn("token-for-tests", request.full_url)
        self.assertEqual(json.loads(request.data), {"content": "é", "encoding": "utf-8"})
        self.assertIn(b"\\u00e9", request.data)
        self.assertEqual(request.get_header("Content-type"), "application/json")
        self.assertEqual(seen["timeout"], prepare.REQUEST_TIMEOUT_SECONDS)

    def test_http_errors_unreadable_bodies_oversized_bodies_and_network_failures_become_clear_results(self) -> None:
        class Opener:
            def __init__(self, behavior) -> None:  # noqa: ANN001
                self.behavior = behavior

            def open(self, request, timeout):  # noqa: ANN001
                return self.behavior()

        def http_error() -> None:
            raise urllib.error.HTTPError("https://x", 422, "Unprocessable", {}, io.BytesIO(b'{"message": "Validation Failed"}'))

        def unreadable() -> None:
            raise urllib.error.HTTPError("https://x", 502, "Bad Gateway", {}, io.BytesIO(b"<html>"))

        def network() -> None:
            raise urllib.error.URLError("connection refused")

        path = f"/repos/{REPOSITORY}/git/blobs"
        response = self.client(Opener(http_error)).request("POST", path, {})
        self.assertEqual((response.status, response.message), (422, "Validation Failed"))
        response = self.client(Opener(unreadable)).request("POST", path, {})
        self.assertEqual((response.status, response.body, response.message), (502, None, ""))
        with self.assertRaisesRegex(train.TrainError, "could not reach the GitHub API"):
            self.client(Opener(network)).request("POST", path, {})

        class Big:
            status = 200

            def __enter__(self) -> "Big":
                return self

            def __exit__(self, *args: object) -> None:
                return None

            def read(self, limit: int) -> bytes:
                return b"x" * limit

        with self.assertRaisesRegex(train.TrainError, "too large"):
            self.client(Opener(Big)).request("POST", path, {})

    def test_a_redirect_is_not_followed(self) -> None:
        handler = prepare._NoRedirects()
        self.assertIsNone(handler.redirect_request(None, None, 307, "Temporary", {}, "https://elsewhere.invalid/"))


class CommandLineTests(unittest.TestCase):
    def setUp(self) -> None:
        self.prepared = Prepared(self)
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.work = Path(self.directory.name)
        recording = support.load_recording()
        root = support.make_root(self)
        state, _ = support.collect_with(recording, root)
        self.state = state
        plan = {**train.plan(state), "version": NEW, "release_date": DATE, "head": HEAD}
        self.state_path, self.plan_path = self.work / "state.json", self.work / "plan.json"
        self.state_path.write_text(train.render(state), encoding="utf-8")
        self.plan_path.write_text(train.render(plan), encoding="utf-8")
        self.reader = lambda _root: HEAD

    def run_cli(self, *arguments: str, environ: dict | None = None, factory=FakeGitHub, reader=None) -> tuple[int, str, str]:  # noqa: ANN001
        out, err = io.StringIO(), io.StringIO()
        self.api: FakeGitHub | None = None

        def make(*args: object, **kwargs: object) -> FakeGitHub:
            self.api = factory()
            return self.api

        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = prepare.main(list(arguments), environ or {"GH_TOKEN": "token-for-tests", "GITHUB_REPOSITORY": REPOSITORY},
                                make, reader or self.reader)
        return code, out.getvalue(), err.getvalue()

    def base_arguments(self, command: str) -> list[str]:
        return [command, "--plan", str(self.plan_path), "--state", str(self.state_path), "--root", str(self.prepared.root)]

    def test_build_prints_what_would_be_written_and_writes_nothing_to_github(self) -> None:
        code, out, err = self.run_cli(*self.base_arguments("build"))
        self.assertEqual((code, err), (0, ""))
        result = json.loads(out)
        self.assertEqual((result["kind"], result["version"], result["branch"], result["base"]), ("build", NEW, BRANCH, HEAD))
        self.assertIn(f"docs/public-release/notes/{NEW}.md", result["files"])
        self.assertEqual(result["deletions"], [f"changes/{name}" for name in sorted(fixture.FRAGMENTS)])
        self.assertIsNone(self.api)

    def test_build_can_print_the_summary_and_write_the_json_file(self) -> None:
        out_path = self.work / "prepare.json"
        code, out, _ = self.run_cli(*self.base_arguments("build"), "--text", "--out", str(out_path))
        self.assertEqual(code, 0)
        self.assertIn(f"Prepared {NEW}", out)
        self.assertEqual(json.loads(out_path.read_text(encoding="utf-8"))["version"], NEW)

    def test_publish_opens_the_pull_request_and_a_second_run_changes_nothing(self) -> None:
        shared = FakeGitHub()
        code, out, err = self.run_cli(*self.base_arguments("publish"), factory=lambda: shared)
        self.assertEqual((code, err), (0, ""))
        self.assertEqual(json.loads(out)["actions"], ["created the branch", "opened the pull request", "labeled the pull request"])
        shared.log.clear()
        code, out, _ = self.run_cli(*self.base_arguments("publish"), "--text", factory=lambda: shared)
        self.assertEqual(code, 0)
        self.assertIn("already up to date", out)
        self.assertEqual(shared.writes("git/commits") + shared.writes("git/refs") + shared.writes("pulls"), [])

    def test_publish_needs_the_bot_token_and_a_matching_checkout_and_state(self) -> None:
        code, _, err = self.run_cli(*self.base_arguments("publish"), environ={"GITHUB_REPOSITORY": REPOSITORY})
        self.assertEqual(code, 2)
        self.assertIn("GH_TOKEN", err)
        code, _, err = self.run_cli(*self.base_arguments("build"), reader=lambda _root: "1" * 40)
        self.assertEqual(code, 2)
        self.assertIn("checkout is at", err)
        other = json.loads(self.state_path.read_text(encoding="utf-8"))
        other["collected_at"] = "2026-12-25T14:42:00Z"
        self.state_path.write_text(train.render(other), encoding="utf-8")
        code, _, err = self.run_cli(*self.base_arguments("build"))
        self.assertEqual(code, 2)
        self.assertIn("not made from this state", err)

    def test_the_entry_point_reports_errors_on_stderr_with_status_2(self) -> None:
        err = io.StringIO()
        with contextlib.redirect_stderr(err):
            code = prepare.main(["build", "--plan", str(self.work / "missing.json"), "--state", str(self.state_path),
                                 "--root", str(self.prepared.root)], {})
        self.assertEqual(code, 2)
        self.assertIn("train_prepare: error:", err.getvalue())
        self.assertNotIn(str(self.work), err.getvalue())

    def test_the_summary_text_is_safe_markdown_for_the_step_summary(self) -> None:
        _, out, _ = self.run_cli(*self.base_arguments("publish"), "--text")
        self.assertTrue(out.startswith("**Release pull request #1 for "))
        self.assertNotIn("\r", out)


if __name__ == "__main__":
    unittest.main()
