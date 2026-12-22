"""Evidence-contract regressions; renderer and pixel tests live with their owners."""
import hashlib
import json
import os
import pickle
import re
from pathlib import Path
import stat
import sys
import tempfile
import time
import unittest
from unittest.mock import patch

import visual_quality as visual


# Pool workers import these by name, so they live at module level.
def pool_double(value):
    return value * 2


def pool_fail(message):
    raise ValueError(message)


def pool_wait_then_fail(release, message):
    deadline = time.monotonic() + 20
    while not Path(release).exists():
        if time.monotonic() > deadline:
            raise RuntimeError('the failing call never finished')
        time.sleep(0.02)
    raise ValueError(message)


class VisualQualityTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        # Hosted Windows/macOS temporary directories can have canonical aliases
        # (for example /var -> /private/var). Match the production path owner.
        self.root = Path(self.temporary.name).resolve()

    def fixture(self, **updates):
        image = b'owned-image-fixture'
        (self.root / 'case.png').write_bytes(image)
        value = {'schema': 1, 'scenario': 'case', 'variant': 'correct', 'fixture': 'visual-quality-v1',
                 'evidence_kind': 'controlled-raster', 'renderer': 'cpu', 'width': 80, 'height': 24,
                 'scale_milli': 1000, 'font_size_milli': 16000, 'theme': 'aurora-night',
                 'image_sha256': hashlib.sha256(image).hexdigest(), 'frame_generation': 1,
                 'font_hashes': ['a' * 64], 'geometry': [{'id': 'cell', 'rect_milli': [0, 0, 10000, 24000]}]}
        value.update(updates)
        path = self.root / 'case.capture.json'
        path.write_text(json.dumps(value), encoding='utf8')
        return path

    def test_sealed_metadata_contains_only_allowlisted_capture_and_environment_facts(self):
        path = self.fixture()
        name, variant, sealed = visual.seal(path, 'b' * 40, True, visual.environment_identity())
        metadata = json.loads(sealed.read_bytes())
        self.assertEqual((name, variant), ('case', 'correct'))
        self.assertEqual(metadata['source_commit'], 'b' * 40)
        self.assertTrue(metadata['source_dirty'])
        self.assertEqual(metadata['identity']['evidence_kind'], 'controlled-raster')
        self.assertEqual(len(metadata['identity']['configuration_sha256']), 64)
        self.assertNotIn(str(self.root), sealed.read_text())

    def test_stale_unknown_path_and_native_claims_are_rejected(self):
        for update in ({'schema': 2}, {'schema': True}, {'variant': []}, {'secret': 'not-admitted'}, {'scenario': '../outside'},
                       {'image_sha256': '0' * 64}, {'variant': 'auto-approved'},
                       {'evidence_kind': 'native-window'}, {'renderer': 'wgpu-dx12'}):
            with self.subTest(update=update), self.assertRaises(ValueError):
                visual.seal(self.fixture(**update), 'b' * 40, False, visual.environment_identity())

    def linux_identity(self, kernel, release=None, error=None):
        with patch.object(visual.platform, 'system', return_value='Linux'), \
                patch.object(visual.platform, 'machine', return_value='x86_64'), \
                patch.object(visual.platform, 'release', return_value=kernel), \
                patch.object(visual.platform, 'freedesktop_os_release', return_value=release, side_effect=error):
            return visual.environment_identity()

    def test_linux_identity_follows_the_distribution_release_not_the_kernel(self):
        release = {'NAME': 'Fixture Linux', 'ID': 'fixture', 'VERSION_ID': '24.04'}
        # Hosted images move kernels and run on different clouds' kernel builds.
        first = self.linux_identity('7.0.0-1020-azure', release)
        self.assertEqual(first['os_version'], 'fixture-24.04')
        self.assertEqual(self.linux_identity('7.0.0-1018-aws', release), first)
        self.assertNotEqual(self.linux_identity('7.0.0-1020-azure', dict(release, VERSION_ID='26.04')), first)
        rolling = self.linux_identity('7.0.0', {'ID': 'rolling'})
        self.assertEqual(rolling['os_version'], 'rolling')
        missing = self.linux_identity('7.0.0-1020-azure', error=OSError('no os-release'))
        self.assertEqual(missing['os_version'], 'kernel-7.0.0-1020-azure')
        for hostile in ({'ID': 'bad/../id'}, {'ID': 'x', 'VERSION_ID': 'v' * 96}):
            with self.subTest(release=hostile), self.assertRaises(ValueError):
                self.linux_identity('7.0.0', hostile)

    def test_reviewed_receipts_keep_reproducible_configuration_digests(self):
        for path in sorted((visual.ROOT / 'tests/fixtures/visual-baselines').glob('*.json')):
            captures = json.loads(path.read_text(encoding='utf8'))['captures']
            with self.subTest(receipts=path.name):
                self.assertGreater(len(captures), 0)
                for metadata in captures.values():
                    identity = dict(metadata['identity'])
                    digest = identity.pop('configuration_sha256')
                    self.assertEqual(visual.configuration_digest(identity), digest)
                    if identity['platform'] == 'linux':
                        self.assertNotRegex(identity['os_version'], r'^\d+\.\d+')

    def test_receipts_keep_room_for_the_capture_bound(self):
        # Receipts are read under a 2 MiB limit; a full campaign at the capture
        # bound must still fit, so a bound raised too far fails here, not on a runner.
        for path in sorted((visual.ROOT / 'tests/fixtures/visual-baselines').glob('*.json')):
            captures = json.loads(path.read_text(encoding='utf8'))['captures']
            with self.subTest(receipts=path.name):
                self.assertLessEqual(path.stat().st_size / len(captures) * visual.MAX_CASES, 2 * visual.MAX_OUTPUT)

    def test_empty_partial_and_duplicate_matrices_cannot_pass(self):
        for cases in ([], [('case', 'correct', self.root)], [('case', 'correct', self.root)] * 2):
            with self.assertRaises(ValueError):
                visual.validate_inventory(cases)

    def test_inventory_covers_every_renderer_settings_page_and_scale(self):
        # Read the renderer-owned export names, independently of the gate list.
        source = (visual.ROOT / 'apps/automexia-terminal/src/settings_visual_quality_tests.rs').read_text(encoding='utf8')
        cases_block = source.split('settings_cases! {', 1)[1]
        pages = re.findall(r'=> \(.*?, "([a-z-]+)"\),', cases_block)
        self.assertIn('full-settings', pages)
        self.assertEqual(len(pages), len(set(pages)))
        themes = ('aurora-night', 'solar-dusk', 'forest-operator', 'arctic-glass', 'arctic-day', 'obsidian-mist',
                  'catppuccin-mocha', 'catppuccin-latte')
        scales = (100, 125, 150, 175, 200)
        cases = [(f'settings-{page}-{theme}-{scale}', 'correct', self.root)
                 for page in pages for theme in themes for scale in scales]
        cases += [(f'terminal-{theme}-{scale}', 'correct', self.root)
                  for theme in themes for scale in scales]
        cases += [(f'unicode-fallback-{scale}', 'correct', self.root) for scale in scales]
        cases += [('glyph-mutations', variant, self.root)
                  for variant in visual.MUTATIONS | {'correct', 'restored'}]
        visual.validate_inventory(cases)
        # A theme added without raising the bound would fail only on a runner.
        self.assertLessEqual(len(cases), visual.MAX_CASES)
        for case in cases:
            if case[0].startswith('settings-full-settings-'):
                with self.subTest(missing=case[0]), self.assertRaises(ValueError):
                    visual.validate_inventory([item for item in cases if item != case])
        with self.assertRaises(ValueError):
            visual.validate_inventory(cases + [('unexpected', 'correct', self.root)])

    def test_stale_missing_or_unbound_comparator_reports_do_not_pass(self):
        destination = self.root / 'diff'
        with patch.object(visual, 'command', return_value=(0, b'')):
            with self.assertRaises(ValueError):
                visual.compare(self.root, self.root / 'expected', self.root / 'actual', destination)
            for report in ({'schema': 1, 'status': 'passed'},
                           {'schema': 2, 'status': 'passed'},
                           {'schema': 2, 'status': 'passed', 'binding': {'identity_verified': True}},
                           {'schema': 2, 'status': 'failed', 'binding': {'identity_verified': True}}):
                destination.with_suffix('.json').write_text(json.dumps(report))
                with self.assertRaises(ValueError):
                    visual.compare(self.root, self.root / 'expected', self.root / 'actual', destination)

    def test_bounded_regular_input_and_atomic_report(self):
        path = self.root / 'evidence.json'
        visual.atomic_json(path, {'schema': 1})
        self.assertEqual(json.loads(visual.read(path, 64)), {'schema': 1})
        with self.assertRaises(ValueError):
            visual.read(path, 1)
        with self.assertRaises(ValueError):
            visual.read(self.root, 64)
        self.assertEqual(sorted(p.name for p in self.root.iterdir()), ['evidence.json'])

    def test_zero_test_success_is_not_a_capture_pass(self):
        target = self.root / 'run'
        (self.root / 'test').write_bytes(b'fixture-binary')
        with patch.object(visual, 'source_fingerprint', return_value='c' * 64), patch.object(visual, 'command', side_effect=[(0, b'b' * 40), (0, b''),
                                                        (0, b'test result: ok. 0 passed;')]):
            result = visual.main(['--test-binary', str(self.root / 'test'), '--xtask', str(self.root / 'xtask'), '--output', str(target)])
        self.assertEqual(result, 1)
        self.assertEqual(json.loads((target / 'summary.json').read_bytes())['status'], 'failed')
        self.assertEqual(json.loads((target / 'summary.json').read_bytes())['stage'], 'capture')

    def test_capture_runs_each_exact_test_with_individual_deadline(self):
        log = self.root / 'tests.log'
        success = b'test result: ok. 1 passed; 0 failed; 0 ignored;'
        with patch.object(visual, 'command', side_effect=[
                (0, b'a::visual_quality_one: test\nb::visual_quality_two: test\n'),
                (0, success), (0, success)]) as command:
            visual.capture_tests(self.root / 'harness', {}, log)
        self.assertEqual(command.call_args_list[1].args[0][1:],
                         ['a::visual_quality_one', '--exact', '--test-threads=1'])
        self.assertEqual(command.call_args_list[2].args[0][1:],
                         ['b::visual_quality_two', '--exact', '--test-threads=1'])
        self.assertTrue(all(call.args[1] <= 120 for call in command.call_args_list))
        self.assertEqual(log.read_bytes().count(success), 2)

    def test_capture_rejects_empty_duplicate_malformed_and_ignored_tests(self):
        for listing in (b'', b'elsewhere: test', b'a::visual_quality: test\n' * 2,
                        b'a::visual_quality: benchmark', b'a::visual_quality: test\n' * 65):
            with self.subTest(listing=listing[:60]), patch.object(visual, 'command', return_value=(0, listing)), self.assertRaises(ValueError):
                visual.capture_tests(self.root, {}, self.root / 'log')
        for result in (b'test result: ok. 0 passed; 0 failed; 1 ignored;',
                       b'test result: ok. 2 passed; 0 failed; 0 ignored;'):
            with patch.object(visual, 'command', side_effect=[(0, b'a::visual_quality: test'), (0, result)]), self.assertRaises(ValueError):
                visual.capture_tests(self.root, {}, self.root / 'log')

    def test_capture_retains_partial_failure_log_and_stops_after_deadline(self):
        log = self.root / 'tests.log'
        with patch.object(visual, 'command', side_effect=[(0, b'a::visual_quality: test'),
                visual.CommandFailure(['fixture'], True, False, b'partial fixture output')]), self.assertRaises(visual.CommandFailure):
            visual.capture_tests(self.root, {}, log)
        self.assertIn(b'partial fixture output', log.read_bytes())
        with patch.object(visual, 'command', return_value=(0, b'a::visual_quality: test')) as command, \
                patch.object(visual.time, 'monotonic', side_effect=[1, visual.CAMPAIGN_SECONDS + 2]), self.assertRaises(visual.CommandFailure):
            visual.capture_tests(self.root, {}, log)
        self.assertEqual(command.call_count, 1)

    def test_job_count_is_a_small_whole_number(self):
        self.assertEqual(visual.jobs_argument('1'), 1)
        self.assertEqual(visual.jobs_argument(str(visual.MAX_JOBS)), visual.MAX_JOBS)
        for value in ('0', '9', '10', '-1', '1.5', '', 'auto', ' 2', '01', '٢'):
            with self.subTest(value=value), self.assertRaises(visual.argparse.ArgumentTypeError):
                visual.jobs_argument(value)
        with self.assertRaises(SystemExit):
            visual.main(['--test-binary', str(self.root / 'x'), '--xtask', str(self.root / 'y'),
                         '--output', str(self.root / 'out'), '--jobs', '99'])
        with self.assertRaises(ValueError):
            visual.run_bounded(0, 1, lambda index: (pool_double, (1,)), lambda index, result: None)

    def test_command_failure_crosses_a_process_boundary_without_its_argv(self):
        original = visual.CommandFailure(['git', 'diff', 'secret-argument'], True, False, b'partial output')
        copy = pickle.loads(pickle.dumps(original))
        self.assertEqual((copy.command_kind, copy.reason, copy.output), ('git-diff', 'deadline', b'partial output'))
        for argv, timed_out, process_error, reason in ((['tool'], False, True, 'process-owner'),
                                                       (['tool'], False, False, 'missing-exit-status')):
            copy = pickle.loads(pickle.dumps(visual.CommandFailure(argv, timed_out, process_error)))
            self.assertEqual((copy.command_kind, copy.reason), ('visual-tool', reason))
        self.assertNotIn(b'secret-argument', pickle.dumps(original))

    def test_one_job_runs_in_order_and_stops_at_the_first_failure(self):
        ran, started, collected = [], [], []
        def prepare(index):
            ran.append(index)
            return (pool_fail, ('second',)) if index == 1 else (pool_double, (index,))
        with self.assertRaises(ValueError) as caught:
            visual.run_bounded(1, 4, prepare, lambda index, result: collected.append((index, result)), started=started.append)
        self.assertEqual(str(caught.exception), 'second')
        self.assertEqual((ran, started, collected), ([0, 1], [0, 1], [(0, 0)]))

    def test_parallel_results_are_collected_for_every_call(self):
        collected = {}
        visual.run_bounded(3, 6, lambda index: (pool_double, (index,)), lambda index, result: collected.update({index: result}))
        self.assertEqual(collected, {index: index * 2 for index in range(6)})

    def test_parallel_failure_is_the_lowest_index_and_nothing_starts_after_it(self):
        release = self.root / 'release'
        prepared, failures, started = [], [], []
        def prepare(index):
            prepared.append(index)
            return ((pool_wait_then_fail, (str(release), 'slow first')) if index == 0
                    else (pool_fail, ('fast second',)) if index == 1 else (pool_double, (index,)))
        def failed(index, error):
            failures.append((index, str(error)))
            # Only now may the earlier call finish, so call 1 failed first.
            release.write_text('go')
        with self.assertRaises(ValueError) as caught:
            visual.run_bounded(2, 4, prepare, lambda index, result: None, failed, started.append)
        self.assertEqual(str(caught.exception), 'slow first')
        self.assertEqual(prepared, [0, 1])
        self.assertEqual(failures, [(1, 'fast second'), (0, 'slow first')])
        self.assertEqual(started[-1], 0)

    @unittest.skipIf(os.name == 'nt', 'the fixture harness is a POSIX script')
    def test_capture_runs_tests_at_the_same_time_and_logs_them_in_discovery_order(self):
        marks = self.root / 'marks'
        marks.mkdir()
        harness = self.root / 'harness'
        harness.write_text(f"""#!{sys.executable}
import os, sys, time
from pathlib import Path
names = ['a::visual_quality_one', 'b::visual_quality_two', 'c::visual_quality_three']
if '--list' in sys.argv:
    print(chr(10).join(name + ': test' for name in names))
    sys.exit(0)
marks = Path(os.environ['FIXTURE_MARKS'])
(marks / sys.argv[1].replace(':', '_')).write_text('started')
# Two tests can only both pass this point when they really overlap.
deadline = time.monotonic() + 15
while len(list(marks.iterdir())) < 2:
    if time.monotonic() > deadline:
        print('no concurrent peer')
        sys.exit(3)
    time.sleep(0.02)
print('test result: ok. 1 passed; 0 failed; 0 ignored;')
""", encoding='utf8')
        harness.chmod(harness.stat().st_mode | stat.S_IXUSR)
        log = self.root / 'concurrent.log'
        visual.capture_tests(harness, dict(os.environ, FIXTURE_MARKS=str(marks)), log, 2)
        text = log.read_text()
        self.assertEqual(text.count('test result: ok. 1 passed'), 3)
        self.assertLess(text.index('== a::visual_quality_one =='), text.index('== b::visual_quality_two =='))
        self.assertLess(text.index('== b::visual_quality_two =='), text.index('== c::visual_quality_three =='))

    def test_capture_with_jobs_keeps_the_failure_log_and_the_campaign_deadline(self):
        log = self.root / 'jobs.log'
        listing = b'a::visual_quality_one: test\nb::visual_quality_two: test\n'
        success = b'test result: ok. 1 passed; 0 failed; 0 ignored;'
        # Fake `command` runs in this process, so exercise the bounded runner with one worker.
        with patch.object(visual, 'command', side_effect=[(0, listing), (0, success),
                          visual.CommandFailure(['fixture'], True, False, b'second timed out')]), \
                self.assertRaises(visual.CommandFailure):
            visual.capture_tests(self.root / 'harness', {}, log, 1)
        text = log.read_bytes()
        self.assertIn(success, text)
        self.assertIn(b'second timed out', text)
        self.assertLess(text.index(b'== a::visual_quality_one =='), text.index(b'== b::visual_quality_two =='))

    def test_calls_report_their_wall_time_and_child_cpu_in_both_modes(self):
        result, wall, cpu = visual.measured(pool_double, 4)
        self.assertEqual(result, 8)
        self.assertGreaterEqual(wall, 0)
        self.assertTrue(cpu is None or cpu >= 0)
        for jobs in (1, 2):
            with self.subTest(jobs=jobs):
                tally, collected = {}, {}
                visual.run_bounded(jobs, 3, lambda index: (pool_double, (index,)),
                                   lambda index, value: collected.update({index: value}), tally=tally)
                self.assertEqual(collected, {0: 0, 1: 2, 2: 4})
                self.assertGreater(tally['busy'], 0)
                self.assertTrue('cpu' not in tally or tally['cpu'] >= 0)

    def test_cpu_steal_comes_from_the_kernel_counters_when_present(self):
        from unittest.mock import mock_open

        with patch('builtins.open', mock_open(read_data=b'cpu  1 2 3 4 5 6 7 800 0 0\ncpu0 1 2 3 4 5 6 7 8 0 0\n')), \
                patch.object(visual.os, 'sysconf', create=True, return_value=100):
            self.assertEqual(visual.cpu_steal_seconds(), 8.0)
        with patch('builtins.open', side_effect=FileNotFoundError):
            self.assertIsNone(visual.cpu_steal_seconds())
        with patch('builtins.open', mock_open(read_data=b'cpu 1 2\n')):
            self.assertIsNone(visual.cpu_steal_seconds())

    def test_per_capture_check_keeps_the_sequential_verdicts(self):
        directory = self.root / 'check'
        for name in ('captures', 'diffs', 'expected-receipts', 'expected-images'):
            (directory / name).mkdir(parents=True)
        def context(**updates):
            values = dict(xtask=Path('xtask'), captures=directory / 'captures', diffs=directory / 'diffs',
                          receipt_dir=directory / 'expected-receipts', expected_images=directory / 'expected-images',
                          baseline=None, baseline_receipts=False, baseline_images=None)
            values.update(updates)
            return visual.CaseContext(**values)
        actual = directory / 'captures' / 'case.json'
        with patch.object(visual, 'compare', return_value={'status': 'failed', 'changed_pixels': 7}):
            self.assertEqual(visual.check_case(context(), 'case', 'cell-shift', actual, None),
                             ({'scenario': 'case', 'variant': 'cell-shift', 'status': 'verified', 'changed_pixels': 7}, False))
            with self.assertRaises(ValueError):
                visual.check_case(context(), 'case', 'restored', actual, None)
        # Without a baseline the capture is only validated, and nothing is reported.
        with patch.object(visual, 'command', return_value=(0, b'')) as command:
            self.assertEqual(visual.check_case(context(), 'case', 'correct', actual, None), (None, False))
        self.assertEqual(command.call_args.args[0][1:3], ['visual-diff', '--validate-metadata'])
        with patch.object(visual, 'command', return_value=(1, b'')), self.assertRaises(ValueError):
            visual.check_case(context(), 'case', 'correct', actual, None)
        # A baseline that has no entry for the capture rejects it.
        with patch.object(visual, 'command', return_value=(0, b'')):
            self.assertEqual(visual.check_case(context(baseline_receipts=True), 'case', 'correct', actual, None),
                             ({'scenario': 'case', 'status': 'baseline-missing'}, True))
        # A receipt is written, compared, and a changed pixel is a baseline failure.
        with patch.object(visual, 'compare', return_value={'status': 'failed'}) as compare:
            result = visual.check_case(context(baseline_receipts=True), 'case', 'correct', actual, {'receipt': True})
        self.assertEqual(result, ({'scenario': 'case', 'status': 'failed'}, True))
        self.assertEqual(json.loads((directory / 'expected-receipts' / 'case.json').read_bytes()), {'receipt': True})
        self.assertTrue(compare.call_args.kwargs['receipt'])

    def test_stage_timings_are_recorded_even_when_a_stage_fails(self):
        target = self.root / 'timed'
        (self.root / 'test').write_bytes(b'fixture-binary')
        with patch.object(visual, 'source_fingerprint', return_value='c' * 64), \
                patch.object(visual, 'command', side_effect=[(0, b'b' * 40), (0, b''), (0, b'test result: ok. 0 passed;')]):
            visual.main(['--test-binary', str(self.root / 'test'), '--xtask', str(self.root / 'xtask'), '--output', str(target), '--jobs', '1'])
        summary = json.loads((target / 'summary.json').read_bytes())
        self.assertEqual(summary['jobs'], 1)
        self.assertEqual([key for key in summary['timings'] if not key.endswith(('-steal', '-busy', '-cpu'))],
                         ['build-harness', 'capture'])
        self.assertTrue(all(isinstance(value, float) and value >= 0 for value in summary['timings'].values()))
        self.assertEqual(visual.timing_line({'capture': 1.5, 'seal-captures': 0.25}),
                         'Visual stage seconds: capture=1.5, seal-captures=0.25')

    def test_receipts_reject_dirty_partial_duplicate_and_unbounded_inventories(self):
        path = self.root / 'receipts.json'
        self.assertEqual(visual.load_receipts(path, {'case'}), {})
        metadata = {'source_dirty': False, 'identity': {'scenario': 'case'}}
        good = {'schema': 1, 'captures': {'case': metadata}}
        path.write_text(json.dumps(good), encoding='utf8')
        self.assertEqual(visual.load_receipts(path, {'case'}), good['captures'])
        for bad in ({}, {'schema': 2, 'captures': {}}, {'schema': True, 'captures': {'case': metadata}}, {'schema': 1, 'captures': {}},
                    {'schema': 1, 'captures': {'case': dict(metadata, source_dirty=True)}},
                    {'schema': 1, 'captures': {'case': dict(metadata, identity=[])}},
                    {'schema': 1, 'captures': {'case': dict(metadata, extra='x' * visual.MAX_JSON)}}):
            path.write_text(json.dumps(bad), encoding='utf8')
            with self.assertRaises(ValueError):
                visual.load_receipts(path, {'case'})
        path.write_text('{"schema":1,"schema":1,"captures":{}}', encoding='utf8')
        with self.assertRaises(ValueError):
            visual.load_receipts(path, {'case'})

    def test_missing_receipts_preserve_validated_candidates_and_verify_source_before_failing(self):
        target = self.root / 'run'
        binary = self.root / 'test'
        binary.write_bytes(b'fixture-binary')
        def run(argv, *_args, **_kwargs):
            if argv[:3] == ['git', 'rev-parse', 'HEAD']:
                return 0, b'b' * 40
            if argv[0] == 'git':
                return 0, b''
            if argv[0] == str(binary):
                if '--list' in argv:
                    return 0, b'a::visual_quality: test'
                (target / 'captures' / 'case.capture.json').write_bytes(b'{}')
                return 0, b'test result: ok. 1 passed; 0 failed; 0 ignored;'
            self.assertIn('--validate-metadata', argv)
            return 0, b''
        with patch.object(visual, 'command', side_effect=run), \
                patch.object(visual, 'source_fingerprint', return_value='c' * 64) as fingerprint, \
                patch.object(visual, 'seal', return_value=('case', 'correct', target / 'captures/case.json')), \
                patch.object(visual, 'validate_inventory'):
            result = visual.main(['--test-binary', str(binary), '--xtask', str(self.root / 'xtask'),
                                  '--output', str(target), '--baseline-receipts', str(self.root / 'missing.json'), '--require-baseline'])
        self.assertEqual(result, 1)
        self.assertEqual(fingerprint.call_count, 2)
        summary = json.loads((target / 'summary.json').read_bytes())
        self.assertEqual(summary['baseline'], 'failed-or-missing')
        self.assertEqual(summary['cases'], [{'scenario': 'case', 'status': 'baseline-missing'}])
        self.assertEqual(summary['final_source_fingerprint'], summary['source_fingerprint'])
        self.assertTrue((target / 'captures/case.capture.json').is_file())

    def test_reviewed_image_store_requires_exact_named_bytes_without_path_traversal(self):
        data = b'reviewed image fixture'
        digest = hashlib.sha256(data).hexdigest()
        image = self.root / (digest + '.png')
        image.write_bytes(data)
        self.assertEqual(visual.read_baseline_image(self.root, {'image_sha256': digest}), data)
        for bad in ('../escape', '', 'A' * 64, None, 10):
            with self.assertRaises(ValueError):
                visual.read_baseline_image(self.root, {'image_sha256': bad})
        image.write_bytes(b'changed')
        with self.assertRaises(ValueError):
            visual.read_baseline_image(self.root, {'image_sha256': digest})
        image.unlink()
        with self.assertRaises(ValueError):
            visual.read_baseline_image(self.root, {'image_sha256': digest})

    def test_stream_digest_and_source_fingerprint_track_untracked_contents(self):
        path = self.root / 'fixture'
        data = b'abc' * 65536
        path.write_bytes(data)
        self.assertEqual(visual.file_digest(path, len(data)), hashlib.sha256(data).hexdigest())
        with self.assertRaises(ValueError):
            visual.file_digest(path, len(data) - 1)
        with patch.object(visual, 'ROOT', self.root), \
                patch.object(visual, 'hash_source_diff', side_effect=lambda digest: digest.update(b'diff')), \
                patch.object(visual, 'command', return_value=(0, b'fixture\0')):
            before = visual.source_fingerprint('a' * 40)
            path.write_bytes(b'changed')
            self.assertNotEqual(before, visual.source_fingerprint('a' * 40))

    def test_source_diff_streams_large_fixtures_and_rejects_overflow_or_failure(self):
        from types import SimpleNamespace
        chunk = b'fixture-patch' * 8192
        def git(*args, **kwargs):
            self.assertFalse(kwargs['merge_stderr'])
            self.assertEqual(kwargs['timeout_seconds'], 30)
            for _ in range(24):
                kwargs['consume'](chunk)
            return SimpleNamespace(timed_out=False, error=None, return_code=0)
        digest = hashlib.sha256()
        with patch.object(visual.qa_process, 'run', side_effect=git):
            visual.hash_source_diff(digest)
        self.assertEqual(digest.digest(), hashlib.sha256(chunk * 24).digest())
        with patch.object(visual.qa_process, 'run', side_effect=git), \
                patch.object(visual, 'MAX_SOURCE_DIFF', len(chunk)), self.assertRaises(ValueError):
            visual.hash_source_diff(hashlib.sha256())
        for result in (SimpleNamespace(timed_out=True, error=None, return_code=None),
                       SimpleNamespace(timed_out=False, error='failed', return_code=None),
                       SimpleNamespace(timed_out=False, error=None, return_code=1)):
            with patch.object(visual.qa_process, 'run', return_value=result), self.assertRaises((ValueError, visual.CommandFailure)):
                visual.hash_source_diff(hashlib.sha256())

    def test_command_output_overflow_is_not_silently_truncated(self):
        from types import SimpleNamespace
        def oversized(*args, **kwargs):
            kwargs['consume'](b'x' * (visual.MAX_OUTPUT + 1))
            return SimpleNamespace(timed_out=False, error=None, return_code=0)
        with patch.object(visual.qa_process, 'run', side_effect=oversized), self.assertRaises(ValueError):
            visual.command(['fixture'], 1)

    def test_source_digest_does_not_include_git_conversion_warnings(self):
        from types import SimpleNamespace
        def git(*args, **kwargs):
            self.assertFalse(kwargs['merge_stderr'])
            kwargs['consume'](b'patch' if args[0][1] == 'diff' else b'')
            return SimpleNamespace(timed_out=False, error=None, return_code=0)
        with patch.object(visual.qa_process, 'run', side_effect=git):
            self.assertEqual(visual.source_fingerprint('a' * 40),
                             hashlib.sha256(b'a' * 40 + b'patch').hexdigest())

    def test_command_failure_reports_only_allowlisted_stage_and_reason(self):
        from types import SimpleNamespace
        with patch.object(visual.qa_process, 'run', return_value=SimpleNamespace(timed_out=True, error='private output', return_code=None)):
            with self.assertRaises(visual.CommandFailure) as failure:
                visual.command(['git', 'diff'], 1)
        self.assertEqual((failure.exception.command_kind, failure.exception.reason), ('git-diff', 'deadline'))
        self.assertNotIn('private', str(failure.exception))

    def test_build_resolves_chunked_cargo_artifact_and_rejects_ambiguity(self):
        from types import SimpleNamespace
        record = {'reason': 'compiler-artifact', 'target': {'name': 'automexia'},
                  'profile': {'test': True}, 'executable': str(self.root / 'harness')}
        def build(*args, **kwargs):
            payload = json.dumps(record).encode() + b'\n'
            for byte in payload:
                kwargs['consume'](bytes([byte]))
            return SimpleNamespace(timed_out=False, error=None, return_code=0)
        with patch.object(visual.qa_process, 'run', side_effect=build):
            self.assertEqual(visual.build_test_binary(), (self.root / 'harness').resolve())
        with patch.object(visual.qa_process, 'run', return_value=SimpleNamespace(timed_out=False, error=None, return_code=0)), self.assertRaises(RuntimeError):
            visual.build_test_binary()

    def test_windows_persistence_oracles_share_the_current_preference_owner(self):
        # A stale literal once made save checks read v12 after migration to v14.
        # Empty obsolete files must never satisfy no-save/cancel checks.
        integration = visual.ROOT / 'tests/integration'
        for name in ('resize-stress-windows.ps1', 'theme-gallery-windows.ps1',
                     'font-picker-windows.ps1', 'shared-color-picker-windows.ps1'):
            source = (integration / name).read_text(encoding='utf8')
            self.assertNotRegex(source, r"['\"]state/user-preferences-v[0-9]+\.toml['\"]")
            self.assertIn('$preferenceRelativePath', source)
        owner = (visual.ROOT / 'apps/automexia-terminal/src/automexia/preferences.rs').read_text(encoding='utf8')
        self.assertRegex(owner, r'const PRIMARY_FILE: &str = "user-preferences-v[1-9][0-9]*\.toml";')

    def test_native_captures_cannot_precreate_the_visual_comparator_output(self):
        import shlex

        predecessors = 0
        for name in ('ci.yml', 'accessibility-native.yml'):
            source = (visual.ROOT / '.github/workflows' / name).read_text(encoding='utf8')
            lines = source.splitlines()
            comparator = next(index for index, line in enumerate(lines)
                              if line.strip().startswith('python tools/ci/visual_quality.py '))
            args = shlex.split(lines[comparator].strip())
            output = self.root / name / args[args.index('--output') + 1]
            for line in lines[:comparator]:
                if 'tests/integration/unix-session-ui.py ' not in line:
                    continue
                args = shlex.split(line.strip())
                capture = self.root / name / args[args.index('--captures') + 1]
                capture.mkdir(parents=True, exist_ok=False)
                predecessors += 1
            # Reproduce the real comparator's exclusive creation after earlier
            # native captures. Neither owner may remove or reuse stale output.
            output.mkdir(parents=True, exist_ok=False)
        self.assertGreater(predecessors, 0)

    def test_hosted_visual_runs_cannot_silently_become_capture_only(self):
        for name in ('ci.yml', 'accessibility-native.yml'):
            source = (visual.ROOT / '.github/workflows' / name).read_text(encoding='utf8')
            commands = [line.strip() for line in source.splitlines()
                        if line.strip().startswith('python tools/ci/visual_quality.py ')]
            self.assertEqual(len(commands), 1, name)
            for required in ('--build ', '--baseline-receipts ', '--require-baseline',
                             '--baseline-images artifacts/visual-store/images',
                             'tests/fixtures/visual-baselines/', '--output artifacts/visual-quality'):
                self.assertIn(required, commands[0], name)
            self.assertNotIn('||', commands[0], name)
            # The pinned store is fetched, and every receipt verified against it, first.
            lines = [line.strip() for line in source.splitlines()]
            fetch = 'python tools/ci/visual_store.py fetch'
            self.assertEqual(lines.count(fetch), 1, name)
            self.assertLess(lines.index(fetch), lines.index(commands[0]), name)
        # The Linux job sizes the workers from the runner; the native jobs keep one.
        ci = (visual.ROOT / '.github/workflows/ci.yml').read_text(encoding='utf8')
        command = next(line.strip() for line in ci.splitlines() if line.strip().startswith('python tools/ci/visual_quality.py '))
        self.assertIn('--jobs "$NEXTEST_TEST_THREADS"', command)


if __name__ == '__main__':
    unittest.main()
