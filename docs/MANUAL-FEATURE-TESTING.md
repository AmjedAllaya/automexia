# Public manual feature-testing guide

This guide covers the free terminal capabilities listed in
[the public feature catalog](FEATURES.md). It intentionally excludes unreleased
advanced features and commercial plans. Their source material is maintained in
the ignored private documentation area.

A passing source test is not a native-platform release claim. Record the exact
commit, operating system, package, display environment, shell, and result for
every manual run.

## Safety rules

- Use an isolated temporary configuration directory and synthetic data.
- Never copy real credentials, hostnames, account IDs, shell history, or
  customer data into evidence.
- Use loopback or disposable test services only.
- Do not test against production systems.
- Stop if cleanup ownership, process identity, or the target path is uncertain.
- Record a blocked or unavailable environment as not run, never as passing.

## Prepare a clean environment

1. Identify the exact source revision or package checksum.
2. Install the prerequisites listed in [Installation](INSTALLATION.md).
3. Create a fresh test profile outside normal user configuration.
4. Run the repository validation commands from [Testing](TESTING.md).
5. Launch Automexia with a supported local shell.
6. Prepare synthetic files containing ASCII, Unicode, combining marks,
   bidirectional text, long lines, and invalid byte sequences where supported.
7. Keep a second terminal available to observe child processes and cleanup.

For visual checks, cover a small window, a normal window, an ultrawide layout,
and a high-resolution display when available. Exercise 100%, 200%, and 300%
scale, light/dark/high-contrast themes, and reduced motion.

## Terminal rendering

### TERM-01 — text, Unicode, and reflow

Print ASCII, emoji, CJK, combining marks, wide glyphs, bidirectional samples,
tabs, and long wrapped lines. Resize repeatedly across narrow and wide layouts.

Expected result: cell widths, cursor positions, selection, and reflow remain
coherent. No stale pixels, panics, or unbounded growth appear.

### TERM-02 — control sequences and alternate screen

Exercise colors, styles, cursor movement, erase operations, hyperlinks, title
updates, and a full-screen program that enters and leaves the alternate screen.

Expected result: supported sequences render correctly; unsupported or malformed
input fails safely; returning from the alternate screen restores the ordinary
terminal without corrupting scrollback.

### TERM-03 — output pressure

Generate sustained bounded output while typing, selecting, searching, resizing,
and switching panes.

Expected result: input remains responsive, queues stay bounded, and closing the
pane stops and joins owned work.

## Sessions, tabs, and panes

### SESSION-01 — local shell lifecycle

Open a local shell, run a command, resize, send interrupt, request EOF, and exit.

Expected result: input order is preserved, exit status is reported, and no
owned child, PTY, handle, or worker survives closure.

### SESSION-02 — windows, tabs, splits, and focus

Create multiple windows, top-level tabs, pane-local tabs, horizontal and
vertical splits. Move focus with the keyboard and pointer and resize dividers.

Expected result: focus and input go only to the selected route. Closing one
surface does not affect unrelated sessions.

### SESSION-03 — fresh and cloned sessions

Create both a fresh split and a session clone using the documented commands.

Expected result: a fresh split uses default launch context; a clone copies only
the documented launch context and still owns an independent PTY.

### SESSION-04 — shutdown

Close panes, windows, and finally the application while shells are idle and
while they are producing output. On Windows, repeat with at least four live
panes or pane-local tabs whose shells are blocked in a long-running command;
time application close from the close request until every shell disappears.

Expected result: shutdown is bounded and all owned descendants and temporary
resources are cleaned up. The four-session Windows case completes within six
seconds on the controlled native fixture; no shell remains after the Automexia
window closes. Other hardware is compared against its recorded same-host
ceiling rather than this development observation.

### SESSION-05 — administrator window (Windows)

As an ordinary user with User Account Control on, change to another folder in a
Command Prompt tab, open the command palette and choose **Open as
Administrator**. Choose No once, then choose it again and accept. In the new
window run `whoami /groups`, then choose **Open as Administrator** again.

