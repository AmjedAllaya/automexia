# Build and run Automexia

Automexia is a cross-platform terminal for **Windows, Linux, and macOS**.
This guide builds the current source, prepares the native prerequisites, and
opens the first terminal using the same project commands on all three systems.
Local builds are not signed release packages.

For published installers and portable packages, use
**[Automexia Releases](https://github.com/AmjedAllaya/automexia/releases)**.
The release pipeline targets Windows MSI/ZIP, Linux DEB/RPM/tar.gz and a
universal macOS DMG. Check the release's assets and validation notes; source
availability does not mean a signed package has been published. A package
carries the release's version, so the Windows installer for release
`vX.Y.Z-alpha` shows `X.Y.Z`. When it shows an older number, that release has no
Windows installer yet and you downloaded the newest one that exists. Run `automexia --version`
after installing to confirm what is installed.

If you already have a working checkout, continue with
[Getting started](GETTING-STARTED.md). The older separate Linux prerelease has
[historical verification instructions](#verify-a-linux-early-access-package)
at the end of this page; new versions are published in this project.

## Install a release

On Linux or macOS:

```sh
curl -fsSL https://raw.githubusercontent.com/AmjedAllaya/automexia/main/packaging/install/install.sh | sh
```

On Windows, in PowerShell:

```powershell
irm https://raw.githubusercontent.com/AmjedAllaya/automexia/main/packaging/install/install.ps1 | iex
```

The installer takes the newest published release, checks the download against
the release's `SHA256SUMS`, and checks the signature of that file when
[minisign](https://jedisct1.github.io/minisign/) is installed. It then uses the
package that fits the computer:

| System | What it installs |
|---|---|
| Windows x64 and ARM64 | The MSI, which asks for administrator approval. With `-Portable`, a copy for your account only in `%LOCALAPPDATA%\Programs\Automexia` |
| Debian, Ubuntu and relatives | The DEB, with `apt-get` |
| Fedora, openSUSE and relatives | The RPM, with `dnf` or `zypper` |
| Other Linux with glibc 2.35 or newer, read-only systems, or no `sudo` or `doas` | The portable package, in `~/.local` |
| macOS 11 or newer | The app in `/Applications` (or `~/Applications`) and the `automexia` and `amx` commands in `~/.local/bin` |

Alpine and other musl systems, and NixOS, cannot run the prebuilt packages.

On Linux, Automexia draws with Vulkan, and Mesa's drivers cover most graphics
hardware. Without a working Vulkan 1.3 driver it starts with the CPU renderer.
An earlier alpha without that fallback stops at startup instead; there, set
`use-cpu = true` under `[renderer]` in `~/.config/automexia/config.toml`
([details](CONFIGURATION.md)).

The alpha builds are not code signed. Windows names an unknown publisher when
the MSI asks for approval, and the macOS app is not notarized. A download made
by these scripts carries no "from the internet" mark, so macOS and Windows do not
warn about it as they do for a browser download. The release checksums and
signature are what protect this path. Read a script before running it by
downloading it first.

To choose a version, remove Automexia or see every option:

```sh
curl -fsSL https://raw.githubusercontent.com/AmjedAllaya/automexia/main/packaging/install/install.sh | sh -s -- --version X.Y.Z-alpha
curl -fsSL https://raw.githubusercontent.com/AmjedAllaya/automexia/main/packaging/install/install.sh | sh -s -- --uninstall
curl -fsSL https://raw.githubusercontent.com/AmjedAllaya/automexia/main/packaging/install/install.sh | sh -s -- --help
```

```powershell
$install = [scriptblock]::Create((irm https://raw.githubusercontent.com/AmjedAllaya/automexia/main/packaging/install/install.ps1))
& $install -Version X.Y.Z-alpha
& $install -Portable
& $install -Uninstall
```

Removing Automexia keeps your settings. A folder that the script creates for the
portable package belongs to it: upgrading and removing replace the folder, so keep
your own files elsewhere. [Package channels](PACKAGE-CHANNELS.md) says which
package managers carry Automexia.

## Choose a workflow

| Goal | Path |
|---|---|
| Run on Windows | Install the MSVC and Windows SDK prerequisites below. |
| Run on Linux | Install the native display, font, audio and compiler libraries below. |
| Run on macOS | Install the Xcode Command Line Tools below. |
| First verified source launch | Run `cargo dev` from the checkout. |
| Later incremental launch | Run `cargo automexia`. |
| Contribute a change | Run `cargo ready` and follow [Contributing](../CONTRIBUTING.md). |

## What you need for a source build

Every source build needs:

- Git;
- Python 3 with `pip`;
- the Rust toolchain selected by `rust-toolchain.toml`;
- PyYAML;
- `cargo-deny` version `0.20.2`;
- at least 12 GiB of free space for the first complete verification build.

The normal cached application build needs less space, but Rust and graphics
artifacts can grow over time. Automexia reports storage before an expensive
verification run and provides safe project-owned cleanup commands.

### Windows requirements

Install Visual Studio Build Tools with:

- **Desktop development with C++**;
- the current Microsoft C++ (MSVC) toolset;
- a Windows 10 or Windows 11 software development kit (SDK).

PowerShell 5 is included with supported Windows versions. PowerShell 7 is
optional. The .NET SDK is needed only by contributors who build the Windows
ARM64 installer; it is not needed for an ordinary source launch.

If you also use Windows Subsystem for Linux (WSL), keep the Windows/MSVC
checkout on an NTFS path and create a separate Linux checkout inside the WSL
filesystem. Do not build the Linux copy from `/mnt/c` or `/mnt/d`; that layout
is slow and the project doctor rejects it before an expensive build. See
[Windows and WSL development](WSL-DEVELOPMENT.md).

### Ubuntu and Debian requirements

Install the native compiler, display, audio, font, shader, Git, and Python
packages:

```text
sudo apt update
sudo apt install build-essential pkg-config libasound2-dev libfontconfig1-dev libxkbcommon-dev libwayland-dev libx11-xcb-dev glslang-tools python3 python3-pip git
```

Package names differ on Fedora, Arch, and other distributions. Use the
equivalent development packages supplied by your distribution. Automexia's
declared Linux release boundary and limitations are recorded in
[Platform support](PLATFORMS.md#linux).

### macOS requirements

Install the Xcode Command Line Tools:

```text
xcode-select --install
```

Signing and notarization tools are needed only for release work. They are not
needed for a normal local source build.

## 1. Get the source

Clone the official repository and enter its root directory:

```text
git clone https://github.com/AmjedAllaya/automexia.git
cd automexia
```

If you already have a checkout, do not copy these commands over local work.
Check `git status --short` first and preserve anything you have changed.

## 2. Install the repository tools

Install PyYAML and the exact dependency-policy tool used by the project:

```text
python -m pip install PyYAML
cargo install --locked cargo-deny --version 0.20.2
```

On a system where Python 3 is exposed only as `python3`, use
`python3 -m pip install PyYAML` instead.

The Rust version itself is selected automatically from `rust-toolchain.toml`
when Rust was installed through `rustup`. Do not replace the pinned version
just to make a build pass.

## 3. Check the computer before building

From the repository root, run:

```text
cargo xtask doctor
```

The doctor reports the toolchain, platform requirements, shell support, build
location, and available storage. Fix a reported requirement before continuing.
Optional packaging tools may be shown as missing; they are not required for an
ordinary application launch.

## 4. Complete the first verified launch

Run:

```text
cargo dev
```

This command validates the repository, builds the application, checks the
resulting executable, prepares session-only shell support, and opens Automexia.
A clean first build can take several minutes because the renderer and its
graphics dependencies are compiled locally.

The window opens only after the required checks pass. If the command stops,
read the first failure rather than repeatedly rerunning it. The focused fixes
for common problems are in [Troubleshooting](TROUBLESHOOTING.md).

## 5. Confirm the installation

The first window should show:

- a tab that identifies the real shell or WSL distribution;
- context and the complete working path above the command line;
- a responsive terminal area that accepts normal shell commands;
- a pane footer with encoding, newline style, grid size and local time by default;
  **Customizations → Terminal Appearance → Footer** controls its visibility and items.

The successful `cargo dev` output also reports the checked executable identity
and version. If you later place the executable on `PATH`, you can check it with:

```text
automexia --version
```

In a source-only checkout, the `cargo dev` version check is sufficient. Use the
repository launch command in the next section rather than copying a debug
executable away from its resource tree.

## 6. Start Automexia next time

After one successful complete verification, use the faster incremental path:

```text
cargo automexia
```

Use `cargo ready` when you want the complete contributor gate without opening
a window:

```text
cargo ready
```

The source-launch commands supply the checked-out shell resources only to the
new Automexia session. They do not silently rewrite your persistent shell
profiles.

## Optional persistent shell integration

Automexia works without persistent profile changes. If you explicitly want the
integration available when starting a packaged or directly invoked executable,
review its health first and then install it:

```text
automexia shell-integration doctor
automexia shell-integration install
```

Remove only the marked Automexia integration with:

```text
automexia shell-integration uninstall
```

Use `install --force` only to repair a known broken Automexia-managed block.
See the
[shell workflow guide](user-guide/commands-and-shell.md#session-only-shell-integration)
for when persistent integration is useful and when session-only support is the
better choice.

## Configuration location

Automexia works without a personal configuration file. To create a starter
file without overwriting an existing one, run:

```text
automexia --write-config
```

The default configuration folder is:

| Platform | Folder |
|---|---|
| Windows | `%LOCALAPPDATA%\Automexia\Terminal` |
| macOS | `~/Library/Application Support/io.github.AmjedAllaya.AutomexiaTerminal` |
| Linux/BSD | `$XDG_CONFIG_HOME/automexia`, or `~/.config/automexia` |

Set `AUTOMEXIA_CONFIG_HOME` before launch to use a separate folder, for example
when testing a clean setup. See [Configuration and customization](user-guide/customization.md)
before changing more than a few settings.

## Update a source checkout

First close or save work in Automexia and confirm that the checkout contains no
changes you could lose:

```text
git status --short
```

For a clean checkout that follows its current branch, update without rewriting
history and launch again:

```text
git pull --ff-only
cargo automexia
```

Run `cargo ready` after a large update, toolchain change, or before reporting a
problem. If `git status` is not clean, preserve or commit your work before
updating; this guide does not recommend discarding it.

## Reclaim build space

See how much space the project build directory uses:

```text
cargo storage
```

Remove only the repository-owned Cargo build artifacts. Windows reports
"Access is denied" if a program started from `target` still runs; see
[Troubleshooting](TROUBLESHOOTING.md#cargo-clean-or-cargo-purge-reports-access-is-denied-on-windows):

```text
cargo purge
```

The next build will take longer because dependencies must be compiled again.
Configuration, shell profiles, and files outside the project build directory
are not the intended cleanup target.

## Remove a source installation

1. Close Automexia windows started from the checkout.
2. Run `automexia shell-integration uninstall` if you explicitly installed the
   persistent integration.
3. Preserve any configuration, themes, or workflow files you want to keep.
4. Remove the source checkout using your normal file manager or repository
   management workflow.
5. Remove the Automexia configuration folder only if you also want to erase
   your personal settings and generated completion state.

Deleting the checkout does not intentionally delete the separate Automexia
configuration folder. Likewise, removing the configuration folder does not
remove unrelated shell, cloud, SSH, or provider configuration.

## Current packaging definitions

The repository owns packaging definitions for:

- Windows x86_64 and ARM64 Windows Installer (MSI) and ZIP artifacts;
- a universal macOS application in a disk image (DMG);
- Linux x86_64 and ARM64 DEB, RPM, and tar archives.

Those definitions exist in source; they are not proof that an official stable
download is available today. Stable publication remains blocked until the
remaining brand, signing, native, accessibility, and release checks are
complete. Use only an actually published artifact with its exact verification
and lifecycle instructions. See [Release trust](RELEASE-TRUST.md) for the
required artifact guarantees.

## Continue learning

After the first window opens:

1. complete the [Getting started tutorial](GETTING-STARTED.md);
2. follow [Getting started](GETTING-STARTED.md);
3. choose a practical task from the [workflow recipes](user-guide/recipes.md);
4. use the [FAQ](FAQ.md) or [Troubleshooting](TROUBLESHOOTING.md) when something
   is unclear.

## Verify a Linux Early Access package

Use only the exact versioned assets in the
[official binary archive](https://github.com/AmjedAllaya/automexia-releases/releases).
Do not use GitHub's automatically generated source archives as application
packages. Select `amd64`/`x86_64` for an x64 system or `arm64`/`aarch64` for an
Arm64 system; `uname -m` reports the running architecture.

Download the chosen package, `SHA256SUMS`, and `SHA256SUMS.minisig` from the same
release. Install Minisign from your distribution's package repository; on Debian
and Ubuntu 24.04, run `sudo apt update` followed by `sudo apt install minisign`.
Ubuntu 22.04 does not package it, so download it from the
[Minisign releases](https://github.com/jedisct1/minisign/releases) there.

The public verification key below is the independently registered Automexia
Linux release key. It is intentionally public and is not a signing secret.
Do not substitute a key supplied by an untrusted mirror or use a checksum alone
as publisher authentication.

```sh
minisign -V -P 'RWTO3NFbh6cxrzSTATcR6SBkp/bHhwCdR48B+G7IS83pkW8XPqVDrNkN' -m SHA256SUMS -x SHA256SUMS.minisig
sha256sum --check --ignore-missing SHA256SUMS
```

Both commands must succeed, and the checksum output must explicitly identify
your downloaded package as `OK`. A valid signature over a different version is
not an upgrade instruction: also check the intended version and architecture.
Stop on any mismatch; do not install or disable OS security protections.

With a current GitHub CLI, you can additionally check the immutable release and
the exact package against GitHub's signed release attestation. Replace the
example with the version and filename you actually downloaded:

```sh
gh release verify v0.4.0 --repo AmjedAllaya/automexia-releases
gh release verify-asset v0.4.0 ./automexia-terminal_0.4.0-1_amd64.deb --repo AmjedAllaya/automexia-releases
```

After verification, follow the release's `INSTALL.md` and `UNINSTALL.md` for
your package family. Package removal preserves user settings; portable archives
do not register an automatic updater. Linux Early Access does not imply stable
Windows/macOS packages or certification of every Linux compositor, GPU or
distribution. See [Platform support](PLATFORMS.md#linux).
