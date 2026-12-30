# ADR 0102: Agent workspace

Status: Implemented in source; native evidence for Windows, WSL and each agent
is platform-specific and reported separately.

## Decision

Automexia follows AI coding agents that run in its panes (Claude Code and
Codex) and lets the user approve or deny a risky agent command in one place.
The first version has three parts:

1. **Agent panes.** Each pane an agent reports from has a state: working,
   waiting for the user, finished or failed. Agents tell Automexia their state
   through their documented hook systems, so Automexia does not read terminal
   output or guess from process names.
2. **Approvals.** An agent's permission hook asks Automexia. A rule file can
   allow, deny or ask. Anything not decided by a rule becomes a card the user
   answers. A question that is not answered in time goes back to the agent's
   own prompt.
3. **Audit.** Every request, decision and its source is appended to a
   hash-chained log.

The feature is off by default (`[agents] enabled = false`) and installs nothing
into an agent's settings until the user runs `automexia agent hooks install`.

## Structure

The behavior lives in a private library, `automexia-agent-workspace`, in a
ports-and-adapters layout:

- The **domain** is pure: agent identity and detection, hook events, tool
  calls, the command reader, the rule set and risk heuristics, the approval
  queue and the per-pane state machine. It reads no clock and touches no file.
- **Ports** are `AuditSink` and `Clock`. Everything that varies by agent is one
  `AgentAdapter` each (wire format, hook registrations, settings location),
  chosen by `adapter_for`.
- **Adapters** are the filesystem spool, the audit file, the hook installer and
  the board's text rendering.
- The **application layer** (`Workspace`, `Host`, `run_hook`) wires these
  together and is tested without threads or sleeping.

The application crate adds only a thin seam (`automexia::agent_workspace`):
where state lives, the identity of each pane, the environment a new pane
receives, and the `automexia agent` command line. A terminal pane's input,
PTY, resize and render paths are untouched. Creating a pane adds four
environment variables, and only when the setting is on.

Reuse over invention: rule semantics follow the permission rules that Claude
Code and other agents already use; paths are matched with the `glob` crate;
hashes use `sha2`; the rule file is TOML read by the `toml` crate with unknown
keys rejected.

## Why files, not a socket

Hook processes run in the agent's environment, which may be a different
operating system from Automexia (a Windows Automexia and an agent in WSL, or
the reverse). A TCP port needs a listener, authentication and a firewall
decision. A Unix socket does not cross to Windows. A directory of small files
crosses both through `WSLENV` path translation, needs no listener, has only the
trust boundary of the directory permissions (mode 0700 on Unix; the profile ACL
on Windows), and degrades to "nobody home" when Automexia is not running.

The spool holds one `req/<id>.json` per question, one `res/<id>.json` per
answer, a `host.json` heartbeat and a `state.json` snapshot. Writes are
temporary file plus rename. Identifiers are 32 hexadecimal characters, so a name
can never leave its directory. Every file read is bounded, oversized or
malformed files are deleted, and files older than fifteen minutes are swept.

## Hook semantics and failure

- `PermissionRequest` is the approval point. `PreToolUse` can only deny (rule
  match) and audit, so a rule can never silently allow what the agent would
  have asked about.
- "No opinion" is empty standard output with exit code 0. The agent then shows
  its own prompt. This is the answer whenever Automexia is not running, cannot
  be reached, times out, or does not understand the event.
- The hook command always exits 0. Claude Code reads exit code 2 as "block",
  and an older Automexia that lacks the command would otherwise make agents
  unusable. `[agents] on-error = "deny"` is the opt-in for people who want
  fail-closed behavior; it needs a board running whenever an agent works.
- The wait for an answer is bounded below the agents' hook time limit.

## Policy

Precedence is deny, then ask, then allow, then the file's default. Deny and ask
rules match their words anywhere in a command, including inside `bash -c`,
`sudo` and `env`. Allow rules match only the start of every part of a command
and never on constructs the command reader cannot follow (substitution,
redirection to files, here-documents, subshells, leading assignments). A fault
in reading a command therefore falls toward asking the user, not toward
allowing. Rules are a guardrail, not a sandbox, and the guide says so.

## Audit

Records form a SHA-256 chain with a sequence number, so a change, removal or
reordering inside the retained log is detected by `automexia agent audit
verify`. One writer owns the log through an exclusive file lock. Rotation keeps
the chain across files, recovers from a crash between its two steps and prunes
the oldest files (default 32 MiB by 16 files). Commands and paths are recorded
after secrets are removed. A failure to write an audit record is counted and
shown, and never changes an approval decision. The log does not defend against
someone who can rewrite every file consistently; that needs an external anchor
and is out of scope.

## Compatibility and evidence

The `[agents]` table is new and optional; older configuration needs no
migration. The spool protocol carries a version, and the library rejects
unknown versions and unknown fields. Hook formats were checked against each
vendor's documentation and are read defensively: an unexpected shape yields
"no opinion".

