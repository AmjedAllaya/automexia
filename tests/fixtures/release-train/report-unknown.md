## Release train report

**Decision: NO-GO** for Sunday 2026-12-27 (alpha channel). A person decides; nothing here publishes.

Week 2026-W52. Head of the default branch: ` 9f3c2a1 `.
Release pull request: the open pull request list was cut short.

| Check | State | Blocks alpha | Blocks stable | Detail |
|---|---|---|---|---|
| CI and main policy on the candidate are green | **unknown** | yes | yes | the head commit of the default branch or its checks could not be read |
| No open release blocker or dependency-watch issue | **unknown** | yes | yes | the open issues could not be read; the open issues could not be read |
| A user-visible change since the last release | **unknown** | yes | yes | the changelog fragments could not be read |
| Release pull request: version, notes and only the release preparation | **unknown** | yes | yes | the open pull request list was cut short |
| Rehearsal passed for all eleven packages, with reproducibility | **unknown** | yes | yes | the open pull request list was cut short |
| Performance trend green within eight days | **unknown** | yes | yes | the workflow's runs could not be read |
| Deep assurance green within eight days | **unknown** | no | yes | the workflow's runs could not be read |
| Upgrade and configuration round trip passes | pass | yes | yes | the previous release reads a configuration the candidate wrote |
| Signing state matches the disclosure in the notes | **unknown** | yes | yes | the open pull request list was cut short |
| S1 and S2 controlled performance and native evidence | not run | no | yes | no controlled runner has reported evidence |
| Owner dogfooding on each platform | not run | no | yes | nothing is recorded by the train |
| Highlights in the release notes reviewed by a person | **unknown** | yes | yes | the open pull request list was cut short |

### What to do

- **CI and main policy on the candidate are green** (blocks): Make every required check on the head of the default branch pass.
- **No open release blocker or dependency-watch issue** (blocks): Close or downgrade every open release-blocker and dependency-watch issue.
- **A user-visible change since the last release** (blocks): Without a user-visible change fragment the week is skipped.
- **Release pull request: version, notes and only the release preparation** (blocks): Run the Release train workflow in mode prepare and fix what the gate reports.
- **Rehearsal passed for all eleven packages, with reproducibility** (blocks): Run the Release train workflow in mode rehearse and fix every failing gate.
- **Performance trend green within eight days** (blocks): Run the Performance trend workflow on the default branch and fix the regression it reports.
- **Signing state matches the disclosure in the notes** (blocks): Keep the signing text of the release notes as the generator writes it.
- **Highlights in the release notes reviewed by a person** (blocks): Rewrite the highlights in the release pull request and remove every DRAFT marker.
- **Deep assurance green within eight days** (does not block): Run the Deep assurance workflow (nightly.yml) on the default branch and fix what fails.
- **S1 and S2 controlled performance and native evidence** (does not block): Needs controlled runners, which are not set up. Reported for alphas and required for stable releases.
- **Owner dogfooding on each platform** (does not block): Try the release on each platform and write what you tried in this issue.

### What ships next

No changelog fragment is waiting.
