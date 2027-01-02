<p align="center">
  <img src="assets/brand/automexia-terminal-source-512.png" alt="Automexia Terminal logo" width="120">
</p>

<h1 align="center">Automexia Terminal</h1>

<p align="center">
  <strong>The Windows and WSL terminal that makes command output readable.</strong>
</p>

<p align="center">
  Free, open source and cross-platform: Windows, Linux and macOS. Currently in alpha.
</p>

<p align="center">
  <a href="#get-automexia"><strong>Download</strong></a> ·
  <a href="#what-you-get">Features</a> ·
  <a href="docs/user-guide/index.md">User guide</a> ·
  <a href="CONTRIBUTING.md">Contribute</a>
</p>

<p align="center">
  <a href="https://github.com/AmjedAllaya/automexia/releases"><img src="https://img.shields.io/github/v/release/AmjedAllaya/automexia?include_prereleases&label=release" alt="Latest release"></a>
  <a href="https://github.com/AmjedAllaya/automexia/actions/workflows/ci.yml"><img src="https://github.com/AmjedAllaya/automexia/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI status"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
</p>

![Automexia with two window tabs and three split panes: a Kubernetes table that wraps to fit its pane, colored Git status output, and a pane with its own local tabs.](assets/screenshots/hero.png)

<sub>All screenshots are real captures of the Linux build. Project names and command output are fictional demo data.</sub>

## The same output, easier to read

![The same kubectl output twice. As plain text every row looks alike. In Automexia it is a bordered table where the crashing pod is red and the pending pod is amber.](assets/screenshots/before-after.png)

Automexia looks at the shape of ordinary command output and styles it. Tables get
headers and rows you can follow, failures stand out in red and waiting states in
amber. You keep your shell and your tools, there is nothing to set up, and copying
still gives you the original text.

## Get Automexia

On Linux or macOS:

```sh
curl -fsSL https://raw.githubusercontent.com/AmjedAllaya/automexia/main/packaging/install/install.sh | sh
```

On Windows, in PowerShell:

```powershell
irm https://raw.githubusercontent.com/AmjedAllaya/automexia/main/packaging/install/install.ps1 | iex
```

