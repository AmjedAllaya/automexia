Added

- The troubleshooting guide now covers an unknown terminal type reported inside
  a container shell, under another account, or by a tool other than `ssh`: a
  one-command fix with `env TERM=xterm-256color`, the per-user terminfo caveat
  for other accounts, and an optional `env-vars = ["TERM=xterm-256color"]`
  setting that makes every pane advertise a portable terminal type. The shell
  integration guide now says how to set `AUTOMEXIA_SSH` and
  `AUTOMEXIA_SSH_TERMINFO` for every pane without editing a shell profile.
