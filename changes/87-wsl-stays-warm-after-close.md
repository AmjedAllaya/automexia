Changed

- On Windows, `wsl` stays fast after you close and reopen Automexia. Automexia
  now starts a small background helper as soon as it opens, instead of a few
  seconds later, and the helper keeps WSL running after Automexia closes, so a
  reopened Automexia or a `wsl` typed in PowerShell or cmd no longer waits for
  the distribution to boot. The helper runs at low priority, uses no CPU while
  it waits, and ends when you sign out, run `wsl --shutdown`, or set
  `keep-warm = false` under `[wsl]`.
- The manual deep-assurance workflow measures cold and warm WSL starts, shell
  startup, Windows `PATH` lookups and systemd boot and login waits, and checks
  the background helper against a real distribution.
