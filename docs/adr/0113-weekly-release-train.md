# ADR 0113: Weekly release train

Status: Accepted (2026-12-20). This record fixes the shape of the release
process. The mechanisms it names are delivered in separate pull requests, and
[the runbook](../RELEASE-TRAIN.md) states which of them exist.

## Context

A release today is an event a person starts by hand: run the first-alpha
pipeline, edit every file that names the version, then publish from the owner's
own machine. The expensive part already exists and stays: gated native builds,
eleven exact packages, signed checksums and create-once immutable releases
([ADR 0016](0016-final-artifact-release-trust.md),
[ADR 0037](0037-public-binary-release-distribution.md),
[ADR 0040](0040-owner-authorized-linux-releases.md)). What is missing is a rhythm
around them. The cadence is set by effort, so `main` collects weeks of work
between alphas.

## Decision

1. **A weekly train that leaves on time.** One release a week, built from the
   `main` commit at a fixed weekly cut, rehearsed the next day and published on
   Sunday. The date is fixed and the scope flexes: what is merged, green and
   documented at the cut ships, and the rest waits one week. A week is skipped,
   with a short report that says why, when no user-visible change fragment has
   merged since the last tag, when `main` or a required gate is red, when a
   release-blocker issue is open, or when the owner marks the week as no-train.
2. **Trunk-based development.** `main` stays releasable, branches stay short,
   unfinished features merge switched off, and there is no standing release
   branch. Each release is one exact `main` commit. Automation proposes the
   version, changelog and notes in a pull request on a `train/` branch. It never
   uses `release/`, because a merged `release/` pull request starts the stable
   workflow.
3. **Automate everything except the decision.** Preparation, rehearsal, the
   final build and publication run in CI. Merging the release pull request is the
   go for scope. Publication waits for an approval that records who decided, for
   the first four trains, and after that for the merge alone. The owner-run
   publisher of today stays as a tested fallback.
4. **Start unsigned, say so.** Weekly releases stay on the alpha channel with the
   `0.0.N-alpha` version scheme, one patch step per train, and the existing
   unsigned disclosure. Signing arrives later and does not gate the cadence.
   Every release states its trust level. Promotion to a recommended download is a
   separate, slower step that moves a link and never bytes.
5. **A freeze with a check.** From the cut until publication only fixes for
   regressions found in the candidate merge, and changes to the release machinery
   stop earlier in the week. The freeze is a convention with a check that first
   only reports; the owner can override it and the report says so.
6. **One pipeline for everything.** A hotfix runs the same gates as a weekly
   release. Only the waiting time shortens.
7. **Starting point.** The pending `0.0.6-alpha` is published first with today's
   process, so the first train is `0.0.7-alpha`. Change fragments that no release
   consumed are assembled once into one historical changelog section, so none of
   their text is lost.
8. **Measure it.** DORA's five delivery metrics are read from GitHub data in CI.
   No product telemetry is added.

## Alternatives and why they were rejected

- **Calendar versions.** A four-digit year does not fit the Windows installer's
  version limits. A two-digit form such as `26.52.0` would fit, but it gains
  nothing while the product is alpha and loses the meaning of SemVer steps.
  Revisit when the product leaves alpha.
- **A long-lived release branch** adds a second line of development that drifts
  from `main`. Trunk plus a short freeze gives the same stability with one line.
- **Fully automatic publication** removes the one point where a person reads what
  ships, for unsigned builds from a single maintainer. It stays a later choice,
  made from the measured change fail rate.
- **A long freeze or beta stage** stretches lead time past the point of a weekly
  train. A short soak between rehearsal and final build is enough for alphas;
  stable releases can lengthen it.
- **Waiting for signing before the cadence** blocks on identity validation that
  runs outside the repository, for builds that are already disclosed as unsigned.
- **Always shipping, or no freeze**, would publish a weak build in a quiet week
  or a moving candidate in a busy one.

## Contract and boundaries

- **One commit, immutable output.** Tags are annotated, created after every gate
  passes and never moved or deleted. Published assets are never edited. A mistake
  is fixed by a clarification of the notes or a new version, and a bad release is
  withdrawn by a banner and by pointing the recommended download back.
- **One version source.** The workspace version in the root `Cargo.toml` is the
  only hand-written version, and release tooling reads it.
- **Ownership, in terms of ADR 0040.** Duties are separated by environment and
  credential, not by headcount. The owner is accountable for every role. The job
  that publishes is the only one that can write releases, signing credentials are
  visible only to the signing job, and secrets live in environments restricted to
  `main`, never in pull request runs. A scheduled run's actor is never trusted for
  authorization; the approval and the exact-commit checks are.
- **Degrade, never break.** A missing GitHub App, credential, reviewer, runner or
  history lowers what the train does and the report says so. Every step runs on
  hosted runners and none touches a maintainer's machine, so a machine without
  WSL, systemd, Docker or another optional tool behaves the same.
- **Where numbers live.** This record holds the shape. Times, thresholds and
  procedures live in the [runbook](../RELEASE-TRAIN.md), which changes more often.

## Consequences

Users get a predictable cadence and small weekly batches, and a skipped week
costs nothing. The price is discipline: `main` must stay releasable, product
merges pause over a weekend, and changes to workflows and release tooling wait
for the start of the week. The first trains are unsigned and say so. The release
guides describe today's process until the pull request that delivers each
mechanism updates them, and the runbook marks every part that does not exist yet.

## Off-switch and rollback

The repository variable `AUTOMEXIA_RELEASE_TRAIN=off` turns every scheduled action
of the train off, in the pattern of `AUTOMEXIA_DEPENDENCY_WATCH=off`. Manual
dispatch of the existing release path keeps working. Every automated action also
has a read-only mode. Nothing runs differently because of this record: revert its
pull request to withdraw the decision. Once the automation exists, set the
variable to `off` and follow [Releasing](../../RELEASING.md).
