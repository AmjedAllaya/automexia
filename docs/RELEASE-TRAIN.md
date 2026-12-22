# Weekly release train runbook

This guide is the one place for how the weekly release train runs: its calendar,
who does what, when a week is skipped, the checklists, and the fallback when the
automation is unavailable. [ADR 0113](adr/0113-weekly-release-train.md) records
why the train exists and its shape. This guide holds the times, thresholds and
procedures that change more often.

The train is built in stages, so this guide is a skeleton. Every section carries
a status line that uses the repository's [status language](DOCUMENTATION.md#status-language):

- `Status: Available` means the behavior exists and the section describes it.
- `Status: Not implemented (planned, step N)` means nothing described in the
  section runs yet. The number names the delivery step that completes the
  section. A section stays not implemented until everything it describes exists,
  and the pull request that completes it changes its status in the same change.

Until a section is available, do not rely on it. Release with
[Releasing](../RELEASING.md).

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
  tag and the known issues carried forward from the previous notes. It also drafts
  up to five highlights, each marked `DRAFT:`, ordered security, breaking changes,
  added, fixed, changed, removed, deprecated, with the first entries of each fragment
  competing first so one large change cannot fill the list. A person reviews and
  rewrites the highlights and removes every `DRAFT` marker; `release_notes.py check`
  fails while one remains, when a section is missing or out of order, when the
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
- Nothing runs on a schedule for releases, and nothing in the repository decides
  that a week should be skipped.
- [Release trust](RELEASE-TRUST.md) and
  [Public release distribution](PUBLIC-RELEASE-DISTRIBUTION.md) describe the
  trust and distribution contracts that every release keeps.

## Calendar

Status: Not implemented (planned, step 25)

Times are UTC. Once the automation exists they are repository variables, so
moving the cut by a day is a settings change and not a code change.

| Day | Time | What happens |
|---|---|---|
| Monday to Wednesday | any | Changes to workflows, `tools/ci/`, `packaging/` and shell integration may merge |
| Friday | 14:41 | Cut: the week's plan, the release pull request and the freeze start |
| Saturday | 05:43 | Rehearsal of the candidate; nothing is published |
| Sunday | 06:29 | Go/no-go and the final build of the merged commit |
| Monday | 05:11 | Verification of the published assets |
| Monday | 12:00 | Approval deadline; an unapproved train expires and publishes nothing |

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

Status: Not implemented (planned, step 13)

[ADR 0113](adr/0113-weekly-release-train.md#decision) fixes the conditions under
which a week is skipped. This section will hold the exact checks, where each one
reads its evidence, the wording of the skip report, and how the owner marks a
week as no-train.

## Checklists

Status: Not implemented (planned, step 21)

One checklist per moment of the week, written so that a second person can follow
it without prior knowledge of the train:

- release preview, ahead of the cut;
- cut and freeze;
- rehearsal review;
- go/no-go and approval;
- verification and close-out.

## Turning the train off

Status: Not implemented (planned, step 13)

The repository variable `AUTOMEXIA_RELEASE_TRAIN=off` stops every scheduled
action of the train. This section will say where to set it, what keeps working
while it is off, and how to turn the train back on.

## Break-glass

Status: Not implemented (planned, step 27)

The fallback when the automation or its approval path is unavailable: publishing
by hand with the existing owner-run publisher, and rotating a credential that
may have leaked. Until the train publishes from CI, the owner-run publisher
described under [What exists today](#what-exists-today) is the only publication
path.
