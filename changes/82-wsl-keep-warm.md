Added

- On Windows, after you use WSL in Automexia, Automexia keeps that distribution
  running while it is open, so the next `wsl` skips the distribution's boot. If
  you used WSL in Automexia within the last 14 days, the distribution starts a
  few seconds after Automexia opens. Set `keep-warm = false` under `[wsl]` to
  let WSL stop idle distributions again.
