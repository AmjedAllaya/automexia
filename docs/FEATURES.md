# Public feature catalog

This catalog describes only the free terminal capabilities intended for public
documentation. It is not a roadmap. Unreleased advanced work and all commercial
planning are maintained only in the ignored private documentation area.

A source module, fixture, test, or internal type is not evidence that an
unlisted product capability is available.

## Terminal capabilities

| Capability | Public behavior | Documentation |
|---|---|---|
| Terminal emulation | VT/CSI/OSC/DCS parsing, Unicode text, scrollback, reflow, search, mouse reporting, and keyboard selection | [Architecture](ARCHITECTURE.md), [testing](TESTING.md) |
| Native shell sessions | Unix PTY and Windows ConPTY launch, resize, ordered input, exit reporting, and cleanup | [Platforms](PLATFORMS.md), [troubleshooting](TROUBLESHOOTING.md) |
| Windows, tabs, and panes | Independent windows, tabs, pane-local tabs, mnemonic fresh/cloned splits, focus movement, divider resizing and grouped discovery with left-arrow Back; current-source shortcut labels follow effective configuration | [Keyboard](KEYBOARD.md), [terminal guide](guide/terminal-experience.md) |
| Administrator windows | On Windows, **Open as Administrator** asks for permission and opens a marked second window that runs the current shell with administrator rights | [Start and launch](user-guide/start-and-launch.md#9-open-as-administrator-on-windows) |
| Default terminal | Asks once whether to be the computer's default terminal (Windows, Linux, BSD, macOS) and sets or restores the choice from Settings, the command palette or the command line | [Start and launch](user-guide/start-and-launch.md#10-make-automexia-your-default-terminal) |
| Program and agent status | Tab, local tab and pane markers for programs that report they are working, waiting, finished or failed (OSC 7501), with no setup for Claude Code 2.1.295 and later | [Terminal guide](guide/terminal-experience.md#program-and-agent-status) |
| Search and selection | Scoped search, keyboard and pointer selection, copy, paste, and command navigation | [Keyboard](KEYBOARD.md), [productivity guide](user-guide/productivity.md) |
| Last-command actions | Copy command/output, select output, reinsert without Enter, jump to a retained shell-integrated command, and send a command and its output to an agent pane | [Commands and shell workflows](user-guide/commands-and-shell.md#last-command-actions) |
| Quick Actions | Visual command editing, one-key insertion without Enter, copy, most used and pinned actions first, a check first for risky commands, and explicitly approved integrated-shell workflows with pause/cancel | [Quick Actions](user-guide/quick-actions.md) |
| Appearance | Fonts, themes, opacity, cursor choices, line spacing, and saved appearance preferences | [Configuration](CONFIGURATION.md), [customization](user-guide/customization.md) |
| Shell integration | Session-local integration for supported shells, prompt metadata, and object-preserving listings | [Shell integration](SHELL-INTEGRATION.md) |
| Explicit web search | `amx google`, `amx search` and `amx docs` use encoded queries, default-browser handoff and offline URL preview | [Browser search](user-guide/google-search.md) |
| Explicit local tools | `amx find` uses installed ripgrep; `amx explain` displays offline tealdeer examples, with bounded execution and argument previews | [Local tools](user-guide/local-tools.md) |
| Named places | `amx cd desktop` changes to a named folder from the platform's own answers, including the Windows folders in WSL, with no history or stored data | [Go to a named place](user-guide/places.md) |
| Directory opening | `amx open` hands an existing directory to the desktop file manager, with a non-launching destination preview | [Open a directory](user-guide/open-directory.md) |
| File editing | `amx edit` requests VS Code or Insiders at a file/line/column, with user preferences, disable and no-launch preview | [Edit a file](user-guide/edit-file.md) |
| Git screen | `amx git` shows changed files, diffs and warnings, and stages, commits, pushes, pulls and undoes from the keyboard with the installed Git; `--all` lists what is unsaved or unpushed in every repository under a folder, and `--practice` teaches the keys on a made-up repository | [Git screen](user-guide/git-screen.md) |
| Reviews | `amx review` lists the pull requests and merge requests waiting for you across your GitHub, GitLab and Azure DevOps accounts, searches them together with your commits, decisions and saved chats, sends your review, merges, and reads them with their checks, security alerts and changes, lists the issues assigned to you and starts a branch for one, approves waiting deployments, through each service's command line tool; off until turned on | [Reviews](user-guide/review.md) |
| Chats | `amx chat` keeps copies of ChatGPT, Claude and Gemini chats from their exports, to search, mark and write to Markdown, on your computer only | [Chats](user-guide/chats.md) |
| AI app connector | `amx mcp` lets Claude, Codex, Gemini and other apps list and read your reviews, draft comments only you send, and save a chat; off until turned on | [Connector](user-guide/connector.md) |
| Repository navigation | `amx repo` opens GitHub.com/GitLab.com repository or issue pages from local Git metadata, with offline preview | [Open a repository](user-guide/open-repository.md) |
| Agent workspace | First version, off by default: shows which AI coding agent pane is working or waiting, answers approvals from one terminal board, and saves a restorable copy of the project before each prompt | [Agent workspace](user-guide/agent-workspace.md) |
| Local and inline images | Bounded local raster preview plus Sixel, Kitty, and iTerm2 protocol images | [Image previews](IMAGE-PREVIEWS.md) |
| OpenSSH interoperability | Ordinary system OpenSSH use and explicit, reviewed local inventory behavior described in the public guide | [Remote connections](guide/remote-connections.md), [SSH inventory](SSH-INVENTORY.md) |
| Accessibility | Keyboard-only operation, focus models, high-contrast support, reduced motion, and renderer-neutral accessibility semantics | [Accessibility](ACCESSIBILITY.md) |
| Configuration and migration | TOML configuration, transactional reload, platform overrides, and non-destructive migration | [Configuration](CONFIGURATION.md), [migration](MIGRATION.md) |
| Problem reporting | **Report a Problem** in the command palette shows the version, system and processor type it would fill in, then opens the bug form in your browser when you agree; Automexia sends nothing itself | [Troubleshooting](TROUBLESHOOTING.md#report-a-reproducible-issue) |
| Platform packages | Windows, macOS, and Linux packaging with checksums, provenance, and platform signing requirements | [Installation](INSTALLATION.md), [release trust](RELEASE-TRUST.md) |

## Contributor capabilities

The public repository also documents build, test, packaging, security, and
extension-safety contracts needed to maintain the free terminal:

- bounded and cancellable background work;
- one owner for every PTY, process, terminal state, and renderer surface;
- explicit capability boundaries for installed code;
- untrusted-input validation and redacted diagnostics;
- architecture, dependency, fuzz, resource, and release checks; and
- honest separation between local source evidence and native release evidence.

See [Architecture](ARCHITECTURE.md), [Extensions](EXTENSIONS.md),
[Testing](TESTING.md), [Security](../SECURITY.md), and
[Contributor CLI](CLI-REFERENCE.md).

## Publication boundary

The absence of a feature from this catalog is intentional. Do not infer
unreleased integrations, services, specialized workflows, automation products,
provider products, organization features, or commercial packages from source
names or private development scaffolding. Publication requires an explicit
review under [the private documentation policy](PRIVATE-DOCUMENTATION-POLICY.md).

## Free shell-productivity source foundations

The free source boundary includes explicit insert-without-execute actions,
opt-in native aliases, reviewed static packs, and bounded candidate imports.
CP3.3 remains non-executing and release-gated by the feature catalog and native
evidence. See [DEVOPS-ALIASES.md](DEVOPS-ALIASES.md).
