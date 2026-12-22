#!/usr/bin/env python3
"""Write the evidence record of a first-alpha rehearsal.

A rehearsal is the release pipeline with a throwaway signing key and no
publication. Its last job runs this tool so that whoever decides whether a
release may go ahead reads one bounded, versioned JSON file instead of a
workflow page: what was built (version, commit, tree), what every job
concluded and how long it took, the reproducibility result, and the size,
digest and component count of every package and SBOM in the rehearsal bundle.

The tool reads only the files it is given, writes only the output it is given,
treats every input as untrusted, and prints no input value in an error.
"""
from __future__ import annotations

import argparse
import datetime as dt
import json
from pathlib import Path
import re
import sys

import first_alpha as alpha

sys.path.insert(0, str(alpha.ROOT / '.github/scripts'))
import build_release_manifest as inventory  # noqa: E402

SCHEMA = 1
KIND = 'automexia-rehearsal-evidence'
MAX_INPUT_BYTES = 4 * 1024 * 1024
MAX_SBOM_BYTES = 64 * 1024 * 1024
MAX_JOBS = 200
MAX_NAME = 200
EXPECTED_PACKAGES = 11
# Every job whose result a go/no-go decision depends on. The evidence job lists them
# in its own `needs`, so a missing entry means the workflow drifted, not that the
# rehearsal failed, and the tool refuses to write a record that omits it.
REQUIRED_NEEDS = frozenset(alpha.REQUIRED_GATES | {
    'build', 'assemble-macos', 'package-windows', 'package-macos', 'package-linux', 'final-gate',
    'publish', 'sign-release-bundle',
})
RESULTS = frozenset({'success', 'failure', 'cancelled', 'skipped'})
REHEARSAL_FILES = frozenset({alpha.REHEARSAL_MARKER, 'rehearsal.minisign.pub'})
SBOM_FORMATS = {
    'automexia-terminal.spdx.json': ('spdx-json', 'packages'),
    'automexia-terminal.cdx.json': ('cyclonedx-json', 'components'),
}


def _read_json(path: Path, maximum: int = MAX_INPUT_BYTES) -> object:
    try:
        return json.loads(alpha._bytes(path, maximum), object_pairs_hook=inventory._reject_duplicate_keys)
    except (ValueError, OSError):
        raise ValueError('an evidence input is not bounded, valid JSON') from None


def _timestamp(value: object) -> dt.datetime | None:
    if not isinstance(value, str) or re.fullmatch(r'\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ', value) is None:
        return None
    try:
        return dt.datetime.strptime(value, '%Y-%m-%dT%H:%M:%SZ')
    except ValueError:
        return None


def job_inventory(response: object) -> list[dict]:
    """Reduce the run's job list to names, conclusions and durations.

    Names are text GitHub derives from the workflow file and its matrix, but the
    list is still bounded and each field is checked, so a malformed answer cannot
    put arbitrary text or an unbounded record into the evidence.
    """
    jobs = response.get('jobs') if isinstance(response, dict) else None
    if not isinstance(jobs, list) or len(jobs) > MAX_JOBS:
        raise ValueError('the run job list is missing or too large')
    records = []
    for job in jobs:
        name = job.get('name') if isinstance(job, dict) else None
        if not isinstance(name, str) or not 0 < len(name) <= MAX_NAME or not name.isprintable():
            raise ValueError('a job in the run list has no usable name')
        conclusion = job.get('conclusion')
        started, finished = _timestamp(job.get('started_at')), _timestamp(job.get('completed_at'))
        seconds = None
        if started is not None and finished is not None and finished >= started:
            seconds = int((finished - started).total_seconds())
        records.append({'name': name,
                        'conclusion': conclusion if conclusion in RESULTS else 'unknown',
                        'duration_seconds': seconds})
    return sorted(records, key=lambda record: record['name'])


