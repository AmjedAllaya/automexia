#!/bin/sh
# Install Automexia Terminal from its published releases on Linux or macOS.
#
#   curl -fsSL https://raw.githubusercontent.com/AmjedAllaya/automexia/main/packaging/install/install.sh | sh
#   sh install.sh [--version X.Y.Z-alpha] [--method auto|deb|rpm|portable]
#                 [--prefix DIR] [--require-signature] [--dry-run] [--uninstall]
#
# Every download is checked against the release's SHA256SUMS, and against its
# minisign signature when minisign is installed. Nothing outside the package and
# the files listed by --help is changed. See docs/INSTALLATION.md.
set -eu

REPOSITORY="AmjedAllaya/automexia"
# The public half of the release signing key, the same key the publisher checks.
RELEASE_KEY="RWTO3NFbh6cxrzSTATcR6SBkp/bHhwCdR48B+G7IS83pkW8XPqVDrNkN"
MINIMUM_GLIBC="2.35"
PACKAGE_NAME="automexia-terminal"
APP_BUNDLE="Automexia Terminal.app"
BUNDLE_ID="io.github.AmjedAllaya.AutomexiaTerminal"
MARKER=".automexia-installed"
WRAPPER_TAG="# Installed by the Automexia installer."

# Overridable so that a mirror, a proxy or a test can serve the same files.
API_BASE="${AUTOMEXIA_API_BASE:-https://api.github.com}"
DOWNLOAD_BASE="${AUTOMEXIA_DOWNLOAD_BASE:-https://github.com/$REPOSITORY/releases/download}"
OS_ROOT="${AUTOMEXIA_OS_ROOT:-}"

WORK=""
VERSION="${AUTOMEXIA_VERSION:-}"
METHOD="${AUTOMEXIA_METHOD:-auto}"
PREFIX="${AUTOMEXIA_PREFIX:-}"
REQUIRE_SIGNATURE="${AUTOMEXIA_REQUIRE_SIGNATURE:-0}"
DRY_RUN=0
UNINSTALL=0

say() { printf '%s\n' "$*"; }
note() { printf 'note: %s\n' "$*" >&2; }
die() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}
have() { command -v "$1" >/dev/null 2>&1; }

usage() {
    cat <<'EOF'
Install Automexia Terminal on Linux or macOS.

Options:
  --version X.Y.Z[-alpha]  Install this release instead of the newest one.
  --method METHOD          auto (default), deb, rpm or portable (Linux only).
  --prefix DIR             Where portable files and commands go (default ~/.local).
  --require-signature      Stop unless minisign verifies the release signature.
  --dry-run                Show what would be installed and change nothing.
  --uninstall              Remove what this installer put in place.
  --help                   Show this help.

The same settings can be given as AUTOMEXIA_VERSION, AUTOMEXIA_METHOD,
AUTOMEXIA_PREFIX and AUTOMEXIA_REQUIRE_SIGNATURE=1, which also work when the
script is piped to sh. Settings and shell profiles are never changed.
EOF
}

