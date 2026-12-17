Fixed

- A failing `automexia workspaces` command printed only `workspace command failed
  (ReviewRejected)`, a code name that says nothing about the cause or the next step.
  It now prints one line with a fixed sentence for each failure (the input was
  rejected, the library could not be opened, the library changed since the preview
  or no revision was given, the request did not pass review, no migration or
  recovery is needed, the clock is unavailable) and keeps the code name as a stable
  `(code Name)` suffix for scripts. The sentences never repeat the input, path or
  library content, and a failure still changes nothing. Tests cover every code and
  the stale-entity-revision, no-recovery and over-size cases through the real
  command.
