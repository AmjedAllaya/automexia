Added

- # Choose what to make, and make commands that ask for values

  **New Quick Action** now asks what you want to make: one command, a command
  with blanks, several steps, or a ready-made starter. A command with blanks is
  written the way you type it, for example `git switch {branch}`; Automexia asks
  for each value when you use it, quotes the value for your shell and shows the
  exact command first. It works in every shell by default. Pipes, quotes and
  `$` are explained and refused instead of quietly doing nothing, and a command
  that cannot be understood keeps what you typed so you can fix it in place.
  Editing a command keeps the questions you wrote for blanks that remain.
  `Ctrl/Cmd+Shift+N` still starts a workflow directly.

Fixed

- # Quick Action editor pages no longer open scrolled past their first rows

  The page that follows a text field in the Quick Action editor could open
  scrolled down, hiding the explanation above the highlighted row. Text fields
  now say "Use this value" instead of "Continue to review".
