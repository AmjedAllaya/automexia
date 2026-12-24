#!/usr/bin/env python3
"""Unit and mutation tests for the read-only GitHub settings audit.

No test reaches the network: recorded responses replay through the auditor,
and the HTTP client is exercised against an in-memory opener.
"""

from __future__ import annotations

import ast
import copy
import datetime as dt
import email.message
import importlib.util
import io
import json
from pathlib import Path
import ssl
import subprocess
import sys
import tempfile
import unittest
import urllib.error
import urllib.parse


MODULE_PATH = Path(__file__).with_name("github_state_audit.py")
SPEC = importlib.util.spec_from_file_location("automexia_github_state_audit", MODULE_PATH)
if SPEC is None or SPEC.loader is None:
    raise RuntimeError("could not load the GitHub state audit")
AUDIT = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(AUDIT)

ROOT = MODULE_PATH.parents[2]
FIXTURES = ROOT / "tests" / "fixtures" / "github-audit"
COMPLETE = FIXTURES / "public-administrator.json"
LIMITED = FIXTURES / "public-metadata-only-token.json"
REPOSITORY = "example-owner/example-terminal"
VARIABLE_VALUE = "fixture-variable-value-never-printed"
TOKEN = "fixture-token-value-must-never-print"
NOW = dt.datetime(2026, 12, 20, 21, 0, tzinfo=dt.timezone.utc)
FORBIDDEN_METHODS = {"POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS", "CONNECT", "TRACE"}


def recording(path: Path) -> dict:
    return AUDIT.load_recording(path)


def audit(data: dict, repository: str = REPOSITORY) -> tuple[dict, object]:
    transport = AUDIT.ReplayTransport(data)
    report = AUDIT.run_audit(transport, repository, "a recording", now=NOW)
    return report, transport


def state(report: dict, setting: str) -> str:
    for section in report["sections"]:
        for row in section["rows"]:
            if row["setting"] == setting:
                return row["state"]
    raise AssertionError(f"no row named {setting!r}")


def status(report: dict, setting: str) -> str:
    for section in report["sections"]:
        for row in section["rows"]:
            if row["setting"] == setting:
                return row["status"]
    raise AssertionError(f"no row named {setting!r}")


class FakeReply:
    def __init__(self, status: int, payload: bytes) -> None:
        self.status = status
        self._payload = payload

    def read(self, limit: int = -1) -> bytes:
        return self._payload if limit < 0 else self._payload[:limit]

    def __enter__(self) -> "FakeReply":
        return self

    def __exit__(self, *_: object) -> None:
        return None


class RecordingOpener:
    """Serve a recording over the urllib opener interface and keep every request."""

    def __init__(self, data: dict, base: str = "https://api.github.com") -> None:
        self.responses = data["responses"]
        self.base = base
        self.requests: list[object] = []
        self.redirects: dict[str, str] = {}

    def open(self, request, timeout=None):  # noqa: ANN001 - urllib interface
        self.requests.append(request)
        url = request.full_url
        if url in self.redirects:
            headers = email.message.Message()
            headers["Location"] = self.redirects[url]
            raise urllib.error.HTTPError(url, 301, "Moved Permanently", headers, io.BytesIO(b""))
        if not url.startswith(self.base):
            raise AssertionError(f"request left the API origin: {url}")
        entry = self.responses.get(url[len(self.base):])
        if entry is None:
            entry = {"status": 404, "body": {"message": "Not Found"}}
        payload = b"" if entry["body"] is None else json.dumps(entry["body"]).encode()
        if entry["status"] >= 300:
            raise urllib.error.HTTPError(
                url, entry["status"], "error", email.message.Message(), io.BytesIO(payload)
            )
        return FakeReply(entry["status"], payload)


def http_methods_in_source(source: str) -> set[str]:
    """Return every HTTP method a module could send, for the GET-only mutation test."""
    tree = ast.parse(source)
    methods: set[str] = set()
    for node in ast.walk(tree):
        if isinstance(node, ast.Constant) and isinstance(node.value, str):
            if node.value.upper() in FORBIDDEN_METHODS and node.value.isupper():
                methods.add(node.value)
        if isinstance(node, ast.Call):
            for keyword in node.keywords:
                if keyword.arg == "method":
                    if isinstance(keyword.value, ast.Constant) and isinstance(keyword.value.value, str):
                        methods.add(keyword.value.value)
                    else:
                        methods.add("<computed>")
            name = getattr(node.func, "attr", getattr(node.func, "id", ""))
            if name in {"urlopen", "request", "putrequest"} and not isinstance(node.func, ast.Name):
                methods.add(f"<{name}>")
    return methods


