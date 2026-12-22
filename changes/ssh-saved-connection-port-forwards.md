Added

- Saved SSH connections can carry port forwards. The Saved connections editor has
  a **Port forwards** field that takes `L8080:db.internal:5432`, `R9000:localhost:3000`
  and `D1080` (local, remote and SOCKS), separated by spaces, with the same spelling
  as `ssh -L`, `-R` and `-D`. The forwards appear in the connection review and in the
  copied and inserted command; saving never opens a listener, every listener binds
  to loopback, and an entry that is not valid is refused with a reason before it is
  saved. See [Port forwards](../docs/user-guide/connection-hub-and-ssh.md#port-forwards).

Changed

- Long entries in the saved-connection form keep their end in view while you type
  instead of hiding what you just entered.
