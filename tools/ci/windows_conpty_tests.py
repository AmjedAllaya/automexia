"""Run the Windows console tests with the pinned console beside them.

Releases ship the console pinned in packaging/windows/conpty-runtime.json, which
behaves differently from the one built into Windows. The loader only looks next
to the running program, so each test program is copied into a fresh folder with
the verified console beside it; nothing is added to Cargo's own build folders.
"""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

import published_update
import windows_conpty_runtime as runtime
from check_inline_pipeline import test_count


ROOT = Path(__file__).resolve().parents[2]
RECIPE_PATH = "packaging/windows/conpty-runtime.json"
BUILD_SECONDS = 2400
RUN_SECONDS = 600
# Each selection is (cargo arguments, test program arguments).
# Run on every change: the console host itself, and the terminal's handling of
# the console's resize and clear-screen output, which differ between versions.
# The clear-screen tests are opt-in; the hosted runner has no WSL distribution.
ALWAYS = (
    (("-p", "teletypewriter"), ()),
    (("-p", "rio-vt", "--test", "live_resize"), ()),
    (("-p", "rio-vt", "--test", "ctrl_l_clear"), ("--ignored", "--skip", "wsl")),
)
# Table output is why the console is bundled (ADR 0082). Its transport test builds
# the whole application, so it runs only when the pinned version changes.
ON_NEW_CONSOLE = ((("-p", "automexia-terminal", "--test", "inline_pipeline_native"), ()),)


def test_programs(output: str) -> list[tuple[Path, Path]]:
    """The (program, package folder) of each test program in Cargo's messages."""
    found = []
    for line in output.splitlines():
        if not line.startswith("{"):
            continue
        message = json.loads(line)
        if (message.get("reason") == "compiler-artifact" and message.get("executable")
                and message.get("profile", {}).get("test") is True):
            found.append((Path(message["executable"]), Path(message["manifest_path"]).parent))
    return found


def run_selection(selection: tuple[str, ...], arguments: tuple[str, ...] = (), run=subprocess.run) -> None:
    command = ["cargo", "test", "--locked", *selection]
    build = run([*command, "--no-run", "--message-format=json-render-diagnostics"],
                cwd=ROOT, check=True, stdout=subprocess.PIPE, encoding="utf-8", timeout=BUILD_SECONDS)
    programs = test_programs(build.stdout)
    output = []
    for program, package in programs:
        folder = Path(tempfile.mkdtemp(prefix="conpty-tests-")).resolve()
        try:
            copy = folder / program.name
            shutil.copy2(program, copy)
            runtime.prepare_runtime(folder, runtime.pe_architecture(copy))
            print(f"[console tests] {program.name} with ConPTY {runtime.runtime_version()}", flush=True)
            result = run([str(copy), *arguments], cwd=package, env=dict(os.environ, CARGO_MANIFEST_DIR=str(package)),
                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8",
                         errors="replace", timeout=RUN_SECONDS)
            print(result.stdout, flush=True)
            if result.returncode != 0:
                raise SystemExit(f"{program.name} failed beside the bundled console")
            output.append(result.stdout)
        finally:
            # A console host can hold its own file for a moment after it exits.
            shutil.rmtree(folder, ignore_errors=True)
    # A selection that matches no test must not pass.
    test_count("\n".join(output))


def selections(since: str) -> tuple[tuple[tuple[str, ...], tuple[str, ...]], ...]:
    if published_update.paths_changed(since, (RECIPE_PATH,)):
        return ALWAYS + ON_NEW_CONSOLE
    print("[console tests] the pinned console is unchanged; skipping the table transport test", flush=True)
    return ALWAYS


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--since", default="", help="commit to compare the pinned version with; unknown runs everything")
    args = parser.parse_args(argv)
    for selection, arguments in selections(args.since):
        run_selection(selection, arguments)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
