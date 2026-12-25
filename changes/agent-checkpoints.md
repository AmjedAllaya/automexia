Added

- Checkpoints: before an agent works on a prompt, Automexia saves a copy of the
  project's files. `automexia agent checkpoint list`, `show` and `restore` see
  and undo what changed. On with the agent workspace; turn it off with
  `checkpoints = false` under `[agents]`. See the
  [agent workspace guide](../docs/user-guide/agent-workspace.md#checkpoints).
