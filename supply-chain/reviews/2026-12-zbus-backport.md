# December 2026 zbus security backport

Removed on 2026-12-29. zbus 5.19.2 from crates.io carries the fix for
RUSTSEC-2026-0724 and for RUSTSEC-2026-0740, so the local copy, its audit
exception and its test are gone. The text below records the earlier decision.

[RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724.html) affects
every zbus release before 6.9.0. A message with a header field or flag that zbus
does not know is rejected, and zbus stops reading from that connection. On a
message bus that passes such fields on, another local program can use this to cut
Automexia off from the bus.

There is no fixed 5.x release. AT-SPI, AccessKit Unix and Secret Service still
require zbus 5, so upgrading Automexia's own dependency would not remove the
affected version.

`third-party/zbus/` is zbus 5.18.0 with a small backport of the upstream fix. Both
the application and the fuzz workspace resolve every zbus consumer to it. The
archive matched the lockfile checksum before the copy. See
`third-party/zbus/UPSTREAM.md` for the exact changes.

Cargo Audit still matches the copy by name and version, so the ID is listed in
`.cargo/audit.toml`. Cargo Deny does not match a local crate and needs no entry.
The policy test pins the copied files and fails if a lockfile resolves zbus
anywhere else. No registry audit is claimed for the modified source; its
dependencies keep their normal Cargo Vet requirements.

This backport does not follow later upstream 5.x changes by itself. Review the
copy on every zbus, accessibility or credential-store dependency change, and
remove it once all consumers can use zbus 6.9.0 or newer.
