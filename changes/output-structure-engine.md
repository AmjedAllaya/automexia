Added

- Ordinary command output is now easier to scan. Automexia recognizes the
  *shape* of output, not the command, and colors headings, `Label: value`
  facts, lists of names, leading action words, the thing beside its version,
  sizes, durations, counts, percentages, versions, paths with `file:line:col`,
  URLs, addresses, timestamps, status words and symbols, unified diffs,
  compiler diagnostics and confirmation prompts, with bold headings and
  statuses and dimmed zeroes. It works the same for `apt`, `git`, `docker`,
  `cargo`, `npm`, `pip`, build logs and tools Automexia has never seen.
- Nothing about the text changes: selecting, copying, searching, scrollback and
  piped output still see exactly what the program printed. A program's own
  colors, selection and search highlights keep priority, and full-screen
  programs, mouse-capturing programs, prompts and typed input are never touched.
- Add `presentation.output-structure` and `[presentation.structure]`
  (`headings`, `values`, `status`, `diffs`, `emphasis`, `dim-zero`) to turn the
  feature or any group off. `output-highlighting = false` also turns it off. See
  [Readable output](../docs/user-guide/readable-output.md).
