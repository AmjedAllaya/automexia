# ADR 0108: The agent workspace is a first-party extension

Status: Accepted. Delivery is staged; the table at the end says which stage is
in source. Builds on [ADR 0035](0035-core-domain-and-optional-extension-ownership.md),
[ADR 0102](0102-agent-workspace.md) and [ADR 0103](0103-agent-workspace-operator-tools.md).

## Context

ADR 0102 and ADR 0103 put the agent workspace (agent panes, approvals, rules,
the audit log and the operator tools) in a library crate at the repository
root, and put its seam in the application: about 3,300 lines of path, pane
environment and command-line code, an `Agent` variant in the core command enum,
an `[agents]` table in the core `Config`, a settings group, and calls on the
pane creation path.

ADR 0035 says core owns VT state, PTY and process lifetime, input, panes and
tabs, configuration and stable broker contracts, and that cohesive optional
behavior with its own authority and dependency footprint belongs to an
extension with a bounded lifecycle, explicit disable behavior and failure
isolation. The agent workspace is that kind of feature: it reads and writes
files outside the terminal's own state, starts `git`, edits other programs'
hook settings on request, and pulls in `ed25519-dalek`, `sha2`, `glob` and
`toml`. It should not be part of the core terminal.

## Decision

1. **One extension crate.** The crate lives in `extensions/agent-workspace` and
   keeps the package name `automexia-agent-workspace`, so the lock file,
   benchmark names and CI selectors do not change. It exports `ID`
   (`automexia.agent-workspace`) and a `MANIFEST` with `default_enabled: false`
   and the least authority it needs (`FilesystemRead`, `ProcessSpawn`). It has
   no network authority and opens no socket.
2. **Core keeps only generic hosting points that name no agent.** Each is a
   small contract in `automexia-extension-api`, validated by the application:
   - *Pane environment contribution.* An extension declares the variable names
     it owns and, for a new pane, returns a bounded list of variables. The
     application accepts only declared names in the `AUTOMEXIA_` namespace,
     applies them, merges `WSLENV` for the ones that ask to cross into WSL, and
     clears inherited copies at startup. The extension never edits the launch
     environment.
   - *Extension commands.* A registry maps a command name to an extension entry
     point. The core command enum has one variant for all of them instead of one
     per extension.
   - *Extension configuration table.* The core configuration keeps unrecognised
     top-level tables as opaque, bounded data. The extension that declares a
     table validates it with its own strict schema. A malformed table disables
     that extension and reports a diagnostic; it no longer fails the whole
     configuration.
3. **No behavior change for users.** These are persisted outside Automexia and
   do not change:
   - the command `automexia agent hook --agent <id>` that hooks already
     installed in Claude Code and Codex settings run, and every other
     `automexia agent` subcommand;
   - the `AUTOMEXIA_AGENT_*` environment variable names and values;
   - `[agents] enabled` and `[agents] on-error` with their current meaning.
     An explicit extension toggle wins; with none, `[agents] enabled = true`
     still enables the extension. No file is rewritten on upgrade, and
     `on-error = "deny"` is read from the same table so fail-closed is never
     dropped.
4. **Hot paths stay clear.** Pane creation reads a snapshot that is resolved
   before the first pane and refreshed when the extension is toggled. It does no
   file access per pane. Input, PTY, resize and render paths are untouched.
5. **No new capability variant.** Writing an agent's hook settings happens only
   when the user runs `automexia agent hooks install`, with a backup. A distinct
   filesystem-write capability would change the pinned ecosystem contract and is
   out of scope.

## Alternatives considered

- *Leave the crate at the root and keep the seam in the app.* This is the state
  that prompted the decision: the optional feature's types and commands sit in
  core, and the crate has no manifest, no catalog entry and no enable state.
- *Move the command to a new prefix such as `automexia ext agent`.* Rejected:
  hooks already written into users' agent settings call `automexia agent hook`,
  and an older or renamed command would make agents unusable.
- *Give the extension its own configuration file.* Rejected: it would fork the
  place users already edit and break `[agents]` in existing files.
- *Read the extension's table from the core `Config` typed field.* Rejected: it
  keeps agent types in `rio-backend`, which is the dependency direction ADR 0035
  forbids.

## Delivery stages

| Stage | Change | State |
|---|---|---|
| 1 | Move the crate to `extensions/agent-workspace`, add `ID` and `MANIFEST` | In source |
| 2 | Add the generic pane environment and extension command contracts and the application registry | Planned |
| 3 | Move the application seam into the extension and use the generic points | Planned |
| 4 | Move `[agents]` out of the core configuration, register the manifest in the catalog, document enablement | Planned |

Each stage is a separate pull request that keeps `automexia agent` and the hook
contract working.

## Consequences

- After stage 4 the terminal core contains no agent type, command, setting or
  environment name, and the feature can be disabled or compiled out like the
  other extensions.
- The extension gains `clap` as a dependency for its command line, and the
  `amx` console launcher links it.
- Documentation and assurance entries that named the old directory now name
  `extensions/agent-workspace`.

## Evidence

Stage 1 changes no behavior. The crate's 261 tests pass from the new location,
the manifest has its own tests (non-activated, no network authority, version
follows the package), and the repository validators and architecture check pass.
Native Windows, WSL and macOS evidence is unchanged from ADR 0102 and is not
widened by this decision.
