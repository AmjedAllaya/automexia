Changed

- A pull request check that failed only because GitHub had no free hosted macOS
  runner (a job cancelled after about 15 minutes with no steps and the annotation
  "The job was not acquired by Runner of type hosted even after multiple
  attempts") is now re-run automatically, at most twice. A job that ran and
  failed, a run cancelled by a newer push or by a person, a fork's run and every
  release workflow are never re-run. The repository variable
  `AUTOMEXIA_CI_CAPACITY_RETRY=off` stops it. See `docs/CI-ASSURANCE.md`.
