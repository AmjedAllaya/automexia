Fixed

- `theme` and `adaptive-theme` in `config.toml` now load the built-in themes by
  name, such as `theme = "obsidian-mist"` or
  `adaptive-theme = { dark = "catppuccin-mocha", light = "catppuccin-latte" }`.
  Before, they only looked in the configuration's `themes/` folder, so naming a
  built-in theme failed unless you first saved a copy. A file of the same name in
  `themes/` still takes precedence. The built-in theme set now has one owner, and
  a test fails if a file in `themes/` is not registered, so a new theme cannot
  ship without appearing in the Theme Gallery and configuration.