def needs_results(needs: object) -> dict[str, str]:
    """The result of every job the evidence job waited for, by job id."""
    if not isinstance(needs, dict):
        raise ValueError('the needs record is not an object')
    results = {}
    for name, entry in needs.items():
        result = entry.get('result') if isinstance(entry, dict) else None
        if not isinstance(name, str) or re.fullmatch(r'[a-z][a-z0-9-]{0,63}', name) is None:
            raise ValueError('the needs record names an invalid job')
        results[name] = result if result in RESULTS else 'unknown'
    if not REQUIRED_NEEDS <= set(results):
        raise ValueError('the evidence job must wait for every gate, package and signing job')
    return dict(sorted(results.items()))


def _component_count(path: Path, key: str) -> int:
    document = _read_json(path, MAX_SBOM_BYTES)
    components = document.get(key) if isinstance(document, dict) else None
    if not isinstance(components, list):
        raise ValueError('an SBOM has no component list')
    return len(components)


def bundle_record(bundle: Path, version: str) -> dict:
    """Describe a rehearsal bundle, refusing anything that is not one.

    The bundle must carry the rehearsal marker and a rehearsal manifest, so the
    evidence can never describe a release bundle by mistake, and it must hold the
    full package set so a partial build cannot read as a pass.
    """
    if bundle.is_symlink() or not bundle.is_dir():
        raise ValueError('the bundle must be a real directory')
    paths = sorted(bundle.iterdir(), key=lambda path: path.name)
    if len(paths) > inventory.MAX_ARTIFACTS:
        raise ValueError('the bundle holds more files than a rehearsal produces')
    names = {path.name for path in paths}
    if not REHEARSAL_FILES <= names:
        raise ValueError('the bundle is missing its rehearsal marker or throwaway key')
    manifest = _read_json(bundle / 'release-manifest.json', inventory.MAX_MANIFEST_BYTES)
    if not isinstance(manifest, dict):
        raise ValueError('the bundle manifest is not an object')
    alpha.verify_disclosure(manifest, 'rehearsal')
    if manifest.get('version') != version:
        raise ValueError('the bundle was built for another version')
    packages, sboms, total = [], [], 0
    for path in paths:
        if path.name.endswith(inventory.PACKAGE_SUFFIXES):
            sha, size = inventory.digest(path)
            total += size
            packages.append({'file': path.name, 'size': size, 'sha256': sha})
        elif path.name in SBOM_FORMATS:
            fmt, key = SBOM_FORMATS[path.name]
            sha, size = inventory.digest(path)
            total += size
            sboms.append({'file': path.name, 'format': fmt, 'size': size, 'sha256': sha,
                          'components': _component_count(path, key)})
    if len(packages) != EXPECTED_PACKAGES or len(sboms) != len(SBOM_FORMATS):
        raise ValueError('the bundle does not hold all eleven packages and both SBOMs')
    if total > inventory.MAX_TOTAL_BYTES:
        raise ValueError('the bundle exceeds its total size limit')
    return {'artifact': alpha.bundle_name('rehearsal', version), 'channel': manifest['channel'],
            'packages': packages, 'sboms': sboms, 'total_bytes': total}


