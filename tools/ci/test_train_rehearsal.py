#!/usr/bin/env python3
"""Tests for the Saturday rehearsal decision and the single marked comment on the train issue."""

from __future__ import annotations

import contextlib
import copy
import datetime
import io
import json
import tempfile
import unittest
import urllib.parse
from pathlib import Path
from unittest import mock

import github_state_audit as audit
import release_train as train
import rehearsal_evidence as evidence_tool
import train_rehearsal as rehearsal

REPOSITORY = "example/terminal"
HEAD = "9f3c2a1b7d5e4f60a8b9c0d1e2f3a4b5c6d7e8f9"
VERSION = "1.4.9-alpha"
NOW = "2026-12-26T05:43:00Z"
MOMENT = datetime.datetime(2026, 12, 26, 5, 43, tzinfo=datetime.timezone.utc)
RUN_URL = "https://github.com/example/terminal/actions/runs/123456"


def pull(number: int = 7, version: str = VERSION, head: str = HEAD, repo: str = REPOSITORY, ref: str | None = None) -> dict:
    return {"number": number, "state": "open",
            "head": {"ref": ref if ref is not None else f"train/{version}", "sha": head, "repo": {"full_name": repo}}}


def gate(status: str = "completed", conclusion: str | None = "success", check_id: int = 1, name: str = rehearsal.GATE_CHECK) -> dict:
    return {"id": check_id, "name": name, "status": status, "conclusion": conclusion}


def span(value: str) -> str:
    return train.code_span(value)


def evidence(passed: bool = True) -> dict:
    needs = {name: "success" for name in evidence_tool.REQUIRED_NEEDS}
    if not passed:
        needs["build"] = "failure"
        needs["final-gate"] = "failure"
    record = {"schema": 1, "kind": evidence_tool.KIND, "channel": "rehearsal", "mode": "rehearsal", "version": VERSION,
              "commit": HEAD, "tree": "ab" * 20, "run": {"id": 123456, "attempt": 2, "workflow": "first-alpha.yml"},
              "outcome": "passed" if passed else "failed", "needs": needs,
              "reproducibility": {"linux": "success", "desktop": "success"}, "jobs": None, "jobs_unavailable": "x"}
    record["bundle"] = ({"artifact": f"rehearsal-bundle-{VERSION}", "channel": "rehearsal",
                         "packages": [{"file": f"p{n}", "size": 1024 * 1024, "sha256": "0" * 64} for n in range(11)],
                         "sboms": [{"file": "a"}, {"file": "b"}], "total_bytes": 13 * 1024 * 1024} if passed else None)
    return record


