# ADR 0118: Program clipboard writes

Status: Implemented in source; native clipboard evidence is platform-specific.

## Context

Programs copy to the clipboard with OSC 52. Editors and multiplexers on a remote
host have no other way to reach it. Automexia dropped every OSC 52 request, yet
its primary device report listed clipboard access, so a program that asked was
told that copying worked and then failed without noticing. The report also listed
selective erase, which is not implemented.

## Decision

`program-clipboard-write`, also offered in Settings > Terminal & Output, lets
programs replace the clipboard. It is off by default.

- **Write only.** A query gets an empty reply, whatever the setting says. The
  clipboard is never read for it.
- **The pane in use.** A request is applied only when it comes from the active
  pane of the focused window. Others are dropped, not queued.
- **No clearing.** Empty, undecodable and non-text requests are ignored.
- **Bounded.** The parser's existing 1 MiB control-string limit applies.
- **Honest report.** The device report lists clipboard access (`52`) only while
  writes are allowed. It no longer lists selective erase (`6`).

## Ownership and failure

The terminal core holds the permission as host configuration. No sequence or
reset changes it, and embedders of the core get it off. With it off the core
emits nothing. The application checks the setting and the focus again on the
event thread, where both are current, before it calls the platform clipboard. A
missing primary selection or a platform failure drops the request. Logs and
diagnostics show the size of a request, never its text.

Turning the setting on means that anything able to print to the pane in use can
replace the clipboard. That is the accepted cost, and the reason for the default.

## Alternatives

- **On by default, as several terminals are.** Rejected: output from a remote
  host or a printed file would change the clipboard without the user knowing.
- **Ask on every request.** Rejected: a dialog for each yank in an editor is
  dismissed by habit, and it would interrupt the program.
- **Leave queries unanswered.** The first version did. A program then waits for
  a reply that never comes. The empty reply holds only fixed bytes and a target
  from a fixed set, like other terminal reports. A program may read it as an
  empty clipboard, which is accepted: it gets the same nothing as before,
  without the wait.

## Compatibility

The setting is optional and needs no migration. Saved Settings choices keep
their schema. An earlier release that does not know this choice refuses a saved
preferences file that holds it, so reset the choice before going back.
