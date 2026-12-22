#!/usr/bin/env python3
"""Keep every version-bearing file in step with the workspace version.

The workspace version in the root Cargo.toml is the only hand-typed version.
`check` verifies that every file that must repeat it agrees with it. `set` writes
the new version, the dependency pins, the lockfile entries, the Debian changelog
entry and the AppStream release list in one step, and writes nothing unless the
result passes `check`. `check` also keeps the user-facing release pages free of the
workspace version, so they cannot go stale. There is no network access, no Cargo invocation and no
publication here.
"""
from __future__ import annotations

import argparse
import datetime
import fnmatch
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tomllib
import xml.etree.ElementTree as element_tree

from release_identity import assert_newer, is_alpha, split_version, version_key

ROOT = Path(__file__).resolve().parents[2]
CHANGELOG = "packaging/linux/changelog.Debian"
METAINFO_DIRECTORY = "packaging/linux"
METAINFO_SUFFIX = ".metainfo.xml"
MAX_FILE_BYTES = 8 * 1024 * 1024
MAX_FILES = 4096
MAX_NOTES = 16
MAX_NOTE_CHARACTERS = 300
MAX_TAGS = 20000
PRUNED_DIRECTORIES = frozenset({".git", "target", "node_modules"})
DEPENDENCY_TABLES = ("dependencies", "dev-dependencies", "build-dependencies")
# User-facing pages that describe releases without naming one, so a bump never
# leaves them stale. Per-release notes and decision records are history, not here.
VERSION_FREE_DOCUMENTS = ("README.md", "RELEASING.md", ".github/RELEASE-PLATFORMS.md", "docs/INSTALLATION.md",
                          "docs/PLATFORMS.md", "docs/RELEASE-TRAIN.md", "docs/RELEASE-TRUST.md")
DAYS = ("Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun")
MONTHS = ("Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec")
ISO_DATE = re.compile(r"[0-9]{4}-[0-9]{2}-[0-9]{2}")
DEBIAN_HEADER = re.compile(r"(?P<package>[a-z0-9][a-z0-9+.-]*) \((?P<version>[^)\s]+)\) unstable; urgency=medium")
DEBIAN_TRAILER = re.compile(
    r" -- (?P<maintainer>[^<>\n]+ <[^<>\s]+>)  (?P<day>[A-Z][a-z]{2}), (?P<date>[0-9]{2}) "
    r"(?P<month>[A-Z][a-z]{2}) (?P<year>[0-9]{4}) [0-9]{2}:[0-9]{2}:[0-9]{2} [+-][0-9]{4}")
INLINE_DEPENDENCY = re.compile(r"^(?P<indent>\s*)(?P<key>[A-Za-z0-9_-]+)(?P<equals>\s*=\s*)\{(?P<body>.*)$")


class VersionError(ValueError):
    """A version source is missing, malformed or disagrees with the workspace."""


class Tree:
    """The repository files this tool reads, with unwritten replacements layered on top."""

    def __init__(self, root: Path, overlay: dict[str, str] | None = None) -> None:
        self.root = root.resolve()
        self.overlay = dict(overlay or {})
        self.manifests: list[str] = []
        self.locks: list[str] = []
        count = 0
        for directory, children, files in os.walk(self.root):
            children[:] = sorted(name for name in children
                                 if name not in PRUNED_DIRECTORIES and not (Path(directory) / name).is_symlink())
            for name in sorted(files):
                if name in ("Cargo.toml", "Cargo.lock"):
                    count += 1
                    if count > MAX_FILES:
                        raise VersionError("the repository holds too many Cargo manifests and lockfiles")
                    relative = (Path(directory) / name).relative_to(self.root).as_posix()
                    (self.manifests if name == "Cargo.toml" else self.locks).append(relative)

    def read(self, relative: str) -> str:
        if relative in self.overlay:
            return self.overlay[relative]
        path = self.root / relative
        if path.is_symlink() or not path.is_file():
            raise VersionError(f"{relative} must be a regular file")
        with path.open("rb") as handle:
            data = handle.read(MAX_FILE_BYTES + 1)
        if len(data) > MAX_FILE_BYTES:
            raise VersionError(f"{relative} exceeds its size limit")
        try:
            text = data.decode("utf-8")
        except UnicodeDecodeError:
            raise VersionError(f"{relative} is not UTF-8") from None
        if "\r" in text or "\x00" in text:
            raise VersionError(f"{relative} must use LF line endings and no NUL bytes")
        return text

    def toml(self, relative: str) -> dict:
        try:
            return tomllib.loads(self.read(relative))
        except tomllib.TOMLDecodeError:
            raise VersionError(f"{relative} is not valid TOML") from None

    def metainfo(self) -> str:
        directory = self.root / METAINFO_DIRECTORY
        found = sorted(path.name for path in directory.iterdir()
                       if path.name.endswith(METAINFO_SUFFIX)) if directory.is_dir() else []
        if len(found) != 1:
            raise VersionError(f"{METAINFO_DIRECTORY} must hold exactly one {METAINFO_SUFFIX} file")
        return f"{METAINFO_DIRECTORY}/{found[0]}"


