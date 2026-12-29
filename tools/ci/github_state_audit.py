#!/usr/bin/env python3
"""Read-only audit of a GitHub repository's real settings.

The audit answers "what is actually configured on GitHub" for the repository,
its protection, Actions, environments, security features and people. It sends
HTTP GET requests only, uses the Python standard library only, and prints
setting names and states. It never prints a token, a secret value or a
variable value: GitHub never returns secret values, and variable values are
discarded as soon as they arrive.

The token comes from GH_TOKEN or GITHUB_TOKEN, or from the GitHub CLI
(`gh auth token`) when it is installed. A setting the token may not read is
reported as not readable, never guessed. Exit codes: 0 when every setting was
read, 2 when some settings were not readable with this token, 1 on an error.
"""

from __future__ import annotations

import argparse
import base64
import datetime as dt
import fnmatch
import json
import os
from pathlib import Path
import re
import shutil
import ssl
import subprocess
import sys
from typing import Any, Callable, Mapping, NamedTuple, Protocol
import urllib.error
import urllib.parse
import urllib.request


ROOT = Path(__file__).resolve().parents[2]
REPORT_SCHEMA = 1
API_VERSION = "2026-03-10"
DEFAULT_API_URL = "https://api.github.com"
USER_AGENT = "automexia-github-state-audit"
CERTIFICATE_HINT = (
    "this Python cannot verify GitHub's TLS certificate, usually because it has no root "
    "certificates installed or a proxy re-signs HTTPS traffic. Certificate checking stays on. "
    "Point SSL_CERT_FILE at a CA bundle file (one that ships with Git, with the certifi "
    "package, or with your proxy) or install this Python's root certificates, then run the "
    "audit again. Never turn certificate checking off to get past this"
)
MAX_RESPONSE_BYTES = 2 * 1024 * 1024
# Page sizes that divide one another, so a large page splits into smaller ones exactly.
SMALLER_PAGE = {100: 50, 50: 25, 25: 5, 5: 1}
MAX_RECORDING_BYTES = 4 * 1024 * 1024
MAX_CODEOWNERS_BYTES = 128 * 1024
REQUEST_TIMEOUT_SECONDS = 30
GH_CLI_TIMEOUT_SECONDS = 20
GIT_TIMEOUT_SECONDS = 10
MAX_PAGES = 10
MAX_RULESETS = 50
MAX_ENVIRONMENTS = 50
MAX_REDIRECTS = 3
MAX_TEXT_CHARS = 300
MAX_NAMES_SHOWN = 40
REDIRECT_STATUSES = frozenset({301, 302, 303, 307, 308})
REPOSITORY_NAME = re.compile(
    r"[A-Za-z0-9](?:[A-Za-z0-9-]{0,38})/[A-Za-z0-9_.-]{1,100}\Z"
)
TOKEN_SHAPE = re.compile(r"[\x21-\x7e]{1,4096}\Z")
REMOTE_URL_PATTERNS = (
    # https://host/owner/name(.git), ssh://git@host/owner/name.git, git://...
    re.compile(
        r"(?:https?|ssh|git)://(?:[^@/]+@)?[^/]+/(?P<owner>[^/]+)/(?P<name>[^/]+?)"
        r"(?:\.git)?/?\Z"
    ),
    # git@host:owner/name(.git)
    re.compile(r"(?:[^@/:]+@)?[^/:]+:(?P<owner>[^/]+)/(?P<name>[^/]+?)(?:\.git)?/?\Z"),
)
CODEOWNERS_PATHS = (".github/CODEOWNERS", "CODEOWNERS", "docs/CODEOWNERS")
SAMPLE_RELEASE_TAG = "refs/tags/v1.2.3"
EXIT_COMPLETE = 0
EXIT_ERROR = 1
EXIT_INCOMPLETE = 2
READ = "read"
UNREADABLE = "unreadable"
TOKEN_HELP = (
    "No GitHub token found. Set GH_TOKEN or GITHUB_TOKEN, or sign in with the "
    "GitHub CLI (gh auth login) so that `gh auth token` works. The GitHub CLI "
    "token of a repository administrator reads every setting. A fine-grained "
    "token limited to this one repository, with read-only access and a short "
    "expiry, also works; settings it may not read are reported as not readable."
)


class AuditError(RuntimeError):
    """A failure that stops the audit. Its message is safe to print."""


class ResponseTooLarge(AuditError):
    """A reply over the byte limit. A list can still be read in smaller pages."""


class Response(NamedTuple):
    status: int
    body: Any
    message: str


class Row(NamedTuple):
    section: str
    setting: str
    state: str
    status: str
    source: str


class Transport(Protocol):
    def get(self, path: str) -> Response:
        """Return the response to a GET request for an API path."""


def clean(value: Any, limit: int = MAX_TEXT_CHARS) -> str:
    """Return API-supplied text as one bounded, printable line."""
    text = "".join(ch if ch.isprintable() else " " for ch in str(value))
    text = " ".join(text.split())
    if len(text) > limit:
        text = text[: limit - 3].rstrip() + "..."
    return text


def whole_page(fetch: Callable[[int, int], Any], page: int, size: int) -> Any:
    """Page `page` of a list read `size` items at a time.

    Items are large and uneven, so a page can pass the byte limit while each item does not.
    Such a page is asked for again as smaller pages that cover the same items.
    """
    try:
        return fetch(page, size)
    except ResponseTooLarge:
        smaller = SMALLER_PAGE.get(size)
        if smaller is None:
            raise
    parts = size // smaller
    items: list[Any] = []
    for part in range((page - 1) * parts + 1, page * parts + 1):
        batch = whole_page(fetch, part, smaller)
        items.extend(batch)
        if len(batch) < smaller:
            break
    return items


def names_list(names: list[str]) -> str:
    """Render a sorted, bounded list of names with its count."""
    unique = sorted({clean(name, 100) for name in names if str(name).strip()})
    if not unique:
        return "none"
    shown = unique[:MAX_NAMES_SHOWN]
    suffix = f", and {len(unique) - len(shown)} more" if len(unique) > len(shown) else ""
    return f"{len(unique)}: " + ", ".join(shown) + suffix


