#!/usr/bin/env python3
"""Size Cargo and test parallelism from the runner's real CPU and memory.

Hosted runners differ by plan and visibility: a private GitHub Free repository
gets 2 CPUs and 8 GiB, while a public one gets 4 CPUs and 16 GiB. A fixed
build-job count wastes the larger machine, and a fixed larger count starves the
smaller one: an all-feature test build on the small runner once lost runner
communication. This helper measures the machine the job actually landed on and
exports `CARGO_BUILD_JOBS` and `NEXTEST_TEST_THREADS` for the steps that follow.

The rule is deliberately conservative and identical everywhere:

* one CPU stays free for the runner service, so builds and tests use `cpus - 1`;
* each concurrent rustc/linker needs `GIB_PER_BUILD_JOB` GiB, which caps build
  jobs by memory as well as CPU;
* an unreadable CPU count or memory size degrades to one job, never to a guess;
* a repository variable can override either number without a code change.

The 2-CPU/8-GiB envelope therefore still resolves to one build job and one test
thread. Only larger runners go faster.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import re
import stat
import sys
from dataclasses import asdict, dataclass
from pathlib import Path

GIB = 1024**3
# A concurrent rustc plus linker of the all-feature graph needs about this much.
# The 2-CPU/8-GiB runner failed at roughly 4 GiB per job, so keep margin above it.
GIB_PER_BUILD_JOB = 5
# CPUs left to the runner service so a saturated build cannot starve its heartbeat.
RESERVED_CPUS = 1
MAX_PARALLELISM = 8
MAX_PROBE_BYTES = 4096
BUILD_JOBS_VARIABLE = "AUTOMEXIA_CI_BUILD_JOBS"
TEST_THREADS_VARIABLE = "AUTOMEXIA_CI_TEST_THREADS"
# Kernel values meaning "no limit" appear as very large numbers or the word max.
UNLIMITED_BYTES = 1 << 60


class ResourceError(ValueError):
    """A configured override is invalid; fail instead of silently ignoring it."""


@dataclass(frozen=True)
class Plan:
    cpus: int | None
    memory_gib: float | None
    build_jobs: int
    test_threads: int
    build_jobs_source: str
    test_threads_source: str


def read_probe(path: Path) -> str | None:
    """Read one small kernel or procfs file; absence is normal, not an error."""
    try:
        if not path.is_file():
            return None
        with path.open("rb") as stream:
            return stream.read(MAX_PROBE_BYTES).decode("ascii", "replace").strip()
    except OSError:
        return None


def cgroup_cpu_limit(root: Path) -> int | None:
    """Return the CPU quota a container imposes, rounded up, when there is one."""
    quota = read_probe(root / "cpu.max")
    if quota:
        match = re.fullmatch(r"([0-9]+) ([0-9]+)", quota)
        if match and int(match.group(2)) > 0 and int(match.group(1)) > 0:
            return max(1, math.ceil(int(match.group(1)) / int(match.group(2))))
        return None
    legacy_quota = read_probe(root / "cpu" / "cpu.cfs_quota_us")
    legacy_period = read_probe(root / "cpu" / "cpu.cfs_period_us")
    if legacy_quota and legacy_period and legacy_quota.isdigit() and legacy_period.isdigit():
        if int(legacy_quota) > 0 and int(legacy_period) > 0:
            return max(1, math.ceil(int(legacy_quota) / int(legacy_period)))
    return None


def cgroup_memory_limit(root: Path) -> int | None:
    """Return the memory a container may use, or None when it is unlimited."""
    for candidate in (root / "memory.max", root / "memory" / "memory.limit_in_bytes"):
        value = read_probe(candidate)
        if value and value.isdigit() and 0 < int(value) < UNLIMITED_BYTES:
            return int(value)
    return None


def physical_memory_bytes(proc_meminfo: Path = Path("/proc/meminfo")) -> int | None:
    """Total memory on Linux, macOS and Windows without extra tools."""
    meminfo = read_probe(proc_meminfo)
    if meminfo:
        match = re.search(r"^MemTotal:\s+([0-9]+)\s+kB$", meminfo, re.MULTILINE)
        if match:
            return int(match.group(1)) * 1024
    try:
        pages, size = os.sysconf("SC_PHYS_PAGES"), os.sysconf("SC_PAGE_SIZE")
        if pages > 0 and size > 0:
            return pages * size
    except (AttributeError, ValueError, OSError):
        pass
    if os.name == "nt":
        try:
            import ctypes

            class MemoryStatus(ctypes.Structure):
                _fields_ = [
                    ("length", ctypes.c_ulong),
                    ("load", ctypes.c_ulong),
                    ("total_physical", ctypes.c_ulonglong),
                    ("available_physical", ctypes.c_ulonglong),
                    ("total_page_file", ctypes.c_ulonglong),
                    ("available_page_file", ctypes.c_ulonglong),
                    ("total_virtual", ctypes.c_ulonglong),
                    ("available_virtual", ctypes.c_ulonglong),
                    ("available_extended", ctypes.c_ulonglong),
                ]

            status = MemoryStatus()
            status.length = ctypes.sizeof(MemoryStatus)
            if ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(status)):  # type: ignore[attr-defined]
                return int(status.total_physical)
        except (AttributeError, OSError):
            pass
    return None


def detect_cpus(cgroup_root: Path = Path("/sys/fs/cgroup")) -> int | None:
    try:
        available = len(os.sched_getaffinity(0))
    except (AttributeError, OSError):
        available = os.cpu_count() or None
    limit = cgroup_cpu_limit(cgroup_root)
    if available and limit:
        return min(available, limit)
    return available or limit


def detect_memory_bytes(
    cgroup_root: Path = Path("/sys/fs/cgroup"),
    proc_meminfo: Path = Path("/proc/meminfo"),
) -> int | None:
    physical = physical_memory_bytes(proc_meminfo)
    limit = cgroup_memory_limit(cgroup_root)
    candidates = [value for value in (physical, limit) if value]
    return min(candidates) if candidates else None


def override(name: str, environment: dict[str, str]) -> int | None:
    """Parse an optional positive override. Unset or empty means no override."""
    raw = environment.get(name, "").strip()
    if not raw:
        return None
    if not re.fullmatch(r"[0-9]{1,2}", raw) or not 1 <= int(raw) <= MAX_PARALLELISM:
        raise ResourceError(f"{name} must be a whole number from 1 to {MAX_PARALLELISM}, got {raw!r}")
    return int(raw)


def plan(cpus: int | None, memory_bytes: int | None, environment: dict[str, str] | None = None) -> Plan:
    environment = {} if environment is None else environment
    cpus = cpus if cpus and cpus > 0 else None
    memory_bytes = memory_bytes if memory_bytes and memory_bytes > 0 else None
    usable_cpus = max(1, (cpus or 1) - RESERVED_CPUS)
    by_memory = max(1, int(memory_bytes // GIB // GIB_PER_BUILD_JOB)) if memory_bytes else 1
    measured_build = max(1, min(usable_cpus, by_memory, MAX_PARALLELISM))
    measured_tests = max(1, min(usable_cpus, MAX_PARALLELISM))
    forced_build = override(BUILD_JOBS_VARIABLE, environment)
    forced_tests = override(TEST_THREADS_VARIABLE, environment)
    return Plan(
        cpus=cpus,
        memory_gib=round(memory_bytes / GIB, 1) if memory_bytes else None,
        build_jobs=forced_build or measured_build,
        test_threads=forced_tests or measured_tests,
        build_jobs_source="override" if forced_build else "measured",
        test_threads_source="override" if forced_tests else "measured",
    )


def export_environment(target: Path, chosen: Plan) -> None:
    """Append to the GitHub environment file without disturbing earlier content."""
    try:
        info = target.lstat()
    except OSError as error:
        raise ResourceError("the environment file is unavailable") from error
    if not stat.S_ISREG(info.st_mode):
        raise ResourceError("the environment file must be a regular file")
    lines = f"CARGO_BUILD_JOBS={chosen.build_jobs}\nNEXTEST_TEST_THREADS={chosen.test_threads}\n"
    with target.open("a", encoding="utf-8", newline="\n") as stream:
        stream.write(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument(
        "--github-env",
        type=Path,
        help="append CARGO_BUILD_JOBS and NEXTEST_TEST_THREADS to this GitHub environment file",
    )
    args = parser.parse_args(argv)
    try:
        chosen = plan(detect_cpus(), detect_memory_bytes(), dict(os.environ))
        if args.github_env is not None:
            export_environment(args.github_env, chosen)
    except ResourceError as error:
        print(f"Runner resource sizing failed: {error}", file=sys.stderr)
        return 1
    print(json.dumps(asdict(chosen), sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
