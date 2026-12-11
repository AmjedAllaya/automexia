Changed

- Inline tables now show every value in full. A value that does not fit its
  column wraps inside its cell instead of ending with `…`: words stay whole, a
  long word such as a registry path or a list of published ports breaks after
  its separators (`/`, `,`, `:`, `-` and similar), and continuation lines stay
  aligned. Column widths are chosen to keep the table short, so one long list
  wraps in its own row while identifiers, ages and statuses keep their width.
  Copying and selecting still give the original text.
- Rename the **Long values** choices to **Show in full** (the default), **Wrap
  anywhere** and **One line, clipped**. `overflow = "truncate"` keeps the compact
  one-line layout with `…` for anyone who prefers it. The stored ids are
  unchanged, so saved preferences and rolling back keep working. The former
  two-line clipping is retired.
- Some tools shorten a value themselves, such as the `COMMAND` column of
  `docker ps`; the user guide now says so and points to `--no-trunc`.