The installer takes the newest release for your computer and checks the download
against that release's checksums, plus their signature when
[minisign](https://jedisct1.github.io/minisign/) is installed.
[Install a release](docs/INSTALLATION.md#install-a-release) lists the options,
including how to remove it.

Or download a package yourself from
**[Releases](https://github.com/AmjedAllaya/automexia/releases)**:

| System | What to download |
|---|---|
| Windows, x64 or Arm64 | `.msi` installer or portable `.zip` |
| macOS, Apple Silicon or Intel | universal `.dmg` |
| Linux, x64 or Arm64 (glibc 2.35 or newer) | `.deb`, `.rpm` or portable `.tar.gz` |

> [!IMPORTANT]
> This is alpha software. The builds are not code signed yet and the macOS app is
> not notarized, so Windows names an unknown publisher and your system may warn
> about or block a package you download in a browser. Each release explains how
> to verify its downloads. You can also [build from source](#build-from-source).

Five things to try first:

| Try this | Windows and Linux | macOS |
|---|---|---|
| Find any action in the command palette | `Ctrl+Shift+P` | `Cmd+Shift+P` |
| Split the pane right or down | `Alt+Shift+J` / `Alt+Shift+D` | `Cmd+D` / `Cmd+Shift+D` |
| Sort and filter the last table | `Ctrl+Shift+F7` | `Ctrl+Shift+F7` |
| Open Quick Actions | `Ctrl+Shift+O` | `Cmd+Shift+O` |
| Save the last command as a Quick Action | `Ctrl+Shift+E` | `Cmd+Shift+E` |
| Preview themes | `Ctrl+Shift+F3` | `Cmd+Shift+F3` |

## What you get

### Output you can scan

![A test run in Automexia: warnings in amber, the failed test in red, passing tests in green, and the file and line highlighted.](assets/screenshots/readable-output.png)

Errors, warnings, diffs, test results, Git status, Kubernetes readiness, paths,
sizes and prompts are recognized by how they look, so it also works for tools
Automexia has never heard of. Colors that your program sets itself always win.
See [Readable output](docs/user-guide/readable-output.md).

### Tables you can work with

![The focused table viewer showing four of seven rows after filtering for the default namespace, with keys for sort, mark, copy and format.](assets/screenshots/table-viewer.png)

Open any table with a header in the focused viewer. Filter it, sort by a column,
mark rows, and copy it as plain text, TSV, CSV, Markdown or JSON. See
[Table output](docs/user-guide/table-output.md).

### Commands you keep, reviewed before they run

![Quick Actions listing saved Docker, Kubernetes and Git commands, each marked read-only or mutating.](assets/screenshots/quick-actions.png)

Save commands you type often, add blanks for the parts that change, or chain
several into a workflow. Ready-made starters cover Git, Docker, Kubernetes, Helm,
Terraform, the major cloud command lines and more. A chosen command is put on your
prompt for you to read. Nothing runs until you press Enter or approve a workflow.
See [Quick Actions](docs/user-guide/quick-actions.md).

### Panes, two levels of tabs, and history that tells you more

- Window tabs for separate projects, split panes for side-by-side work, and local
  tabs inside a single pane.
- Each command in an integrated shell shows whether it worked, how long it took
  and when it finished.
- Search one pane or every visible pane, and jump between commands.

See [Workspaces](docs/user-guide/workspace.md) and
[Commands and shells](docs/user-guide/commands-and-shell.md).

### At home on Windows and WSL

- PowerShell, Command Prompt and WSL, alongside Bash, Zsh and Fish. The tab names
  the real shell or distribution.
- On Windows, Automexia keeps a WSL distribution warm so `wsl` opens without the
  cold-start wait. You can [turn this off](docs/CONFIGURATION.md#wsl).
- Inside WSL, `amx cd desktop` takes you straight to your Windows desktop, and
  `documents` or `downloads` work the same way. See
  [Named places](docs/user-guide/places.md).

### Make it yours

![The same table in four built-in themes: Aurora Night, Catppuccin Mocha, Arctic Day and Catppuccin Latte.](assets/screenshots/themes.png)

Eight built-in themes, including Catppuccin and a true-black theme for OLED
screens. Change colors, fonts, tabs, footer and shortcuts in the app with a live
preview, or in a [TOML file](docs/CONFIGURATION.md). Coming from Ghostty or Rio?
See [Migration](docs/MIGRATION.md) and
[Ghostty keyboard compatibility](docs/GHOSTTY-KEYBOARD-COMPATIBILITY.md).

### Also included

- **Images in the terminal:** hover an image path to preview it, with Sixel, Kitty
  and iTerm2 protocol support. See [Image previews](docs/IMAGE-PREVIEWS.md).
- **SSH hosts at hand:** search the hosts in the SSH config files you choose.
  Connections are still made by system OpenSSH, with your own keys. See
  [Connection Hub](docs/user-guide/connection-hub-and-ssh.md).
- **AI coding agents (first version, off by default):** see which pane's coding
  agent is working or waiting, and answer approvals from one board.
  See [Agent workspace](docs/user-guide/agent-workspace.md).
- **Accessibility:** keyboard operation, visible focus, high contrast and reduced
  motion. See [Accessibility](docs/ACCESSIBILITY.md).

## Your shell, your data

- No account, no telemetry, and no AI model required.
- Paste and insert never press Enter for you.
- Shell integration applies to the session. Your shell profiles are only changed
  if you ask for it.
- SSH passwords and keys stay with OpenSSH and your operating system.

Found a security problem? Please report it privately, as described in the
[security policy](SECURITY.md).

## Build from source

Automexia builds on Windows, Linux and macOS. Install the prerequisites listed in
[Build and run](docs/INSTALLATION.md), then:

```text
git clone https://github.com/AmjedAllaya/automexia.git
cd automexia
cargo dev
```

`cargo dev` checks, builds and opens Automexia. After it has passed once,
`cargo automexia` is the faster way to rebuild and launch.

## Get involved

- **Report a bug or suggest a feature** with a short
  [issue form](https://github.com/AmjedAllaya/automexia/issues/new/choose),
  or choose **Report a Problem** in the command palette.
- **Make your first contribution:** start with
  [Contributing](CONTRIBUTING.md#your-first-contribution). Documentation fixes and
  platform testing are very welcome.
- **Spread the word:** if Automexia makes your output easier to read, star the
  repository so others can find it.

## Documentation

[User guide](docs/user-guide/index.md) ·
[Features and status](docs/FEATURES.md) ·
[Platforms](docs/PLATFORMS.md) ·
[Keyboard](docs/KEYBOARD.md) ·
[Configuration](docs/CONFIGURATION.md) ·
[Architecture](docs/ARCHITECTURE.md) ·
[All documentation](docs/index.md)

## Built on Rio

Automexia Terminal is derived from [Rio](https://github.com/raphamorim/rio), the
terminal created by [Raphael Amorim](https://github.com/raphamorim), and keeps
Rio's Git history and copyright notices. Thank you to Raphael and every Rio
contributor. Parts of the engine were also ported from
[Ghostty](https://github.com/ghostty-org/ghostty), by Mitchell Hashimoto and its
contributors. Details are in [NOTICE.md](NOTICE.md), [UPSTREAM.md](UPSTREAM.md)
and the [third-party notices](THIRD_PARTY_NOTICES.md).

## License

Automexia Terminal is available under the [MIT License](LICENSE). Bundled fonts
and some included components have their own licenses, listed in the
[third-party notices](THIRD_PARTY_NOTICES.md).
