# Start and launch sessions

Choose a shell, starting directory, or program for an installed build or source checkout.

## Choose a launch approach

| Situation | Recommended approach | Why |
|---|---|---|
| Open a normal terminal | `automexia` | Uses your configured/default shell and normal settings. |
| Start directly in a task or project directory | `automexia --working-dir <PATH>` | Avoids an extra `cd` and makes the initial context explicit. |
| Start one specific program/shell | `automexia [other options] -e <PROGRAM> [ARGS...]` | Launches that program instead of the configured shell. |
| Generate a starter config | `automexia --write-config` | Creates a non-overwriting user config. |
| Diagnose an Automexia shell-integration problem | `automexia shell-integration doctor` | Read-only health information. |
| First run from a source checkout | `cargo dev` | Runs the full contributor gate, builds, then opens Automexia. |
| Normal edit/build/run after the full gate passed | `cargo automexia` | Faster incremental source-development loop. |
| Verify source without opening a window | `cargo ready` | Full contributor gate with no launch. |

## 1. Normal application launch

With the Automexia executable on your `PATH`, start it with:

```text
automexia
```

By default, Automexia starts PowerShell on Windows or the login shell on Unix.
Supported integration applies only to that session; launch does not rewrite shell profiles.

Useful discovery commands are:

```text
automexia --help
automexia --version
```

Check which commands your installed version provides.

## 2. Start in a specific directory

Use `--working-dir` / `-w` when the directory is part of the session you want to create:

```text
automexia --working-dir D:\work\my-project
```

```text
automexia --working-dir ~/work/my-project
```

A leading `~` is your home folder, also on Windows. If the folder is missing or
cannot be entered, Automexia names it in a warning and starts in the default
folder. The same applies to the `working-dir` setting.

### When to use this instead of `cd`

Use `--working-dir` in shortcuts, scripts, or project launchers.
Use shell `cd` to change directories in an open session.

For repeated launches, pass `--working-dir` from a shortcut or script instead of
storing project paths in global settings.

## 3. Start a specific shell or command

Use `-e` / `--command` to replace the configured shell for that launch:

```text
automexia -e pwsh -NoLogo
```

```text
automexia --working-dir D:\work -e pwsh -NoLogo
```

```text
automexia --working-dir ~/work -e zsh -l
```

**Important:** `-e` must be the final Automexia option because every value after the program name is passed to that program as an argument.

### Temporary override or permanent setting?

- Use `-e` when you need a different shell/program **for one launch**.
- Use `[shell]` in `config.toml` when you want that shell **as your normal default**.
- Use a separate desktop/script launcher when you regularly switch between several fixed launch profiles.

Permanent shell configuration is covered in [Configuration and customization](customization.md).

## 4. Launch for a single task

`-e` can launch a program directly rather than opening the normal interactive shell. For example:

```text
automexia --working-dir ~/work/project -e python
```

or:

```text
automexia --working-dir D:\work\project -e pwsh -NoLogo
```

Use this for an interactive interpreter such as Python, a monitor, or another
interactive tool. For pipelines, redirection, expansion, or aliases, start a
shell and enter the command there.

Automexia passes arguments directly to the program. It does not parse them as shell code.

## 5. Create the first configuration

Automexia works with no config file. Create a starter without overwriting an existing file:

```text
automexia --write-config
```

You can also choose an explicit file:

```text
automexia --write-config D:\configs\automexia.toml
```

Then open the config using the normal shortcut:

- Windows: `Ctrl+,`
- Linux/BSD: `Ctrl+Shift+,`
- macOS: `Cmd+,`

The config root is:

| Platform | Default root |
|---|---|
| Windows | `%LOCALAPPDATA%\Automexia\Terminal` |
| macOS | `~/Library/Application Support/io.github.AmjedAllaya.AutomexiaTerminal` |
| Linux | `$XDG_CONFIG_HOME/automexia`, or `~/.config/automexia` |

Start with only the values you need; omitted settings retain tested defaults. See [Configuration and customization](customization.md) for a practical workflow and [Configuration reference](../CONFIGURATION.md) for the complete schema.

## 6. Optional logging for one launch

To write an Automexia log file for the current launch:

```text
automexia --enable-log-file
```

Logs are saved under the configuration root. Enable them for diagnosis and
redact paths and process details before sharing.

## 7. First run from source

If you are using the repository rather than a packaged build, run the environment report first:

```text
cargo xtask doctor
```

Then use:

```text
cargo dev
```

`cargo dev` performs the complete contributor verification path, builds the debug executable, checks its version, provides session-only integration, and opens the terminal only after the gate passes.

After one successful complete gate, the normal incremental loop is:

```text
cargo automexia
```

When you want verification without opening the app:

```text
cargo ready
```

These Cargo commands are for source development only.

## 8. Confirm that the session started correctly

A healthy first session should show:

