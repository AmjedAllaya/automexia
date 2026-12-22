Added

- Compiler and linter messages are easier to scan. Locations such as
  `main.c:12:5:`, `Widget.java:30:` and `src/app.ts(12,5):` get the path colors with
  the line and column as numbers, `error` and `warning` are colored even without a
  colon (`error TS2322:`), message codes (`TS2322`, `C0114`, `F401`) are picked
  out, linter rows in columns (`12:5  error  message  rule`) quiet the position and
  the rule, and the carets under a source excerpt take the color of the message
  above them with a blue underline for related code. See
  [Readable output](../docs/user-guide/readable-output.md).
