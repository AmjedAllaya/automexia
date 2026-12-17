Changed

- # Polish the look of inline tables

  Inline tables now have a quieter, cleaner default look that follows every
  theme. The header is bold on a soft band with a clear rule beneath it, rows
  alternate softly, the frame is faint and column rules are off. Between-row
  hairlines return automatically when alternating rows are turned off, and an
  explicit `row-lines`, `column-lines`, `banding` or `header-bold` choice always
  wins. All of this changes only how a table is drawn: the terminal grid, copy,
  selection and scrollback keep the original text.

  The header looks the same whatever its words are, instead of being tinted by
  a status word. File paths (`/srv/app`, `~/notes`, `C:\work`) get their own
  subtle value color, recognized only by an explicit start. Selecting across
  neighbouring cells highlights one continuous band instead of separate
  patches. Rules, stripes and value colors keep their contrast in light and
  dark themes at every display scale.

  Upgrade note: the defaults change only for settings you have not chosen.
  `banding = "none"`, `row-lines = true`, `column-lines = true` and
  `header-bold = false` restore the earlier look.
