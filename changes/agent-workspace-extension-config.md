Changed

- The `[agents]` table of the configuration is now read by the agent workspace extension instead of the terminal core, with the same keys (`enabled`, `on-error`) and meaning. A table with a misspelt key or a wrong value no longer makes the whole configuration fall back to defaults: the agent workspace stays off, the reason appears in `automexia agent status`, and every other setting still applies.
