# December 2026 security dependency refresh

CI's RustSec audit reports 18 vulnerabilities and one yanked release. Wasmtime 48.0.9
has fourteen advisories, all fixed in 48.0.11 on the existing 48 line.
`serde_json` 1.0.151 has three advisories, fixed in 1.0.157.
`curve25519-dalek` 5.0.0 has an AVX-512 scalar multiplication bug, fixed in
5.1.0. `pin-project-lite` 0.2.17 is yanked; 0.2.18 is yanked too, so the graph
moves to 0.2.19. The workspace floors rise to Wasmtime 48.0.11 and
`serde_json` 1.0.157, so a regenerated lockfile cannot select the vulnerable
releases again. The D7/CP6 ecosystem contract rejects older Wasmtime floors.
Both `Cargo.lock` and `fuzz/Cargo.lock` change; the fuzz graph has no Wasmtime.
[Wasmtime 48.0.11](https://github.com/bytecodealliance/wasmtime/releases/tag/v48.0.11)
[serde_json advisory](https://rustsec.org/advisories/RUSTSEC-2026-0650.html)
[curve25519-dalek advisory](https://rustsec.org/advisories/RUSTSEC-2026-0620.html)

No package is added or removed, and no locked package changes its dependency
list. The same 27 Wasmtime, Cranelift and Pulley packages move together:
48.0.9 to 48.0.11, and 0.135.9 to 0.135.11. The eight wasm-tools packages and
the component-host features stay unchanged.

## Evidence checked

Each new lockfile checksum matches the crates.io record. Every changed package
keeps its license and minimum Rust version:
- Wasmtime family: `Apache-2.0 WITH LLVM-exception`, Rust 1.95.0.
- `serde_json`: Rust 1.71.
- `curve25519-dalek`: `BSD-3-Clause`, Rust 1.85.0.
- `pin-project-lite`: Rust 1.37.

Crates.io records `bytecodealliance/wasmtime` as the trusted publisher for all
27 Wasmtime-family releases, published December 4. `serde_json` and
`curve25519-dalek` come from their existing maintainers. `pin-project-lite`
uses trusted publishing from its upstream repository.

Cargo Vet keeps the pinned Bytecode Alliance import, whose wildcard records
remain valid through January 8, 2027. Only the 27 existing publisher records
move, to the exact new versions and publication date. The three existing
compatibility exemptions follow only the exact new releases. No new
exemption, criterion or import is added.

This refresh did not compare the published sources line by line. Trust
follows the existing publisher import and exemption baseline described in the
[supply-chain notes](../README.md). Automexia keeps its disabled public
component-execution gate, so exploit reachability of the Wasmtime advisories
in this configuration was not established.

## Verification

CI's dependency job runs Cargo Audit, Cargo Deny and locked Cargo Vet against
the exact lockfiles. The Rust job builds and tests the updated graph on Linux.
Native Windows and macOS execution of the component host is not covered here.
