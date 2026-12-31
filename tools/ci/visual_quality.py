#!/usr/bin/env python3
"""Run controlled renderer captures and the existing strict image oracle.

This does not certify native windows, hardware, IME or assistive technologies.
It never creates/updates a reviewed baseline. Missing baselines remain missing.
"""
from __future__ import annotations

import argparse
from concurrent.futures import FIRST_COMPLETED, ProcessPoolExecutor, wait
from contextlib import contextmanager
from dataclasses import dataclass
import hashlib
import json
import multiprocessing
import os
from pathlib import Path
import platform
import re
import sys
import tempfile
import time
from typing import Callable

try:
    import resource
except ImportError:  # Windows has no rusage; CPU seconds are then simply not reported.
    resource = None

import qa_process
from source_map import SourceTree

ROOT = SourceTree.at(Path(__file__).resolve().parents[2])
POLICY = ROOT / 'tests/assurance/visual-diff-policy-v1.json'
# Ignored checkout of the separate reference-image store (tools/ci/visual_store.py).
STORE = ROOT / 'artifacts/visual-store'
# One capture campaign is 130 scenes per built-in theme plus 23 shared ones, so a
# new theme needs headroom here. Each scene adds about 1.7 KB to a runner's
# reference receipt, which stays under its 2 MiB read limit up to this many
# captures (checked against the committed receipts by test_visual_quality).
MAX_CASES = 1200
# Ceilings that retire a hung capture test or campaign; they assert nothing about
# quality. The slowest hosted runner (macOS Intel) usually needs 74 s for its
# longest test and 22 minutes in all, and one instance ran 1.6 times slower,
# past a two-minute test ceiling. These keep about twice the usual longest run
# inside the 150-minute job limit.
CASE_SECONDS = 240
CAMPAIGN_SECONDS = 2700
# Upper bound for --jobs. Each concurrent worker owns one capture or comparison
# process at a time, so this also bounds the raster processes alive at once.
MAX_JOBS = 8
MAX_JSON = 65536
MAX_IMAGE = 64 * 1024 * 1024
MAX_OUTPUT = 1024 * 1024
MAX_SOURCE_DIFF = 128 * 1024 * 1024
TOKEN = re.compile(r'[A-Za-z0-9._+-]{1,96}\Z')
MUTATIONS = {'baseline-one-pixel', 'missing-glyph', 'clipped-glyph', 'wrong-foreground', 'cell-shift',
             'cursor-one-pixel', 'cursor-hidden', 'cursor-low-contrast', 'cell-padding', 'line-height',
             'underline-one-pixel', 'ansi-red-one-channel', 'background-gap', 'selection-shift', 'box-seam', 'powerline-shift'}


class CommandFailure(RuntimeError):
    def __init__(self, argv: list[str], timed_out: bool, process_error: bool, output: bytes = b''):
        super().__init__('visual command did not complete under process ownership')
        self.command_kind = ('git-' + argv[1] if argv and argv[0] == 'git' and len(argv) > 1
                             and argv[1] in ('diff', 'ls-files', 'rev-parse', 'status') else 'visual-tool')
        self.reason = 'deadline' if timed_out else ('process-owner' if process_error else 'missing-exit-status')
        self.output = output[:MAX_OUTPUT]

    def __reduce__(self):
        # Pool workers report this failure across a process boundary. Rebuild it
        # from the allowlisted facts only; the argv never leaves the worker.
        return (_command_failure, (self.command_kind, self.reason, self.output))


def _command_failure(kind: str, reason: str, output: bytes) -> CommandFailure:
    error = CommandFailure([], reason == 'deadline', reason == 'process-owner', output)
    error.command_kind, error.reason = kind, reason
    return error


def read(path: Path, limit: int) -> bytes:
    if path.is_symlink() or not path.is_file() or path.stat().st_size > limit:
        raise ValueError('visual evidence is not a bounded regular file')
    with path.open('rb') as stream:
        data = stream.read(limit + 1)
    if len(data) > limit:
        raise ValueError('visual evidence grew beyond its bound')
    return data


def file_digest(path: Path, limit: int) -> str:
    """Hash large binaries in bounded chunks, never a whole-binary allocation."""
    if path.is_symlink() or not path.is_file() or path.stat().st_size > limit:
        raise ValueError('digest input is not a bounded regular file')
    digest = hashlib.sha256()
    total = 0
    with path.open('rb') as stream:
        while chunk := stream.read(65536):
            total += len(chunk)
            if total > limit:
                raise ValueError('digest input grew beyond its bound')
            digest.update(chunk)
    return digest.hexdigest()


