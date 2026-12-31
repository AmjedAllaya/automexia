#!/usr/bin/env python3
"""Update the previous published release to the newest one on this system.

The Rust test `automexia-update-helper/tests/published_update.rs` does the work:
it verifies both releases with the pinned key, installs the older one, updates it
and goes back. This fetches the two releases' files for it. It only reads public
releases.

With `--since <commit>` it does nothing unless the updater differs from that
commit, so a release that cannot be updated does not stop unrelated changes.
"""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import tempfile
import urllib.request

import release_downloads
import release_identity

ROOT = Path(__file__).resolve().parents[2]
REPOSITORY = "AmjedAllaya/automexia"
UPDATER_PATHS = (
    "automexia-update",
    "automexia-update-helper",
    "tools/ci/published_update.py",
)
SIGNED_FILES = ("SHA256SUMS", "SHA256SUMS.minisig", "release-manifest.json")
MAX_LISTING_BYTES = 4 * 1024 * 1024
MAX_ASSET_BYTES = 512 * 1024 * 1024
TEST = "the_previous_release_updates_to_the_newest_and_back"


def package_slot(system: str, machine: str) -> str:
    """The package an installed copy on this system updates itself with."""
    arm = machine.lower() in ("arm64", "aarch64")
    if system == "Darwin":
        return "macOS Universal DMG"
    if system == "Windows":
        return "Windows ARM64 ZIP" if arm else "Windows x64 ZIP"
    if system == "Linux":
        return "Linux ARM64 tarball" if arm else "Linux x64 tarball"
    raise ValueError(f"no updatable package for {system}")


def newest_two(releases: list[dict], slot: str) -> list[tuple[str, str]]:
    """`(tag, package name)` of the two newest releases that publish `slot`."""
    found = []
    for release in releases:
        tag = release.get("tag_name", "")
        version = release_identity.version_from_tag(tag)
        if release.get("draft") or version is None:
            continue
        package = release_downloads.package_names(version)[slot]
        assets = {asset.get("name") for asset in release.get("assets", [])}
        if {package, *SIGNED_FILES} <= assets:
            found.append((release_identity.version_key(version), tag, package))
    found.sort(reverse=True)
    if len(found) < 2:
        raise ValueError(f"two published releases with a {slot} package are needed")
    return [(tag, package) for _, tag, package in found[:2]]


def updater_changed(since: str, run=subprocess.run) -> bool:
    """Whether the updater differs from `since`. Unknown counts as changed."""
    return paths_changed(since, UPDATER_PATHS, run=run)


def paths_changed(since: str, paths: tuple[str, ...], run=subprocess.run) -> bool:
    """Whether `paths` differ from `since`. Unknown counts as changed."""
    if not since.strip("0"):
        return True

    def git(*arguments: str):
        return run(["git", *arguments], cwd=ROOT, check=False, capture_output=True, text=True)

    if git("cat-file", "-e", since + "^{commit}").returncode != 0:
        # Only a checkout that is already shallow, as CI makes, is fetched that
        # way: a shallow fetch would cut the history off a full clone.
        shallow = git("rev-parse", "--is-shallow-repository").stdout.strip() == "true"
        git("fetch", "--quiet", "--no-tags", *(["--depth=1"] if shallow else []), "origin", since)
    return git("diff", "--quiet", since, "HEAD", "--", *paths).returncode != 0


def fetch(url: str, sink, limit: int, headers: dict[str, str] | None = None) -> None:
    request = urllib.request.Request(url, headers={"User-Agent": "automexia-ci", **(headers or {})})
    with urllib.request.urlopen(request, timeout=120) as response:
        total = 0
        while chunk := response.read(1024 * 1024):
            total += len(chunk)
            if total > limit:
                raise ValueError(f"more than {limit} bytes from {url}")
            sink.write(chunk)


def published_releases() -> list[dict]:
    token = os.environ.get("GH_TOKEN", "")
    headers = {"Authorization": f"Bearer {token}"} if token else {}
    with tempfile.SpooledTemporaryFile() as listing:
        fetch(f"https://api.github.com/repos/{REPOSITORY}/releases?per_page=30",
              listing, MAX_LISTING_BYTES, headers)
        listing.seek(0)
        return json.load(listing)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--since", help="only run when the updater differs from this commit")
    arguments = parser.parse_args(argv)
    if arguments.since is not None and not updater_changed(arguments.since):
        print("The updater is unchanged; no published release is updated.")
        return 0

    releases = newest_two(published_releases(), package_slot(platform.system(), platform.machine()))
    with tempfile.TemporaryDirectory() as folder:
        for tag, package in releases:
            (Path(folder) / tag).mkdir()
            for name in (*SIGNED_FILES, package):
                with (Path(folder) / tag / name).open("wb") as file:
                    fetch(f"https://github.com/{REPOSITORY}/releases/download/{tag}/{name}",
                          file, MAX_ASSET_BYTES)
            print(f"Fetched {tag}: {package}", flush=True)
        result = subprocess.run(
            ["cargo", "test", "-p", "automexia-update-helper", "--test", "published_update",
             "--locked", "--", "--ignored", "--exact", TEST],
            cwd=ROOT, env={**os.environ, "AUTOMEXIA_PUBLISHED_RELEASES": folder},
            stdout=subprocess.PIPE, text=True, check=False)
    print(result.stdout)
    # A renamed test would otherwise pass by running nothing.
    if result.returncode == 0 and "1 passed" not in result.stdout:
        print("The update test did not run.", file=sys.stderr)
        return 1
    return result.returncode


if __name__ == "__main__":
    raise SystemExit(main())
