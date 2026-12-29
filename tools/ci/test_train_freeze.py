#!/usr/bin/env python3
"""Tests for the release freeze: every window edge, every way a train is not frozen, and the check."""

from __future__ import annotations

import contextlib
import datetime
import io
import json
import tempfile
import unittest
import urllib.parse
from pathlib import Path

import yaml

import github_state_audit as audit
import release_train as train
import train_fake
import train_freeze as tool
from source_map import SourceTree

ROOT = SourceTree.at(Path(__file__).resolve().parents[2])
UTC = datetime.timezone.utc


def at(day: int, hour: int = 0, minute: int = 0) -> datetime.datetime:
    """A moment in the week of 2026-12-21 (a Monday, ISO week 52); day 0 is Monday."""
    return datetime.datetime(2026, 12, 21, tzinfo=UTC) + datetime.timedelta(days=day, hours=hour, minutes=minute)


TABLE = tool.windows({})
ON = tool.TrainFacts(train_on=True, skipped=False, issue="open", release_pr="open")


def decide(now: datetime.datetime, facts: tool.TrainFacts = ON, paths: list[str] | None = None,
           labels: tuple[str, ...] = (), train_pr: bool = False) -> dict:
    return tool.freeze(now, TABLE, facts, ["src/lib.rs"] if paths is None else paths, list(labels), train_pr)


class WindowTests(unittest.TestCase):
    def test_every_edge_of_the_three_phases(self) -> None:
        cases = (
            (at(2, 23, 58), "open", "2026-W52"), (at(2, 23, 59), "pipeline", "2026-W52"),
            (at(4, 14, 40), "pipeline", "2026-W52"), (at(4, 14, 41), "release", "2026-W52"),
            (at(6, 23, 59), "release", "2026-W52"), (at(7, 0, 0), "release", "2026-W52"),
            (at(7, 11, 59), "release", "2026-W52"), (at(7, 12, 0), "open", "2026-W53"),
            (at(0, 11, 59), "release", "2026-W51"), (at(0, 12, 0), "open", "2026-W52"),
        )
        for moment, phase, week in cases:
            with self.subTest(moment=moment.isoformat()):
                self.assertEqual(tool.phase_of(moment, TABLE), (phase, week))

    def test_the_times_come_from_the_variables_and_are_read_in_utc(self) -> None:
        table = tool.windows({"AUTOMEXIA_FREEZE_PIPELINE_START": "thu 00:00", "AUTOMEXIA_FREEZE_CUT": "SAT 09:30",
                              "AUTOMEXIA_FREEZE_DEADLINE": "mon 08:00"})
        self.assertEqual(tool.phase_of(at(2, 23, 59), table)[0], "open")
        self.assertEqual(tool.phase_of(at(3, 0, 0), table)[0], "pipeline")
        self.assertEqual(tool.phase_of(at(5, 9, 30), table)[0], "release")
        berlin = datetime.timezone(datetime.timedelta(hours=1))
        self.assertEqual(tool.phase_of(datetime.datetime(2026, 12, 25, 15, 40, tzinfo=berlin), TABLE)[0], "pipeline")

    def test_a_bad_or_disordered_time_is_an_error(self) -> None:
        for name, value in (("AUTOMEXIA_FREEZE_CUT", "friday 14:41"), ("AUTOMEXIA_FREEZE_CUT", "fri 24:00"),
                            ("AUTOMEXIA_FREEZE_CUT", "wed 00:00"), ("AUTOMEXIA_FREEZE_DEADLINE", "thu 00:00"),
                            ("AUTOMEXIA_FREEZE_PIPELINE_START", "sat 00:00")):
            with self.subTest(name=name, value=value), self.assertRaises(train.TrainError):
                tool.windows({name: value})
        self.assertEqual(tool.windows({"AUTOMEXIA_FREEZE_CUT": "  "}), TABLE)

    def test_the_mode_defaults_to_report_and_an_unreadable_one_does_not_switch_it_off(self) -> None:
        self.assertEqual(tool.mode({}), "report")
        for value, expected in (("off", "off"), (" Enforce ", "enforce"), ("report", "report"), ("of", "report")):
            self.assertEqual(tool.mode({"AUTOMEXIA_FREEZE_MODE": value}), expected, value)


