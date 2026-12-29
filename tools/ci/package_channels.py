#!/usr/bin/env python3
"""Write winget, Homebrew, Scoop and AUR manifests from one signed release.

The input is a folder holding the release's SHA256SUMS, its minisign signature
and both Windows MSIs. The manifests are files to review: nothing here submits
them to a package registry.
"""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys

from check_public_release_metadata import PUBLIC_KEY
from release_downloads import REPOSITORY_URL, package_names
from release_identity import native_version, release_tag


WINGET_IDENTIFIER = "AmjedAllaya.Automexia"
WINGET_MANIFEST_VERSION = "1.12.0"
PRODUCT = "Automexia Terminal"
# Matches the MSI Manufacturer, which Windows shows as the publisher.
PUBLISHER = "Automexia Contributors"
DESCRIPTION = "Hardware-accelerated terminal for modern development workflows"
LICENSE = "MIT"
APPLICATION_ID = "io.github.AmjedAllaya.AutomexiaTerminal"
ARCH_DEPENDS = (
    "glibc", "gcc-libs", "fontconfig", "freetype2",
    # Loaded at run time, so the package manager cannot discover them.
    "libx11", "libxi", "libxkbcommon", "libxkbcommon-x11", "wayland", "dbus", "vulkan-icd-loader",
)
ARCH_OPTIONAL = "vulkan-driver: GPU rendering"
MAX_SUMS_BYTES = 64 * 1024
MAX_PROPERTY_BYTES = 1024 * 1024
SUM_LINE = re.compile(r"([0-9a-f]{64}) [ *]([A-Za-z0-9][A-Za-z0-9._+-]{0,199})")
GUID = re.compile(r"\{[0-9A-F]{8}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{12}\}")


def verify_signature(sums: Path, signature: Path) -> None:
    """Accept the checksum file only when the release key signed it."""
    subprocess.run(["minisign", "-V", "-q", "-P", PUBLIC_KEY, "-m", str(sums), "-x", str(signature)],
                   check=True, timeout=60)


def parse_checksums(text: str) -> dict[str, str]:
    digests: dict[str, str] = {}
    for line in text.splitlines():
        match = SUM_LINE.fullmatch(line)
        if match is None or match.group(2) in digests:
            raise ValueError("SHA256SUMS has a malformed or repeated line")
        digests[match.group(2)] = match.group(1)
    return digests


def msi_properties(path: Path) -> dict[str, str]:
    """Read the MSI Property table with msiinfo (from msitools)."""
    result = subprocess.run(["msiinfo", "export", str(path), "Property"],
                            check=True, capture_output=True, timeout=120)
    if len(result.stdout) > MAX_PROPERTY_BYTES:
        raise ValueError("MSI property table exceeds its size limit")
    rows = (line.split("\t") for line in result.stdout.decode("utf-8", "replace").splitlines())
    return {row[0]: row[1] for row in rows if len(row) == 2}


class Release:
    """The verified facts of one release."""

    def __init__(self, version: str, assets: Path, verify=verify_signature, properties=msi_properties):
        self.version = version
        self.tag = release_tag(version)
        self.names = package_names(version)
        self.assets = assets
        sums = assets / "SHA256SUMS"
        if sums.stat().st_size > MAX_SUMS_BYTES:
            raise ValueError("SHA256SUMS exceeds its size limit")
        verify(sums, assets / "SHA256SUMS.minisig")
        self.digests = parse_checksums(sums.read_text(encoding="ascii"))
        missing = sorted(set(self.names.values()) - set(self.digests))
        if missing:
            raise ValueError(f"release {version} does not list: {', '.join(missing)}")
        self.installers = {arch: self._installer(slot, properties)
                           for arch, slot in (("x64", "Windows x64 MSI"), ("arm64", "Windows ARM64 MSI"))}

    def _installer(self, slot: str, properties) -> dict[str, str]:
        path = self.assets / self.names[slot]
        if hashlib.sha256(path.read_bytes()).hexdigest() != self.digests[path.name]:
            raise ValueError(f"{path.name} does not match SHA256SUMS")
        found = properties(path)
        codes = {key: found.get(key, "").upper() for key in ("ProductCode", "UpgradeCode")}
        if not all(GUID.fullmatch(code) for code in codes.values()):
            raise ValueError(f"{path.name} has no usable product and upgrade codes")
        if found.get("ProductName") != PRODUCT or found.get("Manufacturer") != PUBLISHER:
            raise ValueError(f"{path.name} names another product or publisher")
        if found.get("ProductVersion") != native_version(self.version):
            raise ValueError(f"{path.name} is for another version")
        return {"slot": slot, **codes}

    def url(self, slot: str) -> str:
        return f"{REPOSITORY_URL}/releases/download/{self.tag}/{self.names[slot]}"

    def digest(self, slot: str) -> str:
        return self.digests[self.names[slot]]


