#!/usr/bin/env python3
"""Set up the repository settings the weekly release train needs.

Run it on the owner's machine, with the GitHub CLI signed in as an administrator of the
repository:

    status    read what is set, without changing anything
    settings  set AUTOMEXIA_RELEASE_TRAIN and limit the release-prepare environment
              to the default branch
    app       create the release bot GitHub App from a manifest, and store its private
              key as a secret of that environment and its client ID as a variable

GitHub has no API that creates an App, so `app` serves one page on 127.0.0.1 that sends
the manifest to GitHub, where a person presses the button. The private key goes from
GitHub's answer straight into `gh secret set` on standard input. It is never written to a
file or printed, and the App's client and webhook secrets are discarded. See
docs/RELEASE-TRAIN.md, "The release bot".
"""

from __future__ import annotations

import argparse
import hmac
import html
import json
import os
import re
import secrets
import sys
import threading
import urllib.parse
import webbrowser
from http import HTTPStatus
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from typing import Any, Callable

from github_state_audit import AuditError, resolve_repository
from repository_protection import GhResult, api, default_runner, error_text

Runner = Callable[[list[str], "str | None"], GhResult]

ENVIRONMENT = "release-prepare"
MODE_VARIABLE = "AUTOMEXIA_RELEASE_TRAIN"
CLIENT_ID_VARIABLE = "AUTOMEXIA_RELEASE_APP_CLIENT_ID"
KEY_SECRET = "AUTOMEXIA_RELEASE_APP_PRIVATE_KEY"
MODES = ("plan-only", "on", "off")
# What the train's two jobs ask for, and nothing more: no Workflows, Secrets or Actions.
PERMISSIONS = {
    "administration": "read",
    "contents": "write",
    "issues": "write",
    "metadata": "read",
    "pull_requests": "write",
}
CODE = re.compile(r"[A-Za-z0-9_.-]{8,128}")
SLUG = re.compile(r"[a-z0-9][a-z0-9-]{0,79}")
CLIENT_ID = re.compile(r"[A-Za-z0-9._-]{8,64}")
APP_NAME = re.compile(r"[A-Za-z0-9][A-Za-z0-9 _.-]{0,33}")
MIN_TIMEOUT, MAX_TIMEOUT, DEFAULT_TIMEOUT = 60, 3000, 900


class SetupError(RuntimeError):
    """A setting could not be read or changed. The message is safe to print."""


# ---------------------------------------------------------------------------------------
# Reading and changing the repository through the GitHub CLI
# ---------------------------------------------------------------------------------------


def _missing(result: GhResult, parsed: Any) -> bool:
    return result.returncode != 0 and "404" in f"{result.stderr} {error_text(result, parsed)}"


def _call(runner: Runner, endpoint: str, what: str, *, method: str = "GET", payload: Any | None = None,
          missing_ok: bool = False) -> Any:
    result, parsed = api(runner, endpoint, method=method, payload=payload)
    if missing_ok and _missing(result, parsed):
        return None
    if result.returncode != 0:
        raise SetupError(f"{what} failed: {error_text(result, parsed)}")
    return parsed


def _gh(runner: Runner, args: list[str], what: str, payload: str | None = None) -> None:
    result = runner(args, payload)
    if result.returncode != 0:
        detail = result.stderr.strip()[:300]
        if payload and payload.strip() in detail:
            detail = "the GitHub CLI reported an error"
        raise SetupError(f"{what} failed: {detail}")


def repository_facts(runner: Runner, repository: str) -> dict[str, str]:
    """The default branch and the kind of owner. Refuses a sign-in that cannot administer."""
    body = _call(runner, f"repos/{repository}", "reading the repository")
    if not isinstance(body, dict) or not (body.get("permissions") or {}).get("admin"):
        raise SetupError(
            f"the GitHub CLI is not signed in as an administrator of {repository}; "
            "run `gh auth login` with the owner's account")
    branch = body.get("default_branch")
    if not isinstance(branch, str) or not branch:
        raise SetupError("the repository has no default branch")
    owner = body.get("owner") or {}
    return {"default_branch": branch, "owner_type": str(owner.get("type", "User"))}