class FreezeTests(unittest.TestCase):
    def test_a_train_that_is_off_skipped_closed_or_not_cut_never_freezes(self) -> None:
        cases = (
            (tool.TrainFacts(False, False, "open", "open"), "not on"),
            (tool.TrainFacts(True, True, "open", "open"), "skipped"),
            (tool.TrainFacts(True, False, "closed", "open"), "closed"),
            (tool.TrainFacts(True, False, "open", None), "no release was cut"),
            (tool.TrainFacts(True, False, "open", "closed"), "no release was cut"),
        )
        for facts, wording in cases:
            with self.subTest(wording=wording):
                result = decide(at(5, 0), facts)
                self.assertEqual((result["phase"], result["allowed"]), ("open", True))
                self.assertIn(wording, result["reason"])
        self.assertFalse(decide(at(5, 0), tool.TrainFacts(True, False, None, "merged"))["allowed"])

    def test_before_the_cut_the_pull_request_does_not_need_to_exist(self) -> None:
        result = decide(at(3, 0), tool.TrainFacts(True, False, None, None), [".github/workflows/ci.yml"])
        self.assertEqual((result["phase"], result["allowed"]), ("pipeline", False))

    def test_the_pipeline_freeze_covers_only_the_five_protected_directories(self) -> None:
        for path in (".github/x", "tools/ci/x.py", "tools/xtask/src/main.rs", "packaging/x", "shell-integration/x"):
            with self.subTest(path=path):
                self.assertFalse(decide(at(3, 0), paths=["docs/x.md", path])["allowed"])
        for path in ("tools/other/x", "docs/.github/x", "packaging-notes/x", "crates/a/src/lib.rs"):
            with self.subTest(path=path):
                self.assertTrue(decide(at(3, 0), paths=[path])["allowed"])
        unreadable = tool.freeze(at(3, 0), TABLE, ON, None, [], False)
        self.assertFalse(unreadable["allowed"])
        self.assertIn("could not be read completely", unreadable["reason"])

    def test_the_release_freeze_covers_everything(self) -> None:
        result = decide(at(5, 0), paths=["docs/x.md"])
        self.assertEqual((result["phase"], result["allowed"], result["override"]), ("release", False, False))
        self.assertIn("2026-W52", result["reason"])

    def test_the_release_pull_request_and_a_release_fix_pass(self) -> None:
        for moment in (at(3, 0), at(5, 0)):
            with self.subTest(moment=moment.day):
                self.assertTrue(decide(moment, paths=["tools/ci/x"], train_pr=True)["allowed"])
                self.assertFalse(decide(moment, paths=["tools/ci/x"], train_pr=True)["override"])
                fix = decide(moment, paths=["tools/ci/x"], labels=("bug", "release-fix"))
                self.assertEqual((fix["allowed"], fix["override"]), (True, True))
                self.assertFalse(decide(moment, paths=["tools/ci/x"], labels=("release-blocker",))["allowed"])


class FakeApi(train_fake.FakeRoutes, tool.Github):
    """The in-memory GitHub behind the freeze check's read-only allowlist."""

    def __init__(self) -> None:
        super().__init__()
        self.files: list = [{"filename": "docs/x.md"}]
        self.file_requests: list[int] = []

    def send(self, method, path, body):
        route, _, query = path.removeprefix(f"/repos/{train_fake.REPOSITORY}/").partition("?")
        if method == "GET" and route.startswith("pulls/") and route.endswith("/files"):
            page = int(dict(part.split("=") for part in query.split("&"))["page"])
            self.log.append((method, route))
            self.file_requests.append(page)
            for fault_method, fragment, status in self.faults:
                if fragment in path:
                    return self.reply(status, {"message": "boom"})
            return self.reply(200, self.files[(page - 1) * 100: page * 100])
        if method == "GET" and route == "pulls":
            page = int(dict(part.split("=") for part in query.split("&"))["page"]) if "page=" in query else 1
            self.log.append((method, route))
            return self.reply(200, self.pulls[(page - 1) * 100: page * 100])
        return super().send(method, path, body)


def train_pull(number: int = 9, state: str = "open", created: str = "2026-12-25T14:45:00Z", merged: str | None = None,
               ref: str = "train/1.4.9-alpha", repo: str = train_fake.REPOSITORY) -> dict:
    return {"number": number, "state": state, "created_at": created, "merged_at": merged,
            "head": {"ref": ref, "repo": {"full_name": repo}}}


ENVIRON = {"GH_TOKEN": "token-for-tests", "GITHUB_REPOSITORY": train_fake.REPOSITORY, "AUTOMEXIA_RELEASE_TRAIN": "on"}


