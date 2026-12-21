#!/usr/bin/env python3
"""Keep exact-pinned Cargo dependencies out of Dependabot's grouped updates.

A dependency written as `name = "=1.2.3"` is a reviewed pin: other policy checks
hold its exact string, so a Dependabot bump of it can never pass on its own and
fails every job of the grouped pull request it joins. Those crates are updated by
hand, so each one must be ignored in `.github/dependabot.yml`, and an ignore entry
must not outlive its pin. See `docs/CI-ASSURANCE.md`, "Dependabot and exact pins".
"""
from __future__ import annotations

import os
from pathlib import Path
import re
import sys
import tomllib

import yaml

ROOT = Path(__file__).resolve().parents[2]
EXCLUDED_PARTS = {".git", "target", "node_modules", ".automexia-private"}
DEPENDENCY_TABLES = ("dependencies", "dev-dependencies", "build-dependencies")
MAX_MANIFEST_BYTES = 1024 * 1024


def normalize(name: str) -> str:
    """Cargo treats `-` and `_` alike in package names."""
    return name.lower().replace("_", "-")


def manifests(root: Path) -> list[Path]:
    found: list[Path] = []
    for directory, children, filenames in os.walk(root):
        children[:] = sorted(name for name in children if name not in EXCLUDED_PARTS)
        if "Cargo.toml" in filenames:
            found.append(Path(directory) / "Cargo.toml")
    return sorted(found)


def exact_pins(root: Path = ROOT) -> dict[str, list[str]]:
    """Map each exactly pinned package name to the manifests that pin it."""
    pins: dict[str, list[str]] = {}

    def scan(table: object, manifest: str) -> None:
        if not isinstance(table, dict):
            return
        for key, spec in table.items():
            version = spec if isinstance(spec, str) else spec.get("version") if isinstance(spec, dict) else None
            if isinstance(version, str) and version.strip().startswith("="):
                package = spec.get("package", key) if isinstance(spec, dict) else key
                pins.setdefault(normalize(str(package)), []).append(manifest)

    for path in manifests(root):
        if path.stat().st_size > MAX_MANIFEST_BYTES:
            raise ValueError(f"{path.relative_to(root).as_posix()} exceeds the manifest size bound")
        data = tomllib.loads(path.read_text(encoding="utf-8"))
        name = path.relative_to(root).as_posix()
        for table in DEPENDENCY_TABLES:
            scan(data.get(table), name)
        scan(data.get("workspace", {}).get("dependencies") if isinstance(data.get("workspace"), dict) else None, name)
        for target in (data.get("target") or {}).values():
            if isinstance(target, dict):
                for table in DEPENDENCY_TABLES:
                    scan(target.get(table), name)
    return pins


def ignored_crates(config: object) -> set[str]:
    """Crates a cargo update entry ignores completely (no version or type limit)."""
    ignored: set[str] = set()
    updates = config.get("updates") if isinstance(config, dict) else None
    for entry in updates if isinstance(updates, list) else []:
        if not isinstance(entry, dict) or entry.get("package-ecosystem") != "cargo":
            continue
        for item in entry.get("ignore") or []:
            if (isinstance(item, dict) and set(item) == {"dependency-name"}
                    and isinstance(item["dependency-name"], str)
                    and re.fullmatch(r"[A-Za-z0-9_-]+", item["dependency-name"])):
                ignored.add(normalize(item["dependency-name"]))
    return ignored


def validate(root: Path = ROOT) -> dict[str, int]:
    pins = exact_pins(root)
    config = yaml.safe_load((root / ".github/dependabot.yml").read_text(encoding="utf-8"))
    ignored = ignored_crates(config)
    unprotected = sorted(set(pins) - ignored)
    if unprotected:
        raise ValueError(
            "exact-pinned crates are missing from the Cargo ignore list in .github/dependabot.yml: "
            + ", ".join(f"{name} ({pins[name][0]})" for name in unprotected)
        )
    stale = sorted(ignored - set(pins))
    if stale:
        raise ValueError(
            "Cargo ignore entries in .github/dependabot.yml name crates that are no longer exactly pinned: "
            + ", ".join(stale)
        )
    return {"pinned": len(pins)}


def main() -> int:
    try:
        counts = validate()
    except (OSError, ValueError, yaml.YAMLError, tomllib.TOMLDecodeError) as error:
        print(f"FAIL: {error}", file=sys.stderr)
        return 1
    print(f"Dependabot ignores all {counts['pinned']} exact-pinned Cargo crates.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
