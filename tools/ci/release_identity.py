#!/usr/bin/env python3
"""Canonical public tag and native package identity; no publication or network I/O."""
from __future__ import annotations

import argparse
import json
import os
import subprocess
import tomllib
import plistlib
import re
from collections.abc import Iterable
from pathlib import Path

ALPHA_SUFFIX = "-alpha"
# The first alpha predates the "v" tag convention; its immutable tag is the only
# release tag that is not "v" plus the version.
FIRST_ALPHA_VERSION = "0.0.1-alpha"
FIRST_ALPHA_TAG = "0.0.1_alpha"
NUMERIC = re.compile(r"(?:0|[1-9][0-9]{0,4})\.(?:0|[1-9][0-9]{0,4})\.(?:0|[1-9][0-9]{0,4})")
MAX_MANIFEST_BYTES = 256 * 1024


def split_version(version: str) -> tuple[str, bool]:
    """Return the numeric X.Y.Z part and whether the version is an alpha.

    The grammar is `X.Y.Z` or `X.Y.Z-alpha` with no leading zeros and the native
    installer limits (255, 255, 65535). No version is listed by hand: whether a
    release exists, and whether it is the current one, is decided by Git tags and
    by the workspace manifest, never by this module.
    """
    alpha = version.endswith(ALPHA_SUFFIX)
    numeric = version.removesuffix(ALPHA_SUFFIX) if alpha else version
    if not NUMERIC.fullmatch(numeric):
        raise ValueError("unsupported release version (expected X.Y.Z or X.Y.Z-alpha)")
    major, minor, patch = map(int, numeric.split("."))
    if major > 255 or minor > 255 or patch > 65535:
        raise ValueError("release version exceeds native installer limits")
    return numeric, alpha


def native_version(version: str) -> str:
    return split_version(version)[0]


def is_alpha(version: str) -> bool:
    """True for a well-formed X.Y.Z-alpha version; False for anything else."""
    try:
        return split_version(version)[1]
    except ValueError:
        return False


def release_tag(version: str) -> str:
    split_version(version)
    return FIRST_ALPHA_TAG if version == FIRST_ALPHA_VERSION else "v" + version


def version_key(version: str) -> tuple[int, int, int, int]:
    """Order releases as SemVer does: an alpha sorts below its own stable release."""
    numeric, alpha = split_version(version)
    major, minor, patch = map(int, numeric.split("."))
    return major, minor, patch, 0 if alpha else 1


def version_from_tag(tag: str) -> str | None:
    """The release version a published tag names, or None for any other tag."""
    candidates = (FIRST_ALPHA_VERSION,) if tag == FIRST_ALPHA_TAG else (tag[1:],) if tag.startswith("v") else ()
    for version in candidates:
        try:
            if release_tag(version) == tag:
                return version
        except ValueError:
            pass
    return None


def assert_newer(version: str, published_tags: Iterable[str]) -> None:
    """Reject a release that is not strictly newer than every published release."""
    key = version_key(version)
    released = [item for item in map(version_from_tag, published_tags) if item is not None]
    if released:
        newest = max(released, key=version_key)
        if key <= version_key(newest):
            raise ValueError(f"release version {version} is not newer than the published {newest}")


def cargo_version(root: Path) -> str:
    """The workspace version in the root Cargo.toml, the only hand-typed version."""
    manifest = root / "Cargo.toml"
    if manifest.is_symlink() or not manifest.is_file():
        raise ValueError("workspace manifest must be a regular file")
    with manifest.open("rb") as handle:
        data = handle.read(MAX_MANIFEST_BYTES + 1)
    if len(data) > MAX_MANIFEST_BYTES:
        raise ValueError("workspace manifest exceeds its size limit")
    try:
        document = tomllib.loads(data.decode("utf-8"))
    except (UnicodeDecodeError, tomllib.TOMLDecodeError):
        raise ValueError("workspace manifest is not valid TOML") from None
    workspace = document.get("workspace")
    package = workspace.get("package") if isinstance(workspace, dict) else None
    version = package.get("version") if isinstance(package, dict) else None
    if not isinstance(version, str):
        raise ValueError("workspace manifest has no [workspace.package] version")
    split_version(version)
    return version


