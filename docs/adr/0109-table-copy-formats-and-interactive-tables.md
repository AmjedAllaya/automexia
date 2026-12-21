# ADR 0109: Table copy formats, and a bounded path to interactive tables

Status: Steps 1 to 3 implemented in source (copy formats, the explorer in the
focused viewer, and row actions on Quick Actions, which
[ADR 0110](0110-table-row-quick-actions.md) records). Native compositor and
assistive-technology evidence is platform-specific and reported separately.
The viewer's own row and byte limit (4,096 rows, 1 MiB) was added afterwards and
replaces the 256-row limit recorded under Decision 3.

## Context

The request was to make table output interactive, as k9s does for Kubernetes.
k9s reads structured objects from the Kubernetes API through informers and runs
domain actions on them (logs, describe, shell, delete). Automexia only has
terminal text and a shape-based detector, and by [ADR 0060](0060-focused-core-table-output.md),
[ADR 0078](0078-inline-header-table-presentation.md) and
[ADR 0107](0107-show-long-table-values-in-full.md) the terminal grid stays the
source of truth: nothing is drawn that is not in the terminal, nothing is hidden,
and selection and copy keep the original text.

Replaying the repository's own detector over real command output found that
headed tables (`ps`, `ss`, `lsof`, `pip list`, `docker ps`, `kubectl get`) are
recognized, while headerless listings (`ls -l`, `git log`, `git branch`, `du`,
`find`) never are, so they are not tables to Automexia.

## Decision

1. **The inline table does not become interactive.** Sorting, filtering or
   hiding rows there would break the grid-as-truth contract, selection mapping
   and scrollback, which this repository has already rejected for folding and
   spacing rows. Interaction belongs in the focused viewer, an overlay snapshot
   that touches neither the grid, the cursor, the selection nor scrollback.
2. **Step 1: copy formats.** The viewer chooses how **Copy all** writes a table:
   plain text (the default), TSV, CSV, Markdown or JSON. `Table::export` in
   `automexia-ui-model` is pure and bounded to 4 MiB. It emits each cell's exact
   terminal text, leaves rule rows out, and needs header evidence for every
   format except plain text. Markdown escapes the characters it would interpret
   so the rendered cell shows the terminal's text. JSON values are strings,
   keyed by the header text; a blank header cell is keyed `column N`. Values are
   never typed, reordered or sanitized, so a spreadsheet may interpret a value
   that begins with `=`; the guide says so. The format is per viewer and resets
   to plain text on each open, so no preference or schema changes, and rolling
   back is safe.
3. **Step 2: the explorer.** The viewer gains a row and cell cursor, a
   type-aware sort, a filter, marked rows, copy of a cell, rows or a column, and
   insert at the prompt. The state lives in a pure model,
   `automexia_ui_model::tables::Explorer`, that holds row numbers into the
   captured `Table` and never text, so every copy is a substring of what the
   terminal printed and the original order and plain-text copy contract are
   unchanged by default. Decisions:
   - Arrow keys move the cursor and the view follows it; panning moves to
     Shift+arrows, the wheel and the scrollbar. This replaces arrow-key panning
     inside the viewer only, and a table without a header keeps Left and Right
     panning because it has no cell cursor.
   - Sorting looks at a column's values, never its header: numbers, sizes (a
     bare number is bytes, as in `sort -h`), percentages, durations, clock times
     and ratios compare by value, anything else compares as natural text. A
     column that mixes shapes sorts as text. Unset cells sort last in both
     directions and ties keep printed order.
   - Column operations (sort, cell and column copy, insert, formats) need header
     evidence. A table without it keeps row actions only.
   - The filter is whitespace-separated terms that must all match,
     case-insensitively, with a leading `!` to invert, bounded to 256 bytes. No
     regular-expression mode and no new dependency.
   - Marks cover shown rows only: a filter that hides a marked row unmarks it, so
     a copy or an insert can never reach a row that is not on screen.
   - Whole-table copy follows the view: marked rows, else the shown rows when a
     sort or filter is active, else the table as printed. The Copy button names
     the scope, and the clipboard result, not the request, is reported.
   - Insert uses the same reviewed, one-line, bracketed insertion as Quick
     Actions ([ADR 0015](0015-shell-native-completion-and-typed-quick-actions.md),
     [ADR 0042](0042-route-bound-paste-transactions.md)): route-bound, never
     followed by Enter, refused for control or direction characters. It matches
     Quick Actions in not testing whether a prompt is ready, because no existing
     owner publishes that for shells without integration. Text is inserted as
     shown; quoting is the user's.
   - The accessibility summary names the cursor position, the cell, the sort,
     the filter and the marks. A native accessibility grid is not built and no
     screen-reader behavior is claimed.
   - The viewer holds a longer table than inline presentation. Inline
     recognition keeps 256 rows and 256 KiB, because it runs continuously near
     the viewport. The viewer and Copy Table Output run once per explicit action,
     so they use 4,096 rows and 1 MiB (`TableLimits::VIEWER`), which is what lets
     `ps`, `lsof` or `kubectl get pods -A` be explored on a real machine. The
     limits are a parameter (`Table::detect_within`, `TableDetectionBudget::with_limits`);
     `Table::detect` and the default budget are unchanged, so the inline
     pipeline cannot be widened by accident. Every other bound (4,096 cells per
     row, 64 columns, 32 detection attempts) is shared. A table over the limit,
     or one whose first rows lie above the scan window, is refused with the
     limits named, never cut: sorting or copying a partial table that looks
     complete is the failure the cap exists to prevent, so a truncating banner
     ("first 4,096 rows captured") was rejected. The unselected scan covers the
     4,096 rows plus 256 native rows for the prompt and trailing output, and at
     most 1 Mi native cells.
   - No Explore chip on inline tables: the inline table stays exactly as it is,
     and the explorer opens from the existing View Table Output action.
