# ADR 0122: Pull request reviews are an extension that reads through `gh`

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
3. **Writes are few and asked for.** Everything is read with `GET` except
   which conversations are resolved, which only GraphQL says. What changes
   GitHub is what the person chooses: a review or a reply (`POST`, with its
   JSON on standard input, where no other program sees it), resolving a
   conversation (a GraphQL mutation), a merge (`PUT`) with deleting its branch
   (`DELETE`), running failed jobs again (`POST`), auto-merge, which goes
   through `gh pr merge --auto`, and committing a suggested change to the pull
   request's branch (the file is read at the commit the person saw and written
   with `PUT`). A decision the person writes is committed to that branch the
   same way, as a new file under `docs/decisions/` that never replaces one.
   Approving or rejecting a waiting deployment is another such choice, asked
   with `y`. GraphQL variables that are text are given with `--raw-field`, so
   none is ever read as a file. A review is sent from a screen that shows the
   comments, the summary and the unread files; the cursor starts on the
   decision that changes the least. The others ask `y / n`. A review and a
   merge name the commit the person read, so nothing that was not read is
   approved or merged. A change that gets no answer is reported as unknown and
   never repeated by itself. Opening a pull request in the browser goes
   through `gh pr view --web`.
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
7. **One interface to a service.** The screen asks a `Forge` for pull
   requests and hands it what the person decides; GitHub is the first
   implementation. Running a command line program, with its deadline and byte
   limit, is a module of its own, so another service's program is run the
   same way.
8. **Trying a change runs its author's code.** Nothing runs until the person
   has typed a command, seen who wrote the code and which commit it is, and
   pressed `y`. It runs in a worktree of that commit in a private folder,
   without variables whose names say they sign in and without the clone's
   hooks, and is ended together with everything it started. This is not a
   sandbox, and the guide says so. The last command typed for each
   repository is kept in a private file.

The application opens it too: `Ctrl+Shift+R` (`Cmd+Shift+R` on macOS), or
**Reviews** in the command palette, starts `automexia review --wait` in a new
tab, as the Git screen's shortcut does (ADR 0119). Reviews come from the
person's accounts, so a pane without a known folder of this computer still
opens them, without a folder.

## Alternatives considered

- *Calling the GitHub API directly.* It needs a registered sign-in app, token
  storage and proxy handling before anyone can try it. It can be added behind
  the same interface.
- *A view inside the Git screen.* The Git screen has no network authority and
  is on by default; a service with the person's sign-in should be switched on
  by itself.

## Consequences

- People need `gh` installed and signed in; the screen says so when it is not.
- Suggested changes, opening a pull request and other code hosts are later
  work. [ADR 0124](0124-merge-requests-through-glab.md) adds GitLab, and
  [ADR 0125](0125-azure-devops-through-az.md) Azure DevOps.
- Why a merge is blocked is worked out from the branch's rules for the person
  to read; GitHub alone decides. Classic branch protection is only readable by
  administrators, so there only "the rules block it" can be said.
- A review not sent lasts while the screen is open. Keeping it on disk would
  add stored data to clear, so leaving asks instead.
- Search uses GitHub's words as typed, kept to the person's own pull requests
  unless it says where to look, so that a short search is not all of GitHub.
- Viewed marks are kept only while the screen is open.

## Evidence

Unit and journey tests drive the screen against a made-up GitHub that answers
the same requests, including hostile text. The deadline and limit are tested
with a real child process. No test signs in to GitHub, so behaviour with a real
account and on Windows and macOS terminals is external evidence.