def atomic_json(path: Path, value: object) -> None:
    data = json.dumps(value, indent=2, sort_keys=True).encode() + b'\n'
    if len(data) > 2 * MAX_OUTPUT:
        raise ValueError('visual report exceeds its bound')
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as stream:
        temporary = Path(stream.name)
        stream.write(data)
        stream.flush()
    try:
        temporary.replace(path)
    finally:
        temporary.unlink(missing_ok=True)


def command(argv: list[str], timeout: float, environment: dict[str, str] | None = None,
            *, merge_stderr: bool = True) -> tuple[int, bytes]:
    output = bytearray()
    overflow = False
    def consume(chunk: bytes) -> None:
        nonlocal overflow
        overflow |= len(output) + len(chunk) > MAX_OUTPUT
        output.extend(chunk[:max(0, MAX_OUTPUT - len(output))])
    result = qa_process.run(argv, cwd=ROOT, timeout_seconds=timeout, consume=consume,
                            environment=environment, merge_stderr=merge_stderr)
    if result.timed_out or result.error or result.return_code is None:
        raise CommandFailure(argv, result.timed_out, bool(result.error), bytes(output))
    if overflow:
        raise ValueError('visual command exceeded its output bound')
    return result.return_code, bytes(output)


def run_owned(argv: list[str], timeout: float, environment: dict[str, str] | None) -> tuple[int, bytes]:
    """Pool entry point: one owned command, run by the worker process itself.

    The process owner in `qa_process` serves one command at a time per Python
    process, so concurrency comes from workers that each own their own commands.
    """
    return command(argv, timeout, environment)


def children_cpu_seconds() -> float | None:
    """CPU seconds of every finished child (and its finished descendants) of this process."""
    if resource is None:
        return None
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    return usage.ru_utime + usage.ru_stime


def cpu_steal_seconds() -> float | None:
    """Seconds the hypervisor took from this machine's CPUs, where Linux reports it."""
    try:
        with open('/proc/stat', 'rb') as stream:
            return int(stream.readline().split()[8]) / os.sysconf('SC_CLK_TCK')
    except (OSError, ValueError, IndexError, AttributeError):
        return None


def measured(function: Callable, *arguments) -> tuple[object, float, float | None]:
    """Pool entry point: run one call and report its wall seconds and its children's CPU seconds."""
    began = time.perf_counter()
    before = children_cpu_seconds()
    result = function(*arguments)
    after = children_cpu_seconds()
    return result, time.perf_counter() - began, None if before is None or after is None else after - before


def run_bounded(jobs: int, count: int, prepare: Callable[[int], tuple[Callable, tuple]],
                collect: Callable[[int, object], None],
                failed: Callable[[int, BaseException], None] | None = None,
                started: Callable[[int], None] | None = None,
                tally: dict[str, float] | None = None) -> None:
    """Run `count` calls with at most `jobs` alive at once.

    `prepare(index)` returns `(function, arguments)` right before that call
    starts, so deadlines are measured when work begins. `collect(index, result)`
    runs in the parent for each success and may reject it by raising.
    `failed(index, error)` sees a failure of the call itself. With one job the
    calls run in this process and the first failure stops everything. With more,
    no call starts after a failure, the calls already running finish under their
    own deadlines, and the failure with the lowest index is raised, so the
    reported failure does not depend on which call finished first.
    `started(index)` names the call about to run, and again the call that failed.
    `tally` receives the summed wall seconds of the calls (`busy`) and of their
    children's CPU (`cpu`), so busy / elapsed shows the concurrency reached and
    cpu / busy the cores each call used. The function must be importable by
    name when `jobs > 1`.
    """
    def account(wall: float, cpu: float | None) -> None:
        if tally is not None:
            tally['busy'] = tally.get('busy', 0.0) + wall
            if cpu is not None:
                tally['cpu'] = tally.get('cpu', 0.0) + cpu
    if not 1 <= jobs <= MAX_JOBS:
        raise ValueError('visual job count is outside its bound')
    if jobs == 1 or count <= 1:
        for index in range(count):
            if started:
                started(index)
            function, arguments = prepare(index)
            try:
                result, wall, cpu = measured(function, *arguments)
            except BaseException as error:
                if failed:
                    failed(index, error)
                raise
            account(wall, cpu)
            collect(index, result)
        return
    failures: dict[int, Exception] = {}
    pending: dict = {}
    next_index = 0
    # Spawn gives every platform the same clean workers, with no inherited state
    # from this process's threads or open evidence files.
    with ProcessPoolExecutor(max_workers=min(jobs, count), mp_context=multiprocessing.get_context('spawn')) as pool:
        while True:
            while next_index < count and not failures and len(pending) < jobs:
                index = next_index
                next_index += 1
                if started:
                    started(index)
                try:
                    function, arguments = prepare(index)
                    pending[pool.submit(measured, function, *arguments)] = index
                except Exception as error:
                    failures[index] = error
            if not pending:
                break
            done, _ = wait(pending, return_when=FIRST_COMPLETED)
            for future in done:
                index = pending.pop(future)
                try:
                    result, wall, cpu = future.result()
                except Exception as error:
                    if failed:
                        failed(index, error)
                    failures[index] = error
                    continue
                account(wall, cpu)
                try:
                    collect(index, result)
                except Exception as error:
                    failures[index] = error
    if failures:
        index = min(failures)
        if started:
            started(index)
        raise failures[index]


