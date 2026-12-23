# In-app updates guide

This guide is the one place for how Automexia finds, verifies and installs a
newer version, and for what exists today.
[ADR 0114](adr/0114-in-app-updates.md) records why the design is shaped this way,
and the [threat model](UPDATES-THREAT-MODEL.md) records what it defends against.
This guide holds the procedures and limits that change more often.

The feature is built in stages, so this guide is a skeleton. Every section carries
a status line that uses the repository's [status language](DOCUMENTATION.md#status-language):

- `Status: Available` means the behavior exists and the section describes it.
- `Status: Implemented in source` means the code exists for the packages the
  section names, but no release or native platform evidence confirms it yet.
- `Status: Not implemented (planned, step N)` means nothing described in the
  section runs yet. The number names the delivery step that completes the
  section. A section stays not implemented until everything it describes exists,
  and the pull request that completes it changes its status in the same change.

Until a section is available, do not rely on it. To get a newer version today,
follow [Installation](INSTALLATION.md).

## What exists today

Status: Available

A person downloads a package from the
[releases page](https://github.com/AmjedAllaya/automexia/releases), checks it
against the signed checksums as [Release trust](RELEASE-TRUST.md) describes, and
installs it with the platform's own installer. Automexia never checks for new
versions by itself, so it contacts no update server and changes none of its own
files unless you run one of the commands below. The first release that ships the
updater is delivery step 11.

## The update path with published releases

Status: Implemented in source

CI updates the previous published release to the newest one, and back, on
Windows, macOS and Linux runners whenever the updater changes. It uses the
published signed files and packages, the pinned release key and each system's
own unpacking: the portable ZIP, the portable archive and the disk image. The
Windows installer and the DEB and RPM packages are tested with test packages
instead. To run it on your own system, with Rust and Python installed:

```sh
python3 tools/ci/published_update.py
```

## Delivery steps

| Step | Delivers | Status |
|---|---|---|
| 1 | The decision record, this guide and the threat model | Available |
| 2 | The pure update library: version ordering, signature, checksum and manifest verification, and package selection | Available |
| 3 | Release notes in a signed `update-info.json` file | Implemented in source for alpha releases |
| 4 | The update helper and `amx update check`, without applying anything | Available |
| 5 | Applying and rollback for Windows packages, with the install receipt they carry | Implemented in source; the installer has no rollback |
| 6 | Applying and rollback for macOS | Implemented in source |
| 7 | Applying and rollback for Linux packages and portable archives | Implemented in source; the DEB and RPM packages have no rollback |
| 8 | The Updates page, indicator and "What's new" | Implemented in source: the offer to install and "What's new"; the page and indicator are missing |
| 9 | The scheduler topic, the first-run question, settings and opt-outs | Implemented in source |
| 10 | Hardening: channel pointer, key rotation drill, metered networks, policy file | Implemented in source: the policy file and the [key drill](RELEASE-TRUST.md#release-signing-key-drill); the rest is not implemented |
| 11 | The first release that contains the updater | Not implemented (planned, step 11) |

## Checking for updates

Status: Available

`amx update check` (or `automexia update check`) says whether a newer release is
published. It installs nothing.

The check runs in a separate program, `automexia-update-helper`, so the terminal
opens no connection. The helper asks GitHub over HTTPS, using your system's
certificate checks and the proxy named by `HTTPS_PROXY` and related variables,
or on Windows a fixed proxy from Internet Settings. It does not yet read macOS
system proxy settings or proxy scripts. The only identifying data it sends is a
`User-Agent` of the Automexia version, operating system and processor type.

The release list only proposes a candidate: drafts and incomplete releases are
skipped, download addresses are built from the repository and tag, and files that
verify as another version are refused. A release is accepted only if a pinned key
signed `SHA256SUMS`, the signed comment names the version and source commit, the
key is allowed to sign that version, and the manifest matches both. The pinned
key is the one the release notes publish.

A check that cannot answer says why, for example that GitHub could not be
reached, that the certificate was not trusted, or how long GitHub asked to wait.

## Checking automatically

Status: Implemented in source

Automexia can make the same check by itself. It asks you once whether to, with
checking selected: Enter or `Y` turns it on, and `Escape`, `N` or "Don't check"
leaves it off. Nothing is checked until you answer. You can change the answer
in Settings > Advanced > Check for updates automatically, or set
`[updates] check-automatically` in the configuration file, which also means you
are not asked. While in-app updates are being completed, the question, the
setting and the check need `AUTOMEXIA_UPDATE_PREVIEW=1`.

- The first check runs one to five minutes after the start, at a different moment
  each time, and then once a day.
- After a check that could not answer, the next one waits an hour, then twice as
  long each time, up to a day, or as long as GitHub asked.
- A newer release raises one desktop notification. It is not repeated for that
  release. Nothing is downloaded or installed.
- When the next check is due, and the last release found, are kept in
  `updates/last-check.json` in the configuration folder. Several copies of
  Automexia share it, so they do not each ask.

When you start Automexia and the last check found a release that this copy can
install, a card offers it. "Update now" (or `U`) downloads, verifies and
installs it while you keep working, and then says what to do next, usually to
restart. "Later", `L`, `Escape` and `Enter` put it off for a day. Nothing is
installed unless you choose "Update now". This needs automatic checks to be on.

"Update Automexia" in the command palette checks at once and offers what it
finds, whether or not automatic checks are on. When there is nothing to offer, it
says why. Its key is `Ctrl+Shift+F6` (`Cmd+Shift+F6` on macOS), the
`CheckForUpdates` action.

The first time a new version starts after an update, "What's new" lists the
signed notes of every release the update crossed, newest first. Arrows scroll,
typing searches, and `Enter` or `Escape` closes it. It is shown once. To read it
again, choose "Update Automexia" while nothing newer is published.

## Installing an update

Status: Implemented in source

Installing is switched off until the whole update path has passed on every
platform. To try it before then, set `AUTOMEXIA_UPDATE_PREVIEW=1`.

`amx update install` downloads the newest release, verifies it, and replaces the
files of this installation. Windows that are already open keep running the old
version until you restart them.

With the download it keeps the signed notes of the new release and of the ones
between yours and it, five at most, in `updates/whats-new.json` in the
configuration folder, so the new version can say what changed. A release without
readable notes is left out, and that never stops the update.

On an installation from the Windows installer, the helper gives the verified
package to Windows Installer. Windows shows its progress and asks you to approve
it. If Automexia is in use, Windows Installer says so; close those windows to
finish. The new program is not started first, because an installer package
cannot be tried without installing it; Windows Installer undoes an install that
fails.

On an installation from the DEB or RPM package, your system asks for an
administrator, and a second copy of the helper does the work with those rights.
It copies the waiting package into a folder only an administrator can change,
verifies the signed files and that copy again, and installs it with `apt-get` or
`dpkg`, or with `rpm` for an RPM. Where your system has no way to ask, as on some
servers and remote sessions, the command prints the `sudo` command that does the
same. The new program is not started first. An RPM that needs a library you do not
have is not installed; use your package manager for that release. Only the copy
in `/usr/bin` is updated this way.

On a Mac, the helper opens the disk image read-only, copies the application
beside yours, checks that it starts and reports the expected version, and swaps
the two. It asks for no password, so your account must be able to change the
folder the application is in; a standard account cannot change `/Applications`.
A copy that macOS still runs from a temporary read-only location, because it was
never moved after downloading, has to be moved to `Applications` first.

- A package says how it was delivered in an `install-receipt.json` beside the
  program, in `/usr/share/automexia` for a DEB or RPM, or in the application's
  `Resources` on a Mac, for example
  `{"schema":1,"package":"linux-portable","arch":"x64"}`. Every package carries
  one. A copy without a readable receipt is updated
  by hand, and nothing is downloaded for it.
- The package is kept only if its size and checksum match the signed list. It
  waits, with the signed files, in the `updates` folder inside the configuration
  folder, readable only by the current user. At most one package is kept.
- Before anything is replaced, the signed files are verified again, the package
  is hashed again, it is unpacked beside the installation, and the new program
  must start and report the expected version.
- Only the files the package ships are replaced. Your own files in the same
  folder stay. The replaced files are kept in `.update` inside the installation.
- A journal is written before the first file moves. If the process is stopped
  half way, the next install or rollback first puts the old files back.
- The folder must be writable by you. Otherwise nothing is changed.

Planned for the other packages: one click stages the update, asks for the
platform's single confirmation where one is unavoidable, applies it and keeps the
previous build.

## Turning updates off

Status: Implemented in source

Automatic checks are off unless you turn them on, by answering the question or
with the setting described in
[Checking automatically](#checking-automatically). With checks off, the product
makes no update requests of its own; `amx update check` still asks when you run
it.

### For managed machines

An administrator can turn updates off for everyone on a machine. The policy wins
over each person's setting and covers the commands too. On Linux and BSD it is
`/etc/automexia/update-policy.toml`, and on macOS
`/Library/Application Support/Automexia/update-policy.toml`:

```toml
# No new version is installed from inside Automexia; people are still told.
install = false
# No request for updates is made at all. This also stops installing.
check = false
```

Set only the line you need; a missing line allows. On Windows, set DWORD values
`UpdateCheck` or `UpdateInstall` to `0` under
`HKLM\SOFTWARE\Policies\Automexia`, for example with Group Policy. A policy that
cannot be read or understood turns updates off.

With `install = false`, a newer version is announced with a note that an
administrator manages updates, and `amx update install` and `rollback` refuse.
With `check = false`, the question, the setting, the command and every request
are gone. The policy limits Automexia's own updater. It does not stop a person
from installing a release by other means.

## Rolling back

Status: Implemented in source (portable ZIP, tarball and macOS)

On an installation from the Windows installer, DEB or RPM, going back means
uninstalling it and installing the earlier release. The Windows installer refuses
older versions, and the helper does not downgrade packages.

For a portable installation or a Mac application, `amx update rollback` puts back
what the last install replaced. There is one step to go back. It does nothing if another
version has been installed over the updated one since. A new version that does
not start is never installed, so there is nothing to roll back in that case.

## Known limits

Status: Not implemented (planned, step 11)

- The first release that contains the updater must be installed by hand.
- Windows asks for administrator approval once per update because the installer
  is per-machine.
- Restarting after an update ends running shell sessions. The workspace layout is
  restored, as [ADR 0090](adr/0090-topology-only-workspace-recovery.md) describes.
