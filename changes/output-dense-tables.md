Added

- Tables that right-align their numbers (`df -h`, `lsblk`, `netstat -tulpn`) have
  heading-colored column titles. The usage column of `df` turns amber from 75%
  and red from 90%, and `netstat` colors its connection states. See
  [Readable output](../docs/user-guide/readable-output.md).

Fixed

- A `df` row, or any listing row that starts with a path and continues in columns,
  was colored cyan as a whole as if it were a lone path (`pwd`). Its parts are
  colored now.
- A table printed after many other rows that have state words could lose its
  column titles and state colors, because their fields were counted against a
  limit shared with those rows.