class FakeApi(rehearsal.Github):
    """An in-memory GitHub with only the routes this module may call."""

    def __init__(self) -> None:
        super().__init__("https://api.example.invalid", "token-for-tests", REPOSITORY)
        self.pulls: list = [pull()]
        self.pulls_reply: object | None = None
        self.behind: object = 0
        self.checks: object = {"check_runs": [gate()]}
        self.issues: list[dict] = []
        self.comments: dict[int, list[dict]] = {}
        self.log: list[tuple[str, str]] = []
        self.faults: list[tuple[str, str, int]] = []
        self.next_comment = 100
        self.page_size = rehearsal.PAGE_SIZE

    def writes(self) -> list[tuple[str, str]]:
        return [item for item in self.log if item[0] != "GET"]

    def reply(self, status: int, body: object) -> audit.Response:
        return audit.Response(status, body, body.get("message", "") if isinstance(body, dict) else "")

    def send(self, method: str, path: str, body: dict | None) -> audit.Response:
        route, _, query = path.removeprefix(f"/repos/{REPOSITORY}/").partition("?")
        self.log.append((method, route))
        for fault_method, fragment, status in self.faults:
            if fault_method == method and fragment in path:
                return self.reply(status, {"message": "boom"})
        arguments = urllib.parse.parse_qs(query)
        page = int(arguments.get("page", ["1"])[0])

        def paged(items: list) -> list:
            return items[(page - 1) * self.page_size: page * self.page_size]

        if method == "GET" and route == "pulls":
            if self.pulls_reply is not None:
                return self.reply(200, self.pulls_reply)
            wanted = arguments["state"][0]
            return self.reply(200, [item for item in self.pulls if not isinstance(item, dict)
                                    or item.get("state", "open") == wanted])
        if method == "GET" and route.startswith("compare/"):
            return self.reply(200, {"behind_by": self.behind})
        if method == "GET" and route.startswith("commits/"):
            return self.reply(200, self.checks)
        if method == "GET" and route == "issues":
            assert arguments["labels"] == [rehearsal.LABEL] and arguments["state"] == ["all"]
            return self.reply(200, paged(self.issues))
        if method == "GET" and route.endswith("/comments"):
            return self.reply(200, paged(self.comments.get(int(route.split("/")[1]), [])))
        if method == "POST" and route == "issues":
            number = 40 + len(self.issues)
            self.issues.append({"number": number, "title": body["title"], "labels": body["labels"], "body": body["body"]})
            return self.reply(201, {"number": number})
        if method == "POST" and route.endswith("/comments"):
            self.next_comment += 1
            item = {"id": self.next_comment, "body": body["body"], "user": {"login": rehearsal.BOT_LOGIN}}
            self.comments.setdefault(int(route.split("/")[1]), []).append(item)
            return self.reply(201, {"id": item["id"]})
        if method == "PATCH" and route.startswith("issues/comments/"):
            wanted = int(route.rsplit("/", 1)[1])
            for items in self.comments.values():
                for item in items:
                    if item["id"] == wanted:
                        item["body"] = body["body"]
                        return self.reply(200, {"id": wanted})
            return self.reply(404, {"message": "Not Found"})
        raise AssertionError(f"the fake has no route for {method} {path}")


