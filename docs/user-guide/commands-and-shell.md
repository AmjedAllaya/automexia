# Commands and shell workflows

Normal commands belong to the real shell. Automexia commands control the
terminal around it.

## Command ownership

| Layer | Owner | Use it for |
|---|---|---|
| Shell command line | PowerShell, CMD, Bash, Zsh, Fish, or another shell | Programs, scripts, pipes, redirects, aliases, environment expansion |
| Automexia CLI | Automexia | Launch directory, shell choice, logging, and shell-integration maintenance |
| Command palette | Automexia | Discoverable terminal, window, tab, pane, search, and appearance actions |
| Repository commands | Cargo and repository tools | Building, testing, packaging, and contributing to Automexia |

The shell owns quoting, history, cursor movement, expansion, pipelines,
completion, and execution. Last-command actions can explicitly read retained
text between precise shell-integration markers; they do not infer commands
from prompt-looking output or execute copied text.

Opening or closing a split must leave editable text beside its prompt. On
Windows, the first input immediately after a pane/window size change may wait
up to 50 ms for the native editor to settle; normal typing is not delayed.
No refresh key or command is sent to the shell, and your shell profile is not
modified. Linux/macOS keep their native PTY resize behavior.

## Run ordinary commands

Run normal shell commands in a pane:

```text
git status
cargo test
ssh example-host
```

Run scripts and other tools normally. Enter pipes, redirects, globs, command
substitution, functions, and environment expansion in the shell.

On Windows, a command-line tool that asks for its console window, such as a
credential helper or a cloud sign-in, gets one that belongs to the terminal
window, so the window it opens appears in front of the terminal. This needs the
console that release packages include. With the console built into Windows, such
a window can still open behind the terminal.

## Search from the command line

Enter `amx google rust async tutorial` to open a Google search in your default
browser. [Google search](google-search.md) explains quoting, offline preview,
session helper availability and privacy.

## Launch-time CLI

The installed syntax is:

```text
automexia [OPTIONS] [COMMAND]
```

Use documented options to choose a working directory, shell, configuration, or
logging behavior. Arguments after an explicit executable belong to that
executable, not to Automexia. Prefer typed program plus argument arrays in
shortcuts and automation.

## Command palette

Open the palette to find actions, look up shortcuts, or reach hidden controls.

