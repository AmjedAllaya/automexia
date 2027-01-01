"""The release train's owner setup: repository settings and the release bot App."""

from __future__ import annotations

import contextlib
import html
import io
import json
import re
import subprocess
import sys
import unittest
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path
from typing import Any

import release_train_setup as setup
from repository_protection import GhResult

REPOSITORY = "alice/terminal"
# Fictional values: nothing here is a key.
PEM = "-----BEGIN RSA PRIVATE KEY-----\nZmljdGlvbmFs\n-----END RSA PRIVATE KEY-----\n"
CODE = "fictional-code-1234"
OTHER_SECRETS = ("fictional-client-secret", "fictional-webhook-secret")
# No proxy from the environment: the page under test is on this machine.
BROWSER = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def conversion(**changes: Any) -> dict[str, Any]:
    body = {
        "id": 1, "slug": "terminal-release-bot", "client_id": "Iv1.fictional0000", "pem": PEM,
        "client_secret": OTHER_SECRETS[0], "webhook_secret": OTHER_SECRETS[1],
        "permissions": dict(setup.PERMISSIONS),
    }
    body.update(changes)
    return body


class FakeGh:
    """The parts of a repository the setup reads and writes, behind the gh command line."""

    def __init__(self, **state: Any) -> None:
        self.admin = True
        self.owner_type = "User"
        self.variables: dict[str, str] = {}
        self.environment: dict[str, Any] | None = None
        self.policies: list[dict[str, str]] = []
        self.secrets: dict[str, str] = {}
        self.conversion = conversion()
        self.fail_secret = False
        self.calls: list[tuple[list[str], str | None]] = []
        self.__dict__.update(state)

    def writes(self) -> list[str]:
        found = []
        for args, _ in self.calls:
            if args[0] != "api":
                found.append(" ".join(args[:3]))
            elif "--method" in args:
                found.append(f"{args[args.index('--method') + 1]} {args[-1]}")
        return found

    def __call__(self, args: list[str], payload: str | None = None) -> GhResult:
        self.calls.append((list(args), payload))
        if args[:2] == ["variable", "set"]:
            self.variables[args[2]] = args[args.index("--body") + 1]
            return GhResult(0, "", "")
        if args[:2] == ["secret", "set"]:
            if self.fail_secret:
                return GhResult(1, "", "gh: could not store the secret")
            assert args[args.index("--env") + 1] == setup.ENVIRONMENT and self.environment is not None
            self.secrets[args[2]] = payload or ""
            return GhResult(0, "", "")
        method = args[args.index("--method") + 1] if "--method" in args else "GET"
        return self.api(method, args[-1], json.loads(payload) if payload else None)

    def api(self, method: str, path: str, body: Any) -> GhResult:
        ok = lambda value: GhResult(0, json.dumps(value), "")  # noqa: E731
        missing = GhResult(1, json.dumps({"message": "Not Found"}), "gh: Not Found (HTTP 404)")
        root = f"repos/{REPOSITORY}"
        environment = f"{root}/environments/{setup.ENVIRONMENT}"
        if path == root:
            return ok({"default_branch": "main", "permissions": {"admin": self.admin},
                       "owner": {"type": self.owner_type}})
        if path.startswith(f"{root}/actions/variables/"):
            name = path.rsplit("/", 1)[1]
            return ok({"name": name, "value": self.variables[name]}) if name in self.variables else missing
        if path == environment and method == "PUT":
            self.environment = {"deployment_branch_policy": body["deployment_branch_policy"],
                                "protection_rules": (self.environment or {}).get("protection_rules", [])}
            self.environment_payload = body
            return ok(self.environment)
        if path == environment:
            return ok(self.environment) if self.environment is not None else missing
        if path == f"{environment}/deployment-branch-policies" and method == "POST":
            self.policies.append(dict(body))
            return ok(body)
        if path == f"{environment}/deployment-branch-policies":
            return ok({"branch_policies": self.policies})
        if path == f"{environment}/secrets":
            return ok({"secrets": [{"name": name} for name in self.secrets]}) if self.environment else missing
        if path == f"app-manifests/{CODE}/conversions" and method == "POST":
            return ok(self.conversion)
        return missing


def limited(**state: Any) -> FakeGh:
    return FakeGh(environment={"deployment_branch_policy": {"custom_branch_policies": True}},
                  policies=[{"name": "main", "type": "branch"}], **state)


def fetch(url: str, host: str | None = None) -> tuple[int, str]:
    request = urllib.request.Request(url, headers={"Host": host} if host else {})
    try:
        with BROWSER.open(request, timeout=10) as response:
            return response.status, response.read().decode("utf-8")
    except urllib.error.HTTPError as error:
        return error.code, error.read().decode("utf-8")


