#!/usr/bin/env python3
"""Measure code-health debt and fail when a ratcheted measure gets worse.

The measures are read from the code itself: comments are removed, string
literals are blanked and `#[cfg(test)]` modules are dropped before anything is
counted, so documentation and commentary never change a result. Each measure is
recorded per workspace crate in `quality/baseline.json`. A pull request may
leave a ratcheted measure unchanged or lower it, but may not raise it; raising
one needs an explicit edit of the baseline that a reviewer can see.

Modes:

    python3 tools/ci/quality_metrics.py            # check against the baseline
    python3 tools/ci/quality_metrics.py --report   # print the current measures
    python3 tools/ci/quality_metrics.py --write    # record the current measures
"""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib

from source_map import SourceTree


ROOT = SourceTree.at(Path(__file__).resolve().parents[2])
BASELINE_RELATIVE = "quality/baseline.json"
SCHEMA = 1

LONG_FUNCTION_LINES = 100
LONG_FILE_LINES = 1500
LARGE_FILE_BYTES = 1024 * 1024
OUTSIDE_WORKSPACE = "(outside workspace)"

# A higher value of a ratcheted measure is worse. Informational measures are
# recorded and reported but never fail a check.
RATCHETED = (
    "long_functions",
    "long_files",
    "unwrap",
    "expect",
    "panic",
    "unsafe_keywords",
    "allow_dead_code",
    "os_cfg",
    "print_calls",
)
INFORMATIONAL = ("production_lines",)

# Files whose contents are not production code of a workspace crate.
NON_PRODUCTION_FILE = re.compile(
    r"(_tests?\.rs$|/tests?/|^tests/|/tests\.rs$|/benches/|/examples/|^fuzz/"
    r"|/test_support|^third-party/)"
)

UNWRAP = re.compile(r"\.\s*unwrap\s*\(\s*\)")
EXPECT = re.compile(r"\.\s*expect\s*\(")
PANIC = re.compile(r"\bpanic\s*!")
UNSAFE = re.compile(r"\bunsafe\b")
ALLOW_DEAD_CODE = re.compile(r"\ballow\s*\([^)]*\bdead_code\b")
PRINT_CALL = re.compile(r"\b(?:println|eprintln|print|eprint)\s*!")
CFG_START = re.compile(r"#!?\[\s*cfg(?:_attr)?\s*\(|\bcfg!\s*\(")
OS_PREDICATE = re.compile(
    r"\b(?:windows|unix|macos|linux|android|ios|wasm32|target_os|target_family"
    r"|target_arch)\b"
)
FUNCTION_HEAD = re.compile(
    r"\b(?:pub(?:\([^)]*\))?\s+)?(?:const\s+)?(?:async\s+)?(?:unsafe\s+)?"
    r"(?:extern\s+\"[^\"]*\"\s+)?fn\s+([A-Za-z_][A-Za-z0-9_]*)"
)
TEST_MODULE = re.compile(
    r"#\[cfg\(test\)\]\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+\s*\{"
)
RAW_STRING_START = re.compile(r"r(#*)\"")
CHAR_LITERAL = re.compile(r"'(\\.[^']*|[^\\'])'")


def strip_rust(source: str) -> str:
    """Remove comments and blank string and character literals, keeping lines."""
    out: list[str] = []
    index = 0
    length = len(source)
    while index < length:
        char = source[index]
        if source.startswith("//", index):
            end = source.find("\n", index)
            index = length if end < 0 else end
            continue
        if source.startswith("/*", index):
            depth = 1
            end = index + 2
            while end < length and depth:
                if source.startswith("/*", end):
                    depth += 1
                    end += 2
                elif source.startswith("*/", end):
                    depth -= 1
                    end += 2
                else:
                    end += 1
            out.append("\n" * source.count("\n", index, end))
            index = end
            continue
        if char == "r":
            raw = RAW_STRING_START.match(source, index)
            if raw:
                closing = '"' + raw.group(1)
                end = source.find(closing, raw.end())
                end = length if end < 0 else end + len(closing)
                out.append('"S"' + "\n" * source.count("\n", index, end))
                index = end
                continue
        if char == '"':
            end = index + 1
            while end < length:
                if source[end] == "\\":
                    end += 2
                    continue
                if source[end] == '"':
                    break
                end += 1
            out.append('"S"' + "\n" * source.count("\n", index, end))
            index = end + 1
            continue
        if char == "'":
            literal = CHAR_LITERAL.match(source, index, index + 12)
            if literal:
                out.append("'c'")
                index = literal.end()
                continue
        out.append(char)
        index += 1
    return "".join(out)