def capture_tests(binary: Path, environment: dict[str, str], log_path: Path, jobs: int = 1,
                  tally: dict[str, float] | None = None) -> None:
    """Bound individual tests, not 448 raster frames as one opaque process.

    Slow hosted CPUs get the same assertions. A hung case is retired after
    at most four minutes, with a 45-minute ceiling for the whole campaign.
    Partial output survives failure; it is never treated as passing evidence.
    Tests are independent processes writing distinct scenario files, so
    `jobs` of them may run at once. The log lists them in discovery order.
    """
    code, listing = command([str(binary), 'visual_quality', '--list', '--format=terse'], 30, environment)
    names = listing.decode('ascii').splitlines()
    pattern = re.compile(r'(?:[A-Za-z0-9_]+::)*[A-Za-z0-9_]*visual_quality[A-Za-z0-9_]*: test\Z')
    if code or not 1 <= len(names) <= 64 or len(set(names)) != len(names) or any(not pattern.fullmatch(n) for n in names):
        raise ValueError('visual test inventory is empty, duplicated or malformed')
    deadline = time.monotonic() + CAMPAIGN_SECONDS
    sections: dict[int, bytes] = {}
    outputs: dict[int, bytes] = {}
    def test_name(index: int) -> str:
        return names[index].removesuffix(': test')
    def write_log() -> bool:
        log = bytearray()
        for index in sorted(sections):
            log.extend(sections[index] + outputs.get(index, b''))
        log_path.write_bytes(log[:MAX_OUTPUT])
        return len(log) > MAX_OUTPUT
    def prepare(index: int):
        argv = [str(binary), test_name(index), '--exact', '--test-threads=1']
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise CommandFailure(argv, True, False)
        sections[index] = f'\n== {test_name(index)} ==\n'.encode('ascii')
        return run_owned, (argv, min(CASE_SECONDS, remaining), environment)
    def failed(index: int, error: BaseException) -> None:
        if isinstance(error, CommandFailure):
            outputs[index] = error.output
    def collect(index: int, result: object) -> None:
        code, output = result
        outputs[index] = output
        if write_log():
            raise ValueError('visual campaign exceeded its output bound')
        if code or not re.search(rb'test result: ok\. 1 passed; 0 failed; 0 ignored;', output):
            raise ValueError('controlled renderer test failed, was ignored or did not execute exactly once')
    try:
        run_bounded(jobs, len(names), prepare, collect, failed, tally=tally)
    finally:
        write_log()


def hash_source_diff(digest) -> None:
    """Stream fixture-heavy patches without retaining source or image bytes."""
    # Conversion warnings are diagnostics, not source bytes. Their presence can
    # vary after an index refresh even when the actual patch is unchanged.
    argv = ['git', 'diff', '--no-ext-diff', '--binary', 'HEAD', '--']
    total = 0
    def consume(chunk: bytes) -> None:
        nonlocal total
        total += len(chunk)
        if total <= MAX_SOURCE_DIFF:
            digest.update(chunk)
    result = qa_process.run(argv, cwd=ROOT, timeout_seconds=30, consume=consume, merge_stderr=False)
    if result.timed_out or result.error or result.return_code is None:
        raise CommandFailure(argv, result.timed_out, bool(result.error))
    if result.return_code or total > MAX_SOURCE_DIFF:
        raise ValueError('source diff unavailable')


