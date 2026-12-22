# Dependency trust review: the update helper's HTTPS client

`automexia-update-helper` asks GitHub whether a newer release exists
([ADR 0114](../../docs/adr/0114-in-app-updates.md)). The workspace had no TLS or
HTTP client, so this adds one, used by that helper alone.

## What is added

| Purpose | Packages |
|---|---|
| HTTP | `ureq`, `ureq-proto`, `http`, `httparse`, `utf8-zero` |
| TLS | `rustls`, `rustls-webpki`, `rustls-pki-types`, `ring`, `untrusted` |
| System certificate checks | `rustls-platform-verifier`, `rustls-native-certs`, `openssl-probe`, `schannel`, `security-framework` |
| Windows proxy settings | `winreg` |
| Locked, not built for desktop targets | `rustls-platform-verifier-android`, `webpki-root-certs` |
| Second generation of an existing family | `windows-sys` 0.52, required by `ring` |

## Choices

`ureq` is a blocking client, so no async runtime is added. Its default features
are off: no compression, cookies or bundled root certificates.

The cryptographic provider is `ring`, not the `aws-lc-rs` default of `ureq` and
`rustls`, which needs a further C library and the OpenSSL licence. `rustls`
deprecates the `ring` provider because it has no post-quantum key exchange. That
guards secrets against later decryption, and a check sends none: it reads public
files whose integrity comes from their signature, not from TLS. Revisit the
provider before the helper ever handles anything confidential.

Certificates are checked by `rustls-platform-verifier`: the operating system's
verifier on Windows and macOS, and the system's root files on Linux. Reading the
root files alone would miss roots that Windows installs on first use.

`webpki-root-certs` is Mozilla's root list as data under CDLA-Permissive-2.0, a
licence the project did not otherwise allow. `deny.toml` excepts that one version
of that one package. The verifier compiles it only for `wasm32`.

## Evidence checked

Cargo Deny reports the lockfile free of advisories and yanked versions, with
crates.io as the only source. `ring` compiles C and assembly from its published
package with the `cc` crate; `httparse` and `rustls` have small build scripts
that only set compiler configuration. None of the added packages is a procedural
macro. `ring`, `windows-sys`, `schannel` and `security-framework` call native
code and contain `unsafe`; `rustls-webpki`, `rustls-native-certs` and
`ureq-proto` contain none.

The source of these packages was not audited for this review.

## Trust decision

Version-specific exemptions are added in `config.toml`. An exemption is not an
audit. Revisit them when a version changes, and before the first release that
ships the helper.

## Verification

The helper's tests cover the exact headers sent, the allowed addresses and
redirects, size limits, status handling and certificate failures. CI's
dependency job runs Cargo Audit, Cargo Deny and locked Cargo Vet against the
exact lockfile.