class CompleteFixtureTests(unittest.TestCase):
    def setUp(self) -> None:
        self.report, self.transport = audit(recording(COMPLETE))

    def test_every_recorded_response_is_read_and_nothing_else_is_requested(self) -> None:
        self.assertEqual(self.transport.missing, [])
        self.assertEqual(self.transport.unused, [])
        self.assertTrue(self.report["complete"])
        self.assertEqual(self.report["unreadable_count"], 0)

    def test_repository_protection_and_actions_states(self) -> None:
        self.assertEqual(state(self.report, "Visibility"), "public")
        self.assertEqual(state(self.report, "Merge methods allowed"), "squash")
        self.assertEqual(state(self.report, "Rulesets"), "2 (2 active)")
        self.assertEqual(state(self.report, "Tag rules for v*"), "Protect release tags")
        self.assertIn("required_status_checks", state(self.report, "Rules in force on main"))
        self.assertEqual(state(self.report, "Classic branch protection on main"), "none")
        self.assertEqual(state(self.report, "Allowed actions"), "selected actions")
        self.assertEqual(state(self.report, "Full-length commit SHA required"), "required")
        self.assertEqual(state(self.report, "Default GITHUB_TOKEN permissions"), "read")
        self.assertEqual(
            state(self.report, "Approval before outside contributors' workflows run"),
            "all outside contributors",
        )

    def test_environments_security_and_people(self) -> None:
        environment = state(self.report, "Environment: release-publish")
        self.assertIn("required reviewers: 1 reviewer, self-review prevented", environment)
        self.assertIn("administrators cannot bypass", environment)
        self.assertEqual(state(self.report, "Secret scanning push protection"), "enabled")
        self.assertEqual(state(self.report, "Dependabot alerts"), "enabled")
        self.assertEqual(state(self.report, "Immutable releases"), "enabled")
        self.assertTrue(state(self.report, "Code scanning results uploaded").startswith("yes"))
        self.assertEqual(state(self.report, "Collaborators"), "2 (1 admin, 1 write)")
        self.assertEqual(
            state(self.report, "CODEOWNERS users without push access"),
            "none; team access is not checked",
        )

    def test_secret_and_variable_names_are_listed_but_variable_values_are_not(self) -> None:
        markdown = AUDIT.render_markdown(self.report)
        as_json = json.dumps(self.report)
        self.assertIn("EXAMPLE_SIGNING_KEY", markdown)
        self.assertIn("EXAMPLE_RELEASE_MIN_APPROVALS", markdown)
        for text in (markdown, as_json):
            self.assertNotIn(VARIABLE_VALUE, text)

    def test_json_report_is_versioned_and_states_its_method(self) -> None:
        self.assertEqual(self.report["schema"], 1)
        self.assertEqual(self.report["method"], "GET")
        self.assertEqual(self.report["generated_at"], "2026-12-20T21:00:00Z")
        self.assertEqual(
            [section["title"] for section in self.report["sections"]],
            list(AUDIT.SECTION_ORDER),
        )
        self.assertEqual(json.loads(json.dumps(self.report)), self.report)