Choose a category with the arrows and Enter, or click it. The first command is
selected; the Back row is one Up away. The fixed header Back button stays
available while scrolling or searching. Alt+Left also returns to the category list.
Type any command or category name to search globally without drilling down.
Clear the query to resume browsing. Esc closes the palette. See
[palette controls](../KEYBOARD.md#command-palette) for paging and mouse scrolling.

The palette and shortcuts invoke the same application action. While the palette
is open, its keystrokes do not reach the PTY. Closing it restores the prior
focus target.

## Session-only shell integration

Shell integration can show prompt metadata, paths and status, mark command
boundaries, and decorate listings without changing piped objects.

Normal launch uses session-only integration. Persistent profile changes are not
required for ordinary Automexia sessions.

Use the documented maintenance commands to inspect, preview, install, repair, or
remove only Automexia-owned persistent integration. Automexia does not bypass
PowerShell execution policy or other operating-system policy.

Choose persistent installation only for an explicit need such as nested shells
outside normal Automexia launch. Session-only behavior is the preferred default.

## Keeping your own prompt

By default, Bash, Zsh, PowerShell and Command Prompt show Automexia's `λ` prompt. To see your
own instead, such as Starship or Oh My Posh, turn on **Keep my shell's prompt** in Settings, or
set `keep-shell-prompt = true`. It applies to new panes and tabs. Fish always keeps its own
prompt.

With the setting off, Automexia's prompt also replaces one that a tool in your startup files
draws, such as Starship. In a Bash login shell, that tool's prompt can still show once, on the
first line.

Automexia still marks where your prompt, your command and its output begin, so jumping between
commands and the last-command actions keep working. Two things differ:

- Command badges, timing and context tags are drawn only on an empty line at the top of your
  prompt. A prompt without one shows none, because Automexia never draws over your prompt's text.
- A Command Prompt `PROMPT` longer than 80 characters is left exactly as it is, without command
  marks.

## Jump between completed commands

Use the documented previous/next-command shortcuts or palette actions to move
the selected pane between retained semantic command boundaries.

Navigation scrolls the selected pane. It does not edit input, submit or rerun
commands, or move other panes. Without supported prompt markers, it does nothing.

## Last-command actions

Open the command palette with `Ctrl+Shift+P` on Windows/Linux or
`Cmd+Shift+P` on macOS. Search for **Last-command actions**, or browse
**Search & History**, then press Enter. `Ctrl+Shift+F8` also opens the submenu
in the Automexia binding profile (customizable in the palette). Choose an action with the arrows and
Enter, type its name, or click it. Escape closes the palette; its Back button
or Alt+Left returns to Search & History. No permanent cards or gutter are added.

| Action | Result |
|---|---|
| Copy command | Copies the retained command text without the prompt or output. |
| Copy output | Copies the complete retained output as plain text, without ANSI escapes or the next prompt. |
| Select output | Selects that output in the terminal and scrolls its start into view. |
| Reinsert command | Pastes a single logical command into an empty integrated prompt; review it, then press Enter separately to run it. |
| Jump to start | Scrolls to the command's prompt without changing shell input. |
| Send to agent | Pastes the command, its exit status, folder and the end of its output into the one agent pane of this window and switches to it, without pressing Enter. |
| Save as Quick Action | Suggests a name for the command and saves it when you press Enter, so you can use it again. `Ctrl+Shift+E` (`Cmd+Shift+E` on macOS) does this without the menu. See [Save a command in two keys](quick-actions.md#save-a-command-in-two-keys). |

These actions target the latest completed command in the selected pane, captured
when the submenu opens. They read the live terminal history when activated;
opening the menu does not copy, store, or log command/output contents. A later
command cannot silently replace the captured target. Tab/pane changes, terminal
replacement, clearing, reset, alternate-screen transitions, or SSH integration
scope changes make a captured target unavailable. Reopen the submenu to target
the current terminal again.

Shell integration must supply complete boundaries. Commands without precise
input markers cannot be copied or reinserted. Soft-wrapped single-line commands
and output are read as logical lines after resize, including Unicode. Ambiguous
multiline commands and secondary prompts are refused instead of guessed.
Fish's current native prompt boundary does not identify the exact typed text,
so command copying/reinsertion is unavailable there, and saving asks you to type
or paste the command; complete output ranges
remain usable. Shells without integration retain ordinary selection and copy.

**Send to agent** finds the pane through the
[agent workspace](agent-workspace.md#send-a-failed-command-to-an-agent), which
must be on with the agent's hooks installed. When no agent pane, or more than
one, is found, the same text is copied to the clipboard and the menu says so.
It keeps the last 200 lines, at most 16 KiB. Read it before you press Enter: it
goes to the agent's service like anything you type there.

Reinsertion requires an empty prompt, including any continuation rows, and is
unavailable while a program is running or Vi navigation is active. Control
characters and unsafe multiline separators are refused. It never adds Enter,
reconnects SSH, or launches a process. You decide whether to execute the inserted
text in the current shell and working directory. Holding the palette's Enter
key cannot submit it: release the key and press Enter again.

Expired, incomplete, oversized, and concealed-text ranges fail with a quiet
message. Output actions do not silently copy a truncated tail; empty output
leaves the clipboard unchanged. Ordinary selection remains available for a
smaller range. Inline table decoration and status colours are presentation only:
copying uses the underlying terminal text. Visibly printed secrets cannot be
identified reliably; review sensitive output before explicitly copying it to
the operating-system clipboard. No recovery history or new output buffer is
created by this feature.

## Readable output rows

Completed command highlights use small gaps between row bands instead of one
solid coloured block. This applies to Kubernetes, container and other tabular
output, as well as ordinary multi-line results. The existing success/failure
colours and completion pulse are retained; reduced motion keeps the bands static.

These are visual gaps, not extra blank lines. Column positions, wrapped text,
selection, copy, search and shell cursor movement still use the original terminal
grid. The gap scales with cell height (normally 2–3 logical pixels, capped at 4), and the
larger gap before the next prompt is unchanged. Output without supported command
boundaries and full-screen applications keep their normal terminal behavior.
For more space between the text itself, the existing `line-height` setting applies
uniformly to the terminal; see [configuration](../CONFIGURATION.md).

## Command boundaries and pane borders

After a marked command completes, a short inset accent separates its output
from the next prompt. The accent is at most 48 logical pixels and shrinks in
narrow panes; it is not a draggable pane border. Continuous pane dividers remain
unchanged. The timestamp, duration and status symbol stay on their existing row.
Output shading, row gaps and the single completion pulse are unchanged, including
reduced-motion behavior. No empty terminal rows are inserted and copying output
does not include this decoration. Very small or invalid geometry omits the accent.

## Operational status colours

Supported plain-text status rows use the configured output palettes. General
logs and CLI errors are controlled in **Terminal output colors**; Kubernetes
resource statuses have a separate **Kubernetes status colors** switch and palette.
These display settings do not depend on DevOps context detection. The original
words and columns are not rewritten.

Plain paths from `pwd`, `No resources found` notices, and `logout`/`exit` messages
use the general **Information** colour (cyan by default), including in WSL. A row
that starts with a path but continues in columns separated by two or more spaces
(`/dev/sda1   50G   30G   63%   /`, a `df` row) is a listing, not a lone path, so
[readable output](readable-output.md) colors its parts instead.
Change this in **Terminal output colors** by editing the Information preview.
**Highlight recognized output** and the text/background style apply across shells;
explicit ANSI colours from applications remain authoritative. Unrecognized prose
is left neutral.

| Colour | Meaning | Examples |
|---|---|---|
| Cyan | Finished, stopped cleanly, informational or running without known health | `0/1 Completed`, `Succeeded`, `Exited (0)`, `Up 2 minutes` without a health result |
| Green | Known full readiness/health or a successful command summary | `1/1 Running`, `(healthy)`, `Ready True`, `Apply complete!` |
| Amber | Partial/unknown readiness, waiting, paused or transitional | `0/1 Running`, `Pending`, `Terminating`, `NotReady`, `(Paused)`, `(health: starting)` |
| Red | Explicit failure or adverse condition | `CrashLoopBackOff`, `Init:Error`, `OOMKilled`, `Exited (137)`, `DiskPressure True` |
| Blue | Verbose diagnostics, not a health result | Declared `DEBUG` or `TRACE` log levels |

`0/1 Completed` can be normal for a job that finished successfully; it is not a
ready running service. Read the status text as well as its colour. The command
completion backdrop still describes the command's exit code: a successful
`kubectl get` does not mean every returned resource is healthy.

The recognizer covers Kubernetes/oc pod rows (including `pod/name` kind prefixes),
common container-list statuses, condition booleans, log levels and existing
build/error summaries.
Unknown/custom or wrapped fragments may remain unclassified. Applications with
explicit colours keep them; Automexia does not override `kubecolor` or a tool's
own ANSI palette. Bare zero-error counts are not treated as log-level prefixes.
Plain CLI diagnostics, including kubectl `Error from server` messages, use the
general error color. Turning off Kubernetes status colors does not disable
those diagnostics. Turning off detected-log highlighting leaves them plain
unless the command itself supplies ANSI colors.
See the [colour decision](../adr/0052-truthful-operational-status-colours.md).

## Search, selection, and clipboard

Search operates on the selected pane or documented visible-workspace scope.
Selection and copy are explicit. Paste never adds Enter. Clipboard operations
and overlays remain bound to the focused route. Pasting a copied screenshot
[pastes the path of a saved file](files-and-images.md#paste-a-screenshot-into-a-program-or-agent).

With a Japanese, Chinese or Korean input method, the text you are still composing
appears where it will be typed, underlined, in the terminal, the search bar and
the command palette, and in the table filter line. Only the finished text is
entered.

See [Keyboard](../KEYBOARD.md) and
[Productivity](productivity.md).

## Aliases

Use native shell aliases for short, stable commands. Existing user aliases and
profiles remain user-owned.

If Automexia generates a supported alias file, preview the exact content and
destination first. Activation, collision decisions, rollback, disable, and
removal are explicit. The generated file remains inert until the user invokes
an alias in the native shell.

See [Shell aliases](../DEVOPS-ALIASES.md).

## Contributor commands

Repository commands are for developing Automexia, not for ordinary terminal
work:

| Command | Purpose |
|---|---|
| `cargo ready` | Run the contributor gate without launching |
| `cargo ci` | Run the repository CI alias |
| `cargo qa` | Run deeper assurance checks |
| `cargo storage` | Inspect repository build storage |
| `cargo purge` | Remove verified repository build artifacts |
| `cargo xtask doctor` | Inspect contributor prerequisites |

Use the current [Contributor CLI](../CLI-REFERENCE.md) as the authority for exact
commands and platform limitations.

## Decision guide

1. For a normal tool or shell command, type it in the shell.
2. For a window, tab, pane, search, or appearance action, use a shortcut or the
   command palette.
3. For launch-time behavior, invoke the Automexia CLI from the calling shell or
   shortcut.
4. For a frequent stable shell command, use a native alias.
5. For Automexia development, use the repository contributor commands.

For saved commands and explicitly approved multi-step execution, see
[Quick Actions and reviewed workflows](quick-actions.md).

Advanced unreleased command products, integrations, and commercial workflows
are private and are not described by this guide.

## Assurance evidence anchor compatibility

These headings preserve source-owned feature-matrix references after the
public documentation consolidation. They do not expand shipped behavior,
reintroduce private plans, or replace the current status stated above.

### Provider Aware Quick Actions

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.