parse_arguments() {
    while [ $# -gt 0 ]; do
        case "$1" in
            --version) [ $# -ge 2 ] || die "--version needs a value"; VERSION="$2"; shift 2 ;;
            --method) [ $# -ge 2 ] || die "--method needs a value"; METHOD="$2"; shift 2 ;;
            --prefix) [ $# -ge 2 ] || die "--prefix needs a value"; PREFIX="$2"; shift 2 ;;
            --require-signature) REQUIRE_SIGNATURE=1; shift ;;
            --dry-run) DRY_RUN=1; shift ;;
            --uninstall) UNINSTALL=1; shift ;;
            --help | -h) usage; exit 0 ;;
            *) die "unknown option: $1 (see --help)" ;;
        esac
    done
    case "$METHOD" in
        auto | deb | rpm | portable) ;;
        *) die "--method must be auto, deb, rpm or portable" ;;
    esac
    VERSION="${VERSION#v}"
    if [ -n "$VERSION" ] && ! valid_version "$VERSION"; then
        die "a version looks like 1.2.3 or 1.2.3-alpha, not '$VERSION'"
    fi
    if [ -z "$PREFIX" ]; then
        [ -n "${HOME:-}" ] || die "HOME is not set; pass --prefix"
        PREFIX="$HOME/.local"
    fi
    case "$PREFIX" in
        /*) ;;
        *) die "--prefix must be an absolute path" ;;
    esac
}

valid_version() {
    printf '%s' "$1" | grep -Eq '^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-alpha)?$'
}

detect_platform() {
    system=$(uname -s)
    case "$system" in
        Linux) OS=linux ;;
        Darwin) OS=macos ;;
        MINGW* | MSYS* | CYGWIN*) die "on Windows, use install.ps1 in PowerShell (see docs/INSTALLATION.md)" ;;
        *) die "Automexia has no published package for $system" ;;
    esac
    machine=$(uname -m)
    case "$machine" in
        x86_64 | amd64) ARCH=x64 ;;
        aarch64 | arm64) ARCH=arm64 ;;
        *) die "Automexia has no published package for the $machine processor" ;;
    esac
}

# Version 2.36 is at least 2.35; compares dotted numbers without sort -V.
version_at_least() {
    awk -v have="$1" -v need="$2" 'BEGIN {
        split(have, a, "."); split(need, b, ".")
        for (i = 1; i <= 3; i++) {
            if (a[i] + 0 > b[i] + 0) exit 0
            if (a[i] + 0 < b[i] + 0) exit 1
        }
        exit 0
    }'
}

check_macos_version() {
    have sw_vers || return 0
    macos=$(sw_vers -productVersion)
    version_at_least "$macos" 11.0 || die "Automexia needs macOS 11 or newer; this is $macos"
}

check_linux_runtime() {
    if [ -e "$OS_ROOT/etc/NIXOS" ]; then
        die "NixOS cannot run these prebuilt packages; build from source (docs/INSTALLATION.md)"
    fi
    libc=$(getconf GNU_LIBC_VERSION 2>/dev/null || true)
    case "$libc" in
        "glibc "*) ;;
        *) die "these builds need GNU libc (glibc) $MINIMUM_GLIBC or newer; musl systems such as Alpine are not supported" ;;
    esac
    libc=${libc#glibc }
    version_at_least "$libc" "$MINIMUM_GLIBC" ||
        die "these builds need glibc $MINIMUM_GLIBC or newer; this system has $libc"
}

# Sets ELEVATE to the command that gains administrator rights, or returns 1.
find_elevation() {
    ELEVATE=""
    [ "$(id -u)" = 0 ] && return 0
    if have sudo; then
        ELEVATE=sudo
    elif have doas; then
        ELEVATE=doas
    else
        return 1
    fi
}

# Immutable and transactional systems cannot install a package into /usr.
read_only_system() {
    [ -e "$OS_ROOT/run/ostree-booted" ] && return 0
    have transactional-update
}

choose_method() {
    if [ "$OS" = macos ]; then
        [ "$METHOD" = auto ] || die "--method is only for Linux"
        METHOD=dmg
        return
    fi
    if [ "$METHOD" != auto ]; then
        if [ "$METHOD" != portable ]; then
            find_elevation || die "--method $METHOD needs sudo, doas or root"
        fi
        return
    fi
    METHOD=portable
    if read_only_system; then
        note "this system has a read-only /usr, so the portable package is used"
    elif have apt-get && have dpkg; then
        METHOD=deb
    elif have dnf || have zypper; then
        METHOD=rpm
    fi
    if [ "$METHOD" != portable ] && ! find_elevation; then
        note "no sudo or doas, so the portable package is installed for your account only"
        METHOD=portable
    fi
}

asset_name() {
    case "$METHOD" in
        deb) printf 'automexia-%s-linux-debian-ubuntu-%s.deb' "$VERSION" "$ARCH" ;;
        rpm) printf 'automexia-%s-linux-fedora-opensuse-%s.rpm' "$VERSION" "$ARCH" ;;
        portable) printf 'automexia-%s-linux-%s-portable.tar.gz' "$VERSION" "$ARCH" ;;
        dmg) printf 'automexia-%s-macos-apple-silicon-and-intel.dmg' "$VERSION" ;;
    esac
}

# fetch URL FILE: quiet, follows redirects, returns non-zero on any HTTP error.
fetch() {
    if have curl; then
        curl --fail --silent --show-error --location --retry 3 --output "$2" "$1"
    elif have wget; then
        wget --quiet --output-document="$2" "$1"
    else
        die "install curl or wget, then run this again"
    fi
}

# Every release is a prerelease today, so GitHub's "latest" endpoint does not
# name one. Read the release list and take the newest version that is published
# and not withdrawn. A JSON string cannot hold a bare quote, so splitting before
# each key works whether or not the answer is indented.
resolve_version() {
    if [ -n "$VERSION" ]; then
        return
    fi
    listing="$WORK/releases.json"
    fetch "$API_BASE/repos/$REPOSITORY/releases?per_page=30" "$listing" 2>/dev/null ||
        die "could not list the releases (GitHub rate limit or no network); pass --version X.Y.Z-alpha"
    VERSION=$(awk '{ gsub(/[,{]"/, "\n&"); print }' "$listing" | awk '
        function keep(    plain, part, key) {
            if (tag ~ /^v[0-9]+\.[0-9]+\.[0-9]+(-alpha)?$/ && !draft && !withdrawn) {
                plain = substr(tag, 2)
                split(plain, part, /[.-]/)
                key = sprintf("%06d%06d%06d%d", part[1], part[2], part[3], part[4] == "alpha" ? 0 : 1)
                print key " " plain
            }
        }
        /"tag_name": *"/ {
            keep()
            tag = $0
            sub(/.*"tag_name": *"/, "", tag)
            sub(/".*/, "", tag)
            draft = 0
            withdrawn = 0
        }
        /"draft": *true/ { draft = 1 }
        /Withdrawn, do not install/ { withdrawn = 1 }
        END { keep() }
    ' | sort -r | awk 'NR == 1 { print $2 }')
    if [ -z "$VERSION" ] || ! valid_version "$VERSION"; then
        die "no published release was found; pass --version X.Y.Z-alpha"
    fi
}

