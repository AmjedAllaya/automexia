"""One test per definition of the delivery measures, from recorded-shape GitHub answers."""

from __future__ import annotations

import contextlib
import datetime
import hashlib
import io
import json
import unittest
import urllib.parse

import github_state_audit as audit
import release_metrics as metrics
import release_train
from release_train import TrainError

REPOSITORY = "example/terminal"
NOW = datetime.datetime(2026, 12, 26, 12, 0, tzinfo=datetime.timezone.utc)
BOT = "github-actions[bot]"


def at(day: str, clock: str = "09:00:00") -> str:
    return f"{day}T{clock}Z"


def sha(tag: str) -> str:
    return hashlib.sha1(tag.encode()).hexdigest()


class FakeGitHub(metrics.Client):
    """The metrics client with its real path allowlist, answering from memory."""

    def __init__(self) -> None:
        super().__init__("https://api.example.invalid", "token-for-tests", REPOSITORY)
        self.releases: list[dict] = []
        self.commits: dict[str, str] = {}
        self.pulls: list[dict] = []
        self.issues: list[dict] = []
        self.events: dict[int, list[dict]] = {}
        self.builds: dict[str, list[dict]] = {}
        self.jobs: dict[int, list[dict]] = {}
        self.main_runs: list[dict] = []
        self.log: list[str] = []

    def release(self, number: int, day: str, body: str = "Notes", *, cut: str | None = None, draft: bool = False,
                size: int | None = None) -> None:
        version = f"1.4.{number}-alpha"
        assets = [] if size is None else [{"name": f"automexia-{version}-linux-x64-portable.tar.gz", "size": size}]
        self.releases.append({"tag_name": f"v{version}", "published_at": at(day, "18:00:00"), "body": body,
                              "draft": draft, "assets": assets})
        self.commits[f"v{version}"] = cut or at(day, "06:00:00")

    def merge(self, number: int, day: str, updated: str | None = None) -> None:
        self.pulls.append({"number": number, "merged_at": at(day), "updated_at": at(updated or day)})

    def incident(self, number: int, severity: str, labelled: str, *, closed: str | None = None,
                 reason: str = "completed", created: str | None = None) -> None:
        self.issues.append({"number": number, "labels": [severity], "created_at": at(created or labelled),
                            "state": "open" if closed is None else "closed",
                            "state_reason": None if closed is None else reason,
                            "closed_at": None if closed is None else at(closed)})
        self.events[number] = [{"event": "labeled", "label": {"name": "bug"}, "created_at": at("2026-01-01")},
                               {"event": "labeled", "label": {"name": severity}, "created_at": at(labelled)}]

    def train_issue(self, number: int, week: str) -> None:
        self.issues.append({"number": number, "labels": ["release-train"], "title": f"Release train {week}",
                            "user": {"login": BOT}})

    def build(self, tag: str, number: int, minutes: int, conclusion: str = "success", attempts: int = 1,
              jobs: list[dict] | None = None) -> None:
        started = datetime.datetime(2026, 12, 1, tzinfo=datetime.timezone.utc)
        self.builds.setdefault(sha(tag), []).append({
            "id": number, "conclusion": conclusion, "run_attempt": attempts,
            "run_started_at": started.strftime("%Y-%m-%dT%H:%M:%SZ"),
            "updated_at": (started + datetime.timedelta(minutes=minutes)).strftime("%Y-%m-%dT%H:%M:%SZ")})
        self.jobs[number] = jobs or []

    def ci(self, number: int, day: str, clock: str, conclusion: str) -> None:
        self.main_runs.append({"id": number, "conclusion": conclusion, "created_at": at(day, clock),
                               "updated_at": at(day, clock)})

    def send(self, method: str, path: str, body: dict | None) -> audit.Response:
        route, _, query = path.removeprefix(f"/repos/{REPOSITORY}/").partition("?")
        self.log.append(route)
        arguments = urllib.parse.parse_qs(query)
        size = int(arguments.get("per_page", ["100"])[0])
        start = (int(arguments.get("page", ["1"])[0]) - 1) * size
        if route == "releases":
            found: object = self.releases[start:start + size]
        elif route.startswith("commits/"):
            tag = route.removeprefix("commits/")
            found = {"sha": sha(tag), "commit": {"committer": {"date": self.commits.get(tag)}}}
        elif route == "pulls":
            ordered = sorted(self.pulls, key=lambda item: item["updated_at"], reverse=True)
            found = ordered[start:start + size]
        elif route == "issues":
            label = arguments.get("labels", [None])[0]
            found = [item for item in self.issues
                     if (label is None and item.get("state", "open") == "open") or label in item["labels"]]
            found = found[start:start + size]
        elif route == "actions/workflows/first-alpha.yml/runs":
            found = {"workflow_runs": self.builds.get(arguments["head_sha"][0], [])[start:start + size]}
        elif route == "actions/workflows/ci.yml/runs":
            found = {"workflow_runs": self.main_runs[start:start + size]}
        elif route.startswith("actions/runs/"):
            found = {"jobs": self.jobs[int(route.split("/")[2])][start:start + size]}
        else:
            found = self.events.get(int(route.split("/")[1]), [])[start:start + size]
        return audit.Response(200, found, "")