class DecideTests(unittest.TestCase):
    def setUp(self) -> None:
        self.api = FakeApi()

    def decide(self, version: str | None = None) -> dict:
        return rehearsal.decide(self.api, "main", version)

    def test_a_current_release_pull_request_that_passed_the_gate_is_rehearsed_at_its_exact_head(self) -> None:
        result = self.decide()
        self.assertEqual((result["decision"], result["version"], result["head"], result["pull_request"], result["reasons"]),
                         ("rehearse", VERSION, HEAD, 7, []))
        self.assertIn(f"**Rehearse {VERSION}**", result["summary"])
        self.assertEqual(self.api.writes(), [])

    def test_no_release_pull_request_means_no_rehearsal_and_says_so(self) -> None:
        self.api.pulls = []
        result = self.decide()
        self.assertEqual((result["decision"], result["version"]), ("skip", None))
        self.assertEqual(result["reasons"], ["no release pull request is open"])
        self.assertIn("**No rehearsal**", result["summary"])

    def test_two_release_pull_requests_are_ambiguous_and_the_version_argument_picks_one(self) -> None:
        self.api.pulls = [pull(7), pull(8, "1.5.0-alpha", "1" * 40)]
        result = self.decide()
        self.assertEqual(result["decision"], "skip")
        self.assertEqual(result["reasons"], ["more than one release pull request is open: #7, #8"])
        self.assertEqual((result["version"], result["head"], result["pull_request"]), (None, None, None))
        picked = self.decide("1.5.0-alpha")
        self.assertEqual((picked["decision"], picked["pull_request"], picked["head"]), ("rehearse", 8, "1" * 40))
        missing = self.decide("2.0.0-alpha")
        self.assertEqual(missing["reasons"], ["no release pull request is open for 2.0.0-alpha"])
        with self.assertRaises(ValueError):
            self.decide("latest")

    def test_pull_requests_from_forks_or_other_branches_are_not_release_pull_requests(self) -> None:
        self.api.pulls = [pull(7, repo="someone/fork"), pull(8, ref="feature/x"), pull(9, ref="release/1.4.9-alpha"),
                          pull(10, ref="trains/1.4.9-alpha"), {"number": "x", "head": None}, "junk",
                          {"number": 11, "head": {"ref": "train/1.4.9-alpha", "repo": None, "sha": HEAD}}]
        result = self.decide()
        self.assertEqual(result["reasons"], ["no release pull request is open"])

    def test_the_branch_must_name_a_release_version_and_the_head_must_be_a_full_commit(self) -> None:
        self.api.pulls = [pull(ref="train/latest")]
        self.assertIn("does not name a release version", self.decide()["reasons"][0])
        self.api.pulls = [pull(head="main")]
        self.assertEqual(self.decide()["reasons"], ["GitHub did not report the head commit of the release pull request"])
        self.api.pulls = [pull(head=None)]
        self.assertEqual(self.decide()["decision"], "skip")

    def test_a_branch_behind_the_default_branch_is_stale_and_the_count_is_stated(self) -> None:
        for behind, wording in ((1, "1 commit behind"), (3, "3 commits behind")):
            self.api.behind = behind
            with self.subTest(behind=behind):
                result = self.decide()
                self.assertEqual(result["decision"], "skip")
                self.assertIn(wording, result["reasons"][0])
        for unknown in (None, "2", True, -1, 1.5):
            self.api.behind = unknown
            with self.subTest(unknown=unknown):
                self.assertIn("did not say whether", self.decide()["reasons"][0])

    def test_the_gate_check_must_exist_be_finished_and_have_passed(self) -> None:
        cases = (
            ([], "has not run"), ([gate(name="CI")], "has not run"),
            ([gate("in_progress", None)], "has not finished"), ([gate("queued", None)], "has not finished"),
            ([gate(conclusion="failure")], "did not pass"), ([gate(conclusion="cancelled")], "did not pass"),
            ([gate(conclusion="skipped")], "did not pass"), ([gate(conclusion=None)], "did not pass"),
        )
        for runs, wording in cases:
            self.api.checks = {"check_runs": runs}
            with self.subTest(runs=runs):
                result = self.decide()
                self.assertEqual(result["decision"], "skip")
                self.assertIn(wording, result["reasons"][0])
        self.api.checks = {"check_runs": "nope"}
        self.assertIn("did not list the checks", self.decide()["reasons"][0])
        self.api.checks = []
        self.assertIn("did not list the checks", self.decide()["reasons"][0])

    def test_the_latest_attempt_of_the_gate_decides(self) -> None:
        self.api.checks = {"check_runs": [gate(conclusion="failure", check_id=1), gate(check_id=2)]}
        self.assertEqual(self.decide()["decision"], "rehearse")
        self.api.checks = {"check_runs": [gate(check_id=1), gate(conclusion="failure", check_id=2)]}
        self.assertEqual(self.decide()["decision"], "skip")
        self.api.checks = {"check_runs": [gate(check_id=2), gate(conclusion="failure", check_id=1)]}
        self.assertEqual(self.decide()["decision"], "rehearse")

    def test_every_reason_is_reported_not_only_the_first(self) -> None:
        self.api.behind = 2
        self.api.checks = {"check_runs": [gate(conclusion="failure")]}
        self.assertEqual(len(self.decide()["reasons"]), 2)

    def test_a_full_page_with_no_candidate_is_not_proof_that_none_exists(self) -> None:
        self.api.pulls = [pull(number, ref=f"feature/{number}") for number in range(1, rehearsal.PAGE_SIZE + 1)]
        result = self.decide()
        self.assertEqual(result["decision"], "skip")
        self.assertIn("may be cut short", result["reasons"][0])

    def test_a_refusal_or_a_misshapen_reply_is_an_error_naming_the_step(self) -> None:
        for fragment, what in (("pulls", "listing the open pull requests"), ("compare", "comparing the release branch"),
                               ("check-runs", "reading the checks")):
            api = FakeApi()
            api.faults.append(("GET", fragment, 403))
            with self.subTest(step=what), self.assertRaisesRegex(train.TrainError, what):
                rehearsal.decide(api, "main")
        self.api.pulls_reply = {"not": "a list"}
        with self.assertRaisesRegex(train.TrainError, "unexpected shape"):
            rehearsal.decide(self.api, "main")

    def test_a_hostile_branch_name_is_shown_only_cleaned_and_in_a_code_span(self) -> None:
        self.api.pulls = [pull(ref="train/\u202e``<script>`" + "x" * 300)]
        reason = self.decide()["reasons"][0]
        self.assertTrue(reason.startswith("the branch ```"), reason)
        self.assertTrue(reason.endswith("``` does not name a release version"), reason)
        self.assertNotIn("\u202e", reason)
        self.assertLess(len(reason), 300)