Expected result: No opens nothing and reports nothing. Accepting opens one window
titled "Administrator: …" whose tabs start with "Admin:", running Command Prompt
in the configured or home folder, not the folder of the first tab. It lists the
Administrators group as enabled. The second request opens a tab, not a window.
The first window is unchanged and still restores the session at its next start
([ADR 0132](adr/0132-administrator-windows.md)).

### SESSION-06 — default terminal (Windows)

With Windows Terminal 1.22 or later installed, note the "Default terminal
application" in Windows Settings. Run `automexia default-terminal enable`, then
press `Win+R`, run `cmd`, run a script that prints a line and waits, and run a
program as administrator. Resize the window and close it while a program runs.
Finally run `automexia default-terminal disable`.

Expected result: each ordinary program opens in a new Automexia window with its
output, accepts input, follows the window size and ends with the window. The
administrator program opens in the Windows console. After disabling, programs
open as they did before and Settings shows the earlier choice
([ADR 0133](adr/0133-default-terminal.md)).

### SESSION-07 — default terminal (Linux)

On a fresh account with Automexia installed and GNOME, KDE Plasma or Xfce, note
the terminal that the desktop shortcut opens. Start Automexia and wait for the
question; choose **Set as default**. Press the desktop shortcut. Then choose
**Restore previous default terminal** in Settings and press it again. Repeat the
first part and remove the package without restoring.

Expected result: the shortcut opens Automexia, then the earlier terminal, and the
earlier terminal again after the package is removed
([ADR 0134](adr/0134-offer-default-terminal.md)).

### SESSION-08 — default terminal (macOS)

With Automexia in Applications, choose **Set as default** from the question, then
**Use “Automexia Terminal”** in both windows that macOS shows. Double-click a
`.command` script and one downloaded with a browser. Choose
**Cancel**, then run it again with **Run**. Then run
`automexia default-terminal disable`, confirm both windows, and double-click the
script once more.

Expected result: Automexia names the file and asks before running it, says when it
was downloaded, and runs it only after **Run**. After restoring, Terminal opens
it ([ADR 0134](adr/0134-offer-default-terminal.md)).

## Search, selection, and clipboard

### INPUT-01 — search scopes

Search the selected pane and the visible workspace for empty, missing, common,
Unicode, and very long patterns. Continue output while search is active.

Expected result: result counts and navigation match the chosen scope, stale
results are rejected, and dismissing search restores focus.

Turn `Aa`, `ab` and `.*` on and off by pointer, by `Tab` and `Space`, and with
their Alt shortcuts (Cmd+Option on macOS).

Expected result: the highlights and count change at once, text such as `a.b` or
`(x` is found as typed with `.*` off, and no key reaches the shell.

### INPUT-02 — keyboard and pointer selection

Select forward and backward across wrapped lines, wide glyphs, and scrollback.
Repeat with keyboard-only and pointer-only input.

Expected result: selected text matches terminal cells without splitting a
grapheme. Selection never becomes terminal input automatically.

### INPUT-03 — copy, paste, interrupt, and mouse reporting

Test the documented copy and paste bindings, interrupt behavior, bracketed
paste, and an application that enables mouse reporting.

Expected result: copy does not send interrupt, paste does not add an implicit
Enter, and mouse events go to the correct owner.

Paste three lines with a blank line, indentation, Unicode and a command long
enough to scroll horizontally. Check the same review from a keyboard shortcut,
the command palette and **Paste** in the right-click menu. Scroll in both
directions, then cancel once with Escape and once with the mouse. Retry and
confirm in Bash with bracketed paste enabled. The text appears at the prompt
only after confirmation and runs after a separate Enter. Repeat in a split
pane, then bring another window to the foreground while reviewing. The review
dismisses and no text reaches either pane. Check the risk text before confirming
harmless lines in a shell with bracketed paste disabled.

At an empty Bash prompt with bracketed paste enabled, enter
`set -euo pipefail`. Paste a short batch with a successful command, a missing
fixture command, and a final marker. Choose **Bash batch** and verify that
reviewing the prepared text sends no input. Choose **Paste**, then press Enter
at the Bash prompt. Expect status 127, no final marker, and a usable prompt in
the original shell with its strict options still enabled. Repeat without
bracketed paste and verify the prepared line still waits for Enter. On Windows,
exercise WSL Bash and verify that ordinary clipboard paste remains available in
PowerShell and CMD. Open and dismiss the preview during a scrollbar or divider
drag. Subsequent pointer movement must leave the scrollbar and divider still.