def winget_manifests(release: Release) -> dict[str, str]:
    def document(kind: str, body: list[str]) -> str:
        head = [
            f"# yaml-language-server: $schema=https://aka.ms/winget-manifest.{kind}.{WINGET_MANIFEST_VERSION}.schema.json",
            "",
            f"PackageIdentifier: {WINGET_IDENTIFIER}",
            f"PackageVersion: {release.version}",
        ]
        tail = [f"ManifestType: {kind}", f"ManifestVersion: {WINGET_MANIFEST_VERSION}"]
        return "\n".join(head + body + tail) + "\n"

    installers = [
        "InstallerType: wix",
        "Scope: machine",
        "UpgradeBehavior: install",
        "Commands:",
        "- automexia",
        "- amx",
        "Protocols:",
        "- automexia",
        "Installers:",
    ]
    for arch, installer in release.installers.items():
        installers += [
            f"- Architecture: {arch}",
            f"  InstallerUrl: {release.url(installer['slot'])}",
            f"  InstallerSha256: {release.digest(installer['slot']).upper()}",
            f"  ProductCode: '{installer['ProductCode']}'",
            "  AppsAndFeaturesEntries:",
            f"  - DisplayName: {PRODUCT}",
            f"    Publisher: {PUBLISHER}",
            f"    DisplayVersion: {native_version(release.version)}",
            f"    ProductCode: '{installer['ProductCode']}'",
            f"    UpgradeCode: '{installer['UpgradeCode']}'",
        ]
    locale = [
        "PackageLocale: en-US",
        f"Publisher: {PUBLISHER}",
        "PublisherUrl: https://github.com/AmjedAllaya",
        f"PublisherSupportUrl: {REPOSITORY_URL}/issues",
        f"PackageName: {PRODUCT}",
        f"PackageUrl: {REPOSITORY_URL}",
        f"License: {LICENSE}",
        f"LicenseUrl: {REPOSITORY_URL}/blob/{release.tag}/LICENSE",
        f"ShortDescription: {DESCRIPTION}",
        "Moniker: automexia",
        "Tags:",
        "- command-line",
        "- console",
        "- shell",
        "- terminal",
        f"ReleaseNotesUrl: {REPOSITORY_URL}/releases/tag/{release.tag}",
    ]
    version = ["DefaultLocale: en-US"]
    folder = f"winget/manifests/a/{WINGET_IDENTIFIER.replace('.', '/')}/{release.version}"
    return {
        f"{folder}/{WINGET_IDENTIFIER}.yaml": document("version", version),
        f"{folder}/{WINGET_IDENTIFIER}.installer.yaml": document("installer", installers),
        f"{folder}/{WINGET_IDENTIFIER}.locale.en-US.yaml": document("defaultLocale", locale),
    }


def homebrew_cask(release: Release) -> dict[str, str]:
    slot = "macOS Universal DMG"
    url = release.url(slot).replace(release.version, "#{version}")
    program = "#{appdir}/" + f"{PRODUCT}.app/Contents/MacOS"
    lines = [
        'cask "automexia" do',
        f'  version "{release.version}"',
        f'  sha256 "{release.digest(slot)}"',
        "",
        f'  url "{url}"',
        f'  name "{PRODUCT}"',
        f'  desc "{DESCRIPTION}"',
        f'  homepage "{REPOSITORY_URL}"',
        "",
        # The app keeps its install receipt, so it can update itself in place.
        # `brew upgrade` still updates a copy that is older than the cask.
        "  auto_updates true",
        # Every macOS that Homebrew runs on is new enough, so it refuses a
        # minimum version here.
        "  depends_on :macos",
        "",
        f'  app "{PRODUCT}.app"',
        f'  command_wrapper "automexia", executable: "{program}/automexia"',
        f'  command_wrapper "amx", executable: "{program}/amx"',
        "",
        f'  zap trash: "~/Library/Application Support/{APPLICATION_ID}"',
        "",
        "  caveats <<~EOS",
        "    This alpha is not notarized by Apple, so macOS blocks its first launch.",
        "    To allow it, open System Settings > Privacy & Security and choose",
        '    "Open Anyway".',
        "  EOS",
        "end",
    ]
    return {"homebrew/Casks/automexia.rb": "\n".join(lines) + "\n"}


