Fixed

- ### Performance

  - The weekly performance trend workflow never started: its pause switch compared
    the repository variable with `0`, and GitHub compares a variable that was
    never set (null) with that text as the number 0, so the job was skipped on
    every scheduled run. It now runs unless the variable is `off` (or `0`), an
    unset variable means enabled, and the schedule still pauses without a code
    change. A manual dispatch is unchanged and always runs. A new contract test
    evaluates the condition the way GitHub does for an unset, empty, enabled and
    paused variable, and a second one rejects any workflow condition that compares
    a variable with a zero.
