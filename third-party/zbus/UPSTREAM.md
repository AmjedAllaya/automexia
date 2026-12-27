# zbus source provenance

This directory is zbus 5.18.0 (MIT) with the fix for RUSTSEC-2026-0724 backported.
Registry source: <https://crates.io/crates/zbus/5.18.0>.
Archive SHA-256: `fe18fb60dc696039e738717b76eaea21e7a4489bbb1885020b43c94236d7e98a`.
Upstream source revision: `39483146d1e625a0a6da297b3aa1749ddf4bfe2a`.
Advisory: <https://rustsec.org/advisories/RUSTSEC-2026-0724.html>.

The `src` tree, license and readme were copied from the verified archive.

Local changes:

- `src/message/fields.rs` and `src/message/field_code.rs` skip a header field with
  an unknown code instead of rejecting the message. Code 0 stays an error. This
  follows upstream zbus 6.9.0.
- `src/message/header.rs` drops unknown header flag bits instead of rejecting the
  message. Upstream zbus 6 keeps them, which the 5.x `BitFlags` type cannot do.
  Automexia does not pass received messages on.
- `Cargo.toml` omits the examples, tests, benchmarks and development
  dependencies, which are not copied, so upstream's own tests do not run here.

`rio-notifier/tests/dbus_unknown_header.rs` covers all three behaviours over a
real connection. `tools/ci/test_rustsec_exceptions.py` pins these files and
allows the Cargo Audit exception only while every lockfile resolves zbus to this
directory.

Remove this directory, both `[patch.crates-io]` entries, the exception and its
test when AT-SPI, AccessKit Unix, Secret Service and Automexia can all use zbus
6.9.0 or newer.