def event(number: int = 12, ref: str = "feature/x", repo: str = train_fake.REPOSITORY, base: str = "main",
          labels: tuple[str, ...] = ()) -> dict:
    return {"pull_request": {"number": number, "head": {"ref": ref, "repo": {"full_name": repo}}, "base": {"ref": base},
                             "labels": [{"name": name} for name in labels]},
            "repository": {"default_branch": "main"}}


class CheckTests(unittest.TestCase):
    def setUp(self) -> None:
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.work = Path(directory.name)
        self.api = FakeApi()
        self.api.pulls = [train_pull()]
        self.api.add_issue(3, "Release train 2026-W52")

    def check(self, now: datetime.datetime, payload: dict | None = None, **environ: str) -> tuple[int, str, str]:
        path = self.work / "event.json"
        path.write_text(json.dumps(payload or event()), encoding="utf-8")
        return tool.run(["--event", str(path), "--now", now.strftime("%Y-%m-%dT%H:%M:%SZ")], {**ENVIRON, **environ},
                        lambda *a, **k: self.api)

    def test_report_mode_says_frozen_and_never_fails(self) -> None:
        code, text, level = self.check(at(5, 0))
        self.assertEqual((code, level), (0, "warning"))
        self.assertIn("Frozen: every change is frozen until the 2026-W52 train closes.", text)
        self.assertIn("only reports", text)

    def test_enforce_mode_fails_and_off_mode_reads_nothing(self) -> None:
        code, text, level = self.check(at(5, 0), AUTOMEXIA_FREEZE_MODE="enforce")
        self.assertEqual((code, level), (1, "error"))
        self.assertIn("This check fails.", text)
        self.api.log.clear()
        self.assertEqual(self.check(at(5, 0), AUTOMEXIA_FREEZE_MODE="off"), (0, "The freeze check is off.", "notice"))
        self.assertEqual(self.api.log, [])

    def test_outside_the_windows_and_for_the_release_pull_request_nothing_is_read(self) -> None:
        for moment, payload in ((at(1, 0), event()), (at(5, 0), event(ref="train/1.4.9-alpha"))):
            self.api.log.clear()
            code, text, level = self.check(moment, payload, AUTOMEXIA_FREEZE_MODE="enforce")
            self.assertEqual((code, level, self.api.log), (0, "notice", []), text)

    def test_a_fork_branch_named_like_the_train_is_not_the_release_pull_request(self) -> None:
        code, text, _ = self.check(at(5, 0), event(ref="train/1.4.9-alpha", repo="someone/fork"),
                                   AUTOMEXIA_FREEZE_MODE="enforce")
        self.assertEqual(code, 1, text)

    def test_a_release_fix_passes_and_is_named_an_override(self) -> None:
        code, text, level = self.check(at(5, 0), event(labels=("release-fix",)), AUTOMEXIA_FREEZE_MODE="enforce")
        self.assertEqual((code, level), (0, "notice"))
        self.assertTrue(text.startswith("Override used"), text)

    def test_only_changes_to_the_default_branch_are_frozen(self) -> None:
        code, text, level = self.check(at(5, 0), event(base="other"), AUTOMEXIA_FREEZE_MODE="enforce")
        self.assertEqual((code, level), (0, "notice"))
        self.assertIn("default branch", text)

    def test_the_train_must_be_on_and_not_skipped_or_closed(self) -> None:
        self.assertEqual(self.check(at(5, 0), AUTOMEXIA_FREEZE_MODE="enforce", AUTOMEXIA_RELEASE_TRAIN="plan-only")[0], 0)
        self.assertEqual(self.check(at(5, 0), AUTOMEXIA_FREEZE_MODE="enforce", AUTOMEXIA_TRAIN_SKIP="2026-W52")[0], 0)
        self.assertEqual(self.check(at(5, 0), AUTOMEXIA_FREEZE_MODE="enforce", AUTOMEXIA_TRAIN_SKIP="off")[0], 0)
        # An unreadable mark does not lift the freeze.
        self.assertEqual(self.check(at(5, 0), AUTOMEXIA_FREEZE_MODE="enforce", AUTOMEXIA_TRAIN_SKIP="soon")[0], 1)
        self.api.issues[0]["state"] = "closed"
        self.assertEqual(self.check(at(5, 0), AUTOMEXIA_FREEZE_MODE="enforce")[0], 0)

    def test_the_release_pull_request_of_the_week_decides_the_release_freeze(self) -> None:
        enforce = {"AUTOMEXIA_FREEZE_MODE": "enforce"}
        cases = (
            ([], 0),
            ([train_pull(state="closed")], 0),
            ([train_pull(state="closed", merged="2026-12-26T10:00:00Z")], 1),
            ([train_pull(created="2026-12-18T14:45:00Z")], 0),
            ([train_pull(ref="feature/x")], 0),
            ([train_pull(repo="someone/fork")], 0),
            ([train_pull(state="closed"), train_pull(number=10)], 1),
        )
        for pulls, expected in cases:
            self.api.pulls = pulls
            with self.subTest(pulls=[item["number"] for item in pulls], expected=expected):
                self.assertEqual(self.check(at(5, 0), **enforce)[0], expected)

    def test_reading_stops_at_the_first_pull_request_of_an_earlier_week(self) -> None:
        self.api.pulls = [train_pull(number=n, ref="feature/x", created="2026-12-19T00:00:00Z") for n in range(200)]
        self.api.log.clear()
        self.assertEqual(self.check(at(5, 0), AUTOMEXIA_FREEZE_MODE="enforce")[0], 0)
        self.assertEqual([route for _, route in self.api.log if route == "pulls"], ["pulls"])

    def test_older_pages_are_read_until_the_week_is_covered(self) -> None:
        self.api.pulls = [train_pull(number=n, ref="feature/x", created="2026-12-26T00:00:00Z") for n in range(100)]
        self.api.pulls.append(train_pull(number=300))
        code, text, _ = self.check(at(5, 0), AUTOMEXIA_FREEZE_MODE="enforce")
        self.assertEqual(code, 1, text)
        self.api.pulls = [train_pull(number=n, ref="feature/x", created="2026-12-26T00:00:00Z")
                          for n in range(100 * tool.PULL_PAGES)]
        code, text, level = self.check(at(5, 0), AUTOMEXIA_FREEZE_MODE="enforce")
        self.assertEqual((code, level), (2, "error"))
        self.assertIn("more pull requests", text)

    def test_the_changed_files_are_read_for_the_pipeline_freeze_with_both_names_of_a_rename(self) -> None:
        enforce = {"AUTOMEXIA_FREEZE_MODE": "enforce"}
        self.api.files = [{"filename": "docs/x.md", "previous_filename": "tools/ci/x.py"}]
        self.assertEqual(self.check(at(3, 0), **enforce)[0], 1)
        self.api.files = [{"filename": f"docs/{n}.md"} for n in range(150)] + [{"filename": "packaging/x"}]
        self.api.file_requests.clear()
        self.assertEqual(self.check(at(3, 0), **enforce)[0], 1)
        self.assertEqual(self.api.file_requests, [1, 2])
        self.api.files = [{"filename": f"docs/{n}.md"} for n in range(100 * tool.FILE_PAGES)]
        code, text, _ = self.check(at(3, 0), **enforce)
        self.assertEqual(code, 1, text)
        self.assertIn("could not be read completely", text)

    def test_the_release_freeze_does_not_read_the_files(self) -> None:
        self.check(at(5, 0))
        self.assertEqual(self.api.file_requests, [])

    def test_report_mode_never_blocks_on_an_error_and_enforce_fails_closed(self) -> None:
        self.api.faults.append(("GET", "issues", 500))
        code, text, level = self.check(at(5, 0))
        self.assertEqual((code, level), (0, "warning"))
        self.assertIn("could not be checked", text)
        code, text, level = self.check(at(5, 0), AUTOMEXIA_FREEZE_MODE="enforce")
        self.assertEqual((code, level), (2, "error"))
        for environ, wording in (({"GH_TOKEN": ""}, "GH_TOKEN"), ({"AUTOMEXIA_FREEZE_CUT": "soon"}, "weekday")):
            code, text, level = self.check(at(5, 0), **environ)
            self.assertEqual((code, level), (0, "warning"))
            self.assertIn(wording, text)

    def test_a_malformed_event_or_file_list_is_an_error(self) -> None:
        for payload in ({}, {"pull_request": {"number": "1"}}, {**event(), "repository": None}):
            code, text, level = self.check(at(5, 0), payload or {"x": 1}, AUTOMEXIA_FREEZE_MODE="enforce")
            self.assertEqual((code, level), (2, "error"), text)
        self.api.files = [{"name": "x"}]
        code, text, _ = self.check(at(3, 0), AUTOMEXIA_FREEZE_MODE="enforce")
        self.assertEqual(code, 2)
        self.assertIn("without a name", text)

    def test_the_command_line_prints_one_annotation_and_writes_the_summary(self) -> None:
        path = self.work / "event.json"
        path.write_text(json.dumps(event()), encoding="utf-8")
        summary = self.work / "summary.md"
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = tool.main(["--event", str(path), "--now", "2026-12-26T00:00:00Z"],
                             {**ENVIRON, "GITHUB_STEP_SUMMARY": str(summary)}, lambda *a, **k: self.api)
        self.assertEqual(code, 0)
        self.assertEqual(len(out.getvalue().strip().splitlines()), 1)
        self.assertTrue(out.getvalue().startswith("::warning title=Release freeze::Frozen:"))
        self.assertIn("**Release freeze**: Frozen:", summary.read_text(encoding="utf-8"))


