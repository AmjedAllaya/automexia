Fixed

- The managed OpenSSH argument vectors that Automexia reviews for direct, routed
  and tunnel sessions now start with an exact `-oIgnoreUnknown=...` option naming
  the hardening options that older clients do not know (`EnableEscapeCommandline`
  from OpenSSH 9.2, `ForkAfterAuthentication` and `StdinNull` from 8.7,
  `RemoteCommand` from 7.6) plus `UseKeychain`. OpenSSH exits with "Bad
  configuration option" for an unknown option, so managed launch, once enabled,
  would otherwise have failed on Ubuntu 22.04, Debian 11, RHEL 8 and 9 and macOS
  13. The copied command carries the same single option instead of prepending a
  second one. Managed launch itself stays disabled behind its protected gate. The
  session-launch contract is revised to v8; v7 is kept as a pinned historical
  copy.
