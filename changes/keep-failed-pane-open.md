Fixed

- A pane no longer closes without a word when its program fails before you have
  typed into it, such as a WSL distribution that cannot start, a profile with a
  wrong path or a failing `-e` command. It stays open with the program's message
  and its exit code, and **Enter** closes it. See
  [when a program fails to start](../docs/user-guide/workspace.md#when-a-program-fails-to-start).
