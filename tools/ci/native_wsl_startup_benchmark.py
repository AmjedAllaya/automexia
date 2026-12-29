"""Measure where WSL startup time goes and check Automexia's background warm-up.

Run only on Windows with WSL, in CI or another disposable guest. Every launch is an
exact argv through `wsl.exe --distribution NAME --exec`; the only shell scripts are
the fixed literals below. Without --allow-terminate nothing stops a distribution,
so cold starts and the warm-up check are reported as not run. Reports hold
timings, counts and fixed labels only: no distro, unit or user names, paths or
guest output.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import re
import statistics
import subprocess
import sys
import tempfile
import time
from typing import Callable

import qa_process
from native_wsl_shell_matrix import CheckFailure, decode_inventory, selected_version
from source_map import SourceTree

ROOT = SourceTree.at(Path(__file__).resolve().parents[2])
SCHEMA_VERSION = 1

# These mirror the warm-up contract in
# apps/automexia-terminal/src/automexia/wsl/keep_warm.rs and keep_warm/background.rs;
# the fixture tests fail when either side changes alone.
WARM_UP_FLAG = "--automexia-wsl-warm-up"
STOP_EVENT = "Local\\AutomexiaWslWarmUp"
OPENED_FORMAT = "automexia-wsl-opened-v1"
OPENED_FILE = "wsl-opened-v1"
RECORD_FORMAT = "automexia-wsl-keep-warm-v1"
RECORD_FILE = "wsl-keep-warm-v1"
CONFIG_HOME_ENV = "AUTOMEXIA_CONFIG_HOME"

MISSING_COMMAND = "automexia-benchmark-missing-command"
MISS_LOOKUPS = 20
# Each lookup walks every PATH directory, so the difference between the full and
# the Linux-only PATH is the cost a mistyped or missing command pays.
MISS_SCRIPT = (f"i=0; while [ $i -lt {MISS_LOOKUPS} ]; do "
               f"command -v {MISSING_COMMAND} >/dev/null; i=$((i+1)); done; exit 0")
LINUX_PATH = "PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"

OUTPUT_LIMIT = 1024 * 1024
STOP_BOUND = 60.0
IDLE_BOUND = 120.0
START_BOUND = 60.0
EXIT_BOUND = 15.0
HOLD_MARGIN = 10.0
POLL_INTERVAL = 0.1
# The warm-up waits on events while WSL is held, so it should use next to no CPU.
HOLD_CPU_BUDGET_MS = 100.0
PEAK_WORKING_SET_BUDGET_KIB = 64 * 1024
WARM_UP_CHECKS = ("off_exits", "off_starts_nothing", "starts_wsl", "second_exits",
                  "first_keeps_running", "stays_running", "hold_cpu_within_budget",
                  "working_set_within_budget", "stop_signalled", "stops", "releases_wsl")

Execute = Callable[[list[str], float], tuple[qa_process.Result, bytes]]


def execute(argv: list[str], timeout: float) -> tuple[qa_process.Result, bytes]:
    output = bytearray()

    def consume(chunk: bytes) -> None:
        if len(output) + len(chunk) > OUTPUT_LIMIT:
            raise ValueError("WSL benchmark output limit exceeded")
        output.extend(chunk)

    result = qa_process.run(argv, cwd=ROOT, timeout_seconds=timeout, consume=consume)
    return result, bytes(output)


def parse_distro(value: str) -> str:
    if (not value or len(value) > 256 or value.startswith("-") or value != value.strip()
            or any(ord(char) < 32 for char in value)):
        raise argparse.ArgumentTypeError("Use one literal WSL distribution name")
    return value


def summary(samples: list[float]) -> dict:
    if not samples or any(not math.isfinite(value) or value < 0 for value in samples):
        raise ValueError("Benchmark samples must be finite and non-negative")
    ordered = sorted(samples)
    return {"samples": len(samples), "median_ms": round(statistics.median(samples), 3),
            "p90_ms": round(ordered[math.ceil(len(ordered) * .9) - 1], 3),
            "min_ms": round(ordered[0], 3), "max_ms": round(ordered[-1], 3)}


def running_names(data: bytes) -> set[str]:
    # `--list --running --quiet` prints bare names, or a localized message when
    # nothing runs; a message never equals an exact distribution name.
    return {line.strip() for line in decode_inventory(data).splitlines() if line.strip()}


def properties(data: bytes) -> dict[str, str]:
    values = {}
    for line in data.decode("utf-8", "replace").splitlines()[:64]:
        key, separator, value = line.partition("=")
        if separator and re.fullmatch(r"[A-Za-z]+", key):
            values[key] = value.strip()
    return values


def monotonic_us(values: dict[str, str], key: str) -> int | None:
    value = values.get(key, "")
    return int(value) if re.fullmatch(r"[0-9]{1,19}", value) and int(value) > 0 else None


def boot_ms(manager: dict[str, str]) -> float | None:
    started = monotonic_us(manager, "UserspaceTimestampMonotonic")
    finished = monotonic_us(manager, "FinishTimestampMonotonic")
    if started is None or finished is None or finished < started:
        return None
    return (finished - started) / 1000


def login_wait_ms(manager: dict[str, str], user: dict[str, str]) -> float | None:
    """How long the login session took to start after the system finished booting.

    WSL waits for both before it runs a command as a non-root user.
    """
    finished = monotonic_us(manager, "FinishTimestampMonotonic")
    active = monotonic_us(user, "ActiveEnterTimestampMonotonic")
    if finished is None or active is None:
        return None
    return max(0, active - finished) / 1000


UNIT_TIME = re.compile(r"([0-9]+(?:\.[0-9]+)?)(h|min|ms|us|\u00b5s|s)")
SCALE_MS = {"h": 3_600_000.0, "min": 60_000.0, "s": 1000.0, "ms": 1.0, "us": .001, "\u00b5s": .001}


def blame_ms(line: str) -> float | None:
    words = line.split()
    total, used = 0.0, 0
    for word in words[:-1]:
        match = UNIT_TIME.fullmatch(word)
        if match is None:
            break
        total += float(match[1]) * SCALE_MS[match[2]]
        used += 1
    return total if used and used == len(words) - 1 else None


def slow_units(data: bytes, threshold_ms: float = 1000.0) -> tuple[int, float]:
    """The count and summed time of units over the threshold; names stay out."""
    slow = [ms for line in data.decode("utf-8", "replace").splitlines()[:4096]
            if (ms := blame_ms(line)) is not None and ms >= threshold_ms]
    return len(slow), round(sum(slow), 3)


def path_entries(value: str) -> tuple[int, int]:
    entries = [entry for entry in value.strip().split(":") if entry]
    return len(entries), sum(entry.startswith("/mnt/") for entry in entries)


def write_warm_up_state(home: Path, distro: str, now: float,
                        protect: Callable[[Path], None]) -> None:
    """The records Automexia leaves when it opens and when a distribution is used.

    Automexia reads them only with the private permissions it writes them with,
    so `protect` applies those too.
    """
    seconds = int(now)
    state = home / "state"
    state.mkdir(parents=True, exist_ok=True)
    for name, body in ((OPENED_FILE, f"{OPENED_FORMAT}\n{seconds}\n"),
                       (RECORD_FILE, f"{RECORD_FORMAT}\n{seconds}\n{distro}\n")):
        (state / name).write_bytes(body.encode())
        protect(state / name)


def write_keep_warm_off(home: Path) -> None:
    (home / "config.toml").write_text("[wsl]\nkeep-warm = false\n", encoding="utf-8")


class Wsl:
    """Exact-argv access to one named distribution."""

    def __init__(self, distro: str, *, run: Execute = execute,
                 clock: Callable[[], float] = time.perf_counter,
                 sleep: Callable[[float], None] = time.sleep):
        self.distro, self.run, self.clock, self.sleep = distro, run, clock, sleep

    def guest(self, *argv: str) -> list[str]:
        return ["wsl.exe", "--distribution", self.distro, "--exec", *argv]

    def call(self, argv: list[str], operation: str, timeout: float = 120) -> bytes:
        result, output = self.run(argv, timeout)
        if result.error or result.timed_out or result.return_code != 0:
            raise CheckFailure(f"{operation}: exit={result.return_code}, timeout={result.timed_out}, "
                               f"execution_or_cleanup_error={bool(result.error)}", output)
        return output

    def succeeds(self, argv: list[str], timeout: float = 60) -> bool:
        result, _ = self.run(argv, timeout)
        if result.error or result.timed_out:
            raise CheckFailure("WSL probe: timeout or execution error", b"")
        return result.return_code == 0

    def timed(self, argv: list[str], operation: str) -> float:
        started = self.clock()
        self.call(argv, operation)
        return (self.clock() - started) * 1000

    def running(self) -> bool:
        result, output = self.run(["wsl.exe", "--list", "--running", "--quiet"], 30)
        if result.error or result.timed_out:
            raise CheckFailure("WSL running list: timeout or execution error", b"")
        return self.distro in running_names(output)

    def wait(self, condition: Callable[[], bool], bound: float) -> float | None:
        started = self.clock()
        while True:
            if condition():
                return (self.clock() - started) * 1000
            if self.clock() - started >= bound:
                return None
            self.sleep(POLL_INTERVAL)

    def stop(self) -> None:
        self.call(["wsl.exe", "--terminate", self.distro], "WSL terminate", 60)
        if self.wait(lambda: not self.running(), STOP_BOUND) is None:
            raise CheckFailure("WSL distro did not stop after terminate", b"")


def measure_shell(wsl: Wsl, samples: int) -> dict:
    bash = wsl.succeeds(wsl.guest("test", "-x", "/bin/bash"))
    if bash:
        login = ("/bin/bash", "-l", "-i", "-c", "exit")
        bare = ("/bin/bash", "--noprofile", "--norc", "-c", "exit")
    else:
        login = ("/bin/sh", "-l", "-c", "exit")
        bare = ("/bin/sh", "-c", "exit")
    login_ms, bare_ms = [], []
    for _ in range(samples):
        # Interleaved, so drift in the distro affects both the same way.
        login_ms.append(wsl.timed(wsl.guest(*login), "WSL login shell"))
        bare_ms.append(wsl.timed(wsl.guest(*bare), "WSL bare shell"))
    login_summary, bare_summary = summary(login_ms), summary(bare_ms)
    return {"shell": "bash" if bash else "sh", "login": login_summary, "bare": bare_summary,
            "startup_files_ms": round(login_summary["median_ms"] - bare_summary["median_ms"], 3)}


def measure_path(wsl: Wsl, samples: int) -> dict:
    total, windows = path_entries(
        wsl.call(wsl.guest("printenv", "PATH"), "WSL PATH").decode("utf-8", "replace"))
    full, linux = [], []
    for _ in range(samples):
        full.append(wsl.timed(wsl.guest("/bin/sh", "-c", MISS_SCRIPT), "WSL PATH lookups"))
        linux.append(wsl.timed(wsl.guest("/usr/bin/env", LINUX_PATH, "/bin/sh", "-c", MISS_SCRIPT),
                               "WSL Linux PATH lookups"))
    full_summary, linux_summary = summary(full), summary(linux)
    return {"entries": total, "windows_entries": windows, "lookups_per_sample": MISS_LOOKUPS,
            "full_path": full_summary, "linux_path": linux_summary,
            "missing_command_ms": round((full_summary["median_ms"] - linux_summary["median_ms"])
                                        / MISS_LOOKUPS, 3)}


def measure_systemd(wsl: Wsl) -> dict:
    if wsl.call(wsl.guest("cat", "/proc/1/comm"), "WSL init").strip() != b"systemd":
        return {"status": "absent"}
    manager = properties(wsl.call(wsl.guest(
        "systemctl", "show", "--property=UserspaceTimestampMonotonic",
        "--property=FinishTimestampMonotonic"), "systemd manager"))
    uid = wsl.call(wsl.guest("id", "-u"), "WSL user").strip().decode("ascii", "replace")
    if not re.fullmatch(r"[0-9]{1,10}", uid):
        raise CheckFailure("WSL user id is not numeric", b"")
    user = properties(wsl.call(wsl.guest(
        "systemctl", "show", f"user@{uid}.service", "--property=ActiveEnterTimestampMonotonic"),
        "systemd login session"))
    report = {"status": "present", "boot_ms": boot_ms(manager),
              "login_wait_ms": login_wait_ms(manager, user),
              "units_over_1s": None, "units_over_1s_total_ms": None}
    try:
        count, total = slow_units(wsl.call(
            wsl.guest("systemd-analyze", "blame", "--no-pager"), "systemd blame"))
        report.update(units_over_1s=count, units_over_1s_total_ms=total)
    except CheckFailure:
        report["blame"] = "unavailable"
    return report


class WarmUpProcess:
    """Starts, inspects and stops `automexia --automexia-wsl-warm-up` (Windows only)."""

    SYNCHRONIZE = 0x0010_0000
    EVENT_MODIFY_STATE = 0x0002
    PROCESS_QUERY_LIMITED_INFORMATION = 0x1000
    PROCESS_VM_READ = 0x0010

    def __init__(self, binary: Path):
        import ctypes
        from ctypes import wintypes

        self.binary, self.ctypes, self.wintypes = binary, ctypes, wintypes
        kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel32.OpenEventW.restype = wintypes.HANDLE
        kernel32.OpenEventW.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.LPCWSTR]
        kernel32.SetEvent.argtypes = [wintypes.HANDLE]
        kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
        kernel32.OpenProcess.restype = wintypes.HANDLE
        kernel32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
        kernel32.GetProcessTimes.argtypes = [wintypes.HANDLE] + [ctypes.POINTER(wintypes.FILETIME)] * 4
        kernel32.K32GetProcessMemoryInfo.argtypes = [wintypes.HANDLE, ctypes.c_void_p, wintypes.DWORD]
        self.kernel32 = kernel32

    def start(self, home: Path) -> subprocess.Popen:
        environment = dict(os.environ)
        environment[CONFIG_HOME_ENV] = str(home)
        return subprocess.Popen([str(self.binary), WARM_UP_FLAG], env=environment,
                                stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                stderr=subprocess.DEVNULL,
                                creationflags=subprocess.CREATE_NEW_PROCESS_GROUP)

    def protect(self, path: Path) -> None:
        """A protected DACL with one entry for this user, as Automexia's private files have."""
        ctypes, wintypes = self.ctypes, self.wintypes
        advapi32 = ctypes.WinDLL("advapi32", use_last_error=True)
        advapi32.OpenProcessToken.argtypes = [wintypes.HANDLE, wintypes.DWORD,
                                              ctypes.POINTER(wintypes.HANDLE)]
        advapi32.GetTokenInformation.argtypes = [wintypes.HANDLE, ctypes.c_int, ctypes.c_void_p,
                                                 wintypes.DWORD, ctypes.POINTER(wintypes.DWORD)]
        advapi32.ConvertSidToStringSidW.argtypes = [ctypes.c_void_p, ctypes.POINTER(ctypes.c_void_p)]
        advapi32.ConvertStringSecurityDescriptorToSecurityDescriptorW.argtypes = [
            wintypes.LPCWSTR, wintypes.DWORD, ctypes.POINTER(ctypes.c_void_p), ctypes.c_void_p]
        advapi32.GetSecurityDescriptorDacl.argtypes = [
            ctypes.c_void_p, ctypes.POINTER(wintypes.BOOL), ctypes.POINTER(ctypes.c_void_p),
            ctypes.POINTER(wintypes.BOOL)]
        advapi32.SetNamedSecurityInfoW.restype = wintypes.DWORD
        advapi32.SetNamedSecurityInfoW.argtypes = [
            wintypes.LPCWSTR, ctypes.c_int, wintypes.DWORD, ctypes.c_void_p, ctypes.c_void_p,
            ctypes.c_void_p, ctypes.c_void_p]
        self.kernel32.GetCurrentProcess.restype = wintypes.HANDLE
        self.kernel32.LocalFree.argtypes = [ctypes.c_void_p]

        def check(succeeded, operation: str) -> None:
            if not succeeded:
                raise OSError(ctypes.get_last_error(), f"private permissions: {operation} failed")

        token = wintypes.HANDLE()
        check(advapi32.OpenProcessToken(self.kernel32.GetCurrentProcess(), 0x0008,
                                        ctypes.byref(token)), "token")
        try:
            size = wintypes.DWORD()
            advapi32.GetTokenInformation(token, 1, None, 0, ctypes.byref(size))  # TokenUser
            buffer = ctypes.create_string_buffer(size.value)
            check(size.value and advapi32.GetTokenInformation(
                token, 1, buffer, size, ctypes.byref(size)), "user")
            # TOKEN_USER starts with SID_AND_ATTRIBUTES, whose first field is the SID.
            sid = ctypes.cast(buffer, ctypes.POINTER(ctypes.c_void_p))[0]
            text = ctypes.c_void_p()
            check(advapi32.ConvertSidToStringSidW(sid, ctypes.byref(text)), "SID")
            try:
                user = ctypes.wstring_at(text.value)
            finally:
                self.kernel32.LocalFree(text)
        finally:
            self.kernel32.CloseHandle(token)
        if not re.fullmatch(r"S-1(-[0-9]+)+", user):
            raise OSError("private permissions: unexpected SID")
        descriptor = ctypes.c_void_p()
        check(advapi32.ConvertStringSecurityDescriptorToSecurityDescriptorW(
            f"D:P(A;;FA;;;{user})", 1, ctypes.byref(descriptor), None), "descriptor")
        try:
            present, defaulted, dacl = wintypes.BOOL(), wintypes.BOOL(), ctypes.c_void_p()
            check(advapi32.GetSecurityDescriptorDacl(descriptor, ctypes.byref(present),
                                                     ctypes.byref(dacl), ctypes.byref(defaulted))
                  and present, "DACL")
            dacl_information, protected_dacl = 0x0000_0004, 0x8000_0000
            error = advapi32.SetNamedSecurityInfoW(str(path), 1, dacl_information | protected_dacl,
                                                   None, None, dacl, None)  # SE_FILE_OBJECT
            if error:
                raise OSError(error, "private permissions: apply failed")
        finally:
            self.kernel32.LocalFree(descriptor)

    def _event(self, access: int):
        return self.kernel32.OpenEventW(access, False, STOP_EVENT)

    def active(self) -> bool:
        handle = self._event(self.SYNCHRONIZE)
        if handle:
            self.kernel32.CloseHandle(handle)
        return bool(handle)

    def signal_stop(self) -> bool:
        handle = self._event(self.EVENT_MODIFY_STATE)
        if not handle:
            return False
        try:
            return bool(self.kernel32.SetEvent(handle))
        finally:
            self.kernel32.CloseHandle(handle)

    def usage(self, process: subprocess.Popen) -> tuple[float, int] | None:
        """CPU time in milliseconds and peak working set in KiB."""
        ctypes, wintypes = self.ctypes, self.wintypes
        handle = self.kernel32.OpenProcess(
            self.PROCESS_QUERY_LIMITED_INFORMATION | self.PROCESS_VM_READ, False, process.pid)
        if not handle:
            return None

        class Counters(ctypes.Structure):
            _fields_ = [("cb", wintypes.DWORD), ("PageFaultCount", wintypes.DWORD),
                        ("PeakWorkingSetSize", ctypes.c_size_t), ("WorkingSetSize", ctypes.c_size_t),
                        ("QuotaPeakPagedPoolUsage", ctypes.c_size_t), ("QuotaPagedPoolUsage", ctypes.c_size_t),
                        ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t),
                        ("QuotaNonPagedPoolUsage", ctypes.c_size_t), ("PagefileUsage", ctypes.c_size_t),
                        ("PeakPagefileUsage", ctypes.c_size_t)]

        try:
            times = [wintypes.FILETIME() for _ in range(4)]
            counters = Counters(cb=ctypes.sizeof(Counters))
            if (not self.kernel32.GetProcessTimes(handle, *[ctypes.byref(item) for item in times])
                    or not self.kernel32.K32GetProcessMemoryInfo(handle, ctypes.byref(counters),
                                                                 counters.cb)):
                return None
            cpu = sum((item.dwHighDateTime << 32 | item.dwLowDateTime) for item in times[2:])
            return cpu / 10_000, counters.PeakWorkingSetSize // 1024
        finally:
            self.kernel32.CloseHandle(handle)


