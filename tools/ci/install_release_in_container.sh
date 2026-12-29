#!/bin/sh
# Install a published release inside a disposable distribution container, open
# its window on the host's X display and remove it. The repository is mounted at
# /repo. DEB_DEPENDS and RPM_DEPENDS hold what packaging/linux/nfpm.yaml declares,
# so a release built before a dependency was added is checked with it too.
set -euf
version=$1

if command -v apt-get >/dev/null; then
    apt-get update -qq
    apt-get install -y -qq --no-install-recommends ca-certificates curl >/dev/null
fi
sh /repo/packaging/install/install.sh --version "$version"
test "$(automexia --version)" = "automexia $version"
test "$(amx --version)" = "automexia $version"

# The lists are split into one argument for each package name.
# shellcheck disable=SC2086
if command -v apt-get >/dev/null; then
    apt-get install -y -qq $DEB_DEPENDS mesa-vulkan-drivers >/dev/null
elif command -v dnf >/dev/null; then
    dnf install -y -q $RPM_DEPENDS mesa-vulkan-drivers
else
    zypper --non-interactive --quiet install $RPM_DEPENDS
    # openSUSE is checked with the CPU renderer, which needs no graphics driver.
    mkdir -p "$HOME/.config/automexia"
    printf '[renderer]\nuse-cpu = true\n' >"$HOME/.config/automexia/config.toml"
fi
sh /repo/tools/ci/check_linux_window.sh

sh /repo/packaging/install/install.sh --uninstall
test ! -e /usr/bin/automexia