def get_variable(runner: Runner, repository: str, name: str) -> str | None:
    body = _call(runner, f"repos/{repository}/actions/variables/{name}", f"reading {name}", missing_ok=True)
    return str(body.get("value", "")) if isinstance(body, dict) else None


def set_variable(runner: Runner, repository: str, name: str, value: str) -> None:
    _gh(runner, ["variable", "set", name, "--repo", repository, "--body", value], f"setting {name}")


def get_environment(runner: Runner, repository: str) -> dict[str, Any] | None:
    body = _call(runner, f"repos/{repository}/environments/{ENVIRONMENT}", "reading the environment",
                 missing_ok=True)
    return body if isinstance(body, dict) else None


def branch_policies(runner: Runner, repository: str) -> list[str]:
    body = _call(runner, f"repos/{repository}/environments/{ENVIRONMENT}/deployment-branch-policies",
                 "reading the environment's branches")
    found = body.get("branch_policies", []) if isinstance(body, dict) else []
    return [f"{item.get('type', 'branch')} {item.get('name')}" for item in found if isinstance(item, dict)]


def secret_names(runner: Runner, repository: str) -> list[str]:
    body = _call(runner, f"repos/{repository}/environments/{ENVIRONMENT}/secrets",
                 "reading the environment's secret names", missing_ok=True)
    found = body.get("secrets", []) if isinstance(body, dict) else []
    return [str(item.get("name")) for item in found if isinstance(item, dict)]


def _kept_rules(environment: dict[str, Any]) -> dict[str, Any]:
    """The protection the environment already has, so that fixing its branches drops none of it."""
    kept: dict[str, Any] = {}
    for rule in environment.get("protection_rules") or []:
        if rule.get("type") == "wait_timer":
            kept["wait_timer"] = rule.get("wait_timer", 0)
        elif rule.get("type") == "required_reviewers":
            kept["prevent_self_review"] = bool(rule.get("prevent_self_review"))
            kept["reviewers"] = [
                {"type": item.get("type"), "id": (item.get("reviewer") or {}).get("id")}
                for item in rule.get("reviewers") or []
            ]
    return kept


def ensure_environment(runner: Runner, repository: str, branch: str) -> list[str]:
    """Create the environment, or limit it, so that only the default branch can use its secret."""
    actions = []
    environment = get_environment(runner, repository)
    policy = (environment or {}).get("deployment_branch_policy") or {}
    if environment is None or not policy.get("custom_branch_policies"):
        payload = _kept_rules(environment or {})
        payload["deployment_branch_policy"] = {"protected_branches": False, "custom_branch_policies": True}
        _call(runner, f"repos/{repository}/environments/{ENVIRONMENT}", "creating the environment",
              method="PUT", payload=payload)
        actions.append(f"{'created' if environment is None else 'limited'} the environment {ENVIRONMENT}")
    wanted = f"branch {branch}"
    allowed = branch_policies(runner, repository)
    others = [item for item in allowed if item != wanted]
    if others:
        raise SetupError(
            f"{ENVIRONMENT} also allows {', '.join(others)}; remove that under Settings, Environments, "
            "so that only the default branch can use the release bot's key")
    if wanted not in allowed:
        _call(runner, f"repos/{repository}/environments/{ENVIRONMENT}/deployment-branch-policies",
              "allowing the default branch", method="POST", payload={"name": branch, "type": "branch"})
        actions.append(f"allowed only {branch} to use {ENVIRONMENT}")
    return actions


def app_configured(runner: Runner, repository: str) -> bool:
    return bool(get_variable(runner, repository, CLIENT_ID_VARIABLE)) and KEY_SECRET in secret_names(
        runner, repository)


