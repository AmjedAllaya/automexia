Added

- Save the command you just ran with two keys: `Ctrl+Shift+E` (`Cmd+Shift+E` on macOS) shows
  it with a suggested name, and Enter saves it as a
  [Quick Action](../docs/user-guide/quick-actions.md#save-a-command-in-two-keys). It is also
  in the Quick Actions list, in **Last-command actions** and in the command palette.
- Searching Quick Actions for something you have not saved offers to save what you typed.

Changed

- **New Quick Action** opens on a field for the command instead of a page of kinds: type it,
  press Enter and name it. A `{name}` in it is asked for each time. Workflows, saved hosts
  and ready-made actions start from the same page.
- Before saving a command that seems to hold a password or token, Quick Actions says so and
  offers to change it first. Alias import now also leaves out an address that contains a
  password.

Fixed

- The Quick Actions list opens with its first action highlighted, and a search highlights its
  best match.
- A key held with `Ctrl` or `Cmd` no longer types its letter into the command palette.
