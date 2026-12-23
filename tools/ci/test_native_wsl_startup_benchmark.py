"""Fixture tests for the WSL startup benchmark; no WSL or Windows required."""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import re
import subprocess
import tempfile
import unittest

import native_wsl_startup_benchmark as bench
import qa_process
from source_map import SourceTree

ROOT = SourceTree.at(Path(__file__).resolve().parents[2])
DISTRO = "Secret Distro"
BLAME = (b"1min 2.500s docker.service\n  3.301s containerd.service\n 999ms slow-but-fine.service\n"
         b"1.000s exactly.service\n  450us tiny.service\nBootup is not finished\n3s\n")


def result(code: int = 0) -> qa_process.Result:
    return qa_process.Result(return_code=code, timed_out=False, error=None)


class Guest:
    """A scripted distribution: launches start it, it idles out, a warm-up holds it."""

    def __init__(self, *, bash: bool = True, systemd: bool = True, idle_seconds: float = 1.0):
        self.bash, self.systemd, self.idle_seconds = bash, systemd, idle_seconds
        self.idle_until, self.held, self.calls = 0.0, False, []
        self.now = 0.0

    def launched(self) -> None:
        self.idle_until = self.now + self.idle_seconds

    def clock(self) -> float:
        self.now += 0.05
        return self.now

    def sleep(self, seconds: float) -> None:
        self.now += seconds

    def run(self, argv: list[str], timeout: float):
        self.calls.append(list(argv))
        if argv[:3] == ["wsl.exe", "--list", "--verbose"]:
            return result(), f"\ufeff  NAME STATE VERSION\r\n* {DISTRO} Running 2\r\n".encode("utf-16-le")
        if argv[:3] == ["wsl.exe", "--list", "--running"]:
            running = self.held or self.now < self.idle_until
            text = f"{DISTRO}\r\n" if running else "There are no running distributions.\r\n"
            return result(), text.encode("utf-16-le")
        if argv[:2] == ["wsl.exe", "--terminate"]:
            self.idle_until = 0.0
            return result(), b""
        assert argv[:4] == ["wsl.exe", "--distribution", DISTRO, "--exec"], argv
        self.launched()
        command = argv[4:]
        if command[0] == "test":
            return result(0 if self.bash else 1), b""
        if command[0] == "printenv":
            return result(), b"/usr/local/bin:/usr/bin:/bin:/mnt/c/Windows/system32:/mnt/c/Tools\n"
        if command[0] == "cat":
            return result(), b"systemd\n" if self.systemd else b"init\n"
        if command[0] == "id":
            return result(), b"1000\n"
        if command[:2] == ["systemctl", "show"] and command[2].startswith("user@"):
            return result(), b"ActiveEnterTimestampMonotonic=8600000\n"
        if command[:2] == ["systemctl", "show"]:
            return result(), b"UserspaceTimestampMonotonic=1000000\nFinishTimestampMonotonic=7600000\n"
        if command[0] == "systemd-analyze":
            return result(), BLAME
        return result(), b""

    def wsl(self) -> bench.Wsl:
        return bench.Wsl(DISTRO, run=self.run, clock=self.clock, sleep=self.sleep)


class Process:
    def __init__(self, exits: bool):
        self.code = 0 if exits else None

    def poll(self):
        return self.code

    def wait(self, timeout=None):
        if self.code is None:
            raise subprocess.TimeoutExpired("warm-up", timeout)
        return self.code

    def kill(self):
        self.code = 1


