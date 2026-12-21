#!/usr/bin/env python3
"""Tests for the rehearsal evidence record: what it states, and what it refuses to state."""
from __future__ import annotations

import copy
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import first_alpha as alpha
import rehearsal_evidence as evidence

ROOT = Path(__file__).resolve().parents[2]
COMMIT, TREE = 'a' * 40, 'b' * 40
PACKAGES = ('x86_64-pc-windows-msvc.msi', 'x86_64-pc-windows-msvc.zip', 'aarch64-pc-windows-msvc.msi',
            'aarch64-pc-windows-msvc.zip', 'x86_64-unknown-linux-gnu.deb', 'x86_64-unknown-linux-gnu.rpm',
            'x86_64-unknown-linux-gnu.tar.gz', 'aarch64-unknown-linux-gnu.deb', 'aarch64-unknown-linux-gnu.rpm',
            'aarch64-unknown-linux-gnu.tgz', 'universal.dmg')


def passing_needs() -> dict:
    return {name: {'result': 'success', 'outputs': {}} for name in sorted(evidence.REQUIRED_NEEDS)}


def jobs_response() -> dict:
    return {'total_count': 3, 'jobs': [
        {'name': 'Sign release checksum manifest', 'conclusion': 'success',
         'started_at': '2026-12-21T10:00:00Z', 'completed_at': '2026-12-21T10:04:30Z'},
        {'name': 'Authorize exact first-alpha source and branding', 'conclusion': 'success',
         'started_at': '2026-12-21T09:00:00Z', 'completed_at': '2026-12-21T09:01:05Z'},
        {'name': 'Build native release binaries (x)', 'conclusion': 'success',
         'started_at': '2026-12-21T09:02:00Z', 'completed_at': None},
    ]}


