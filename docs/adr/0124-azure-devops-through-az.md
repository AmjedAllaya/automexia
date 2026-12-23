# ADR 0124: Azure DevOps is reached through `az rest`

Status: Accepted. Builds on [ADR 0123](0123-merge-requests-through-glab.md).

## Context

Teams on Azure DevOps review there, and the review screen's one interface can
take a third service. Azure DevOps differs from GitHub and GitLab: it gives no
diff, has no unsent comments, and holds its merge rules in branch policies.

## Decision

1. **The Azure CLI signs the requests.** Each is `az rest` with typed
   arguments, no shell, the full address built from encoded parts, and bodies
   on standard input. Automexia reads and stores no token. The `azure-devops`
   CLI extension is not needed. The program is taken only from absolute `PATH`
   folders; on Windows, where `az` is a script, the Python beside it is started
   as the script would start it, so that no command prompt reads the
   arguments. It runs from the root folder with telemetry, prompts and
   extension installation off, under the deadline and size limit of ADR 0121.
2. **One account for each organization** that the signed-in account belongs
   to, at most ten.
3. **Diffs are computed here** from the two versions of each file, those of
   the newest push against the merge base, with the `similar` crate. At most
   100 files are read, eight at a time; a side over 512 KiB or holding a zero
   byte is not compared, and the comparison of one file has a deadline.
4. **A review is threads and then a vote.** Each comment is a thread. If one
   is refused, those posted before it are deleted. Approve votes 10 and
   request changes votes -5, waiting for the author, never rejected.
5. **Azure DevOps decides completion.** The screen names the policies that are
   not met, offers the strategies the merge policy allows, completes only the
   commit that was read, and offers auto-complete when only policies are in
   the way.
6. **Its answers are untrusted**, as the others' are: names are checked and
   encoded before they are placed in an address, and all text is stripped of
   control and direction characters.

## Alternatives considered

- *The `azure-devops` CLI extension.* It has to be installed separately and
  does not cover threads or iterations.
- *Calling the API with a token from `az account get-access-token`.* Fewer
  processes, but Automexia would hold the token.
- *Downloading the file versions as one archive.* The documentation does not
  say how its entries are named, so each version is asked for by path and
  commit.

## Consequences

- Opening a large pull request starts many short `az` runs.
- A comment posted before a refusal stays visible as deleted.
- Signing in with a personal access token is not supported.
- Azure DevOps Server, which is self-hosted, is not supported: `az` signs
  requests for Azure DevOps Services only.

## Evidence

Unit and journey tests drive the operations against a made-up Azure DevOps that
records every request, including a refused comment, a moved branch and a page
in place of an answer. A run of the built application drove the real Azure CLI
against a stand-in server: listing, reading a change, sending a comment with an
approval, a build log, auto-complete, a refused completion and opening the
browser. No test signs in to Azure DevOps, so behaviour with a real
organization, and on Windows and macOS, is external evidence.
