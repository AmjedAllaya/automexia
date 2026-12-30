Added

- Answer an AI agent's approval requests inside the window. With the agent
  workspace on, each request appears as a card with **Allow**, **Deny**, **Show
  pane** and **Later**, and `Ctrl+Shift+Y` (`Cmd+Shift+Y` on macOS) answers it
  from the keyboard. See
  [approvals in the window](../docs/user-guide/agent-workspace.md#approvals-in-the-window).

Changed

- With the agent workspace on, an agent that asks now waits for the window up to
  the approval timeout, even when no board runs. Set `cards = false` under
  `[agents]` to keep the previous behavior.