def wait_exit(process: subprocess.Popen, bound: float) -> bool:
    try:
        process.wait(timeout=bound)
        return True
    except subprocess.TimeoutExpired:
        return False


def check_warm_up(wsl: Wsl, helper: WarmUpProcess, samples: int) -> dict:
    """Automexia's warm-up keeps WSL running with no Automexia window, and lets go when told."""
    if helper.active():
        return {"status": "failed", "reason": "another Automexia warm-up already runs in this session"}
    result: dict = {}
    processes: list[subprocess.Popen] = []
    # A WSL child that outlives its helper must not fail the run on cleanup.
    with tempfile.TemporaryDirectory(prefix="automexia-wsl-benchmark-",
                                     ignore_cleanup_errors=True) as directory:
        home = Path(directory)
        try:
            write_warm_up_state(home, wsl.distro, time.time(), helper.protect)
            # Without anything holding it, WSL stops on its own; that is what a
            # reopened Automexia used to start from.
            wsl.stop()
            wsl.call(wsl.guest("true"), "WSL start")
            idle = wsl.wait(lambda: not wsl.running(), IDLE_BOUND)
            result["idle_stop_ms"] = None if idle is None else round(idle, 3)
            if idle is None:
                result.update(status="failed", reason="WSL did not stop on its own")
                return result
            hold = idle / 1000 + HOLD_MARGIN
            write_keep_warm_off(home)
            off = helper.start(home)
            processes.append(off)
            result["off_exits"] = wait_exit(off, EXIT_BOUND)
            result["off_starts_nothing"] = not wsl.running()
            (home / "config.toml").unlink()
            on = helper.start(home)
            processes.append(on)
            started = wsl.wait(wsl.running, START_BOUND)
            result["starts_wsl"] = started is not None
            result["start_to_running_ms"] = None if started is None else round(started, 3)
            second = helper.start(home)
            processes.append(second)
            result["second_exits"] = wait_exit(second, EXIT_BOUND)
            result["first_keeps_running"] = on.poll() is None
            before = helper.usage(on)
            wsl.sleep(hold)
            after = helper.usage(on)
            result["held_ms"] = round(hold * 1000, 3)
            result["stays_running"] = on.poll() is None and wsl.running()
            if before is not None and after is not None:
                result["hold_cpu_ms"] = round(after[0] - before[0], 3)
                result["peak_working_set_kib"] = after[1]
            result["hold_cpu_within_budget"] = result.get("hold_cpu_ms", math.inf) <= HOLD_CPU_BUDGET_MS
            result["working_set_within_budget"] = (
                result.get("peak_working_set_kib", math.inf) <= PEAK_WORKING_SET_BUDGET_KIB)
            if result["stays_running"]:
                result["launch_while_warm"] = summary(
                    [wsl.timed(wsl.guest("true"), "WSL launch while warm") for _ in range(samples)])
            result["stop_signalled"] = helper.signal_stop()
            result["stops"] = wait_exit(on, EXIT_BOUND)
            result["releases_wsl"] = wsl.wait(lambda: not wsl.running(), hold + IDLE_BOUND) is not None
        finally:
            for process in processes:
                if process.poll() is None:
                    process.kill()
                    wait_exit(process, EXIT_BOUND)
    result["status"] = "passed" if all(result.get(key) is True for key in WARM_UP_CHECKS) else "failed"
    return result