### INPUT-04 — command navigation and palette isolation

Run at least six output-producing commands with visibly different text, resize
the window to a narrow layout and back to a normal layout, then use
Ctrl+Shift+Up and Ctrl+Shift+Down repeatedly in both directions. Stop on each
command and inspect every visible completion datetime/duration badge. Repeat in
a split pane with enough workspace/provider context to fill most of the prompt
row, then open the command palette over active output.

Expected result: each visible result has one badge, no badge text is duplicated,
merged, clipped into another badge, or moved onto the wrong command, and the
result label never overlaps a prompt-context chip. The same command keeps the
same datetime and duration through reflow. Wait briefly on each position and
confirm the frame does not fill in progressively, flicker between two metadata
owners, or become obscured by an error dialog. Navigation remains pane-scoped
and does not edit or execute the live command; palette
keystrokes do not leak to the PTY; closing the palette restores prior focus.

## Configuration and appearance

### CONFIG-01 — first start

Launch with no Automexia configuration.

Expected result: a starter configuration is created only when appropriate and
existing unrelated files are not overwritten.

### CONFIG-02 — transactional reload

Change one documented appearance option, then introduce invalid TOML.

Expected result: the valid change appears; invalid input reports a redacted,
actionable error and preserves the last-known-good configuration.

### CONFIG-03 — themes, fonts, cursor, and scale

Exercise built-in and custom themes, available fonts, font-size limits, cursor
styles, opacity, line spacing, and high DPI.

Expected result: content remains legible, clipped UI remains operable, and
restart preserves only documented preferences.

### CONFIG-04 — migration and rollback

Use only synthetic legacy configuration. Preview migration, apply it, restart,
and restore the backup.

Expected result: migration is explicit and non-destructive; source files remain
recoverable; rollback returns to the prior behavior.

## Shell integration

### SHELL-01 — supported shells

Test each installed supported shell with session-local integration enabled and
disabled.

Expected result: prompt metadata appears only when supported, ordinary shell
editing remains shell-owned, and disabling integration restores normal shell
behavior.

### SHELL-02 — prompt and directory metadata

Change directories, run successful and failing commands, and enter and leave a
Git repository.

Expected result: visible metadata updates for the correct pane and command
generation without exposing secrets or changing the command.

### SHELL-03 — listings and pipelines

Use the documented enhanced listing in interactive output and in a pipeline.

Expected result: decoration is useful interactively while piped objects and
bytes remain unchanged.

### SHELL-04 — missing or damaged integration

Temporarily make an integration resource unavailable in the isolated profile.

Expected result: the terminal and shell still launch; the error is bounded and
redacted; repair or disable instructions work.

### SHELL-05 — named places

In each installed integrated shell run `amx cd`, `amx cd desktop`, `amx cd
Docs`, `amx cd home/<existing subfolder>`, `amx cd nowhere` and `amx cd
--print desktop`. In Command Prompt use `amxcd` for the folder-changing forms. On Windows, repeat with a Desktop that OneDrive or an
administrator redirected. In a Windows-backed WSL distribution, also run `amx cd
winhome` and `amx cd desktop`, once with the default `/mnt` automount and once
with a changed `automount.root`.

Expected result: the listing shows each place and marks missing folders; a valid
place changes the shell's directory and updates the prompt path; an unknown,
ambiguous or missing place prints one bounded message and leaves the directory
unchanged; `--print` changes nothing. The Windows desktop is found where it
really is. With the default automount the WSL folders open; with a changed root
they are reported as unavailable or fail in the shell's own `cd`, never in a
wrong folder. In Command Prompt `amxcd desktop` changes the directory and a
missing place leaves it unchanged; `amx google` queries behave as before; with
`AUTOMEXIA_AMX=0` neither macro exists.

