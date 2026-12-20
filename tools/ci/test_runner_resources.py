#!/usr/bin/env python3
"""Contract and mutation tests for runner-aware Cargo and test parallelism."""

from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import runner_resources as resources

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "tools" / "ci" / "runner_resources.py"
GIB = resources.GIB


class PlanTests(unittest.TestCase):
    def test_small_private_runner_keeps_the_proven_single_job_envelope(self) -> None:
        # The 2-CPU/8-GiB envelope lost runner communication above one job. It
        # must never be given more, whatever else this helper learns to do.
        for memory in (7 * GIB, 7.6 * GIB, 8 * GIB):
            with self.subTest(memory=memory):
                chosen = resources.plan(2, int(memory))
                self.assertEqual((chosen.build_jobs, chosen.test_threads), (1, 1))

    def test_larger_public_runner_uses_its_extra_capacity(self) -> None:
        chosen = resources.plan(4, int(15.6 * GIB))
        self.assertEqual((chosen.build_jobs, chosen.test_threads), (3, 3))
        self.assertEqual(chosen.build_jobs_source, "measured")

    def test_one_cpu_is_never_left_for_the_runner_to_zero_jobs(self) -> None:
        for cpus in (1, 2):
            chosen = resources.plan(cpus, 64 * GIB)
            self.assertEqual((chosen.build_jobs, chosen.test_threads), (1, 1))

    def test_memory_limits_build_jobs_even_when_cpus_are_plentiful(self) -> None:
        chosen = resources.plan(16, 8 * GIB)
        self.assertEqual(chosen.build_jobs, 1)
        self.assertEqual(chosen.test_threads, resources.MAX_PARALLELISM)
        self.assertEqual(resources.plan(16, 12 * GIB).build_jobs, 2)

    def test_unknown_resources_degrade_to_one_job(self) -> None:
        for cpus, memory in ((None, None), (None, 64 * GIB), (0, 0), (-3, -1)):
            with self.subTest(cpus=cpus, memory=memory):
                chosen = resources.plan(cpus, memory)
                self.assertEqual(chosen.build_jobs, 1)
                self.assertEqual(chosen.test_threads, 1)

    def test_unknown_memory_limits_only_the_memory_hungry_build(self) -> None:
        chosen = resources.plan(4, None)
        self.assertEqual((chosen.build_jobs, chosen.test_threads), (1, 3))

    def test_very_large_machines_are_bounded(self) -> None:
        chosen = resources.plan(256, 4096 * GIB)
        self.assertEqual(chosen.build_jobs, resources.MAX_PARALLELISM)
        self.assertEqual(chosen.test_threads, resources.MAX_PARALLELISM)

    def test_overrides_replace_only_the_value_they_name(self) -> None:
        chosen = resources.plan(2, 8 * GIB, {resources.BUILD_JOBS_VARIABLE: "3"})
        self.assertEqual((chosen.build_jobs, chosen.build_jobs_source), (3, "override"))
        self.assertEqual((chosen.test_threads, chosen.test_threads_source), (1, "measured"))
        chosen = resources.plan(4, 16 * GIB, {resources.TEST_THREADS_VARIABLE: " 1 "})
        self.assertEqual((chosen.build_jobs, chosen.test_threads), (3, 1))

    def test_empty_override_means_unset_because_actions_expands_missing_variables_to_empty(self) -> None:
        chosen = resources.plan(4, 16 * GIB, {resources.BUILD_JOBS_VARIABLE: "", resources.TEST_THREADS_VARIABLE: "  "})
        self.assertEqual((chosen.build_jobs_source, chosen.test_threads_source), ("measured", "measured"))

    def test_malformed_overrides_fail_instead_of_being_ignored(self) -> None:
        for value in ("0", "9", "-1", "two", "1.5", "010x", "1 2", "100"):
            for name in (resources.BUILD_JOBS_VARIABLE, resources.TEST_THREADS_VARIABLE):
                with self.subTest(name=name, value=value), self.assertRaises(resources.ResourceError):
                    resources.plan(4, 16 * GIB, {name: value})


