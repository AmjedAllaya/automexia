# Shell integration

Automexia integrates with supported shells without replacing their editor,
history, completion, quoting, aliases, pipelines, or execution.

## Session-only integration by default

Normal application launch loads bounded integration only into the child shell.
It does not need to rewrite shell profiles, change execution policy, provision a
WSL distribution, or create persistent files.

If integration resources are missing or invalid, Automexia starts the ordinary
shell and reports a bounded redacted diagnostic.
Linux DEB/RPM packages include the complete resource tree under
`/usr/share/automexia/shell-integration`; discovery resolves it relative to the
installed executable prefix. Portable builds retain adjacent resources, and
macOS bundles use `Contents/Resources/shell-integration`. Missing required files,
including hidden Zsh startup resources, reject the resource set as a whole.

PowerShell integration is dot-sourced into the interactive child session. Its
prompt, input callback, completion state, and nested CMD helpers must remain
available after startup returns. Both development and packaged launches use this
same session bootstrap; execution-policy denial still leaves the native shell.
The session displays a short explanation and recovery link when policy blocks
integration. The tags and timing settings cannot restore missing shell hooks.

### Windows PowerShell setup

Windows clients commonly block PowerShell scripts by default. Automexia respects
that policy. The terminal and normal shell commands remain usable, but command
tags and timing need integration. Command Prompt supports integration without
PowerShell scripts: launch `automexia -e cmd.exe`, or create a profile whose
**Executable** is `cmd.exe`.

CMD startup preserves its native command-string quoting. Structured tool launches
retain exact argument handling; they do not gain shell evaluation.

To use PowerShell integration, first run `Get-ExecutionPolicy -List`. If your
organization controls the policy, ask its administrator to allow the integration.
Otherwise, you can explicitly allow local scripts for Automexia's child sessions
in your configuration:

```toml
[shell]
program = "powershell.exe"
args = ["-ExecutionPolicy", "RemoteSigned"]
```

This does not change the computer's policy or override Group Policy. Unsigned
downloaded scripts can still be blocked. For a verified portable ZIP, use
**Properties → Unblock** before extracting it, then reopen Automexia. Use only
packages from the official release whose checksums you have verified. Remove the
argument to restore the inherited policy. Automexia never changes it for you.

Windows packages include a private Microsoft PSReadLine 2.4.5 editor for integrated
Windows PowerShell sessions. It fixes misplaced input after resizing on systems
with the older inbox editor. Automexia preserves other module locations and does
not install a global module. Stricter policies keep the system editor. PowerShell
7 and explicit script/command launches keep their editor selection. User profiles
still run normally. Restart Automexia after changing machine or user policies.

### Linux and macOS startup

Fish integration supports Fish 3.3 and newer, including Ubuntu 22.04's shell.
It keeps Fish's prompt, editor and completion definitions.

Linux's unset shell configuration starts an ordinary interactive, non-login
shell. It inherits the desktop/login environment and reads the shell's normal
interactive rc file. To retain login startup explicitly, configure
`args = ["--login"]` in the `[shell]` section and source integration from that
startup file.
macOS keeps native login startup, including its default-shell `login(1)` policy.
Ordinary Bash, Zsh and Fish login sessions load integration after native startup;
non-login sessions use the same adapters as Linux. Bash login startup uses a
one-shot prompt hook because Bash ignores `--rcfile` in login mode. A custom
profile that replaces `PROMPT_COMMAND` entirely should explicitly source the
shipped Bash integration after configuring its prompt. No profile is rewritten.

The macOS system Bash is supported without requiring a Homebrew replacement.
Bash before 4.4 uses a session-local command-boundary hook that preserves an
existing DEBUG hook and command exit status; newer Bash uses its native PS0.
Either path marks the start of each accepted command line exactly once, and
never before its prompt is drawn: the older hook is armed only when Readline
shows the prompt, after every prompt hook has run, so a hook that follows the
integration in `PROMPT_COMMAND` is not mistaken for a typed command. The
shell integration contract test drives a real PTY through both paths.
Neither path changes history settings or Readline bindings.

On Linux, ordinary Bash, Zsh and Fish sessions also load the packaged integration
automatically. Bash retains the user's `.bashrc`; Zsh retains `.zshenv`, `.zshrc`
and `ZDOTDIR`; Fish retains its native configuration and editor. New panes and
tabs use independent PTYs with the same validated launch descriptor, including
profile environment overrides and the starting directory.

