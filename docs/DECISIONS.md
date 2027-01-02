# Public architecture decision index

This index lists decisions needed to understand the public free terminal.
Unreleased advanced and commercial ADRs are maintained privately and are not
listed or summarized here.

| ADR | Public decision |
|---|---|
| [0001](adr/0001-standalone-product-boundary.md) | Standalone product identity and boundary |
| [0002](adr/0002-non-destructive-config-migration.md) | Non-destructive configuration migration |
| [0003](adr/0003-extension-capability-and-threading.md) | Extension capability and threading boundary |
| [0004](adr/0004-native-persistent-operational-chrome.md) | Native persistent terminal chrome |
| [0005](adr/0005-storage-bounded-build-workflow.md) | Storage-bounded contributor workflow |
| [0006](adr/0006-prompt-context-and-workspace-actions.md) | Bounded prompt context and session actions |
| [0007](adr/0007-pane-local-session-tabs.md) | Pane-local tabs with independent PTYs |
| [0008](adr/0008-pane-local-operational-footer.md) | Passive pane-local footer |
| [0009](adr/0009-launch-time-shell-provisioning.md) | Launch-time shell integration |
| [0010](adr/0010-ghostty-keyboard-compatibility.md) | Explicit keyboard compatibility |
| [0011](adr/0011-restore-automexia-keyboard-defaults.md) | Automexia keyboard defaults remain primary |
| [0012](adr/0012-first-party-ssh-and-session-launch-boundary.md) | System OpenSSH and terminal session ownership |
| [0013](adr/0013-renderer-independent-accessibility-model.md) | Renderer-independent accessibility semantics |
| [0014](adr/0014-explicit-bounded-image-quick-look.md) | Explicit bounded local image preview |
| [0015](adr/0015-shell-native-completion-and-typed-quick-actions.md) | Shell-native completion and explicit insertion |
| [0016](adr/0016-final-artifact-release-trust.md) | Final-artifact release trust |
| [0017](adr/0017-session-only-shell-integration.md) | Session-only shell integration by default |
| [0018](adr/0018-terminal-first-remote-operations.md) | Terminal-first system remote interoperability |
| [0019](adr/0019-acyclic-owned-crate-dependencies.md) | Acyclic owned-crate dependencies |
| [0020](adr/0020-hybrid-build-wrap-adopt-boundary.md) | Build, wrap, and adopt boundary |
| [0026](adr/0026-versioned-ghostty-keybinding-profiles.md) | Versioned compatibility profiles |
| [0027](adr/0027-redacted-compatibility-inspector.md) | Redacted compatibility inspector |
| [0028](adr/0028-bounded-parked-pty-topology-history.md) | Bounded closed-tab topology history |
| [0031](adr/0031-versioned-hosted-ci-and-repository-protection.md) | Hosted CI and repository protection |
| [0035](adr/0035-core-domain-and-optional-extension-ownership.md) | Core terminal and optional extension ownership |
| [0036](adr/0036-application-owned-runtime-user-preferences.md) | Application-owned appearance preferences |
| [0037](adr/0037-public-binary-release-distribution.md) | Public binary release distribution |
| [0038](adr/0038-owned-pty-trees-and-broadcast-shutdown.md) | Owned PTY trees and broadcast-first shutdown |
| [0039](adr/0039-content-addressed-development-cache.md) | Content-addressed development cache lifecycle |
| [0040](adr/0040-owner-authorized-linux-releases.md) | Owner-authorized Linux Early Access releases |
| [0045](adr/0045-exact-parked-session-removal.md) | Exact parked-session removal and restoration |
| [0049](adr/0049-grouped-command-discovery-and-pane-shortcuts.md) | Grouped command discovery (pane chords superseded by 0051) |
| [0051](adr/0051-mnemonic-pane-shortcuts-and-honest-discovery.md) | Mnemonic pane shortcuts, shortcut-family audit and effective discovery |
| [0053](adr/0053-effective-rust-toolchain-identity.md) | Explicit compiler selection and verified MSRV |
| [0055](adr/0055-session-local-prompt-discovery.md) | Session-local Kubernetes prompt discovery and bounded guest reads |
| [0058](adr/0058-bounded-colour-setup.md) | Bounded colour setup without temporary allocations |
| [0059](adr/0059-wrapped-command-information.md) | Shared display-only command-information wrapping |
| [0060](adr/0060-focused-core-table-output.md) | Focused core table output and bounded read-only navigation |
| [0061](adr/0061-keyboard-hyperlink-review.md) | Bounded keyboard hyperlink review and deliberate activation |
| [0062](adr/0062-explicit-google-search-command.md) | Explicit one-shot Google search and session-local command helpers |
| [0063](adr/0063-explicit-browser-search-routing.md) | Bounded multi-provider and official-documentation browser searches |
| [0064](adr/0064-bounded-explicit-local-tools.md) | Bounded local search, offline examples and native/WSL process ownership |
| [0065](adr/0065-explicit-directory-handoff.md) | Explicit directory-only desktop handoff and supervised WSL resolution |
| [0066](adr/0066-explicit-editor-file-handoff.md) | Explicit file-and-position handoff to a configured desktop editor |
| [0067](adr/0067-local-repository-browser-navigation.md) | Offline Git remote resolution and explicit repository browser navigation |
| [0068](adr/0068-safe-windows-pipe-buffer.md) | Safe bounded Windows pipe buffer ownership |
| [0069](adr/0069-transactional-unix-pty-launch.md) | Transactional Unix PTY launch and owned native records |
| [0070](adr/0070-validated-startup-configuration.md) | Validated startup environment and no-overwrite starter creation |
| [0071](adr/0071-validated-windows-launch-boundaries.md) | Checked Windows launch geometry, arguments and environment |
| [0072](adr/0072-resolved-terminal-palette.md) | Resolve configured terminal colors before rendering |
| [0073](adr/0073-bounded-extension-worker-retirement.md) | Bounded extension worker retirement and native join acknowledgement |
| [0074](adr/0074-channel-registration-publication.md) | Channel registration publication and pending wakeup ordering |
| [0075](adr/0075-owned-bundled-conpty-loader.md) | Restricted bundled ConPTY loading and owned module lifetime |
| [0076](adr/0076-quick-actions-owned-retirement.md) | Quick Actions cancellation and owned worker retirement |
| [0078](adr/0078-inline-header-table-presentation.md) | Inline header tables with bounded cell wrapping and source mapping |
| [0079](adr/0079-shared-settings-and-presentation-preferences.md) | Shared Settings catalogue and application-owned presentation preferences |
| [0080](adr/0080-installed-package-settings-projection.md) | Installed package settings projection and isolated preference writes |
| [0081](adr/0081-kubernetes-status-capability-boundary.md) | Kubernetes status capability boundary |
| [0094](adr/0094-shell-word-deletion.md) | Shell-owned word deletion |
| [0095](adr/0095-application-performance-observation.md) | Separate application performance observation |
| [0113](adr/0113-weekly-release-train.md) | Weekly release train: trunk-based, approved by a person, unsigned alpha first |
| [0114](adr/0114-in-app-updates.md) | One-click in-app updates: isolated helper, pinned signing keys, rollback, always a click |
| [0115](adr/0115-ssh-host-shortcuts.md) | SSH shortcuts on Quick Actions: the Connection Hub owns hosts, a shortcut keeps only an identifier |
| [0117](adr/0117-command-spacing.md) | Display-only blank lines around commands, the information bar and the completion time |
| [0118](adr/0118-program-clipboard-writes.md) | Write-only program clipboard access, off by default |
| [0119](adr/0119-git-screen-extension.md) | Keyboard Git screen as a first-party extension that runs the installed Git, with recorded undo |
| [0120](adr/0120-table-mode-in-place.md) | Table mode works on the table where it is, from one shortcut |
| [0121](adr/0121-workspace-areas-and-cleanup-decisions.md) | Workspace areas, ratchets and cleanup decisions |
| [0122](adr/0122-reviews-extension.md) | Pull request reviews as an off-by-default extension that reads GitHub through the GitHub CLI |
| [0123](adr/0123-chats-extension.md) | Saved AI chats as a first-party extension that reads the services' export files |
| [0124](adr/0124-merge-requests-through-glab.md) | GitLab merge requests in the same review screen, read through the GitLab CLI |
| [0125](adr/0125-azure-devops-through-az.md) | Azure DevOps pull requests in the same review screen, reached through the Azure CLI |
| [0126](adr/0126-ai-app-connector.md) | AI apps read reviews, draft comments and save chats through a server that cannot post |
| [0127](adr/0127-program-status-osc-7501.md) | Programs report their status with OSC 7501, and the app only shows it |
| [0128](adr/0128-windows-inline-composition.md) | Automexia draws composing text itself on Windows, so every typing field shows it |
| [0129](adr/0129-approval-cards-in-the-window.md) | Approval cards inside the window through one generic decision hosting point |
| [0130](adr/0130-alerts-for-panes-nobody-is-looking-at.md) | Panes nobody is looking at are marked, and the desktop is told only from the background |
| [0131](adr/0131-vertical-tabs.md) | Vertical tabs with the panes that report |
| [0132](adr/0132-administrator-windows.md) | Open as Administrator opens a marked, separate Windows window |
| [0133](adr/0133-default-terminal.md) | Automexia can be the Windows default terminal, through Windows Terminal's console host |
| [0134](adr/0134-offer-default-terminal.md) | Automexia asks to be the default terminal, and can be it on Linux and macOS as well |
| [0135](adr/0135-servers-from-the-prompt.md) | `amx connect` opens and saves servers from the prompt; the person runs it, so the managed launch stays off |
| [0136](adr/0136-direct-quick-action-insert.md) | Choosing an ordinary Quick Action puts it on the prompt; what needs a check is shown first |
| [0137](adr/0137-most-used-quick-actions-first.md) | The Quick Actions list starts with pinned and most used actions; use is kept locally, without commands |
| [0138](adr/0138-one-command-on-many-servers.md) | `amx connect` runs one command on a list or a tag, with one OpenSSH client for each server |
| [0139](adr/0139-jump-hosts-and-key-files.md) | A saved server holds its jump hosts and the path of a key file, without a change of the file format |
| [0141](adr/0141-type-into-every-pane.md) | What is typed can go to every pane of a tab at once, always marked on screen |
| [0142](adr/0142-hosts-of-the-ssh-settings.md) | `amx connect` lists the hosts of `~/.ssh/config` beside the saved servers and opens them by name alone |
| [0143](adr/0143-import-servers.md) | `amx connect import` asks a cloud's own command or reads a list, shows the servers and saves them in one write |
| [0144](adr/0144-servers-side-by-side.md) | Servers marked in the SSH picker get a pane each in a new tab, with their commands waiting at the prompts |

