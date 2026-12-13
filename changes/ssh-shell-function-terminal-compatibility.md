Added

- Bash, Zsh and Fish panes now define an `ssh` function that runs the system
  OpenSSH through `automexia +ssh --integration terminal`. Typed `ssh` therefore
  starts with a portable `TERM` instead of `xterm-automexia` and offers
  `COLORTERM`, `TERM_PROGRAM` and `TERM_PROGRAM_VERSION` to the host. Arguments,
  streams and exit status are unchanged. The function falls back to plain
  `command ssh` when the session executable is unavailable, never replaces an
  `ssh` alias or function you defined, and is disabled with `AUTOMEXIA_SSH=0`.
