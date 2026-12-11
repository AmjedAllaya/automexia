Changed

- Move the agent workspace into its own first-party extension crate and
  declare its identity and authority in an extension manifest. Nothing changes
  for people using it: `[agents]`, `automexia agent` and the hooks already
  installed in Claude Code and Codex keep working. This is the first step of
  taking the feature out of the terminal core (ADR 0108).
