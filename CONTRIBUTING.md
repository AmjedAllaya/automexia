# Contributing to Automexia Terminal

Thank you for contributing. By submitting a contribution you agree to the
Developer Certificate of Origin 1.1. Add a sign-off to every commit with
`git commit -s`; a pull request cannot merge if any commit lacks it.

AI coding agents must also follow the repository-level
[AI contributor workflow](AGENTS.md). It defines the required audit, research,
planning, test-driven implementation, evidence, documentation, and safe
commit/push sequence without replacing this human contributor policy.

## Your first contribution

New here? You do not need to know the whole codebase, and small changes count.

Ways to help that need no Rust:

- Fix a typo, an unclear sentence or an outdated shortcut in `docs/`.
- Try Automexia on your system, distribution or shell and
  [report what you find](https://github.com/AmjedAllaya/automexia/issues/new/choose).
- Send a made-up sample of command output that is hard to read.

Ready to change code? Look for issues labeled
[`good first issue`](https://github.com/AmjedAllaya/automexia/labels/good%20first%20issue)
or [`help wanted`](https://github.com/AmjedAllaya/automexia/labels/help%20wanted),
and say on the issue that you are working on it.

Your first pull request, step by step:

1. Fork the repository, clone your fork and create a branch.
2. Make one focused change. A documentation change needs no build.
3. Commit with `git commit -s`. The `-s` adds the `Signed-off-by` line that
   every commit needs; see [the sign-off terms](https://developercertificate.org/).
4. Open a pull request with a title such as
   `docs: fix the split shortcut in Getting started`.
5. CI runs the checks for you. If it asks for a changelog fragment on a
   documentation-only change, a maintainer can add the `documentation` label.

Questions are welcome on the issue or the pull request. Please follow the
[Code of Conduct](CODE_OF_CONDUCT.md).

## Start here

1. Install the pinned Rust toolchain and platform dependencies.
2. Run `cargo dev` once to validate, build, smoke, and launch the project.
3. Create a focused branch from `main`.
4. Add or update a fragment under `changes/`.
5. Make the smallest coherent change and its tests.
6. Run `cargo ready` before pushing.
7. Open a pull request using the repository template.

All PR policy jobs run for every pull request. Path filters may add expensive
domain checks but never remove the base policy suite. The `Pull request policy`
check enforces the title, sign-off, changelog, documentation and engine-test
rules below and reports protected-path review status; after you edit the title,
add a label or receive an approval, re-run just that check. See
[CI assurance](docs/CI-ASSURANCE.md#pull-request-policy).

## Change requirements

- Use a conventional PR title, for example `fix(renderer): preserve prompt anchor`.
- Update configuration, CLI, migration, architecture, and support docs when a
  public contract changes.
- Follow the [documentation contribution guide](docs/DOCUMENTATION.md). Every
  new or materially changed feature must retain guide, reference, and
  explanation/ADR ownership in the machine-checked assurance ledger.
- Keep public purpose, audience, value, and messaging aligned with the
  [product vision](docs/PRODUCT-VISION.md) and [brand guide](docs/BRANDING.md).
  Explain value before mechanism, and never present research as shipped work.
- Add an ADR for dependency boundaries, persistence, threading,
  security/capabilities, or public-behavior decisions. Give it the next unused
  number in `docs/adr/`; the documentation check rejects two ADRs with the same
  number, so if another pull request takes yours first, renumber yours when you
  update the branch.
- Include screenshots or renderer-neutral goldens for visible UI changes.
- For brand assets, never overwrite the canonical source or approve
  redistribution rights without reviewable evidence.
- Engine changes require a focused regression test even when inherited engine
  files are excluded from the untouched changed-line threshold.
- Do not introduce network access, arbitrary process execution, or new extension
  capabilities without a security review and explicit least-privilege manifest.
- For keyboard changes, update the shipped
  [compatibility matrix](docs/GHOSTTY-KEYBOARD-COMPATIBILITY.md), collision tests,
  action dispatch, palette discovery, and the
  [full compatibility roadmap](docs/GHOSTTY-COMPATIBILITY-ROADMAP.md) in the
  same pull request. Do not claim exact profile parity from a hand-maintained
  default table.

Documentation-only, tests-only, or internal-maintenance PRs may omit a changelog
fragment only when the corresponding repository label is applied.

Contributions are credited to people only. Using an AI assistant is fine, but
commits, branch names, pull request text, code comments and documents must not
name it as an author or link to its session. The `Pull request policy` check
refuses this; see
[attribution](docs/CI-ASSURANCE.md#ai-assistant-attribution).

## The weekly release

Releases go out on Sundays through the [release train](docs/RELEASE-TRAIN.md).

- The release notes and the changelog are built from the fragments in `changes/`,
  so a user-visible change without one is missing from both.
- With the train on, changes to `.github/`, `tools/ci/`, `tools/xtask/`,
  `packaging/` and `shell-integration/` should wait from Wednesday 23:59 UTC until
  the Friday cut, and every change waits from the cut until the week's release is
  closed. See [the freeze](docs/RELEASE-TRAIN.md#the-freeze).
- The `Release freeze` check says which window a pull request is in. The owner lets
  a fix through with the `release-fix` label. The check only reports unless
  `AUTOMEXIA_FREEZE_MODE` is `enforce`.
- Report something that stops a release with the `Release blocker` form, and
  something that worked in an earlier release with the `Regression` form.

## One-command workflows

The development/release compiler is pinned in `rust-toolchain.toml`; the
workspace `rust-version` is the separately tested minimum. Hosted workflows
explicitly select and verify the compiler rather than changing rustup's global
default. See [compiler identity](docs/adr/0053-effective-rust-toolchain-identity.md).

```text
cargo dev       # complete local gate, then launch Automexia
cargo automexia # fast incremental build and launch
cargo ready     # complete local gate without launching
cargo storage   # report target size, free space, and largest target children
cargo xtask cache status # inventory shared and per-worktree generated caches
cargo purge     # remove Cargo artifacts; launch copies live outside target
```

Windows launch and packaging commands prepare the pinned Microsoft console
runtime outside the application. Offline builds require its verified cache.
Bare Cargo builds do not provision these companions; see
[the runtime contract](docs/adr/0082-pinned-windows-console-runtime.md).

The launching commands build the app with dependencies and engine crates
(`rio-vt`, `sugarloaf`, `rio-backend`, the PTY crates and the other library
crates) at `opt-level = 2`, and the application crate at `opt-level = 1`, so
text, rendering and input feel like the shipped product instead of an
unoptimized debug build. The override applies to that one Cargo invocation, so
`cargo check`, `cargo test` and `cargo ready`'s gates keep their build times.
The first launch build is slower while dependencies compile; later builds reuse
the cache. Set `AUTOMEXIA_LAUNCH_OPT_LEVEL` to `0`, `1`, `2` or `3` to change the
dependency level; `0` restores the fully unoptimized build for the fastest
compile. Debug timings still do not replace the release benchmarks.

The two launching commands pass the repository-owned integration resources to
Automexia for the new child session. Normal launch does not install integration
or rewrite shell profiles. Missing resources leave the native shell available;
PowerShell's effective execution policy remains authoritative. Persistent
integration for shells outside Automexia is an explicit maintenance operation
(see [shell integration](docs/SHELL-INTEGRATION.md)). Non-launching `cargo ready`,
`cargo check`, and CI likewise do not change user profiles.

`cargo ready` is the required contributor command. It includes tool and
structured-file validation, all Automexia verification scopes, package metadata,
rustfmt, locked all-feature workspace checks, warning-denied all-feature Clippy,
all-feature workspace tests, dependency policy, a debug build, and executable
identity smoke.
Compilation-heavy checks run with incremental compilation disabled inside an
isolated target that is deleted on both success and ordinary failure. This
keeps a complete contributor gate from permanently multiplying workspace
artifacts. The final application build remains incremental for fast daily use.
The gate requires 12 GiB free on the selected target filesystem; the app-only
workflow requires 4 GiB.

GitHub's free hosted `CI` workflow is the automatic push and pull-request gate.
The repository's local pre-push hook is temporarily dormant so a push does not
start or wait for a local pipeline. `cargo xtask assurance install-hook`
installs only a non-blocking placeholder and never overwrites an existing hook.
Run `cargo xtask assurance pre-push` explicitly when local assurance is useful.

Pinned assurance executables are shared through a platform- and
version-addressed integrity-checked cache. Compiler targets remain isolated per
worktree. Inspect the complete ownership model with `cargo xtask cache status`;
preview cleanup with `cargo xtask cache gc --scope automatic`, and add
`--apply` only after reviewing the exact candidates. See
[Development cache and build storage](docs/DEVELOPMENT-CACHE.md).

On Windows, `cargo automexia` runs a copy of the debug executable from your
local application data rather than from `target`, because Windows refuses to
delete a running executable and the WSL keep-warm helper can keep a copy running
after the last window closes. `cargo purge` therefore needs no closed windows.
`cargo storage` reports the copies' size and location, and
`AUTOMEXIA_LAUNCH_DIR` chooses another absolute directory. See
[Troubleshooting](docs/TROUBLESHOOTING.md) for a clean that still reports
"Access is denied".

Set `CARGO_TARGET_DIR` to place both persistent and isolated artifacts on a
different filesystem. Diagnostic reproductions may set
`AUTOMEXIA_KEEP_VERIFY_TARGET=1` to retain the isolated target deliberately;
remove it afterward with `cargo purge`. Threshold overrides
`AUTOMEXIA_VERIFY_MIN_FREE_GIB`, `AUTOMEXIA_BUILD_MIN_FREE_GIB`, and
`AUTOMEXIA_TARGET_WARN_GIB` accept integer GiB values, but lowering the safety
minimums is not recommended.

Windows and WSL builds use separate native checkouts. Windows Cargo/MSVC and
native ConPTY/GPU/package work stays on NTFS; Linux Cargo and Unix PTY work runs
from a WSL path such as `~/src/automexia-terminal`. The project commands
reject source or target storage under `/mnt/<drive>` before expensive work.
Run `cargo xtask doctor` to verify the mode and follow
[Windows and WSL development](docs/WSL-DEVELOPMENT.md) to synchronize the two
checkouts through Git without sharing build artifacts.

Individual `cargo xtask` commands remain available for focused diagnosis, but
contributors do not need to assemble the normal gate manually. Platform-specific
changes must also run on their native OS. See `docs/TESTING.md` for X11/Wayland,
MSVC/ARM64, macOS universal, coverage, sanitizer, fuzz, benchmark, and package
matrices.

New or materially changed product features must update
`tests/assurance/feature-matrix.json` with correctness, security, performance,
resource-lifetime, storage, resilience, accessibility, visual, and native-host
evidence plus canonical guide, reference, and explanation links. Repository
validation rejects unowned workspace members, benchmark targets, fuzz targets,
workflow jobs, documentation categories, and evidence paths. Image decoder,
preview, renderer, or graphics-protocol changes must additionally
run `cargo xtask test image-rendering`; Windows rendering/lifecycle changes run
`cargo xtask test image-rendering --native-gui` before review.
Every changed feature must also update its entry in
`tests/assurance/feature-test-reinforcement-v1.json` and the matching section
in `docs/FEATURE-TEST-REINFORCEMENT.md`. The entry owns scenario boundaries,
real-path tests, independent oracles, cross-feature interactions, checker
mutations, native/platform scope, and exit criteria. Run:

```text
python tools/ci/check_feature_test_reinforcement.py
python tools/ci/test_feature_test_reinforcement.py
```


## Reviews and merging

The versioned project policy requires passing checks, resolved conversations,
one approval, and the applicable CODEOWNERS approval. Protected release,
signing, security, capability, provenance, policy, and audited-engine-base paths
require two approvals. GitHub enforces the passing checks, an up-to-date branch
and squash-only merges on `main` through its
[ruleset](.github/BRANCH-PROTECTION.md#ruleset-for-main). The review
requirements are a maintainer convention that GitHub does not server-enforce,
so the authenticated release audit fails closed until the required external
governance is in place. Maintainers squash-merge and delete
the source branch; force pushes to `main` are prohibited.

Maintainers merge through the [merge gate](docs/CI-ASSURANCE.md#merge-gate),
which refuses a branch that is behind `main` or not fully green, retests the
merged result and only then deletes the branch.

Security reports must follow `SECURITY.md`, not public issues.