class EvidenceTests(unittest.TestCase):
    def setUp(self):
        self.version, self.tag = alpha.current_alpha()
        self._directory = tempfile.TemporaryDirectory()
        self.addCleanup(self._directory.cleanup)
        self.root = Path(self._directory.name)
        self.bundle = self.root / 'bundle'
        self.bundle.mkdir()
        for index, name in enumerate(PACKAGES):
            (self.bundle / f'automexia-terminal-{self.version}-{name}').write_bytes(bytes([index]) * (index + 1))
        (self.bundle / 'automexia-terminal.spdx.json').write_text(json.dumps({'packages': [{}, {}, {}]}))
        (self.bundle / 'automexia-terminal.cdx.json').write_text(json.dumps({'components': [{}, {}, {}, {}, {}]}))
        self.write_manifest()
        (self.bundle / alpha.REHEARSAL_MARKER).write_text('Rehearsal. Do not distribute.\n')
        (self.bundle / 'rehearsal.minisign.pub').write_text('untrusted comment: throwaway\nRWQ\n')
        (self.bundle / 'SHA256SUMS').write_text('x\n')
        (self.bundle / 'SHA256SUMS.minisig').write_text('x\n')

    def write_manifest(self, **overrides):
        manifest = {'version': self.version, 'tag': self.tag, 'source_commit': COMMIT, 'channel': 'rehearsal',
                    'os_signing': alpha.signing_disclosure(), 'branding': {'stable_approval': False}}
        manifest.update(overrides)
        (self.bundle / 'release-manifest.json').write_text(json.dumps(manifest))

    def build(self, **overrides):
        values = dict(version=self.version, commit=COMMIT, tree=TREE, run_id=7, run_attempt=2,
                      needs=passing_needs(), jobs=jobs_response(), bundle=self.bundle)
        values.update(overrides)
        return evidence.build_evidence(**values)

    def test_a_passing_rehearsal_records_what_was_built_and_how(self):
        record = self.build()
        evidence.validate_evidence(record)
        self.assertEqual((record['schema'], record['kind'], record['channel'], record['mode'], record['outcome']),
                         (1, 'automexia-rehearsal-evidence', 'rehearsal', 'rehearsal', 'passed'))
        self.assertEqual((record['version'], record['commit'], record['tree']), (self.version, COMMIT, TREE))
        self.assertEqual(record['run'], {'id': 7, 'attempt': 2, 'workflow': 'first-alpha.yml'})
        self.assertEqual(record['reproducibility'], {'linux': 'success', 'desktop': 'success'})
        self.assertEqual(record['needs'], {name: 'success' for name in sorted(evidence.REQUIRED_NEEDS)})
        bundle = record['bundle']
        self.assertEqual((bundle['artifact'], bundle['channel']), (f'rehearsal-bundle-{self.version}', 'rehearsal'))
        self.assertEqual(len(bundle['packages']), 11)
        first = next(item for item in bundle['packages'] if item['file'].endswith('x86_64-pc-windows-msvc.msi'))
        self.assertEqual((first['size'], first['sha256']), (1, hashlib.sha256(bytes([0])).hexdigest()))
        self.assertEqual({item['file']: (item['format'], item['components']) for item in bundle['sboms']},
                         {'automexia-terminal.spdx.json': ('spdx-json', 3),
                          'automexia-terminal.cdx.json': ('cyclonedx-json', 5)})
        self.assertEqual(bundle['total_bytes'], sum(range(1, 12)) + sum(item['size'] for item in bundle['sboms']))

    def test_job_inventory_is_sorted_with_durations_and_no_invented_values(self):
        jobs = self.build()['jobs']
        self.assertEqual([job['name'] for job in jobs],
                         ['Authorize exact first-alpha source and branding', 'Build native release binaries (x)',
                          'Sign release checksum manifest'])
        self.assertEqual([job['duration_seconds'] for job in jobs], [65, None, 270])
        odd = {'jobs': [{'name': 'a', 'conclusion': 'weird', 'started_at': '2026-12-21T10:00:00Z',
                         'completed_at': '2026-12-21T09:00:00Z'},
                        {'name': 'b', 'conclusion': 'skipped', 'started_at': '2026-12-21 10:00:00',
                         'completed_at': 'tomorrow'}]}
        self.assertEqual(evidence.job_inventory(odd),
                         [{'name': 'a', 'conclusion': 'unknown', 'duration_seconds': None},
                          {'name': 'b', 'conclusion': 'skipped', 'duration_seconds': None}])

    def test_an_unreadable_job_list_is_recorded_not_guessed(self):
        record = self.build(jobs=None, jobs_unavailable='HTTP 403')
        self.assertEqual((record['jobs'], record['jobs_unavailable']), (None, 'HTTP 403'))
        self.assertEqual(self.build(jobs=None)['jobs_unavailable'], 'not provided')

    def test_every_failed_cancelled_or_skipped_job_makes_the_outcome_failed_with_no_bundle(self):
        for name in sorted(evidence.REQUIRED_NEEDS):
            for result in ('failure', 'cancelled', 'skipped', 'surprising'):
                with self.subTest(job=name, result=result):
                    needs = passing_needs()
                    needs[name]['result'] = result
                    record = self.build(needs=needs)
                    evidence.validate_evidence(record)
                    self.assertEqual((record['outcome'], record['bundle']), ('failed', None))
                    self.assertNotEqual(record['needs'][name], 'success')

    def test_a_failed_rehearsal_never_reads_a_partial_bundle(self):
        needs = passing_needs()
        needs['publish']['result'] = 'failure'
        for path in list(self.bundle.glob('*.msi')):
            path.unlink()
        self.assertIsNone(self.build(needs=needs, bundle=self.bundle)['bundle'])
        self.assertIsNone(self.build(needs=needs, bundle=None)['bundle'])

    def test_the_evidence_job_must_wait_for_every_gate(self):
        for name in sorted(evidence.REQUIRED_NEEDS):
            with self.subTest(missing=name), self.assertRaises(ValueError):
                needs = passing_needs()
                del needs[name]
                self.build(needs=needs)
        for needs in (None, [], 'x', {'preflight': 'success'}, {**passing_needs(), 'Bad Name': {'result': 'success'}},
                      {**passing_needs(), 'x' * 80: {'result': 'success'}}):
            with self.subTest(needs=str(needs)[:30]), self.assertRaises(ValueError):
                self.build(needs=needs)

    def test_a_passing_rehearsal_needs_a_complete_rehearsal_bundle(self):
        with self.assertRaises(ValueError):
            self.build(bundle=None)
        marker, key = self.bundle / alpha.REHEARSAL_MARKER, self.bundle / 'rehearsal.minisign.pub'
        for label, mutate in (
            ('no marker', lambda: marker.unlink()),
            ('no throwaway key', lambda: key.unlink()),
            ('a release manifest', lambda: self.write_manifest(channel='first-alpha')),
            ('a stable channel', lambda: self.write_manifest(channel='stable')),
            ('no channel', lambda: (self.bundle / 'release-manifest.json').write_text(json.dumps({'version': 1}))),
            ('another version', lambda: self.write_manifest(version='0.0.1-alpha', tag='v0.0.1_alpha')),
            ('forged signing disclosure', lambda: self.write_manifest(os_signing={'windows': 'trusted'})),
            ('a tenth package', lambda: next(self.bundle.glob('*.dmg')).unlink()),
            ('a twelfth package', lambda: (self.bundle / 'extra.msi').write_bytes(b'x')),
            ('no SPDX SBOM', lambda: (self.bundle / 'automexia-terminal.spdx.json').unlink()),
            ('no CycloneDX SBOM', lambda: (self.bundle / 'automexia-terminal.cdx.json').unlink()),
            ('an SBOM without components', lambda: (self.bundle / 'automexia-terminal.cdx.json').write_text('{}')),
            ('an SBOM that is not JSON', lambda: (self.bundle / 'automexia-terminal.spdx.json').write_text('{')),
            ('a manifest with duplicate keys', lambda: (self.bundle / 'release-manifest.json').write_text(
                '{"channel": "rehearsal", "channel": "first-alpha"}')),
            ('too many files', lambda: [(self.bundle / f'f{i}.txt').write_text('x') for i in range(40)]),
        ):
            with self.subTest(bundle=label):
                self._directory.cleanup()
                self.setUp()
                marker, key = self.bundle / alpha.REHEARSAL_MARKER, self.bundle / 'rehearsal.minisign.pub'
                mutate()
                with self.assertRaises(ValueError):
                    self.build()

    def test_a_bundle_that_is_a_link_or_a_file_is_refused(self):
        link = self.root / 'link'
        os.symlink(self.bundle, link)
        for candidate in (link, self.bundle / 'SHA256SUMS', self.root / 'missing'):
            with self.subTest(candidate=candidate.name), self.assertRaises(ValueError):
                self.build(bundle=candidate)

    def test_identity_and_run_values_are_validated(self):
        for field, value in (('commit', 'A' * 40), ('commit', 'a' * 39), ('commit', ''), ('tree', 'x' * 40),
                             ('tree', 'b' * 41), ('run_id', 0), ('run_id', '7'), ('run_attempt', 0),
                             ('run_attempt', -1), ('version', '9.9.9-alpha'), ('version', '')):
            with self.subTest(field=field, value=value), self.assertRaises(ValueError):
                self.build(**{field: value})

    def test_a_malformed_job_list_is_refused_without_echoing_it(self):
        hostile = '::error::forged\n'
        for jobs in ({'jobs': 'x'}, {}, [], {'jobs': [{'name': hostile}]}, {'jobs': [{'name': ''}]},
                     {'jobs': [{'name': 'x' * 201}]}, {'jobs': [None]}, {'jobs': [{}] * 201}):
            with self.subTest(jobs=str(jobs)[:40]):
                with self.assertRaises(ValueError) as caught:
                    self.build(jobs=jobs)
                self.assertNotIn('::error', str(caught.exception))

    def test_the_reader_rejects_a_record_that_is_not_a_rehearsal_or_disagrees_with_itself(self):
        record = self.build()
        evidence.validate_evidence(record)

        def edit(mutate):
            copy_ = copy.deepcopy(record)
            mutate(copy_)
            return copy_

        for label, bad in (
            ('another schema', edit(lambda r: r.update(schema=2))),
            ('another kind', edit(lambda r: r.update(kind='release-evidence'))),
            ('a release channel', edit(lambda r: r.update(channel='first-alpha'))),
            ('a release mode', edit(lambda r: r.update(mode='release'))),
            ('no outcome', edit(lambda r: r.pop('outcome'))),
            ('passed with a failed gate', edit(lambda r: r['needs'].update(publish='failure'))),
            ('failed with every gate green', edit(lambda r: r.update(outcome='failed'))),
            ('a missing gate', edit(lambda r: r['needs'].pop('reproducibility-linux'))),
            ('passed without a bundle', edit(lambda r: r.update(bundle=None))),
            ('a short package list', edit(lambda r: r['bundle']['packages'].pop())),
            ('a release bundle', edit(lambda r: r['bundle'].update(channel='first-alpha'))),
            ('no SBOM', edit(lambda r: r['bundle']['sboms'].clear())),
            ('a bad commit', edit(lambda r: r.update(commit='main'))),
            ('not an object', None), ('a list', []),
        ):
            with self.subTest(case=label), self.assertRaises(ValueError):
                evidence.validate_evidence(bad)