4. **Step 3: row actions as user-authored templates** on the existing Quick
   Actions, inserted and never executed, scoped by the table's column names
   rather than a command name. No command-specific knowledge is built in.
   Implemented as described in [ADR 0110](0110-table-row-quick-actions.md).
5. **Structured provider tables stay a separate track.** The semantic-surface
   contract of [ADR 0056](0056-bounded-semantic-surface-contracts.md) already
   models provider rows with stable handles and a selected index. Activating it
   needs a reviewed capability ([ADR 0081](0081-kubernetes-status-capability-boundary.md)).
   It is not part of this decision.

## Cost and limits

Detection and layout, which the product already pays for every inline table,
took about 0.2 ms for a 40-row table and 1.3 ms for 256 rows in a disposable
Linux container. In the same kind of container a release build opened the
explorer over 256 rows in about 14 µs, sorted by a text, percent or size column
in 20 to 25 µs and by a duration column in about 45 µs, and changed the filter in
about 3 µs. The sort classifies the column from every value once per change, and
nothing re-runs layout. An export is one linear pass bounded by the 256-row,
256 KiB table limit and the 4 MiB output ceiling. The viewer decides which formats a table supports
once, when it opens, so key handling and drawing never run an export. Nothing
runs a command, reads a file or uses the network.

## Alternatives rejected

- **Interactive rows in the inline table**: breaks the contract above.
- **Mouse behavior on inline cells**: collides with selection, hyperlinks and
  image quick look.
- **Built-in kubectl or docker actions**: per-command knowledge, and it would
  have Automexia act for the user.
- **Live refresh inside Automexia**: `watch`, `viddy` and k9s already do it, and
  they run on the alternate screen, which Automexia leaves alone.
- **Altering values to defuse spreadsheet formulas**: it would corrupt
  `-rw-r--r--` and negative numbers; the guide warns instead.
- **A persisted default format**: would need a preferences schema change for a
  choice that costs one keypress.

## Evidence and limits

The model has fixtures for whitespace, Markdown-pipe, box-drawn and ruled
tables, empty and blank cells, wide and combining text, hostile values and a
round-trip property test through independent CSV, Markdown and JSON readers.
The explorer model has fixtures for kubectl-, df- and ps-shaped columns, tests
that classify columns from values rather than names, and property tests that
check any sequence of operations keeps the cursor, marks and shown rows
consistent and that sorts and filters agree with independent implementations.
Viewer tests cover format cycling, keyboard and pointer parity, typing a filter
with Backspace, Escape and composed text, copy of exact pieces, insert text,
layout bounds from tiny to 8K, and rendered state. These are model and controlled
raster evidence; native macOS, Windows and screen-reader behavior is not
claimed. See the [guide](../user-guide/table-output.md).
