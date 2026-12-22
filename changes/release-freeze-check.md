Added

- Add a release freeze check. `.github/workflows/release-freeze.yml` tells a pull request on `main` whether it lands in the weekly train's freeze (workflows and release tooling from Wednesday night, everything from the Friday cut until the train closes), passes the release pull request and `release-fix` pull requests, and only reports unless `AUTOMEXIA_FREEZE_MODE=enforce`. The train report shows the current freeze and the release fixes merged through it. See [Release train](../docs/RELEASE-TRAIN.md).
