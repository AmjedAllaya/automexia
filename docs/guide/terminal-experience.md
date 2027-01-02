# Terminal experience

Automexia keeps the terminal grid and shell prompt primary while providing
keyboard-first windows, tabs, panes, search, selection, clipboard, appearance,
and bounded overlays.

## Layout

A window owns top-level tabs. A workspace contains panes, and each pane may have
local tabs. Every session has an independent PTY. Focus is visible and follows a
stable route rather than an inferred coordinate.

Small windows compact secondary chrome before terminal content. High-DPI and
ultrawide layouts preserve readable cell geometry and pointer targets.

## Tabs and panes

Use documented shortcuts or the command palette to create, select, reorder, and
close tabs; split panes; move focus; and resize dividers. Closing one route does
not alter unrelated sessions.

Fresh splits use ordinary defaults. Clones copy only documented launch context
and still create an independent PTY.

What you type can go to every pane of a tab at once. See
[Type into every pane](../user-guide/workspace.md#type-into-every-pane).

### Vertical tabs

Turn on **Vertical tabs** in Settings > Window, or set `vertical-tabs = true`
under `[navigation]`, to list the tabs down the left side instead of across the
top. Under each tab are its panes and local tabs that report a
[program or agent status](#program-and-agent-status) or have an unseen alert,
with what they say, such as `claude-code needs permission`, so you can see every
agent in the window at once.

Click a tab to open it, or a line under it to go straight to that pane. The close
button appears on the current tab and the one under the pointer, and right-click
opens the same colour and rename menu as on a tab. The wheel scrolls a long list.
Keyboard shortcuts for tabs work as before.

In a window narrower than 640 logical pixels the tabs stay across the top, so
the terminal keeps its width. Tabs in the list cannot be reordered by dragging;
use the move-tab shortcuts.

## Program and agent status

A program in a pane can say that it is working, waiting for you, finished or
failed, and Automexia shows it, so you do not have to visit every tab to find
the one that needs you. Claude Code 2.1.295 and later does this by itself, with
nothing to set up, and so does any other program that uses the program status
protocol (OSC 7501).

| Marker | Meaning |
|---|---|
| `!` in a filled circle, with a coloured tab outline | The program waits for you: a permission, a question or a sign-in |
| Ring | The program is working |
| Check mark | It finished and you have not looked yet |
| Cross | It failed and you have not looked yet |

A tab shows the most pressing status of all its panes and local tabs: waiting,
then failed, then working, then finished. Each local tab has its own marker.
In the current tab, a pane that waits, finished or failed also gets a badge at
its top right that says so in words, such as `claude-code needs permission`; a
working pane gets the ring only.

`Ctrl+Shift+I` (`Cmd+Shift+I` on macOS), or **Jump to Waiting Pane** in the
command palette, takes you to the pane that needs you, in any tab of the window:
the ones waiting first, then failed, then finished. Press it again to visit the
next one.

Finished and failed markers go away once you focus the pane. Working and waiting
markers go away when the program says so, when its pane's process ends, or, with
shell integration, at the next prompt, so an interrupted or crashed program does
not look busy forever. A full terminal reset clears them all.

Inside `tmux` and similar multiplexers, the program talks to the multiplexer, so
markers appear only if that multiplexer passes the protocol on. What a program
sends is treated as untrusted text: it is size limited, stripped of characters
that could hide or reorder it, and not written to disk. None of this needs the
[agent workspace](../user-guide/agent-workspace.md).

To see it, run this in a POSIX shell or fish and watch the tab for 20 seconds:

```sh
printf '\033]7501;state=blocked:kind=permission:app=demo\033\\'; sleep 20
```

### Alerts

Automexia also marks a pane you are not looking at when a shell-integrated
command in it ends after 30 seconds or more (a check mark, or a cross if it
failed) and when it rings the bell (a small dot). Focusing the pane clears the
mark.

While the Automexia window is in the background, it also asks for attention (a
flashing taskbar button or a bouncing dock icon, where the system has one) and,
except for the bell, sends a desktop notification:

- when a program says that it waits for you, finished or failed. The message it
  sent with that is the notification text.
- when a long command ends. The notification never holds the command, only how
  long it ran and, when it failed, its exit code.

Turn them off in Settings > Terminal: **Program notifications** covers what
programs send, the bell included, and **Long command alerts** covers commands.
The [notification settings](../CONFIGURATION.md#terminal-output-permissions)
also set how long a command must run.

An older Claude Code that does not report its status can ring the bell instead:
set `preferredNotifChannel` to `terminal_bell` in its settings. This is your
choice; Automexia does not change it.

## Search and command navigation

Pane search and visible-workspace search share one bounded, cancellable surface.
Switching scope preserves the query and rejects stale results.

Previous/next-command actions move the viewport between semantic prompt
boundaries. They do not edit, submit, or rerun shell input.

## Selection and clipboard

Selection respects wrapped lines, wide characters, grapheme clusters, and
scrollback. Copy and paste are explicit and route-scoped. Paste never appends
Enter.

## Full-screen programs

Editors, pagers and other full-screen programs draw on the alternate screen and
hand the ordinary screen back untouched when they exit. Automexia supports the
three ways programs ask for it. Mode 1049 (`CSI ? 1049 h`), used by current
terminfo entries, starts the alternate screen blank and returns to the cursor the
program left. The older modes 47 and 1047, used by `rxvt`, `xterm-r6` and other
legacy entries and by programs written for them, swap screens without blanking the
alternate one and carry the cursor with the switch, and mode 1047 blanks the
alternate screen when the program leaves. Mode 1048 saves and restores the cursor
alone, as `ESC 7` and `ESC 8` do, so a program that asks for 1048 and 1047
separately gets the same result as 1049.

Each screen keeps its own kitty keyboard protocol flags. Keys in a full-screen
program are encoded with the flags that program asked for, and the shell gets its
own flags back when the program exits.

A program can also confine itself to part of the screen: it sets a scrolling
region (`CSI top ; bottom r`) and turns on origin mode (`CSI ? 6 h`), after which
cursor positions count from the top of that region and cannot leave it. Turning
origin mode on or off sends the cursor home, to the top-left of the region while
it is on and to the top-left of the screen while it is off, as VT100 and xterm do.
The saved cursor remembers origin mode: `ESC 8` restores it along with the
position, and leaving the mode 1049 alternate screen puts back the mode it was
entered with, so a full-screen program cannot leave the shell confined to a
region. The soft reset (below) clears origin mode without moving the cursor.

## Wide and invisible characters

Every character takes zero, one or two cells, and the cursor, selection and
reflow all count cells the same way the program that wrote the text does.
Automexia measures with Unicode 18 data, so characters added in Unicode 17 and 18
(new emoji, Tangut and Khitan ideographs, combining marks) take the cells a
current program expects instead of one cell each. Characters that already existed
keep the widths they had before the refresh, because programs that count with
`wcwidth` or an older Unicode table would otherwise drift out of step: the soft
hyphen stays one cell, the Hangul fillers keep theirs, and no character is ever
wider than two cells.

## Appearance

Themes, fonts, cursor, opacity, line spacing, tab appearance, active-pane
outline, scrollbars, and passive status are configurable within documented
bounds. Invalid changes keep the last-known-good configuration.

## Overlays

The command palette, search, diagnostics, compatibility inspector, appearance
controls, image preview, and quit confirmation own their input while open.
Dismissal restores previous focus and never leaks keystrokes to the PTY.

## Prompt metadata and output cues

Supported session-local integration may show bounded current path, Git, status,
and duration information. It never changes the command or pipeline output.

Completed output cues remain passive and redundant with terminal text. Reduced
motion removes nonessential transitions without removing status.

## Soft reset

A program or script can send the soft terminal reset (DECSTR, `CSI ! p`, for
example `printf '\033[!p'`) to undo what a previous program left behind without
wiping the screen. It restores insert/replace, origin and autowrap modes, the
visible cursor and its shape, normal cursor keys and keypad, the full-screen
scrolling region, the text style, the character sets and the saved cursor, and it
turns modifyOtherKeys off. It does not clear the screen or scrollback, move the
cursor, change tab stops, the title or the colour palette, leave the alternate
screen, or touch prompt marks and keyboard-protocol settings. Cursor blinking
keeps its current setting. The full reset (RIS, `ESC c`) is unchanged and still
clears everything.

## Clearing the screen

Erasing the whole screen (`CSI 2 J`, as Ctrl+L does in most shells) scrolls what
was on it into the scrollback, so you can still scroll up to read it. There is one
exception: when a program has just erased the scrollback (`CSI 3 J`) and has
printed nothing since, the screen is erased in place. That is the order macOS
`clear` uses, and it now leaves both the screen and the scrollback empty. It does
not depend on shell integration.

## Emoji and variation selectors

Automexia recognises emoji from Unicode 18 data. A variation selector, U+FE0F
for emoji style or U+FE0E for text style, is kept with the emoji it follows, so
copying the text or saving the session preserves the choice the program made.
A selector after something that is not an emoji, such as a letter or a space, is
dropped. The selector never changes the width of a cell: programs and shells
count cells per character, and a width that moved when a selector arrived would
put the cursor in a different place from where they expect it.

Contributors refresh the tables with `tools/ci/refresh_emoji_tables.py`, which
reads a local Unicode data directory and downloads nothing.

## Accessibility and privacy

Every public surface is keyboard reachable and supports visible focus, semantic
labels/states, high contrast, reduced motion, scaling, Unicode, and IME.
Diagnostics and chrome avoid exposing credentials, hidden history, private
paths, and unrelated pane content.

See [Keyboard](../KEYBOARD.md), [Configuration](../CONFIGURATION.md),
[Accessibility](../ACCESSIBILITY.md), and [Liquid Hacker UX](../LIQUID-HACKER-UX.md).