sha256_of() {
    if have sha256sum; then
        sha256sum "$1" | awk '{ print $1 }'
    elif have shasum; then
        shasum -a 256 "$1" | awk '{ print $1 }'
    else
        die "no SHA-256 tool (sha256sum or shasum) is available"
    fi
}

verify_signature() {
    if ! have minisign; then
        [ "$REQUIRE_SIGNATURE" = 1 ] && die "minisign is not installed, so the signature cannot be checked"
        note "minisign is not installed, so only the checksum is checked (install minisign to check the signature too)"
        return
    fi
    fetch "$DOWNLOAD_BASE/v$VERSION/SHA256SUMS.minisig" "$WORK/SHA256SUMS.minisig" ||
        die "release v$VERSION has no checksum signature"
    minisign -V -P "$RELEASE_KEY" -m "$WORK/SHA256SUMS" -x "$WORK/SHA256SUMS.minisig" >/dev/null ||
        die "the release signature does not verify; nothing was installed"
    say "Signature verified."
}

download_verified() {
    asset=$(asset_name)
    say "Downloading $asset"
    fetch "$DOWNLOAD_BASE/v$VERSION/SHA256SUMS" "$WORK/SHA256SUMS" ||
        die "release v$VERSION has no SHA256SUMS; check the version"
    verify_signature
    expected=$(awk -v file="$asset" '$2 == file || $2 == "*" file { print $1 }' "$WORK/SHA256SUMS")
    [ "$(printf '%s\n' "$expected" | grep -c .)" = 1 ] ||
        die "release v$VERSION does not list $asset"
    PACKAGE="$WORK/$asset"
    fetch "$DOWNLOAD_BASE/v$VERSION/$asset" "$PACKAGE" || die "could not download $asset"
    [ "$(sha256_of "$PACKAGE")" = "$expected" ] ||
        die "$asset does not match the release checksum; nothing was installed"
    say "Checksum verified."
}