def plural(count: int, noun: str) -> str:
    return f"{count} {noun}" + ("" if count == 1 else "s")


def _decode_json(raw: bytes, strict: bool) -> Any:
    if len(raw) > MAX_RESPONSE_BYTES:
        raise ResponseTooLarge(f"a GitHub API response exceeded {MAX_RESPONSE_BYTES} bytes")
    if not raw.strip():
        return None
    try:
        return json.loads(raw.decode("utf-8"))
    except (UnicodeDecodeError, ValueError):
        if strict:
            raise AuditError("GitHub returned a response that is not JSON") from None
        return None


def response_message(body: Any) -> str:
    if isinstance(body, dict) and isinstance(body.get("message"), str):
        return clean(body["message"], 200)
    return ""


class _RefuseRedirects(urllib.request.HTTPRedirectHandler):
    """Surface every redirect so HttpTransport can decide whether to follow it."""

    def redirect_request(self, req, fp, code, msg, headers, newurl):  # noqa: D401
        return None


class HttpTransport:
    """GET-only HTTPS client for the GitHub REST API.

    Redirects are followed only within the API origin, so the token is never
    sent to another host. Proxy settings come from the environment through
    urllib's default proxy handler.
    """

    def __init__(
        self,
        api_url: str,
        token: str,
        opener: Any | None = None,
        timeout: float = REQUEST_TIMEOUT_SECONDS,
    ) -> None:
        parts = urllib.parse.urlsplit(api_url)
        if parts.scheme != "https" or not parts.hostname or parts.query or parts.fragment:
            raise AuditError("the GitHub API URL must be a plain https:// URL")
        if TOKEN_SHAPE.fullmatch(token) is None:
            raise AuditError("the GitHub token contains spaces or control characters")
        self._base = api_url.rstrip("/")
        self._origin = (parts.scheme, parts.netloc.casefold())
        self._token = token
        self._opener = opener or urllib.request.build_opener(_RefuseRedirects)
        self._timeout = timeout

    def _request(self, url: str) -> urllib.request.Request:
        request = urllib.request.Request(
            url,
            method="GET",
            headers={
                "Accept": "application/vnd.github+json",
                "User-Agent": USER_AGENT,
                "X-GitHub-Api-Version": API_VERSION,
            },
        )
        # An unredirected header is never copied onto a redirected request.
        request.add_unredirected_header("Authorization", "Bearer " + self._token)
        return request

    def get(self, path: str) -> Response:
        if not path.startswith("/"):
            raise AuditError("internal error: API paths must start with '/'")
        url = self._base + path
        for _ in range(MAX_REDIRECTS + 1):
            try:
                with self._opener.open(self._request(url), timeout=self._timeout) as reply:
                    status = int(getattr(reply, "status", 200))
                    return Response(status, _decode_json(reply.read(MAX_RESPONSE_BYTES + 1), True), "")
            except urllib.error.HTTPError as error:
                if error.code in REDIRECT_STATUSES:
                    location = error.headers.get("Location", "") if error.headers else ""
                    target = urllib.parse.urljoin(url, location)
                    target_parts = urllib.parse.urlsplit(target)
                    if (target_parts.scheme, target_parts.netloc.casefold()) != self._origin:
                        raise AuditError(
                            "GitHub redirected the request to another host; the audit "
                            "does not send the token there"
                        ) from None
                    url = target
                    continue
                try:
                    raw = error.read(MAX_RESPONSE_BYTES + 1)
                except OSError:
                    raw = b""
                body = _decode_json(raw, False) if len(raw) <= MAX_RESPONSE_BYTES else None
                return Response(error.code, body, response_message(body))
            except (urllib.error.URLError, TimeoutError, OSError) as error:
                reason = getattr(error, "reason", error)
                if isinstance(error, ssl.SSLCertVerificationError) or isinstance(
                    reason, ssl.SSLCertVerificationError
                ):
                    raise AuditError(f"could not reach the GitHub API: {CERTIFICATE_HINT}") from None
                raise AuditError(f"could not reach the GitHub API: {clean(reason, 200)}") from None
        raise AuditError(f"GitHub redirected more than {MAX_REDIRECTS} times")


class ReplayTransport:
    """Serve recorded responses, for tests and for re-rendering a recording."""

    def __init__(self, recording: Mapping[str, Any]) -> None:
        responses = recording.get("responses")
        if not isinstance(responses, dict):
            raise AuditError("a recording needs a 'responses' object")
        self._responses: dict[str, Response] = {}
        for path, entry in responses.items():
            if (
                not isinstance(path, str)
                or not path.startswith("/")
                or not isinstance(entry, dict)
                or not isinstance(entry.get("status"), int)
            ):
                raise AuditError(f"malformed recorded response for {clean(path, 120)}")
            body = entry.get("body")
            self._responses[path] = Response(entry["status"], body, response_message(body))
        self.requests: list[str] = []
        self.missing: list[str] = []

    def get(self, path: str) -> Response:
        self.requests.append(path)
        response = self._responses.get(path)
        if response is None:
            self.missing.append(path)
            return Response(404, {"message": "Not Found"}, "Not Found")
        return response

    @property
    def unused(self) -> list[str]:
        return sorted(set(self._responses) - set(self.requests))


