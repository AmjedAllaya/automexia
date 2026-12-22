## Release train report

**Decision: NO-GO** for Sunday 2026-12-27 (alpha channel). A person decides; nothing here publishes.

Week 2026-W52. Head of the default branch: ` 9f3c2a1 `.
Release pull request: #7, ` 0.0.7-alpha ` at ` 111111111111 `.

| Check | State | Blocks alpha | Blocks stable | Detail |
|---|---|---|---|---|
| CI and main policy on the candidate are green | pass | yes | yes | every required check passed on the head of the default branch (` 9f3c2a1 `) |
| No open release blocker or dependency-watch issue | pass | yes | yes | no release-blocker or dependency-watch issue is open |
| A user-visible change since the last release | pass | yes | yes | at least one user-visible change is waiting in changes/ |
| Release pull request: version, notes and only the release preparation | pass | yes | yes | #7 prepares ` 0.0.7-alpha ` and passed the gate ([details](https://github.com/example/terminal/actions/runs/5)) |
| Rehearsal passed for all eleven packages, with reproducibility | pass | yes | yes | 11 packages and 2 SBOMs from ` 111111111111 ` passed every gate, reproducibility included |
| Performance trend green within eight days | **fail** | yes | yes | the newest run, on 2026-12-24, did not pass ([details](https://github.com/example/terminal/actions/runs/900)) |
| Deep assurance green within eight days | pass | no | yes | a run passed on 2026-12-24 ([details](https://github.com/example/terminal/actions/runs/900)) |
| Upgrade and configuration round trip passes | pass | yes | yes | the previous release reads a configuration the candidate wrote |
| Signing state matches the disclosure in the notes | pass | yes | yes | the gate proved the notes carry the generator's own unsigned-alpha disclosure |
| S1 and S2 controlled performance and native evidence | not run | no | yes | no controlled runner has reported evidence |
| Owner dogfooding on each platform | not run | no | yes | nothing is recorded by the train |
| Highlights in the release notes reviewed by a person | pass | yes | yes | no DRAFT marker remains and the notes pass their check ([details](https://github.com/example/terminal/actions/runs/6)) |

### What to do

- **Performance trend green within eight days** (blocks): Run the Performance trend workflow on the default branch and fix the regression it reports.
- **S1 and S2 controlled performance and native evidence** (does not block): Needs controlled runners, which are not set up. Reported for alphas and required for stable releases.
- **Owner dogfooding on each platform** (does not block): Try the release on each platform and write what you tried in this issue.

### What ships next

No changelog fragment is waiting.
