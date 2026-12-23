# Governance on GitHub Free (public repository)

The source repository is public. The machine-readable local policy is
`repository-protection.json`. What GitHub actually applies is read by
`tools/ci/github_state_audit.py`, which sends GET requests only; see
[GitHub settings audit](../docs/CI-ASSURANCE.md#github-settings-audit).

On a public repository, GitHub Free offers rulesets, classic branch protection,
environments with required reviewers, artifact attestations, dependency review,
code scanning, secret scanning and push protection at no cost. Being available
is not being enforced. The audit of 2026-12-20 found no ruleset, no classic
branch protection and no tag rule on GitHub, so nothing in this guide is
server-enforced yet. The contract lists these controls under
`public_repository_features_not_adopted`; each one leaves that list in the
change that adopts it. Server-side rules for `main`, `v*` tags and train
branches are planned (release-train step 34).

Until those rules exist, keep repository write and admin access limited to
people who are trusted with release authority.

The release ceremony the repository enforces through its own workflows is:

```text
internal release/X.Y.Z PR -> main -> merged -> post-merge validation -> release gates -> tag -> release
```

The workflow verifies current-main identity, same-repository origin, stable SemVer, version consistency, optional independent approvals, optional distinct merger, release uniqueness, protected-path separation, action SHA pinning, security/dependency gates, final native package execution, reproducibility, checksums and SBOMs.

Pull requests also run the repository-owned `Pull request policy` check, which counts exact-head independent approvals for protected paths. It reports by default and blocks only when the repository variable `AUTOMEXIA_PROTECTED_PATH_REVIEW` is `enforce`; see [CI assurance](../docs/CI-ASSURANCE.md#pull-request-policy). Until a ruleset requires it, the check can be changed by someone with write access, so it records the rule but does not replace the access limits above.

The separate `release/linux/X.Y.Z` lane uses the owner-only policy accepted in
[ADR 0040](../docs/adr/0040-owner-authorized-linux-releases.md). The pinned human
owner must author, merge, trigger and rerun publication, with a same-repository
merged PR and exact current-main identity. It does not require a second person.
The public binary archive retains its existing branch and immutable-tag rules;
release publication does not modify its protected metadata branch.

## Release train settings

These are set under the repository's Settings, Secrets and variables, Actions.
None of them is needed for pull requests to run.

| Name | Kind | What it does |
|---|---|---|
| `AUTOMEXIA_RELEASE_TRAIN` | variable | `plan-only` or `on` lets the schedule run; anything else leaves the train silent |
| `AUTOMEXIA_TRAIN_SKIP` | variable | ISO weeks to skip, or `off` to pause |
| `AUTOMEXIA_TRAIN_DEEP` | variable | `off` stops the Thursday deep assurance start |
| `AUTOMEXIA_UPGRADE_GATE` | variable | `block` makes a failed upgrade check stop a release |
| `AUTOMEXIA_FREEZE_MODE` | variable | `off`, `report` (the default) or `enforce` |
| `AUTOMEXIA_FREEZE_PIPELINE_START`, `AUTOMEXIA_FREEZE_CUT`, `AUTOMEXIA_FREEZE_DEADLINE` | variables | The freeze windows, each a weekday and a UTC time |
| `AUTOMEXIA_RELEASE_APP_CLIENT_ID` | variable | The release bot App |
| `AUTOMEXIA_RELEASE_APP_PRIVATE_KEY` | secret of the `release-prepare` environment | The release bot's key; limit the environment to `main` |
| `AUTOMEXIA_RELEASE_MINISIGN_SECRET_KEY` | secret | Signs the release checksums; rehearsals never read it |

The train's labels are listed in [`release-labels.json`](release-labels.json) and
created by the train. The [runbook](../docs/RELEASE-TRAIN.md) says when each of
these is used.

## Re-running the audit

Run the audit after any change to plan, visibility, collaborators, rulesets,
environments or security settings, and before claiming that a control is
enforced:

```text
python3 tools/ci/github_state_audit.py --output github-settings-audit.md
```

On Windows, use `python` or `py` instead of `python3`. The tool needs only
Python. It takes its token from `GH_TOKEN` or `GITHUB_TOKEN`, or from
`gh auth token` when the GitHub CLI is installed and signed in. The GitHub CLI
token of a repository administrator reads every setting. A fine-grained token
limited to this repository, with read-only access and a short expiry, also
works; delete it afterwards. Settings that the token may not read are listed as
not readable, never guessed. The report holds setting names and states only:
GitHub never returns secret values, and variable values are discarded.