class RecordTests(unittest.TestCase):
    def setUp(self) -> None:
        self.api = FakeApi()
        self.decision = rehearsal.decide(self.api, "main")

    def record(self, result: str = "success", ev: dict | None = None, decision: dict | None = None,
               moment: datetime.datetime = MOMENT) -> dict:
        return rehearsal.record(self.api, decision or self.decision, result, RUN_URL, ev, moment)

    def comment(self) -> str:
        (items,) = self.api.comments.values()
        self.assertEqual(len(items), 1)
        return items[0]["body"]

    def test_the_first_record_creates_the_weeks_issue_and_one_marked_comment(self) -> None:
        result = self.record(ev=evidence())
        self.assertEqual(result["actions"], ["created the train issue", "wrote the rehearsal comment"])
        (issue,) = self.api.issues
        self.assertEqual((issue["title"], issue["labels"]), ("Release train 2026-W52", [rehearsal.LABEL]))
        text = self.comment()
        self.assertTrue(text.startswith(rehearsal.MARKER + "\n"))
        self.assertIn(f"The rehearsal of {span(VERSION)} passed.", text)
        self.assertIn("| Release pull request | #7 |", text)
        self.assertIn(span(HEAD[:12]), text)
        self.assertIn(span("abababababab"), text)
        self.assertIn("| Run attempt | 2 |", text)
        self.assertIn(f"[the rehearsal run]({RUN_URL})", text)
        self.assertIn("11 packages and 2 SBOMs (13.0 MiB)", text)
        self.assertIn("2026-12-26 05:43 UTC", text)
        for name in evidence_tool.REQUIRED_NEEDS:
            self.assertIn(span(name), text)

    def test_a_second_identical_record_writes_nothing(self) -> None:
        self.record(ev=evidence())
        self.api.log.clear()
        result = self.record(ev=evidence())
        self.assertEqual(result["actions"], [])
        self.assertEqual(self.api.writes(), [])
        self.assertIn("already up to date", result["summary"])
        self.assertEqual(len(self.api.issues), 1)

    def test_a_new_outcome_updates_the_same_comment_in_place(self) -> None:
        self.record(result="failure", ev=evidence(False))
        first = self.comment()
        self.assertIn("failed.", first)
        self.assertIn(f"| {span('build')} | failure |", first)
        self.assertIn("No bundle", first)
        self.api.log.clear()
        result = self.record(ev=evidence())
        self.assertEqual(result["actions"], ["updated the rehearsal comment"])
        self.assertEqual(self.api.writes(), [("PATCH", f"issues/comments/{self.api.next_comment}")])
        self.assertIn("passed.", self.comment())

    def test_a_person_who_copies_the_marker_cannot_capture_the_update(self) -> None:
        self.api.issues.append({"number": 41, "title": "Release train 2026-W52"})
        self.api.comments[41] = [{"id": 5, "body": rehearsal.MARKER + "\nmine", "user": {"login": "someone"}}]
        result = self.record(ev=evidence())
        self.assertEqual(result["actions"], ["wrote the rehearsal comment"])
        self.assertEqual(self.api.comments[41][0]["body"], rehearsal.MARKER + "\nmine")
        self.assertEqual(len(self.api.comments[41]), 2)

    def test_only_a_comment_that_begins_with_the_marker_is_the_trains_comment(self) -> None:
        self.api.issues.append({"number": 41, "title": "Release train 2026-W52"})
        quoting = "The train writes " + rehearsal.MARKER + " at the top."
        self.api.comments[41] = [{"id": 5, "body": quoting, "user": {"login": rehearsal.BOT_LOGIN}}]
        result = self.record(ev=evidence())
        self.assertEqual(result["actions"], ["wrote the rehearsal comment"])
        self.assertEqual(self.api.comments[41][0]["body"], quoting)

    def test_the_issue_and_the_comment_are_found_on_later_pages(self) -> None:
        self.api.page_size = 2
        with mock.patch.object(rehearsal, "PAGE_SIZE", 2):
            self.api.issues = [{"number": n, "title": f"other {n}"} for n in range(1, 4)]
            self.api.issues.append({"number": 9, "title": "Release train 2026-W52"})
            self.api.comments[9] = [{"id": n, "body": "chat", "user": {"login": "x"}} for n in range(1, 4)]
            self.api.comments[9].append({"id": 50, "body": rehearsal.MARKER + "\nold", "user": {"login": rehearsal.BOT_LOGIN}})
            result = self.record(ev=evidence())
        self.assertEqual(result["issue"], 9)
        self.assertEqual(result["actions"], ["updated the rehearsal comment"])
        self.assertEqual(len(self.api.comments[9]), 4)
        self.assertFalse(self.api.writes()[0][1].endswith("/comments") and self.api.writes()[0][0] == "POST")

    def test_a_pull_request_with_the_same_title_is_not_the_train_issue(self) -> None:
        self.api.issues = [{"number": 3, "title": "Release train 2026-W52", "pull_request": {}}]
        result = self.record(ev=evidence())
        self.assertEqual(result["actions"][0], "created the train issue")

    def test_a_skipped_rehearsal_explains_why_in_the_same_comment(self) -> None:
        self.api.behind = 4
        skipped = rehearsal.decide(self.api, "main")
        self.record(decision=skipped)
        text = self.comment()
        self.assertIn("**Not rehearsed.**", text)
        self.assertIn("4 commits behind the default branch", text)
        self.assertNotIn("Evidence", text)

    def test_every_result_has_its_own_wording_and_missing_evidence_is_said_plainly(self) -> None:
        for result, wording in (("success", "passed"), ("failure", "failed"), ("cancelled", "was cancelled"),
                                ("skipped", "did not start")):
            with self.subTest(result=result):
                text = rehearsal.render_comment(self.decision, result, RUN_URL, None, MOMENT)
                self.assertIn(f"{wording}.**", text)
                self.assertIn("No evidence record was produced", text)
                self.assertNotIn("| Tree |", text)

    def test_the_week_follows_the_iso_calendar_across_new_year(self) -> None:
        moment = datetime.datetime(2027, 1, 3, 5, 43, tzinfo=datetime.timezone.utc)
        self.record(ev=evidence(), moment=moment)
        self.assertEqual(self.api.issues[0]["title"], "Release train 2026-W53")

    def test_an_oversized_comment_is_refused(self) -> None:
        with mock.patch.object(rehearsal, "MAX_COMMENT_CHARS", 300):
            with self.assertRaisesRegex(train.TrainError, "size limit"):
                self.record(ev=evidence())
        self.assertEqual(self.api.comments, {})

    def test_a_reply_without_the_new_issues_number_is_an_error(self) -> None:
        with mock.patch.object(FakeApi, "reply", lambda self, status, body: audit.Response(status, {}, "")
                               if status == 201 else audit.Response(status, body, "")):
            with self.assertRaisesRegex(train.TrainError, "issue's number"):
                self.record(ev=evidence())

    def test_only_a_valid_decision_and_result_ever_reach_the_issue(self) -> None:
        good = self.decision
        invalid = "is not a valid rehearsal decision"
        bad = (
            ({**good, "decision": "maybe"}, invalid), ({**good, "reasons": "none"}, invalid),
            ({**good, "reasons": ["x"] * 21}, invalid), ({**good, "reasons": [1]}, invalid),
            ({**good, "reasons": ["extra"]}, "no reasons against it"),
            ({**good, "version": "latest"}, "no valid release version"), ({**good, "version": None}, "no valid release version"),
            ({**good, "head": "main"}, "no valid commit"), ({**good, "head": None}, "no valid commit"),
            ({**good, "pull_request": "7"}, "no valid commit"), ({**good, "pull_request": True}, "no valid commit"),
            ({**good, "decision": "skip", "reasons": []}, "must give its reasons"),
        )
        for decision, wording in bad:
            with self.subTest(decision=decision), self.assertRaisesRegex(train.TrainError, wording):
                self.record(decision=decision)
        with self.assertRaisesRegex(train.TrainError, "result must be"):
            self.record(result="passed")
        self.assertEqual(self.api.log, [("GET", "pulls"), ("GET", f"compare/main...{HEAD}"),
                                        ("GET", f"commits/{HEAD}/check-runs")])

    def test_a_refusal_names_the_step(self) -> None:
        for method, fragment, step in (("POST", "issues", "creating the train issue"),):
            api = FakeApi()
            api.faults.append((method, fragment, 403))
            with self.assertRaisesRegex(train.TrainError, step):
                rehearsal.record(api, self.decision, "success", RUN_URL, None, MOMENT)
        api = FakeApi()
        api.issues = [{"number": 41, "title": "Release train 2026-W52"}]
        api.faults.append(("POST", "comments", 403))
        with self.assertRaisesRegex(train.TrainError, "writing the rehearsal comment"):
            rehearsal.record(api, self.decision, "success", RUN_URL, None, MOMENT)


