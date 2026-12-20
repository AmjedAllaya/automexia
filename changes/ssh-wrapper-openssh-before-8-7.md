Fixed

- `automexia +ssh` and `automexia ssh` no longer refuse to connect with OpenSSH
  8.6 and older. Those clients do not print `SessionType`, `StdinNull` or
  `ForkAfterAuthentication` in `ssh -G`, which automatic mode required, so it
  stopped with "unable to determine safe interactive SSH mode" on Ubuntu 20.04,
  Debian 11, RHEL 8 and older Windows and macOS clients. Missing options now take
  their defaults only when all three are absent; partial or truncated output is
  still rejected.