def render_macos_plist(template: Path, output: Path, version: str) -> None:
    numeric = native_version(version)
    data = template.read_bytes()
    if len(data) > 64 * 1024:
        raise ValueError("bundle template exceeds its size limit")
    info = plistlib.loads(data)
    info["CFBundleShortVersionString"] = numeric
    info["CFBundleVersion"] = numeric
    info["AutomexiaReleaseVersion"] = version
    output.write_bytes(plistlib.dumps(info, sort_keys=False))


def native_packager_config(root: Path, version: str, binaries: Path, output: Path) -> dict:
    numeric = native_version(version)
    manifest = root / "apps/automexia-terminal/Cargo.toml"
    if manifest.stat().st_size > 128 * 1024:
        raise ValueError("package manifest exceeds its size limit")
    source = tomllib.loads(manifest.read_text(encoding="utf-8"))
    package = source["package"]
    config = dict(package["metadata"]["packager"])
    # These inputs are already reviewed/built/signed. A metadata hook must not
    # silently rebuild or mutate their bytes before native packaging.
    for name in ("before-packaging-command", "before-each-package-command",
                 "beforePackagingCommand", "beforeEachPackageCommand"):
        if config.get(name):
            raise ValueError("native packaging must not execute build hooks")
    config.update(version=numeric, name=package["name"])
    config["binaries-dir"] = str(binaries.resolve())
    config["out-dir"] = str(output.resolve())
    config.setdefault("description", package.get("description", "Automexia Terminal"))
    return config


def package_native(root: Path, version: str, binaries: Path, output: Path,
                   target: str, formats: str) -> None:
    allowed = {"x86_64-pc-windows-msvc": "wix", "x86_64-apple-darwin": "app,dmg",
               "aarch64-apple-darwin": "app,dmg"}
    if allowed.get(target) != formats:
        raise ValueError("unsupported native packager target/format pair")
    config = native_packager_config(root, version, binaries, output)
    # cargo-packager isolates WiX and retains only its namespaced variables.
    # Bind the vendor path to this invocation, never an inherited override.
    env = dict(os.environ, CARGO_PACKAGER_AUTOMEXIA_CONPTY_ROOT=str(binaries.resolve()),
               CARGO_PACKAGER_AUTOMEXIA_EDITOR_ROOT=str(binaries.resolve()),
               CARGO_PACKAGER_AUTOMEXIA_RECEIPT=str(
                   root / "packaging" / "windows" / "install-receipt-x64.json"))
    subprocess.run(["cargo", "packager", "--config", json.dumps(config),
                    "--target", target, "--formats", formats],
                   cwd=root / "apps/automexia-terminal", env=env, check=True, timeout=1800)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("field", choices=("tag", "native", "prerelease", "plist", "package"))
    parser.add_argument("version")
    parser.add_argument("--template", type=Path)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--binaries", type=Path)
    parser.add_argument("--target")
    parser.add_argument("--formats")
    args = parser.parse_args()
    try:
        numeric = native_version(args.version)
        if args.field == "package":
            if args.binaries is None or args.output is None or args.target is None or args.formats is None:
                parser.error("package requires binaries, output, target and formats")
            package_native(Path(__file__).resolve().parents[2], args.version, args.binaries,
                           args.output, args.target, args.formats)
        elif args.field == "plist":
            if args.template is None or args.output is None:
                parser.error("plist requires --template and --output")
            render_macos_plist(args.template, args.output, args.version)
        else:
            print({"tag": release_tag(args.version), "native": numeric,
                   "prerelease": str(is_alpha(args.version)).lower()}[args.field])
    except (ValueError, OSError, KeyError, TypeError, subprocess.SubprocessError, plistlib.InvalidFileException) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
