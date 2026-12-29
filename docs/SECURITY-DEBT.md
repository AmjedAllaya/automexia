# Dependency security debt

`cargo deny check` remains mandatory. Exceptions are allowed only for
unmaintained advisories with no safe compatible upgrade, must include a reason
in `deny.toml`, and must be reassessed on every stable patch.

| Advisory | Current path | v0.4 decision | Removal condition |
|---|---|---|---|
| RUSTSEC-2025-0141 | `librashader-cache` -> `bincode` | Temporary exception; this is an unmaintained notice, not a reported vulnerability. | Upgrade or replace the renderer filter cache in v0.5. |
| RUSTSEC-2024-0436 | `baremetal` -> `paste` | Temporary exception; `baremetal` 0.33 is the latest release. | Adopt an upstream `baremetal` release using `pastey`, or replace the backend. |
| RUSTSEC-2026-0249 | `glslang` -> `smartstring` | Temporary exception; `glslang` 0.8.1 is the latest release. | Update the `glslang`/`librashader` chain or remove that shader path. |
| RUSTSEC-2026-0192 | direct and window-stack `ttf-parser` | Temporary exception; a `skrifa` migration changes renderer behavior and needs visual regressions. | Complete the audited font-parser migration in v0.5. |

The yanked `wide` 1.6.0 dependency was removed from the v0.4 lockfile by
updating to compatible `wide` 1.6.1. Vulnerability, unsoundness, and yanked
advisories have no standing exception policy.

A yank or a new advisory can appear without any change here. The daily
[dependency watch](CI-ASSURANCE.md#dependency-watch) runs the same RustSec audit
on `main` and opens one tracking issue, so it is fixed before it blocks pull
requests.

## Advisories fixed in a local copy

Cargo Audit matches a crate by name and version, so it still reports an advisory
that a copy in this repository has fixed. Such an ID is listed in
`.cargo/audit.toml` only. It is not an accepted vulnerability:
`tools/ci/test_rustsec_exceptions.py` allows it only while every lockfile
resolves the crate to the local copy.

| Advisory | Local copy | Removal condition |
|---|---|---|
| RUSTSEC-2026-0724 | `third-party/zbus` (zbus 5.18.0 with the upstream fix backported; see its `UPSTREAM.md`) | AT-SPI, AccessKit Unix, Secret Service and Automexia can all use zbus 6.9.0 or newer. |

## Runtime hardening debt

| Risk | Current protection | Required closure |
|---|---|---|
| Oversized or unterminated OSC/APC/DCS/XTGETTCAP input | Closed locally: reviewed 1 MiB OSC, 96 KiB APC, and 4 KiB XTGETTCAP caps; discard-through-terminator recovery; non-dispatching CAN/SUB cancellation; payload-free exponential diagnostic rate limiting; exact-boundary/repeated-attack tests; and a dedicated nightly fuzz target. Sixel remains streaming and dimension-bounded; synchronized updates retain their existing 2 MiB hard cap. | Retain hosted fuzz corpora, sanitizer runs, and normal-path benchmark evidence before stable release. A local, SSH, container, WSL, or multiplexer process remains an untrusted PTY producer. |
| A terminal reply that repeats text a program chose, which a shell then reads as typed input | Closed locally: a reply carries only numbers, fixed words and settings the terminal owns. An unknown XTGETTCAP capability is refused without its name, and title and clipboard queries get no answer. `rio-vt` `reply_echo_tests` puts a marker into titles, OSC, DCS, APC, PM, SOS and the image and glyph protocols, and fails if any reply repeats it. | Extend those tests with every new query or reply. |
| Configuration, theme, and legacy migration input | Closed locally: normal loads and migration use bounded UTF-8 readers without panic-prone file reads. Config files are capped at 4 MiB and themes at 1 MiB each. Migration rejects symlinked/non-regular config, caps theme recursion to depth 8, 256 files, 2,048 entries, and 16 MiB aggregate, and caps imported extension activation state to 256 directories, 1,024 entries, 64 KiB per marker, and 1 MiB aggregate. Atomic writes plus interrupted/repeated/oversized/invalid-UTF-8/deep-tree tests keep partial storage bounded. | Retain native Linux/macOS execution of the Unix symlink regression and the recurring config-migration fuzz target. Review the limits when the public config or theme schema gains a legitimate larger payload. |
| Local and protocol image decoding | Closed locally at the source boundary: image-looking path discovery is IO-free; stable hover or explicit click/action submits only local work; URLs/UNC/symlinks/non-files are rejected; file/dimension/pixel/allocation limits gate full decode; changing files are rejected; per-window generations coalesce; and only a 16-entry/32 MiB cache retains shared pixels. Every enabled raster codec, transparency, malformed/mutated input, cache replacement, file-handle release, and no-sidecar behavior have deterministic regressions. Repeated native WGPU/CPU open/dismiss cycles require exact active resource counts/bytes and zero route pixels, overlay, texture, queued work, or pending completion after dismissal, with process-growth ceilings and backend pixel-distribution comparison. The pure decoder/tokenizer fuzz target passed 544,609 explicit-nightly/ASan executions through the supported Windows-to-WSL route; current local builds use disposable storage and RSS/input-time caps. iTerm2 validates base64/declared size and bounded decode dimensions/allocation; Kitty/Sixel keep existing limits and the shared graphics quota. | Retain recurring hosted malformed/compressed-image fuzz and sanitizer evidence, extended soak, and controlled Linux/macOS GPU/memory/visual runs before stable release. Third-party image clients and multiplexers remain compatibility inputs, not trusted producers; finite tests cannot prove every decoder input or driver. |
| Hosted assurance not yet observed | Local dependency policy, architecture, identity, provenance, focused security regressions, and feature-gated test surfaces pass. | Require observed hosted static analysis, fuzz, sanitizers, Miri, cross-platform jobs, signed artifacts, SBOMs, checksums, and signed repository-owned release-manifest evidence before stable release. Verify any GitHub artifact-attestation claim against the exact published artifact; public repository visibility is not execution evidence. |

The control-string source blocker was closed locally on 2026-08-14; hosted fuzz,
sanitizer, and native-host evidence remain release-assurance gates rather than
accepted advisory debt. Its implementation and acceptance gate are defined
in the [stabilization roadmap](STABILIZATION-ROADMAP.md#priorities).

## Duplicate dependency baseline

The v0.4 renderer, windowing, font, PTY, and operating-system backends contain
some incompatible transitive dependency generations. Cargo cannot merge these
entries because their dependants request non-overlapping semantic-version
ranges. They are compatibility and binary-size debt, not test failures or
security advisories.

`deny.toml` records every reviewed older version with an exact version and a
reason. The general `multiple-versions` policy is `deny`, so a pull request that
introduces any duplicate outside that baseline fails `cargo ready` and CI.
Removing a dependency from the graph also requires removing its stale baseline
entry. This makes the list an auditable ceiling rather than a blanket
suppression. Reassess and reduce the baseline during renderer/platform upgrades
and on every stable release.