class DetectionTests(unittest.TestCase):
    def setUp(self) -> None:
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)

    def write(self, relative: str, text: str) -> Path:
        path = self.root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="ascii")
        return path

    def test_cgroup_v2_cpu_quota_is_rounded_up(self) -> None:
        self.write("cpu.max", "150000 100000\n")
        self.assertEqual(resources.cgroup_cpu_limit(self.root), 2)

    def test_cgroup_v1_cpu_quota_is_read(self) -> None:
        self.write("cpu/cpu.cfs_quota_us", "300000\n")
        self.write("cpu/cpu.cfs_period_us", "100000\n")
        self.assertEqual(resources.cgroup_cpu_limit(self.root), 3)

    def test_unlimited_or_malformed_cpu_quota_is_ignored(self) -> None:
        for text in ("max 100000", "0 100000", "100000 0", "garbage", ""):
            with self.subTest(text=text):
                self.write("cpu.max", text)
                self.assertIsNone(resources.cgroup_cpu_limit(self.root))
        self.write("cpu.max", "max 100000")
        self.write("cpu/cpu.cfs_quota_us", "-1\n")
        self.write("cpu/cpu.cfs_period_us", "100000\n")
        self.assertIsNone(resources.cgroup_cpu_limit(self.root))

    def test_cgroup_memory_limit_ignores_unlimited_markers(self) -> None:
        self.write("memory.max", "max\n")
        self.assertIsNone(resources.cgroup_memory_limit(self.root))
        self.write("memory.max", "4294967296\n")
        self.assertEqual(resources.cgroup_memory_limit(self.root), 4 * GIB)
        self.write("memory.max", "9223372036854771712\n")
        self.assertIsNone(resources.cgroup_memory_limit(self.root))

    def test_proc_meminfo_total_is_read_in_bytes(self) -> None:
        meminfo = self.write("meminfo", "MemTotal:       16384000 kB\nMemFree:  100 kB\n")
        self.assertEqual(resources.physical_memory_bytes(meminfo), 16384000 * 1024)

    def test_the_container_limit_wins_over_the_host_memory(self) -> None:
        meminfo = self.write("meminfo", "MemTotal:       65536000 kB\n")
        self.write("cgroup/memory.max", "8589934592\n")
        measured = resources.detect_memory_bytes(self.root / "cgroup", meminfo)
        self.assertEqual(measured, 8 * GIB)

    def test_missing_probe_files_are_not_an_error(self) -> None:
        self.assertIsNone(resources.read_probe(self.root / "absent"))
        self.assertIsNone(resources.read_probe(self.root))
        self.assertIsNone(resources.cgroup_cpu_limit(self.root / "absent"))
        self.assertIsNone(resources.cgroup_memory_limit(self.root / "absent"))

    def test_detected_cpus_are_positive_on_this_machine(self) -> None:
        detected = resources.detect_cpus(self.root / "absent")
        self.assertIsNotNone(detected)
        self.assertGreaterEqual(detected, 1)

    def test_a_cpu_quota_lowers_the_detected_cpu_count(self) -> None:
        self.write("cpu.max", "100000 100000\n")
        self.assertEqual(resources.detect_cpus(self.root), 1)


class ExportTests(unittest.TestCase):
    def setUp(self) -> None:
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)

    def test_export_appends_without_clobbering_earlier_environment(self) -> None:
        target = self.root / "env"
        target.write_text("EARLIER=value\n", encoding="utf-8")
        resources.export_environment(target, resources.plan(4, 16 * GIB))
        self.assertEqual(
            target.read_text(encoding="utf-8"),
            "EARLIER=value\nCARGO_BUILD_JOBS=3\nNEXTEST_TEST_THREADS=3\n",
        )

    def test_export_refuses_a_missing_or_non_regular_target(self) -> None:
        chosen = resources.plan(2, 8 * GIB)
        with self.assertRaises(resources.ResourceError):
            resources.export_environment(self.root / "absent", chosen)
        with self.assertRaises(resources.ResourceError):
            resources.export_environment(self.root, chosen)

    @unittest.skipIf(os.name == "nt", "symbolic links need privileges on Windows")
    def test_export_refuses_a_symbolic_link(self) -> None:
        real = self.root / "real"
        real.write_text("", encoding="utf-8")
        link = self.root / "link"
        link.symlink_to(real)
        with self.assertRaises(resources.ResourceError):
            resources.export_environment(link, resources.plan(2, 8 * GIB))
        self.assertEqual(real.read_text(encoding="utf-8"), "")


class CommandLineTests(unittest.TestCase):
    def run_script(self, *arguments: str, **environment: str) -> subprocess.CompletedProcess[str]:
        env = {key: value for key, value in os.environ.items() if not key.startswith("AUTOMEXIA_CI_")}
        env.update(environment)
        return subprocess.run(
            [sys.executable, str(SCRIPT), *arguments],
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
            env=env,
        )

    def test_reports_a_machine_readable_plan_without_writing_anything(self) -> None:
        completed = self.run_script()
        self.assertEqual(completed.returncode, 0, completed.stderr)
        report = json.loads(completed.stdout)
        self.assertGreaterEqual(report["build_jobs"], 1)
        self.assertGreaterEqual(report["test_threads"], 1)
        self.assertLessEqual(report["build_jobs"], resources.MAX_PARALLELISM)

    def test_writes_the_environment_file_and_honors_an_override(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            target = Path(directory) / "github-env"
            target.write_text("", encoding="utf-8")
            completed = self.run_script(
                "--github-env", str(target), AUTOMEXIA_CI_BUILD_JOBS="2", AUTOMEXIA_CI_TEST_THREADS="1"
            )
            self.assertEqual(completed.returncode, 0, completed.stderr)
            self.assertEqual(
                target.read_text(encoding="utf-8"),
                "CARGO_BUILD_JOBS=2\nNEXTEST_TEST_THREADS=1\n",
            )

    def test_an_invalid_override_fails_the_step_and_writes_nothing(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            target = Path(directory) / "github-env"
            target.write_text("", encoding="utf-8")
            completed = self.run_script("--github-env", str(target), AUTOMEXIA_CI_BUILD_JOBS="lots")
            self.assertNotEqual(completed.returncode, 0)
            self.assertIn("AUTOMEXIA_CI_BUILD_JOBS", completed.stderr)
            self.assertEqual(target.read_text(encoding="utf-8"), "")


if __name__ == "__main__":
    unittest.main()
