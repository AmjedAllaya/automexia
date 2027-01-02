# CI and release assurance

This document is the implementation audit and operating guide for Automexia's
continuous-integration and release-assurance code. It describes source truth;
it does not turn unavailable hosted, signing, hardware, or human evidence into
a pass.

## Current status

Stable release selection skips `release/linux/X.Y.Z` branches, which the removed
external Linux publisher used. The free-plan checker and its mutation suite reject
removal or inversion of that exclusion.

| Area | Source/local status | Remaining external evidence |
|---|---|---|
| Ordinary PR policy, Rust quality, dependency security | Implemented, mutation-tested, and passed in exact-commit run `33593759776` | Repeat on every changed commit; native and controlled evidence remains separate |
| Native Windows compile check | Implemented and mutation-tested: every PR and push to `main` runs `cargo check --workspace --all-targets --locked` on the standard Windows runner, then the `teletypewriter` library tests (ConPTY pipes, launch and teardown) | The first hosted run, its cache behavior, and the Actions minutes it uses are observed on GitHub, not claimed here |
| Native macOS compile check | Implemented and mutation-tested: every PR and push to `main` runs the same locked workspace compile on the standard `macos-26` (arm64) runner | Its hosted run, cache behavior, and runner minutes are observed on GitHub, not claimed here; the Intel architecture is compiled only in release gates |
| Pull request policy (title, sign-off, changelog, documentation, tests, protected-path review) | Implemented, mutation-tested and exercised end to end against real Git history; the protected-path review reports by default and blocks only when the repository opts in | A second independent reviewer must exist before blocking mode can be satisfied; the first hosted run is observed on GitHub, not claimed here |
| Internal release validation | Implemented and mutation-tested | A real internal `release/X.Y.Z` PR must run it |
| Windows/MSVC coverage ratchet | Implemented with exact commit, platform, path, size, and changed-owned-line binding | The standard Windows runner must execute successfully within available Actions quota |
| Manual deep, S1, S2, and native OpenSSH workflows | Implemented as bounded opt-in/controlled workflow contracts | Their declared self-hosted runners, hardware, evidence manifests, and independent review remain required |
| Stable release graph and artifact trust | Implemented and mutation-tested through final package/signature/publication boundaries | Production signing identities, notarization, active S1/S2 evidence, governance audit, and a real release run remain required |
| Build and CI critical-path controls | Source-complete, mutation-tested, and exercised by exact-commit cold/warm run `33593793029`; local readiness avoids a duplicate compile, quality uses a versioned compiler cache, and native packages run beside quality while staying cold | GitHub eviction, quota, rate limiting, runner variance, and longitudinal evidence remain external |
| GitHub branch/ruleset enforcement | Locally versioned; `tools/ci/github_state_audit.py` reads the real settings with GET requests only | The repository is public, so GitHub Free offers rulesets; a ruleset for `main` has been active since 2026-12-22 and is recorded in [`.github/rulesets/main.json`](../.github/rulesets/main.json); tag and train-branch rules are planned (release-train step 34) |

