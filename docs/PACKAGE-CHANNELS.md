# Package channels

How people get Automexia, what is live, and what each remaining channel needs.
Installation commands are in [Build and run](INSTALLATION.md#install-a-release).

## What is live

| Channel | State |
|---|---|
| [GitHub releases](https://github.com/AmjedAllaya/automexia/releases) | Live |
| One-line installers in `packaging/install/` | Work with published releases |
| winget, Homebrew, Scoop, AUR | Manifests are built and tested for each release; none is submitted yet |
| APT and RPM repositories | Not built |

## Manifests

The `Install channels` workflow runs when a release is published, when the
installers change, and on request. It reads the release's `SHA256SUMS`, checks
its signature with the release key, and writes:

- `winget/manifests/a/AmjedAllaya/Automexia/<version>/`
- `homebrew/Casks/automexia.rb`
- `scoop/bucket/automexia.json`
- `aur/automexia-bin/PKGBUILD` and `.SRCINFO`

It then installs and removes the release with each of them, and with both
one-line installers, on hosted Windows, macOS and Linux runners. The files are
in the run's `package-manifests` artifact. To write them on a Linux machine with
`minisign` and `msitools`, download `SHA256SUMS`, `SHA256SUMS.minisig` and both
MSIs of one release into a folder, then run:

```sh
python3 tools/ci/package_channels.py --version X.Y.Z-alpha --assets FOLDER --output OUTPUT
```

## Submitting to a registry

Nothing is submitted automatically. Each first submission publishes under the
owner's name, so it waits for the owner's approval.

| Channel | What users would run | What it needs |
|---|---|---|
| winget | `winget install AmjedAllaya.Automexia` | A pull request to [`microsoft/winget-pkgs`](https://github.com/microsoft/winget-pkgs) with the three files, which Microsoft validates and reviews |
| Homebrew tap | `brew tap AmjedAllaya/automexia`, `brew trust AmjedAllaya/automexia`, `brew install --cask automexia` | A public `AmjedAllaya/homebrew-automexia` repository holding the cask |
| Scoop bucket | `scoop bucket add automexia https://github.com/AmjedAllaya/scoop-automexia`, `scoop install automexia` | A public `AmjedAllaya/scoop-automexia` repository holding the manifest |
| AUR | An AUR helper installs `automexia-bin` | An AUR account and SSH key, then a push of the two files |

A package manager owns updates for its copy. The Scoop and AUR packages remove
the install receipt so the built-in updater does not treat those copies as its
own. The Homebrew copy keeps its receipt, because removing it would break the
app's signature, so the cask declares `auto_updates true`: the built-in updater
may replace that copy, and `brew upgrade` still updates one that is older than
the cask.

## Code signing

The release signature on `SHA256SUMS` protects the installers and manifests.
Operating system code signing is separate, and it is what removes the unknown
publisher and unnotarized app warnings. The alpha builds are not signed. The
stable release workflow has signing and notarization steps that wait for the
owner's accounts; [Release trust](RELEASE-TRUST.md) describes them. A new
signature does not remove SmartScreen prompts at once: reputation builds with
each release signed by the same publisher.
