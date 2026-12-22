Added

- On Windows, Settings > Shell now shows the WSL version, running
  distributions and keep-warm state, and offers Balanced, Fast and Low memory
  profiles for the memory WSL holds. The Low memory size is suggested from the
  PC's own memory and you can change it. A profile is written to `.wslconfig`
  only after you confirm it, can be undone, and applies when WSL next starts.
  Automexia never restarts WSL for it. Where profiles cannot be used, the row
  says why.
- Settings > Shell can also limit how long WSL stays ready after you close
  Automexia, from stop on close to 4 hours, and
  `[wsl] keep-warm-after-close-minutes` takes any number of minutes. The default
  is unchanged: WSL stays ready until you sign out.
