# CLI and contributor command reference

This reference covers installed application commands and repository contributor
commands. Use your installed version's `--help` to check availability.

## Application command

```text
automexia [OPTIONS] [COMMAND]
```

| Option | Meaning |
|---|---|
| `-e, --command <PROGRAM> [ARGS...]` | Launch a program instead of the configured shell. It is final because remaining values are program arguments. |
| `-w, --working-dir <PATH>` | Start in an existing directory; a leading `~` is your home folder. Invalid paths fall back safely with a warning. |
| `--write-config [PATH]` | Create starter configuration without overwriting an existing file. |
| `--enable-log-file` | Enable a launch log under the Automexia configuration root; review before sharing. |
| `--title-placeholder <TEXT>` | Set the initial title placeholder. |
| `--app-id <ID>` | Override Wayland app ID or X11 class on Linux/BSD. |
| `-h, --help` | Print help. |
| `-V, --version` | Print version. |

Help is generated from the same command and option definitions used by the
parser. It wraps to the terminal width when that width is available, accepts a
bounded `COLUMNS` hint for redirected shells, and defaults to 100 columns when
the width is unknown. Redirected help is plain text without artwork or ANSI
decoration. `automexia about` prints version information with the full ASCII
artwork when an interactive terminal has room, or a compact wordmark otherwise.
`automexia logo` prints the full plain artwork when redirected and uses the
compact wordmark in a small interactive terminal. The same commands are
available through the session-local `amx` helper. On Windows, builds that
include the console `amx.exe` forward arguments and standard streams to the
application; GUI-only bundles use the synchronous PowerShell compatibility
wrapper for captured or redirected output.

Everything after the explicit program is passed as an exact argument. Do not
use this option as a replacement for shell pipelines, redirects, aliases,
functions, or expansion; enter those in the real shell.