class WorkflowAgreementTests(unittest.TestCase):
    def test_the_tool_expects_exactly_the_jobs_the_workflow_waits_for(self):
        import yaml
        workflow = yaml.safe_load((ROOT / '.github/workflows/first-alpha.yml').read_text(encoding='utf-8'))
        waits = set(workflow['jobs']['rehearsal-evidence']['needs'])
        self.assertEqual(waits, set(evidence.REQUIRED_NEEDS))
        self.assertEqual(waits, set(workflow['jobs']) - {'rehearsal-evidence'})

    def test_the_artifact_and_job_names_come_from_one_definition(self):
        import yaml
        workflow = yaml.safe_load((ROOT / '.github/workflows/first-alpha.yml').read_text(encoding='utf-8'))
        self.assertEqual(workflow['jobs']['rehearsal-evidence']['name'], alpha.REHEARSAL_EVIDENCE_JOB)
        self.assertEqual(evidence.REHEARSAL_FILES, {alpha.REHEARSAL_MARKER, 'rehearsal.minisign.pub'})


class CommandLineTests(unittest.TestCase):
    def setUp(self):
        self._directory = tempfile.TemporaryDirectory()
        self.addCleanup(self._directory.cleanup)
        self.root = Path(self._directory.name)
        self.version = alpha.current_alpha()[0]

    def run_tool(self, *extra, needs=None, jobs=None):
        (self.root / 'needs.json').write_text(json.dumps(needs if needs is not None else passing_needs()))
        arguments = [sys.executable, str(ROOT / 'tools/ci/rehearsal_evidence.py'), '--version', self.version,
                     '--commit', COMMIT, '--tree', TREE, '--run-id', '7', '--run-attempt', '1',
                     '--needs', str(self.root / 'needs.json'), '--output', str(self.root / 'out.json'), *extra]
        if jobs is not None:
            (self.root / 'jobs.json').write_text(json.dumps(jobs))
            arguments += ['--jobs', str(self.root / 'jobs.json')]
        return subprocess.run(arguments, capture_output=True, text=True, timeout=60)

    def test_a_failed_rehearsal_is_recorded_without_a_bundle_and_exits_zero(self):
        needs = passing_needs()
        needs['final-gate' if 'final-gate' in needs else 'release-quality']['result'] = 'failure'
        result = self.run_tool(needs=needs, jobs=jobs_response())
        self.assertEqual((result.returncode, result.stderr), (0, ''))
        record = json.loads((self.root / 'out.json').read_text())
        evidence.validate_evidence(record)
        self.assertEqual((record['outcome'], record['bundle']), ('failed', None))
        self.assertEqual(len(record['jobs']), 3)

    def test_a_missing_job_list_is_recorded_as_unavailable(self):
        needs = passing_needs()
        needs['publish']['result'] = 'failure'
        result = self.run_tool('--jobs-unavailable', 'HTTP 403', needs=needs)
        self.assertEqual(result.returncode, 0, result.stderr)
        record = json.loads((self.root / 'out.json').read_text())
        self.assertEqual((record['jobs'], record['jobs_unavailable']), (None, 'HTTP 403'))
        result = self.run_tool('--jobs-unavailable', '::error::forged\n', needs=needs)
        self.assertEqual(json.loads((self.root / 'out.json').read_text())['jobs_unavailable'], 'not provided')

    def test_a_passing_rehearsal_without_its_bundle_fails_and_writes_nothing(self):
        result = self.run_tool(jobs=jobs_response())
        self.assertEqual(result.returncode, 1)
        self.assertTrue(result.stderr.startswith('rehearsal_evidence: '))
        self.assertFalse((self.root / 'out.json').exists())

    def test_bad_inputs_fail_without_echoing_them(self):
        (self.root / 'needs.json').write_text('{"a": 1, "a": 2}')
        arguments = [sys.executable, str(ROOT / 'tools/ci/rehearsal_evidence.py'), '--version', self.version,
                     '--commit', COMMIT, '--tree', TREE, '--run-id', '7', '--run-attempt', '1',
                     '--needs', str(self.root / 'needs.json'), '--output', str(self.root / 'out.json')]
        result = subprocess.run(arguments, capture_output=True, text=True, timeout=60)
        self.assertEqual(result.returncode, 1)
        self.assertNotIn('"a"', result.stderr)
        self.assertFalse((self.root / 'out.json').exists())


if __name__ == '__main__':
    unittest.main()