def _reject_duplicate_keys(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
    result: dict[str, Any] = {}
    for key, value in pairs:
        if key in result:
            raise AuditError(f"duplicate key in recording: {clean(key, 80)}")
        result[key] = value
    return result


def load_recording(path: Path) -> dict[str, Any]:
    try:
        with path.open("rb") as handle:
            raw = handle.read(MAX_RECORDING_BYTES + 1)
    except OSError as error:
        raise AuditError(f"could not read the recording: {clean(error, 200)}") from None
    if len(raw) > MAX_RECORDING_BYTES:
        raise AuditError(f"the recording exceeds {MAX_RECORDING_BYTES} bytes")
    try:
        value = json.loads(raw.decode("utf-8"), object_pairs_hook=_reject_duplicate_keys)
    except (UnicodeDecodeError, ValueError) as error:
        raise AuditError(f"the recording is not valid JSON: {clean(error, 200)}") from None
    if not isinstance(value, dict):
        raise AuditError("a recording must be a JSON object")
    return value


def _gh_hostname(api_url: str) -> str:
    host = (urllib.parse.urlsplit(api_url).hostname or "").casefold()
    return "github.com" if host in {"api.github.com", ""} else host


def resolve_token(
    environ: Mapping[str, str],
    api_url: str = DEFAULT_API_URL,
    which: Callable[[str], str | None] = shutil.which,
    run: Callable[..., Any] = subprocess.run,
) -> tuple[str, str]:
    """Return (token, where it came from). The token itself is never printed."""
    for name in ("GH_TOKEN", "GITHUB_TOKEN"):
        value = environ.get(name, "").strip()
        if value:
            if TOKEN_SHAPE.fullmatch(value) is None:
                raise AuditError(f"{name} contains spaces or control characters")
            return value, name
    gh = which("gh")
    if gh:
        try:
            completed = run(
                [gh, "auth", "token", "--hostname", _gh_hostname(api_url)],
                capture_output=True,
                text=True,
                timeout=GH_CLI_TIMEOUT_SECONDS,
                check=False,
            )
        except (OSError, subprocess.SubprocessError):
            completed = None
        token = (getattr(completed, "stdout", "") or "").strip()
        if completed is not None and completed.returncode == 0 and token:
            if TOKEN_SHAPE.fullmatch(token) is None:
                raise AuditError("the GitHub CLI returned a token with unexpected characters")
            return token, "the GitHub CLI (gh auth token)"
    raise AuditError(TOKEN_HELP)


def parse_remote_url(url: str) -> str | None:
    text = url.strip()
    for pattern in REMOTE_URL_PATTERNS:
        match = pattern.fullmatch(text)
        if match:
            candidate = f"{match.group('owner')}/{match.group('name')}"
            if REPOSITORY_NAME.fullmatch(candidate):
                return candidate
    return None


def git_origin_url(
    root: Path = ROOT,
    which: Callable[[str], str | None] = shutil.which,
    run: Callable[..., Any] = subprocess.run,
) -> str | None:
    git = which("git")
    if not git:
        return None
    try:
        completed = run(
            [git, "-C", str(root), "remote", "get-url", "origin"],
            capture_output=True,
            text=True,
            timeout=GIT_TIMEOUT_SECONDS,
            check=False,
        )
    except (OSError, subprocess.SubprocessError):
        return None
    if completed.returncode != 0:
        return None
    return (completed.stdout or "").strip() or None


def resolve_repository(
    argument: str | None,
    environ: Mapping[str, str],
    origin_reader: Callable[[], str | None] = git_origin_url,
) -> str:
    if argument:
        if REPOSITORY_NAME.fullmatch(argument) is None:
            raise AuditError("--repo must look like OWNER/NAME")
        return argument
    from_environment = environ.get("GITHUB_REPOSITORY", "").strip()
    if from_environment:
        if REPOSITORY_NAME.fullmatch(from_environment) is None:
            raise AuditError("GITHUB_REPOSITORY must look like OWNER/NAME")
        return from_environment
    origin = origin_reader()
    parsed = parse_remote_url(origin) if origin else None
    if parsed:
        return parsed
    raise AuditError(
        "could not tell which repository to audit; pass --repo OWNER/NAME "
        "(the checkout has no readable 'origin' remote)"
    )


def _enabled(value: Any) -> str | None:
    if value is True:
        return "enabled"
    if value is False:
        return "disabled"
    return None


def _status_of(security: Any, key: str) -> str | None:
    if not isinstance(security, dict):
        return None
    entry = security.get(key)
    if isinstance(entry, dict) and isinstance(entry.get("status"), str):
        return clean(entry["status"], 40)
    return None


def _ref_patterns(detail: dict[str, Any]) -> tuple[list[str], list[str]]:
    conditions = detail.get("conditions")
    ref_name = conditions.get("ref_name") if isinstance(conditions, dict) else None
    if not isinstance(ref_name, dict):
        return [], []
    include = [str(item) for item in ref_name.get("include", []) if isinstance(item, str)]
    exclude = [str(item) for item in ref_name.get("exclude", []) if isinstance(item, str)]
    return include, exclude


def _pattern_matches(pattern: str, ref: str) -> bool:
    if pattern == "~ALL":
        return True
    return fnmatch.fnmatchcase(ref, pattern)


def covers_release_tags(detail: dict[str, Any]) -> bool:
    """Whether a tag ruleset applies to tags shaped like v1.2.3."""
    if detail.get("target") != "tag":
        return False
    include, exclude = _ref_patterns(detail)
    return any(_pattern_matches(p, SAMPLE_RELEASE_TAG) for p in include) and not any(
        _pattern_matches(p, SAMPLE_RELEASE_TAG) for p in exclude
    )


def parse_codeowners(text: str) -> tuple[bool, list[str]]:
    """Return (has a repository-wide '*' rule, owners named in the file)."""
    fallback = False
    owners: list[str] = []
    for raw in text.splitlines():
        line = raw.split("#", 1)[0].strip()
        if not line:
            continue
        fields = line.split()
        if fields[0] == "*" and len(fields) > 1:
            fallback = True
        for owner in fields[1:]:
            if owner not in owners:
                owners.append(owner)
    return fallback, owners


class Auditor:
    """Collect read-only rows describing a repository's GitHub configuration."""

    def __init__(self, transport: Transport, repository: str) -> None:
        self._transport = transport
        self.requested = repository
        self.repository = repository
        self.rows: list[Row] = []

    # -- request helpers -------------------------------------------------

    def _path(self, suffix: str) -> str:
        return f"/repos/{self.repository}{suffix}"

    def get(self, suffix: str) -> Response:
        response = self._transport.get(self._path(suffix))
        lowered = response.message.casefold()
        if response.status == 401:
            raise AuditError(
                "GitHub rejected the token (HTTP 401); sign in again or create a new token"
            )
        if response.status == 429 or (response.status == 403 and "rate limit" in lowered):
            raise AuditError("GitHub's API rate limit was reached; run the audit again later")
        return response

    def get_list(
        self, suffix: str, key: str | None = None, per_page: int = 100
    ) -> tuple[list[Any] | None, Response, bool]:
        """Fetch a paginated list. Returns (items or None, last response, truncated)."""
        separator = "&" if "?" in suffix else "?"
        items: list[Any] = []
        response = Response(0, None, "")
        for page in range(1, MAX_PAGES + 1):
            response = self.get(f"{suffix}{separator}per_page={per_page}&page={page}")
            if response.status != 200:
                return None, response, False
            body = response.body
            batch = body.get(key) if key and isinstance(body, dict) else body
            if not isinstance(batch, list):
                return None, Response(response.status, None, "unexpected response shape"), False
            items.extend(batch)
            if len(batch) < per_page:
                return items, response, False
        return items, response, True

    def source(self, suffix: str) -> str:
        return "GET " + self._path(suffix).split("?", 1)[0]

    def add(self, section: str, setting: str, state: str, suffix: str) -> None:
        self.rows.append(Row(section, setting, clean(state), READ, self.source(suffix)))

    def unreadable(
        self, section: str, setting: str, suffix: str, response: Response | None = None, why: str = ""
    ) -> None:
        if not why and response is not None:
            why = f"HTTP {response.status}"
            if response.message:
                why += f": {response.message}"
        state = "not readable with this token" + (f" ({why})" if why else "")
        self.rows.append(Row(section, setting, clean(state), UNREADABLE, self.source(suffix)))

    # -- sections --------------------------------------------------------

    def audit_repository(self) -> dict[str, Any]:
        section = "Repository"
        response = self.get("")
        if response.status == 404:
            raise AuditError(
                f"repository {self.requested} was not found, or this token cannot see it"
            )
        if response.status != 200 or not isinstance(response.body, dict):
            raise AuditError(f"could not read repository {self.requested} (HTTP {response.status})")
        body = response.body
        actual = body.get("full_name")
        if not isinstance(actual, str) or REPOSITORY_NAME.fullmatch(actual) is None:
            raise AuditError("GitHub returned a repository without a valid full name")
        name_state = actual
        if actual.casefold() != self.requested.casefold():
            name_state += f" (requested as {self.requested}; the repository was renamed or moved)"
        self.add(section, "Name", name_state, "")
        self.repository = actual

        visibility = body.get("visibility")
        if not isinstance(visibility, str):
            visibility = "private" if body.get("private") else "public"
        self.add(section, "Visibility", visibility, "")
        default_branch = body.get("default_branch")
        self.add(section, "Default branch", str(default_branch or "unknown"), "")

        merge_keys = (
            ("merge commit", "allow_merge_commit"),
            ("squash", "allow_squash_merge"),
            ("rebase", "allow_rebase_merge"),
        )
        if all(isinstance(body.get(key), bool) for _, key in merge_keys):
            allowed = [label for label, key in merge_keys if body.get(key)]
            self.add(section, "Merge methods allowed", ", ".join(allowed) or "none", "")
        else:
            self.unreadable(section, "Merge methods allowed", "", why="omitted from GitHub's answer")
        for setting, key, on, off in (
            ("Auto-merge", "allow_auto_merge", "allowed", "not allowed"),
            ("Delete head branches after merge", "delete_branch_on_merge", "on", "off"),
            ("Sign-off required for web commits", "web_commit_signoff_required", "required", "not required"),
        ):
            value = body.get(key)
            if isinstance(value, bool):
                self.add(section, setting, on if value else off, "")
            else:
                self.unreadable(section, setting, "", why="omitted from GitHub's answer")
        permissions = body.get("permissions")
        if isinstance(permissions, dict):
            level = next(
                (
                    name
                    for name in ("admin", "maintain", "push", "triage", "pull")
                    if permissions.get(name) is True
                ),
                "none",
            )
            self.add(section, "This token's access", level, "")
        return body

    def audit_protection(self, default_branch: str) -> None:
        section = "Protection"
        branch = urllib.parse.quote(default_branch, safe="")
        summaries, response, truncated = self.get_list("/rulesets?includes_parents=true")
        if summaries is None:
            self.unreadable(section, "Rulesets", "/rulesets", response)
            self.unreadable(section, "Tag rules for v*", "/rulesets", response)
        else:
            details: list[dict[str, Any]] = []
            for summary in summaries[:MAX_RULESETS]:
                identifier = summary.get("id") if isinstance(summary, dict) else None
                if not isinstance(identifier, int) or isinstance(identifier, bool):
                    continue
                detail_suffix = f"/rulesets/{identifier}"
                detail = self.get(detail_suffix)
                if detail.status == 200 and isinstance(detail.body, dict):
                    details.append(detail.body)
                else:
                    label = clean(summary.get("name", identifier), 80)
                    self.unreadable(section, f"Ruleset {label}", detail_suffix, detail)
            active = sum(1 for item in details if item.get("enforcement") == "active")
            count_state = "none" if not summaries else f"{len(summaries)} ({active} active)"
            if truncated or len(summaries) > MAX_RULESETS:
                count_state += f"; only the first {min(len(summaries), MAX_RULESETS)} were read"
            self.add(section, "Rulesets", count_state, "/rulesets")
            for item in details:
                self.add(
                    section,
                    f"Ruleset: {clean(item.get('name', 'unnamed'), 80)}",
                    self._describe_ruleset(item),
                    f"/rulesets/{item.get('id')}",
                )
            tag_rules = [clean(item.get("name", "unnamed"), 80) for item in details if covers_release_tags(item)]
            self.add(
                section,
                "Tag rules for v*",
                ", ".join(sorted(tag_rules)) if tag_rules else "none",
                "/rulesets",
            )

        effective_suffix = f"/rules/branches/{branch}"
        effective, response, _ = self.get_list(effective_suffix)
        if effective is None:
            self.unreadable(section, f"Rules in force on {default_branch}", effective_suffix, response)
        else:
            types = sorted(
                {clean(rule.get("type"), 60) for rule in effective if isinstance(rule, dict) and rule.get("type")}
            )
            self.add(section, f"Rules in force on {default_branch}", ", ".join(types) or "none", effective_suffix)

        classic_suffix = f"/branches/{branch}/protection"
        classic = self.get(classic_suffix)
        setting = f"Classic branch protection on {default_branch}"
        if classic.status == 200 and isinstance(classic.body, dict):
            self.add(section, setting, self._describe_classic(classic.body), classic_suffix)
        elif classic.status == 404:
            self.add(section, setting, "none", classic_suffix)
        elif classic.status == 403 and "upgrade" in classic.message.casefold():
            self.add(section, setting, "not available on this plan", classic_suffix)
        else:
            self.unreadable(section, setting, classic_suffix, classic)

    @staticmethod
    def _describe_ruleset(item: dict[str, Any]) -> str:
        include, exclude = _ref_patterns(item)
        rules = sorted(
            {
                clean(rule.get("type"), 60)
                for rule in item.get("rules", [])
                if isinstance(rule, dict) and rule.get("type")
            }
        )
        bypass = item.get("bypass_actors")
        if isinstance(bypass, list):
            bypass_state = plural(len(bypass), "bypass actor") if bypass else "no bypass actors"
        else:
            bypass_state = "bypass actors not shown to this token"
        parts = [
            f"{clean(item.get('target', 'branch'), 20)}, {clean(item.get('enforcement', 'unknown'), 20)}",
            "applies to " + (", ".join(clean(p, 80) for p in include) or "nothing"),
        ]
        if exclude:
            parts.append("except " + ", ".join(clean(p, 80) for p in exclude))
        parts.append("rules: " + (", ".join(rules) or "none"))
        parts.append(bypass_state)
        source_type = item.get("source_type")
        if isinstance(source_type, str) and source_type != "Repository":
            parts.append(f"inherited from the {clean(source_type, 40).lower()}")
        return "; ".join(parts)

    @staticmethod
    def _describe_classic(body: dict[str, Any]) -> str:
        parts: list[str] = []
        reviews = body.get("required_pull_request_reviews")
        if isinstance(reviews, dict):
            count = reviews.get("required_approving_review_count", 0)
            text = f"pull requests with {plural(int(count) if isinstance(count, int) else 0, 'approval')}"
            if reviews.get("require_code_owner_reviews"):
                text += ", code owner review"
            if reviews.get("dismiss_stale_reviews"):
                text += ", stale reviews dismissed"
            parts.append(text)
        else:
            parts.append("no pull request requirement")
        checks = body.get("required_status_checks")
        if isinstance(checks, dict):
            names = checks.get("contexts") if isinstance(checks.get("contexts"), list) else []
            text = plural(len(names), "required check")
            if checks.get("strict"):
                text += " (branch must be up to date)"
            parts.append(text)
        for label, key, on, off in (
            ("administrators", "enforce_admins", "included", "not included"),
            ("linear history", "required_linear_history", "required", "not required"),
            ("force pushes", "allow_force_pushes", "allowed", "blocked"),
            ("deletion", "allow_deletions", "allowed", "blocked"),
        ):
            entry = body.get(key)
            if isinstance(entry, dict) and isinstance(entry.get("enabled"), bool):
                parts.append(f"{label} {on if entry['enabled'] else off}")
        return "; ".join(parts)

    def audit_actions(self) -> None:
        section = "Actions"
        suffix = "/actions/permissions"
        response = self.get(suffix)
        if response.status == 200 and isinstance(response.body, dict):
            body = response.body
            self.add(section, "Actions", "enabled" if body.get("enabled") else "disabled", suffix)
            allowed = body.get("allowed_actions")
            allowed_state = {
                "all": "all actions",
                "local_only": "actions in this repository only",
                "selected": "selected actions",
            }.get(str(allowed), clean(allowed or "unknown", 40))
            self.add(section, "Allowed actions", allowed_state, suffix)
            pinning = body.get("sha_pinning_required")
            self.add(
                section,
                "Full-length commit SHA required",
                "required" if pinning is True else ("not required" if pinning is False else "not reported"),
                suffix,
            )
            if allowed == "selected":
                selected_suffix = "/actions/permissions/selected-actions"
                selected = self.get(selected_suffix)
                if selected.status == 200 and isinstance(selected.body, dict):
                    sel = selected.body
                    self.add(section, "GitHub-owned actions", "allowed" if sel.get("github_owned_allowed") else "not allowed", selected_suffix)
                    self.add(section, "Verified-creator actions", "allowed" if sel.get("verified_allowed") else "not allowed", selected_suffix)
                    patterns = sel.get("patterns_allowed") if isinstance(sel.get("patterns_allowed"), list) else []
                    self.add(section, "Allowed action patterns", names_list([str(p) for p in patterns]), selected_suffix)
                else:
                    self.unreadable(section, "Allowed action patterns", selected_suffix, selected)
        else:
            self.unreadable(section, "Actions policy", suffix, response)

        workflow_suffix = "/actions/permissions/workflow"
        workflow = self.get(workflow_suffix)
        if workflow.status == 200 and isinstance(workflow.body, dict):
            default = workflow.body.get("default_workflow_permissions")
            self.add(section, "Default GITHUB_TOKEN permissions", clean(default or "unknown", 20), workflow_suffix)
            approve = workflow.body.get("can_approve_pull_request_reviews")
            self.add(
                section,
                "Actions may create and approve pull requests",
                "allowed" if approve else "not allowed",
                workflow_suffix,
            )
        else:
            self.unreadable(section, "Default GITHUB_TOKEN permissions", workflow_suffix, workflow)

        fork_suffix = "/actions/permissions/fork-pr-contributor-approval"
        fork = self.get(fork_suffix)
        setting = "Approval before outside contributors' workflows run"
        if fork.status == 200 and isinstance(fork.body, dict):
            policy = fork.body.get("approval_policy")
            state = {
                "first_time_contributors_new_to_github": "first-time contributors who are new to GitHub",
                "first_time_contributors": "all first-time contributors",
                "all_external_contributors": "all outside contributors",
            }.get(str(policy), clean(policy or "unknown", 60))
            self.add(section, setting, state, fork_suffix)
        elif fork.status == 404:
            self.add(section, setting, "not reported by this GitHub host", fork_suffix)
        else:
            self.unreadable(section, setting, fork_suffix, fork)

        for setting, list_suffix, key, per_page in (
            ("Repository secrets (names)", "/actions/secrets", "secrets", 100),
            ("Repository variables (names)", "/actions/variables", "variables", 30),
        ):
            items, response, truncated = self.get_list(list_suffix, key, per_page)
            if items is None:
                self.unreadable(section, setting, list_suffix, response)
                continue
            # Only names leave this function; variable values are dropped here.
            names = [str(item.get("name")) for item in items if isinstance(item, dict) and item.get("name")]
            state = names_list(names)
            if truncated:
                state += f"; only the first {MAX_PAGES} pages were read"
            self.add(section, setting, state, list_suffix)

    def audit_environments(self) -> None:
        section = "Environments"
        suffix = "/environments"
        environments, response, truncated = self.get_list(suffix, "environments")
        if environments is None:
            self.unreadable(section, "Environments", suffix, response)
            return
        named = [item for item in environments if isinstance(item, dict) and isinstance(item.get("name"), str)]
        state = "none" if not named else str(len(named))
        if truncated or len(named) > MAX_ENVIRONMENTS:
            state += f"; only the first {min(len(named), MAX_ENVIRONMENTS)} were read"
        self.add(section, "Environments", state, suffix)
        for item in named[:MAX_ENVIRONMENTS]:
            name = item["name"]
            label = clean(name, 80)
            self.add(section, f"Environment: {label}", self._describe_environment(item), suffix)
            quoted = urllib.parse.quote(name, safe="")
            for kind, key, per_page in (("secrets", "secrets", 100), ("variables", "variables", 30)):
                list_suffix = f"/environments/{quoted}/{kind}"
                items, list_response, _ = self.get_list(list_suffix, key, per_page)
                setting = f"Environment {label}: {kind} (names)"
                if items is None:
                    self.unreadable(section, setting, list_suffix, list_response)
                    continue
                names = [str(entry.get("name")) for entry in items if isinstance(entry, dict) and entry.get("name")]
                self.add(section, setting, names_list(names), list_suffix)

    @staticmethod
    def _describe_environment(item: dict[str, Any]) -> str:
        parts: list[str] = []
        rules = item.get("protection_rules") if isinstance(item.get("protection_rules"), list) else []
        for rule in rules:
            if not isinstance(rule, dict):
                continue
            kind = rule.get("type")
            if kind == "required_reviewers":
                reviewers = rule.get("reviewers") if isinstance(rule.get("reviewers"), list) else []
                text = "required reviewers: " + plural(len(reviewers), "reviewer")
                if rule.get("prevent_self_review"):
                    text += ", self-review prevented"
                parts.append(text)
            elif kind == "wait_timer":
                minutes = rule.get("wait_timer")
                parts.append(f"wait timer: {int(minutes) if isinstance(minutes, int) else 0} min")
            elif kind == "branch_policy":
                continue
            elif isinstance(kind, str):
                parts.append(f"{clean(kind, 40)} rule")
        if not any(part.startswith("required reviewers") for part in parts):
            parts.insert(0, "no required reviewers")
        policy = item.get("deployment_branch_policy")
        if isinstance(policy, dict):
            if policy.get("protected_branches"):
                parts.append("deploys from protected branches only")
            elif policy.get("custom_branch_policies"):
                parts.append("deploys from selected branches and tags")
        else:
            parts.append("deploys from any branch")
        bypass = item.get("can_admins_bypass")
        if isinstance(bypass, bool):
            parts.append("administrators can bypass" if bypass else "administrators cannot bypass")
        return "; ".join(parts)

    def audit_security(self, repository: dict[str, Any]) -> None:
        section = "Security"
        security = repository.get("security_and_analysis")
        for setting, key in (
            ("Secret scanning", "secret_scanning"),
            ("Secret scanning push protection", "secret_scanning_push_protection"),
        ):
            state = _status_of(security, key)
            if state is None:
                self.unreadable(section, setting, "", why="needs repository administrator access")
            else:
                self.add(section, setting, state, "")

        pvr_suffix = "/private-vulnerability-reporting"
        pvr = self.get(pvr_suffix)
        state = _enabled(pvr.body.get("enabled")) if pvr.status == 200 and isinstance(pvr.body, dict) else None
        if state is None:
            self.unreadable(section, "Private vulnerability reporting", pvr_suffix, pvr)
        else:
            self.add(section, "Private vulnerability reporting", state, pvr_suffix)

        alerts_suffix = "/vulnerability-alerts"
        alerts = self.get(alerts_suffix)
        if alerts.status in (200, 204):
            self.add(section, "Dependabot alerts", "enabled", alerts_suffix)
        elif alerts.status == 404:
            self.add(section, "Dependabot alerts", "disabled", alerts_suffix)
        else:
            # The settings endpoint needs administration access; the alert list
            # answers the same question for a token that may read alerts.
            list_suffix = "/dependabot/alerts?per_page=1"
            listed = self.get(list_suffix)
            if listed.status == 200 and isinstance(listed.body, list):
                self.add(section, "Dependabot alerts", "enabled", list_suffix)
            elif listed.status == 403 and "disabled" in listed.message.casefold():
                self.add(section, "Dependabot alerts", "disabled", list_suffix)
            else:
                self.unreadable(section, "Dependabot alerts", alerts_suffix, alerts)

        fixes_suffix = "/automated-security-fixes"
        fixes = self.get(fixes_suffix)
        if fixes.status == 200 and isinstance(fixes.body, dict):
            state = "enabled" if fixes.body.get("enabled") else "disabled"
            if fixes.body.get("paused"):
                state += " (paused)"
            self.add(section, "Dependabot security updates", state, fixes_suffix)
        elif fixes.status == 404:
            self.add(section, "Dependabot security updates", "disabled", fixes_suffix)
        else:
            fallback = _status_of(security, "dependabot_security_updates")
            if fallback is None:
                self.unreadable(section, "Dependabot security updates", fixes_suffix, fixes)
            else:
                self.add(section, "Dependabot security updates", fallback, "")

        default_suffix = "/code-scanning/default-setup"
        default = self.get(default_suffix)
        if default.status == 200 and isinstance(default.body, dict):
            self.add(section, "Code scanning default setup", clean(default.body.get("state", "unknown"), 40), default_suffix)
        elif default.status in (403, 404) and self._scanning_off(default):
            self.add(section, "Code scanning default setup", "code scanning is not enabled", default_suffix)
        else:
            self.unreadable(section, "Code scanning default setup", default_suffix, default)

        analyses_suffix = "/code-scanning/analyses?per_page=1"
        analyses = self.get(analyses_suffix)
        setting = "Code scanning results uploaded"
        if analyses.status == 200 and isinstance(analyses.body, list):
            if analyses.body and isinstance(analyses.body[0], dict):
                latest = analyses.body[0]
                tool = latest.get("tool", {}).get("name") if isinstance(latest.get("tool"), dict) else None
                state = f"yes; latest from {clean(tool or 'an unnamed tool', 60)}"
                created = latest.get("created_at")
                if isinstance(created, str):
                    state += f" on {clean(created[:10], 10)}"
                self.add(section, setting, state, analyses_suffix)
            else:
                self.add(section, setting, "none", analyses_suffix)
        elif analyses.status == 404 and "no analysis" in analyses.message.casefold():
            self.add(section, setting, "none", analyses_suffix)
        elif analyses.status in (403, 404) and self._scanning_off(analyses):
            self.add(section, setting, "code scanning is not enabled", analyses_suffix)
        else:
            self.unreadable(section, setting, analyses_suffix, analyses)

        immutable_suffix = "/immutable-releases"
        immutable = self.get(immutable_suffix)
        if immutable.status == 200 and isinstance(immutable.body, dict):
            state = _enabled(immutable.body.get("enabled")) or "unknown"
            if immutable.body.get("enforced_by_owner"):
                state += " (enforced by the owner)"
            self.add(section, "Immutable releases", state, immutable_suffix)
        elif immutable.status == 404:
            self.add(section, "Immutable releases", "disabled or not available", immutable_suffix)
        else:
            self.unreadable(section, "Immutable releases", immutable_suffix, immutable)

    @staticmethod
    def _scanning_off(response: Response) -> bool:
        message = response.message.casefold()
        return "advanced security must be enabled" in message or "code scanning is not enabled" in message

    def audit_people(self) -> None:
        section = "People"
        suffix = "/collaborators?affiliation=all"
        collaborators, response, truncated = self.get_list(suffix)
        writers: set[str] | None = None
        if collaborators is None:
            self.unreadable(section, "Collaborators", suffix, response)
        else:
            roles: dict[str, int] = {}
            writers = set()
            for person in collaborators:
                if not isinstance(person, dict):
                    continue
                role = clean(person.get("role_name") or "unknown", 30)
                roles[role] = roles.get(role, 0) + 1
                permissions = person.get("permissions")
                login = person.get("login")
                if isinstance(permissions, dict) and permissions.get("push") and isinstance(login, str):
                    writers.add(login.casefold())
            order = ["admin", "maintain", "write", "triage", "read"]
            breakdown = ", ".join(
                f"{roles[role]} {role}" for role in sorted(roles, key=lambda r: (order.index(r) if r in order else 99, r))
            )
            state = f"{len(collaborators)}" + (f" ({breakdown})" if breakdown else "")
            if truncated:
                state += f"; only the first {MAX_PAGES} pages were read"
            self.add(section, "Collaborators", state, suffix)
            self.add(section, "People who can push", str(len(writers)), suffix)

        invitations_suffix = "/invitations"
        invitations, response, _ = self.get_list(invitations_suffix)
        if invitations is None:
            self.unreadable(section, "Pending invitations", invitations_suffix, response)
        else:
            self.add(section, "Pending invitations", str(len(invitations)), invitations_suffix)

        self._audit_codeowners(section, writers)

    def _audit_codeowners(self, section: str, writers: set[str] | None) -> None:
        found_path = None
        text = ""
        for candidate in CODEOWNERS_PATHS:
            suffix = "/contents/" + urllib.parse.quote(candidate, safe="/")
            response = self.get(suffix)
            if response.status == 404:
                continue
            if response.status != 200 or not isinstance(response.body, dict):
                self.unreadable(section, "CODEOWNERS", suffix, response)
                return
            body = response.body
            size = body.get("size")
            if body.get("type") != "file" or not isinstance(size, int) or size > MAX_CODEOWNERS_BYTES:
                self.add(section, "CODEOWNERS", f"{candidate} is not a readable file of at most {MAX_CODEOWNERS_BYTES} bytes", suffix)
                return
            try:
                text = base64.b64decode(str(body.get("content", "")), validate=False).decode("utf-8")
            except (ValueError, UnicodeDecodeError):
                self.add(section, "CODEOWNERS", f"{candidate} could not be decoded", suffix)
                return
            found_path = candidate
            break
        contents_source = "/contents/" + (found_path or "CODEOWNERS")
        if found_path is None:
            self.add(section, "CODEOWNERS", "none", contents_source)
        else:
            fallback, owners = parse_codeowners(text)
            users = [owner for owner in owners if owner.startswith("@") and "/" not in owner]
            teams = [owner for owner in owners if owner.startswith("@") and "/" in owner]
            emails = [owner for owner in owners if not owner.startswith("@")]
            self.add(section, "CODEOWNERS", found_path, contents_source)
            self.add(section, "CODEOWNERS repository-wide rule (*)", "present" if fallback else "absent", contents_source)
            counts = [plural(len(users), "user"), plural(len(teams), "team")]
            if emails:
                counts.append(plural(len(emails), "email address"))
            self.add(section, "CODEOWNERS owners", ", ".join(counts), contents_source)
            if writers is None:
                self.unreadable(
                    section,
                    "CODEOWNERS users without push access",
                    "/collaborators",
                    why="collaborators are not readable",
                )
            else:
                missing = [user for user in users if user[1:].casefold() not in writers]
                state = "none" if not missing else ", ".join(clean(user, 60) for user in missing)
                if teams:
                    state += "; team access is not checked"
                self.add(section, "CODEOWNERS users without push access", state, "/collaborators")

        errors_suffix = "/codeowners/errors"
        errors = self.get(errors_suffix)
        if errors.status == 200 and isinstance(errors.body, dict) and isinstance(errors.body.get("errors"), list):
            self.add(section, "CODEOWNERS errors reported by GitHub", str(len(errors.body["errors"])), errors_suffix)
        elif errors.status == 404:
            self.add(section, "CODEOWNERS errors reported by GitHub", "no CODEOWNERS file", errors_suffix)
        else:
            self.unreadable(section, "CODEOWNERS errors reported by GitHub", errors_suffix, errors)

    def run(self) -> list[Row]:
        repository = self.audit_repository()
        default_branch = str(repository.get("default_branch") or "main")
        self.audit_protection(default_branch)
        self.audit_actions()
        self.audit_environments()
        self.audit_security(repository)
        self.audit_people()
        return self.rows


SECTION_ORDER = ("Repository", "Protection", "Actions", "Environments", "Security", "People")


def build_report(
    auditor: Auditor, rows: list[Row], token_source: str, now: dt.datetime
) -> dict[str, Any]:
    sections = []
    for title in SECTION_ORDER:
        section_rows = [row for row in rows if row.section == title]
        sections.append(
            {
                "title": title,
                "rows": [
                    {"setting": row.setting, "state": row.state, "status": row.status, "source": row.source}
                    for row in section_rows
                ],
            }
        )
    unreadable = [row for row in rows if row.status == UNREADABLE]
    return {
        "schema": REPORT_SCHEMA,
        "tool": "tools/ci/github_state_audit.py",
        "generated_at": now.astimezone(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "repository": auditor.repository,
        "requested_repository": auditor.requested,
        "token_source": token_source,
        "method": "GET",
        "complete": not unreadable,
        "unreadable_count": len(unreadable),
        "sections": sections,
    }


def _cell(text: str) -> str:
    return (
        clean(text)
        .replace("\\", "\\\\")
        .replace("|", "\\|")
        .replace("<", "&lt;")
        .replace(">", "&gt;")
    )


def render_markdown(report: dict[str, Any]) -> str:
    generated = report["generated_at"]
    lines = [
        f"# GitHub settings audit: {_cell(report['repository'])}",
        "",
        f"Read at {generated[:10]} {generated[11:16]} UTC with a token from "
        f"{_cell(report['token_source'])}. The audit sends GET requests only. It "
        "prints setting names and states; secret values are never returned by "
        "GitHub and variable values are discarded.",
        "",
    ]
    for section in report["sections"]:
        if not section["rows"]:
            continue
        lines += [f"## {section['title']}", "", "| Setting | State |", "|---|---|"]
        for row in section["rows"]:
            lines.append(f"| {_cell(row['setting'])} | {_cell(row['state'])} |")
        lines.append("")
    unreadable = [
        (section["title"], row)
        for section in report["sections"]
        for row in section["rows"]
        if row["status"] == UNREADABLE
    ]
    if unreadable:
        lines += [
            "## Not readable with this token",
            "",
            "These rows need a token with more access, such as the GitHub CLI "
            "token of a repository administrator. Nothing was guessed.",
            "",
            "| Section | Setting | Request |",
            "|---|---|---|",
        ]
        for title, row in unreadable:
            lines.append(f"| {title} | {_cell(row['setting'])} | {_cell(row['source'])} |")
        lines.append("")
    else:
        lines += ["Every setting above was read.", ""]
    return "\n".join(lines)


def redact(text: str, secrets: list[str]) -> str:
    for secret in secrets:
        if secret:
            text = text.replace(secret, "[redacted]")
    return text


def run_audit(
    transport: Transport,
    repository: str,
    token_source: str,
    now: dt.datetime | None = None,
) -> dict[str, Any]:
    auditor = Auditor(transport, repository)
    rows = auditor.run()
    return build_report(auditor, rows, token_source, now or dt.datetime.now(dt.timezone.utc))


def main(
    argv: list[str] | None = None,
    environ: Mapping[str, str] | None = None,
    stdout: Any = None,
    stderr: Any = None,
) -> int:
    environ = os.environ if environ is None else environ
    stdout = sys.stdout if stdout is None else stdout
    stderr = sys.stderr if stderr is None else stderr
    parser = argparse.ArgumentParser(
        description="Read-only audit of a GitHub repository's real settings (GET requests only)."
    )
    parser.add_argument("--repo", help="OWNER/NAME; defaults to GITHUB_REPOSITORY, then the checkout's origin remote")
    parser.add_argument("--json", action="store_true", dest="as_json", help="print JSON instead of Markdown")
    parser.add_argument("--output", type=Path, help="write the report to this file as UTF-8")
    parser.add_argument("--api-url", help="GitHub API base URL; defaults to GITHUB_API_URL, then https://api.github.com")
    parser.add_argument("--replay", type=Path, help="render a recorded set of API responses instead of calling GitHub")
    args = parser.parse_args(argv)

    secrets: list[str] = []
    try:
        api_url = args.api_url or environ.get("GITHUB_API_URL", "").strip() or DEFAULT_API_URL
        if args.replay is not None:
            recording = load_recording(args.replay)
            transport: Transport = ReplayTransport(recording)
            recorded = recording.get("repository")
            repository = resolve_repository(
                args.repo or (recorded if isinstance(recorded, str) else None), {}, lambda: None
            )
            token_source = "a recording (no request was sent)"
        else:
            repository = resolve_repository(args.repo, environ)
            token, token_source = resolve_token(environ, api_url)
            secrets.append(token)
            transport = HttpTransport(api_url, token)
        report = run_audit(transport, repository, token_source)
        text = json.dumps(report, indent=2, sort_keys=True) + "\n" if args.as_json else render_markdown(report)
        text = redact(text, secrets)
        if args.output is not None:
            args.output.write_text(text, encoding="utf-8", newline="\n")
            stdout.write(
                f"Wrote the audit of {report['repository']} to {args.output} "
                f"({report['unreadable_count']} settings not readable).\n"
            )
        else:
            stdout.write(text)
        return EXIT_COMPLETE if report["complete"] else EXIT_INCOMPLETE
    except AuditError as error:
        stderr.write(redact(f"github state audit error: {error}\n", secrets))
        return EXIT_ERROR
    except OSError as error:
        stderr.write(redact(f"github state audit error: {clean(error, 200)}\n", secrets))
        return EXIT_ERROR


if __name__ == "__main__":
    try:
        sys.stdout.reconfigure(errors="replace")  # type: ignore[attr-defined]
    except (AttributeError, ValueError):
        pass
    raise SystemExit(main())
