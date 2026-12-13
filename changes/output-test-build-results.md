Added

- Test and build results are easier to read. A count beside a result word
  (`5 passed`, `1 failed`, `2 warnings`, `0 Error(s)`) takes the color of what it
  counts, with zero counts dimmed, whatever tool printed it. Counted labels
  (`Failures: 1`, `errors=2`), summary banners such as `=== 1 failed, 10 passed
  in 0.5s ===`, progress runs like `..F.s...x` (one color per outcome), test rows
  ending in `... ok`, TAP `ok 3 - adds` and `not ok`, `--- PASS:` markers,
  `test result: ok.`, and capital words such as `SKIPPED`, `XFAIL`, `SUCCESSFUL`
  and `FAILURE` are picked out. Ordinary sentences are left alone. See
  [Readable output](../docs/user-guide/readable-output.md).