def source_fingerprint(commit: str) -> str:
    """Bind local edits without putting source text or filenames in reports."""
    digest = hashlib.sha256(commit.encode('ascii'))
    hash_source_diff(digest)
    code, names = command(['git', 'ls-files', '--others', '--exclude-standard', '-z'], 15, merge_stderr=False)
    entries = sorted(name for name in names.split(b'\0') if name)
    if code or len(entries) > 1024:
        raise ValueError('untracked source inventory unavailable or too large')
    total = 0
    for name in entries:
        path = ROOT / os.fsdecode(name)
        if not path.resolve().is_relative_to(ROOT) or path.is_symlink():
            raise ValueError('source entry escapes the repository')
        total += path.stat().st_size
        if total > 128 * 1024 * 1024:
            raise ValueError('untracked source exceeds its bound')
        digest.update(len(name).to_bytes(8, 'big'))
        digest.update(name)
        digest.update(bytes.fromhex(file_digest(path, 64 * 1024 * 1024)))
    return digest.hexdigest()


def os_release(system: str | None) -> str:
    """Name the OS release, not the host or its Linux kernel build.

    Hosted Linux images change kernels between image updates and cloud hosts.
    That cannot change controlled CPU raster pixels, and font files are bound
    separately by digest, so Linux uses the distribution release instead.
    """
    if system == 'windows':
        return platform.version()
    if system != 'linux':
        return platform.release()
    try:
        release = platform.freedesktop_os_release()
    except OSError:
        # Marked so a kernel can never match a distribution-bound receipt.
        return 'kernel-' + platform.release()
    version = release.get('VERSION_ID')  # Rolling distributions have none.
    return f"{release['ID']}-{version}" if version else release['ID']


def configuration_digest(identity: dict) -> str:
    return hashlib.sha256(json.dumps(identity, sort_keys=True).encode()).hexdigest()


def environment_identity() -> dict[str, str]:
    system = {'Windows': 'windows', 'Linux': 'linux', 'Darwin': 'macos'}.get(platform.system())
    arch = {'AMD64': 'x86_64', 'x86_64': 'x86_64', 'arm64': 'aarch64', 'aarch64': 'aarch64'}.get(platform.machine())
    # OS release only; never machine name, username, path or full platform().
    version = os_release(system).replace(' ', '-')
    if not system or not arch or not TOKEN.fullmatch(version):
        raise ValueError('unsupported or unbounded visual environment identity')
    return {'platform': system, 'os_version': version, 'architecture': arch,
            'display_server': 'controlled', 'gpu': 'software', 'driver': 'cpu-v1',
            'shell': 'fixture', 'shell_version': '1', 'locale': 'fixed-fixture'}


def build_test_binary() -> Path:
    """Cargo identifies its own harness; never guess a hash or reuse a glob hit."""
    pending = bytearray()
    binaries: set[Path] = set()
    def consume(chunk: bytes) -> None:
        pending.extend(chunk)
        while b'\n' in pending:
            line, _, rest = pending.partition(b'\n')
            pending[:] = rest
            if len(line) > MAX_OUTPUT:
                raise ValueError('Cargo record exceeded its bound')
            if not line.startswith(b'{'):
                continue
            record = json.loads(line)
            if (record.get('reason') == 'compiler-artifact' and record.get('target', {}).get('name') == 'automexia'
                    and record.get('profile', {}).get('test') and record.get('executable')):
                binaries.add(Path(record['executable']).resolve())
        if len(pending) > MAX_OUTPUT:
            raise ValueError('unterminated Cargo record exceeded its bound')
    result = qa_process.run(['cargo', 'test', '-p', 'automexia-terminal', '--bin', 'automexia',
                             '--features', 'visual-test-hooks', '--locked', '--no-run', '--message-format=json'],
                            cwd=ROOT, timeout_seconds=3600, consume=consume)
    if result.return_code != 0 or result.error or result.timed_out or len(binaries) != 1:
        raise RuntimeError('visual harness build failed or produced ambiguous artifacts')
    return binaries.pop()


