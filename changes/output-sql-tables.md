Added

- SQL, Markdown and box-drawing tables are easier to read. Column titles of a
  `psql`, MySQL, SQLite, Markdown or box-drawing table are headings, the borders
  and the `|` or `│` between cells are quiet, `NULL` is quiet, and the keys of
  expanded `psql` output are labels under their `-[ RECORD 1 ]` line. See
  [Readable output](../docs/user-guide/readable-output.md).

Fixed

- A `psql` data row that starts with a number (` 1 | alice`) is no longer read as
  a numbered line of a code excerpt.