class Workspace:
    """The workspace version and the crates that inherit it."""

    def __init__(self, tree: Tree) -> None:
        document = tree.toml("Cargo.toml")
        workspace = document.get("workspace")
        package = workspace.get("package") if isinstance(workspace, dict) else None
        version = package.get("version") if isinstance(package, dict) else None
        if not isinstance(version, str):
            raise VersionError("Cargo.toml has no [workspace.package] version")
        try:
            split_version(version)
        except ValueError as error:
            raise VersionError(f"Cargo.toml workspace version: {error}") from None
        self.version = version
        members = [str(item).strip("/").removeprefix("./") for item in workspace.get("members", [])]
        excluded = [str(item).strip("/").removeprefix("./") for item in workspace.get("exclude", [])]
        self.inheriting: dict[str, str] = {}
        for relative in tree.manifests:
            directory = relative.removesuffix("/Cargo.toml") if relative != "Cargo.toml" else ""
            if not directory or not any(fnmatch.fnmatchcase(directory, pattern) for pattern in members) \
                    or any(fnmatch.fnmatchcase(directory, pattern) for pattern in excluded):
                continue
            package = tree.toml(relative).get("package")
            if isinstance(package, dict) and package.get("version") == {"workspace": True}:
                name = package.get("name")
                if isinstance(name, str):
                    self.inheriting[name] = relative
        if not self.inheriting:
            raise VersionError("no workspace member inherits the workspace version")


def dependency_tables(document: dict):
    """Yield (label, table) for every dependency table of one manifest."""
    candidates = [("workspace.dependencies", (document.get("workspace") or {}).get("dependencies"))]
    for kind in DEPENDENCY_TABLES:
        candidates.append((kind, document.get(kind)))
    for target, body in (document.get("target") or {}).items():
        if isinstance(body, dict):
            for kind in DEPENDENCY_TABLES:
                candidates.append((f"target.{target}.{kind}", body.get(kind)))
    for label, table in candidates:
        if isinstance(table, dict):
            yield label, table


def rfc2822_date(date: datetime.date) -> str:
    return f"{DAYS[date.weekday()]}, {date.day:02d} {MONTHS[date.month - 1]} {date.year}"


def debian_version(version: str) -> str:
    return version.replace("-", "~") + "-1"


def parse_date(value: str, label: str) -> datetime.date:
    if ISO_DATE.fullmatch(value) is None:
        raise VersionError(f"{label} must be a calendar date written YYYY-MM-DD")
    try:
        return datetime.date.fromisoformat(value)
    except ValueError:
        raise VersionError(f"{label} is not a real calendar date") from None


def metainfo_releases(tree: Tree) -> tuple[str, list[element_tree.Element]]:
    relative = tree.metainfo()
    try:
        document = element_tree.fromstring(tree.read(relative))
    except element_tree.ParseError:
        raise VersionError(f"{relative} is not valid XML") from None
    releases = document.findall("./releases/release")
    if not releases:
        raise VersionError(f"{relative} lists no releases")
    return relative, releases


def verify(tree: Tree) -> tuple[int, list[str]]:
    """Return how many version-bearing files were checked and every disagreement found."""
    workspace = Workspace(tree)
    expected = workspace.version
    findings: list[str] = []
    files = {"Cargo.toml", CHANGELOG, tree.metainfo()}
    for relative in tree.manifests:
        document = tree.toml(relative)
        for label, table in dependency_tables(document):
            for key, spec in table.items():
                if not isinstance(spec, dict) or "path" not in spec or "version" not in spec:
                    continue
                crate = spec.get("package", key)
                if crate in workspace.inheriting:
                    files.add(relative)
                    if spec["version"] != expected:
                        findings.append(
                            f"{relative}: {label} pin for {crate} is {spec['version']!r}, expected {expected!r}")
    for relative in tree.locks:
        packages = tree.toml(relative).get("package", [])
        local = [item for item in packages if isinstance(item, dict) and "source" not in item
                 and item.get("name") in workspace.inheriting]
        if local:
            files.add(relative)
        for item in local:
            if item.get("version") != expected:
                findings.append(f"{relative}: {item['name']} is {item.get('version')!r}, expected {expected!r}")
    named = re.compile(r"(?<![0-9A-Za-z.])v?" + re.escape(expected) + r"(?![0-9A-Za-z_-])(?!\.[0-9])")
    for relative in VERSION_FREE_DOCUMENTS:
        files.add(relative)
        if named.search(tree.read(relative)):
            findings.append(f"{relative}: names the workspace version {expected}; describe releases without a number")
    findings.extend(verify_release_records(tree, expected))
    return len(files), findings