def seal(facts_path: Path, source: str, dirty: bool, environment: dict[str, str]) -> tuple[str, str, Path]:
    facts = json.loads(read(facts_path, MAX_JSON))
    expected = {'schema', 'scenario', 'variant', 'fixture', 'evidence_kind', 'renderer', 'width', 'height',
                'scale_milli', 'font_size_milli', 'theme', 'image_sha256', 'frame_generation', 'font_hashes', 'geometry'}
    if not isinstance(facts, dict) or set(facts) != expected or type(facts['schema']) is not int or facts['schema'] != 1:
        raise ValueError('capture facts schema mismatch')
    scenario, variant = facts['scenario'], facts['variant']
    if (not isinstance(scenario, str) or not TOKEN.fullmatch(scenario) or not isinstance(variant, str)
            or variant not in MUTATIONS | {'correct', 'restored'}):
        raise ValueError('unknown visual scenario or mutation')
    filename = scenario if variant == 'correct' else f'{scenario}--{variant}'
    if facts_path.name != f'{filename}.capture.json':
        raise ValueError('visual scenario filename mismatch')
    if facts['evidence_kind'] != 'controlled-raster' or facts['renderer'] != 'cpu' or facts['fixture'] != 'visual-quality-v1':
        raise ValueError('controlled tests cannot claim native capture')
    image = facts_path.parent / f'{filename}.png'
    if hashlib.sha256(read(image, MAX_IMAGE)).hexdigest() != facts['image_sha256']:
        raise ValueError('capture image is stale or corrupt')
    identity = {key: facts[key] for key in ('scenario', 'fixture', 'evidence_kind', 'renderer', 'width', 'height',
                                         'scale_milli', 'font_size_milli', 'theme', 'font_hashes')}
    identity.update(environment)
    identity['configuration_sha256'] = configuration_digest(identity)
    metadata = {'schema': 1, 'source_commit': source, 'source_dirty': dirty, 'identity': identity,
                'image_sha256': facts['image_sha256'], 'frame_generation': facts['frame_generation'],
                'geometry': facts['geometry']}
    path = facts_path.parent / f'{filename}.json'
    atomic_json(path, metadata)
    return scenario, variant, path


def compare(xtask: Path, expected: Path, actual: Path, destination: Path, *, receipt: bool = False,
            expected_image: Path | None = None) -> dict:
    if destination.with_suffix('.png').exists() or destination.with_suffix('.json').exists():
        raise ValueError('comparison outputs must be fresh; stale evidence cannot pass')
    argv = ([str(xtask), 'visual-diff', '--compare-receipts', '--expected-metadata', str(expected),
             '--actual-metadata', str(actual), '--actual', str(actual.with_suffix('.png')),
             '--report', str(destination.with_suffix('.json'))] if receipt else
            [str(xtask), 'visual-diff', '--expected', str(expected_image or expected.with_suffix('.png')),
                       '--actual', str(actual.with_suffix('.png')), '--config', str(POLICY),
                       '--expected-metadata', str(expected), '--actual-metadata', str(actual),
                       '--diff', str(destination.with_suffix('.png')), '--report', str(destination.with_suffix('.json'))])
    code, _ = command(argv, 60)
    report_path = destination.with_suffix('.json')
    if not report_path.is_file():
        raise ValueError('visual comparison did not produce a compatible evidence report')
    report = json.loads(read(report_path, MAX_JSON))
    if report.get('schema') != (3 if receipt else 2) or report.get('status') not in ('passed', 'failed') or (code == 0) != (report['status'] == 'passed'):
        raise ValueError('visual command and report disagree')
    if not report.get('binding', {}).get('identity_verified'):
        raise ValueError('unbound visual evidence')
    return report


@dataclass(frozen=True)
class CaseContext:
    """What every per-capture check shares; small and picklable for pool workers."""
    xtask: Path
    captures: Path
    diffs: Path
    receipt_dir: Path
    expected_images: Path
    baseline: Path | None
    baseline_receipts: bool
    baseline_images: Path | None

    @property
    def has_baseline(self) -> bool:
        return bool(self.baseline or self.baseline_receipts)