class ClientTests(unittest.TestCase):
    def test_only_the_read_and_issue_paths_of_this_module_are_allowed(self) -> None:
        client = rehearsal.Github("https://api.example.invalid", "token-for-tests", REPOSITORY)
        root, sha = f"/repos/{REPOSITORY}", "a" * 40
        allowed = (("GET", f"{root}/pulls?state=open&base=main&per_page=100"),
                   ("GET", f"{root}/compare/main...{sha}"), ("GET", f"{root}/commits/{sha}/check-runs?per_page=100"),
                   ("GET", f"{root}/issues?state=all&labels=release-train&per_page=100&page=2"),
                   ("GET", f"{root}/issues/12/comments?per_page=100&page=1"), ("POST", f"{root}/issues"),
                   ("POST", f"{root}/issues/12/comments"), ("PATCH", f"{root}/issues/comments/55"))
        for method, path in allowed:
            with self.subTest(method=method, path=path), mock.patch.object(client, "send") as send:
                client.request(method, path, {})
                send.assert_called_once()
        refused = (("DELETE", f"{root}/issues/comments/55"), ("PATCH", f"{root}/issues/12"), ("POST", f"{root}/pulls"),
                   ("PUT", f"{root}/pulls/7/merge"), ("POST", f"{root}/git/refs"), ("POST", f"{root}/releases"),
                   ("PATCH", f"{root}/git/refs/heads/train/1.0.0-alpha"), ("GET", f"{root}/contents/README.md"),
                   ("GET", "/repos/other/project/pulls?state=open"), ("POST", f"{root}/issues/12/assignees"),
                   ("GET", f"{root}/actions/runs/1/artifacts"))
        for method, path in refused:
            with self.subTest(method=method, path=path), mock.patch.object(client, "send") as send:
                with self.assertRaisesRegex(train.TrainError, "may not"):
                    client.request(method, path, {})
                send.assert_not_called()


