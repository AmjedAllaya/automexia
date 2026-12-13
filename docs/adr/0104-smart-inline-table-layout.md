# ADR 0104: Smart inline table layout

Status: Implemented in source; native compositor, physical trackpad and
assistive-technology evidence is platform-specific and reported separately.
The two-line clipping default described below is superseded by
[ADR 0107](0107-show-long-table-values-in-full.md); the one-line clipping stays
as the `truncate` choice.

## Decision

Inline header tables get a content-aware layout in place of the earlier
"wrap everything" layout. It is on by default and can be turned off.

1. **Whole tokens, bounded cells.** A cell keeps words whole, uses at most two
   lines, and a value that still does not fit is clipped at a word boundary and
   ends with a generated `…`.
2. **Priority-staged shrinking.** When a pane is narrower than the table,
   columns give up width in stages: long free text and paths first, ordinary
   text next, short identifiers, counts, sizes, ages and right-aligned values
   last. Priority is derived from the values, never from a command or header
   name. Within a stage, the widest columns shrink first (water-filling), so no
   column is cut to a stub while another stays generous.
3. **Fallback.** If readable columns cannot fit, the layout falls back to the
   classic grapheme wrap, and if that cannot fit either, the original terminal
   output stays on screen, as before.
4. **Value shape colors.** Identifiers, numbers, times and network values get a
   subtle palette color. A status cell tints only itself when it is calm
   (success, info, debug) and the whole row when it needs attention. Precedence
   is status tint, then an explicit body color, then the value color; terminal
   ANSI colors and selection always win. Health is still never inferred from a
   value in the model; the existing output classifier decides severity.
5. **Opt-out and configuration.** `[presentation.tables] overflow` is
   `"smart"` (default), `"wrap"` (the earlier layout) or `"truncate"` (one
   line); `semantic-colors = false` disables value colors;
   `presentation.inline-tables = false` disables the feature.

## Why the terminal stays the source of truth

The layout is a pure function of the detected table and the pane width. Every
fragment still addresses the original logical row and byte range, so pointer
selection, copy, search and scrollback keep using the terminal grid and never
see decoration. The ellipsis is the only generated ink. It has no source byte,
is drawn after the last visible fragment of a clipped cell and is never part of
a selection or a copy. Widening the pane restores the full value. Scripts and
copy/paste are unaffected because nothing in the VT grid changes.

## Cost and limits

The layout runs once per detected table per pane width, with the same row,
cell and fragment ceilings as the classic layout. Column statistics are
gathered in one pass, and per-cell severities are computed once per layout and
cached with the surface, so painting a frame does not classify text. A checked
benchmark (`smart_layout_checked_*`) covers a small and a 256-row table.

## Alternatives rejected

- **Truncating only the last column.** It hides the part users scan most in
  `ps`, `docker ps` and `kubectl` output and does not help when several columns
  are wide.
- **Command-specific column rules.** They break on any tool not listed, so
  priority is derived from value shape.
- **Rewriting the terminal text with `…`.** It would corrupt copy, paste and
  scripts. A presentation-only marker avoids that.

## Follow-ups

Both follow-ups are done. **Copy Table Output** (`CopyTableOutput`) copies the
selected or most recent table as the terminal's original text. **Long values**
and **Value colors** are in Customizations → Inline tables. Storing them needed
preferences schema 17: a v16 file that already carries either key is rejected,
every older schema rejects them as well, a v16 snapshot imports into v17 without
being rewritten, and an invalid v16 snapshot blocks publication like any other
predecessor, so rolling back to an app that reads v16 keeps working.
