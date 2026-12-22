# GitHub Free production setup

This guide was first written while the source repository was private. The
repository is now public, which changes three things: standard GitHub-hosted
runners cost no Actions minutes; rulesets, environments with required
reviewers, artifact attestations, dependency review, code scanning and secret
scanning are available at no cost; and anyone can open a pull request. Being
available is not being configured: the
[GitHub settings audit](../docs/CI-ASSURANCE.md#github-settings-audit) records
what GitHub actually applies, and `.github/repository-protection.json` lists
the free controls that are not adopted yet. The file keeps its old name
because tools and documents link to it.

## 1. Workflow inventory

The workflows live in `.github/workflows/` in this repository; there is no
separate archive to extract over a checkout. The policy job freezes the
inventory: `.github/scripts/check_free_plan_contract.py` and
`EXPECTED_WORKFLOWS` in `tools/ci/repository_protection.py` both name every
workflow file, so an added, renamed or leftover file fails the check until the
contract changes with it in the same pull request.

There must be no `codeql.yml`, `workflow-security.yml`, or `release-drafter.yml`.

## 2. GitHub Actions settings

In **Settings → Actions → General**:

* enable GitHub Actions;
* choose the restrictive **Allow select actions and reusable workflows** policy (wording can vary slightly by GitHub UI);
* allow actions created by GitHub plus only these third-party repository patterns:

```text
anchore/sbom-action@*
azure/artifact-signing-action@*
azure/login@*
mozilla-actions/sccache-action@*
taiki-e/install-action@*
```

* remove obsolete patterns such as `codecov/codecov-action@*`, `release-drafter/release-drafter@*`, and `zizmorcore/zizmor-action@*` if they remain from an older configuration;
* enable **Require actions to be pinned to a full-length commit SHA** when the setting is available;
* use **Read repository contents permission** as the default workflow permission;
* keep **Allow GitHub Actions to create and approve pull requests** disabled unless you explicitly need it elsewhere;
* choose who needs approval before a fork pull request's workflows run. The repository is public, so outside contributors can open pull requests; the audit reports the current choice, and release-train step 34 sets it.

The workflow does **not** invoke `zizmorcore/zizmor-action`. It installs pinned `zizmor@1.21.0` through the already-allowlisted, full-SHA-pinned `taiki-e/install-action`, then executes the CLI offline. `taiki-e/install-action` manages `zizmor` as a supported GitHub-Release tool and verifies release checksums by default.

GitHub Free offers rulesets on this public repository, but none are configured
yet; server-side rules are planned (release-train step 34). Until then keep
write access limited to trusted maintainers and require PRs by team convention.

The release-only authenticated repository audit (`repository_protection.py
audit`) remains deliberately fail-closed and reports an external
manual-governance prerequisite. Environments and rulesets cost nothing here,
but add them only through the change that also updates the protection contract
(release-train steps 23 and 34), so the contract and the settings agree. Until
then, record the independent review and read the real settings with
`tools/ci/github_state_audit.py` before a release owner proceeds.

## 3. Free-plan release governance variables

The workflow is **secure by default** even when these variables are not created: it requires at least one independent human approval and requires the person merging the release PR to be different from the PR author. For a team, explicitly configure:

```text
AUTOMEXIA_RELEASE_MIN_APPROVALS=1   # use 2 when your team can sustain two-person review
AUTOMEXIA_RELEASE_REQUIRE_DISTINCT_MERGER=1
```

A solo developer must explicitly relax the two-person ceremony in **Settings → Secrets and variables → Actions → Variables**:

```text
AUTOMEXIA_RELEASE_MIN_APPROVALS=0
AUTOMEXIA_RELEASE_REQUIRE_DISTINCT_MERGER=0
```

This is an explicit reduction in release governance, not the default.

Those two variables apply only to the multi-platform stable-release workflow.
Linux Early Access instead uses the explicitly accepted owner-only policy in
[ADR 0040](../docs/adr/0040-owner-authorized-linux-releases.md). Only
`AmjedAllaya` may author, merge, trigger or rerun a publishing release PR; no
second-person review or distinct merger is required for that lane. The exact
merged commit must equal current `main`, and the internal source repository,
branch, event and human identities must validate before publication is enabled.
Manual dispatch remains an unsigned rehearsal. Source-account compromise is
a residual risk of this deliberate solo policy; signing, native tests, scoped
App authority, immutable releases and public-archive protection are unchanged.

## 3.1 Protected-path review variables

`GOVERNANCE.md` requires two independent approvals, bound to the exact pull-request head, for protected paths such as workflows, packaging and the engine crates. The `Pull request policy` check counts them. It never counts the pull-request author or a bot.

By default it only reports: it annotates the pull request and writes a job summary, but passes. This is deliberate for a repository with one human collaborator, where two independent approvals are impossible and blocking would stop every protected-path change. Once a second reviewer has accepted access, add a repository variable to make the check block:

```text
AUTOMEXIA_PROTECTED_PATH_REVIEW=enforce
AUTOMEXIA_PROTECTED_PATH_MIN_APPROVALS=2   # optional, 1 to 10, default 2
```

Delete `AUTOMEXIA_PROTECTED_PATH_REVIEW` to return to report-only. An unrecognized value fails the check rather than selecting a default. After a review, a label change or a title edit, re-run only the `Pull request policy` job from the Checks tab; it reads reviews, labels and the title at run time.

## 4. Windows production signing

Set variable:

```text
AUTOMEXIA_WINDOWS_SIGNING_BACKEND=pfx
AUTOMEXIA_WINDOWS_PUBLISHER_SUBJECT=<exact certificate Subject>
```

For PFX signing set repository secrets:

```text
AUTOMEXIA_WINDOWS_CERTIFICATE=<base64 PFX>
AUTOMEXIA_WINDOWS_CERTIFICATE_PASSWORD=<password>
```

Or set `AUTOMEXIA_WINDOWS_SIGNING_BACKEND=azure-artifact-signing` and configure:

```text
AZURE_ARTIFACT_SIGNING_ENDPOINT
AZURE_ARTIFACT_SIGNING_ACCOUNT
AZURE_ARTIFACT_SIGNING_PROFILE
```

and secrets:

```text
AZURE_CLIENT_ID
AZURE_TENANT_ID
AZURE_SUBSCRIPTION_ID
```

The release fails **before expensive builds** when the selected signing configuration is incomplete.

## 5. macOS production signing/notarization

Configure repository secrets:

```text
APPLE_CERTIFICATE              # base64 Developer ID Application .p12
APPLE_CERTIFICATE_PASSWORD
APPLE_ID
APPLE_PASSWORD                 # app-specific password
APPLE_TEAM_ID
APPLE_SIGNING_IDENTITY
```

The stable release intentionally fails closed without Apple production signing/notarization. Apple Developer membership is external to GitHub and is not included by the GitHub Free plan.

## 6. Free cryptographic release checksum signing

Linux archives do not have an OS-native Authenticode/Developer-ID equivalent, so the release also signs `SHA256SUMS` with a dedicated **minisign** Ed25519 release key. This is free and gives every release asset a common cryptographic integrity root.

Generate this key **once on a trusted offline/local machine**, not inside GitHub Actions:

```bash
minisign -G -W -p automexia-release.pub -s automexia-release.key
```

`-W` intentionally creates an unencrypted automation key. The security boundary is the GitHub secret plus the isolated signing step; keep the original key offline as a backup and restrict repository write access.

Set repository variable:

```text
AUTOMEXIA_RELEASE_MINISIGN_PUBLIC_KEY=<the RW... base64 line from automexia-release.pub>
```

Store the entire secret-key file as a base64 GitHub Actions secret named:

```text
AUTOMEXIA_RELEASE_MINISIGN_SECRET_KEY
```

Upload directly through stdin; do not print secret bytes or copy them into chat,
logs, repository files, or screenshots. PowerShell upload example:

```powershell
[Convert]::ToBase64String([IO.File]::ReadAllBytes('.\automexia-release.key')) | gh secret set AUTOMEXIA_RELEASE_MINISIGN_SECRET_KEY --repo AmjedAllaya/automexia
```

Linux upload example (GNU `base64`):

```bash
base64 -w0 automexia-release.key | gh secret set AUTOMEXIA_RELEASE_MINISIGN_SECRET_KEY --repo AmjedAllaya/automexia
```

The release workflow reconstructs the key only in a dedicated read-only signing job, signs `SHA256SUMS`, verifies the signature using the public key, deletes the temporary key, and publishes `SHA256SUMS.minisig`. The final publication job never receives the minisign secret.

Users can verify a downloaded release with:

```bash
minisign -V -P '<RW...public-key-line>' -m SHA256SUMS -x SHA256SUMS.minisig
sha256sum -c SHA256SUMS
```

## 6.1 Public Linux Early Access repository and GitHub App

Linux Early Access publishes to the passive public repository
`AmjedAllaya/automexia-releases`; it does not publish Linux Early Access
assets from the source repository. That repository must remain public, keep Actions
disabled, protect `main` with required cryptographic commit signatures, protect
`v*` release tags, enable private vulnerability reporting, and return a
successful authenticated response from:

```text
GET /repos/AmjedAllaya/automexia-releases/immutable-releases
```

Register a GitHub App and grant only repository **Contents: read/write** and
**Administration: read-only**. Install it only on `automexia-releases`. In the
source repository set:

```text
AUTOMEXIA_DISTRIBUTION_APP_CLIENT_ID          # Actions variable
AUTOMEXIA_DISTRIBUTION_APP_PRIVATE_KEY        # Actions secret, PEM contents
```

The two private-key settings deliberately use different formats. Minisign
requires Base64 of the **entire two-line key file**, including its comment;
the App requires the **original multiline PEM**, including both delimiters.
Neither accepts a filename, only the inner encoded line, or the public key.
Upload the App PEM without an extra Base64 layer, for example on Linux:

```bash
chmod 600 automexia-release.key release-publisher.private-key.pem
gh secret set AUTOMEXIA_DISTRIBUTION_APP_PRIVATE_KEY --repo AmjedAllaya/automexia < release-publisher.private-key.pem
```

Keep an offline encrypted backup; the presence of a GitHub secret is not backup
evidence. Before uploading an existing key, validate its native format and
prove it matches the configured public key or App identity. Never regenerate
a release key merely to repair encoding. A failed signing-file load or App
`Invalid keyData` error requires checking the respective whole-file format.
After correction, rerun only failed jobs if no draft/tag exists and source
`main` still equals the authorized merge; do not bypass create-once policy.

The App's REST view omits bypass actors. The release verifier uses identity-bound
GraphQL counts and complete empty nodes to prove their absence, without granting
administration write. Missing or conflicting evidence fails closed. See
[ADR 0037](../docs/adr/0037-public-binary-release-distribution.md).

The workflow mints a one-hour installation token restricted to that one
repository. Contents write creates the draft/tag/assets; Administration read
only checks immutable-release configuration. The App cannot change that setting,
and the source repository's normal `GITHUB_TOKEN` remains read-only.

The repository owner enables immutable releases once with administration write.
Do not grant that write permission to the publication App. Rotate an exposed App
private key immediately, remove the old key from the App, and rerun only a new
patch version; never replace a published release.

The public archive uses active no-bypass rulesets in addition to legacy branch
protection: `Protect main` requires squash-only reviewed changes with code-owner,
last-push, stale-review, linear-history, and resolved-thread controls; `Protect
release tags` rejects deletion, update, and non-fast-forward changes to `v*`.
Issues, Projects, the wiki, and Actions remain disabled. Repository topics,
description, homepage, distribution notice, security policy, and support policy
are public metadata only.

Every publication fetches the live repository, immutable-release, default-branch
ruleset, and release-tag ruleset payloads using the pinned GitHub API. The
repository-owned validator rejects visibility, interactive-feature, merge-mode,
scope, bypass, approval, review, linear-history, or tag-rewrite drift before any
tag or draft is created.

## 7. Ordinary PR CI

Every PR to `main` runs the eight required checks named in
`.github/repository-protection.json`: six on hosted Linux, plus one native
Windows and one native macOS compile check.

```text
Repository and workflow policy
Pull request policy
Rust quality and tests
Native Linux UI and image rendering
Linux visual baseline
Dependency security
Windows compile check
macOS compile check
```

An **internal** branch whose name is exactly `release/X.Y.Z` additionally runs:

```text
Release candidate gate                 (ubuntu-24.04)
Release candidate Windows coverage     (windows-2025)
```

The Linux job validates origin, version, protected paths, and tag uniqueness.
The Windows job waits for it and ordinary quality, then compares the exact PR
commit range to the repository's `windows-x86_64-msvc` coverage baseline. The
split prevents a Linux report from being compared to a Windows baseline and
prevents fork PRs from consuming Windows minutes.

These stable-release-only jobs explicitly exclude `release/linux/X.Y.Z`.
Linux Early Access uses the independent, credential-free rehearsal and guarded
post-merge publication lane described below, so its pull requests cannot be
captured by the incompatible `release/X.Y.Z` validator.

Standard GitHub-hosted runners, Windows and macOS included, are free for public
repositories, so these jobs spend no Actions minutes. If the repository ever
becomes private again, Windows and macOS time counts against the included
minutes at higher rates; keep paid overage disabled for a hard zero-cost
ceiling, so a release PR waits when quota is exhausted rather than creating a
charge. Larger runners are billed even for public repositories, and the
workflows do not use them.

## 7.1 Release workflow behavior on ordinary PR merges

GitHub cannot filter a `pull_request: closed` trigger by **head** branch name at workflow-trigger level. Therefore GitHub may create a lightweight `Stable release` workflow run when an ordinary PR is closed or merged. For any branch that is not exactly `release/X.Y.Z`, `Authorize merged release PR` is skipped and every downstream release job, including the final artifact gate, is also skipped. The run must not publish anything and must not produce a release-gate failure.

The run title is intentionally explicit, for example:

```text
Release gate · PR #42 · ci/refactor → main
Release gate · PR #57 · release/1.2.3 → main
```

Only the second form can authorize a stable release.

## 8. Creating a release

Do not manually create a `vX.Y.Z` tag.

```powershell
git checkout main
git pull --ff-only origin main
git checkout -b release/1.2.3
# bump automexia-terminal version to 1.2.3, update Cargo.lock/changelog as needed
git add .
git commit -m "release: prepare 1.2.3"
git push -u origin release/1.2.3
```

Open an **internal** PR:

```text
release/1.2.3 -> main
```

After CI/reviews, merge it. `Stable release` then:

1. validates the merge event, source repository, stable SemVer, current human approvals, and distinct-merger policy;
2. binds the release to GitHub's merged-event `GITHUB_SHA` (the resulting base-branch commit) and checks that this exact commit is still current `main`; this works with normal merge and squash-merge release PRs without trusting the release branch HEAD SHA;
3. rejects release PRs that changed `.github/`, `tools/ci/`, `tools/xtask/`, `packaging/`, or `shell-integration/`;
4. verifies the Cargo package version and release uniqueness;
5. validates signing prerequisites before spending six-platform minutes;
6. reruns full Rust quality, tests, RustSec, cargo-deny, and shell contracts after merge;
7. builds native x64/ARM64 Windows, GNU/Linux, Intel/Apple-Silicon macOS artifacts;
8. builds GNU/Linux on Ubuntu 22.04 to enforce the GLIBC 2.35 compatibility baseline;
9. signs Windows, produces and notarizes a universal macOS DMG, and builds DEB/RPM/tar.gz packages;
10. tests the exact final Windows ARM64 package on ARM64, final DMG on Intel and Apple Silicon, and Linux packages natively;
11. performs independent Linux x64 and ARM64 reproducibility checks;
12. generates SPDX + CycloneDX SBOMs, `release-manifest.json`, and `SHA256SUMS`;
13. signs `SHA256SUMS` with the dedicated minisign release key;
14. creates annotated `v1.2.3` only after all gates pass;
15. publishes the GitHub Release.

### Linux Early Access only

Before provisioning signing keys or a GitHub App, dispatch `Linux Early Access
release` manually from the exact candidate ref and provide the Cargo workspace
version as `X.Y.Z`. This credential-free rehearsal runs the native package jobs,
assembles only the six unsigned packages plus the manifest, and retains a
seven-day workflow artifact containing
`REHEARSAL-NOT-A-PUBLIC-RELEASE.txt`. On this public repository any signed-in
GitHub user can download workflow artifacts, so a rehearsal artifact must never
hold anything that is not fit to publish. It cannot read release secrets, mint an App
token, sign, publish, create a tag, or emit a website activation handoff.

The quality job stays inside the standard free Linux runner envelope by using
one Cargo build job, one nextest thread, development/test profiles without debug
artifacts, a versioned Cargo registry/Git source cache keyed by `Cargo.lock`, and
a clean boundary between all-target Clippy and all-feature tests. It also uses
the reviewed, full-SHA-pinned Mozilla sccache setup Action at sccache v0.16.0.
That content-addressed compiler cache is restricted to non-shipping quality
jobs; its `automexia-rust-1.96.1-v2` generation is derived from
`RUSTUP_TOOLCHAIN` and is the rollback and invalidation boundary. The free-plan
checker compares all four stable workflow selectors with `rust-toolchain.toml`;
update them together during an explicitly reviewed compiler upgrade. Do not
change runner-global defaults. Do not add `target` to either cache or reorder/remove the
cleanup: the policy mutation suite rejects those changes because the first real
rehearsal exhausted the linker after retaining the lint graph.

Each native x64/Arm64 package job also uses one Cargo build job and disables
release debug data. Package jobs restore only downloaded Cargo sources; they do
not set `RUSTC_WRAPPER`, use sccache, or restore compiled `target` objects, so
every distributed binary remains a cold exact-source build. Quality and both
native architectures begin after authorization in parallel. Rehearsal and
release assembly join all three results before any artifact can be retained,
signed, or published. nFPM v2.43.4 is downloaded as the architecture-matched
upstream archive and checked against its pinned SHA-256 digest rather than
compiled from source on every runner. The policy mutation suite rejects any of
these boundaries being weakened. This follows a real corrected-quality
rehearsal in which x64 passed but the hosted Arm64 runner shut down during
compilation with status 143; only a new successful rehearsal counts as native
package evidence.

Use a separate internal branch named exactly `release/linux/X.Y.Z`. After an
independent approval and distinct merger, `linux-early-access.yml` reruns the
Linux release-quality gate, builds x64 and Arm64 packages natively, signs the
public bundle, publishes one immutable prerelease in `automexia-releases`, and
uses GitHub's current versioned API plus `gh release verify` and
`gh release verify-asset` for all sixteen assets before retaining
`website-activation.json` for 30 days. It does not publish Windows or macOS and
does not enable the website.

Review the activation handoff in the landing-page repository, set its trusted
minisign public-key deployment variable, run its complete live-release verifier,
review the protected preview, and only then change the Linux channel to
available. See `docs/PUBLIC-RELEASE-DISTRIBUTION.md`.

## 9. Deep assurance

`nightly.yml` is manual-only. Actions minutes are not the constraint on a public repository; the free-plan contract allows only the scheduled workflows below, and scheduling deep assurance is planned (release-train step 19). Run **Deep assurance (manual)** before major releases when desired. Its `scope` input also offers `windows-packaging` (only the Windows package candidates) and `performance` (only the performance trend job, plus the self-hosted performance jobs whose runner variables are set), so a performance check never has to start fuzzing, Miri or packaging. The specialized S1/S2/F5 workflows are also manual/self-hosted controls.

Three workflows run on a schedule, all on hosted Linux and bounded; the third, `release-train.yml`, is described after the dependency watch. `performance-trend.yml` is the first: one hosted Linux job of about 16 minutes (hard stop at 60) every Monday, read-only, with no secrets. It records the performance-fix speedups and fails when one drifts well below its recent baseline. Set the repository variable `AUTOMEXIA_SCHEDULED_PERFORMANCE` to `off` (or `0`) to pause it; unset means enabled, and a manual dispatch still runs. See [Scheduled performance trend](../docs/CI-ASSURANCE.md#scheduled-performance-trend).

`dependency-watch.yml` is the second. It runs the RustSec audit
once a day, compiles nothing, and keeps a single tracking issue so a yanked crate
or new advisory is reported before it fails every pull request. It needs no
secret or repository setting. To stop it, set the repository variable
`AUTOMEXIA_DEPENDENCY_WATCH` to `off`; see
[Dependency watch](../docs/CI-ASSURANCE.md#dependency-watch).

`release-train.yml` is the third. Every Friday it decides and reports the weekly
release train's plan. A scheduled run acts only when the repository variable
`AUTOMEXIA_RELEASE_TRAIN` is `plan-only` or `on`, so it stays silent until the owner
sets it; with `plan-only` it creates nothing. With `on`, its `prepare` job opens or
refreshes one release pull request from the bot-owned `train/<version>` branch, using
a one-hour GitHub App token and the `release-prepare` environment (the owner creates
both, see the release bot section of [the runbook](../docs/RELEASE-TRAIN.md#the-release-bot)).
`train-pr-gate.yml` judges those pull requests and is skipped for every other one. See
[Release train plan](../docs/CI-ASSURANCE.md#release-train-plan) and
[Release train preparation](../docs/CI-ASSURANCE.md#release-train-preparation).

`main-policy.yml` also runs on every push to `main`. It executes only the Python
policy suite, once per commit and never cancelled, so a merge of two passing pull
requests that is red is reported on its own commit even when the full `CI` run
of that commit was replaced by a newer one. Set the repository variable
`AUTOMEXIA_MAIN_POLICY` to `off` to stop it; see
[Main policy](../docs/CI-ASSURANCE.md#main-policy).

## 9.1 Optional local assurance

GitHub's free hosted `CI` workflow is the automatic push and pull-request
authority. The local profile remains available for explicit offline or
pre-release checks, but the repository pre-push hook is intentionally dormant
and does not run a pipeline.

On a trusted contributor machine, install and verify the free local assurance
tools from a clean repository checkout when the manual profile is needed:

```text
cargo xtask assurance install-tools
cargo xtask assurance initialize-vet
cargo xtask assurance pre-push
```

The installer publishes downloaded or built executables to a shared,
platform- and version-addressed immutable toolset after verifying its complete
integrity manifest. Mutable Cargo/Python state, downloads, staging, and process
temporary data remain separate and never enter the toolset. It checksum-verifies
Actionlint and Gitleaks release archives, pins Semgrep Community Edition, Cargo
Audit, Cargo Vet, and Zizmor versions, and never stores credentials in the
cache. The manually invoked pre-push profile checks the repository readiness
gate, workflow pin/policy and
mutation contracts, Actionlint, offline Zizmor, RustSec/Cargo Deny/Cargo Vet,
Gitleaks against introduced commits and current files, local Semgrep rules, and
real scanner canaries. `initialize-vet` generates Cargo Vet's source-controlled
baseline once and verifies an existing complete baseline without rewriting it;
partial records fail closed. Inspect its generated `supply-chain/` records
before committing them. It is a dependency-change ratchet, not a substitute for
reviewing the imported audit criteria.

Scanner canaries must never inherit `GIT_DIR`, `GIT_WORK_TREE`, index, object,
config, prefix, or replacement state from the calling hook. The Gitleaks canary
creates and commits only inside its temporary repository, then proves the
caller's HEAD, worktree status, and local repository configuration did not
change.

Use `cargo xtask assurance audit-history-secrets` for the separate all-history
campaign. It remains fail-closed while legacy generic-key findings await
human-approved remediation; the regular profile does not suppress them with a
broad allowlist. Hosted CI follows the same introduced-commit boundary using
validated GitHub event SHAs and still scans the complete checked-out working
tree.

Use `cargo xtask assurance install-hook` only on a machine that has no existing
pre-push hook. It refuses to replace an existing hook and installs a non-blocking
placeholder whose assurance command is commented out. A future decision to
restore automatic local enforcement must deliberately update the hook generator,
tests, and contributor documentation. `release-local` adds release policy
checks; `deep-source` must run from Linux or a native WSL checkout and runs
bounded Miri, sanitizer, and fuzz campaigns. These local profiles do not claim
GitHub plan controls, native macOS/Windows accessibility, or
signing/notarization evidence. Cache inspection and dry-run-first cleanup are
documented in `docs/DEVELOPMENT-CACHE.md`.

## 10. Trust boundary

Until rulesets and protected environments are configured, nothing on GitHub stops a repository administrator from changing workflows or bypassing team conventions, and every workflow that names a repository secret can read it. Repository secrets are therefore appropriate only when every person with write access is trusted with release authority. On this public repository, environments with required reviewers and rulesets are available at no cost: moving release credentials into protected environments (release-train step 23) and turning on rulesets (step 34) are the planned separation of duties. An external controlled signer remains an alternative.

## 11. If many jobs fail immediately

Read `ACTIONS-STARTUP-TROUBLESHOOTING.md`. Failures before checkout/build normally indicate Actions permissions, account usage/billing state, or stale workflow files rather than independent Rust failures.
