#!/usr/bin/env bash
# Build and install the generated AUR package inside a disposable Arch Linux
# container. The manifests are mounted at /channels.
set -euo pipefail
version=$1

cp -R /channels/aur/automexia-bin /tmp/package
cd /tmp/package
# shellcheck source=/dev/null
source ./PKGBUILD
# shellcheck disable=SC2154  # the PKGBUILD assigns depends
pacman -Syu --noconfirm --needed "${depends[@]}"
useradd --create-home builder
chown -R builder /tmp/package
runuser -u builder -- makepkg --printsrcinfo >/tmp/srcinfo
diff --ignore-blank-lines /tmp/srcinfo .SRCINFO
runuser -u builder -- makepkg --noconfirm
pacman -U --noconfirm ./*.pkg.tar.zst
test "$(automexia --version)" = "automexia $version"
test "$(amx --version)" = "automexia $version"
test ! -e /usr/bin/automexia-update-helper
pacman -R --noconfirm automexia-bin
test ! -e /usr/bin/automexia