install_deb() {
    # apt reads the file as its own unprivileged user.
    chmod 755 "$WORK"
    chmod 644 "$PACKAGE"
    say "Installing with apt-get (administrator rights are needed)."
    if ! $ELEVATE apt-get install -y "$PACKAGE"; then
        note "refreshing the package index and trying once more"
        $ELEVATE apt-get update
        $ELEVATE apt-get install -y "$PACKAGE" || die "apt-get could not install the package"
    fi
}

install_rpm() {
    say "Installing the RPM (administrator rights are needed)."
    if have dnf; then
        $ELEVATE dnf install -y "$PACKAGE" || die "dnf could not install the package"
    elif have zypper; then
        $ELEVATE zypper --non-interactive install --allow-unsigned-rpm "$PACKAGE" ||
            die "zypper could not install the package"
    else
        die "neither dnf nor zypper is available; use --method portable"
    fi
}

application_directory() { printf '%s/opt/automexia' "$PREFIX"; }
desktop_entry() {
    printf '%s/applications/automexia-terminal.desktop' "${XDG_DATA_HOME:-$PREFIX/share}"
}

# Replace a command link only when it is ours.
link_command() {
    target="$(application_directory)/$1"
    link="$PREFIX/bin/$1"
    if [ -L "$link" ] && [ "$(readlink "$link")" = "$target" ]; then
        return
    fi
    if [ -e "$link" ] || [ -L "$link" ]; then
        note "$link already exists and was left alone; run $target instead"
        return
    fi
    ln -s "$target" "$link"
}

install_portable() {
    have tar || die "tar is needed to unpack the portable package"
    app=$(application_directory)
    if [ -e "$app" ] && [ ! -f "$app/$MARKER" ]; then
        die "$app exists but was not created by this installer; move it or pass --prefix"
    fi
    mkdir -p "$PREFIX/opt" "$PREFIX/bin"
    stage="$app.new"
    rm -rf "$stage" "$app.old"
    mkdir "$stage"
    tar -xzf "$PACKAGE" -C "$stage" || die "could not unpack the package"
    [ -x "$stage/automexia" ] && [ -x "$stage/amx" ] || die "the package is missing its programs"
    printf '%s\n' "$VERSION" >"$stage/$MARKER"
    if [ -e "$app" ]; then
        mv "$app" "$app.old"
    fi
    mv "$stage" "$app"
    rm -rf "$app.old"
    link_command automexia
    link_command amx
    entry=$(desktop_entry)
    mkdir -p "$(dirname "$entry")"
    cat >"$entry" <<EOF
[Desktop Entry]
Type=Application
Name=Automexia Terminal
Comment=Hardware-accelerated terminal for modern development workflows
Exec="$app/automexia"
Terminal=false
Categories=System;TerminalEmulator;
StartupNotify=true
StartupWMClass=AutomexiaTerminal
X-TerminalArgExec=-e
X-TerminalArgDir=--working-dir=
X-TerminalArgTitle=--title-placeholder=
X-TerminalArgAppId=--app-id=
EOF
}

# The window system and Vulkan libraries are loaded when the window opens, so
# ldd cannot report them. Ask the dynamic loader's cache, when there is one.
report_missing_libraries() {
    cache=$( (ldconfig -p || /sbin/ldconfig -p) 2>/dev/null ) || return 0
    [ -n "$cache" ] || return 0
    missing=""
    for library in libfontconfig.so.1 libfreetype.so.6 libX11.so.6 libX11-xcb.so.1 libXi.so.6 \
        libxkbcommon.so.0 libxkbcommon-x11.so.0 libwayland-client.so.0 libvulkan.so.1; do
        case "$cache" in
            *"$library "*) ;;
            *) missing="$missing $library" ;;
        esac
    done
    [ -z "$missing" ] || note "install the packages that provide these libraries:$missing"
}

