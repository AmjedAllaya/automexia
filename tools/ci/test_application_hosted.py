"""Hosted measurement: a valid profile, a readable table and bounded failures."""
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / 'tools/renderer-benchmarks/application'))
import benchmark_model
import collector
import hosted


class HostedMeasurementTests(unittest.TestCase):
    def test_default_scenarios_cover_typing_delay_memory_and_a_minimized_window(self):
        self.assertTrue(set(hosted.DEFAULT_SCENARIOS) <= set(collector.SCENARIOS))
        measured = {name for scenario in hosted.DEFAULT_SCENARIOS
                    for name in collector.SCENARIO_METRICS[scenario]}
        self.assertTrue({'input_present', 'idle_rss', 'four_pane_rss',
                         'minimized_frames', 'minimized_cpu'} <= measured)
        self.assertGreaterEqual(hosted.RUNS, benchmark_model.MIN_RUNS)

    def test_bundled_fonts_exist_and_the_profile_is_publishable(self):
        fonts = [str(ROOT / name) for name in hosted.FONTS]
        self.assertTrue(all(Path(path).is_file() for path in fonts))
        profile = hosted.hosted_profile(
            fonts, display=(1600, 1200), compiler='rustc 1.96.1 (fixture)',
            cpu='Fixture CPU @ 2.00GHz')
        self.assertIs(benchmark_model.validate_profile(profile), profile)
        self.assertEqual(profile['runner_class'], 'shared-hosted-runner')
        self.assertIn('application-benchmarks', profile['features'])

    def test_table_names_missing_measurements_instead_of_inventing_zero(self):
        metrics = {name: {'status': 'unavailable', 'reason': 'failed'}
                   for name in benchmark_model.METRICS}
        metrics['input_present'] = {'status': 'measured', 'unit': 'ns',
                                    'p50': 4_200_000, 'p95': 9_000_000, 'samples': 250}
        text = hosted.table({'os': 'linux', 'logical_cpus': 4, 'cpu': 'Fixture CPU'},
                            metrics, ['minimized', 'input'])
        self.assertIn('| `input_present` | 4.20 ms | 9.00 ms | 250 |', text)
        self.assertIn('| `minimized_frames` | failed | | |', text)
        self.assertNotIn('idle_rss', text)
        self.assertIn('not a regression gate', text)

    def test_units_are_readable(self):
        self.assertEqual(hosted.readable('bytes', 3 * 1024 * 1024), '3.0 MiB')
        self.assertEqual(hosted.readable('lines/s', 250_000), '250k lines/s')
        self.assertEqual(hosted.readable('frames', 0), '0 frames')
        self.assertEqual(hosted.readable('percent-one-core', 1.5), '1.50 % of one core')

    def test_failure_reasons_are_bounded(self):
        with TemporaryDirectory() as temporary:
            work = Path(temporary)
            (work / 'input-00').mkdir()
            (work / 'input-00/failure.json').write_bytes(b'x' * (hosted.FAILURE_BYTES * 2))
            (reason,) = list(hosted.failures(work))
            self.assertTrue(reason.startswith('input-00: x'))
            self.assertLessEqual(len(reason), hosted.FAILURE_BYTES + len('input-00: '))
            self.assertEqual(list(hosted.failures(work / 'missing')), [])

    def test_the_display_of_an_x11_runner_is_read_as_numbers(self):
        class Answer:
            stdout = '1600 1200\n'
        with patch.object(hosted.os, 'name', 'posix'), \
                patch.object(hosted.subprocess, 'run', return_value=Answer()):
            self.assertEqual(hosted.display_size(), (1600, 1200))


if __name__ == '__main__':
    unittest.main()
