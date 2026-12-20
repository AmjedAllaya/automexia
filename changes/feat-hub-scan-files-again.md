Added

- The Connection Hub can now scan the SSH configuration files you confirmed again
  without choosing them again. Press `U` or `F5`, or choose **Scan again**
  (**Rescan** in a narrow window) in the status line, after editing the file; the
  connection list picks up added, changed and removed hosts. The hint the Hub
  already showed for cached results ("refresh when ready") had no action behind
  it. The files are remembered in memory only, are replaced by the next confirmed
  scan, never touch disk and are gone when the terminal closes; the action reads
  only the files you confirmed and never grants new access. A failed scan keeps the
  connections you already had and can be retried. It is offered only after a
  confirmed scan and not while a host, tags, a pending change or the file review is
  open, and it never starts a connection. Tests cover the worker (it reads exactly
  the confirmed files, keeps the last good catalog on failure, is replaced by a new
  confirmation and is refused after shutdown), the controller (offered only when
  usable), the layout (a distinct footer target that never covers another control)
  and the keys on Latin and non-Latin layouts.
