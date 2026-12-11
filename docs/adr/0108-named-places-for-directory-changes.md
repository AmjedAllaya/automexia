# ADR 0108: Named places for directory changes

Status: accepted for `amx cd [place]`.

## Placement and alternatives

The application CLI owns the explicit request, as for `amx open`; `places` owns
the pure name resolution and `desktop_path` supplies the shared text policy. The
session-local `amx` function of each shell owns the one thing only a shell can do,
changing its own directory, by running `amx cd --print` and then the shell's `cd`.
There is no new crate or dependency: the existing `dirs` crate already answers
for Windows known folders, Linux user directories and macOS standard folders.

Bundling or requiring zoxide was rejected. It would add a binary to build, sign
and install per Windows account and per WSL distribution, start a process on every
prompt against the zero-fork prompt hooks, not cover Command Prompt, and still
not answer a first-use `desktop`, because it only knows visited folders. A learned
jump, a `CDPATH` folder of links, per-shell resolution in shell code and an
environment published to every session were also rejected for this step: links
need privileges on Windows and change `cd` for every script, five copies of the
resolution would drift, and published values go stale and grow every session's
environment. A learned jump stays a separate, opt-in decision because it stores
folder names.

## Contract and boundaries

Places are `home`, `desktop`, `documents`, `downloads`, `pictures`, `music`,
`videos` and, in Windows-backed WSL only, `winhome`. A query is a place, an
accepted short form or a unique prefix, optionally followed by subfolders. It is
bounded to 4096 UTF-8 bytes, rejects controls and bidi characters, `..` and a
leading separator, and never echoes the input in an error. Native targets must be
existing directories before they are printed.

Native sessions use the platform answer at run time: known folders on Windows,
the user-directories file on Linux, standard folders on macOS, and the
conventional folder in the home only when the platform names none and it exists.
A Windows-backed WSL guest keeps its own home from the validated guest hints and
reaches the host's folders through `/mnt/<drive>`, the default automount root
that the Git badge already documents. Paths without a drive have no guest spelling
and are not offered. A guest subfolder is not checked from the Windows side; the
guest's own `cd` reports it. The command never creates, writes, caches or logs a
path, and starts no process of its own.

The shell function handles only the exact `amx cd <word>` shape, where the word
does not start with a hyphen. Listing, `--print` and every other command reach the
helper unchanged. A failed lookup leaves the directory alone and returns the
helper's status. An existing `amx` alias or function and `AUTOMEXIA_AMX=0` keep
precedence, as for every other `amx` command.

## Assurance and rollback

Unit tests cover names, prefixes, ambiguity, subfolder joining, hostile and
oversized input, redaction, listing, the drive mapping, the guest rules and the
CLI shape, with a checked microbenchmark. A shell test runs the real Bash, Zsh,
Fish and PowerShell functions against a stand-in helper, including the failure,
passthrough, disabled and user-defined cases. Command Prompt has no wrapper:
a doskey macro could not be verified without a native Windows run. Real Windows
known folders, OneDrive redirection and WSL mapping remain manual scenarios.

Remove the subcommand and the five function branches to revert; there is no data
and no migration.

## Primary references

- [Windows known folders](https://learn.microsoft.com/en-us/windows/win32/shell/known-folders)
- [xdg-user-dirs](https://wiki.freedesktop.org/Software/xdg-user-dirs/)
- [WSL file systems](https://learn.microsoft.com/en-us/windows/wsl/filesystems)
- [Explicit directory handoff](0065-explicit-directory-handoff.md)