Explicit commands, scripts, custom startup files and startup opt-out flags retain
their native arguments. Explicit Linux login flags also remain unchanged. To integrate such a custom launch, source
the matching shipped integration in the startup file you already own. Setting
`AUTOMEXIA_SHELL_INTEGRATION=0` disables automatic activation. The shipped
scripts also respect this switch when sourced from user startup files.

## Supported behavior

Session-local hooks may publish:

- prompt and command boundaries;
- current directory;
- command status and duration;
- bounded pane-scoped public context; and
- object-preserving interactive listing decoration.

Metadata is untrusted, size-limited, session/generation bound, and stale results
are rejected. Automexia does not scrape commands from rendered cells or silently
persist shell history.

## Shell ownership

### Prompt ownership

The terminal owns stable context/path rows; the native shell editor owns its
editable command and cursor. Context decoration does not insert command text.

Bash and Zsh measure a prompt in the shell's own character set, while the
terminal always reads UTF-8. In the `C` locale, in a locale that is not installed,
or in a non-UTF-8 character set, the integration tells the editor that the lambda
is one column wide, so a long command line wraps where the terminal wraps it. It
checks this before every prompt, so changing `LC_ALL` inside a session needs no
restart, and it changes no locale setting. A dumb Zsh terminal cannot take the
hint. `tools/ci/test_prompt_width.py` covers both shells.

Input typed before the shell's line editor starts is echoed below the context
rows, so the editor can draw its prompt on a row that no prompt mark covers. The
first `OSC 133;B` of a prompt claims that row as the input row. A later `B`, or
one a command prints after it started, claims nothing.

`OSC 133;C` at the first column of an empty row means the command line ended
above it. That row is the start of the output, also when an erase sent after
Enter, such as PowerShell's, reached it first.

CMD publishes a short identity reference on every prompt to stay below its
511-character prompt-format limit. Long user and executable names are registered
once per identity in the terminal's bounded metadata map. Nested shells restore
their own identity on return; missing or invalid registrations remain unavailable.
Clear-window and terminal reset preserve these session-local registrations. See
[ADR 0083](adr/0083-bounded-cmd-prompt-identity-reference.md) for the versioned
wire contract and compatibility behavior.

For passive Kubernetes context, Bash, Zsh, Fish and PowerShell publish local HOME
and exported KUBECONFIG paths with byte limits, cached encoding, explicit clearing
and snapshot commit markers. Native Windows PowerShell additionally publishes
HOMEDRIVE, HOMEPATH and USERPROFILE so the background worker can select the same
local default configuration as Kubernetes. Prompts do not probe these paths.
These values are not credentials or process authority.
Set `AUTOMEXIA_CONTEXT_PATH_HINTS=0` to clear them on the next prompt; remove that
setting to restore publication. CMD retains application-inherited discovery
because its native PROMPT cannot encode changing environment values. See
[prompt context assurance](PROMPT-CONTEXT-ASSURANCE.md) for supported behavior,
privacy, native tests, benchmarks and external verification requirements.