def build_evidence(*, version: str, commit: str, tree: str, run_id: int, run_attempt: int,
                   needs: object, jobs: object | None, bundle: Path | None,
                   jobs_unavailable: str = '') -> dict:
    """Assemble the evidence record. `outcome` is passed only if every job succeeded."""
    if re.fullmatch(r'[0-9a-f]{40}', commit) is None or re.fullmatch(r'[0-9a-f]{40}', tree) is None:
        raise ValueError('the commit and tree must be full hashes')
    if not isinstance(run_id, int) or not isinstance(run_attempt, int) or run_id < 1 or run_attempt < 1:
        raise ValueError('the run identity is invalid')
    alpha.validate_identity(version, alpha.release_tag(version), commit)
    results = needs_results(needs)
    passed = all(results[name] == 'success' for name in REQUIRED_NEEDS)
    record = {
        'schema': SCHEMA, 'kind': KIND, 'channel': 'rehearsal', 'mode': 'rehearsal',
        'version': version, 'commit': commit, 'tree': tree,
        'run': {'id': run_id, 'attempt': run_attempt, 'workflow': 'first-alpha.yml'},
        'outcome': 'passed' if passed else 'failed',
        'needs': results,
        'reproducibility': {'linux': results['reproducibility-linux'],
                            'desktop': results['reproducibility-desktop']},
    }
    if jobs is None:
        record['jobs'] = None
        record['jobs_unavailable'] = jobs_unavailable or 'not provided'
    else:
        record['jobs'] = job_inventory(jobs)
    if not passed:
        record['bundle'] = None  # a failed rehearsal records what failed, never a partial bundle
    elif bundle is None:
        raise ValueError('a passing rehearsal must come with its bundle')
    else:
        record['bundle'] = bundle_record(bundle, version)
    return record


def validate_evidence(record: object) -> None:
    """The reader's check: an evidence record is a rehearsal's, well formed, and complete when it passed."""
    if not isinstance(record, dict) or record.get('schema') != SCHEMA or record.get('kind') != KIND:
        raise ValueError('not a rehearsal evidence record of a supported schema')
    if record.get('channel') != 'rehearsal' or record.get('mode') != 'rehearsal':
        raise ValueError('evidence describes a release, not a rehearsal')
    if record.get('outcome') not in ('passed', 'failed'):
        raise ValueError('evidence has no outcome')
    needs = record.get('needs')
    if not isinstance(needs, dict) or not REQUIRED_NEEDS <= set(needs):
        raise ValueError('evidence omits a gate')
    all_passed = all(needs[name] == 'success' for name in REQUIRED_NEEDS)
    if (record['outcome'] == 'passed') != all_passed:
        raise ValueError('evidence outcome disagrees with its job results')
    if record['outcome'] == 'passed':
        bundle = record.get('bundle')
        if (not isinstance(bundle, dict) or bundle.get('channel') != 'rehearsal'
                or len(bundle.get('packages', ())) != EXPECTED_PACKAGES
                or len(bundle.get('sboms', ())) != len(SBOM_FORMATS)):
            raise ValueError('a passing rehearsal needs all eleven packages and both SBOMs')
    if re.fullmatch(r'[0-9a-f]{40}', str(record.get('commit'))) is None:
        raise ValueError('evidence has no commit')


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--version', required=True)
    parser.add_argument('--commit', required=True)
    parser.add_argument('--tree', required=True)
    parser.add_argument('--run-id', type=int, required=True)
    parser.add_argument('--run-attempt', type=int, required=True)
    parser.add_argument('--needs', type=Path, required=True, help='JSON of the needs context')
    parser.add_argument('--jobs', type=Path, help='JSON of the run job list; omit when unreadable')
    parser.add_argument('--jobs-unavailable', default='', help='fixed reason the job list is absent')
    parser.add_argument('--bundle', type=Path, help='the downloaded rehearsal bundle; absent when it failed')
    parser.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    try:
        jobs = _read_json(args.jobs) if args.jobs is not None and args.jobs.exists() else None
        record = build_evidence(
            version=args.version, commit=args.commit, tree=args.tree, run_id=args.run_id,
            run_attempt=args.run_attempt, needs=_read_json(args.needs), jobs=jobs,
            bundle=args.bundle if args.bundle is not None and args.bundle.exists() else None,
            jobs_unavailable=args.jobs_unavailable if re.fullmatch(r'[A-Za-z0-9 ._:-]{0,80}', args.jobs_unavailable) else '')
        validate_evidence(record)
    except (ValueError, OSError, KeyError, TypeError) as error:
        parser.exit(1, f'rehearsal_evidence: {error}\n')
    args.output.write_text(json.dumps(record, indent=2, sort_keys=True) + '\n', encoding='utf-8')


if __name__ == '__main__':
    main()
