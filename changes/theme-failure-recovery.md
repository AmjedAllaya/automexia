Fixed

- A mistyped theme name or a broken theme file no longer makes Automexia start
  without your settings. Only the colors fall back, and the report names the
  theme, line and color to fix. The same applies to an unreadable `[colors]`
  table in `config.toml`.
- Theme names containing dots load the file you named (`solar.v2` read
  `solar.toml`), and a trailing `.toml` is accepted.
- Profiles now use your edited copy of a built-in theme, as `theme` does.
- A light theme that sets only some colors no longer gets white tab titles and
  near-white text from the dark defaults.
- A saved gallery theme with a color from a newer version no longer resets the
  other saved settings.
