Changed

- Inline tables are now easier to read: columns size to their content, words stay
  whole, rows stay compact, and a value that cannot fit ends with `…` instead of
  breaking mid-token. On narrow panes, long text and paths shrink before short
  identifiers, counts, sizes and ages. The `…` is only drawn, so selecting and
  copying still gives the full original text, and widening the pane restores it.
- Add subtle colors for identifiers, numbers, times and ports or addresses, and
  tint a calm status in its own cell while keeping row-wide tints for alerts.
  Terminal colors and selection keep priority.
- Add `[presentation.tables] overflow` (`"smart"`, `"wrap"`, `"truncate"`) and
  `semantic-colors` to opt out. `overflow = "wrap"` restores the earlier layout.
  Regressions, a property test over widths and a checked benchmark cover
  clipping, copy mapping, colors and resize.
