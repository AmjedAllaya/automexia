#!/usr/bin/env python3
"""Turn reviewed visual candidates into reference receipts and a deduplicated image store.

CI never approves a reference (tests/fixtures/visual-baselines/README.md). After a
person has downloaded and reviewed the candidate artifact of a native run
(`visual-candidates-<runner>`, or the Linux `visual-regression-candidates`), name
each runner and its extracted directory as RUNNER=DIRECTORY. Every named set is
validated completely before anything is written; runners that are not named keep
their existing references, so a platform that is unavailable never blocks the
others. This tool reads only local files, executes nothing from them, and never
changes comparison tolerances. The native workflow stays the strict verifier.
"""
from __future__ import annotations

import argparse
import hashlib
import io
import json
from pathlib import Path
import re
import sys
import tempfile
from typing import Callable

import visual_quality as visual

BASELINES = visual.ROOT / 'tests/fixtures/visual-baselines'
DIGEST = re.compile(r'[a-f0-9]{64}\Z')
COMMIT = re.compile(r'[a-f0-9]{40,64}\Z')
RECEIPT_LIMIT = 2 * visual.MAX_OUTPUT
METADATA_KEYS = {'schema', 'source_commit', 'source_dirty', 'identity', 'image_sha256', 'frame_generation', 'geometry'}
ENVIRONMENT_KEYS = ('platform', 'os_version', 'architecture', 'display_server', 'gpu', 'driver',
                    'shell', 'shell_version', 'locale')
Optimizer = Callable[[bytes], bytes]


def strict_json(data: bytes) -> object:
    def unique(pairs):
        result = {}
        for key, value in pairs:
            if key in result:
                raise ValueError('duplicate JSON field')
            result[key] = value
        return result
    return json.loads(data, object_pairs_hook=unique)


def write_atomically(path: Path, data: bytes) -> None:
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as stream:
        temporary = Path(stream.name)
        stream.write(data)
    try:
        temporary.replace(path)
    finally:
        temporary.unlink(missing_ok=True)


def lossless_optimizer() -> Optimizer | None:
    """Optional `pip install pyoxipng`; never changes color type, depth or alpha."""
    try:
        import oxipng
    except ImportError:
        return None
    return lambda data: oxipng.optimize_from_memory(
        data, level=4, optimize_alpha=False, bit_depth_reduction=False, color_type_reduction=False,
        palette_reduction=False, grayscale_reduction=False)


def candidate_directory(root: Path) -> Path:
    nested = root / 'captures'  # An artifact with several paths keeps this folder.
    directory = nested if nested.is_dir() else root
    if root.is_symlink() or directory.is_symlink() or not directory.is_dir():
        raise ValueError('candidate directory is missing or a link')
    return directory


def load_candidates(root: Path) -> tuple[dict[str, dict], dict[str, Path]]:
    """Validate a whole candidate set; return its correct scenes and their PNGs."""
    directory = candidate_directory(root)
    files = sorted(path for path in directory.glob('*.json') if not path.name.endswith('.capture.json'))
    if not 1 <= len(files) <= visual.MAX_CASES:
        raise ValueError('candidate count is outside bounds')
    cases, scenes, images, commits, environments = [], {}, {}, set(), set()
    for path in files:
        metadata = strict_json(visual.read(path, visual.MAX_JSON))
        if not isinstance(metadata, dict) or set(metadata) != METADATA_KEYS or type(metadata['schema']) is not int \
                or metadata['schema'] != 1 or not isinstance(metadata['identity'], dict):
            raise ValueError('candidate metadata is not a schema-1 capture')
        identity = metadata['identity']
        scenario = identity.get('scenario')
        if not isinstance(scenario, str) or not visual.TOKEN.fullmatch(scenario):
            raise ValueError('candidate scenario is not a bounded token')
        if path.stem == scenario:
            variant = 'correct'
        elif path.stem.startswith(scenario + '--'):
            variant = path.stem[len(scenario) + 2:]
        else:
            raise ValueError('candidate file name does not match its scenario')
        if variant not in visual.MUTATIONS | {'correct', 'restored'}:
            raise ValueError('candidate variant is unknown')
        if metadata['source_dirty'] is not False or not isinstance(metadata['source_commit'], str) \
                or not COMMIT.fullmatch(metadata['source_commit']):
            raise ValueError('candidates must come from a clean, identified source commit')
        unbound = {key: value for key, value in identity.items() if key != 'configuration_sha256'}
        if identity.get('configuration_sha256') != visual.configuration_digest(unbound):
            raise ValueError('candidate configuration digest does not match its identity')
        digest = metadata['image_sha256']
        if not isinstance(digest, str) or not DIGEST.fullmatch(digest) \
                or hashlib.sha256(visual.read(path.with_suffix('.png'), visual.MAX_IMAGE)).hexdigest() != digest:
            raise ValueError('candidate image is missing, stale or corrupt')
        cases.append((scenario, variant, path))
        commits.add(metadata['source_commit'])
        environments.add(tuple(str(identity.get(key)) for key in ENVIRONMENT_KEYS))
        if variant == 'correct':
            scenes[scenario], images[scenario] = metadata, path.with_suffix('.png')
    visual.validate_inventory(cases)  # Partial or padded campaigns are not references.
    if len(commits) != 1 or len(environments) != 1:
        raise ValueError('candidates mix several source commits or environments')
    return scenes, images


