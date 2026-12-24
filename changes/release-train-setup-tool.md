Added

- Add `tools/ci/release_train_setup.py`, which sets up the weekly release train for a repository owner: it turns the train on in report-only mode, limits the `release-prepare` environment to the default branch, and creates the release bot GitHub App from a manifest, storing its private key straight into the environment secret. See [Release train](../docs/RELEASE-TRAIN.md).
