# ADR 0103: Agent workspace operator tools

Status: Implemented in source. Builds on [ADR 0102](0102-agent-workspace.md).
Native evidence for Windows, WSL, macOS and real agent sessions is
platform-specific and reported separately.

## Context

ADR 0102 gives Automexia agent panes, approvals, rules and an audit log. Four
gaps remain for anyone who runs several agents or must answer to someone else
for what agents did:

1. When nothing happens, nothing says why. A hook that cannot reach a board is
   silent by design, so "connected" and "not connected" look the same.
2. Parallel agents in one checkout overwrite each other's work.
3. A person can loosen their own rules, so a company cannot rely on them.
4. Evidence stays on one laptop in a format only Automexia reads.

## Decision

Add four operator commands. They do not change the rule file, the audit record
format, the spool protocol or any agent's hook format.

### `agent doctor`

A report of what is and is not connected: configuration, board, spool folder,
each agent's program and hook file, rule file, managed policy, audit log and
Git. Findings are graded `ok`, `note`, `warning` or `FAILED` and each carries
the command that fixes it. The facts are gathered from explicit paths and the
diagnosis is a pure function of them, so every combination is tested without a
disk. Optional pieces (an agent that is not installed, no Git, no managed
policy, the workspace being off) are notes, never failures. The command exits
non-zero only when something is broken, so it can gate a script.

### `agent worktree add | list | remove`

One Git worktree and branch per task, in a sibling folder
(`<repository>.worktrees/<name>`), so the repository's tree stays clean.
Branches carry a prefix (`automexia/`), which is how `list` recognizes its own
and how `remove` finds a worktree by name. Git is reached through a small port
(`Git`) with a process adapter (`SystemGit`): names and revisions are validated
so they can never be read as options, Git runs with prompts and optional locks
off, output is bounded, every call has a time limit, and the main checkout can
never be removed. Uncommitted work blocks removal unless `--force`. Without Git
the commands say so and nothing else is affected.

Alternatives considered: creating worktrees implicitly when a pane starts
(surprising filesystem changes, rejected); using the agents' own worktree
features (they differ per agent and are not reachable from the terminal).

### Signed managed policy

An administrator signs a rule file with an Ed25519 key. A folder holds
`policy.toml` (the rule file, in the ordinary format), `manifest.json` (key id,
the file's SHA-256, whether people's own `allow` rules still count, and the
signature over exactly those fields with a domain-separation prefix) and
`trusted-keys.toml`. The board layers the policy over the person's rules:

- deny and ask rules from both layers apply and keep beating allow;
- the default is the stricter of the two, the approval wait the shorter, and an
  unanswered approval is denied if either layer says so;
- the person's `allow` rules are kept or ignored as the signed manifest says.

Layering is a merged `RuleSet`, so the hook path costs what a longer rule list
costs and no new evaluation code runs per call.

**Failure goes toward asking.** If the folder holds a policy that cannot be
verified (changed after signing, signed by an unknown key, a missing manifest
or key file, a link instead of a file, an oversized file), the board does not
fall back to the person's rules as written. It runs them *tightened*: allow
rules are dropped and the default is at least `ask`, so everything asks and
deny rules still apply. A folder that is absent or empty changes nothing.

**What it does not do.** A signature protects the policy from being edited; it
cannot protect a folder the person controls. On Unix the board reports whether
the folder and files are owned by root and not writable by group or others, and
labels the policy "advisory" otherwise. On Windows permissions are not
inspected and the report says so. Administrators are expected to deploy the
folder with administrator-only write access. There is no rollback protection
and no expiry: a person who can write the folder can also restore an older
signed policy. Both are possible follow-ups. Rules, signed or not, remain a
guardrail, not a sandbox.

The folder is `/etc/automexia/agents` on Linux and other Unix systems,
`/Library/Application Support/<application id>/agents` on macOS and
`%ProgramData%\Automexia\Terminal\agents` on Windows, overridable with
`--managed-dir`. No new `[agents]` setting exists, so a person cannot turn the
policy off from their configuration.

Keys: `agent policy keygen` writes the secret key as a private file and a trust
file; `agent policy sign` writes the deployable folder and refuses to sign with
a key the folder's `trusted-keys.toml` does not list; key rotation works by
listing both keys until every policy is re-signed. The signing key is the one
secret in the system and is never read by the board.

Dependencies: `ed25519-dalek` and `sha2`, both already in the workspace and
already used to verify extension packages; `getrandom` for key generation in the
application only.

### `agent audit export`

Streams the log (rotated files first) as JSON lines, byte for byte, or as CSV.
By default the whole chain is verified first and nothing is written if it is
broken; the export stops at the last verified record, so records a running
board appends meanwhile are not exported unchecked. Filters by time, agent,
decision, event and pane produce a subset, which the summary says cannot be
verified as a chain on its own. CSV cells that a spreadsheet could read as a
formula get a leading apostrophe. Files are written privately and atomically,
and an existing file is never replaced without `--force`. `--no-verify` exists
for examining a damaged log and the summary says the log was not verified.

## Consequences

- Operators get one command that explains a silent setup, and teams get a way
  to enforce a floor of rules that a person cannot lower.
- The library gains a process adapter (`SystemGit`). It is confined to the
  `worktree` module and the crate documentation says so.
- Managed policy adds a reload path in the host: three small files are
  re-checked every two seconds by modification time and size, as the rule file
  already is.
- OpenTelemetry-style export, remote attestation, rollback protection and
  in-window cards are not part of this change.

## Evidence

Library tests cover each command's states: the doctor for every grade and
every optional piece missing; worktree planning against a scripted Git and the
whole lifecycle against a real isolated Git; policy signing, verification,
tampering, key confusion, folder faults and layering properties (never more
permissive than either layer); and export ordering, rotation, filters, tamper
refusal, CSV safety and time parsing with property tests. The host tests cover
reload, tampering while running and fallback. Benchmarks measure layering,
signing, verification, folder reload, export and diagnosis.

Not yet verified natively: Windows file-permission inspection (not
implemented), macOS, WSL and real agent sessions with a managed policy in
force. These must be run and reported before the feature is described as
supported there.
