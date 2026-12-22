Added

- Add the `Release train` workflow, which every Friday collects the repository's facts and writes the weekly release train's plan to the job summary, and creates nothing else. It stays silent until the repository variable `AUTOMEXIA_RELEASE_TRAIN` is `plan-only` or `on`, can be dispatched at any time with an optional version to require and a UTC time to simulate, and has a `smoke` mode that checks the release bot GitHub App. The free-plan contract now allows three scheduled workflows and one environment, used only by that smoke job.
