# ADR 0120: Table mode works on the table where it is

Status: Implemented in source. Controlled CPU-rendering evidence and native
evidence are platform-specific and reported separately. It replaces the card
presentation of the focused viewer in
[ADR 0060](0060-focused-core-table-output.md) and
[ADR 0109](0109-table-copy-formats-and-interactive-tables.md). Their capture,
copy, explorer and safety contracts are unchanged.

## Context

The explorer could already sort, filter, mark, copy and insert, but people did
not reach for it. It sat behind the command palette or a function-key chord, and
it opened a separate card that hid where the table had been. The request was one
shortcut that goes straight into working with the table on screen, that
recognizes the table by itself, and that costs nothing when unused.

## Decision

1. **One key.** `ViewTableOutput` gains **Ctrl+Shift+X** (**Cmd+Shift+X** on
   macOS), and the same key leaves. It does not apply in full-screen programs, vi
   mode or search, which own their keys. **Ctrl+Shift+F7** keeps working. The
   action name, so existing user bindings, is unchanged.
2. **In place.** The table is drawn on the pane's own cell grid, on the rows it
   occupied, with the layout engine inline tables use. The rest of the pane is
   dimmed and the last row says what the keys do. It moves up only as far as
   needed to show more of a long table. A table without a header, or a pane too
   narrow for a layout, keeps the printed rows and pans.
3. **Recognition order.** The selection; else the table under the pointer; else
   the newest table on screen; else the newest one above it. **Tab** and
   **Shift+Tab** step through the tables of the same scan. With no table and no
   selection, the shortcut starts the existing hint mode on links and paths.
4. **Still read-only.** The table is a snapshot. The grid, cursor, selection and
   scrollback are never changed, and [ADR 0109](0109-table-copy-formats-and-interactive-tables.md)
   decision 1 stands: inline tables do not become interactive by themselves.
   Editing a cell's text is not offered, because the program that printed it
   owns it.
5. **Actions where the cursor is.** **Enter**, a right click or a second click
   lists what the current cell allows. Two actions are new: filter to the cell's
   value, and open the cell when it is an `http` or `https` link that passes the
   hint safety check. No other text is ever opened.
6. **Nothing while closed.** No timer, thread, subscription or background scan
   exists for table mode. Opening runs one bounded scan (the viewer's 4,096 row
   and 1 MiB limits) and retains at most the text of the blocks it found.
   Recognition runs only for a block being shown. Closing drops everything. The
   layout is computed on open, on a resize that changes the width and on a table
   step, never per frame, and painting visits only rows on screen.

## Alternatives not taken

- **Making inline tables always interactive** would need pointer and key routing
  over ordinary terminal content and state that outlives the gesture, against
  ADR 0109 decision 1 and the request to cost nothing while unused.
- **Keeping the card beside the new mode** would leave two presentations of one
  explorer to maintain and explain.
- **A new action name** would orphan user bindings of `ViewTableOutput`.
- **Ctrl+Shift+E or Ctrl+Shift+Space**: input methods use the first
  ([ADR 0051](0051-mnemonic-pane-shortcuts-and-honest-discovery.md)) and the second is
  vi mode.

## Consequences

Cursor position no longer depends on where a card is placed, so the pointer and
keyboard address the same cells the eye was on. The snapshot can fall behind a
program that keeps printing; leaving and entering again captures the newer
output. The mode covers only the active pane. Rolling back means restoring the
previous viewer module; no configuration, persisted data or protocol changes.