class Person:
    """A person at a browser: reads the start page, presses GitHub's button, comes back."""

    def __init__(self, answer: Any = None) -> None:
        self.answer = answer or (lambda person: person.come_back())
        self.address = self.action = self.page = ""
        self.manifest: dict[str, Any] = {}
        self.state = ""
        self.results: list[tuple[int, str]] = []

    def __call__(self, address: str) -> None:
        self.address = address
        _, self.page = fetch(address)
        self.action = html.unescape(re.search(r'action="([^"]*)"', self.page)[1])
        self.manifest = json.loads(html.unescape(re.search(r'name="manifest" value="([^"]*)"', self.page)[1]))
        self.state = urllib.parse.parse_qs(urllib.parse.urlsplit(self.action).query)["state"][0]
        self.answer(self)

    def come_back(self, state: str | None = None, code: str = CODE, host: str | None = None) -> tuple[int, str]:
        query = urllib.parse.urlencode({"code": code, "state": self.state if state is None else state})
        self.results.append(fetch(f"{self.address}callback?{query}", host))
        return self.results[-1]


def create(gh: FakeGh, person: Person, **options: Any) -> tuple[str | None, list[str]]:
    said: list[str] = []
    slug = setup.create_app(gh, REPOSITORY, None, options.pop("timeout", 30), person, said.append, **options)
    return slug, said


class SettingsTests(unittest.TestCase):
    def test_status_reads_and_changes_nothing(self) -> None:
        gh = FakeGh()
        self.assertEqual(setup.status(gh, REPOSITORY), [
            "AUTOMEXIA_RELEASE_TRAIN: not set (the train is off)",
            "AUTOMEXIA_RELEASE_APP_CLIENT_ID: not set",
            "environment release-prepare: missing",
            "secret AUTOMEXIA_RELEASE_APP_PRIVATE_KEY: missing",
        ])
        self.assertEqual(gh.writes(), [])

    def test_settings_start_report_only_and_allow_only_the_default_branch(self) -> None:
        gh = FakeGh()
        actions = setup.settings(gh, REPOSITORY, None)
        self.assertEqual(gh.variables, {"AUTOMEXIA_RELEASE_TRAIN": "plan-only"})
        self.assertEqual(gh.environment["deployment_branch_policy"],
                         {"protected_branches": False, "custom_branch_policies": True})
        self.assertEqual(gh.policies, [{"name": "main", "type": "branch"}])
        self.assertEqual(len(actions), 3)
        self.assertIn("allows branch main", setup.status(gh, REPOSITORY)[2])

    def test_running_it_again_changes_nothing(self) -> None:
        gh = limited(variables={"AUTOMEXIA_RELEASE_TRAIN": "plan-only"})
        self.assertEqual(setup.settings(gh, REPOSITORY, None), ["nothing to change"])
        self.assertEqual(gh.writes(), [])

    def test_a_chosen_mode_is_kept_and_an_asked_mode_is_set(self) -> None:
        gh = limited(variables={"AUTOMEXIA_RELEASE_TRAIN": "off"})
        setup.settings(gh, REPOSITORY, None)
        self.assertEqual(gh.variables["AUTOMEXIA_RELEASE_TRAIN"], "off")
        setup.settings(gh, REPOSITORY, "plan-only")
        self.assertEqual(gh.variables["AUTOMEXIA_RELEASE_TRAIN"], "plan-only")

    def test_the_train_is_turned_on_only_with_the_app_set_up(self) -> None:
        for variables, secrets in (({}, {}), ({"AUTOMEXIA_RELEASE_APP_CLIENT_ID": "Iv1.x"}, {}),
                                   ({}, {"AUTOMEXIA_RELEASE_APP_PRIVATE_KEY": PEM})):
            with self.subTest(variables=variables, secrets=list(secrets)):
                gh = limited(variables=dict(variables), secrets=dict(secrets))
                with self.assertRaisesRegex(setup.SetupError, "run the `app` command first"):
                    setup.settings(gh, REPOSITORY, "on")
                self.assertNotIn("AUTOMEXIA_RELEASE_TRAIN", gh.variables)
        gh = limited(variables={"AUTOMEXIA_RELEASE_APP_CLIENT_ID": "Iv1.x"},
                     secrets={"AUTOMEXIA_RELEASE_APP_PRIVATE_KEY": PEM})
        setup.settings(gh, REPOSITORY, "on")
        self.assertEqual(gh.variables["AUTOMEXIA_RELEASE_TRAIN"], "on")

    def test_limiting_an_environment_keeps_its_other_protection(self) -> None:
        rules = [{"type": "wait_timer", "wait_timer": 5},
                 {"type": "required_reviewers", "prevent_self_review": True,
                  "reviewers": [{"type": "User", "reviewer": {"id": 7}}]}]
        gh = FakeGh(environment={"deployment_branch_policy": None, "protection_rules": rules})
        setup.settings(gh, REPOSITORY, None)
        self.assertEqual(gh.environment_payload, {
            "wait_timer": 5, "prevent_self_review": True, "reviewers": [{"type": "User", "id": 7}],
            "deployment_branch_policy": {"protected_branches": False, "custom_branch_policies": True}})

    def test_another_allowed_branch_is_reported_and_left_in_place(self) -> None:
        gh = limited()
        gh.policies.append({"name": "release/*", "type": "branch"})
        with self.assertRaisesRegex(setup.SetupError, r"also allows branch release/\*"):
            setup.settings(gh, REPOSITORY, None)
        self.assertEqual(len(gh.policies), 2)
        self.assertEqual(gh.writes(), [])

    def test_a_sign_in_that_cannot_administer_is_refused(self) -> None:
        gh = FakeGh(admin=False)
        for action in (lambda: setup.status(gh, REPOSITORY), lambda: setup.settings(gh, REPOSITORY, None),
                       lambda: create(gh, Person())):
            with self.assertRaisesRegex(setup.SetupError, "gh auth login"):
                action()
        self.assertEqual(gh.writes(), [])


