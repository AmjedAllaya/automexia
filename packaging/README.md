# Packaging

`cargo-packager` owns Windows x86_64 MSI and macOS app/DMG generation plus
Debian bundle metadata. Its WiX 3 backend cannot emit ARM64 MSI databases, so
Windows ARM64 uses the repository-owned `automexia-arm64.wxs` source and the
WiX 5.0.2 .NET tool pinned in `.config/dotnet-tools.json`. nFPM provides
consistent DEB/RPM output. Repository automation owns portable archives,
SHA-256 checksums, SBOM generation, signing orchestration, attestations, and
validation.

The public release directory is governed by
`tests/assurance/release-trust-policy-v1.json` and
`tools/ci/release_trust.py`. It accepts exactly the two-architecture Windows
MSI/ZIP, universal macOS DMG, and two-architecture Linux DEB/RPM/tar matrix,
with bounded sizes and no symlinks or raw executables. Final-package SBOMs,
streamed checksums, provenance/SBOM attestations, manifest, digest benchmark,
and controlled Windows trust evidence are added only after that package
allowlist passes. See `docs/RELEASE-TRUST.md` for signing backends and operator
verification.

`install/` holds the one-line installers for published releases, and
`tools/ci/package_channels.py` renders the package-manager manifests; see
[package channels](../docs/PACKAGE-CHANNELS.md).

`cargo xtask package --check` validates metadata without mutating the tree.
`cargo xtask package --target <triple>` builds the requested release binary.
Every package contains `automexia`, the synchronous `amx` launcher, and
`automexia-suggestion-helper`, `automexia-ssh-helper` and `automexia-update-helper` together (with
`.exe` on Windows). Packaging requires all five inputs before replacing portable staging and disables
rebuilding in cargo-packager so supplied signed bytes remain unchanged.
Both helpers are internal protocol processes, not standalone user commands.
The SSH helper is available locally for explicit temporary-session upload;
packaging it does not install it on remote machines or modify remote profiles.
ARM64 Windows MSI packaging requires the .NET SDK; xtask restores the pinned
local WiX tool before compiling the installer and never depends on a moving
global WiX installation.

Both Windows installers share the artwork in `assets/brand/windows-installer`
and concise English setup text in `packaging/windows/*-en-us.wxl`. ARM64 also
restores the matching WiX UI extension, pinned to 5.0.2. Native Windows controls
handle focus, keyboard navigation, progress, cancellation, and the license view.
`tools/brand/generate-windows-installer-assets.ps1` regenerates the artwork and
license RTF from the canonical mark and `LICENSE`.

Packaging inspects each compiled MSI and rejects missing or changed artwork or
setup text. Run `python tools/ci/test_windows_installer_branding.py` in an isolated
Windows builder with WiX 3 on `PATH` to exercise the compiled-package checks,
including rejection of default WiX artwork and text. Other environments run only
the source/asset checks and report the native test as skipped.

Linux packaging requires `nFPM`, `scdoc`, `gzip`, and `tic`. The repository
manifest assigns deterministic 0644/0755 modes instead of inheriting host
checkout permissions, declares the dynamically linked Debian/RPM runtime
libraries, and ships compressed man/changelog files plus Debian copyright and
third-party notices. Release CI validates the desktop and AppStream metadata,
runs Lintian, and performs clean DEB/RPM install and uninstall smoke tests.
Those smoke tests check all five executables, `amx --version`, and removal
of every executable after uninstall. Portable archive tests compare the exact
input and extracted bytes, including paths with spaces. Windows release jobs
sign and verify all five executables; macOS assembly produces and signs a
universal slice for each. These source checks do not replace native package
installation, signing, or notarization evidence on the release runners.
Nightly workflows use the supplied Automexia raster mark and its audited
platform derivatives. `cargo xtask release` blocks stable publication until the
complete vector brand kit, redistribution approval, and signing prerequisites
are satisfied.
