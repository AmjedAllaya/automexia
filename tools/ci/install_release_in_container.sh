#!/bin/sh
# Install and remove a published release inside a disposable distribution
# container. The repository is mounted at /repo.
set -eu
version=$1

if command -v apt-get >/dev/null; then
    apt-get update -qq
    apt-get install -y -qq --no-install-recommends ca-certificates curl >/dev/null
fi
sh /repo/packaging/install/install.sh --version "$version"
test "$(automexia --version)" = "automexia $version"
test "$(amx --version)" = "automexia $version"
sh /repo/packaging/install/install.sh --uninstall
test ! -e /usr/bin/automexia
