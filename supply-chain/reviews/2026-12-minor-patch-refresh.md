# Dependency trust review: December minor and patch refresh

Dependabot's grouped update moves 69 locked packages to newer minor or patch
releases in the root lockfile and refreshes the lockfile of the fuzz harness.
No `Cargo.toml` requirement changes except the `wide` floor in the sugarloaf
renderer, which rises to 1.8.0. The root lockfile also gains four packages and
drops nine:

- Added: `bit-set` 0.11.1 and `bit-vec` 0.10.2, which are only needed by test
  and benchmark code, `borsh-derive` 1.8.1, and `core_detect` 1.0.0, which is
  also only needed by test code.
- Removed: `getrandom` 0.4.3, `ppv-lite86`, `r-efi` 6.0.0, `rand` 0.9.5,
  `rand_chacha`, `safe_arch`, `tinyvec_macros`, `wasip2` and `wit-bindgen`, all
  superseded or no longer required by the newer releases.

The Wasmtime, Cranelift and Pulley family, the exact-pinned crates and every
package already covered by the pinned Bytecode Alliance import are untouched.

## Evidence checked

Each new lockfile checksum matches the crates.io record, and none of the new
releases is yanked. No package changes its license. The table lists who
published each new release; "trusted publishing" means crates.io recorded the
release as published by the named repository's workflow, with no personal
account. The audit and policy steps of CI's dependency job, Cargo Audit and
Cargo Deny, pass on the new lockfile.

Three publishers differ from the previous release and could not be tied to a
crate owner by crates.io data alone:

- `fogti` published `async-task` 4.8.0 and `futures-lite` 2.7.0. Both crates
  are owned by the `smol-rs` administrators team and one individual, so a team
  member can publish, but crates.io does not list team members.
- `rexmas` published `proptest` 1.12.0 through the `proptest-rs` publishing
  team. The same publisher released 1.8.0 to 1.10.0.

Earlier releases of these crates were also published by individual team
members, and the upstream changelog for `async-task` 4.8.0 describes ordinary
fixes. This review did not confirm team membership and did not read the
published sources line by line.