1. A tab title that identifies the actual shell/profile or WSL distribution.
2. Prompt context and the complete working path before you type the first character.
3. The terminal input row below that context.
4. A pane footer containing operational information such as encoding, newline convention, grid size, and local time when the pane is large enough to show it.
5. Normal shell behavior: history, quoting, completion, scripts, and tools continue to be owned by the shell.

If icon-aware `ls`/`ll`, prompt metadata, or other shell-enhanced behavior is missing, continue with [Commands and shell workflows](commands-and-shell.md) and [Troubleshooting](../TROUBLESHOOTING.md).

## 9. Open as Administrator on Windows

Open the command palette (`Ctrl+Shift+P`) and choose **Open as Administrator**.
Windows asks for permission, then a second Automexia window opens with
administrator rights. Its title starts with "Administrator:" and its tabs with
"Admin:". Choosing No in the Windows prompt opens nothing.

The new window runs the shell of the pane you were in and starts in your
configured `working-dir`, or else your home folder. It does not start in the
folder you had changed to. A named profile's environment variables and theme are
not carried over.

Windows does not allow an administrator tab inside an ordinary window, which is
why this is a separate window. In that window, **Open as Administrator** just
opens another tab. The window neither restores nor saves your session, does not
check for updates and does not register your system-wide hotkey; your ordinary
windows keep doing that ([ADR 0132](../adr/0132-administrator-windows.md)).

To give it a key, bind the `OpenAsAdministrator` action
([custom bindings](../KEYBOARD.md#custom-bindings)).

## 10. Make Automexia your default terminal

Your default terminal is the one your computer opens when something needs a
terminal. Automexia asks whether it should be that terminal. Choose:

- **Set as default** to do it now.
- **Ask later** to be asked again in a week.
- **No thanks** to not be asked again.

Typing or clicking outside the question closes it, and it may come back on
another day. A question you answer or close leaves the screen at once.

The question uses your terminal font. With a wide font its text is drawn a
little smaller, so that it stays whole.

You can change your mind at any time. In **Settings**, choose **Set as default
terminal** or **Restore previous default terminal**. The command palette has
**Set as Default Terminal** and **Restore Previous Default Terminal**, and so
does the command line:

```text
automexia default-terminal enable
automexia default-terminal status
automexia default-terminal disable
```

Only your own settings change, never another account's. Restoring brings back the
terminal you used before. If you have chosen a different one since, it stays.

### On Windows

Console programs that you start outside Automexia, such as a script you
double-click or a shortcut to PowerShell, open in an Automexia window instead of
the Windows console window.

- Windows 11, or Windows 10 22H2 with its May 2023 update or later.
- Windows Terminal 1.22 or later must be installed, because Windows passes
  programs on through its console host. It is not opened. Windows lets no other
  program load its files where they are, so Automexia keeps a checked copy of one
  small library in the `state\handoff` folder of its data folder.
- Programs that run as administrator still open in the Windows console window.
- If you move or replace the folder Automexia runs from, starting Automexia again
  points the choice at the new place.
- The window closes when its program ends, even if the program fails, as the
  Windows console window does.
- Windows Settings shows "Let Windows decide" while Automexia is chosen. Choosing
  another terminal there also turns this off.
- A window opened this way neither restores nor saves your session, does not
  check for updates and does not register your system-wide hotkey. Its new tabs
  start in your home folder ([ADR 0133](../adr/0133-default-terminal.md)).
- Restore the previous terminal before removing Automexia.

### On Linux and BSD

Your desktop's shortcut for a terminal, and apps that ask the desktop for one,
open Automexia.

- Works with GNOME (including Ubuntu), Cinnamon, MATE, KDE Plasma and Xfce, and
  with any desktop that uses `xdg-terminal-exec`. Other window managers, such as
  i3 or Sway without it, keep the terminal in their own settings.
- Automexia must be installed by a package or the install script. It is not
  offered inside a Flatpak or to the root account.
- Your desktop is pointed at a small script,
  `~/.local/share/automexia/default-terminal`. It starts Automexia, or your
  earlier terminal if Automexia has been removed.

### On macOS

Double-clicked `.command` and `.tool` scripts and Unix programs open in
Automexia.

- Put Automexia in your Applications folder first.
- macOS asks you to confirm, once for scripts and once for programs. Choose
  **Use “Automexia Terminal”** in each window. It asks again when you restore.
- Automexia shows the file's name and asks before it runs it, and says when the
  file was downloaded.
- Apps that open Terminal by name still open Terminal.
- If you remove Automexia, macOS goes back to Terminal on its own. To get
  another terminal back instead, restore before you remove it.

Automexia keeps your answer and your earlier choice in the `default-terminal`
folder of its configuration folder ([ADR 0134](../adr/0134-offer-default-terminal.md)).

## 11. What to learn next

Read [Workspaces, tabs, and panes](workspace.md) to arrange sessions and choose
between fresh and cloned splits.
