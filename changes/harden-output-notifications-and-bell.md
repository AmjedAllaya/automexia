Security

- Escape OSC 9 and OSC 777 notification text before building a Windows toast,
  so terminal output cannot inject toast elements such as buttons, protocol
  activations or remote images. Text containing `<` or `&` is now shown instead
  of silently failing to load.
- Bound output-requested desktop notifications to 256 title characters, 2048
  body characters and three notifications per five seconds. This also bounds
  the sender threads a program can start.
- Escape markup in Linux notification bodies when the notification server
  renders body markup, so output cannot add links or load remote images.
  Control characters are removed from notification titles and bodies.
- Coalesce BEL output to at most one bell event per 200 ms per pane. A stream
  of BEL bytes no longer queues one UI event, and on Linux one audio thread,
  per byte.

Changed

- Programs can raise desktop notifications through output (OSC 9 and OSC 777)
  only while their window is unfocused. Settings > Terminal > Program
  notifications, or `from-output = false` in the `[notifications]` table, turns
  them off.

Fixed

- The native window title now follows the selected tab. The periodic title
  refresh previously set it once per tab, leaving the last tab's title shown.
- Untitled output notifications are labelled Automexia Terminal instead of Rio.
- Windows notifications use the application ID that the installer's Start menu
  shortcut registers. They previously used an ID nothing registered.
- Linux notifications name Automexia Terminal and use its icon and desktop
  entry instead of Rio's.