class Helper:
    """Behaves like `automexia --automexia-wsl-warm-up`, or breaks one rule of it."""

    def __init__(self, guest: Guest, *, ignores_off: bool = False, holds: bool = True,
                 cpu_ms: float = 0.0):
        self.guest, self.ignores_off, self.holds, self.cpu_ms = guest, ignores_off, holds, cpu_ms
        self.process: Process | None = None
        self.homes: list[Path] = []
        self.protected: list[str] = []
        self.cpu = 10.0

    def start(self, home: Path):
        self.homes.append(home)
        state = home / "state"
        opened = (state / bench.OPENED_FILE).read_bytes()
        assert re.fullmatch(rb"automexia-wsl-opened-v1\n[0-9]+\n", opened)
        record = (state / bench.RECORD_FILE).read_bytes()
        assert record.endswith(f"\n{DISTRO}\n".encode())
        off = (home / "config.toml").exists()
        if (off and not self.ignores_off) or self.active():
            return Process(exits=True)
        self.process = Process(exits=False)
        self.guest.held = self.holds
        self.guest.launched()
        return self.process

    def protect(self, path: Path) -> None:
        self.protected.append(path.name)

    def active(self) -> bool:
        return self.process is not None and self.process.poll() is None

    def signal_stop(self) -> bool:
        if not self.active():
            return False
        self.process.code = 0
        self.guest.held = False
        return True

    def usage(self, process):
        self.cpu += self.cpu_ms
        return self.cpu, 12_000