def check_case(context: CaseContext, name: str, variant: str, actual: Path, receipt: dict | None) -> tuple[dict | None, bool]:
    """Validate one sealed capture; return its summary entry and whether the baseline rejected it."""
    if variant != 'correct':
        expected = context.captures / f'{name}.json'
        report = compare(context.xtask, expected, actual, context.diffs / f'{name}--{variant}')
        wanted = 'passed' if variant == 'restored' else 'failed'
        if report['status'] != wanted:
            raise ValueError('mutation was not detected or restoration changed pixels')
        return {'scenario': name, 'variant': variant, 'status': 'verified',
                'changed_pixels': report['changed_pixels']}, False
    expected = context.baseline / actual.name if context.baseline else context.receipt_dir / actual.name
    if receipt is not None:
        atomic_json(expected, receipt)
    if context.has_baseline and expected.is_file():
        image = None
        if context.baseline_images:
            # Keep expected pixels even if incompatible metadata
            # prevents a meaningful pixel-difference statistic.
            image = context.expected_images / (name + '.png')
            image.write_bytes(read_baseline_image(context.baseline_images, receipt))
        report = compare(context.xtask, expected, actual, context.diffs / name,
                         receipt=bool(context.baseline_receipts and not context.baseline_images), expected_image=image)
        return {'scenario': name, 'status': report['status']}, report['status'] != 'passed'
    # Comparison already validates its inputs. Decode separately
    # only when no reviewed baseline is available for this case.
    code, _ = command([str(context.xtask), 'visual-diff', '--validate-metadata', str(actual),
                       '--image', str(actual.with_suffix('.png'))], 60)
    if code:
        raise ValueError('capture rejected by the canonical metadata/image validator')
    if context.has_baseline:
        return {'scenario': name, 'status': 'baseline-missing'}, True
    return None, False


def load_receipts(path: Path, scenarios: set[str]) -> dict:
    """Inventory wrapper only; Rust remains the sole metadata/schema validator."""
    if not path.exists():
        return {}
    def unique(pairs):
        result = {}
        for key, value in pairs:
            if key in result:
                raise ValueError('duplicate baseline receipt field')
            result[key] = value
        return result
    value = json.loads(read(path, 2 * MAX_OUTPUT), object_pairs_hook=unique)
    if (not isinstance(value, dict) or set(value) != {'schema', 'captures'}
            or type(value['schema']) is not int or value['schema'] != 1
            or not isinstance(value['captures'], dict) or set(value['captures']) != scenarios):
        raise ValueError('baseline receipt inventory must match every correct scenario')
    for name, metadata in value['captures'].items():
        if (not TOKEN.fullmatch(name) or not isinstance(metadata, dict)
                or metadata.get('source_dirty') is not False
                or not isinstance(metadata.get('identity'), dict)
                or metadata.get('identity', {}).get('scenario') != name
                or len(json.dumps(metadata).encode()) > MAX_JSON):
            raise ValueError('baseline receipt must identify a clean reviewed capture')
    return value['captures']


def read_baseline_image(directory: Path, metadata: dict) -> bytes:
    digest = metadata.get('image_sha256')
    if (not isinstance(digest, str) or not re.fullmatch('[a-f0-9]{64}', digest)
            or directory.is_symlink() or not directory.is_dir()):
        raise ValueError('invalid reviewed image store or digest')
    image = directory / (digest + '.png')
    # The canonical Rust decoder also validates dimensions and metadata. Check
    # the stored bytes before preserving them as expected-image diagnostics.
    data = read(image, MAX_IMAGE)
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError('reviewed image store contains stale or corrupt bytes')
    return data


def expected_inventory() -> set[tuple[str, str]]:
    """Every (scenario, variant) one complete capture campaign must produce."""
    themes = ('aurora-night', 'solar-dusk', 'forest-operator', 'arctic-glass', 'arctic-day', 'obsidian-mist',
              'catppuccin-mocha', 'catppuccin-latte')
    pages = ('full-settings', 'header', 'footer', 'panes', 'background', 'window-controls', 'fonts', 'timestamps', 'tables',
             'tags', 'output', 'kubernetes', 'customizations', 'terminal-interface', 'theme-gallery', 'color-picker', 'font-picker',
             'tag-page', 'output-severity', 'output-band', 'kubernetes-severity', 'profiles', 'profile-edit',
             'package-root', 'package-page')
    expected = {(f'terminal-{theme}-{scale}', 'correct') for theme in themes for scale in (100, 125, 150, 175, 200)}
    expected |= {(f'settings-{page}-{theme}-{scale}', 'correct') for page in pages for theme in themes for scale in (100, 125, 150, 175, 200)}
    expected |= {('glyph-mutations', variant) for variant in MUTATIONS | {'correct', 'restored'}}
    expected |= {(f'unicode-fallback-{scale}', 'correct') for scale in (100, 125, 150, 175, 200)}
    return expected


