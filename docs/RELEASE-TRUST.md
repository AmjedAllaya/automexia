# Release trust and antivirus compatibility

This guide defines Automexia's release verification contracts and how
maintainers respond to antivirus false positives. It does not
promise that every security product will accept every new build immediately:
antivirus reputation and classification are controlled by independent vendors
and can change after publication. Stable multi-platform signing, notarization,
reproducibility and malware-scan requirements are distinct from the signed Linux
Early Access channel. A passing Linux publication does not prove Windows or
macOS operating-system trust, native accessibility, or stable-release readiness.

## Trust boundary

Official artifacts come from one of two guarded workflows: the protected-tag
stable workflow or the owner-authorized, merged-PR Linux Early Access workflow.
Their package inventories and required evidence are separate; neither can
substitute for the other. See [Releasing](../RELEASING.md).
Local `cargo build`, `cargo dev`, and `cargo automexia` outputs are developer
builds: they are intentionally unsigned, frequently change hash, and should not
be redistributed. Cargo and Rust toolchain binaries come from the user's Rust
installation; Automexia neither modifies nor signs them.

Never work around a detection by disabling antivirus, adding a repository-wide
exclusion, weakening SmartScreen/Gatekeeper, or distributing an unsigned copy.
Those actions hide genuine compromise as effectively as they hide a false
positive. First verify the toolchain source, update security intelligence, and
capture the exact product, version, path, SHA-256 digest, signature state, and
detection name.

## Release artifact contract

This section specifies the stable multi-platform lane, not Linux Early Access.

`tests/assurance/release-trust-policy-v1.json` is the machine-enforced manifest.
The flat publication directory must contain exactly eleven versioned packages:

- Windows x86_64 and ARM64 signed MSI and portable ZIP packages;
- one signed, notarized, and stapled universal macOS DMG;
- Linux x86_64 and ARM64 DEB, RPM, and tar.gz packages.

Each Windows ZIP has an exact allowlist: `automexia.exe`, `amx.exe`,
`automexia-suggestion-helper.exe`, `automexia-ssh-helper.exe`, `automexia-update-helper.exe`, the
application-architecture `conpty.dll`,
`x64/OpenConsole.exe`, `arm64/OpenConsole.exe`, the four reviewed
documents, and the complete `shell-integration/` resource tree. Nested paths,
entry count, expanded size, compression ratio, and traversal are bounded.
Portable staging is reset before every package run and the resource copy rejects
symlinks/reparse points, more than 128 files, or more than 32 MiB. The embedded
product version of each Automexia executable must equal the release tag.
Microsoft runtime files retain their vendor version and original signature; the
pinned recipe in `packaging/windows/conpty-runtime.json` owns their hashes.

