# ADR 0101: start WSL at Automexia launch and at Windows sign-in

Status: accepted for implementation; native Windows sign-in, upgrade, and
sign-out evidence pending.

## Failure

The first `wsl` after WSL has stopped waits for the distribution to boot. With
systemd enabled, WSL waits for `systemctl is-system-running` and then for the
person's `user@UID.service`, each up to the configured `initTimeout`. Services
such as Docker extend that wait to many seconds. No `wsl.exe` option skips it.
Keep-warm previously started WSL only after a person had already used WSL in
Automexia, so the first `wsl` of each day, and every `wsl` for new users,
still paid the whole start.

## Decision and ownership

`keep_warm` remains the single owner of WSL anchors, records, and the
`[wsl] keep-warm` setting, which stays on by default.

- At launch, the existing keep-warm worker waits three seconds on a condition
  variable, then starts the distribution used in Automexia in the last 14
  days, or WSL's default distribution. A WSL use or shutdown ends the wait at
  once. Nothing starts when no distribution is registered.
- Both MSIs register one per-machine `Run` value that starts
  `automexia.exe --automexia-wsl-warm-up` at each Windows sign-in. `main`
  dispatches the flag before any console, window, or renderer setup. The
  helper exits at once unless keep-warm is on for that person and Automexia
  recorded an open for them in the last 14 days. A private, versioned,
  bounded state file holds only that time.
- The helper enters below-normal priority and background mode, trims its
  working set, and starts the same `wsl.exe` anchor as the application. It
  then blocks, without a timer, on the anchor process, a per-session named
  event, and a hidden window's messages. It exits when the anchor exits, when
  Automexia turns keep-warm off and signals the event, or when sign-out or the
  installer's Restart Manager closes the window. A second helper in the same
  session finds the event already present and exits.
- The helper registers for application restart, so an upgrade that closes it
  starts it again. Crash, hang, and reboot restarts stay disabled.

A scheduled task or a Windows service would add installer custom actions,
elevated state, and another lifecycle owner. A per-user `Run` value would need
the application to write the registry at runtime. A machine-wide `Run` value is
ordinary MSI state that the installer adds, repairs, and removes.

## Verification and servicing

Unit tests cover the launch delay, its early end, record expiry and bounds,
the sign-in gate, and that turning keep-warm off stops every warm-up and writes
nothing. A package contents test requires exactly one sign-in value in each
installer, pointing at the installed executable with the flag the application
parses. The Windows nightly packaging run compiles and packages x64 and ARM64.

Before publication, install on a clean Windows baseline with WSL and confirm:
the first `wsl` after sign-in skips the boot wait, the helper stays idle at low
priority, sign-out and `wsl --shutdown` end it, an upgrade neither asks for a
reboot nor leaves two helpers, and uninstall removes the `Run` value.

The ZIP build adds no sign-in entry; it still warms WSL when it opens. No
configuration migration is needed. To roll back, set `keep-warm = false`, or
remove the `Run` value and the launch warm-up together; the stale state file
is then ignored.

References: [WSL configuration](https://learn.microsoft.com/en-us/windows/wsl/wsl-config),
[Run keys](https://learn.microsoft.com/en-us/windows/win32/setupapi/run-and-runonce-registry-keys),
[background mode](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-setpriorityclass),
[application restart](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-registerapplicationrestart),
and [keep-warm configuration](../CONFIGURATION.md#wsl).
