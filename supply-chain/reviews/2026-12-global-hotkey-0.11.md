# Dependency trust review: global-hotkey 0.11

Dependabot moves `global-hotkey` from 0.8.0 to 0.11.0 in the terminal
application. The locked graph changes by two packages: `global-hotkey` itself
and `keyboard-types`, which moves from 0.7.0 to 0.8.3. No package is added or
removed.

## Evidence checked

Each new lockfile checksum matches the crates.io record, and neither release is
yanked. Licenses are unchanged: `global-hotkey` is Apache-2.0 OR MIT and
`keyboard-types` is MIT OR Apache-2.0.

| Package | Published by | Standing |
| --- | --- | --- |
| `global-hotkey` 0.11.0 | `tauri-bot` | the automation account of the Tauri project, which also owns the crate |
| `keyboard-types` 0.8.3 | `madsmtm` | a listed owner of the crate, next to the `rust-windowing` team and the earlier maintainer who published 0.7.0 |

This review did not read the published sources line by line.

The changed API reaches one place in Automexia. `keyboard-types` 0.8 marks
`Modifiers::SUPER` as a legacy alias of `Modifiers::META`, and `global-hotkey`
0.11 folds `SUPER` into `META` when it builds a hotkey. The hotkey parser now
names `META` directly for the `cmd`, `command` and `super` modifiers, so the
registered key is unchanged. A new test pins every alias spelling to one key.

## Trust decision

The existing version-specific compatibility exemptions for `global-hotkey` and
`keyboard-types` move to the new versions. No import, criterion or new
exemption is added, and this is not an independent audit of the new releases.

## Verification

CI's dependency job runs Cargo Audit, Cargo Deny and locked Cargo Vet against
the exact lockfile. The Linux job builds, lints and tests the terminal
application, and the Windows and macOS compile checks cover the platform
backends of the hotkey manager.