def scoop_manifest(release: Release) -> dict[str, str]:
    def download(slot: str) -> dict[str, str]:
        return {"url": release.url(slot), "hash": release.digest(slot)}

    manifest = {
        "version": release.version,
        "description": DESCRIPTION,
        "homepage": REPOSITORY_URL,
        "license": LICENSE,
        "architecture": {"64bit": download("Windows x64 ZIP"), "arm64": download("Windows ARM64 ZIP")},
        # Scoop owns updates, so the copy must not look like one that updates itself.
        "post_install": 'Remove-Item -LiteralPath "$dir\\install-receipt.json" -ErrorAction SilentlyContinue',
        "bin": ["automexia.exe", "amx.exe"],
        "shortcuts": [["automexia.exe", PRODUCT]],
    }
    return {"scoop/bucket/automexia.json": json.dumps(manifest, indent=4) + "\n"}


def aur_package(release: Release) -> dict[str, str]:
    """A binary package that installs the files of the published Debian package."""
    pkgver = release.version.replace("-", "")
    machines = {"x86_64": "Linux x64 DEB", "aarch64": "Linux ARM64 DEB"}
    files = {machine: f"automexia-{pkgver}-{machine}.deb" for machine in machines}
    build = [
        "# Maintainer: Automexia Contributors",
        "pkgname=automexia-bin",
        f"pkgver={pkgver}",
        "pkgrel=1",
        f"pkgdesc='{DESCRIPTION}'",
        "arch=('x86_64' 'aarch64')",
        f"url='{REPOSITORY_URL}'",
        f"license=('{LICENSE}')",
        "depends=(" + " ".join(f"'{name}'" for name in ARCH_DEPENDS) + ")",
        f"optdepends=('{ARCH_OPTIONAL}')",
        "provides=('automexia')",
        "conflicts=('automexia')",
        "noextract=(" + " ".join(f"'{name}'" for name in files.values()) + ")",
        "options=('!strip' '!debug')",
    ]
    info = [
        "pkgbase = automexia-bin",
        f"\tpkgdesc = {DESCRIPTION}",
        f"\tpkgver = {pkgver}",
        "\tpkgrel = 1",
        f"\turl = {REPOSITORY_URL}",
        *(f"\tarch = {machine}" for machine in machines),
        f"\tlicense = {LICENSE}",
        *(f"\tdepends = {name}" for name in ARCH_DEPENDS),
        f"\toptdepends = {ARCH_OPTIONAL}",
        "\tprovides = automexia",
        "\tconflicts = automexia",
        *(f"\tnoextract = {name}" for name in files.values()),
        "\toptions = !strip",
        "\toptions = !debug",
    ]
    for machine, slot in machines.items():
        source = f"{files[machine]}::{release.url(slot)}"
        build += [f"source_{machine}=('{source}')", f"sha256sums_{machine}=('{release.digest(slot)}')"]
        info += [f"\tsource_{machine} = {source}", f"\tsha256sums_{machine} = {release.digest(slot)}"]
    build += [
        "",
        "package() {",
        f'    bsdtar -xOf "$srcdir/automexia-{pkgver}-$CARCH.deb" \'data.tar.*\' | bsdtar -xf - -C "$pkgdir"',
        '    rm -f "$pkgdir/usr/share/doc/automexia-terminal/changelog.Debian.gz"',
        "    # pacman owns updates: no install receipt, and no privileged update helper.",
        '    find "$pkgdir" -name install-receipt.json -delete',
        '    rm -f "$pkgdir/usr/bin/automexia-update-helper" \\',
        f'        "$pkgdir/usr/share/polkit-1/actions/{APPLICATION_ID}.policy"',
        '    install -Dm644 "$pkgdir/usr/share/doc/automexia-terminal/LICENSE" \\',
        '        "$pkgdir/usr/share/licenses/$pkgname/LICENSE"',
        "}",
    ]
    info += ["", "pkgname = automexia-bin"]
    return {
        "aur/automexia-bin/PKGBUILD": "\n".join(build) + "\n",
        "aur/automexia-bin/.SRCINFO": "\n".join(info) + "\n",
    }


def render(release: Release) -> dict[str, str]:
    documents: dict[str, str] = {}
    for channel in (winget_manifests, homebrew_cask, scoop_manifest, aur_package):
        documents.update(channel(release))
    return documents


def write(documents: dict[str, str], output: Path) -> None:
    for name, text in documents.items():
        path = output / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8", newline="\n")


def main(argv: list[str] | None = None) -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", required=True, help="release version, for example 1.2.3 or 1.2.3-alpha")
    parser.add_argument("--assets", type=Path, required=True,
                        help="folder with SHA256SUMS, SHA256SUMS.minisig and both MSIs")
    parser.add_argument("--output", type=Path, required=True, help="folder for the manifests")
    args = parser.parse_args(argv)
    try:
        documents = render(Release(args.version, args.assets))
        write(documents, args.output)
    except (ValueError, OSError, subprocess.SubprocessError) as error:
        parser.error(str(error))
    for name in sorted(documents):
        print(name)


if __name__ == "__main__":
    main(sys.argv[1:])
