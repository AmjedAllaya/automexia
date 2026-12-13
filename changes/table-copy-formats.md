Added

- Copy a table as TSV, CSV, Markdown or JSON. In the focused table viewer press
  **F** (or click **Format**) to choose how **Copy all** writes the table, then
  copy as usual. Plain text, the terminal's own rows, stays the default and is
  chosen again each time the viewer opens. Every format uses the exact text of
  each cell with only the column padding trimmed; borders and rule rows are
  left out, empty cells stay empty, and nothing is typed or reordered. The
  column formats need a recognized header, so output without one still copies
  as plain text. Markdown escapes the characters it would interpret, so `<none>`
  stays visible; JSON is an array of objects keyed by the header, with string
  values.
- The viewer's screen-reader summary now names the copy format and the **F** key
  when more than plain text is available.