Automexia passes `--shell-program=<PROGRAM>` and one `--shell-arg=<ARG>` per
argument to a window it opens for itself, such as
[an administrator window](user-guide/start-and-launch.md#9-open-as-administrator-on-windows).
They are left out of `--help`. Unlike `-e`, no value can be read as an Automexia
option. Use `-e` in your own shortcuts and scripts.

## Configuration check

```text
automexia config check [FILE] [--strict]
```

Says whether a configuration file loads and names the settings in it that
nothing reads. Without `FILE` it checks the file Automexia loads. It only reads:
it opens no window and writes nothing. It exits with `0` when the file loads (or
there is none) and `1` when it would not load or, with `--strict`, when it has a
warning. See [Check a configuration file](CONFIGURATION.md#check-a-configuration-file).

## Update check

```text
automexia update check
```

Asks GitHub whether a newer release is published, verifies its signature, and
prints the version with its release page and, on a portable installation with
installing switched on, the command that installs it. It installs nothing and opens no
window. It exits with `0` when the check answered and `1` when it could not.
The network request is made by the separate `automexia-update-helper` program.
See [Checking for updates](UPDATES.md#checking-for-updates).

## Update install and rollback

```text
automexia update install
automexia update rollback
```

`install` downloads the newest release, verifies it and replaces the files of
this installation. It is switched off by default: set
`AUTOMEXIA_UPDATE_PREVIEW=1` to use it before the updater is complete.
`rollback` puts back what the last install replaced. `install` works for every
published package: the portable ZIP and tarball, the Windows installer, the
Linux DEB and RPM and the macOS disk image. A copy built from source is told to
download a release by hand. `rollback` works for the ZIP, the tarball and the
disk image. They exit with `0` on success, or when there is nothing newer to
install, and with `1` otherwise. See
[Installing an update](UPDATES.md#installing-an-update).

## Default terminal

```text
automexia default-terminal enable
automexia default-terminal disable
automexia default-terminal status
```

On Windows, Linux, BSD and macOS. `enable` makes Automexia your computer's
default terminal; `disable` puts the earlier one back; `status` says which
applies. `enable` exits with status 1 and says what is missing on a computer that
cannot do this. See
[Make Automexia your default terminal](user-guide/start-and-launch.md#10-make-automexia-your-default-terminal).

## Servers

`automexia connect` (`amx connect`) opens and saves servers. They are the saved
connections of the [Connection Hub](user-guide/connection-hub-and-ssh.md#save-and-open-servers-from-the-prompt)
and the hosts in your `~/.ssh/config`.

| Command | Meaning |
|---|---|
| `connect` | Choose a server by number or name. Without a terminal to ask in, print the list. |
| `connect NAME [-t] [COMMAND...]` | Open a server, or run one command there, as `ssh` does. The start of the name is enough. A name that is not in the list, and any address, goes to `ssh` as typed. `-t` gives the command a terminal. |
| `connect LIST COMMAND...` | Run one command on several servers at once. `LIST` is names, addresses and tags separated by commas: `web-01,web-02`, `tag:web`, `@web`. Names are written in full. |
| `connect NAME --print` | Print the `ssh` command and start nothing. |
| `connect open NAME` | The same for a server called `add`, `help`, `import`, `list`, `open` or `remove`. |
| `connect add [NAME] ADDRESS` | Save `host`, `user@host` or `user@host:port`. |
| `connect add [NAME] ssh ...` | Save the server of a whole `ssh` command, with its jump hosts, key file and forwards. |
| `connect import aws\|gcloud\|azure [-- OPTIONS...]` | Save the servers of a cloud. Its own command is asked, with your `OPTIONS`. |
| `connect import -` | Save the servers of a list on the standard input: on each line a name and an address, or an `ssh` command. |
| `connect list [--json \| --names] [--tag TAG] [--saved]` | List them, the last used first. `--tag` keeps those with that tag, `--saved` leaves out the hosts of your SSH settings. |
| `connect remove NAME [--yes]` | Remove a saved one by its full name. |

`add` takes `--tag TAG` (repeat for more), `--open` to open the server at once, and
`--replace` to change the address of a saved one. `-J HOST` and `-i PATH` can also
follow the address on their own; a jump host can be a saved server's full name, and
a relative key file path starts in the current folder. `connect` ends with the status
of `ssh` when it started it, and with 1 when it could not decide or save.

`import` shows what it found and asks before it saves. It takes `--yes` to save
without asking, `--tag TAG` (repeat for more), `--user NAME`, `--key PATH` and
`--jump HOST` for all of them, and `--private` to use private addresses. Importing
again adds new servers and brings changed addresses up to date.

Options go before the server; everything after it is the command. For a list or a
tag there are also:

| Option | Meaning |
|---|---|
| `--group` | Show each output as a whole at the end, and equal outputs once, under the names of their servers. |
| `--parallel COUNT` | Work on this many servers at once, from 1 to 64. The default is 16. |
| `--stop-on-failure` | Start no further server once the command failed on one. |
| `-y`, `--yes` | Do not ask before using a server tagged `production`. |

A command for a list gets no input and no terminal, and cannot ask for a password
or a new host key. It ends with 0 when it succeeded on every server, otherwise
with 1. One command runs on at most 256 servers.

## Go to a place

`automexia cd [place[/subfolder]]` lists the named places (home, desktop,
documents, downloads, pictures, music, videos, and `winhome` in Windows-backed
WSL) or resolves one. `--print` prints the folder without changing anything; a
bare `cd <place>` only works in an integrated shell, whose `amx` function enters
the printed folder (in Command Prompt, the `amxcd <place>` macro does). Names are
not case sensitive and a unique prefix works. A `[places]` table in the user
`amx.toml` adds names of your own, which win over a built-in name. See
[places and their limits](user-guide/places.md).

## Open a directory

`automexia open [directory]` opens an existing directory in the desktop file
manager; the default is `.`. `--preview` resolves the destination without opening
it. Files are rejected. See [directory opening and platform limits](user-guide/open-directory.md).

## Edit a file

`automexia edit <file> [--line N] [--column N]` requests an existing file in
Visual Studio Code by default. `--preview` prints the encoded destination without
opening an editor. `--editor vscode-insiders` selects Insiders for one invocation;
strict user-root `amx.toml` preferences can select or disable editing (the same
file may name places for `amx cd`). See
[editor behavior and limits](user-guide/edit-file.md). The same command is
available as `amx edit` in integrated shells.

## Repository navigation

`automexia repo [root|issues] [--remote NAME] [--preview]` reads a local configured
Git remote and opens its GitHub.com/GitLab.com page. Origin is the default;
`--preview` is offline and does not open a browser. See [repository navigation](user-guide/open-repository.md)
for remote syntax, limits and WSL behavior. Integrated shells use `amx repo`.

## Google search

`automexia search <source> <terms>` supports `google`, `github` (repositories),
`youtube` and `ddg`. `automexia docs <tool> <terms>` searches Google restricted
to official documentation for `kubernetes`, `docker`, `rust`, `python`, `git`
or `terraform`. Both accept `--print-url` before query terms for an offline
preview. Integrated shells expose the same commands as `amx`. Unknown names
fail without fallback. See [search examples](user-guide/google-search.md).

`automexia google <terms>` opens one encoded Google search in the default
browser. Integrated sessions expose `amx google <terms>` without installing a
global alias. `--print-url` before the query previews it offline; `--` allows
leading search operators. See [usage, limits and privacy](user-guide/google-search.md).

## Local actions, aliases, packs, and workspaces

These source-owned local command families are part of the free product. Their
read paths do not start a provider, connection, terminal session, task, or
action. Mutations are preview-first and require the exact `--apply` and revision
arguments shown by current `--help` output.

| Command family | Public behavior |
|---|---|
| `automexia actions <SUBCOMMAND> [OPTIONS]` | List/show/diagnose reviewed Quick Actions; preview or explicitly put, import, export, remove, recover, import simple native aliases, and manage explicit trusted workspace task bridges. |
| `automexia aliases <SUBCOMMAND> [OPTIONS]` | List, preview, test, explicitly publish, disable, regenerate, roll back, diagnose, reload, or remove Automexia-owned shell alias projections. |
| `automexia packs <SUBCOMMAND> [OPTIONS]` | List/show immutable built-in packs, evaluate caller-supplied tool observations, and preview or explicitly materialize one reviewed action; aliases remain disabled. |
| `automexia workspaces <SUBCOMMAND> [OPTIONS]` | List/show declarative workspace metadata and preview explicit put/remove, restore-plan, and recipe-plan operations without implicitly starting a PTY or process. |

Use `automexia <family> --help` and `automexia <family> <subcommand> --help` as
the exact option authority for the installed version. Stable `--json` output is
available where the command help advertises it. Credential values, provider
login, native configuration mutation, implicit Enter, and hidden shell
evaluation are outside these command contracts.

A failing `automexia workspaces` command prints one line that starts with
`workspace command failed:`, says in a sentence what happened and what to do next
(for example to preview again to see the current revision), and ends with a
stable `(code Name)` suffix that scripts can match. It never repeats the input,
path or library content that was refused, and nothing is changed when it fails.

## Git screen

Served by the Git screen extension, which parses its own arguments. See the
[Git screen guide](user-guide/git-screen.md) for its keys.

| Command | Behavior |
|---|---|
| `automexia git [<FOLDER>]` | Open a keyboard screen for the repository that contains `FOLDER` (the current folder by default): changed files, diffs, warnings, staging by file or by line, commit, push, pull, fetch, rebase, tidying commits, cherry-pick, stashes, blame, worktrees, submodules, Git LFS and `.gitignore`, history search, branches, conflicts, undo, and opening a pull request with `gh`. Without a terminal it prints the plain summary instead. |
| `automexia git --plain [<FOLDER>]` | Print the branch, warnings and changed files, then exit. |
| `automexia git --wait [<FOLDER>]` | As the first form, but if the screen cannot open, show why and wait for `Enter`. The `Ctrl+Shift+G` shortcut uses it for the tab it opens. |
| `automexia git --all [<FOLDER>]` | List the repositories in `FOLDER` and up to four folders below it, with what is not committed, not pushed, set aside or half done, and open any of them. Nothing is changed or fetched. |
| `automexia git --practice` | Open the screen on a made-up repository, with exercises under `?`. Your repositories and Git settings are not touched, and it is deleted when you leave. |

It exits with 1 when there is no Git, no working folder or the extension is
switched off, and with 2 for a usage mistake.

## Reviews

Served by the Reviews extension, which is off until you turn it on. It works
through the GitHub CLI (`gh`) and changes only what you ask it to. See the
[review guide](user-guide/review.md).

| Command | Behavior |
|---|---|
| `automexia review [<FOLDER>]` | Open a keyboard screen with the GitHub pull requests, GitLab merge requests and Azure DevOps pull requests waiting for your review, yours and those you take part in, across every account `gh`, `glab` and `az` are signed in to. Search with `/` (which also looks through this folder's commits and decisions and your saved chats), read one with its checks, security alerts, discussion and changes, or commit by commit on GitHub and GitLab, comment on lines, send your review, reply to and resolve conversations, commit the changes comments suggest and record decisions as files on GitHub and GitLab, read and re-run checks, try a change in a fresh copy of your clone, and merge. `i` lists the issues and work items assigned to you, reads one and starts a branch for it. `d` lists the deployments waiting for your approval, to approve or reject. Without a terminal it prints the list instead. |
| `automexia review --plain` | Print the list, then exit. |
| `automexia review --wait [<FOLDER>]` | As the first form, but if the screen cannot open, show why and wait for `Enter`. The `Ctrl+Shift+R` shortcut uses it for the tab it opens. |

`FOLDER`, the current one by default, is the clone whose commits and recorded
decisions join the search, and where branches and trials are made.

It exits with 1 when `gh` is missing or not signed in, or the extension is
switched off, and with 2 for a usage mistake.

## Chats

Served by the Chats extension, which parses its own arguments. See the
[Chats guide](user-guide/chats.md) for how to get an export and for the keys.

| Command | Behavior |
|---|---|
| `automexia chat` | Open a keyboard screen of saved chats to read, search, mark and export them. Without a terminal it lists them. |
| `automexia chat import <PATH>` | Save the chats of a ChatGPT, Claude or Gemini export: the archive, its unpacked folder or one JSON file. |
| `automexia chat list [--search <WORDS>]` | List saved chats, the most recently changed first; with `--search`, those holding every word. |
| `automexia chat show <CHAT> [--marked]` | Print a chat, or its marked messages, as Markdown. |
| `automexia chat remove <CHAT> [--yes]` | Remove a saved chat. Without `--yes` it only says which one. |

It exits with 1 when a file cannot be read, holds no chat export or the
extension is switched off, and with 2 for a usage mistake.

## AI app connector

Served by the connector extension, which is off until you turn it on. An AI app
starts it and talks to it over standard input and output. See the
[connector guide](user-guide/connector.md).

| Command | Behavior |
|---|---|
| `automexia mcp` | Started by an AI app: answer Model Context Protocol requests until the app closes the input. In a terminal it shows the setup instead. |
| `automexia mcp setup` | Show the line that adds Automexia to Claude Code, Codex, Gemini CLI and apps set up with JSON. |

It exits with 1 when its input or output fails, and with 2 for a usage mistake.
A switched-off extension is said in the answer to each request, so that the app
shows it.

## Agent workspace

These commands are served by the optional agent workspace extension, which
parses its own arguments and prints its own help. They follow AI coding agents
(Claude Code, Codex, Qwen Code and GitHub Copilot CLI) that run in your panes and let you answer their
approvals in one place. They do nothing until you turn the extension on (in
Extensions in the command palette, or with `[agents] enabled = true`); see the [agent workspace guide](user-guide/agent-workspace.md) for the whole
flow. Write `agent` as the first argument, as the installed hooks do.

| Command | Behavior |
|---|---|
| `automexia agent board [--spool <DIR>] [--rules <FILE>] [--audit-log <FILE> \| --no-audit] [--managed-dir <DIR>] [--no-alerts]` | Show agent panes and their states, list approvals waiting for you, and answer them with `a` (approve) or `d` (deny, with any words after it sent to the agent as the reason). A proposed plan shows on its card and `v` shows it whole. It warns when two agents change the same file. When an approval starts to wait it also puts the count in the window title, rings the bell and asks for a desktop notification, unless `--no-alerts` is given. Follows the rule file while it runs and appends to the audit log. |
| `automexia agent setup [--agent <claude-code\|codex\|qwen-code\|copilot>]... [--settings-file <FILE>] [--shell <posix\|powershell>] [--rules <FILE> \| --no-rules] [--dry-run \| --yes]` | Connect the agents found on this machine in one guided step: list the hooks it would add to each agent's settings and the starter rule file it would write, ask, then apply with the same backups as `hooks install`. `--agent` connects an agent that is not found, and with one agent `--settings-file` names a file elsewhere, such as inside WSL. Without a terminal it needs `--yes` or `--dry-run`. |
| `automexia agent status [--json] [--spool <DIR>]` | Print what the running board shows, once. |
| `automexia agent hooks <preview\|install\|uninstall\|status> --agent <claude-code\|codex\|qwen-code\|copilot> [--settings-file <FILE>] [--shell <posix\|powershell>]` | Preview, add, remove or check Automexia's hooks in an agent's settings. Installing keeps a backup of the original file and never touches other settings. |
| `automexia agent rules <init [--force] [--path <FILE>]\|check [--path <FILE>]\|path>` | Write a commented starter rule file, check one and report what it contains, or print where it lives. |
| `automexia agent audit <verify [--path <FILE>]\|path>` | Check that the audit log has not been changed, reordered or cut, or print where it lives. |
| `automexia agent audit export [--path <FILE>] [--out <FILE> [--force]] [--format <jsonl\|csv>] [--since <TIME>] [--until <TIME>] [--agent <ID>] [--decision <D>] [--event <E>] [--pane <ID>] [--no-verify]` | Verify the log, then write its records, oldest first, as JSON lines (the log's own lines) or CSV. Times are `YYYY-MM-DD`, RFC 3339 or unix milliseconds. Filters produce a selection that cannot be verified as a chain. |
| `automexia agent doctor [--json] [--agent <claude-code\|codex\|qwen-code\|copilot>]... [--spool <DIR>] [--rules <FILE>] [--audit-log <FILE>] [--managed-dir <DIR>]` | Report what is and is not connected, in words, with the command that fixes each problem. Exits with an error only when something is broken. |
| `automexia agent history [<SESSION>] [--agent <claude-code\|codex>] [--here] [--limit <N>]` | List the sessions Claude Code and Codex saved, newest first, or give the end of an id to see one: task, plan, changed files, commands, tokens and how to continue it. |
| `automexia agent usage [--agent <claude-code\|codex>]` | Add up the tokens in the saved sessions over the last day and week, and show the limits Codex recorded. |
| `automexia agent checkpoint list [--repo <DIR>]` | List the copies of the project saved before each prompt, newest first, with how many files changed after each. |
| `automexia agent checkpoint <show <N>\|restore <N> [--yes]> [--repo <DIR>]` | Show what restoring a checkpoint would change, or with `--yes` restore its files after saving the current ones. Commits and staged changes are not touched, and a file with no current copy is left as it is. |
| `automexia agent worktree add <NAME> [--repo <DIR>] [--base <REV>] [--path <DIR>] [--branch-prefix <P>] [--reuse-branch] [--json]` | Give a task its own Git worktree and branch (`<repository>.worktrees/<name>`, branch `automexia/<name>`). Needs Git. |
| `automexia agent worktree list [--repo <DIR>] [--all] [--status] [--json]` | List the worktrees Automexia made, or all with `--all`; `--status` checks for uncommitted changes. |
| `automexia agent worktree remove <NAME> [--repo <DIR>] [--force] [--delete-branch]` | Remove a worktree. Uncommitted work is kept unless `--force`; the main checkout is never removed. |
| `automexia agent policy keygen --out-dir <DIR> [--name <NAME>] [--force]` | Make a signing key for managed policies: a private secret file and a trust file. |
| `automexia agent policy sign --policy <FILE> --key <FILE> --out-dir <DIR> [--user-allow-rules <keep\|ignore>]` | Sign a rule file and write `policy.toml`, `manifest.json` and `trusted-keys.toml` to deploy to machines. |
| `automexia agent policy <verify [--managed-dir <DIR>]\|path>` | Check a managed policy folder the way the board does, or print the system-wide folder. |
| `automexia agent hook --agent <claude-code\|codex\|qwen-code\|copilot>` | Run by an agent as its hook command. It reads the event from standard input and always exits successfully, so a missing or older Automexia never blocks an agent. |

## Shell integration maintenance

| Command | Behavior |
|---|---|
| `automexia shell-integration doctor` | Read-only health and resource-root report. |
| `automexia shell-integration doctor --wsl [<distro>] [--offer-install]` | On Windows, check the managed hook and `eza` in the selected WSL distribution, or in the default distribution when omitted. `--offer-install` opens a native setup dialog. |
| `automexia shell-integration doctor --wsl [<distro>] --startup` | On Windows, time a launch of the selected or default WSL distribution and show where its startup time goes: systemd boot, the login-session wait, slow services, Windows `PATH` lookups and shell startup. Runs the distribution's login shell up to three times and changes no settings. |
| `automexia shell-integration install [--force] [--quiet]` | Explicitly install or repair only Automexia-owned persistent integration. |
| `automexia shell-integration uninstall [--quiet]` | Remove only Automexia-owned persistent integration. |

For supported Ubuntu and Debian distributions with missing `eza`, choosing
**Install eza** in the dialog starts `sudo apt-get install eza` in that WSL
distribution. The terminal handles the usual authentication and package
confirmation prompts. Name the target distribution explicitly when Windows has
more than one registered. For the desktop entry point and shell requirements, see
[WSL shell integration and setup](SHELL-INTEGRATION.md#wsl-and-remote-shells).

Normal application launch uses session-local integration and does not require
these mutation commands. On Windows, effective PowerShell execution policy is
honored; Automexia does not bypass it.

## Keyboard compatibility inspection

Where supported by the current build, inspection exits before GUI launch and
does not start another terminal:

```text
automexia --list-actions [--aliases] [--unavailable] [--json]
automexia --list-keybinds [--profile automexia|ghostty|ghostty-1.3]
  [--platform linux-bsd|macos|windows] [--origin ORIGIN]
  [--effective] [--shadowing] [--explain TRIGGER_OR_ACTION] [--json]
```

Migration is dry-run first, bounded, explicit to apply, validates the complete
result, creates a backup, and publishes atomically:

```text
automexia migrate ghostty [--input PATH] [--dry-run] [--json]
automexia migrate ghostty [--input PATH] [--output PATH] --apply --confirm
```

Shortcuts are written as in the configuration file, such as `ctrl+shift+v`, and
`--explain` accepts that spelling.

See [Keyboard compatibility](GHOSTTY-KEYBOARD-COMPATIBILITY.md).

## Daily contributor commands

| Command | Result |
|---|---|
| `cargo automexia [-- APP_ARGS...]` | Incremental build, smoke, and launch after the full gate has passed. |
| `cargo ready` | Complete contributor gate without launching. |
| `cargo ci` | Repository CI alias. |
| `cargo qa` | Deeper assurance profile. |
| `cargo storage` | Report repository build-storage use. |
| `cargo purge` | Remove verified workspace build artifacts. It does not remove the launch copies that `cargo storage` reports. |
| `cargo xtask doctor` | Report contributor prerequisites, storage, and platform placement. |
| `cargo xtask check` | Locked metadata, formatting, contracts, lint, tests, build, and smoke. |
| `cargo xtask verify architecture` | Enforce public architecture and capability boundaries. |
| `cargo xtask verify identity` | Enforce public product identity. |
| `cargo xtask verify provenance` | Verify license, notice, attribution, and publication policy. |
| `cargo xtask test conformance` | Run terminal/Unicode conformance. |
| `cargo xtask test resize-stress [--native-gui]` | Run deterministic resize/reflow stress and optional native GUI evidence. |
| `cargo xtask test image-rendering [--native-gui]` | Run image decoder/preview/rendering checks and optional native evidence. |
| `cargo xtask package --check` | Validate package metadata and prerequisites without publishing. |

### Complete source-owned xtask surface

The following commands are also source-owned. Their current `--help` output is
the exact option authority; release, packaging, installation, generation, and
cleanup commands are mutating and require deliberate review.

| Command | Purpose |
|---|---|
| `cargo xtask ready` | Run the complete contributor-ready gate without launching the application. |
| `cargo xtask ci` | Run the repository CI profile. |
| `cargo xtask run [-- APP_ARGS...]` | Build and deliberately launch the application with optional arguments. |
| `cargo xtask dev [-- APP_ARGS...]` | Run the development build/launch workflow. |
| `cargo xtask qa --full [--bundle]` | Run the full assurance profile and optionally validate the bundle. |
| `cargo xtask storage` | Report bounded repository build-storage use. |
| `cargo xtask cache status [--warn-gib N]` | Inventory generated development caches and warn at the selected distinct-usage budget. |
| `cargo xtask cache gc [--scope automatic\|tools\|worktrees\|all] [--grace-hours N] [--apply]` | Preview or apply exact, bounded cache cleanup; cleanup is a dry run without `--apply`. |
| `cargo xtask completion COMMAND [OPTIONS]` | Generate shell completion for the selected contributor command. |
| `cargo xtask verify all` | Run all repository verification owners. |
| `cargo xtask verify keybindings` | Verify the keyboard contract and generated artifacts. |
| `cargo xtask test keybindings` | Run keyboard-contract tests. |
| `cargo xtask test session-clone [--native-windows|--native-wsl]` | Exercise session cloning in the selected native environment. |
| `cargo xtask test image-decoder-fuzz [--seconds N]` | Run the bounded image-decoder fuzz campaign. |
| `cargo xtask generate keybindings <--version 1.3.1|--check>` | Generate or check the pinned keybinding data. |
| `cargo xtask package --target TARGET` | Build the explicitly selected package target. |
| `cargo xtask release --version VERSION` | Run the versioned release workflow; it does not grant publication authority by itself. |
| `cargo xtask changelog assemble --version VERSION [--date YYYY-MM-DD] [--dry-run\|--check\|--json\|--notes-section\|--strict]` | Assemble the fragments in `changes/` into a `CHANGELOG.md` section with the shared `tools/ci/changelog_assemble.py`; it needs no signing credentials. Without a mode flag it writes the changelog and then removes the consumed fragments; `--dry-run`, `--check`, `--json` and `--notes-section` never write. |
| `cargo xtask visual-diff --expected PATH --actual PATH --config PATH --diff PATH --report PATH [--expected-metadata PATH --actual-metadata PATH]` | Compare raster artifacts and write exact pixel/geometry reports. Paired metadata enforces compatible OS, renderer, font, scale and configuration identities. |
| `cargo xtask visual-diff --validate-metadata PATH --image PATH` | Validate bounded capture metadata, image digest and decoded dimensions without claiming a baseline comparison. |
| `cargo xtask visual-diff --compare-receipts --expected-metadata PATH --actual-metadata PATH --actual PATH --report PATH` | Require identical encoded image digests and physical geometry under compatible capture identities. Schema 3 reports explicitly lack expected-image pixel diagnostics. |
| `cargo xtask assurance check-policy` | Validate the local assurance policy. |
| `cargo xtask assurance deep-source` | Run the deep source-assurance profile. |
| `cargo xtask assurance audit-history-secrets` | Audit retained repository history through the bounded secret-scanner workflow. |
| `cargo xtask assurance initialize-vet` | Initialize the dependency-vetting workflow explicitly. |
| `cargo xtask assurance install-hook` | Install a non-blocking local pre-push placeholder; the assurance command remains commented. |
| `cargo xtask assurance install-tools` | Install declared assurance tooling explicitly. |
| `cargo xtask assurance pre-push` | Run the repository-owned local assurance profile explicitly; it is not invoked by the dormant hook. |
| `cargo xtask assurance release-local` | Run the local release-assurance profile without claiming hosted publication. |

Commands that launch, install, generate, package, release, or clean are
mutating by their nature. Review their current help before use.

## Public environment variables

| Variable | Scope |
|---|---|
| `AUTOMEXIA_CONFIG_HOME` | Override the complete writable product root. |
| `AUTOMEXIA_LOG_LEVEL` | Override configured log level. |
| `AUTOMEXIA_SHELL_INTEGRATION` | Marker used for child-shell integration. |
| `AUTOMEXIA_SSH` | Set to `0` before Bash, Zsh or Fish integration loads to keep `ssh` as the plain system command. |
| `AUTOMEXIA_SSH_TERMINFO` | Set to `1` to install Automexia's terminal definition on hosts you connect to with `automexia +ssh` or the typed `ssh` function; `--terminfo=false` overrides it. |
| `CARGO_TARGET_DIR` | Relocate Cargo artifacts; keep it native to the active OS. |
| `AUTOMEXIA_KEEP_VERIFY_TARGET` | Retain an isolated verification target for diagnosis. |
| `AUTOMEXIA_VERIFY_MIN_FREE_GIB` | Override the exhaustive-gate free-space minimum. |
| `AUTOMEXIA_BUILD_MIN_FREE_GIB` | Override the app-build free-space minimum. |
| `AUTOMEXIA_TARGET_WARN_GIB` | Override the target-size warning. |
| `AUTOMEXIA_LAUNCH_DIR` | Absolute directory for the copies `cargo automexia` runs, in a child per Cargo target. Windows defaults to local application data, outside the target, so `cargo clean` meets no running copy. Choose a directory that only you can write. |

Do not lower storage guards in routine development or CI. See
[Configuration](CONFIGURATION.md), [Testing](TESTING.md), and
[WSL development](WSL-DEVELOPMENT.md).

## Assurance evidence anchor compatibility

These headings preserve source-owned feature-matrix references after the
public documentation consolidation. They do not expand shipped behavior,
reintroduce private plans, or replace the current status stated above.

### Focused Xtask Commands

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### Native Alias Imports And Workspace Task Bridges Cp33

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### Reviewed Devops Packs Cp32

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

## CP3.2-CP3.3 lifecycle boundary

CP3.2 pack commands list, inspect, preview, verify, enable, disable, and remove
reviewed static candidates without implicit activation. CP3.3 import and
workspace commands produce bounded candidates only; read paths never start a
provider, network connection, task, terminal session, or action.

## Explicit local tools

`automexia find file <literal>` and `automexia find text <literal>` search the current
directory subtree using installed ripgrep. `automexia explain <command> [subcommand]`
displays offline tealdeer examples without executing them. Each accepts
`--preview` to show exact arguments without launching its client. Missing tools
are never installed automatically. Integrated shells expose these through `amx`.
See [limits, privacy, cancellation and WSL
requirements](user-guide/local-tools.md).

## SSH integration planning

### Interactive SSH wrapper

`automexia +ssh --shell bash -- host-alias` starts system OpenSSH with bundled
remote shell integration. On Windows, invoke `amx +ssh` through the installed
console launcher. `automexia ssh` is an alias for `automexia +ssh`.
Select the account's
actual shell with `--shell bash|zsh|fish|powershell|pwsh`; `powershell` selects
Windows PowerShell and `pwsh` selects PowerShell 7. Native SSH arguments follow
`--` unchanged. Unknown shells use native SSH; no account-shell syntax is guessed.

`--integration off` preserves native behavior. `--integration terminal` keeps
native SSH and adds only the terminal compatibility described below: it never
runs the configuration probe, never injects a remote shell adapter or metadata
scope, and never refuses to connect. `--integration required` rejects
unsupported local invocation/configuration conditions; remote capabilities still
depend on the installed shell and profile. Redirected streams, explicit remote
commands, control operations and incompatible configuration use native SSH in
automatic mode. SSH's exit status is preserved.
If effective configuration cannot be read or classified, automatic mode stops
before connecting; choose `--integration off` for explicit native passthrough.
Classified interactive fallback isolates remote metadata without claiming an
integrated shell. Native noninteractive operations and integration off do not
inject terminal metadata.

Terminal compatibility keeps the remote terminal usable. A pane advertises
Automexia's own terminal type, `xterm-automexia`, when its terminfo entry is
installed locally, and OpenSSH sends that name to the remote host, which usually
has no such entry (`clear`, `less` and `vim` then report an unknown terminal).
In every mode except `off`, the wrapper starts `ssh` with `TERM=xterm-256color`
in that case and adds `-o SendEnv=COLORTERM`, `-o SendEnv=TERM_PROGRAM` and
`-o SendEnv=TERM_PROGRAM_VERSION` in front of your arguments, only when OpenSSH
may open a remote terminal (an interactive login or a command with `-t`). The
server accepts those variables only if its `AcceptEnv` allows them; your own
`SendEnv` lines keep working. Another `TERM` that you or a multiplexer chose is
never changed, and plain commands, tunnels and control operations keep their
exact arguments. `--forward-env=false` turns the whole behavior off, including
the `TERM` replacement. `--integration off` keeps exact native behavior unless
you also pass `--forward-env`.

`--terminfo[=BOOL]` goes one step further and is off unless you ask for it.
It compiles the terminal definition that ships with Automexia into the remote
account's own `~/.terminfo` with `tic -x`, so the host receives `xterm-automexia`
unchanged instead of `xterm-256color`. `AUTOMEXIA_SSH_TERMINFO=1` turns it on
for every `automexia +ssh` and the typed-`ssh` shell function; the flag overrides
the variable, so `--terminfo=false` skips it for one run. It applies only to a
plain interactive login whose `TERM` is Automexia's own, never with a remote
command, `-N`, `--integration off` (unless `--forward-env` is also given),
`--forward-env=false` or `--helper-upload`. It first runs `ssh -G`, which
evaluates your configuration like any ssh run, to resolve the destination.

The install uses one separate SSH connection that is the helper-upload staging
connection: no terminal, no forwarding, no agent forwarding, no local command,
no new multiplexing master, your `RemoteCommand` cleared. The remote side runs
`sh -c` with `infocmp`, `mktemp` and `tic` and writes only inside `~/.terminfo`
and a temporary file it removes. It may ask you to authenticate before the
interactive session does, unless your configuration already multiplexes
connections. Nothing is changed on the host if the entry exists already. A host
without `sh`, `tic` or a writable home, a failed connection, or a cancelled
install never stops the session: it starts with `xterm-256color` as before.

Automexia remembers each destination, `user@host` with `:port` when the port is
not 22, in a private file under the product's `state` directory: installed
hosts for 30 days and hosts that cannot take the definition for one day. A
connection failure is not remembered. If the directory cannot be written the
check simply repeats. A rebuilt host that reuses its name shows "unknown
terminal type" until the record expires; forget it with `automexia +ssh-cache`.

`automexia +ssh-cache` lists the remembered destinations with their state and
age (`expired` marks records past their time). A destination argument filters
the list: `user@host` for that destination on port 22, `user@host:port` for that
port, a bare `host` for every user and port, and `host:port` for every user on
that port. `--remove user@host[:port]` forgets one destination, `--prune` forgets
expired records and `--clear` forgets all. It exits 1 when a query or removal
matches nothing, never connects to a host and never changes a remote account.

`--force-tty` explicitly requests a remote PTY through redirected streams. It
cannot restore local terminal behavior lost by a process bridge. Use the Linux
Automexia executable inside WSL for native interruption and resize behavior.

Enhanced startup evaluates effective OpenSSH configuration only after this
explicit command. Authentication, host-key checks, agents and proxies remain
OpenSSH-owned. Session files are temporary: no remote profile, credential store
or service is installed or changed. Remote context is display-only. Cloning an
active remote pane requires opening a terminal and connecting explicitly.

`--helper-upload PATH` adds automatic remote Git, Kubernetes, Docker, Terraform
and cloud context discovery using a trusted helper built for the remote OS and
architecture. It requires a known shell, an enhanced interactive session, and
integration `auto` or `required`; incompatible conditions are errors, not silent
native fallback. Supported upload targets are POSIX Bash/Zsh and Windows
PowerShell 5/7. Fish and PowerShell on Unix can use ordinary integration without
upload; the helper requires a verified nonblocking shell request channel.
POSIX upload staging also requires Bash 3.2 or newer, including Zsh sessions.
The helper is copied to a private temporary directory for the session, without
remote installation or profile edits. Upload requires two SSH invocations and
may authenticate twice; staging has a 120-second deadline and a 64 MiB limit.
Interrupted setup or forced termination can leave temporary files. See
[helper behavior and cleanup](SSH-INTEGRATION-LIBRARY.md#temporary-discovery-helper).

### Read-only planning

`automexia ssh-integration status` reports the existing managed-SSH gate, the
non-executing planning boundary and the separate explicit wrapper's availability.
It performs no SSH or config probe.
`automexia ssh-integration inspect -- host-alias` classifies a proposed invocation
and prints a redacted JSON preview, not an executable command or authorization.

Inspect options are `--mode auto|off|required`, `--shell unknown|bash|zsh|fish|powershell|pwsh`,
`--startup login|interactive`, `--tty`, `--posix-account-shell`,
`--permit-session-files`, and `--assume-compatible-config`. These describe preview
assumptions only; they do not observe a remote server, grant capabilities, or
activate execution. Native SSH arguments follow the `--` separator unchanged.

The read-only planner exposes only its non-login Bash candidate. Unknown
shells/configuration, login startup, remote commands, tunnels, control operations,
non-TTY input/output, and unsupported options retain non-enhanced classifications.
There is no `--execute`, `--apply`, or security-gate override on this command.

See [SSH integration library](SSH-INTEGRATION-LIBRARY.md) for scope, contracts,
current limitations and the distinction between candidate and live features.

`cargo xtask test ssh-integration` runs the Unix actual-generator shell scope.
It is a development test command, not a connection or activation command.