def measure(wsl: Wsl, *, samples: int, cold_samples: int, allow_terminate: bool,
            helper: WarmUpProcess | None) -> dict:
    version = selected_version(wsl.call(["wsl.exe", "--list", "--verbose"], "WSL inventory", 30),
                               wsl.distro)
    report: dict = {"schema_version": SCHEMA_VERSION, "wsl_version": version}
    not_run = {"status": "not run", "reason": "needs --allow-terminate"}
    if allow_terminate:
        cold, after = [], []
        for _ in range(cold_samples):
            wsl.stop()
            cold.append(wsl.timed(wsl.guest("true"), "WSL cold launch"))
            after.append(wsl.timed(wsl.guest("true"), "WSL launch after a cold start"))
        report["cold_launch"], report["launch_after_cold"] = summary(cold), summary(after)
    else:
        report["cold_launch"] = not_run
    wsl.call(wsl.guest("true"), "WSL start")
    report["warm_launch"] = summary([wsl.timed(wsl.guest("true"), "WSL warm launch")
                                     for _ in range(samples)])
    report["shell"] = measure_shell(wsl, samples)
    report["path"] = measure_path(wsl, samples)
    # After a cold start these describe that boot; otherwise the distro's last one.
    report["systemd"] = measure_systemd(wsl)
    if helper is None:
        report["warm_up"] = not_run if not allow_terminate else {
            "status": "not run", "reason": "needs --binary"}
    else:
        report["warm_up"] = check_warm_up(wsl, helper, samples)
    warm = report["warm_up"].get("launch_while_warm")
    if allow_terminate and warm:
        report["warm_up_saves_ms"] = round(report["cold_launch"]["median_ms"] - warm["median_ms"], 3)
    return report


