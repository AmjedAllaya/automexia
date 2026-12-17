#!/usr/bin/env python3
"""Install the shells and image reader that the native macOS QA drives.

The native macOS session, shell and pixel checks need Fish, a modern Bash and
ImageMagick. Homebrew supplies them from bottles on Apple Silicon. It no longer
builds bottles for Intel Macs, so `brew install fish bash imagemagick` there
compiles about thirty formulae from source, including CMake, OpenSSL and Rust,
and never finishes inside the job's deadline. Every first-alpha run failed at
that step on `macos-26-intel`, which keeps the release gate from ever passing.

On Intel this installer therefore creates a private environment from exact,
prebuilt conda-forge packages with a micromamba binary whose SHA-256 is pinned
here. Nothing is installed system-wide and only the three needed executables are
exposed to later workflow steps, so other tools in the environment cannot shadow
the runner's own. These tools only run the unsigned QA checks; they are never
packaged or shipped. Apple Silicon keeps using Homebrew.
"""
from __future__ import annotations

import argparse
import hashlib
import os
import platform
import re
import shutil
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

# Pinned micromamba release; update the version and digest together.
MICROMAMBA_VERSION = "2.10.0-0"
MICROMAMBA_URL = (
    "https://github.com/mamba-org/micromamba-releases/releases/download/"
    f"{MICROMAMBA_VERSION}/micromamba-osx-64"
)
MICROMAMBA_SHA256 = "8421462a1ef1df9f7acd114f9e2a24c1332ce4f4e29f44465b4acb44e2755172"
MICROMAMBA_MAX_BYTES = 128 * 1024 * 1024
CONDA_CHANNEL = "conda-forge"
DOWNLOAD_TIMEOUT_SECONDS = 300
INSTALL_TIMEOUT_SECONDS = 1200
PROBE_TIMEOUT_SECONDS = 60
PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"


@dataclass(frozen=True)
class Tool:
    homebrew: str
    conda: str
    executable: str
    version_args: tuple[str, ...]
    version_line: re.Pattern[str]


TOOLS = {
    "fish": Tool("fish", "fish==4.9.3", "fish", ("--version",),
                 re.compile(r"^fish, version 4\.")),
    "bash": Tool("bash", "bash==5.3", "bash", ("--version",),
                 re.compile(r"^GNU bash, version 5\.[1-9]")),
    "imagemagick": Tool("imagemagick", "imagemagick==7.1.2_31", "magick", ("-version",),
                        re.compile(r"^Version: ImageMagick 7\.")),
}


def choose_backend(requested: str, system: str, machine: str) -> str:
    """`homebrew` or `conda`; Intel Macs have no Homebrew bottles any more."""
    if system != "Darwin":
        raise ValueError("these tools are installed for the native macOS checks only")
    if requested != "auto":
        return requested
    return "conda" if machine in ("x86_64", "AMD64") else "homebrew"


def homebrew_command(names: list[str]) -> list[str]:
    return ["brew", "install", *(TOOLS[name].homebrew for name in names)]


def download_command(url: str, destination: Path) -> list[str]:
    if not url.startswith("https://"):
        raise ValueError("downloads must use HTTPS")
    return ["curl", "--fail", "--silent", "--show-error", "--location", "--proto", "=https",
            "--max-filesize", str(MICROMAMBA_MAX_BYTES), "--output", str(destination), url]


def conda_command(micromamba: Path, prefix: Path, names: list[str]) -> list[str]:
    return [str(micromamba), "create", "--yes", "--prefix", str(prefix),
            "--override-channels", "--channel", CONDA_CHANNEL,
            *(TOOLS[name].conda for name in names)]


def sha256_of(path: Path) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def fetch_micromamba(destination: Path) -> Path:
    """Download the pinned micromamba and refuse anything but the pinned bytes."""
    subprocess.run(download_command(MICROMAMBA_URL, destination), check=True,
                   timeout=DOWNLOAD_TIMEOUT_SECONDS)
    actual = sha256_of(destination)
    if actual != MICROMAMBA_SHA256:
        destination.unlink(missing_ok=True)
        raise RuntimeError(
            f"micromamba {MICROMAMBA_VERSION} does not match its pinned digest "
            f"(expected {MICROMAMBA_SHA256}, got {actual})")
    destination.chmod(0o755)
    return destination


