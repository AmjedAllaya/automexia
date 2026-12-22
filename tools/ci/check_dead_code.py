#!/usr/bin/env python3
"""Require a written reason on every allowance that hides dead code.

`allow(dead_code)` and `allow(unused)` switch off the compiler's list of what
nothing uses. Each one has to say why with `reason = "..."`, so a reader can
judge it and remove it once the reason no longer holds. Vendored crates under
`third-party/` keep the source they were taken with and are exempt.
"""

from __future__ import annotations

import re
import sys
from pathlib import Path
from typing import Iterator

from check_architecture import tracked_rust_files
from check_command_productivity import rust_code_without_comments_and_literals
from source_map import SourceTree

ROOT = SourceTree.at(Path(__file__).resolve().parents[2])
EXEMPT_PREFIX = "third-party/"
SILENCING = {"dead_code", "unused"}
ATTRIBUTE = re.compile(r"#!?\[")
ALLOW = re.compile(r"\ballow\s*\(([^()]*)\)")
REASON = re.compile(r'\breason\s*=\s*r?#*"\s*[^"\s]')


def silencing_attributes(source: str) -> Iterator[tuple[int, str]]:
    """Yield the line and text of each attribute that allows dead code."""
    code = rust_code_without_comments_and_literals(source)
    for opening in ATTRIBUTE.finditer(code):
        depth, end = 1, opening.end()
        while end < len(code) and depth:
            depth += {"[": 1, "]": -1}.get(code[end], 0)
            end += 1
        lints = {
            lint.strip()
            for allowed in ALLOW.finditer(code, opening.start(), end)
            for lint in allowed[1].split(",")
        }
        if lints & SILENCING:
            yield source.count("\n", 0, opening.start()) + 1, source[opening.start():end]


def validate(root: Path = ROOT) -> int:
    """Raise ValueError for an allowance without a reason; return how many have one."""
    unexplained: list[str] = []
    explained = 0
    for name in tracked_rust_files(root):
        if name.startswith(EXEMPT_PREFIX):
            continue
        source = (root / name).read_text(encoding="utf-8")
        if "allow" not in source:
            continue
        for line, attribute in silencing_attributes(source):
            if REASON.search(attribute):
                explained += 1
            else:
                unexplained.append(f"{name}:{line}")
    if unexplained:
        raise ValueError(
            "dead code is allowed without a reason; delete the code, remove the "
            "allowance, or add reason = \"...\" to it:\n  " + "\n  ".join(unexplained)
        )
    return explained


def main(argv: list[str] | None = None) -> int:
    root = SourceTree.at(Path(argv[0]).resolve()) if argv else ROOT
    try:
        count = validate(root)
    except (OSError, ValueError) as error:
        print(error, file=sys.stderr)
        return 1
    print(f"PASS: all {count} dead-code allowances say why")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
