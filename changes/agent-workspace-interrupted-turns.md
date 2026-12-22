Fixed

- An agent pane no longer stays on "working" after you interrupt Claude Code or Codex, and an approval card whose turn has ended (interrupted, finished, failed or the session closed) is withdrawn from the board instead of waiting for an answer nobody will read. Run `automexia agent hooks install` again to add the interrupt hook; `automexia agent doctor` reports it as missing until then. Claude Code questions from tools now show the pane as waiting for you, and Codex `SessionEnd` and `Interrupt` hooks ask for three seconds so a slow Windows shell start does not cancel them.
