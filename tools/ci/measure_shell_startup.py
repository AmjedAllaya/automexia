#!/usr/bin/env python3
"""Measure what each shell pays to load the Automexia shell integration.

Every new pane starts a shell that reads one integration script, so the cost
is paid once per pane, before the first prompt. Two parts make it up:

* parse: the shell reading and compiling the script (``bash -n``, ``zsh -n``,
  ``fish -n``, PowerShell's parser), which is what lazy loading could remove;
* startup work: everything the script then runs while it is sourced, such as
  publishing the shell identity and defining its hooks.

The tool runs each shell in fresh processes, in this order for every sample:
a reference process that does nothing, then the same shell loading the
integration. The reported figure is the median of the per-sample differences,
so process creation, which both processes pay, cancels out, and drift on a
shared machine reaches both sides alike. Nothing here gates on an absolute
time unless ``--ceiling`` asks for it: hosted runners vary too much for that,
and the table is evidence to read.

The load measurement is only valid when the integration really loaded, so one
unmeasured run first checks that the shell reports the integration's own
loaded flag. A shell that is not installed is reported and skipped unless
``--require`` names it. The shell runs in a throwaway home directory, with no
user configuration, and the repository is only read.

Processes start from typed argument vectors with a timeout and bounded output;
nothing goes through a shell command string.
"""
from __future__ import annotations

import argparse
import dataclasses
import json
import math
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from typing import Callable, Mapping, Sequence

ROOT = Path(__file__).resolve().parents[2]
INTEGRATION = ROOT / "shell-integration"

DEFAULT_SAMPLES = 25
MIN_SAMPLES = 3
MAX_SAMPLES = 200
RUN_TIMEOUT_SECONDS = 60.0
MAX_OUTPUT_BYTES = 1024 * 1024
WITNESS = "AUTOMEXIA_LOAD_WITNESS"

# Variables that change what a shell reads at startup. A measurement must not
# depend on whoever runs it.
STRIPPED_ENVIRONMENT = (
    "BASH_ENV",
    "ENV",
    "ZDOTDIR",
    "PROMPT_COMMAND",
    "AUTOMEXIA_CONFIG_HOME",
    "AUTOMEXIA_PLAIN_LS",
    "AUTOMEXIA_AMX",
    "AUTOMEXIA_SSH",
)


class MeasurementError(RuntimeError):
    """A shell failed, timed out, or did not load the integration."""


# --- statistics --------------------------------------------------------------

def percentile(values: Sequence[float], fraction: float) -> float:
    """Nearest-rank percentile, so a reported value is always a measured one."""
    if not values:
        raise ValueError("at least one value is required")
    if not 0.0 < fraction <= 1.0:
        raise ValueError("fraction must be in (0, 1]")
    ordered = sorted(values)
    return ordered[max(0, math.ceil(len(ordered) * fraction) - 1)]


@dataclasses.dataclass(frozen=True)
class Summary:
    median: float
    p10: float
    p90: float
    minimum: float
    samples: int

    def as_json(self) -> dict[str, float | int]:
        return {
            "median_ms": round(self.median, 3),
            "p10_ms": round(self.p10, 3),
            "p90_ms": round(self.p90, 3),
            "min_ms": round(self.minimum, 3),
            "samples": self.samples,
        }


def summarize(deltas: Sequence[float]) -> Summary:
    if not deltas:
        raise ValueError("at least one sample is required")
    return Summary(
        median=statistics.median(deltas),
        p10=percentile(deltas, 0.10),
        p90=percentile(deltas, 0.90),
        minimum=min(deltas),
        samples=len(deltas),
    )


# --- shells ------------------------------------------------------------------

def powershell_literal(text: str) -> str:
    """A single-quoted PowerShell string: no expansion, quotes doubled."""
    return "'" + text.replace("'", "''") + "'"


@dataclasses.dataclass(frozen=True)
class ShellSpec:
    name: str
    candidates: tuple[str, ...]
    script: Path
    # (executable, script, empty_file) -> argument vector
    reference: Callable[[str, Path, Path], list[str]]
    load: Callable[[str, Path, Path], list[str]]
    parse_reference: Callable[[str, Path, Path], list[str]]
    parse: Callable[[str, Path, Path], list[str]]
    witness: Callable[[str, Path, Path], list[str]]
    version: Callable[[str], list[str]]
    default_platforms: tuple[str, ...]