def verify_release_records(tree: Tree, expected: str) -> list[str]:
    findings: list[str] = []
    try:
        metainfo, releases = metainfo_releases(tree)
    except VersionError as error:
        return [str(error)]
    previous_key = previous_date = None
    seen: set[str] = set()
    for release in releases:
        version, date = release.get("version", ""), release.get("date", "")
        try:
            key = version_key(version)
            moment = parse_date(date, f"{metainfo} release {version!r} date")
        except (ValueError, VersionError) as error:
            findings.append(f"{metainfo}: release {version!r}: {error}")
            continue
        if version in seen:
            findings.append(f"{metainfo}: release {version} is listed twice")
        seen.add(version)
        if previous_key is not None and key >= previous_key:
            findings.append(f"{metainfo}: release {version} is not older than the release above it")
        if previous_date is not None and moment > previous_date:
            findings.append(f"{metainfo}: release {version} is dated after the release above it")
        if is_alpha(version) != (release.get("type") == "development"):
            findings.append(f"{metainfo}: release {version} must be type development exactly when it is an alpha")
        previous_key, previous_date = key, moment
    top = releases[0]
    if top.get("version") != expected:
        findings.append(f"{metainfo}: newest release is {top.get('version')!r}, expected {expected!r}")
    try:
        lines = tree.read(CHANGELOG).split("\n")
    except VersionError as error:
        return findings + [str(error)]
    header = DEBIAN_HEADER.fullmatch(lines[0]) if lines else None
    if header is None:
        return findings + [f"{CHANGELOG}: the first line is not a changelog entry header"]
    if header["version"] != debian_version(expected):
        findings.append(f"{CHANGELOG}: newest entry is {header['version']!r}, expected {debian_version(expected)!r}")
    end = next((index for index, line in enumerate(lines[1:], 1) if DEBIAN_TRAILER.fullmatch(line)), None)
    if end is None or not any(line.startswith("  * ") for line in lines[1:end]):
        return findings + [f"{CHANGELOG}: the newest entry needs a change bullet and a trailer"]
    trailer = DEBIAN_TRAILER.fullmatch(lines[end])
    try:
        stamp = datetime.date(int(trailer["year"]), MONTHS.index(trailer["month"]) + 1, int(trailer["date"]))
    except (ValueError, KeyError):
        return findings + [f"{CHANGELOG}: the newest entry has an invalid date"]
    if DAYS[stamp.weekday()] != trailer["day"]:
        findings.append(f"{CHANGELOG}: the weekday of the newest entry does not match its date")
    try:
        released = parse_date(top.get("date", ""), "newest release date")
    except VersionError:
        return findings
    if stamp != released:
        findings.append(f"{CHANGELOG}: the newest entry and {metainfo} disagree on the release date")
    return findings


def check(root: Path = ROOT) -> int:
    """Raise unless every version-bearing file agrees with the workspace version."""
    checked, findings = verify(Tree(root))
    if findings:
        raise VersionError("version sources disagree with Cargo.toml:\n  " + "\n  ".join(findings))
    return checked


def rewrite_workspace_version(text: str, old: str, new: str) -> str:
    section = re.search(r"(?m)^\[workspace\.package\][ \t]*$", text)
    if section is None:
        raise VersionError("Cargo.toml has no [workspace.package] table")
    following = re.search(r"(?m)^\[", text[section.end():])
    stop = section.end() + following.start() if following else len(text)
    body = text[section.end():stop]
    updated, count = re.subn(rf'(?m)^(version[ \t]*=[ \t]*"){re.escape(old)}(")', rf"\g<1>{new}\g<2>", body, count=1)
    if count != 1:
        raise VersionError("Cargo.toml [workspace.package] version is not a plain quoted string")
    return text[:section.end()] + updated + text[stop:]