class Parsing(unittest.TestCase):
    def test_contract_matches_the_application(self):
        keep_warm = (ROOT / "apps/automexia-terminal/src/automexia/wsl/keep_warm.rs").read_text(encoding="utf-8")
        background = (ROOT / "apps/automexia-terminal/src/automexia/wsl/keep_warm/background.rs").read_text(encoding="utf-8")
        product = (ROOT / "rio-backend/src/config/product.rs").read_text(encoding="utf-8")
        config = (ROOT / "rio-backend/src/config/mod.rs").read_text(encoding="utf-8")
        for source, line in (
                (keep_warm, f'pub const WARM_UP_FLAG: &str = "{bench.WARM_UP_FLAG}";'),
                (keep_warm, f'const OPENED_FORMAT: &str = "{bench.OPENED_FORMAT}";'),
                (keep_warm, f'const OPENED_FILE: &str = "{bench.OPENED_FILE}";'),
                (keep_warm, f'const RECORD_FORMAT: &str = "{bench.RECORD_FORMAT}";'),
                (keep_warm, f'const RECORD_FILE: &str = "{bench.RECORD_FILE}";'),
                (keep_warm, 'format!("{OPENED_FORMAT}\\n{seconds}\\n")'),
                (keep_warm, 'format!("{RECORD_FORMAT}\\n{seconds}\\n{name}\\n")'),
                (keep_warm, 'root.join("state")'),
                (keep_warm, "private_fs::read_bounded_regular(&path, limit)"),
                (background, f'const STOP_EVENT: &str = r"{bench.STOP_EVENT}";'),
                (product, f'pub const CONFIG_HOME_ENV: &str = "{bench.CONFIG_HOME_ENV}";'),
                (config, '"[wsl]\\nkeep-warm = false\\n"')):
            self.assertIn(line, source)

    def test_warm_up_state_matches_the_record_formats(self):
        with tempfile.TemporaryDirectory() as directory:
            home = Path(directory)
            protected = []
            bench.write_warm_up_state(home, DISTRO, 1_700_000_000.9,
                                      lambda path: protected.append(path.read_bytes()))
            # Each record is protected after it holds its final bytes.
            self.assertEqual(protected, [b"automexia-wsl-opened-v1\n1700000000\n",
                                         b"automexia-wsl-keep-warm-v1\n1700000000\nSecret Distro\n"])
            self.assertEqual((home / "state/wsl-opened-v1").read_bytes(),
                             b"automexia-wsl-opened-v1\n1700000000\n")
            self.assertEqual((home / "state/wsl-keep-warm-v1").read_bytes(),
                             b"automexia-wsl-keep-warm-v1\n1700000000\nSecret Distro\n")
            bench.write_keep_warm_off(home)
            self.assertEqual((home / "config.toml").read_text(encoding="utf-8"),
                             "[wsl]\nkeep-warm = false\n")

    def test_running_list_matches_exact_names_only(self):
        listing = "\ufeffUbuntu\r\nSecret Distro\r\n".encode("utf-16-le")
        self.assertEqual(bench.running_names(listing), {"Ubuntu", "Secret Distro"})
        self.assertNotIn("Secret", bench.running_names(listing))
        self.assertEqual(bench.running_names(b"Debian\n"), {"Debian"})
        message = "Es werden keine Distributionen ausgef\u00fchrt.\r\n".encode("utf-16-le")
        self.assertNotIn(DISTRO, bench.running_names(message))
        with self.assertRaises(ValueError):
            bench.running_names(b"x" * 65537)

    def test_systemd_boot_and_login_wait(self):
        manager = bench.properties(b"UserspaceTimestampMonotonic=1000000\nFinishTimestampMonotonic=7600000\n")
        self.assertEqual(bench.boot_ms(manager), 6600.0)
        user = bench.properties(b"ActiveEnterTimestampMonotonic=8600000\n")
        self.assertEqual(bench.login_wait_ms(manager, user), 1000.0)
        # A session that was up before boot finished costs nothing extra.
        self.assertEqual(bench.login_wait_ms(manager, {"ActiveEnterTimestampMonotonic": "5000000"}), 0.0)
        for broken in ({}, {"ActiveEnterTimestampMonotonic": "0"}, {"ActiveEnterTimestampMonotonic": "-5"},
                       {"ActiveEnterTimestampMonotonic": "n/a"}):
            self.assertIsNone(bench.login_wait_ms(manager, broken))
        self.assertIsNone(bench.boot_ms({"UserspaceTimestampMonotonic": "9", "FinishTimestampMonotonic": "3"}))
        self.assertIsNone(bench.boot_ms({"FinishTimestampMonotonic": "3"}))

    def test_slow_units_report_counts_and_time_without_names(self):
        self.assertEqual(bench.blame_ms("1min 2.500s docker.service"), 62500.0)
        self.assertAlmostEqual(bench.blame_ms("450us tiny.service"), 0.45)
        for line in ("Bootup is not finished", "3s", "", "fast 3s unit.service"):
            self.assertIsNone(bench.blame_ms(line))
        self.assertEqual(bench.slow_units(BLAME), (3, 66801.0))
        self.assertEqual(bench.slow_units(BLAME, threshold_ms=60_000), (1, 62500.0))

    def test_path_entries_count_windows_directories(self):
        self.assertEqual(bench.path_entries("/usr/bin:/bin::/mnt/c/Windows:/mnt/d/Tools\n"), (4, 2))
        self.assertEqual(bench.path_entries(""), (0, 0))

    def test_summary_and_arguments(self):
        self.assertEqual(bench.summary([3.0, 1.0, 2.0]),
                         {"samples": 3, "median_ms": 2.0, "p90_ms": 3.0, "min_ms": 1.0, "max_ms": 3.0})
        for broken in ([], [1.0, float("nan")], [-1.0], [float("inf")]):
            with self.assertRaises(ValueError):
                bench.summary(broken)
        self.assertEqual(bench.parse_distro("Ubuntu-24.04"), "Ubuntu-24.04")
        for name in ("", "-d", " Ubuntu", "bad\nname", "x" * 257):
            with self.assertRaises(argparse.ArgumentTypeError):
                bench.parse_distro(name)

    def test_miss_script_is_a_fixed_literal(self):
        self.assertNotIn(DISTRO, bench.MISS_SCRIPT)
        self.assertIn(f"-lt {bench.MISS_LOOKUPS}", bench.MISS_SCRIPT)
        self.assertTrue(bench.LINUX_PATH.startswith("PATH=/"))


