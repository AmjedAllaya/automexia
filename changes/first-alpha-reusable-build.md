Changed

- The first-alpha build workflow is now callable as well as dispatchable, so the weekly release scheduler can start the same jobs instead of a copy of them. It takes a version, commit, channel, mode and acknowledgement, receives the version, commit, tree and signed bundle name back, and never inherits secrets or gains a write permission.
- The workflow no longer names a release version or filters on the person who started it. The version comes from `Cargo.toml` (the macOS image name follows it), and a tested script decides from the run's event who may start a build: the repository owner's manual dispatch or a scheduled run, never anything else, and only for the exact current `main` commit.
- The workflow structure test now fails if a release version literal, an extra trigger, a job-level actor condition, inherited secrets, a request value written into a script, or a drift in the caller interface returns.
