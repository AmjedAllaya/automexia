Added

- `automexia agent setup` connects the AI agents on your machine in one guided step. It finds Claude Code and Codex on your `PATH`, lists exactly which hooks it would add to each agent's settings file and the starter rule file it would write, asks before changing anything, and keeps the same backups as `automexia agent hooks install`. `--dry-run` only shows the list, `--yes` applies without asking, and `--agent` with `--settings-file` connects an agent that lives elsewhere, such as inside WSL. Running it again changes nothing that is already in place.
