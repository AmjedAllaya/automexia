#!/usr/bin/env python3
"""Where a source file that the repository checks name now lives.

Checks and contracts name source files by path. When a file moves, record it once
in `source-map.toml` and every check follows it, instead of rewriting each path
they hold. The name on the left stays the file's name in the checks; the path on
the right is where the file is now.

A check gets this by joining names onto `REPOSITORY`, the checkout root:
`ROOT / "crate/src/file.rs"` opens the file wherever it is now, however many
steps the join takes. A check that compares names with a directory listing passes
what it found through `logical_path`. A tree without a map, such as a test
fixture, resolves every name to itself.
"""

from __future__ import annotations

import os
import shutil
import sys
import tomllib
from functools import lru_cache
from pathlib import Path, PurePath, PurePosixPath

ROOT = Path(__file__).resolve().parents[2]
MAP_RELATIVE = "tools/ci/source-map.toml"
MAX_MAP_BYTES = 1024 * 1024
MAX_ENTRIES = 4096


@lru_cache(maxsize=64)
def _read(path: str, stamp: tuple[int, int]) -> tuple[tuple[str, str], ...]:
    if stamp[1] > MAX_MAP_BYTES:
        raise ValueError(f"{MAP_RELATIVE} is over {MAX_MAP_BYTES} bytes")
    with open(path, "rb") as handle:
        document = tomllib.load(handle)
    unknown = sorted(set(document) - {"moved"})
    if unknown:
        raise ValueError(f"{MAP_RELATIVE}: unknown table {', '.join(unknown)}")
    moved = document.get("moved", {})
    if not isinstance(moved, dict) or not all(isinstance(value, str) for value in moved.values()):
        raise ValueError(f"{MAP_RELATIVE}: [moved] must map one path to another")
    if len(moved) > MAX_ENTRIES:
        raise ValueError(f"{MAP_RELATIVE} has over {MAX_ENTRIES} entries")
    return tuple(moved.items())


def moves(root: Path = ROOT) -> dict[str, str]:
    """The recorded moves under `root`: name used by the checks to current path."""
    path = os.path.join(root, MAP_RELATIVE)
    try:
        status = os.stat(path)
    except FileNotFoundError:
        return {}
    return dict(_read(path, (status.st_mtime_ns, status.st_size)))


def logical_name(root: Path, current: str | PurePath) -> str:
    """The name the checks use for the file now at `current`."""
    key = current.as_posix() if isinstance(current, PurePath) else current
    for name, target in moves(root).items():
        if target == key:
            return name
    return key


def locate(root: Path, name: str) -> Path:
    """Where the file the checks call `name` is now."""
    return Path(root) / moves(root).get(name, name)


def logical_path(root: Path, path: Path) -> Path:
    """The path a check expects for a file it found by listing a directory.

    A path outside `root` is returned unchanged.
    """
    try:
        relative = path.relative_to(root)
    except ValueError:
        return path
    return Path(root) / logical_name(root, relative)


def find(root: Path, pattern: str) -> list[str]:
    """Like `root.glob(pattern)`, but over the names the checks use."""
    entries = moves(root)
    moved_to = set(entries.values())
    names = {path.relative_to(root).as_posix() for path in root.glob(pattern)}
    depth = len(PurePosixPath(pattern).parts)
    names = (names - moved_to) | {
        name
        for name in entries
        if len(PurePosixPath(name).parts) == depth and PurePosixPath(name).match(pattern)
    }
    return sorted(names)


def copy_tree(root: Path, directory: str, destination: Path, **options) -> None:
    """Copy a source directory with every file under the name the checks use."""
    shutil.copytree(Path(root) / directory, destination / directory, **options)
    for name, target in moves(root).items():
        copied = destination / target
        if target.startswith(f"{directory}/") and copied.is_file():
            (destination / name).parent.mkdir(parents=True, exist_ok=True)
            copied.replace(destination / name)


class SourceTree(type(Path())):
    """A checkout root: joining a source file's name onto it follows its move.

    Every path derived from the root keeps it, so `root / "crate" / "src/a.rs"`
    follows a move exactly like `root / "crate/src/a.rs"`. This relies on
    `with_segments`, which Python calls for derived paths from 3.12 on;
    `validate` refuses a recorded move on an older interpreter.
    """

    checkout: Path | None = None

    @classmethod
    def at(cls, checkout: Path) -> "SourceTree":
        tree = cls(checkout)
        tree.checkout = Path(checkout)
        return tree

    def with_segments(self, *segments):
        path = type(self)(*segments)
        path.checkout = self.checkout
        return path

    def joinpath(self, *segments):
        joined = super().joinpath(*segments)
        if self.checkout is None or joined.suffix != ".rs":
            return joined
        try:
            name = joined.relative_to(self.checkout).as_posix()
        except ValueError:
            return joined
        target = moves(self.checkout).get(name)
        return joined if target is None else self.with_segments(self.checkout, target)

    def __truediv__(self, segment):
        return self.joinpath(segment)


REPOSITORY = SourceTree.at(ROOT)


def logical(path: Path) -> Path:
    """`logical_path` for this checkout, for tests that pick a file by its name."""
    return logical_path(REPOSITORY, path)


def _plain(path: str) -> bool:
    pure = PurePosixPath(path)
    return (
        bool(path)
        and "\\" not in path
        and not pure.is_absolute()
        and ".." not in pure.parts
        and pure.as_posix() == path
    )


def validate(root: Path = ROOT) -> int:
    """Raise ValueError unless every entry is one unambiguous move; return the count."""
    entries = moves(root)
    if entries and sys.version_info < (3, 12):
        raise ValueError(f"{MAP_RELATIVE}: following a moved file needs Python 3.12 or newer")
    failures: list[str] = []
    targets: dict[str, str] = {}
    for name, target in entries.items():
        if not _plain(name) or not _plain(target):
            failures.append(f"{name} -> {target}: paths are relative, with forward slashes")
            continue
        if name == target:
            failures.append(f"{name}: maps to itself; delete the entry")
            continue
        if os.path.lexists(os.path.join(root, name)):
            failures.append(f"{name}: a file is still at this path, so the entry is stale or ambiguous")
        if not os.path.isfile(os.path.join(root, target)):
            failures.append(f"{name} -> {target}: there is no file at the new path")
        if target in entries:
            failures.append(f"{name} -> {target}: {target} has moved again; point {name} at the final path")
        if target in targets:
            failures.append(f"{target}: both {targets[target]} and {name} point here")
        targets[target] = name
    if failures:
        raise ValueError(f"{MAP_RELATIVE}: " + "; ".join(failures))
    return len(entries)


def main(argv: list[str] | None = None) -> int:
    root = Path(argv[0]) if argv else ROOT
    try:
        count = validate(root)
    except (ValueError, OSError, tomllib.TOMLDecodeError) as error:
        print(f"FAIL: {error}", file=sys.stderr)
        return 1
    print(f"PASS: {count} recorded source moves resolve")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
