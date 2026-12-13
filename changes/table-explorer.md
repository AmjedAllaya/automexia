Added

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
