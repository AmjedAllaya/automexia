Added

- One-line installers for Windows, macOS and Linux that take the newest published release, check its checksums and signature, and pick the package that fits the computer. See [Install a release](../docs/INSTALLATION.md#install-a-release).
- winget, Homebrew, Scoop and Arch manifests are now built from each signed release and tested on hosted runners. None is submitted to a package registry yet; see [Package channels](../docs/PACKAGE-CHANNELS.md).

Fixed

- The Linux DEB and RPM packages now declare the window-system and Vulkan libraries that Automexia loads when its window opens, so it no longer fails to start on a minimal system.
