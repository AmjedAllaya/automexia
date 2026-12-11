Fixed

- The Connection Hub connection review now shows a **Copy command** button
  beside Cancel, so the reviewed SSH command can be copied with the pointer as
  well as with `C`. The copy shortcut was previously invisible, and pointer users
  could not copy at all while managed launch is unavailable. The footer and status
  line name the shortcut and say that managed launch is pending security review
  instead of asking for an approval that cannot be given. Button captions shorten
  to fit narrow windows and large text instead of overlapping their neighbors.
  A failed clipboard write is still reported as a failure. Regression tests cover
  the four-button action row at small, normal and large sizes, the pointer hit,
  and the inert state when no connection is prepared.