| Package | License | Published by | Check |
| --- | --- | --- | --- |
| `ahash` 0.8.17 | MIT OR Apache-2.0 | `tkaitchuck` | ok |
| `async-task` 4.8.0 | Apache-2.0 OR MIT | `fogti` | publisher was notgull; fogti is NOT a listed owner |
| `bit-set` 0.11.1 | Apache-2.0 OR MIT | `pczarn` | ok |
| `bit-vec` 0.10.2 | Apache-2.0 OR MIT | `pczarn` | ok |
| `bitflags` 2.13.2 | MIT OR Apache-2.0 | `KodrAus` | ok |
| `blake3` 1.8.9 | CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception | `oconnor663` | ok |
| `borsh-derive` 1.8.1 | Apache-2.0 | `nearprotocol-ci` | ok |
| `clap` 4.6.10 | MIT OR Apache-2.0 | `epage` | ok |
| `clap_builder` 4.6.10 | MIT OR Apache-2.0 | `epage` | ok |
| `clap_derive` 4.6.9 | MIT OR Apache-2.0 | `epage` | ok |
| `configparser` 3.3.1 | MIT OR LGPL-3.0-or-later | `trusted publishing from QEDK/configparser-rs` | publisher was QEDK; trusted publishing from QEDK/configparser-rs is NOT a listed owner |
| `constant_time_eq` 0.6.2 | CC0-1.0 OR MIT-0 OR Apache-2.0 | `cesarb` | ok |
| `core_detect` 1.0.0 | MIT/Apache-2.0 | `thomcc` | ok |
| `cpal` 0.18.2 | Apache-2.0 | `rustaudio-publish-bot` | ok |
| `fontconfig-parser` 0.5.9 | MIT | `Riey` | ok |
| `futures` 0.3.34 | MIT OR Apache-2.0 | `taiki-e` | ok |
| `futures-channel` 0.3.34 | MIT OR Apache-2.0 | `taiki-e` | ok |
| `futures-core` 0.3.34 | MIT OR Apache-2.0 | `taiki-e` | ok |
| `futures-executor` 0.3.34 | MIT OR Apache-2.0 | `taiki-e` | ok |
| `futures-io` 0.3.34 | MIT OR Apache-2.0 | `taiki-e` | ok |
| `futures-lite` 2.7.0 | Apache-2.0 OR MIT | `fogti` | publisher was notgull; fogti is NOT a listed owner |
| `futures-macro` 0.3.34 | MIT OR Apache-2.0 | `taiki-e` | ok |
| `futures-sink` 0.3.34 | MIT OR Apache-2.0 | `taiki-e` | ok |
| `futures-task` 0.3.34 | MIT OR Apache-2.0 | `taiki-e` | ok |
| `futures-util` 0.3.34 | MIT OR Apache-2.0 | `taiki-e` | ok |
| `getrandom` 0.4.4 | MIT OR Apache-2.0 | `trusted publishing from rust-random/getrandom` | publisher was josephlr; trusted publishing from rust-random/getrandom is NOT a listed owner |
| `hashbrown` 0.17.2 | MIT OR Apache-2.0 | `trusted publishing from rust-lang/hashbrown` | publisher was rust-lang-owner; trusted publishing from rust-lang/hashbrown is NOT a listed owner |
| `hybrid-array` 0.4.16 | MIT OR Apache-2.0 | `trusted publishing from RustCrypto/hybrid-array` | ok |
| `insta` 1.49.0 | Apache-2.0 | `mitsuhiko` | ok |
| `libc` 0.2.192 | MIT OR Apache-2.0 | `trusted publishing from rust-lang/libc` | publisher was rust-lang-owner; trusted publishing from rust-lang/libc is NOT a listed owner |
| `librashader` 0.12.1 | MPL-2.0 OR GPL-3.0-only | `chyyran` | ok |
| `librashader-cache` 0.12.1 | MPL-2.0 OR GPL-3.0-only | `chyyran` | ok |
| `librashader-common` 0.12.1 | MPL-2.0 OR GPL-3.0-only | `chyyran` | ok |
| `librashader-pack` 0.12.1 | MPL-2.0 OR GPL-3.0-only | `chyyran` | ok |
| `librashader-preprocess` 0.12.1 | MPL-2.0 OR GPL-3.0-only | `chyyran` | ok |
| `librashader-presets` 0.12.1 | MPL-2.0 OR GPL-3.0-only | `chyyran` | ok |
| `librashader-reflect` 0.12.1 | MPL-2.0 OR GPL-3.0-only | `chyyran` | ok |
| `librashader-runtime` 0.12.1 | MPL-2.0 OR GPL-3.0-only | `chyyran` | ok |
| `librashader-runtime-wgpu` 0.12.1 | MPL-2.0 OR GPL-3.0-only | `chyyran` | ok |
| `loom` 0.7.3 | MIT | `Darksonn` | ok |
| `memchr` 2.8.4 | Unlicense OR MIT | `BurntSushi` | ok |
| `memmap2` 0.9.12 | MIT OR Apache-2.0 | `de-vri-es` | ok |
| `orbclient` 0.4.6 | MIT | `jackpot51` | ok |
| `pin-project` 1.2.0 | Apache-2.0 OR MIT | `trusted publishing from taiki-e/pin-project` | ok |
| `pin-project-internal` 1.2.0 | Apache-2.0 OR MIT | `trusted publishing from taiki-e/pin-project` | ok |
| `proptest` 1.12.0 | MIT OR Apache-2.0 | `rexmas` | publisher was tzemanovic; rexmas is NOT a listed owner |
| `r-efi` 7.2.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | `dvdhrm` | ok |
| `rand_xorshift` 0.5.0 | MIT OR Apache-2.0 | `dhardy` | ok |
| `regex` 1.13.2 | MIT OR Apache-2.0 | `BurntSushi` | ok |
| `regex-automata` 0.4.19 | MIT OR Apache-2.0 | `BurntSushi` | ok |
| `regex-syntax` 0.8.12 | MIT OR Apache-2.0 | `BurntSushi` | ok |
| `roxmltree` 0.21.3 | MIT OR Apache-2.0 | `adamreichold` | publisher was RazrFalcon; adamreichold is a listed owner |
| `rustc-hash` 2.1.5 | Apache-2.0 OR MIT | `trusted publishing from rust-lang/rustc-hash` | publisher was Noratrieb; trusted publishing from rust-lang/rustc-hash is NOT a listed owner |
| `sha2` 0.11.3 | MIT OR Apache-2.0 | `trusted publishing from RustCrypto/hashes` | ok |
| `signal-hook` 0.4.6 | MIT OR Apache-2.0 | `vorner` | ok |
| `smallvec` 1.16.7 | MIT OR Apache-2.0 | `trusted publishing from smallvec/smallvec` | publisher was emilio; trusted publishing from smallvec/smallvec is NOT a listed owner |
| `smol_str` 0.3.7 | MIT OR Apache-2.0 | `trusted publishing from rust-lang/rust-analyzer` | publisher was ChayimFriedman2; trusted publishing from rust-lang/rust-analyzer is NOT a listed owner |
| `swash` 0.2.11 | Apache-2.0 OR MIT | `nicoburns` | ok |
| `syn` 3.0.10 | MIT OR Apache-2.0 | `dtolnay` | ok |
| `thiserror` 2.0.21 | MIT OR Apache-2.0 | `dtolnay` | ok |
| `thiserror-impl` 2.0.21 | MIT OR Apache-2.0 | `dtolnay` | ok |
| `tinyvec` 1.13.3 | Zlib OR Apache-2.0 OR MIT | `Lokathor` | ok |
| `toml` 1.1.6+spec-1.1.0 | MIT OR Apache-2.0 | `epage` | ok |
| `tracing` 0.1.45 | MIT | `hds` | ok |
| `tracing-attributes` 0.1.32 | MIT | `hds` | ok |
| `tracing-subscriber` 0.3.24 | MIT | `hds` | ok |
| `twox-hash` 2.1.5 | MIT | `shepmaster` | ok |
| `ucd-trie` 0.1.8 | MIT OR Apache-2.0 | `BurntSushi` | ok |
| `wayland-backend` 0.3.17 | MIT | `ids1024` | ok |
| `wide` 1.8.0 | Zlib OR Apache-2.0 OR MIT | `Lokathor` | ok |
| `yazi` 0.2.2 | Apache-2.0 OR MIT | `dfrg` | ok |
| `yeslogic-fontconfig-sys` 6.0.2 | MIT | `wezm` | ok |
| `zeroize` 1.9.2 | Apache-2.0 OR MIT | `trusted publishing from RustCrypto/utils` | ok |

## Trust decision

Every changed package follows the existing baseline: its version-specific
compatibility exemption moves to the new version, exemptions for the nine
removed packages are deleted, and the four added packages receive exemptions at
the lowest criterion their dependents need, `safe-to-run` for the three that
only tests and benchmarks reach and `safe-to-deploy` for `borsh-derive`. No
import, criterion or broad trust is added, and this is not an independent
audit of any of the new releases.

## Code change

`wide` 1.8.0 deprecates its `new` lane constructors in favour of `from_array`,
which Clippy rejects under `-D warnings`. The sugarloaf CPU renderer's four
call sites now use `from_array`, and two new tests compare the 256-bit,
128-bit and scalar-tail fill paths and the per-lane glyph blend with the
scalar reference, so a swapped or dropped lane fails.

## Verification

CI's dependency job runs Cargo Audit, Cargo Deny and locked Cargo Vet against
the exact lockfiles. The Rust job builds, lints and tests the updated graph,
and the Windows and macOS compile checks and the native UI and visual jobs run
against it.
