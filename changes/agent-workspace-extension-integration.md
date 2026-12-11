Changed

- The agent workspace's own command line, pane environment and state paths now live in the agent workspace extension instead of the terminal application. `automexia agent` accepts the same arguments, prints the same help and uses the same exit codes, the `AUTOMEXIA_AGENT_*` variables and `WSLENV` entries are unchanged, and hooks already installed in Claude Code and Codex settings keep working. The application only hands the extension a small set of facts and the `[agents]` settings, and the console launcher still serves a hook without starting the desktop executable.