def weekly(hub: FakeGitHub, days: tuple[str, ...] = ("2026-11-22", "2026-11-29", "2026-12-06", "2026-12-13",
                                                      "2026-12-20")) -> FakeGitHub:
    """One release each Sunday, with one change merged the Thursday before it."""
    for number, day in enumerate(days, 1):
        hub.release(number, day, size=1000 + 10 * number)
        thursday = datetime.date.fromisoformat(day) - datetime.timedelta(days=3)
        hub.merge(100 + number, thursday.isoformat())
    return hub


def measured(hub: FakeGitHub, now: datetime.datetime = NOW) -> dict:
    return metrics.compute(metrics.collect(hub, now), now)


class DefinitionTests(unittest.TestCase):
    def test_a_normal_stretch_of_weekly_releases(self) -> None:
        hub = weekly(FakeGitHub())
        for number, week in enumerate(("2026-W47", "2026-W48", "2026-W49", "2026-W50", "2026-W51"), 1):
            hub.train_issue(number, week)
        report = measured(hub)
        self.assertEqual((report["releasing_weeks"], report["enough"]), (5, True))
        self.assertEqual(report["deployment_frequency_per_week"], 1.0)
        # Thursday 09:00 to Sunday 18:00. The first release has no earlier one to compare with.
        self.assertEqual((report["change_lead_time_days"], report["changes_measured"]), (3.4, 4))
        self.assertEqual(report["change_fail"], {"count": 0, "of": 5, "percent": 0})
        self.assertEqual(report["rework"], {"count": 0, "of": 5, "percent": 0})
        self.assertEqual(report["on_schedule"], {"count": 5, "of": 5, "percent": 100})
        self.assertEqual(report["package_size_change_percent"], {"linux-x64": 1.0})

    def test_a_release_contains_what_merged_up_to_its_tagged_commit(self) -> None:
        hub = weekly(FakeGitHub())
        # Merged after the fourth release's commit was tagged, though before it was published.
        hub.pulls.clear()
        hub.merge(200, "2026-12-13", updated="2026-12-13")
        report = measured(hub)
        self.assertEqual((report["change_lead_time_days"], report["changes_measured"]), (7.4, 1))

    def test_a_skipped_week_lowers_the_frequency_but_is_not_a_failure(self) -> None:
        report = measured(weekly(FakeGitHub(), ("2026-11-15", "2026-11-22", "2026-12-06", "2026-12-13")))
        self.assertEqual(report["deployment_frequency_per_week"], round(4 / 6, 2))
        self.assertEqual(report["change_fail"]["percent"], 0)

    def test_a_hotfix_within_seven_days_fails_the_release_it_fixes(self) -> None:
        for day, failed in (("2026-12-08", ["v1.4.3-alpha"]), ("2026-12-15", [])):
            with self.subTest(day=day):
                hub = weekly(FakeGitHub())
                hub.release(9, day, "# Title\n\n> Hotfix for 1.4.3-alpha: the shell did not start.\n")
                report = measured(hub)
                self.assertEqual(report["failed_releases"], failed)
                self.assertEqual(report["change_fail"], {"count": len(failed), "of": 6,
                                                         "percent": round(100 * len(failed) / 6)})
                self.assertEqual(report["rework"], {"count": 1, "of": 6, "percent": 17})

    def test_a_withdrawn_release_fails(self) -> None:
        hub = weekly(FakeGitHub())
        hub.releases[1]["body"] = "**Withdrawn, do not install, use 1.4.1-alpha**\n\nNotes"
        report = measured(hub)
        self.assertEqual(report["failed_releases"], ["v1.4.2-alpha"])
        self.assertEqual(report["rework"]["count"], 0)

    def test_fewer_than_four_releasing_weeks_give_no_rate(self) -> None:
        report = measured(weekly(FakeGitHub(), ("2026-12-06", "2026-12-13", "2026-12-20")))
        self.assertFalse(report["enough"])
        for name in ("deployment_frequency_per_week", "change_lead_time_days", "change_fail", "rework",
                     "on_schedule"):
            self.assertIsNone(report[name], name)
        text = metrics.table(report)
        self.assertIn("not enough data (3 of 4 weeks)", text)
        self.assertNotIn(" of 3)", text)
        self.assertNotIn("releases per week", text)

    def test_two_releases_in_one_week_are_one_releasing_week(self) -> None:
        report = measured(weekly(FakeGitHub(), ("2026-12-07", "2026-12-08", "2026-12-09", "2026-12-20")))
        self.assertEqual((report["releasing_weeks"], report["enough"]), (2, False))

    def test_only_twelve_weeks_count(self) -> None:
        hub = weekly(FakeGitHub())
        hub.release(20, "2026-09-06", "Withdrawn, do not install, use 1.4.19-alpha")
        report = measured(hub)
        self.assertEqual((len(report["releases"]), report["failed_releases"]), (5, []))
        self.assertEqual(report["from"], "2026-10-05")
        # The release just before the window bounds what the first one inside it contains.
        self.assertEqual(report["changes_measured"], 5)

    def test_recovery_runs_from_the_severity_label_to_the_release_with_the_fix(self) -> None:
        hub = weekly(FakeGitHub())
        hub.incident(31, "p1", "2026-12-12", created="2026-12-01", closed="2026-12-12")
        hub.incident(32, "p2", "2026-12-02", closed="2026-12-03")
        hub.incident(33, "p2", "2026-12-02", closed="2026-12-03", reason="not_planned")
        hub.incident(34, "p1", "2026-12-21")
        hub.incident(35, "p2", "2026-12-21", closed="2026-12-22")
        report = measured(hub)
        # Labelled 09:00 on the 12th, released 18:00 on the 13th.
        self.assertEqual(report["recovery"]["p1"], {"median_hours": 33.6, "issues": [31]})
        self.assertEqual(report["recovery"]["p2"], {"median_hours": 105.6, "issues": [32]})
        self.assertEqual(report["awaiting_release"], 2)
        self.assertIn("p1 33.6 h (1), p2 105.6 h (1); 2 awaiting a release", metrics.table(report))

    def test_without_incidents_recovery_is_not_a_zero(self) -> None:
        self.assertIn("no p1 or p2 fix released", metrics.table(measured(weekly(FakeGitHub()))))

    def test_a_train_that_released_on_another_day_was_not_on_schedule(self) -> None:
        hub = weekly(FakeGitHub(), ("2026-11-22", "2026-11-29", "2026-12-06", "2026-12-14"))
        for number, week in enumerate(("2026-W47", "2026-W48", "2026-W49", "2026-W51", "2026-W52"), 1):
            hub.train_issue(number, week)
        self.assertEqual(measured(hub)["on_schedule"], {"count": 3, "of": 4, "percent": 75})

    def test_only_the_bots_train_issues_are_trains(self) -> None:
        hub = weekly(FakeGitHub())
        for number, week in enumerate(("2026-W47", "2026-W48", "2026-W49", "2026-W50"), 1):
            hub.train_issue(number, week)
        hub.issues[0]["user"] = {"login": "someone"}
        self.assertIsNone(measured(hub)["on_schedule"])