bundle_identifier() {
    sed -n '/<key>CFBundleIdentifier<\/key>/{
        s/.*<key>CFBundleIdentifier<\/key>[[:space:]]*//
        /<string>/!n
        s/.*<string>\([^<]*\)<\/string>.*/\1/p
    }' "$1/Contents/Info.plist" 2>/dev/null | head -n 1
}

macos_record() { printf '%s/share/automexia-installer/macos-application' "$PREFIX"; }

# A launcher script keeps resources next to the real program; a symlink would not.
write_wrapper() {
    wrapper="$PREFIX/bin/$1"
    if [ -e "$wrapper" ] || [ -L "$wrapper" ]; then
        if [ -L "$wrapper" ] || ! grep -qF "$WRAPPER_TAG" "$wrapper" 2>/dev/null; then
            note "$wrapper already exists and was left alone"
            return
        fi
    fi
    quoted=$(printf '%s' "$2/Contents/MacOS/$1" | sed "s/'/'\\\\''/g")
    printf '#!/bin/sh\n%s\nexec '\''%s'\'' "$@"\n' "$WRAPPER_TAG" "$quoted" >"$wrapper"
    chmod 755 "$wrapper"
}

install_dmg() {
    have hdiutil || die "hdiutil is needed to open the disk image"
    destination_root="${AUTOMEXIA_APPLICATIONS:-/Applications}"
    if [ ! -d "$destination_root" ] || [ ! -w "$destination_root" ]; then
        destination_root="$HOME/Applications"
    fi
    mkdir -p "$destination_root" "$PREFIX/bin" "$(dirname "$(macos_record)")"
    application="$destination_root/$APP_BUNDLE"
    if [ -e "$application" ] && [ "$(bundle_identifier "$application")" != "$BUNDLE_ID" ]; then
        die "$application is a different application; move it first"
    fi
    mount="$WORK/image"
    mkdir "$mount"
    hdiutil attach "$PACKAGE" -nobrowse -readonly -quiet -mountpoint "$mount" ||
        die "could not open the disk image"
    MOUNTED="$mount"
    [ -d "$mount/$APP_BUNDLE" ] || die "the disk image does not contain $APP_BUNDLE"
    stage="$destination_root/.automexia-new.app"
    rm -rf "$stage" "$destination_root/.automexia-old.app"
    ditto "$mount/$APP_BUNDLE" "$stage" || die "could not copy the application"
    if [ -e "$application" ]; then
        mv "$application" "$destination_root/.automexia-old.app"
    fi
    mv "$stage" "$application"
    rm -rf "$destination_root/.automexia-old.app"
    hdiutil detach "$mount" -quiet >/dev/null 2>&1 || true
    MOUNTED=""
    write_wrapper automexia "$application"
    write_wrapper amx "$application"
    printf '%s\n' "$application" >"$(macos_record)"
    say "This alpha is not notarized by Apple. It was checked against the release checksums."
}

remove_portable() {
    removed=1
    app=$(application_directory)
    if [ -f "$app/$MARKER" ]; then
        for name in automexia amx; do
            link="$PREFIX/bin/$name"
            if [ -L "$link" ] && [ "$(readlink "$link")" = "$app/$name" ]; then
                rm -f "$link"
            fi
        done
        entry=$(desktop_entry)
        if [ -f "$entry" ] && grep -qF "Exec=\"$app/automexia\"" "$entry"; then
            rm -f "$entry"
        fi
        rm -rf "$app"
        say "Removed $app"
        removed=0
    fi
    return $removed
}

# Give a Linux desktop back its earlier default terminal before the program
# goes. macOS drops a removed app's choice on its own, and asking it to change
# would only open a question about an app that is on its way out.
restore_default_terminal() {
    [ -x "$1" ] || return 0
    [ "$(id -u)" != 0 ] || return 0
    "$1" default-terminal disable >/dev/null 2>&1 || true
}

