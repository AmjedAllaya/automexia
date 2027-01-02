# Changelog

All notable changes to Automexia Terminal are documented here. Pull requests add
fragments under `changes/`; the release task assembles reviewed fragments for a
tagged release.

## [Unreleased]

## [0.0.8-alpha] - 2027-01-03

### Added

- Paste a screenshot into a command-line program or agent: when the clipboard
  holds a picture and no text, Automexia saves it and pastes the file's path,
  including the path inside WSL. Turn it off with `paste-images = false`. See
  [the guide](docs/user-guide/files-and-images.md#paste-a-screenshot-into-a-program-or-agent).
- The agent workspace follows Qwen Code and GitHub Copilot CLI as well as Claude
  Code and Codex: their state, approvals on cards, deny rules, checkpoints and
  the audit log. Connect them with `automexia agent setup`. See
  [which agents do what](docs/user-guide/agent-workspace.md#which-agents-do-what).
- Answer an AI agent's approval requests inside the window. With the agent
  workspace on, each request appears as a card with **Allow**, **Deny**, **Show
  pane** and **Later**, and `Ctrl+Shift+Y` (`Cmd+Shift+Y` on macOS) answers it
  from the keyboard. See
  [approvals in the window](docs/user-guide/agent-workspace.md#approvals-in-the-window).
- On Windows, **Open as Administrator** in the command palette asks for permission and opens a
  second window that runs the current shell with administrator rights. Its title and tabs say so,
  and it leaves session recovery, updates and the system-wide hotkey to your ordinary windows.
  See [Open as Administrator](docs/user-guide/start-and-launch.md#9-open-as-administrator-on-windows).
- Tabs, local tabs and panes show what a program in them is doing: working,
  waiting for you, finished or failed. Claude Code 2.1.295 and later reports it
  with nothing to set up, as does any program that uses the program status
  protocol (OSC 7501). See
  [Program and agent status](docs/guide/terminal-experience.md#program-and-agent-status).
- Ready-made instructions for Claude Code, Codex and Antigravity that you can
  import into Quick Actions. See
  [Instructions you use again](docs/user-guide/quick-actions.md#instructions-you-use-again).
- A pane you are not looking at is marked when a command in it ends after 30
  seconds or more, and when it rings the bell. While the window is in the
  background, Automexia also asks for attention and sends a desktop notification
  when a long command ends or a program reports that it waits for you, finished
  or failed. Both can be turned off, and the time a command must run can be
  changed. See
  [Alerts](docs/guide/terminal-experience.md#alerts).
- Open and save servers from the prompt. `amx connect add web-01 deploy@web.example.com` saves one,
  and so does a whole command: `amx connect add ssh -p 2222 deploy@web.example.com`.
  `amx connect web-01` opens it, the start of its name is enough, and `amx connect` alone lets you
  choose, the last used first. `amx connect web-01 uptime` runs one command there. They are the
  same servers as in the Connection Hub. See
  [Save and open servers from the prompt](docs/user-guide/connection-hub-and-ssh.md#save-and-open-servers-from-the-prompt).
- `automexia mcp setup` also shows the line for Antigravity.
- Automexia asks whether to be your default terminal, on Windows, Linux and
  macOS, with **Set as default**, **Ask later** and **No thanks**. Settings can
  set it or restore the previous one at any time. On Linux and macOS this is new:
  see [Make Automexia your default terminal](docs/user-guide/start-and-launch.md#10-make-automexia-your-default-terminal).
- On macOS, macOS itself asks you to confirm the change, and Automexia asks
  before it runs a command script or program that you open with it.
- On Windows, Automexia can be the default terminal. **Set as Default Terminal** in the command
  palette, or `automexia default-terminal enable`, makes console programs that you start elsewhere
  open in an Automexia window, and **Restore Previous Default Terminal** undoes it. It needs
  Windows Terminal 1.22 or later to be installed. See
  [Default terminal](docs/user-guide/start-and-launch.md#10-make-automexia-your-default-terminal).
- In the Quick Actions list, the Right arrow (or a click on `›`) opens an action's page,
  `Ctrl+E` edits it and `Ctrl+C` copies it (`Cmd` on macOS). An action's page can also insert
  or copy it, and going back returns to the same search and row.
- `Ctrl+Shift+I` (`Cmd+Shift+I` on macOS), or **Jump to Waiting Pane** in the
  command palette, goes to the pane whose program waits for you, or finished or
  failed unnoticed, in any tab of the window. See
  [Program and agent status](docs/guide/terminal-experience.md#program-and-agent-status).
- A new **Keep my shell's prompt** setting (`keep-shell-prompt`) shows your own
  prompt, such as Starship or Oh My Posh, in Bash, Zsh, PowerShell and Command
  Prompt. Commands are still marked. See
  [Keeping your own prompt](docs/user-guide/commands-and-shell.md#keeping-your-own-prompt).
- Resting the pointer on a hyperlink now shows the address it goes to. Other
  links show theirs while you hold the keys that highlight them. See
  [see where a link goes](docs/user-guide/hyperlinks.md#see-where-a-link-goes).
- Run one command on several servers at once: `amx connect web-01,web-02 uptime`, or
  `amx connect tag:web uptime` for every server with a tag. Each line carries its server's name.
  `--group` shows equal outputs once, so the server that differs stands out, and `--parallel 1
  --stop-on-failure` goes through them one by one. A list with a production server asks first. See
  [Run one command on several servers](docs/user-guide/connection-hub-and-ssh.md#run-one-command-on-several-servers).
- The command palette can zoom the selected pane, equalize the panes, rename the tab, move it
  left or right, and reopen a tab closed in the last five minutes. Each can be given a shortcut.
- A guide to [approving from your phone](docs/user-guide/phone-approvals.md).
- **Report a Problem** in the command palette shows what it would fill in (the Automexia version,
  the kind of system and the processor type) and opens the bug form on GitHub in your browser when
  you agree. Automexia sends nothing itself, and no names, paths, commands or screen text are
  included. See [Troubleshooting](docs/TROUBLESHOOTING.md#report-a-reproducible-issue).
- The summary of a pull request points out keys and tokens on added lines, and
  on GitHub the added packages with known flaws and code scanning alerts. See
  [Security alerts](docs/user-guide/review.md#security-alerts).
- In `automexia review`, `H` reads a pull request or merge request commit by
  commit (GitHub and GitLab). See
  [Commit by commit](docs/user-guide/review.md#commit-by-commit).
- In `automexia review`, `D` writes down a decision and commits it as a small
  Markdown file in `docs/decisions/` on the pull request or merge request branch
  (GitHub and GitLab), after you confirm. See
  [Decisions](docs/user-guide/review.md#decisions).
- A pull request that touches the files of an earlier decision shows it on its
  summary.
- In `automexia review`, `d` lists the deployments waiting for your approval,
  and `a` or `x` approves or rejects one after `y`. See
  [Deployments waiting for you](docs/user-guide/review.md#deployments-waiting-for-you).
- In `automexia review`, `i` lists the issues and work items assigned to you,
  reads one, and `b` starts a branch for it in your clone. See
  [Issues assigned to you](docs/user-guide/review.md#issues-assigned-to-you).
- The search in `automexia review` also finds commits and recorded decisions of
  the folder you are in, and your saved chats, and reads them. See
  [Search](docs/user-guide/review.md#search).
- A pull request or merge request that is part of a stack shows the stack, and
  merging above a request that is still open says where the change goes. See
  [stacked pull requests](docs/user-guide/review.md#stacked-pull-requests).
- In `automexia review`, `a` on a conversation commits the change it suggests
  to the pull request or merge request on GitHub and GitLab, after you confirm.
  See [Suggested changes](docs/user-guide/review.md#suggested-changes).
- In `automexia review`, `t` runs a command such as `cargo test` in a fresh copy
  of the commit you are reading, after you confirm it. See
  [Trying a change](docs/user-guide/review.md#trying-a-change).
- Reviews opens with `Ctrl+Shift+R` (`Cmd+Shift+R` on macOS) or from the command
  palette, and the key can be changed in the shortcut editor. `automexia review`
  also takes the folder to work in. See the
  [review guide](docs/user-guide/review.md#set-up).
- A right click in a pane now opens a menu with Copy, Paste, the splits, New Tab, Find, the
  command palette and Close. Switch off **Right click opens a menu** in Settings, or set
  `right-click-menu = false`, to have a right click copy or paste as before;
  `Shift` with a right click then opens the menu.
- Save the command you just ran with two keys: `Ctrl+Shift+E` (`Cmd+Shift+E` on macOS) shows
  it with a suggested name, and Enter saves it as a
  [Quick Action](docs/user-guide/quick-actions.md#save-a-command-in-two-keys). It is also
  in the Quick Actions list, in **Last-command actions** and in the command palette.
- Searching Quick Actions for something you have not saved offers to save what you typed.
- Search can match case, match whole words only, and find text exactly as typed
  instead of as a regular expression. Use the `Aa`, `ab` and `.*` buttons in the
  search bar, or `Alt+C`, `Alt+W` and `Alt+R` (`Cmd+Option+C`, `W` and `R` on
  macOS) while it is open.
- The Profiles list holds the shells installed on your computer, ready to open:
  on Windows, PowerShell 7, Windows PowerShell, Command Prompt, Git Bash,
  Nushell and one profile for each WSL distribution; on Linux and macOS, the
  shells on `PATH` and in `/etc/shells`. See
  [Named profiles](docs/user-guide/profiles.md#shells-found-on-this-computer).
- The SSH picker (`Ctrl+Shift+J`, `Cmd+Shift+J` on macOS) takes an address as well as a search. Type
  `deploy@web.example.com` or paste a whole `ssh` command and press Enter, even before anything is
  saved. `Ctrl+N` (`Cmd+N`) saves it with the form already filled in, and `Ctrl+E` (`Cmd+E`) changes
  the highlighted saved server. Both keys work in the Connection Hub too. See
  [SSH connection picker](docs/user-guide/connection-hub-and-ssh.md#ssh-connection-picker).
- A pane that is waiting for a WSL distro to boot says
  [`Starting WSL`](docs/user-guide/remote-and-wsl.md#wsl) with the seconds
  waited, instead of staying blank.
- Vertical tabs: turn them on in Settings > Window, or with
  `vertical-tabs = true` under `[navigation]`, to list tabs down the left side
  with the panes in them that report an agent status or an unseen alert. Click
  one to go to it. See
  [Vertical tabs](docs/guide/terminal-experience.md#vertical-tabs).
- Closing a pane or tab that is still running something now asks first and names what
  runs. A shell waiting at its prompt closes at once. Switch it off with
  **Confirm before closing busy tabs** in Settings or `confirm-before-close = false`.

### Changed

- With the agent workspace on, an agent that asks now waits for the window up to
  the approval timeout, even when no board runs. Set `cards = false` under
  `[agents]` to keep the previous behavior.
- Refresh the application chrome into a calmer, flat design. Surfaces step up in
  small, even increments with hairline borders; the accent comes from the active
  theme; the type scale has five steps (11, 12, 13.5, 15 and 17 pixels); and radii
  follow four roles (cards 12, popovers 10, controls 8 and keycaps 5 pixels).
- Caption and tab plates are flat, with no static reflection layers. The active
  tab is marked by a short accent rule instead of a bright outline.
- Dialog, palette and suggestion headings use sentence case. The tab appearance
  picker is titled "Tab color", with its `F2` hint aligned to the row edge.
- A program that asks to read the clipboard (OSC 52), such as Neovim's `"+p`
  over SSH, now gets an empty reply at once instead of waiting for one that
  never came. The clipboard is still never read for a program.
- Enter on a [Quick Action](docs/user-guide/quick-actions.md) puts its command on your
  prompt at once, ready for your own Enter. Commands that can delete data, need admin rights
  or open a production host are still shown first and ask twice, and so are commands from a
  cloud context, a workspace or a table, and any while a full-screen program is open.
- **New Quick Action** opens on a field for the command instead of a page of kinds: type it,
  press Enter and name it. A `{name}` in it is asked for each time. Workflows, saved hosts
  and ready-made actions start from the same page.
- Before saving a command that seems to hold a password or token, Quick Actions says so and
  offers to change it first. Alias import now also leaves out an address that contains a
  password.
- Enter in the SSH picker puts the server's command at your prompt in one step; you press Enter there
  to connect. Right shows the details that Enter used to show. A server tagged `production` still
  shows them first.
- The SSH picker puts the best name first, then the servers used last, and finds words in any order.
- In the form for a saved connection, Enter in a text field saves, the name is optional, and a pasted
  `ssh` command fills every field.

### Fixed

- On Windows, the agent audit log can rotate, and `automexia agent audit verify` and
  `export` work while a board is running.
- Windows releases now include Microsoft's ConPTY 1.25.261218001, up from
  1.24.260710001, with Microsoft's memory-safety and freeze fixes for the
  console. Windows Update does not patch a bundled copy.
- Keep diagnostic and compatibility-inspector badge text readable on light themes
  such as Arctic Day. Badge text now follows the badge fill and is centered.
- Keep the search close button neutral until hovered, so closing search does not
  look destructive.
- A question or short message that is closed or runs out leaves the screen at
  once. Before, a click beside the default terminal question could close it and
  leave it drawn until something else repainted the window.
- The Connection Hub and the SSH picker show servers that another running copy of Automexia saved,
  without a restart.
- A line feed, or an edit such as inserting or deleting, after text reached the
  last column no longer makes the next character skip a row.
- A program that deletes more characters than the rest of the line holds no
  longer erases the text left of the cursor.
- A warning or notice that appears while the window is quiet, such as the one
  for a mistake saved into the configuration file, is drawn at once. Before, it
  took the keyboard while staying invisible until the window was redrawn.
- Dropping a file on a WSL pane inserts its path under `/mnt`.
- "Erase from the start of the screen" now clears the first line too when the
  cursor is on the second.
- Emoji, CJK and other characters drawn with a fallback font now sit on the
  same baseline as the text around them. On macOS, emoji no longer hang about
  five pixels low at 100% scale.
- A new window whose program prints once and then waits no longer shows a blank
  tab name, new-tab button and status bar until something redraws it
  (graphics-card rendering).
- Erasing, inserting or deleting part of a wide character, such as an emoji or
  East Asian text, no longer leaves half of it on screen.
- Narrowing the window of a full-screen program no longer leaves half of a wide
  character at the right edge.
- Searching no longer freezes the window when the search ends inside a wide
  character.
- A pane no longer closes without a word when its program fails before you have
  typed into it, such as a WSL distribution that cannot start, a profile with a
  wrong path or a failing `-e` command. It stays open with the program's message
  and its exit code, and **Enter** closes it. See
  [when a program fails to start](docs/user-guide/workspace.md#when-a-program-fails-to-start).
- The shortcuts that move a pane divider work again. With the default pane
  margins they did nothing. The divider moves the way the arrow points,
  whichever pane beside it has focus.
- On Linux, text selected with the mouse now goes to the primary selection when
  you release the button, so a middle click pastes it. Before, a drag or a
  double click never put it there.
- On Linux, closing one window no longer risks crashing the others with
  NVIDIA's Wayland driver.
- On Windows, Automexia no longer keeps drawing a minimized window while its
  programs produce output. Restoring the window shows the current screen.
- A line that says nothing is waiting or pending, such as the agent board's
  "No approvals waiting.", is no longer coloured as a warning.
- A zoomed pane no longer has the hidden panes drawn over it, and moving focus to a hidden pane
  shows every pane again, so typing never goes to a pane that is not on screen.
- The **Close Automexia?** dialog shows its whole first sentence instead of
  cutting it off.
- A command that fails now says why in one sentence. Before, it printed the
  internal form of the error, such as `Error: Custom { kind: NotFound, ... }`.
- `--list-keybinds` writes shortcuts as `ctrl+shift+v`, and `--explain ctrl+shift+v`
  finds them in the Automexia profile too.
- `amx find` and `amx explain` name the tool that is missing.
- The agent hook commands print ordinary Windows paths, without a `\\?\` prefix.
- `--write-config` no longer prints a log line.
- Building the release profile from source needs much less memory. It ran out of
  memory on a Windows machine with 16 GB.
- The Quick Actions list opens with its first action highlighted, and a search highlights its
  best match.
- A key held with `Ctrl` or `Cmd` no longer types its letter into the command palette.
- The Windows shell integration installer and uninstaller no longer change a
  signed PowerShell profile, which broke its signature. They say which lines to
  add or delete, so that you can sign the profile again. See
  [Windows PowerShell profiles](docs/SHELL-INTEGRATION.md#windows-powershell-profiles).
- On Windows, an SSH `Include` whose path contains `..` no longer makes the host
  scan fail.
- Searching the Connection Hub no longer matches the hidden identifiers of saved connections.
- A command typed before the prompt appeared, for example while a new shell was
  still starting, is recognized as the current input again. Its line was not marked,
  so it was not coloured as a command and input-line actions did not see it.
- A saved session that can no longer be read, such as a damaged file, is set
  aside so that session recovery works again, instead of reporting on every
  start that it is unavailable.
- A program can no longer set an arbitrarily long window title. Titles are kept
  up to 1000 characters, which also bounds the memory that saved titles use.
- On Windows, fields such as the saved connection form now accept text typed by
  on-screen keyboards, password managers, dictation and other tools that send
  characters instead of key presses.
- On Windows, Japanese, Chinese and Korean input is typed inline, without a second
  floating composition window.
- The search bar, the command palette and the table filter show the text you are
  composing, and the search bar no longer drops the finished word.
- On Windows, adding or removing the PowerShell integration no longer turns the
  permissions that your profile file inherits from its folder into permissions of
  the file itself. Before, a later change to the folder's permissions did not reach
  the profile. A profile already changed this way is put back the next time the
  integration is installed or removed, if the folder's permissions are still the same.
- On Windows, sign-in and other windows that command-line tools open now appear
  in front of the terminal instead of behind it, where the command looked stuck.
  This needs the console that release packages include.
- A saved workflow no longer pauses with "Keyboard or pasted input paused the
  workflow" when nobody typed: the terminal's answers to a program, such as the
  cursor position, and its focus and color reports no longer count as input.

### Security

- On Linux, a D-Bus message with a header field or flag that Automexia does not know no
  longer ends the connection that received it (RUSTSEC-2026-0724). Before, on some
  message buses another local program could use this to stop Automexia from following
  theme changes and serving screen readers until a restart.
- Cloning a pane no longer takes the program to start from terminal output. A
  cloned Command Prompt is the one that comes with Windows. A cloned WSL pane
  starts the reported shell only from a known place or from your profile, and
  otherwise the login shell of the distribution.
- On Linux, another program on the same message bus can no longer use one D-Bus message to
  end Automexia's connection to the bus or to make it use large amounts of memory
  (RUSTSEC-2026-0740, RUSTSEC-2026-0741).
- On Linux, a deadlock in the D-Bus library can no longer stop the accessibility service that
  screen readers use from answering (RUSTSEC-2026-0752).
- A dropped file's path is now quoted for the shell in the pane. Before, on
  Windows a name with spaces was broken apart, and a name with a character such
  as `&` or `;` could run a command. A name with a line break or another control
  character is no longer inserted.
- On Windows, a folder that terminal output reports on a network share is no
  longer taken as the folder of the pane, and image previews no longer look up a
  network path written with mixed slashes. Looking at such a path could sign in
  to another computer with your Windows account.
- The reply to a request for an unknown terminal capability (XTGETTCAP) no longer
  repeats the name that the program sent. A reply arrives on the program's input,
  so it now carries no text that came from the output.

## [0.0.7-alpha] - 2026-12-27

### Added

- Checkpoints: before an agent works on a prompt, Automexia saves a copy of the
  project's files. `automexia agent checkpoint list`, `show` and `restore` see
  and undo what changed. On with the agent workspace; turn it off with
  `checkpoints = false` under `[agents]`. See the
  [agent workspace guide](docs/user-guide/agent-workspace.md#checkpoints).
- The agent board warns when two agents are changing the same file and names
  both. See the
  [agent workspace guide](docs/user-guide/agent-workspace.md#two-agents-on-one-file).
- `automexia agent history` shows what Claude Code and Codex did in earlier
  sessions, and `automexia agent usage` adds up the tokens in them and shows the
  limits Codex recorded. See
  [Earlier sessions](docs/user-guide/agent-workspace.md#earlier-sessions).
- The agent board shows the plan Claude Code proposes, `v` opens all of it, and
  words after `d` go back to the agent as the reason. Allow rules never approve a
  plan for you. See the
  [agent workspace guide](docs/user-guide/agent-workspace.md#plans).
- Last-command actions has **Send to agent**: the command, its exit status and
  the end of its output are pasted into your agent's pane, ready to send. See
  the
  [agent workspace guide](docs/user-guide/agent-workspace.md#send-a-failed-command-to-an-agent).
- The agent board now tells you when an approval starts to wait, even when you are looking at another pane: it puts the number of waiting cards in the window title, rings the terminal bell and asks Automexia for a desktop notification that names the agent and the tool, never the command. Each card is announced once, and Automexia still shows the notification only while its window is in the background. Pass `--no-alerts` to the board to turn all three off.
- `automexia agent setup` connects the AI agents on your machine in one guided step. It finds Claude Code and Codex on your `PATH`, lists exactly which hooks it would add to each agent's settings file and the starter rule file it would write, asks before changing anything, and keeps the same backups as `automexia agent hooks install`. `--dry-run` only shows the list, `--yes` applies without asking, and `--agent` with `--settings-file` connects an agent that lives elsewhere, such as inside WSL. Running it again changes nothing that is already in place.
- A manual `Real agent sessions` workflow starts the real Claude Code and Codex on Linux, Windows and macOS with the hooks `automexia agent hooks install` writes, and checks that an allow rule, a deny rule and an approved or refused approval card each decide as described. It needs your own `ANTHROPIC_API_KEY` and `OPENAI_API_KEY` repository secrets and only runs when you start it. See [Real agent sessions](docs/TESTING.md#real-agent-sessions).
- `tools/ci/changelog_assemble.py` assembles the fragments in `changes/` into one `## [version] - date` section of `CHANGELOG.md` and removes the consumed fragments. It needs no signing credentials, compiler, network or clock, so the weekly release train and the stable release share one implementation. `--dry-run` previews the section, `--check` verifies a version is assembled, `--json` reports the counts per category, whether anything is user-visible and every `BREAKING CHANGE:` marker, and `--notes-section` prints the category groups for release notes.
- Links that fragments write relative to `changes/` (`../docs/...`) are rewritten for the changelog at the root, so the assembled file passes the repository's link check. The changelog is replaced atomically and fragments are removed only after it is written. A failed write, a fragment that cannot be removed or a fragment edited while assembling leaves the changelog and every fragment as they were.
- `amx chat` keeps copies of your ChatGPT, Claude and Gemini chats on your
  computer from their export files: search them, mark the messages that matter
  and write them to a Markdown file. See the
  [Chats guide](docs/user-guide/chats.md).
- The color editor previews your draft in the window behind it and in a small
  sample of what you are editing, including tab colors. Cancel, Escape and
  closing the window undo the preview; only Apply saves. See
  [customization](docs/user-guide/customization.md).
- A label beside the editor's title says where the color comes from, such as
  Following theme or Custom color.
- Copy the current color in the shown notation.
- Recently applied colors are kept in preference version 19, which imports
  version 18 without rewriting it.
- **Pick from terminal** in the color editor: click a character to take its
  color, or an empty cell to take its background. It works on every platform
  and needs no screen capture permission.
- One-click tab colors in the tab menu, also with Alt (Cmd on macOS) and a
  number key, and a **Set Tab Color** command on `Ctrl+Shift+F11`
  (`Cmd+Shift+F11` on macOS). See
  [customization](docs/user-guide/customization.md).
- Command spacing: add 0 to 4 blank lines between commands, below the information bar and above the completion time, in **Customizations → Terminal Appearance → Background & Spacing** or under [`[presentation.spacing]`](docs/CONFIGURATION.md#command-spacing). The lines are only drawn, so copied text and scrollback do not change. Saved settings move to preferences version 18; version 17 is imported and left as it was.
- `automexia config check [FILE]` says whether a configuration file loads and
  names the settings in it that nothing reads, such as a misspelt key, without
  opening a window or changing anything. `--strict` also fails on warnings.
- `amx mcp` connects AI apps such as Claude, Codex and Gemini: they can list
  and read your reviews, draft comments that only you send, and save a chat
  into Automexia. Off until turned on. See the
  [connector guide](docs/user-guide/connector.md).
- One-line installers for Windows, macOS and Linux that take the newest published release, check its checksums and signature, and pick the package that fits the computer. See [Install a release](docs/INSTALLATION.md#install-a-release).
- winget, Homebrew, Scoop and Arch manifests are now built from each signed release and tested on hosted runners. None is submitted to a package registry yet; see [Package channels](docs/PACKAGE-CHANNELS.md).
- The first-alpha build workflow has a rehearsal mode (`mode=rehearsal`): the same jobs and gates as a release, a minisign key generated and deleted inside the signing job instead of the release secret, and no publication. It may run from `main` or from the `train/<version>` branch of the version that branch carries, and refuses any other branch or stale commit.
- A rehearsal uploads `rehearsal-bundle-<version>` with a `REHEARSAL-NOT-A-PUBLIC-RELEASE.txt` marker and a manifest on the `rehearsal` channel, and a final job records `rehearsal-evidence-<version>`: version, commit, tree, every job's result and duration, the reproducibility result, and the size, digest and component count of every package and SBOM. Rehearsal artifacts are kept for seven days.
- The owner's publisher refuses a run whose rehearsal evidence job ran, a bundle with the marker or the throwaway key, and a manifest that does not name the release channel. The workflow structure test fails if a rehearsal could read the release key, a release could use a generated one, or the evidence job could skip a gate.
- In the Git screen, `b` shows who last changed each line of a file, and `Enter`
  opens that commit in the history. See the
  [Git screen guide](docs/user-guide/git-screen.md#who-changed-a-line).
- The Git screen manages branches: press `3` to switch, create, merge and delete
  them and to tidy up merged ones, with undo for each. Switching with unsaved
  changes offers to take them along or set them aside. See the
  [Git screen guide](docs/user-guide/git-screen.md#branches).
- The Git screen (`automexia git`) compares two branches, such as two attempts
  at one task: press `=` on each to see what both changed since they went apart,
  file by file and side by side. See
  [the Git screen guide](docs/user-guide/git-screen.md#comparing-two-branches).
- The Git screen solves conflicts: each is shown with both sides named by branch,
  `o`, `t` or `b` keeps one side or both, `C` goes on with the merge, rebase,
  cherry-pick or revert, and `X` gives it up. See the
  [Git screen guide](docs/user-guide/git-screen.md#conflicts).
- The Git screen shows the history: press `2` for a commit graph with each
  commit's changes, search it by words, author, file or changed text, and
  revert a commit with undo. See the
  [Git screen guide](docs/user-guide/git-screen.md#history).
- The Git screen stages, unstages and discards single lines: open a file's
  change, mark lines with `v` or a whole block with `a`, then press `Space` or
  `d`. Discarded lines can be brought back with undo. See the
  [Git screen guide](docs/user-guide/git-screen.md#single-lines).
- `automexia git --all` lists the repositories under a folder with what is not
  committed, not pushed, set aside or left half done, and opens any of them.
  See [the Git screen guide](docs/user-guide/git-screen.md#all-your-repositories).
- `automexia git --practice` opens the Git screen on a made-up repository with
  exercises under `?`, so its keys can be learned without touching a project.
  See [the Git screen guide](docs/user-guide/git-screen.md#trying-the-keys-safely).
- In the Git screen, `o` opens a pull request for a pushed branch with your
  GitHub CLI, starting from your commits and the project's template, with
  reviewers and drafts. See the
  [Git screen guide](docs/user-guide/git-screen.md#pull-requests).
- `Ctrl+Shift+G` (`Cmd+Shift+G` on macOS), or **Git screen** in the command
  palette, opens the Git screen in a new tab for the folder of the pane you are
  in. See the [Git screen guide](docs/user-guide/git-screen.md).
- In the Git screen's undo list, `x` forgets the undo history and the kept commit
  message of a repository after you agree.
- On the Git screen, `|` shows the change being read as two columns, old on the
  left and new on the right, with line numbers. See
  [the Git screen guide](docs/user-guide/git-screen.md#git-screen).
- The Git screen sets changes aside with `s`, lists them under `4` to restore or
  drop, and copies a commit onto your branch with `y` in the history. `z` takes
  each of these back. See the
  [Git screen guide](docs/user-guide/git-screen.md#setting-work-aside).
- The Git screen warns about a submodule that is missing or behind, lists the
  commits it gained and lost, and `u` downloads or resets it, with undo. See the
  [Git screen guide](docs/user-guide/git-screen.md#submodules).
- `i` leaves a new file, such as a secret or a large file, out of Git, and `L`
  keeps a file in Git LFS when it is installed. See the
  [Git screen guide](docs/user-guide/git-screen.md#large-files-and-secrets).
- The Git screen fetches (`f`), rebases your branch onto another (`r`) and
  brings the newest main branch into yours by rebase or merge (`u`). After a
  rebase, `P` lists what the remote branch would lose and replaces it only if
  your branch has seen all of it; main branches are never force-pushed. See the
  [Git screen guide](docs/user-guide/git-screen.md#updating-a-branch).
- In the Git screen's history, `i` lists your newest commits to reorder, join,
  reword or drop, shows the history that would make, and asks first. `z` takes
  it back. See the
  [Git screen guide](docs/user-guide/git-screen.md#tidying-commits).
- In the Git screen's branches, `w` gives a branch a folder of its own (a Git
  worktree) and opens it, and `d` removes that folder again. See the
  [Git screen guide](docs/user-guide/git-screen.md#a-folder-per-branch).
- `amx git` opens a keyboard Git screen: changed files and their diffs, warnings
  about conflicts, possible secrets and large files, staging, commit, push,
  pull, and undo for what was done on the screen, including discarded work. See
  the [Git screen guide](docs/user-guide/git-screen.md).
- Add `tools/ci/github_state_audit.py`, a read-only audit of the repository's
  real GitHub settings that sends GET requests only, needs only Python, and
  lists setting names and states without tokens, secrets or variable values.
- Correct the governance guides and the protection contract, which still
  described a private repository: the controls they called paid are free on
  the public repository and are now listed as not adopted yet.
- Programs can copy to the clipboard with OSC 52, for example tmux and Neovim
  over SSH, after you turn on Settings > Terminal & Output > Let programs copy to
  the clipboard (`program-clipboard-write`). It is off by default, works only
  from the pane you are using, and programs can never read the clipboard.
- Quick Actions can open a host saved in the Connection Hub. **New Quick Action**
  has a new **Connect to a saved host** choice: pick a saved host (or **Ask me each
  time**), optionally add one command to run there, and use it like any action.
  The review shows the exact `ssh` command and names the host, nothing connects
  until you press Enter, and a host the Connection Hub marks as production asks
  for a second confirmation. A shortcut keeps only which host it opens, so renaming
  a host or changing its address in the Connection Hub updates every shortcut; Quick
  Actions never adds or edits hosts. List rows and **Manage saved actions** show
  which host a shortcut opens, or that it is no longer saved, and exports say how
  many shortcuts tied to a saved host were left out. See
  [SSH shortcuts](docs/user-guide/quick-actions.md#ssh-shortcuts) and
  [ADR 0115](docs/adr/0115-ssh-host-shortcuts.md). Shortcuts add an `ssh-host`
  template to the schema 1 actions file: before downgrading, export your actions
  and remove them.
- The weekly release train report shows delivery metrics (release frequency,
  lead time, failed releases, recovery time, build time and how long `main`
  stayed red), so a slowing or less reliable release process is visible.
- Add a release freeze check. `.github/workflows/release-freeze.yml` tells a pull request on `main` whether it lands in the weekly train's freeze (workflows and release tooling from Wednesday night, everything from the Friday cut until the train closes), passes the release pull request and `release-fix` pull requests, and only reports unless `AUTOMEXIA_FREEZE_MODE=enforce`. The train report shows the current freeze and the release fixes merged through it. See [Release train](docs/RELEASE-TRAIN.md).
- Add `tools/ci/release_notes.py`, which drafts the release notes of a version from a fixed template and the changelog fragments and refuses a draft that still carries a `DRAFT` marker, a missing or reordered section, an edited download, signing or key section, a relative link, a local path or an oversized file. Each release now has its own file under `docs/public-release/notes/`, the publisher reads the file for the version it publishes, and `version_bump.py set --from-release-notes` takes the Debian changelog bullets from the reviewed highlights.
- Add `tools/ci/release_train.py`, the one tested module that decides the weekly release train: `collect` reads the repository's facts through read-only GitHub API requests into a state file, `plan` prepares a release or skips the week with every reason that applies (no user-visible fragment, a required check that is not green on the head commit, an open release-blocker or dependency-watch issue, the owner's `AUTOMEXIA_TRAIN_SKIP` mark, a previous train still open, or data that cannot be read), and `next-version` picks the alpha or stable version. No workflow calls it yet.
- Add the `Release train` workflow, which every Friday collects the repository's facts and writes the weekly release train's plan to the job summary, and creates nothing else. It stays silent until the repository variable `AUTOMEXIA_RELEASE_TRAIN` is `plan-only` or `on`, can be dispatched at any time with an optional version to require and a UTC time to simulate, and has a `smoke` mode that checks the release bot GitHub App. The free-plan contract now allows three scheduled workflows and one environment, used only by that smoke job.
- Add the release train preparation and its pull request gate. `tools/ci/train_prepare.py` builds the week's release (version files, assembled changelog, draft notes) in memory from the planned commit with the repository's own generators and opens or refreshes one `train/<version>` pull request through the Git Data API, writing nothing on a repeat run; `Train pull request gate` and `Release notes reviewed` in `train-pr-gate.yml` prove from a trusted checkout that only those files changed and that each equals its generator's output. The Release train workflow gains a `prepare` job and `prepare` dispatch mode behind the release bot App and the `AUTOMEXIA_RELEASE_TRAIN=on` switch, the free-plan contract freezes both workflows, and [Release train](docs/RELEASE-TRAIN.md) gains a release bot section.
- Rehearse the weekly release pull request on Saturdays. When the train is on (or on a `rehearse` dispatch from `main`), `tools/ci/train_rehearsal.py` checks that the `train/<version>` pull request is current and passed its gate, the Release train workflow builds that exact commit with the first-alpha rehearsal (a throwaway key, never publishable), and one comment on the week's train issue records the gates and bundle, or why nothing was rehearsed. `first_alpha.py` authorizes a rehearsal of the train branch tip called from `main`, native platform QA tests the commit being rehearsed, the free-plan contract freezes the new jobs, and [Release train](docs/RELEASE-TRAIN.md) documents them.
- Keep a weekly go/no-go report in one train issue. After the Thursday preview, the Friday plan and the Saturday rehearsal, `tools/ci/train_report.py` rebuilds the report from the repository's data: one row per checklist line with pass, fail, warn, not run or unknown, a fix for every row that is not green, and a decision that never counts missing evidence as a pass. It writes only when the train is fully on or on a dispatch, keeps the text a person adds, creates the labels of `.github/release-labels.json` without editing any, and closes the train's own finished issues. Add the `Release blocker` and `Regression` issue forms, and see [Release train](docs/RELEASE-TRAIN.md).
- Add `tools/ci/release_train_setup.py`, which sets up the weekly release train for a repository owner: it turns the train on in report-only mode, limits the `release-prepare` environment to the default branch, and creates the release bot GitHub App from a manifest, storing its private key straight into the environment secret. See [Release train](docs/RELEASE-TRAIN.md).
- The release train tries the settings of the previous release and of the new one
  against each other on Linux, Windows and macOS before a release, and the go/no-go
  report shows the result. It only warns until the owner sets it to block. The runner capacity retry re-runs a lost upgrade check job like the rehearsal jobs.
- With the release train on, the deep assurance checks (fuzzing, Miri,
  sanitizers, conformance and package builds) start every Thursday, so each
  release has a result of its own week.
- `amx review` also lists Azure DevOps pull requests, from every organization of
  the account the Azure CLI (`az`) is signed in to, in the same list as the
  others. Read them, comment on lines, vote, reply to and resolve
  conversations, read and re-run failed builds, complete them or turn on
  auto-complete. See the [review guide](docs/user-guide/review.md).
- `amx review` also lists GitLab merge requests, from every GitLab the GitLab
  CLI (`glab`) is signed in to, in the same list as pull requests. Read them,
  comment on lines, approve or ask for changes, reply to and resolve
  conversations, read and re-run pipeline jobs, and merge. See the
  [review guide](docs/user-guide/review.md).
- `amx review` lists the pull requests waiting for your review, yours and those
  you take part in, from every account signed in, searches for others, and
  reads one with its checks, discussion and changes, through the GitHub CLI.
  Comment on lines and send your review: comment, approve or ask for changes.
  Read why a check failed, run failed jobs again, and merge. Reply to and
  resolve conversations. It is off until you turn on Reviews under Extensions.
  See the [review guide](docs/user-guide/review.md).
- [Signing accounts](docs/SIGNING-ACCOUNTS.md) lists the Apple and Windows developer accounts, certificates and GitHub secrets the stable release needs before it can sign packages, and which Windows signing route fits which publisher.
- Saved connections can be duplicated. Select one in Saved connections and press `D`
  or choose **Duplicate** to open the form with its host, user, port, forwards and
  credential source and a name ending in `copy`. Nothing is saved until you press
  Save, and the original is never changed. See
  [Save and edit SSH connections](docs/user-guide/connection-hub-and-ssh.md#save-and-edit-ssh-connections).
- Insert and Copy on the highlighted connection in the Connection Hub and the SSH
  picker, as two buttons on its row and as keys: `I` and `C`, or `Ctrl+Enter` and
  `Ctrl+C` (`Cmd` on macOS) while typing in the search field. You no longer need
  to open a connection's review to use it.
- Saved SSH connections can carry port forwards. The Saved connections editor has
  a **Port forwards** field that takes `L8080:db.internal:5432`, `R9000:localhost:3000`
  and `D1080` (local, remote and SOCKS), separated by spaces, with the same spelling
  as `ssh -L`, `-R` and `-D`. The forwards appear in the connection review and in the
  copied and inserted command; saving never opens a listener, every listener binds
  to loopback, and an entry that is not valid is refused with a reason before it is
  saved. See [Port forwards](docs/user-guide/connection-hub-and-ssh.md#port-forwards).
- Table mode: **Ctrl+Shift+X** (**Cmd+Shift+X** on macOS) puts a cursor on the
  table where it is in the pane, with no selection needed, to move, sort, filter,
  mark, copy, insert at the prompt, open a web link or run a row's Quick Actions.
  **Tab** steps between tables, and with no table the shortcut labels the links
  and paths on screen. Nothing runs while it is closed.
  [Guide](docs/user-guide/table-output.md#table-mode).
- The Theme Gallery can delete your local themes. A second press confirms, and
  the file is renamed to `<name>.toml.removed` so it can be restored.
- Automexia can check for a newer release once a day and show one desktop
  notification when there is one. It is off until you turn it on with
  `updates.check-automatically`, and nothing is downloaded or installed. While
  in-app updates are being completed it also needs
  `AUTOMEXIA_UPDATE_PREVIEW=1`.
- `amx update check` (or `automexia update check`) says whether a newer release
  is published, after verifying its signature. Nothing is installed.
- "Update Automexia" in the command palette, `Ctrl+Shift+F6` (`Cmd+Shift+F6` on
  macOS) and the `CheckForUpdates` key binding action check for a newer release
  at once and offer to install it. While in-app updates are being completed they
  need `AUTOMEXIA_UPDATE_PREVIEW=1`; without it the key reaches the terminal
  program as before.
- Automexia asks once whether to check for updates automatically, with checking
  selected, and saves the answer. Nothing is checked before you answer. While
  in-app updates are being completed this needs `AUTOMEXIA_UPDATE_PREVIEW=1`.
- Releases carry a signed `update-info.json` that lists what changed in a form
  software can read. It is built from the release notes and covered by
  `SHA256SUMS` and its signature.
- `amx update install` can update an installation made with the Linux DEB or RPM
  package. Your system asks for an administrator, and where it cannot, the command
  prints the `sudo` command that finishes the update. Installing is switched off
  for now: set `AUTOMEXIA_UPDATE_PREVIEW=1` to try it.
- `amx update install` and `amx update rollback` work for the macOS application
  from the disk image. Your account must be able to change the folder the
  application is in. Installing is switched off for now: set
  `AUTOMEXIA_UPDATE_PREVIEW=1` to try it.
- `amx update install` and `amx update rollback` update a portable ZIP or tarball
  installation and take the update back, keeping your own files in that folder.
  Installing is switched off for now: set `AUTOMEXIA_UPDATE_PREVIEW=1` to try it.
- `amx update install` can update an installation made with the Windows
  installer: the verified package is handed to Windows Installer, which asks for
  approval. Installing is switched off for now: set `AUTOMEXIA_UPDATE_PREVIEW=1` to try it.
- An update keeps the signed notes of the releases it crosses, so the new version
  can show what changed.
- When an automatic check has found a newer release, Automexia offers it at the
  next start. "Update now" installs it from inside Automexia, and "Later" puts
  it off for a day. Nothing is installed without that choice. While in-app
  updates are being completed this needs `AUTOMEXIA_UPDATE_PREVIEW=1`.
- Administrators can turn update checks or installs off for a whole machine:
  `/etc/automexia/update-policy.toml` on Linux and BSD,
  `/Library/Application Support/Automexia/update-policy.toml` on macOS, and the
  `SOFTWARE\Policies\Automexia` registry key on Windows.
- "What's new" shows the signed release notes inside Automexia the first time a
  new version starts after an update, and again from "Update Automexia" while
  nothing newer is published. While in-app updates are being completed it needs
  `AUTOMEXIA_UPDATE_PREVIEW=1`.
- `tools/ci/version_bump.py` makes the workspace version in `Cargo.toml` the only hand-typed version. `check` (run by the repository validation) verifies that the workspace dependency pins, both lockfiles, the Debian changelog and the AppStream release list agree with it, and `set` moves them all to a newer version in one verified step. It refuses malformed versions (`0.0.7-beta`, `00.0.7-alpha`, a patch above 65535), a version that is not newer than the workspace or any published tag, a bad date or note, and writes nothing unless the result is consistent.
- Record the weekly release train as ADR 0113 and add a release train runbook
  whose sections each say whether they exist yet. How releases are built,
  versioned and published does not change.
- On Windows, Settings > Shell now shows the WSL version, running
  distributions and keep-warm state, and offers Balanced, Fast and Low memory
  profiles for the memory WSL holds. The Low memory size is suggested from the
  PC's own memory and you can change it. A profile is written to `.wslconfig`
  only after you confirm it, can be undone, and applies when WSL next starts.
  Automexia never restarts WSL for it. Where profiles cannot be used, the row
  says why.
- Settings > Shell can also limit how long WSL stays ready after you close
  Automexia, from stop on close to 4 hours, and
  `[wsl] keep-warm-after-close-minutes` takes any number of minutes. The default
  is unchanged: WSL stays ready until you sign out.

### Changed

- The owner's logo approval now covers the whole alpha channel instead of one version, so a weekly alpha needs no brand file edit. It still binds the exact source image digest, never applies to a stable release, and can be revoked by editing one table in `assets/brand/ASSET-MANIFEST.toml`.
- Polish **Aurora Night**, **Solar Dusk**, **Forest Operator**, **Arctic Glass**,
  **Arctic Day**, **Catppuccin Mocha** and **Catppuccin Latte** the way Obsidian Mist
  was polished. A search match no longer shares the selection's color (they were
  identical in every theme except Obsidian Mist), so the selection, a search
  match and the focused match are three different surfaces; pane separators are
  clearly visible (they were 1.05:1 to 1.17:1 against the background in four
  dark themes and 1.09:1 in Arctic Day); the ANSI black of Aurora Night and Solar Dusk
  and the ANSI white of Arctic Day no longer vanish into the background; Arctic
  Day's selection is easier to see (1.3:1 instead of 1.17:1). Solar Dusk's
  selection is now an ember red-brown and its search matches mustard gold.
- Space the accent colors of the five non-Catppuccin palettes, and their bright
  sets, so that no two accents collapse into one for readers with color vision
  differences: the closest pair is 1.5 to 5 times as far apart under deuteranopia,
  no palette's closest pair gets closer under protanopia, and the bright sets that
  were nearly identical under protanopia are three to eight times as far apart,
  with every ink still reading at 5.1:1 or better. The Catppuccin accents stay as
  the project publishes them.
- The runner capacity retry now also re-runs the first-alpha release build when its only failures are hosted jobs that never received a runner, so a Sunday train run no longer needs someone to re-run a macOS job that lost its runner. The build gets five attempts in total (CI keeps three), the build's own final gate that fails because of such a job is re-run with it, and a real failure, a cancellation by a person, a fork run, publication and every other workflow are still never retried. The repository variable `AUTOMEXIA_CI_CAPACITY_RETRY=off` stops it for both.
- `cargo xtask changelog assemble` delegates to the tool, and `cargo xtask release` now only verifies that the version is already assembled and no fragment remains, instead of assembling the changelog itself and then stopping.
- The repository validation fails a pull request whose changelog fragment is malformed (unknown category, no bullet list, text outside the list, byte-order mark, Windows line endings, control or bidirectional characters), so the release that assembles it never fails on it. `changes/README.md` documents the format.
- The color editor now has a color area, hue and opacity sliders, a current-to-new
  preview, HEX, RGB and HSL fields, and a contrast line. See
  [customization](docs/user-guide/customization.md).
- Swatches come in four rows: shades of the current color, the terminal's theme
  colors, colors you saved, and colors you applied recently. Saved now holds only
  what you save yourself.
- Keyboard: Tab visits every control, arrows adjust the area and sliders, and
  Enter applies. F1 and F2, which opened the old suggested and favorite lists,
  no longer do anything in the editor.
- The first-alpha build workflow is now callable as well as dispatchable, so the weekly release scheduler can start the same jobs instead of a copy of them. It takes a version, commit, channel, mode and acknowledgement, receives the version, commit, tree and signed bundle name back, and never inherits secrets or gains a write permission.
- The workflow no longer names a release version or filters on the person who started it. The version comes from `Cargo.toml` (the macOS image name follows it), and a tested script decides from the run's event who may start a build: the repository owner's manual dispatch or a scheduled run, never anything else, and only for the exact current `main` commit.
- The workflow structure test now fails if a release version literal, an extra trigger, a job-level actor condition, inherited secrets, a request value written into a script, or a drift in the caller interface returns.
- Finishing a merge on the Git screen starts from the message Git prepared,
  instead of an empty box.
- The audit results in `docs/CI-ASSURANCE.md` now record the owner's administrator run: secret scanning, push protection and private vulnerability reporting are enabled, and the Actions policy, default token, contributor approval, secret and variable names, environments and collaborators were read and match the contract.
- Polish **Obsidian Mist**, the true-black built-in theme. Its palette is rebuilt
  so the whole interface follows it: the six accent hues are set at alternating
  lightness and spaced further apart, which keeps red and green, and blue and
  magenta, distinguishable for readers with color vision differences (the closest
  pair of accents is about 50 percent further apart for normal vision, twice as
  far under deuteranopia and five times as far under protanopia); secondary text, tabs and
  dim prompt text are lighter and clearer (6.9:1 on black instead of 5.9:1); the
  gray tones share one warm hue; the selection, a search match and the focused
  match are now three different surfaces instead of two identical ones; pane
  separators and ANSI black are visible against pure black. Terminal text,
  settings, inline tables, structured command output and the theme gallery all
  take the new colors, and every text color still reads at 5.7:1 or better.
- Give canvases that are close to pure black (below 1.06:1 against `#000000`)
  firmer Settings surfaces: cards, input borders and the selected row sit a few
  percent farther above the canvas so the layers stay visible on an OLED
  display. Every other palette keeps its current surfaces.
- Quick Actions is easier to use. Saved actions come first, each with the command
  it types, and the other choices sit below them as buttons: **New Quick Action**,
  **Add ready-made actions**, **Edit or delete actions**, **Import and export**
  and **How Quick Actions work**. Headings, explanations and command text are
  plain text, so nothing that looks like a button ignores a click. The editor
  starts with the name and command and puts **Save** right below them, with the
  other settings under **More options**. Reviewing a saved action offers
  **Insert into terminal**, **Copy command** and **Edit or delete this action**.
  Plainer words replace the old ones: **Manage saved actions** is now **Edit or
  delete actions**, **Browse starter actions** is **Add ready-made actions**,
  **Insert without Enter** is **Insert into terminal**, and the **Mutating**,
  **Destructive** and **Privileged** risk levels read **Changes things**, **Can
  delete data** and **Needs admin**. See the
  [user guide](docs/user-guide/quick-actions.md).
- The [README](README.md) now opens with what Automexia is for, shows real screenshots, says how to download it and what to try first, and credits Rio and Ghostty more clearly.
- Bug and feature forms use plain questions, new forms cover hard-to-read output and documentation problems, and [Contributing](CONTRIBUTING.md#your-first-contribution) explains a first pull request.
- The release identity (tag, native version, prerelease flag and Windows installer number) is now derived from the `X.Y.Z[-alpha]` grammar and the workspace version in `Cargo.toml` instead of a hand-edited list of alpha releases, so a new alpha needs no change under `tools/ci/`. Malformed prerelease names are still rejected for every field, and every published alpha keeps its tag and numbers.
- The README, installation, platforms, releasing and release trust pages no longer name a specific alpha version, and `tools/ci/version_bump.py check` fails when one of them names the workspace version, so the weekly bump never leaves them stale.
- The security policy names the supported versions and how fast a confirmed
  vulnerability is fixed, and the release train guide has the checklists for a
  release week.
- The runner capacity retry now also covers the weekly release train's Saturday rehearsal: when a rehearsal fails only because hosted jobs never received a runner, those jobs and the build's own final gates are re-run, within three attempts in total. The train's other jobs, a real failure, a fork run and publication are still never retried, and `AUTOMEXIA_CI_CAPACITY_RETRY=off` stops it as before.
- Every Settings card (the settings and customization pages, the theme gallery,
  the color and font pickers and the reset confirmation) now has the command
  menu's frame: a one-pixel border in the theme's border color with the same
  rounded corners, so the card stands out from the terminal behind it.
- The Add, Edit and Remove buttons in Saved connections now have descriptive names
  for screen readers.
- The Connection Hub is much less crowded. A connection review now shows the
  connection's name, address, sign-in, port forwards and host-key policy in a small
  card with Insert, Copy and Cancel, without disabled approval buttons or internal
  details. Section tabs, filters, rows and status lines show fewer labels and
  badges, the Providers list shows all six providers, and the tag editor is a
  small dialog.
- The saved-connection form is easier to use. Each field shows its name above the
  value, an example while it is empty and a short hint about it below the form. A
  refused Save marks the field to change in red, moves the cursor there and clears
  the mark when you edit it, and the saved list shows how many port forwards each
  connection has. An empty list now says how to add the first connection.
- Long entries in the saved-connection form keep their end in view while you type
  instead of hiding what you just entered.
- **View Table Output** (**Ctrl+Shift+F7**) is now **Table Mode**: it works on the
  table in place instead of opening a separate card.
- Make output and Kubernetes highlight backgrounds follow the theme. Each default
  background now takes its hue from the palette color its status text uses, so
  every theme, including local and imported ones, colors its own highlights
  instead of getting the same fixed dark red, amber, green, teal and indigo.
  Background colors you chose yourself are unchanged, and **Reset** returns to
  the theme's tint.
- The shell prompt, folder listing badges and `eza` colors, the CMD prompt and
  PowerShell's editor colors now use the theme's ANSI palette instead of fixed
  RGB and 256-color values. They were tuned for dark backgrounds and were hard
  to read on Arctic Day and Catppuccin Latte. On dark themes they now take each
  theme's own shades.
- Each change to the updater is now tried by updating the previous published
  release to the newest one, and back, on Windows, macOS and Linux.

### Fixed

- The `working-dir` setting, `--working-dir` and a profile's fixed folder
  accept a leading `~` for your home folder.
- A folder that is missing or cannot be entered no longer stops a new session
  from starting. It starts in the default folder, and Automexia names the folder
  it could not open. This also covers a new tab or split whose inherited folder
  was removed, and a restored session.
- Programs that ask for focus reports, such as Vim and tmux, now hear when their
  pane or tab gains or loses focus, not only when the window does.
- Activating a `file:line` or `file(line,column)` position in terminal output now opens that file at that line in your editor instead of doing nothing, on the same editor as `amx edit` or your own `open-file` command under `[hints]`. Positions only open existing files on this computer and never reach the platform's default handler. Clicking a link also works after wide or multi-byte characters and on wrapped lines.
- Approving a proposed plan on the board now starts it. Before, Claude Code
  ignored the answer.
- An agent pane no longer stays on "working" after you interrupt Claude Code or Codex, and an approval card whose turn has ended (interrupted, finished, failed or the session closed) is withdrawn from the board instead of waiting for an answer nobody will read. Run `automexia agent hooks install` again to add the interrupt hook; `automexia agent doctor` reports it as missing until then. Claude Code questions from tools now show the pane as waiting for you, and Codex `SessionEnd` and `Interrupt` hooks ask for three seconds so a slow Windows shell start does not cancel them.
- Make error, warning and other output highlights readable on light backgrounds.
  The built-in highlight tints were tuned over dark backgrounds; on Arctic Day and
  Catppuccin Latte they turned error and warning lines into dark smudges with text
  at 2.4:1 to 3.6:1. Light themes now get a gentle tint, and a status text color is
  darkened only as far as needed to read at 4.6:1 on its own tint, for built-in and
  custom tints alike. Tints you chose yourself are unchanged.
- A fragment that covers more than one category is split by category when assembled; the earlier Rust assembler copied the second category line into the first category's list as plain text.
- ### Performance

  - The weekly performance trend no longer treats timer noise as drift. The first
    scheduled run recorded the idle recovery checkpoint at 187,000x, and the two
    earlier runs on the same commit had measured 95,600x and 171,000x, because its
    fast side is a few hundred nanoseconds. Judged against 60% of its own median,
    a quiet run would have failed the week. A baseline now counts for at most 50
    times its rule's floor, so a rule far above its floor is judged against a
    line of 30 times that floor, which a fast side that became many times slower
    still crosses. Rules near their floor are judged as before. The job summary
    gains a "Drift below" column and the drift annotation names that line.
- `clear` on macOS, and any program that erases the scrollback before the screen, no longer pushes the old screen back into the scrollback it just erased. Ctrl+L still keeps the screen in the scrollback as before.
- The color picker stays open with your draft when you switch to another window, so you can copy a color and come back to paste it.
- Choosing a swatch keeps the opacity you had set. A saved translucent color still brings its own.
- Applying a color you did not change writes nothing, so a color that follows the theme keeps following it.
- A tab that has no color of its own opens the picker with no color selected, instead of showing the theme accent as if you had chosen it.
- Typed colors are added to Favorites only while a slot is free, so they never push out a color you saved.
- Pasting `#RGB`, hex without `#`, `rgb()` or `hsl()` now works, and a paste that cannot be read says so.
- Closing a tab's menu no longer renames the tab to a placeholder such as `~`
  when you did not edit the title, and the rename field now starts with the
  title the tab shows.
- A configuration file that names a macOS-only value in `[platform.macos]`, such
  as `backend = "Metal"` or `mode = "NativeTab"`, now loads on Windows and Linux
  instead of being replaced by the defaults.
- The Linux DEB and RPM packages now declare the window-system and Vulkan libraries that Automexia loads when its window opens, so it no longer fails to start on a minimal system.
- Images shown with the kitty graphics protocol without an image id are now freed once they are gone from the screen and the scrollback, or their placement is deleted. They could never be shown again, but each pane kept them until its 320 MiB image limit pushed them out.
- The GitHub settings audit now explains how to fix a certificate verification failure (a Python without root certificates, or a proxy that re-signs HTTPS traffic) by naming the `SSL_CERT_FILE` setting, instead of ending with a raw TLS error. Certificate checking stays on and the audit offers no way to switch it off.
- On Linux, Automexia no longer crashes at startup on a machine without a working Vulkan 1.3 driver, such as many virtual machines, containers, remote desktops and older GPUs. It starts with the CPU renderer and says why on standard error.
- On a laptop whose preferred GPU is too old for Vulkan 1.3, Automexia now uses another GPU that can run it.
- On macOS, a variable font or a font collection configured by name or style now
  draws the face that was asked for. Bold could be drawn as Thin.
- On macOS, the previous frame is no longer stretched over the window after
  sleep and wake or a move to a screen with a different scale.
- The terminal no longer tells programs that it supports selective erase or
  clipboard access when it does not, so they no longer fail silently.
- Widening a window no longer glues a shell prompt onto the output above it when that output did not end in a newline, as happens with zsh. A prompt marked with `OSC 133;A` at the first column now ends the soft wrap from the row above.
- A long command line no longer redraws over its first row in Bash or Zsh when the shell runs in a non-UTF-8 locale, such as `C`, `POSIX` or a locale that is not installed.
- Clicking the **ESC** badge in Quick Actions now goes back, the pointer turns
  into a hand over clickable rows, and the keyboard, mouse and wheel no longer
  highlight explanation lines.
- [Getting started](docs/GETTING-STARTED.md) and [Workspaces](docs/user-guide/workspace.md) named split shortcuts that no longer exist on Windows, Linux and BSD.
- The release notes check no longer refuses a change description that only names the draft marker or the file address scheme.
- Release notes for a very busy week are shortened and link to the full changelog, instead of exceeding what the publisher accepts.
- A release pull request closed without merging no longer blocks its version
  for good: the next week's release train prepares it again.
- The weekly release train and the release freeze check no longer fail when a list from GitHub is larger than one reply may be. Such a page is read again as smaller pages.
- A full-screen program now gets keys encoded with its own kitty keyboard flags, and the shell gets its flags back when the program exits. Before, the flags from the other screen stayed in effect until something pushed or popped them.
- `ESC 7` and `ESC 8` (and mode 1048) save and restore origin mode with the cursor, and leaving the alternate screen restores the mode it was entered with, so a program that turns origin mode on no longer leaves the shell confined to a scrolling region.
- Back tab (`CSI Z`) now drops a pending line wrap, and goes to the first column when no tab stop comes before the cursor, as xterm does.
- Copying text that ends at a wide character wrapped onto the next row copies that character, not the first character of the row above.
- Name the current source repository, `AmjedAllaya/automexia`, everywhere the
  former name was still pinned. The Linux Early Access authorizer compared the
  live repository with the former name, so it would have refused every release;
  it now pins the current name and rejects the former one. The documentation
  link in the application and in new configuration files, the security-report
  link, the package metadata and the release trust policy follow it, and a test
  fails if any live file names the former repository again.
- The "Enter host" and "Choose files" buttons are no longer drawn over the tag
  editor, and the search field no longer runs into them in a very narrow window.
- The connection review no longer draws the connection list over itself, where its
  text showed through the review and a click there could still select a hidden row.
- Text in the review cards now stays inside its card: long details wrap between
  words, every port forward that fits is listed with a count of the rest, and the
  cards end above the launch status line.
- Connection Hub header tabs are wide enough for their names, so a name no longer
  runs into the next tab; on narrow windows the tabs show their keys only.
- Programs that hold the screen while they redraw (synchronized output) no longer
  show a half-drawn frame when other output arrives together with the request to
  hold it.
- A program that exits while it is still holding the screen no longer loses its
  last output.
- A mistyped theme name or a broken theme file no longer makes Automexia start
  without your settings. Only the colors fall back, and the report names the
  theme, line and color to fix. The same applies to an unreadable `[colors]`
  table in `config.toml`.
- Theme names containing dots load the file you named (`solar.v2` read
  `solar.toml`), and a trailing `.toml` is accepted.
- Profiles now use your edited copy of a built-in theme, as `theme` does.
- A light theme that sets only some colors no longer gets white tab titles and
  near-white text from the dark defaults.
- A saved gallery theme with a color from a newer version no longer resets the
  other saved settings.
- Dialog, menu, search and suggestion shadows are much softer on light themes,
  where the dark-theme shadow read as a heavy grey frame.
- The multiline paste review and the WSL setup dialog have a visible edge.
- Theme gallery swatches that match the card behind them, such as a light
  theme's own background, are outlined so they can be seen.
- The update check still finds an update after the release signing key changes:
  a copy that does not know the new key is offered the newest release it can
  verify, which teaches it that key.
- On Windows, closing a pane can no longer leave its cleanup waiting forever on
  the console pipes. A blocked input write, and an output read that began just
  after the first cancel, are now cancelled until they end.
- On Windows, input that crosses the internal 64 KiB buffer boundary now reaches
  the console in one piece instead of being cut, which could type part of a
  mouse report as text.

### Security

- Activating a file path or `file://` link in terminal output no longer runs a program or script, and a missing name is no longer looked up on `PATH`. Folders and common documents open as before; other files open in your editor.
- On Windows, opening a folder can no longer be taken to mean a script of the same name beside it.

## [0.0.1-alpha through 0.0.6-alpha] - 2026-12-21

### Added

- Added selected-pane command navigation with `Ctrl+Shift+Up/Down` on
  Windows/Linux/BSD and `Cmd+Shift+Up/Down` on macOS. The same actions are
  discoverable in the command palette, use trusted shell-integration marks,
  preserve adjacent silent-command boundaries, stop cleanly at retained-history
  boundaries, and never write to the PTY.
- Added bounded mouse-wheel and precision-trackpad scrolling to overflowing
  command-palette results, with direction-aware fractional accumulation and
  exact top/bottom clamping plus physical-to-logical HiDPI normalization.
- Added a persistent branded vertical overflow indicator that brightens during
  scrolling while remaining subdued and discoverable at rest.

### Fixed

- Kept command-palette wheel events isolated from pane focus, terminal
  scrollback, mouse reporting, and PTY input.
- Reclamped the visible result window after query, keyboard, gesture, and
  responsive-size changes so the selected action remains visible without blank
  trailing rows.

### Testing

- Added real event-owner and palette-state regressions for wheel/trackpad
  direction, fractional input, boundaries, malformed and over-limit deltas,
  modal priority, short/empty lists, resize, query, keyboard interaction, and
  persistent indicator state.
- Extended the native Windows WGPU/CPU workflow to inject real wheel messages,
  verify `0 -> 3 -> 0` palette movement with no terminal or PTY side effects,
  and retain inspected frame and resource-report evidence.
- Add nine information-tag shapes alongside the existing hexagonal chips and
  legacy styles, with matching joints, adjustable spacing and separate end caps
  for wrapped rows and split groups.
- Use the same shape geometry in the customization preview and terminal, with
  pointer selection that respects arrow tips and curved cutouts.
- Store new shape choices in private preference schema 6, importing earlier
  choices without changing older snapshots or the user's configuration file.

# Fixed

- Preserve polygon edges and cutouts on the CPU renderer, including individual
  triangles and shared translucent edges, in both terminal and modal drawing.
- Contributors get a conformance report for the terminal core. A report-only job
  in the manual deep-assurance workflow runs the esctest suite against `rio-vt`
  and lists what passed and which sequences still fail, by class, without ever
  failing a build. To make that possible without a window, the terminal can now
  answer DECRQCRA checksum requests, but only when its host switches that on; the
  application does not, so programs in a user's terminal cannot read the screen
  back with it.
- Add an explicit `+ssh` wrapper using system OpenSSH and bundled Bash, Zsh,
  Fish and PowerShell adapters, preserving native profiles and SSH arguments.
- Keep remote prompt/status and context display separate from local paths,
  providers, pane cloning and file actions. Nested sessions restore their own
  metadata and command state on return.
- Add generated-shell, parser, renderer and isolated SSH regression coverage.
- Offer opt-in temporary helper upload for automatic remote Git, Kubernetes,
  Docker, Terraform and cloud context, with bounded discovery and stale-result
  isolation. No permanent remote installation or profile changes are required.
- Refresh displayed metadata when an invalid replacement is rejected, without
  waiting for command output or a window resize.
- Add a bounded local image quick-look overlay: plain hover after a 100 ms
  stability delay, direct click-to-pin, wraparound arrow navigation between
  visible image paths, and Escape dismissal. Selection plus
  Ctrl+Alt+I/Cmd+Alt+I and the command palette remain keyboard paths. Terminal
  mouse-reporting mode keeps ownership unless Shift is held; decoding stays off
  UI/PTy threads, stale route generations are discarded, WSL paths are
  validated, and extreme panes hide rather than overlap the terminal.
- Preserve application-driven Sixel, Kitty Graphics, and iTerm2 inline images;
  harden iTerm2 raster decoding with encoded/declared-size, dimension, and
  allocation limits plus focused protocol regressions.
- Reject unsupported magic, changing files, and oversized dimensions before
  full decode; coalesce obsolete work behind a hard queue bound and deliver
  completion through generation-scoped per-window mailboxes.
- Reuse file-version-matched thumbnails in a 16-entry/32 MiB LRU and share the
  exact pixel allocation plus stable identity with Sugarloaf. A dedicated
  Criterion target measures cold decode/resize against warm validated reuse,
  and explicit-nightly fuzzing exercises the same bounded byte decoder. The
  contributor command routes Windows through supported WSL libFuzzer rather
  than depending on a missing native AddressSanitizer DLL.
- Isolate tokenization, bounded decoding, and thumbnail caching in the private
  renderer-free `automexia-image` crate. Nightly CI installs nightly explicitly;
  the supported local WSL campaign completed 544,609 decoder executions without
  a crash or sanitizer finding.
- Fix CPU-fallback compositing so positive-z image pixels are painted after the
  preview card/UI geometry instead of being hidden beneath its nearly opaque
  background. Preview titles now elide against measured remaining width rather
  than colliding with dimensions, and native WGPU plus CPU tests sample the
  image body itself to reject black or obscured previews.
- Add one required `cargo xtask test image-rendering` gate covering every
  enabled decoder, malformed/mutated inputs, exact alpha/byte accounting,
  bounded cache replacement, file-handle and sidecar-storage behavior, frontend
  lifecycle, Sugarloaf resource/draw-order, and protocol regressions. Its
  Windows native form repeats real WGPU/CPU open-dismiss cycles, requires zero
  active renderer/worker resources after dismissal, enforces process-growth
  ceilings, and compares backend pixel distributions. Fuzz builds now use
  disposable storage with explicit RSS/input-time bounds.
- Preserve glyph-prefixed image-listing filenames containing unquoted spaces
  and balanced parentheses as one clickable path, with exact-name parser,
  resolver/decoder, and native hover/click regression coverage.
- Offer twelve information-bar format presets and a bounded custom recipe with
  independently selectable text and icon sources, slot order, colors, and
  display-only text. Each slot has a separate page under Information tags.
- Let users adjust the gap between information tags from 0% to 300% of the
  selected format's spacing; older saved recipes retain the existing 100% gap.
- Show a live sample in each customization page, with a side-by-side layout on
  wide windows and a compact stacked layout on narrow windows.
- Let number controls accept a typed or pasted value in their center field,
  while keeping the minus and plus buttons for incremental changes.
- Share information-tag shape geometry and width-aware layout between the
  terminal and its preview; preserve visible outlines in plain styling.
- Keep shared feature controls in the main list and select individual tags,
  role colors, and output status colors through a mouse- and keyboard-operated preview edit mode.
  Current and valid draft colors remain visible together while editing.
- Keep one feature-organized Customizations entry in the command palette, with
  distinct menu icons; the existing Settings shortcut opens that same editor.
- Keep recipe choices in version-4 user preferences, migrating older snapshots
  without changing them. Installed extension feature controls remain scoped to
  the installed package and disappear from Customizations when it is removed.
- Show bounded settings declared by an installed, verified package under
  Customizations. Each feature has its own controls; saved choices never grant
  capabilities or run package code. Removing the package removes its controls
  after a successful inventory refresh.

### Reliability and security

- Keep package preference failures separate from core Settings saves. Recheck
  installed content against its receipt on a worker before displaying package
  metadata, and preserve core controls when package inventory is unavailable.
- Added pane-local `Shift`+Arrow terminal selection and Unicode-aware
  `Ctrl`+`Shift`+Left/Right word extension across Windows, Linux/BSD, macOS,
  PowerShell, CMD, WSL, Bash, and Zsh.
- Kept search, Vi mode, pinned image browsing, shell input, and explicit user
  bindings isolated, including balanced ConPTY key press/release handling.
- Hardened stale-anchor clamping, decomposed-Unicode and soft-wrap handling,
  complete common-binding collision checks, renderer-state assertions, and
  deep-scrollback performance coverage.
- Add compact Last-command actions to the command palette: copy command, copy
  output, select output, reinsert command, and jump to start. Actions read the
  current grid/history using stable completion identities and reject expired
  boundaries, changed terminal owners, and stale integration generations.
- Reinsertion uses the existing paste transaction without submitting Enter and
  requires an empty integrated prompt. Ambiguous input, concealed text, and
  oversized ranges are refused; no second output buffer or permanent cards are
  introduced.
- ### Performance

  - A same-run speedup checker compares each recent performance fix with the
    behavior it replaced (hook latency, audit log open, session recovery
    checkpoints) in one benchmark process, so a lost fix fails on any runner
    without an absolute baseline. The manual deep assurance workflow runs it on
    hosted Linux and keeps the trend file, and a unit test fails when a
    benchmark named by a rule is renamed or removed. The application benchmark
    gained an `idle_frames` metric that counts repaints of an idle window, and
    the WSL startup benchmark now measures the release build.
- Establish the standalone Automexia Terminal v0.4 product, migration, quality
  gates, contributor policy, and release pipeline.
- Programs can now choose what Backspace sends with the backarrow key mode
  (`CSI ? 67 h` for BS, `CSI ? 67 l` for DEL, the default), as DEC terminals and
  xterm allow. The mode is also reported to `CSI ? 67 $ p`. Programs written for
  terminals whose Backspace sends BS no longer have to be fixed with `stty`.
- Programs can now ask whether Automexia is light or dark. `CSI ? 996 n` is
  answered with the scheme of the theme in effect, and a program that sets mode
  2031 is told again when a theme change moves the window between light and dark.
  Editors and TUIs that support the query no longer have to guess, so a light
  theme such as Arctic Day and a dark one such as Aurora Night are told apart. The
  scheme uses the same rule as the Theme Gallery's light and dark labels.
- A seeded random-input test checks, after every burst, that the incrementally
  refreshed row copy equals a fresh copy and that every changed row was marked.
  It found the combining-mark, tab and scrolled-region defects above.
- Programs can now ask to be told about size changes in the output stream with
  `CSI ? 2048 h`. The terminal answers with the size in cells and pixels and
  repeats it whenever the grid or the font size changes, so editors and image
  viewers can resize without waiting for a signal, which does not reach them over
  SSH or inside some multiplexers.
- Full-screen programs that use the older alternate screen modes now work. DEC
  private modes 47, 1047 and 1048, which `rxvt`, `xterm-r6` and other legacy
  terminfo entries emit, were ignored, so a pager or editor started under one of
  those entries drew over the shell's output instead of switching screens. They now
  swap to the alternate screen and back with the cursor carried across, and mode
  1048 saves and restores the cursor. Mode 1049 behaves as before.
- Programs that probe the terminal with DEC status requests are now answered
  instead of waiting for a timeout. `CSI ? 6 n` reports the cursor position with
  its page, and the printer, user-defined key, keyboard, locator, macro space,
  checksum, data integrity and session requests each get the reply a terminal
  without that hardware gives. Curses libraries, conformance suites and `vttest`
  no longer stall on them.
- Programs can now ask for the screen size in characters with `CSI 19 t` and for
  the active `modifyOtherKeys` level with `CSI ? 4 m`. Both used to go unanswered,
  so a program that waited for the reply stalled until its timeout. The screen
  size is the text area, as VTE and Ghostty report it, because a terminal window
  cannot see the monitor.
- The soft terminal reset, `CSI ! p` (DECSTR), is now supported. Programs and
  scripts that use it, including `tput rs2`, restore the modes, scrolling
  region, text style, character sets and saved cursor they changed, without
  clearing the screen or moving the cursor. Before, the sequence was ignored
  and that state leaked into whatever ran next.
- Add the disabled-by-default D4 OpenSSH inventory foundation with exact
  filesystem grants, bounded static aliases/includes, public-only metadata,
  private atomic storage, exact-file refresh orchestration, fuzzing, and
  cross-platform assurance without adding credential or network authority.
- Harden the completed boundary with immutable resource ceilings,
  race-resistant no-follow reads, bounded pre-staging JSON serialization,
  scanner-derived watcher plans, active obsolete-scan cancellation, and
  mandatory nightly/controlled benchmark ownership.
- Added a bounded transient **Enter host** workflow to the read-only Connection
  Hub with the `L` mnemonic, keyboard/pointer/IME controls, accessible focus
  order, responsive geometry, and the existing disabled Connection Review.
- Added exact 512-byte literal-host validation, opaque in-memory preparation,
  conservative production-risk classification, redacted diagnostics, and
  cancel/close cleanup without profiles, history, processes, network, or PTYs.
- Updated the SSH/connectivity roadmaps and product, keyboard, architecture,
  testing, audit, feature, and assurance documentation to distinguish the
  completed non-activated slice from the still-blocked M2/M3 launch work.
- Add explicit pinned `ghostty-1.3` and moving `ghostty` keybinding profiles while
  preserving `automexia` as the implicit default, with bounded typed bindings,
  exact unbind/fallthrough/sequence/table/chain behavior, and atomic reload.
- Add generated action/keybinding inspection, dry-run-first Ghostty migration,
  finite fractional font sizing, exact absolute/line/fractional scroll
  translation, registry-derived palette hints, and secure bounded screen export.
- Add a modal redacted compatibility inspector with active/parked counts,
  bounded newest-first summaries, pointer/keyboard newest restore, two-step
  clear, and guaranteed no-PTY key isolation, plus memory-only parked-PTY undo/
  redo for complete closed top-level tabs.
- Add host-independent fixture verification, nightly compatibility fuzz and
  benchmark coverage, a mutation-tested repository policy, and a strict private
  exact-commit Windows/Linux/macOS evidence validator with redacted QA output.
  Native macOS/Linux release evidence, controlled three-platform lifecycle/
  visual/accessibility/package proof, the activated 30-day baseline, and
  individual split/local-tab/native-window history remain explicitly gated.
- Add an explicitly owner-authorized first-alpha release channel with independent native package and reproducibility gates, source-bound signed checksums, and truthful unsigned Windows/non-notarized macOS disclosures. Stable-release requirements remain unchanged.

- Keep alpha CI read-only and publish through a verified owner command; retain native evidence, signed checksums, source-bound notes, exact draft IDs and immutable release checks. Install required Unicode font fixtures in both release-quality jobs.
- Correct native lipo invocation and re-sign merged Mach-O slices before execution; bind the Windows vendor path through the packager isolation boundary, ship complete ARM64 shell resources in repairable MSI components, and resolve DEB paths before apt installation. Exercise these paths in package regressions.
- Run the shared Linux reproducibility wrapper through Bash, matching its committed non-executable mode; exercise both architecture arguments and both release workflows with real POSIX permissions.
- Canonicalize generated Windows version-resource records before compilation so independent native builds produce identical embedded branding and version data; exercise the real build script in native release regressions.
- Normalize both logical and canonical source paths in release builds, including Unix symlinks and Windows short paths, with native Unix compiler fixtures to reject path-dependent binaries.
- Relativize Apple linker debug-map paths before UUID generation; preserve crash-symbol identifiers and strict byte comparison while testing direct, symlinked, differently sized and Unicode source paths on native macOS.
- Require the exact focused window in native macOS probes, encode standard function keys explicitly, and retain content-free focus diagnostics when a scenario fails. Preserve production blur cancellation and every repeated native scenario.
- On Windows, after you use WSL in Automexia, Automexia keeps that distribution
  running while it is open, so the next `wsl` skips the distribution's boot. If
  you used WSL in Automexia within the last 14 days, the distribution starts a
  few seconds after Automexia opens. Set `keep-warm = false` under `[wsl]` to
  let WSL stop idle distributions again.
- On Windows, `automexia shell-integration doctor --wsl --startup` times a
  WSL launch and shows where the time goes: the systemd boot and the wait for
  your login session, the slowest services, Windows `PATH` lookups, and your
  shell's startup, with its slowest lines in Bash 5. It ends with what would
  help most and changes no settings.
- Add an optional agent workspace for Claude Code and Codex. Turn it on with
  `[agents] enabled = true`, connect an agent with `automexia agent hooks
  install`, and run `automexia agent board` to see which agent pane is working,
  waiting for you, finished or failed, and to approve or deny risky commands in
  one place. It is off by default and changes no pane until enabled.
- Add a rule file (`automexia agent rules init`) that can allow, deny or ask
  about commands and file paths before a card appears. Deny rules also catch a
  command inside `bash -c`, `sudo` or `env`. Rules are a guardrail, not a
  sandbox.
- Add a hash-chained audit log of what each agent ran and who decided, with
  `automexia agent audit verify`. Secrets are removed before anything is
  recorded or shown.
- Add `automexia agent doctor`, which explains in words whether the agent
  workspace, a board, each agent's hooks, the rule file, the audit log and a
  managed policy are connected, and prints the command that fixes each
  problem. Machines without an agent, without Git or with the workspace off get
  notes, not failures.
- Add `automexia agent worktree add`, `list` and `remove`, which give each agent
  task its own Git worktree and branch so parallel agents stop overwriting each
  other. Removal keeps uncommitted work unless you pass `--force`.
- Add a signed managed policy for teams. An administrator signs a rule file with
  `automexia agent policy keygen` and `sign`, deploys it to an
  administrator-only folder, and the board layers it over each person's rules so
  a person's `allow` cannot override a managed `deny` or `ask`. A policy that
  cannot be verified makes every call ask instead of being ignored.
- Add `automexia agent audit export`, which verifies the log and writes it as
  JSON lines or CSV, with filters by time, agent, decision, event and pane.
- `amx cd` now takes places you name yourself. Add a `[places]` table to the user
  `amx.toml`, for example `work = "~/src/work"`, then `amx cd work`, `amx cd
  work/api` or `amx cd wo`. A place of yours replaces a built-in name, `~` is the
  home of the shell that asks (the distribution's home in Windows-backed WSL), and
  a drive path in WSL opens through the drive mount. The file is read only when
  you run the command and Automexia never writes it. If it is invalid, the
  built-in places keep working and `amx cd` says yours are not loaded. `amx.toml`
  is now read by one shared reader for `amx edit` and `amx cd`; `editor` is
  optional, so every file that was valid stays valid. See the places guide and ADR
  0112.
- Added `amx cd [place[/subfolder]]`: type `desktop`, `home`, `downloads` and other
  place names instead of a full path. Windows known folders (including a Desktop
  that OneDrive moved), Linux user directories (including localized names) and
  macOS standard folders are asked at run time; Windows-backed WSL reaches the
  Windows folders through the drive mount and keeps its own home. The Bash, Zsh,
  Fish and PowerShell `amx` functions enter the folder, and Command Prompt gets
  an `amxcd <place>` macro that does the same without changing how `amx` reads
  its arguments; `--print` prints the folder for scripts. No history, cache or
  stored data is added, and nothing runs at startup or at the prompt. See the
  places guide and ADR 0112.
- Add a separate application performance campaign beside the existing renderer
  microbenchmarks. Opt-in numeric observation covers startup, resources, input,
  throughput, resize, search, panes and images. Versioned raw JSON and conservative
  cohort comparisons retain unavailable/noisy evidence explicitly. Controlled CI
  publication is opt-in; existing S2 release gates and normal builds are unchanged.
- Add **Catppuccin Mocha** (dark) and **Catppuccin Latte** (light), the seventh and
  eighth built-in themes in the Theme Gallery. They use the official Catppuccin
  colors and terminal role mapping. Latte's accents were designed for softer
  contrast than Automexia's 4.5:1 text floor, so its theme file darkens the few
  that fall below it, keeping each hue, and Mocha raises bright black for dim
  prompt text; every change is listed in the theme files. The header, tabs,
  menus, settings, tables, information bar and structured output follow the
  palette like any other theme. Profiles can select them with
  `theme = "catppuccin-mocha"` or `theme = "catppuccin-latte"`. The Catppuccin
  MIT notice is added to `THIRD_PARTY_NOTICES.md`.
- Add a `performance` scope to the manual Deep assurance workflow. It runs only
  the hosted performance trend job (and the self-hosted performance jobs when
  their runners are configured), so the same-run speedup rules can be checked on
  any branch without also starting fuzzing, Miri, sanitizers or packaging. The
  default `all` scope and the `windows-packaging` scope run the same jobs as
  before.
- Run the contribution policy on every pull request. The new `Pull request
  policy` check enforces the Conventional Commits title, a `Signed-off-by` line
  on every authored commit, a changelog fragment or exempt label, a documentation
  update with code changes, and a focused test for engine changes, none of which
  any workflow ran before. It also counts independent, exact-head approvals for
  protected paths. That review rule only reports by default, because a repository
  with one human collaborator cannot satisfy it; set the repository variable
  `AUTOMEXIA_PROTECTED_PATH_REVIEW=enforce` to block instead.
- ### Performance

  - A weekly hosted workflow now runs the performance fixes' same-run speedup
    rules and keeps a history of them, so a fix that is slowly lost is noticed
    between releases instead of only when someone dispatches the deep workflow.
    A speedup under 60% of the median of the newest eight recorded runs fails the
    run and is named in its summary; median times are listed with the same
    baseline and only warn. A run that drifted or failed is never recorded, so
    the baseline stays at the last good state until the cause is fixed or a new
    baseline is requested on dispatch. The run costs about 16 hosted Linux
    minutes a week, has read-only permissions and no secrets, and can be paused
    by setting the repository variable `AUTOMEXIA_SCHEDULED_PERFORMANCE` to `0`.
- Cloud tags now show the account and the region together, such as
  `prod · eu-west-3`, and the Kubernetes tag can show the context beside the
  namespace. **Cloud tags show** (account and region, account or region) and
  **Kubernetes tag shows** (namespace, context or both) on the Information tags
  page, or `cloud-label` and `kubernetes-label` under `presentation.tags`, choose
  how much each tag displays. Kubernetes keeps showing the namespace by default,
  and a cloud tag with only one part, or the provider's `default` account beside
  a region, looks as it did before. Each part is shortened separately so a long
  name never hides the other, the accessible name always keeps both parts, and
  local and SSH sessions read the same.
- Add **Copy Table Output** (`CopyTableOutput`, Ctrl+Shift+F9, palette
  Tools). It copies the selected or most recent table straight to the clipboard
  as the terminal's original text, without borders, colors or the `…` clipping
  marker, and opens the table view with the reason when nothing can be copied.
  The focused viewer's Copy all uses the same text.
- Add the manual verification scenarios that hosted CI cannot run to the
  feature-testing guide: the first `wsl` after sign-in, the WSL startup check,
  WSL prompt tags, a live Claude Code and Codex hook round trip, an agent in WSL
  with the board on Windows, the operator tools, program notifications and the
  idle window. Each states the expected result and that an unrun scenario is not
  a pass.
- The Connection Hub's connection review can now put the reviewed SSH command
  straight at your terminal prompt. Choose "Insert command" or press `I`: the Hub
  closes and the exact command waits on your command line for you to read, edit and
  run with Enter. Automexia never presses Enter. It is the same one-line, no-Enter
  insertion that reviewed Quick Actions use, pinned to the terminal under the Hub.
  If a full-screen program or terminal Vi mode owns the keyboard, nothing is
  inserted and the Hub stays open, pointing to Copy command. This works while
  managed launch is disabled, so it removes the copy, close, paste detour.
- The Connection Hub single-host review and the saved-connection editor now
  accept a complete IPv6 address as the host, such as `2001:db8::1`, shown as
  `[2001:db8::1]:22` when a port is set. The prepared command passes the address
  as one exact argument with the port in `-p`. Previously every colon was refused,
  so IPv6 hosts could not be entered at all. Pasting a whole destination such as
  `operator@host.example.test:2222` or `operator@[2001:db8::1]:2222` into an empty
  host field now fills the host, user and port fields together. Every part must
  still pass the same strict checks as when typed, ambiguous or invalid text is
  refused whole, typing `@` or `:` by hand is unchanged, and an incomplete IPv6
  address cannot be confirmed or saved. Tests cover typed and pasted IPv6, the
  bracketed target, the prepared command, hostile and option-like input, and the
  saved-connection round trip.
- The Connection Hub now remembers its view between launches. The grouping and the
  favorites, recent and source filters are saved when you close the Hub and restored
  the next time it opens; the library already stored these settings and the Hub
  already read them, but nothing ever wrote them, so every launch started from the
  default view. The search text and the SSH picker's own search are never remembered,
  nothing is written while you work or before the saved view has been read, and a
  view that did not change writes nothing. Saving the view does not touch your
  connections or invalidate any approval.
- The Connection Hub can now scan the SSH configuration files you confirmed again
  without choosing them again. Press `U` or `F5`, or choose **Scan again**
  (**Rescan** in a narrow window) in the status line, after editing the file; the
  connection list picks up added, changed and removed hosts. The hint the Hub
  already showed for cached results ("refresh when ready") had no action behind
  it. The files are remembered in memory only, are replaced by the next confirmed
  scan, never touch disk and are gone when the terminal closes; the action reads
  only the files you confirmed and never grants new access. A failed scan keeps the
  connections you already had and can be retried. It is offered only after a
  confirmed scan and not while a host, tags, a pending change or the file review is
  open, and it never starts a connection. Tests cover the worker (it reads exactly
  the confirmed files, keeps the last good catalog on failure, is replaced by a new
  confirmation and is refused after shutdown), the controller (offered only when
  usable), the layout (a distinct footer target that never covers another control)
  and the keys on Latin and non-Latin layouts.
- The Connection Hub now shows what an SSH scan left out on purpose. The scanner
  reads OpenSSH configuration without evaluating it, so conditional `Match`
  blocks, `ProxyCommand`, `LocalCommand` and `RemoteCommand` directives, include
  cycles and includes that leave the chosen folder, go through a symbolic link or
  use `$` or `%` are skipped, and the Hub used to discard those diagnostics, so a
  missing host looked like a bug. After a scan the status line says how many items
  were skipped and a **Scan notes (N)** button (**Notes (N)** in a narrow window,
  key `D`) opens a modal panel that lists each kind with the folder and name of
  the chosen file and a count. Nothing is changed or run, no path, file content or
  host name is shown, line numbers are left out because they can belong to an
  included file, and at most sixteen kinds are kept with the rest counted. The
  notes live in memory only, are replaced by the next successful scan, are kept
  when a scan fails, and are offered only while the results are showing. Tests
  cover the grouping, the bounds and the hostile-text cleaning, the worker keeping
  the notes across a failed scan, the controller (wheel and cursor ownership,
  inert while anything else owns the Hub, accessibility tree), the layout (a
  distinct footer target that never covers another control, a modal panel with one
  way out) and the key on Latin and non-Latin layouts.
- Settings now exposes categorized core controls with explicit ownership and application timing, using sparse version-16 UserPreferences overrides. Reset inherits configuration. Structural TOML edits are validated exports; Automexia never rewrites configuration comments or unrelated fields. Reloaded configurations invalidate stale drafts. Live cursor, scroll and keyboard choices update existing owners, while launch defaults preserve running sessions.
- The Git tag can now mark uncommitted changes. It is off by default because it
  runs `git status`; choose **Git tag marks changes** on the Information tags
  page (**Tracked files** or **Tracked and new files**), or `git-changes` under
  `presentation.tags`, and the branch gains a `*` when the working tree has
  uncommitted changes. The check runs in the background for a repository
  Automexia already found, is read-only, never prompts, and is stopped after
  1.5 seconds. If Git is missing or cannot answer, the tag shows the plain
  branch, and the accessible name always says whether there are uncommitted
  changes.
- Search Google explicitly with `amx google <terms>` in integrated sessions,
  or `automexia google <terms>`. Includes offline URL preview, bounded encoded
  queries and collision-safe session helpers without global profile changes.
- Customize information-tag typography and colors globally or per tag, including
  installed font previews, text/icon size, emphasis, background opacity, borders
  and spacing. Individual fields inherit until overridden; an explicit inherit
  action keeps tag content and placement intact. Existing prompts update live.
- Add **Obsidian Mist**, a sixth built-in theme in the Theme Gallery. It uses a
  true black (`#000000`) background so an OLED display can switch those pixels
  off, with soft, muted, natural tones and gentler text contrast than the other
  palettes. It is a comfort theme rather than a high-contrast one, and its text
  and accent colors still meet the 4.5:1 readability floor. Profiles can select
  it with `theme = "obsidian-mist"`.
- Password, passphrase, PIN, verification-code and username prompts
  (`[sudo] password for alice:`, `Enter passphrase for key '…':`,
  `Username for 'https://…':`, the SSH host-key question) are now easy to spot:
  the word they ask for is bold, the account is colored, and a small lock,
  shield or person icon follows the prompt. It works the same in `ssh`,
  containers and WSL because it goes by the prompt's wording.
- What you type at these prompts is never read, recolored, stored or logged by
  this feature. Only the prompt a program printed is looked at, never the answer,
  and the icon is drawn over an empty cell without changing the terminal's text,
  so copying, searching and scrollback are unchanged.
- Add `presentation.structure.icons` (default `true`) to turn the icon off. See
  [Readable output](docs/user-guide/readable-output.md).
- JSON, YAML, TOML and INI output is easier to scan. Quoted keys such as
  `"name":` take the label color while their values keep their own, `true`,
  `false` and `null` have their own look where a value goes, and `key = value`
  pairs get a label and a quiet `=`. Quoted words in ordinary sentences, such as
  `cat: '/etc/x': Permission denied`, are not mistaken for keys. See
  [Readable output](docs/user-guide/readable-output.md).
- Tables that right-align their numbers (`df -h`, `lsblk`, `netstat -tulpn`) have
  heading-colored column titles. The usage column of `df` turns amber from 75%
  and red from 90%, and `netstat` colors its connection states. See
  [Readable output](docs/user-guide/readable-output.md).
- Compiler and linter messages are easier to scan. Locations such as
  `main.c:12:5:`, `Widget.java:30:` and `src/app.ts(12,5):` get the path colors with
  the line and column as numbers, `error` and `warning` are colored even without a
  colon (`error TS2322:`), message codes (`TS2322`, `C0114`, `F401`) are picked
  out, linter rows in columns (`12:5  error  message  rule`) quiet the position and
  the rule, and the carets under a source excerpt take the color of the message
  above them with a blue underline for related code. See
  [Readable output](docs/user-guide/readable-output.md).
- A colon-joined list of rooted paths (`PATH=/usr/local/bin:/usr/bin:/bin`, a
  volume mapping `-v /host/data:/data`) reads as one path value.
- HTTP and network output is easier to scan. A status line or an access log colors
  the code by its class (`200` green, `301` blue, `404` amber, `503` red), a request
  line marks its method, `HTTP/2` reads as a protocol version instead of a path,
  `ping` colors its timings and `0% packet loss` by health, and a socket table
  (`ss`, `netstat`) colors `ESTAB`, `LISTEN`, `TIME-WAIT` and `CLOSE-WAIT`. See
  [Readable output](docs/user-guide/readable-output.md).
- Infrastructure plans are easier to read. The comment above each resource
  colors what will happen (`will be created` green, `will be updated in-place`
  amber, `will be destroyed` and `must be replaced` red), the `+`, `~`, `-` and
  `-/+` symbols inside a plan take the same colors, `(known after apply)` is quiet,
  the summary colors each count (`Plan: 2 to add, 1 to change, 2 to destroy.`,
  `Resources: 2 added, 1 changed`), and apply progress names the phase
  (`Creating...`) and marks `Creation complete after 12s` as done. See
  [Readable output](docs/user-guide/readable-output.md).
- Questions and menus a program asks are now easy to spot, not only password
  prompts. Confirmation groups such as `[y/d/N]` and `[y,n,q,/,?]`, requests
  (`Enter a value (default: 8080):`, `Select an option [1-4]:`,
  `Type 'yes' to confirm:`), key presses (`Press any key to continue`),
  questions that ask whether to go on, `? question (hint)` entries, checkboxes
  and radio markers, and the highlighted entry of a selection menu get colors
  that follow your theme, with hints kept quiet.
- It goes by wording and shape, never by command, leaves ordinary sentences and
  quoted replies alone, and never styles what you type. See
  [Readable output](docs/user-guide/readable-output.md).
- `ls -l` and `tree` output is easier to scan. Permission strings are quiet,
  directories are bold and colored, executables are green and links are purple
  with their target as a path. A file name is never colored as a number or a
  version, and `tree` connectors are quiet with directories picked out. See
  [Readable output](docs/user-guide/readable-output.md).
- Progress and long-running output is easier to follow. Bars such as
  `[=====>    ] 45%`, `45%|████▌     |` and `████░░░░ 60%` are colored where
  filled and quiet where empty; spinner glyphs and the action word after them
  (`⠋ Installing dependencies...`) are picked out, as are step prefixes
  (`[1/4] Resolving...`, `Step 3/9`, `#5 CACHED`).
- Rates (`3.2MB/s`, `38.2it/s`), `12.3MB/45.6MB` and `00:12<00:14` are shown as
  values instead of file paths, and completion words (`Done in 3.4s.`,
  `Pull complete`) turn green. It goes by the shape of the output, never by
  command, and plain sentences are left alone. See
  [Readable output](docs/user-guide/readable-output.md).
- SQL, Markdown and box-drawing tables are easier to read. Column titles of a
  `psql`, MySQL, SQLite, Markdown or box-drawing table are headings, the borders
  and the `|` or `│` between cells are quiet, `NULL` is quiet, and the keys of
  expanded `psql` output are labels under their `-[ RECORD 1 ]` line. See
  [Readable output](docs/user-guide/readable-output.md).
- Ordinary command output is now easier to scan. Automexia recognizes the
  *shape* of output, not the command, and colors headings, `Label: value`
  facts, lists of names, leading action words, the thing beside its version,
  sizes, durations, counts, percentages, versions, paths with `file:line:col`,
  URLs, addresses, timestamps, status words and symbols, unified diffs,
  compiler diagnostics and confirmation prompts, with bold headings and
  statuses and dimmed zeroes. It works the same for `apt`, `git`, `docker`,
  `cargo`, `npm`, `pip`, build logs and tools Automexia has never seen.
- Nothing about the text changes: selecting, copying, searching, scrollback and
  piped output still see exactly what the program printed. A program's own
  colors, selection and search highlights keep priority, and full-screen
  programs, mouse-capturing programs, prompts and typed input are never touched.
- Add `presentation.output-structure` and `[presentation.structure]`
  (`headings`, `values`, `status`, `diffs`, `emphasis`, `dim-zero`) to turn the
  feature or any group off. `output-highlighting = false` also turns it off. See
  [Readable output](docs/user-guide/readable-output.md).
- Tables are easier to scan. Column titles over aligned rows (`NAME   READY
  STATUS`, `CONTAINER ID   IMAGE`, titles with a dashed underline) are picked out,
  and a cell that opens with a state word is colored by what it says: `Running`,
  `Up` and `Completed` green, `Pending` and `Terminating` amber, `CrashLoopBackOff`,
  `Failed` and `Exited` red. Words are colored only inside a table, so ordinary
  sentences are left alone. See
  [Readable output](docs/user-guide/readable-output.md).
- Test and build results are easier to read. A count beside a result word
  (`5 passed`, `1 failed`, `2 warnings`, `0 Error(s)`) takes the color of what it
  counts, with zero counts dimmed, whatever tool printed it. Counted labels
  (`Failures: 1`, `errors=2`), summary banners such as `=== 1 failed, 10 passed
  in 0.5s ===`, progress runs like `..F.s...x` (one color per outcome), test rows
  ending in `... ok`, TAP `ok 3 - adds` and `not ok`, `--- PASS:` markers,
  `test result: ok.`, and capital words such as `SKIPPED`, `XFAIL`, `SUCCESSFUL`
  and `FAILURE` are picked out. Ordinary sentences are left alone. See
  [Readable output](docs/user-guide/readable-output.md).
- Stack traces are easier to scan. Frames such as `File "app.py", line 12, in
  main`, `at handler (/srv/app/index.js:14:22)` and `at pkg.Class.method
  (Main.java:42)` keep their marker quiet and show the function name, file and
  line in their own colors, whatever language printed them.
- Error types that open a report (`ValueError:`, `java.io.IOException:`,
  `AssertionError:`) are red instead of a muted label, warning types are amber,
  non-zero exit codes (`exit status 2`, `exited with code 127`) are red and zero
  is green, and rows such as `Segmentation fault (core dumped)`, `Killed`, a
  make failure (`*** … Error 2`) and a Rust `panicked at` are picked out.
  Ordinary sentences are left alone. See
  [Readable output](docs/user-guide/readable-output.md).
- Version-control output is easier to read. Changed-file lists color each
  label by what happened (`modified:` amber, `new file:` green, `deleted:`, merge
  conflicts and `CONFLICT` red, `renamed:` blue) with the files as paths, short
  status codes (` M path`, `?? path`) color each letter, push and fetch rows mark
  `[rejected]` and `[new branch]`, commit ranges such as `1a2b3c4..5d6e7f8` read as
  identifiers, and diffstat bars and summaries show additions in green and
  deletions in red. See [Readable output](docs/user-guide/readable-output.md).
- The troubleshooting guide now covers an unknown terminal type reported inside
  a container shell, under another account, or by a tool other than `ssh`: a
  one-command fix with `env TERM=xterm-256color`, the per-user terminfo caveat
  for other accounts, and an optional `env-vars = ["TERM=xterm-256color"]`
  setting that makes every pane advertise a portable terminal type. The shell
  integration guide now says how to set `AUTOMEXIA_SSH` and
  `AUTOMEXIA_SSH_TERMINFO` for every pane without editing a shell profile.
- A typed Quick Action can now name the columns of a table whose rows it applies
  to (`table_row`, with `bindings` and optional `requires`), and take its values
  from a row's cells. Cells are quoted for the shell like any typed value, and
  such an action can only insert or copy, never run. This adds the format,
  validation and matching; offering these actions from the table viewer follows.
  Documents without the section are unchanged, and older builds reject one that
  has it, so export and remove the section before a downgrade.
- # Choose what to make, and make commands that ask for values

  **New Quick Action** now asks what you want to make: one command, a command
  with blanks, several steps, or a ready-made starter. A command with blanks is
  written the way you type it, for example `git switch {branch}`; Automexia asks
  for each value when you use it, quotes the value for your shell and shows the
  exact command first. It works in every shell by default. Pipes, quotes and
  `$` are explained and refused instead of quietly doing nothing, and a command
  that cannot be understood keeps what you typed so you can fix it in place.
  Editing a command keeps the questions you wrote for blanks that remain.
  `Ctrl/Cmd+Shift+N` still starts a workflow directly.
- Add a real Quick Actions manager. **Manage saved actions** now opens a list that
  says how much is saved, is sorted the same way every time (your actions, then
  imported ones and starters, each by name), can be filtered to your actions,
  starters, turned-off actions, or actions for other shells, and opens one page per
  action with its whole command, risk, shells, source, and why it is missing from
  the terminal you are in. From that page an action can be edited, turned on or
  off at once, duplicated, or deleted after a confirmation that starts on the safe
  choice.
- Add **Change many at once…** to turn every action in a filter on or off, or delete
  them all after the names are listed, and an **Undo** row that takes the last
  change back exactly. Every change is one all-or-nothing, revision-checked save,
  so a change made from an out-of-date view is refused instead of overwriting
  another window.
- # Preview a Quick Action before saving it

  The Quick Action editor has a **Preview** row. It says whether the draft can be
  saved and, if not, the first thing to fix in the same words **Save** uses. It
  shows the exact command your shell would receive: single commands as written,
  and commands with blanks with example values, quoted for the shell in use. Type
  another value with **Try a value for {name}** to see how it is quoted, including
  a plain explanation when a value cannot be used safely in that shell. A
  workflow previews its steps in order. Nothing is run, saved or sent to the
  terminal, and the preview does not look for the program on the machine.
- Add **Fill from a table** to the Quick Action editor so a command with blanks can
  be filled from a row picked in a table without writing a `table_row` section by
  hand. The empty table list now explains this in plain words.
- # Import and export Quick Actions from the app

  **Import and export** in the Quick Actions list moves your own actions to another
  computer or keeps a backup, without the command line. **Export my actions** asks
  where to save a new file (it suggests one in the terminal's local folder and never
  overwrites) and reports what it left out: built-in and session actions, and actions
  tied to a folder on this computer. **Import actions from a file** shows what is in
  the file and how many actions already exist before anything changes, then imports
  them, or replaces the existing ones only when you choose **Replace and import**. A
  changed, oversized, non-text, linked or malformed file is refused with a one-line
  reason, and an import is refused if your actions changed after the preview. Imported
  actions are saved, never run. The file work runs on the Quick Actions worker, not on
  a terminal thread. `automexia actions import` and `export` are unchanged.
- # Browse and add ready-made Quick Actions in the app

  **Browse starter actions** in the Quick Actions list opens the reviewed built-in
  packs (Git, Docker, Kubernetes, Helm, OpenShift, Terraform, OpenTofu, AWS, Azure,
  Google Cloud and OpenSSH) inside the app. Open a tool and an action to read the
  exact command, the values it asks for and its risk, then **Add to my Quick
  Actions** saves a copy through the same validated, revision-checked save as the
  editor. Adding never runs the command and does not probe for the tool, so it works
  on a machine without it. An action you already added is marked **Added** and
  cannot be added twice. This was previously only available through
  `automexia packs enable`, which remains.
- Double-click command-palette shortcut badges or press F2 on a selected command
  to record a new binding, review conflicts, save, cancel or reset to config.
- Persist single-chord UI overrides with existing private settings, live binding
  updates, write acknowledgements and explicit session-only error feedback.

### Fixed

- Keep palette IME, dropped files and paste out of terminal input; preserve
  query/selection and cancel stale queued edits after binding changes.
- Retain failed settings-write state after reporting the error, preventing flush
  from treating an acknowledged failure as a successful save.

### Validation

- Added platform-table, profile/collision, gesture, repeat, reset/retry, layout,
  persistence, separate-process restart and correctness-checked benchmark coverage.
- Native desktop frames and screen-reader delivery remain separate external gates.
- Bash, Zsh and Fish panes now define an `ssh` function that runs the system
  OpenSSH through `automexia +ssh --integration terminal`. Typed `ssh` therefore
  starts with a portable `TERM` instead of `xterm-automexia` and offers
  `COLORTERM`, `TERM_PROGRAM` and `TERM_PROGRAM_VERSION` to the host. Arguments,
  streams and exit status are unchanged. The function falls back to plain
  `command ssh` when the session executable is unavailable, never replaces an
  `ssh` alias or function you defined, and is disabled with `AUTOMEXIA_SSH=0`.
- `automexia +ssh --terminfo[=BOOL]`, or `AUTOMEXIA_SSH_TERMINFO=1`, installs
  Automexia's terminal definition into the remote account's own `~/.terminfo`
  over one separate hardened SSH connection (no terminal, forwarding, local
  command or new multiplexing master; your `RemoteCommand` is cleared), so the
  host receives `xterm-automexia` instead of `xterm-256color`. It is off by
  default, works under any login shell (bash, zsh, fish, csh, nushell) because
  the remote work runs under `sh`, applies only to a plain interactive login,
  and never blocks the connection: any failure keeps `xterm-256color`. The typed
  `ssh` function in Bash, Zsh and Fish carries the variable.
- A bounded private record of the destinations checked, kept under the product
  `state` directory (installed hosts 30 days, hosts that cannot take it one day,
  at most 256 entries). Connection failures are not recorded.
- `automexia +ssh-cache` lists, queries, removes (`--remove`), prunes (`--prune`)
  and clears (`--clear`) that record without contacting any host.
- `automexia +ssh --integration terminal`: native SSH with terminal
  compatibility only, with no configuration probe, remote shell adapter or
  metadata scope, and it never refuses to connect.
- `automexia +ssh --forward-env[=BOOL]` offers `COLORTERM`, `TERM_PROGRAM` and
  `TERM_PROGRAM_VERSION` to the remote host with `SendEnv` and applies the
  `TERM` fallback. It is on by default, and off with `--integration off`.
- Copy a table as TSV, CSV, Markdown or JSON. In the focused table viewer press
  **F** (or click **Format**) to choose how **Copy all** writes the table, then
  copy as usual. Plain text, the terminal's own rows, stays the default and is
  chosen again each time the viewer opens. Every format uses the exact text of
  each cell with only the column padding trimmed; borders and rule rows are
  left out, empty cells stay empty, and nothing is typed or reordered. The
  column formats need a recognized header, so output without one still copies
  as plain text. Markdown escapes the characters it would interpret, so `<none>`
  stays visible; JSON is an array of objects keyed by the header, with string
  values.
- The viewer's screen-reader summary now names the copy format and the **F** key
  when more than plain text is available.
- Explore a table in the focused table viewer. A row and cell cursor follows the
  arrow keys, **/** filters the rows as you type (every word must match, a leading
  `!` shows the rows that do not), **S** or a click on a header sorts by that
  column, **Space** marks rows, **A** marks every shown row and **R** resets the
  view. Sorting looks at the values in a column, not its name: numbers, sizes,
  percentages, durations and ratios compare by value, text compares in natural
  order, and empty cells sort last. The printed order and the original text are
  never changed.
- Copy exactly what you need from the viewer: **Y** copies a cell, **Shift+Y** the
  marked rows or the row under the cursor, **C** a column, and **Copy** or
  **Ctrl+C** the whole table in the chosen format, limited to the marked rows, or
  to the rows shown while a sort or filter is active. The Copy button names which
  (**Copy all**, **Copy shown** or **Copy marked**), and a short message confirms
  a copy only after the clipboard accepted it.
- **I** inserts the cell under the cursor, or the marked rows' cells, at the
  prompt for you to read and edit. It uses the same one-line insertion as Quick
  Actions and never presses Enter.
- In the viewer, the arrow keys now move the cursor and **Shift+arrows**, the
  wheel and the scrollbar pan the view. A table without a recognized header keeps
  Left and Right panning and offers row actions only. **Tab** now visits the rows
  as well as Back and Copy, and **Space** marks a row while the rows have focus.
- The viewer's screen-reader summary now names the cursor position, the cell, the
  sort, the filter and the marks.
- Add **Long values** and **Value colors** to Customizations → Inline tables, so
  the compact table layout and per-value colors can be changed without editing
  the configuration file. Choices follow the usual inherit, reset and preview
  rules; the configuration keys `overflow` and `semantic-colors` still apply when
  nothing is chosen in Settings.
- In the focused table viewer, **Enter** (or the **Row actions** button on a wide
  window) lists the Quick Actions you wrote for the table's columns, for the row
  under the cursor. Choosing one fills its values from the row's cells, asks for
  any the row did not supply, and opens the usual review, where **Insert without
  Enter** or **Copy** is still your decision. Each cell is quoted for the shell,
  nothing runs, and an action list opened this way belongs to the pane the table
  came from. Without a header the viewer says why there is nothing to offer, and
  with no matching action the list says how to add one.
- The explorer's "empty cell" markers and a row action's "no value" markers are
  now one list.
- Add an **Automexia** profile to the VS Code Terminal panel on Windows,
  macOS, Linux, and WSL. The profile uses the window's default shell and its
  startup arguments.
- Use normal shell command lookup for `amx` and `automexia`. Configure a
  machine-specific binary directory for a CLI installation outside `PATH`.
- Add a docked Automexia preview with native shell sessions through a matching
  `automexia-vscode-host` companion. Open it with
  **Automexia: Open Docked View**.
- Add an information bar and dynamic tags to each docked terminal pane with
  the updated companion. The bar shows the shell's working directory when
  reported, its launch directory otherwise, and tags for the shell context
  and Git state from repositories known to VS Code.
- Show the docked shell's exit status when available and preserve its final
  output so startup failures can be diagnosed in the pane.
- Fix Windows PowerShell 5.1 startup in the docked view when its executable
  has an equivalent standard Windows path.
- Include the shared desktop information-bar presets in the docked panel.
- Browse saved Quick Actions and Workspaces through Automexia's existing CLI
  catalogs from the VS Code Command Palette or docked panel.
- Open the existing Automexia desktop app from VS Code in a separate window.
- Retry context updates when the webview temporarily rejects delivery.
- Assemble platform VSIXs with the native companion and desktop runtime.
  Select the bundled tools automatically in the absence of user overrides.
- Simplify the docked tabs, toolbar, and pane headers. Keep the working
  directory beside the compact tags when a pane has room.
- Add an isolated diagnostic for the published Windows alpha's shell integration
  and customization settings, using fresh hosted runners and verified package bytes.
- Restore saved windows, tabs and splits into fresh terminals after an explicit startup choice, with private topology-only checkpoints and profile exclusions.
- Keep SSH recovery disconnected and preserve normal OpenSSH authentication and host-key ownership.
- Windows WSL profiles offer **Check WSL setup** to report shell integration
  and file icon prerequisites. Supported Ubuntu and Debian setups can open APT
  to install `eza` after the user confirms the selected distribution.
- **Install Bash integration** sets up the bundled prompt and command-color
  hooks for the selected WSL distro's default non-root Bash user. Open a new
  Bash session when the popup reports that setup succeeded.
- Opening an ordinary WSL profile in the current window or typing `wsl` at an
  integrated Windows shell can surface the prerequisite warning as a themed
  Automexia popup. Cancel keeps the WSL session open. The `eza` installation
  uses a separate tab.
- The PowerShell popup follows the accepted command, including fast input
  where Enter arrives before the terminal paints the draft.
- Background WSL checks keep their console hidden so Windows Terminal does
  not open a separate tab for the distribution inventory or setup probe.
- Interactive Bash and Zsh sessions in WSL warn once when enhanced listings
  are enabled and `eza` is missing. The installed-hook regression covers normal
  WSL startup, prompt tags, command colors, and file icons.

### Changed

- ### Performance

  - Agent hooks no longer wait on a fixed 100 ms board pace. The board looks at
    the spool every 5 ms while requests are flowing and every 50 ms after two
    quiet seconds, and a hook looks for its answer after 1 ms and then at a
    quarter of the time it has waited. On the new round-trip benchmark a gated
    tool call inside a burst dropped from about 101 ms to about 6 ms, and a
    call after a quiet period from about 66 ms to about 30 ms. An idle board
    wakes 20 times a second instead of 10; each wake lists one empty
    directory.
  - On Windows the `amx` console launcher now answers `agent hook` itself
    instead of starting the desktop executable for every tool call.
- ### Performance

  - Starting the agent board no longer re-reads the whole audit log. A stopped
    board saves a small checkpoint beside the log, and the next start verifies
    only what was added since then and the last 256 KiB before it, falling
    back to the full verification whenever the checkpoint is missing,
    outdated or unusable. Opening a 10,000 record log dropped from about
    24 ms to about 1.2 ms and an 80,000 record log from about 215 ms to about
    1.2 ms. `automexia agent audit verify` still reads every record.
  - Verifying the log, including `agent audit verify`, `agent doctor` and
    verified exports, is about 1.8 times faster because each record is no
    longer cloned and each digest byte is no longer formatted separately.
- Rebalance the default terminal, prompt-tag, result, title, and local-tab type
  scale for denser multi-pane workspaces while preserving readable floors,
  accessible pointer targets, high-contrast semantic colors, and per-pane zoom.
- ### Performance

  - A new Bash shell on Linux no longer starts `sh`, `dd` and `awk`, or any
    subshell, to publish the system identity and attach its prompt hooks. The
    identity is read from `os-release` inside the shell with the same rules as
    before (64 KiB and 2048 lines at most, only the name, version and id
    fields, never executed), and a file the shell cannot read that way is still
    handed to the helper. Sourcing the integration in a fresh Bash dropped from
    about 10.2 ms to 6.6 ms on a four-core Linux container; each avoided program
    start costs more under WSL. Zsh and Fish still use the helper.
- ### Performance and reliability

  - Remove repeated regular-expression compilation and temporary buffers from
    terminal palette conversion. Default colours and borrowed colour helpers
    allocate no heap buffers and preserve exact colour values.
  - Reject malformed Unicode colour digits without panicking; retain bounded
    input inspection, numerical/serde regressions and setup benchmarks.
- ### Performance

  - Score Quick Action searches without allocating byte-offset/character tables.
    Preserve Unicode lowercase behavior, exact ranking, scope filters and result
    limits; add independent score, allocation-ceiling and benchmark regressions.
- Bound the summarized all-feature workspace test to 30 minutes and 16 MiB of
  captured stdout, with complete Unix process-group or Windows Job Object
  termination on timeout and overflow.
- Added real child-process tests plus policy mutations for success, deadline,
  output overflow, bounded diagnostic retention, zero bounds, cleanup ownership
  and contract relaxation.
- Recorded the intermittent protected-push stall without attributing it to a
  product test that did not reproduce in sequential or repeated parallel runs.
- Rebuilt the project README around the Automexia logo, current product
  capabilities, quick-start commands, platform status, security boundaries,
  release status, and clear links to deeper documentation.
- Replaced the ungrouped custom minimize, maximize, and close glyphs with a
  compact Automexia liquid-glass capsule using cyan, purple, and coral accents.
- Added distinct rest, hover, held, active-window, and inactive-window states
  while preserving full right-edge caption hit targets.
- Made the maximize glyph switch to restore from the native window state.
- Changed custom caption actions to activate only when released over the same
  control, with drag-away, focus-loss, and live-configuration cancellation.

### Fixed

- Prevented a pressed custom caption action from leaking into terminal input.
- ### Performance

  - The terminal lock is held for less time while a workspace checkpoint
    captures a pane's history. The capture used to write into fresh memory, so
    the operating system mapped and zeroed each page of the buffer while the
    lock was held, which made the first capture after a quiet period the
    slowest. The checkpoint now sizes the capture under a brief lock, prepares
    the buffer with the lock released, and takes the lock again only to copy.
    For a full 10,000-line pane the first capture under the lock dropped from
    about 3.2 ms to 1.2 ms on a hosted Linux runner, from 2.6 ms to 1.4 ms on
    Windows and from 1.4 ms to 0.8 ms on macOS. The saved history is
    unchanged, and a checkpoint that cannot get the lock within its 100 ms
    allowance still skips the cycle.
- # Refine terminal chrome and table edges

  Keep the existing dark layout with more balanced tab/control spacing, softly
  rounded glass-like surfaces and restrained upper highlights. Footer spacing and
  separators are quieter, and default table rules use neutral blue-grey. Explicit
  user colors, opacity, tag shapes and terminal text are preserved. The finish
  uses existing bounded CPU/GPU primitives with no blur pass or animation.

  Native checks use the undecorated Kubernetes namespace, wait for command
  completion before checking pane isolation, and compare fully contained image
  pixels at fractional positions without relaxing rendering tolerances.
- ---
  category: Changed
  summary: Reduced local and hosted build critical paths while preserving cold release packages and every quality gate.
  ---

  Contributor readiness no longer repeats an all-target/all-feature Cargo check
  immediately before warning-denied Clippy compiles the same graph. GitHub quality
  jobs use a reviewed, versioned compiler cache and share their lockfile-bound
  Cargo source cache with native package jobs. Native x64 and Arm64 release
  packages remain cache-free exact-source builds, now run beside quality and join
  it before rehearsal or publication. Architecture-matched nFPM archives are
  checksum verified instead of compiled from source on every runner.
- Improved `amx` and `automexia` help alignment and wrapping in narrow terminal panes without changing command parsing. Added explicit `about` and `logo` commands for the static ASCII artwork, with compact interactive fallbacks and plain redirected output.
- Place completed-command exit state and duration on the following prompt's
  reserved context row and add a restrained semantic divider there, separating
  command output from the next editable prompt without adding terminal rows,
  output bytes, or another persistent UI surface.
- # Command completion datetime

  - Capture one validated terminal-owned local completion datetime for every
    accepted desktop OSC 133 completion, including boundary-only stock CMD.
  - Carry the Unix-millisecond identity and local calendar fields through prompt
    repaint, row reuse, reflow, viewport overflow, source eviction and the
    following-prompt result boundary without storing command or output text.
  - Show `YYYY-MM-DD HH:MM:SS` beside status and duration when space permits;
    drop duration first, then use `MM-DD HH:MM` before the existing status-only
    fallback. Missing or invalid clock state never fabricates a timestamp.
  - Extend deterministic renderer, real shell lifecycle, native Windows WGPU/CPU,
    assurance-checker and manual matrices with timestamp identity, clipping,
    responsive, timezone, no-PTY and no-history-mutation requirements.
- ---
  kind: Fixed
  audience: users
  ---

  # Keep command completion badges separate after resize

  - Normalize command-result projections in the core renderer so one stable
    result identity and one display row produce at most one badge.
  - Prefer the preceding command's truthful output boundary when the same prompt
    row also owns a newer completed command, preventing datetime and duration
    labels from being drawn over each other.
  - Add a raw OSC 133 regression that alternates narrow/wide reflow and navigates
    backward and forward through several commands, plus randomized ordering and
    duplicate-metadata coverage.
  - Extend the native Windows test snapshot to expose every command badge draw
    rectangle and reject duplicate identities or intersecting labels after
    resize, navigation, and size restoration.
  - Reserve one shared prompt-row region for completion labels, expose optional
    prompt-context rectangles, and reject cross-owner intersections. Controlled
    frames now freeze duration as well as datetime for exact pixel comparison.
  - Add a combined 256-command reflow, navigation, and visible-snapshot
    benchmark, and reinforce the repository assurance policy and contributor
    workflow for row-anchored terminal chrome.
  - Publish native state checkpoints only after their matching frame presents,
    and require retained Windows captures to hold foreground focus, reject native
    dialog occlusion, cover the complete opaque client area, hold deterministic
    unsent editor input, and stabilize across two exact full-frame pixel digests.
  - Include the physical framebuffer extent in CPU frame identity and cache a
    frame only after successful presentation, so content-preserving resizes paint
    every newly exposed row instead of waiting for later terminal input.
  - Put ordinary Windows ConPTY sessions in kill-on-close Job Objects and
    broadcast idempotent shutdown to every pane, tab, parked topology, and window
    before joins. Native stress now verifies exact temporary-fixture descendants
    exit within a six-second many-session ceiling.
  - Restore the canonical Ghostty G0/G5/G6 status anchors and mutation-protect
    them so the complete architecture self-check remains deterministic.
  - Restore the capability-free Connection Hub F2/D5.0 documentation anchor and
    mutation-protect it after the complete QA profile exposed the omission.

  Native Linux/macOS frames, assistive-technology sessions, and independently
  reviewed release goldens remain external release evidence.
- ---
  kind: Changed
  area: UI
  audience: User
  ---

  # Make completed command output easier to distinguish

  Completed output now receives a visible but restrained success/error-tinted
  surface, an adaptive 6-10 pixel visual breathing gutter, an end rule, and a
  known-status icon plus duration. The semantic owner applies the same treatment
  to every proven result, including listing and non-listing commands, success and
  error exits, pipelines, native programs, single- and multiline output,
  and deeply wrapped managed input. A newly completed live result lightens once,
  holds for the first third of its 540 millisecond cycle, then eases out without
  repeating, moving content, or restarting in scrollback.

  A follow-up validation incident fixed PowerShell failures that could inherit a
  stale successful native-process code. PowerShell result styling now uses its
  completed pipeline state, preserves exact native exit values, and leaves user-
  owned `LASTEXITCODE` unchanged. The VT now clears stale prompt/result identity
  when unrelated output or partial erases reuse a terminal row, while an active
  identified prompt repaint claims the row for its current generation. This
  prevents an old surface from being selected beneath formatter, full-screen, or
  other row-rewriting output.
  An identified but blank prompt marker also no longer proves a command row;
  output bounds require owned continuation metadata or visible single-row prompt
  content, so an unowned following row cannot be highlighted.


  Native Windows regression coverage exercises eight PowerShell command shapes,
  including exact `ls -ll`, pipeline, stderr exit `7`, and silent completion;
  checks interactive CMD neutral grouping; checks real output-glyph pixels; and
  directly compares blank surface pixels with the neighboring background on both
  WGPU and the CPU fallback. A real Automexia/ConPTY/WSL/Bash matrix covers stdout,
  multiline, stderr failure, and silent success. Parser benchmarks measure both
  verified-status and boundary-only lifecycles.

  The treatment is renderer-only. It does not insert terminal rows, write PTY
  input, or change selection, copy, search, history, reflow, and shell ownership.
  Integrated PowerShell, Bash, Zsh, and Fish publish complete identified
  lifecycles. Integrated CMD closes each result at the next prompt and uses a
  neutral surface without inventing status or duration. Silent commands and
  unintegrated shells fail closed without painting guessed output.
- ---
  kind: Added
  area: UI
  audience: User
  ---

  # Customize command dates, times and results

  Command timestamps now offers date formats, 12/24-hour clocks, precision,
  weekday/time-zone labels, independent date/time/result positions, order and
  separators. Status, exit code and duration have independent visibility controls.
  Text size, bold, individual colors and label background opacity share the live
  preview and terminal implementation. Narrow command-information rows wrap while
  native terminal content, metadata and output/status highlighting stay unchanged.

  Version 8 preferences import version 7 only when both current snapshots are
  absent, preserving predecessor files for rollback. Reset and Restore saved keep
  the existing confirmation workflow.
- Reduce the default desktop title bar from 64 to 48 logical pixels and the
  default maximum tab width from 240 to 200 logical pixels, with proportionate
  compact and minimal viewport densities.
- Keep window and title-bar actions on accessible hit targets while reducing
  their visible plates, glyphs, typography, spacing, and secondary tab rail so
  the terminal gains working space without compromising pointer accuracy.
- Present per-command OS, Git, container, cloud, environment, and user context
  as compact role-tinted tags with typography below the default path/command
  size, adaptive prompt-row geometry, and accessible contrast on custom themes.
- Reduced the comfortable top shelf from 48 to 42 logical pixels and its total
  terminal-grid reservation from 56 to 46 pixels, with matching compact and
  minimal reservations.
- Tightened the application mark, tab padding, action spacing, typography, and
  default maximum tab width so the chrome uses less horizontal and vertical
  space while keeping profile labels readable.
- Reduced caption cards to 30 logical pixels while preserving separate
  40-pixel interaction targets, native window behavior, DPI invariance, and
  same-control release cancellation.

### Accessibility

- Kept new-tab, command-center, and caption targets at 40 logical pixels across
  every density; exact geometry tests prevent visual compactness from shrinking
  the pointer contract.

### Testing

- Added chrome-specific density-boundary, independent hit/draw/no-PTY-input,
  full-shelf pixel, native-renderer, resource, cleanup, and external-evidence
  requirements to the canonical feature reinforcement contract.
- Added mutation coverage that rejects removal of the exact compact geometry,
  target-size, backend, and default-tab-cap scenarios.
- Connection Hub: show saved profiles alongside SSH inventory and preserve them
  through refreshes and metadata edits. Add visual saved-SSH-profile editing and
  external-agent source binding, with keyboard and mouse support. Add external SSH-agent
  source settings with confirmation before removal, private transactional storage,
  schema-1/2 migration previews and source-free redacted exports. Managed launch
  and cloud authentication retain their existing security activation gates.
- Turn pane and all-visible-pane terminal search into one continuous session:
  the scope shortcuts now switch in place while preserving the query and focus,
  and repeating the active scope shortcut simply refocuses the query.
- Make `PANE` and `ALL PANES` clickable and keyboard-operable, add a bounded
  visible-match status, keep the surface responsive and clear of window
  controls, and publish privacy-safe renderer-neutral scope announcements.
- # Contextual customization controls

  - Hide controls that cannot affect a disabled or hidden option, including date/time
    formatting, table borders and banding, output styles, tag sources, bold font
    weight and extension options. Preserve saved values and their sources.
  - Keep enabling controls and independent command-result options available. Remove
    hidden controls from search, focus, accessibility and preview editing; cancel
    unfinished editors when their control disappears.
  - Add catalog/view regressions, repeated native Windows interactions and separate
    projection and refresh/layout/paint benchmarks. No preference migration is needed.
- # Development cache lifecycle

  - Share pinned assurance tools through an integrity-checked,
    content-addressed cache while keeping mutable Cargo targets isolated.
  - Add bounded cache inventory and dry-run-first cleanup with leases, process
    ownership, grace periods, and explicit scopes.
  - Reclaim disposable verification and QA benchmark compilation artifacts and
    reduce normal debug-information storage without changing release profiles.
  - Keep GitHub's free hosted CI automatic and make the local pre-push hook a
    documented, non-blocking placeholder until maintainers deliberately re-enable
    it.
  - Repair source-owned Connection Hub documentation anchors and keep the
    packaging evidence ledger within its enforced ownership ceiling after the
    full mutation suite exposed the drift.
- Reconciled canonical documentation with an audited internal research snapshot.
- Separated current release closure from later feature activation, clarified
  accepted versus proposed ADR ownership, and added automated documentation-
  authority validation.
- Clarified canonical owners versus reader-facing summaries, repaired stale
  paths, status labels, and hierarchy, and preserved historical inputs outside
  public product instructions.
- Added repository-wide UTF-8/LF/final-newline/fence checks and expanded
  source-to-documentation coverage to top-level CLI flags and subcommands.
- Documentation: establish a website-ready documentation home, getting-started
  tutorial, feature/platform catalogs, complete CLI, keyboard, configuration,
  shell-integration and troubleshooting references, ADR index, authoring policy,
  and machine-enforced guide/reference/explanation ownership for every feature.
- # Verify the actual GitHub draft lifecycle

  - Resolve newly uploaded Linux drafts by numeric release ID, bound to the
    creation URL, instead of querying a tag that does not exist yet.
  - Verify temporary draft and asset locators without allowing them in the final
    immutable, version-pinned release. Publish the exact verified numeric ID.
  - Add real-draft regression, strict identity/URL, CLI no-write and workflow
    mutation coverage. Preserve signed bundle, governance and attestation gates.
  - Record the observed failed draft, real least-privilege validation and remaining
    publication gate; distinguish Linux Early Access from stable platform trust.
- # Customization reset stays editable

  Reset all and feature resets now save a clean starting point. Themes, fonts,
  colors, interface controls, shortcuts and extension choices remain editable and
  saveable immediately afterward. Restore saved is an optional undo of the latest
  reset during the same app session. Save failures remain visible, and retrying a
  core setting also completes a previously failed package-settings write.
- ### Performance

  - A new Fish shell on Linux no longer starts `sh`, `dd`, `awk` or three
    `uname` processes to publish the system identity and find its config
    directory. The kernel name comes from `/proc/sys/kernel/ostype` where the
    system has it, and the identity is read from `os-release` inside the shell
    for ordinary files (printable ASCII lines within 60,000 bytes and 2,000
    lines, with the same rules as before and never executed). A file with any
    other byte, a NUL byte or a long file is still read by the helper, and
    systems without `/proc` still start `uname` once. Sourcing the integration
    in a fresh Fish dropped from about 35 ms to 30 ms on a four-core Linux
    container; each avoided program start costs more under WSL.
- ### Performance

  - A new Fish shell reaches its first prompt sooner, and each prompt does less
    work. The integration's base64 encoder, which Fish used for the identity
    frames, now encodes a value with one `printf` and one command substitution
    instead of two substitutions per byte, the `os-release` parser answers the
    common quoted shape with one match and reads only the name, version and id
    lines it needs, and the prompt hook skips selector hints that are empty.
    Sourcing the integration in `fish --no-config` dropped from about 21.7 ms to
    about 8.8 ms on a four-core Linux container, from 14.8 ms to 6.6 ms on a
    hosted Linux runner and from 29.8 ms to 16.0 ms on a hosted macOS runner, and
    the per-prompt hook from 3.1 ms to 0.9 ms. The published values are
    unchanged and still match RFC 4648 and the os-release helper.
- ---
  kind: Added
  area: UI
  audience: User
  ---

  # Customize fonts and terminal colors

  Replace the Font size customization page with Fonts: installed family, weights,
  bold/italic styles, spacing, ligatures, rendering options and terminal colors,
  with a live preview and saved preferences. Font loading runs in the background;
  failed or cancelled changes keep the current font active.

  Version 9 imports existing preferences without changing older rollback files.
- Fuzzing: bind config migration and semantic-label harnesses to their lightweight production crate owners so every nightly target compiles and runs under ASan without pulling in the GPU frontend.
- Restore Automexia's original platform shortcuts after user evaluation:
  `Ctrl+T`/`Ctrl+Shift+T` for window/pane tabs, `Ctrl+Shift+R/D` for fresh
  splits, and bare `Ctrl+R/D` for independent session clones.
- Preserve history-search and EOF access through explicit
  `Ctrl+Alt+R`/`Ctrl+Alt+D` PTY passthroughs, and keep user overrides
  authoritative.
- Move Ghostty compatibility back to a future explicit, versioned opt-in
  profile rather than making its partial mapping the implicit default.
- Add runtime configuration reload and cross-platform close-window actions,
  command-palette shortcut parity, classic mapping regression tests, and a
  documented compatibility roadmap.
- The third-party notices now include Ghostty's MIT license and list the
  shader, Nerd Font constraint and hint-matching code that was ported from
  Ghostty, so the notice travels with the source as the license requires.
- Added a version-pinned, D-drive local assurance profile for trusted pushes:
  workflow linting, dependency policy and vetting, introduced-commit/current-tree
  secret scanning with a separate fail-closed all-history audit, Rust SAST,
  real scanner canaries, and release-policy validation.
- Added a repository-owned release-manifest assurance path and documented the
  GitHub-Free private-repository capabilities that remain external gates.
- Group the command palette into six browsable categories while keeping global
  type-to-search, visible Back navigation and shared pointer/keyboard activation.
  Keep empty searches open and prevent held Enter from activating a command after
  a category transition. Use Alt+Shift+Plus/Minus for fresh Windows/Linux splits,
  Alt+Shift+R/D for clones, and Cmd+Alt+Shift+R/D for macOS clones. Preserve shell Ctrl+R/D,
  explicit user mappings and pinned compatibility profiles. Native visual,
  keyboard-layout and screen-reader release evidence remains separate.
- CI repair: align the macOS Objective-C and Linux Wayland dependency families, run native shell integration checks on Windows, force libFuzzer to the GNU host target, install nFPM through its Go module, and provision benchmark system libraries.
- ### Performance

  - Session recovery no longer captures, encodes, hashes or reloads checkpoint
    files for terminals that have not changed. Each terminal now exposes a
    content stamp that advances on every parsed output batch, resize, clear, screen
    switch and history restore; unchanged workspaces skip the save entirely, and
    an unchanged save no longer decrypts and parses the previous checkpoint.
    Add a seeded oracle that fails if archived content can change behind an equal
    stamp, an idle-checkpoint regression, and capture and checkpoint benchmarks.
- ### Performance

  - An idle window no longer repaints every two seconds. The title refresh tick
    now asks for a frame only when a tab title changed or something on screen
    depends on the clock (a progress bar that expires when its program goes
    quiet, the timed quit notice). A quiet window still repaints every tenth
    second as a safety net, so a time-driven surface is at most ten seconds late
    and never stuck, and titles, progress and the quit notice update as promptly
    as before. An idle hour requests 360 frames instead of 1,800.
- ---
  kind: Added
  area: UI
  audience: User
  ---

  # Customize inline table borders, colors and stripes

  Inline tables now offers solid, dashed, dotted, double or hidden borders,
  border thickness, independent frame/row/column/header separators, bold headers,
  and alternating rows, columns or checkerboard backgrounds. Header, body and
  alternate cells have independent text and background colors, with opacity for
  backgrounds and borders. The live sample and terminal share appearance logic;
  wrapped rows stay in the same stripe, while status colors, explicit terminal
  colors and selections retain priority. Appearance choices survive disabling the
  feature and are included in its existing reset and restore flow.

  User preference version 7 imports version 6 only when both current snapshots
  are absent. Older snapshots remain unchanged for rollback.
- ### Documentation

  - Add a landing-page-ready installation guide, extension guide, and FAQ, and
    connect them to the README, documentation home, getting-started tutorial, and
    task-based User Guide so new users can move from first visit to a working
    Automexia session without confusing planned features with current behavior.
- # Linux release verification guidance

  - Record the published immutable v0.4.0 Linux Early Access release, exact source
    and manifest identities, both native package lifecycles and independent
    anonymous download/signature/release/asset-attestation verification.
  - Update README, installation, platform and roadmap availability while keeping
    stable platform assurance and website deployment visibly separate.
  - Pin the intentionally public Linux verification key in the installation guide
    and explain signature, package checksum and GitHub release-attestation checks.
  - Keep Linux Early Access separate from stable multi-platform trust and the
    independently verified website-activation gate.
- Fixed hosted CI routing so Linux Early Access pull requests use their dedicated
  release lane instead of being rejected by the stable multi-platform
  `release/X.Y.Z` candidate validator. The policy checker and mutation suite now
  fail if the two branch namespaces overlap again.

  Hosted pull-request CI and a fresh native x64/Arm64 package rehearsal passed on
  the corrected exact commit; signing and publication remained deliberately
  disabled until the protected external release prerequisites exist.
- Restore session-local Bash, Zsh and Fish integration in native Linux terminals.
  Use ordinary interactive startup for an unset Linux shell configuration; explicit
  login-shell settings remain supported. Deliver validated startup arguments, profile
  environment and working directories to the PTY; preserve native panes when Linux runs inside WSL. Add native Linux
  CPU/Vulkan regression coverage for tags, tables, keyboard menus, scaling, resize
  and independent pane/tab creation.

  Extend the same session adapter to macOS while retaining native login startup.
  Preserve profile environment and CWD in optional fork mode; keep Bash command
  exit status across user prompt hooks. Add native Intel/ARM macOS shell and
  CPU/WGPU application scenarios, keyboard automation coverage and separately
  labelled diagnostic timings and renderer microbenchmarks.

  Make classic shortcut exports use the requested platform's existing definitions
  on every build host, including macOS window actions. Keep native dispatch and
  checked-in Windows shortcut fixtures unchanged.

  Keep Zsh's blank startup context on one row during narrowing. Preserve complete
  owned paths across a resize between CR and LF, and present retained Unix
  context without moving the native cursor or overriding manual scrollback.
  Exercise every startup fragment boundary, one-column layouts, explicit
  whitespace, native SSH output writers, and startup resize/snapshot benchmarks.

  Support macOS system Bash 3.2 syntax and command boundaries without replacing
  native editing or user DEBUG hooks. Cover login/non-login startup, tracing,
  empty Enter and reloading. Canonicalize native test directories on macOS and
  separate Linux native captures from the visual comparator's exclusive output.
- # Live terminal interface customization

  - Apply header, footer, pane and background edits immediately through the existing
    runtime settings publisher, including every window and pane. Color-only edits
    preserve terminal dimensions.
  - Add bounded header height with shared paint, pointer and content geometry;
    retain the footer height control and make it effective immediately.
  - Separate Header and Tabs controls with labeled dividers and accessible headings,
    preserving search and keyboard focus/reveal behavior.
  - Migrate private preferences from version 13 to 14 without rewriting older
    snapshots; omitted header height retains responsive sizing.
  - Extend interface, migration, DPI, keyboard, rendering and native Windows
    regressions, plus the appearance refresh benchmark. Fix the native-only test
    feature build's color-picker snapshot gate.
- Keep the live terminal visible around opaque customization panels, theme previews,
  menus and dialogs. Remove full-window covering and dimming layers while preserving
  modal input ownership. The focused table viewer now uses an inset panel. Add
  paint, native exterior-pixel, live-preview and repeated-use performance checks.
- Fixed the first Enter being ignored after returning from Customizations and
  other child menus. The opening menu retains Enter until its release before
  child input dispatch, so held keys cannot activate the new page. Focus loss
  clears stale ownership. Added native re-entry and held-key regressions for
  Customizations, Theme Gallery and Profiles, plus a release-order mutation guard.
- Add named terminal profiles with a visual editor, exact executable/argument launch,
  private TOML import/export, environment references, directory choices and scoped
  theme/tab presentation. Profile selection and saving do not execute commands;
  launch uses the existing session owner after validation.
- Add bounded, on-demand native accessibility projection through AccessKit for
  Windows UIA, macOS AX and Linux AT-SPI, retaining the existing keyboard owner
  and excluding covered or inactive terminal content.
- Preserve full combining and emoji sequences through shaping, correct stacked
  mark placement, document font fallback/color emoji policy, and bound transient
  IME composition across focus changes.
- Add native API fixtures and regression checks for semantic identities, modal
  privacy, Unicode ranges, native request validation, worker pressure and teardown.
  macOS API checks use a separate manual workflow on both runner architectures.
- Generate the existing 708 Unicode variation entries with the same PHF version
  used for lookup, retaining their exact data and no-std support.
- Keep incomplete control projection and assistive-technology, real OS IME and
  physical display certification explicit; native API checks do not certify them.
- ### Performance

  - `cargo dev` and `cargo automexia` now build dependencies and the
    engine crates (VT parser, renderer, backend, PTY) at `opt-level = 2` and
    the application crate at `opt-level = 1`. On the renderer's
    `responsive_fitting` benchmark, shaping and CPU rasterization dropped from
    about 344 us to about 60 us per iteration, against about 13 us in the
    release profile, so a launched development build no longer runs the text
    path about 27 times slower than the shipped build. The override applies to
    that one build only, so tests and CI gates keep their build times and
    cache keys. The first launch build is slower while dependencies compile;
    set `AUTOMEXIA_LAUNCH_OPT_LEVEL=0` to skip the optimization.
- # Owner-authorized Linux release

  - Apply the explicitly accepted solo-maintainer policy only to Linux Early
    Access: the pinned human owner may author and merge the release PR without a
    second-person approval. Validate original and rerun actors, merged-event
    state, source/base/head repository, branch and exact current-main identity.
  - Bound event bytes, depth and node count; reject malformed, duplicate,
    non-finite or type-confused data with redacted diagnostics.
  - Preserve credential-free manual rehearsal, full native package/quality gates,
    Minisign verification, scoped GitHub App authority, public-archive governance,
    immutable publication and every asset attestation check.
  - Add owner/event/CLI regression cases and workflow mutations for deleted,
    duplicated, reordered, ignored or substituted authorization. Keep the separate
    stable-release review contract unchanged. Real signed publication remains
    external evidence until the guarded workflow succeeds.
- Move local-tab rails from window-wide chrome into their owning panes, keeping
  sibling pane geometry independent and restoring the rail after tiny resizes.
- Use one DPI-safe pane content rectangle for PTY sizing, terminal rendering,
  image previews, scrollbars, cursor/IME placement, drawing, and pointer hits.
- Keep tab-title reads off the render critical path by falling back to cached
  route identity when a pane's active terminal lock is busy.
- Add deterministic property, HiDPI hit-target, and native resize-snapshot
  regressions for local-tab containment and one-tab restoration.
- Strengthen architecture verification to reject any return of a window-wide
  local-tab reservation or removed global workspace actions.
- Add non-wrapping geometric pane focus on `Alt`+Arrow
  (`Cmd`+`Alt`+Arrow on macOS), retain cyclic `F6` navigation
  (`Cmd`+`]`/`[` on macOS), and add
  wraparound pane-local tab navigation on `Alt`+`PageUp`/`PageDown`
  (`Cmd`+`Alt`+`[`/`]` on macOS). Keep `Ctrl`+`Tab` exclusively window-level
  and expose every navigation scope through the command palette.
- Font-size shortcuts now update every open pane and window, and Automexia
  restores the selected font size and light/dark appearance on the next launch.
  `Ctrl`/`Cmd`+`0` clears the saved font override and returns to the current
  `config.toml` size.

  The application stores only these runtime-editable values in a private,
  versioned, 16 KiB-bounded file below the product `state/` directory. Writes are
  coalesced on one background worker, locked across application instances,
  replaced through a same-directory staged file, and recover one previous valid
  snapshot. The store contains no terminal content, history, paths, credentials,
  provider state, or session topology, and never rewrites `config.toml`.
- Expand the cross-roadmap implementation audit with explicit context-freshness
  and v0.5 assurance-maturation assessments.
- Make repository validation and pull-request policy reject missing roadmap
  phases, phase statuses, canonical sources, audited baselines, or required
  quality-evidence dimensions.
- Plain filesystem paths, Kubernetes empty-result notices and clean shell-exit
  messages now use the configured Information highlight across shells, including
  WSL. Output customization labels and preview explain the broader coverage.
  Added parser/renderer and native shell regressions for custom palettes, wrapping,
  and editing or disabling colours on retained output. Explicit ANSI colours and
  independent Kubernetes status settings remain authoritative.
- ### Performance

  - A new PowerShell 7 session loads the shell integration about 20 to 30 ms
    sooner (about 300 ms to about 275 ms on hosted Windows runners) when no
    generated completion or persistent aliases exist, which is the common case.
    The integration no longer raises an exception for each generated completion
    directory that is missing, skips the per-file completion probes when there
    is no completion directory, compiles the persistent alias manifest checks
    only when an alias generation exists, reads the shell's own path with one
    system call, and skips the byte count and pattern match for empty location
    and selector hints. Windows PowerShell 5.1 loads in about the same time.
    Completion and aliases behave as before: a completion or alias directory
    that exists is checked exactly as it was, and an entry that is not a
    directory is still rejected.
  - `tools/ci/profile_powershell_load.ps1` now also times the statements inside
    the functions that the load calls and adds up a statement that runs more
    than once.
- Move internal research, exact unreleased feature designs, implementation
  ledgers, and unpublished drafts into an ignored local-only workspace.
- Remove public future-feature specifications, roadmaps, and summaries. Keep
  only documentation for the current free open-source terminal baseline and
  ordinary capabilities common in open-source terminals.
- Preserve the complete pre-privatization Markdown set in an ignored private
  snapshot so no planning information is lost.
- Where an unchanged source-owned validator still requires a retired path, keep
  only a non-activating compatibility notice with no feature or business detail.
- Extend repository validation so the retired public research pack cannot return,
  the private workspace remains ignored, and public Markdown cannot link into it.
- Add a publication policy that forbids credentials, personal machine details,
  local paths, and other private data in both public and local documentation.
- Aligned the README, documentation home, user guides, brand language, and
  roadmap around Automexia's broader value: faster and simpler command-driven
  workflows, practical flexibility, and visible user control.
- Added a canonical product-vision page for the public free terminal and made
  the private-public documentation boundary explicit.
- Keep historical information bars attached to their original shell when nested
  local shells restart prompt counters. Missing historical context no longer
  borrows live tags; current-prompt discovery and redraws retain their owners.
  An early ready signal cannot relabel an earlier command while the next prompt's
  rows are still arriving.

  Plain kubectl server diagnostics now follow general error customization,
  independently of Kubernetes resource-status colors. Recognize Fish unknown-command
  and current PowerShell command-not-found wording. Extend parser, glyph and native
  WSL regressions, including checks for obsolete installed Bash/Zsh prompt resources
  that override typed-command colors with white.
- ### Release engineering

  - Added a create-once Linux Early Access lane that builds and tests native x64
    and Arm64 DEB, RPM, and portable packages, signs an exact public bundle, and
    publishes it through a repository-scoped GitHub App only after draft checks.
  - Added immutable GitHub release verification, a source-commit and manifest-
    digest website activation handoff, public install/remove/release guidance, and
    mutation coverage for package, checksum, symbol, scope, state, and workflow
    weakening failures.
  - Added a credential-free native package rehearsal, current GitHub API pinning,
    signed release and per-asset attestation verification, plus mutations that
    reject secret exposure or publication-gate weakening. Publication now audits
    the live passive-repository settings and both no-bypass rulesets before it can
    create a tag or draft.
  - Closed a local/hosted workflow-lint parity gap by checksum-pinning ShellCheck
    0.11.0 beside actionlint, passing its path explicitly, and adding mutations
    that reject scanner removal or version drift. The same fix removed all
    actionlint/ShellCheck findings from the Linux and stable release workflows.
  - Created and protected the passive public `automexia-releases` binary archive;
    added active default-branch and `v*` tag rulesets, public metadata and support
    policy, and kept Actions/issues/Projects/wiki disabled. No application package
    or website download was activated by this change.
- # Public Linux release follow-up

  - Require cryptographically signed future commits on the passive public
    archive's protected default branch, independently of DCO sign-off.
  - Prove the immutable-release workflow verifies every uploaded asset through
    the complete attestation loop before producing website activation evidence.
  - Document the unrevised historical archive-identity exception accurately.
  - Bound the credential-free Linux release-quality job for free hosted runners,
    and mutation-test concurrency, debug artifacts, cleanup order, and source-only
    cache ownership after a real fail-closed linker-resource regression.
  - Bound each native Linux package job to one Cargo build job without release
    debug data, and mutation-test both limits after a hosted Arm64 runner shutdown
    interrupted an otherwise passing credential-free rehearsal.
- Fixed contributor QA commands hanging after their parent exited while a child
  retained output. The runner now contains native process groups, preserves the
  command's exit and final output, and joins readers before releasing ownership.
- Added native process-identity, admission, timeout, capture and repeated-cleanup
  regressions. Unavailable native and hosted validation remains explicit.
- Increase the shared default terminal line height from 1.15 to 1.22 for more
  readable command and output separation across Windows, WSL, Linux, macOS,
  PowerShell, CMD, Bash, and Zsh while preserving explicit user overrides.
- ### Performance

  - The session recovery capture of a pane no longer allocates once per line
    while the terminal lock is held. A full 10,000-line pane is now copied into
    one cell buffer, so the capture makes 3 allocations instead of 10,002, and
    the lock-held copy takes about 1.0 ms instead of about 1.7 ms in the same
    benchmark run. The archived content is unchanged. An allocation test fails
    if the cost returns to growing with the line count, and a per-line-clone
    baseline sits beside the capture benchmark.
- # Linux release candidate reconciliation

  - Preserve the current runtime, lifecycle, and assurance fixes while resolving
    the Linux release candidate against the current main branch.
  - Limit public documentation to current implementation, limitations, and
    release evidence; remove prospective feature summaries and design recipes.
  - Reinforce documentation checks with mutations covering renamed public pages,
    changelog entries, duplicate status rows, unresolved merge markers, and
    redacted disclosure diagnostics.
  - Release signing credentials are configured; the guarded publication result
    remains required before claiming a public package. ADR 0040 records the
    subsequently accepted owner-only Linux authorization policy.

  The reconciled tree passed the Windows full-QA run: 41 required checks,
  2,308 workspace tests and 610 Python mutation tests, plus formatting,
  warnings-as-errors Clippy, doctests, shell integration, resize/session-clone
  checks, concurrency models and dependency policy. Eight tests in each main
  suite were explicitly skipped; controlled native visual/accessibility evidence,
  coverage, long-running benchmarks and release publication remain separate
  gates. Secret and machine-local-identifier scans found no issues in the
  reviewed working tree. These local results are not public package evidence.
- Updated the reviewed YAML parser and synchronized the application and fuzz lockfiles. Passive Kubernetes configuration parsing now explicitly bounds retained anchor events and copied scalar data, including ignored fields. Existing input limits, disabled credential execution and redacted diagnostics remain enforced. Fuzz targets use the same reviewed local recovery dependency as the application. The Windows I/O adapter shares the same Win32 binding version as its completion-port dependency after lockfile refreshes. The compression dependency keeps its compatible single-engine version. GitHub workflow actions use reviewed immutable updates with the existing pin checks retained.

  Manual session restore now waits behind an active checkpoint instead of dropping the request. Native recovery validation follows soft-wrapped command history and input, and window timing checks wait for the first displayed frame.
- Replaced the top-right terminal search overlay with a branded pane-footer
  search for `Ctrl+F` / `Cmd+F`, and added a bottom-centered all-visible-pane
  search for `Ctrl+Shift+F` / `Cmd+Shift+F` that stays clear of window controls.
- Corrected initial active-route ownership so local search replaces the first
  pane's footer immediately instead of using its compact safe fallback.
- Internal

  - Add bounded semantic table data and host admission contracts with stable
    identities, exact typed values, strict decoding, lifecycle and permission
    regression tests. These contracts do not activate a new browser UI.
  - Add table decode benchmarks, allocation cleanup checks and a fuzz target.
  - Keep table diagnostics bounded and identifiers redacted without changing
    authorized display data; local UI frames do not authorize public distribution.
- # Separate Linux and stable release routing

  - Exclude `release/linux/` from the stable-release authorization selector. Linux
    merges previously started that unrelated job and failed its `release/X.Y.Z`
    branch check, despite ordinary CI already separating both channels.
  - Keep the stable review, signature and artifact gates unchanged for stable
    branches. The Linux owner-only lane retains its own complete quality gates.
  - Add the failing selector reproduction and mutation tests for removal,
    inversion and unconditional replacement. Hosted post-merge evidence must
    confirm stable jobs skip while the Linux release workflow runs.
- # Smarter session recovery and bounded display history

  Recovery keeps the latest 10,000 lines per terminal within workspace resource
  limits, preserving text styling and Unicode without rerunning saved commands.
  Smart startup prompts distinguish useful work from idle or brief sessions; the
  menu can restore a previous session in additional windows at any time.

  Checkpoints use local-user encryption. Successful recovery consumes the old
  candidate only after a new checkpoint is written. Failed or cancelled recovery
  remains retryable; meaningful later sessions replace stale candidates. Saves
  coalesce, unchanged content avoids rewrites, and abandoned staging files are
  cleaned without touching unrelated files. New configuration controls prompting,
  history capture and existing per-profile exclusions.
- ### Performance

  - `tools/ci/measure_shell_startup.py` now measures what each shell pays to load
    the shell integration (Bash, Zsh, Fish, PowerShell 7 and Windows PowerShell
    5.1): parse only, startup work and total, as paired samples against an idle
    shell, with a witness that the script really ran and optional ceilings. A
    PowerShell profiler lists the slowest statements. The `quality` job gates
    Bash, Zsh and Fish with generous ceilings, and the scheduled performance
    trend and the native Windows job publish the tables.
  - A cold-process benchmark, `cargo bench -p rio-vt --bench capture_cold`,
    measures the first recovery capture after a quiet period against the steady
    capture. On hosted runners the first capture holds the terminal lock about
    five times as long as a warm one on Linux and about three times on macOS,
    and every capture pays that cost on Windows.
- Fixed Ctrl+Backspace and Ctrl+Delete/Suppr routing in the default keyboard
  profile. CMD retains native backward deletion and gains guarded forward-word
  deletion; integrated Bash, Zsh and Fish receive their editor's word commands
  instead of unsupported modified-Delete text. Custom bindings and foreground
  application keyboard protocols retain ownership. Added real-key shell-matrix,
  Unicode, stale-input and PTY ordering regression coverage.
- Stabilized public terminal rendering, input, PTY/process lifecycle, windows,
  tabs, panes, search, selection, clipboard, configuration, shell integration,
  images, accessibility, packaging, and cleanup.
- Added bounded stress, conformance, visual, resource, privacy, and native
  platform evidence without announcing private feature plans.
- # Stable-release source provenance and repository assurance

  - Added a digest-pinned stable-release policy and bounded checker for exact
    annotated release/fork tags, remote `main`, complete clean history, linearity,
    and author-matching DCO provenance.
  - Made stable tag preflight require a protected read-only repository audit; any
    hosted failure or external account prerequisite blocks publication.
  - Added real temporary-Git mutation coverage and registered it in repository
    validation, per-feature reinforcement, and full QA.
  - Put all stable-release, signing, S1/S2, assurance-policy, and xtask release
    owners behind the exact-head two-review protected-path policy.
  - Published the audited annotated Rio fork-point provenance tag while leaving
    the historical DCO exception and all legal, credential, reviewer, account,
    native-host, and elapsed-baseline prerequisites explicitly unresolved.
- Unified Automexia-owned first-run, diagnostic, compatibility, tab appearance,
  quit, and scrollbar surfaces around the liquid-hacker blue-black and semantic
  accent system.
- Replaced the animated black-and-white first-run screen with a responsive,
  static Automexia card that has one clear action and does not reveal the local
  configuration path.
- Made diagnostic overlays and the tab appearance picker responsive, explicitly
  dismissible, keyboard-readable, and inert over terminal, resize, wheel, IME,
  and file-drop input.
- Added 24-pixel picker targets, redundant selection/clear icons, bounded
  UTF-8 tab titles, quit-button hover feedback, and a rounded cyan/blue
  scrollbar without changing PTY or terminal-output authority.
- Removed the shared outline, surface, and shadow around the custom minimize,
  maximize/restore, and close controls so each action reads as its own card.
- Removed the short decorative underline beneath every caption control while
  preserving individual brand-colored glyphs and card state feedback.
- Preserved right-edge hit targets, same-control release activation, and native
  window behavior.

### Performance

- Removed three decorative rounded-rectangle draw submissions per rendered
  frame without adding state, allocation, or another renderer owner.
- Removed three additional underline draw submissions per rendered frame; the
  recordable draw interface remains monomorphized and allocation-free in
  production.
- The terminal now measures text with Unicode 18 data. Emoji, Tangut and Khitan
  ideographs and combining marks added in Unicode 17 and 18 take the cells a
  current program expects, and grapheme cluster and normalization data move to
  Unicode 18 as well. Characters that already existed keep the widths they had,
  so the soft hyphen, the Hangul fillers and the Brahmic vowel signs do not
  change, and no character is wider than two cells.
- Emoji recognition now uses Unicode 18 data. Emoji added in Unicode 17 and 18,
  such as the landslide, trombone and treasure chest, count as emoji, so a
  program that writes one followed by U+FE0F or U+FE0E keeps the selector in the
  copied or saved text instead of losing it. The table of variation sequences
  was also missing 34 entries that Unicode 16 lists (for example the check mark
  button and the cross mark) and is complete again. The tables are produced by
  `tools/ci/refresh_emoji_tables.py` from a local Unicode data directory, so the
  next refresh is mechanical.
- Record the December 2026 Rio upstream audit in `UPSTREAM.md`: compared head,
  the changes ported, and each deferral with its prerequisite.
- Update the December 2026 Rio audit entry in `UPSTREAM.md`: macOS keypad Enter
  is now merged, not deferred.
- A native (ConPTY) viewport keeps the previous row accounting; only the cursor
  arithmetic fixes above apply to it.
- Raise the optional component host's minimum Wasmtime version to 48.0.4 to address RUSTSEC-2026-0325, RUSTSEC-2026-0326 and RUSTSEC-2026-0327. Refresh its required internal dependency family, including the compatible WAT 1.254.2 and WIT parser 0.254.2 patches. Preserve the existing feature selection, disabled public execution gate, capabilities, fuel limits and interruption behavior. This dependency audit fix does not establish exploit reachability in the current feature configuration and requires no persistence migration.
- Refresh the exact upstream publisher evidence for the Wasmtime security patch and its required wasm-tools packages. Replace eight obsolete parser exemptions with existing published Bytecode Alliance criteria, preserve unrelated trust records, and document Cargo Vet's wildcard exclusion limitation without weakening locked CI vetting.
- # Clear window-button choices and live previews

  - Separate four selectable style cards from the chosen style's live state examples.
  - Highlight the full selected card with a border and checkmark; keep keyboard focus
    distinct and expose selection to accessibility clients.
  - Reuse validated settings edits for pointer and keyboard selection. Preview window
    buttons remain nonexecuting, including their close glyphs.
  - Add theme/scale/layout regressions, native interaction coverage and a bounded
    production paint benchmark. Existing per-style preferences remain compatible.
- Make `Ctrl+V` paste through Automexia's existing safe clipboard path in
  every Windows-hosted terminal session, including WSL and SSH, while retaining
  `Ctrl+Shift+V` and allowing an explicit `ReceiveChar` override for terminal
  applications.
- ---
  category: Changed
  summary: Brand Windows setup with the Automexia logo, colors, and shorter instructions.
  ---

  Windows installers use blue-black artwork with cyan/violet accents. ARM64
  includes the same native setup wizard as Intel/AMD. Packaging checks the
  artwork and text in each MSI to prevent a return to stock WiX branding.
- ### Performance

  - A new Zsh shell on Linux no longer starts `sh`, `dd` and `awk`, or any
    subshell, to publish the system identity. The identity is read from
    `os-release` inside the shell with the same rules as Bash and the helper
    (64 KiB and 2048 lines at most, only the name, version and id fields, never
    executed), the identity frames are built without a command substitution,
    and the shell's own path is found by looking through `PATH` up to the first
    match. A file the
    shell cannot read that way is still handed to the helper. Sourcing the
    integration in a fresh Zsh dropped from about 14.3 ms to 10.4 ms on a
    four-core Linux container; each avoided program start costs more under WSL.
- Enforce an acyclic Automexia-owned crate graph by moving Unicode-safe contract
  label normalization into `automexia-extension-api` and removing the
  `automexia-devops` dependency on `automexia-ui-model`.
- Add focused Unicode boundary tests, controlled microbenchmarks, and an ADR for
  the application composition root and lower-layer dependency rules.
- # Documentation

  - Add a repository-level AI contributor workflow covering evidence-led scope
    audits, current primary-source research, build/wrap/adopt decisions, TDD,
    bounded security/performance/resource/UX validation, cross-platform truth,
    documentation ownership, and DCO-signed commit/push verification.
- ### Documentation

  - Define the v0.5+ hybrid build, wrap, and adopt architecture, including the
    terminal-core, first-party-extension, external-authority, and future
    sandboxed-extension boundaries; one hardened external-tool runner; the
    protected dependency sequence; and adapter security, performance,
    resilience, accessibility, resource, platform, and supply-chain gates.
- # CI and release assurance hardening

  - Run every Python CI checker/mutation suite in hosted policy and local full QA.
  - Bind release coverage to exact internal release commits and the Windows/MSVC baseline.
  - Harden coverage, Action pin, stable-release manifest, and vendored-license inputs with direct mutation tests.
  - Report exact bounded uncovered changed-line identities and execute the CI contract inside the instrumented xtask test process.
  - Keep shell lint and integration assurance scoped to tracked and newly added non-ignored repository sources.
  - Bound a new branch's secret scan to the fetched remote-default merge base and fail closed when that base is unavailable.
  - Correct contributor and release documentation without treating unavailable hosted/native evidence as passed.
- # Distinguish command boundaries from pane dividers

  Replace pane-spanning command rules with short inset status accents. Preserve
  timestamps, duration, output bands, pulse/reduced motion, copy behavior and pane
  resize targets. Add malformed/responsive geometry, parser/navigation and exact
  controlled pixel regressions; update the native acceptance contract and measure
  the existing draw-only owner. Native desktop/accessibility review remains open.
- Recorded the public shell-native ownership rule: the shell owns editing,
  history, quoting, completion, aliases, and execution.
- Kept Automexia search, palette, navigation, copy, paste, and explicit
  insertion bounded and separate from PTY execution.
- Preserved native shell completion as the public authority for PowerShell, CMD,
  Bash, Zsh, and Fish.
- Kept session-local integration bounded, explicit to disable/remove, and safe to
  fall back to the unmodified shell.
- Added cancellation, stale-result rejection, and cleanup checks without
  exposing unreleased completion integrations.
- ---
  kind: feature
  area: command-productivity
  ---

  Implemented the CP3.0 capability-free shell projection compiler for PowerShell,
  Bash, Zsh, Fish, and CMD. The compiler enforces portable eligibility and typed
  argument policies, consumes bounded complete collision/completion/tool
  observations, preserves native ownership unless exact fingerprinted user consent
  is supplied, and emits deterministic digest-verified rollback metadata with
  activation disabled.

  A follow-up audit made the boundary fail closed against valid-but-unrelated
  source digests, incomplete tool observations, forged same-action ownership, and
  existing completion collisions when completion generation is disabled. Projected
  bindings carry deterministic owner fingerprints; decisions retain missing or
  unsupported tool health for the UI; and structured owner/tool mutations are
  verified. The CI workflow now runs the alias and CP3.0 mutation suites as separate
  valid YAML steps.

  Added thirteen focused serializer/native-capture/tamper/hostile/boundary tests, a
  nightly all-five-shell libFuzzer target, a 256-binding Criterion target, an exact
  source allowlist, and a schema-1 mutation-tested integrity/publication/rollback
  contract. Managed profile publication, persistent alias activation, packs, and
  trusted task bridges remain CP3.1-CP3.3.
- Added preview-first, collision-safe, deterministic generated alias files for
  supported native shells.
- Kept activation explicit, native-shell execution authoritative, and
  disable/rollback/removal bounded.
- # CP5.0 native autocomplete research

  Recorded the source decision to preserve native shell-editor ownership, keep
  CP1 as the complete documented fallback, and gate any optional authenticated
  local suggestion bridge behind native security, privacy, performance,
  accessibility, lifecycle, and packaging evidence.

  No user configuration or migration is required.
- Documented configurable public shortcuts for the command palette, font list,
  appearance, windows, tabs, panes, search, selection, clipboard, and image
  preview.
- Preserved Search, Vi mode, alternate-screen, shell, and PTY input ownership.
- Selecting a supported direct OpenSSH inventory record now opens a responsive,
  accessible, disabled Connection Review. The application composes only one
  current bounded record into a generation-bound canonical pending F2 plan,
  requests only session.launch, keeps executable identity unresolved and every
  runtime authority false, and invalidates stale selection/catalog/metadata/
  runtime bindings. Compact Connection, Safety, and Launch groups keep readable
  labels through the smallest supported viewport and add redundant icons,
  semantic color, keyboard and pointer Back, while profile identifiers, exact
  aliases, opaque references, digests, fingerprints, processes, PTYs,
  credentials, and network activity remain outside debug, presentation, and
  execution boundaries.
- Fixed ConPTY prompt recovery changing the native cursor between erase/repaint
  fragments. Windows pane/window resizing now uses a bounded asynchronous input
  settle interval for PSReadLine compatibility; ordinary input and Unix PTYs are
  unchanged. Buffered input is delivered before subsequent resize messages.
  Added real ConsoleHost/PSReadLine split-close editing regressions, repeated
  cleanup, cursor-ownership and deadline/ordering tests.
  Fixed double-cleanup panics after native Windows pipe errors, with closed-peer
  read/write regressions and shared-process editor lifecycle coverage.
- ---
  kind: Fixed
  component: shell-integration
  ---

  Normalize validated local Windows shell-integration resources to a
  PowerShell-compatible drive path, avoiding false RemoteSigned rejection of the
  unsigned development script through Rust's verbatim canonical spelling. Strict
  policies remain authoritative and now degrade quietly to the native shell
  instead of printing a startup security exception.
- Add a status-first roadmap register using only Fully done, Partially done, or
  Not done; validate it against the evidence-based phase audit and require
  documentation updates in the same change as affected behavior.
- # S1 native, visual, resource, and accessibility assurance

  - Added a production-absent `visual-test-hooks` fixture with fixed clock,
    animation, and public DevOps state for deterministic native captures.
  - Split Windows Application Verifier into bounded Basics and low-resource
    phases with exact-target cleanup, redaction, log limits, and failure checks.
  - Added a strict 24-suite evidence policy and mutation-tested validator for
    native, hardware/resource, visual, and assistive-technology proof.
  - Added controlled S1 and stable-release gates that require fresh, complete,
    current-commit evidence and independent visual/accessibility review.
  - Made native resource soak deterministic while preserving real pointer UX,
    live shell identity, route isolation, WGPU/CPU pixels, and cleanup checks.
- ---
  kind: Changed
  area: release-assurance
  audience: contributor
  ---

  Completed the local S2 release-ratchet boundary with bounded no-follow evidence
  handling, repeated-sample and confidence-quality checks, clean exact-commit and
  operator binding, independently reviewed baseline/waiver rules, protected
  activation validation, and fresh exact-commit release enforcement. The baseline
  remains intentionally collecting until 30 consecutive controlled Windows-runner
  days and independent review exist.
- Publish the high-level direction for bounded, on-demand error-section
  navigation. The summary keeps terminal movement separate from optional domain
  detection and adds no current product action or runtime authority.
- Security: document the current public session-launch boundary:

  - local sessions use a typed executable and exact argument array;
  - one application-owned session controls PTY/process lifetime and cleanup;
  - ordinary system OpenSSH retains credential, host-key, authentication, and network ownership; and
  - unreleased managed connection details are maintained only in private documentation.
- Add bounded S1 assurance for resize queue coalescing and generation-aware
  atomic renderer snapshots, including stale-result rejection, last-known-good
  retry behavior, and explicit target limits.
- Add a repository-owned visual comparator with bounded image decoding,
  reviewed masks/tolerances, atomic difference heatmaps, and path-free JSON
  verdicts without adding product-build file I/O.
- Add the collecting S2 performance pipeline: classified Criterion plus native
  Windows memory evidence, exact same-runner composition, a reviewed 30-day
  baseline builder, exact expiring waivers, 90-day nightly retention, and a
  tagged-release gate that fails closed above 5% latency or 10% memory. The
  first controlled 30-day baseline remains an external release prerequisite.
- Add a machine-enforced reinforcement contract for all 39 registered feature
  families, with 117 required boundary/negative scenarios, cross-feature
  interactions, independent oracles, real evidence owners, native/platform exit
  criteria, and mutation tests that reject weakened coverage.
- Make deterministic visual comparison reject one changed channel in one pixel
  with no default masks and report the first changed coordinate, changed bounds,
  pixel/channel counts, and diff artifact.
- Expand each S1 visual suite from 560 to 1,600 required captures across 20
  named surfaces, and freeze native long-output, resource-lifecycle, scoped
  search, modal, accessibility, high-contrast, and reduced-motion scenarios.
- Record command-result grouping as partial until a real long-output viewport
  regression proves and fixes the known scrollback ownership gap.
- ### CI

  - Reconcile older workflow updates with the current Free/private CI and isolated
    release-signing policy, retaining the replacement security checks and the
    retirement of the CodeQL and Release Drafter workflows.
- Documentation: replaced the mixed manual-testing plan with a complete public
  baseline guide covering terminal rendering, PTY/process lifecycle, tabs/panes,
  search/selection/clipboard, configuration, shell integration, images, system
  OpenSSH, accessibility, packages, cleanup, and evidence recording.
- Documentation: reconciled the public feature catalog, architecture, guides,
  testing, links, and status language with the baseline terminal while moving
  unreleased advanced and commercial material to private documentation.
- Architecture: clarified public feature ownership so core terminal mechanisms
  remain in core/application owners, optional dependencies remain behind bounded
  extension contracts, privileged I/O stays in the application broker, and
  architecture checks reject reverse dependencies and duplicate state owners.
  Private feature-family placement is not described publicly.
- Require every feature plan to decide and justify core-terminal, existing-
  extension, or new-extension ownership before production implementation starts.
- Define placement criteria for hot paths, optional capabilities, trust-boundary
  splits, lifecycle isolation, packaging, rollback, and architecture enforcement.
- # Multi-cloud stable-release assurance

  - Bind AWS SSO login endpoints to the named or legacy public SSO region and
    reject ambiguous duplicate profile/session keys.
  - Reject duplicate Azure JSON keys and duplicate or pre-section GCP INI keys;
    reject duplicate Azure CLI-version keys and align interactive login review
    with the official CLI platform default.
  - Reserve a fresh private transient root and enforce capsule revision together
    with capsule, session, and generation on every transient handle use.
  - Preserve private Windows ACLs and atomic recovery on validated local-drive
    paths beyond 260 UTF-16 units; normalize ordinary separators before verbatim
    API calls and reject relative, remote, or dot-segment ACL namespaces.
  - Reuse strict duplicate-key JSON decoding for AWS STS and Teleport status.
  - Add a maximum AWS parser benchmark and a shared real-parser M8-M12 fuzz target
    with focused optional dependencies, hosted nightly execution, and a bounded
    Windows ASan campaign.
  - Add a semantic M8-M12 contract checker with mutation tests, hosted CI/full-QA
    wiring, and provider-specific S1 native/resource/visual/accessibility gates.
  - Make the stable-release failed-Git mutation deterministic even when its
    D-drive temporary directory is nested under the checkout.
  - Keep all provider execution disabled and keep OpenBao unimplemented pending
    acceptance of ADR 0024 and its separate credential-custody boundary.
- # Pane and customization shortcuts

  Windows/Linux/BSD now use Alt+J to clone a right pane and Alt+Shift+J
  to create a fresh right pane, leaving Alt+E/R to shells and external overlays.
  macOS keeps its Command pane shortcuts. Saved UI mappings survive newly added
  defaults; explicit config/profile conflicts still receive validation.

  Add direct Workflow & Output, Terminal Appearance, Theme Gallery, Profiles and
  Restore Previous Session shortcuts using Ctrl+Shift+F1/F2/F3/F5/F12 respectively
  (Cmd+Shift on macOS). The existing actions, mode guards, shortcut editor,
  configuration precedence and recovery checks remain authoritative. Regression
  tests cover real platform defaults, collisions, exact modifiers, modes, disabled
  splits, user overrides, reset, compatibility profiles and effective menu labels.
- ### Dependencies

  - Keep the grapheme-width PHF runtime aligned with the checked-in Unicode table.
  - Retain the validated font and Wayland dependency families until their coupled
    consumers can be upgraded together.
- Harden stable-release policy validation with exact schemas, immutable tag and
  external-evidence identities, and one bounded DCO provenance scan.
- Make tagged-release preflight depend directly on successful native GUI,
  native WSL, S1, and active S2 assurance results, and validate standalone and
  release S1/S2 runner, activation, timeout, fail-closed, workload, exact
  summary, retention, and serialized protected-activation semantics through
  mutation tests.
- Expand S1/U10 release evidence to 28 suites over nine environments, including
  Linux NVIDIA and macOS resource ownership plus five 8,352-frame visual
  matrices covering high contrast, 100-400% scale, and enabled/reduced motion.
- Synchronize roadmap, readiness, release, testing, manual, and machine-readable
  assurance records while keeping native hardware, assistive-technology,
  independent review, hosted protection, and the 30-day S2 baseline explicit
  external release gates.
- # Deterministic suggestion publication readiness

  - Preserve the production 250 ms source deadline while isolating real
    suggestion-service integration cases from test-harness CPU contention.
  - Build pure mailbox spoof, dismissal, supersession, saturation, and kill
    scenarios from deterministic ranked publications instead of unrelated worker
    scheduling.
  - Record the all-feature readiness failure and require focused repeated evidence
    without treating retries as erasing the first result.
- # Clearer and complete command shortcuts

  Palette shortcut chips show keys without implementation-source badges. Classic
  defaults now include Quit (Ctrl+Shift+Q on Windows/Linux), backward pane Find
  (Alt+Shift+B), Clear Screen and History (Ctrl+Alt+K; Cmd+Alt+K on macOS), and
  Linux fullscreen (F11). Escape remains cancel/back, not Quit.

  Explicit unbinds and compatibility profiles remain authoritative. Palette-only
  commands show Enter for selected-row activation without creating a global key.
  Default-table, override, collision, bounded reload, geometry and controlled CPU
  glyph-pixel tests cover the change; native desktop and AT evidence is separate.
- New Bash, Zsh and Fish shells, including WSL shells, start faster inside
  Automexia. The shell integration encodes its prompt metadata in the shell
  itself instead of starting a `base64` and `tr` pipeline for each value.
- The Bash and Zsh integrations start faster in WSL. They no longer run
  `uname` on Linux, and they leave the Windows `PATH` folders out when they
  look for `eza`.
- On Windows, the first `wsl` no longer waits for a distribution to boot.
  Automexia starts WSL in the background a few seconds after it opens, without
  needing an earlier WSL use, and the installed version also starts it when you
  sign in to Windows if you opened Automexia in the last 14 days. The sign-in
  helper runs at low priority and ends when you sign out, run `wsl --shutdown`,
  or set `keep-warm = false` under `[wsl]`.
- On Windows, `wsl` stays fast after you close and reopen Automexia. Automexia
  now starts a small background helper as soon as it opens, instead of a few
  seconds later, and the helper keeps WSL running after Automexia closes, so a
  reopened Automexia or a `wsl` typed in PowerShell or cmd no longer waits for
  the distribution to boot. The helper runs at low priority, uses no CPU while
  it waits, and ends when you sign out, run `wsl --shutdown`, or set
  `keep-warm = false` under `[wsl]`.
- The manual deep-assurance workflow measures cold and warm WSL starts, shell
  startup, Windows `PATH` lookups and systemd boot and login waits, and checks
  the background helper against a real distribution.
- Add an Information tags feature page with a visibility switch, style, opacity and colors, and an Output highlighting page with its switch, style and all five semantic text and RGBA background colors. Keep the full Settings action. Reuse the native Settings editor and persistence owner with read-only predecessor migration; preserve ANSI, selection, and terminal-source precedence. Package-extension settings metadata remains outside this fixed-control change.
- The command palette opens Customizations as a feature list rather than one long
  control list. Information tags, output highlighting, inline tables, command
  timestamps, theme, font size, and installed extension features each open a
  separate page in the same native settings sheet. Each page reuses the existing
  preference store and controls; search is scoped to the current page, and Back
  restores the feature list with its search and focus intact. Information tags
  have their own visibility switch, independent of installed extension controls.
- # Native output presentation settings

  The command palette now offers Settings with searchable controls for inline
  header tables, detected-status highlighting and completion timestamps. Changes
  apply to live panes and windows, show their origin and save status, and Reset
  inherits the current configuration. The existing external configuration editor
  and shortcut customization keep their action identities.

  Installed built-in extensions contribute supported controls; disabled features
  remain listed and removed extensions disappear. DevOps prompt context can be
  controlled separately from output coloring. Installation discovery uses the
  existing background worker and cached state.

  Preferences use version-2 storage with read-only version-1 import, bounded
  validation and the existing writer. The sheet currently covers presentation
  controls; broader configuration fields and arbitrary signed-package descriptors
  are not implemented by this change. Native platform and assistive-technology
  claims require their corresponding runtime checks.
- # Font size and adaptive appearance in Settings

  Settings now exposes the existing saved font size and adaptive appearance choices.
  Font controls preserve fractional sizes within the 6–100 point runtime range.
  Reset inherits current configuration. Appearance uses loaded Light/Dark palettes;
  fixed palettes explain unavailability and retain any saved choice.

  Live updates reuse loaded resources and update inactive local tabs without
  reloading background images. Existing shortcuts and Settings use the same
  application preference owner and asynchronous writer. No storage migration is
  needed. Named-theme discovery, general palette editing and native accessibility
  remain separate from these controls.
- # Add bounded signed settings metadata decoding

  - Decode versioned feature and typed option declarations from an optional signed package member through the existing verifier and pure ecosystem domain.
  - Bind metadata to verified package identity, bound text and control counts, and return content-free typed errors for invalid optional metadata.
  - Preserve manifest v1, legacy package acceptance, signing contracts and disabled execution. This source precursor does not activate installed settings or alter package-store recovery.
- # Non-executing SSH planning ownership

  Add a private first-party planning library without enabling SSH execution or
  changing native OpenSSH review authority. Register its dependencies and static
  boundaries in canonical validation, reuse workspace encoding/property tools and
  existing application benchmarks, and retain coupled assurance ownership.

  The experimental Bash candidate preserves setup permissions and native prompt
  hooks, declines conflicting state, and emits scoped metadata on terminal stderr.
  Controlling-PTY tests consume the actual compiled generator in the Unix shell
  verification scope. Native SSH/UI evidence remains external; no activation or
  full remote prompt/status support is claimed.
- The agent workspace is now listed in Extensions in the command palette like the other optional extensions, starts off, and can be turned on or off there without editing the configuration. Your choice in Extensions wins; until you use it, `[agents] enabled` still decides, so existing configurations keep working, and an extension turned on by the file shows as on in the list. `automexia agent status` and `automexia agent doctor` now follow the same rule and say how to turn the workspace on.
- The `[agents]` table of the configuration is now read by the agent workspace extension instead of the terminal core, with the same keys (`enabled`, `on-error`) and meaning. A table with a misspelt key or a wrong value no longer makes the whole configuration fall back to defaults: the agent workspace stays off, the reason appears in `automexia agent status`, and every other setting still applies.
- Move the agent workspace into its own first-party extension crate and
  declare its identity and authority in an extension manifest. Nothing changes
  for people using it: `[agents]`, `automexia agent` and the hooks already
  installed in Claude Code and Codex keep working. This is the first step of
  taking the feature out of the terminal core (ADR 0108).
- The agent workspace's own command line, pane environment and state paths now live in the agent workspace extension instead of the terminal application. `automexia agent` accepts the same arguments, prints the same help and uses the same exit codes, the `AUTOMEXIA_AGENT_*` variables and `WSLENV` entries are unchanged, and hooks already installed in Claude Code and Codex settings keep working. The application only hands the extension a small set of facts and the `[agents]` settings, and the console launcher still serves a hook without starting the desktop executable.
- Prepare 0.0.2-alpha with clearer download names and the existing unsigned
  Windows and ad-hoc-signed macOS alpha channel. Keep the first alpha immutable
  and retain the native, reproducibility, package and signing-disclosure gates.
- Prepare 0.0.3-alpha with self-contained Windows C++ runtimes and branded MSI
  setup. Preserve prior immutable releases, clear download names, signing
  disclosures, and the native package and reproducibility gates.
- Check the Debian package version before starting native release builds.
- Isolate native PowerShell scope tests from the parent shell's module paths
  and report a fixed, bounded stage when a probe cannot finish.
- Preserve CMD's native command quoting so packaged prompt integration loads
  from paths with spaces. Cover startup, command execution, and idle behavior
  through the real ConPTY launch path.
- Prepare 0.0.4-alpha with WSL session, prompt metadata and shell integration
  fixes. Retain the existing Windows runtime bundling, branded setup, clear
  download names, signing disclosures and native package gates.
- Preserve earlier immutable alphas and reject unauthorized future versions.
- Prepare 0.0.5-alpha with the WSL keep-warm and startup work, agent panes in
  their own extension, readable command output and inline tables, Quick Actions
  and Connection Hub improvements, and terminal compatibility and shell
  integration fixes. Retain the existing Windows runtime bundling, branded setup,
  clear download names, signing disclosures and native package gates.
- Preserve earlier immutable alphas and reject unauthorized future versions.
- Prepare 0.0.6-alpha with the Obsidian Mist and Catppuccin Mocha and Latte
  themes, built-in theme names in `config.toml`, the Quick Actions manager,
  Connection Hub scan notes, SSH compatibility fixes, Unicode 18 text and
  terminal mode support, cursor, key input, Kitty image, resize and scroll
  fixes, `amx cd` places and a longer table viewer. Retain the existing
  Windows runtime bundling, branded setup, clear download names, signing
  disclosures and native package gates.
- Preserve earlier immutable alphas and reject unauthorized future versions.
- Added explicit `amx search` commands for Google, GitHub repositories, YouTube and
  DuckDuckGo, plus official-documentation searches through `amx docs`. Existing
  `amx google` behavior is preserved. All routes support offline URL preview,
  bounded inputs, privacy-preserving errors and native-shell regression checks.
- Added `amx edit` for explicit existing-file handoff to VS Code or Insiders with
  line/column positioning, strict user-level preferences and a no-launch preview.
  Editing can be disabled; invalid configuration and ambiguous paths fail closed.
  WSL uses the existing isolated leased path probe and host desktop handoff without
  requesting a remote editor installation. No arbitrary editor command strings or
  project scripts are executed. Native desktop visibility remains a separate check.
- Add explicit, bounded `amx find file`, `amx find text` and offline tealdeer-backed
  `amx explain` commands. Preserve ripgrep ignores, escape untrusted output, preview
  exact arguments, and keep WSL tool execution in the guest with cancellable process
  ownership. Missing tools are reported and never installed automatically.
- Added explicit `amx open [directory]` with a destination preview, directory-only
  validation, redacted errors and supervised Windows-backed WSL path resolution.
  Existing file managers retain ownership; no tool installation, startup work or
  persistent cache is added. See the directory-opening guide for platform limits.
  Corrected Windows local-tool cleanup returning before descendant process handles
  signaled. Bounded job accounting and pinned member waits now complement existing
  termination ownership, with concurrent native and exact handle-recovery tests.
- Added `amx repo` and `amx repo issues` for GitHub.com/GitLab.com, with explicit
  remote selection and offline destination previews. Installed Git retains remote
  discovery and rewrite semantics; no fetch, authentication, installation or Git
  configuration write is requested. Unsafe or unsupported remote URLs fail closed.
  Native shell and WSL metadata tests, URL policy regressions and a checked parser
  benchmark cover the new route; actual browser visibility remains separate.
- # Readable appearance and continuous opacity

  Correct Windows' default renderer selection to use its compiled GPU support.
  Use WGPU's DirectComposition presentation and consistent premultiplied alpha,
  including intermediate opacity and resize. Initialize backend families separately
  and reserve a bounded Windows GUI stack for bundled HLSL shader compilation.
  Explicit CPU rendering stays opaque
  and explains the native-transparency limitation without erasing saved choices.
  Unavailable macOS Liquid Glass retains the configured opacity during fallback.
  Opaque defaults and text remain intact. Header contrast follows custom surfaces;
  header/footer opacity resets preserve RGB. Add catalog-wide boundary, persistence
  and reset checks, contrast/alpha regressions and an isolated native compositor
  oracle with dark and light backdrops. No preference schema or dependency changes.
- Move the macOS window layer's build-time `bindgen` from 0.72 to 0.73 and
  `prettyplease` from 0.2 to 0.3. `bindgen` 0.73 accepts either `syn` generation
  but must share one with `prettyplease`, so the lockfiles now resolve both to
  `syn` 3. The generated libdispatch bindings use the same build-script calls.
  `bindgen` 0.73 also drops its `itertools` and `shlex` 1.x dependencies, which
  removes the duplicate `shlex` skip.
- # Preserve assurance while updating the pinned tool installer

  Adopt the reviewed taiki-e/install-action 2.87.5 commit across workflows.
  Tool versions remain explicitly pinned; the upstream change updates unrelated
  tool manifests and does not alter the installer runtime. Compiler/Python setup,
  cache boundaries, security scans and release gates remain mandatory.

  Keep compiler identity documentation under ADR 0053, including the Python
  bootstrap contract, without duplicating renderer-benchmark ADR 0047.
- Dependabot no longer proposes the 20 exactly pinned Cargo crates, whose bumps
  could never pass the pin policy and failed every job of the grouped pull
  request, and it now opens one pull request for minor and patch releases and one
  per major release. A new check keeps the ignore list equal to the set of exact
  pins. See `docs/CI-ASSURANCE.md`.
- Check on every pull request that the whole workspace compiles natively on
  macOS. Linux never compiles code behind `cfg(target_os = "macos")` or
  dependencies scoped to macOS, so a macOS-only build break could merge with
  every check green. The new `macOS compile check` runs
  `cargo check --workspace --all-targets --locked` on the arm64 `macos-26`
  runner and is a required check in the repository protection contract.
- Pull request CI now runs the native Linux UI regression (with the image
  rendering regression) and the reviewed visual baseline as their own jobs beside
  the Rust quality job instead of after it, so the three run at the same time and
  the longest one sets the wait. Every step still runs with the same commands and
  limits, `Native Linux UI and image rendering` and `Linux visual baseline` are
  new required checks, and the release-candidate Windows coverage waits for all
  three. See `docs/CI-ASSURANCE.md`.
- The Linux visual baseline now runs its independent capture tests and its image
  comparisons several at a time, using the parallelism measured on the runner
  (`tools/ci/visual_quality.py --jobs`, default 1), instead of one at a time, and
  records per-stage timings in its summary. The evidence, comparison rules,
  baseline and deadlines are unchanged. See `docs/CI-ASSURANCE.md`.
- A pull request check that failed only because GitHub had no free hosted macOS
  runner (a job cancelled after about 15 minutes with no steps and the annotation
  "The job was not acquired by Runner of type hosted even after multiple
  attempts") is now re-run automatically, at most twice. A job that ran and
  failed, a run cancelled by a newer push or by a person, a fork's run and every
  release workflow are never re-run. The repository variable
  `AUTOMEXIA_CI_CAPACITY_RETRY=off` stops it. See `docs/CI-ASSURANCE.md`.
- Hosted Rust quality now sizes its Cargo build jobs and test threads from the
  CPUs and memory of the runner it actually received instead of a fixed one and
  one, so a larger runner finishes its build and test steps sooner. The small
  2-CPU/8-GiB envelope that once lost runner communication still gets one of
  each, an unreadable CPU or memory size degrades to one, and the repository
  variables `AUTOMEXIA_CI_BUILD_JOBS` and `AUTOMEXIA_CI_TEST_THREADS` restore a
  fixed value without a code change. See `docs/CI-ASSURANCE.md`.
- The Linux visual baseline job builds its image comparator optimized (the
  comparisons are integer pixel checks, so verdicts are unchanged), and its run
  now also records, for the capture and comparison stages, the summed command
  time, the CPU time those commands used and the CPU time the hypervisor took
  from the machine, so a slow or poorly scaling run can be explained from its
  own summary. See `docs/CI-ASSURANCE.md`.
- Check on every pull request that the whole workspace compiles natively on
  Windows. Linux never compiles code behind `cfg(windows)` or dependencies
  scoped to Windows, so a Windows-only build break could merge with every check
  green. The new `Windows compile check` runs `cargo check --workspace
  --all-targets --locked` and is a required check in the repository protection
  contract.
- Information tags now show the Azure, AWS and Google Cloud logo on their cloud
  context instead of one generic cloud icon, so a subscription, profile or project
  name is no longer mistaken for a host name. The logo
  keeps the provider color, its tag size, and its accessible label; other clouds
  keep the generic icon. Pick the fixed Cloud icon in a tag's slot page to keep the
  generic icon. The customization preview shows the same logos.
- # Color picker keyboard navigation

  The shared color picker visits Suggested, Favorites and Save/Remove favorite
  before its bottom action buttons. Visible F1/F2/F3 shortcuts open the palettes
  and manage the draft favorite. Entering a palette keeps Tab, Shift+Tab and arrows
  inside its colors until Escape returns to its button or a color is chosen.
  Selection remains a draft until Apply. Empty favorites, list refreshes, repeated
  keys and compact-window focus recovery are covered by regression tests.
- Inline tables now recognize compact numeric columns alongside wider gutters,
  including disk-usage output, while preserving multiword labels and paths.
  Source-aligned numbers retain their right alignment; selection, copying and ANSI
  colors still refer to the original terminal cells. Panes too narrow for compact
  aligned values retain native output instead of splitting the numbers or treating
  a data row as a replacement header. Regressions and checked benchmarks cover
  mixed spacing, wrapping, resize and bounded large tables.
- Added a focused core table-output view with fixed columns, horizontal and
  vertical navigation, subtle separators, source-text copying and Escape/Back.
  Open View Table Output in the palette or use Ctrl+Shift+F7 with the Automexia
  profile. Table capture is explicit, bounded, local-only and does not modify
  terminal output. Includes parser, extreme-geometry, input, pixel and benchmark
  regressions; native desktop and assistive-technology verification is separate.
- Updated the `approx` float comparison dependency to 0.7.0 and moved its
  supply-chain exemption with it. See `supply-chain/reviews/2026-12-approx-0.7.md`.
- Updated the `dirs` dependency to 7.0.0 in every crate that declares it. The
  dependency policy keeps the older release only while `font-kit` requires it,
  and the supply-chain baseline covers the new one. See
  `supply-chain/reviews/2026-12-dirs-7.md`.
- Updated the global hotkey dependency `global-hotkey` to 0.11.0 and its
  `keyboard-types` dependency to 0.8.3. The hotkey parser names the current
  `META` modifier for `cmd`, `command` and `super`, so configured hotkeys
  register exactly as before. See
  `supply-chain/reviews/2026-12-global-hotkey-0.11.md`.
- Refreshed 69 locked dependencies to their latest minor and patch releases,
  including `wide` 1.8, and moved the supply-chain baseline with them. The
  sugarloaf CPU renderer uses `wide`'s `from_array` lane constructors, and new
  tests pin the SIMD fill and glyph blend to the scalar reference. See
  `supply-chain/reviews/2026-12-minor-patch-refresh.md`.
- Updated the file watcher dependency `notify` to 9.0.0. The SSH inventory and
  quick-action watchers map the new watch-start failure and any future error
  kind to fixed redacted labels, and the supply-chain baseline follows the new
  packages. See `supply-chain/reviews/2026-12-notify-9.md`.
- DevOps removal now hides unavailable preview tags, tag editors and context
  sources, including Git and custom tags backed by the extension. Independent
  feature switches are honored consistently in previews and terminal prompt bands.
  Saved tag styling survives reinstall; stale discovery and cached prompt context
  cannot cross an uninstall/reinstall lifecycle. Core identity tags and ordinary
  output coloring remain available.
- Strengthen the AI contributor workflow with duplication review, module-versus-
  crate decisions, staged shared-code migration, concurrent-edit protection,
  scope and instruction-trust rules, and exact-state incremental CI evidence.
  Preserve existing security, native, visual, release, and publication gates.
  No application behavior changes.
- Clarify the supported terminal customization workflow, visual guidance and
  the distinction between declarative configuration and saved runtime font/
  appearance overrides. Link the current configuration evidence owners from
  the public roadmap without changing application behavior or release status.
- `docs/CI-ASSURANCE.md` now lists what a Dependabot update has to satisfy
  before it can merge (supply-chain exemptions and review records, duplicate
  crate versions, the fuzz lockfile, and code the new release breaks) and
  records the major updates that wait for a native migration, with their
  reasons.
- Clarified the developer architecture guide's existing contract ownership,
  native-tool adapter review and build-storage validation responsibilities.
- # Public Linux release documentation and governance

  - The public archive uses the supplied Automexia logo and version-pinned Linux
    package links, with installation, signature verification, quick-start,
    troubleshooting, removal and private security-reporting guidance.
  - The repository owner explicitly extended the solo-maintainer policy to public
    metadata PRs. Required PRs, resolved discussions, signed linear history,
    immutable assets, protected tags and no-bypass rules remain enforced.
  - Distribution regression tests reject missing, type-confused or drifting
    review settings. Runtime code, binaries and website activation are unchanged.
  - A read-only public metadata gate checks the exact file set, unchanged logo,
    links and anchors, version-pinned downloads, trusted key and privacy markers.
    Its mutations run in the existing private CI suite; the archive stays passive.
  - Public guide templates use the same branding and archive links. The portable
    instructions require a fresh extraction directory. Already published signed
    guide assets are not overwritten.
  - The real public PR exposed a second approval requirement in classic branch
    protection. The read-only publication audit now checks both policy layers;
    missing evidence and fetch/argument bypasses are regression-tested.
- Shorten the README and documentation, replace repeated detail with reference
  links, and clarify command groups, terminology, migration, and workflow approval.
  Preserve commands, limits, platform caveats, and technical reference detail.
- Document current terminal reliability and interaction owners, known limitations
  and evidence references. Preserve the current native-keybinding limitation
  without publishing a future correction plan. No application behavior changes.
- # Document reported terminal limitations

  Record current user-reported resize, retained-output, decoration, paste-target,
  WSL responsiveness and interaction limitations with their existing owners and
  verification caveats. Preserve the distinction between current input behavior,
  user observations and validated fixes. No runtime behavior is changed.
- Add two general hosting points for first-party extensions, a validated way to
  add variables to a new pane and a way to serve a top-level command, so that
  optional features no longer need code in the terminal core. Nothing changes
  for people yet; the agent workspace moves onto them in follow-up changes
  (ADR 0108).
- A failed command's result now names its exit code beside the failure symbol,
  such as `×  exit 127  18ms`, so the symbol alone no longer hides which failure
  it was. Success and unknown outcomes are unchanged. The new **Exit code on
  failure** switch (Command timestamps, or `failure-exit-code = false` under
  `presentation.timestamps`) restores the symbol-only result; the existing **Exit
  code** switch still shows the code of every command. The code never makes a
  result appear that the status and duration switches already hide.
- Settings and customization buttons display their keyboard shortcuts. Reset and
  Restore saved require an in-app confirmation with Cancel selected first. Cancel
  preserves current drafts and choices; temporary defaults retain their existing
  saved-file protections. Back shows Esc, and input fields keep ordinary text keys.
- # Validate complete local search results

  - Prevent `amx find text` from displaying earlier matches from files that ripgrep
    subsequently reports as binary; reject incomplete or ambiguous result streams.
  - Preserve bounded output and result order without another file scan or process.
  - Add permanent native late-binary, exact search-example, Git fetch/rewrite,
    editor identity/preference and offline-client failure regressions.
  - Strengthen complete-output benchmarks, publication-order mutation checks and
    documentation of client deadlines and external desktop validation.
- Prevent relative or empty WSL PATH entries from selecting a project-local Python
  interpreter before isolated tool startup. Keep explicit absolute tool locations
  in order, reject invalid or excessive PATH values, and preserve existing process
  leases and cancellation. Add real interpreter canaries, boundary tests and a
  correctness-checked filter benchmark.

  Accept mixed-case GitHub/GitLab hostnames in standard SSH repository remotes
  without changing repository path casing or weakening URL restrictions. Add
  native Git regressions and mutation checks for both validation boundaries.
- # Bounded connection serialization

  Connection Library and managed receipts share an application-private writer that caps
  capacity growth and reports reservation failures without exposing content.
  Document limits, pretty-JSON bytes, validation order and recovery are preserved.
  Tests reproduce the prior large-string/final-quote over-reservation and cover
  write boundaries, UTF-8, rejected-write integrity and compatibility.

  SSH metadata retains its small extension-local writer and now applies the same
  fallible, capped reservation discipline without an application dependency.
- # Bound suggestion label fitting and preserve highlight ownership

  Use the shared measured fitter for plain and matched suggestion labels.
  Generated ellipsis dots no longer inherit highlights from removed characters.
  Reject nonfinite budgets without changing existing pixels; measure exactly
  the styled runs drawn and borrow their source storage. Original command and
  accessible values, overlay geometry and activation boundaries remain unchanged.
  Regression coverage includes literal CPU frames, Unicode marker boundaries,
  mixed styles, fractional scales and the real-font retained-source limit.
- # Keep text measurements and cached glyphs consistent

  Immediate-mode text now keys shaping, ascent and private glyph-atlas entries by
  the size actually rasterized, fixing stale measurements and pixels at nearby
  font sizes. A renderer-local cache bounds retained runs by entry count and
  text/glyph capacity, checks full identities despite digest collisions, and
  shares immutable glyph data on hits. Original labels and extension boundaries
  are unchanged. Regression tests cover exact CPU pixels, cache bounds and
  cleanup; an actual-owner benchmark supports same-host comparisons.
- # Fix bounded worker retirement and registration

  - Run accepted-work registration callbacks outside worker locks while preserving registration before handler execution.
  - Keep a retiring generation owned until its native thread and outstanding registration callbacks finish; reject replacement and stale work while cleanup is pending.
  - Request shutdown without waiting for queue capacity and provide bounded acknowledgement waits and an explicit cleanup-failed status.
  - Reuse one cleanup service per worker owner, limit live cleanup owners across the process, and retain ownership through blocking handler or native thread-local cleanup.
  - Dispose recoverable panic payloads inside the worker's native join boundary and keep failed cleanup distinct from successful retirement.
- # Reconcile maintenance and public distribution safeguards

  - Preserve recent terminal lifecycle, resize, input and rendering fixes while
    incorporating main's verified Linux Early Access publication evidence.
  - Retain branded public guides and solo-archive governance checks alongside the
    minimal public manifest and private build-inventory boundary.
  - Review and refresh the exact public-guide fingerprints after integration;
    document-tamper, privacy, governance and release-contract regressions pass.
  - Existing immutable releases and website activation are unchanged. Integration
    does not constitute a new release or native desktop certification.
- # Restrict and own the optional ConPTY library

  - Load the optional ConPTY library only beside the application, with dependency searches limited to that directory and the Windows system directory.
  - Keep each acquired module reference alive through pseudoconsole close, then release it; failed export resolution and failed creation also release their references.
  - Preserve the Windows inbox fallback and existing launch validation. Native isolated fixtures cover discovery, dependencies, partial exports, repeated lifetimes, and invalid images.
- # Fix cache cleanup leases and traversal limits

  - Keep cache cleanup admission and acquired native leases held through deletion so concurrent cache users cannot enter after eligibility checks.
  - Preserve active cache users, reject concurrent collectors, and release locks on errors; dry runs remain read-only.
  - Enforce file, discovered-directory, lease-entry, and retained-handle limits while scanning, before materializing directory contents.
  - Add isolated temporary-fixture and native-process regressions for cleanup races, bounded traversal, and failure recovery.
- # Preserve channel notifications during first registration

  - Publish the receiver readiness handle before inspecting pending notifications, using paired atomic fences so a racing sender or last-sender disconnect cannot leave the poller asleep.
  - Keep the existing queue, native poller, ownership, public API and admission behavior.
  - Cover the first-registration gap with deterministic native poller tests and an independent memory-order model that rejects the original ordering and missing fences.
- Select the repository-pinned Rust compiler consistently in CI and release
  workflows without changing runner-global defaults. Quality cache generations
  now follow the selected compiler; mutation tests reject compiler and cache
  drift, ambiguous selectors and malformed pin files. Release permissions,
  explicit nightly checks and the disabled automatic local pre-push gate are
  unchanged.
- ---
  category: Fixed
  summary: Restored required PR coverage for QA, concurrent-model, and headless image-rendering assurance.
  ---

  The policy and Rust quality jobs now run the feature-test-reinforcement and
  performance-assurance mutations, the QA runner's mutation suite, the
  deterministic Loom channel model, and the existing
  image-rendering/resource-regression gate. The S2 activation stays manual on the
  GitHub-Free/private plan; the free-plan contract explicitly rejects paid-only
  protected environments. Controlled native GPU evidence remains a separate manual
  assurance path.
- Fix passive provider path validation on Linux and macOS by checking the original
  path before normalization removes double slashes or control characters. Add
  regressions for provider, kubeconfig and local-file callers, while preserving
  ordinary local paths.

  Repair the dependency trust gate with a restricted, pinned Bytecode Alliance
  audit import and a reviewed exact-version process-wrap compatibility record.
  Keep the existing dependency versions and all security checks enabled.

  Group Dependabot's main and fuzz Cargo updates so shared manifest changes and
  both lockfiles travel together, including security updates. Add a CI contract
  regression for the coupled workspaces.

  Keep the generated SSH Bash path limit in a local numeric variable so the source
  template also passes ShellCheck without suppressing arithmetic warnings.

  Correct Linux regression fixtures to require Windows home hints only on Windows
  and accept an already-stopped native table fixture during cleanup. Keep the
  table contents, readiness and bounded worker-join assertions intact.
- Install the existing pinned Python YAML dependency in every workflow job that
  runs workspace tests, coverage or full QA, including release preflight. Each
  job now installs it after selecting Python and before running policy checks.
  Add a workflow regression that rejects missing, late or conditional installs
  instead of relying on packages preinstalled on a runner or in a different job.
- Close confirmation now replaces covered overlay graphics and labels, keeping its
  card and buttons opaque over Customizations, Settings, search, and other panels.
  Cancel preserves the covered editor. The Welcome screen uses the same dialog,
  and covered tab-name editors and hints no longer intercept confirmation input.

  Regression coverage includes modal text replacement, repeated open/cancel,
  keyboard priority, and native Windows card/button pixel checks with GPU and CPU
  renderers. Native macOS and Linux confirmation rendering remains unverified.
- Fixed CMD prompts losing the input marker when identity metadata exceeded CMD's
  prompt-format limit. A bounded session-local identity reference preserves the
  prompt and restores the correct context after nested shells return, including
  long Unicode identities and directory changes.
- # Keep color selection ready for keyboard actions

  Choosing a suggested or favorite color now focuses Apply instead of selecting the
  hex input. A or Enter applies the draft, Escape cancels, and R requests Reset.
  Typing, paste and delayed IME events cannot overwrite a chosen color until the
  user explicitly focuses the input. The shared editor preserves this behavior
  across customization, theme, profile, extension and tab-color hosts. Regression
  coverage includes keyboard and pointer selection, alpha colors, resize, favorites
  refresh, repeat protection and native Linux/Windows/macOS input scenarios.
- Fixed a cancellation-ordering race in the existing disabled component host.
  Invocation-local deadlines survive epoch ticks before worker startup, shared
  engine ticks do not cancel unrelated calls, and watchdog cleanup covers worker
  failure. Added real-runtime isolation and lifecycle regressions. This source
  correction does not enable component execution or change release authorization.
  Full local QA explicitly runs bounded all-feature host tests without overwriting
  the workspace JUnit report; a host failure is a required QA failure.
- # Fix configuration startup and initial creation

  - Validate complete configured environment batches before startup mutation or new session launch, preserving Unicode, empty values and embedded equals signs.
  - Reject malformed global and platform environment overrides before publishing a replacement configuration.
  - Stage complete starter configuration files and publish without overwriting existing files, returning explicit creation, existing-file and failure outcomes.
  - Replace shared configuration and theme test paths with individually owned temporary directories and automatic cleanup.

  Welcome configuration creation runs through one application-owned bounded worker.
  Repeated Enter and another window's request cannot queue duplicate publication;
  late results are rejected after route replacement, closure, or cancellation.
  The initiating Enter remains consumed through release even if creation completes
  immediately. The existing Welcome action displays creation progress, and final
  shutdown gives the worker a finite completion budget. Already-entered filesystem
  publication can finish after cancellation without changing an obsolete route.
  Missing default configuration roots produce a content-free creation error.
- Respect configured terminal palettes during construction and reload, resolve the active platform theme before loading its colors, and prepare complete adaptive palettes before publishing a configuration candidate. Keep the product palette as a default and preserve existing theme merge and session color override behavior.
- Restores complete retained prompt context after very small Windows panes grow.
  The viewport follows existing prompt rows while native cursor/input coordinates
  stay unchanged. Manual scrollback and alternate screens keep their own behavior.
- Fix passive context tags to use the active shell's bounded location and user
  metadata. Native Windows PowerShell publishes Kubernetes home candidates without
  filesystem checks on the prompt path; guest sessions cannot select host provider
  context as a fallback. Preserve bounded configuration parsing and explicit opt-out,
  and test candidate changes, clearing, invalid input, and cached native frames.
- # Consistent terminal caption controls

  Automexia now uses its customizable caption controls by default on Linux and
  macOS as well as Windows. macOS retains its native resizable frame. Explicit
  native-decoration choices remain supported, and reloads retain the existing
  window’s control ownership while applying appearance edits live.

  Tab layout no longer reserves space for absent caption controls or hidden macOS
  traffic lights. Invalid pointer positions cannot trigger window actions, and
  unsupported manual resizing no longer swallows macOS input. Regression coverage
  includes default/explicit frames, live reload, scale-invariant caption hit targets,
  and isolated Wayland session/UI scenarios alongside X11 and AppKit.

  Drawing and input now share header visibility when a single tab is hidden.
  Native screenshot fixtures use synthetic prompts and account labels, with a
  capture check that rejects identifying shell output.

  Custom caption buttons now expose bounded native accessibility actions with current-frame validation and ordinary close confirmation.

  Coalesced continuation markers retain the current prompt start without claiming
  stale or foreign generations. Native regression probes now wait for complete
  theme/tag presentation, exercise keyboard theme preview, and retain only bounded
  numeric diagnostics. The prompt benchmark asserts that fragmented native-console
  markers produce exactly one start row.

  The optional terminal-core window bridge now forwards selected Linux display
  backends without activating windowing for headless embedders. CI checks the core
  in isolation so workspace feature unification cannot hide a broken backend.

  Fish 4 native prompt markers now coexist with identified context rows without
  replacing their owner or counting command completion twice. Native caption
  probes handle initially maximized desktops and require a fresh transition whose
  presented bounds match the owned native window. Mouse probes also wait for the
  exact caption button under the native hit-test point before sending input.
  Repeated CPU and Metal scenarios cover resize event ordering before subsequent
  pointer or accessibility actions.
- Declare the existing base64 encoder for cross-platform metadata regressions. Initialize palette, environment, and settings fixtures directly so strict static checks retain their coverage.
- Preserve saved extension choices when package inventory is uninitialized or
  unavailable. Confirmed uninstall also removes choices from an active temporary
  restore snapshot, while the existing preview guard keeps saved files unchanged.

  Extension updates can reclaim retired options when a new edit reaches the saved
  choice limit while preserving current controls and other extensions. Feature and
  package resets clear only their own choices, including retired controls.

  Customizations now reports asynchronous package loading and failures, with a
  reopen-to-retry hint that preserves save errors, field drafts and reset feedback.
  Regression coverage includes repeated Reset, closing/reopening the sheet,
  inventory failure/recovery and Restore saved without changing saved files.
- Customization previews now support **E** to enter selection directly and
  **Tab / Shift+Tab** to cycle within the preview. Opening a tag or color's controls
  leaves selection mode; **E** returns to the preview and **Esc** returns to shared
  controls. Search, value editors, and IME retain their input ownership.
- Fix customization input ownership when switching numeric fields, touch scrolling,
  IME cancellation, and clipped numeric editors. Support field selection, copy and
  safe cut through the existing clipboard owner. Align font and table previews with
  effective settings, clarify scoped reset labels, restore omitted default tags,
  and retain save-failure feedback when reopening Settings or Customizations.
- Declare the private renderer benchmark's existing source path explicitly so
  Dependabot can resolve the workspace from manifests alone. Keep the single
  benchmark target and all runtime-target restrictions intact. Add a real Cargo
  regression for the updater's synthetic source layout and enforce the exact
  benchmark path in the source-scanning policy.
- DevOps detection now hides its tags in both the customization preview and terminal.
  Hidden tags leave preview keyboard navigation, and re-enabling detection restores
  saved tag choices without resetting their appearance or individual enabled state.
- # Documentation anchor evidence

  Documentation checks no longer accept headings inside fenced examples as
  reference evidence. Repeated headings and naturally suffixed titles receive
  distinct anchors. Independent fixtures cover both collision orders and actual
  missing-reference rejection by the production consumers.

  Repeated references parse a target only once per repository validation. A new
  validation reads current bytes, so this cache cannot conceal stale references.
- # Preserve committed extension inventory after storage failures

  The package store now validates bounded candidate state and checked revisions
  before mutation, publishes memory only after an acknowledged write, and reports
  recovery required after uncertain filesystem outcomes. Recovery rejects identity
  mismatches and invalidates stale revisions when membership changes. Persisted
  state remains schema v1; recovered inventory does not grant Settings trust.
- # Verified Rust compiler selection

  CI and release builds explicitly select the repository-pinned compiler and
  verify both rustc and Cargo before use. Compiler cache labels match that pin,
  and the minimum supported Rust version has an explicit locked workspace check.
  Workflow mutation and bounded process-probe tests guard drift and ignored
  failures. This changes contributor assurance, not terminal runtime behavior,
  dependencies, published package versions or release activation.
  Native compiler jobs explicitly bootstrap compatible Python. Full-history
  secret scanning retains only reviewed exact historical false positives, with
  real scanner regressions against new secrets in those same paths.
- Fixed native listing corruption during extreme mixed-width/height resizing.
  Live rows reflow before height reduction, native blank fill no longer displaces
  the cursor, and historical continuation fragments keep their soft-wrap identity.
  Added live WSL mixed-file listing campaigns, deterministic native replays,
  exact restored-row pixel checks and a correctness-checked extreme resize benchmark.
  Native desktop, GPU-driver and assistive-technology validation remain separate
  from process and controlled CPU-raster evidence.
- # Generic inline-table reconstruction and diagnostics

  Preserve blank soft-wrap segments in bounded display serialization without an
  unused clipboard allocation. Add conservative schema-aware sparse-row admission,
  explicit capture/fallback diagnostics, bounded model attempts, and coherent
  surface publication. Add initial-width, chunking, mapping, resource and native
  transport regression tests, retaining existing model and renderer tests.

  No command-specific schemas, extra workers, dependencies, or guessed hard-line
  joins are introduced. Native and performance evidence must be collected on the
  target build; see [verification and limits](docs/INLINE-TABLE-PIPELINE.md).
- Recognize sparse first rows, aligned single-space text records, and right-aligned numeric fields in generic header tables. Reuse one bounded table-model admission helper for inline presentation and the focused viewer, retain every supported sparse row, and stop optional cloning when detection budgets are exhausted. Preserve original terminal text, styles, selection and ambiguous-prose fallback.
- ---
  category: Fixed
  summary: Hardened Ghostty nightly-fuzz assurance against workflow-format drift.
  ---

  The Ghostty assurance checker now parses the nightly fuzz matrix instead of
  matching one serialization of it. It verifies all three relevant fuzz targets
  and reports their truthful count, while mutation coverage rejects removal of
  any target.
- The Connection Hub's "Choose SSH configuration files" dialog now opens in your
  `.ssh` folder when it exists, instead of an arbitrary folder where `.ssh` is
  hidden by most file choosers. The folder is only the dialog's starting point:
  Automexia reads nothing from it, you still choose and review every file, and the dialog
  keeps its normal starting folder on machines with no home or no `.ssh` folder. A
  test covers a missing home, a missing `.ssh`, a file named `.ssh`, and a real
  folder.
- The Connection Hub's footer now lists the keys that work in the view you are in
  instead of always saying "Esc / Backspace / Alt+Left: back". The connection list
  shows the search, grouping, favorites, recent, source and tag keys that were
  previously documented only in the user guide; search, host entry, tag editing,
  file review, workspaces, providers and the connection review each show their own
  keys, and an unavailable approval is never advertised. The hint shortens itself on
  narrow windows. The command palette now lists the Hub as "Connection Hub" rather
  than "Connection Hub (read-only)", because the Hub also edits saved connections,
  vaults, favorites and tags.
- # Preserve Connection Hub text clusters

  Connection Hub label truncation and review-text wrapping now use the shared
  grapheme boundary helper, keeping accents, joined emoji and flags intact.
  Existing ASCII, whitespace and extra-ellipsis behavior is retained. Wrapping
  preserves the exact source bytes, and underlying connection/review data remains
  unchanged. Font measurement and pixel fitting remain separate renderer contracts.
- Fix command-output highlighting controls and separate Kubernetes status colors
  from general log coloring. Each has independent controls and preview editing;
  command backgrounds preserve status, ANSI, selection and inline-table colors.
  Existing private preferences migrate without changing user configuration files.
- # Bordered inline header tables

  Recognized header tables gain borders and per-cell wrapping in narrow panes,
  with aligned row heights and complete grapheme boundaries. Source colours,
  selection and clipboard text remain terminal-owned; generated borders and line
  breaks do not alter the VT grid or original output. The focused table viewer
  remains available.

  Recognition handles whitespace, Markdown and ASCII/Unicode frames, with typed or
  ruled headers independent of command names. Contextual text shaping and wide-cell
  selection stay within the shared cell geometry. Recognition and expansion are bounded. Unsupported text, program modes or
  geometry retain ordinary terminal presentation. Model and integration checks
  are separate from native desktop and assistive-technology evidence; integration
  tests exercise actual parser-created output and font glyphs.
- # Preserve metadata isolation during integration

  - Require a real begin marker before accepting a completed shell metadata frame.
  - Keep live tags and prompt history isolated when a metadata owner changes sessions.
  - Retain the current table pipeline and worker cleanup checks alongside SSH planning tests. Enhanced SSH execution remains disabled.
- Keep verification and disposable fuzz intermediate artifacts inside their actual cleanup owner even when Cargo configuration or inherited environment selects another build directory. Reuse the existing Cargo command adapter, retain bounded fuzz execution and logical diagnostics, and add command-environment and WSL script regressions.
- # Deny Kitty external resource access without application permission

  - Reject file, temporary-file, and shared-memory image transfers and queries with a permission error before decoding resource names or retaining chunks.
  - Remove native file access, shared-memory mapping, and temporary deletion from the terminal parser, and omit resource-content previews from parser logs.
  - Preserve inline images, quiet replies, transfer isolation, and recovery after rejection. External transports remain unavailable pending a separately validated application consent broker.
- # Bound Kitty image transfer allocation

  - Reject oversized image-size declarations before payload decoding and stop reserving memory for bytes that have not arrived.
  - Accumulate received chunks with checked byte limits and fallible capacity growth, preserving padded chunks, first-chunk metadata, and quiet replies.
  - Retire only the rejected transfer so unrelated pending images and subsequent valid uploads remain usable.
- Fix conventional WSL kubeconfig discovery without falling back to the Windows
  host's cluster. Bound guest filesystem reads in an application-owned helper,
  replace order-sensitive YAML scanning, and show clean namespace-only labels with
  a larger Kubernetes icon. Add cached, bounded local path hints for Bash, Zsh,
  Fish and PowerShell, with explicit clearing and opt-out. Keep hints out of generic
  serialization/debug output; reject native network/device paths. Add parser,
  native shell/kubectl, helper lifecycle, VT, glyph raster and benchmark coverage.
  Reduce badge-loading delays by preserving discovery across title-only changes,
  showing known shell identity immediately and publishing initial Git context before
  WSL Kubernetes reads finish. Preserve visible namespaces during periodic refresh.
  Replace Zsh full-PATH command-table probes with targeted native executable lookup.
- Show Kubernetes namespace tags without an appended question mark or corner status
  dot in local and SSH sessions. Preserve the tag's customization, accessible
  configured-context description, freshness metadata and passive context updates.
- # Fix live inline-table discovery

  - Prioritize recent table blocks so older output cannot exhaust sparse-row
    admission before newly printed tables are examined.
  - Recover verified, soft-wrapped headers and frame rules for long live output
    within the existing history, copy and model budgets.
  - Add incremental, narrow-pane, history-pressure and interactive WSL prompt
    regression coverage without depending on command names or window resizing.
  - Recognize row-labelled numeric tables with a blank first header cell, including
    Linux memory summaries and device inventories, without dropping their headers
    or sparse continuation rows. The shared detector has no distribution gate.
  - Exercise live table toggles against existing output in native Bash, Zsh and
    Fish sessions, retaining source text and command identity.
  - Keep lightweight output customizations in the resolved window base so switching
    panes or tabs cannot silently revert inline tables and related settings.
- Responsive labels now retain whole graphemes and use the actual drawing font,
  style and scale when fitting their visible width. Fitting preserves original
  editable values and whitespace, rejects invalid geometry, and bounds source
  inspection, retained boundaries and measurement probes. Regression coverage
  includes the previously overflowing rounded-font case, partial Unicode context,
  exact prepared-font CPU rasters and independent resource ceilings.
  Candidate measurements reuse capped storage and short boundary lists stay inline;
  literal probe traces and capacity-transition tests preserve the measured result.
- Fixed menu Back navigation across Customizations, themes, profiles, Quick Actions,
  Connection Hub and table views. Alt+Left and Backspace outside text fields follow
  the existing cancellation and parent-page flow, preserve the invoking command
  menu, and reject held-key navigation after dismissal. Shortcut hints use themed
  colours and responsive wrapping. Forward Delete retains its editing/removal role.
- # Fix merged assurance inventories

  - Reconcile the documentation coverage sentinel with the reviewed Automexia CLI command registry.
  - Reconcile the feature-assurance benchmark sentinel with the merged text-compaction and semantic-table benchmarks.
  - Restore the previously reviewed YAML and layout dependency generations rather than broadening supply-chain trust.
  - Align corcovado's direct Windows types with miow's exact windows-sys generation so clean builds cannot mix nominally incompatible Win32 structures.
  - Isolate the hostile-Zsh-completion regression from unrelated latency sampling so host contention cannot masquerade as a completion security failure.
  - Retain explicit inventory assertions so future parser or discovery regressions fail closed.
- # Linux download and publication privacy

  Scope: keep six Linux package choices prominent, retain verification and legal
  resources, and keep complete build inventories outside the public bundle.
  Existing immutable releases and the website activation seal must not change.

  Ownership: extend the existing release tooling and website download component.
  This is neither terminal-core behavior nor an extension; no runtime dependency,
  credential permission, packaging license, or product hot path changes.

  Evidence ledger before implementation:

  - Partially done: Linux download choices exist, alongside planned-platform cards.
  - Fully done: signature, checksum, package identity and immutable-release checks.
  - Partially done: SBOM path checks exist but full inventories are still uploaded.
  - Not done: an exact reviewed-document allowlist and minimal manifest contract.

  Implementation: add a versioned minimal contract, preserve legacy verification
  only for the pinned first release, validate private SBOMs without public copies,
  and reject unreviewed documents and unknown metadata before signing/upload.
  Prefer explicit allowlists over attempting to redact arbitrary inventory prose.

  Acceptance tests: both manifest versions; six primary Linux links; keyboard and
  no-JavaScript verification links; narrow/wide layouts; extra inventory files;
  unknown/nested keys; private-like paths and identifiers; altered notices even
  after checksums are rebuilt; exact workflow ordering and cleanup. Required
  notices and package license obligations remain; privacy is not a license waiver.

  Current evidence: 48 distribution tests passed in WSL, including real Minisign
  with an ephemeral test key; 19 shared release-trust tests, the free/private CI
  contract, 16 reinforcement mutations, 15 S1 mutations, and structured repository
  validation passed. Website production build, offline verifier mutations and
  dependency audit passed; mobile/desktop frames were inspected. The full QA and
  final browser/performance results belong to the exact-state task handoff.

  Implementation status: local behavior is implemented; hosted publication, real
  signed candidate verification, package license/source-offer review and website
  deployment remain external. No remote writes were requested or performed.
- # Native operating-system information tags

  Native Linux distributions, including Linux Mint and LMDE, now publish an OS
  information tag without requiring WSL or the DevOps extension. Shared, bounded
  os-release parsing supports unfamiliar distribution names, caches discovery per
  shell and falls back to the host OS. macOS/BSD identity and PowerShell on Unix
  use the same display path. WSL launch metadata remains separate.

  Existing tag IDs, colors and visibility are retained. Optional prompt metadata
  clears across nested shells, stale provider OS tags cannot duplicate the core tag,
  and full OS names remain available to accessibility. Regression coverage includes
  parser fixtures, shell publishers, installation layouts, frame admission, core
  projection and native Unix UI checks.

  The OS setting uses a compact, platform-neutral label; measured preview-column
  coverage prevents truncation at fractional display scales.

  The tag preview measures labels before choosing its column count, preserving
  readability at larger interface fonts. Reviewed references retain exact pixel
  comparisons across themes and scales.
- # Preserve native table output through shrink and restore

  - Match ConPTY hard-line padding semantics in the existing core reflow owner,
    preserving forced wraps, cursor distance, text extras and Unix whitespace.
  - Add long-table real-shell/worker fixtures, duplicate checks, byte-fragmented
    native repaint and boundary/Unicode/colour regressions.
  - Replace CMD's screen-moving acknowledgment with a non-echoing probe, verify
    its cursor/row invariance without resize, and retain separate Enter coverage.
  - Include native integration binaries in default resize stress with exact
    dispatch, failure-propagation and mutation tests.
  - Release ConPTY caller pipe handles and failed-startup resources; check exact
    native handle recovery across fully joined successful and failed launches.
  - Parse pending output before native EOF when resizing holds the terminal lock;
    preserve unrelated I/O errors and independent child-exit verification.
  - Label grid-only benchmarks accurately and add per-iteration table-content and
    history-bound oracles. Native desktop validation remains a separate gate.
- Operational status colours now distinguish completed/stopped workloads from
  ready services. Kubernetes `0/1 Completed` and clean container exits use cyan;
  fully ready/healthy resources use green, transitional states amber, and explicit
  failures red. Status fields take precedence over incidental resource names.

  Condition polarity, init failures, container health/paused states and mixed
  failure summaries have regression coverage. Literal output, application ANSI,
  selection/copy and configured colours remain unchanged. No new dependency or
  background work is introduced. Native desktop visual assurance remains separate
  from the controlled parser/grid/CPU tests.
- Fixed completed-command backgrounds disappearing behind colored terminal text
  and ordinary inline tables. Empty rows no longer receive stray highlight bands.
  Kubernetes, enabled log colors, explicit ANSI backgrounds and selections retain
  their own styling. Added a directly editable background opacity percentage to
  each command and status color's preview controls, using existing saved colors.
  Corrected single-pane coordinates and fractional-scale comparisons so the last
  table row receives its command tint consistently.
- Completed output highlights now use subtle separated row bands, improving table
  readability for Kubernetes and other commands. Text, alignment, copying and
  selection remain on the original terminal grid; no blank output lines are added.
  The existing completion pulse, reduced-motion behavior and prompt gutter remain.
  Regression coverage includes parser-created tables, resize/scroll projection,
  retained copy bytes, bounded geometry, exact gap coverage and renderer benchmarks.
- Include the synchronous `amx` launcher and suggestion helper alongside Automexia
  in every installer, portable archive, and macOS universal app. Preserve all
  runtime executables through release staging, signing, and final verification.
  Fail before replacing portable staging when a required input is missing, and
  prevent cargo-packager from rebuilding supplied signed executables.
  Attach the existing Windows product/version resources to the standalone `amx`
  launcher, which does not link the application library that carries them.

  Add archive-content and release-pipeline regressions, expand native package
  smoke checks to companion installation and removal, and synchronize the fuzz
  lockfile with the workspace's existing dependency requirements.
- Remove only the exited session from a parked workspace, preserving healthy
  split panes and pane-local tabs. Reconcile current window geometry and refresh
  font metrics before restoring visibility. Add exact-channel, owner-cleanup,
  mixed-topology and invalid-geometry regression coverage.
- # Preserve pending pane redraws

  - Retain pane damage when rendering is suppressed for an unfocused or hidden
    window, so returning to it refreshes every affected pane without a resize or
    additional shell output.
  - Cover suppression, restored panes, visible updates and obsolete routes in the
    shared redraw decision tests.
- ---
  category: Fixed
  summary: Aligned image-decoder fuzz assurance with the pinned nightly toolchain.
  ---

  The architecture contract now verifies the reviewed nightly-2026-08-25 commands
  used by the workflow instead of accepting an unpinned nightly alias.
- ---
  kind: Fixed
  component: shell-integration
  ---

  Keep PowerShell integration in the interactive session after application startup,
  preventing repeated fallback prompts and preserving its input, prompt metadata,
  completion, and nested CMD helpers. Development and executable launches share
  the fix; explicit commands and execution-policy fallback retain native behavior.
- Customization pages show E to edit the preview in their footer, including item
  controls and saved states. A single compact preview header replaces repeated
  instructions, with readable shortcut colors and an Edit/Done button. Save and
  loading feedback remains visible. Tag and output-color selection keep the same
  keyboard, mouse and settings owners.
- Keep prompt context history and pending refresh state with each open session when focus moves between panes or tabs. Hidden tabs retain their own tags, while closing a session removes its renderer state. Publish framed shell identity and location hints together after the complete update arrives, preserving compatibility with older unframed shell integrations.
- Prevent incomplete session-owned Kubernetes location metadata from borrowing the application's KUBECONFIG. Preserve explicit empty AWS profile and region selections so saved configuration or secondary aliases cannot silently restore a different selection. Add process-isolated regression tests and retain legacy and valid-alias compatibility controls.
- Keep Linux release SBOM scratch private, pin the observed generator, and require
  bounded privacy and semantic validation before signing. Normalize only approved
  scan locations while preserving dependency, license and hashed-file evidence;
  reject incomplete graphs and unsafe metadata. Published immutable assets remain
  unchanged. Add CLI, bundle, mutation, resource-boundary and failed-write tests.
- Fixed QA diagnostic redaction for case-folded and escaped workspace/home
  prefixes. Literal-prefix matching keeps workspace labels specific, preserves
  unrelated text and leaves original failed exits unchanged. Fictional fixtures
  and a real failed-subprocess regression cover the disclosure path; output
  limits and source-identity gates are unchanged. This diagnostic correction
  does not resolve the separately recorded intermittent native CMD resize failure.
- Bind local QA evidence to changed source contents rather than a file-status
  list. Fail full QA when its source identity changes or cannot be established;
  bound inventory collection, file hashing and subprocess lifetime. Add
  content-mutation and actual QA-report regression tests.
  Keep report and optional bundle announcements repository-relative; cover both
  successful and failed CLI runs without exposing an absolute checkout location.
- Follow the existing bounded worker cleanup owner in Quick Action assurance instead of requiring a removed application join. Add mutation regressions for connected admission, queued cleanup, cancellation, timeout, and native join acknowledgement, reusing the existing source masking helper.
- # Fix Quick Actions worker retirement

  - Retire the Quick Actions search worker through the existing bounded worker owner so final runtime destruction does not join blocked work on the calling thread.
  - Keep queued callback destruction and native thread-local cleanup within the owned retirement boundary, with bounded explicit acknowledgement and no restart after shutdown.
  - Cancel result and workspace authorization publication atomically with route removal, provider replacement and shutdown, while preserving sibling routes and publishing before completion wakes.
- Preserve retained non-rectangular terminal selection anchors through column
  reflow using bounded tracking in the existing grid owner. Add parser-driven
  Unicode, cropping, eviction and isolation regressions plus a combined deep-history
  resize/copy/snapshot benchmark. Native visual validation remains outstanding.
- Release cached renderer resources when a pane or tab closes. Background tabs,
  inactive pane-local tabs, and parked undo sessions retain their own renderers
  until the existing session owner releases them.
- # Integrate dependency updates without breaking native contracts

  - Update compatible production and fuzz dependencies with locked workspace
    verification; keep the toolchain, capability and publication boundaries.
  - Retain PHF 0.13.1 for the generated Unicode table. The proposed 0.14 runtime
    compiled but failed the actual variation-lookup regression. An exact pin and
    all 708 entry checks, with invalid-key cases, prevent that silent mismatch.
  - Preserve calloop 0.13 and sctk-adwaita 0.10.1 with the existing Smithay 0.19
    adapter. Adwaita 0.12 consumes Smithay 0.21 types and is not an independent
    version-only upgrade. No unsupported native windowing migration is implied.
  - A passing host check is not native Linux/macOS, desktop, or release evidence.
  - Preserve the reviewed WIT/WAT parser generation with Wasmtime. The existing
    ecosystem gate rejected the grouped parser jump; it remains enforced rather
    than relaxing an accepted sandbox/tooling contract during branch cleanup.
  - Keep one reviewed compression and font-parser generation: Flate2 1.1.9 shares
    miniz_oxide 0.8 with PNG, and Skrifa 0.44 shares its parser with Swash. Full QA
    rejected the duplicate generations introduced by the proposed upgrades; the
    dependency policy remains unchanged and both lockfiles retain one owner.
- Queue paste as one bounded transaction for its captured terminal. Secondary
  clipboard clicks now target the pane under the pointer without clearing a
  selection before copy/paste resolution. Reject stale destinations and text over
  1 MiB with a content-free warning. Add exact-byte, ownership and boundary tests;
  native graphical clipboard validation remains outstanding.
- ---
  category: Fixed
  summary: Restored the canonical cold-build reproducibility contract to the stable-release workflow.
  ---

  The Linux x64 and ARM64 release checks now run the maintained isolated-source
  reproducibility script and retain a per-architecture evidence receipt. Runtime
  trust mutation coverage rejects a future replacement of that canonical contract.
- # Deterministic S1 assurance fixtures

  S1 mutation tests no longer compare fixed synthetic evidence with the live
  calendar. The shared fixture helper supplies an explicit UTC clock and verifies
  its valid baseline before mutation. New regressions cover clock independence,
  exact freshness/skew limits, review ordering and live-clock stale rejection.
  Production evidence freshness and native release requirements are unchanged.
- Keep retained scrollback content anchored during width and height changes using
  the existing bounded grid reflow owner. Add parser-to-snapshot, selection,
  alternate-screen and eviction regressions plus a scrolled deep-history benchmark.
  Native redraw, pixel and accessibility validation remain separate requirements.
- Reject extra OSC SetUserVar parameters before decoding or changing metadata provenance. Retain supported terminators and encodings, add allocation and fragmentation regressions, and compare final metadata provenance in the existing bounded VT fuzz target.
- Admit only complete, fresh shell metadata frames before publishing live context or scheduling discovery. Preserve admitted prompt history during pending updates, suppress invalid live metadata, and prevent incomplete facts from selecting or seeding cloned panes. Bound discovery leases to the existing PTY session ceiling, reject stale results across retirement, and retain parked-tab history until its session is discarded.
- Restore shell-owned Ctrl+R and Ctrl+D in current source defaults. Keep clone
  actions discoverable and explicitly rebindable without rewriting user settings,
  and show configured clone bindings instead of stale built-in labels.
- Recognize PowerShell hosts by their exact executable basename and load session integration only for recognized interactive options. Consume option values literally and preserve explicit commands, scripts, noninteractive/server modes, unknown options, and missing values. Retain banner suppression, argument order, session scope, execution-policy fallback, and configured Unix arguments.
- # Bounded full suggestion semantics

  Suggestion labels reuse the shared whitespace-preserving grapheme helper.
  Visually shortened labels retain full bounded accessibility and insertion text;
  generated ellipses cannot inherit candidate match highlighting. Projection rejects
  over-limit presentation input before copying it. Keyboard and pointer acceptance
  retain exact editor replacement bytes and do not execute a command or activate
  the disabled preview.
- # Preserve terminal parsing across malformed and fragmented input

  - Reject invalid OSC color widths and non-hexadecimal components before arithmetic, preserving all supported color precisions.
  - Ignore overflowing DCS headers without activating Sixel, capability queries, or synchronized updates, and recover for subsequent valid commands.
  - Preserve control dispatch and following printable text when UTF-8 characters arrive across reads, including repeat-character behavior.
- Integrated CMD, Bash and Zsh now accent plain command names and options while
  typing, including wrapped input. Native syntax styles, selections and output
  colors retain their existing behavior. No shell input or saved settings change.
- # Refresh UI text when the configured font changes

  The existing font-reload boundary now refreshes immediate-mode labels as well
  as terminal text. It clears stale font-derived measurements, glyph slots and
  queued labels while retaining backend allocations and scale. Tests compare
  repeated prepared-font replacements with fresh CPU pixels and measurements;
  the text benchmark covers replacement and full-owner reconstruction separately.
- # Fix Unix PTY launch boundaries

  - Validate account lookup status, result identity, bounded string storage, and Unicode before using native account data; stop buffer growth at an explicit limit.
  - Read PTY names through caller-owned platform buffers and return errors for invalid descriptors or malformed names.
  - Own both PTY descriptors immediately after creation and release them when command preparation or spawning fails.
  - Reuse the transactional process launcher for the existing fork entry point while preserving its inherited environment, arguments, and macOS bare-shell login convention.
  - Register child-exit signals before launching and preserve mapped standard streams when the parent starts with closed standard descriptors.
- Raise the disabled component host's minimum Wasmtime version to 48.0.3 and refresh its lockfile to address the published fuel-accounting and dynamic-value allocation advisories. Preserve miow's existing windows-sys 0.60.2 resolution, since selecting 0.61 introduces incompatible Win32 handle types in corcovado. Keep component execution disabled, the existing fuel and epoch limits, and the same host API. The patch-level update has no persistence migration; rollback to 48.0.1 would restore the known vulnerable dependency and is disallowed by the dependency audit.
- # Dismiss closing windows before cleanup waits

  Confirmed close and Quit now dismiss their native windows before route/service
  cleanup. Quit no longer waits on a shared service before reaching the application
  shutdown owner. Native process cleanup and its safety budgets remain intact.

  Windows PTY shutdown drains output even after a full bounded buffer loses its
  consumer. Live reads preserve final buffered output before EOF. Native pipe and
  ConPTY regressions, close-order mutation tests and a separate desktop-dismissal
  ceiling cover these paths. Unexecuted desktop/platform evidence remains external.
- # Preserve long output through the Windows console transport

  - Include a pinned Microsoft console runtime in Windows development builds and
    packages through the existing owned loader.
  - Verify vendor hashes, architectures, signatures and software inventory without
    adding downloads or discovery to terminal operation.
  - Exercise long, overflowing records through the packaged transport, including
    direct and nested WSL, while retaining the older transport as a diagnostic path.
- # Bound Windows launch preparation before copying

  - Validate the entire quoted command, including escaping, argument separators, Unicode units, and the final terminator, before allocating its command-line buffers.
  - Reject oversized or malformed explicit environment batches before copying wide entries or reading the inherited environment.
  - Preserve existing Windows argument quoting, ordinal environment ordering, last-override behavior, and native resource limits.
- # Fix Windows pipe buffer ownership

  - Use safe shared storage for the bounded Windows PTY pipe buffer.
  - Preserve exact byte order and partial transfers, including zero-capacity operations.
  - Cover wraparound, saturation, independent FIFO behavior and joined cross-thread endpoint cleanup.
- # Register the Windows event-loop wake before creating its target

  Initialize the existing user-event message identifier before creating the Windows
  event target. A registration failure now returns the established startup error
  without allocating a target window, and later worker completion wakes use the
  cached identifier. Other internal message identities retain their existing policy.
- Command context and completion labels share a wrapping layout in narrow panes.
  Extra information lines use display-only space, with matching cursor, selection,
  scrolling and image coordinates. Native terminal rows and copied output remain
  unchanged. Wider panes restore the single-row layout when the labels fit.
- Fixed WSL/ConPTY resize corruption that discarded table column spacing at the
  scrollback boundary or repainted over adjacent text at an exact cursor margin.
  Copying wrapped blank fragments now preserves gaps without adding newlines.

  Added real WSL listing, queued resize, narrow-pane, retained-selection, exact CPU
  pixel and correctness-checked benchmark coverage. Other native desktop and
  architecture validation remains separate; no shell command is replayed.
- Programs can raise desktop notifications through output (OSC 9 and OSC 777)
  only while their window is unfocused. Settings > Terminal > Program
  notifications, or `from-output = false` in the `[notifications]` table, turns
  them off.
- Integrated command input uses different theme colors for command names, flags,
  arguments and shell syntax. Multiline commands keep their colors after
  submission when the shell marks them as input.
- APT downloads, transfer summaries, dpkg progress, and tzdata reports use
  distinct text colors for phases, package names, versions, and measurements.
  Repository URLs and previous versions use a subtler accent. Terminal output
  colors controls this highlighting in local, WSL and remote sessions. The
  renderer preserves application ANSI styles and the original terminal text.
- Fonts now offers a searchable installed-font list with live terminal preview,
  visible selection, keyboard navigation and explicit Apply/Cancel. Native font
  discovery and preview preparation share one bounded worker; rapid browsing rejects
  stale loads and never saves until Apply. Refresh detects newly installed fonts.
  Shared UI text now snaps bitmap glyph placement to physical pixels, preventing
  GPU atlas-edge artifacts at fractional positions and display scales.
- ### Improved

  - Keyboard hyperlinks now support Tab/arrow navigation, exact destination review,
    explicit Enter activation, copying and Escape. Existing Ctrl+Alt+O hint
    configuration remains authoritative.
  - Fixed history/Unicode/wrapped-link detection, ambiguous labels, duplicate OSC
    anchor fragments and altered explicit URI punctuation. Bound captured state
    and reject stale/unsafe default-open targets without logging private targets.
- Keyboard navigation now reveals complete Settings and customization rows,
  including wrapped labels and help text. Rows taller than the available space
  keep their control reachable. Connections Hub also keeps selected connections,
  workspaces and providers visible when its card fits fewer rows than the catalog
  projection, with matching pointer targets. Regression tests cover paging,
  repeated keys, resizing, font/theme lists and returning from mouse scrolling;
  correctness-checked microbenchmarks cover settings paint and hub layout.
- # Bounded typed table host

  - Added bounded typed-table presentation to the authorized semantic-surface host,
    including horizontal viewport geometry, stable resource selection across
    refreshes and rejection of delayed navigation. This source-level foundation
    does not activate a Kubernetes browser or change ordinary terminal output.
- The vendored macOS accessibility adapter now uses the objc2 0.6, objc2-app-kit
  0.3 and objc2-foundation 0.3 bindings, the generation the window layer already
  used, so a view and the adapter that subclasses it share one set of
  Objective-C bindings. Class names, selectors, ownership and the bounded value,
  range and geometry checks are unchanged, and every node method still treats a
  panic as fatal instead of unwinding into AppKit. The `objc2` and
  `objc2-app-kit` Dependabot updates no longer wait for this migration.
- Skip the command palette's list scoring for pointer movement outside the
  palette panel, and avoid a string allocation per probe when the search
  overlay shortens a long query. Behaviour is unchanged; a regression test
  covers pointer movement outside the panel.
- Polish Settings and Customizations with compact navigation rows, responsive
  inline controls, quieter rounded surfaces, and consistent shortcut buttons.
  Reset and restore confirmations fit their content while keeping explicit
  confirmation, keyboard navigation, and saved-setting behavior unchanged.
- # Polish the look of inline tables

  Inline tables now have a quieter, cleaner default look that follows every
  theme. The header is bold on a soft band with a clear rule beneath it, rows
  alternate softly, the frame is faint and column rules are off. Between-row
  hairlines return automatically when alternating rows are turned off, and an
  explicit `row-lines`, `column-lines`, `banding` or `header-bold` choice always
  wins. All of this changes only how a table is drawn: the terminal grid, copy,
  selection and scrollback keep the original text.

  The header looks the same whatever its words are, instead of being tinted by
  a status word. File paths (`/srv/app`, `~/notes`, `C:\work`) get their own
  subtle value color, recognized only by an explicit start. Selecting across
  neighbouring cells highlights one continuous band instead of separate
  patches. Rules, stripes and value colors keep their contrast in light and
  dark themes at every display scale.

  Upgrade note: the defaults change only for settings you have not chosen.
  `banding = "none"`, `row-lines = true`, `column-lines = true` and
  `header-bold = false` restore the earlier look.
- Prepare `0.0.1_alpha` for Automexia's own GitHub Releases, with independent
Windows, Linux and macOS verification. Disable the former separate Linux
publisher and preserve signing, source review and immutable publication gates.

- Fix alpha/native version mappings, desktop packager arguments, final artifact
selection, local tag verification, deterministic portable archives, and public
SBOM validation. Compare all four unsigned runtimes on all six native targets
against both independent builds and the inputs selected for packaging.

- This source change is release preparation, not proof of publication. Windows
Authenticode, Apple Developer ID/notarization, hosted protection, controlled
hardware evidence and final approval still require their own passing evidence.
- # Acknowledge Quick Action saves observed by the file monitor

  Treat publication of the same committed revision and digest as a successful save
  when the monitor has already loaded it. Preserve later diagnostics and continue
  to reject conflicting or older snapshots. Add deterministic real-store race and
  negative tests for the failure exposed by the repository gate.
- # Visual Quick Actions and reviewed workflows

  Add keyboard-first creation, editing, duplication and confirmed deletion using
  the existing validated action store and asynchronous worker. Fix insertion while
  the review palette owns focus, report clipboard/save failures, reject stale
  reviews, and preserve conflicting drafts as copies.

  Add explicit review and Run for bounded, ordered, shell-integrated workflows,
  with full-command inspection, configurable completion/timeout, SSH scope
  transitions, progress, pause, resume and cancellation. Failed or unknown command
  status stops subsequent steps. Reviewed Windows commands follow ConPTY's active
  input protocol; ordinary paste and insert-without-Enter keep their own semantics.
- Saving, discarding or deleting from the editor opened in the manager returns to the
  manager instead of the action center, and the empty state offers starters, import
  and creating one.
- # Explain Quick Actions inside the app

  A new installation no longer shows an unexplained empty Quick Actions list. It
  now says what a Quick Action is and what to do next, and a **How Quick Actions
  work** guide opens inside the list. When actions exist only for another shell,
  the list says so instead of reporting no matches. The editor explains each risk
  level and shell choice as you change them, keeps the highlight on the control you
  toggled or the field you edited, shows the risk as `Read-only`, `Mutating`, `Destructive` or
  `Privileged` instead of an internal name, and reports a failed save with the
  field and the fix rather than a validator code. The guide now gives the real
  `Ctrl+Shift+O` / `Cmd+Shift+O` shortcut, a two-minute quick start, risk levels and
  a missing-action checklist, and the shortcut tables list it.
- Starter actions you added can now be turned off or deleted from Manage saved
  actions, as the guide always said; they open on their own page instead of being
  copied, and **Duplicate to change it** makes an editable copy. Manage saved
  actions shows whether each action is off, a starter, its risk and its shell, an
  action saved for another shell or turned off is explained on a page after the
  save, adding a starter returns to its pack with a confirmation, and an import
  preview names the actions it holds, their risk, and which would replace yours.
  The starter review also shows the whole command.
- Reworked the project README into a branded, scannable product front door with
  accurate availability, trust-boundary, setup, shortcut, and documentation
  guidance.
- Share documentation heading-anchor extraction across repository, feature
  assurance and reinforcement checkers, preserving existing parsing behavior
  with independent characterization and missing-reference regression tests.
- Move grid CPU blending and glyph blits into a private Sugarloaf module without
  changing their pixel rounding or atlas ownership. Add independent literal-pixel,
  actual row/cursor and repeated-storage tests, with real grid-paint benchmarks.
- Isolate the private renderer fitting benchmark in an unpublished, development-only
  workspace package without building the application binary or changing release
  optimization. Preserve production ownership and benchmark cases; enforce target,
  dependency, publication and performance-evidence boundaries with mutation tests.
- # Isolate suggestion label drawing inside the renderer

  Move plain and matched label drawing into a private sibling of the overlay.
  Preserve existing elision, colors, layout, hit targets and activation boundaries.
  Literal text and exact prepared-font CPU characterization plus a directly
  included label-and-description benchmark make subsequent changes reviewable.
- # Give responsive fitting one renderer-local owner

  The existing end/start width helpers now live in one private renderer module.
  Active-font adapters and editable values remain with their current owners.
  Characterization preserves the existing whitespace, marker and scalar-width
  behavior. A directly included helper benchmark supports same-host comparisons
  without exposing a new public runtime API.
- # Shared text boundaries

  The capability-free text owner now exposes borrowed grapheme prefixes and an
  explicit whitespace-preserving label variant. Existing trimmed end/middle
  compaction keeps its output contract without materializing every input cluster.
  Independent Unicode fixtures and a development-only same-host benchmark cover
  the shared mechanics; byte validation and renderer measurement remain separate.
- Refine Automexia application chrome with quieter borders, consistent blue-black
  surfaces, clearer focus and lighter Connection Hub labels. Palette keycaps use
  readable bounded labels. Fix shared text contrast on raised surfaces without
  changing terminal colours, fonts, shortcuts or hit targets. Add independent
  contrast/token and real-font regressions; native visual assurance remains gated.
- Give release downloads readable platform, processor and package names. Add
  labelled links that explain Windows installer/portable choices, the universal
  Mac download, Linux package families and verification files. Preserve existing
  immutable assets and bind new filenames before signing release checksums.
- The Information tags preview now lists the tags directly under the sample
  tags, with a hairline between them, instead of pinning the list to the bottom
  of the panel with an empty hole in between. Category rows end in a drawn
  arrow that looks the same in every font, and the theme gallery's actions use
  the same buttons, with the same keyboard hints, as every other settings page.
  Settings, saved configuration and keyboard behaviour are unchanged.
- Customizations pages now draw every setting row from one shared layout:
  controls share a single right-hand column per page, the origin and scope
  status ("Default · Live") sits on its own line under the help text instead of
  wrapping, select, number and text captions shrink and then wrap instead of
  being cut off, and lists that scroll show a thumb, edge hairlines and faded
  partially visible rows. Setting behaviour, saved configuration and the
  accessible text of every row are unchanged.
- # Shared color picker

  Color settings, theme copies, profiles, extension fields and tab accents share
  suggested swatches, exact custom hex input and a bounded favorite list. Selection
  previews a draft; Apply commits and remembers custom colors. Keyboard navigation,
  accessible labels and opaque/RGBA context rules use the existing native editor.
  Preferences migrate to v12 without rewriting older rollback snapshots.
- Inline tables are now easier to read: columns size to their content, words stay
  whole, rows stay compact, and a value that cannot fit ends with `…` instead of
  breaking mid-token. On narrow panes, long text and paths shrink before short
  identifiers, counts, sizes and ages. The `…` is only drawn, so selecting and
  copying still gives the full original text, and widening the pane restores it.
- Add subtle colors for identifiers, numbers, times and ports or addresses, and
  tint a calm status in its own cell while keeping row-wide tints for alerts.
  Terminal colors and selection keep priority.
- Add `[presentation.tables] overflow` (`"smart"`, `"wrap"`, `"truncate"`) and
  `semantic-colors` to opt out. `overflow = "wrap"` restores the earlier layout.
  Regressions, a property test over widths and a checked benchmark cover
  clipping, copy mapping, colors and resize.
- Inline tables now show every value in full. A value that does not fit its
  column wraps inside its cell instead of ending with `…`: words stay whole, a
  long word such as a registry path or a list of published ports breaks after
  its separators (`/`, `,`, `:`, `-` and similar), and continuation lines stay
  aligned. Column widths are chosen to keep the table short, so one long list
  wraps in its own row while identifiers, ages and statuses keep their width.
  Copying and selecting still give the original text.
- Rename the **Long values** choices to **Show in full** (the default), **Wrap
  anywhere** and **One line, clipped**. `overflow = "truncate"` keeps the compact
  one-line layout with `…` for anyone who prefers it. The stored ids are
  unchanged, so saved preferences and rolling back keep working. The former
  two-line clipping is retired.
- Some tools shorten a value themselves, such as the `COMMAND` column of
  `docker ps`; the user guide now says so and points to `--no-trunc`.
- Store runtime preferences in `user-preferences-v17.toml`. A version-16 file is
  imported without being rewritten, so rolling back to the previous release
  keeps its saved choices. Older versions cannot carry the new table choices.
- # Soften table decoration and improve text readability

  Use subtle theme-derived header and stripe backgrounds, correct inherited text
  contrast on custom fills, and align table glyphs to the terminal font baseline.
  Preserve custom border weights, colors, opacity and semantic/ANSI precedence.
  Cover dense borders, descenders, dark/light native tables and fractional scaling.
- The focused table viewer and **Copy Table Output** now hold a table of up to
  4,096 rows and 1 MiB, up from 256 rows and 256 KiB, so a long `ps`,
  `lsof` or `kubectl get pods -A` listing can be sorted, filtered, marked and
  copied. Tables shown inline keep their smaller limits, so inline presentation
  is unchanged. A table over the limit, or one whose header lies beyond the
  rows the viewer scans, is never shown cut short: the viewer says it exceeds
  its limits (4,096 rows or 1 MiB), and selecting the table's rows opens it.
- # Terminal appearance controls

  Customizations now separates Workflow & Output from Terminal Appearance. Theme,
  Window controls and Fonts move into Terminal Appearance without duplicate pages.
  New pages customize header/tabs, footer visibility/status/style, pane spacing and
  borders, and window background opacity/blur/padding. Changes use the existing
  live settings, color picker and versioned preference store. Hidden footers give
  space back to terminal content and hide their dependent controls. Pane restore
  and unzoom retain current appearance. Previous preference files remain available
  for rollback; no release or native compositor certification is implied.
- # Strengthen Kubernetes import assurance

  Kubernetes import tests now verify that their credential-redaction sentinels
  actually occur in the input and check each inline credential independently.
  Coverage includes public and merged metadata, debug output and rejected-document
  diagnostics. Parser benchmarks validate their results before measuring empty,
  comment-heavy, dense credential, oversized and malformed inputs.

  This changes test and benchmark evidence, not provider activation or runtime
  permissions. Native cluster and desktop validation remain separate requirements.
- Retain bounded, redacted picker-focus transitions in native QA and repeat the
  macOS CPU scenarios to diagnose intermittent favorite-selection failures.
- # Preserve native resize failures during branch integration

  - Exercise real intermediate worker resize commits as well as coalesced bursts,
    retaining exact output order, prompt adjacency and successful child cleanup.
  - Add phase/dimension and bounded later-state diagnostics only on assertion
    failure. A later redraw or successful retry never changes that failure to pass.
  - Record the intermittent native CMD prompt-adjacency failure as unresolved.
    Isolated and concurrent repetitions supplement, but do not erase, the failed
    full-suite evidence. No production resize fix or merge readiness is claimed.
- Retain content-free phase checkpoints for the full native provider-transient
  lifecycle stress test and assert actual file/root cleanup independently of
  returned counts. Keep the existing workload, permissions and failure deadlines.
- ### Tests

  - Strengthened parser/grid resize checks with exact hard-line, blank-line,
    whitespace, Unicode and ANSI-color assertions at intermediate widths and
    heights. Fault-injection verifies the independent oracle. Native window,
    selection and pixel evidence remains separate from this source test.
- Document strategic test-comment guidance and clarify the critical fixture,
  mutation, independent-oracle, native-phase, and cleanup invariants in the
  command-productivity and release-assurance suites without changing behavior.
- # Apply theme palettes consistently across the application

  Make headers, tab titles, footers, menu categories, settings, connection views,
  search and dialogs follow the current theme. Correct built-in tab foregrounds
  and protect title contrast for existing saved palettes and custom tab fills.
  Keep explicit output, Kubernetes, tag and table color overrides independent.
  Add dark/light native chrome checks and quantized contrast regression coverage.
- # Make the applied theme clear in the gallery

  - Keep the applied theme in its normal library position without a duplicate
    saved-choice row; identify it with a full-card highlight and Current theme badge.
  - Keep temporary keyboard preview focus separate from the applied palette and
    preserve a saved palette when its source file changes or disappears.
  - Cover inventory refresh/import, configuration inheritance, stale pointer
    presses, accessibility labels and contrast/layout across built-in themes and scales.
  - Reserve room for readable preview captions so compact sample text cannot overlap them.
- # Theme gallery with instant preview

  Add five built-in palettes, including a light theme, with arrow-key preview,
  Apply and Escape restoration. Customize creates a local copy using the existing
  color editor; validated TOML import/export and Use configuration keep ownership
  clear. Theme files reuse the configuration parser, run on a bounded worker and
  persist through the version-10 preference overlay. Dialog surfaces follow the
  palette while preserving contrast and independent semantic color settings.
- Refresh the Windows, Apple Silicon and Intel Mac visual references to the
  current Customizations and table presentation, and add a documented, validated
  refresh helper so future deliberate pixel changes are easy to review and apply.
  The helper writes only the platforms it is given, keeps unchanged receipts, stores
  every image once by digest, can optionally recompress new images losslessly and
  prune unreferenced ones, and never approves a baseline on its own.
- # Bind visual regression evidence to the real renderer

  - Capture terminal cells and settings through their production CPU painters,
    across five themes and five scales, with Unicode and native font identities.
  - Extend the existing exact-pixel comparator with bounded environment, image
    digest and physical geometry checks. Prove detection with deliberately broken
    glyphs, colors, cursor, spacing, selection and box seams.
  - Preserve native Windows shell, theme, opacity and keyboard evidence, and add
    stable Linux X11 window captures to the existing AT-SPI probe. Hosted controlled
    captures remain separate from native hardware, IME and screen-reader approval.
  - Fix the first plain output losing semantic colors after a wrapped prompt,
    including returning from WSL to PowerShell. Keep application ANSI untouched.
  - Suppress concealed SGR 8 glyphs and decorations before shared CPU/GPU emission,
    including selection, while preserving cell positions and backgrounds. Check
    both delivered raster pixels and the native Linux window alongside AT-SPI.
  - Harden native color sampling and persistence oracles so small glyphs and the
    current preference schema are actually checked. Missing reviewed baselines
    remain explicitly uncertified and are never generated as automatic approvals.
  - Update macOS window-adapter calls for the installed Objective-C bindings,
    preserving retained ownership and using the existing main-thread dispatcher.
  - Record actual settings fallback fonts, exercise the installed emoji chain,
    and fix independent macOS cursor hotspot coordinates, with native tests for
    missing and malformed coordinate values.
  - Reuse retained CoreText fallback handles for coverage checks and preserve
    their optional file identity without reading font bytes on the render path.
  - Preserve substituted parts of joined color emoji in both grid and UI text
    while keeping unchanged joiner/control glyphs invisible; keep PTY widths.
  - Isolate visual tests behind individual deadlines and preserve partial logs
    when a test stalls; keep the complete capture and mutation inventory required.
  - Stream bounded source fingerprints so large reviewed image changes can be
    tested before committing, without retaining the complete patch in memory.
  - Require resource-sensor fixtures to acknowledge startup before sampling;
    preserve positive-memory and exited-process rejection checks on every OS.
  - Recognize both native retired-object replies during AT-SPI subtree changes;
    retain the original deadline and reject unrelated or malformed provider errors.
  - Add independently reviewed Windows, Linux, Apple Silicon and Intel Mac
    reference sets: 456 scenes per platform, with exact pixels, font identities
    and deduplicated lossless image storage.
  - Review the settings provenance/layout and Full Settings captures separately
    on Apple Silicon and Intel, retaining unchanged receipts and all deliberate
    defect rejection checks. Native input oracles wait for painted scroll targets
    and the private Wayland control transport wakes without changing the idle
    refresh interval of production windows.
  - Keep reset-confirmation readiness independent of a hidden page's pending
    keyboard scroll, hiding underlying test targets until the dialog closes.
- # Customize window controls

  Refresh caption buttons with clean Soft, Glass, Outline and Circles designs.
  Choose a style in Customizations → Window controls, preview it safely, and keep
  independent size, spacing, icon, color, opacity and state settings for each style.
  Existing caption actions and native decorations retain their platform behavior.
- Port the vendored Windows accessibility adapter to the `windows` 0.101 COM
  bindings, and move `rio-notifier`, `xtask` and the application to the same
  generation together with `process-wrap` 11. UIA behaviour, error codes and the
  foreign text-range rejection are unchanged. Toast notifications and the
  accessibility adapter now share one set of Windows bindings; the graphics
  libraries that still use the previous generation are recorded in `deny.toml`.
- Note that `process-wrap` 11 reports a job-object child as finished only when
  its whole job is empty. Automexia already terminates the job when the leader
  exits, so process-tree ownership behaves as before.
- Record the review of the new dependencies in `supply-chain/reviews`.
- Run the Windows adapter's own UI Automation tests in the native accessibility
  workflow. They previously had to be run by hand on a Windows desktop.
- On Windows, typing exactly `wsl --shutdown` at an integrated PowerShell prompt
  in Automexia now ends Automexia's own hold on WSL, the hidden `cat` process
  and the background helper, before the command runs, so neither is among what
  WSL has to stop, and nothing warms WSL again until you next use WSL in
  Automexia. The stop still takes as long as the distribution needs; the
  troubleshooting page explains why it takes longer while keep-warm keeps a
  distribution running and how to time it with keep-warm off.
- Make the WSL startup check (`automexia shell-integration doctor --wsl
  --startup`) say what to do about the boot services that most often dominate a
  cold start. When Docker or containerd takes a second or more it suggests
  starting Docker on first use through `docker.socket`, and when a
  `wait-online` service holds boot it names that unit and the command that
  skips the wait. Any other slow service still gets the general advice, and the
  check still changes nothing on the machine.

### Fixed

- Make Windows package tests wait for confirmed keyboard focus before moving
  between settings. Delayed accessibility updates previously let the test
  activate a different control. Keep the existing feature checks and time limits.
- Test delayed, immediate and missing focus updates through the actual navigation
  driver, and run these regressions in the native Windows release gates.
- Release completed settings, action, workspace and connection write locks
  explicitly so a newly launched Unix child cannot briefly keep them locked
  before starting its program. Concurrent writers remain excluded throughout
  each transaction.
- A hook that read its answer file at the moment the board renamed it into
  place could report the answer as unreadable, so the agent asked in its own
  prompt instead of following your rules. The wait now decides from the result
  of opening the file and keeps waiting when the file is not there yet.
- Keep a combining mark on its own cell inside an OSC 8 hyperlink. The mark was
  added to the slot every cell of the link shares, so it spread to the whole
  link and to the text written after it.
- Bound the combining marks one cell keeps to 64, so output that repeats a mark
  (`ESC[65535b` after an accented base) can no longer grow a single cell without
  limit. Adapted from Rio aec5eb7.
- A hand-edited `scroll.multiplier` or `scroll.divider` of zero, a negative
  number, `inf` or an absurdly large value no longer reaches the scroll code. Both
  are now clamped to `0.01` through `10000` when the configuration is read (the
  loader logs a warning), and `nan` falls back to the default, so the wheel and
  trackpad cannot divide by zero, scroll backwards or stop scrolling. A `[scroll]`
  table that sets only one of the two keys now keeps the other key's default
  instead of failing to load.
- Preserve confirmed terminal child-exit notifications when queued input or final
  output transport fails. Keep cancellation priority, final output and a single
  exit/close publication sequence. Add deterministic worker ordering regressions
  and real PowerShell queued-input exit coverage with content-free diagnostics.
- Retain available final output across normal read batches, with a separate
  bounded, cancellable closing drain and exact native final-row checks.
- Make the first Ctrl+L clear retire old styled output and prompt artifacts in
  PowerShell while preserving an unfinished edit through the redraw.
- Clear an integrated native CMD viewport without sending a shell command or
  Enter, while leaving foreground programs and custom key bindings in control.
- Start `Shift`+Arrow selection at the terminal insertion cursor instead of an
  empty mouse-click anchor, and exit selection mode before forwarding a bare
  Arrow, typed text, clipboard paste, or IME input to the shell.
- Kept feature-assurance benchmark discovery scoped to product sources by
  excluding generated targets and the designated local-only
  `.automexia-private` workspace. A regression test proves real benchmark
  owners remain mandatory.
- Keep Windows displays from idle-dimming while an Automexia window is
  fullscreen by owning and promptly releasing a per-window `DisplayRequired`
  request; preserve normal system sleep and user power-plan behavior.
- Keep Windows fullscreen rendering on an explicit SDR sRGB surface and verify
  borderless coverage, composited color stability, request lifetime, and
  restored window geometry in the native GUI stress gate.
- F21 to F25 now send their legacy sequences (`CSI 42 ~` to `CSI 46 ~`). They
  sent nothing before, so a program or a custom mapping that expected them never
  saw the key. F13 to F20 already worked.
- The embeddable key encoder in `librio` now follows xterm and Ghostty on the
  corners Ghostty fixed in e7bdda99, 4406cea3, 37e3cdd2, e55c687a and bd647035:
  F13 to F25 have legacy sequences and F13 to F35 use the right kitty codepoints
  (57376 to 57398; each was one lower), `modifyOtherKeys` names the shifted
  character (`Ctrl+Shift+H` is code 72) and, at level 2, also covers modified
  Escape, Enter, Tab and Backspace, Ctrl+Backspace is BS with an Escape prefix
  for Alt, a text-only repeat is typed while a release is not, and Enter, Tab and
  Backspace report no release unless every key is reported as an escape code.
- Repair hosted CI across private CodeQL, nightly fuzz/sanitizer/Miri jobs,
  current objc2 macOS builds, exact nFPM installation, and Windows ARM64 MSI
  packaging with a repository-pinned WiX 5 source.
- Add repository contracts that reject regressions to unsupported native Miri
  FFI, obsolete objc2 class macros, entitlement-dependent private SARIF uploads,
  missing sanitizer sources, invalid tool versions, or WiX 3 ARM64 packaging.
- Normalize canonical Windows paths before passing them to WiX so .NET does not
  reject Rust's verbatim path prefix while building the ARM64 MSI.
- Bound Miri to the pure scalar/parser and temporary-file transport regressions
  with a hard timeout, avoiding hour-long full-library runner stalls.
- Make Linux packages Lintian-ready with deterministic modes and compression,
  valid maintainer/description data, runtime dependencies, and required
  copyright/changelog documentation.
- Cap the decoded size of Glyph Protocol outlines at 64 KiB (5,461 points). The
  `glyf` wire form is repeat-compressed, so a payload within the 64 KiB wire cap
  could expand to roughly 768 KiB of decoded points per registration, and the
  1024-slot glossary multiplied that into hundreds of MiB per session. An outline
  over the budget, or a `colrv0`/`colrv1` container whose outlines together
  exceed it, is now refused with `reason=outline_too_large` before any point
  storage is allocated. Colour containers are now also checked for composite,
  truncated or hinted outline records at register time (previously they showed
  as missing glyphs at first render). Adapted from Rio 3e22341 (with Mitchell
  Hashimoto).
- The default hint rule no longer includes sentence punctuation or trailing
  blank cells in a detected file path, so `See /etc/hosts.` and a path followed
  by padding from a full-screen program open the file you meant. The dots of a
  final `.` or `..` segment are kept. The URL pattern also drops a redundant
  nested quantifier in its IPv6 branch that made matching slow on a long
  unclosed `[`. The pattern now follows Ghostty's current URL and path matcher.
- Keep status-based row colors across the full width of inline tables, including
  wrapped cells and live screen rewrites, while preserving explicit output text
  styles and selection.
- Keep a bounded header-based table projection visible through long scrollback
  after its header moves offscreen. Raise the physical-row ceiling from 512 to
  1,024 and search at most 1,024 preceding rows and 256 Ki inspected cells for
  header evidence; the 64 Ki copied-cell and model limits stay unchanged.
- Images shown with Kitty Unicode placeholders now draw when the program sends
  them in two steps (`a=t` to transmit, then `a=p,U=1` to place), which is what
  image plugins for Neovim and file managers do. The placement was registered
  but the pixels never reached the renderer, so the placeholder cells stayed
  blank. A placeholder cell that does not name a placement id, which Neovim
  produces for cells without an underline, now shows the image's placement (the
  lowest id when there are several) instead of nothing.
- Retransmitting an image that placeholder cells are showing updates them, an
  image whose pixels the alternate screen replaced (the same image id on both
  screens) is sent again when its own screen returns, instead of drawing the other
  screen's picture.
- Deleting Kitty image data (`a=d` with an upper-case selector) now returns the
  image's bytes to the memory budget and frees its texture. Before, deleted
  images kept counting, so a program that cycled through frames eventually had
  images it was still showing evicted. A full reset frees the textures too, and
  images with a placeholder placement are no longer evicted or cleaned up while
  that placement exists.
- A screen keeps at most 1,024 virtual placements, so a program cannot make every
  placeholder lookup scan an unbounded table.
- Show Kubernetes namespaces from local configuration as unverified, with a bounded, accessible label; clear a removed local selection after the next background refresh.
- Keep core output highlighting available when the optional DevOps context extension is disabled or uninstalled.

### Changed

- Admit only the exact reviewed local-read DevOps manifest for passive discovery, with bounded session facts and worker queues. Cluster existence checks remain closed pending the required capability review.
- On Windows, `cargo clean` and `cargo purge` no longer fail with "Access is
  denied" on `target\automexia-runtime\automexia-<process>-<time>.exe` after
  `cargo automexia`. The copy that a launch runs, and the pinned console runtime
  beside it, now live in local application data in a directory per Cargo target,
  so Cargo never meets a running copy. A copy can run after the last window
  closes because the WSL keep-warm helper is a detached process; the earlier
  folder in the target was removed only when nothing in it ran.
- The first launch after updating removes the earlier `target\automexia-runtime`
  folder once nothing in it runs, and says which kind of process may still hold
  a copy it had to keep. `cargo storage` reports the launch copies' size and
  location. Other platforms, and a Windows machine with no safe local
  application directory, keep the copies in the target as before.
  `AUTOMEXIA_LAUNCH_DIR` chooses an absolute directory on any platform.
- Reclaiming launch copies removes only files named like a generated copy, so a
  chosen directory's other files are never touched, and treats Windows sharing
  and lock violations like access denied.
- Normalized Linux PTY master-side `EIO` after a one-shot slave closes as the
  platform end-of-stream signal in the core PTY boundary, while preserving
  exact output, completion-marker, child-exit, and teardown checks.
- Kept temporary zero-byte ConPTY reads retryable and added native Linux and
  Windows lifecycle regression coverage, semantic checker mutations, repeated
  Linux race evidence, and a corrected throughput benchmark.
- Aligned the public Linux manifest and installation guidance with the exact
  nFPM DEB revision used by the native x64 and Arm64 package jobs. The release
  gate now derives DEB and RPM filenames from the package configuration and
  retains the hosted rehearsal mismatch as a regression fixture.
- Stop macOS keypad Enter (and fn+Return) from acting as Ctrl+C. AppKit reports
  it as ETX, which was written to the PTY; it now types a carriage return like
  Return while its logical key and `Numpad` location are unchanged. Adapted from
  Rio ea52606.
- Open terminal PTYs at a real baud rate. macOS and BSD size the PTY output
  queue from it, so the zero speed left the queue at its smallest size and
  throttled full-screen and heavy output. Adapted from Rio 0cfe201 and 21082c0.
- Render the command palette and close confirmation in an explicit final modal
  composition phase on WGPU, Vulkan, Metal, and CPU backends, keeping all
  ordinary window, pane, footer, scrollbar, and text content visible only behind
  the modal scrim instead of clearing labels or allowing chrome to paint above it.
- Replace the tiny quit prompt with a responsive, opaque, high-contrast Automexia
  dialog, explicit Cancel/Close actions, keyboard hints, pointer hit testing, and
  exclusive input ownership. Add deterministic compositor ordering/layout tests
  and native WGPU/CPU state plus screenshot validation.
- Stop rectangle-only compositor batches from emitting redundant zero-vertex draw
  commands.
- Restore clean Linux X11-only, Wayland-only, and combined/all-feature builds by
  declaring the GLSL compiler in CI/release runners, aligning rio-window's
  calloop version with Smithay Client Toolkit, routing native diagnostics through
  rio-backend, updating CPAL 0.18 usage, and decoding the embedded icon through
  Automexia's bounded image policy.
- Move PowerShell command-start metadata to the documented line-reader
  boundary, preserve user history policy, and clear obsolete PSReadLine repaint
  cells before command output so resize storms cannot corrupt short listings.
- Run locked all-feature Rust and Unix shell integration contracts on every
  applicable native Windows, Linux, and macOS pull-request host.
- Make the Unix shell-source validator compatible with BSD/macOS `mktemp`.
- Preserve retained output and prompt spacing across ConPTY width/height changes,
  including wrapped lines crossing the scrollback/live viewport boundary.
- Prevent historical native repaint rows from becoming active prompt content;
  preserve the separate Unix reflow and explicit editor-erase contracts.
- Commit ConPTY and grid dimensions through the same worker resize transaction,
  preserving output during coalesced drag bursts. Keep bounded search from
  crossing non-content wrapped-line padding endpoints.
- Propagate native resize errors through the existing retryable adapter instead
  of panicking. Add live-shell, byte-fragmentation, selection/search, Unicode,
  snapshot, cleanup and resize benchmark coverage. Native desktop and unexecuted
  platform validation remain separately reported.
- Keep `;` inside OSC payloads that are text, not parameter lists. The terminal
  split every OSC at each `;`, so an OSC 8 hyperlink URI, an OSC 7 working
  directory or a notification body was cut at its first semicolon, and anything
  past the sixteenth was dropped. The URI of OSC 8, the directory of OSC 7, the
  body of OSC 9 and the body of OSC 777 notify now arrive whole. OSC 9;4
  progress and the other numbered OSC forms still split as before. Adapted from
  Rio 57c49d0.
- Stop turning ConEmu's numbered OSC 9 forms into notifications. `OSC 9;9;<path>`,
  which some Windows prompts send on every prompt for the Windows Terminal
  tab-duplication feature, raised a notification reading "9" while the window
  was unfocused; an invalid `9;4` progress report did the same with "4". These
  sequences are now ignored
  (the working-directory report is not adopted, since unlike OSC 7 it names no
  host and cannot be told from a remote shell's). A body that merely starts with
  a number, such as `9;13;x`, is still a notification, and `9;4` alone reads "4".
- Select the pane under the pointer when a mouse-wheel or trackpad-scroll
  gesture begins and deliver the initiating motion to that pane without
  carrying fractional scroll state across panes.
- `tools/ci/profile_powershell_load.ps1` finds the shell integration script
  when Windows PowerShell 5.1 runs it with `-File`. The default path was built
  in the parameter block from `$PSScriptRoot`, which that edition leaves empty
  there, so the path was relative and the native Windows measurement step
  failed before the later accessibility steps ran. The default is now built in
  the script body from the script's own folder, and a test pins that no
  parameter default depends on the script location.
- Preserve least-privilege Linux publication when GitHub omits REST ruleset
  bypass details: independently verify bounded GraphQL evidence and reject
  missing, redacted, inconsistent, nonempty or incomplete protection data.
- Add real CLI and workflow-mutation regression coverage and clarify the
  distinct whole-file Base64 Minisign and raw PEM GitHub App secret formats.
- Isolated the history-audit routing mutation from the process-wide assurance
  cache lease so the complete zero-cost release profile can execute its own
  mutation suite without a recursive Windows file-lock failure. Real Gitleaks
  execution remains covered by the separately pinned scanner canaries.
- Pane and local-tab removal no longer waits on native PTY shutdown. One bounded
  application cleanup service retains join ownership and existing process-tree
  safeguards. Rapid close/open cycles cannot create an unlimited worker backlog.
- Recent close acknowledgements are bounded even when a worker emits no exit event.

### Improved

- A fixed Back button remains available while scrolling or searching a category,
  and returns from font/extension lists. Existing keyboard Back remains supported.
- Palette matching and drawing avoid repeated filtering and unnecessary
  allocations while preserving Unicode matching and result ordering.
- Shortcut dispatch normalizes each event once and copies only matched actions;
  existing platform defaults, modifiers and user overrides are unchanged.
- Added real ConPTY close/child-exit, native thread-destructor, capacity, repeated
  cleanup, header geometry and search-equivalence regressions. Native desktop
  visual and assistive-technology evidence remains a separate validation gate.
- Adapt Rio's recent macOS CoreGraphics weak-link without changing Automexia's
  deployment floor, and enforce the compatibility contract in repository CI.
- Complete private `librio` mouse press, release, and motion forwarding for
  SGR, UTF-8, and legacy DEC modes, including Shift selection bypass, invalid
  input rejection, null-safe C ABI declarations, and focused regressions.
- Guard extras-table interning reclamation against returning a swept slot, and
  record the complete 2026-08-13 through 2026-08-15 upstream disposition.
- Adapt selected post-fork terminal-engine correctness and performance fixes
  for graphics protocol replies and memory accounting, background colors,
  combining-character damage, bulk control-string parsing, synchronized
  updates, viewport reflow, legacy emoji selectors, and safe modifier-click
  hints.
- Add focused parity, lifecycle, memory, interaction, and resize-storm
  regressions for every adapted behavior, including virtual-image deletion,
  background transparency, and render-snapshot convergence, while retaining
  Automexia's semantic prompt, custom chrome, pane, packaging, and identity
  contracts.
- Apply PowerShell filesystem formatting and PSReadLine colors before the first
  editable prompt, preventing asynchronous callbacks from stalling the first
  command, Up Arrow history recall, or Ctrl+R history search under ConPTY.
- Isolate temporary Git-backed security scanner canaries from every caller-local
  repository variable, and prove the caller's HEAD, worktree status, and local
  configuration remain unchanged after the real canary is removed.
- Give renderer-owned prompt context tags a dynamic minimum 1.22-row vertical
  rhythm after preceding command output. The policy activates only when context
  content exists, uses each pane's actual row height, stays within the reserved
  semantic row, and keeps completion timing aligned across Windows, WSL, Linux,
  and macOS.
- Capture and verify PowerShell shell-identity control bytes without publishing
  host user/path metadata in local or hosted assurance logs, and use fictional
  CMD identity fixtures instead of contributor account data.
- Replace contributor-specific completion and isolated-build paths in successful
  readiness diagnostics with stable logical labels.
- Advertise 24-bit colour in the installed terminfo entries. `automexia` and
  `xterm-automexia` now carry `Tc`, `setrgbf` and `setrgbb`, so tmux, Neovim and
  other programs that read terminfo detect truecolor even when `COLORTERM` was
  not passed down to them (for example through `sudo`). The Linux package smoke
  test fails if an installed entry lacks these capabilities. Adapted from Rio 7ae0875.
- Preserved one branded completed-command boundary for long output after the
  originating prompt leaves the viewport or retained scrollback, without a
  paint-time history scan or duplicated surface.
- Made newline-only output, silent completion, prompt repaint, row reuse, and
  terminal reflow retain or suppress command-result feedback consistently.

### Changed

- Raised the persistent completed-output tint to the tested 9.9% brand opacity
  while retaining the existing bounded 540 ms reduced-motion-aware cue.
- Expanded native Windows result assurance to seven output heights around one-
  and two-viewport boundaries and retained backend-specific result captures.
- Reconciled U10 documentation with the exact external native, visual, resource,
  accessibility, and independent-review evidence still required for release.
- The `vi-cursor` colour (set by every bundled theme and by `[colors]`) is now
  used for the cursor while a pane is in Vi mode. It was read and then ignored, so
  entering Vi mode never changed the cursor's colour. The colour follows the pane
  that is in Vi mode, not the window. The trail cursor effect now draws with the
  same colour as the cursor, so it also follows OSC 12 and `vi-cursor`.
- Changing how the cursor looks is now drawn at once. Hiding or showing the
  cursor (`CSI ? 25 l` and `h`), `DECSCUSR`, the blinking mode (`CSI ? 12`) and
  `OSC 50` marked nothing to draw, so a program that did only that, such as an
  editor switching to a beam when it enters insert mode, left the old cursor on
  screen until the next output, and in a split pane the pane that sent it was not
  redrawn at all. Repeating the current style is not a change.
- `CSI 0 SP q` restores the default cursor style including its blinking. It used
  to read the blink from the parity of the parameter, so a configured blinking
  cursor came back steady. A full or soft reset returns to the default shape and
  blinking too.
- A configuration reload no longer undoes the cursor style a running program
  chose. The new default shows once the program selects the default again, and at
  once in terminals where no program changed the cursor.
- A combining mark added to a cell that already had marks in a later read, or by
  `REP`, is drawn at once instead of staying missing until the row was written
  again.
- A tab written into the last column is drawn at once.
- A scroll region that starts at the top and ends above the bottom no longer
  leaves the rows below it stale when the view is scrolled back into history, and
  a reverse index inside a scroll region repaints only that region.
- A DCS string now keeps every byte from 0x80 to 0xFF as payload. A raw 0x9C used
  to act as an 8-bit string terminator, so UTF-8 text such as `Ü` (`C3 9C`) in a
  DCS payload ended the string early and printed the rest as text, and the other
  high bytes were dropped. Strings still end with `ESC \`, and CAN or SUB still
  abandon them. A program that ended a DCS string with a bare 0x9C must send
  `ESC \`. Ported from the behaviour of Ghostty 4e817e79.
- `OSC 133` prompt ids (`aid=`) no longer accept a leading `+`; OSC numeric
  fields are plain digits. Ported from the behaviour of Ghostty 73768913.
- `OSC 22` with an empty name now reports a reset of the mouse pointer instead of
  being logged as an unknown shape. Ported from the behaviour of Ghostty
  b1bfd1d9.
- Turning origin mode on or off (`CSI ? 6 h` and `CSI ? 6 l`) now sends the
  cursor home, as VT100 and xterm do: to the top-left of the scrolling region
  when the mode is turned on and to the top-left of the screen when it is turned
  off. Before, the cursor stayed where it was, so a program that switched modes
  and then drew from the home position put its text in the wrong place. The soft
  reset still clears origin mode without moving the cursor.
- The cursor position report (`CSI 6 n`) now counts rows from the top margin
  while origin mode is set, so a program that reads the position and sends it back
  lands on the same cell inside a scrolling region.
- Making the window narrower and then wide again no longer leaves the cursor
  detached from its text. Growing the columns back joined the cursor's line with
  its head in history and clamped the cursor to the top left corner, so the
  cursor lost its column, the joined row was never pulled down, and the screen
  could show only the cursor over an empty screen. The cursor now lands on the
  joined row at its column; a cursor right after the cells that moved follows
  them, with a pending wrap only when they filled the row; and a wide character
  displaced by the shrink moves the cursor by the cells the row kept instead of
  one cell too far.
- Output you cleared stays cleared across a shrink and grow of the width. The
  blank rows under the cursor take the rows a wrap adds, so nothing is pushed
  into history for them, and growing back gives those rows back instead of
  sliding the cleared output onto the screen. Rows a wrap adds in history take
  no room from the screen and do not move the cursor. A grow only drops blank
  rows to pull a joined line down; it never drops rows that hold output.
- A cursor whose cells travelled to the next row in a shrink now travels with
  them instead of ending at the last column of the wrong row.
- Making the window shorter keeps the rest of the cursor's own wrapped line on
  the screen and moves its head into history, instead of cutting the tail off.
- A search or hint walk that held a position from before a resize no longer
  indexes past the grid and panics; `GridIterator::prev` ends there, as `next`
  did, and a walk back enters a shorter row at its real end.
- Rows dropped by a reflow no longer leave a stale entry in the image row map.
- Cursor movement that is relative or addresses a column now follows the
  scrolling region the way DEC and xterm terminals do. CUU, CUD, CNL and CPL stop
  at the top or bottom margin when the cursor is inside the region (CUU and CUD
  moved the wrong way, and CHA and HPA changed the row, while origin mode was
  set), and VPR counts rows in the frame CUP uses.
- Erasing a line, and inserting or deleting lines or scrolling a region, no
  longer leave a soft wrap pointing at a row that is not the one the line
  continued into. A later resize used to rejoin such rows into one line, and
  copying text could join them. Rows that move together keep their wraps. Ported
  from the behaviour of Ghostty d7c36d2e, df293fe8 and bfd40c84.
- ---
  category: Fixed
  summary: Include the Windows C/C++ runtime in application binaries and reject packages with undeployed runtime imports.
  ---

  MSVC builds now request static runtime linkage for Automexia and its helpers,
  including reproducible release builds. MSI and ZIP packaging inspect every
  shipped PE file before proceeding. Native build and clean-Windows installation
  validation remain required before publishing a replacement for 0.0.2-alpha.
- Keep login options and exact directories when cloning WSL sessions. Do not
  pass one shell's options to a different shell or treat Linux command arguments
  as WSL settings.
- Check WSL availability in the background with bounded output, cancellation
  and stale-result rejection. Bound installer transport reads, writes and cleanup.
- Preserve Automexia identity through conflicting WSL environment settings.
- Discover Git branches and linked worktrees in Linux-native folders through the
  existing isolated prompt helper, with independent Git and DevOps feature gates.
- Add explicit WSL version/distro/shell checks and startup measurements. Keep
  failed performance gates visible while collecting later behavioral results.
- Reduce shell reload overhead with batched metadata checks, bounded reads and
  builtin parsing. Preserve private-file, digest and native-alias protections.
- Reject malformed manifests and failed Fish hash commands even when they print
  a matching digest.
  Measure enabled completion loading and retain operation timings on failures.
- Select Fish checksum tools without autoloading unrelated shell functions.
- Serve WSL prompt reads through the existing console entrypoint, avoiding
  desktop-image startup. Keep request, reply, cancellation and deadline limits.
- Validate Fish permission records in one builtin pass and retain checks for
  every generated directory and file before hashing.
- Synchronize native WSL UI tests with the editable prompt boundary and decode
  their Unicode snapshots as UTF-8.
- Joined and reaped bounded shell-integration helper process trees during
  cancellation, disable, removal, and shutdown.
- Preserved native shell completion and prevented orphan processes.
- Compile PowerShell and CMD resource-discovery helpers only on Windows so the
  native Linux/macOS warnings-denied gate remains clean without weakening Unix
  Bash integration discovery.
- Simplified the transient SSH host editor to one visible Cancel path while it
  owns the modal, preventing the redundant top-level close hit target from
  overlapping the field on small scaled viewports.
- Added direct screen-layer coverage for the case-insensitive `L` mnemonic and
  verified that Control, Alt, Super, and multi-character keys are not stolen.
- Re-audited F5.1/M3 and kept the phase **Partially done**: non-activated
  preparation/review is locally complete, while protected M2 activation, real
  OpenSSH/PTY lifecycle, and controlled native evidence remain required.
- Allow Windows PowerShell and PowerShell 7 profile hooks under OneDrive and
  other Cloud Files-backed Documents folders by recognizing Microsoft cloud
  reparse tags, while continuing to reject junctions, symbolic links, unknown
  reparse points, and substituted path ancestors during install, repair, and
  uninstall.
- Stream bounded canonical Base64 WSL install and cleanup programs through
  `wsl.exe` stdin instead of embedding them in the Windows command line, and
  discard PowerShell 5.1's UTF-8 preamble before decoding.
- Correct stale live source, architecture, roadmap, and CP2.2 contract ownership
  references left after the core/domain/extension package split.
- Ratchet the complete CP2.2 ownership object and reject stale source or
  documentation owners with mutation tests.
- Record the deletion proof showing every former generic DevOps feature file has
  a destination and no unrelated path was deleted.
- Make managed OpenSSH review identifiers permanently fail closed before
  wraparound and record one bounded opaque ownership reference per reviewed
  tunnel without persisting endpoints or terminal content.

### Changed

- Ratchet D0/D3/D5 to schema 7 and native OpenSSH evidence to schema 2, binding
  the exact application version/artifacts, all fixed OpenSSH tools, the OpenSSH
  10.5 security controls, advisory review, package provenance, and an exact
  protected fail-closed workflow while keeping production activation disabled.
- Compile pinned Cargo assurance tools and unpack their dependency sources in
  disposable staging owned by the single same-drive Automexia cache on Windows,
  atomically publish only a complete content-addressed toolset, and remove the
  build tree so deep worktrees no longer lose checks to MSVC path ceilings.
- Run Cargo Audit, Cargo Deny, and Cargo Vet with one bounded managed Cargo home
  so nested advisory Git paths stay short without creating caller-local or
  per-scanner cache roots.
- Remove every caller-local Git repository variable from temporary scanner
  canaries and assert the parent HEAD/worktree remain unchanged, preventing a
  pre-push canary from committing into the contributor's real branch.
- Replace both command-palette Back icons with a clear left arrow.
- Use Alt+R/D to clone right/down and Alt+Shift+R/D for fresh panes on
  Windows/Linux/BSD. Ctrl+R/D, explicit bindings and pinned profiles are preserved.
- Derive all palette shortcut labels from effective bindings, respecting platform
  differences, overrides, unbound actions and scoped input ownership.
- Add regressions for default tables, mode/override isolation, retired punctuation,
  label reload, dedicated copy/paste keys and Back geometry. Native desktop
  keyboard, pixel and assistive-technology evidence remains external.
- Keep the alias format version independent of the app version so bundled shell
  loaders accept generated aliases after a release version change. Preserve
  rejection of unknown formats and tampered artifacts.
- Update the optional Wasmtime host, ZIP reader and constant-time utilities for
  newly reported security fixes. Keep the existing runtime feature and resource
  boundaries. Record the three owner-approved upstream maintenance exceptions
  separately from vulnerability checks. Replace the withdrawn Windows clipboard
  dependency with its supported patch.
- ### Performance

  - The weekly performance trend workflow never started: its pause switch compared
    the repository variable with `0`, and GitHub compares a variable that was
    never set (null) with that text as the number 0, so the job was skipped on
    every scheduled run. It now runs unless the variable is `off` (or `0`), an
    unset variable means enabled, and the schedule still pauses without a code
    change. A manual dispatch is unchanged and always runs. A new contract test
    evaluates the condition the way GitHub does for an unset, empty, enabled and
    paused variable, and a second one rejects any workflow condition that compares
    a variable with a zero.
- `theme` and `adaptive-theme` in `config.toml` now load the built-in themes by
  name, such as `theme = "obsidian-mist"` or
  `adaptive-theme = { dark = "catppuccin-mocha", light = "catppuccin-latte" }`.
  Before, they only looked in the configuration's `themes/` folder, so naming a
  built-in theme failed unless you first saved a copy. A file of the same name in
  `themes/` still takes precedence. The built-in theme set now has one owner, and
  a test fails if a file in `themes/` is not registered, so a new theme cannot
  ship without appearing in the Theme Gallery and configuration.
- Prepare dependency inventories for approved alpha versions, including 0.0.2-alpha,
  using the shared release-version list. Keep privacy and inventory validation intact.
- On macOS system Bash (3.2) and any other Bash older than 4.4, every command
  now produces one command-start marker instead of two. The extra marker
  appeared before the prompt was drawn, so the terminal could treat a finished
  command as still running ("command did not complete at a fresh prompt") and
  mis-time or mis-group command results. Bash 4.4 and newer, Zsh and Fish are
  unchanged.
- Keep Connection Hub responsive when scans and file reviews supersede each
  other. Queue saturation preserves the current operation and reviewed files;
  accepted metadata saves publish before another request can supersede them.
- Bind tag drafts to their connection and revision, prevent section changes
  during editing, and discard unconfirmed drafts when reopening the Hub.
- Support platform paste shortcuts in Hub text fields without submitting or
  sending terminal input. Report clipboard failures and successful command
  copies accurately.
- Show managed connection activation limits before approval, preserve Cancel,
  and document current inventory behavior and external SSH-agent setup.
  Managed launch and direct vault/cloud automation remain unavailable.
- Context contribution decoding rejects excess status entries before decoding
  their payloads, preserving the existing 64-entry wire contract. Added streaming
  regressions, guarded benchmark dispatch and checked decode/drop measurements.
- Fix the Windows build failing with ``cannot find module or crate `getrandom` ``
  in the agent workspace. The `getrandom` crate was declared for Unix only while
  `automexia agent policy keygen` uses it on every platform, so Linux and macOS
  built and Windows did not. It is now declared for all platforms, with no new
  dependency and no change to `Cargo.lock`.
- Make the Ghostty assurance mutation suite remove every repeated roadmap phase
  anchor, ensuring an index duplicate cannot hide a missing detailed contract.
- The saved-connection editor and the vault (credential source) editor in the
  Connection Hub dropped text that did not fit a field or that held control or
  bidirectional characters, with no sign at all. Pasting a long host, a long name
  or a string with a hidden character looked like a keyboard that had stopped
  working. The edit is still refused unchanged, but the editor now says why (the
  text is longer than the field allows, or it has characters the field cannot hold)
  in its status line and to screen readers, and the notice clears on the next
  accepted edit. Other notices, such as a save result, are never cleared by typing.
  Regression tests cover over-long and hostile text in both editors and in the
  short port field.
- Backspace in the Connection Hub search box and tag editor now removes one
  visible character instead of one code point. An accented letter typed with a
  combining mark, a flag, or an emoji with a skin-tone modifier is deleted whole,
  matching the saved-connection and credential-source editors, instead of leaving
  a stray mark that silently changed the search. A regression test covers each of
  these cases in both fields and fails on the previous behavior.
- The mouse wheel and precision trackpad now scroll the Connection Hub. They
  previously did nothing while the Hub was open, so pointer users could not reach
  connections, workspaces or providers beyond the first screen. The wheel moves the
  same selection as the arrow keys one row at a time in the connection, workspace
  and provider lists, scrolls the file list while you review files to scan, never
  scrolls the terminal behind the Hub, keeps the cursor in the search field, and
  does nothing while a host, tag, saved connection, vault or pending change is being
  edited or confirmed.
- The Connection Hub's single-letter keys now work on keyboard layouts that do not
  print Latin letters, such as Arabic, Russian, Greek and Hebrew. The grouping,
  favorites, recent, source, clear and tag keys, the section keys (`C`, `W`, `P`,
  `K`, `N`), host entry (`L`), file choice (`F`), `Insert command` (`I`), `Copy
  command` (`C`) and the review's back key (`D`), `/`, `Ctrl/Cmd+F`, `Ctrl/Cmd+V`
  and `Ctrl/Cmd+A` in the editors matched only an ASCII letter, so on those layouts
  the keyboard did nothing and only the pointer could drive the Hub. A key whose
  layout character is not ASCII now counts as the letter at the same position of a
  US keyboard; Latin layouts such as AZERTY and Dvorak keep following the letter on
  the key, text fields keep your layout's characters, and an approval still needs a
  real character, never an unidentified key. Regression tests cover Russian and
  Arabic samples for every shortcut and the cases that must stay unchanged.
- The Connection Hub's Providers section no longer invites an action that does not
  exist. An unconfigured provider used to read "Choose a public provider context"
  and announce a "Choose context" action to screen readers although nothing in the
  Hub can choose or publish a context. It now reads "No public context published",
  explains that you should sign in with the provider's own tool in a terminal, and
  announces "View requirements", which is what Review provider shows. The footer
  under Workspaces and Providers also stopped reporting SSH connection counts there
  and now describes the saved workspaces and provider tools being reviewed.
- The Connection Hub connection review now shows a **Copy command** button
  beside Cancel, so the reviewed SSH command can be copied with the pointer as
  well as with `C`. The copy shortcut was previously invisible, and pointer users
  could not copy at all while managed launch is unavailable. The footer and status
  line name the shortcut and say that managed launch is pending security review
  instead of asking for an approval that cannot be given. Button captions shorten
  to fit narrow windows and large text instead of overlapping their neighbors.
  A failed clipboard write is still reported as a failure. Regression tests cover
  the four-button action row at small, normal and large sizes, the pointer hit,
  and the inert state when no connection is prepared.
- Several information-bar details now read correctly. The Git tag no longer shows a misleading `ref: ref` or `.invalid` label when `HEAD` points outside `refs/heads` or the repository uses the reftable format, and a detached `HEAD` shows only a real object name. Command durations no longer show `60.0s` just under a minute and now read `2h 05m` instead of `125m 05s` for long commands. The user tag falls back to `LOGNAME` in Bash and Zsh when `USER` is unset, as in containers and `su` shells, without starting a process. The Docker tag of an SSH session reads `docker` for the default context, exactly as a local session does.
- Information tags now show every available tag and its enabled state in a scrollable editor. Kubernetes, Terraform, and other optional tags can be selected directly, custom tags can be added from the preview, and repurposing a tag no longer duplicates an untouched preset tag for the same source.
- Preserve the information bar and one editable prompt after Ctrl+L in
  integrated Bash, Zsh and Fish, including WSL and fragmented redraws.
- Clear nested CMD through the same shortcut without inserting `^L`; place
  its prompt at the top without changing native input coordinates.
- Forward native key records to PowerShell and foreground programs, and keep
  nested shells from importing older same-numbered prompt context.
- Test actual keyboard clearing on both Windows renderers with isolated shell
  settings; keep native Linux/macOS validation distinct from WSL evidence.
- Preserve independent Kubernetes colors for recognized workload, storage,
  namespace, service, event, autoscaler and certificate tables, including
  wrapped rows, empty pending-volume columns and tab-delimited fields.
- Read API-service availability before its diagnostic reason, preserving
  failure and unknown colors for statuses such as `False (MissingEndpoints)`.
- Keep unknown states neutral and avoid claiming health from resource names
  or fields that only describe configuration. Reset table context at prompt,
  blank and unrelated-output boundaries.
- Add raw-output, wrapped-table, native palette-pixel and provider-file
  refresh regressions. Saved settings and kubeconfig files remain untouched.
- Install the Fish, Bash and ImageMagick tools that the native macOS checks need
  from pinned prebuilt packages on Intel Macs, where Homebrew has no bottles and
  compiled from source until the job timed out. Apple Silicon keeps Homebrew.
  The Intel native shell, session and pixel checks can run again, so the
  first-alpha release gate can pass on every platform.
- Review multiline clipboard text in the target pane before pasting. Preserve
  indentation and blank lines, normalize line endings, and filter terminal
  control characters before preview and delivery. Theme-aware syntax colors
  distinguish command names, flags, quoted text, operators, and comments.
- Use **Bash batch** to contain fail-fast exits in a child Bash and keep the
  interactive shell open after a failed batch. The prepared line also works
  with Bash editors that lack bracketed paste.
- Keep local and SSH Bash prompt integration from exiting a strict-mode shell
  while reporting the status of a command that Bash allows to fail.
- Share distro logos and accents between global tabs, pane-local tabs and OS
  tags, including Linux Mint/LMDE green. Keep unknown distro labels with a
  generic Linux logo and preserve explicit icon/color overrides.
- Stop guessing Ubuntu from Unix titles. Preserve display-only branding during
  rapid tab creation without giving incomplete shell metadata launch authority.
- Cover aliases, hostile names, overrides, pending clone chains, bundled logo
  rasterization, contrast, native Unix identities and bounded lookup cost.
- Make native UI checks acknowledge Wayland/macOS pointer delivery and observe tag
  geometry with save completion in the same frame before checking persisted data.
- Keep the terminal body opaque by default from its first clear through restart,
independently of theme background alpha. Reject malformed opacity values safely,
reserve Linux GPU transparency support for live edits, and preserve intentional
saved opacity. Default light and dark tab surfaces remain readable when the body
is translucent. Correct double alpha multiplication in Vulkan and Metal terminal
cell backgrounds and cursors.

- Add native default/theme/opacity/reset/restart scenarios and independent
black/white-backdrop pixel checks for settings cards and Linux compositing.
Isolate native fixtures from inherited preferences and verify cleanup after both
successful and failed runs. Windows and macOS native CI retain their independent
renderer checks.

- Keep dim prompt text in every built-in dark theme above the existing text-contrast requirement.

- Use the shared non-sRGB WGPU surface selection on macOS so already-encoded
  theme colors are not brightened by a second transfer curve. Native appearance
  scenarios continue to check actual default, reset and restart pixels.
- Open Linux/macOS PTYs with atomic close-on-exec ownership so unrelated child processes cannot inherit other panes' descriptors.
- Deny OSC 52 clipboard reads and writes from terminal output; explicit user copy and paste remain available.
- Bound unfinished Kitty image uploads to eight transfers and 64 MiB of retained payload capacity per terminal. Expire idle uploads after ten seconds on the existing worker and clear them on terminal reset.
- Keep macOS process paths and Foundation locale strings owned and bounded across native calls, preserving non-UTF-8 Unix paths.
- Include and discover session integration in Linux DEB/RPM installations.
- Add native boundary, idle cleanup, packaging and adversarial-input performance regressions. Native macOS runtime evidence remains a separate CI requirement.

- Optional prompt discovery now sleeps when no ready local prompt is visible. The footer clock schedules its own minute-boundary update, so disabled discovery or hidden clocks do not require background repaint polling.
- Reduced PowerShell completion startup overhead by replacing duplicate provider
  filesystem probes with direct, bounded metadata checks while preserving link,
  type, size, consent, and digest validation.
- Fixed a race that could report an error after successfully requesting terminal
  shutdown. Managed sessions acknowledge their existing cancellation signal
  without sending a redundant message to a closing worker.
- Resolve title templates before shell output arrives, using the launched program
  on Windows and clearing unavailable fields without exposing template syntax.
- Preserve shell titles as literal data and test rapid tab creation and closing
  across active and background tabs.
- Information tags now follow bounded, session-local Docker, cloud, Terraform, and environment selections published by supported shell integrations. Switching or leaving a nested shell clears stale selections instead of reusing values from another session.
- Information-tag customization previews supply samples for every enabled tag independently of live detection. Tag buttons remain selectable when disabled, keyboard navigation keeps a stable order and reveals the selected row, and Add custom tag stays reachable in narrow windows. Focus outlines remain visible over adjacent tags. Closing the window gives input to the confirmation dialog; canceling retains the customization page.
- Window and application quit requests now use Automexia's in-app confirmation when enabled, including native Windows close requests and macOS application Quit. A native Windows rehearsal covers cancellation, repeated close, confirmation, and the visible dialog.
- Raise the optional component host's Wasmtime minimum to 48.0.6 for the
  security fixes published on 2026-10-14. Preserve the existing feature set,
  capability boundaries and resource limits. Reject the affected 48.0.4 and
  48.0.5 versions in the dependency regression check.
- Keep Windows native-test cleanup bound to process creation times and retained
  handles, so recycled process IDs cannot select unrelated processes. Add stale
  ancestry, PID replacement, native cleanup, and session-recovery coverage.
- Make the native Windows session tests expect the Kubernetes and cloud tags as
  the whole two-part labels the application publishes, so the shared colour
  picker and window opacity checks wait for the complete deterministic context
  again instead of timing out. Product behavior is unchanged.
- Windows packages include Microsoft PSReadLine 2.4.5 for integrated Windows
  PowerShell sessions. This fixes misplaced input after shrinking and growing
  a pane on Windows installations that ship the older editor. The module stays
  inside Automexia's installation; user profiles and global modules are unchanged.
- Run trusted PowerShell prompt fixtures under an explicit process policy.
- Normalize temporary fixture paths before Windows short-name comparisons.
- Retain QA reader ownership when interruption lands during thread startup.
- Check typed WSL clone failures and their regression instead of UI wording.
- A failing `automexia workspaces` command printed only `workspace command failed
  (ReviewRejected)`, a code name that says nothing about the cause or the next step.
  It now prints one line with a fixed sentence for each failure (the input was
  rejected, the library could not be opened, the library changed since the preview
  or no revision was given, the request did not pass review, no migration or
  recovery is needed, the clock is unavailable) and keeps the code name as a stable
  `(code Name)` suffix for scripts. The sentences never repeat the input, path or
  library content, and a failure still changes nothing. Tests cover every code and
  the stale-entity-revision, no-recovery and over-size cases through the real
  command.
- The Docker information tag now appears in WSL panes. The Windows app never read the Docker client configuration inside a WSL distribution, so the tag showed only when `DOCKER_CONTEXT` or `DOCKER_HOST` was exported. The existing bounded, killable guest helper now reads `~/.docker/config.json` (at most 1 MiB, no links, no daemon contact) and shows the selected context, or `docker` for the default. An exported `DOCKER_CONTEXT` or `DOCKER_HOST` keeps its precedence, a distribution without a Docker client shows no tag, and older helper requests and replies stay compatible.
- The Git branch tag now appears in WSL panes whose working directory is on a Windows drive, such as `/mnt/c/work/app`. The helper previously reached every WSL file through the `\\wsl.localhost` redirector, so reading a repository on a mounted drive depended on how the redirector presents that drive, and the tag could be missing for repositories checked out on the Windows side. Paths below the default `/mnt/<drive>` mount are now read at the matching Windows path with the same link and volume checks native sessions use, a different automount root or a refused drive path falls back to the redirector, and a repository found in a parent folder, a worktree or a submodule resolves as in Git. Worktree and submodule pointers written by Git for Windows (`gitdir: C:/...`) and by Git in WSL (`gitdir: /mnt/c/...`) are translated in both directions, so the native Windows tag also shows the branch of a worktree that WSL created. The lookup stays bounded (4 KiB per file, 64 parent folders, the helper's deadline), runs nowhere but in the killable helper, and a machine without WSL, or a distribution without Git, shows no tag and no error.
- The AWS, Azure, GCP and Terraform information tags now appear in WSL panes the same way they do in native terminals. They previously showed only when the matching variable was exported, because the Windows app never read the cloud CLI profiles or the Terraform workspace inside a WSL distribution. The bounded, killable guest helper now reads the conventional files in the WSL home (`~/.aws/config`, `~/.azure`, `~/.config/gcloud`) and `.terraform/environment` of the current directory, using the same selection code as native sessions, with links rejected, 1 MiB per file and no provider command or network contact. Exported selectors keep their precedence, a distribution without these tools shows no tag, and overlong selectors or labels degrade to fewer tags instead of losing the Git branch or Kubernetes context.
- Update `zip` to 9.0.5 in the application and fuzz dependency graphs to resolve CVE-2026-115905. Extension bundle verification continues to use bounded, in-memory archive reads with one set of entry names.
- Update Wasmtime to 48.0.9, `url` to 2.5.9 and `rustix` to 1.1.6 for the advisories reported by CI. Replace the yanked `async-executor` 1.14.0 with 1.14.1.
- Restore the Windows session recovery fixture at the filename used by its existing test callers and assurance records.
- Automexia running inside a Flatpak sandbox no longer starts the host login
  shell with `TERM=xterm-automexia` unconditionally. It asks the host whether it
  has that terminfo entry and otherwise starts the shell with `xterm-256color`,
  so `clear`, `less` and `vim` on the host no longer report an unknown terminal.
  A `TERM` set through `env-vars` is now honored there too.
- The fuzz harness lockfile again matches the application's reviewed
  dependencies and release version after the December dependency updates, so
  the policy test that ties the two lockfiles together passes.
- The native window title now follows the selected tab. The periodic title
  refresh previously set it once per tab, leaving the last tab's title shown.
- Untitled output notifications are labelled Automexia Terminal instead of Rio.
- Windows notifications use the application ID that the installer's Start menu
  shortcut registers. They previously used an ID nothing registered.
- Linux notifications name Automexia Terminal and use its icon and desktop
  entry instead of Rio's.
- Restore shell integration and completions on Fish 3.3, including Ubuntu 22.04.
- Use library capabilities in RPM dependencies so Fedora and openSUSE can
  resolve their different runtime package names.
- The Intel macOS shell prerequisite step of the native QA jobs bootstraps
  micromamba from the pinned conda-forge package instead of a GitHub release
  asset. The asset behind the previous pin was re-uploaded with different
  content, so its SHA-256 check failed and the `Controlled raster (macos-26-intel)`
  job could not pass, which blocks the first alpha workflow. The installer now
  downloads the immutable package, verifies the SHA-256 of the package and of
  the `bin/micromamba` member, extracts only that regular file with a bounded
  read, and fails closed on a mismatch, a missing member or an unreadable
  archive. Tests cover each of those cases.
- A `df` row, or any listing row that starts with a path and continues in columns,
  was colored cyan as a whole as if it were a lone path (`pwd`). Its parts are
  colored now.
- A table printed after many other rows that have state words could lose its
  column titles and state colors, because their fields were counted against a
  limit shared with those rows.
- `env`, `export` and similar output no longer colors a whole assignment such as
  `HOME=/home/user` as a path. The name is a label and the value is a path, like
  every other `key=value` pair. See
  [Readable output](docs/user-guide/readable-output.md).
- A `psql` data row that starts with a number (` 1 | alice`) is no longer read as
  a numbered line of a code excerpt.
- # Quick Action editor pages no longer open scrolled past their first rows

  The page that follows a text field in the Quick Action editor could open
  scrolled down, hiding the explanation above the highlighted row. Text fields
  now say "Use this value" instead of "Continue to review".
- Fix Quick Actions that were hard to use or silently did nothing. The review now
  shows the whole command however long it is, and a reason an action cannot be used
  is shown in full instead of being cut off. Pasting works in the value prompt as
  well as the editor fields and no longer drops a command that ends with a line
  break. Pressing Enter on an empty required value, or typing a value your shell
  cannot carry safely such as a `%` in CMD, asks again with the reason instead of
  doing nothing. A command whose first word is a path such as `./deploy` is
  refused with a clear sentence. Messages that spoke in internal terms now say what
  to do, a save that fails says why and what to do next, and a refused save
  highlights the row to change. Leaving the editor without changes no longer asks
  to discard them.
- # Keep regular text regular after bold text

  Text drawn by the interface (settings, tables, menus) could come out in bold
  when a regular glyph was drawn for the first time after a bold one, because the
  glyph rasterizer kept the previous glyph's weight settings. Setting
  descriptions and other secondary text looked heavier than intended. Each glyph
  is now rasterized with its own weight, and a regression test covers it. The
  terminal grid is unchanged by this fix.
- The release workflow accepts the SBOMs that Syft 1.57 writes. That version
  names scanned files by their path inside the virtual scan filesystem (for
  example `/Cargo.lock` and `/packages/NAME`) instead of the host path and
  marks the scanned directory itself as analyzed, so the unsigned first alpha
  run stopped at SBOM preparation with a location outside the approved scan
  inputs. Preparation now reduces both spellings to the same approved relative
  names and still rejects every other rooted path, and the shared SBOM check
  accepts the directory entry whichever way the scanner marks it. Tests cover
  the rooted file names, their rejection when unapproved, and the directory
  entry.
- Retain private provider-file cleanup ownership when deletion fails, allowing a
  later revoke or shutdown to retry instead of losing track of the file.
  Retire handles immediately across revoke, disable, session, expiry and shutdown
  paths so cleanup failures cannot preserve or restore access.
- Replace the CMD resize fixture's typeahead-discarding wait with buffered,
  non-echoing input and verify every queued probe without changing output rows.
- Reject empty, stale and inconsistent QA reports; preserve valid XML during
  diagnostic redaction. Run independent tests after
  failures and smoke-test all enabled benchmark scenarios. Add explicit build
  storage-reserve checks without automatic cache deletion.
- Bound polling-benchmark waits, verify exact readiness identities and join
  producers before the next iteration instead of measuring detached workers.
- Prune build/private/tool caches before benchmark inventory traversal, and fail
  on unreadable source directories instead of silently omitting evidence.
- Apply pre-descent pruning to publication-document checks while preserving
  their distinct root-only scope and rejecting unreadable public directories.
- The command that the Connection Hub and the SSH picker copy or insert at the
  prompt now runs on OpenSSH clients older than 9.2. It contained hardening
  options that older clients do not know (`EnableEscapeCommandline` from 9.2,
  `ForkAfterAuthentication` and `StdinNull` from 8.7, `RemoteCommand` from 7.6),
  and OpenSSH exits with "Bad configuration option" for an unknown option, so the
  command failed on Ubuntu 22.04, Debian 11, RHEL 8 and 9, macOS 13 and older
  Windows clients. It now starts with a quoted `-oIgnoreUnknown=...` option that
  names exactly those settings. The reviewed argument vector and its fingerprints
  are unchanged.
- `automexia ssh-integration inspect --shell pwsh` is now accepted. The status
  report and the `+ssh` wrapper already list `pwsh` (PowerShell 7) as a supported
  remote shell, but the read-only preview command only knew `powershell`, so
  previewing a PowerShell 7 session failed with an invalid-value error.
- The Connection Hub's OpenSSH scan now reads configuration the way OpenSSH does.
  `HostName = example.com`, `Host=alias` and `User =name` no longer produce a
  host called `=` or a host name of `=`; a backslash is kept unless it escapes a
  quote, a backslash or a space (`User CORP\jdoe` was read as `CORPjdoe`);
  single quotes group arguments; a `#` inside a value is no longer a comment; a
  file saved with a byte order mark keeps its first `Host` line.
- Includes behave like OpenSSH. A relative `Include` inside an included file is
  resolved against the folder of the file you chose, `~/` works inside `.ssh`, a
  file included by several `Host` blocks applies to each of them, and the
  `Host` or `Match` line an included file ends with no longer captures the
  includer's following lines or hides the hosts that come after it. A folder
  whose name contains `[`, `]`, `*` or `?` is no longer read as a pattern, and a
  subdirectory matched by `Include conf.d/*` is ignored instead of stopping the
  scan.
- An `Include` that points outside the chosen folder, through a symbolic link, or
  at a variable such as `$HOME` is skipped with a diagnostic instead of failing the
  whole scan, so a single include of another tool's file no longer leaves the Hub
  empty. Nothing outside the chosen folder is ever read.
- The managed OpenSSH argument vectors that Automexia reviews for direct, routed
  and tunnel sessions now start with an exact `-oIgnoreUnknown=...` option naming
  the hardening options that older clients do not know (`EnableEscapeCommandline`
  from OpenSSH 9.2, `ForkAfterAuthentication` and `StdinNull` from 8.7,
  `RemoteCommand` from 7.6) plus `UseKeychain`. OpenSSH exits with "Bad
  configuration option" for an unknown option, so managed launch, once enabled,
  would otherwise have failed on Ubuntu 22.04, Debian 11, RHEL 8 and 9 and macOS
  13. The copied command carries the same single option instead of prepending a
  second one. Managed launch itself stays disabled behind its protected gate. The
  session-launch contract is revised to v8; v7 is kept as a pinned historical
  copy.
- Add Connect… (SSH) to the command palette with recent-first public host search,
  independent filters, and visible system OpenSSH ownership.
- Keep host review bound to its selected identity across navigation and refresh;
  remove hidden Hub section hit targets from the dedicated picker.
- Exclude conditional Match values and Include paths from static inventory.
- Cache normalized catalog sort keys once per projection to avoid repeated
  allocations during search. Add model, controller, native keyboard and bounded
  catalog benchmark coverage.
  Managed connection launch remains protected and unavailable in this build.
- `automexia +ssh` and `automexia ssh` no longer refuse to connect with OpenSSH
  8.6 and older. Those clients do not print `SessionType`, `StdinNull` or
  `ForkAfterAuthentication` in `ssh -G`, which automatic mode required, so it
  stopped with "unable to determine safe interactive SSH mode" on Ubuntu 20.04,
  Debian 11, RHEL 8 and older Windows and macOS clients. Missing options now take
  their defaults only when all three are absent; partial or truncated output is
  still rejected.
- `automexia +ssh` and `automexia ssh` no longer refuse to connect when OpenSSH
  reports a requested terminal. A real client prints `requesttty true` or
  `requesttty false` in `ssh -G` (for `-t`, `-T`, `-N`, `RequestTTY yes` and
  `RequestTTY no`), but the wrapper only recognized `yes` and `no`, so any
  invocation or configuration that asked for a terminal stopped with "unable to
  determine safe interactive SSH mode". The terminal definition install
  (`--terminfo`) read the same output the same way and now skips hosts whose
  configuration forbids a terminal.
- `automexia +ssh` no longer sends Automexia's own terminal type to remote hosts.
  A pane's `TERM` is `xterm-automexia` when its terminfo entry is installed, and
  OpenSSH forwarded it to hosts that have no such entry, where `clear`, `less`
  and `vim` failed with "unknown terminal type". Native, automatic-fallback and
  `-t` command runs now start `ssh` with `xterm-256color` instead. Another
  terminal type, such as `tmux-256color`, is left alone.
- Build the Windows x86_64 installer's packager from its locked Cargo source
  instead of a prebuilt third-party download that needed the runner image's
  `unzip`. A newer hosted Windows image dropped that tool, which failed the
  0.0.5-alpha Windows package jobs, so no installer for that release was
  published and the previous alpha stayed the newest download. Windows ARM64,
  which never runs that packager, no longer installs it.
- Check WSL when several distributions are registered, as Docker Desktop causes.
  A plain `wsl` is now checked against the distribution `wsl.exe` marks as its
  default instead of being skipped without a message.
- Stop offering **Install eza** when APT has no `eza` package to install, as in
  a new distribution whose package lists are empty and in releases that never
  carried it. WSL setup now says to run `sudo apt update` and check again.
- Recognize an `eza` installed by hand in `~/.local/bin`, `~/.cargo/bin`,
  `/snap/bin` or Homebrew's Linux folder, which the setup check's bare `PATH`
  could not see.
- Explain when PowerShell policy blocks command tags and timing, with recovery
  guidance that preserves the user's policy and native shell input.
- Run the CPU steal unit test on Windows. It patched `os.sysconf`, which Windows
  does not have, so the Windows controlled raster job in the native accessibility
  workflow failed before it reached the native UI Automation checks.
- Replace the yanked `owned_ttf_parser` 0.25.1 with 0.25.3 and update `ab_glyph` to 0.2.33, the release that builds against it, so the RustSec audit and the minimum-Rust-version check pass again. The Cargo Vet exemptions follow the new versions.

### Security

- Bound normal config/theme loads and legacy migration trees, reject non-local
  image paths consistently, and add adversarial size, encoding, symlink,
  recursion, storage, and recovery tests.
- Add cross-platform worker/PTY lifecycle tests, PTY startup/throughput
  benchmarks, extension-runtime ASan/TSan coverage, and controlled execution of
  every Criterion target.
- Enforce a feature assurance ledger covering every workspace component, all
  benchmark and fuzz targets, eight quality dimensions, and native
  Windows/Linux/macOS workflow evidence without treating external hardware or
  untested Linux distributions as passed.
- Replace automatic launch-time profile/WSL provisioning with signed,
  session-only package resources. Persistent integration now requires the
  explicit `automexia shell-integration install` command, honors PowerShell
  execution policy, and transports WSL scripts as bounded raw UTF-8 to a fixed
  command instead of an encoded decoder pipeline.
- Add a versioned, mutation-tested GitHub repository-protection contract with
  exact required checks, SHA-pinned Action policy, read-only workflow tokens,
  fail-closed rulesets, CODEOWNERS validation, hosted-run freshness/exact-head
  proof, authenticated audit, and bounded idempotent application.
- Enable all currently available remote safeguards: squash-only merging,
  source-branch cleanup, update-branch support, web DCO signoff, selected
  SHA-pinned Actions, Dependabot alerts/security updates, and immutable future
  releases. Plan, billing, reviewer-capacity, private-reporting, and secret-
  scanning prerequisites remain explicit release blockers.
- Allocate synchronized-update storage only when used and release unusually
  large OSC, APC, and synchronized-update high-water allocations after a
  sequence terminates or is cancelled.
- Preserve small-buffer reuse, add overflow-safe size accounting, allocation
  regressions, architecture enforcement, and a parser-construction benchmark.
- Hardened protected releases with final-artifact allowlisting, exact Windows
  publisher and timestamp validation, controlled Defender scanning, inside-out
  macOS hardened-runtime signing/notarization, final-package SBOMs, checksums, and
  provenance/SBOM attestations. Isolated executable signing inputs, exact portable
  archive/version contracts, final-package GPU/PTY/WSL smoke, and evidence binding to
  the approved publisher and exact scanned package hashes prevent unsigned or stale intermediates
  from being mistaken for release artifacts. Added a safe false-positive response
  that never disables endpoint protection or installs blanket exclusions.

  Windows packages now sign every PowerShell/format resource before packaging and
  verify all embedded signatures. SBOMs include the tagged Cargo lock graph and
  must agree semantically across SPDX/CycloneDX. Stable publication requires a
  byte-identical two-cold-build Linux check, repository immutable releases, a new
  tag release, and non-overwriting asset upload.
- Replace developer-machine usernames and hostnames in test fixtures with stable
  fictional identities so repository examples do not retain local environment
  details.
- A directory name containing an escape or bell byte can no longer inject terminal
  sequences through shell integration. Bash, Zsh, Fish and PowerShell now
  percent-encode the OSC 7 location report, remove control characters from the
  window title, and show them as `?` in the prompt's path row, so a cloned
  repository or an unpacked archive cannot run an OSC 52 clipboard write or spoof
  the screen just because the shell is inside it. A `;`, `?`, `#` or `%` in a
  directory name also no longer truncates or misreads the directory that new
  panes inherit. Behavior for ordinary names is unchanged. Found by reviewing a
  fix in the Ghostty terminal (commit 6eb24a0f, MIT).
- Sealed validated connection profile and recipe wrappers, rejected hostile bidi
  plan overrides and duplicate review identities, correlated authentication
  completions with the active operation, canonicalized event IDs, and replaced
  planner panic paths with explicit errors.
- Preserved one managed Hub focus target after selection refreshes, added live
  loading progress and route-aware modal focus cycling, and replaced debug
  action summaries with stable labels that omit projected value contents.
- Expanded the F2 contract to 30 required regressions and added mutation ratchets
  for validation bypasses and planner panic primitives.
- Added revisioned compare-and-swap persistence for OpenSSH favorites, tags, and
  recent-use metadata with a private no-follow writer lock and overflow/stale-
  writer rejection.
- Retained one validated previous generation, reported fallback origin
  truthfully, and required exact reviewed revision for explicit recovery.
- Added contention, malformed-primary, recovery, legacy migration, atomic
  rotation, no-follow, bounded serialization, and Windows private-ACL coverage
  without adding process, network, credential, or PTY authority.
- Add a non-activated direct OpenSSH review contract for one concrete inventory
  alias or bounded literal host. The pure model binds a single redacted argument
  to the F2 profile/source/capsule revisions, canonical `ssh` identity,
  `session.launch`, validated current identity observation, trust state, and fresh
  review fingerprint; forged plans, inapplicable trust, misleading literal
  targets, and hostile, ambiguous, or stale input fail closed. A responsive,
  accessible Connection Review exposes only public summaries and remains disabled
  while M2 protected approval, process/PTY ownership, and native evidence are
  pending.
- Treat agent hook payloads, spool files, rule files and the text shown on
  approval cards as untrusted: bound their size, reject unknown fields and
  versions, and strip control characters and direction overrides before
  printing. A hook that cannot decide says nothing and exits successfully, so
  the agent keeps its own prompt and a missing or older Automexia never blocks
  an agent.
- Treat the managed policy folder as untrusted input until the Ed25519
  signature, the policy hash and the trusted keys agree. Refuse links, oversized
  files and unknown fields, and say plainly when a folder is writable by the
  people the policy constrains.
- Neutralize spreadsheet formulas in CSV exports, write exports as private files
  and never replace an existing file without `--force`.
- Bound post-merge release approval counting to the exact reviewed pull-request
  head and align CI policy checks and platform documentation with the
  GitHub-Free runner model.
- Add fail-closed GitHub-Free/private workflow, repository-policy, and
  stable-release mutation coverage; private paid environments and rulesets
  remain explicitly external manual-governance prerequisites.
- Update Wasmtime to 48.0.11, `serde_json` to 1.0.157 and `curve25519-dalek`
  to 5.1.0 for the advisories reported by CI, and replace the yanked
  `pin-project-lite` 0.2.17 with 0.2.19. The workspace now requires at least
  Wasmtime 48.0.11 and `serde_json` 1.0.157.
- Escape OSC 9 and OSC 777 notification text before building a Windows toast,
  so terminal output cannot inject toast elements such as buttons, protocol
  activations or remote images. Text containing `<` or `&` is now shown instead
  of silently failing to load.
- Bound output-requested desktop notifications to 256 title characters, 2048
  body characters and three notifications per five seconds. This also bounds
  the sender threads a program can start.
- Escape markup in Linux notification bodies when the notification server
  renders body markup, so output cannot add links or load remote images.
  Control characters are removed from notification titles and bodies.
- Coalesce BEL output to at most one bell event per 200 ms per pane. A stream
  of BEL bytes no longer queues one UI event, and on Linux one audio thread,
  per byte.
- Update Wasmtime to 48.0.12 for RUSTSEC-2026-0691, RUSTSEC-2026-0692 and
  RUSTSEC-2026-0693 reported by CI. The workspace now requires at least
  Wasmtime 48.0.12.

### Earlier entries recorded outside fragments

#### CP3.3 trusted native imports and workspace task bridges

- Added capability-free parsers for explicitly supplied PowerShell, Bash, Zsh,
  Fish, CMD/DOSKEY, and Git alias inventories with hostile-input rejection,
  explicit selection, portable rename, conflict review, dry-run defaults, and
  atomic revision compare-and-swap import.
- Added exact insert-only just, Task, and mise workspace task bridges without
  recipe parsing, task discovery/listing, provider execution, network access,
  credential reads, or task execution.
- Added private path-free digest/revision trust receipts, dry-run trust and
  revocation, conflict/rename/removal lifecycle, no-follow and read-only lookup,
  bounded background workspace caching, revocation reconciliation, and final
  review/insertion authorization checks.
- Added six management commands, focused parser/import/trust/runtime/UI tests,
  a schema-1 contract and mutations, aggregate source-boundary ratchets, nightly
  fuzzing, parser/trust benchmarks, ADR 0021, and synchronized documentation.

#### CP3.2 reviewed DevOps Quick Action packs

- Added 11 immutable Git, Docker/Compose, Kubernetes, OpenShift, Helm,
  Terraform, OpenTofu, AWS, Azure, Google Cloud, and OpenSSH manifests with 33
  typed, disabled-by-default actions and no default aliases.
- Added pure provider absence/version/completion health, effect/risk floors,
  manifest-aware alias denial, overlay-safe updates, stale-digest/version-
  regression rejection, and explicit deprecation replacements.
- Added dry-run-first `automexia packs list/show/doctor/enable`; preview exposes
  exact argv, effect, risk, documentation, alias eligibility, registry digest,
  and revision. Applied enablement rejects an already-stale revision before
  store creation, rechecks compare-and-swap, refuses overwrite, and leaves
  aliases disabled.
- Froze the complete reviewed registry payload with an initialization-time
  digest assertion, tightened HTTPS host and completion-policy validation, and
  fixed version-only upgrades to remain unchanged while functional metadata
  changes are updated.
- Added 14 pack unit/integration cases, five CLI parser/rendering/preflight
  cases, Criterion targets, nightly fuzzing, an exact-payload machine contract,
  eight mutation tests, CI/xtask wiring, and synchronized architecture, roadmap,
  testing, security, CLI, and feature documentation.

## [0.3.13] - 2026-08-11

- Audited downstream baseline applied to Rio commit
  `7d595af583f6ef1ea6036a66b367ba1e5a84d4a2`.