def read_receipts(path: Path) -> dict[str, dict]:
    if not path.exists():
        return {}
    value = strict_json(visual.read(path, RECEIPT_LIMIT))
    if not isinstance(value, dict) or set(value) != {'schema', 'captures'} or value['schema'] != 1 \
            or not isinstance(value['captures'], dict) \
            or not all(isinstance(metadata, dict) and isinstance(metadata.get('identity'), dict)
                       and DIGEST.fullmatch(str(metadata.get('image_sha256'))) for metadata in value['captures'].values()):
        raise ValueError('existing receipt inventory is not schema 1')
    return value['captures']


def decoded_pixels_equal(first: bytes, second: bytes) -> bool | None:
    """Exact decoded RGBA equality; None when the optional Pillow module is not installed."""
    try:
        from PIL import Image
    except ImportError:
        return None
    try:
        with Image.open(io.BytesIO(first)) as one, Image.open(io.BytesIO(second)) as two:
            return one.size == two.size and one.convert('RGBA').tobytes() == two.convert('RGBA').tobytes()
    except (OSError, ValueError, SyntaxError, Image.DecompressionBombError):
        return False


def smaller_png(data: bytes, optimize: Optimizer | None) -> bytes:
    """Accept a recompressed PNG only when size, depth, color type and pixels are unchanged."""
    if optimize:
        candidate = optimize(data)
        if len(candidate) < len(data) and candidate[:8] == data[:8] and candidate[16:26] == data[16:26] \
                and decoded_pixels_equal(data, candidate) is not False:
            return candidate
    return data


def stored_image(directory: Path, digest: str) -> Path | None:
    path = directory / f'{digest}.png'
    if not path.exists():
        return None
    if hashlib.sha256(visual.read(path, visual.MAX_IMAGE)).hexdigest() != digest:
        raise ValueError('stored reference image is corrupt; restore it before refreshing')
    return path


def retained(store: Path, old: dict, metadata: dict, candidate: Path) -> bool:
    """The reviewed scene is the same record and its stored image has identical decoded pixels.

    A new PNG encoding of unchanged pixels is not a visual change, so the reviewed
    receipt and image stay and nothing is duplicated. Without Pillow only
    byte-identical captures are recognized.
    """
    if any(old.get(key) != metadata[key] for key in ('identity', 'geometry', 'frame_generation')):
        return False
    reviewed = stored_image(store, old['image_sha256'])
    if reviewed is None:
        return False
    return old['image_sha256'] == metadata['image_sha256'] or decoded_pixels_equal(
        visual.read(reviewed, visual.MAX_IMAGE), visual.read(candidate, visual.MAX_IMAGE)) is True


class Plan:
    def __init__(self, runner: str, receipts: dict[str, dict], images: dict[str, bytes], kept: int, reused: int):
        self.runner, self.receipts, self.images, self.kept, self.reused = runner, receipts, images, kept, reused


def plan_runner(runner: str, root: Path, baselines: Path, store: Path, optimize: Optimizer | None) -> Plan:
    """Compute one runner's new receipts and the images the store is missing."""
    scenes, paths = load_candidates(root)
    previous = read_receipts(baselines / f'{runner}.json')
    names = {(old['identity'].get('platform'), old['identity'].get('architecture')) for old in previous.values()}
    identity = next(iter(scenes.values()))['identity']
    if previous and names != {(identity['platform'], identity['architecture'])}:
        raise ValueError('candidates come from another platform or architecture than this runner\'s references')
    new_images: dict[str, bytes] = {}
    stored: dict[str, str] = {}
    receipts, kept = {}, 0
    for name in sorted(scenes):
        metadata, old = dict(scenes[name]), previous.get(name)
        if old is not None and retained(store, old, metadata, paths[name]):
            receipts[name] = old  # Unchanged scenes keep their reviewed receipt and image.
            kept += 1
            continue
        raw = metadata['image_sha256']
        if raw not in stored:
            if stored_image(store, raw):  # Byte-identical capture already stored: reuse it.
                stored[raw] = raw
            else:
                data = smaller_png(visual.read(paths[name], visual.MAX_IMAGE), optimize)
                digest = hashlib.sha256(data).hexdigest()
                if digest not in new_images and not stored_image(store, digest):
                    new_images[digest] = data
                stored[raw] = digest
        metadata['image_sha256'] = stored[raw]
        unchanged = old is not None and all(old.get(key) == metadata[key]
                                            for key in ('identity', 'geometry', 'image_sha256', 'frame_generation'))
        kept += unchanged
        receipts[name] = old if unchanged else metadata
    reused = sum(1 for metadata in receipts.values() if metadata['image_sha256'] not in new_images)
    return Plan(runner, receipts, new_images, kept, reused)