A prompt starts on its own line. When an `OSC 133;A` mark arrives at the first
column, the terminal also ends a soft wrap coming from the row above, so a later
resize cannot join the new prompt onto output that did not end in a newline (for
example after zsh's `PROMPT_SP` padding). `OSC 133;P` leaves wraps unchanged,
because shells use it to repaint rows of a prompt that is already on screen.

### Windows PowerShell profiles

The Windows installer and uninstaller add and remove one marked block in the
PowerShell profile files. They keep each file's encoding and permissions. A
profile that only inherits permissions from its folder still only inherits them
afterwards, and rules of its own stay. A profile with exactly one copy of every
inherited rule, which earlier versions left behind, inherits them again.

A signed profile, one with an Authenticode signature block, is only read. Any
change would break the signature, and PowerShell would then refuse the profile
where signatures are required. The installer prints the lines to add above the
signature block instead; add them and sign the profile again. Without them,
Automexia's first session still has shell integration, and PowerShell started
from inside it does not. The uninstaller likewise leaves a signed profile alone
and says which lines to delete.

### Native command completion

PowerShell/PSReadLine, CMD, Bash/Readline, Zsh/ZLE, and Fish keep native command
editing and completion. Disabling Automexia integration restores ordinary shell
behavior.

### Typed `ssh`

Bash, Zsh and Fish sessions that run inside Automexia define an `ssh` function
that starts the same system OpenSSH through `automexia +ssh --integration
terminal`. The remote shell keeps working when the host has no `xterm-automexia`
terminfo entry: the function makes `ssh` start with `TERM=xterm-256color` and
offers `COLORTERM`, `TERM_PROGRAM` and `TERM_PROGRAM_VERSION` to the host (see
[terminal compatibility](CLI-REFERENCE.md#ssh-integration-planning) for the exact
rules). It does not probe the configuration, inject a remote adapter or refuse
to connect, and your arguments, standard streams and exit status reach OpenSSH
unchanged.

The function falls back to plain `command ssh` when the session's Automexia
executable is unset, missing or not executable, and for the Windows executable
seen from WSL. It never replaces an `ssh` alias or function you already
defined. `type ssh` shows a function while it is active; use `command ssh` for
the bare system client. Set `AUTOMEXIA_SSH=0` before the integration loads, or
`AUTOMEXIA_SHELL_INTEGRATION=0`, to leave `ssh` untouched. To stop only the
environment offer while keeping the `TERM` repair, run
`automexia +ssh --integration terminal --forward-env=false -- host` directly.

Automexia never edits your shell profile, so set these switches where every new
pane receives them: the `env-vars` list in the
[configuration](CONFIGURATION.md), for example
`env-vars = ["AUTOMEXIA_SSH=0"]` or `env-vars = ["AUTOMEXIA_SSH_TERMINFO=1"]`.
The new value applies to panes opened after you restart Automexia, and removing
the entry restores the default. Shells without the function, and tools other
than `ssh` that start a shell elsewhere, are covered in
[Troubleshooting](TROUBLESHOOTING.md#a-container-another-account-or-another-tool-reports-an-unknown-terminal-type).

The function also carries the opt-in remote terminal definition: with
`AUTOMEXIA_SSH_TERMINFO=1` in the shell, the first `ssh` to each host installs
Automexia's terminfo entry into that account's `~/.terminfo` and the host then
receives `xterm-automexia` unchanged. The install is off by default, bounded,
remembered per host and never blocks the connection; see
[terminal compatibility](CLI-REFERENCE.md#ssh-integration-planning) and
`automexia +ssh-cache`.

### Icon-aware listings

Enhanced listings preserve native objects and bytes in pipelines. Explicit
native commands remain available.

## Persistent maintenance

Persistent integration is optional and intended only for an explicit need such
as nested shells outside normal Automexia launch.

```text
automexia shell-integration doctor
automexia shell-integration install [--force] [--quiet]
automexia shell-integration uninstall [--quiet]
```

The default `doctor` command is read-only. Install and uninstall affect only exact
Automexia-owned content, use preview/recovery behavior where documented, and
honor operating-system and enterprise policy. Automexia never supplies an
execution-policy bypass.

## WSL and remote shells

WSL distributions and remote hosts own their shell configuration. Session-local
integration is scoped to the launched session and must not silently edit
distribution or remote profiles. Missing integration leaves the ordinary shell
usable.

From Windows, check the managed startup hook and `eza` availability for the
default WSL distribution or name one explicitly. The check supports Bash, Zsh,
and Fish.

With one registered distribution, submitting `wsl` or `wsl.exe` at an
integrated Windows PowerShell or CMD prompt checks for missing prerequisites
as WSL starts. Ordinary WSL profiles opened in the current window run the
same check. Automexia's in-app popup can offer **Install Bash integration** and
**Install eza** independently. The original WSL session stays open during setup.

```powershell
automexia shell-integration doctor --wsl
automexia shell-integration doctor --wsl Ubuntu --offer-install
automexia shell-integration doctor --wsl --startup
```

`--offer-install` opens the native setup dialog. `--startup` times a WSL
launch instead and shows where the time goes; see
[Troubleshooting](TROUBLESHOOTING.md#wsl-takes-a-long-time-to-open). For a WSL profile, select
**Check WSL setup** under **Settings → Profiles** to open the in-app popup.
The check reads shell setup and listing-tool availability for the
distribution's default user. A supported Ubuntu or Debian distribution with missing `eza` can offer
**Install eza**. Choosing it starts `sudo apt-get install eza` in that
distribution's terminal, where `sudo` and apt handle authentication and package
confirmation. Choose **Cancel** to close the offer. When Windows has multiple
registered distributions, select a profile that names the intended distribution
to install `eza`.

**Install Bash integration** adds Automexia's bundled hook and managed `.bashrc`
block for the selected distro's default non-root Bash user. This works offline
and requires no administrator access. Open a fresh interactive Bash session that
loads `.bashrc` to activate prompt tags and command metadata. The manual
`automexia shell-integration install` command covers other shell setup.

## Security

Integration resources, prompt metadata, labels, paths, and shell output are
untrusted. Bound bytes/counts, reject hostile controls in UI labels, redact
diagnostics, avoid secret environment inheritance for helpers, and clean up
temporary resources.

No integration hook presses Enter, launches an unrelated process, reads
credentials, or contacts a network merely because the user types.

### Directory names

A directory name is as untrusted as any other shell output: a cloned repository
or an unpacked archive can hold one containing an escape or bell byte. Printed
raw, such a name would end the sequence that carries it and let the rest run as
terminal output, for example an OSC 52 clipboard write. Bash, Zsh, Fish and
PowerShell therefore never print the working directory raw:

- The OSC 7 location report is percent-encoded. Every UTF-8 byte except letters,
  digits and `- . _ ~ / :` becomes `%XX`, so `;`, `?`, `#` and `%` in a name can
  no longer truncate or misread it. The terminal decodes it back to the exact
  directory, and a name that is not valid UTF-8 simply reports no directory.
- Control characters are removed from the window title.
- Control characters in the prompt's path row are shown as `?`.

This is done with shell builtins, so the prompt hook still starts no process.
Windows `cmd.exe` paths cannot contain control characters and are not changed.
`tools/ci/test_shell_escape_injection.py` runs each prompt hook in a directory
with hostile names and inspects the exact bytes sent to the terminal.

On Windows, a reported folder on a network share (`\\server\share`) is ignored,
because looking at it would sign in to that server with your Windows account.
The `\\wsl.localhost` and `\\wsl$` shares are used as usual. To have new panes
follow you into a network share, map it to a drive letter.

## Testing

Test each supported installed shell with integration enabled, disabled, missing,
repeatedly sourced, and removed; success/failure commands; directory and Git
changes; Unicode/quoting; pipelines; narrow layouts; restart; and cleanup.
Native shell behavior is the independent oracle.

The Linux application regression runs the unconfigured default and explicit
Bash, Zsh and Fish PTYs on CPU and Vulkan at 100% and 150% X11 scaling. It checks real prompt/result metadata, tags,
tables, keyboard menus, theme cancellation, pane/tab cloning, working directories,
profile environment, resize and child cleanup:

```sh
cargo build --locked -p automexia-terminal --bin automexia --features visual-test-hooks
xvfb-run -a -s "-screen 0 1600x1200x24 -nolisten tcp" \
  python3 tests/integration/unix-session-ui.py \
  --binary target/debug/automexia --captures artifacts/native-linux
```

The driver requires Xvfb, xauth, xdotool, ImageMagick, and all three shells.
CI uses Mesa lavapipe for Vulkan; it rejects an unexpected CPU fallback.
`--hide-gpu` instead leaves Vulkan configured, hides every driver and requires
the CPU fallback to start and pass the same scenarios.
Add `--backend webgpu` to a build with the `wgpu` feature to check WGPU separately.
These scenarios do not certify every Wayland compositor, hardware GPU or physical
display scale.

On macOS, build with `--all-features` and run the same driver directly without
Xvfb. It uses the existing AX/Quartz driver, requires preauthorized Accessibility
access, and stops on focus loss. CPU and WGPU/Metal cases use system Bash, system
Zsh, Fish and the unset shell configuration. Real display scaling is recorded;
controlled raster tests separately cover synthetic scales and pixels. The native
workflow runs on both Intel and Apple Silicon. Missing native permissions fail
the scenario and never count as successful validation.

The native matrix also repeats isolated Metal/default-shell startup and teardown.
Filesystem failures report errno and fixed source-owner line numbers; reports
never include exception paths, terminal text or raw process logs.
Temporary fixture cleanup records bounded retries for native directory-enumeration
races after process retirement; other I/O errors and surviving processes still fail.
Native macOS jobs also run the actual temporary SSH helper, inherited-channel
backpressure and cleanup tests with Zsh and supported modern Bash. The local
system-Bash startup scenarios still use Apple's system shell. Raw maximum-frame
prompt roundtrip samples are retained as diagnostics, without cross-machine thresholds.

The driver's bounded startup/command timing samples are diagnostics with 50 ms
polling resolution, not performance baselines. The native workflow also retains
Criterion responsive-layout samples; hosted machines do not establish controlled
application performance. See [benchmark methodology](../tools/renderer-benchmarks/README.md).

See [Shell productivity](guide/shell-productivity.md) and
[Commands and shell](user-guide/commands-and-shell.md).

## CP3.1 alias integration boundary

CP3.1 generated aliases are optional native-shell artifacts, not a replacement
editor or parser. Native definitions win, activation is explicit, and removal
restores the unchanged native fallback. See
[DEVOPS-ALIASES.md](DEVOPS-ALIASES.md).
