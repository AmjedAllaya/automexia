Fixed

- The `working-dir` setting, `--working-dir` and a profile's fixed folder
  accept a leading `~` for your home folder.
- A folder that is missing or cannot be entered no longer stops a new session
  from starting. It starts in the default folder, and Automexia names the folder
  it could not open. This also covers a new tab or split whose inherited folder
  was removed, and a restored session.
