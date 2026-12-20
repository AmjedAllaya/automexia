Fixed

- `automexia +ssh` and `automexia ssh` no longer refuse to connect when OpenSSH
  reports a requested terminal. A real client prints `requesttty true` or
  `requesttty false` in `ssh -G` (for `-t`, `-T`, `-N`, `RequestTTY yes` and
  `RequestTTY no`), but the wrapper only recognized `yes` and `no`, so any
  invocation or configuration that asked for a terminal stopped with "unable to
  determine safe interactive SSH mode". The terminal definition install
  (`--terminfo`) read the same output the same way and now skips hosts whose
  configuration forbids a terminal.
