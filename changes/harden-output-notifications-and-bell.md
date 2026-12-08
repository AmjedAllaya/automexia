Security

- Escape OSC 9 and OSC 777 notification text before building a Windows toast,
  so terminal output cannot inject toast elements such as buttons, protocol
  activations or remote images. Text containing `<` or `&` is now shown instead
  of silently failing to load.
- Bound output-requested desktop notifications to 256 title characters, 2048
  body characters and three notifications per five seconds. This also bounds
  the sender threads a program can start.
- Coalesce BEL output to at most one bell event per 200 ms per pane. A stream
  of BEL bytes no longer queues one UI event, and on Linux one audio thread,
  per byte.

Fixed

- The native window title now follows the selected tab. The periodic title
  refresh previously set it once per tab, leaving the last tab's title shown.
- Untitled output notifications are labelled Automexia Terminal instead of Rio.
