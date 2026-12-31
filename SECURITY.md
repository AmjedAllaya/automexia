# Security policy

## Supported versions

The latest published release and the one before it are supported. A fix ships in
a new release; an older release is never patched in place. Use only packages whose
checksums, provenance, and platform signatures match the official release
metadata.

## Report a vulnerability

Do not open a public issue for a vulnerability or include credentials, real
host data, private infrastructure, terminal history, or exploit details in a
public artifact. Use the project's private security-reporting channel,
[GitHub's private vulnerability reporting form](https://github.com/AmjedAllaya/automexia/security/advisories/new),
and include a minimal redacted reproduction, affected version, platform, impact,
and safe contact information.

Targets for a confirmed report:

- an exploitable vulnerability, data loss, a failed start or a broken upgrade
  (severity 1): a fixed release within 24 hours of confirmation, on any day;
- a major feature broken on one platform with a workaround (severity 2): within
  72 hours, or in the next Sunday release.

## Security model

Automexia treats terminal output, control sequences, shell metadata,
configuration, paths, files, clipboard data, imported records, extension data,
and generated text as untrusted.

The application keeps one owner for each PTY, process tree, terminal state,
route, snapshot, persisted record, and UI surface. Optional behavior cannot
become a competing terminal/process owner.

## Process and PTY safety

Structured launches use a typed executable and exact argument array. They do not
use shell command concatenation, `sh -c`, `cmd /c`, PowerShell expression
evaluation, or implicit Enter.

Each session owns its child/PTY lifecycle, ordered input, resize, output,
cancellation, exit, descendant cleanup, and shutdown joining. A failed optional
feature cannot break the basic local shell path.

## Terminal-output safety

CSI, OSC, DCS, APC, hyperlinks, titles, clipboard requests, and image protocols
have explicit byte, dimension, nesting, cache, and lifetime limits. Malformed or
unsupported input fails safely.

Terminal output cannot launch a process, read arbitrary files, gain a
capability, or become terminal input without an explicit user action.

## Configuration and files

Configuration and persisted state are bounded, versioned, private where
required, validated before publication, and written with safe temporary-file,
flush, replacement, and recovery behavior. Invalid reload keeps
last-known-good state.

File features validate exact targets, links, identity replacement, type, size,
permissions, and stale generations. Errors and diagnostics are actionable but
redacted.

## Clipboard and insertion

Copy and paste are explicit and route-scoped. Paste never adds Enter. Overlays
own their input while open, so palette/search/dialog keys do not reach the PTY.

Terminal output never reads the clipboard: a request to read it gets an empty
reply. It can replace it with text (OSC 52) only after the user turns on
`program-clipboard-write`, which is off by default, and only from the active
pane of the focused window. Empty writes are ignored.
See [ADR 0118](docs/adr/0118-program-clipboard-writes.md).

No public insertion or alias path expands credentials, reads hidden history,
or executes text automatically.

## System OpenSSH boundary

When a user manually runs system OpenSSH, OpenSSH and the operating system own
configuration, credentials, agents, host-key policy, authentication, proxy
behavior, and networking. Automexia owns only the local terminal session.

The explicit `+ssh` wrapper uses that same system client. Bundled remote startup
code is selected by a known shell with bounded generated substitutions; it never
extends a managed broker's reviewed native launch binding. The pure SSH library
performs no I/O. Remote metadata remains untrusted and display-only. The VT
isolates local metadata, ignores remote OSC 7 directories and requires the local
lifetime guard's random preimage to restore the outer scope. Missing cleanup
leaves local discovery disabled. The preimage never enters SSH arguments or
environment. Shell capabilities and generation identifiers are advisory.

Explicit `--helper-upload` executes a caller-selected trusted helper on the
remote account for that session. Size/hash/protocol checks protect transfer
integrity, not publisher authenticity. It does not download or permanently
install software. Temporary copies can remain after interrupted setup or forced
termination; a cleanup warning is not a guarantee of remote retirement. The
helper's isolated passive scanner receives only bounded allowlisted public
selectors, never inherited credentials, and does not execute provider commands
or authentication plugins. Its results remain display-only and are rejected
when the scope or request revision changes.

Public inventory reads only explicitly selected bounded local files, exposes
public metadata, performs no passive network/login work, and preserves
last-known-good state after invalid, linked, replaced, or revoked input.

## Extension boundary

Public extension infrastructure is deny-by-default. Optional code receives only
exact, reviewed, bounded capabilities and data. It receives no ambient terminal
content, history, clipboard, environment, filesystem, network, credential,
process, or PTY authority.

Results are validated and bound to package/component identity, scope, route or
resource, generation, lifetime, and revocation. Disable and uninstall cancel and
join work, remove only exact owned state, preserve user files, and leave the core
terminal usable.

Automexia v0.4 does not claim public third-party extension download,
distribution, marketplace activation, or component execution.

## Secrets and privacy

Credentials belong in platform or external credential stores. Persist opaque
references instead of secret material where possible.

Never include real usernames, hostnames, home paths, environment values, account
or tenant identifiers, private IPs/domains, tokens, cookies, credentials,
private history, or identifying provider output in source, tests, fixtures,
snapshots, logs, documentation, screenshots, changes, commits, or reports.

Use fictional stable values such as `alice`, `devbox`,
`example.invalid`, documented test-network addresses, and runtime-created
temporary paths.

## Dependencies and supply chain

Dependencies require license, provenance, maintenance, advisory, unsafe-code,
authority, feature, platform, MSRV, build, binary-size, startup, resource,
offline, cancellation, cleanup, rollback, and replacement review.

Release artifacts bind exact source, lockfiles, dependencies, checksums, SBOM,
provenance, signatures, and platform verification. Never disable TLS,
signature, policy, or scanner controls to make a release pass.

## Assurance

Security-sensitive boundaries use table-driven negative tests, property tests,
fuzzing, deterministic concurrency models, forbidden-side-effect assertions,
resource/lifecycle repetition, checker mutation tests, and native platform
evidence.

A passing test proves only the exact campaign and environment. Missing native,
hardware, signing, account, assistive-technology, or long-duration evidence is
reported as external.

See [Architecture](docs/ARCHITECTURE.md), [Testing](docs/TESTING.md), and
[Release trust](docs/RELEASE-TRUST.md).

## Private planning

Unreleased advanced features, integrations, commercial products, and their
security designs are maintained in ignored private documentation. They must not
be copied into public issues, ADRs, fixtures, or examples before an explicit
publication review.
