# ADR 0101: Output-requested desktop notifications

Status: Implemented in source; native desktop evidence is platform-specific.

## Decision

Terminal output may request a desktop notification with OSC 9 or OSC 777.
Automexia shows one only while the window that received the output is
unfocused. Output in the focused window never raises one, whichever tab or
pane produced it, so a program cannot interrupt someone already looking at the
window. A window that no longer exists receives nothing. The
`notifications.from-output` setting, also offered in Settings > Terminal as
Program notifications, turns output notifications off and defaults to on.

Notifications that Automexia raises itself, such as a managed session
completing, are not terminal output and keep their existing behavior.

## Ownership and failure

The application owns the policy and evaluates it on the event thread from the
window route's existing focus state and the effective configuration, so a
settings change applies to the next request without a restart. The notifier
crate owns delivery only. It carries no product identity: the application
passes the name and IDs its installers register, which are the AppUserModelID
of the Windows Start menu shortcut and the Linux desktop entry. Identity
verification keeps those IDs in step with the packaging sources.

Text from output is untrusted. Titles and bodies are bounded, control
characters are removed, and the process admits at most three notifications in
any five-second window; excess requests are dropped, not queued. Windows toast
XML is escaped. Linux bodies are escaped when the notification server
advertises body markup, and also when it cannot report its capabilities. A
platform failure drops the notification without affecting the terminal.

## Compatibility and evidence

The new setting is optional and defaults to the previous permission, now
limited to unfocused windows. Older configuration files need no migration.
Windows shows toasts only for installed copies, because only the installer's
shortcut registers the AppUserModelID; a copy run without installing shows
none. Unit tests cover the focus policy, configuration parsing, escaping,
control-character removal, bounds and rate limiting. Native delivery on each
desktop platform must be verified and reported separately.
