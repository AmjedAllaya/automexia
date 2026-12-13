Fixed

- On macOS system Bash (3.2) and any other Bash older than 4.4, every command
  now produces one command-start marker instead of two. The extra marker
  appeared before the prompt was drawn, so the terminal could treat a finished
  command as still running ("command did not complete at a fresh prompt") and
  mis-time or mis-group command results. Bash 4.4 and newer, Zsh and Fish are
  unchanged.
