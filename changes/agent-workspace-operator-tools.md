Added

- Add `automexia agent doctor`, which explains in words whether the agent
  workspace, a board, each agent's hooks, the rule file, the audit log and a
  managed policy are connected, and prints the command that fixes each
  problem. Machines without an agent, without Git or with the workspace off get
  notes, not failures.
- Add `automexia agent worktree add`, `list` and `remove`, which give each agent
  task its own Git worktree and branch so parallel agents stop overwriting each
  other. Removal keeps uncommitted work unless you pass `--force`.
- Add a signed managed policy for teams. An administrator signs a rule file with
  `automexia agent policy keygen` and `sign`, deploys it to an
  administrator-only folder, and the board layers it over each person's rules so
  a person's `allow` cannot override a managed `deny` or `ask`. A policy that
  cannot be verified makes every call ask instead of being ignored.
- Add `automexia agent audit export`, which verifies the log and writes it as
  JSON lines or CSV, with filters by time, agent, decision, event and pane.

Security

- Treat the managed policy folder as untrusted input until the Ed25519
  signature, the policy hash and the trusted keys agree. Refuse links, oversized
  files and unknown fields, and say plainly when a folder is writable by the
  people the policy constrains.
- Neutralize spreadsheet formulas in CSV exports, write exports as private files
  and never replace an existing file without `--force`.