class CommandLineTests(unittest.TestCase):
    def setUp(self) -> None:
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.work = Path(directory.name)
        self.api = FakeApi()
        self.environ = {"GH_TOKEN": "token-for-tests", "GITHUB_REPOSITORY": REPOSITORY}

    def run_cli(self, *arguments: str, environ: dict | None = None) -> tuple[int, str, str]:
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = rehearsal.main(list(arguments), self.environ if environ is None else environ,
                                  lambda *args, **kwargs: self.api)
        return code, out.getvalue(), err.getvalue()

    def decision_file(self) -> Path:
        code, out, err = self.run_cli("decide", "--default-branch", "main")
        self.assertEqual((code, err), (0, ""))
        path = self.work / "decision.json"
        path.write_text(out, encoding="utf-8")
        return path

    def test_decide_prints_json_or_the_summary_and_can_write_a_file(self) -> None:
        code, out, _ = self.run_cli("decide", "--default-branch", "main", "--version", VERSION, "--out",
                                    str(self.work / "d.json"))
        self.assertEqual(code, 0)
        self.assertEqual(json.loads(out)["decision"], "rehearse")
        self.assertEqual(json.loads((self.work / "d.json").read_text(encoding="utf-8"))["head"], HEAD)
        code, out, _ = self.run_cli("decide", "--default-branch", "main", "--text")
        self.assertTrue(out.startswith("**Rehearse "))

    def test_record_reads_the_decision_and_evidence_files_and_writes_the_comment(self) -> None:
        decision = self.decision_file()
        proof = self.work / "evidence.json"
        proof.write_text(json.dumps(evidence()), encoding="utf-8")
        code, out, err = self.run_cli("record", "--decision", str(decision), "--result", "success", "--now", NOW,
                                      "--run-url", RUN_URL, "--evidence", str(proof), "--text")
        self.assertEqual((code, err), (0, ""))
        self.assertIn("Release train 2026-W52", self.api.issues[0]["title"])
        self.assertIn("created the train issue, wrote the rehearsal comment", out)
        (items,) = self.api.comments.values()
        self.assertIn("11 packages", items[0]["body"])

    def test_a_missing_evidence_file_is_reported_in_the_comment_and_an_invalid_one_is_an_error(self) -> None:
        decision = self.decision_file()
        code, _, err = self.run_cli("record", "--decision", str(decision), "--result", "failure", "--now", NOW,
                                    "--evidence", str(self.work / "none.json"))
        self.assertEqual((code, err), (0, ""))
        (items,) = self.api.comments.values()
        self.assertIn("No evidence record was produced", items[0]["body"])
        broken = self.work / "broken.json"
        bad = evidence()
        bad["outcome"] = "failed"
        broken.write_text(json.dumps(bad), encoding="utf-8")
        code, _, err = self.run_cli("record", "--decision", str(decision), "--result", "success", "--now", NOW,
                                    "--evidence", str(broken))
        self.assertEqual(code, 2)
        self.assertIn("rehearsal evidence is not valid", err)

    def test_wrong_inputs_are_errors_with_status_2_and_a_clear_message(self) -> None:
        decision = self.decision_file()
        other = self.work / "other.json"
        other.write_text(json.dumps({"kind": "plan"}), encoding="utf-8")
        cases = (
            (("record", "--decision", str(other), "--result", "success", "--now", NOW), "not a rehearsal decision"),
            (("record", "--decision", str(decision), "--result", "success", "--now", "yesterday"), "--now must look like"),
            (("record", "--decision", str(decision), "--result", "success", "--now", NOW, "--run-url",
              "javascript:alert(1)"), "plain https address"),
            (("record", "--decision", str(decision), "--result", "success", "--now", NOW, "--run-url",
              "https://example.invalid/a b)"), "plain https address"),
            (("record", "--decision", str(self.work / "missing.json"), "--result", "success", "--now", NOW), "could not read"),
        )
        for arguments, wording in cases:
            with self.subTest(arguments=arguments[:4]):
                code, out, err = self.run_cli(*arguments)
                self.assertEqual((code, out), (2, ""))
                self.assertIn(wording, err)
        code, _, err = self.run_cli("decide", "--default-branch", "main", environ={"GITHUB_REPOSITORY": REPOSITORY})
        self.assertEqual(code, 2)
        self.assertIn("GH_TOKEN", err)
        self.assertEqual(self.api.writes(), [])


if __name__ == "__main__":
    unittest.main()