def rewrite_dependency_pins(text: str, names: set[str], old: str, new: str) -> str:
    out = []
    for line in text.split("\n"):
        match = INLINE_DEPENDENCY.match(line)
        if match and re.search(r'\bpath[ \t]*=[ \t]*"', match["body"]):
            renamed = re.search(r'\bpackage[ \t]*=[ \t]*"([^"]+)"', match["body"])
            crate = renamed[1] if renamed else match["key"]
            pin = re.search(r'\bversion[ \t]*=[ \t]*"([^"]*)"', match["body"])
            if crate in names and pin and pin[1] == old:
                body = match["body"]
                span = pin.span(1)
                line = line[:match.start("body")] + body[:span[0]] + new + body[span[1]:]
        out.append(line)
    return "\n".join(out)


def rewrite_lock(text: str, names: set[str], old: str, new: str) -> str:
    lines = text.split("\n")
    reference = re.compile(r'^(\s*)"([^"\s]+) ' + re.escape(old) + r'"(,?)$')
    index = 0
    while index < len(lines):
        if lines[index] != "[[package]]":
            index += 1
            continue
        end = index + 1
        while end < len(lines) and lines[end] != "":
            end += 1
        block = lines[index:end]
        local = not any(line.startswith("source = ") for line in block)
        if local and len(block) > 2 and block[1].startswith('name = "') and block[2] == f'version = "{old}"' \
                and block[1][len('name = "'):-1] in names:
            block[2] = f'version = "{new}"'
        for position, line in enumerate(block):
            found = reference.match(line)
            if found and found[2] in names:
                block[position] = f'{found[1]}"{found[2]} {new}"{found[3]}'
        lines[index:end] = block
        index = end
    return "\n".join(lines)


def debian_entry(previous: str, version: str, date: datetime.date, notes: list[str]) -> str:
    lines = previous.split("\n")
    header = DEBIAN_HEADER.fullmatch(lines[0]) if lines else None
    trailer = next((DEBIAN_TRAILER.fullmatch(line) for line in lines if DEBIAN_TRAILER.fullmatch(line)), None)
    if header is None or trailer is None:
        raise VersionError(f"{CHANGELOG} has no entry to take the package name and maintainer from")
    bullets = "".join(f"  * {note}\n" for note in notes)
    return (f"{header['package']} ({debian_version(version)}) unstable; urgency=medium\n\n{bullets}\n"
            f" -- {trailer['maintainer']}  {rfc2822_date(date)} 00:00:00 +0000\n\n") + previous


def metainfo_with_release(text: str, version: str, date: datetime.date) -> str:
    kind = "development" if is_alpha(version) else "stable"
    release = f'<release version="{version}" date="{date.isoformat()}" type="{kind}" />'
    if text.count("<releases>") != 1:
        raise VersionError("the metainfo file must hold exactly one <releases> element")
    return text.replace("<releases>", "<releases>" + release, 1)


def published_tags(root: Path, explicit: list[str], use_git: bool) -> list[str]:
    """Tags that already exist: the ones given plus, when git is available, the checkout's own."""
    tags = list(explicit)
    if use_git:
        try:
            result = subprocess.run(["git", "-C", str(root), "tag", "--list"], capture_output=True, text=True,
                                    timeout=30, check=False)
            if result.returncode == 0:
                tags.extend(result.stdout.split("\n")[:MAX_TAGS])
            else:
                print("version_bump: warning: published tags were not checked (git could not list tags)",
                      file=sys.stderr)
        except (OSError, subprocess.SubprocessError):
            print("version_bump: warning: published tags were not checked (git is unavailable)", file=sys.stderr)
    return tags


def validate_notes(notes: list[str]) -> None:
    if not 1 <= len(notes) <= MAX_NOTES:
        raise VersionError(f"give between 1 and {MAX_NOTES} --note values for the Debian changelog")
    for note in notes:
        if (not note or len(note) > MAX_NOTE_CHARACTERS or note != note.strip()
                or any(ord(character) < 32 or ord(character) == 127 for character in note)):
            raise VersionError("each --note must be one trimmed printable line of at most "
                               f"{MAX_NOTE_CHARACTERS} characters")


