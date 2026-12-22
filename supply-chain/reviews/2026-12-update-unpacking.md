# Dependency trust review: unpacking portable update packages

`automexia-update-helper` replaces the files of a portable installation with
those of a verified release
([ADR 0114](../../docs/adr/0114-in-app-updates.md)). The Linux package is a
gzip-compressed tar file, and the workspace had no tar reader.

## What is added

`tar` 0.4.47 and its one dependency, `filetime` 0.2.30. The ZIP and gzip readers
the helper also uses, `zip` and `flate2`, were already in the workspace.

## Choices

`tar` is built without its default features, so it does not read extended
attributes. The helper does not use the crate's unpacking functions. It only
reads entries, accepts regular files alone, checks every name itself and writes
the files, inside a fresh folder, after the archive's size and checksum matched
the signed list.

## Evidence checked

Cargo Deny reports the lockfile free of advisories and yanked versions, with
crates.io as the only source. `tar` has no build script and `filetime` has one
that only sets compiler configuration. Neither is a procedural macro. Both
contain `unsafe` or call the system: `tar` mainly to view header bytes as typed
fields.

The source of these packages was not audited for this review.

## Trust decision

Version-specific exemptions are added in `config.toml`. An exemption is not an
audit. Revisit them when a version changes, and before the first release that
ships the helper.

## Verification

The helper's tests unpack hostile and ordinary archives of both formats. CI's
dependency job runs Cargo Audit, Cargo Deny and locked Cargo Vet against the
exact lockfile.