class CollectionTests(unittest.TestCase):
    def test_drafts_other_tags_and_future_releases_are_left_out(self) -> None:
        hub = weekly(FakeGitHub())
        hub.release(8, "2026-12-22", draft=True)
        hub.releases.append({"tag_name": "nightly", "published_at": at("2026-12-22")})
        hub.releases.append("junk")
        hub.release(9, "2027-01-03")
        self.assertEqual(len(measured(hub)["releases"]), 5)

    def test_a_release_whose_commit_has_no_date_is_an_error(self) -> None:
        hub = weekly(FakeGitHub())
        hub.commits["v1.4.3-alpha"] = "soon"
        with self.assertRaisesRegex(TrainError, "v1.4.3-alpha"):
            metrics.collect(hub, NOW)

    def test_the_pull_request_list_stops_at_the_oldest_needed_commit(self) -> None:
        hub = weekly(FakeGitHub())
        for number in range(metrics.PULL_PAGE_SIZE * 3):
            hub.merge(1000 + number, "2026-09-01")
        metrics.collect(hub, NOW)
        self.assertEqual(hub.log.count("pulls"), 1)

    def test_a_cut_short_pull_request_list_gives_no_lead_time(self) -> None:
        hub = weekly(FakeGitHub())
        for number in range(metrics.PULL_PAGE_SIZE * metrics.MAX_PULL_PAGES):
            hub.merge(1000 + number, "2026-12-24")
        report = measured(hub)
        self.assertIsNone(report["change_lead_time_days"])
        self.assertIn("| Change lead time (median) | not enough data |", metrics.table(report))

    def test_the_client_only_reads_what_the_measures_need(self) -> None:
        hub = FakeGitHub()
        for method, path in (("POST", "issues"), ("GET", "actions/secrets"), ("GET", "contents/README.md")):
            with self.assertRaisesRegex(TrainError, "may not"):
                hub.request(method, f"/repos/{REPOSITORY}/{path}")

    def test_nothing_from_github_text_reaches_the_table(self) -> None:
        hub = weekly(FakeGitHub())
        hub.releases[2]["body"] = "Hotfix for 1.4.1-alpha: <script>|`boom`\n\nWithdrawn, do not install ![x](https://x)"
        text = metrics.table(measured(hub))
        for fragment in ("script", "boom", "https://x"):
            self.assertNotIn(fragment, text)


