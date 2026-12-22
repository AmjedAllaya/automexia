#!/usr/bin/env bash
# Build and install the generated AUR package inside a disposable Arch Linux
# container, then open its window on the host's X display. The manifests are
# mounted at /channels and the repository at /repo.
set -euo pipefail
version=$1

cp -R /channels/aur/automexia-bin /tmp/package
cd /tmp/package
# shellcheck source=/dev/null
source ./PKGBUILD
# vulkan-swrast is the software driver a runner without a graphics card needs.
# shellcheck disable=SC2154  # the PKGBUILD assigns depends
pacman -Syu --noconfirm --needed "${depends[@]}" vulkan-swrast
useradd --create-home builder
chown -R builder /tmp/package
runuser -u builder -- makepkg --printsrcinfo >/tmp/srcinfo
diff --ignore-blank-lines /tmp/srcinfo .SRCINFO
runuser -u builder -- makepkg --noconfirm
pacman -U --noconfirm ./*.pkg.tar.zst
test "$(automexia --version)" = "automexia $version"
test "$(amx --version)" = "automexia $version"
test ! -e /usr/bin/automexia-update-helper
sh /repo/tools/ci/check_linux_window.sh
pacman -R --noconfirm automexia-bin
test ! -e /usr/bin/automexia
