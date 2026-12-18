Fixed

- Fix Quick Actions that were hard to use or silently did nothing. The review now
  shows the whole command however long it is, and a reason an action cannot be used
  is shown in full instead of being cut off. Pasting works in the value prompt as
  well as the editor fields and no longer drops a command that ends with a line
  break. Pressing Enter on an empty required value, or typing a value your shell
  cannot carry safely such as a `%` in CMD, asks again with the reason instead of
  doing nothing. A command whose first word is a path such as `./deploy` is
  refused with a clear sentence. Messages that spoke in internal terms now say what
  to do, a save that fails says why and what to do next, and a refused save
  highlights the row to change. Leaving the editor without changes no longer asks
  to discard them.

Changed

- Starter actions you added can now be turned off or deleted from Manage saved
  actions, as the guide always said; they open on their own page instead of being
  copied, and **Duplicate to change it** makes an editable copy. Manage saved
  actions shows whether each action is off, a starter, its risk and its shell, an
  action saved for another shell or turned off is explained on a page after the
  save, adding a starter returns to its pack with a confirmation, and an import
  preview names the actions it holds, their risk, and which would replace yours.
  The starter review also shows the whole command.

Added

- Add **Fill from a table** to the Quick Action editor so a command with blanks can
  be filled from a row picked in a table without writing a `table_row` section by
  hand. The empty table list now explains this in plain words.
