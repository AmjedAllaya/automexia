Security

- On Linux, a D-Bus message with a header field or flag that Automexia does not know no
  longer ends the connection that received it (RUSTSEC-2026-0724). Before, on some
  message buses another local program could use this to stop Automexia from following
  theme changes and serving screen readers until a restart.