Unit and property tests cover the command reader, policy precedence and
bypass attempts, the approval queue, the state machine, the spool under hostile
files, the hook against a fake host, installer idempotence and uninstall, and
the audit chain including tampering, rotation and recovery. The application
seam is tested for state paths, pane identity, environment merging and `WSLENV`.

Not yet verified natively: a Windows Automexia serving an agent in WSL, the
Windows console launcher carrying a hook's pipes, the exact Codex `apply_patch`
input shape, and real agents end to end on each platform. These must be run and
reported before the feature is described as supported on those paths.

## 2026-12-22 amendment: interrupted turns and event coverage

Hook formats were checked against both vendors' current documentation. Their
approval answers and the Codex `apply_patch` input still match what the adapters
send and read. Two things were missing.

A turn the user interrupts ends with an `Interrupt` event, not with `Stop`, so a
pane could show `working` until the next prompt or the six-hour silence expiry.
Both agents now register `Interrupt`; the pane goes to `idle`. When a turn ends
by `Stop`, `StopFailure`, `Interrupt`, `SessionStart` or `SessionEnd`, any
approval card of that pane is withdrawn, because the agent no longer waits for
it. The hook that waited gets "no opinion", the audit log records the card as
`defer` with source `cancelled`, and an interrupt is recorded as
`turn.interrupted`. Other panes and ordinary events leave cards alone.

Claude Code also sends notifications when a tool asks the user a question
(`elicitation_dialog`, `elicitation_url_dialog`) or a background agent needs
input (`agent_needs_input`); these now count as waiting for the user like a
permission or idle prompt. Codex gives `SessionEnd` and `Interrupt` hooks one
second by default and at most three, which a hook that first starts PowerShell
can exceed; the installer now writes `timeout = 3` for those two. Codex has no
hook for a failed turn or a question, so its panes cannot show `failed` or a
question; this is stated in the user guide.

The new event kind is added to the spool vocabulary without a protocol version
change: an older host that reads a request with an unknown kind rejects that one
request and counts it, and the hook has already answered "no opinion". Existing
installs pick up the new hooks by running `automexia agent hooks install` again;
`automexia agent doctor` reports the missing ones. This is covered by unit tests
only; real agent sessions have not been run, see the evidence section.

## 2026-12-22 amendment: alerts from the board

The board already knew when a card waited, but nothing told the person unless
the board was the pane in front. It now writes standard terminal sequences that
Automexia already understands, so no core change or new hosting point was
needed: a window title with the number of waiting cards (OSC 2), a bell, and a
desktop notification request (OSC 777, ADR 0111). The core still decides
whether to show a requested notification (window in the background, at most
three in five seconds, `notifications.from-output` off switch). A card is
announced once; answering or expiry updates the title only. The text is the
agent's display name and a bounded, sanitized tool name, never a command, path
or directory, and `;` and control characters are removed so it cannot end its
sequence or add parameters. Nothing is written unless the board draws to a
terminal, and `--no-alerts` turns all three off.

One-key answers were considered and not built. Reading single keypresses needs
raw terminal mode on every platform, and a stray `a` typed into the wrong pane
would approve a command. The line plus Enter stays the deliberate confirmation.

A card drawn by Automexia itself, outside any pane, would need a new hosting
point in the extension API, a renderer overlay with keyboard, mouse and
accessibility handling, and the footer exception ADR 0008 forbids. It is still
open and still needs native rendering evidence; see Follow-ups.

## 2026-12-22 amendment: guided setup

Connecting an agent took five manual steps. `automexia agent setup` runs the
existing ones in order: it finds each agent's program on the `PATH`, plans the
hook installation exactly as `hooks install` does, plans a starter rule file
only where none exists, prints that list, and asks before writing. It adds no
new way to edit a settings file: the same installer, the same backup, and a
file that is not valid JSON is reported and left alone while the other agents
are still connected. Without a terminal it refuses to write unless `--yes` is
given, so a script cannot change files by accident; `--dry-run` never writes. An
agent that is not found is skipped unless named with `--agent`, because
changing the settings of a program that is not there helps nobody. The
workspace being off does not stop setup, it only adds the way to turn it on to
the list of next steps.

The flow takes the machine as a value (search path, settings locations,
whether a person can answer), so its tests describe a machine in a temporary
folder and never touch the real one. It still has not been run against real
agent settings on Windows, macOS or inside WSL.

## 2026-12-22 amendment: real-session workflow

The unit tests above cannot show that a vendor's agent accepts the installed
configuration and obeys the answer, so a manual workflow, `Real agent sessions`,
starts the real Claude Code and Codex on Linux, Windows and macOS. The owner chose
API-key sessions on hosted runners over a session on their own computer: nothing
runs on a workstation, the agents run in a throwaway configuration folder, and
each vendor key reaches only the step and the process of its own agent. The
workflow is manual because it spends credit, and the owner-only condition keeps
a fork from starting it.