def status(runner: Runner, repository: str) -> list[str]:
    repository_facts(runner, repository)
    mode = get_variable(runner, repository, MODE_VARIABLE)
    client = get_variable(runner, repository, CLIENT_ID_VARIABLE)
    environment = get_environment(runner, repository)
    if environment is None:
        branches = "missing"
    elif not (environment.get("deployment_branch_policy") or {}).get("custom_branch_policies"):
        branches = "not limited to one branch"
    else:
        branches = "allows " + (", ".join(branch_policies(runner, repository)) or "no branch")
    key = environment is not None and KEY_SECRET in secret_names(runner, repository)
    return [
        f"{MODE_VARIABLE}: {mode if mode else 'not set (the train is off)'}",
        f"{CLIENT_ID_VARIABLE}: {'set' if client else 'not set'}",
        f"environment {ENVIRONMENT}: {branches}",
        f"secret {KEY_SECRET}: {'present' if key else 'missing'}",
    ]


def settings(runner: Runner, repository: str, train: str | None) -> list[str]:
    facts = repository_facts(runner, repository)
    actions = ensure_environment(runner, repository, facts["default_branch"])
    current = get_variable(runner, repository, MODE_VARIABLE)
    # Without --train a mode the owner chose is kept, so running this again never turns it down.
    target = train or current or "plan-only"
    if train == "on" and not app_configured(runner, repository):
        raise SetupError(
            "the release bot App is not set up, and with the train on its preparation job would fail; "
            "run the `app` command first")
    if target != current:
        set_variable(runner, repository, MODE_VARIABLE, target)
        actions.append(f"set {MODE_VARIABLE} to {target}")
    return actions or ["nothing to change"]


# ---------------------------------------------------------------------------------------
# Creating the release bot App from a manifest
# ---------------------------------------------------------------------------------------


def manifest(repository: str, name: str, redirect: str) -> dict[str, Any]:
    return {
        "name": name,
        "url": f"https://github.com/{repository}",
        "description": f"Opens the weekly release pull request of {repository}.",
        "redirect_url": redirect,
        "public": False,
        "default_events": [],
        "default_permissions": dict(PERMISSIONS),
    }


def default_name(repository: str) -> str:
    return f"{repository.split('/', 1)[1][:22]}-release-bot"


def creation_url(repository: str, owner_type: str, state: str) -> str:
    owner = repository.split("/", 1)[0]
    base = f"https://github.com/organizations/{owner}" if owner_type == "Organization" else "https://github.com"
    return f"{base}/settings/apps/new?{urllib.parse.urlencode({'state': state})}"


def start_page(action: str, document: dict[str, Any]) -> str:
    return (
        "<!doctype html><meta charset=\"utf-8\"><title>Create the release bot</title>"
        "<p>GitHub asks you to confirm the new App. Nothing is created until you press its button.</p>"
        f"<form method=\"post\" action=\"{html.escape(action, quote=True)}\">"
        f"<input type=\"hidden\" name=\"manifest\" value=\"{html.escape(json.dumps(document), quote=True)}\">"
        "<button type=\"submit\">Continue to GitHub</button></form>"
        "<script>document.forms[0].submit()</script>"
    )


def convert(runner: Runner, code: str) -> dict[str, str]:
    """Exchange the one-time code for the App. Refuses an App with other permissions."""
    body = _call(runner, f"app-manifests/{code}/conversions", "creating the App", method="POST")
    if not isinstance(body, dict):
        raise SetupError("GitHub did not describe the new App")
    slug, client, pem = body.get("slug"), body.get("client_id"), body.get("pem")
    if not (isinstance(slug, str) and SLUG.fullmatch(slug)):
        raise SetupError("GitHub returned an App name that cannot be used")
    if not (isinstance(client, str) and CLIENT_ID.fullmatch(client)):
        raise SetupError("GitHub returned no usable client ID")
    if not (isinstance(pem, str) and pem.startswith("-----BEGIN ") and "PRIVATE KEY-----" in pem):
        raise SetupError("GitHub returned no private key")
    if body.get("permissions") != PERMISSIONS:
        raise SetupError(
            f"the App {slug} does not have exactly the train's permissions; its key was not stored. "
            "Delete the App under Settings, Developer settings, GitHub Apps, and run this again")
    return {"slug": slug, "client_id": client, "pem": pem}


