# Delivery checklist

Apply only the sections authorized by the user.

## Review-ready change

- Outcome and acceptance criteria still match the request.
- Task-owned diff is minimal, coherent, and architecture-aligned.
- Unrelated dirty work is present only as untouched context.
- Production behavior, tests, docs, ADRs, roadmap/audits, and change fragment agree.
- No unfinished placeholder, debug bypass, temporary compatibility owner, or obsolete copy remains without explicit ownership and removal criteria.
- A final search found no obsolete path, duplicate authority, unreachable owner, stale TODO, hard-coded local identifier, unbounded operation, secret-bearing log, silent fallback, or stale documentation in the task scope.
- Errors are typed, actionable, bounded, and redacted; recoverable input does not panic.
- Unsafe code is minimal, encapsulated, documented with invariants, and has appropriate review/evidence.
- No real username, host, profile path, environment value, credentials, private history, or identifying provider output entered an artifact.

## Validation

- Diff and whitespace checks pass.
- Runtime evidence comes from verified isolated environments; local hook behavior does not bypass that boundary.
- A separate self-review of the final non-trivial patch is complete; required independent approvals remain separate.
- Conflict-marker and unmerged-entry checks pass.
- Skill and documentation validation pass when those files changed.
- Formatter and static checks pass for changed languages.
- New regression and legitimate control pass with a nonzero test count.
- Unexplained initial failures, skips, and unavailable combinations remain visible; reruns did not erase them.
- Owning target and affected integration gates pass.
- Architecture, feature reinforcement, dependency, security, privacy, workflow, packaging, and release-policy gates pass when applicable.
- Required fresh artifacts were generated and inspected.
- Required repository profile passed after the final edit.
- Current CI policy was consulted; the local hook's active or inactive status was verified rather than assumed, and hosted results identify the exact commit and jobs separately.
- Native and external evidence names only environments actually exercised.

## Pull request policy

Apply when preparing a pull request; the owner is `../../../../tools/ci/check_pr_policy.py` and its `Pull request policy` CI job (see `../../../../CONTRIBUTING.md`).

- The title is Conventional Commits compatible, for example `docs(agents): align skills with repository CI`.
- A `changes/` fragment exists, or an exempt label (`documentation`, `tests-only`, `internal-maintenance`) applies and is set on the pull request. Re-run only the policy check after editing the title or labels.
- The description follows `../../../../.github/pull_request_template.md`. When the contributor's machine must not run the local gate, state that the `cargo ready` item was covered by the hosted `CI` run instead, and tick it only after that run on the head commit passes; never tick it for a run that did not happen.
- Every commit carries a DCO `Signed-off-by` line (`git commit -s`).
- Protected paths changed in the diff require independent approvals bound to the head commit; the default mode reports rather than blocks, so state which mode the run showed.

## Commit

- User authorized commits.
- Staged paths and hunks were reread immediately before commit.
- Commit boundary is independently reviewable and revertible.
- Message describes final behavior and contains no private information.
- DCO sign-off is present.
- Created commit has the expected parent and tree.

## Push

- User explicitly authorized push.
- Upstream and remote target are unambiguous.
- Remote changes were fetched or inspected and integrated without discarding work.
- Push is fast-forward and targets only the intended branch.
- Remote branch resolves to the expected commit after push.
- Hosted checks, protection rules, or required reviews are reported separately from local validation.

## Handoff

State:

- what changed and why;
- architecture and reuse decisions;
- tests and artifacts inspected;
- native environments exercised;
- external or unavailable evidence;
- commit and remote identities when applicable;
- remaining risks or follow-up with exact owners;
- unrelated files left untouched.
