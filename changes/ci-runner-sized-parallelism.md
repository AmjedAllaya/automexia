Changed

- Hosted Rust quality now sizes its Cargo build jobs and test threads from the
  CPUs and memory of the runner it actually received instead of a fixed one and
  one, so a larger runner finishes its build and test steps sooner. The small
  2-CPU/8-GiB envelope that once lost runner communication still gets one of
  each, an unreadable CPU or memory size degrades to one, and the repository
  variables `AUTOMEXIA_CI_BUILD_JOBS` and `AUTOMEXIA_CI_TEST_THREADS` restore a
  fixed value without a code change. See `docs/CI-ASSURANCE.md`.