class LimitedTokenTests(unittest.TestCase):
    def test_unreadable_settings_are_reported_never_guessed(self) -> None:
        report, transport = audit(recording(LIMITED))
        self.assertEqual(transport.missing, [])
        self.assertFalse(report["complete"])
        for setting in (
            "Merge methods allowed",
            "Classic branch protection on main",
            "Actions policy",
            "Secret scanning",
            "Dependabot alerts",
            "Collaborators",
            "CODEOWNERS users without push access",
        ):
            self.assertEqual(status(report, setting), AUDIT.UNREADABLE, setting)
            self.assertTrue(state(report, setting).startswith("not readable"), setting)
        # Public facts stay readable with the weakest token.
        self.assertEqual(state(report, "Rulesets"), "none")
        self.assertEqual(state(report, "Environments"), "none")
        markdown = AUDIT.render_markdown(report)
        self.assertIn("## Not readable with this token", markdown)
        self.assertNotIn("Every setting above was read.", markdown)

    def test_mutation_a_denied_answer_must_not_read_as_disabled(self) -> None:
        data = recording(COMPLETE)
        path = f"/repos/{REPOSITORY}/private-vulnerability-reporting"
        data["responses"][path] = {"status": 403, "body": {"message": "Must have admin rights"}}
        report, _ = audit(data)
        self.assertEqual(status(report, "Private vulnerability reporting"), AUDIT.UNREADABLE)
        self.assertNotIn("disabled", state(report, "Private vulnerability reporting"))

    def test_dependabot_alert_list_answers_when_the_settings_endpoint_is_denied(self) -> None:
        data = recording(COMPLETE)
        responses = data["responses"]
        responses[f"/repos/{REPOSITORY}/vulnerability-alerts"] = {"status": 403, "body": {"message": "denied"}}
        responses[f"/repos/{REPOSITORY}/dependabot/alerts?per_page=1"] = {"status": 200, "body": []}
        report, _ = audit(data)
        self.assertEqual(state(report, "Dependabot alerts"), "enabled")
        responses[f"/repos/{REPOSITORY}/dependabot/alerts?per_page=1"] = {
            "status": 403,
            "body": {"message": "Dependabot alerts are disabled for this repository."},
        }
        report, _ = audit(data)
        self.assertEqual(state(report, "Dependabot alerts"), "disabled")