Then create a user `amx.toml` beside `config.toml` with `version = 1` and a
`[places]` table that names an existing folder (`work = "~/<existing folder>"`) and
one that does not exist. In each shell run `amx cd`, `amx cd work`, `amx cd
work/<existing subfolder>` and `amx cd work/..`. On Windows also add `drive =
"D:\\<existing folder>"` (any existing drive); in a WSL distribution also add `data
= "/<existing guest folder>"` and that Windows `drive` entry.

Expected result: the listing has a "Your places" section; `work` enters the folder,
the missing one is refused with one bounded message and the directory unchanged,
and `work/..` is refused. In WSL `~` is the distribution's home, `data` opens in the
distribution and `drive` opens through the drive mount. A place that replaces a
built-in name, such as `desktop`, wins, and its short forms follow it. Now add a
second name that differs only in case, or a relative folder: `amx cd` says your
places are not loaded, `amx cd desktop` still works and prints one line on the
error stream, and `amx edit --preview <file>` also reports the file as invalid.

### IMAGE-01 — local raster preview

Preview small supported local images, then try unsupported, oversized, linked,
replaced, and permission-denied files.

Expected result: valid previews are bounded and dismissible. Unsafe or invalid
files fail without following links, blocking input, or retaining stale data.

### IMAGE-02 — inline protocols

Exercise Sixel, Kitty, and iTerm2 images using public synthetic fixtures.

Expected result: decoded dimensions and memory remain bounded, images clip and
scroll with their owning terminal state, and clearing or closing releases them.

## OpenSSH interoperability

### SSH-01 — ordinary system client

Use the system OpenSSH client manually against an authorized loopback fixture.

Expected result: Automexia behaves like an ordinary terminal, does not take
credential custody, and preserves OpenSSH diagnostics.

### SSH-02 — explicit inventory

Use only synthetic OpenSSH configuration files selected through the documented
public workflow. Include duplicates, includes, invalid syntax, links, oversized
files, replacement, and revocation.

Expected result: only explicitly reviewed bounded files are read; public
metadata is shown; secrets are not persisted; stale or unsafe input keeps the
last-known-good view.

### SSH-03 — clipboard and resize

During a loopback SSH session, test paste without Enter, selection, search, and
resize storms.

Expected result: remote input semantics match local terminal semantics and
closing the session cleans up the owned local client process.

### SSH-04 — remote terminal type

From a Bash, Zsh or Fish pane, connect to an authorized loopback fixture whose
terminfo database has no `xterm-automexia` entry. Run `echo $TERM`, `clear`,
`less` and `vim`, then repeat with `AUTOMEXIA_SSH_TERMINFO=1`, with
`AUTOMEXIA_SSH=0`, and from inside `tmux`.

Expected result: without the opt-in the remote `TERM` is `xterm-256color` and
the programs work; with it the first connection reports one install line, the
remote `TERM` is `xterm-automexia` and `infocmp xterm-automexia` finds the entry
in the fixture account's `~/.terminfo`, and the second connection installs
nothing. With `AUTOMEXIA_SSH=0` the plain client is used. Inside `tmux` the
multiplexer's terminal type is untouched.

### SSH-05 — install failure never blocks the session

Repeat SSH-04 with the opt-in against a fixture account that has no `tic`, a
read-only home, a `RemoteCommand`, a wrong user, and an unreachable port.

Expected result: the interactive login still starts (or fails exactly as plain
OpenSSH does) with `xterm-256color`; OpenSSH's own diagnostics stay visible; only
the missing `tic` or read-only home is remembered, and
`automexia +ssh-cache` lists and removes it without contacting any host.

## Accessibility and visual review

### ACCESS-01 — keyboard-only operation

Reach every public surface without a pointer, including menus, dialogs, tabs,
panes, search, and dismissal paths.

Expected result: focus order is logical, focus is visible, and closing an
overlay restores the previous target.

### ACCESS-02 — semantics and announcements

Inspect the accessibility tree and events for names, roles, states,
relationships, selections, errors, and live announcements.

Expected result: meaning is not conveyed by color alone and repeated updates are
coalesced rather than flooding assistive technology.

### ACCESS-03 — native assistive technology

When the environment is available, run the public workflow with Narrator or
NVDA on Windows, VoiceOver on macOS, and Orca on Linux.

