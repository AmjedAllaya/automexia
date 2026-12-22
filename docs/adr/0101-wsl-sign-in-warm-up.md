# ADR 0101: keep WSL warm from Automexia launch and Windows sign-in

Status: accepted for implementation, amended to keep WSL warm after Automexia
closes and to let a person limit that time; native Windows sign-in, upgrade,
sign-out, and time-after-closing evidence pending.

## Failure

The first `wsl` after WSL has stopped waits for the distribution to boot. With
systemd enabled, WSL waits for `systemctl is-system-running` and then for the
person's `user@UID.service`, each up to the configured `initTimeout`. Services
such as Docker extend that wait to many seconds. No `wsl.exe` option skips it.
Keep-warm previously started WSL only after a person had already used WSL in
Automexia, so the first `wsl` of each day, and every `wsl` for new users,
still paid the whole start.

The first version of this decision still left a cold start in common use. Its
anchor belonged to the Automexia process, so closing Automexia let WSL stop
about 15 seconds later, and the next launch booted it again. Its warm-up also
waited three seconds after launch. On a development workstation that reopened
a local build, the journal showed the distribution shutting down as Automexia
reopened, then a 6.6 second systemd start (5.2 seconds of it Docker and
containerd) and the login session one second after that. The `wsl` typed four
seconds after launch waited for most of it. Local and ZIP builds never get the
sign-in entry.

## Decision and ownership

`keep_warm` remains the single owner of WSL anchors, records, and the
`[wsl] keep-warm` setting, which stays on by default.

- A background helper, `automexia.exe --automexia-wsl-warm-up`, owns the
  session's anchor. `main` dispatches the flag before any console, window, or
  renderer setup. The helper exits at once unless keep-warm is on for that
  person and Automexia recorded an open for them in the last 14 days. A
  private, versioned, bounded state file holds only that time.
- At launch, the keep-warm worker records the open and, without a delay,
  starts the helper unless one already runs in the session. The helper is its
  own low-priority, detached process outside Automexia's job when Windows
  allows it, so it outlives Automexia. Nothing starts when no distribution is
  registered. When the open cannot be recorded or the helper cannot start, the
  worker keeps its own anchor while Automexia runs, as before.
- Both MSIs also register one per-machine `Run` value that starts the helper
  at each Windows sign-in.
- The helper warms the distribution used in Automexia in the last 14 days, or
  WSL's default distribution. After recording a WSL use, Automexia signals a
  per-session event and the helper reads the record again; it starts the new
  anchor before it ends the old one.
- The helper enters below-normal priority and background mode, trims its
  working set, and blocks on the anchor process, the two per-session named
  events, and a hidden window's messages, without a timer unless a time after
  closing is set. It exits when the anchor exits, when Automexia turns
  keep-warm off and signals the stop event, when that time runs out, or when
  sign-out or the installer's Restart Manager closes the window. A
  second helper in the same session finds the stop event already present and
  exits.
- The helper registers for application restart, so an upgrade that closes it
  starts it again. Crash, hang, and reboot restarts stay disabled.

A scheduled task or a Windows service would add installer custom actions,
elevated state, and another lifecycle owner. A per-user `Run` value would need
the application to write the registry at runtime. A machine-wide `Run` value is
ordinary MSI state that the installer adds, repairs, and removes. An anchor
left running without an owner could not be stopped when keep-warm is turned
off.

## Stopping WSL on purpose

`wsl --shutdown` stops what keep-warm keeps running, so a command the person
types to stop WSL must not find Automexia's hold still among its clients or
bring WSL back. The PowerShell integration already names the accepted line to
the terminal after the editor returns, for a bare `wsl`. It names exactly
`wsl --shutdown` the same way, with a distinct option on the same OSC 133 `C`
marker. The terminal accepts it only with the proof a bare `wsl` needs, a host
Enter at the current capable Windows PowerShell prompt, so output alone cannot
produce it, and announces it once to the application. The worker then releases
Automexia's anchor and ends the background warm-up, and marks keep-warm released.
Released, nothing launches, and a use of WSL in Automexia, or keep-warm turned
off and on, clears it. Nothing warms WSL after the command, because the person
asked for it to stop and the next use warms it again.

