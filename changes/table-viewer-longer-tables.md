Changed

- The focused table viewer and **Copy Table Output** now hold a table of up to
  4,096 rows and 1 MiB, up from 256 rows and 256 KiB, so a long `ps`,
  `lsof` or `kubectl get pods -A` listing can be sorted, filtered, marked and
  copied. Tables shown inline keep their smaller limits, so inline presentation
  is unchanged. A table over the limit, or one whose header lies beyond the
  rows the viewer scans, is never shown cut short: the viewer says it exceeds
  its limits (4,096 rows or 1 MiB), and selecting the table's rows opens it.
