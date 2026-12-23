# ADR 0116: WSL resource profiles in Settings

Status: accepted for implementation; native Windows evidence pending.

## Problem

Keep-warm (ADR 0101) keeps a distribution running so that `wsl` opens at once.
A running distribution keeps WSL's virtual machine, and its memory, in place
while nobody uses it. People asked for something between that and a stopped
WSL. Automexia showed neither WSL's state nor a way to change what it holds.

## Decision

Keep-warm stays as it is. WSL offers no suspended state for its virtual
machine: the choices are running or stopped, and a stopped one pays the start
again. What can be reduced without stopping it is the memory it holds, through
WSL's own settings in `%UserProfile%\.wslconfig`. Settings offers three
profiles for them, and nothing changes until a person applies one.

| Profile | `[experimental] autoMemoryReclaim` | `[wsl2] memory` |
|---|---|---|
| Balanced | `dropCache` | takes back a limit a profile wrote |
| Fast | `disabled` | takes back a limit a profile wrote |
| Low memory | `dropCache` | the picked size, else the suggestion |

No size is fixed in Automexia, which runs on PCs with very different memory.
The suggestion is a quarter of the memory Windows reports, at least 2 GB, and
only when that is below WSL's own half. A Settings number from 1 GB to the PC's
memory lets a person pick another size. The pick is held while Automexia runs
and reaches the file only when the profile is applied; after that the file and
the record hold it.

`gradual` reclaim is not offered. It has stopped Docker from starting on WSL
2.0.0 ([microsoft/WSL#10497](https://github.com/microsoft/WSL/issues/10497),
fixed in 2.0.1) and is reported to hang WSL under Docker Desktop's resource
saver ([microsoft/WSL#11066](https://github.com/microsoft/WSL/issues/11066)).

## Ownership and boundaries

`automexia::wsl_resources` owns the profile rules and the only code that writes
`.wslconfig`. Reading WSL and writing the file run on one bounded worker when
Settings opens or a row is activated. Nothing runs at startup or on input,
terminal or render paths.

- Without a registered distribution, `wsl.exe` is not started, because it
  offers to install WSL. Profiles need the WSL package 2.0.0 or later, as
  `wsl --version` reports it. Queries are time- and size-bounded and start no
  distribution.
- A write needs a confirmation, changes only the profile's keys, keeps the
  rest of the file byte for byte, and replaces the file atomically. It is
  refused when the file differs from what was shown, is a link or a cloud
  placeholder, is not UTF-8 or UTF-16 text, or is larger than 64 KiB.
- `state/wsl-profile-v1.json` records a memory limit Automexia wrote and the
  earlier file, and is written before `.wslconfig`. A limit a person set is
  never removed. A missing or unreadable record means Automexia owns nothing
  and has nothing to undo.
- Automexia never stops or restarts WSL for a profile.

## Consequences

- Recent WSL already uses `dropCache` by default. There the gain comes from the
  Low memory limit, from configurations that turned reclaim off, and from
  seeing the current state.
- A low limit can make large builds or containers swap or be stopped by Linux.
- `.wslconfig` applies to every WSL 2 distribution of the Windows user.
- Removing Automexia, or going back to an earlier version, leaves a valid
  `.wslconfig`; the record is ignored.
