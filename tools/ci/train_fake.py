#!/usr/bin/env python3
"""An in-memory GitHub for the weekly train tests, with only the routes the train may call.

Mixed in before a real client class, so the client's own path allowlist is applied to
every request the tests make.
"""

from __future__ import annotations

import urllib.parse

import github_state_audit as audit
import train_issue

REPOSITORY = "example/terminal"


class FakeRoutes:
    def __init__(self) -> None:
        super().__init__("https://api.example.invalid", "token-for-tests", REPOSITORY)
        self.pulls: list = []
        self.pulls_reply: object | None = None
        self.behind: object = 0
        # A check-runs body for every commit, unless one is set for a specific commit.
        self.checks: object = {"check_runs": []}
        self.commit_checks: dict[str, object] = {}
        self.issues: list[dict] = []
        self.comments: dict[int, list[dict]] = {}
        self.labels: list[dict] = []
        self.releases: list = []
        self.tag_dates: dict[str, str] = {}
        self.events: dict[int, list[dict]] = {}
        self.log: list[tuple[str, str]] = []
        self.faults: list[tuple[str, str, int]] = []
        self.next_comment = 100
        self.page_size = train_issue.PAGE_SIZE

    def writes(self) -> list[tuple[str, str]]:
        return [item for item in self.log if item[0] != "GET"]

    def reply(self, status: int, body: object) -> audit.Response:
        return audit.Response(status, body, body.get("message", "") if isinstance(body, dict) else "")

    def issue(self, number: int) -> dict | None:
        return next((item for item in self.issues if item["number"] == number), None)

    def add_issue(self, number: int, title: str, body: str = "", *, state: str = "open",
                  author: str = train_issue.BOT_LOGIN, labels: tuple[str, ...] = ("release-train",), **extra) -> dict:
        item = {"number": number, "title": title, "body": body, "state": state, "labels": list(labels),
                "user": {"login": author}, **extra}
        self.issues.append(item)
        return item

    def send(self, method: str, path: str, body: dict | None) -> audit.Response:
        route, _, query = path.removeprefix(f"/repos/{REPOSITORY}/").partition("?")
        self.log.append((method, route))
        for fault_method, fragment, status in self.faults:
            if fault_method == method and fragment in path:
                return self.reply(status, {"message": "boom"})
        arguments = urllib.parse.parse_qs(query)
        page = int(arguments.get("page", ["1"])[0])
        parts = route.split("/")

        def paged(items: list) -> list:
            return items[(page - 1) * self.page_size: page * self.page_size]

        if method == "GET" and route == "pulls":
            if self.pulls_reply is not None:
                return self.reply(200, self.pulls_reply)
            wanted = arguments["state"][0]
            return self.reply(200, [item for item in self.pulls if not isinstance(item, dict)
                                    or wanted == "all" or item.get("state", "open") == wanted])
        if method == "GET" and route.startswith("compare/"):
            return self.reply(200, {"behind_by": self.behind})
        if method == "GET" and route.startswith("actions/workflows/"):
            return self.reply(200, {"workflow_runs": []})
        if method == "GET" and route == "releases":
            return self.reply(200, paged(self.releases))
        if method == "GET" and route.startswith("commits/") and len(parts) == 2:
            return self.reply(200, {"sha": "c" * 40, "commit": {"committer": {"date": self.tag_dates.get(parts[1])}}})
        if method == "GET" and route.startswith("commits/"):
            return self.reply(200, self.commit_checks.get(parts[1], self.checks))
        if method == "GET" and route == "issues":
            wanted, label = arguments["state"][0], arguments.get("labels", [None])[0]
            found = [item for item in self.issues if (wanted == "all" or item.get("state", "open") == wanted)
                     and (label is None or label in item.get("labels", ["release-train"]))]
            return self.reply(200, paged(found))
        if method == "GET" and route == "labels":
            return self.reply(200, paged(self.labels))
        if method == "GET" and route.endswith("/comments"):
            return self.reply(200, paged(self.comments.get(int(parts[1]), [])))
        if method == "GET" and route.endswith("/events"):
            return self.reply(200, paged(self.events.get(int(parts[1]), [])))
        if method == "GET" and route.startswith("issues/"):
            found = self.issue(int(parts[1]))
            return self.reply(200, found) if found else self.reply(404, {"message": "Not Found"})
        if method == "POST" and route == "issues":
            number = 40 + len(self.issues)
            self.add_issue(number, body["title"], body["body"], labels=tuple(body["labels"]))
            return self.reply(201, {"number": number})
        if method == "POST" and route == "labels":
            self.labels.append(dict(body))
            return self.reply(201, dict(body))
        if method == "POST" and route.endswith("/comments"):
            self.next_comment += 1
            item = {"id": self.next_comment, "body": body["body"], "user": {"login": train_issue.BOT_LOGIN}}
            self.comments.setdefault(int(parts[1]), []).append(item)
            return self.reply(201, {"id": item["id"]})
        if method == "PATCH" and route.startswith("issues/comments/"):
            wanted = int(parts[-1])
            for items in self.comments.values():
                for item in items:
                    if item["id"] == wanted:
                        item["body"] = body["body"]
                        return self.reply(200, {"id": wanted})
            return self.reply(404, {"message": "Not Found"})
        if method == "PATCH" and route.startswith("issues/"):
            found = self.issue(int(parts[1]))
            if found is None:
                return self.reply(404, {"message": "Not Found"})
            found.update(body)
            return self.reply(200, found)
        raise AssertionError(f"the fake has no route for {method} {path}")