def validate_inventory(cases: list[tuple[str, str, Path]]) -> None:
    keys = [(name, variant) for name, variant, _ in cases]
    if len(set(keys)) != len(keys):
        raise ValueError('duplicate captures')
    if set(keys) != expected_inventory():
        raise ValueError('missing or unexpected visual scenarios; zero-test/partial capture is not success')


def jobs_argument(value: str) -> int:
    if not re.fullmatch(r'[1-9][0-9]?', value) or int(value) > MAX_JOBS:
        raise argparse.ArgumentTypeError(f'must be a whole number from 1 to {MAX_JOBS}')
    return int(value)


def timing_line(timings: dict[str, float]) -> str:
    """Stage names are fixed words and values are numbers, so this line is safe to log."""
    return 'Visual stage seconds: ' + ', '.join(f'{name}={seconds}' for name, seconds in timings.items())


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    binary_source = parser.add_mutually_exclusive_group(required=True)
    binary_source.add_argument('--test-binary', type=Path, help='prebuilt harness; caller owns source/build correspondence')
    binary_source.add_argument('--build', action='store_true', help='build and resolve the current source harness using Cargo')
    parser.add_argument('--xtask', required=True, type=Path)
    parser.add_argument('--output', required=True, type=Path)
    baseline_source = parser.add_mutually_exclusive_group()
    baseline_source.add_argument('--baseline', type=Path)
    baseline_source.add_argument('--baseline-receipts', type=Path)
    parser.add_argument('--baseline-images', type=Path, help='reviewed PNGs named by digest; requires --baseline-receipts')
    parser.add_argument('--require-baseline', action='store_true')
    parser.add_argument('--jobs', type=jobs_argument, default=1,
                        help=f'capture tests and comparisons to run at once, 1 to {MAX_JOBS} (default 1)')
    args = parser.parse_args(argv)
    if args.baseline_images and not args.baseline_receipts:
        parser.error('--baseline-images requires --baseline-receipts')
    output = args.output.resolve()
    # Fresh directory prevents a previous test/report from satisfying this run.
    output.mkdir(parents=True, exist_ok=False)
    captures = output / 'captures'
    captures.mkdir()
    diffs = output / 'diffs'
    diffs.mkdir()
    summary: dict = {'schema': 1, 'scope': 'controlled-raster', 'status': 'failed', 'native_certification': 'not-run', 'cases': []}
    summary['jobs'] = args.jobs
    timings: dict[str, float] = {}
    summary['timings'] = timings
    @contextmanager
    def stage(name: str):
        # perf_counter keeps these wall-clock measurements apart from the
        # monotonic campaign deadline. Timings are diagnostics, never evidence.
        began, steal_before = time.perf_counter(), cpu_steal_seconds()
        try:
            yield
        finally:
            timings[name] = round(time.perf_counter() - began, 1)
            steal_after = cpu_steal_seconds()
            if steal_before is not None and steal_after is not None:
                timings[name + '-steal'] = round(steal_after - steal_before, 1)
    def keep_tally(name: str, tally: dict[str, float]) -> None:
        for key in ('busy', 'cpu'):
            if key in tally:
                timings[f'{name}-{key}'] = round(tally[key], 1)
    try:
        summary['stage'] = 'source-identity'
        code, source = command(['git', 'rev-parse', 'HEAD'], 15)
        commit = source.decode('ascii').strip()
        if code or not re.fullmatch('[a-f0-9]{40,64}', commit):
            raise ValueError('source commit unavailable')
        code, dirty = command(['git', 'status', '--porcelain', '--untracked-files=normal'], 15)
        if code:
            raise ValueError('source status unavailable')
        summary.update(source_commit=commit, source_dirty=bool(dirty.strip()))
        fingerprint = source_fingerprint(commit)
        summary['source_fingerprint'] = fingerprint
        summary['stage'] = 'build-harness'
        with stage('build-harness'):
            binary = build_test_binary() if args.build else args.test_binary.resolve()
        summary['build_source'] = 'cargo-current-source' if args.build else 'caller-supplied-binary'
        summary['test_binary_sha256'] = file_digest(binary, 1024 * 1024 * 1024)
        env = dict(os.environ, AUTOMEXIA_VISUAL_CAPTURE_DIR=str(captures))
        summary['stage'] = 'capture'
        capture_tally: dict[str, float] = {}
        try:
            with stage('capture'):
                capture_tests(binary, env, output / 'controlled-tests.log', args.jobs, capture_tally)
        finally:
            keep_tally('capture', capture_tally)
        files = sorted(captures.glob('*.capture.json'))
        if not 1 <= len(files) <= MAX_CASES:
            raise ValueError('visual capture count is outside bounds')
        identity = environment_identity()
        summary['stage'] = 'seal-captures'
        with stage('seal-captures'):
            cases = [seal(path, commit, bool(dirty.strip()), identity) for path in files]
        validate_inventory(cases)
        summary['environment'] = identity
        summary['stage'] = 'load-baseline'
        receipts = (load_receipts(args.baseline_receipts, {name for name, variant, _ in cases if variant == 'correct'})
                    if args.baseline_receipts else {})
        receipt_dir = output / 'expected-receipts'
        if receipts:
            receipt_dir.mkdir()
        expected_images = output / 'expected-images'
        if args.baseline_images:
            expected_images.mkdir()
        baseline_failed = False
        summary['stage'] = 'validate-and-compare'
        context = CaseContext(args.xtask.resolve(), captures, diffs, receipt_dir, expected_images,
                              args.baseline.resolve() if args.baseline else None, bool(args.baseline_receipts),
                              args.baseline_images)
        results: dict[int, tuple[dict | None, bool]] = {}
        def note(index: int) -> None:
            summary['active_scenario'], summary['active_variant'] = cases[index][0], cases[index][1]
        def prepare_case(index: int):
            name, variant, actual = cases[index]
            return check_case, (context, name, variant, actual, receipts.get(name) if variant == 'correct' else None)
        def keep_case(index: int, result: object) -> None:
            results[index] = result
        compare_tally: dict[str, float] = {}
        try:
            with stage('validate-and-compare'):
                run_bounded(args.jobs, len(cases), prepare_case, keep_case, started=note, tally=compare_tally)
        finally:
            keep_tally('validate-and-compare', compare_tally)
        for index in range(len(cases)):
            entry, rejected = results[index]
            if entry is not None:
                summary['cases'].append(entry)
            baseline_failed |= rejected
        summary['captures'] = len(cases)
        summary.pop('active_scenario', None)
        summary.pop('active_variant', None)
        summary['stage'] = 'verify-source-identity'
        code, final_commit = command(['git', 'rev-parse', 'HEAD'], 15)
        final_fingerprint = source_fingerprint(commit)
        summary['final_source_fingerprint'] = final_fingerprint
        if code or final_commit.decode('ascii').strip() != commit or final_fingerprint != fingerprint:
            raise ValueError('source changed during visual capture; evidence must be regenerated')
        has_baseline = bool(args.baseline or args.baseline_receipts)
        summary['baseline'] = 'failed-or-missing' if baseline_failed else ('passed' if has_baseline else 'unavailable')
        summary['status'] = 'passed' if has_baseline and not baseline_failed else 'captured-not-certified'
        if baseline_failed:
            raise ValueError('reviewed platform baseline is missing or changed')
        if args.require_baseline and not has_baseline:
            raise ValueError('reviewed platform baseline is required')
        summary['stage'] = 'complete'
    except (ValueError, OSError, RuntimeError, UnicodeError, json.JSONDecodeError) as error:
        # Do not publish paths, shell output or arbitrary decoder exception text.
        summary['status'] = 'failed'
        summary['error_kind'] = type(error).__name__
        if isinstance(error, CommandFailure):
            summary['command_kind'], summary['failure_reason'] = error.command_kind, error.reason
        atomic_json(output / 'summary.json', summary)
        print('FAIL: visual quality run; inspect bounded local evidence.', file=sys.stderr)
        print(timing_line(timings), file=sys.stderr)
        return 1
    atomic_json(output / 'summary.json', summary)
    print(f"Visual captures: {summary['captures']}; baseline: {summary['baseline']}; native certification: not run")
    print(timing_line(timings))
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