def expose(prefix: Path, bin_directory: Path, names: list[str]) -> None:
    """Link only the needed executables so nothing else in the environment shadows PATH."""
    bin_directory.mkdir(parents=True, exist_ok=True)
    for name in names:
        executable = TOOLS[name].executable
        source = prefix / "bin" / executable
        if not source.is_file():
            raise RuntimeError(f"the environment did not provide {executable}")
        link = bin_directory / executable
        link.unlink(missing_ok=True)
        link.symlink_to(source)


def verify(names: list[str], search_path: str | None) -> None:
    """Run each tool and check that it is the kind of build the QA needs."""
    for name in names:
        tool = TOOLS[name]
        found = shutil.which(tool.executable, path=search_path)
        if found is None:
            raise RuntimeError(f"{tool.executable} is not available")
        result = subprocess.run([found, *tool.version_args], check=True, capture_output=True,
                                text=True, timeout=PROBE_TIMEOUT_SECONDS)
        lines = result.stdout.splitlines()
        if not lines or not tool.version_line.match(lines[0]):
            raise RuntimeError(f"{tool.executable} does not report an expected version")
        if name == "imagemagick":
            # The native pixel reader decodes PNG captures with a color profile.
            png = subprocess.run([found, "-size", "2x2", "xc:red", "PNG:-"], check=True,
                                 capture_output=True, timeout=PROBE_TIMEOUT_SECONDS).stdout
            if not png.startswith(PNG_SIGNATURE):
                raise RuntimeError("magick cannot write PNG images")


def publish_path(bin_directory: Path) -> None:
    """Make later workflow steps find the tools, when running under GitHub Actions."""
    github_path = os.environ.get("GITHUB_PATH")
    if github_path:
        with open(github_path, "a", encoding="utf-8") as handle:
            handle.write(f"{bin_directory}\n")


def install_homebrew(names: list[str]) -> None:
    subprocess.run(homebrew_command(names), check=True, timeout=INSTALL_TIMEOUT_SECONDS)
    verify(names, None)


def install_conda(names: list[str], work: Path) -> Path:
    work.mkdir(parents=True, exist_ok=True)
    micromamba = fetch_micromamba(work / "micromamba")
    prefix = work / "environment"
    options = {**os.environ, "MAMBA_ROOT_PREFIX": str(work / "root")}
    subprocess.run(conda_command(micromamba, prefix, names), check=True, env=options,
                   timeout=INSTALL_TIMEOUT_SECONDS)
    bin_directory = work / "bin"
    expose(prefix, bin_directory, names)
    verify(names, str(bin_directory))
    publish_path(bin_directory)
    return bin_directory


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tools", nargs="+", choices=sorted(TOOLS))
    parser.add_argument("--backend", choices=("auto", "homebrew", "conda"), default="auto")
    parser.add_argument("--work", type=Path,
                        help="private folder for the conda backend (default: under RUNNER_TEMP)")
    args = parser.parse_args()
    names = sorted(set(args.tools), key=args.tools.index)
    try:
        backend = choose_backend(args.backend, platform.system(), platform.machine())
        if backend == "homebrew":
            install_homebrew(names)
        else:
            base = Path(os.environ.get("RUNNER_TEMP") or tempfile.gettempdir())
            work = (args.work or base / "automexia-qa-tools").resolve()
            if work.exists():
                shutil.rmtree(work)
            install_conda(names, work)
    except (OSError, RuntimeError, ValueError, subprocess.SubprocessError) as error:
        sys.exit(f"{', '.join(names)} could not be installed: {error}")
    print(f"installed {', '.join(names)} with {backend}")


if __name__ == "__main__":
    main()
