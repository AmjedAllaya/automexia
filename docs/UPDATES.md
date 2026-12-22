# In-app updates guide

This guide is the one place for how Automexia finds, verifies and installs a
newer version, and for what exists today.
[ADR 0114](adr/0114-in-app-updates.md) records why the design is shaped this way,
and the [threat model](UPDATES-THREAT-MODEL.md) records what it defends against.
This guide holds the procedures and limits that change more often.

The feature is built in stages, so this guide is a skeleton. Every section carries
a status line that uses the repository's [status language](DOCUMENTATION.md#status-language):

- `Status: Available` means the behavior exists and the section describes it.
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
installs it with the platform's own installer. The product does not check for
new versions, does not contact any server for updates, and does not change its
own files.

## Delivery steps

| Step | Delivers | Status |
|---|---|---|
| 1 | The decision record, this guide and the threat model | Available |
| 2 | The pure update library: version ordering, signature, checksum and manifest verification, and package selection | Available |
| 3 | Release notes in a signed `update-info.json` file | Not implemented (planned, step 3) |
| 4 | The update helper and `amx update check`, without applying anything | Available |
| 5 | Applying and rollback for Windows packages, with the install receipt they carry | Not implemented (planned, step 5) |
| 6 | Applying and rollback for macOS | Not implemented (planned, step 6) |
| 7 | Applying and rollback for Linux packages and portable archives | Not implemented (planned, step 7) |
| 8 | The Updates page, indicator and "What's new" | Not implemented (planned, step 8) |
| 9 | The scheduler topic, the first-run question, settings and opt-outs | Not implemented (planned, step 9) |
| 10 | Hardening: channel pointer, key rotation drill, metered networks, policy file | Not implemented (planned, step 10) |
| 11 | The first release that contains the updater | Not implemented (planned, step 11) |

## Checking for updates

Status: Available

`amx update check` (or `automexia update check`) says whether a newer release is
published. It installs nothing. Automexia does not check by itself yet.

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

## Installing an update

Status: Not implemented (planned, step 5)

Planned behavior: one click stages the update, verifies it again, asks for the
platform's single confirmation where one is unavoidable, applies it, starts the
new build as a smoke test, and keeps the previous build for rollback.

The staging half is built, and nothing in the product starts it yet:

- A package says how it was delivered in an `install-receipt.json` beside the
  program, for example `{"schema":1,"package":"windows-msi","arch":"x64"}`. No
  package carries one yet. A copy without a readable receipt is updated by hand,
  and nothing is downloaded for it.
- `automexia-update-helper stage` picks the release's package for that receipt,
  downloads it, and keeps it only if its size and checksum match the signed list.
- The package waits in the `updates` folder inside the configuration folder,
  readable only by the current user. At most one package is kept, an unfinished
  download is removed, and a second download started at the same time is refused.

## Turning updates off

Status: Not implemented (planned, step 9)

Planned behavior: a first-run choice and a setting turn automatic checks off.
With checks off, the product makes no update requests. A policy file for managed
machines arrives in step 10.

## Rolling back

Status: Not implemented (planned, step 5)

Planned behavior: `amx update rollback` restores the previous build, and a failed
smoke test rolls back on its own.

## Known limits

Status: Not implemented (planned, step 11)

- The first release that contains the updater must be installed by hand.
- Windows asks for administrator approval once per update because the installer
  is per-machine.
- Restarting after an update ends running shell sessions. The workspace layout is
  restored, as [ADR 0090](adr/0090-topology-only-workspace-recovery.md) describes.