## When an ADR is required

Add or supersede an ADR when a public change affects dependency direction,
persistence, process/thread ownership, capabilities, protocol interpretation,
compatibility, accessibility, or a long-lived resource invariant.

Private feature decisions are created and reviewed outside the public
documentation tree until an explicit publication decision.

## D0 traceability

D0 is governed by ADR 0012 and preserves the split between application-owned
terminal sessions and system OpenSSH-owned network and credential authority.

## SSH planning boundary record

[ADR 0086](adr/0086-nonexecuting-ssh-planning-boundary.md) records the current
non-executing implementation and is proposed for review. It does not approve
managed SSH activation or change structured-action execution policy.

## Reviewed shell-input workflows

[ADR 0091](adr/0091-reviewed-quick-action-workflows.md) extends the existing
Quick Action store and palette with visual editing and explicit Run. Ordinary
copy/insertion, exact-launch and connection-hook authority remain separate.

## Agent workspace as an extension

[ADR 0108](adr/0108-agent-workspace-extension.md) makes the agent workspace a
first-party optional extension under `extensions/agent-workspace`. Core keeps
only generic hosting points that name no agent, and hooks already installed in
agent settings, the `AUTOMEXIA_AGENT_*` variables and `[agents]` keep working.
The application's agent code (paths, pane variables and the `automexia agent`
command line) now lives in the extension's `integration` module and reaches the
application only through `HostFacts`, a settings handle and the two hosting
points.
Like the other optional extensions it is listed in the extension list, starts
off and is turned on or off there; an explicit choice wins and `[agents] enabled`
decides until it is used, so existing configurations keep working.