class LargeListOpener:
    """Serves lists one page at a time, as GitHub does, with items large enough to matter."""

    def __init__(self, **lists: list) -> None:
        self.lists, self.sizes = lists, []

    def open(self, request: object, timeout: float) -> io.BytesIO:
        parts = urllib.parse.urlsplit(request.full_url)
        query = dict(urllib.parse.parse_qsl(parts.query))
        size, page = int(query["per_page"]), int(query["page"])
        self.sizes.append(size)
        items = self.lists[parts.path.rsplit("/", 1)[1]]
        reply = io.BytesIO(json.dumps(items[(page - 1) * size: page * size]).encode())
        reply.status = 200
        return reply


class LargeReplyTests(unittest.TestCase):
    """A hundred real pull requests are larger than the client accepts in one reply."""

    def client(self, opener: LargeListOpener) -> tool.Github:
        return tool.Github("https://api.example.invalid", "token-for-tests", train_fake.REPOSITORY, opener)

    def test_the_release_pull_request_is_found_behind_pages_that_are_too_large(self) -> None:
        def pull(number: int, ref: str) -> dict:
            return {"number": number, "state": "open", "created_at": "2026-12-22T10:00:00Z", "body": "x" * 24_000,
                    "head": {"ref": ref, "repo": {"full_name": train_fake.REPOSITORY}}}

        pulls = [pull(number, "topic") for number in range(132)]
        pulls[110] = pull(110, "train/v0.1.0-alpha")
        opener = LargeListOpener(pulls=pulls)
        self.assertGreater(len(json.dumps(pulls[:100])), audit.MAX_RESPONSE_BYTES)
        self.assertEqual(tool.release_pr_state(self.client(opener), "main", "2026-W52"), "open")
        # The first page is split; the second is small enough to read whole.
        self.assertEqual(opener.sizes, [100, 50, 50, 100])

    def test_every_changed_file_is_read_when_the_patches_make_a_page_too_large(self) -> None:
        files = [{"filename": f"docs/{number}.md", "patch": "x" * 30_000} for number in range(130)]
        paths = tool.changed_paths(self.client(LargeListOpener(files=files)), 7)
        self.assertEqual(paths, [item["filename"] for item in files])


