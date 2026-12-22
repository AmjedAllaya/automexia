Added

- Add `tools/ci/release_train.py`, the one tested module that decides the weekly release train: `collect` reads the repository's facts through read-only GitHub API requests into a state file, `plan` prepares a release or skips the week with every reason that applies (no user-visible fragment, a required check that is not green on the head commit, an open release-blocker or dependency-watch issue, the owner's `AUTOMEXIA_TRAIN_SKIP` mark, a previous train still open, or data that cannot be read), and `next-version` picks the alpha or stable version. No workflow calls it yet.
