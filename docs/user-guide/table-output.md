# Table output

Header tables in normal terminal output can appear inline with borders. Every
value is shown in full: a value that does not fit its column wraps onto more
lines inside its cell instead of being cut, and every cell in a row keeps the
same height. Words stay whole, and spaces provide the preferred breaks in values
such as `94 (17s ago)`. The terminal's original text, VT grid, cursor and reflow
remain the source of truth.

## Full values and colors

By default (`overflow = "smart"`) a column is as wide as its content needs. When
the pane is narrower than the table, Automexia picks the column widths that keep
the whole table shortest, so one long list wraps in its own row instead of every
short value wrapping in every row:

1. Long free text, paths, image names and lists give up width first.
2. Ordinary short text follows.
3. Short identifiers, counts, sizes, ages and right-aligned values keep their
   width and stay on one line for as long as possible.

A value wider than its column breaks where a reader would: at spaces first, then
after separators such as `/`, `,`, `;`, `|`, `&` and `>`, then after `:`, `=`,
`.`, `-` and `_`, and only then between characters. A registry path such as
`registry.example.com/team/broker/broker:v1.2.3` wraps after its slashes, and a
list of published ports wraps between mappings. Continuation lines stay aligned
in their column. Headers stay on one line while another column can absorb the
shortage. If the pane is too narrow for that, Automexia cuts inside words of free
text columns, then wraps between any two characters, and if even that cannot
fit, the original terminal output stays on screen. Widening the pane brings the
compact layout back.

Tables use a quiet look by default: a bold header on a soft band with a clear
rule beneath it, softly alternating rows, a faint frame and no column rules.
Headers always look alike, whatever their words are. Selecting across
neighbouring cells highlights one continuous band. Every color is derived from
the active theme, so the look follows light and dark themes alike, and each
part can still be changed under **Customizations → Inline tables**.

Nothing is drawn that is not in the terminal, and nothing is hidden, so
selecting and copying gives the original text. Selecting also does not include
borders or extra line breaks. To inspect or copy a whole table as plain text,
select it in the terminal or use table mode below.

Some commands shorten a value before it reaches the terminal, for example the
`COMMAND` column of `docker ps`, which ends at 20 characters with `…`. That text
never reaches Automexia, so it cannot be restored. Ask the command for the
complete value, such as `docker ps --no-trunc`.

