# Weekly release train runbook

This guide is the one place for how the weekly release train runs: its calendar,
who does what, when a week is skipped, the checklists, and the fallback when the
automation is unavailable. [ADR 0113](adr/0113-weekly-release-train.md) records
why the train exists and its shape. This guide holds the times, thresholds and
procedures that change more often.

The train is built in stages. Every section carries a status line that uses the
repository's [status language](DOCUMENTATION.md#status-language):

- `Status: Available` means the behavior exists and the section describes it.
- `Status: Not implemented (planned, step N)` means nothing described in the
  section runs yet. The number names the delivery step that completes the
  section. A section stays not implemented until everything it describes exists,
  and the pull request that completes it changes its status in the same change.

Until a section is available, do not rely on it.

To run this week's release, follow the [checklists](#checklists). The train
prepares, rehearses and reports; a person still merges, builds and publishes.

## What exists today

Status: Available

A release is started and published by the repository owner:

- The owner starts the first-alpha workflow by hand from `main`, and it builds the
  exact `main` commit through the native quality, packaging and reproducibility
  gates described in [Releasing](../RELEASING.md#dispatching-the-first-alpha).
- The first-alpha workflow is also callable, so a scheduler can start the same
  build with a version, commit and channel instead of a person dispatching it. It
  holds no version of its own, builds whatever version the commit's `Cargo.toml`
  names, and the tested `tools/ci/first_alpha.py resolve` action decides from the
  run's event whether that run may start.
- The same workflow also runs as a rehearsal (`mode=rehearsal`): every job and gate of
  a release, a signing key generated for that run, no publication, and a structured
  evidence record that the go/no-go report reads. A rehearsal may run from `main` or
  from the `train/<version>` branch, and the owner's publisher refuses everything
  it produces. See [Releasing](../RELEASING.md#rehearsing-a-release).
- The owner verifies and publishes the signed bundle from their own machine with
  `tools/ci/first_alpha_publish.py`, which creates one immutable GitHub prerelease.
- The workspace version in the root `Cargo.toml` is the only hand-typed version.
  `python3 tools/ci/version_bump.py check` verifies that the workspace dependency
  pins, both lockfiles, the Debian changelog and the AppStream release list agree
  with it and that the user-facing release pages name no version, and the
  repository validation runs that check. `version_bump.py set
  <version> --date <YYYY-MM-DD> --note <text>` moves all of them to a newer
  version in one step and writes nothing unless the result passes the check. It
  refuses a malformed version, one that is not newer than the workspace version or
  than any published tag git lists, and a date earlier than the newest release.
  The `--note` bullets for the Debian changelog are typed on the command line.
  The user-facing pages that describe releases (the README, installation,
  platforms, releasing and release trust pages) say `vX.Y.Z-alpha` or point at the
  Releases page, so a bump never leaves them stale.
- Each release has its own notes file, `docs/public-release/notes/<version>.md`,
  which the publisher reads at the exact release commit. `python3
  tools/ci/release_notes.py generate --version <version>` drafts it from
  `notes/TEMPLATE.md`: the title, the download guide, the signing and verification
  text, the upgrade text, the changes by category (read from the fragments, with
  absolute links at the release tag), the compare link to the previous published
  tag and the known issues carried forward from the previous notes. When quoting
  every fragment would pass the publisher's size limit, the changes section lists
  the first sentence of each change, or a count per category, and links to the
  full changelog at the release tag. It also drafts
  up to five highlights, each marked `DRAFT:`, ordered security, breaking changes,
  added, fixed, changed, removed, deprecated, with the first entries of each fragment
  competing first so one large change cannot fill the list. A person reviews and
  rewrites the highlights and removes every `DRAFT` marker; `release_notes.py check`
  fails while one remains (a backticked `DRAFT` inside a change description is not one), when a section is missing or out of order, when the
  download section differs from the generated guide, when the signing or key text
  was edited, when a link is not an absolute https link, when a local path or
  placeholder is left, or when the file is not UTF-8 with LF endings and under the
  publisher's size limit. `generate` never overwrites an existing file, and
  `check --all` (run by the repository validation) accepts drafts and the
  notes of earlier releases, so a draft can be committed for review. `version_bump.py
  set --from-release-notes` takes the Debian changelog bullets from the reviewed
  highlights instead of the command line. The old single notes page at
  `docs/public-release/FIRST-ALPHA-NOTES.md` is now a short pointer that the
  publisher refuses, and a commit from before the folder existed still publishes
  from it.
- The changelog is assembled by `python3 tools/ci/changelog_assemble.py`, which
  `cargo xtask changelog assemble` delegates to and the stable `cargo xtask release`
  checks. It turns the fragments in `changes/` into one `## [version] - date`
  section under `## [Unreleased]`, in the fixed category order, and removes the
  fragments it consumed. It needs no signing credentials, compiler, network or
  clock: the date is an argument. `--dry-run` previews the section and the
  fragment list, `--check` succeeds only when a version is already assembled and
  no fragment remains, `--json` reports the counts per category, whether anything
  is user-visible and every `BREAKING CHANGE:` marker, which is what a skip rule
  and a version bump read, and `--notes-section` prints the category groups for the
  release notes. A fragment that is malformed fails its own pull request through the
  repository validation, and a failure while writing leaves the changelog and
  every fragment as they were. The fragments that earlier releases never
  consumed were assembled once into one historical section of `CHANGELOG.md` that
  spans the alpha releases published so far, so `changes/` holds only what merged
  after the latest of them. The
  weekly use of the tool is not done yet.
- Every decision of the train lives in one tested, dependency-free module,
  `tools/ci/release_train.py`, so a workflow only calls it and no rule hides in
  YAML. `collect` reads the repository's facts through the GitHub REST API with
  read-only requests and writes a `state.json`: the workspace version, the tags
  with the dates of their releases, the head commit of the default branch and the
  latest run of every required check on it, the open release-blocker,
  dependency-watch and train issues, the open `train/` pull requests, the train
  repository variables, a summary of the fragments in `changes/` read by the
  changelog tool, and the latest runs of the performance trend and the deep
  assurance workflow. `plan` decides from that file alone and prints JSON with a
  schema number, the ISO week, the Sunday it would release, `prepare` or `skip`,
  every reason, the exact state's digest and a Markdown `summary`; `next-version`
  prints only the version rule. The tool never reads the clock: the caller passes
  `--now` as a UTC time, so a simulation can pass any other. A failed collection
  exits with status 2, so a broken token is loud and is never mistaken for a skip.
  Issue titles, branch names and check names are untrusted: they are cleaned and
  bounded, and the summary shows them only inside code spans. The rules are
  described under [Skip rules](#skip-rules).
- `.github/workflows/release-train.yml` runs the tool every Friday, and on
  Thursday for a preview, but only when the owner has set `AUTOMEXIA_RELEASE_TRAIN`
  to `plan-only` or `on`. It collects
  the facts, writes the week's plan to the job summary and to the `train-plan`
  artifact, and with `plan-only` creates nothing else. With `on`, a second job acts
  on a `prepare` decision, as described next, and on Saturday the workflow rehearses
  the release pull request. The owner can dispatch the workflow at any time with
  `mode` set to `plan`, to `prepare` (plan, then prepare), to `rehearse` or to
  `smoke`, an optional `version` that the plan must prepare for the run to pass (for
  `rehearse`, the version whose pull request to rehearse), and an optional `now` to
  simulate another time (not allowed with `prepare`). A pull request that changes the
  workflow or the plan tool runs the same plan against the live repository and
  prepares nothing. `smoke` checks the release bot GitHub App
  without changing anything and says `App not configured` when the App's client ID
  variable is not set. See [Release train plan](CI-ASSURANCE.md#release-train-plan)
  and [Release train preparation](CI-ASSURANCE.md#release-train-preparation) for the
  cost, permissions and the contract that freezes them.
- `tools/ci/train_prepare.py` turns a `prepare` plan into one pull request. `build`
  computes, in memory and from the exact commit the plan was made from, every file
  of the preparation with the repository's own generators and checks each with that
  generator's checker: the release notes draft, the version bump (manifests,
  lockfiles, the Debian changelog and the AppStream release list) and the assembled
  changelog. `publish` writes that result through the Git Data API as one commit
  on `train/<version>`, signed by GitHub as the release bot, and opens or refreshes
  one pull request titled `chore(release): <version>` with the `release-train`
  label. A run that finds the branch already at the same tree and parent writes no
  commit, no reference update and no pull request edit, so a second run changes
  nothing. A pull request closed during its week stays closed (reopen it to resume), and a
  later week prepares the version again in a new one. A branch that
  holds commits the train did not make is left alone, and a refresh that changes
  the content replaces only the bot's own commit and resets the description.
  The tool's API client can call only the dozen paths it needs; it cannot merge,
  tag, release or touch a workflow.
- `.github/workflows/train-pr-gate.yml` judges every pull request from a `train/`
  branch of this repository. `Train pull request gate` runs `tools/ci/train_gate.py`
  from a trusted checkout of the base branch and proves the branch changes nothing
  but versions, the assembled changelog, the consumed fragments and this version's
  notes, and that each file equals what the generators produce from the commit the
  branch was cut from. A workflow, tool, packaging implementation or shell
  integration file can never ride along. A reviewer's edits to the notes
  highlights (and the matching Debian changelog bullets) are the one deliberate
  difference. `Release notes reviewed` runs the strict notes check and stays red
  while any `DRAFT` marker remains, which is how the pull request says that a
  person still has to review the highlights. Neither job is a required check; the
  go/no-go report reads them.
- Every Saturday, with the variable `on`, and on a `rehearse` dispatch from `main`,
  `tools/ci/train_rehearsal.py decide` looks at the release pull request. It is
  rehearsed only when exactly one `train/` pull request of this repository is open,
  its branch is not behind the default branch and its head commit passed
  `Train pull request gate`; otherwise the run says why it did not rehearse.
  `Release notes reviewed` is not required, because a person finishes the
  highlights later. A rehearsal calls the first-alpha workflow with that exact head
  commit, a throwaway signing key and no secret, and it builds nothing publishable
  (see [Releasing](../RELEASING.md#rehearsing-a-release)). Then
  `train_rehearsal.py record` writes the outcome, the evidence gates and the bundle
  size, or the reasons for not rehearsing, into one marked comment on the train
  issue of the ISO week, `Release train <week>` with the `release-train` label,
  creating the issue when it is missing and updating the same comment on later
  runs. Rehearsal jobs run in their own queue, so a long build does not hold up
  Friday's plan.
- Every Thursday at 18:37 UTC, with the variable `on`, the train starts the Deep
  assurance workflow ([`nightly.yml`](../.github/workflows/nightly.yml): fuzzing,
  Miri, sanitizers, benchmark compilation, terminal conformance and the unsigned
  package builds) on the default branch, so the report has a result of the week.
  The report shows it as a warning for alpha releases and requires it for stable
  ones.
- A rehearsal that built its packages is followed by the upgrade check,
  `tools/ci/config_roundtrip.py`. It takes the newest published release older than
  the candidate, checks its signed `SHA256SUMS` against the public release key and
  both releases' portable packages against their hashes, and then runs both on
  Linux, Windows and macOS in throwaway home and configuration directories. The
  candidate must load, and read every setting of, the starter file the previous
  release writes, the previous release's
  [`maximal.toml`](../tests/fixtures/config-roundtrip/maximal.toml) when that
  release shipped one, and its own. The previous release is asked to read the
  candidate's starter file too, which shows what a rollback keeps; it can only
  answer once it has `automexia config check`, and until then that row is not run.
  A deliberate break is declared in
  [`compat.json`](../tests/fixtures/config-roundtrip/compat.json) for one named
  previous release: `removed_settings` lists settings the candidate no longer
  reads, and `downgrade_breaks` is one sentence that the release notes then print
  under "Upgrade and roll back". The check only warns while the repository
  variable `AUTOMEXIA_UPGRADE_GATE` is not `block`.
- When a rehearsal or its upgrade check fails only because a hosted job never
  received a runner, the
  [runner capacity retry](CI-ASSURANCE.md#runner-capacity-retry) re-runs those
  jobs, within three attempts in total, and the record job writes the new outcome
  into the same comment. A real failure is never re-run.
- The train keeps one issue per ISO week, `Release train <week>`, and rebuilds the
  report in it with `tools/ci/train_report.py` after the Thursday preview, the
  Friday plan and the Saturday rehearsal. The report has one row for each line of
  the go/no-go checklist, with a state of pass, fail, warn, not run or unknown, a
  reason, a link and what to do when it is not green. Missing data is unknown, a
  check that has not happened is not run, and neither counts as a pass: a blocking
  row that is not a pass makes the decision no-go. The upgrade and configuration
  round trip is the exception while it only warns: its row then never stops a
  release. The report informs a person and publishes nothing, and ends with the
  [delivery metrics](#delivery-metrics). Text written in the issue outside the
  train's markers is kept. With the variable `on` (or on a dispatch) the run also
  creates the labels of [`.github/release-labels.json`](../.github/release-labels.json)
  that are missing, never editing or deleting one, keeps one comment naming the
  release pull request, and closes the train's own issues of earlier weeks whose
  release pull request is gone, so an old issue cannot make the next week skip. A
  dry run, a simulated time and `plan-only` write nothing. Report blockers and
  regressions with the issue forms `Release blocker` and `Regression`.
- A pull request is told whether it lands in a [freeze](#the-freeze), without being
  blocked.
- Nothing publishes from CI yet; that is a later step of the delivery plan.
- [Release trust](RELEASE-TRUST.md) describes the trust contracts that every
  release keeps.

### The release bot

The train writes with a GitHub App, `automexia-release-bot`, and never with a
personal token, so no write access is tied to a person, every token lives for one
hour and is limited to this repository, GitHub signs the bot's commits, and a pull
request opened by the App starts the same checks as any other.

- Permissions: Contents, Pull requests and Issues read and write, Administration
  and Metadata read. It has no Workflows, Secrets or Actions write permission, and
  no webhook. The `smoke` job asks for Administration read only; the `prepare` job
  asks for the three writes only. Neither asks for more than it uses.
- Where the key lives: the secret `AUTOMEXIA_RELEASE_APP_PRIVATE_KEY` exists only in
  the `release-prepare` environment, which the owner limits to the default branch,
  and only the `smoke` and `prepare` jobs name it. The App's client ID is the
  repository variable `AUTOMEXIA_RELEASE_APP_CLIENT_ID`.
- Set it up: with Python (no extra packages) and the
  [GitHub CLI](https://cli.github.com) signed in as an administrator of the
  repository, run `python tools/ci/release_train_setup.py
  settings`, which turns the train on in report-only mode and limits the
  environment to the default branch, and then `python
  tools/ci/release_train_setup.py app`. The second command serves one page on your
  own machine that sends GitHub the App's manifest: press **Create GitHub App**,
  then install the App on this repository only. The private key goes straight into
  the environment secret and is never written to a file or printed. After the check
  below passes, `settings --train on` turns the train fully on. `status` shows what
  is set without changing anything, and `--repo OWNER/NAME` names another
  repository than the checkout's `origin`.
- Check it: dispatch the Release train workflow with `mode` set to `smoke`. It
  reports `App not configured` when the variable is unset and otherwise proves the
  token can read the administration settings.
- If it is missing or broken: a `prepare` decision fails the job loudly with the
  reason. It never skips silently, so a week is never lost without a message.
- Rotate or revoke: generate a new private key for the App, replace the environment
  secret, then delete the old key in the App's settings. To stop the bot at once,
  suspend or uninstall the App, or delete the secret; the Friday plan keeps
  reporting and the train prepares nothing.

### The freeze

`.github/workflows/release-freeze.yml` runs `tools/ci/train_freeze.py` for every
pull request on `main` and says whether it lands in a freeze. It reads metadata
only and runs the tool from the base commit, so a pull request cannot change the
check that judges it. A week has three phases:

- **Open**, from the approval deadline (Monday 12:00 UTC) until Wednesday 23:59 UTC.
- **Pipeline freeze**, from Wednesday 23:59 UTC until the Friday cut: changes to
  `.github/`, `tools/ci/`, `tools/xtask/`, `packaging/` and `shell-integration/`.
- **Release freeze**, from the Friday cut until the train closes, and at the latest
  until the approval deadline: every change.

A train that is off, skipped, closed (its issue) or that cut no release pull request
freezes nothing. The release pull request passes, and so does a pull request with
the `release-fix` label, which is the owner's override; the train report names the
release fixes merged during the release freeze. The times are the variables
`AUTOMEXIA_FREEZE_PIPELINE_START`, `AUTOMEXIA_FREEZE_CUT` and
`AUTOMEXIA_FREEZE_DEADLINE`, each a weekday and a UTC time such as `fri 14:41`; the
default cut is the Friday cron, and moving the cut means changing the variable and
that cron together. `AUTOMEXIA_FREEZE_MODE` is `off`, `report` (the default, which
says it and never fails) or `enforce`. The check is not a required one yet, so
enforcing is a later decision. When GitHub cannot be read, `report` says so and
passes, and `enforce` fails.

The freeze check, the plan and the report refuse any GitHub reply above 2 MiB. A
list is read 100 items at a time, and a page that is larger than that limit is
read again as smaller pages of the same items, so a busy week still reads. A single
item above the limit is still an error.

### Delivery metrics

The weekly report ends with DORA's five delivery measures and a few supporting
ones over the last twelve ISO weeks. `tools/ci/release_metrics.py` computes them
from GitHub's own records; it can also be run by hand with `--repo OWNER/NAME`
and a read token in `GH_TOKEN`, and `--json` prints the releases, issues and runs
behind each number. Nothing is measured from the product, and no person is named.
The measures inform and never change the go/no-go decision. When they cannot be
read, the report says why.

| Measure | How it is counted | Target |
|---|---|---|
| Deployment frequency | Published releases per week, from the first release in the window. Drafts do not count. | 1 per week |
| Change lead time | The median from a pull request's merge into `main` to the publication of the first release that contains it. A release contains what merged up to the time of its tagged commit. | 5 days or less |
| Failed deployment recovery time | For issues labelled `p1` or `p2`, the median from the first time the issue got the label to the publication of the first release that contains its closing. An issue closed as not planned does not count. An open issue and a fix that is not released yet are shown as awaiting a release. | p1 24 h, p2 72 h |
| Change fail rate | The share of releases that were withdrawn, or received a hotfix within seven days. | 10% or less |
| Deployment rework rate | The share of releases that were hotfixes. | 10% or less |
| Trains released on a Sunday | Of the weeks that have a train issue and released something, those that released on a Sunday (UTC). | all |
| Portable package size | The change of each portable package since the release before. | no surprise growth |

A release is a hotfix when its notes have a line that starts
`Hotfix for <version>:`, and it is withdrawn when they say
`Withdrawn, do not install`. Until four weeks of the window released something,
the rates and the build time say "not enough data".

The supporting measures have no target:

| Supporting measure | How it is counted |
|---|---|
| Release build time | The median wall-clock time of the successful first-alpha run of each release's commit. |
| Re-runs, and jobs that got no runner | Extra attempts of those runs, and their jobs that ended before any runner took them. |
| Time for a red `main` to pass again | The median from a failed CI run of a push to `main` to the next run that passed. Cancelled runs say nothing, and a failure fixed by re-running the same run is not seen. |
| Open dependency advisory | The age of the dependency watch's open issue. |

Two measures of the plan are not collected: the change in startup time between
releases, because the performance trend writes it only to its run summary, and
install or antivirus reports, which have no label of their own yet.

When the train closes a finished week's issue, it adds one comment with the
measures as a JSON block, so the history stays after the artifacts expire.

## Calendar

Status: Available

All times are UTC. The automatic runs are the cron lines of
[`release-train.yml`](../.github/workflows/release-train.yml) and happen only when
the [variable](#turning-the-train-off) allows them. GitHub can start a scheduled
run late or drop it; dispatching the workflow by hand does the same work. The
Sunday and Monday work is done by a person; making it automatic is a later step
(planned, step 25).

| Day | UTC | Runs by itself, with the variable `on` | A person |
|---|---|---|---|
| Thursday | 14:41 | Preview: the plan and report in the issue `Release train <week>` | Reads what would ship and files blockers |
| Thursday | 18:37 | Deep assurance starts | Nothing |
| Friday | 14:41 | Cut: plan, release pull request, report. The release freeze starts | Rewrites the highlights |
| Saturday | 05:43 | Rehearsal, upgrade check, report | Reads the report |
| Sunday | from 06:29 | Nothing | Decides, merges, builds and publishes |
| Monday | by 12:00 | The freeze ends at 12:00 at the latest | Checks the release |

With `plan-only`, only the Thursday and Friday plans run, and each writes a job
summary and nothing else.

To read a time where you are, add your offset from UTC. In Central Europe in
winter (UTC+1) the Friday cut is at 15:41 and Sunday 06:29 is 07:29; in summer
(UTC+2) they are 16:41 and 08:29. The schedule does not move with summer time.

### States of a week

| State | How you know | What happens next |
|---|---|---|
| Skipped | The plan says `skip` and lists every reason | Fix a reason and dispatch mode `prepare`, or wait for next week |
| Planned | The plan says `prepare` and no release pull request exists | The Friday run, or a `prepare` dispatch, opens it |
| Prepared | The pull request `chore(release): <version>`, labelled `release-train`, is open | Rewrite the highlights |
| Rehearsed | The week's issue has a rehearsal comment | Read the report |
| Go | The release pull request is merged | Build and publish |
| Published | The release `v<version>` is on the Releases page | Check it and close the week |
| Not approved | Monday 12:00 passed without a merge | [Drop the week](#dropping-a-week) |

## Roles

Status: Not implemented (planned, step 23)

Under [ADR 0040](adr/0040-owner-authorized-linux-releases.md) the repository
owner holds every role today. This section will assign each responsibility to
an accountable person, the one who does the work and a backup, and will say which
credential or environment each role uses:

- the go decision and publication approval;
- the release pipeline and tooling;
- signing credentials, keys and their rotation;
- native platform evidence for Windows, macOS and Linux;
- security advisories and dependency exceptions;
- release notes, documentation and the train report.

## Skip rules

Status: Available

[ADR 0113](adr/0113-weekly-release-train.md#decision) fixes the conditions under
which a week is skipped. `python3 tools/ci/release_train.py plan` implements them
and collects every reason that applies, not only the first, in this fixed order.
The Friday plan workflow runs it; it can also be run by hand against a collected
state.

| Rule | Reads | The week is skipped when |
|---|---|---|
| `fragments` | the fragments in `changes/`, through the changelog tool | the folder holds no fragment, no fragment describes a user-visible change, or one fragment is malformed |
| `main-checks` | the latest run of each required check in `.github/repository-protection.json`, plus the post-merge main policy check, on the head commit of the default branch | a check failed, was cancelled or has not finished, has no run, or is skipped when it is not a pull-request-only check |
| `release-blockers` | open issues labeled `release-blocker` | one is open |
| `dependency-watch` | the open issue the daily dependency watch keeps | it is open |
| `owner-skip` | the repository variable `AUTOMEXIA_TRAIN_SKIP` | it names this ISO week such as `2026-W52`, a list of weeks, or is `off`, which pauses every train until it is cleared |
| `previous-train` | open issues labeled `release-train` and open `train/` pull requests of this repository | one from another ISO week is still open |
| `version` | the workspace version and the published tags | the workspace version disagrees with the releases, is not newer than every published release, or exceeds the native installer limits |

Data that cannot be read is never a pass. A field the collector could not read, a
list GitHub cut short, or a value of `AUTOMEXIA_TRAIN_SKIP` that is neither empty,
`off` nor a week label makes its rule an `unknown` reason, and an unknown reason
skips the week. The train issue and pull request of the current ISO week are the
current train, not the previous one.

The version rule picks the version of the Sunday release. A workspace version that
is already ahead of every published release is the prepared version and wins.
Otherwise the alpha channel adds one to the patch number, flagging removals and
`BREAKING CHANGE:` markers in the plan, and the stable channel, selected with
`--channel stable`, follows the semantic-version table: a removal or a breaking
change raises the major number, an addition or a deprecation the minor number, and
anything else the patch number. A legacy first-alpha tag counts as its release, and
tags that name no release are ignored. The ISO week and the Sunday are computed from
the time the caller passes, so week 53 and the first week of January follow the ISO
calendar. `AUTOMEXIA_TRAIN_SKIP` is read from the environment by `collect`, because
the Actions variables context is not readable through the REST API with the
permissions a job has.

## Checklists

Status: Available

Each list is in the order to work through. The links and commands assume you are
signed in to GitHub with write access, have the [GitHub CLI](https://cli.github.com/)
signed in, and run commands in a clone of the repository, with `python` in place of
`python3` on Windows. Publishing also needs [minisign](https://jedisct1.github.io/minisign/).
`<week>` is the ISO week such as `2026-W52`, and `<version>` is the version the
plan names.

### Thursday: preview

1. Open the issue [`Release train <week>`](https://github.com/AmjedAllaya/automexia/issues?q=label%3Arelease-train)
   and read "What ships next".
2. For anything that must not ship, open an issue with the
   [Release blocker](https://github.com/AmjedAllaya/automexia/issues/new?template=release-blocker.yml)
   form. An open blocker skips the week.
3. To skip the week for another reason, add it to the variable
   `AUTOMEXIA_TRAIN_SKIP`.

Done when you know what would ship, or why the week will skip.

### Friday: cut and highlights

1. After 14:41, open the week's issue. A `skip` lists its reasons; stop there, or
   fix them and run `gh workflow run release-train.yml -f mode=prepare`.
2. Open the release pull request (label
   [`release-train`](https://github.com/AmjedAllaya/automexia/pulls?q=is%3Apr+is%3Aopen+label%3Arelease-train)).
3. On its branch `train/<version>`, rewrite the highlights in
   `docs/public-release/notes/<version>.md` and remove every `DRAFT` marker. The
   Debian changelog bullets may change to match, and nothing else may.
4. Run `python3 tools/ci/release_notes.py check --version <version>`, then push.

Done when `Train pull request gate` and `Release notes reviewed` are both green on
the pull request. Finish before Saturday 05:43 so that the rehearsal builds your
final text; after a later push, run
`gh workflow run release-train.yml -f mode=rehearse`.

If a fix must still ship this week, label its pull request `release-fix` and merge
it, then [refresh the release pull request](#refreshing-the-release-pull-request).

### Saturday: rehearsal

1. Open the week's issue after the rehearsal comment appears. A build takes a few
   hours.
2. Read the report table and fix every red row that blocks, using
   [the table below](#what-a-row-that-is-not-green-means).
3. Install a package from the run's `rehearsal-bundle-<version>` artifact on the
   platforms you have and try it. It is not a release; do not share it.

Done when the report says `Decision: GO`.

### Sunday: decide, build and publish

1. Read the newest report. Go only on `Decision: GO`, or after you have decided in
   writing, in the issue, why a row does not matter for this release.
2. Merge the release pull request. This is the decision about what ships.
3. Build the merged commit, and keep `main` unchanged until you have published:

   ```text
   gh workflow run first-alpha.yml --ref main -f acknowledgement=unsigned-first-alpha
   gh run list --workflow first-alpha.yml --limit 1
   ```

4. When every job is green, download the signed bundle into an empty directory,
   verify it, then publish it:

   ```text
   gh run download <run-id> --name release-signed-bundle --dir <empty-directory>
   python3 tools/ci/first_alpha_publish.py --bundle <empty-directory> --run-id <run-id> --acknowledgement unsigned-first-alpha
   python3 tools/ci/first_alpha_publish.py --bundle <empty-directory> --run-id <run-id> --acknowledgement unsigned-first-alpha --publish
   ```

   [Releasing](../RELEASING.md#dispatching-the-first-alpha) explains each check the
   publisher makes.

Done when the publisher reports the release as published and verified. Note each
manual step and the minutes it took in the week's issue.

### Monday: check and close

1. Open the [release page](https://github.com/AmjedAllaya/automexia/releases) and
   follow "Verify your download" in the notes for one package.
2. Start that package once.
3. Label any problem found in the release `regression` and `p1` or `p2` with the
   [Regression](https://github.com/AmjedAllaya/automexia/issues/new?template=regression.yml)
   form.
4. Write in the week's issue what surprised you. The train closes the issue when a
   later week's report runs.

Done when the release is checked and nothing is left open for the week.

### What a row that is not green means

A row is `fail` when the check ran and did not pass, `warn` when it failed and
does not block this channel, `not run` when it has not happened and `unknown` when
its data could not be read. Only `pass` lets a blocking row through.

| Row | Usual cause | What to do |
|---|---|---|
| CI and main policy on the candidate are green | A check on the head of `main` failed or is still running | Wait for it, or fix `main`; then run mode `plan` |
| No open release blocker or dependency-watch issue | A blocker is open, or the daily audit found an advisory | Fix and close it; for an advisory, move the dependency |
| A user-visible change since the last release | Only internal changes are waiting | Nothing to release; let the week skip |
| Release pull request: version, notes and only the release preparation | No pull request, or a file in it differs from what the generators write | Run mode `prepare`, or [refresh it](#refreshing-the-release-pull-request); undo edits other than highlights |
| Rehearsal passed for all eleven packages, with reproducibility | Not rehearsed yet, a gate failed, or the branch changed since | Run mode `rehearse`; read the failed job |
| Performance trend green within eight days | No recent run, or a regression | Run the Performance trend workflow on `main` and fix what it reports |
| Deep assurance green within eight days | No recent run, or a finding | Run the Deep assurance workflow (`nightly.yml`) on `main` |
| Upgrade and configuration round trip passes | The new version cannot read the previous settings | Fix it, or declare the break in `compat.json` as described [above](#what-exists-today) |
| Signing state matches the disclosure in the notes | The signing text of the notes was edited | Restore the generated text |
| Highlights in the release notes reviewed by a person | A `DRAFT` marker is left | Rewrite the highlights |
| S1 and S2 controlled performance and native evidence | No controlled runner exists yet | Nothing for alpha releases |
| Owner dogfooding on each platform | Nothing records it automatically | Try the release and write what you tried in the issue |

A hosted job that never got a runner is not a failure of the candidate. Re-run
the failed jobs of that run.

### Refreshing the release pull request

After a `release-fix` merges, the release pull request is behind `main`. The train
refreshes its own commit but never one you added:

1. Copy your highlights somewhere safe.
2. Run `git fetch`, then set the branch back to the commit the release bot made:
   `git push --force-with-lease origin <bot-commit>:train/<version>`.
3. Run `gh workflow run release-train.yml -f mode=prepare`.
4. Put your highlights back and push. Then run mode `rehearse`.

### Dropping a week

Close the release pull request without merging. Do this by Monday 12:00 when you
do not approve it: an open release pull request from an earlier week makes every
later week skip. The train keeps a pull request closed for the rest of its week
and prepares the version again in a later one. The fragments stay in `changes/`,
so nothing is lost.

## Turning the train off

Status: Available

The repository variable `AUTOMEXIA_RELEASE_TRAIN=off` stops every scheduled
action of the train, and the switch fails safe: a scheduled run acts only when the
variable is `plan-only` or `on`, so an unset variable, a typo or a deleted variable
leaves the train silent.

- Set it under the repository's Settings, Secrets and variables, Actions,
  Variables. Create it as `plan-only` to start the Friday plan, which reports and
  creates nothing but a job summary, and as `on` when the owner wants the train to
  also keep the weekly issue and its report, open or refresh the release pull
  request after a `prepare` decision and rehearse it on Saturday. Set it to `off`, or delete it, to stop the schedule. The Saturday
  rehearsal costs hosted runner time on every platform, so leave the variable at
  `plan-only` until the release pull request is wanted.
- To stop only the weekly deep assurance, set `AUTOMEXIA_TRAIN_DEEP` to `off`.
  Its row in the report then needs a manual run of the workflow.
- To cancel one prepared release, close its pull request: the train leaves it
  closed for the rest of its week. Reopen it to resume, or see
  [Dropping a week](#dropping-a-week).
- To skip one week without stopping the train, put the ISO week in
  `AUTOMEXIA_TRAIN_SKIP`, for example `2026-W52`, or a list such as
  `2026-W52, 2027-W01`. The plan then skips that week and says so. Setting it to
  `off` pauses every train until the variable is cleared.
- What keeps working while the train is off: a manual dispatch of the Release
  train workflow still runs, and so does a pull request check that changes the
  workflow or the tool. Releasing by hand follows [Releasing](../RELEASING.md) and
  is unaffected.
- To turn the train back on, set the variable to `plan-only` or `on`. The next
  Friday run plans the week from the live repository; nothing needs catching up.

## Break-glass

Status: Available

The fallback when the automation is unavailable, and the response when a release
or a credential goes wrong. Until the train publishes from CI, the owner-run
publisher is the only publication path, so most of this is the ordinary manual
release. A later step drills it (planned, step 27).

### Releasing without the train

Use this when the release bot, the train workflow or its checks are broken. From a
clean branch of `main`:

1. `python3 tools/ci/release_notes.py generate --version <version>`, then rewrite
   the highlights and remove every `DRAFT` marker.
2. `python3 tools/ci/version_bump.py set <version> --date <YYYY-MM-DD> --from-release-notes`
3. `python3 tools/ci/changelog_assemble.py --version <version> --date <YYYY-MM-DD>`
4. Open a pull request with these changes, and merge it when CI is green.
5. Build and publish as in the [Sunday checklist](#sunday-decide-build-and-publish).

### A bad release

A published release is immutable: nobody replaces its files.

1. Label the report `p1` (crash, data loss, security, a broken install) or `p2` (a
   main feature broken). A `p1` calls for a fixed release within 24 hours, a `p2`
   within 72 hours or on the next Sunday.
2. To warn people at once, edit the notes of the bad release to start with
   `Withdrawn, do not install`, followed by the reason and the version to use.
3. Release the fix as above, on any day, with a line `Hotfix for <version>:` in its
   highlights. The delivery metrics read both phrases.

A hotfix is released from `main`, so it carries every change merged since the bad
release. Releasing a fix alone from a separate branch is not supported yet.

### A credential that may have leaked

| Credential | Do this |
|---|---|
| Release bot private key | [Rotate or revoke](#the-release-bot) the App's key |
| Release signing key `AUTOMEXIA_RELEASE_MINISIGN_SECRET_KEY` | Delete the secret first, so nothing more can be signed. Then create a new key, publish its public key as described in [Release trust](RELEASE-TRUST.md), and say in the next notes which key signs from which version |
| A personal GitHub token used to publish | Revoke it in your GitHub settings and check the Releases page and `v*` tags for anything you did not publish |
