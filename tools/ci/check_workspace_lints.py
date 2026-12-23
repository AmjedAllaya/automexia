#!/usr/bin/env python3
"""Check that every first-party workspace member uses the shared lint table.

The root manifest defines `[workspace.lints]`. A member opts in with
`[lints] workspace = true`. Vendored crates under `third-party/` keep the lint
settings they were taken with and are exempt. A member cannot both opt in and
add lint tables of its own, because Cargo rejects that combination, so any
crate-specific rule belongs in the root table or in a source attribute.
"""

from __future__ import annotations

import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
EXEMPT_PREFIX = "third-party/"


def read_toml(path: Path) -> dict:
    with path.open("rb") as source:
        return tomllib.load(source)


def validate(root: Path = ROOT) -> int:
    """Raise ValueError when a member does not opt in; return the members checked."""
    workspace = read_toml(root / "Cargo.toml").get("workspace", {})
    if not workspace.get("lints"):
        raise ValueError("Cargo.toml: [workspace.lints] is missing or empty")
    missing: list[str] = []
    checked = 0
    for member in workspace.get("members", []):
        if member.startswith(EXEMPT_PREFIX):
            continue
        checked += 1
        manifest = read_toml(root / member / "Cargo.toml")
        if manifest.get("lints", {}).get("workspace") is not True:
            missing.append(member)
    if missing:
        raise ValueError(
            "workspace members that do not opt in to the shared lints; add "
            "'[lints]' with 'workspace = true' to: " + ", ".join(sorted(missing))
        )
    return checked


def main(argv: list[str] | None = None) -> int:
    root = Path(argv[0]) if argv else ROOT
    try:
        checked = validate(root)
    except (ValueError, OSError, KeyError, tomllib.TOMLDecodeError) as error:
        print(f"FAIL: {error}", file=sys.stderr)
        return 1
    print(f"PASS: {checked} workspace members use the shared lints")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
