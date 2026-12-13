Added

- Progress and long-running output is easier to follow. Bars such as
  `[=====>    ] 45%`, `45%|████▌     |` and `████░░░░ 60%` are colored where
  filled and quiet where empty; spinner glyphs and the action word after them
  (`⠋ Installing dependencies...`) are picked out, as are step prefixes
  (`[1/4] Resolving...`, `Step 3/9`, `#5 CACHED`).
- Rates (`3.2MB/s`, `38.2it/s`), `12.3MB/45.6MB` and `00:12<00:14` are shown as
  values instead of file paths, and completion words (`Done in 3.4s.`,
  `Pull complete`) turn green. It goes by the shape of the output, never by
  command, and plain sentences are left alone. See
  [Readable output](../docs/user-guide/readable-output.md).