Expected result: the core terminal workflow is understandable and operable.
Missing native evidence remains an explicit release gate.

### VISUAL-01 — deterministic and native frames

Run renderer-neutral layout checks and deterministic raster comparisons, then
inspect native frames at the documented themes, scales, and window sizes.

Expected result: hierarchy, clipping, z-order, cursor placement, contrast, and
focus are correct. Any intentional golden update is reviewed separately.

## Packaging, upgrade, and uninstall

### PACKAGE-01 — package identity

Inspect the package, checksum, version, license notices, and provenance.

Expected result: identity matches the tested revision and no private or
machine-local documentation is included.

### PACKAGE-02 — clean install and upgrade

Install into a clean supported environment, launch, upgrade from the supported
predecessor, and verify configuration preservation.

Expected result: install and upgrade do not mutate unrelated shell or user
configuration and failures provide recovery instructions.

### PACKAGE-03 — uninstall

Uninstall after creating only synthetic configuration and sessions.

Expected result: packaged files are removed, user-owned data follows the
documented retention rule, and no child processes or startup hooks remain.

## Windows host and live-agent scenarios

Hosted CI compiles Windows and macOS code and runs the portable tests on Linux.
It cannot start a Windows installer, a real WSL distribution, a signed-in
Windows session, a desktop notification service, or a real coding agent. The
scenarios below cover behavior that only those can show. Run each on a clean
Windows 11 profile with WSL 2 and a systemd-enabled distribution unless the
scenario says otherwise, and record the result with the
[final record](#final-record) fields. A scenario you could not run is **not
run**, never passed.

### WSL-01 — first `wsl` after sign-in

Install the MSI, open Automexia once, then sign out and back in to Windows
without opening Automexia. Wait five seconds, run `wsl --list --running`, then
run `wsl` in PowerShell and in Command Prompt.

Expected result: the distribution is listed as running or starting, and `wsl`
waits only for what is left of its start; it opens in about the time a launch
takes when WSL already runs. Closing and reopening Automexia keeps the
distribution running. `wsl --shutdown` or signing out ends the background
helper. Setting `keep-warm = false` under `[wsl]` starts nothing at the next
sign-in and stops a running helper. An upgrade leaves one helper and asks for no
reboot, and uninstalling removes the sign-in entry
([ADR 0101](adr/0101-wsl-sign-in-warm-up.md)).

### WSL-02 — startup check

Run `automexia shell-integration doctor --wsl --startup` once with WSL stopped
and once with it running, in a distribution where Docker is installed and its
services are enabled at boot.

Expected result: the report times both launches, lists the slowest services, and
names the change for Docker and for a `wait-online` service when either takes a
second or more. It changes no setting and starts nothing that remains running
beyond the shell startup files the distribution already runs. Applying a
suggested change yourself, then running `wsl --shutdown` and the check again,
shortens the reported boot.

### WSL-03 — Docker, cloud and Terraform tags in a WSL pane

In a WSL pane with no cloud variables exported, create a synthetic Docker client
configuration, a synthetic AWS, Azure or Google Cloud profile file, and a
`.terraform` directory, then change into the Terraform directory.

Expected result: each matching tag appears without exporting anything; a symbolic
link, an oversized file or a missing file shows no tag; an exported selector
keeps precedence; no provider CLI or network call starts. Use only synthetic
profile names.

### WSL-04 — `wsl --shutdown` in an Automexia pane

With keep-warm on and the distribution running because of it, open an integrated
PowerShell pane and run `Get-Process wsl, automexia`: it lists the hidden `wsl.exe`
that holds the distribution and a second `automexia.exe`, the background helper
besides the window you are in. Then type
exactly `wsl --shutdown`, and afterwards run `Get-Process wsl, automexia` again.
Time a later stop with `Measure-Command { wsl --shutdown }`, then repeat with
`keep-warm = false` after waiting a minute.

Expected result: once the command returns, the hidden `wsl.exe` and the helper
are gone, `wsl --list --running` lists nothing, and nothing starts WSL again by
itself. Typing a plain `wsl`, or opening a WSL tab, warms WSL and starts the
helper again. `wsl --shutdown; wsl --list`, `wsl --shutdown` in Command Prompt
and `wsl --terminate <name>` are not recognized and behave as before. The command
takes as long as the distribution needs to stop; record both times. On a host
without WSL, or with no registered distribution, no error appears.

### AGENT-01 — live hook round trip

With `[agents] enabled = true`, install the hooks for Claude Code and Codex,
trust them in Codex, and start `automexia agent board` in its own pane. In a pane
Automexia opened afterward, ask each agent to run an allowed command, a command
a rule denies, and a command no rule covers.

Expected result: the allowed command runs without a prompt, the denied command is
blocked with the rule's reason, and the third waits for your answer on the board.
Each decision appears in the audit log, and `automexia agent audit verify` passes.
Stop the board and repeat: with `on-error = "defer"` each agent asks in its own
prompt as before. On Windows the hook is answered by `amx.exe` without the
desktop program starting; confirm in the process list that no second
`automexia.exe` appears per gated call, and that the delay before an answer
feels immediate.

The agent half of this round trip (the real agent runs the installed hook, and an
allow rule, a deny rule and an approved or refused card each decide as described)
is automated for API-key sessions by the manual `Real agent sessions` workflow;
see [Real agent sessions](TESTING.md#real-agent-sessions). What stays manual is the
board in its own pane, Codex's interactive hook trust, and the `amx.exe` process
list and latency on Windows.

### AGENT-02 — agent in WSL, board on Windows

Run the board on Windows and an agent inside WSL, with its hooks installed using
the explicit settings file and `--shell posix` form from the
[agent workspace guide](user-guide/agent-workspace.md#windows-and-wsl).

Expected result: the WSL agent's calls appear on the Windows board and are
answered, because both sides share the spool directory. Run
`automexia agent doctor` from each side; it names anything missing and the
command that fixes it.

### AGENT-03 — doctor, worktrees, managed policy and audit export

Run `automexia agent doctor`, create two worktrees for two tasks, verify a signed
managed policy and then a tampered copy, and export the audit log, once without
filters and once with `--since` and `--until`.

Expected result: the doctor reports each check, the worktrees do not share
uncommitted changes, and a policy that cannot be trusted makes every call ask
rather than allow. The unfiltered JSON export verifies again with
`automexia agent audit verify --path`; the filtered export contains exactly the
records inside the window (`--since` included, `--until` excluded) and says it is
a selection that cannot be verified as a chain.

### NOTIFY-01 — program notifications

On an installed copy, run a command that prints an OSC 9 or OSC 777
notification while the window is focused, then while it is not, then with
`notifications.from-output = false`, then print more than three in five seconds.

Expected result: nothing appears while the window is focused; one appears while
it is not, under Automexia's name rather than a generic one; none appear with
the setting off; at most three appear in any five-second window. A body that
contains markup shows as plain text.

### PERF-01 — idle window

Open a window with one idle pane that has about ten thousand lines of
scrollback. Leave it unfocused for ten minutes and watch CPU and wakeups in
Task Manager or Performance Monitor.

Expected result: CPU stays near zero, the window does not redraw on a timer, and
the session recovery file's modification time does not change while the pane is
untouched. Typing one command updates it within the checkpoint interval. Run the
application benchmark campaign described in [Testing](TESTING.md) on the same
host to record the `idle_frames` and idle CPU metrics.

## Contributor verification

For documentation-only changes, run the documentation hygiene, link,
confidentiality, and repository validation checks. For code changes, follow the
full evidence ladder in [Testing](TESTING.md), including formatting, focused
tests, linting, architecture checks, fuzz/property ownership, and platform
evidence proportional to risk.

## Final record

A complete manual record includes:

- exact source revision or package digest;
- operating system, architecture, shell, renderer, display scale, and theme;
- scenarios run, skipped, failed, and blocked;
- redacted evidence locations;
- first observed failure and investigation result;
- cleanup confirmation; and
- reviewer and date where controlled release evidence is required.

Do not publish screenshots, logs, or fixtures until they have been checked for
credentials, account information, local paths, hostnames, and private product
documentation.