class AppTests(unittest.TestCase):
    def test_the_key_goes_only_into_the_environment_secret(self) -> None:
        gh, person = FakeGh(), Person()
        output = io.StringIO()
        with contextlib.redirect_stdout(output), contextlib.redirect_stderr(output):
            slug, said = create(gh, person)
        self.assertEqual(slug, "terminal-release-bot")
        self.assertEqual(gh.secrets, {"AUTOMEXIA_RELEASE_APP_PRIVATE_KEY": PEM})
        self.assertEqual(gh.variables, {"AUTOMEXIA_RELEASE_APP_CLIENT_ID": "Iv1.fictional0000"})
        arguments = " ".join(" ".join(args) for args, _ in gh.calls)
        shown = " ".join([output.getvalue(), *said, *(page for _, page in person.results), person.page])
        for secret in ("ZmljdGlvbmFs", *OTHER_SECRETS):
            self.assertNotIn(secret, arguments + shown)
        self.assertEqual([payload for _, payload in gh.calls if payload and "PRIVATE KEY" in payload], [PEM])
        status, page = person.results[0]
        self.assertEqual(status, 200)
        self.assertIn("https://github.com/apps/terminal-release-bot/installations/new", page)

    def test_the_manifest_asks_for_the_trains_permissions_and_no_webhook(self) -> None:
        person = Person()
        create(FakeGh(), person)
        self.assertEqual(person.manifest["default_permissions"], {
            "administration": "read", "contents": "write", "issues": "write", "metadata": "read",
            "pull_requests": "write"})
        self.assertFalse(person.manifest["public"])
        self.assertEqual(person.manifest["default_events"], [])
        self.assertNotIn("hook_attributes", person.manifest)
        self.assertEqual(person.manifest["name"], "terminal-release-bot")
        self.assertEqual(person.manifest["redirect_url"], f"{person.address}callback")
        self.assertTrue(person.address.startswith("http://127.0.0.1:"))
        self.assertTrue(person.action.startswith("https://github.com/settings/apps/new?state="))

    def test_an_organization_creates_the_app_under_itself(self) -> None:
        person = Person()
        create(FakeGh(owner_type="Organization"), person)
        self.assertTrue(person.action.startswith(
            "https://github.com/organizations/alice/settings/apps/new?state="))

    def test_a_wrong_state_code_or_host_is_refused_and_the_real_answer_still_works(self) -> None:
        def answer(person: Person) -> None:
            self.assertEqual(person.come_back(state="guessed")[0], 400)
            self.assertEqual(person.come_back(code="../../x")[0], 400)
            self.assertEqual(person.come_back(host="attacker.example.invalid")[0], 403)
            self.assertEqual(fetch(f"{person.address}other")[0], 404)
            self.assertEqual(person.come_back()[0], 200)
            self.assertEqual(person.come_back()[0], 409)

        gh = FakeGh()
        create(gh, Person(answer))
        self.assertEqual(sum(args[-1].startswith("app-manifests/") for args, _ in gh.calls), 1)

    def test_an_app_with_other_permissions_is_not_stored(self) -> None:
        for permissions in ({**setup.PERMISSIONS, "workflows": "write"},
                            {**setup.PERMISSIONS, "administration": "write"}, {}):
            with self.subTest(permissions=permissions):
                gh = FakeGh(conversion=conversion(permissions=permissions))
                with self.assertRaisesRegex(setup.SetupError, "exactly the train's permissions"):
                    create(gh, Person())
                self.assertEqual((gh.secrets, gh.variables), ({}, {}))

    def test_an_answer_without_a_key_or_names_is_refused(self) -> None:
        for change in ({"pem": "nothing"}, {"pem": None}, {"client_id": "a b"}, {"slug": "../x"}):
            with self.subTest(change=change):
                gh = FakeGh(conversion=conversion(**change))
                with self.assertRaises(setup.SetupError):
                    create(gh, Person())
                self.assertEqual(gh.secrets, {})

    def test_a_key_that_cannot_be_stored_says_to_delete_the_app(self) -> None:
        gh = FakeGh(fail_secret=True)
        person = Person()
        with self.assertRaisesRegex(setup.SetupError, "exists but its key is not stored; delete it"):
            create(gh, person)
        self.assertEqual(person.results[0][0], 502)
        self.assertNotIn("ZmljdGlvbmFs", person.results[0][1])
        self.assertNotIn("AUTOMEXIA_RELEASE_APP_CLIENT_ID", gh.variables)

    def test_waiting_ends(self) -> None:
        with self.assertRaisesRegex(setup.SetupError, "nothing came back"):
            create(FakeGh(), Person(lambda person: None), timeout=0.2)

    def test_an_app_that_is_set_up_is_replaced_only_on_request(self) -> None:
        state = {"variables": {"AUTOMEXIA_RELEASE_APP_CLIENT_ID": "Iv1.old"},
                 "secrets": {"AUTOMEXIA_RELEASE_APP_PRIVATE_KEY": "old"}}
        person = Person()
        gh = limited(**{name: dict(value) for name, value in state.items()})
        self.assertEqual(create(gh, person), (None, []))
        self.assertEqual(person.address, "")
        slug, _ = create(gh, person, replace=True)
        self.assertEqual((slug, gh.variables["AUTOMEXIA_RELEASE_APP_CLIENT_ID"]),
                         ("terminal-release-bot", "Iv1.fictional0000"))

    def test_a_name_github_cannot_take_is_refused(self) -> None:
        for name in ("", "x" * 35, "<script>"):
            with self.subTest(name=name), self.assertRaisesRegex(setup.SetupError, "at most 34"):
                setup.create_app(FakeGh(), REPOSITORY, name or "-", 1, lambda _: None, lambda _: None)


