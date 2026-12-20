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
| 2 | Add the generic pane environment and extension command contracts and the application registry | In source |
| 3 | Move the application seam into the extension and use the generic points | In source |
| 4 | Move `[agents]` out of the core configuration; the extension reads its own table | In source |
| 5 | List the manifest in the extension catalog with an on/off switch; an explicit switch wins and `[agents] enabled` still decides until it is used | In source |

Each stage is a separate pull request that keeps `automexia agent` and the hook
contract working.

## Stage 3: how the extension connects to the application

The roughly 3,300 lines that were the application's agent seam now live in the
extension's `integration` module, and the application contains no agent type,
command or environment name outside one binding file.

- **Facts, not imports.** The extension needs five things from the host: its
  configuration-home variable name, its application identity and command name
  (they pick the state folder), where the configuration directory is, the
  terminal width, and whether the configuration turns the workspace on. The
  application passes them as a `HostFacts` value of plain data and function
  pointers. The extension imports nothing from `rio-backend` or the
  application, and its tests run against a made-up host.
- **Settings through a handle.** The application copies the `[agents]` section
  into a shared `SettingsHandle` whenever it applies a configuration (window
  creation, reload, a new split). A new pane reads the latest copy from memory.
  This copy is the one temporary link to the core `Config`; stage 4 removes it
  by letting the extension read its own table.
- **Pane variables.** The extension declares `AUTOMEXIA_AGENT_SPOOL`, `_PANE`,
  `_ON_ERROR` and `_CLI` as assigned (cleared at startup) and `_DEBUG` as the
  person's switch (forwarded into WSL, never set and never cleared). Paths
  cross into WSL with `/p`; the others are copied. This is the same set of
  names, values and `WSLENV` entries as before the move.
- **Command line.** The extension parses its own arguments with clap, prints
  its own help (wrapped by the application's help presenter so it matches the
  rest of the program) and returns the exit code. A failure still prints one
  `Error: ...` line and exits with 1; a usage mistake exits with clap's code 2.
  The command word must be the first argument, as in the hooks users have
  installed and in every documented example.
- **`amx` fast path.** The console launcher calls the extension's `serve_hook`
  for exactly `agent hook --agent <id>` and forwards everything else, so a hook
  still starts without loading the desktop image.
- **Dependencies.** `clap`, `dirs`, `getrandom` and `tracing` move into the
  extension's own footprint. The application still uses them for other
  features, so the lock file only gains the extension as a new dependent.

## Stage 4: the extension reads its own table

`rio-backend` no longer has an `Agents` type or an `agents` field. The core
configuration keeps every unrecognised top-level table as opaque data
(`ExtensionTables`: tables only, at most 32, never written back by the core).
The extension parses `[agents]` with its own `deny_unknown_fields` schema:

- A missing table is the default: off, and `on-error = "defer"`.
- A table that does not fit (a misspelt key, a wrong type, an unknown mode) no
  longer fails the whole configuration, which used to fall back to defaults for
  every setting. The workspace stays off, the reason is logged once and shown by
  `automexia agent status` (`configuration_error` in its JSON), and the rest of
  the file applies. Failing closed is unchanged for a valid `on-error = "deny"`.
- The settings screen still shows the group; its values come from the
  extension's reading of the table.
- `[agents] enabled` and `[agents] on-error` keep their names and meaning, and
  no file is rewritten.

## Stage 5: the extension is listed and switched like the others

Every other first-party extension that the application ships appears in the
extension list (the "Extensions" page of the command palette), starts off, and
is turned on or off there. The agent workspace now does the same, so it follows
the same pattern instead of being enabled only by a configuration key.

- **Catalog.** The extension's `MANIFEST` is in the built-in catalog
  (`automexia/builtins/mod.rs`), with `default_enabled: false` and the same least
  authority as before. The application's inventory, the on/off toggle and the
  install markers (`<config>/extensions/<id>/{installed,disabled}`) are the
  existing ones; nothing in them knows what an agent is.
- **One rule for "on".** The person's explicit choice in the list wins. With no
  choice, `[agents] enabled` decides, so every configuration written before the
  extension had a switch behaves exactly as it did, and nothing is rewritten on
  upgrade. A configuration that turns the workspace on shows as installed in the
  list, and turning it off there writes the `disabled` marker, which then beats
  the file. Removing the marker returns control to the file. A `[agents]` table
  that does not fit still leaves the workspace off, whatever the switch says,
  and `automexia agent status` says why.
- **Where the rule lives.** The extension owns it (`Settings::with_switch`,
  `HostFacts::effective_settings`). The application hands over one plain fact,
  the person's explicit choice read from its extension state, and applies the
  result in memory. The choice is read when a configuration is applied and when
  the switch changes, never when a pane is created, so the pane path still does
  no file access. `automexia agent` reads the same choice, so `status`, `doctor`
  and the panes agree.
- **No new row in Settings.** The extension's own settings already have a page
  (`[agents]`, owned by the extension). The extension projection skips the agent
  workspace, so it does not show the provider-activation notice that belongs to
  provider adapters.

## Consequences

- After stage 4 the terminal core contains no agent type, command, setting or
  environment name. The application's one binding file
  (`automexia/builtins/agent_workspace.rs`) names the extension, and the
  feature stays off until the person turns the extension on in the extension
  list or sets `[agents] enabled = true`.
- The extension gains `clap` as a dependency for its command line, and the
  `amx` console launcher links it. The launcher only calls the hook entry, so
  the command-line code is not on its path.
- Documentation and assurance entries that named the old directory now name
  `extensions/agent-workspace`.

## Evidence

Stage 1 changes no behavior. The crate's 261 tests pass from the new location,
the manifest has its own tests (non-activated, no network authority, version
follows the package), and the repository validators and architecture check pass.
Native Windows, WSL and macOS evidence is unchanged from ADR 0102 and is not
widened by this decision.
