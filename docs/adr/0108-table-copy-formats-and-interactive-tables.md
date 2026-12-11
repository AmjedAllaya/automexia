# ADR 0108: Table copy formats, and a bounded path to interactive tables

Status: Step 1 implemented in source (copy formats in the focused viewer). The
explorer in step 2 and the templates in step 3 are accepted direction, not
shipped behavior; each ships through its own change. Native compositor and
assistive-technology evidence is platform-specific and reported separately.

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
3. **Step 2 (planned): the explorer.** The viewer gains a row and cell cursor,
   sort by column, a filter, marked rows, copy of a cell, rows or a column, and
   insert at the prompt. Insert uses the existing route-bound paste path, never
   appends Enter, and is unavailable when no prompt is ready. Column operations
   need header evidence. Sorting and filtering state live in the overlay, so the
   original order and the plain-text copy contract are unchanged by default.
   Because the inline limit of 256 rows would make a sort misleading, the
   explorer needs its own, larger and explicitly reported row cap.
4. **Step 3 (conditional): row actions as user-authored templates** on the
   existing Quick Actions, inserted and never executed, scoped by header
   signature. No command-specific knowledge is built in.
5. **Structured provider tables stay a separate track.** The semantic-surface
   contract of [ADR 0056](0056-bounded-semantic-surface-contracts.md) already
   models provider rows with stable handles and a selected index. Activating it
   needs a reviewed capability ([ADR 0081](0081-kubernetes-status-capability-boundary.md)).
   It is not part of this decision.

## Cost and limits

Detection and layout, which the product already pays for every inline table,
took about 0.2 ms for a 40-row table and 1.3 ms for 256 rows in a disposable
Linux container; a plain sort or substring filter over 256 rows took under
0.1 ms. An export is one linear pass bounded by the 256-row, 256 KiB table limit
and the 4 MiB output ceiling. The viewer decides which formats a table supports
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
Viewer tests cover format cycling, pointer and keyboard parity, layout bounds
from tiny to 8K, and the accessibility summary. These are model and controlled
raster evidence; native macOS, Windows and screen-reader behavior is not
claimed. See the [guide](../user-guide/table-output.md).