Each agent runs four sessions with one `mkdir` call, under rules that allow it,
deny it, or leave it to a card that the test approves or denies. The result is
read from three witnesses that do not depend on one another: the marker folder,
a trace written by the hook process (what the agent sent and was answered), and
the audit log, which must verify. The hook is an example target in this crate
that calls the same `hook::serve` as `amx`, so the run needs no application
build. Claude Code documents that a `PermissionRequest` hook answers a prompt
in `claude -p`, so its card path is required; Codex documents no approval in
`codex exec`, so that path is only observed until a run shows what happens.

No run has been made yet. The "Not yet verified natively" list above stands until
one passes; then this section records the date, agent versions and platforms.

## 2026-12-23 amendment: plans and notes

- A `PermissionRequest` for Claude Code's `ExitPlanMode` carries the plan on its
  card, bounded to 16 KiB. Claude Code acts on an approval of it only when the
  answer returns the tool's input as `updatedInput`, so the hook process keeps
  that input and echoes it; it is never sent to the host or written to the spool.
- Approving a plan starts work, so an allow rule cannot do it: the person
  answers the card. Deny rules and the timeout behave as for any call.
- A denial can carry the person's words, which reach the agent as the reason.
  They are not written to the audit log.
- The plan is shown as written, except that values assigned to secrets and
  passwords in addresses are hidden. It is not written to the audit log.
- Verified against the documented hook format and reported behaviour of current
  Claude Code, not yet against a live planning session.

## 2026-12-23 amendment: shared files

The host remembers, for each pane's current session, up to 128 files its file
tools set out to write, from the tool call event, and reports a file that two
panes share. Nothing reads the file system, and shell commands are not parsed for
writes. The list is in memory and the published state only, not the audit log.

## 2026-12-23 amendment: checkpoints

The hook saves the project before each prompt (`UserPromptSubmit` for both
agents), without the board, because that is the one moment both agents report
before they change files.

- A checkpoint is a commit of the working tree written through a copy of the
  index, so HEAD, the index and the files are not touched. Git is already needed
  for worktrees, deduplicates the content and works the same on every platform;
  a copy of the folder would cost space in proportion to the project and would
  need its own restore logic.
- References live under `refs/automexia/checkpoints/`, not `refs/worktree/`:
  `git gc` run in one worktree was found to delete objects that only another
  worktree's `refs/worktree/` pointed to.
- Secrets and very large new files are not copied, so restore only overwrites a
  file whose current content is in the object database, and only creates a file
  where nothing is in the way.
- It is on with the workspace and off with `checkpoints = false`. It is bounded
  by a ten-second budget, 50 checkpoints per worktree and limits on new files. A
  failure never blocks the agent.

## 2026-12-23 amendment: sending a command to an agent

The hook notes which agent works in its pane, as a small file in the spool,
with or without a board. The application reads it only when the person chooses
**Send to agent**. Process names were not used: they are not available on
Windows and an agent run through a JavaScript runtime does not carry its name.

The text is pasted and never submitted, only into a program that asked for
bracketed paste, with control characters removed. With no single target it is
copied instead of guessing which agent should get it.

## Follow-ups

An approval card inside the window needs a decision about the footer, which is
read-only by ADR 0008, and native rendering evidence. The library already
publishes a state snapshot that such a surface can read. Detecting agents by
process name alone, for agents without hooks, can reuse `AgentKind::detect`.

## 2026-12-29 amendment: Qwen Code and Copilot CLI

Two more agents report through documented hooks that can answer an approval, so
each is one more adapter and nothing else in the domain changes.

- **Qwen Code** uses Claude Code's hook file shape and answers. Its tool names
  are mapped to Claude Code's, so one rule file covers both. Its hooks are
  cancelled after 60 seconds unless told otherwise, so the approval hook asks
  for 600.
- **GitHub Copilot CLI** reads a file of its own under `hooks/`, lists handlers
  without matcher groups and states a format version. The events are registered
  under their `PascalCase` names, which makes the payload match Claude Code's;
  the answers are Copilot's (`behavior`, `permissionDecision`). Its default hook
  limit is 30 seconds, so the approval hook asks for 600. It asks the approval
  hook before its own allow rules, so it can raise a card for a call Copilot
  would have allowed. That is stated in the user guide instead of being hidden
  by answering differently from the other agents.
- Saved sessions are read only for Claude Code and Codex. History and usage
  leave the others out, and refuse them by name, so that nothing reads as "no
  sessions".
- Gemini CLI was not added: its hooks can block a call but cannot approve one.
- An older host rejects a request from an agent it does not know and counts it,
  and the hook has already answered "no opinion".

The formats were checked against both vendors' documentation and are covered by
unit tests only. No real session of either agent has been run.

