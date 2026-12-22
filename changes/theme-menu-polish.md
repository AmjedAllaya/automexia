Changed

- The shell prompt, folder listing badges and `eza` colors, the CMD prompt and
  PowerShell's editor colors now use the theme's ANSI palette instead of fixed
  RGB and 256-color values. They were tuned for dark backgrounds and were hard
  to read on Arctic Day and Catppuccin Latte. On dark themes they now take each
  theme's own shades.

Fixed

- Dialog, menu, search and suggestion shadows are much softer on light themes,
  where the dark-theme shadow read as a heavy grey frame.
- The multiline paste review and the WSL setup dialog have a visible edge.
- Theme gallery swatches that match the card behind them, such as a light
  theme's own background, are outlined so they can be seen.
- Connection Hub section tabs are wide enough for their labels, so shortcut
  keys no longer overlap the next tab.
