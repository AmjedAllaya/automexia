# ADR 0114: One-click in-app updates

Status: Accepted (2026-12-21). This record fixes the shape and the trust model of
in-app updates. Nothing it describes exists yet. Each mechanism is delivered in
its own pull request, and [the updates guide](../UPDATES.md) states which of them
exist. The attacker model is in the [updates threat model](../UPDATES-THREAT-MODEL.md).

## Context

A person who wants a newer build today opens the releases page, picks one of
eleven packages, downloads it, and installs it over the old one by hand. The
release pipeline is strong: every release is created once, is immutable, and
carries signed checksums and a manifest
([ADR 0016](0016-final-artifact-release-trust.md),
[ADR 0037](0037-public-binary-release-distribution.md),
[ADR 0113](0113-weekly-release-train.md)). The product has no way to learn that a
release exists, to explain what changed, or to apply it. A weekly train makes the
gap larger, because a new alpha appears every week.

Facts that shape the design, all verified against the repository:

- The terminal process contains no HTTP or TLS code, and the lockfile has no HTTP
  client, TLS stack or async runtime. Updates are the first network feature.
- Every release so far is a GitHub prerelease, so the "latest release" endpoint
  skips them. The release list is the only complete source.
- GitHub immutable releases lock assets and the tag, not the release text. Notes
  shown in the product must therefore come from a signed file, not from the
  release body.
- Windows is a per-machine MSI, macOS is a disk image holding an unsigned,
  ad-hoc-signed bundle, and Linux is a DEB, an RPM or a tarball placed under
  `/usr`. There is no package repository. Windows and macOS builds are not signed
  by the operating system's trust chain, so the operating system cannot be the
  trust anchor for an update.
- Several code paths locate a helper through `std::env::current_exe()` at the
  moment of use. A file replaced under a running process changes what those paths
  find.
- Preferences are versioned files that an older build refuses to read, and each
  write keeps a `.previous` snapshot. This is what makes a rollback safe.

## Decision

1. **A check the person controls, an install that is always a click.** The first
   run asks once whether to check for updates automatically, with "check
   automatically" preselected. A check only reads release data. Installing
   always needs a click, and no setting installs a new version silently. A
   separate option may download in the background, never install.
2. **A pure library and an isolated helper.** The rules live in a pure
   `automexia-update` library with no I/O: version and channel ordering, strict
   parsing of the signed checksums and manifest, signature verification, and the
   update state machine. All network access, downloading, verification and
   staging happen in a separate `automexia-update-helper` executable that the
   terminal process starts with exact arguments and reads results from. The
   terminal process never opens a socket for updates, so a network or TLS fault
   cannot touch input, rendering or the PTY, and the new network code is
   reviewable as one boundary.
3. **Trust Automexia's own signing key, and verify twice.** The client embeds a
   pinned set of release public keys, each with a validity window and a
   revocation flag, so a key can be rotated without shipping a trap. It verifies
   the minisign signature over `SHA256SUMS`, then the size and SHA-256 of every
   file it uses, then the manifest against both. The step that applies an update
   verifies again from the staged bytes. The existing release key is reused. A
   corrupted, truncated, downgraded or unsigned release is never offered. A
   release signed by a key the build does not accept is passed over for an
   earlier one it can verify, so a copy that missed a key change still reaches
   the release that pins the successor.
4. **Signed release metadata.** Each release gains a signed `update-info.json`
   (what changed in plain text, minimum operating system and prior version,
   urgency) that is listed in `SHA256SUMS`, so the existing signature covers it.
   Each package gains an `install-receipt.json` that says which kind of install
   it is, so an update never guesses. The first is specified in the
   release-metadata pull request and the second with the first apply step; both
   are versioned from the start.
5. **Discovery that is polite and bounded.** The check lists releases from the
   GitHub API without credentials, uses conditional requests, and falls back to
   the public Atom feed when rate limited. The first check runs a minute after
   the window is ready plus a random delay, then once a day, with backoff from
   one hour to one day after failures. It runs as a topic of the existing
   scheduler. The only identifying data sent is a `User-Agent` of
   `Automexia/<version> (<os>; <arch>)`. No telemetry is added
   ([ADR 0113](0113-weekly-release-train.md) already rules it out).
6. **Apply with the platform's own installer, one confirmation at most.**
   - Windows MSI: a copy of the helper in a private folder verifies the package
     again, holds it open so that it cannot be changed, and runs `msiexec`,
     which asks for elevation itself. The person sees one UAC prompt. There is
     no one-step rollback, because the installer refuses older versions.
   - Windows ZIP, Linux tarball: the helper replaces the files the archive
     ships, one by one behind a journal, and keeps the replaced ones inside the
     installation. Swapping the whole folder was rejected: a portable folder can
     hold a person's own files. Running programs can be moved aside on every
     supported system, so no copy of the helper is needed here.
   - macOS: the helper mounts the image read-only, copies the bundle with
     `ditto` into a hidden folder beside the installed one, and swaps them,
     keeping the old one. A running program can be moved, so no copy of the
     helper is needed and nothing asks for elevation.
   - Linux DEB and RPM: `pkexec` runs the helper with administrator rights,
     which copies the package into a folder only an administrator can change,
     verifies everything from scratch and installs that copy with `apt-get`,
     `dpkg` or `rpm`. Where nothing can ask, the person gets the `sudo` command.
     PackageKit was dropped: it would read the package from a folder the
     person's own account can change after it was verified, and it treats an
     unsigned package as untrusted. Signed APT and RPM repositories are a later,
     separate decision.
   A finisher runs from a copy outside the install folder, never from the files
   it replaces, and never needs the terminal process to keep running.