class SupportingTests(unittest.TestCase):
    def test_the_release_build_time_is_the_median_of_the_builds_that_passed(self) -> None:
        hub = weekly(FakeGitHub())
        for number, minutes in enumerate((100, 200, 130), 1):
            hub.build(f"v1.4.{number}-alpha", number, minutes)
        hub.build("v1.4.4-alpha", 4, 999, "failure")
        report = measured(hub)
        self.assertEqual((report["supporting"]["final_build_minutes"], report["supporting"]["builds_measured"]),
                         (130, 3))
        self.assertEqual(report["supporting"]["build_runs"], [1, 2, 3, 4])
        self.assertIn("| Release build time (median) | 130 min (3 builds) |", metrics.table(report))

    def test_a_build_time_needs_four_releasing_weeks(self) -> None:
        hub = weekly(FakeGitHub(), ("2026-12-13", "2026-12-20"))
        hub.build("v1.4.1-alpha", 1, 100)
        report = measured(hub)
        self.assertIsNone(report["supporting"]["final_build_minutes"])
        self.assertIn("| Release build time (median) | not enough data (2 of 4 weeks) |", metrics.table(report))

    def test_re_runs_and_jobs_without_a_runner_are_counted(self) -> None:
        hub = weekly(FakeGitHub())
        never = {"conclusion": "cancelled", "steps": [], "runner_id": 0, "runner_name": ""}
        # Cancelled after it started, cancelled with a runner, and skipped: none of these waited in vain.
        others = [{"conclusion": "cancelled", "steps": [{"name": "Set up job"}]},
                  {"conclusion": "cancelled", "steps": [], "runner_id": 7},
                  {"conclusion": "failure", "steps": [], "runner_name": "a"},
                  {"conclusion": "skipped", "steps": []}]
        hub.build("v1.4.1-alpha", 1, 90, attempts=3, jobs=[never, *others])
        hub.build("v1.4.2-alpha", 2, 90, "cancelled", jobs=[never, never])
        hub.build("v1.4.3-alpha", 3, 90)
        supporting = measured(hub)["supporting"]
        self.assertEqual((supporting["build_reruns"], supporting["jobs_without_runner"]), (2, 3))
        # Only a build that had trouble has its jobs listed.
        self.assertEqual([route for route in hub.log if route.endswith("/jobs")],
                         ["actions/runs/1/jobs", "actions/runs/2/jobs"])

    def test_a_red_main_lasts_from_its_first_failure_to_the_next_pass(self) -> None:
        hub = weekly(FakeGitHub())
        for number, (clock, conclusion) in enumerate((
                ("01:00:00", "success"), ("02:00:00", "failure"), ("03:00:00", "cancelled"),
                ("04:00:00", "timed_out"), ("06:00:00", "success"), ("07:00:00", "failure"),
                ("11:00:00", "success")), 1):
            hub.ci(number, "2026-12-21", clock, conclusion)
        report = measured(hub)
        self.assertEqual((report["supporting"]["main_red_hours"], report["supporting"]["main_red_runs"]), (4.0, [2, 6]))
        self.assertFalse(report["supporting"]["main_still_red"])
        self.assertIn("| Time for a red `main` to pass again (median) | 4.0 h (2 times) |", metrics.table(report))

    def test_a_main_that_is_still_red_says_so(self) -> None:
        hub = weekly(FakeGitHub())
        hub.ci(1, "2026-12-21", "02:00:00", "failure")
        report = measured(hub)
        self.assertEqual((report["supporting"]["main_red_hours"], report["supporting"]["main_still_red"]), (None, True))
        self.assertIn("| red now |", metrics.table(report))

    def test_a_cut_short_run_list_says_so(self) -> None:
        hub = weekly(FakeGitHub())
        for number in range(metrics.RUN_PAGE_SIZE * metrics.MAX_RUN_PAGES):
            hub.ci(number + 1, "2026-12-21", "02:00:00", "success")
        self.assertIn("`main` did not turn red (newest runs only)", metrics.table(measured(hub)))

    def test_an_open_dependency_advisory_shows_its_age(self) -> None:
        hub = weekly(FakeGitHub())
        self.assertIn("| Open dependency advisory | none |", metrics.table(measured(hub)))
        hub.issues.append({"number": 8, "labels": [], "title": "Something else", "created_at": at("2026-10-01")})
        hub.issues.append({"number": 9, "labels": [], "title": release_train.DEPENDENCY_WATCH_TITLE,
                           "created_at": at("2026-12-23")})
        report = measured(hub)
        self.assertEqual(report["supporting"]["oldest_advisory_days"], 3)
        self.assertIn("| Open dependency advisory | open for 3 days |", metrics.table(report))


class CommandTests(unittest.TestCase):
    def run_cli(self, *arguments: str, environ: dict | None = None) -> tuple[int, str, str]:
        out, err = io.StringIO(), io.StringIO()
        hub = weekly(FakeGitHub())
        environ = {"GH_TOKEN": "token-for-tests", "GITHUB_REPOSITORY": REPOSITORY} if environ is None else environ
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = metrics.main(["--now", "2026-12-26T12:00:00Z", *arguments], environ, lambda *a: hub)
        return code, out.getvalue(), err.getvalue()

    def test_it_prints_a_table_or_json(self) -> None:
        code, out, err = self.run_cli()
        self.assertEqual((code, err), (0, ""))
        self.assertIn("| Deployment frequency | 1.0 releases per week | 1 per week |", out)
        code, out, _ = self.run_cli("--json")
        self.assertEqual(json.loads(out)["kind"], "delivery-metrics")

    def test_a_missing_token_is_status_2(self) -> None:
        code, out, err = self.run_cli(environ={"GITHUB_REPOSITORY": REPOSITORY})
        self.assertEqual((code, out), (2, ""))
        self.assertIn("GH_TOKEN", err)


if __name__ == "__main__":
    unittest.main()