def strip_test_modules(code: str) -> str:
    """Remove `#[cfg(test)] mod` blocks from stripped code, keeping line count."""
    out: list[str] = []
    index = 0
    while True:
        found = TEST_MODULE.search(code, index)
        if not found:
            out.append(code[index:])
            return "".join(out)
        out.append(code[index : found.start()])
        end = found.end()
        depth = 1
        while end < len(code) and depth:
            if code[end] == "{":
                depth += 1
            elif code[end] == "}":
                depth -= 1
            end += 1
        out.append("\n" * code.count("\n", found.start(), end))
        index = end


def function_line_counts(code: str) -> list[int]:
    """Return the line span of every function that has a body."""
    spans: list[int] = []
    length = len(code)
    for head in FUNCTION_HEAD.finditer(code):
        index = head.end()
        depth = 0
        while index < length:
            char = code[index]
            if char in "([<":
                depth += 1
            elif char in ")]>":
                if not (char == ">" and code[index - 1] == "-"):
                    depth -= 1
            elif char == ";" and depth <= 0:
                break
            elif char == "{" and depth <= 0:
                break
            index += 1
        if index >= length or code[index] == ";":
            continue
        end = index
        braces = 0
        while end < length:
            if code[end] == "{":
                braces += 1
            elif code[end] == "}":
                braces -= 1
                if braces == 0:
                    break
            end += 1
        first = code.count("\n", 0, head.start()) + 1
        last = first + code.count("\n", head.start(), end + 1)
        spans.append(last - first + 1)
    return spans


def count_os_cfg(code: str) -> int:
    """Count cfg attributes and macros whose predicate names an OS or target."""
    total = 0
    for start in CFG_START.finditer(code):
        index = start.end()
        depth = 1
        while index < len(code) and depth:
            if code[index] == "(":
                depth += 1
            elif code[index] == ")":
                depth -= 1
            index += 1
        if OS_PREDICATE.search(code, start.end(), index):
            total += 1
    return total


def measure_source(source: str) -> dict[str, int]:
    """Measure one production Rust file."""
    code = strip_test_modules(strip_rust(source))
    return {
        "production_lines": sum(1 for line in code.split("\n") if line.strip()),
        "long_functions": sum(
            1 for span in function_line_counts(code) if span > LONG_FUNCTION_LINES
        ),
        "unwrap": len(UNWRAP.findall(code)),
        "expect": len(EXPECT.findall(code)),
        "panic": len(PANIC.findall(code)),
        "unsafe_keywords": len(UNSAFE.findall(code)),
        "allow_dead_code": len(ALLOW_DEAD_CODE.findall(code)),
        "os_cfg": count_os_cfg(code),
        "print_calls": len(PRINT_CALL.findall(code)),
    }


def tracked_files(root: Path) -> list[str]:
    """List tracked files, or every file below root when it is not a checkout."""
    try:
        listing = subprocess.run(
            ["git", "-C", str(root), "ls-files", "-z"],
            check=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
        ).stdout.decode("utf-8", "surrogateescape")
        names = [name for name in listing.split("\0") if name]
    except (OSError, subprocess.CalledProcessError):
        names = []
        for directory, children, filenames in os.walk(root):
            children[:] = [name for name in children if name not in {".git", "target"}]
            base = Path(directory)
            names.extend(
                (base / filename).relative_to(root).as_posix() for filename in filenames
            )
    return sorted(name for name in names if (root / name).is_file())


def workspace_members(root: Path) -> list[str]:
    """Return workspace member directories, longest first, from Cargo.toml."""
    manifest = root / "Cargo.toml"
    if not manifest.is_file():
        return []
    with manifest.open("rb") as source:
        members = tomllib.load(source).get("workspace", {}).get("members", [])
    directories: list[str] = []
    for member in members:
        if any(mark in member for mark in "*?["):
            directories.extend(
                path.relative_to(root).as_posix()
                for path in sorted(root.glob(member))
                if path.is_dir()
            )
        else:
            directories.append(member.strip("/"))
    return sorted(set(directories), key=lambda name: (-len(name), name))


def crate_of(path: str, members: list[str]) -> str:
    for member in members:
        if path == member or path.startswith(member + "/"):
            return member
    return OUTSIDE_WORKSPACE