class CommandTests(unittest.TestCase):
    def run_main(self, gh: FakeGh, *argv: str) -> tuple[int, str]:
        output = io.StringIO()
        with contextlib.redirect_stdout(output), contextlib.redirect_stderr(output):
            code = setup.main(list(argv), gh)
        return code, output.getvalue()

    def test_errors_are_printed_and_fail(self) -> None:
        code, text = self.run_main(FakeGh(admin=False), "status", "--repo", REPOSITORY)
        self.assertEqual(code, 1)
        self.assertIn("error: the GitHub CLI is not signed in as an administrator", text)
        self.assertEqual(self.run_main(FakeGh(), "status", "--repo", "not a repository")[0], 1)
        self.assertEqual(self.run_main(FakeGh(), "app", "--repo", REPOSITORY, "--timeout", "5")[0], 1)

    def test_settings_report_what_they_did(self) -> None:
        code, text = self.run_main(FakeGh(), "settings", "--repo", REPOSITORY)
        self.assertEqual(code, 0)
        self.assertIn("set AUTOMEXIA_RELEASE_TRAIN to plan-only", text)

    def test_the_workflow_uses_the_names_the_setup_writes(self) -> None:
        root = Path(__file__).resolve().parents[2]
        train = (root / ".github/workflows/release-train.yml").read_text(encoding="utf-8")
        for expected in (f"environment: {setup.ENVIRONMENT}", f"vars.{setup.CLIENT_ID_VARIABLE}",
                         f"secrets.{setup.KEY_SECRET}", f"vars.{setup.MODE_VARIABLE}"):
            self.assertIn(expected, train)
        asked = set(re.findall(r"permission-([a-z-]+): (read|write)", train))
        for name, level in asked:
            self.assertEqual(setup.PERMISSIONS[name.replace("-", "_")], level)


class StandardLibraryOnly(unittest.TestCase):
    def test_the_tool_needs_no_installed_package(self) -> None:
        # The owner runs it with whatever Python they have. -S leaves out
        # site-packages, so any third-party import fails here.
        code = (
            "import sys; sys.path.insert(0, sys.argv[1]); "
            "import release_train_setup; release_train_setup.main(['app', '--help'])"
        )
        result = subprocess.run(
            [sys.executable, "-I", "-S", "-c", code, str(Path(__file__).resolve().parent)],
            capture_output=True, text=True, timeout=60, check=False,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("--timeout", result.stdout)


if __name__ == "__main__":
    unittest.main()
