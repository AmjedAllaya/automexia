Changed

- On Windows, the first `wsl` no longer waits for a distribution to boot.
  Automexia starts WSL in the background a few seconds after it opens, without
  needing an earlier WSL use, and the installed version also starts it when you
  sign in to Windows if you opened Automexia in the last 14 days. The sign-in
  helper runs at low priority and ends when you sign out, run `wsl --shutdown`,
  or set `keep-warm = false` under `[wsl]`.