Command Prompt, scripts, chained or aliased commands, and `wsl --terminate`
are not recognized. Their effect is the former one: the anchor and the helper
exit when WSL stops them. Recognizing more forms needs a reliable accepted-line
signal in that host and its own proof of a person's Enter; guessing from output
would let a program in the pane release the hold.

## A time after closing

Some people want WSL's memory back once they have closed Automexia. Staying
warm until sign-out remains the default. A person can choose a time in
**Settings > Shell** or set `[wsl] keep-warm-after-close-minutes`; the Settings
choice wins.

- Automexia only releases its own hold. WSL's idle stop then applies, so a
  distribution another program uses stays up, no WSL setting is changed, and
  the choice works with every WSL version.
- Every open Automexia holds a handle to one per-session named event, which
  Windows removes with the last handle, however the process ended. With a time
  set, the helper looks for it once a minute, or every ten seconds for zero,
  and counts from the first look that finds none. A signal from an open
  Automexia starts the count over.
- When the time runs out, the helper gives up its stop event before a last
  look, so an Automexia opening at that moment is either seen or starts its own
  helper.
- `keep_warm` owns the Settings choice in the private, bounded
  `state/wsl-after-close-v1`. Its worker writes it and then signals the helper.
- Earlier versions ignore the state file. They reject the configuration key.

Unit tests cover the count, which choice wins, the record, and the worker
saving the choice and signaling the helper. The presence event and the helper's
timed wait are Windows code that CI compiles but does not run.

## Verification and servicing

Unit tests cover the immediate start of the helper after the open is recorded,
the fallback anchor, the hand-over from that anchor to a helper, record expiry
and bounds, the helper's gate, that closing Automexia leaves the helper
running, and that turning keep-warm off stops every warm-up and writes nothing. They
also cover the stop: it releases the anchor and the helper, nothing restarts
them until a use or keep-warm turned on, a racing use is still recorded, and
the terminal announces `wsl --shutdown` only for a host Enter at a capable
Windows prompt. The PowerShell probe checks the exact line match.
A package contents test requires exactly one sign-in value in each installer,
pointing at the installed executable with the flag the application parses. The
Windows nightly packaging run compiles and packages x64 and ARM64. The
`automexia shell-integration doctor --wsl --startup` report shows whether WSL
was already running and where a cold start spends its time.

`tools/ci/native_wsl_startup_benchmark.py` runs the built helper against a real
distro in the manual deep-assurance workflow: in the x64 Windows package job
with a pinned WSL 1 root file system, and on the self-hosted WSL runner. It checks that
keep-warm off starts nothing, that the helper holds WSL past WSL's own idle stop
with no Automexia window open, that a second copy exits, that the hold stays
within 100 ms of CPU and 64 MiB of working set, and that the stop signal ends
the helper and releases WSL. It also records cold and warm launch times, shell
startup, the Windows `PATH` lookup cost and, with systemd, the boot and login
session waits.

Before publication, install on a clean Windows baseline with WSL and confirm:
the first `wsl` after sign-in skips the boot wait, closing and reopening
Automexia keeps WSL running, the helper stays idle at low priority, sign-out
and `wsl --shutdown` end it, an upgrade neither asks for a reboot nor leaves
two helpers, and uninstall removes the `Run` value.

The ZIP build adds no sign-in entry; it starts the helper when it opens. No
configuration migration is needed. To roll back, set `keep-warm = false`, or
remove the `Run` value and the launch warm-up together; the stale state file
is then ignored.

References: [WSL configuration](https://learn.microsoft.com/en-us/windows/wsl/wsl-config),
[Run keys](https://learn.microsoft.com/en-us/windows/win32/setupapi/run-and-runonce-registry-keys),
[background mode](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-setpriorityclass),
[process creation flags](https://learn.microsoft.com/en-us/windows/win32/procthread/process-creation-flags),
[application restart](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-registerapplicationrestart),
and [keep-warm configuration](../CONFIGURATION.md#wsl).