7. **Never trap the person.** Before replacing anything, the finisher keeps the
   old build. After the update it starts the new build with `--version` as a
   smoke test, records a probation marker, and `amx update rollback` restores the
   previous build. A failed smoke test rolls back on its own and says why.
8. **Open terminals are the person's, not ours.** The update is staged while the
   app runs. The person chooses "restart now" or "later". A restart ends running
   shell sessions and restores only the layout
   ([ADR 0090](0090-topology-only-workspace-recovery.md)), and the prompt says so before
   the person agrees.
9. **Release notes in the product.** After an update, "What's new" shows the
   signed notes for every version that was skipped. Notes shown before an
   update come from the same signed file.
10. **Channels follow the release train.** Alpha is the only channel until a
    stable release exists. The ordering rules are the ones in
    `tools/ci/release_identity.py` and are shared as test vectors, so the
    library and the release tooling cannot disagree about which version is newer.
11. **Network code arrives with a review.** The HTTP client is a Rust TLS client
    that uses the operating system's trust store and discovers the system proxy.
    It lives only in the helper. The dependency enters through the supply-chain
    process in `supply-chain/` and `deny.toml` before it merges, and the helper's
    permissions are written down.

## Alternatives and why they were rejected

- **`cargo-packager-updater`.** The packaging tool already in use publishes an
  updater. Its documentation shows a JSON manifest per platform with one
  signature file per artifact, support for NSIS, WiX, app bundles and AppImage,
  no DEB or RPM, no rollback, and `reqwest` inside the application process. It
  would add a second signing format beside `SHA256SUMS` and give no Linux
  package path, so it fits this product worse than a verifier built on the
  checksums that already exist. Revisit if its scope grows to cover those gaps.
- **Updating inside the terminal process.** A library in the main binary is
  simpler to start, and it puts TLS, parsing and file replacement next to the
  input and render paths, and a running binary cannot replace itself on Windows.
  The helper costs one more executable and removes both problems.
- **A background service that updates silently.** It removes the click and the
  prompt, and it adds a privileged long-running process, a larger attack surface
  and a state that is hard to switch off. No silent install is offered
  ([decision 1](#decision)).
- **A per-user Windows package to avoid the prompt.** It is the better long-term
  shape for updates, and it is a change of installation model with its own
  migration for existing machines. It is a separate project; this record accepts
  one UAC prompt now.
- **Relying on the operating system's signature check.** The Windows and macOS
  builds are not signed by a trusted authority yet, so there is nothing to rely
  on. The pinned key set fills that role and keeps working after signing arrives.
- **Release notes read from the GitHub release body.** The body can be edited
  after publication, so it is not covered by the signature.

## Contract and boundaries

- **One owner per concern.** The library owns rules, the helper owns network and
  staging, the finisher owns replacement, and the terminal process owns only the
  display and the scheduler topic. Nothing else touches the install folder.
- **Hot paths stay clean.** No update work runs on input, PTY, resize, renderer
  or startup. The check is a scheduled, cancellable, generation-aware topic. The
  first check never delays the first window.
- **Hostile input.** Every byte from the network and from a staged file is
  untrusted. Sizes, counts, redirects, time, retries, disk use and child
  processes are bounded, and processes are started with typed paths and exact
  arguments, never through a shell string. The helper writes with the private
  file adapter that already refuses links and uses atomic replacement.
- **No downgrade, no sidegrade.** An update must be strictly newer by the shared
  ordering and must come from a release of this repository. The finisher
  refuses anything else, including a validly signed older release.
- **Degrade, never break.** Offline, rate limited, a missing PackageKit, no
  polkit agent, a read-only install folder or a blocked helper each end in a
  clear message and a manual path (the release page and the copyable command).
  Machines without WSL, systemd, Docker or any optional tool behave the same.
- **Compatibility is versioned.** The helper protocol, `update-info.json` and
  `install-receipt.json` each carry a schema version. An unknown newer schema is
  reported as "update manually", never guessed.
- **First update.** The first release that contains the updater must be
  installed by hand, because earlier builds cannot update themselves. The
  documentation says so plainly.

## Consequences

People see what is new and move to it in one click and at most one system
prompt. The product gains a fifth executable, its first network code and one
dependency family to maintain, and the release pipeline gains two signed
metadata files. The updater is the most privileged feature in the product, so it
is built last in the order that lets each layer be tested alone: rules, helper
without applying, applying with rollback, then the interface and the schedule.
Every step is merged switched off until the whole path has passed on every
platform's native runner.

## Off-switch and rollback

The first-run choice and a setting turn automatic checks off, and a policy file
for managed machines is a planned addition. With checks off, no network request
for updates is ever made, and a person can still run `amx update check` on
purpose. Removing the helper leaves the product working and the rest of the
interface hidden. Each mechanism is delivered switched off and its pull request
is reverted on its own to withdraw it. Nothing runs differently because of this
record: revert its pull request to withdraw the decision.
