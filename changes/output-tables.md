Added

- Tables are easier to scan. Column titles over aligned rows (`NAME   READY
  STATUS`, `CONTAINER ID   IMAGE`, titles with a dashed underline) are picked out,
  and a cell that opens with a state word is colored by what it says: `Running`,
  `Up` and `Completed` green, `Pending` and `Terminating` amber, `CrashLoopBackOff`,
  `Failed` and `Exited` red. Words are colored only inside a table, so ordinary
  sentences are left alone. See
  [Readable output](../docs/user-guide/readable-output.md).
