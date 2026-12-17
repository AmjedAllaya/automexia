Added

- Add a real Quick Actions manager. **Manage saved actions** now opens a list that
  says how much is saved, is sorted the same way every time (your actions, then
  imported ones and starters, each by name), can be filtered to your actions,
  starters, turned-off actions, or actions for other shells, and opens one page per
  action with its whole command, risk, shells, source, and why it is missing from
  the terminal you are in. From that page an action can be edited, turned on or
  off at once, duplicated, or deleted after a confirmation that starts on the safe
  choice.
- Add **Change many at once…** to turn every action in a filter on or off, or delete
  them all after the names are listed, and an **Undo** row that takes the last
  change back exactly. Every change is one all-or-nothing, revision-checked save,
  so a change made from an out-of-date view is refused instead of overwriting
  another window.

Changed

- Saving, discarding or deleting from the editor opened in the manager returns to the
  manager instead of the action center, and the empty state offers starters, import
  and creating one.