def store(runner: Runner, repository: str, app: dict[str, str]) -> None:
    _gh(runner, ["secret", "set", KEY_SECRET, "--env", ENVIRONMENT, "--repo", repository],
        "storing the private key", app["pem"])
    set_variable(runner, repository, CLIENT_ID_VARIABLE, app["client_id"])


class Creation:
    """One App creation: the local page GitHub sends the person back to."""

    def __init__(self, runner: Runner, repository: str, owner_type: str, name: str) -> None:
        self.runner, self.repository, self.owner_type, self.name = runner, repository, owner_type, name
        self.state = secrets.token_urlsafe(32)
        self.done = threading.Event()
        self.lock = threading.Lock()
        self.used = False
        self.slug: str | None = None
        self.error: str | None = None
        self.server = ThreadingHTTPServer(("127.0.0.1", 0), self._handler())
        self.server.daemon_threads = True
        self.port = self.server.server_address[1]
        self.address = f"http://127.0.0.1:{self.port}/"

    def claim(self) -> bool:
        """True for the first answer only: the code works once."""
        with self.lock:
            first, self.used = not self.used, True
        return first

    def finish(self, code: str) -> tuple[HTTPStatus, str]:
        try:
            app = convert(self.runner, code)
            try:
                store(self.runner, self.repository, app)
            except SetupError as error:
                raise SetupError(
                    f"{error}. The App {app['slug']} exists but its key is not stored; delete it under "
                    "Settings, Developer settings, GitHub Apps, and run this again") from error
            self.slug = app["slug"]
        except SetupError as error:
            self.error = str(error)
            return HTTPStatus.BAD_GATEWAY, f"<p>{html.escape(self.error)}</p>"
        install = f"https://github.com/apps/{self.slug}/installations/new"
        return HTTPStatus.OK, (
            "<p>The App was created and its key was stored.</p>"
            f"<p>Last step: <a href=\"{install}\">install it</a> and choose only "
            f"<b>{html.escape(self.repository)}</b>.</p>")

    def _handler(self) -> type[BaseHTTPRequestHandler]:
        creation = self

        class Handler(BaseHTTPRequestHandler):
            timeout = 10

            def log_message(self, *_: Any) -> None:
                """Requests carry the one-time code, so nothing is logged."""

            def send(self, status_code: HTTPStatus, page: str) -> None:
                data = page.encode("utf-8")
                self.send_response(status_code)
                self.send_header("Content-Type", "text/html; charset=utf-8")
                self.send_header("Content-Length", str(len(data)))
                self.send_header("Cache-Control", "no-store")
                self.send_header("Referrer-Policy", "no-referrer")
                self.end_headers()
                self.wfile.write(data)

            def do_GET(self) -> None:  # noqa: N802 - the name the server calls
                # Another site that resolves to this address must not reach the page.
                if self.headers.get("Host") not in (f"127.0.0.1:{creation.port}", f"localhost:{creation.port}"):
                    self.send(HTTPStatus.FORBIDDEN, "<p>Refused.</p>")
                    return
                url = urllib.parse.urlsplit(self.path)
                if url.path == "/":
                    redirect = f"{creation.address}callback"
                    self.send(HTTPStatus.OK, start_page(
                        creation_url(creation.repository, creation.owner_type, creation.state),
                        manifest(creation.repository, creation.name, redirect)))
                    return
                if url.path != "/callback":
                    self.send(HTTPStatus.NOT_FOUND, "<p>Nothing here.</p>")
                    return
                query = urllib.parse.parse_qs(url.query)
                state = query.get("state", [""])[0]
                code = query.get("code", [""])[0]
                if not hmac.compare_digest(state.encode(), creation.state.encode()) or not CODE.fullmatch(code):
                    self.send(HTTPStatus.BAD_REQUEST, "<p>This is not the answer this run is waiting for.</p>")
                    return
                if not creation.claim():
                    self.send(HTTPStatus.CONFLICT, "<p>This page was already used.</p>")
                    return
                # The waiting command stops the server, so it hears of the end after the page is sent.
                try:
                    self.send(*creation.finish(code))
                finally:
                    creation.done.set()

        return Handler


