# ADR 0112: Named places for directory changes

Status: accepted for `amx cd [place]`; amended to add places the person names in
`amx.toml` (see "Amendment: your own places").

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

Command Prompt gets a separate `amxcd` macro instead of a branch inside the `amx`
macro. A doskey macro cannot inspect its arguments, and routing `amx` through a
batch file with `call` would parse every argument twice (carets in quoted text
are doubled and `&` becomes active again), which would change what the existing
`amx google` queries mean. A conditional inside the `amx` macro text would expose
every `amx` line to the parse of the `cd` branch, so a query with a stray `)` or
`'` could break. A named macro touches only the lines that use it. It follows the
same opt-outs as `amx`: `AUTOMEXIA_AMX=0`, an existing macro, and an existing
program. The macro is `for /f` over `amx cd --print` followed by CMD's own
`cd /d`, so nothing is written, cached or started at the prompt.

## Amendment: your own places

The first version offered only fixed names. A person who wants `work` or `notes`
had no way to name them, and the evaluation behind this record listed a table of
the person's own places as part of the same step. It is added without changing the
fixed names or the shell side: the shell functions still pass one word to
`amx cd --print`, so `work` needs no new shell code.

- **Where they live.** A `[places]` table in the user `amx.toml`, the strict,
  bounded, explicit-command preferences file that [ADR 0066](0066-explicit-editor-file-handoff.md)
  introduced for `amx edit`. It is read when `amx cd` runs and never at startup or
  at the prompt, and Automexia never writes it. `command_preferences` is now the
  single reader of the file for both commands, so a file that is invalid for one
  is invalid for both and no key is silently ignored. `editor` becomes optional,
  which only widens what is accepted: every file that was valid stays valid.
- **Contract.** A name is up to 32 ASCII letters, digits, `-` or `_`, starts with
  a letter, and is unique ignoring case. A folder is `~`, `~/subfolder` or an
  absolute path of either platform. Variables are not expanded, a relative path or
  `~name` is refused, `..` is refused, and the text rules of the fixed places apply
  (4096 bytes, no controls, no bidi characters). At most 64 places. The whole table
  is validated as data; one mistake makes it unusable instead of leaving a
  different set than the person wrote.
- **Resolution.** The person's exact name, then a built-in exact name, then a short
  form (which follows the place it stands for, so `docs` reaches a replaced
  `documents`), then a unique prefix over both. A place of the person's replaces a
  built-in of the same name and the replaced one is not offered, so a name never
  has two meanings. `~` is the home of the asking shell: the Windows home in
  Windows, the distribution's home in a Windows-backed WSL guest, where an absolute
  `/path` is a guest folder and a drive path reaches Windows through the same drive
  mapping as the fixed places. A definition with no spelling in the session (a
  drive path in a Linux shell, `~` without a home) is listed as not available and
  refused. Native targets must exist before they are printed, as before.
- **Failure.** An unusable file does not take the fixed places away: navigation is
  used constantly and a typo in an unrelated key should not stop `amx cd desktop`.
  It is also never silent. The listing says the person's places are not loaded, an
  unknown name says why, and a successful answer is followed by one line on the
  error stream, because a replaced name would otherwise mean something else.
  `amx edit` keeps failing closed, since it has no answer that preserves meaning.
- **Rejected.** Reading `config.toml` from the helper would load the terminal's
  whole schema and reload rules into a one-shot command. An environment variable
  or `CDPATH` entry per place is published to every session, goes stale and
  changes `cd` for scripts. Per-shell definitions would drift in five copies.
  Variable or command expansion in a folder would turn a name into an execution
  surface. Adding places automatically from visited folders stores private folder
  names and stays the separate, opt-in decision it was.

Compatibility: a build from before this amendment refuses an `amx.toml` that has a
`[places]` table when `amx edit` reads it, because that reader rejects unknown keys.
Remove the table before going back to such a build.

## Assurance and rollback

Unit tests cover names, prefixes, ambiguity, subfolder joining, hostile and
oversized input, redaction, listing, the drive mapping, the guest rules and the
CLI shape, with a checked microbenchmark. For the amendment they also cover the
validation of every definition, its bounds and ordering, the precedence over fixed
names and short forms, expansion in native and guest sessions, an unusable file,
the shared file reader, and a checked benchmark with 64 places. A shell test runs the real Bash, Zsh,
Fish and PowerShell functions against a stand-in helper, including the failure,
passthrough, disabled and user-defined cases. A source test pins the Command
Prompt macro, its opt-outs and the unchanged `amx` macro, and a native Windows
script runs the real Windows PowerShell 5.1 and PowerShell 7 functions and the
Command Prompt loader and macro line against a stand-in helper. Real Windows
known folders, OneDrive redirection and WSL mapping remain manual scenarios.

Remove the subcommand, the four function branches and the `amxcd` macro to revert; there is no data
and no migration. To revert only the amendment, remove the `[places]` handling in
`places.rs`; the shared reader can stay, and a person drops the table from their
own `amx.toml`.

## Primary references

- [Windows known folders](https://learn.microsoft.com/en-us/windows/win32/shell/known-folders)
- [xdg-user-dirs](https://wiki.freedesktop.org/Software/xdg-user-dirs/)
- [WSL file systems](https://learn.microsoft.com/en-us/windows/wsl/filesystems)
- [Explicit directory handoff](0065-explicit-directory-handoff.md)
