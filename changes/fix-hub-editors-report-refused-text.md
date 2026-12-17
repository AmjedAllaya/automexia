Fixed

- The saved-connection editor and the vault (credential source) editor in the
  Connection Hub dropped text that did not fit a field or that held control or
  bidirectional characters, with no sign at all. Pasting a long host, a long name
  or a string with a hidden character looked like a keyboard that had stopped
  working. The edit is still refused unchanged, but the editor now says why (the
  text is longer than the field allows, or it has characters the field cannot hold)
  in its status line and to screen readers, and the notice clears on the next
  accepted edit. Other notices, such as a save result, are never cleared by typing.
  Regression tests cover over-long and hostile text in both editors and in the
  short port field.
