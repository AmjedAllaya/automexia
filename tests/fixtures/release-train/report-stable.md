## Release train report

**Decision: NO-GO** for Sunday 2026-12-27 (stable channel). A person decides; nothing here publishes.

Week 2026-W52. Head of the default branch: ` 9f3c2a1 `.
Release pull request: #7, ` 0.0.7-alpha ` at ` 111111111111 `.

| Check | State | Blocks alpha | Blocks stable | Detail |
|---|---|---|---|---|
| CI and main policy on the candidate are green | pass | yes | yes | every required check passed on the head of the default branch (` 9f3c2a1 `) |
| No open release blocker or dependency-watch issue | pass | yes | yes | no release-blocker or dependency-watch issue is open |
| A user-visible change since the last release | pass | yes | yes | at least one user-visible change is waiting in changes/ |
| Release pull request: version, notes and only the release preparation | pass | yes | yes | #7 prepares ` 0.0.7-alpha ` and passed the gate ([details](https://github.com/example/terminal/actions/runs/5)) |
| Rehearsal passed for all eleven packages, with reproducibility | pass | yes | yes | 11 packages and 2 SBOMs from ` 111111111111 ` passed every gate, reproducibility included |
| Performance trend green within eight days | pass | yes | yes | a run passed on 2026-12-22 ([details](https://github.com/example/terminal/actions/runs/700)) |
| Deep assurance green within eight days | pass | no | yes | a run passed on 2026-12-24 ([details](https://github.com/example/terminal/actions/runs/900)) |
| Upgrade and configuration round trip passes | pass | yes | yes | the previous release reads a configuration the candidate wrote |
| Signing state matches the disclosure in the notes | not run | yes | yes | stable releases need signed and notarized packages, which the train does not produce |
| S1 and S2 controlled performance and native evidence | not run | no | yes | no controlled runner has reported evidence |
| Owner dogfooding on each platform | not run | no | yes | nothing is recorded by the train |
| Highlights in the release notes reviewed by a person | pass | yes | yes | no DRAFT marker remains and the notes pass their check ([details](https://github.com/example/terminal/actions/runs/6)) |

### What to do

- **Signing state matches the disclosure in the notes** (blocks): Set up signing and notarization before the first stable release.
- **S1 and S2 controlled performance and native evidence** (blocks): Needs controlled runners, which are not set up. Reported for alphas and required for stable releases.
- **Owner dogfooding on each platform** (blocks): Try the release on each platform and write what you tried in this issue.

### What ships next

No changelog fragment is waiting.
