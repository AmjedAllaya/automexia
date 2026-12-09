Added

- Add **Long values** and **Value colors** to Customizations → Inline tables, so
  the compact table layout and per-value colors can be changed without editing
  the configuration file. Choices follow the usual inherit, reset and preview
  rules; the configuration keys `overflow` and `semantic-colors` still apply when
  nothing is chosen in Settings.

Changed

- Store runtime preferences in `user-preferences-v17.toml`. A version-16 file is
  imported without being rewritten, so rolling back to the previous release
  keeps its saved choices. Older versions cannot carry the new table choices.
