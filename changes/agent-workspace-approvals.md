Added

- Add an optional agent workspace for Claude Code and Codex. Turn it on with
  `[agents] enabled = true`, connect an agent with `automexia agent hooks
  install`, and run `automexia agent board` to see which agent pane is working,
  waiting for you, finished or failed, and to approve or deny risky commands in
  one place. It is off by default and changes no pane until enabled.
- Add a rule file (`automexia agent rules init`) that can allow, deny or ask
  about commands and file paths before a card appears. Deny rules also catch a
  command inside `bash -c`, `sudo` or `env`. Rules are a guardrail, not a
  sandbox.
- Add a hash-chained audit log of what each agent ran and who decided, with
  `automexia agent audit verify`. Secrets are removed before anything is
  recorded or shown.

Security

- Treat agent hook payloads, spool files, rule files and the text shown on
  approval cards as untrusted: bound their size, reject unknown fields and
  versions, and strip control characters and direction overrides before
  printing. A hook that cannot decide says nothing and exits successfully, so
  the agent keeps its own prompt and a missing or older Automexia never blocks
  an agent.
