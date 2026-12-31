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

## How to submit a release

Do this only with the owner's approval, because each command publishes under the
owner's name. First fetch the manifests of the release. The `Install channels`
run keeps them for 14 days; after that, run the workflow again with the version.

```sh
gh run list --workflow install-channels.yml --limit 5
gh run download RUN_ID --name package-manifests --dir manifests
```

### winget

With [WingetCreate](https://github.com/microsoft/winget-create) and a GitHub
token set up as its
[token notes](https://github.com/microsoft/winget-create/blob/main/doc/token.md)
describe:

```sh
wingetcreate submit manifests/winget/manifests/a/AmjedAllaya/Automexia/VERSION
```

Microsoft's bot asks a first-time contributor to accept its license agreement in
a comment on that pull request. winget has no prerelease channel, so
`winget install AmjedAllaya.Automexia` gives every user the alpha. The alpha
installers are unsigned, and Microsoft's checks can hold such a pull request.

### Homebrew tap and Scoop bucket

Create each repository once:

```sh
gh repo create AmjedAllaya/homebrew-automexia --public --add-readme
gh repo create AmjedAllaya/scoop-automexia --public --add-readme
gh repo clone AmjedAllaya/homebrew-automexia
gh repo clone AmjedAllaya/scoop-automexia
```

Then, for each release, copy the file, commit and push:

```sh
mkdir -p homebrew-automexia/Casks scoop-automexia/bucket
cp manifests/homebrew/Casks/automexia.rb homebrew-automexia/Casks/
cp manifests/scoop/bucket/automexia.json scoop-automexia/bucket/
```

### AUR

The AUR closed new account registration after malicious uploads in 2026, and it
was still closed on 2026-12-29. Check that registration is open before planning
this channel; an existing account works. With its SSH key added to the account:

```sh
git clone ssh://aur@aur.archlinux.org/automexia-bin.git
cp manifests/aur/automexia-bin/PKGBUILD manifests/aur/automexia-bin/.SRCINFO automexia-bin/
cd automexia-bin
git add PKGBUILD .SRCINFO
git commit -m "Update to VERSION"
git push origin HEAD:master
```

## Code signing

The release signature on `SHA256SUMS` protects the installers and manifests.
Operating system code signing is separate, and it is what removes the unknown
publisher and unnotarized app warnings. The alpha builds are not signed. The
stable release workflow has signing and notarization steps that wait for the
owner's accounts; [Release trust](RELEASE-TRUST.md) describes them. A new
signature does not remove SmartScreen prompts at once: reputation builds with
each release signed by the same publisher.
