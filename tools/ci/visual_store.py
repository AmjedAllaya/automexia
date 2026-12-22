#!/usr/bin/env python3
"""Fetch and pin the reviewed reference images that the visual receipts name.

Receipts in tests/fixtures/visual-baselines name every reference image by its
SHA-256. The PNG bytes live in a separate Git repository so that ordinary clones
and CI checkouts stay small. tools/ci/visual-baseline-store.json pins one commit
of that store. Every image is verified against its receipt digest, so the store
is never trusted for content.

    python tools/ci/visual_store.py fetch   # download the pinned store and verify it
    python tools/ci/visual_store.py pin     # after committing and pushing new images

Set AUTOMEXIA_VISUAL_STORE to another Git URL or a local clone to use a fork or a mirror.
"""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

import refresh_visual_baselines as refresh
import visual_quality as visual

CONFIG = visual.ROOT / 'tools/ci/visual-baseline-store.json'
OVERRIDE = 'AUTOMEXIA_VISUAL_STORE'
COMMIT = re.compile(r'[a-f0-9]{40}\Z')
GIT_SECONDS = 1200


def load_config(path: Path) -> dict:
    value = refresh.strict_json(visual.read(path, 4096))
    if (not isinstance(value, dict) or set(value) != {'schema', 'repository', 'commit'}
            or value['schema'] != 1
            or not str(value['repository']).startswith('https://')
            or not COMMIT.fullmatch(str(value['commit']))):
        raise ValueError('invalid visual baseline store configuration')
    return value


def store_location(configured: str) -> str:
    location = os.environ.get(OVERRIDE) or configured
    if location.startswith('-'):
        raise ValueError('the baseline store location must be a Git URL or directory')
    return location


def git(checkout: Path, *arguments: str, capture: bool = False) -> str:
    """Run Git on the store checkout only, never on the repository that contains it."""
    result = subprocess.run(
        ['git', f'--git-dir={checkout / ".git"}', f'--work-tree={checkout}', *arguments],
        stdout=subprocess.PIPE if capture else None, timeout=GIT_SECONDS, check=False)
    if result.returncode:
        raise ValueError(f'git {arguments[0]} failed for the baseline store')
    return result.stdout.decode('utf-8').strip() if capture else ''


def head(checkout: Path) -> str | None:
    result = subprocess.run(
        ['git', f'--git-dir={checkout / ".git"}', 'rev-parse', '--verify', '--quiet', 'HEAD'],
        stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, timeout=60, check=False)
    return result.stdout.decode('ascii').strip() if result.returncode == 0 else None


def checkout_commit(checkout: Path, repository: str, commit: str) -> None:
    if checkout.is_symlink():
        raise ValueError('the baseline store checkout must not be a link')
    if not (checkout / '.git').is_dir():
        checkout.mkdir(parents=True, exist_ok=True)
        subprocess.run(['git', 'init', '--quiet', str(checkout)], timeout=60, check=True)
    # `origin` lets a maintainer publish new images from this checkout.
    if git(checkout, 'remote', capture=True):
        git(checkout, 'remote', 'set-url', 'origin', repository)
    else:
        git(checkout, 'remote', 'add', 'origin', repository)
    if head(checkout) != commit:
        git(checkout, 'fetch', '--quiet', '--depth=1', '--no-tags', 'origin', commit)
        git(checkout, 'checkout', '--quiet', '--detach', commit)


def verify(receipts: Path, images: Path) -> int:
    """Every digest named by any runner's receipts must be present with matching bytes."""
    digests = refresh.referenced_digests(receipts, {})
    if not digests:
        raise ValueError('no visual receipts name any reference image')
    missing = sum(1 for digest in sorted(digests) if refresh.stored_image(images, digest) is None)
    if missing:
        raise ValueError(f'the pinned baseline store lacks {missing} of {len(digests)} referenced images')
    return len(digests)


def pin(config: Path, checkout: Path, repository: str, receipts: Path) -> str:
    """Record the store commit only when it is published and satisfies every receipt."""
    commit = head(checkout)
    if commit is None:
        raise ValueError('fetch the baseline store before pinning it')
    if git(checkout, 'status', '--porcelain', capture=True):
        raise ValueError('commit the new images in the baseline store first')
    published = git(checkout, 'ls-remote', '--', repository, capture=True)
    if commit not in {line.split('\t', 1)[0] for line in published.splitlines()}:
        raise ValueError('push the baseline store commit before pinning it')
    verify(receipts, checkout / 'images')
    value = dict(load_config(config), commit=commit)
    refresh.write_atomically(config, json.dumps(value, indent=2).encode() + b'\n')
    return commit


def main(argv: list[str] | None = None, *, config: Path = CONFIG, checkout: Path = visual.STORE,
         receipts: Path = refresh.BASELINES) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('command', choices=('fetch', 'pin'))
    args = parser.parse_args(argv)
    try:
        if shutil.which('git') is None:
            raise ValueError('Git is required to read the baseline store')
        value = load_config(config)
        repository = store_location(value['repository'])
        if args.command == 'fetch':
            checkout_commit(checkout, repository, value['commit'])
            count = verify(receipts, checkout / 'images')
            print(f'Verified {count} reference images from the pinned baseline store.')
        else:
            print(f'Pinned the baseline store at {pin(config, checkout, repository, receipts)}.')
    except (ValueError, OSError, subprocess.SubprocessError) as error:
        print(f'FAIL: {refresh.message(error)}', file=sys.stderr)
        if args.command == 'fetch':
            print(f'Set {OVERRIDE} to a local clone or mirror if the store cannot be reached.', file=sys.stderr)
        return 1
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
