Added

- `automexia +ssh --terminfo[=BOOL]`, or `AUTOMEXIA_SSH_TERMINFO=1`, installs
  Automexia's terminal definition into the remote account's own `~/.terminfo`
  over one separate hardened SSH connection (no terminal, forwarding, local
  command or new multiplexing master; your `RemoteCommand` is cleared), so the
  host receives `xterm-automexia` instead of `xterm-256color`. It is off by
  default, works under any login shell (bash, zsh, fish, csh, nushell) because
  the remote work runs under `sh`, applies only to a plain interactive login,
  and never blocks the connection: any failure keeps `xterm-256color`. The typed
  `ssh` function in Bash, Zsh and Fish carries the variable.
- A bounded private record of the destinations checked, kept under the product
  `state` directory (installed hosts 30 days, hosts that cannot take it one day,
  at most 256 entries). Connection failures are not recorded.
- `automexia +ssh-cache` lists, queries, removes (`--remove`), prunes (`--prune`)
  and clears (`--clear`) that record without contacting any host.
