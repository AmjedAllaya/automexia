Fixed

- The command that the Connection Hub and the SSH picker copy or insert at the
  prompt now runs on OpenSSH clients older than 9.2. It contained hardening
  options that older clients do not know (`EnableEscapeCommandline` from 9.2,
  `ForkAfterAuthentication` and `StdinNull` from 8.7, `RemoteCommand` from 7.6),
  and OpenSSH exits with "Bad configuration option" for an unknown option, so the
  command failed on Ubuntu 22.04, Debian 11, RHEL 8 and 9, macOS 13 and older
  Windows clients. It now starts with a quoted `-oIgnoreUnknown=...` option that
  names exactly those settings. The reviewed argument vector and its fingerprints
  are unchanged.
