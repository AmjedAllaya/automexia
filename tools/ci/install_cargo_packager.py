#!/usr/bin/env python3
"""Install the pinned cargo-packager by compiling its locked crates.io source.

Release packaging must not depend on what a hosted runner image happens to ship.
The previous installer downloaded a prebuilt third-party binary and unpacked it
with the image's `unzip`. A newer Windows image no longer had that tool, so the
0.0.5-alpha Windows package jobs failed after every other platform had built and
no installer for that release was ever published. Compiling the exact crate
version with its own lockfile needs only Cargo, verifies every dependency against
the registry checksums, and takes about two minutes.
"""
from __future__ import annotations

import argparse
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

# Keep in step with the `cargo-packager@` pins that remain in the workflows.
PINNED_VERSION = "0.11.8"
INSTALL_TIMEOUT_SECONDS = 1800
VERSION_TIMEOUT_SECONDS = 60
VERSION_LINE = re.compile(r"^cargo-packager (?P<version>\S+)$")


def install_command(version: str, root: Path) -> list[str]:
    """The exact argv: this crate version, built with the crate's own lockfile."""
    return [
        "cargo", "install", "cargo-packager",
        "--version", version,
        "--locked",
        "--root", str(root),
    ]


def reported_version(output: str) -> str | None:
    """The version a `cargo-packager --version` line reports, if well formed."""
    lines = [line.strip() for line in output.splitlines() if line.strip()]
    match = VERSION_LINE.fullmatch(lines[0]) if len(lines) == 1 else None
    return match.group("version") if match else None


def install(version: str, root: Path) -> Path:
    """Build and install into `root`, then return the verified `bin` directory."""
    # A neutral working directory keeps the repository's own Cargo configuration
    # (job limits, target selection, flags) from changing how this tool builds.
    with tempfile.TemporaryDirectory(prefix="automexia-cargo-packager-") as work:
        subprocess.run(install_command(version, root), cwd=work, check=True,
                       timeout=INSTALL_TIMEOUT_SECONDS)
    bin_directory = root / "bin"
    executable = shutil.which("cargo-packager", path=str(bin_directory))
    if executable is None:
        raise RuntimeError("cargo install did not produce a cargo-packager executable")
    result = subprocess.run([executable, "--version"], check=True, capture_output=True,
                            text=True, timeout=VERSION_TIMEOUT_SECONDS)
    if reported_version(result.stdout) != version:
        raise RuntimeError(
            f"installed cargo-packager does not report version {version}")
    return bin_directory


def publish_path(bin_directory: Path) -> None:
    """Make later workflow steps find the tool, when running under GitHub Actions."""
    github_path = os.environ.get("GITHUB_PATH")
    if github_path:
        with open(github_path, "a", encoding="utf-8") as handle:
            handle.write(f"{bin_directory}\n")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", default=PINNED_VERSION,
                        help="cargo-packager version to build (default: %(default)s)")
    parser.add_argument("--root", type=Path,
                        help="install prefix (default: a folder under RUNNER_TEMP)")
    args = parser.parse_args()
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", args.version):
        parser.error("version must be an exact X.Y.Z release")
    root = args.root or Path(os.environ.get("RUNNER_TEMP") or tempfile.gettempdir()) / "cargo-packager"
    try:
        bin_directory = install(args.version, root.resolve())
    except (OSError, RuntimeError, subprocess.SubprocessError) as error:
        sys.exit(f"cargo-packager {args.version} could not be installed: {error}")
    publish_path(bin_directory)
    print(f"cargo-packager {args.version} installed in {bin_directory}")


if __name__ == "__main__":
    main()