def _bash_reference(exe: str, script: Path, empty: Path) -> list[str]:
    return [exe, "--noprofile", "--norc", "-c", ":"]


def _bash_load(exe: str, script: Path, empty: Path) -> list[str]:
    return [exe, "--noprofile", "--norc", "-c", f". {_posix_quote(str(script))}"]


def _bash_witness(exe: str, script: Path, empty: Path) -> list[str]:
    return [
        exe, "--noprofile", "--norc", "-c",
        f". {_posix_quote(str(script))}; "
        f"[[ -n ${{__automexia_prompt_generation+x}} ]] && printf '{WITNESS}'",
    ]


def _bash_parse_reference(exe: str, script: Path, empty: Path) -> list[str]:
    return [exe, "--noprofile", "--norc", "-n", str(empty)]


def _bash_parse(exe: str, script: Path, empty: Path) -> list[str]:
    return [exe, "--noprofile", "--norc", "-n", str(script)]


def _zsh_reference(exe: str, script: Path, empty: Path) -> list[str]:
    return [exe, "-f", "-c", ":"]


def _zsh_load(exe: str, script: Path, empty: Path) -> list[str]:
    return [exe, "-f", "-c", f". {_posix_quote(str(script))}"]


def _zsh_witness(exe: str, script: Path, empty: Path) -> list[str]:
    return [
        exe, "-f", "-c",
        f". {_posix_quote(str(script))}; "
        f"[[ -n ${{AUTOMEXIA_ZSH_INTEGRATION_LOADED:-}} ]] && printf '{WITNESS}'",
    ]


def _zsh_parse_reference(exe: str, script: Path, empty: Path) -> list[str]:
    return [exe, "-f", "-n", str(empty)]


def _zsh_parse(exe: str, script: Path, empty: Path) -> list[str]:
    return [exe, "-f", "-n", str(script)]


def _fish_reference(exe: str, script: Path, empty: Path) -> list[str]:
    return [exe, "--no-config", "-c", ":"]


def _fish_load(exe: str, script: Path, empty: Path) -> list[str]:
    return [exe, "--no-config", "-c", f"source {_posix_quote(str(script))}"]


def _fish_witness(exe: str, script: Path, empty: Path) -> list[str]:
    return [
        exe, "--no-config", "-c",
        f"source {_posix_quote(str(script))}; "
        f"set -q AUTOMEXIA_FISH_INTEGRATION_LOADED; and printf '{WITNESS}'",
    ]


def _fish_parse_reference(exe: str, script: Path, empty: Path) -> list[str]:
    return [exe, "--no-config", "-n", str(empty)]


def _fish_parse(exe: str, script: Path, empty: Path) -> list[str]:
    return [exe, "--no-config", "-n", str(script)]


