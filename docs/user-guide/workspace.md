# Workspaces, tabs, and panes

Use windows and tabs to separate tasks. Use split panes to keep sessions visible
together, and pane-local tabs to switch sessions within one pane.

A session runs a shell or program through its own pseudo-terminal (PTY), the
connection that carries terminal input and output.

## The workspace hierarchy

```text
OS window
└── window-level tab
    └── split layout
        ├── pane
        │   ├── local tab
        │   └── local tab
        └── pane
            └── local tab
```

| Object | What it changes | Best use |
|---|---|---|
| **OS window** | Completely separate desktop window and PTY collection | Separate monitor, desktop, or independent project context |
| **Window-level tab** | Switches the whole workspace shown in that window | Large context changes: project A vs project B, local vs operations |
| **Split pane** | Shows another live session beside the current one | Work that must remain visible simultaneously |
| **Pane-local tab** | Replaces only one pane's active session | Alternate shells/tasks inside one region while sibling panes stay fixed |
| **Session** | The actual shell/program attached to a PTY | Where commands and terminal applications run |

## Which approach should I use?

### Closing a window or quitting

The close control closes only its window; Quit closes the application. Current
source dismisses confirmed closing windows before waiting for shell cleanup.
Cancellation keeps the window and its sessions open. Other windows remain
usable when only one is closed.

Closing the last window, or quitting, first asks **Close Automexia?** and says
that all sessions in the window will be closed. Press `Y` to close, or `N` or
`Escape` to keep it. Set `confirm-before-quit = false` to skip the question.

Shells and their owned child processes are still cleaned up after dismissal;
the process may remain briefly while that finishes. Save work before confirming
close. This correction is in current source, not the earlier 0.4.0 download.

### Use a window-level tab for a different workspace

Use a window-level tab to switch workspaces within one window.

Examples:

- application work vs infrastructure work;
- a data or media task vs its logs and generated output;
- project A vs project B;
- one long-running TUI workspace vs another.

Create one with:

- Windows/Linux/BSD: `Ctrl+T`
- macOS: `Cmd+T`

Switch with `Ctrl+Tab` / `Ctrl+Shift+Tab`. On macOS, `Cmd+Shift+[` / `Cmd+Shift+]` also changes the window-level tab.

### Use a split when two sessions must stay visible

When a closed workspace is retained for undo, a session that exits does not
close its healthy sibling panes or pane-local tabs. Undo restores the remaining
sessions using the current window size and display scale. This history is
temporary: it is not a saved session or a way to restart an exited shell.

Splits are for simultaneous visibility: processing command + logs, source
files + generated results, server + monitor, shell + database console, or local
+ remote.

Automexia offers two different split behaviors.

**Fresh split:** starts the default shell/session definition.

- Windows/Linux/BSD: `Alt+Shift+J` for right, `Alt+Shift+D` for down.
- macOS: `Cmd+D` for right, `Cmd+Shift+D` for down.

**Clone split:** starts an independent session using the active session's launch profile and validated working directory.

- Windows/Linux/BSD: `Alt+J` for right, `Alt+D` for down.
- macOS: `Cmd+Alt+Shift+R` for right, `Cmd+Alt+Shift+D` for down.
- All platforms: **Panes & Sessions** in the palette contains both clone actions.
  Ctrl+R/Ctrl+D remain shell-owned; previously published 0.4.0 binaries do not
  include these current-source corrections. Explicit user mappings are preserved.

A clone starts a separate session with its own PTY and process tree.
It copies launch context, not live terminal state.

