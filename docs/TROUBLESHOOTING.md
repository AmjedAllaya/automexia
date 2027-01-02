# Troubleshooting

## Windows reports a missing C++ runtime DLL

The `0.0.2-alpha` Windows packages depend on Microsoft's Visual C++ runtime.
A fresh Windows installation may report missing `MSVCP140.dll`,
`VCRUNTIME140.dll`, or `VCRUNTIME140_1.dll` when Automexia starts.

For that release, install the official
[Visual C++ Redistributable](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist)
inside the affected Windows installation, then reopen Automexia. Choose **X64**
for the Intel/AMD package or **ARM64** for the ARM package. Reinstalling the same
Automexia MSI does not supply these files.

The `0.0.3-alpha` packages link the runtime into Automexia and its helpers.
Their build rejects external Visual C++ runtime imports. When available on
[Releases](https://github.com/AmjedAllaya/automexia/releases), install that version
instead. Earlier immutable downloads keep their original dependencies.

## Antivirus reports PowerShell or shell-integration behavior

Current normal launches do not invoke an installer, change execution policy,
write a PowerShell profile, or provision WSL. Confirm the session resource
boundary without changing state:

```text
automexia shell-integration doctor
```

Persistent integration is optional. If
`automexia shell-integration install` is blocked, continue using the
session-only integration and do not add an antivirus exclusion or pass
`-ExecutionPolicy Bypass`. For a protected release, verify the MSI/ZIP
checksum, Authenticode publisher/timestamp, and signed release manifest as described
in [Release trust](RELEASE-TRUST.md), then submit only that exact public
artifact through the antivirus vendor's official false-positive process.
Developer builds and checked-out scripts are intentionally unsigned and should
not be redistributed.

If a RemoteSigned startup error names a local path beginning with the Windows
verbatim-path prefix, update to a build containing the Windows shell-path
normalization fix and restart Automexia. Do not weaken the execution policy:
Automexia keeps the canonical resource validation while passing PowerShell a
normal local path. Use Get-ExecutionPolicy -List only to diagnose the effective
policy. Under an organization-enforced AllSigned policy, use a signed Automexia
release; unsigned developer integration intentionally falls back to the native
shell.

A OneDrive-redirected Documents profile is no longer touched by normal launch.
The explicit persistent installer allows Microsoft Cloud Files reparse tags but
still rejects junctions, symbolic links, and unknown redirect types.

Start with the smallest diagnostic that preserves the failure. Do not delete a
configuration, profile, or Cargo target until its location and ownership are
known.

## `cargo dev` finishes tests but no window opens

`cargo dev` runs the complete gate before launch. A line such as
`cargo test --workspace --locked` means verification is still active, not that
the launcher forgot the window. Wait for the explicit launch phase. For normal
relaunches after one clean gate, use:

```text
cargo automexia
```

If the command exits, read the first failed phase and run `cargo xtask doctor`.
The launch phases check the application and its runtime assets. Shell startup
behavior depends on the integration available to the configured shell.

## Context or path appears only after the first keypress

1. Relaunch with `cargo automexia` to load the current session resources.
2. Inside the session, verify `TERM_PROGRAM=Automexia` and
   `AUTOMEXIA_SHELL_INTEGRATION=1`.
3. Confirm the shell is PowerShell, CMD, Bash, Zsh, or Fish. For a nested WSL
   shell, check the guest hook as described below.
4. Run the native checks in [Shell integration](SHELL-INTEGRATION.md#testing).

Do not add prompt escape sequences manually before testing the repository-owned
integration; duplicate hooks can create repeated semantic generations.

## WSL shows a stock prompt with no tags or command colors

An ordinary `wsl` launch uses the distro's shell startup files. A stock Bash
prompt together with missing command colors and tags usually means the guest
hook did not load. Automexia passes activation settings into WSL. The guest
shell must also load its integration hook.

For persistent integration, use the explicit installer from a complete
Automexia package. In a source checkout, the [WSL guide](user-guide/remote-and-wsl.md#wsl)
also describes how to install the hooks inside one distro. Open a new WSL
shell after installation so its startup files load the adapter.

## WSL setup does not appear, or cannot install `eza`

Automexia checks WSL when you enter exactly `wsl` or `wsl.exe` at an integrated
PowerShell or CMD prompt, or open a WSL profile from **Settings → Profiles**. It
shows the warning only while the Bash hook or `eza` is missing.

- **Nothing appears.** `wsl -d NAME`, `wsl ~` and other options skip the
  automatic check. Select the distro's WSL profile in **Settings → Profiles**
  and choose **Check WSL setup**, or run
  `automexia shell-integration doctor --wsl NAME`. When several distros are
  registered, a plain `wsl` is checked against the one that
  `wsl --list --verbose` marks with `*`.
- **It says APT has no `eza` package.** A new distro's package lists are empty
  until you run `sudo apt update`. Older Ubuntu and Debian releases never
  carried `eza`; install it with its own instructions. Check again afterward.
  Automexia does not run `apt update` for you.
- **It still reports `eza` missing after you installed it.** The check looks on
  the default `PATH` and in `~/.local/bin`, `~/.cargo/bin`, `/snap/bin` and
  `/home/linuxbrew/.linuxbrew/bin`. Elsewhere, your shell can use `eza` while
  the check cannot see it; add one of those folders or a link to it.
- **Installer and app version.** A release without a Windows installer leaves
  the previous release as the newest download, and an older build has no WSL
  check at all. Run `automexia --version` and compare it with the
  [newest release](INSTALLATION.md) before assuming WSL setup is broken.

## A remote host reports an unknown terminal type

Messages such as `'xterm-automexia': unknown terminal type` or a broken `clear`,
`less` or `vim` on the remote host mean the host has no terminfo entry for the
terminal type your pane advertises. OpenSSH forwards the local `TERM` by default.

1. In Bash, Zsh or Fish inside Automexia, run `type ssh`. It should report a
   function from the Automexia shell integration. If it reports a file or alias,
   load the integration again (see [Shell integration](SHELL-INTEGRATION.md#typed-ssh))
   or use `automexia +ssh -- host` directly.
2. Check that `AUTOMEXIA_SSH` is not set to `0` and that a custom `ssh` alias or
   function is not taking precedence.
3. For other shells, such as PowerShell on Linux or macOS or Nushell, run
   `automexia +ssh --integration terminal -- host`, which behaves the same in
   every shell, or `env TERM=xterm-256color ssh host`. Bash, Zsh and Fish also
   accept `TERM=xterm-256color ssh host`.
4. As a last resort on the remote side, set `TERM=xterm-256color` in that
   session.

Another `TERM` that you or a multiplexer chose is never changed.

If you turned on `AUTOMEXIA_SSH_TERMINFO=1` or `--terminfo` and a host that was
rebuilt under the same name now reports the unknown terminal, Automexia still
remembers that it installed the definition there. Run
`automexia +ssh-cache --remove user@host` (add `:port` for a port other than 22)
and connect again, or `automexia +ssh-cache --prune` to drop expired records.
A host that cannot take the definition (no `sh` or `tic`) keeps using
`xterm-256color`.

## A container, another account or another tool reports an unknown terminal type

The `ssh` function and `automexia +ssh` cover OpenSSH only. A program that
starts a shell somewhere else for you, such as a container shell
(`docker exec`, `podman exec`, `distrobox enter`), `mosh`, `telnet`, or `su` and
`sudo` into another account, can hand your pane's `TERM` to that shell as well.
When that environment has no entry for `xterm-automexia`, `clear`, `less` and
`vim` fail with the same unknown terminal message. Whether a tool passes `TERM`
on is that tool's choice; Automexia does not wrap them.

- **One command.** Start the tool with a portable type:
  `env TERM=xterm-256color <command>`. The system `env` program works from every
  shell on Linux and macOS; Bash, Zsh and Fish also accept
  `TERM=xterm-256color <command>`. A tool that builds its own environment may
  take the variable as an option instead, for example `-e TERM=xterm-256color`;
  check that tool's help.
- **Inside the shell that failed.** Run `export TERM=xterm-256color` there
  (`set -gx TERM xterm-256color` in Fish).
- **Another account on this computer.** Automexia advertises `xterm-automexia`
  when it finds the entry in a per-user terminfo folder (`~/.terminfo`, the
  folder named by `TERMINFO`, or a `TERMINFO_DIRS` folder). Another account does
  not search your folders, so install the entry in a system-wide terminfo folder
  or use a portable `TERM` for that command.
- **Every pane, on purpose.** If you would rather not advertise Automexia's own
  type anywhere, add this to the [configuration](CONFIGURATION.md) and restart
  Automexia:

  ```toml
  env-vars = ["TERM=xterm-256color"]
  ```

  Every new pane then starts with `xterm-256color`, and the `ssh` function
  sends that terminal type unchanged. `COLORTERM=truecolor` is still set, so programs
  that read that variable keep 24-bit colour. The cost is that programs which
  read only the terminfo entry lose what `xterm-automexia` adds over
  `xterm-256color`: the synchronized-output capability (`Sync`) and the 24-bit
  colour entries (`Tc`, `setrgbf`, `setrgbb`). Remove the line to go back.

Automexia does not change a `TERM` that you or a multiplexer such as tmux set
inside a pane.

## `wsl` takes a long time to open

Most of the wait usually comes from WSL and the distro rather than the
terminal. To see where the time goes, run this in PowerShell or Command Prompt:

```powershell
automexia shell-integration doctor --wsl --startup
```

Add a distro name after `--wsl` to check a distro other than the default. The
check starts WSL if it isn't running and times two launches. Inside the distro
it reads how long systemd took to boot and how long WSL waited for your login
session, lists the slowest services, counts the Windows folders in `PATH`, and
runs your login shell up to three times to time it. With Bash 5 it also names
the slowest startup lines. It ends with what would help most.

The check changes no settings, but your startup files run as they do when a
terminal opens, so anything they start, such as an SSH agent, starts too. The
report shows file locations and the first word of each slow command, never the
command's arguments or a value after `=`.

WSL stops a distro about 15 seconds after its last process exits, so the next
`wsl` boots it again. With keep-warm on, the default, Automexia starts a distro
in the background as soon as it opens: the one you used in Automexia in the
last 14 days, or else WSL's default distro. A low-priority helper,
`automexia.exe --automexia-wsl-warm-up`, keeps it running after Automexia
closes, so reopening Automexia doesn't wait for a boot. The installed version
also starts the helper when you sign in to Windows, if you opened Automexia in
the last 14 days, so the first `wsl` of the day doesn't wait either. A hidden
`wsl.exe` process that runs `cat` holds the distro open; `wsl --list --running`
shows the distro as running. The helper ends when you sign out, run
`wsl --shutdown`, or set `keep-warm = false` under `[wsl]` in the
[configuration](CONFIGURATION.md#wsl). If you chose a
[time after closing](CONFIGURATION.md#time-after-closing), it also ends that
long after you close Automexia, and the next `wsl` after that waits for a boot.
A `wsl` run while WSL is still starting,
right after sign-in or right after the first Automexia launch, waits only for
the rest of that start. `automexia shell-integration doctor --wsl --startup`
shows how long that start takes and which services slow it down.

**`wsl --shutdown` takes longer with Automexia open.** With keep-warm on, the
default, Automexia keeps a distro running, so `wsl --shutdown` has a running
distro to stop: its init system stops the services, then WSL stops the VM. In a
terminal that keeps nothing running, WSL has usually stopped on its own after a
minute or so without use, and the command returns at once. When you type exactly
`wsl --shutdown`, or `wsl.exe --shutdown`, at an integrated PowerShell prompt,
Automexia lets go of its own hold on WSL before the command runs: it ends the
hidden `cat` process and the background helper, so neither is among what WSL has
to stop. It does not warm WSL again after the stop. The next use of WSL in Automexia does: opening a WSL tab or pane,
or running a plain `wsl` at an integrated prompt. Turning keep-warm off and on
again also warms it. The stop itself takes as long as the distro needs.
Other ways to run the command, such as in Command Prompt, from a script, or
chained to another command, are not recognized; Automexia's hold then ends when
WSL stops it, as before. `wsl --terminate` stops one distro, which ends
Automexia's hold only if it is that distro, and is not recognized either.

To time the stop, run `Measure-Command { wsl --shutdown }` in PowerShell. To get
the same time as a terminal that keeps nothing running, set `keep-warm = false`
under `[wsl]` in the [configuration](CONFIGURATION.md#wsl), close Automexia, and
wait a minute before timing it; WSL then stops idle distros again, and the
first `wsl` after a pause waits for a boot, as it did before keep-warm.

The changes below are optional, and you make them yourself. Automexia never
edits systemd or shell configuration for you, and it edits `.wslconfig` only
when you confirm a [WSL resource profile](CONFIGURATION.md#wsl-resource-profiles)
in Settings.

- **Cold start after idle, outside Automexia.** To keep distros running longer
  everywhere, set `instanceIdleTimeout` in milliseconds under `[general]` in
  `%UserProfile%\.wslconfig`, or `-1` to never stop them, then run
  `wsl --shutdown` once. A running distro keeps using memory.
- **Services that delay boot.** With systemd enabled, WSL waits for your login
  session before it opens your shell, for up to `initTimeout` milliseconds
  under `[boot]` in `/etc/wsl.conf` (10 seconds by default). Inside the distro,
  `systemd-analyze critical-chain` shows what boot waited for and
  `systemd-analyze blame` lists slow units. The startup check names the change
  for the two services that most often dominate a WSL boot when either takes a
  second or more. A heavy service such as Docker can start on first use
  instead: `sudo systemctl disable docker.service containerd.service` keeps
  `docker.socket`, which starts Docker when a client connects. Containers with
  a restart policy then start only after Docker does. A service that holds boot
  until a network is online, `systemd-networkd-wait-online.service` or
  `NetworkManager-wait-online.service`, is rarely needed because WSL sets up
  the network before your distribution starts; `sudo systemctl disable` on the
  unit the check names skips that wait. Any other slow service gets the general
  advice only.
- **Slow shell startup files.** The startup check times your shell and, with
  Bash 5, lists its slowest lines. Version managers initialized on every shell
  start, such as pyenv, nvm and conda, are common causes; their documentation
  describes caching or lazy loading. To trace every line yourself, run
  `PS4='+$EPOCHREALTIME ' bash -lixc exit 2>&1 | less`.
- **Windows `PATH` lookups.** WSL appends the Windows `PATH` by default, so
  lookups for missing commands search many `/mnt/c` directories. Setting
  `appendWindowsPath = false` under `[interop]` in `/etc/wsl.conf` avoids that,
  but Windows commands such as `code` then need their full paths.

When a shell starts, the Automexia Bash and Zsh integrations run one short
helper that reads the distro name, and they verify generated aliases if you
have any. In WSL they leave the Windows `PATH` folders out when they look for
`eza`. The startup check lists their lines too when they are slow.

## WSL uses a lot of memory (`vmmemWSL`)

WSL 2 runs all your distributions in one virtual machine, which Task Manager
shows as `vmmemWSL` (or `vmmem`). Linux uses spare memory to cache files. WSL
gives that cache back to Windows when it is idle, by default in recent releases,
and lets the machine use up to half of the PC's memory.

- Run `wsl --version`. If the command is not recognized or shows a version older
  than 2.0.0, run `wsl --update`.
- In Automexia, open **Settings > Shell** and compare the
  [WSL resource profiles](CONFIGURATION.md#wsl-resource-profiles). Low memory
  limits how much the virtual machine may use.
- With keep-warm on, the virtual machine stays running while you do not use it.
  A [time after closing](CONFIGURATION.md#time-after-closing) lets WSL stop once
  Automexia has been closed for that long, and `keep-warm = false` under `[wsl]`
  lets it stop whenever it is idle. In both cases the next `wsl` after a stop
  waits for it to start again.

## `ls` has no icons or category colors

- PowerShell/CMD: rerun `cargo automexia`; check that
  `AUTOMEXIA_PLAIN_LS` is not `1`.
- Bash/Zsh: install `eza` for enhanced listings. Without it, Automexia
  deliberately falls back to native `ls`.
- In WSL, the guest shell needs the Automexia hook and `eza` on its own `PATH`.
- Use `command ls` on Unix or set `AUTOMEXIA_PLAIN_LS=1` before shell startup
  when you intentionally want plain output.

Formatting never changes PowerShell pipeline object types. If a script parses
display text, replace it with object/property access or an explicit native
command.

## Image preview is empty, black, or does not open

1. Use a local PNG, JPEG, GIF, BMP, ICO, WebP, or TIFF regular file. SVG, PDF,
   URLs, arbitrary UNC paths, symlinks, devices, and pipes are rejected.
2. Hover the printed path for at least 100 ms, click to pin, or select it and
   press `Ctrl+Alt+I` (`Cmd+Alt+I` on macOS).
3. For spaces or parentheses, print/select the complete path; quoted paths are
   supported.
4. In a mouse-reporting TUI, hold `Shift` for host-UI pointer ownership.
5. Run `cargo xtask test image-rendering`; on a controlled Windows display use
   `cargo xtask test image-rendering --native-gui`.

Review the file/dimension/cache limits and WSL path rules in
[Image previews](IMAGE-PREVIEWS.md). A rejected or stale decode must remove the
card rather than paint uninitialized pixels.

## Prompt, cursor, or footer moves during resize

Run the deterministic suite:

```text
cargo xtask test resize-stress
```

On a controlled Windows desktop, also run:

```text
cargo xtask test resize-stress --native-gui
```

The footer is a real pane-bottom reservation; it must not float in unused grid
space. At an extremely short pane it intentionally folds away below 112 logical
pixels and returns when the pane grows. Pane-local tab rails similarly fold
below their documented minimum. See [Liquid Hacker UX](LIQUID-HACKER-UX.md).

## WSL reports poor I/O performance

This is expected when Linux Cargo reads a checkout under `/mnt/c` or `/mnt/d`.
Move Linux work to a WSL-native checkout such as `~/src/automexia-terminal` and
keep Windows/MSVC work in the NTFS checkout. Do not share `target/` between
them. The complete workflow is in [Windows and WSL development](WSL-DEVELOPMENT.md).

## `cargo clean` or `cargo purge` reports "Access is denied" on Windows

Windows does not let Cargo delete an executable while a process runs it.
Earlier versions of `cargo automexia` ran a copy of the debug build from
`target\automexia-runtime`, so `cargo clean` failed on that copy for as long as
it ran. A copy can run after the last window closes: with keep-warm on, the
default, a hidden `automexia.exe --automexia-wsl-warm-up` helper keeps running
from the same copy. The [`wsl` section](#wsl-takes-a-long-time-to-open)
describes the helper.

Current `cargo automexia` runs its copies from a directory beside your other
local Automexia data, outside the Cargo target, so `cargo clean` no longer
meets a running copy. The first launch after you update removes the earlier
`target\automexia-runtime` folder once nothing in it runs. If a launch reports
copies it retained, or `cargo clean` still fails, release the process that
holds the old copy, then clean again:

1. End the helper. With an Automexia window open, set `keep-warm = false` under
   `[wsl]` in the [configuration](CONFIGURATION.md#wsl); Automexia then stops
   the helper. Or run `wsl --shutdown`, which stops every running distro and
   ends the helper with them.
2. Close every Automexia window you started from the checkout. If the failing
   path is still in use, open Task Manager, find the `automexia.exe` whose
   file location is that path, and end it.
3. Run `cargo clean` or `cargo purge` again. Or run `cargo automexia` once
   more, which removes copies that no longer run.

To see the launch copies' location and size, run `cargo storage`; set
`AUTOMEXIA_LAUNCH_DIR` to an absolute directory to keep them elsewhere. The
directory holds only copies of the debug build and the console runtime, so you
can delete it whenever Automexia is not running.

## C: or D: is filling up

First inspect rather than delete:

```text
cargo storage
```

Remove workspace build artifacts with:

```text
cargo purge
```

The copies that `cargo automexia` runs are outside the target and are not
removed by it; `cargo storage` shows their size and location.

The complete gate uses an isolated target and removes it after ordinary success
or failure. If `AUTOMEXIA_KEEP_VERIFY_TARGET=1` was set for diagnosis, unset it
and purge afterward. Also inspect separate Windows and WSL targets; cleaning one
checkout does not clean the other.

## Configuration reload fails

Automexia keeps the last known-good runtime configuration. Check the reported
TOML error, correct the file, then invoke a user binding for `ReloadConfig` or
restart the application. The main config is limited to 4 MiB and a theme to
1 MiB; non-regular or invalid UTF-8 files are rejected. Start from the minimal
example in [Configuration](CONFIGURATION.md).

## Fullscreen appears dimmer on Windows

Automexia does not change brightness. It pins the surface to SDR sRGB and holds
a route-scoped display-required request while fullscreen. Content-adaptive
brightness/contrast, local dimming, HDR SDR-content brightness, or monitor Eco
mode can still react to a mostly dark screen. Follow the OS/display steps in
[Support](../SUPPORT.md#windows-fullscreen-brightness).

## A new OS window closes every window

The native/custom close control and `CloseWindow` action close only the current
OS window. `Quit` intentionally exits the application. If current `main`
reproduces cross-window teardown, capture the exact shortcut/control, shell,
and `automexia --version`, then run the native window/resize gate and report a
platform regression.

## The terminal stays visible after closing

Current source dismisses confirmed closing windows before native shell and
background-service waits. It also drains saturated Windows output during PTY
teardown and retains final buffered output before pipe EOF. Restart a build
containing these changes; the earlier 0.4.0 package does not contain them.

Distinguish a window that remains visible from a process that is briefly
finishing cleanup. If either remains stuck, report which close control was used,
the number of windows/panes, whether a command was producing output, OS/build,
shell and application version. Do not include private command contents or paths.

## Report a reproducible issue

Open the command palette (`Ctrl+Shift+P`, `Cmd+Shift+P` on macOS) and choose
**Report a Problem**. Automexia first shows what it would fill in:

- the Automexia version;
- the kind of system, such as `Windows with WSL` or `Linux (Wayland)`;
- the processor type, such as `x86_64`.

Nothing else is filled in: no names, paths, commands or screen text. Choose
**Open form** and your browser opens the bug form on GitHub. Automexia itself
sends nothing, and the report is filed only if you submit the form there. A
GitHub account is needed to submit it. **Cancel** does nothing.

You can bind the command to a key with the `ReportProblem` action; see
[Keyboard](KEYBOARD.md).

In the form, include:

- `automexia --version`;
- OS version, architecture, shell, display server, and GPU/driver where relevant;
- the smallest reproduction and whether it happens with default config;
- focused command output with secrets and private paths removed;
- a screenshot only when visual state is material.

Use [Support](../SUPPORT.md) for public defects and follow the current private
reporting route in [Security](../SECURITY.md) for vulnerabilities.
