# Dependency trust review: minisign-verify 0.3.2

The update library `automexia-update` needs to verify the minisign signature that
every release publishes over `SHA256SUMS`. `minisign-verify` is the verifier
published by the author of the minisign format. It adds one package to the
lockfile and no transitive dependency.

## Evidence checked

The lockfile checksum matches the downloaded crate, and the release is not
yanked. The license is MIT and its minimum Rust version is older than the
repository's toolchain. The crate has no build script, no procedural macro, no
native code and no dependency; its two files that mention `unsafe` forbid it.
The signature path was read for this review: the key identifier must match, a
pre-hashed signature is required unless the caller allows the legacy form (this
library never does), and the trusted comment is covered by the global signature.
The elliptic-curve, BLAKE2b and SHA-256 implementations inside the crate were not
audited here.

The 0.3 series added SLH-DSA post-quantum keys. The library pins Ed25519 keys
only, and a signature whose algorithm does not match the key is refused.

## Trust decision

A version-specific compatibility exemption for 0.3.2 is added in `config.toml`.
This is not an independent cryptographic audit. Revisit it when the version
changes, and before the first release that contains the updater.

## Verification

The library's tests verify the real signed files of a published release and show
that changes to the list, the signed comment, the signature form or the manifest
are refused. CI's dependency job runs Cargo Audit, Cargo Deny and locked Cargo
Vet against the exact lockfile.