uninstall_linux() {
    found=0
    if [ -x "$(application_directory)/automexia" ]; then
        restore_default_terminal "$(application_directory)/automexia"
    else
        restore_default_terminal "$(command -v automexia || true)"
    fi
    if have dpkg-query && dpkg-query -W -f='${Status}' "$PACKAGE_NAME" 2>/dev/null | grep -q 'ok installed'; then
        find_elevation || die "removing the package needs sudo, doas or root"
        $ELEVATE apt-get remove -y "$PACKAGE_NAME"
        found=1
    elif have rpm && rpm -q "$PACKAGE_NAME" >/dev/null 2>&1; then
        find_elevation || die "removing the package needs sudo, doas or root"
        if have dnf; then
            $ELEVATE dnf remove -y "$PACKAGE_NAME"
        else
            $ELEVATE zypper --non-interactive remove "$PACKAGE_NAME"
        fi
        found=1
    fi
    if remove_portable; then
        found=1
    fi
    [ $found = 1 ] || say "Nothing installed by this installer was found."
}

uninstall_macos() {
    record=$(macos_record)
    if [ ! -f "$record" ]; then
        say "This installer has not installed Automexia here. If you dragged it in yourself, move it to the Trash."
        return
    fi
    application=$(head -n 1 "$record")
    case "$application" in
        */"$APP_BUNDLE") ;;
        *) die "the install record is damaged: $record" ;;
    esac
    if [ -d "$application" ] && [ "$(bundle_identifier "$application")" = "$BUNDLE_ID" ]; then
        rm -rf "$application"
        say "Removed $application"
    fi
    for name in automexia amx; do
        wrapper="$PREFIX/bin/$name"
        if [ -f "$wrapper" ] && [ ! -L "$wrapper" ] && grep -qF "$WRAPPER_TAG" "$wrapper"; then
            rm -f "$wrapper"
        fi
    done
    rm -f "$record"
}

cleanup() {
    if [ -n "${MOUNTED:-}" ]; then
        hdiutil detach "$MOUNTED" -quiet >/dev/null 2>&1 || true
    fi
    if [ -n "$WORK" ]; then
        rm -rf "$WORK"
    fi
}

main() {
    parse_arguments "$@"
    detect_platform
    if [ "$UNINSTALL" = 1 ]; then
        [ "$DRY_RUN" = 0 ] || die "--dry-run cannot be combined with --uninstall"
        if [ "$OS" = macos ]; then uninstall_macos; else uninstall_linux; fi
        say "Your settings were kept."
        return
    fi
    if [ "$OS" = macos ]; then check_macos_version; else check_linux_runtime; fi
    choose_method
    MOUNTED=""
    trap cleanup EXIT
    trap 'exit 130' INT TERM
    WORK=$(mktemp -d "${TMPDIR:-/tmp}/automexia-install.XXXXXX")
    resolve_version
    if [ "$DRY_RUN" = 1 ]; then
        say "version: $VERSION"
        say "method: $METHOD"
        say "asset: $(asset_name)"
        return
    fi
    say "Installing Automexia Terminal $VERSION ($METHOD, $ARCH)."
    download_verified
    case "$METHOD" in
        deb) install_deb ;;
        rpm) install_rpm ;;
        portable) install_portable ;;
        dmg) install_dmg ;;
    esac
    [ "$OS" = macos ] || report_missing_libraries
    say "Automexia Terminal $VERSION is installed. Start it from your application menu or run: automexia"
    case "$METHOD" in
        portable | dmg)
            case ":$PATH:" in
                *":$PREFIX/bin:"*) ;;
                *) note "$PREFIX/bin is not on your PATH; add it to run automexia from a shell" ;;
            esac
            ;;
    esac
}

# Everything above only defines functions, and the braces make a cut-off last
# line a syntax error, so a partial download runs nothing.
{ main "$@"; }
