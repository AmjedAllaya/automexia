# ADR 0107: Show long table values in full

Status: Implemented in source; native compositor, physical trackpad and
assistive-technology evidence is platform-specific and reported separately.
Supersedes the clipping default of [ADR 0104](0104-smart-inline-table-layout.md).

## Context

ADR 0104 made two-line cells that end in `…` the default. In practice that hid
the part of a value people read a table for: the end of an image name such as
`registry.example.com/team/broker/broker:v1.2.3`, and the later entries of a long
port list in `docker ps`. A value that was one unbroken word could only be cut,
never wrapped, because the layout kept words whole.

Some tools also shorten a value themselves before it reaches the terminal, for
example the `COMMAND` column of `docker ps`. Automexia cannot restore text that
never arrived, and says so in the user guide.

## Decision

1. **Nothing is clipped by default.** `[presentation.tables] overflow = "smart"`
   now shows every value in full. `"wrap"` keeps the earlier classic wrap, and
   `"truncate"` is the opt-in compact layout: one line per cell and a drawn `…`.
   It is the only choice that hides part of a value. The setting is labeled
   **Show in full**, **Wrap anywhere** and **One line, clipped**. The stored ids
   are unchanged, so no preferences schema change is needed and rolling back is
   safe.
2. **Break where a reader would.** Words stay whole and a cell wraps at spaces.
   A word wider than its column breaks after strong separators first (`/`, `,`,
   `;`, `|`, `&`, `>`, `@`, `#`, `?`), then after weaker ones (`:`, `=`, `.`, `-`,
   `_`), and only then between complete graphemes. A run such as `://` or `->`
   stays together. Continuation lines align with the column, and every fragment
   still addresses the original source bytes, so selection, search and copy are
   unchanged.
3. **Widths that keep the table short.** Columns start at their natural width.
   When the pane is narrower, each step narrows the column that adds the fewest
   lines to the table per cell saved, comparing for each column the next few
   narrower widths rather than only the nearest one, so one long list wraps in
   one row instead of every short value wrapping in every row. Wrapping a status, an age or an
   identifier carries an extra cost, so those stay on one line while a free text
   column absorbs the shortage. A row may exceed the compactness target of two
   lines only when that is how every value fits.
4. **Narrow panes.** Words are first kept whole at natural breaks. If the
   columns cannot fit that way, free text and ordinary columns may be cut inside
   a word down to a few cells while identifiers, counts and times keep their
   words. If even that cannot fit, the classic grapheme wrap is used, and if that
   cannot fit, the original terminal output stays on screen. The layout never
   falls back to clipping.
5. **Where to look when a table is wide.** **Copy Table Output** copies the
   original text, and the focused table viewer scrolls horizontally without
   wrapping.

## Cost and limits

The layout is still a pure function of the detected table and the pane width and
runs once per table per width. Fitting is monotone, so widths come from
bisection; each allocation step recomputes only the column it changed. The
per-cell line ceiling rises from 8 to 32 and the existing ceilings of 4,096
content lines and 32,768 fragments per table still apply, after which the
original output remains. The `smart_layout_checked_*` benchmark covers a small
and a 256-row table at panes narrower than the table.

## Alternatives rejected

- **Raising the two-line cap.** Still clips, and still cannot break one long word.
- **A stacked key/value card for each row on narrow panes.** It would need a new
  surface that maps each card line to a different source row; a table keeps one
  surface per source row. The focused viewer already covers wide tables.
- **A horizontal scroll hint inside the inline table.** The inline table is
  bounded to its pane so that scrolling and selection stay simple.
- **A new `compact` id for the old two-line clipping.** It would need a new
  preferences schema, which rolling back to an earlier release could not read.
  One line per cell keeps the opt-out.