A clone never takes the program to start from terminal output. If you typed
`cmd` in a PowerShell pane, the clone starts the Command Prompt that comes with
Windows. For the shell of a WSL pane, see
[the WSL guide](remote-and-wsl.md#wsl).

### Use a pane-local tab when a region needs alternatives

Use pane-local tabs to switch sessions in one pane without changing the others.

Create one with:

- Windows/Linux/BSD: `Ctrl+Shift+T`
- macOS: `Cmd+Shift+T`

Move between local tabs inside the active pane with:

- Windows/Linux/BSD: `Alt+PageUp` / `Alt+PageDown`
- macOS: `Cmd+Alt+[` / `Cmd+Alt+]`

A pane displays its local tab rail only when it owns multiple local tabs and has enough height. If the rail disappears in a very small split, the sessions are not closed; keyboard and palette actions remain available.

### Use a new OS window for desktop-level separation

Open another window for a separate monitor or desktop, or to minimize and close
a workspace independently.

- Windows/Linux/BSD: `Ctrl+Shift+N`
- macOS: `Cmd+N`

Closing one Automexia window does not close sibling windows. The explicit application quit action is different from closing an individual window.

## Fresh split or cloned split?

Fresh splits use defaults. Clones reuse the active launch context.

| Need | Fresh split | Clone split |
|---|:---:|:---:|
| Default configured shell | Yes | Maybe—the active launch profile is reused |
| Same validated working directory as active session | Not necessarily | Yes |
| Same launch profile/session type | No | Yes |
| Same live process state | No | No |
| Independent PTY/process tree | Yes | Yes |
| Best for “another standard shell” | **Yes** | Sometimes |
| Best for “another shell beside this project context” | Sometimes | **Yes** |

Example: you are in `D:\work\api` using PowerShell and want another shell in the same project. Clone the pane. If instead you want a clean default shell that is unrelated to the current pane's launch profile, create a fresh split.

Cloning does not duplicate a running child program such as `ssh`.

## Moving between panes

Use geometric navigation when the layout is spatial:

- Windows/Linux/BSD: `Alt+Arrow`
- macOS: `Cmd+Alt+Arrow`

Use cycling when you just want the next/previous pane:

- Windows/Linux/BSD: `F6` / `Shift+F6`
- macOS: `Cmd+]` / `Cmd+[`

The selected pane owns keyboard input, its local-tab scope, search state, selection, and footer emphasis.

## Type into every pane

Use this to do the same thing on several servers, or in several folders, at once.

1. Split the tab and open what you need in each pane. For servers, the SSH picker can
   [open them side by side](connection-hub-and-ssh.md#open-several-servers-side-by-side)
   and turn this on.
2. Press `Ctrl+Alt+Shift+I` (`Cmd+Alt+Shift+I` on macOS), or choose **Type Into
   Every Pane** in the command palette.
3. Type, paste, or insert a [Quick Action](quick-actions.md). Every pane gets it.
4. Press the same key to type into one pane again.

While it is on, each pane that takes part has an amber outline, and its footer says
how many there are: `TYPING INTO 3 PANES`. The setting belongs to the tab. A pane you
add later takes part too, other tabs are not affected, and it is off again when the
tab is down to one pane, when it is closed and reopened, and after a restart.

What goes to every pane, and what does not:

| Goes to every pane | Stays in the selected pane |
|---|---|
| Keys, including Enter, Tab, arrows and `Ctrl+C` | The mouse, scrolling and selecting |
| Pasted text, and text from an input method | Search, Vi mode, and Automexia's own shortcuts |
| A Quick Action you insert | The steps of a workflow you approve one by one |

A pane is left out while it cannot take what you type, and its footer says
`NOT TYPING HERE`:

- **Another kind of screen.** Keys for an editor are commands at a prompt. So while
  the selected pane shows a full-screen program such as `vim` or `htop`, only other
  panes with a full-screen program get the keys; at a prompt, only other prompts do.
- **Vi mode, or a program that has ended.**

While **Toggle Pane Zoom** fills the tab with one pane, typing goes to that pane only,
because you cannot see the others.

Each shell completes and runs on its own: Tab can finish a word differently in each
pane. Look at every pane before you press Enter on something that cannot be undone.

## Resize a split

Resize the selected split with:

- Windows: `Alt+Shift+Arrow`
- Linux/BSD: `Ctrl+Alt+Shift+Arrow`
- macOS: `Ctrl+Cmd+Arrow`

Automexia clamps extremely small layouts so terminal rows remain usable. Pane-local tab rails and footers can temporarily fold away at tiny sizes and return when the pane grows.

## Close the thing that currently owns focus

The standard close-session action is scope-aware:

- Windows/Linux/BSD: `Ctrl+Shift+W`
- macOS: `Cmd+W`

It closes the selected local tab, split, or window-level tab, depending on focus
and layout. Quit closes the whole application. Use a pane's or tab's visible
close control or the command palette if the scope is unclear.

### When a program fails to start

A pane normally closes when its program ends. If the program fails before you
have typed or pasted anything into the pane, the pane stays open instead, so
that you can read why: a shell or profile with a wrong path or option, a WSL
distribution that cannot start, or a command given with `-e` that fails. Below
the program's own message it says how the program ended, for example
`[The program ended with exit code 1. Press Enter to close this pane.]`.
**Enter** closes it, and so do the usual close controls. A program that Windows
hands to Automexia as the default terminal is the exception: its pane always
closes with it.

A program that ends with exit code 0, or ends after you have typed into it,
closes its pane as before.

### Closing something that is still running

When what you are closing is still running something, Automexia asks first and
names it, for example `vim is still running.` **Cancel** is selected: press `Y`
to close, or `N` or `Escape` to keep it. A shell waiting at its prompt closes at
once. The question covers the close shortcut, the close controls on tabs and
pane tabs, **Close Other Tabs** and the same palette commands.

Automexia looks at the programs running in the pane and at the command marks of
[shell integration](../SHELL-INTEGRATION.md). It has limits:

- Inside WSL, over SSH or in a container it cannot see the programs. It asks for
  a remote session that shell integration reports, for a full-screen program,
  and for a command that shell integration marked as started.
- On macOS, Linux and BSD a background job left behind a prompt is not counted.

To close without asking, switch off **Confirm before closing busy tabs** in
Settings or set `confirm-before-close = false`. Closing a whole window or
quitting is covered by `confirm-before-quit` instead.

### Reopen a closed tab

A window tab that you close can be brought back for five minutes, and its programs
keep running meanwhile. **Reopen Closed Tab** in the command palette restores the
most recent one with its panes and history; the close question says when this
applies. Up to eight closed tabs are kept, fewer if their history is very large, and none survives closing
the window. Closing one pane, a tab inside a pane or **Close Other Tabs** ends
those sessions at once.

## Selection is pane-local

Terminal selection belongs to the selected pane.

- Drag with the primary/left button for normal mouse selection.
- `Shift+Arrow` starts keyboard selection at the terminal insertion cursor and extends it.
- `Ctrl+Shift+Left/Right` extends by Unicode-aware word boundaries.
- `Ctrl+C` copies when a non-empty terminal selection exists; otherwise it remains the normal shell/application interrupt.
- Typing, pasting, or pressing an Arrow without `Shift` exits terminal selection before that input is sent to the shell.

This behavior prevents Automexia's selection controls from secretly changing shell-editor history or line-editor state.

When you inspect retained scrollback, resizing keeps the row containing the
previously first-visible content at the top where history permits. Wider rows
may also show preceding text from the same wrapped line. A taller pane can
absorb that content into the live screen; history that was actually evicted
cannot be restored. Resizing does not send a command to the shell.

## Search scrollback without changing the shell command

Search is a terminal view operation, not a shell command:

- Pane search: Windows/Linux/BSD `Ctrl+F`; macOS `Cmd+F` forward or `Cmd+B` backward.
- All-visible-pane search: Windows/Linux/BSD `Ctrl+Shift+F` forward or `Ctrl+Shift+B` backward; macOS `Cmd+Shift+F` forward or `Cmd+Shift+B` backward.

Pane search replaces the selected pane's footer. In very narrow panes, it uses
the bottom position while keeping the same search scope.

All-visible-pane search sits above the footer, clear of window tabs and close
controls. It searches the active local tab in each visible split of the selected
workspace tab. Hidden local tabs and other workspace tabs are excluded.

The `PANE` / `ALL PANES` label, themed icon, hint text, and colored close button
identify the scope and controls without relying on color alone. Clicks inside
the search surface cannot activate controls behind it.

The `Aa`, `ab` and `.*` buttons beside the query turn on match case, whole word
and regular expression. See [search shortcuts](shortcuts.md#search-and-scrollback).

Inside search mode:

| Key | Result |
|---|---|
| `Enter` / `Shift+Enter` | Next / previous result |
| `Alt+C` / `Alt+W` / `Alt+R` (macOS `Cmd+Option+C` / `W` / `R`) | Match case / whole word / regular expression |
| `Esc` or `Ctrl+C` | Cancel search |
| `Ctrl+U` | Clear query |
| `Ctrl+W` | Delete previous query word |
| `Ctrl+P` or Up | Older search-history query |
| `Ctrl+N` or Down | Newer search-history query |

## Use the command palette when you forget the hierarchy

Open the command palette with:

- Windows/Linux/BSD: `Ctrl+Shift+P`
- macOS: `Cmd+Shift+P`

Search the palette for tab, pane, configuration, image-preview, and other actions.
You do not need to memorize their shortcuts.

## A useful layout pattern

For a typical multi-step task:

1. Start Automexia in the working directory with `automexia --working-dir <path>`.
2. Keep the left pane as the primary shell or control point.
3. Clone right for a second shell in the same context.
4. Create a fresh split down when you want a clean independent task runner.
5. Add a pane-local tab only when one region needs multiple alternate sessions.
6. Create another window-level tab when the entire task context changes.

**Tabs separate tasks; panes show sessions together; local tabs switch sessions
within a pane.**

For all shortcuts, see [Keyboard and input reference](../KEYBOARD.md).