_POWERSHELL_FLAGS = ["-NoLogo", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass"]


def _powershell_reference(exe: str, script: Path, empty: Path) -> list[str]:
    # An interactive session resolves its first command and imports the editor
    # module (PSReadLine) before its first prompt whether or not the
    # integration exists, so the reference does both and the integration is not
    # charged for work that the console host would do anyway.
    return [
        exe, *_POWERSHELL_FLAGS, "-Command",
        "$null = Import-Module PSReadLine -ErrorAction SilentlyContinue",
    ]


def _powershell_load(exe: str, script: Path, empty: Path) -> list[str]:
    return [exe, *_POWERSHELL_FLAGS, "-Command", f". {powershell_literal(str(script))}"]


def _powershell_witness(exe: str, script: Path, empty: Path) -> list[str]:
    return [
        exe, *_POWERSHELL_FLAGS, "-Command",
        f". {powershell_literal(str(script))}; "
        f"if ($global:AutomexiaShellIntegrationLoaded) {{ [Console]::Out.Write('{WITNESS}') }}",
    ]


_PARSE_PRELUDE = "$e = $null; $t = $null; "


def _powershell_parse_reference(exe: str, script: Path, empty: Path) -> list[str]:
    return [
        exe, *_POWERSHELL_FLAGS, "-Command",
        _PARSE_PRELUDE
        + "[void][System.Management.Automation.Language.Parser]::ParseInput('', [ref]$t, [ref]$e)",
    ]


def _powershell_parse(exe: str, script: Path, empty: Path) -> list[str]:
    return [
        exe, *_POWERSHELL_FLAGS, "-Command",
        _PARSE_PRELUDE
        + "[void][System.Management.Automation.Language.Parser]::ParseFile("
        + f"{powershell_literal(str(script))}, [ref]$t, [ref]$e)",
    ]


def _posix_quote(text: str) -> str:
    return "'" + text.replace("'", "'\\''") + "'"


def _version_flag(exe: str) -> list[str]:
    return [exe, "--version"]


def _powershell_version(exe: str) -> list[str]:
    return [exe, "-NoLogo", "-NoProfile", "-NonInteractive", "-Command", "$PSVersionTable.PSVersion.ToString()"]


POSIX = ("linux", "darwin")
WINDOWS = ("win32",)

SHELLS: dict[str, ShellSpec] = {
    "bash": ShellSpec(
        "bash", ("bash",), INTEGRATION / "bash/automexia.bash",
        _bash_reference, _bash_load, _bash_parse_reference, _bash_parse, _bash_witness,
        _version_flag, POSIX,
    ),
    "zsh": ShellSpec(
        "zsh", ("zsh",), INTEGRATION / "zsh/automexia.zsh",
        _zsh_reference, _zsh_load, _zsh_parse_reference, _zsh_parse, _zsh_witness,
        _version_flag, POSIX,
    ),
    "fish": ShellSpec(
        "fish", ("fish",), INTEGRATION / "fish/automexia.fish",
        _fish_reference, _fish_load, _fish_parse_reference, _fish_parse, _fish_witness,
        _version_flag, POSIX,
    ),
    "pwsh": ShellSpec(
        "pwsh", ("pwsh",), INTEGRATION / "powershell/automexia.ps1",
        _powershell_reference, _powershell_load, _powershell_parse_reference,
        _powershell_parse, _powershell_witness, _powershell_version, POSIX + WINDOWS,
    ),
    "powershell": ShellSpec(
        "powershell", ("powershell",), INTEGRATION / "powershell/automexia.ps1",
        _powershell_reference, _powershell_load, _powershell_parse_reference,
        _powershell_parse, _powershell_witness, _powershell_version, WINDOWS,
    ),
}


def default_shells(platform: str) -> list[str]:
    return [name for name, spec in SHELLS.items() if platform in spec.default_platforms]


def find_shell(spec: ShellSpec, which: Callable[[str], str | None] = shutil.which) -> str | None:
    for candidate in spec.candidates:
        found = which(candidate)
        if found:
            return found
    return None


# --- running -----------------------------------------------------------------

def measurement_environment(base: Mapping[str, str], home: Path) -> dict[str, str]:
    environment = {key: value for key, value in base.items() if key not in STRIPPED_ENVIRONMENT}
    environment.update(
        HOME=str(home),
        XDG_CONFIG_HOME=str(home / ".config"),
        XDG_CACHE_HOME=str(home / ".cache"),
        XDG_DATA_HOME=str(home / ".local" / "share"),
        TERM="xterm-256color",
        TERM_PROGRAM="Automexia",
        AUTOMEXIA_SHELL_INTEGRATION="1",
    )
    return environment


Runner = Callable[[Sequence[str], Mapping[str, str]], tuple[float, bytes]]


def run_once(command: Sequence[str], environment: Mapping[str, str]) -> tuple[float, bytes]:
    """Wall time in milliseconds and standard output of one finished process."""
    started = time.perf_counter_ns()
    try:
        completed = subprocess.run(
            list(command),
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env=dict(environment),
            check=False,
            timeout=RUN_TIMEOUT_SECONDS,
        )
    except subprocess.TimeoutExpired as error:
        raise MeasurementError(f"{command[0]} passed its {RUN_TIMEOUT_SECONDS:.0f} s deadline") from error
    elapsed = (time.perf_counter_ns() - started) / 1_000_000
    if len(completed.stdout) > MAX_OUTPUT_BYTES or len(completed.stderr) > MAX_OUTPUT_BYTES:
        raise MeasurementError(f"{command[0]} exceeded its output ceiling")
    if completed.returncode != 0:
        detail = completed.stderr.decode("utf-8", errors="replace").strip().splitlines()
        raise MeasurementError(
            f"{command[0]} exited with {completed.returncode}: {detail[0][:200] if detail else 'no stderr'}"
        )
    return elapsed, completed.stdout


def paired_deltas(
    reference: Sequence[str],
    subject: Sequence[str],
    environment: Mapping[str, str],
    samples: int,
    runner: Runner = run_once,
) -> list[float]:
    """Subject minus reference wall time for each interleaved pair, in ms.

    One pair is run first and discarded, so the first read of the shell's own
    files from disk is not charged to either side.
    """
    runner(reference, environment)
    runner(subject, environment)
    deltas: list[float] = []
    for _ in range(samples):
        base, _ = runner(reference, environment)
        loaded, _ = runner(subject, environment)
        deltas.append(loaded - base)
    return deltas


@dataclasses.dataclass
class ShellResult:
    name: str
    executable: str | None
    version: str
    script_bytes: int
    parse: Summary | None
    load: Summary | None
    reference_ms: float | None
    note: str = ""

    def as_json(self) -> dict[str, object]:
        return {
            "shell": self.name,
            "executable": Path(self.executable).name if self.executable else None,
            "version": self.version,
            "script_bytes": self.script_bytes,
            "parse": self.parse.as_json() if self.parse else None,
            "load": self.load.as_json() if self.load else None,
            "reference_median_ms": round(self.reference_ms, 3) if self.reference_ms is not None else None,
            "note": self.note,
        }


def shell_version(
    spec: ShellSpec, executable: str, environment: Mapping[str, str], runner: Runner = run_once
) -> str:
    try:
        _, output = runner(spec.version(executable), environment)
    except MeasurementError:
        return "unknown"
    lines = output.decode("utf-8", errors="replace").strip().splitlines()
    return lines[0][:120] if lines else "unknown"


def measure_shell(
    spec: ShellSpec,
    executable: str,
    samples: int,
    environment: Mapping[str, str],
    scratch: Path,
    runner: Runner = run_once,
) -> ShellResult:
    empty = scratch / "empty.txt"
    empty.write_text("", encoding="utf-8")
    script = spec.script
    version = shell_version(spec, executable, environment, runner)

    witnessed = runner(spec.witness(executable, script, empty), environment)[1]
    if WITNESS.encode("ascii") not in witnessed:
        raise MeasurementError(
            f"{spec.name} did not report the integration as loaded, so its load time would be meaningless"
        )

    load = paired_deltas(
        spec.reference(executable, script, empty),
        spec.load(executable, script, empty),
        environment,
        samples,
        runner,
    )
    parse = paired_deltas(
        spec.parse_reference(executable, script, empty),
        spec.parse(executable, script, empty),
        environment,
        samples,
        runner,
    )
    reference_ms = statistics.median(
        runner(spec.reference(executable, script, empty), environment)[0] for _ in range(max(3, samples // 5))
    )
    return ShellResult(
        name=spec.name,
        executable=executable,
        version=version,
        script_bytes=script.stat().st_size,
        parse=summarize(parse),
        load=summarize(load),
        reference_ms=reference_ms,
    )


# --- reporting ---------------------------------------------------------------

def render_markdown(results: Sequence[ShellResult], samples: int) -> str:
    lines = [
        "### Shell integration load time",
        "",
        f"Per new shell, median of {samples} paired differences against an idle shell of the "
        "same kind (milliseconds). Parse is the shell reading the script; startup work is "
        "what the script runs while it loads. Read ratios, not absolute times: shared "
        "runners vary.",
        "",
        "| Shell | Version | Script KiB | Idle shell | Parse | Startup work | Load (median) | Load (p90) |",
        "| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |",
    ]
    for result in results:
        if result.load is None or result.parse is None or result.reference_ms is None:
            lines.append(f"| {result.name} | - | - | - | - | - | - | {result.note or 'skipped'} |")
            continue
        work = max(0.0, result.load.median - result.parse.median)
        lines.append(
            f"| {result.name} | {result.version} | {result.script_bytes / 1024:.1f} | "
            f"{result.reference_ms:.1f} | {result.parse.median:.1f} | {work:.1f} | "
            f"{result.load.median:.1f} | {result.load.p90:.1f} |"
        )
    lines.append("")
    return "\n".join(lines)


def check_ceilings(results: Sequence[ShellResult], ceilings: Mapping[str, float]) -> list[str]:
    failures = []
    by_name = {result.name: result for result in results}
    for name, limit in ceilings.items():
        result = by_name.get(name)
        if result is None or result.load is None:
            failures.append(f"{name} has a ceiling but was not measured")
        elif result.load.p90 > limit:
            failures.append(
                f"{name} load p90 {result.load.p90:.1f} ms is over its {limit:.1f} ms ceiling"
            )
    return failures


# --- command line ------------------------------------------------------------

def parse_ceiling(text: str) -> tuple[str, float]:
    name, separator, value = text.partition("=")
    if not separator or name not in SHELLS:
        raise argparse.ArgumentTypeError("a ceiling is SHELL=MILLISECONDS for one of: " + ", ".join(SHELLS))
    try:
        limit = float(value)
    except ValueError as error:
        raise argparse.ArgumentTypeError("a ceiling needs a number of milliseconds") from error
    if not math.isfinite(limit) or limit <= 0:
        raise argparse.ArgumentTypeError("a ceiling must be a positive, finite number of milliseconds")
    return name, limit


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--shell", action="append", choices=sorted(SHELLS),
                        help="shell to measure (repeatable); default: every shell this platform supports")
    parser.add_argument("--require", action="append", choices=sorted(SHELLS), default=[],
                        help="fail when this shell is not installed (repeatable)")
    parser.add_argument("--samples", type=int, default=DEFAULT_SAMPLES,
                        help=f"paired samples per measurement ({MIN_SAMPLES}-{MAX_SAMPLES})")
    parser.add_argument("--ceiling", action="append", type=parse_ceiling, default=[],
                        help="fail when a shell's load p90 exceeds SHELL=MS (repeatable)")
    parser.add_argument("--json", type=Path, help="write the results as JSON")
    parser.add_argument("--summary", type=Path, help="append the Markdown table to this file")
    return parser


def main(argv: Sequence[str] | None = None) -> int:
    arguments = build_parser().parse_args(argv)
    if not MIN_SAMPLES <= arguments.samples <= MAX_SAMPLES:
        print(f"--samples must be between {MIN_SAMPLES} and {MAX_SAMPLES}", file=sys.stderr)
        return 2
    selected = arguments.shell or default_shells(sys.platform)
    for name in arguments.require:
        if name not in selected:
            selected.append(name)

    results: list[ShellResult] = []
    failures: list[str] = []
    with tempfile.TemporaryDirectory(prefix="automexia-shell-startup-") as scratch_name:
        scratch = Path(scratch_name)
        home = scratch / "home"
        home.mkdir()
        environment = measurement_environment(os.environ, home)
        for name in selected:
            spec = SHELLS[name]
            executable = find_shell(spec)
            if executable is None:
                note = "not installed"
                results.append(ShellResult(name, None, "-", spec.script.stat().st_size, None, None, None, note))
                if name in arguments.require:
                    failures.append(f"{name} is required but is not installed")
                print(f"{name}: {note}", file=sys.stderr)
                continue
            try:
                result = measure_shell(spec, executable, arguments.samples, environment, scratch)
            except MeasurementError as error:
                failures.append(f"{name}: {error}")
                print(f"{name}: {error}", file=sys.stderr)
                continue
            results.append(result)
            print(f"{name}: load {result.load.median:.1f} ms, parse {result.parse.median:.1f} ms", file=sys.stderr)

    failures.extend(check_ceilings(results, dict(arguments.ceiling)))
    report = render_markdown(results, arguments.samples)
    print(report)
    if arguments.summary:
        with arguments.summary.open("a", encoding="utf-8") as handle:
            handle.write(report + "\n")
    if arguments.json:
        arguments.json.write_text(
            json.dumps({"schema": 1, "samples": arguments.samples, "shells": [r.as_json() for r in results]},
                       indent=2, sort_keys=True) + "\n",
            encoding="utf-8",
        )
    for failure in failures:
        print(f"::error title=Shell startup::{failure}" if os.environ.get("GITHUB_ACTIONS") else f"error: {failure}",
              file=sys.stderr)
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