def warm_up_failures(warm_up: dict) -> list[str]:
    """Fixed labels of the warm-up rules that did not hold."""
    if warm_up.get("status") in ("passed", "not run"):
        return []
    failed = [key for key in WARM_UP_CHECKS if warm_up.get(key) is not True]
    return [warm_up["reason"]] if "reason" in warm_up else failed


def passed(report: dict) -> bool:
    return report.get("warm_up", {}).get("status") in ("passed", "not run") and all(
        key in report for key in ("warm_launch", "shell", "path", "systemd"))


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--distro", type=parse_distro, required=True)
    parser.add_argument("--binary", type=Path, help="Automexia executable for the warm-up check")
    parser.add_argument("--samples", type=int, default=10)
    parser.add_argument("--cold-samples", type=int, default=3)
    parser.add_argument("--allow-terminate", action="store_true",
                        help="stop the named distribution to measure cold starts and the warm-up")
    parser.add_argument("--report", type=Path, required=True)
    args = parser.parse_args()
    if not 3 <= args.samples <= 200 or not 1 <= args.cold_samples <= 20:
        parser.error("Use 3..200 samples and 1..20 cold samples")
    if args.binary is not None and not args.allow_terminate:
        parser.error("The warm-up check stops the distribution; add --allow-terminate")
    try:
        if sys.platform != "win32":
            raise ValueError("Windows with WSL is required")
        if args.binary is not None and not args.binary.is_file():
            raise ValueError("The Automexia executable is missing")
        helper = WarmUpProcess(args.binary.resolve()) if args.binary is not None else None
        report = measure(Wsl(args.distro), samples=args.samples, cold_samples=args.cold_samples,
                         allow_terminate=args.allow_terminate, helper=helper)
        ok = passed(report)
        report["status"] = "passed" if ok else "failed"
        report["driver_sha256"] = hashlib.sha256(Path(__file__).read_bytes()).hexdigest()
        report["limitations"] = ["Timings include the QA process supervisor and wsl.exe itself",
                                 "One distribution per run; no baseline comparison"]
        args.report.parent.mkdir(parents=True, exist_ok=True)
        args.report.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
        cold = report["cold_launch"].get("median_ms", "not run")
        print(f"{'PASS' if ok else 'FAIL'}: WSL {report['wsl_version']} cold {cold} ms, "
              f"warm {report['warm_launch']['median_ms']} ms, "
              f"warm-up {report['warm_up']['status']}; see report")
        warm_up = report["warm_up"]
        # Numbers and fixed labels only, so a failed run explains itself in the log.
        details = {key: warm_up[key] for key in (
            "idle_stop_ms", "start_to_running_ms", "held_ms", "hold_cpu_ms",
            "peak_working_set_kib") if key in warm_up}
        if "launch_while_warm" in warm_up:
            details["launch_while_warm_ms"] = warm_up["launch_while_warm"]["median_ms"]
        if details:
            print("warm-up: " + ", ".join(f"{key} {value}" for key, value in details.items()))
        if failures := warm_up_failures(warm_up):
            print("warm-up rules that failed: " + ", ".join(failures))
        return 0 if ok else 1
    except (OSError, ValueError, RuntimeError) as error:
        args.report.parent.mkdir(parents=True, exist_ok=True)
        args.report.write_text('{"schema_version":1,"status":"failed"}\n', encoding="utf-8")
        detail = str(error) if isinstance(error, CheckFailure) else "prerequisite or contract failed"
        print("FAIL: WSL startup benchmark " + detail, file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
