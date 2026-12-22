Added

- Quick Actions can open a host saved in the Connection Hub. **New Quick Action**
  has a new **Connect to a saved host** choice: pick a saved host (or **Ask me each
  time**), optionally add one command to run there, and use it like any action.
  The review shows the exact `ssh` command and names the host, nothing connects
  until you press Enter, and a host the Connection Hub marks as production asks
  for a second confirmation. A shortcut keeps only which host it opens, so renaming
  a host or changing its address in the Connection Hub updates every shortcut; Quick
  Actions never adds or edits hosts. List rows and **Manage saved actions** show
  which host a shortcut opens, or that it is no longer saved, and exports say how
  many shortcuts tied to a saved host were left out. See
  [SSH shortcuts](../docs/user-guide/quick-actions.md#ssh-shortcuts) and
  [ADR 0115](../docs/adr/0115-ssh-host-shortcuts.md). Shortcuts add an `ssh-host`
  template to the schema 1 actions file: before downgrading, export your actions
  and remove them.
