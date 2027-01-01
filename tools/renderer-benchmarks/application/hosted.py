#!/usr/bin/env python3
"""Measure the application on a shared hosted runner and summarize what was seen.

Hosted hardware is shared and unpinned, so these numbers show the size of a cost
on one machine at one time. They are never a regression gate and never evidence
for a performance claim; the controlled campaign in ``ci_campaign.py`` owns
those. The machine is described only by public facts the runner reports.
"""
import argparse
import ctypes
import os
from pathlib import Path
import platform
import subprocess
import sys
import uuid

from benchmark_model import BenchmarkError, load, summarize, write
from collector import ROOT, SCENARIO_METRICS, SCENARIOS, collect, fingerprints

FONTS = (
    'sugarloaf/src/font/resources/CascadiaCode/CascadiaCodeNF.ttf',
    'sugarloaf/src/font/resources/CascadiaCode/CascadiaCodeNFItalic.ttf',
    'rio-fonts/resources/SymbolsNerdFontMono/SymbolsNerdFontMono-Regular.ttf',
)
DEFAULT_SCENARIOS = ('idle', 'minimized', 'input', 'four-pane', 'output')
RUNS = 5
FAILURE_BYTES = 4096


def cpu_name():
    if sys.platform == 'linux':
        with open('/proc/cpuinfo', encoding='utf-8', errors='replace') as stream:
            for line in stream.read(65536).splitlines():
                if line.startswith('model name'):
                    return line.partition(':')[2].strip()[:160]
    return (platform.processor() or platform.machine())[:160]


def display_size():
    if os.name == 'nt':
        api = ctypes.WinDLL('user32', use_last_error=True)
        return api.GetSystemMetrics(0), api.GetSystemMetrics(1)
    result = subprocess.run(['xdotool', 'getdisplaygeometry'], stdin=subprocess.DEVNULL,
                            capture_output=True, text=True, timeout=10, check=True)
    width, height = result.stdout.split()
    return int(width), int(height)


def toolchain():
    result = subprocess.run(['rustc', '--version'], stdin=subprocess.DEVNULL,
                            capture_output=True, text=True, timeout=60, check=True)
    return result.stdout.strip()[:160]


def hosted_profile(fonts, *, display, compiler, cpu):
    system = {'win32': 'windows', 'darwin': 'macos'}.get(sys.platform, sys.platform)
    arch = {'AMD64': 'x86_64', 'arm64': 'aarch64'}.get(platform.machine(), platform.machine())
    return dict(
        runner_class='shared-hosted-runner', os=system, os_version=platform.release(),
        arch=arch, cpu=cpu, logical_cpus=os.cpu_count(), gpu='hosted-virtual-adapter',
        gpu_driver='unreported', power_mode='hosted-default', display_width=display[0],
        display_height=display[1], scale_milli=1000, refresh_millihertz=60000,
        compositor='hosted-desktop' if system == 'windows' else 'x11-virtual-framebuffer',
        renderer='default', toolchain=compiler, build_profile='release',
        features=['application-benchmarks'], **fingerprints(fonts))


def readable(unit, value):
    if unit == 'ns':
        return f'{value / 1_000_000:.2f} ms'
    if unit == 'bytes':
        return f'{value / (1024 * 1024):.1f} MiB'
    if unit == 'lines/s':
        return f'{value / 1000:.0f}k lines/s'
    if unit == 'frames':
        return f'{value:.0f} frames'
    return f'{value:.2f} % of one core'


def table(profile, metrics, scenarios):
    lines = [f"### Application measurements: {profile['os']}", '',
             f"Shared hosted runner, {profile['logical_cpus']} logical CPUs, {profile['cpu']}. "
             'One machine at one time: sizes, not a regression gate.', '',
             '| Metric | p50 | p95 | Samples |', '| --- | --- | --- | --- |']
    for scenario in scenarios:
        for name in SCENARIO_METRICS[scenario]:
            metric = metrics[name]
            if metric['status'] != 'measured':
                lines.append(f"| `{name}` | {metric['reason']} | | |")
                continue
            lines.append(f"| `{name}` | {readable(metric['unit'], metric['p50'])} | "
                         f"{readable(metric['unit'], metric['p95'])} | {metric['samples']} |")
    return '\n'.join(lines) + '\n'


def failures(work):
    """The bounded reason each failed run recorded, for the job log."""
    for path in sorted(work.glob('*/failure.json')):
        yield f"{path.parent.name}: {path.read_bytes()[:FAILURE_BYTES].decode('utf-8', 'replace')}"


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', required=True,
                        help='release build with the application-benchmarks feature')
    parser.add_argument('--output', required=True, help='directory for the public evidence')
    parser.add_argument('--scenario', action='append', choices=SCENARIOS)
    parser.add_argument('--summary', help='file to append the Markdown table to')
    args = parser.parse_args(argv)
    scenarios = [name for name in SCENARIOS if name in (args.scenario or DEFAULT_SCENARIOS)]
    output = Path(args.output).absolute()
    output.mkdir(parents=True, exist_ok=True)
    private = ROOT / 'target/performance' / f'hosted-{uuid.uuid4().hex}'
    private.mkdir(parents=True)
    fonts = [str(ROOT / name) for name in FONTS]
    try:
        profile = hosted_profile(fonts, display=display_size(), compiler=toolchain(), cpu=cpu_name())
        write(private / 'profile.json', profile)
        status = collect(argparse.Namespace(
            profile=private / 'profile.json', font_file=fonts, binary=args.binary,
            work_dir=private / 'runs', output=output / 'evidence.json', runs=RUNS,
            scenario=scenarios, desktop=True, diagnostic=False))
        summary = table(profile, summarize(load(output / 'evidence.json')), scenarios)
    except BenchmarkError as error:
        print(f'Hosted measurement failed: {error}', file=sys.stderr)
        return 2
    finally:
        for reason in failures(private / 'runs'):
            print(reason, file=sys.stderr)
    print(summary)
    if args.summary:
        with open(args.summary, 'a', encoding='utf-8', newline='\n') as stream:
            stream.write(summary)
    return status


if __name__ == '__main__':
    raise SystemExit(main())