def create_app(runner: Runner, repository: str, name: str | None, timeout: float,
               open_page: Callable[[str], Any] = webbrowser.open, say: Callable[[str], None] = print,
               replace: bool = False) -> str | None:
    """Create and store the release bot App. Returns its slug, or None when one is already set up."""
    facts = repository_facts(runner, repository)
    ensure_environment(runner, repository, facts["default_branch"])
    if app_configured(runner, repository) and not replace:
        return None
    name = name or default_name(repository)
    if not APP_NAME.fullmatch(name):
        raise SetupError("an App name has at most 34 letters, digits, spaces, dots, dashes and underscores")
    creation = Creation(runner, repository, facts["owner_type"], name)
    thread = threading.Thread(target=creation.server.serve_forever, daemon=True)
    thread.start()
    try:
        say(f"Open {creation.address} and press the button GitHub shows.")
        open_page(creation.address)
        if not creation.done.wait(timeout):
            raise SetupError("nothing came back from GitHub in time; run the command again")
    finally:
        creation.server.shutdown()
        creation.server.server_close()
    if creation.error:
        raise SetupError(creation.error)
    return creation.slug


# ---------------------------------------------------------------------------------------
# Command line
# ---------------------------------------------------------------------------------------


def parser() -> argparse.ArgumentParser:
    result = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = result.add_subparsers(dest="command", required=True)
    for command in ("status", "settings", "app"):
        entry = commands.add_parser(command)
        entry.add_argument("--repo", help="OWNER/NAME; the origin of this checkout when left out")
    commands.choices["settings"].add_argument(
        "--train", choices=MODES, help="the train's mode; kept when set, plan-only when unset")
    app = commands.choices["app"]
    app.add_argument("--name", help="the App's name, unique across GitHub; <repository>-release-bot by default")
    app.add_argument("--replace", action="store_true", help="create a new App even when one is set up")
    app.add_argument("--no-browser", action="store_true", help="only print the address to open")
    app.add_argument("--timeout", type=int, default=DEFAULT_TIMEOUT, help="seconds to wait for GitHub")
    return result


def main(argv: list[str] | None = None, runner: Runner = default_runner) -> int:
    args = parser().parse_args(argv)
    try:
        repository = resolve_repository(args.repo, os.environ)
        if args.command == "status":
            print("\n".join(status(runner, repository)))
        elif args.command == "settings":
            print("\n".join(settings(runner, repository, args.train)))
        else:
            if not MIN_TIMEOUT <= args.timeout <= MAX_TIMEOUT:
                raise SetupError(f"--timeout must be from {MIN_TIMEOUT} to {MAX_TIMEOUT} seconds")
            open_page = (lambda _: None) if args.no_browser else webbrowser.open
            slug = create_app(runner, repository, args.name, args.timeout, open_page,
                              say=lambda text: print(text, flush=True), replace=args.replace)
            if slug is None:
                print("The release bot App is already set up. Use --replace to create a new one.")
            else:
                print(f"Created {slug}. Install it on this repository only:")
                print(f"  https://github.com/apps/{slug}/installations/new")
                print("Then check it:")
                print(f"  gh workflow run release-train.yml --repo {repository} -f mode=smoke")
    except (SetupError, AuditError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
