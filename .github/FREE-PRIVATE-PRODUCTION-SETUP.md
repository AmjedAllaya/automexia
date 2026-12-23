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

These stable-release-only jobs explicitly exclude `release/linux/X.Y.Z`
branches, which the removed external Linux publisher used.

Linux CI jobs restore a content-addressed compiler cache through the reviewed,
full-SHA-pinned Mozilla sccache setup Action at sccache v0.16.0. Release package
jobs do not use it. Its `automexia-rust-1.96.1-v2` generation is derived from
`RUSTUP_TOOLCHAIN` and is the rollback and invalidation boundary. The free-plan
checker compares the workflow selectors with `rust-toolchain.toml`; update them
together during an explicitly reviewed compiler upgrade, and do not change
runner-global defaults.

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
