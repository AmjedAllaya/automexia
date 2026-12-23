# ADR 0121: Pull request reviews are an extension that reads through `gh`

Status: Accepted. Builds on [ADR 0035](0035-core-domain-and-optional-extension-ownership.md)
and [ADR 0119](0119-git-screen-extension.md).

## Context

Much code is now written by agents and reviewed by people, so finding what
waits for a review and reading it quickly matters as much as writing it. It
means talking to a code host, with a person's sign-in, which is optional
behavior with its own authority.

## Decision

1. **A second extension, off by default.** `extensions/review`
   (`automexia.review`) serves the `review` command. It asks for `ProcessSpawn`
   and `Network`, and does nothing until the person turns it on and types the
   command.
2. **GitHub through the GitHub CLI.** Requests are `gh api --method GET` with
   typed arguments and no shell, so sign-in, Enterprise hosts and proxies work
   as they do in `gh`, and Automexia stores no token. A program named `gh` is
   taken only from absolute `PATH` folders. Each request has a 30-second
   deadline and an 8 MiB limit.
3. **Read only.** The first step shows and never changes. The one action that
   leaves the screen is opening a pull request in the browser, through
   `gh pr view --web`.
4. **GitHub's answers are untrusted.** Repository names are checked before they
   are placed in a request path, commit names must be hexadecimal, and every
   title, body, comment, path and patch line is stripped of control and
   direction characters before it is drawn.
5. **Every account, without switching.** The accounts come from
   `gh auth status --json hosts`, and all are asked at once. Switching with
   `gh auth switch` would change the person's settings, so for an account that
   is not in use its token is read with `gh auth token`, kept in memory, never
   printed, and passed to that one run in its environment, where the CLI
   documents it is read. It is not passed as an argument, which other programs
   could see.
6. **The Git screen's terminal layer is reused.** Raw mode, keys, text widths
   and styles come from `automexia-git-screen`; both crates are adapters, which
   the dependency rules allow. A third screen should move that layer into a
   foundation crate.

## Alternatives considered

- *Calling the GitHub API directly.* It needs a registered sign-in app, token
  storage and proxy handling before anyone can try it. It can be added behind
  the same interface.
- *A view inside the Git screen.* The Git screen has no network authority and
  is on by default; a service with the person's sign-in should be switched on
  by itself.

## Consequences

- People need `gh` installed and signed in; the screen says so when it is not.
- Commenting, approving and merging, and other code hosts, are later work.
- Search uses GitHub's words as typed, kept to the person's own pull requests
  unless it says where to look, so that a short search is not all of GitHub.
- Viewed marks are kept only while the screen is open.

## Evidence

Unit and journey tests drive the screen against a made-up GitHub that answers
the same requests, including hostile text. The deadline and limit are tested
with a real child process. No test signs in to GitHub, so behaviour with a real
account and on Windows and macOS terminals is external evidence.