class ClientTests(unittest.TestCase):
    def test_the_client_only_reads(self) -> None:
        client = tool.Github("https://api.example.invalid", "token-for-tests", train_fake.REPOSITORY)
        root = f"/repos/{train_fake.REPOSITORY}"
        for method, path in (("POST", f"{root}/issues"), ("PATCH", f"{root}/pulls/1"), ("DELETE", f"{root}/labels/x"),
                             ("GET", f"{root}/contents/x"), ("GET", "/repos/other/project/pulls?state=all")):
            with self.subTest(method=method, path=path), self.assertRaisesRegex(train.TrainError, "may not"):
                client.request(method, path, {})


class ScheduleConsistencyTests(unittest.TestCase):
    def test_the_default_cut_is_the_friday_cron_of_the_release_train(self) -> None:
        workflow = yaml.safe_load((ROOT / ".github/workflows/release-train.yml").read_text(encoding="utf-8"))
        crons = [item["cron"] for item in workflow[True]["schedule"]]
        minute, hour, _, _, weekday = next(cron for cron in crons if cron.endswith(" 5")).split()
        self.assertEqual(tool.DEFAULT_WINDOWS["AUTOMEXIA_FREEZE_CUT"], f"fri {int(hour):02}:{int(minute):02}")
        self.assertEqual(weekday, "5")

    def test_every_protected_directory_exists_in_the_repository(self) -> None:
        # A renamed directory must not leave a freeze that protects nothing.
        for prefix in tool.PROTECTED_PREFIXES:
            with self.subTest(prefix=prefix):
                self.assertTrue((ROOT / prefix).is_dir())


if __name__ == "__main__":
    unittest.main()