class Measurement(unittest.TestCase):
    def test_without_terminate_nothing_stops_and_the_report_stays_private(self):
        guest = Guest()
        report = bench.measure(guest.wsl(), samples=3, cold_samples=2, allow_terminate=False, helper=None)
        self.assertFalse(any("--terminate" in call for call in guest.calls))
        self.assertEqual(report["cold_launch"]["status"], "not run")
        self.assertEqual(report["warm_up"]["status"], "not run")
        self.assertEqual(report["wsl_version"], 2)
        self.assertEqual(report["warm_launch"]["samples"], 3)
        self.assertEqual(report["shell"]["shell"], "bash")
        self.assertEqual(report["path"]["windows_entries"], 2)
        self.assertEqual(report["systemd"], {"status": "present", "boot_ms": 6600.0, "login_wait_ms": 1000.0,
                                             "units_over_1s": 3, "units_over_1s_total_ms": 66801.0})
        self.assertTrue(bench.passed(report))
        text = json.dumps(report)
        for private in (DISTRO, "docker", "/mnt/c", "user@"):
            self.assertNotIn(private, text)

    def test_every_guest_command_is_an_exact_argv(self):
        guest = Guest(bash=False, systemd=False)
        report = bench.measure(guest.wsl(), samples=3, cold_samples=2, allow_terminate=True, helper=None)
        self.assertEqual(sum(call[:2] == ["wsl.exe", "--terminate"] for call in guest.calls), 2)
        self.assertEqual(report["cold_launch"]["samples"], 2)
        self.assertEqual(report["warm_up"], {"status": "not run", "reason": "needs --binary"})
        self.assertEqual(report["shell"]["shell"], "sh")
        self.assertEqual(report["systemd"], {"status": "absent"})
        scripts = [call[-1] for call in guest.calls if "-c" in call]
        self.assertTrue(set(scripts) <= {"exit", bench.MISS_SCRIPT}, scripts)
        self.assertFalse(any(part in ("cmd", "powershell", "pwsh") for call in guest.calls for part in call))

    def test_the_warm_up_keeps_wsl_running_after_automexia_closes(self):
        guest = Guest()
        helper = Helper(guest)
        report = bench.measure(guest.wsl(), samples=3, cold_samples=1, allow_terminate=True, helper=helper)
        warm_up = report["warm_up"]
        self.assertEqual(warm_up["status"], "passed", warm_up)
        self.assertTrue(all(warm_up[key] is True for key in bench.WARM_UP_CHECKS))
        self.assertEqual(warm_up["peak_working_set_kib"], 12_000)
        self.assertEqual(warm_up["launch_while_warm"]["samples"], 3)
        self.assertIn("warm_up_saves_ms", report)
        self.assertTrue(bench.passed(report))
        self.assertFalse(any(home.exists() for home in helper.homes))
        self.assertEqual(helper.protected, [bench.OPENED_FILE, bench.RECORD_FILE])
        self.assertEqual(bench.warm_up_failures(warm_up), [])
        self.assertNotIn(DISTRO, json.dumps(report))

    def test_each_broken_warm_up_rule_fails_the_check(self):
        for broken in ({"ignores_off": True}, {"holds": False}, {"cpu_ms": 500.0}):
            with self.subTest(broken=broken):
                guest = Guest()
                report = bench.measure(guest.wsl(), samples=3, cold_samples=1, allow_terminate=True,
                                       helper=Helper(guest, **broken))
                self.assertEqual(report["warm_up"]["status"], "failed")
                self.assertFalse(bench.passed(report))
                self.assertTrue(set(bench.warm_up_failures(report["warm_up"]))
                                <= set(bench.WARM_UP_CHECKS))
                self.assertTrue(bench.warm_up_failures(report["warm_up"]))

    def test_a_running_warm_up_is_left_alone(self):
        guest = Guest()
        helper = Helper(guest)
        helper.process = Process(exits=False)
        report = bench.check_warm_up(guest.wsl(), helper, 3)
        self.assertEqual(report["status"], "failed")
        self.assertTrue(helper.active())
        self.assertFalse(any("--terminate" in call for call in guest.calls))

    def test_a_distro_that_never_idles_out_is_reported(self):
        guest = Guest(idle_seconds=1e9)
        report = bench.check_warm_up(guest.wsl(), Helper(guest), 3)
        self.assertEqual((report["status"], report["idle_stop_ms"]), ("failed", None))
        self.assertEqual(bench.warm_up_failures(report), ["WSL did not stop on its own"])


if __name__ == "__main__":
    unittest.main()
