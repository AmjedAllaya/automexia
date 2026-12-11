Added

- HTTP and network output is easier to scan. A status line or an access log colors
  the code by its class (`200` green, `301` blue, `404` amber, `503` red), a request
  line marks its method, `HTTP/2` reads as a protocol version instead of a path,
  `ping` colors its timings and `0% packet loss` by health, and a socket table
  (`ss`, `netstat`) colors `ESTAB`, `LISTEN`, `TIME-WAIT` and `CLOSE-WAIT`. See
  [Readable output](../docs/user-guide/readable-output.md).