def measure(root: Path = ROOT) -> dict[str, object]:
    """Measure every production Rust file and the large tracked files."""
    files = tracked_files(root)
    members = workspace_members(root)
    crates: dict[str, dict[str, int]] = {}
    for name in files:
        if not name.endswith(".rs") or NON_PRODUCTION_FILE.search(name):
            continue
        try:
            source = (root / name).read_text(encoding="utf-8", errors="replace")
        except OSError:
            continue
        measures = measure_source(source)
        totals = crates.setdefault(
            crate_of(name, members),
            {key: 0 for key in (*INFORMATIONAL, *RATCHETED)},
        )
        for key, value in measures.items():
            totals[key] += value
        if measures["production_lines"] > LONG_FILE_LINES:
            totals["long_files"] += 1
    large = sorted(
        name for name in files if (root / name).stat().st_size > LARGE_FILE_BYTES
    )
    return {
        "schema": SCHEMA,
        "rust": {name: crates[name] for name in sorted(crates)},
        "files_over_1_mib": large,
    }


def compare(
    baseline: dict[str, object], current: dict[str, object]
) -> tuple[list[str], list[str]]:
    """Return failures for measures that got worse and notices for ones that fell."""
    failures: list[str] = []
    notices: list[str] = []
    recorded = baseline.get("rust", {})
    for crate, measures in current["rust"].items():  # type: ignore[union-attr]
        previous = recorded.get(crate, {}) if isinstance(recorded, dict) else {}
        for key in RATCHETED:
            now = measures.get(key, 0)
            before = previous.get(key, 0)
            if now > before:
                failures.append(
                    f"{crate}: {key} rose from {before} to {now}; remove the cause "
                    f"or raise {BASELINE_RELATIVE} in the same pull request"
                )
            elif now < before:
                notices.append(
                    f"{crate}: {key} fell from {before} to {now}; lower "
                    f"{BASELINE_RELATIVE} to keep the gain"
                )
    allowed = set(baseline.get("files_over_1_mib", []))  # type: ignore[arg-type]
    for name in current["files_over_1_mib"]:  # type: ignore[union-attr]
        if name not in allowed:
            failures.append(
                f"{name}: tracked file is over 1 MiB and is not in "
                f"{BASELINE_RELATIVE}"
            )
    return failures, notices


def load_baseline(root: Path) -> dict[str, object]:
    path = root / BASELINE_RELATIVE
    try:
        with path.open("r", encoding="utf-8") as source:
            baseline = json.load(source)
    except FileNotFoundError as error:
        raise ValueError(f"{BASELINE_RELATIVE} is missing; run with --write") from error
    if not isinstance(baseline, dict) or baseline.get("schema") != SCHEMA:
        raise ValueError(f"{BASELINE_RELATIVE} has an unsupported schema")
    return baseline


def render(measures: dict[str, object]) -> str:
    """Render the baseline: ratcheted measures only, so it changes rarely."""
    recorded = {
        "schema": measures["schema"],
        "files_over_1_mib": measures["files_over_1_mib"],
        "rust": {
            crate: {key: values[key] for key in RATCHETED}
            for crate, values in measures["rust"].items()  # type: ignore[union-attr]
        },
    }
    return json.dumps(recorded, indent=2, sort_keys=True) + "\n"


def validate(root: Path = ROOT) -> int:
    """Fail when a ratcheted measure got worse; return the number of measures."""
    baseline = load_baseline(root)
    current = measure(root)
    failures, notices = compare(baseline, current)
    for notice in notices:
        print(f"NOTICE: {notice}", file=sys.stderr)
    if failures:
        raise ValueError(
            "quality ratchet failed:\n  " + "\n  ".join(failures)
        )
    return len(current["rust"]) * len(RATCHETED)  # type: ignore[arg-type]


def report(measures: dict[str, object]) -> str:
    columns = (*INFORMATIONAL, *RATCHETED)
    lines = ["crate".ljust(36) + "".join(key[:14].rjust(16) for key in columns)]
    for crate, values in measures["rust"].items():  # type: ignore[union-attr]
        lines.append(
            crate.ljust(36) + "".join(str(values[key]).rjust(16) for key in columns)
        )
    large = measures["files_over_1_mib"]
    lines.append(f"tracked files over 1 MiB: {len(large)}")  # type: ignore[arg-type]
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--write", action="store_true", help="record the baseline")
    mode.add_argument("--report", action="store_true", help="print the measures")
    parser.add_argument("--root", type=Path, default=ROOT, help="repository root")
    args = parser.parse_args(argv)
    try:
        if args.write:
            measures = measure(args.root)
            target = args.root / BASELINE_RELATIVE
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(render(measures), encoding="utf-8", newline="\n")
            print(f"wrote {BASELINE_RELATIVE}")
        elif args.report:
            print(report(measure(args.root)))
        else:
            count = validate(args.root)
            print(f"PASS: {count} ratcheted code-health measures did not get worse")
    except ValueError as error:
        print(error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