Values are colored by their shape, never by the command that produced them:
hexadecimal ids and UUIDs, counts and sizes, ages and times, ports or
addresses, and file paths each get a subtle palette color, so they are easy to
find at a glance. A path is recognized only by an explicit start (`/`, `~/`,
`./`, `../`, a drive such as `C:\` or a network share), never by looking at the
filesystem, so a name like `grafana/grafana` stays plain.
A status such as running, ready, failed or pending tints only its own cell when it
is calm, and the whole row when it needs attention. Colors from the command
itself and the selection always take priority, and a body text color chosen in
**Customizations** replaces the per-value colors.

Both choices are optional. Change them under **Customizations → Inline tables**
(**Long values** and **Value colors**), or in the configuration file:

```toml
[presentation.tables]
overflow = "truncate"    # "smart" (default, show in full), "wrap" or "truncate"
semantic-colors = false  # plain text, no per-value colors
```

`overflow = "truncate"` (**One line, clipped**) is the compact layout: one line
per row, where a value that does not fit ends with a drawn `…`. The `…` is not
text in the terminal, so copying still gives the full value. `"wrap"` (**Wrap
anywhere**) wraps every long value between any two characters, as before. Setting
`presentation.inline-tables = false` turns the whole feature off. See
[configuration](../CONFIGURATION.md).

Automatic presentation recognizes aligned whitespace tables, Markdown pipe
tables, and ASCII or Unicode table frames. Headers may use uppercase, mixed-case
or lowercase labels when a ruler or typed data makes their role clear. Empty
cells and explicitly ruled single-column tables are supported. A sparse first
data row and later sparse records can retain the header schema, including
right-aligned numeric fields when typed data and shared gutters establish their
columns. Recognition uses the output structure rather than command names, and does not derive resource
health from a value. Unsupported output
keeps its ordinary terminal presentation. Supported tables update as complete
rows arrive; resizing the pane is not needed to start recognition.

Compact output such as disk usage can mix narrow and wide column gaps. Numeric
evidence keeps those fields separate without splitting multiword labels or paths.
Source-right-aligned values stay right aligned. Short aligned data fields retain
their full width, while headers and longer values can wrap.

Borders and glyphs stay inside their pane and cell bounds. Source terminal
colours and the selection-foreground preference remain authoritative. Hovered
links retain their underline in the active pane. Pointer selection maps displayed characters back
to the original terminal cells; copying does not include decorative borders or
insert the presentation's extra line breaks. This presentation does not run
commands, change clipboard contents, or intercept normal shell input.

## Copy a table as plain text

Select a table and press **Ctrl+Shift+F9**, or choose **Ctrl+Shift+P → Tools →
Copy Table Output**. Without a selection, Automexia copies the most
recent supported table at or above the current scroll position. The clipboard
receives the terminal's own text, one row per line: no borders, colors, `…`
markers or presentation line breaks, so it is safe to paste into a script,
spreadsheet or issue. The configurable action is `CopyTableOutput`. If there is
no table or it exceeds the capture limits, nothing is copied and table mode
says why. Selecting text with the pointer and copying keeps
working as usual and never includes decoration either.

## Copy a table as TSV, CSV, Markdown or JSON

Plain text stays the default, everywhere. When you want the table's structure
for a spreadsheet, a script or an issue, enter table mode below and press **F**
to choose how a whole-table copy is written, or press **Enter** and use
**Left** / **Right** on **Copy table**. **F** steps forward through the formats
this table supports and **Shift+F** steps back; nothing is copied until you
press **Ctrl+C** or choose **Copy table**.

| Format | What you get |
|---|---|
| Plain text | The terminal's own rows, one per line. The default. |
| TSV | One row per line, cells separated by a tab. |
| CSV | RFC 4180 fields. Only a value with a comma, a quote or a line break is quoted. |
| Markdown | A GitHub pipe table. Source-right-aligned columns stay right aligned. Text Markdown would interpret is backslash-escaped. |
| JSON | An array with one object per row, keyed by the header text. Every value is a string, exactly as printed. A blank header cell is keyed `column 1`, `column 2` and so on. |

Markdown escapes the backslash, backtick, asterisk, underscore, square
brackets, `<`, pipe and tilde, so `<none>` still reads `<none>` once rendered.
Every format uses the terminal's own cell text, with only the padding between
columns trimmed. Borders and rule rows such as `-----` are never included, empty
cells stay empty, and nothing is typed, reordered or reformatted: `1.2Gi` and
`0.0.0.0:8080->80/tcp` arrive as printed. TSV, CSV, Markdown and JSON need a
recognized header, because the header is what shows that the columns are real. A
table without one can still be copied as plain text only. The format starts as
plain text again every time you enter table mode.

A spreadsheet may treat a value that begins with `=`, `+`, `-` or `@` as a
formula when you paste or import it. Automexia does not change values to
prevent that, because the same prefixes begin ordinary output such as
`-rw-r--r--` and `-1`. Check data from an untrusted source before opening it in
a spreadsheet.

## Table mode

Press **Ctrl+Shift+X** (**Cmd+Shift+X** on macOS). The table lights up where it
is in the pane, the rest of the screen dims, and the last row shows the keys.
Press the same keys again, or **Esc**, to go back to the shell.

You do not have to select anything. Table mode takes the first of these:

1. the text you have selected,
2. the table under the mouse pointer,
3. the newest table on screen,
4. the newest table above it.

**Tab** steps to an older table and **Shift+Tab** to a newer one. If there is no
table and nothing is selected, the same shortcut labels the links and paths on
screen instead, so you can open one by typing its label (see
[hyperlinks](hyperlinks.md)).

Also under **Ctrl+Shift+P → Tools → Table Mode**, and **Ctrl+Shift+F7** still
works. To change the shortcut, select the palette command and press **F2**, or
double-click its shortcut badge. Other keyboard profiles can bind the
`ViewTableOutput` action.

| Control | Action |
|---|---|
| Arrows, or H J K L | Move the cell cursor. On a table without a header, Left and Right pan. |
| Page Up / Page Down; Home / End; Ctrl+Home / Ctrl+End | Move by a page; to the first / last row; to the first / last cell. |
| Enter; right click; click the selected cell again | List what you can do with the current cell and row. |
| / | Filter the rows. See below. |
| S; click a column header | Sort by the column: ascending, descending, then the printed order. |
| Space; A | Mark the row and move down; mark every shown row, or clear the marks. |
| Y; Shift+Y; C | Copy the cell; the marked rows, or this row; the column. |
| Ctrl+C or Cmd+C; F / Shift+F | Copy the table; choose its format. |
| I | Insert the cell, or the marked rows' cells, at the prompt. |
| = | Show only the rows that contain this cell's value. |
| O | Open the cell when it is a web link (`http` or `https`). |
| X | Quick Actions you wrote for this table, filled from this row. |
| Shift+arrows, Shift+Page Up / Page Down; wheel; Shift+wheel | Scroll or pan without moving the cursor. |
| R | Reset: printed order, no filter, no marks. |
| ? | Show these keys. Any key closes the list. |
| Tab / Shift+Tab | The older / newer table. |
| Esc, Q, Backspace, Alt+Left, the shortcut, or a click outside the table | Return to the shell. |

Everything works with the keyboard alone; the pointer only repeats what keys do.

### Filter, sort and mark

Press **/** and type. The rows narrow as you type, and the last row shows the
filter and how many rows match. A filter is one or more words; a row must
contain every word, in any column, ignoring case. A leading `!` shows the rows
that do not match, so `!running` hides every row that mentions `running`.
**Enter** keeps the filter, **Escape** cancels the edit and restores the filter
you had, and **Ctrl+U** clears it. Typing a filter keeps every key, including
Backspace and Alt+Left, so none of them leaves table mode. A filter is at most
256 bytes.

**S** sorts by the column under the cursor, or click its header. Sorting looks at
the values in the column, never at its name: plain numbers, sizes (`4.0K`,
`128Mi`, `1.2GB`; a bare number counts as bytes, as in `sort -h`), percentages,
durations (`3d4h`, `250ms`, `00:01:30`) and ratios (`1/2`) compare by value, so
`105` follows `12` and `27h` follows `5m`. Anything else sorts as text, ignoring
case, with a run of digits compared as a number, so `node-2` comes before
`node-10`. Empty cells, `-`, `<none>`, `<unknown>`, `<nil>` and `n/a` always sort
last, in either direction, and rows that compare equal keep their printed order.
A column that mixes shapes, such as `10` and `9s`, sorts as text. An arrow next to
the header shows the sorted column and its direction.

**Space** marks a row and moves down, so holding it marks a run. Marks follow the
rows that are shown: a filter that hides a marked row unmarks it, so a copy or an
insert never reaches a row you cannot see. The last row summarizes the view, for
example `12/40 · sorted by %MEM (desc) · filter: nginx · 3 marked`.

### What gets copied

Copying always uses the printed text; nothing is retyped.

- **Y** copies the cell exactly as printed, without the padding between columns.
- **Shift+Y** copies the marked rows, or the row under the cursor, as the
  terminal printed them, one per line, without the header.
- **C** copies the column of the marked rows, or of every shown row, one value
  per line, without the header.
- **Ctrl+C** copies the whole table in the chosen format. With rows marked it
  copies those rows. Otherwise, when a sort or filter is active, it copies the
  rows shown, in the order shown. With neither it copies the table as printed.
  The **Enter** list names which: **Copy marked rows**, **Copy shown rows** or
  **Copy table**. The header is always included, and rule rows such as `-----`
  never are.

A short message in the last row, such as `Copied 3 marked rows as CSV`, appears
only after the clipboard accepted the text, and says so if it did not.

### Insert at the prompt

**I** puts the cell under the cursor, or that column's cell of every marked row
joined by single spaces, at the prompt and leaves table mode. It is inserted for
you to read and edit; Automexia never presses Enter. It uses the same one-line
insertion as Quick Actions, so text with control or direction characters, or
more than 64 KiB, is refused and table mode stays open with the reason. The text
is inserted as shown, so quote a value that contains spaces yourself. Insertion
goes to the pane the table came from; if that pane has closed, nothing is
inserted.

### Row actions

**X**, or **Quick Actions for this row** in the **Enter** list, lists the Quick
Actions that apply to the table, for the row under the cursor. An action applies
when you wrote it for tables with these columns; see
[Fill an action from a table row](quick-actions.md#fill-an-action-from-a-table-row).
Table mode closes and the Quick Actions list opens with only those actions.
Choosing one fills its values from the row's cells, asks for any that the row
did not supply (an empty cell, or `-`, `<none>` and similar, supplies nothing),
and shows the finished command for review. **Insert without Enter** puts it at
the prompt, **Copy** copies it, and nothing runs. Each cell is quoted for the
shell, so a name with a space or a quote stays one argument.

Nothing is offered until you make such an action, and the list then says how: make
a command with blanks in the Quick Actions editor and open **Fill from a table** to
name the column for each blank.
Escape from the list returns to the terminal, not to table mode; enter it again
to choose another row. Row actions need a header, because they name columns, and
they apply to the pane the table came from: if the list is still open when you
change pane or shell, it forgets the row and shows the ordinary Quick Actions.

### Tables without a header

Without a recognized header the columns are not reliable, so table mode offers
rows only: moving, filtering, marking, **Shift+Y** and copying the table as
plain text. Sorting, cell and column copy, insert, row actions and the copy
formats need a header, and table mode says so when you ask. Table mode holds a
table of up to 4,096 rows and 1 MiB, described under Recognition and limits; a
longer one is not captured and table mode says why, rather than showing part of
it.

### What it does not do

Table mode is read-only. It neither reruns commands nor changes the terminal
grid, selection, cursor, search history or scrollback; to change a value, run the
command that owns it. Typing, paste, IME commits and file drops are not
forwarded to the shell while it is open; only the explicit **I** action, or a row
action you then review and insert, sends text, and never with Enter. It works on
the output as it was when you entered: leave and enter again to capture newer
output.

Nothing runs for table mode while it is closed: there is no background scan,
timer or saved copy. Its snapshot stays only in memory and is released when you
leave or change pane. Nothing is saved, uploaded or fetched from a provider.

## Recognition and limits

A header and at least one data row are required. Whitespace tables normally use
shared gutters of at least two cells; a single-space layout needs stronger
header evidence. Explicit rulers also support a single column. Ambiguous lists,
quoted CSV, JSON and arbitrary prose are not parsed as structured data. Producer
hard line breaks and truncated values cannot be reconstructed. Unsupported output remains available in the
ordinary terminal. Alternate-screen and mouse-reporting applications are not
captured. Inline presentation is also disabled while terminal vi mode is active.
Output with images or unsupported text decorations retains its ordinary rendering.

Each table recognized inline is bounded to 256 KiB, 256 logical rows, 4,096 cells per row
and 64 columns. Table mode and **Copy Table Output** run only when you ask,
so they hold a longer table: up to 4,096 rows and 1 MiB, with the same cell and
column bounds. That is what lets you sort, filter, mark and copy a long `ps`,
`kubectl get pods -A` or `lsof` listing; the same table still appears inline only
while it fits the inline limits. Inline discovery examines at most 1,024 native rows and copies
at most 64 Ki native cells near the viewport, retaining at most four table
surfaces and trying at most eight header starts per contiguous block. Candidate
schema probes and final detection share a ceiling of 32 model attempts,
reserving half for final models; established schemas do not spend another attempt
for each sparse row.
For a longer captured table, Automexia keeps the header and an optional ruler
as schema evidence and formats only a bounded window around the visible rows.
Borders remain attached after the header leaves the pane when a bounded
live-output or scrollback search can verify it within 1,024 preceding rows and 256 Ki inspected
cells. If the header cannot be verified within those limits, ordinary output
remains.
When output is rewritten in place, row status colors follow the current values;
explicit command colors and selection styling still take precedence for text.
Exhausted budgets stop optional source cloning before another probe. Wrapping
is bounded to 4,096 content lines and 32,768 fragments per table. A pane must fit
at least one complete grapheme and the cell padding in every column, plus the
full width of source-aligned data fields up to 16 cells. If it cannot, or a limit
is exceeded, the original terminal output remains available.
Enlarging the pane allows a supported inline layout to return.

Entering table mode without a selection discovers candidates within at most
4,352 native rows and 1 Mi native cells ending at the current scroll position:
room for the longest table it holds plus the prompt and the output after it. A
table over 4,096 rows or 1 MiB is not shown cut short. Neither is one whose first
rows lie above that range, because its header would be missing; table mode says
the table exceeds its limits instead. Select the table's rows to open it, or
select a smaller part. A selection beginning halfway through a row, or a command
that already truncated or hard-wrapped its output, may not form a recognizable
table; table mode cannot reconstruct missing application data.

A very small pane may have room for the mode bar only; Escape remains available,
and enlarging the window restores the snapshot. Model,
input and controlled CPU-rendering evidence is distinct from native compositor,
physical trackpad and assistive-technology coverage; see
[testing](../TESTING.md). No native desktop or screen-reader coverage is implied
by the common frontend code.
