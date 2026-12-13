Added

- ### Performance

  - A weekly hosted workflow now runs the performance fixes' same-run speedup
    rules and keeps a history of them, so a fix that is slowly lost is noticed
    between releases instead of only when someone dispatches the deep workflow.
    A speedup under 60% of the median of the newest eight recorded runs fails the
    run and is named in its summary; median times are listed with the same
    baseline and only warn. A run that drifted or failed is never recorded, so
    the baseline stays at the last good state until the cause is fixed or a new
    baseline is requested on dispatch. The run costs about 16 hosted Linux
    minutes a week, has read-only permissions and no secrets, and can be paused
    by setting the repository variable `AUTOMEXIA_SCHEDULED_PERFORMANCE` to `0`.