Authenticated inspection on 2026-08-31 found the then-latest `main` CI run stopped
before runner assignment with zero steps. GitHub reported an account payment or
Actions spending-limit prerequisite. This is classified as `external-billing`,
not a source-code test failure and not a passing run. The separate branch
protection API continues to report the private-plan upgrade/public-visibility
prerequisite. Source changes cannot legitimately hide either condition. Actions
execution subsequently became available: exact-commit PR run `33593759776` and
Linux rehearsal run `33593793029` passed on 2026-09-02. That later execution
evidence did not change the separate private-plan branch-protection limit. The
repository has since become public, which removes that plan limit; see
[GitHub settings audit](#github-settings-audit) for what is configured now.

## Workflow ownership

| Workflow | Trigger and owner |
|---|---|
| `.github/workflows/ci.yml` | PR/push policy, portable Rust quality, the native Linux UI and visual-baseline jobs, dependency security, the pull request policy, the native Windows and macOS compile checks, Linux release validation, and release-only Windows coverage |
| `.github/workflows/dependency-watch.yml` | Daily compile-free RustSec audit of `main` and bundled Windows console version check, each keeping one tracking issue; see [Dependency watch](#dependency-watch) |
| `.github/workflows/release-train.yml` | Friday plan of the weekly release train, which decides and reports, the job that opens or refreshes the release pull request when the owner turns the train on, the Saturday rehearsal of that pull request, the upgrade check of what it built, the weekly go/no-go report and a manual smoke test of the release bot App; see [Release train plan](#release-train-plan), [Release train preparation](#release-train-preparation), [Release train rehearsal](#release-train-rehearsal) and [Release train report](#release-train-report) |
| `.github/workflows/release-freeze.yml` | Tells every pull request on `main` whether it lands in the release train's freeze; reports by default, see [Release freeze check](#release-freeze-check) |
| `.github/workflows/train-pr-gate.yml` | Judges pull requests from `train/` branches only: the allowed files, generator equality and the reviewed notes; see [Release train preparation](#release-train-preparation) |
| `.github/workflows/main-policy.yml` | The Python policy suite for every commit that reaches `main`, each in its own concurrency group; see [Main policy](#main-policy) |
| `.github/workflows/runner-capacity-retry.yml` | Re-runs a finished CI, first-alpha build or release train rehearsal run whose only failures are hosted jobs that never received a runner (and the first-alpha gate that follows them), within a per-workflow attempt budget; see [Runner capacity retry](#runner-capacity-retry) |
| `.github/workflows/nightly.yml` | Deep fuzz/Miri/sanitizer/package work plus opt-in controlled native/resource/benchmark evidence, started by hand or each Thursday by the [release train](#release-train-deep-assurance) |
| `.github/workflows/performance-trend.yml` | Weekly hosted Linux run of the same-run speedup rules, with the trend history and drift check (also manual) |
| `.github/workflows/f5-openssh-assurance.yml` | Manual exact-commit controlled OpenSSH evidence |
| `.github/workflows/s1-assurance.yml` | Manual controlled native/visual/resource/accessibility evidence validation |
| `.github/workflows/s2-assurance.yml` | Manual independently reviewed performance-baseline activation |
| `.github/workflows/release.yml` | Merged internal release PR authorization through signed immutable publication |
| `.github/workflows/install-channels.yml` | Installs a published release with the one-line installers and each package-manager manifest, on changes to them, on publication and on request; publishes and submits nothing, see [package channels](PACKAGE-CHANNELS.md) |

The manual deep workflow defaults to all checks. Its `scope` input selects one
of three promises, and `test_free_plan_contract.py` freezes exactly which jobs
each one runs:

| Scope | Jobs |
|---|---|
| `all` (default) | Every job: fuzzing, Miri, sanitizers, benchmark compilation, the performance jobs, packaging and the opt-in self-hosted native checks |
| `windows-packaging` | Only the x64 and ARM64 MSI/ZIP candidates on hosted Windows runners |
| `performance` | Only the hosted Linux `performance-trend` job, plus the self-hosted `benchmarks-controlled`, `performance-controlled-windows` and `application-windows` jobs when their runner variables are set; no fuzzing, Miri, sanitizers or packaging |

The `windows-packaging` rehearsal checks CRT imports and compiled installer
branding and retains Actions artifacts; it does not publish a release or prove
clean-OS startup. The `performance` scope is the quick way to run the same-run
speedup rules and collect `trend.json` on any branch; the self-hosted jobs it
includes stay skipped, exactly as in `all`, until their
`AUTOMEXIA_*_RUNNER` repository variables are set. Every job must be assigned to
a scope on purpose, so a new job cannot silently join the cheap scopes.

## Scheduled performance trend

The manual deep workflow is the only place the performance fixes' benchmarks
used to run, and only when someone dispatched it, so nothing noticed a fix
getting lost between releases. `.github/workflows/performance-trend.yml` is one
of the three scheduled workflows in this edition (the others are the
[dependency watch](#dependency-watch) and the [release train plan](#release-train-plan)) and runs the same `perf_trend.py run`
command as the deep workflow's `performance-trend` job. It exists to answer one
question regularly: is each performance fix still doing its job?

| Property | Value |
|---|---|
| Schedule | Mondays at 04:23 UTC, plus manual dispatch on any branch |
| Cost | One hosted Linux job, about 16 minutes (the first hosted run of the same job), hard-stopped at 60 minutes: roughly 70 minutes a month of the free allowance |
| Permissions | `contents: read` and `actions: read` (to list and download the previous history); no secrets, no self-hosted runner, no write access |
| Pause | Set the repository variable `AUTOMEXIA_SCHEDULED_PERFORMANCE` to `off` (`0` also pauses it). Unset means enabled. A manual dispatch ignores the variable |
| Single flight | One run at a time, because each run reads and rewrites the history |

Each run does three things:

1. Runs the speedup rules. A rule that falls below its floor fails the run, as
   in the deep workflow (see [Performance fix evidence](TESTING.md#performance-fix-evidence)).
2. Compares each speedup with the median of the newest eight recorded runs
   (`perf_trend.py assess`). A speedup under 60% of that baseline is drift: the
   fix is still above its floor but has lost most of its margin, so the run
   fails and names the rule in the job summary and as an error annotation. A
   baseline counts for at most 50 times the rule's own floor: a ratio that far
   above its floor comes from a fast side of a few hundred nanoseconds, where
   timer resolution alone moves the ratio by a factor of two between runs on the
   same commit, so comparing it with its own median would turn noise into red
   runs. The summary's "Drift below" column shows the line each rule is judged
   against, and a fast side that became many times slower still crosses it.
   Median times are listed with the same baseline, and a median more than 25%
   above it is only a warning, because shared runners are noisy and a single
   machine generation change can move every absolute time. A baseline needs at
   least three recorded runs; until then a rule shows `collecting`.
3. Appends the run to the history when every rule passed and nothing drifted,
   and uploads it as the `performance-trend-history` artifact (90 days, one
   `history.json` of at most 52 runs). The next run downloads the newest
   unexpired one. Only runs on the default branch upload the history; a manual
   dispatch on another branch is compared with it but never recorded.

After the rules, the same job reports how long each installed shell takes to load
the shell integration and what the first recovery capture costs when the process
is cold (`tools/ci/measure_shell_startup.py` and `rio-vt/benches/capture_cold.rs`;
see [Shell integration load time](TESTING.md#shell-integration-load-time)). Those
tables are evidence in the job summary and are not part of the drift judgement.

A failing scheduled run is the alarm: GitHub notifies the person who last
changed the schedule when a scheduled run fails, so keep Actions notifications
on for that person. Because a drifted run is not recorded, the baseline keeps
describing the last good state and the run stays red every week until the
cause is fixed. When the new level is intended, or the runner image changed,
dispatch the workflow with **new_baseline** checked: it discards the recorded
history and starts again from that run.

Limits to know about:

- The history lives in an artifact, not in the repository. If no run uploads one
  for 90 days (the workflow was paused, or GitHub disabled the schedule of a public
  repository after 60 days without activity), the next run finds none and starts a new
  baseline; that run says so in its summary. A history that is missing, too
  large, or fails validation is never trusted: the run names the problem and
  starts a new baseline.
- The speedup rules cover only the fixes listed in
  `tests/fixtures/performance/trend-rules-v1.json`. Idle CPU, startup time and
  frame pacing still need controlled hardware.
- Hosted runners vary. The drift test therefore compares speedups measured side
  by side in one process, never absolute times, and it needs a large drop.

All workflows default to read-only contents. External Actions must use a
reviewed repository and a full lowercase 40-character commit. Only the final
publication job receives `contents: write`; signing credentials stay in their
dedicated jobs.

## Dependency watch

A crate can be yanked, or a RustSec advisory published, at any time without a
change in this repository. The `Dependency security` job in `ci.yml` audits the
live registry state, so one such event fails that job on every open pull request
at once, whatever the pull request changed. It has happened twice: `wide` 1.6.0
(see [Security debt](SECURITY-DEBT.md)) and `owned_ttf_parser` 0.25.1.

`dependency-watch.yml` runs the same `cargo audit --deny warnings` against the
default branch once a day and on manual dispatch, so the failure is reported
before a pull request meets it:

- It keeps at most one open tracking issue. The first failing run opens it, each
  later failing run refreshes it instead of adding another, and the first
  passing run closes it. The issue lists the audit output and the usual
  remedies: update a yanked crate with `cargo update -p <crate> --precise
  <version>` and move its Cargo Vet exemption, or record a reviewed exception in
  `.cargo/audit.toml`, `deny.toml` and `docs/SECURITY-DEBT.md`.
- A failing audit is retried once after a minute, so a short advisory-database
  or registry outage does not open an issue.
- It compiles nothing and installs no Rust toolchain: it downloads the same
  pinned `cargo-audit` binary as `ci.yml`. A run takes about two minutes of
  hosted Linux time. The fuzz and sanitizer work has no schedule of its own; the
  [release train](#release-train-deep-assurance) starts it once a week.
- A pull request that changes the workflow file runs the audit once without
  touching any issue, so the workflow is exercised before it reaches `main`.
- Setting the repository variable `AUTOMEXIA_DEPENDENCY_WATCH` to `off` skips the
  job. Removing the variable turns it back on.

The audit covers RustSec only. Cargo Deny and Cargo Vet stay in the
pull-request job: Cargo Vet reads only the lockfile and the repository's own
records, and Cargo Deny reads the same advisory database, so an advisory shows
up in the watch first. A difference between the two ignore lists would still show
first on a pull request.

The same run also compares the bundled Windows console version in
`packaging/windows/conpty-runtime.json` with the newest stable release of
`Microsoft.Windows.Console.ConPTY` on NuGet, because Windows Update never
patches a bundled copy. When the pinned version is older it adds a warning
annotation and keeps one issue, "Dependency watch: a newer Windows console is
available", which closes itself once the pin is current. That issue does not
hold a release. To update the console:

1. Download the new package and set its version, URL and SHA-256 and each
   member's size and SHA-256 in `packaging/windows/conpty-runtime.json`, then
   update the pinned values in `tools/ci/test_windows_conpty_runtime.py`.
2. Compare the package hash with NuGet's catalog and read Microsoft Terminal's
   security notes; record both in
   [ADR 0082](adr/0082-pinned-windows-console-runtime.md).
3. Open a pull request. The `Windows compile check` verifies Microsoft's
   signatures, runs the console tests beside the new runtime and, because the
   pin changed, the table transport test.

`check_free_plan_contract.py` and its mutation tests freeze the boundary: it is
one of the three workflows allowed to run on a schedule (the others are the
performance trend and the release train), it runs exactly once a day, it keeps the off switch and the pull-request exception, it may write only its
tracking issue, and it must stay compile-free.

## Release train plan

`.github/workflows/release-train.yml` is the third scheduled workflow. Its plan job only
decides and reports: every Friday it checks out the code that runs and
the head of the default branch, runs `release_train.py collect` and `plan`, writes the
week's decision to the job summary and keeps `state.json` and `train-plan.json` in the
`train-plan` artifact. It creates no branch, pull request, issue, tag or release; the
prepare job described below does that, and only when the owner turns the train on. The
decision rules are described in the [release train runbook](RELEASE-TRAIN.md#skip-rules).

| Property | Value |
|---|---|
| Schedule | Thursdays (preview) and Fridays at 14:41 UTC, the [deep assurance](#release-train-deep-assurance) start on Thursdays at 18:37 UTC, plus manual dispatch and a dry run for pull requests that change the workflow or the tool |
| Cost | One hosted Linux job of a few minutes, hard-stopped at 10 minutes |
| Permissions | `contents`, `actions`, `checks`, `issues` and `pull-requests`, all read-only; no secrets in the plan job, no write access anywhere |
| Off switch | The repository variable `AUTOMEXIA_RELEASE_TRAIN`. A scheduled run acts only when it is `plan-only` or `on`; unset, `off` or anything else does nothing. A manual dispatch always runs, and a pull request from this repository runs the same plan against the live repository |
| Owner marks | The repository variable `AUTOMEXIA_TRAIN_SKIP` names the ISO weeks to skip, such as `2026-W52`, or is `off` to pause every train |
| Single flight | One plan, preparation or smoke run at a time in the `release-train-plan` group, never cancelled; rehearsals queue in their own group |

A manual dispatch takes three inputs: `mode` (`plan`, `prepare`, `rehearse` or `smoke`),
`version` (the run fails unless the plan prepares exactly that version; with `rehearse`
it names the release pull request to rehearse) and `now` (plan only;
decide as if it were that UTC time, which is how a week is simulated). Every
value a person types reaches the shell through the environment.

The `smoke` mode checks the release bot App without changing anything. Its job is the
only one in the repository that uses a GitHub environment, `release-prepare`, and the
only one that can read the App's private key. It says `App not configured` and
succeeds when the repository variable `AUTOMEXIA_RELEASE_APP_CLIENT_ID` is not set;
otherwise it mints a one-hour token for this repository with only the Administration
read permission, runs the settings audit with it and passes only when the
administration-only settings were readable.

`check_free_plan_contract.py` and its mutation tests freeze the boundary: the exact
cron lines, the triggers, the paths of the pull request trigger, the off switch and the
fork exclusion, the permissions of both jobs, the absence of any write permission, the
single environment and the single secret in the smoke job, and the rule that no other
workflow may use an environment. A later step that adds a cron line or a job changes
the reviewed values in the same pull request.

## Release train preparation

With `AUTOMEXIA_RELEASE_TRAIN` set to `on`, the workflow's `prepare` job acts on a
`prepare` decision: it runs `train_prepare.py publish` from the code checkout against
the commit the plan was made from and opens or refreshes the one release pull request
(see the [runbook](RELEASE-TRAIN.md)). A manual dispatch with `mode` set to `prepare`
does the same after planning, and refuses a simulated clock.

| Property | Value |
|---|---|
| Runs when | The plan says `prepare`, and either a scheduled run with the variable `on` or a manual `prepare` dispatch without `now`; never for a pull request |
| Cost | One hosted Linux job of a few minutes, hard-stopped at 15 minutes, in the same `release-train-plan` single-flight group |
| Token | A one-hour GitHub App token for this repository with Contents, Pull requests and Issues write and nothing else, minted from the key in the `release-prepare` environment |
| Writes | One commit on `train/<version>` through the Git Data API, one pull request, one label; the client allows no other path and no merge, tag, release or workflow change |
| Idempotence | The same plan, fragments and parent produce the same tree; a second run writes no commit, reference update or pull request edit |
| Safety | A moved default branch stops the run before any write; a pull request closed during its week and a branch with foreign commits are left alone; a missing App fails the job loudly |
| Evidence | The `train-prepare` artifact and the job summary name the base, the tree and every action taken |

`.github/workflows/train-pr-gate.yml` runs two jobs for pull requests from a `train/`
branch of this repository and is skipped for every other pull request. Both read the pull
request as data with read-only permissions, from tools in a trusted checkout of the base
commit, so a pull request cannot change the check that judges it. `Train pull request
gate` rejects any changed path outside the preparation, then recomputes the version bump
and the assembled changelog from the commit the branch was cut from and requires byte
equality, so a default branch that moved after the cut does not fail it. `Release notes
reviewed` runs `release_notes.py check` without `--allow-draft`.

`check_free_plan_contract.py` and its mutation tests freeze both workflows: the jobs
and their order, the prepare job's condition, its three write permissions and no others,
the single environment and secret in the smoke and prepare jobs, the trusted checkout and
the read-only, secret-free shape of the gate. `test_train_prepare.py` drives the
publisher against an in-memory GitHub that applies the same path allowlist as the real
client; `test_train_gate.py` checks every refusal over directories and over real git
history.

## Release train rehearsal

On Saturdays at 05:43 UTC with `AUTOMEXIA_RELEASE_TRAIN` set to `on`, and on a manual
`rehearse` dispatch from `main`, three jobs rehearse the open release pull request (see
the [runbook](RELEASE-TRAIN.md)). `Decide the Saturday rehearsal` reads the pull request,
how far its branch is behind `main` and its `Train pull request gate` check, and hands
on a shape-checked version and commit only when the answer is yes. `Rehearsal` calls
`first-alpha.yml` with `mode: rehearsal` for that commit. `Record the rehearsal on the
train issue` runs after every outcome and writes one comment on the week's train issue.

The candidate has not merged, and a scheduled run can only start on `main`, so
`first_alpha.py` accepts one more way in: a rehearsal called from the tip of `main` whose
`commit` is the tip of the `train/<version>` branch of the version that commit carries.
The workflow reads that version from a checkout of the candidate, not from `main`, and
every build, test and native QA job checks out the candidate. A release, a different
caller, a different branch or a stale tip is refused.

| Property | Value |
|---|---|
| Runs when | The variable is `on` on the Saturday cron, or a manual `rehearse` dispatch from `main`; never for a pull request |
| Cost | The full first-alpha build, verification and reproducibility matrix on hosted runners |
| Permissions | Read-only, except `issues: write` in the record job for its one comment and the issue that holds it; no secrets, no environment, no publication |
| Single flight | One rehearsal at a time in the `release-train-rehearsal` group, never cancelled |
| Evidence | The `train-rehearsal-decision` artifact, the job summaries, the run's `rehearsal-evidence-<version>` artifact and the comment on the train issue |

The contract freezes the job that calls the rehearsal byte for byte, the condition of
every job, the three read permissions of the decision, the record job's one write and the
absence of secrets. `test_train_rehearsal.py` drives the decision and the comment against
an in-memory GitHub with the same path allowlist as the real client.

## Release train deep assurance

`nightly.yml` keeps no schedule of its own. On Thursdays at 18:37 UTC the release train's
`Start the weekly deep assurance` job starts it on the default branch with scope `all`, so
every schedule of the train is in one file and the go/no-go report finds a result of the
week. The deep assurance runs as its own workflow: it holds up no train run, it can be
re-run on its own, and a manual run counts the same. Jobs that need self-hosted hardware
are skipped unless their repository variables are set.

| Property | Value |
|---|---|
| Runs when | The Thursday cron, with `AUTOMEXIA_RELEASE_TRAIN` set to `on` and `AUTOMEXIA_TRAIN_DEEP` not `off` |
| Cost | The hosted jobs of the deep assurance, several runner hours a week |
| Permissions | `actions: write` for this one job, which only starts `nightly.yml` |
| Result | The deep assurance row of the report: green within eight days, a warning for alphas and required for stable releases |

The contract freezes the whole job, so its one write can only start that workflow on the
default branch, and still refuses a schedule in `nightly.yml`.

## Release train upgrade check

After a rehearsal that succeeded, `Upgrade check inputs` downloads its bundle and the
newest published release older than the candidate, verifies that release's signature with
the public release key and every package against its `SHA256SUMS`, and lays the portable
packages out per platform. `Upgrade check` then runs `tools/ci/config_roundtrip.py run` on
Linux, Windows and macOS. Each job runs the two releases' executables with a throwaway
home and configuration directory and without tokens in their environment (see the
[runbook](RELEASE-TRAIN.md)).

| Property | Value |
|---|---|
| Runs when | After a successful rehearsal of the train |
| Cost | One Linux job of a few minutes and one short job on each of the three standard hosted runners, hard-stopped at 15 and 20 minutes |
| Permissions | `contents` and `actions` read; no secrets, no write of any kind |
| Modes | `warn` (default) reports and never fails or stops a release; `block` when `AUTOMEXIA_UPGRADE_GATE` is `block` |
| Evidence | The `upgrade-result-<platform>` artifacts, the job summaries and the upgrade row of the report |

The contract freezes both jobs' dependencies, conditions, runners, read-only permissions
and that the tool runs from the default branch's checkout, with only the fixtures coming
from the candidate. `test_config_roundtrip.py` drives the choice of the previous release,
the verification, the extraction and every check with in-memory releases.

## Release train report

The `report` job builds the week's go/no-go report after the plan (and the release pull
request when one was opened) and after the rehearsal, with its own fresh collection of the
repository facts. It runs `train_report.py publish` from the code checkout, which writes the
report into the train issue, or only into the job summary and the `train-report` artifact
when it may not write.

| Property | Value |
|---|---|
| Runs when | After a plan or a decided rehearsal; never for a pull request |
| Writes | With the variable `on` on a schedule, or on a dispatch without `now`: the issue of the week, its comment naming the release pull request, missing labels, and closing the train's own finished issues. Otherwise nothing |
| Permissions | `contents`, `actions`, `checks` and `pull-requests` read, `issues` write; no secrets |
| Idempotence | A second run with the same facts writes nothing; a person's text outside the markers is kept; broken markers stop the run |
| Missing data | Shown as unknown or not run; a blocking row that is not a pass makes the decision no-go |

The contract freezes the job's condition, its write condition, the dry-run switch, its
permissions and that the tools run from the code checkout. `test_train_report.py` covers
every row, the decision, the page against golden files and the writes against an in-memory
GitHub with the same path allowlist as the real client.

The report also reads the releases, the merged pull requests, the incident and train issues,
the runs of the release build and of CI on `main`, and the open issues, for its
[delivery metrics](RELEASE-TRAIN.md#delivery-metrics). These are bounded, read-only requests
within the permissions above. A failed read is shown in the report and changes no decision.
`test_release_metrics.py` holds one test for each definition.

## Release freeze check

`.github/workflows/release-freeze.yml` runs on the pull request events that can change the
answer (opened, synchronize, reopened, labeled, unlabeled, ready for review), with the
tool from the base commit. It reads the event file, the week's train issue and release pull
request and, for the pipeline freeze, the changed file names. It writes nothing.

| Property | Value |
|---|---|
| Cost | One hosted Linux job of seconds, hard-stopped at 5 minutes |
| Permissions | `contents`, `issues` and `pull-requests` read; no secrets |
| Off switch | `AUTOMEXIA_FREEZE_MODE=off`; a freeze also needs `AUTOMEXIA_RELEASE_TRAIN=on` |
| Modes | `report` (default) never fails; `enforce` fails a frozen pull request and fails closed when GitHub cannot be read |

The contract freezes its triggers, permissions, the base-commit checkout, the event-file
input and the absence of any write, secret or pull request code. `test_train_freeze.py`
covers every window edge, every way a train freezes nothing, the override, the file and
pull request paging and both modes against an in-memory GitHub.

## Main policy

`ci.yml` gives every commit on `main` its own concurrency group, so a newer
merge never cancels the run that retests an older one. Pull requests keep one
group each, and a newer push replaces the running check. Before this, `main`
shared one group: GitHub kept only the newest pending run, so when merges landed
close together the older commits were never retested. On 2026-12-11 five of the
seven commits around the command-count failure had no completed run.

`main-policy.yml` reports the most common failure of this kind early, because it
needs only a hosted Linux runner. It runs on every push to `main` in a
concurrency group named for the commit, and it executes the same Python policy
commands as the `Repository and workflow policy` job in `ci.yml`: the Action pin
check, the free-plan contract, the assurance policies, `validate_repository.py`
and the complete `tools/ci` unittest suite. It leaves out the steps that download
tools (actionlint, zizmor, Semgrep) and everything that compiles; the full CI run
covers those.

- A red run is attached to the commit that caused it, so the culprit is the commit
  shown, not the next pull request to fail.
- It compiles nothing and installs only the pinned PyYAML. Expect about three
  minutes of hosted Linux time per commit that reaches `main`.
- A pull request that changes the workflow file runs it once, so the workflow is
  exercised before it reaches `main`. Manual dispatch is also available.
- Setting the repository variable `AUTOMEXIA_MAIN_POLICY` to `off` skips the job.
  Removing the variable turns it back on.
- `test_main_policy_matches_the_policy_steps_of_ci` fails if the workflow runs a
  command that the policy job in `ci.yml` does not, so the two cannot drift.
  `check_free_plan_contract.py` freezes the rest: push-to-`main` only, one job,
  a concurrency group per commit that cancels nothing on `main`, read-only
  permissions, no secrets, and compile-free.

## Release build memory

The release profile links with fat link-time optimization and one code generation
unit. On Linux, the first-alpha build and cold-build jobs add 8 GiB of swap first,
because that link outgrows the 16 GiB of a hosted runner, which then stops with a
shutdown signal and no compiler error. The step removes preinstalled SDKs the
build does not use to make room, and prints the memory and disk it left. It
changes only the throwaway runner, not the binaries.

The release profile keeps line tables, not full debug data. With full data the
same link also ran out of memory on the hosted Windows x86_64 runner, which
reports `rustc-LLVM ERROR: out of memory`. No symbol file is published.

The same build needs up to 89 minutes on a hosted Apple Silicon runner, so each
build job may run for 150 minutes before it is retired as hung.

On Windows, the release link writes its debug database with 8 KiB pages. With the
default 4 KiB pages the database can pass 4 GiB and the link fails with LNK1140.
The database is not shipped.

## Runner capacity retry

GitHub sometimes has no free hosted macOS arm64 runner. The `macOS compile
check` job then waits about 15 minutes, ends as `cancelled` with no steps and no
runner, and carries the failure annotation "The job was not acquired by Runner of
type hosted even after multiple attempts". On 2026-12-17 and 2026-12-18 five of
the six failed `ci.yml` runs lost their macOS runner this way, and in three of
them it was the only failure; one of those had already used a second attempt.
Nothing was compiled, so the red check says nothing about the change, yet it
stayed red until someone re-ran it by hand.

A running workflow cannot re-run itself, so `runner-capacity-retry.yml` reacts to
the finished `CI` run, the finished `First alpha release` build and the finished
`Release train` run, and `tools/ci/retry_unacquired_jobs.py` makes the decision.
It re-runs the failed jobs of that run only when all of these hold:

- the workflow is on the reviewed allow-list (`.github/workflows/ci.yml`,
  `.github/workflows/first-alpha.yml` and `.github/workflows/release-train.yml`;
  the owner's publication step, the stable release and every other workflow are
  never re-run automatically) and the run came from this repository, so a fork's
  run is left for a maintainer;
- the run finished as `failure` or `cancelled` and has fewer attempts than its
  workflow's budget: three for `CI` (the original attempt plus at most two
  automatic re-runs), five for the first-alpha build, whose six macOS jobs run
  for hours and lost a runner in three of the four attempts of the first proof
  run on 2026-12-21, and three for the release train;
- every job that did not succeed or skip is `cancelled` or `failed`, ran no step,
  never held a runner, and has a failure-level annotation containing the
  signature above. The GitHub notice "jobs targeting macOS arm64 runners may
  experience longer queue times" is not that signature;
- a `CI` run is still for the commit its branch points at. Runs of one pull
  request share a concurrency group, so re-running an older commit's run cancels
  the run for the newer commit. A moved or deleted branch is left alone. The
  release build and release train keep their retries when the default branch
  moves on during their long runs.

One job that did run and did not pass therefore prevents the re-run, and so does
a job cancelled by a newer push or by a person, because neither carries the
annotation. A real test, policy or compile failure is never retried or hidden;
the job list is also refused when it is truncated.

The first-alpha build has one more kind of job: `Require every first-alpha
platform and quality gate` and, in a rehearsal, `Record rehearsal evidence` run
even when a job they wait for did not run, and then fail only because of it. When
at least one job never received a runner, these two named jobs may be among the
failures; they are re-run with it and are never the reason for the retry. On
their own, with any other job that did run and fail, or in any other workflow,
they are an ordinary failure and prevent the re-run. The train's Saturday
rehearsal is the same build called as a reusable workflow, so there the two names
carry the `Rehearsal / ` prefix. If a gate fails again for a real reason, the
next attempt stops the retry, and the attempt budget bounds the cost either way.
The re-run builds and signs the same commit with the same
secret as the first attempt and never publishes: publication stays the owner's
separate step. Of the release train's jobs, only the `Rehearsal / ` and
`Upgrade check` ones are ever re-run: they only read. A lost runner in any other
job leaves the whole run alone, because those jobs write to the repository and
have their own schedule. Each decision is printed as one
JSON line and added to the job summary, including why a run was not re-run.

- The workflow checks out only the default branch and calls the Actions API. It
  never checks out, downloads or executes pull request code and has no secrets.
  Its permissions are `actions: write` (to re-run), `checks: read` (to read the
  annotation) and `contents: read`. `workflow_run` is the one trigger zizmor
  reports as dangerous, so the checker allows exactly one reviewed
  `zizmor: ignore[dangerous-triggers]` comment, on that trigger, and rejects
  `ref`, `repository`, artifact, cache and secret use.
- The cost is bounded: each automatic attempt waits at most the same 15 minutes for
  a runner, so a `CI` run that never gets a macOS runner stops after three
  attempts, a first-alpha run after five and a release train run after three,
  with the failure still visible. A
  `CI` run that does get one finishes in about four minutes. A macOS job that
  eventually runs bills the same as a first try, and a first-alpha re-run repeats
  only the failed jobs and the jobs that wait for them.
- Setting the repository variable `AUTOMEXIA_CI_CAPACITY_RETRY` to `off` skips the
  workflow; removing the variable turns it back on.
- Manual dispatch with a `CI`, first-alpha or release train `run_id` reports the
  decision for any run without changing anything. Tick `apply` to let it re-run. This is also the way to check
  the behavior after a change, because a `workflow_run` workflow cannot run from
  a pull request: GitHub uses the copy on the default branch.
- `test_retry_unacquired_jobs.py` pins the decision with the real API shapes of a
  capacity failure: re-run, mixed failure, newer-push cancellation, notice-only
  annotation, attempt budget per workflow, fork, other workflow, truncated list,
  malformed input and API failure, a newer or deleted branch head, and for the first-alpha build the aggregate
  gate that follows a lost runner, the same gate on its own, beside a real
  failure, or in `CI`, and for the release train which jobs may be re-run.
  `check_free_plan_contract.py` freezes the three-workflow trigger, the three
  workflow names, permissions, off switch, `APPLY` rule, timeout,
  single job, and the absence of pull request code, secrets, and compilation.

The 15-minute wait and the notice are GitHub's, so this does not make a missing
runner available; it removes the manual step and the unread red check. A pull
request whose macOS job still fails after three attempts, a release build that
still fails after five, a train rehearsal that still fails after three, or a run
from a fork, needs **Re-run failed jobs** from
the Checks tab after capacity returns. Do not merge it with that job red and
never treat the cancellation as a pass.

## Build performance and artifact isolation

`rust-toolchain.toml` is the stable compiler authority. The CI, Linux Early
Access, stable-release and manual-deep workflows select that exact version with
`RUSTUP_TOOLCHAIN`, which also controls Cargo's Rustup proxy. Installation steps
report `rustc --version` without changing the runner's global default. Reviewed
explicit nightly commands remain separate. The free-plan checker rejects
selection drift, duplicate or nested selectors, floating/invalid pins and a
legacy `rust-toolchain` file that would compete with the canonical file.
This follows [Rustup's override precedence](https://rust-lang.github.io/rustup/overrides.html).

`cargo ready` and `cargo xtask ci` run repository policy, metadata, formatting,
warning-denied all-target/all-feature Clippy, workspace tests, dependency
policy, shell checks, and smoke validation. They no longer run a standalone
workspace `cargo check` immediately before Clippy compiles the same graph.
`cargo xtask check` retains the explicit Cargo check for focused contributor
use. The local gate still uses a fresh bounded target and removes it on exit.

Ordinary and Linux-release quality jobs install sccache v0.16.0 through the
reviewed Mozilla Action pinned at commit
`fc920bf0ec8de6ee65d409111f7ec508035751ba`. The Action verifies its release
download; Automexia derives the `automexia-rust-1.96.1-v2` cache
generation from `RUSTUP_TOOLCHAIN` and reports cache statistics. Cache misses, eviction, and service
limits degrade only performance. `cargo clean` remains between Clippy and
Nextest to bound the runner filesystem.

The ordinary Linux CI runs as three parallel jobs, each on its own runner:

| Job | What it owns |
|---|---|
| `Rust quality and tests` (`quality`) | Pinned-toolchain and MSRV checks, formatting, Clippy, the isolated terminal-core feature builds, Nextest, the QA runner mutations, the Loom model, documentation tests, and the shell and SSH regressions |
| `Native Linux UI and image rendering` (`native-ui`) | The image-rendering regression, then the all-feature application driven under X11 and Wayland (sessions, defaults, saved opacity, reset and restart) and the drop-down window shown and hidden by its system-wide key under X11 |
| `Linux visual baseline` (`visual-baseline`) | The reviewed raster baseline comparison and the visual comparison reports |

They used to be steps of one job that took 66 to 68 minutes end to end, so the
longest of them now sets the wall-clock time instead of their sum. No step was
removed, reordered within its group, or given a looser limit. Each job installs
the same toolchain and native packages, sizes its own parallelism, initializes
its own compiler-cache generation and restores the same lockfile-bound caches;
the free-plan checker holds all three to the same resource envelope and rejects
a missing or shared copy. `release-candidate-coverage` waits for all three, and
`repository-protection.json` lists each job name as a required check.

The `quality` and `visual-baseline` jobs keep the 120-minute limit and
`native-ui` has 60 minutes. Each built-in theme adds scenes to the reviewed
visual baseline, which is why that job keeps the generous limit: with eight
themes the visual step took about 20 minutes, and an earlier 90-minute limit on
the single job cancelled it in its final cleanup after every step had passed.
The platform-coverage check pins the `quality` limit. The artifacts keep their
reviewer-facing names: `visual-regression-reports` and
`visual-regression-candidates` come from the visual job, and the X11 and Wayland
session captures are now `native-linux-ui-reports`.

The setup step appends the cache generation to `GITHUB_ENV` before sccache
starts. A job-level `env` expression cannot reference the `env` context;
[GitHub's environment-file mechanism](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-commands#setting-an-environment-variable)
shares the computed value with subsequent steps. Actionlint validates the actual
workflow syntax; native Linux Bash tests execute both initializer lines and
verify exact output while preserving preexisting environment-file content.

The current [compiler identity contract](adr/0053-effective-rust-toolchain-identity.md)
also verifies the repository pin and independently checks the declared MSRV.
The historical timings below belong to their recorded commits; they are not
verification or performance measurements of a later compiler-policy change.

Compiler-policy jobs select Python 3.12 before using the standard-library TOML
parser, including native Ubuntu 22.04 package jobs. Action trust and workflow
mutation tests reject missing, skipped, reordered or unreviewed setup.

The full-history secret audit retains six reviewed historical false-positive
fingerprints in `.gitleaksignore`: ordinary instruction prose, literal test
data, and inherited upstream configuration explicitly marked as a public search
key. Each exception binds one commit, file, rule and line. No entire file, rule,
commit or secret value is exempted. Repository policy rejects changed, duplicate
or additional fingerprints; real scanner tests require new generic-key and
token findings in every affected path. Historical exceptions are retained only
while those immutable history findings remain; new findings need independent
review and must not inherit these exemptions. Raw matching values are not
included in documentation or reports.

Release package jobs use the shared, lockfile-bound Cargo source cache but never
the compiler cache or `target`. They remain native cold builds of the exact
source.

On exact implementation commit
`b38f0e884aa7dd1d7bd05adba6853218ffb98fb2`, credential-free rehearsal run
`33593793029` passed twice. The cold-cache attempt took 25m56s end to end and
reported 185 compiler-cache hits, 1,127 misses, and no errors. The warm attempt
took 15m01s, reported 1,308 hits, 4 misses, and no errors, and retained both
cache-free native package sets. Against pre-change run `33581137496` at 37m11s,
those bounded observations are 30.3% and 59.6% shorter. They are exact-run
evidence, not a guarantee for later hosted-runner or dependency conditions.
The independent ordinary PR quality/test job in run `33593759776` also passed
twice: 38m20s with 474 hits and 1,681 misses, then 13m44s with 2,153 hits and
2 misses. Both attempts reported no cache errors; the exact warm reduction was
64.2%.

### Runner-sized parallelism

The first step of each ordinary Linux quality job runs
`tools/ci/runner_resources.py`, which measures the CPUs and memory the job
actually received, including any container quota, and appends
`CARGO_BUILD_JOBS` and `NEXTEST_TEST_THREADS` to the job environment. The rule
is the same on every runner:

| Quantity | Value |
|---|---|
| Test threads | `CPUs - 1`, at least 1, at most 8; one CPU stays free for the runner service so a saturated job cannot lose its heartbeat |
| Cargo build jobs | the smaller of `CPUs - 1` and `memory GiB / 5` (rounded down), at least 1, at most 8; each concurrent rustc and linker of the all-feature graph needs memory as well as a CPU |
| Unreadable CPU count or memory | one build job, and one test thread when the CPU count is unknown; never a guess |

The 2-CPU/8-GiB private-runner envelope that once lost runner communication
therefore still resolves to one build job and one test thread; only larger
runners use their extra capacity. A 4-CPU/16-GiB public-repository runner
resolves to three of each. The step prints the measured CPUs, memory, and chosen
values as one JSON line, so every run records which envelope it executed in.

The repository variables `AUTOMEXIA_CI_BUILD_JOBS` and
`AUTOMEXIA_CI_TEST_THREADS` (Settings, Secrets and variables, Actions,
Variables) replace the measured value with a whole number from 1 to 8. They are
the documented reversal: set both to `1` to restore the previous fixed
behavior without a code change, and delete them to return to measuring. An
unset or empty variable means no override, and a malformed value fails the step
instead of being ignored. The workflow itself must not assign either
environment name; the free-plan checker rejects a fixed value, a missing or
duplicated sizing step, and a sizing step placed after the first Rust command.

The visual baseline job uses the same measured value. It passes
`--jobs "$NEXTEST_TEST_THREADS"` to `tools/ci/visual_quality.py`, which runs the
independent capture tests, and then the per-capture image comparisons, that many
at a time. Before this each of the 31 capture tests (about nine minutes in all
at their reported times) and each of 1,063 comparisons ran alone. The tool's
own process owner serves one command per Python process, so each worker is a
separate process that owns its own commands. A failure stops new work, lets the
running tests finish under their own four-minute deadlines, and reports the
failure with the lowest index, never whichever finished first. Evidence order,
the log order and the 45-minute campaign ceiling are unchanged, and `--jobs`
defaults to one, which is also what a two-CPU runner resolves to and what the
native macOS and Windows visual jobs keep. Every run now prints and records
`Visual stage seconds` (build, capture, seal, compare) in `summary.json`, so a
slow run shows which stage grew instead of one opaque step time. For the capture
and compare stages the line also carries `-busy` (the summed wall seconds of the
individual commands, so busy divided by the stage time is the concurrency
reached), `-cpu` (the CPU seconds those commands and their children used, where
the platform reports it, so cpu divided by busy is the cores each command used)
and `-steal` (seconds Linux says the hypervisor took from the machine during the
stage), which separate a slow command from a starved runner. The job builds the
comparator (`xtask`) with `CARGO_PROFILE_DEV_OPT_LEVEL=2`: it decodes and diffs
over a thousand image pairs, and its verdicts are integer pixel comparisons that
do not depend on the optimization level.

Nextest's `ci` profile keeps `retries = 1` with `flaky-result = "fail"`, so a
test that only passes on retry still fails the job. Raising parallelism cannot
therefore hide an order- or load-dependent test: it surfaces as a failure that
names the test, and the override above is the quick way to separate a
parallelism effect from an ordinary regression.

## Dead-code allowances

`allow(dead_code)` and `allow(unused)` switch off the compiler's list of code
that nothing uses, so each one has to say why:

```rust
#[allow(dead_code, reason = "only the Windows back end reads this")]
```

`tools/ci/check_dead_code.py`, part of the repository validator, fails on an
allowance without a reason. Vendored crates under `third-party/` are exempt.
Before adding one, delete the unused code or gate it with `cfg` if only some
builds use it. A reason that says "unused by every build" marks code that can be
deleted with the next change to its owner.

## Moved source files

Many checks and contracts name a source file by path, so moving code used to mean
editing every one of those lists. Instead, record a move once in
[`tools/ci/source-map.toml`](../tools/ci/source-map.toml):

```toml
[moved]
"old-crate/src/path.rs" = "shared-crate/src/path.rs"
```

The left side stays the file's name in the checks and contracts, and the right
side is where it is now. Cargo and `rustc` do not read this file, so update `mod`
declarations and manifests as usual. The map only follows `.rs` files.

`validate_repository.py` rejects an entry whose new file is missing, whose old
path still holds a file, that chains two moves, or that points two names at one
file. A recorded move needs Python 3.12 or newer, which the hosted runners use.

A new or changed script follows moves when it takes the checkout root from
`tools/ci/source_map.py`:

- take `REPOSITORY`, or `SourceTree.at(...)`, as the root, then join names onto
  it as usual;
- pass a file found by listing a directory through `logical_name` or
  `logical_path` before comparing it with a checked name;
- use `find` instead of `glob` for a naming convention, and `copy_tree` to copy
  sources into a test fixture.

`test_source_map.py` moves five referenced files in a temporary copy, changes
only the map and runs the repository checks on it. It also rejects a script that
names a source file and builds its own root. Checks that look for particular text
inside a file still need that text, wherever the file is.

## Checker and mutation ownership

- `.github/scripts/check_action_pins.py` bounds workflow count/bytes, rejects
  linked files, mutable refs, Docker actions, and unreviewed repositories.
  `tools/ci/test_action_pins.py` mutates every branch.
- `.github/scripts/check_free_plan_contract.py` freezes the seven-workflow
  inventory, excludes paid-only private features, and permits a standard hosted
  Windows or macOS runner only for `release-candidate-coverage` (Windows),
  `windows-compile` and `macos-compile`, each on its recorded runner. For the
  two compile jobs it freezes the runner, timeout, permissions, locked native
  command and unconditional trigger. It also freezes the
  checksum-pinned ShellCheck installation and explicit actionlint integration so
  workflow shell diagnostics cannot disappear on a contributor platform.
- `tools/ci/check_dependabot_pins.py` reads every `Cargo.toml` and keeps the
  Cargo `ignore` list in `.github/dependabot.yml` equal to the set of exact
  `=x.y.z` pins; `tools/ci/test_dependabot_pins.py` covers every manifest shape,
  both directions of drift and malformed or limited ignore entries.
- `tools/ci/check_platform_coverage.py` parses workflow YAML and validates job
  graphs, permissions, timeouts, runners, evidence environments, signing,
  packaging, and final publication dependencies. Its mutation suite removes or
  weakens each critical edge.
- `tools/ci/check_coverage.py` accepts only bounded regular LCOV/baseline files,
  normalizes source identities against the checkout, rejects traversal and
  malformed records, and independently evaluates global and changed-owned-line
  thresholds. Its atomic summary contains counts, percentages, and at most 64
  sorted repository-relative uncovered line identities with an exact total and
  truncation flag, never source content.
- `.github/scripts/build_release_manifest.py` accepts exactly 11 package slots
  and, during finalization, exactly the named SPDX and CycloneDX documents. It
  rejects duplicates, extras, links, partial identities, resource excess, copy
  changes, and non-atomic manifest targets.
- `tools/ci/check_vendored_licenses.py` performs a bounded no-follow notice and
  incompatible-license scan with direct hard-link and limit mutations.
- `tools/ci/repository_protection.py`, `release_trust.py`, `stable_release.py`,
  `s1_assurance.py`, `performance_assurance.py`, and
  `github_free_assurance.py` remain the typed policy/evidence owners for their
  respective external boundaries.

The hosted policy job and explicitly invoked local assurance profile both run
actionlint 1.7.12 with an explicit checksum-pinned ShellCheck 0.11.0 path. The
local pre-push hook is dormant and does not invoke this profile. The full Python
policy layer also runs:

```text
python -m unittest discover -s tools/ci -p "test_*.py"
```

That semantic discovery command prevents new mutation suites from being left
out of a hand-maintained list. Platform-specific `.ps1`, shell, native GUI,
hardware, fuzz, sanitizer, and packaging tests remain explicit because their
environments are not portable Python unit-test environments.

The documentation coverage suite keeps an explicit, reviewed set of top-level
`automexia` commands so a parser regression cannot silently shrink both the
source registry and the documented inventory. The expected command count is
derived from that reviewed set, so adding a command means adding it to the set
once rather than also editing a separate number. When the set and the source
differ, the failure names the commands that are new and the ones that went
missing, and says which file to edit.

Policy tests must not pin an exact count of something a checker discovers, such
as CLI flags, benchmarks, fuzz targets or feature entries. Two pull requests that
each add one item pass on their own base, both edit the same number to the same
value, and merge without a conflict into a count that is one short, so `main`
fails although neither pull request did. Use a floor (`assertGreaterEqual`) to
catch discovery shrinking, compare an explicit reviewed set, or derive the
expectation from that set. The checker itself already requires evidence or
documentation for every item it finds, so growth is reviewed there. Exact counts
remain appropriate for a frozen, accepted contract that only changes by a
deliberate contract revision.

The ordinary Rust job preserves complete all-feature Clippy, Nextest, and
documentation coverage within the standard GitHub-hosted Linux runner. For this
public repository that runner provides 4 CPUs, 16 GiB of memory, and 14 GB of
storage; a private repository's standard runner provides 2 CPUs and 8 GiB. The job
disables disposable dev/test debug information and removes Clippy artifacts
before the separate all-feature test build, and it sizes its Cargo build jobs
and Nextest threads from the runner it actually received (see
[Runner-sized parallelism](#runner-sized-parallelism)). The free-plan checker
and mutation suite reject weakened limits, missing cleanup, and cleanup
reordered outside the Clippy-to-Nextest boundary.

This envelope was added after the exact 2026-09-01 hosted commit passed
all-feature Clippy but lost runner communication during the test build. GitHub's
failure annotation identified CPU, memory, network, or runner-process starvation
as the class of failure; it did not report a failed product assertion. The
bounded replacement keeps coverage intact instead of retrying an identical
resource-unbounded run.

The first bounded hosted run passed Clippy and artifact reclamation, then
exposed a separate Linux-native Ghostty migration regression: link rejection
failed only because its diagnostic said `non-symlink` while the security
contract required the explicit words `symbolic link`. The owning implementation
now emits one stable role-specific diagnostic for source, include, and
destination links. A platform-neutral assertion freezes the message, while the
real Unix symlink test remains the independent filesystem oracle; the rejection
itself was not removed or relaxed.

The successor hosted run passed the complete all-feature Linux workspace suite,
including that real symlink path, and the deterministic Loom model. It then
exposed a distinct test-graph defect in `cargo xtask test image-rendering`:
Sugarloaf's stand-alone test invocation inherited `rio-window` with workspace
defaults disabled, so neither Linux display backend was selected. The earlier
workspace build had hidden the missing edge through feature unification.
Sugarloaf now explicitly requests X11 and Wayland for its development-only
window dependency. The next hosted run passed that owner and exposed the same
hidden edge in the command's later stand-alone rio-backend test: its default
window bridge forwarded the platform features only to rio-vt, not to the
optional rio-window dependency. rio-backend now forwards X11 and Wayland to
both owners whenever that window bridge is active while preserving lean
headless consumers. The free-plan checker parses both manifest contracts, and
its mutation suite proves that removing any required edge fails before another
hosted run can be dispatched. Published dependency authority is unchanged.

That exact hosted run then passed the focused image/resource graph and
documentation tests before the Unix shell smoke exposed a separate
non-interactive Zsh failure. The runner's ambient `fpath` contained insecure
completion directories, so a plain `compinit -D` attempted to ask for a
decision through a terminal the CI process did not own. The harness now uses
Zsh's documented [`compinit -i` safe-ignore
mode](https://zsh.sourceforge.io/Doc/Release/Completion-System.html#Use-of-compinit),
which silently removes insecure entries rather than trusting them. A native
regression injects a world-writable completion directory, proves its canary is
never registered, runs without a controlling terminal, and mutation-checks that
removing `-i` reproduces the failure. Automexia's shipped Zsh adapter remains
native-first and never invokes `compinit`.

The same shell gate exposed a WSL-specific Bash alias-reload regression. Three
pre-fix 25-sample runs reported 91 ms, 66 ms, and 75 ms p95 against the 50 ms
budget because each reload launched separate metadata and byte-count processes
for every bounded path. The adapter now batches directory modes and obtains each
file's mode and size from one GNU/BSD `stat` invocation while preserving the
existing symlink, type, private-permission, size, digest, and tamper decisions.
Three repeated native WSL runs reported 38 ms, 37 ms, and 45 ms p95. The real
shell test remains the performance oracle, while the CP1 checker and mutation
suite prevent removal of the batching and portable combined-metadata contract.

## Pull request policy

Every pull request runs `Pull request policy` (the `pr-policy` job in `ci.yml`),
which executes `tools/ci/check_pr_policy.py` against the exact base and head
commits. It always fails a pull request whose title is not Conventional Commits
compatible, whose non-merge commits lack a `Signed-off-by` line, that has neither
a `changes/` fragment nor an exempt label (`documentation`, `tests-only`,
`internal-maintenance`), that changes code or configuration without a `docs/*.md`
update, or that changes inherited engine Rust without a focused test. Two
narrow exemptions exist. A pull request that changes only dependency manifests,
lockfiles, `deny.toml` or `supply-chain/` records and carries the
`internal-maintenance` label needs no documentation update. A pull request
opened by an automation account whose login ends in `[bot]`, such as Dependabot,
cannot certify the sign-off or write a fragment, so those rules do not apply to
it; its title and protected-path review are still checked, and
`.github/dependabot.yml` gives its titles a Conventional Commits prefix.

### AI-assistant attribution

The same job then runs `tools/ci/check_attribution.py`, which refuses credit
given to Anthropic's Claude: a `claude/` branch prefix, an assistant author or
committer identity, `Co-Authored-By`, sign-off and session trailers, a
"Generated with" footer, and session or project links in the title, the
description, commit messages or added lines. Naming Claude Code as a supported
product passes. A person called Claude with their own email address passes.

The job runs the checker as it is in the base commit, so a pull request cannot
weaken the rule and pass it in one step. No label exempts a pull request.
Commits and branches that existed before 2026-12-22 12:27 UTC, when the rule was
set, are reported and not failed, because removing them would rewrite published
history.

Two things are outside what a repository can control. A hosted GitHub connection
may append its own footer to a description; the check reports exactly that
trailing footer without failing, and the squash commit message must leave it
out. `.claude/settings.json` turns off Claude Code's commit, pull request and
session-link attribution for sessions that read repository settings, which not
every hosted session does; the check is what enforces the rule.

### Dependabot and exact pins

Cargo updates come in two shapes. One pull request carries every minor and patch
release (`groups.cargo` with `update-types: [minor, patch]`), and each major
release gets its own pull request, so one breaking crate cannot hold back the
rest and its checks name the crate that needs work.

A dependency written `name = "=1.2.3"` is a reviewed pin: other policy checks
hold its exact text (for example the `zip` and Wasmtime parser pins of the
ecosystem contract, and `flate2`, which stays on the PNG-compatible family). A
Dependabot bump of one can never pass by itself, and when such crates were part
of the grouped update they failed every job of an 80-update pull request at its
first step. They are therefore listed under `ignore` in `.github/dependabot.yml`,
and `tools/ci/check_dependabot_pins.py` (run by `tools/ci/validate_repository.py`
in the repository policy job) fails when an exact pin is missing from that list
or when an ignore entry names a crate that is no longer exactly pinned. Add a
pin and its ignore entry in the same pull request, and remove both together.

To update a pinned crate, edit its exact version, the policy text that holds it,
and the lockfiles in one pull request and let the full CI run. GitHub applies
`ignore` to security updates as well, so Dependabot will not open a security pull
request for a pinned crate; an advisory in one still fails the `Dependency
security` job and the scheduled dependency watch, which is the signal to update
the pin by hand. To let Dependabot propose a crate again, loosen its pin and
delete its ignore entry.

#### Landing a Dependabot update

A green Dependabot pull request is rare for a graph this strict, because a
dependency change has to satisfy several reviewed baselines at once. Work through
them in order, and put every fix on the Dependabot branch with a normal commit
(never a rebase, because Dependabot stops updating a branch someone else pushed
to, so merge `main` into it when it falls behind):

1. **Cargo Vet.** Every locked version needs an exemption or an import. Move the
   version-specific exemption of an updated crate to its new version, add one for a
   new crate (`safe-to-run` is enough for a package only tests reach), delete the
   ones for packages that left the lockfile, and write a record under
   `supply-chain/reviews/` with the crates.io evidence and its limits. See
   [the supply-chain notes](../supply-chain/README.md).
2. **Cargo Deny.** Two versions of one crate fail the `bans` check. Prefer moving
   every Automexia crate to the new version, and add an exact-version `skip` with
   its reason to `deny.toml` only while a third-party crate still needs the old
   one.
3. **Fuzz lockfile.** Dependabot proposes `fuzz/Cargo.lock` separately and later,
   and a root pull request that merges first leaves it behind. Refresh it with
   `cargo update` inside `fuzz/`, pinned to the versions the root lockfile
   reviewed, so that `tools/ci/test_release_identity.py` still finds the same
   release identity and reviewed packages in both lockfiles.
4. **Code that the new release breaks.** Deprecations fail Clippy under
   `-D warnings`, and a `#[non_exhaustive]` enum needs a wildcard arm. Engine
   changes need a newly added inline or integration test (see
   [Pull request policy](#pull-request-policy)).

#### Major updates that wait for a migration

A major update stays unmerged, and its pull request is closed so that Dependabot
proposes the next release instead, when merging it would need work that CI
cannot prove. At the last review none waited: the vendored Windows and macOS
accessibility adapters were ported to `windows` 0.101 and `objc2` 0.6, and
`bindgen` 0.73 resolves against `prettyplease` 0.3.

When a major update has to wait, list it here with the reason. Move it when the
migration is scheduled: port the vendored adapter, raise the matching
requirement in its `Cargo.toml`, and let the full CI run on Windows or macOS.

The protected-path rule in [Governance](../GOVERNANCE.md) is separate because a
repository can only satisfy it once a second independent reviewer exists. The
check counts approvals that are bound to the exact head commit, excludes the
author and bots, and keeps each person's latest review. Two repository
variables (Settings, Secrets and variables, Actions, Variables) choose what an
unsatisfied rule does:

| Variable | Values | Default |
|---|---|---|
| `AUTOMEXIA_PROTECTED_PATH_REVIEW` | `report` annotates the pull request and the job summary but passes; `enforce` fails the check | `report` |
| `AUTOMEXIA_PROTECTED_PATH_MIN_APPROVALS` | whole number from 1 to 10 | `2` |

An unrecognized value fails the check instead of falling back to a default.
Enable blocking by setting `AUTOMEXIA_PROTECTED_PATH_REVIEW=enforce` after a
second reviewer has accepted access, and reverse it by deleting the variable.
The check reads the title, labels and reviews when it runs, so after an edit, a
label change or a new approval, re-run only this job from the pull request's
Checks tab. It does not run again on those events by itself, because the
workflow would then restart the Windows and macOS builds too.

This is a repository-owned check, not an unbypassable server rule: a writer can
still change the checker in the same pull request, which is why the checker and
the workflow are themselves protected paths. See
[Repository governance](../.github/BRANCH-PROTECTION.md).

## Merge gate

`tools/ci/merge_gate.py` carries the Git flow, so it does not depend on anyone
remembering it. It needs only Python and a token from `GH_TOKEN`,
`GITHUB_TOKEN` or `gh auth token`.

```text
python3 tools/ci/merge_gate.py status 123
python3 tools/ci/merge_gate.py merge 123
python3 tools/ci/merge_gate.py verify 123 --wait 180
```

`status` changes nothing. `merge` refuses a pull request unless it is open, not
a draft, free of conflicts and up to date with `main`; every check named in
`.github/repository-protection.json` passed on its head commit (skipped,
cancelled, queued and missing runs have not passed); no other check failed or is
still running; and `main` is not red. It never merges a `release/` or `train/`
branch, because that starts a release. It then squash-merges exactly the commit
it checked. The commit message is the description's Summary section, any
`BREAKING CHANGE` lines and the people's sign-off lines, so footers and
assistant trailers never reach `main`. When no commit carries a person's
sign-off, the person running it signs off with their Git identity or
`--signoff`.

`verify` reads the checks of the merged commit. When they were cancelled, a
later commit that contains the merge stands in. It deletes the branch
only after every check passed, and keeps a branch that moved, belongs to a fork
or is the base of another pull request. A failure means `main` is red: stop
merging, then fix or revert with `--repairs-main`. It exits 0 when passed, 1
when blocked or failed and 2 while checks are still running.

Two limits remain. GitHub deletes a merged branch at once while the repository
setting "Automatically delete head branches" is on; turn it off to keep the
branch until `verify` passes. And the gate only binds those who use it: the
ruleset on `main`, active since 2026-12-22, is what stops a direct push or a
merge without the required checks.

## Code-health ratchets

`tools/ci/quality_metrics.py` measures code-health debt from the Rust source
itself and runs inside `tools/ci/validate_repository.py`, so the repository and
workflow policy job fails a pull request that makes any ratcheted measure
worse. Comments, doc comments and string literals are removed and
`#[cfg(test)]` modules are dropped before anything is counted, so prose never
changes a result. Test files, examples, benchmarks, the fuzz harness and the
vendored `third-party/` crates are not production code and are not measured.

Each measure is recorded per workspace crate in `quality/baseline.json`:

| Measure | What it counts |
| --- | --- |
| `long_functions` | Functions whose body spans more than 100 lines |
| `long_files` | Files with more than 1,500 production code lines |
| `unwrap`, `expect`, `panic` | `.unwrap()`, `.expect(` and `panic!` in production code |
| `unsafe_keywords` | Uses of the `unsafe` keyword |
| `allow_dead_code` | `allow(..dead_code..)` attributes |
| `os_cfg` | `cfg` attributes and `cfg!` macros whose predicate names an operating system, family or architecture |
| `print_calls` | `print!`, `println!`, `eprint!` and `eprintln!` |

A pull request may keep a measure or lower it. Raising one fails the check and
names the crate and the measure; the remedy is to remove the cause, or, when
the new code legitimately needs it (for example a platform adapter), to raise
the number in `quality/baseline.json` in the same pull request so a reviewer
sees the decision. A crate that is not yet in the baseline starts from zero.
When a pull request lowers a measure the check prints a notice; lower the
baseline in the same change so the gain cannot be lost.

Tracked files larger than 1 MiB are listed in the same baseline. A new large
file fails the check until it is listed deliberately, which keeps archives and
generated bundles out of the tree by accident.

Run `python3 tools/ci/quality_metrics.py --report` to print the current
measures, and `python3 tools/ci/quality_metrics.py --write` to record them
after an intended change. The tool reads files only and needs no build.

## Coverage contract

The baseline in `.github/coverage-baseline.json` is platform-specific. Only a
Windows/MSVC report may compare against it. The workflow sets:

```text
BASE_SHA=<exact pull-request base commit>
HEAD_SHA=<exact pull-request head commit>
COVERAGE_PLATFORM=windows-x86_64-msvc
LCOV_FILE=target/coverage/lcov.info
COVERAGE_SUMMARY=target/coverage/summary.json
```

The global percentage may not fall below the recorded baseline. Changed
executable lines under `apps/automexia-terminal`, every Automexia-owned crate,
every first-party provider extension, `tools/xtask`, and the product identity
configuration require 80% coverage. Inherited Rio engine changes remain under
the global ratchet and require their focused behavior tests.

A native Windows x86_64 MSVC worktree run on 2026-08-31 using
`cargo-llvm-cov 0.6.21` measured 59.62% global line coverage against the
43.52% baseline and 100% coverage for seven changed owned executable lines. The
first run correctly failed on four unexercised `tools/xtask` lines; a direct
contract test now executes that owner inside the instrumented process. This
local result validates the current worktree but does not replace the workflow's
pinned `cargo-llvm-cov 0.6.18` run on the exact hosted release commit.

## Local verification

QA step, tool-version, source-status and compiler-probe processes share the contained lifecycle
owner described in [ADR 0057](adr/0057-contained-contributor-qa-processes.md).
An exited parent cannot leave a descendant holding the runner's output reader.
Commands receive closed stdin; completion retains their actual exit and final
output, then retires the process group and readers. Cleanup has a separate
five-second ceiling. An incomplete native cleanup fails and blocks further
launches in that interpreter instead of claiming success. Run
`python tools/ci/test_qa.py` and `python tools/ci/test_qa_process.py` for focused
coverage; full Python discovery includes both. Windows job tests and Linux pidfd
tests are native evidence only for the host that executed them. macOS and hosted
CI are separate gates, not implied by local success.

Run fast CI-policy evidence first:

```text
python .github/scripts/check_action_pins.py
python .github/scripts/check_free_plan_contract.py
python tools/ci/validate_repository.py
python -m unittest discover -s tools/ci -p "test_*.py"
python tools/ci/check_vendored_licenses.py
```

The Unix shell gate enumerates tracked and newly added non-ignored shell
sources with `git ls-files -co --exclude-standard`. Ignored caches, private
evidence, and archival worktrees cannot affect the current checkout's result,
while a newly added repository source is checked before it is committed.

Then run the contributor gate:

```text
cargo ready
```

Pinned security executables use an immutable content-addressed shared toolset.
Their mutable Cargo/Python state, downloads, staging, and process temporary data
use separate generated cache roots. When the assurance runner must invoke
repository readiness itself, the product build keeps the contributor's normal
Cargo home while retaining only the verified tool `PATH` and isolated temporary
directories. This prevents native dependency source roots from changing
underneath a persistent target. See
[Development cache and build storage](DEVELOPMENT-CACHE.md).

Repository readiness also owns a bounded workspace-test process tree. The
summarized Cargo test command runs in a Unix process group or Windows Job
Object, terminates after 30 minutes, and captures at most 16 MiB of stdout while
leaving compiler stderr visible. Real self-spawn tests prove success, deadline,
and overflow behavior; policy mutations fail when either platform wrapper, the
deadline, the ceiling, or those tests disappear.

### Current local evidence

The 2026-09-01 native Windows x86_64 MSVC audit of this worktree produced the
following bounded evidence:

- complete Python discovery passed 556 tests with seven platform-capability
  skips;
- all-feature Nextest passed 2,284 tests across 91 binaries with seven declared
  skips, and the separate workspace documentation-test command passed its
  applicable doctests;
- the finite Loom channel model, renderer-neutral image suite, Bash/Zsh/Fish
  source and install/repair/uninstall suite, repository validation, and full QA
  profile passed;
- `cargo ready` passed its clean isolated workspace check, warning-denied
  Clippy, unit/integration/documentation tests, dependency policy, application
  build, and version smoke, then removed 9.45 GiB of disposable artifacts; and
- the explicitly invoked local assurance profile passed Action pinning,
  actionlint, Zizmor, RustSec,
  Cargo Deny, Cargo Vet, changed-history and working-tree Gitleaks scans, two
  Semgrep rules over 620 tracked Rust files with zero findings, and three real
  scanner-canary mutations. This historical run does not mean the dormant
  pre-push hook runs automatically.

A later documentation-only protected push exposed an intermittent assurance
failure: one all-feature terminal test process remained responsive but made no
CPU or output progress for more than ten minutes. The exact all-feature binary
then passed sequentially and in 20 consecutive parallel repetitions, so no
individual product test is falsely blamed. The first stalled run remains the
regression seed; the readiness owner now fails closed at its hard deadline and
cannot retain unbounded output or leave descendants behind.
The interrupted legacy runner had in fact left its owned test tree alive; that
exact tree was removed before the passing bounded rerun, without touching any
unrelated application process.

The introduced-commit scan compares an established branch with its configured
upstream. A new branch with no upstream uses the fetched `origin/HEAD` merge
base. If neither exists, assurance stops with a fetch instruction; it never
passes a lone `HEAD` revision that would silently expand to all inherited
history.

This evidence covers that exact worktree on one Windows host. It does not
replace a successful hosted run on the exact release commit, Linux/macOS native
behavior, signing/notarization, controlled GPU/hardware, long fuzz/resource
campaigns, or human accessibility review. Those remain the explicit gates in
the status table above.

Release maintainers additionally follow `.github/FREE-PRIVATE-PRODUCTION-SETUP.md`,
`RELEASING.md`, and `docs/RELEASE-TRUST.md`. A local pass does not replace the
exact hosted commit, native OS, controlled hardware, signing/notarization,
assistive-technology, or human governance evidence declared there.

## GitHub settings audit

`tools/ci/github_state_audit.py` answers what GitHub actually applies to the
repository, as opposed to what the protection contract and the guides intend.
It reads the repository settings, rulesets and classic branch protection for
the default branch, tag rules for `v*`, the Actions policy, default token
permissions, the approval policy for outside contributors' workflows, secret
and variable names, environments with their protection rules, secret scanning,
push protection, private vulnerability reporting, Dependabot, code scanning,
immutable releases, collaborators and CODEOWNERS coverage.

- It sends HTTP GET requests only and uses the Python standard library only, so
  it runs on any operating system with Python and changes nothing on GitHub.
- The token comes from `GH_TOKEN` or `GITHUB_TOKEN`, or from `gh auth token`
  when the GitHub CLI is installed. With none of them it exits with
  instructions. It sends the token only to the API origin and refuses a
  redirect to another host.
- The report lists setting names and states. GitHub never returns secret
  values, variable values are discarded on arrival, and the token is redacted
  from anything printed.
- A setting the token may not read is reported as not readable with the HTTP
  status, never guessed. The exit code is 0 when every setting was read, 2 when
  some were not readable, and 1 on an error such as a rejected token or a rate
  limit.
- Output is Markdown by default and versioned JSON with `--json`; `--output`
  writes UTF-8 on every platform. `--replay` renders a recorded set of
  responses without any network access.
- A Python that has no root certificates, or that sits behind a proxy which
  re-signs HTTPS traffic, cannot verify GitHub's certificate. The audit then
  stops with an error that names the fix instead of a raw TLS message: point
  `SSL_CERT_FILE` at a CA bundle file (for example one that ships with Git, with
  the `certifi` package or with the proxy) or install the interpreter's root
  certificates, and run it again. Certificate checking is never turned off, and
  no option exists to do so.
- `tools/ci/test_github_state_audit.py` replays the recordings in
  `tests/fixtures/github-audit/` (fictional names), drives the HTTP client
  against an in-memory opener to prove that every request is an authenticated
  GET to the API origin, rejects mutated sources that could send another
  method, and asserts that neither the token nor a variable value reaches the
  output.

Run it after any change to visibility, collaborators, rulesets, environments or
security settings:

```text
python3 tools/ci/github_state_audit.py --output github-settings-audit.md
```

### Results on 2026-12-20

Read with the repository-scoped integration token of a maintenance session. The
Actions settings, secret and variable names, environments, collaborators and
code scanning uploads were not readable with that token; they stay pending
until the owner runs the audit with an administrator's token.

| Setting | State | Outcome |
|---|---|---|
| Visibility | public | Already fine; the guides now describe a public repository |
| Merge methods, auto-merge, branch deletion, web sign-off | squash only; auto-merge off; head branches deleted; sign-off required | Already fine; matches the protection contract |
| Rulesets, rules in force on `main`, classic branch protection | none | Planned: rulesets for `main`, `v*` tags and train branches (release-train step 34) |
| Tag rules for `v*` | none | Planned (release-train step 34); immutable releases already stop changes to published releases |
| Immutable releases | enabled | Already fine |
| Secret scanning and push protection | disabled | Enable now: free for public repositories (listed in release-train step 34) |
| Private vulnerability reporting | disabled | Enable now: `SECURITY.md` points reporters to a private channel, and this is that channel on GitHub (listed in release-train step 34) |
| Dependabot alerts and security updates | enabled | Already fine |
| Code scanning default setup | not configured | Not adopted; optional for a public repository and a separate decision (release-train step 34) |
| Code scanning results uploaded | not readable | Pending the owner's run |
| Actions policy, default token permissions, outside-contributor approval | not readable | Pending the owner's run; release-train step 34 sets them to the contract |
| Repository secrets and variables (names) | not readable | Pending the owner's run; release credentials move into environments in release-train step 23 |
| Environments | not readable | Pending the owner's run; `release-prepare` (release-train step 12), `release-publish` and `release-signing` (step 23) are planned |
| Collaborators and pending invitations | not readable | Pending the owner's run; a second reviewer is release-train step 35 |
| CODEOWNERS | `CODEOWNERS` with a repository-wide rule, one owner, no errors reported by GitHub | Already fine; the owner's push access is confirmed by the owner's run |
| Repository name | `AmjedAllaya/automexia` | Correction needed: see the stale claims below |

### Results on 2026-12-21

The owner ran the audit with an administrator's token, so the rows that were not
readable on 2026-12-20 are now read, and the two settings that were disabled
were switched on the same day. The audit itself only reads; the owner turned on
the three security settings with the repository's own settings API calls.

| Setting | State | Outcome |
|---|---|---|
| Secret scanning, push protection | enabled on 2026-12-21 | Done. No alert existed when it was read back; GitHub may still be scanning the existing history, so check the Security tab later |
| Private vulnerability reporting | enabled on 2026-12-21 | Done; this is the private route that `SECURITY.md` points reporters to |
| Actions policy | selected actions only, full commit SHA required, GitHub's own actions allowed, verified creators not allowed, five allowed patterns | Already fine; matches the contract that `check_free_plan_contract.py` and the action pin check enforce |
| Default workflow token | read-only, cannot create or approve pull requests | Already fine |
| Approval of outside contributors' workflows | required for all first-time contributors | Already fine |
| Repository secrets and variables (names) | two secrets (`AUTOMEXIA_DISTRIBUTION_APP_PRIVATE_KEY`, `AUTOMEXIA_RELEASE_MINISIGN_SECRET_KEY`) and two variables (`AUTOMEXIA_DISTRIBUTION_APP_CLIENT_ID`, `AUTOMEXIA_RELEASE_MINISIGN_PUBLIC_KEY`) | Matches the workflows that read them; they move into environments in release-train step 23 |
| Environments | none | Planned: `release-prepare` (step 12), `release-publish` and `release-signing` (step 23) |
| Code scanning results uploaded | none | Not adopted, as above |
| Collaborators and pending invitations | one collaborator (the owner, administrator), no pending invitations; the `CODEOWNERS` user has push access | A second reviewer is release-train step 35 |
| Rulesets and tag rules | none on `main` or `v*` | Planned: release-train step 34 |

A maintenance session read the repository again at 22:06 UTC the same day with
its own token. Secret scanning, push protection and private vulnerability
reporting read back as enabled, Dependabot and immutable releases stayed
enabled, and there were still no rulesets, tag rules or classic protection, so
the owner's changes held and nothing else had moved.

Ten rows need a repository administrator's token, such as the owner's GitHub
CLI login. A maintenance session's token reports them as not readable, and the
audit says so instead of guessing. Re-read them with an administrator's token
after changing any of these settings:

- Actions policy, default `GITHUB_TOKEN` permissions, and approval before
  outside contributors' workflows run.
- Repository secret names and repository variable names.
- Environments and their protection rules.
- Code scanning results uploaded.
- Collaborators, pending invitations, and whether every `CODEOWNERS` user has
  push access.

Every row the owner's run read on 2026-12-21 is either already fine or listed
above with the release-train step that changes it, so no administrator row is
waiting for a reading.

Stale claims corrected in the same change: this document, both guides in
`.github/` that described a private repository, `.github/SECURITY-BOUNDARIES.md`,
`GOVERNANCE.md`, `CONTRIBUTING.md`, the feature lists in
`.github/repository-protection.json` (the five controls it called paid are free
here and now sit under `public_repository_features_not_adopted`; only larger
runners remain paid), and the repository name in the paid-plan branch of
`tools/ci/repository_protection.py`.

Stale claims left for the step that changes their owner:

| Claim | Where | Step |
|---|---|---|
| The contract mode is named `github-free-private`, and the stable-release finding `github-free-private-manual-governance` carries the same name | `.github/repository-protection.json`, `.github/scripts/check_free_plan_contract.py`, `tools/ci/stable_release.py` | Release-train step 34, which rewrites the contract when enforcement turns on |
| The free-plan contract rejects artifact attestations, dependency review and environments as paid-only private features | `.github/scripts/check_free_plan_contract.py` | Lifted by the steps that adopt each feature: 26, 32 and 23 |
| Releases are described as produced under the private plan without attestations | `docs/RELEASE-TRUST.md` | Release-train step 26 |

The source repository's former name, which this table first assigned to
release-train step 4, was corrected on 2026-12-21 because step 4 shipped
without it. The release trust policy, the `Cargo.toml`
package links, the documentation link in the application and in new
configuration files, the security-report link in the issue chooser and
`SECURITY.md`, the WSL clone command and the secret upload commands name the
current repository. `tools/ci/test_source_repository_identity.py` keeps every
pinned copy equal to `EXPECTED_REPOSITORY` in
`tools/ci/repository_protection.py` and fails when a tracked file outside
accepted ADRs, dated research audits and links to past workflow runs names the
former repository.

Accepted ADRs and dated research audits keep their historical wording; a later
ADR records a changed decision.

## Free-plan design and recovery

Routine PR jobs use Linux, plus one native Windows and one native macOS compile
check. Those checks exist because Linux never compiles code behind `cfg(windows)`,
`cfg(target_os = "macos")` or dependencies scoped to either platform: a
`getrandom` dependency declared for Unix only merged with all Linux checks green
and then failed to build on Windows. Each runs
`cargo check --workspace --all-targets --locked`, which compiles every workspace
target with the default features, without linking or running tests. Each job then
runs the few tests that only its own system can run. The Windows job runs
`cargo test -p teletypewriter --lib --locked`, because the ConPTY pipes and
their worker threads exist only on Windows and a hang or a lost byte there does
not show in a compile. Its close tests give a program 60 seconds to start and
fill the output ring before their ten-second close budgets begin, so a slow
hosted runner does not fail them; one test starts silent for longer than ten
seconds to keep that wait honest. The macOS job runs the updater tests and the
`sugarloaf` font-face and Metal-layer tests. The macOS
check runs on the arm64 `macos-26` runner only; the Intel architecture, linking
and packaging stay in the release gates. Internal release coverage also uses
standard Windows hosted time because platform-matched coverage is more
trustworthy than comparing different compiler/OS reports. Standard
GitHub-hosted runners are free for public repositories, so on this repository
the compile checks spend no Actions minutes. On a private repository they would
spend included minutes at the Windows and macOS rates (macOS minutes cost the
most); if quota ran out, hosted evidence would be blocked and must be rerun
rather than treated as passing. Larger runners are billed even for public
repositories, which is why the protection contract lists them as the paid
feature it does not use. Hosted evidence is also blocked when
GitHub has no free macOS arm64 runner: the job is cancelled after about 15
minutes with no steps and the annotation "The job was not acquired by Runner of
type hosted even after multiple attempts". That is hosted capacity, not a build
result. [Runner capacity retry](#runner-capacity-retry) re-runs it automatically
at most twice; after that, re-run the failed job by hand (Actions, "Re-run failed
jobs") and never read the cancellation as a pass or as a macOS compile error. GitHub documents full Action SHAs as the only
immutable third-party Action reference and applies included-minute/storage limits
to private repositories. Should the repository become private again, keep paid
overage disabled for a hard zero-cost ceiling: quota exhaustion then blocks
hosted evidence rather than charging.

When jobs finish with no runner and no steps, inspect the check annotation before
changing source. Restore the account's Actions eligibility or wait for quota,
then rerun the exact commit. Never weaken required checks, replace native proof
with cross-compilation, or classify an unexecuted job as passing.

Primary references:

- [GitHub workflow job dependencies](https://docs.github.com/en/actions/how-tos/write-workflows/choose-what-workflows-do/use-jobs)
- [GitHub secure use and full-SHA pinning](https://docs.github.com/en/actions/reference/security/secure-use)
- [GitHub Actions billing](https://docs.github.com/en/billing/concepts/product-billing/github-actions)
- [GitHub Actions limits](https://docs.github.com/en/actions/reference/limits)
- [Cargo continuous integration guidance](https://doc.rust-lang.org/cargo/guide/continuous-integration.html)
- [PyYAML 6.0.3 release](https://github.com/yaml/pyyaml/releases/tag/6.0.3)
