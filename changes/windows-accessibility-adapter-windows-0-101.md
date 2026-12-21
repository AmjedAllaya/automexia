Changed

- Port the vendored Windows accessibility adapter to the `windows` 0.101 COM
  bindings, and move `rio-notifier`, `xtask` and the application to the same
  generation together with `process-wrap` 11. UIA behaviour, error codes and the
  foreign text-range rejection are unchanged. Toast notifications and the
  accessibility adapter now share one set of Windows bindings; the graphics
  libraries that still use the previous generation are recorded in `deny.toml`.
- Note that `process-wrap` 11 reports a job-object child as finished only when
  its whole job is empty. Automexia already terminates the job when the leader
  exits, so process-tree ownership behaves as before.
- Record the review of the new dependencies in `supply-chain/reviews`.
- Run the Windows adapter's own UI Automation tests in the native accessibility
  workflow. They previously had to be run by hand on a Windows desktop.
