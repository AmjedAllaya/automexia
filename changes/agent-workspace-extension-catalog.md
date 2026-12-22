Changed

- The agent workspace is now listed in Extensions in the command palette like the other optional extensions, starts off, and can be turned on or off there without editing the configuration. Your choice in Extensions wins; until you use it, `[agents] enabled` still decides, so existing configurations keep working, and an extension turned on by the file shows as on in the list. `automexia agent status` and `automexia agent doctor` now follow the same rule and say how to turn the workspace on.