class FailureTests(unittest.TestCase):
    def test_unauthorized_token_stops_the_audit(self) -> None:
        data = {"responses": {f"/repos/{REPOSITORY}": {"status": 401, "body": {"message": "Bad credentials"}}}}
        with self.assertRaisesRegex(AUDIT.AuditError, "HTTP 401"):
            audit(data)

    def test_rate_limit_stops_the_audit_instead_of_marking_rows_unreadable(self) -> None:
        data = recording(COMPLETE)
        data["responses"][f"/repos/{REPOSITORY}/actions/permissions"] = {
            "status": 403,
            "body": {"message": "API rate limit exceeded for user."},
        }
        with self.assertRaisesRegex(AUDIT.AuditError, "rate limit"):
            audit(data)

    def test_missing_repository_fails_closed(self) -> None:
        with self.assertRaisesRegex(AUDIT.AuditError, "not found"):
            audit({"responses": {}})

    def test_renamed_repository_is_reported_and_followed(self) -> None:
        data = recording(COMPLETE)
        data["responses"]["/repos/example-owner/old-name"] = data["responses"][f"/repos/{REPOSITORY}"]
        report, transport = audit(data, "example-owner/old-name")
        self.assertIn("renamed or moved", state(report, "Name"))
        self.assertEqual(report["repository"], REPOSITORY)
        self.assertEqual(report["requested_repository"], "example-owner/old-name")
        self.assertEqual(transport.missing, [])

    def test_recordings_reject_duplicate_keys_and_malformed_entries(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "duplicate.json"
            path.write_text('{"responses": {}, "responses": {}}', encoding="utf-8")
            with self.assertRaisesRegex(AUDIT.AuditError, "duplicate key"):
                AUDIT.load_recording(path)
        with self.assertRaisesRegex(AUDIT.AuditError, "malformed"):
            AUDIT.ReplayTransport({"responses": {"repos/no-leading-slash": {"status": 200}}})
        with self.assertRaisesRegex(AUDIT.AuditError, "malformed"):
            AUDIT.ReplayTransport({"responses": {"/repos/a/b": {"body": {}}}})


class HttpTransportTests(unittest.TestCase):
    def test_full_audit_over_http_sends_only_authenticated_get_requests(self) -> None:
        opener = RecordingOpener(recording(COMPLETE))
        transport = AUDIT.HttpTransport("https://api.github.com", TOKEN, opener=opener)
        report = AUDIT.run_audit(transport, REPOSITORY, "GH_TOKEN", now=NOW)

        self.assertTrue(report["complete"])
        self.assertGreater(len(opener.requests), 20)
        for request in opener.requests:
            self.assertEqual(request.get_method(), "GET")
            self.assertIsNone(request.data)
            self.assertEqual(request.unredirected_hdrs.get("Authorization"), f"Bearer {TOKEN}")
            self.assertEqual(request.headers.get("X-github-api-version"), AUDIT.API_VERSION)
        for text in (AUDIT.render_markdown(report), json.dumps(report)):
            self.assertNotIn(TOKEN, text)

    def test_same_origin_redirect_is_followed_with_the_token(self) -> None:
        data = recording(COMPLETE)
        moved = "https://api.github.com/repositories/1000001"
        data["responses"]["/repositories/1000001"] = data["responses"][f"/repos/{REPOSITORY}"]
        opener = RecordingOpener(data)
        opener.redirects["https://api.github.com/repos/example-owner/old-name"] = moved
        transport = AUDIT.HttpTransport("https://api.github.com", TOKEN, opener=opener)

        response = transport.get("/repos/example-owner/old-name")

        self.assertEqual(response.status, 200)
        self.assertEqual(response.body["full_name"], REPOSITORY)
        self.assertEqual([r.full_url for r in opener.requests][-1], moved)
        self.assertEqual(opener.requests[-1].unredirected_hdrs["Authorization"], f"Bearer {TOKEN}")

    def test_cross_host_redirect_is_refused_before_the_token_leaves(self) -> None:
        opener = RecordingOpener(recording(COMPLETE))
        opener.redirects[f"https://api.github.com/repos/{REPOSITORY}"] = "https://elsewhere.example/steal"
        transport = AUDIT.HttpTransport("https://api.github.com", TOKEN, opener=opener)

        with self.assertRaisesRegex(AUDIT.AuditError, "another host"):
            transport.get(f"/repos/{REPOSITORY}")
        self.assertTrue(all(r.full_url.startswith("https://api.github.com/") for r in opener.requests))

    def test_insecure_api_url_and_malformed_tokens_are_rejected(self) -> None:
        with self.assertRaisesRegex(AUDIT.AuditError, "https"):
            AUDIT.HttpTransport("http://api.github.com", TOKEN)
        with self.assertRaisesRegex(AUDIT.AuditError, "control characters"):
            AUDIT.HttpTransport("https://api.github.com", "token\r\nX-Injected: 1")

    def test_oversized_response_fails_closed(self) -> None:
        class HugeOpener:
            def open(self, request, timeout=None):  # noqa: ANN001
                return FakeReply(200, b" " * (AUDIT.MAX_RESPONSE_BYTES + 10))

        transport = AUDIT.HttpTransport("https://api.github.com", TOKEN, opener=HugeOpener())
        with self.assertRaisesRegex(AUDIT.AuditError, "exceeded"):
            transport.get(f"/repos/{REPOSITORY}")


class SplitPageTests(unittest.TestCase):
    ITEMS = list(range(230))

    def read(self, page: int, size: int, limit: int) -> list:
        """`page` of ITEMS when a reply holds at most `limit` of them."""
        def fetch(number: int, per_page: int) -> list:
            batch = self.ITEMS[(number - 1) * per_page: number * per_page]
            if len(batch) > limit:
                raise AUDIT.ResponseTooLarge("too large")
            return batch

        return AUDIT.whole_page(fetch, page, size)

    def test_a_split_page_holds_the_same_items_as_the_whole_one(self) -> None:
        for limit in (100, 60, 25, 7, 1):
            for page in (1, 2, 3, 4):
                with self.subTest(limit=limit, page=page):
                    self.assertEqual(self.read(page, 100, limit), self.ITEMS[(page - 1) * 100: page * 100])

    def test_one_item_that_is_too_large_on_its_own_still_fails(self) -> None:
        with self.assertRaises(AUDIT.ResponseTooLarge):
            self.read(1, 100, 0)


class CertificateFailureTests(unittest.TestCase):
    """A Python without root certificates must say how to fix it, with checking left on."""

    @staticmethod
    def _transport_failing_with(error: BaseException):
        class FailingOpener:
            def open(self, request, timeout=None):  # noqa: ANN001 - urllib interface
                raise error

        return AUDIT.HttpTransport("https://api.github.com", TOKEN, opener=FailingOpener())

    def test_a_certificate_failure_explains_the_fix_and_keeps_checking_on(self):
        failure = ssl.SSLCertVerificationError(
            1, "[SSL: CERTIFICATE_VERIFY_FAILED] certificate verify failed: unable to get local issuer certificate"
        )
        # A real handshake failure carries a short reason string, as the interpreter sets it.
        failure.reason = "CERTIFICATE_VERIFY_FAILED"
        for label, error in (("wrapped by urllib", urllib.error.URLError(failure)), ("raised directly", failure)):
            with self.subTest(error=label):
                with self.assertRaises(AUDIT.AuditError) as caught:
                    self._transport_failing_with(error).get("/repos/example/example")
                message = str(caught.exception)
                self.assertIn("SSL_CERT_FILE", message)
                self.assertIn("Certificate checking stays on", message)
                self.assertIn("Never turn certificate checking off", message)
                self.assertNotIn(TOKEN, message)
                self.assertNotIn("local issuer", message)

    def test_other_connection_failures_keep_their_own_message_without_the_hint(self):
        for error in (
            urllib.error.URLError(ConnectionRefusedError("connection refused")),
            urllib.error.URLError(ssl.SSLError(1, "[SSL: WRONG_VERSION_NUMBER] wrong version number")),
            TimeoutError("timed out"),
        ):
            with self.subTest(error=type(error).__name__):
                with self.assertRaises(AUDIT.AuditError) as caught:
                    self._transport_failing_with(error).get("/repos/example/example")
                self.assertIn("could not reach the GitHub API", str(caught.exception))
                self.assertNotIn("SSL_CERT_FILE", str(caught.exception))

    def test_the_audit_never_offers_to_skip_verification(self):
        source = Path(AUDIT.__file__).read_text(encoding="utf-8")
        for forbidden in ("_create_unverified_context", "CERT_NONE", "check_hostname = False", "verify=False"):
            self.assertNotIn(forbidden, source)


class GetOnlySourceTests(unittest.TestCase):
    def test_the_module_can_only_send_get(self) -> None:
        source = MODULE_PATH.read_text(encoding="utf-8")
        self.assertEqual(http_methods_in_source(source), {"GET"})

    def test_mutation_any_other_method_is_detected(self) -> None:
        source = MODULE_PATH.read_text(encoding="utf-8")
        self.assertIn('method="GET"', source)
        for mutated in (
            source.replace('method="GET"', 'method="POST"', 1),
            source.replace('method="GET"', "method=verb", 1),
            source + '\nDANGER = "DELETE"\n',
            source + "\nimport urllib.request\nurllib.request.urlopen('https://x', data=b'')\n",
        ):
            self.assertNotEqual(http_methods_in_source(mutated), {"GET"})


class TokenAndRepositoryResolutionTests(unittest.TestCase):
    def test_environment_tokens_win_in_github_cli_order(self) -> None:
        def no_gh(_: str) -> None:
            return None

        token, source = AUDIT.resolve_token({"GH_TOKEN": "a1", "GITHUB_TOKEN": "b2"}, which=no_gh)
        self.assertEqual((token, source), ("a1", "GH_TOKEN"))
        token, source = AUDIT.resolve_token({"GH_TOKEN": " ", "GITHUB_TOKEN": "b2"}, which=no_gh)
        self.assertEqual((token, source), ("b2", "GITHUB_TOKEN"))
        with self.assertRaisesRegex(AUDIT.AuditError, "control characters"):
            AUDIT.resolve_token({"GH_TOKEN": "has space"}, which=no_gh)

    def test_github_cli_fallback_uses_exact_argv_and_the_api_host(self) -> None:
        calls: list[list[str]] = []

        def run(argv, **kwargs):  # noqa: ANN001
            calls.append(argv)
            self.assertFalse(kwargs.get("shell", False))
            return subprocess.CompletedProcess(argv, 0, stdout="cli-token\n", stderr="")

        token, source = AUDIT.resolve_token({}, which=lambda _: "/usr/bin/gh", run=run)
        self.assertEqual(token, "cli-token")
        self.assertIn("GitHub CLI", source)
        self.assertEqual(calls[-1], ["/usr/bin/gh", "auth", "token", "--hostname", "github.com"])
        AUDIT.resolve_token({}, "https://git.example.test/api/v3", which=lambda _: "gh", run=run)
        self.assertEqual(calls[-1][-1], "git.example.test")

    def test_missing_token_explains_how_to_provide_one(self) -> None:
        def failing(argv, **_):  # noqa: ANN001
            return subprocess.CompletedProcess(argv, 1, stdout="", stderr="not logged in")

        for which, run in ((lambda _: None, failing), (lambda _: "gh", failing)):
            with self.assertRaisesRegex(AUDIT.AuditError, "GH_TOKEN or GITHUB_TOKEN"):
                AUDIT.resolve_token({}, which=which, run=run)

    def test_repository_comes_from_argument_environment_or_origin(self) -> None:
        self.assertEqual(AUDIT.resolve_repository("o/r", {"GITHUB_REPOSITORY": "x/y"}), "o/r")
        self.assertEqual(AUDIT.resolve_repository(None, {"GITHUB_REPOSITORY": "x/y"}), "x/y")
        with self.assertRaisesRegex(AUDIT.AuditError, "OWNER/NAME"):
            AUDIT.resolve_repository("not a repo", {})
        for url, expected in (
            ("https://github.com/owner/repo.git", "owner/repo"),
            ("https://github.com/owner/repo", "owner/repo"),
            ("git@github.com:owner/repo.git", "owner/repo"),
            ("ssh://git@github.com/owner/repo.git", "owner/repo"),
            ("https://git.example.test:8443/team-a/tool.name/", "team-a/tool.name"),
        ):
            self.assertEqual(AUDIT.resolve_repository(None, {}, lambda url=url: url), expected, url)
        for broken in (None, "", "file:///tmp/repo", "https://github.com/only-owner"):
            with self.assertRaisesRegex(AUDIT.AuditError, "--repo"):
                AUDIT.resolve_repository(None, {}, lambda broken=broken: broken)

    def test_git_origin_is_optional(self) -> None:
        self.assertIsNone(AUDIT.git_origin_url(which=lambda _: None))

        def failing(argv, **_):  # noqa: ANN001
            return subprocess.CompletedProcess(argv, 2, stdout="", stderr="no remote")

        self.assertIsNone(AUDIT.git_origin_url(which=lambda _: "git", run=failing))


class HelperTests(unittest.TestCase):
    def test_release_tag_rule_detection(self) -> None:
        def ruleset(target: str, include: list[str], exclude: list[str] | None = None) -> dict:
            return {"target": target, "conditions": {"ref_name": {"include": include, "exclude": exclude or []}}}

        self.assertTrue(AUDIT.covers_release_tags(ruleset("tag", ["refs/tags/v*"])))
        self.assertTrue(AUDIT.covers_release_tags(ruleset("tag", ["~ALL"])))
        self.assertTrue(AUDIT.covers_release_tags(ruleset("tag", ["refs/tags/*"])))
        self.assertFalse(AUDIT.covers_release_tags(ruleset("tag", ["refs/tags/release-*"])))
        self.assertFalse(AUDIT.covers_release_tags(ruleset("tag", ["~ALL"], ["refs/tags/v*"])))
        self.assertFalse(AUDIT.covers_release_tags(ruleset("branch", ["~ALL"])))
        self.assertFalse(AUDIT.covers_release_tags({"target": "tag"}))

    def test_codeowners_parser(self) -> None:
        fallback, owners = AUDIT.parse_codeowners(
            "# comment\n*.md @docs # trailing\n\n* @lead @org/team\n/x/ person@example.test\n"
        )
        self.assertTrue(fallback)
        self.assertEqual(owners, ["@docs", "@lead", "@org/team", "person@example.test"])
        self.assertEqual(AUDIT.parse_codeowners("docs/ @a\n"), (False, ["@a"]))

    def test_untrusted_text_is_one_bounded_line_and_escaped_in_markdown(self) -> None:
        data = recording(COMPLETE)
        hostile = "Main | <script>x</script>\nInjected row"
        data["responses"][f"/repos/{REPOSITORY}/rulesets/101"]["body"]["name"] = hostile
        report, _ = audit(data)
        markdown = AUDIT.render_markdown(report)
        self.assertNotIn("<script>", markdown)
        self.assertNotIn("\nInjected row", markdown)
        self.assertIn("Main \\| &lt;script&gt;", markdown)
        self.assertLessEqual(len(AUDIT.clean("x" * 1000)), AUDIT.MAX_TEXT_CHARS)

    def test_pagination_is_bounded_and_reports_truncation(self) -> None:
        class FullPages:
            def __init__(self) -> None:
                self.calls = 0

            def get(self, path: str):
                self.calls += 1
                return AUDIT.Response(200, [{"login": f"user{self.calls}-{i}"} for i in range(100)], "")

        transport = FullPages()
        auditor = AUDIT.Auditor(transport, REPOSITORY)
        items, _, truncated = auditor.get_list("/collaborators")
        self.assertTrue(truncated)
        self.assertEqual(transport.calls, AUDIT.MAX_PAGES)
        self.assertEqual(len(items), AUDIT.MAX_PAGES * 100)

    def test_name_lists_are_sorted_deduplicated_and_capped(self) -> None:
        self.assertEqual(AUDIT.names_list([]), "none")
        self.assertEqual(AUDIT.names_list(["B", "A", "B"]), "2: A, B")
        many = AUDIT.names_list([f"N{i:03d}" for i in range(AUDIT.MAX_NAMES_SHOWN + 5)])
        self.assertTrue(many.endswith("and 5 more"))


class CommandLineTests(unittest.TestCase):
    def run_cli(self, *args: str, env: dict | None = None) -> subprocess.CompletedProcess:
        return subprocess.run(
            [sys.executable, str(MODULE_PATH), *args],
            cwd=ROOT,
            capture_output=True,
            text=True,
            timeout=60,
            check=False,
            env=env,
        )

    def test_replay_exit_codes_and_formats(self) -> None:
        complete = self.run_cli("--replay", str(COMPLETE))
        self.assertEqual(complete.returncode, AUDIT.EXIT_COMPLETE, complete.stderr)
        self.assertIn("# GitHub settings audit: example-owner/example-terminal", complete.stdout)

        limited = self.run_cli("--replay", str(LIMITED), "--json")
        self.assertEqual(limited.returncode, AUDIT.EXIT_INCOMPLETE, limited.stderr)
        report = json.loads(limited.stdout)
        self.assertFalse(report["complete"])
        self.assertGreater(report["unreadable_count"], 0)

    def test_output_file_is_utf8_and_summary_is_printed(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            target = Path(directory) / "audit.md"
            completed = self.run_cli("--replay", str(COMPLETE), "--output", str(target))
            self.assertEqual(completed.returncode, 0, completed.stderr)
            self.assertIn("Wrote the audit", completed.stdout)
            self.assertIn("## Security", target.read_text(encoding="utf-8"))

    def test_errors_exit_one_with_a_message(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "empty.json"
            path.write_text('{"repository": "example-owner/example-terminal", "responses": {}}', encoding="utf-8")
            completed = self.run_cli("--replay", str(path))
        self.assertEqual(completed.returncode, AUDIT.EXIT_ERROR)
        self.assertIn("github state audit error", completed.stderr)

    def test_token_never_appears_even_if_github_echoes_it(self) -> None:
        data = recording(COMPLETE)
        data["responses"][f"/repos/{REPOSITORY}/rulesets/101"]["body"]["name"] = f"echo {TOKEN}"
        original = AUDIT.HttpTransport
        captured: dict = {}

        def fake_transport(api_url: str, token: str):
            captured["token"] = token
            return AUDIT.ReplayTransport(copy.deepcopy(data))

        AUDIT.HttpTransport = fake_transport
        try:
            stdout, stderr = io.StringIO(), io.StringIO()
            code = AUDIT.main(
                ["--repo", REPOSITORY, "--json"],
                environ={"GH_TOKEN": TOKEN},
                stdout=stdout,
                stderr=stderr,
            )
        finally:
            AUDIT.HttpTransport = original
        self.assertEqual(code, AUDIT.EXIT_COMPLETE, stderr.getvalue())
        self.assertEqual(captured["token"], TOKEN)
        self.assertNotIn(TOKEN, stdout.getvalue() + stderr.getvalue())
        self.assertIn("[redacted]", stdout.getvalue())
        self.assertEqual(json.loads(stdout.getvalue())["token_source"], "GH_TOKEN")


if __name__ == "__main__":
    unittest.main()
