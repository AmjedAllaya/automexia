# ADR 0123: Merge requests are read through `glab`, behind one interface

Status: Accepted. Builds on [ADR 0121](0121-reviews-extension.md).

## Context

People review on more than one code host, and a screen for each would split
what waits for them across places.

## Decision

1. **One screen, one interface.** Each signed-in account implements the same
   set of operations: list, search, read, review, reply, resolve, merge, read
   a job's log and run it again. A merge request is read into the shape of a
   pull request, written `group/project!12`.
2. **GitLab through the GitLab CLI.** Requests are `glab api` with typed
   arguments, no shell, the server named on each, and bodies on standard
   input. Sign-in, self-managed servers and proxies work as they do in `glab`,
   and Automexia reads and stores no token. A program named `glab` is taken
   only from absolute `PATH` folders, with the deadline and size limit of
   ADR 0121. It is told not to prompt, check for updates or report use, and is
   run from the root folder, so that a repository on the way up cannot give it
   settings.
3. **A review sends what was chosen and nothing else.** Comments on lines are
   saved unsent and published together. Publishing sends every unsent comment
   of the account, so when some were written elsewhere nothing is sent. If one
   comment is refused, the ones saved before it are deleted. Approval names
   the commit that was read. After a request for changes the reviewer's state
   is read back, since older servers ignore it, and the screen says when it
   was not recorded.
4. **GitLab decides merges.** The screen says in words what GitLab is waiting
   for, offers squashing as the project allows, and merges only the commit
   that was read.
5. **GitLab's answers are untrusted**, as GitHub's are: project paths and
   conversation names are checked before they are placed in a request, and
   all text is stripped of control and direction characters.

## Alternatives considered

- *Calling GitLab's API directly.* The same reasons as for GitHub: sign-in,
  token storage and proxies would have to be built first.
- *Posting each comment on its own.* It sends one notice for each and can
  leave half a review behind.
- *GitLab's GraphQL API.* The REST API answers everything the screen needs.

## Consequences

- Either `gh` or `glab` is enough.
- One `glab` account is asked for each server, since `glab` keeps one.
- "Others you take part in" holds the merge requests assigned to you; GitLab
  cannot be asked for every one you commented on.
- Azure DevOps and other hosts can be added behind the same interface.

## Evidence

Unit and journey tests drive the operations against a made-up GitLab that
records every request, including hostile text, a refused comment and a moved
branch. The requests follow GitLab's REST API documentation and the `glab` it
was written against. No test signs in to GitLab, so behaviour with a real
account and server is external evidence.