def referenced_digests(baselines: Path, overlay: dict[str, dict[str, dict]]) -> set[str]:
    """Digests named by the pending receipts and by every runner not being refreshed."""
    inventories = list(overlay.values())
    inventories += [read_receipts(path) for path in sorted(baselines.glob('*.json')) if path.stem not in overlay]
    return {metadata['image_sha256'] for captures in inventories for metadata in captures.values()}


def unreferenced_images(baselines: Path, store: Path, overlay: dict[str, dict[str, dict]]) -> list[Path]:
    keep = referenced_digests(baselines, overlay)
    return sorted(path for path in store.glob('*.png')
                  if DIGEST.fullmatch(path.stem) and path.is_file() and not path.is_symlink() and path.stem not in keep)


def message(error: Exception) -> str:
    """Our own fixed strings only; never echo candidate paths or parser excerpts."""
    return str(error) if type(error) is ValueError else type(error).__name__


def parse_runner(argument: str) -> tuple[str, Path]:
    runner, separator, directory = argument.partition('=')
    if not separator or not directory or not visual.TOKEN.fullmatch(runner):
        raise ValueError('candidates must be given as RUNNER=DIRECTORY')
    return runner, Path(directory)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('candidates', nargs='*', metavar='RUNNER=DIRECTORY',
                        help='reviewed candidate artifact of one runner, extracted to DIRECTORY')
    parser.add_argument('--baselines', type=Path, default=BASELINES, help='receipt directory')
    parser.add_argument('--images', type=Path,
                        help='image store directory (default: the store fetched by visual_store.py)')
    parser.add_argument('--recompress', action='store_true',
                        help='store new images losslessly recompressed when the optional pyoxipng module is installed')
    parser.add_argument('--prune', action='store_true', help='remove store images no receipt references any more')
    parser.add_argument('--dry-run', action='store_true', help='validate and report without writing or deleting')
    args = parser.parse_args(argv)
    if not args.candidates and not args.prune:
        parser.error('name at least one RUNNER=DIRECTORY, or use --prune')
    baselines = args.baselines.resolve()
    if args.images is None and not (visual.STORE / '.git').is_dir():
        print('FAIL: run "python tools/ci/visual_store.py fetch" first; nothing was written.', file=sys.stderr)
        return 1
    store = (args.images or visual.STORE / 'images').resolve()
    optimize = None
    if args.recompress:
        optimize = lossless_optimizer()
        if optimize is None:
            print('NOTE: pyoxipng is not installed; storing the exact captured PNGs. '
                  'Run "pip install pyoxipng" to store smaller lossless images.')
    try:
        runners = [parse_runner(argument) for argument in args.candidates]
        if len({runner for runner, _ in runners}) != len(runners):
            raise ValueError('each runner may be named once')
        plans = []
        for runner, directory in runners:  # Validate everything before the first write.
            try:
                plans.append(plan_runner(runner, directory, baselines, store, optimize))
            except (ValueError, OSError) as error:
                raise ValueError(f'{runner}: {message(error)}') from None
        overlay = {plan.runner: plan.receipts for plan in plans}
        removable = unreferenced_images(baselines, store, overlay) if args.prune else []
        for plan in plans:
            added = sum(len(data) for data in plan.images.values())
            print(f'{plan.runner}: {len(plan.receipts)} scenes ({plan.kept} unchanged, {len(plan.receipts) - plan.kept} refreshed); '
                  f'{len(plan.images)} new images ({added / 1048576:.1f} MiB); {plan.reused} scenes reuse stored images.')
            if args.dry_run:
                continue
            store.mkdir(parents=True, exist_ok=True)
            for digest, data in plan.images.items():  # Images first: a receipt never names a missing file.
                write_atomically(store / f'{digest}.png', data)
            data = json.dumps({'schema': 1, 'captures': plan.receipts}, indent=2, sort_keys=True).encode() + b'\n'
            if len(data) > RECEIPT_LIMIT:
                raise ValueError(f'{plan.runner}: receipt inventory exceeds its bound')
            write_atomically(baselines / f'{plan.runner}.json', data)
        if args.prune:
            freed = sum(path.stat().st_size for path in removable)
            print(f'{len(removable)} unreferenced images ({freed / 1048576:.1f} MiB) '
                  f'{"would be" if args.dry_run else "were"} removed.')
            if not args.dry_run:
                for path in removable:
                    path.unlink()
    except (ValueError, OSError) as error:
        print(f'FAIL: {message(error)}; nothing further was written.', file=sys.stderr)
        return 1
    if not args.dry_run and args.images is None:
        print('Commit and push the image changes in artifacts/visual-store, then run '
              '"python tools/ci/visual_store.py pin".')
    print('Review the result, then run the native workflow on the commit to verify every platform.')
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