## Table row actions

[ADR 0110](adr/0110-table-row-quick-actions.md) lets a user-written typed Quick
Action name the columns of a table whose rows it applies to, and fill its
placeholders from the chosen row's cells. The table viewer offers them for the
row under its cursor and hands the row to the existing Quick Actions list.
Cells go through the existing quoting and review, and the action can only insert
or copy, never run.

## Opt-in Git changes marker

[ADR 0105](adr/0105-opt-in-git-changes-marker.md) lets the application, not an
extension, run one bounded, read-only `git status` for a repository that passive
discovery found, only after the user turns the marker on. Passive discovery and
extensions keep no process authority.

## Long table values shown in full

[ADR 0107](adr/0107-show-long-table-values-in-full.md) makes the default inline
table layout show every value: it breaks a long word at its natural separators
and chooses column widths that keep the table short. Clipping with `…` is the
opt-in **One line, clipped** choice, and copied text is always the original.

## Table copy formats and interactive tables

[ADR 0109](adr/0109-table-copy-formats-and-interactive-tables.md) keeps inline
tables as they are and puts interaction in the focused viewer. The viewer can
copy a table as plain text (the default), TSV, CSV, Markdown or JSON, always
from the terminal's own cell text. The viewer is also an explorer: a cursor,
sort by the shape of a column's values, a filter, marked rows, copy of a cell,
rows or a column, and insert at the prompt without Enter. Column actions need a
recognized header, and the 256-row capture limit is unchanged.

