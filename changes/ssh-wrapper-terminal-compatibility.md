Fixed

- `automexia +ssh` no longer sends Automexia's own terminal type to remote hosts.
  A pane's `TERM` is `xterm-automexia` when its terminfo entry is installed, and
  OpenSSH forwarded it to hosts that have no such entry, where `clear`, `less`
  and `vim` failed with "unknown terminal type". Native, automatic-fallback and
  `-t` command runs now start `ssh` with `xterm-256color` instead. Another
  terminal type, such as `tmux-256color`, is left alone.

Added

- `automexia +ssh --integration terminal`: native SSH with terminal
  compatibility only, with no configuration probe, remote shell adapter or
  metadata scope, and it never refuses to connect.
- `automexia +ssh --forward-env[=BOOL]` offers `COLORTERM`, `TERM_PROGRAM` and
  `TERM_PROGRAM_VERSION` to the remote host with `SendEnv` and applies the
  `TERM` fallback. It is on by default, and off with `--integration off`.
