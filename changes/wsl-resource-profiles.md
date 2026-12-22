Added

- On Windows, Settings > Shell now shows the WSL version, running
  distributions and keep-warm state, and offers Balanced, Fast and Low memory
  profiles for the memory WSL holds. The Low memory size is suggested from the
  PC's own memory and you can change it. A profile is written to `.wslconfig`
  only after you confirm it, can be undone, and applies when WSL next starts.
  Automexia never restarts WSL for it. Where profiles cannot be used, the row
  says why.