## General output structure

[ADR 0106](adr/0106-general-output-structure-engine.md) gives ordinary command
output one tool-agnostic structure engine: it classifies the shape of plain
output rows and paints only default-styled cells with a theme-aware palette. It
never rewrites, reflows or changes copied text, and it can be turned off.

## Named places for directory changes

[ADR 0112](adr/0112-named-places-for-directory-changes.md) adds `amx cd <place>`:
the helper resolves a named folder from the platform's own answers and each
integrated shell enters it. It stores nothing and adds no startup or prompt work;
a learned, history-based jump is a separate opt-in decision. A `[places]` table in
the user `amx.toml` adds names of your own, read only when the command runs; an
unusable file leaves the built-in places working and says so.

## WSL resource profiles

[ADR 0116](adr/0116-wsl-resource-profiles.md) keeps keep-warm as it is and adds
opt-in Balanced, Fast and Low memory profiles to Settings for the memory the
running WSL virtual machine holds. A profile writes only its own keys to
`.wslconfig`, after confirmation and with undo, and never restarts WSL.
An amendment to [ADR 0101](adr/0101-wsl-sign-in-warm-up.md) lets a person limit
how long keep-warm holds WSL after Automexia closes; until sign-out stays the
default.

## Command spacing

[ADR 0117](adr/0117-command-spacing.md) lets people add up to four blank lines
between commands, under the information bar and above the completion time. The
lines are only drawn, from OSC 133 prompt marks; the terminal grid, shell bytes
and copied text are unchanged. Storing the choices moves preferences to schema 18.

## Table mode in place

[ADR 0120](adr/0120-table-mode-in-place.md) replaces the focused viewer's card
with table mode: **Ctrl+Shift+X** puts a cursor on the table where it already is
in the pane, recognizes which table is meant, and lists what the current cell
allows. Capture limits, copy contracts and the read-only rule are unchanged, and
nothing runs while it is closed.