Windows MSVC application builds link the C/C++ runtime statically. Before
creating either MSI or ZIP, packaging checks all four applications and all
three vendor PE files with Microsoft's DUMPBIN. Missing inspection tools,
incomplete output, or external Visual C++ runtime imports block packaging,
including when `AUTOMEXIA_PACKAGE_SKIP_BUILD` is set. This check does not
replace installation and launch on a clean customer OS. The published
`0.0.2-alpha` predates this gate; see [the workaround](TROUBLESHOOTING.md#windows-reports-a-missing-c-runtime-dll).

Raw executables, app directories, symbol files, signing material, build logs,
and unsigned staging artifacts are forbidden. Every expected architecture must
be present, files must be regular non-symlinks, and package sizes are bounded.
The final release additionally contains only the policy-approved metadata:
`SHA256SUMS`, SPDX and CycloneDX SBOMs, a package manifest, a hashing benchmark,
and redacted Windows trust evidence.

`tools/ci/release_trust.py` validates this allowlist before and after metadata
generation. It streams package hashes in bounded memory, writes the manifest
atomically, and verifies that `SHA256SUMS` names every final asset exactly once.
Controlled Windows evidence is accepted only when its release version, exact
publisher, artifact count, signature count, and every scanned package name, size, and SHA-256 match those
final packages; unknown evidence fields and out-of-contract timeouts are rejected.
Windows trust evidence uses schema 5: ten Automexia runtime/package signatures
(two MSI files and all four product executables from each ZIP), sixteen embedded
PowerShell signatures, and twenty separate Microsoft vendor signatures: six
ConPTY signatures and fourteen PSReadLine signatures across both architectures.
Both pinned package identities and SHA-256 values are recorded separately. Schema 1–4
evidence omit required runtime checks and are rejected.
Regenerate evidence by running the controlled gate against the final packages;
changing a schema number or reusing an earlier scan is not a migration.
SBOM input contains the final package directory plus the exact `Cargo.lock`
used by the tagged build, not unsigned build outputs. Validation requires
complete SPDX/CycloneDX metadata, at least ten components, Cargo PURLs, the
exact `automexia-terminal` version, and agreement between both formats;
header-only/empty documents fail. Windows releases also require the pinned
Microsoft.Windows.Console.ConPTY NuGet PURL, version, MIT license and package
SHA-256 in both formats. The offline enrichment step adds this binary dependency
from the shared recipe; conflicting scanner entries fail for review. The release manifest, checksums, signed
package evidence, and SBOMs bind the final packages to the reviewed release
process. GitHub provenance/SBOM attestations require separate workflow evidence;
the public source repository's visibility does not prove that a particular
release produced or verified them.

Publication is create-once. The publish job calls GitHub's immutable-releases
endpoint and fails unless the repository has immutable releases enabled. It
refuses any pre-existing release for the tag and never uses `--clobber`.
Assets are uploaded to a new draft and become immutable when the draft is
published.

## Windows signing and malware scan

The preferred backend is Microsoft Artifact Signing with GitHub OIDC; the PFX
backend is a compatibility fallback for an existing publicly trusted
Authenticode certificate. Configure repository variables:

```text
AUTOMEXIA_WINDOWS_SIGNING_BACKEND=azure-artifact-signing
AUTOMEXIA_WINDOWS_PUBLISHER_SUBJECT=<exact certificate subject>
AZURE_ARTIFACT_SIGNING_ENDPOINT=<regional endpoint>
AZURE_ARTIFACT_SIGNING_ACCOUNT=<account name>
AZURE_ARTIFACT_SIGNING_PROFILE=<certificate profile>
```

Configure OIDC secrets `AZURE_CLIENT_ID`, `AZURE_TENANT_ID`, and
`AZURE_SUBSCRIPTION_ID`. For the fallback set the backend to `pfx` and configure
`AUTOMEXIA_WINDOWS_CERTIFICATE` plus
`AUTOMEXIA_WINDOWS_CERTIFICATE_PASSWORD`. Signing material is decoded only
below the runner temporary directory and removed by an unconditional cleanup
step.

The Linux preflight receives only `configured`/empty presence flags for signing
secrets, never certificate or account secret values. Actual credentials are
scoped to their protected native signing job.

The workflow copies the four reviewed runtime executables into an isolated flat
signing directory and signs each before packaging. It then Authenticode-signs and
timestamps every distributed `.ps1` and `.ps1xml` resource before MSI/ZIP
creation, and signs every MSI using an RFC 3161 timestamp. Azure Artifact
Signing and PFX fallback paths both cover all Automexia executables and scripts.
The three Microsoft files are added only in credential-free packaging, after
product signing. They must never enter the Automexia signing input directory.
Offline hash/architecture checks and native Authenticode chain, Microsoft
publisher, timestamp and code-signing EKU checks verify them without execution.
Both portable extraction and installed-package checks reuse the same verifier.
The Defender gate scans the extracted vendor files as well as the final packages. Validation requires a
trusted Authenticode chain, the exact configured publisher, a trusted
timestamp, and the code-signing EKU.
Portable ZIPs are treated as hostile input during validation: traversal,
absolute paths, alternate streams, excessive expansion, and unexpected
contents are rejected. The controlled gate also extracts both final ZIPs and
requires exactly eight valid publisher/timestamp signatures in each embedded
PowerShell resource tree; the resulting count is bound into the redacted
release evidence.
The persistent suggestion helper is checked through version metadata and its
signature; it is never launched with `--version`, which its bootstrap protocol
does not support. Native CLI smoke checks run `automexia` and `amx`.

The controlled hardware runner launches the final signed Windows x86_64 ZIP and
the final Linux x86_64 tar archive for version/GPU/PTY/WSL smoke coverage; it does
not substitute unsigned build artifacts for release evidence.

The controlled `automexia-gpu`/`defender` runner scans signed packages with the
installed Microsoft Defender engine using remediation-disabled mode and a hard
timeout. The gate requires current protection, intelligence no older than 48
hours, and a successful scan. Its redacted JSON evidence records engine and
intelligence versions, signature count, package names/sizes/SHA-256 digests, and elapsed time; it contains
no certificate secret or user path.

## macOS and Linux trust

macOS signs nested executable code before the application bundle and DMG using
hardened runtime and a secure timestamp. Release validation rejects the debug
`get-task-allow` entitlement, verifies the runtime flag and signature, submits
with `notarytool`, requires an `Accepted` result, staples the ticket, validates
the staple, and asks Gatekeeper to assess both the DMG and mounted application.

Linux packages retain the platform-native model: deterministic DEB/RPM/tar.gz
payloads, clean install/uninstall validation, exact SHA-256 checksums, SBOMs,
and a signed repository-owned release manifest. GitHub artifact attestations
must be verified separately for the exact published artifacts. Distribution-
repository signing is not provided by this GitHub release signature contract;
it does not configure a signed APT or RPM repository or an automatic updater.

Linux Early Access additionally uses the separate public binary archive
`AmjedAllaya/automexia-releases`. The current source workflow publishes exactly
six Linux packages plus eight verification and user-document assets, including
checksums, a detached minisign signature, public key and a source-commit-bound
distribution manifest. Full scanner SBOMs remain private workflow evidence;
see the [current SBOM boundary](PUBLIC-RELEASE-DISTRIBUTION.md#sbom-privacy-boundary-in-current-source)
for the distinction from the immutable first release. A repository-scoped
one-hour GitHub App token receives contents write
and administration read only after the signed bundle passes local verification.
The draft is byte/digest checked before publication and the immutable release is
checked again afterward. GitHub's signed release attestation and every local
asset are then verified before website activation evidence is emitted. The
public archive has Actions, issues, Projects, and the wiki disabled, active
default-branch and `v*` tag rulesets, and no product source or debug symbols in
Git history.

The website remains fail-closed after publication. It activates only with the
exact source commit and manifest SHA-256, then independently re-downloads all
assets, verifies GitHub asset digests, `SHA256SUMS`, the trusted minisign key and
signature, the distribution manifest, and approved redirect hosts. See
[Public release distribution](PUBLIC-RELEASE-DISTRIBUTION.md) and
[ADR 0037](adr/0037-public-binary-release-distribution.md).

The tag workflow additionally builds Linux x64 twice from fresh `git archive`
trees at one canonical temporary path with `SOURCE_DATE_EPOCH`, UTC locale,
incremental compilation disabled, stable build IDs, and source-path remapping.
Publication depends on byte-identical binaries. The retained JSON records both
cold-build durations, size, SHA-256, commit, and source epoch. This proves the
controlled Linux binary is reproducible under the pinned workflow environment;
it is not a claim that every toolchain/OS combination produces identical bits.

## User verification

For Linux Early Access, use the [package verification guide](INSTALLATION.md#verify-a-linux-early-access-package),
which pins the public Minisign key and explains both checksum/signature and
GitHub release-attestation verification. The platform-signature examples below
describe the separate stable workflow; they are not announcements of published
Windows or macOS packages.

Download only from the canonical GitHub release. Verify the checksum first.
Then use the host-native trust mechanism:

```powershell
Get-FileHash .\automexia-terminal-0.4.0-x86_64.msi -Algorithm SHA256
Get-AuthenticodeSignature .\automexia-terminal-0.4.0-x86_64.msi | Format-List
```

```bash
sha256sum --check SHA256SUMS
codesign --verify --deep --strict --verbose=2 /Volumes/Automexia/Automexia.app
spctl --assess --type execute --verbose=4 /Volumes/Automexia/Automexia.app
xcrun stapler validate automexia-terminal-0.4.0-universal.dmg
```

For releases produced under the GitHub-Free/private plan, also inspect the
published signed repository-owned release manifest and confirm that its tag,
commit, asset names, sizes, and SHA-256 digests agree with the release assets,
`SHA256SUMS`, and SBOMs. The controlled release verifier checks this evidence
before publication; a GitHub artifact attestation is not claimed.

Do not treat a checksum alone as publisher authentication; compare it with the
checksum published by the protected workflow and verify the platform signature
and repository-owned release-manifest evidence.

## Release signing key drill

Installed copies trust only the keys pinned in
[`automexia-update/src/keys.rs`](../automexia-update/src/keys.rs). Each key has a
first version, an optional last version and a revocation flag. These are the
procedures for changing that list.
[`tests/rotation.rs`](../automexia-update-helper/tests/rotation.rs) runs the
client side of each one with keys made for the test, and CI runs it with the
other tests.

### What an installed copy does

It offers the newest release that is newer than itself and signed by a key it
accepts for that version. It passes over a release signed by any other key and
looks at the next, up to the ten releases the check lists. It never offers an
older version than the installed one, and any other failed check ends the search
with an error.

### Before the first updater release

Pin a second, standby key. Generate it with `minisign -G` on a machine that is
not connected to a network, keep the private half there, and add only the public
half to `keys.rs`. Without it, a lost signing key leaves every installed copy to
be replaced by hand.

Protect it with a password. The signing job reads an unencrypted key, so when
the standby is first needed, remove the password on that machine with
`minisign -C -W -s <key file>` before storing the key as the signing secret.

### Planned change

1. Generate the successor. Add it to `keys.rs` with `first_version` set to the
   next release, and sign that release with the current key.
2. Keep signing with the current key for at least eight weekly releases, so that
   installed copies learn the successor in the normal course of updating.
3. Change the `AUTOMEXIA_RELEASE_MINISIGN_SECRET_KEY` secret and the
   `AUTOMEXIA_RELEASE_MINISIGN_PUBLIC_KEY` variable to the successor. In the
   same release, set the old key's `last_version` to the last version it signed,
   and update the public key in [installation](INSTALLATION.md),
   `tools/ci/check_public_release_metadata.py`, the conformance vectors and the
   release notes.

A copy that missed the whole overlap still reaches the last release the old key
signed while the check lists it, which is for nine releases after the change.
After that it has to be downloaded once by hand.

The publisher verifies every bundle with the key in
`check_public_release_metadata.py`, and
`tools/ci/test_update_conformance.py` holds `keys.rs` to that key, so change the
test's expectation in the same pull request that adds a key.

### Leaked key

1. Delete the signing secret, review who can publish releases, and remove any
   release the workflows did not produce.
2. Sign the next release with the standby key. In it, set the leaked key's
   `last_version` to the last version the release workflows signed with it, and
   update the secret, the variable and the published public key.
3. Without a standby key, the leaked key is the only way to reach installed
   copies. Sign one release with it that pins a successor, then change keys as
   above without the overlap.

Copies that have not updated still trust the leaked key. If the attacker could
also publish releases, tell people to download the current version from the
release page and verify it.

### Lost key

With a standby key, sign the next release with it and set the lost key's
`last_version`. Installed copies update as usual. Without one, installed copies
refuse every new release, and the announcement has to ask people to install the
next version by hand.

## False-positive response

1. Stop distribution of the affected artifact without deleting evidence.
2. Reproduce on a clean, fully updated host and verify its SHA-256, signature,
   timestamp, release-manifest evidence, and release tag.
3. Inspect the release workflow and dependency/SBOM delta. If provenance is
   missing or a signature differs from the expected publisher, treat the event
   as a potential security incident and use the currently available private
   reporting route in `SECURITY.md`; never disclose it in a public issue.
4. For a verified public release only, submit that exact artifact to the
   detecting vendor's official false-positive portal. Never upload user files,
   private builds, secrets, dumps, or unrelated logs to multi-vendor services.
5. Record the vendor case ID and disposition privately, then publish a concise
   advisory if users need a workaround. A workaround must never require turning
   protection off or excluding the whole repository.
6. Rebuild and republish only when source or signing inputs changed; do not
   churn hashes merely to evade a classifier.

Microsoft Defender submissions use Microsoft's security-intelligence sample
submission process. Other detections use the named vendor's official portal.
Enterprise allowlisting, when an organization chooses it, should match the
verified publisher or exact release hash and remain owned by that organization's
security team; it is not an Automexia installation step.

## Tests and performance evidence

Pull requests run the policy validator and hostile mutation suite. The release
workflow adds signature/notarization checks, final-asset inventory validation,
controlled malware scanning, clean package tests, SBOM creation, checksum
verification, cold-build reproducibility, immutable publication, and
signed repository-owned release manifests. `release-trust-benchmark.json` measures streaming digest
throughput for the exact release set; Defender scan duration and two cold-build
durations are recorded separately. These are release-pipeline measurements and
add no runtime work to Automexia.

Run focused local checks with:

```text
python tools/ci/release_trust.py --check-policy
python tools/ci/test_release_trust.py
python tools/ci/check_platform_coverage.py
python tools/ci/test_platform_coverage.py
python tools/ci/check_runtime_trust.py
python tools/ci/test_runtime_trust.py
```

The Windows signature/Defender script is intentionally a controlled-runner
gate because it requires signed artifacts, an enabled current Defender engine,
and the expected public publisher. Apple notarization likewise requires Apple
credentials and a native macOS release host. Local source tests cannot replace
either external trust decision.

## Release bot

The weekly release train prepares a release with a GitHub App, never with a personal
token. The trust consequences are these:

- The App's private key exists only as the secret `AUTOMEXIA_RELEASE_APP_PRIVATE_KEY` in
  the `release-prepare` environment, which the owner limits to the default branch. Only
  the train's smoke and prepare jobs name it, and the repository contract tests fail if
  any other workflow does.
- Each run mints a token that lives for one hour, covers this repository only and asks for
  the least permission the job needs: Administration read for the smoke test, and
  Contents, Pull requests and Issues write for the preparation. The App holds no
  Workflows, Secrets or Actions write permission, so it cannot change a workflow, read a
  secret or start another one.
- The preparation commits only versions, the assembled changelog, consumed fragments and
  one notes file to a `train/<version>` branch and opens a pull request. It cannot merge,
  tag, publish or sign a release: those stay with a person, the review rules of the
  default branch and the signing and publication steps described in this document.
- A pull request gate recomputes every file of the preparation from the commit the
  branch was cut from and rejects any other changed path, so a reviewer approves the
  release and nothing else.
- Compromise response: suspend or uninstall the App, delete the environment secret and
  delete the key in the App's settings. The train then prepares nothing and says why.

## Owner-authorized first alpha

The owner-authorized alpha channel uses the explicit unsigned distribution mode
under `.github/workflows/first-alpha.yml`. This exception does not apply to
production/stable release gates above. It retains native build, final package,
reproducibility, dependency, accessibility and visual CI gates. Windows
packages have no publisher signature. The universal macOS application has
ad-hoc execution signatures and no Apple notarization. Neither is represented
as OS-trusted. A minisign signature authenticates SHA256SUMS, including the
manifest with its source identity, asset hashes and signing disclosures, and
`update-info.json`, the release's changes in a form software can read.

The build authorizes itself rather than trusting how it was started. Its first
job runs `tools/ci/first_alpha.py resolve`, which accepts a build only from the
owner's manual dispatch or a scheduled run, refuses every other event, requires
the exact current commit of `main` and the explicit acknowledgement, and prints
only values it has validated. The workflow names no release version, so the same
file builds each week's alpha, and its structure test fails if a version literal,
an extra trigger, a job-level actor condition, inherited secrets or a wider
permission appears. The workflow keeps read-only repository permissions and
still never publishes.

A rehearsal of the same workflow signs with a key generated inside its signing
job, verified in the same job and deleted with it, so the release signing key is
never exposed to a build that only practises. Its artifacts carry a different name,
a marker file and the manifest channel `rehearsal`, and the owner's publisher
refuses a run whose rehearsal evidence job ran, a bundle with the marker or the
throwaway key, and any manifest that does not name the release channel. The
rehearsal's evidence record lists every job's result and the package and SBOM
inventory, and is the input the release decision reads.

Release identity has one hand-typed source: the workspace version in the root
`Cargo.toml`. `tools/ci/release_identity.py` accepts `X.Y.Z` and `X.Y.Z-alpha`
(no leading zeros, native installer limits) and derives the tag, the numeric
native version and the prerelease flag from that grammar, so no release is
listed by hand; the first alpha keeps its one historical tag. The authorized
alpha is the one the checked-out workspace names, so
`tools/ci/first_alpha.py` and the owner publisher refuse any other version, tag
or commit, and the public SBOM step accepts any well-formed alpha. A malformed
suffix such as `-beta` or `-ALPHA`, a leading zero, or a number above the
installer limits is rejected for every field.

The owner's logo approval covers the alpha channel, not one version:
`assets/brand/ASSET-MANIFEST.toml` records `channel = "alpha"` with the SHA-256 of
the exact source image, and `first_alpha.py brand` still verifies that digest, the
PNG sizes and the icon containers. A different image, a stable version, a revoked
approval (`owner_authorized = false`) or a missing channel stops the release
preflight.

The workflow accepts only the exact first-alpha version and current main,
requires owner acknowledgement, and produces a signed bundle with read-only
repository permissions. Build and native-test jobs have no signing credentials.
`tools/ci/first_alpha_publish.py` performs the separately authorized publication
using the owner's existing `gh` authentication, because the immutable-release
settings API requires administration-read access unavailable to `GITHUB_TOKEN`.
The owner credential is never exported to a workflow or WSL.

The publisher rejects failed, missing or skipped native evidence, stale main,
modified bundles, altered release notes and conflicting remote assets. A
matching incomplete draft may resume without overwriting an uploaded asset.
The exact draft ID and every remote digest are verified before publication;
immutability is rechecked immediately before the draft becomes public. GitHub
release and asset attestations are verified afterward. Published filenames, bytes
and tags are never changed and Latest is never changed. Owner-authorized display
labels and release-note clarifications must preserve signing disclosures and
asset links. See
[dispatch instructions](../RELEASING.md#dispatching-the-first-alpha) and the
[first-alpha notes](public-release/FIRST-ALPHA-NOTES.md) for user limitations.

Native package validation also exercises macOS architecture argument ordering and merged-slice signing before execution, Windows WiX compiler isolation and complete ARM64 shell resources, and local DEB path resolution. These checks apply to the shared stable/alpha package owners; fixture checks do not replace native installation or UI evidence.

Native UI failures retain the settings generation and fixed source line of a color-editor dismissal. These integer diagnostics exist only in native-test builds; drafts, paths and terminal content are excluded. A retry does not erase failed evidence or lower the final native gate.