def plan(tree: Tree, version: str, date: datetime.date, notes: list[str], tags: list[str]) -> dict[str, str]:
    """Compute every changed file without writing; raise unless the result passes `check`."""
    try:
        split_version(version)
    except ValueError as error:
        raise VersionError(str(error)) from None
    validate_notes(notes)
    workspace = Workspace(tree)
    old = workspace.version
    if version_key(version) <= version_key(old):
        raise VersionError(f"{version} is not newer than the workspace version {old}")
    try:
        assert_newer(version, tags)
    except ValueError as error:
        raise VersionError(str(error)) from None
    metainfo, releases = metainfo_releases(tree)
    if date < parse_date(releases[0].get("date", ""), f"{metainfo} newest release date"):
        raise VersionError("--date is earlier than the newest release already recorded")
    names = set(workspace.inheriting)
    changes: dict[str, str] = {}

    def replace(relative: str, text: str) -> None:
        if text != tree.read(relative):
            changes[relative] = text

    replace("Cargo.toml", rewrite_workspace_version(tree.read("Cargo.toml"), old, version))
    for relative in tree.manifests:
        replace(relative, rewrite_dependency_pins(changes.get(relative, tree.read(relative)), names, old, version))
    for relative in tree.locks:
        replace(relative, rewrite_lock(tree.read(relative), names, old, version))
    replace(CHANGELOG, debian_entry(tree.read(CHANGELOG), version, date, notes))
    replace(metainfo, metainfo_with_release(tree.read(metainfo), version, date))
    candidate = Tree(tree.root, {**tree.overlay, **changes})
    _, findings = verify(candidate)
    if Workspace(candidate).version != version:
        findings.append("Cargo.toml did not take the new version")
    if findings:
        raise VersionError("the rewrite would leave version sources inconsistent; nothing was written:\n  "
                           + "\n  ".join(findings))
    return changes


def highlights_from_release_notes(root: Path, version: str) -> list[str]:
    """The release highlights, one line each, so the Debian changelog says what the notes say."""
    from release_notes import NotesError, highlights_of, read_notes

    try:
        return highlights_of(read_notes(root, version))
    except (NotesError, ValueError) as error:
        raise VersionError(f"could not read the highlights of the release notes: {error}") from None


def write_all(root: Path, changes: dict[str, str]) -> None:
    """Replace every changed file, restoring the originals if any replacement fails."""
    originals: dict[str, bytes] = {}
    try:
        for relative, text in changes.items():
            path = root / relative
            originals[relative] = path.read_bytes()
            temporary = path.with_name(path.name + ".version-bump")
            temporary.write_bytes(text.encode("utf-8"))
            shutil.copymode(path, temporary)
            os.replace(temporary, path)
    except OSError as error:
        for relative, data in originals.items():
            (root / relative).write_bytes(data)
        for relative in changes:
            (root / (relative + ".version-bump")).unlink(missing_ok=True)
        raise VersionError(f"could not write {relative}: the earlier files were restored ({error.strerror})") from None


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=ROOT, help="repository root (default: this checkout)")
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("check", help="verify that every version-bearing file agrees with Cargo.toml")
    commands.add_parser("show", help="print the workspace version")
    change = commands.add_parser("set", help="move every version-bearing file to a newer version")
    change.add_argument("version")
    change.add_argument("--date", required=True, help="release date, YYYY-MM-DD")
    change.add_argument("--note", action="append", default=[], help="a Debian changelog bullet; repeat for more")
    change.add_argument("--from-release-notes", action="store_true",
                        help="take the Debian changelog bullets from the highlights of the new version's release notes "
                             "(docs/public-release/notes/<version>.md) instead of --note")
    change.add_argument("--published-tag", action="append", default=[],
                        help="a tag that already exists; repeat for more. Local git tags are read too, "
                             "so fetch tags first, or list them here, for the check to see every release")
    change.add_argument("--no-git-tags", action="store_true", help="do not read published tags from git")
    args = parser.parse_args(argv)
    root = args.root.resolve()
    try:
        if args.command == "show":
            print(Workspace(Tree(root)).version)
        elif args.command == "check":
            print(f"PASS: {check(root)} version-bearing files agree with the workspace version")
        else:
            tree = Tree(root)
            notes = args.note
            if args.from_release_notes:
                if notes:
                    raise VersionError("give either --note or --from-release-notes, not both")
                notes = highlights_from_release_notes(root, args.version)
            changes = plan(tree, args.version, parse_date(args.date, "--date"), notes,
                           published_tags(root, args.published_tag, not args.no_git_tags))
            write_all(root, changes)
            print(f"Set the workspace version to {args.version}; updated {len(changes)} files:")
            for relative in sorted(changes):
                print(f"  {relative}")
    except VersionError as error:
        print(f"version_bump: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
