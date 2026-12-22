#!/usr/bin/env python3
"""Assemble the fragments in changes/ into a version section of CHANGELOG.md.

Every user-relevant pull request adds one Markdown fragment under `changes/`. The
first line of a fragment is exactly one category (Added, Changed, Fixed, Security,
Deprecated or Removed) and the body is a list of `- ` bullets. A fragment that
covers several categories repeats the category line after a blank line.

This tool turns the fragments into one `## [version] - date` section placed under
`## [Unreleased]`, and then removes the fragments it consumed. It needs no signing
credentials, no compiler, no network and no clock: the date is an argument. The
weekly release train and `cargo xtask release` share this one implementation, and
`cargo xtask changelog assemble` only delegates here.

Modes (the first three never write anything):

  --check          succeed only when the version section already exists and no
                   fragment remains (what a release needs before it is tagged)
  --dry-run        print what would be written and which fragments would be consumed
  --json           print a machine-readable report: counts per category, whether
                   anything is user-visible, breaking-change markers, problems and
                   warnings. Works without --version, which is how the train
                   decides whether to skip a week and how large the version bump is
  --notes-section  print the category groups as Markdown for the release notes
  (default)        write CHANGELOG.md, then delete the consumed fragments

The changelog is replaced atomically and every fragment is deleted only after it
was written. If a fragment cannot be deleted, the changelog and the fragments
already deleted are restored, so a failure never leaves a half-assembled release.
A line starting with `BREAKING CHANGE:` in a fragment marks a breaking change, like
the Conventional Commits footer, and is reported in the JSON. A fragment under a
subfolder is reported as a warning, never silently ignored.

Fragments live one folder below the repository root, so their relative links start
with `../`. The assembled text is shown from other places (the changelog at the root,
release notes several folders down), so the tool rewrites every `](../` link to the
location of the page it writes: no prefix for the changelog, `--link-prefix` for notes.
"""
from __future__ import annotations

import argparse
import datetime
import json
import os
import re
import shutil
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CATEGORIES = ("Added", "Changed", "Fixed", "Security", "Deprecated", "Removed")
CHANGELOG = "CHANGELOG.md"
FRAGMENTS = "changes"
README = "README.md"
REPORT_SCHEMA = 1
MAX_FRAGMENTS = 20_000
MAX_FRAGMENT_BYTES = 64 * 1024
MAX_TOTAL_FRAGMENT_BYTES = 64 * 1024 * 1024
MAX_CHANGELOG_BYTES = 32 * 1024 * 1024
MAX_MESSAGES = 50
MAX_EXCERPT = 60
# Letters, digits and a few separators: a version or a historical range such as
# "0.0.1-alpha through 0.0.6-alpha". No bracket, backtick, newline or control character.
LABEL = re.compile(r"[A-Za-z0-9][A-Za-z0-9._+ -]{0,79}")
ISO_DATE = re.compile(r"[0-9]{4}-[0-9]{2}-[0-9]{2}")
# C0 controls other than tab and newline, DEL, NEL, the Unicode line and paragraph
# separators, the byte-order mark and the bidirectional overrides and isolates. A
# changelog is shown in terminals and web pages, so none of these may be smuggled in.
UNSAFE = re.compile("[\x00-\x08\x0b-\x1f\x7f\x85\u2028\u2029\ufeff\u202a-\u202e\u2066-\u2069]")
HEADING = re.compile(r"#{1,6}(?: |$)")
UNRELEASED = re.compile(r"^## \[Unreleased\][ \t]*(?:\n|\Z)", re.MULTILINE)
NEXT_SECTION = re.compile(r"^## ", re.MULTILINE)
BREAKING_MARKER = "BREAKING CHANGE:"
FRAGMENT_LINK = re.compile(r"(\]\()\.\./")
LINK_PREFIX = re.compile(r"(?:\.\./){0,8}")


class ChangelogError(ValueError):
    """The changelog cannot be assembled; every reason is in `problems`."""

    def __init__(self, problems: list[str]) -> None:
        super().__init__("; ".join(problems))
        self.problems = problems


@dataclass(frozen=True)
class Fragment:
    name: str
    text: str


@dataclass(frozen=True)
class Entry:
    fragment: str
    category: str
    text: str
    bullets: int


@dataclass
class Scan:
    entries: list[Entry]
    breaking: list[dict[str, str]]
    problems: list[str]
    warnings: list[str]
    fragments: int


@dataclass(frozen=True)
class Plan:
    text: str
    section: str
    notes: str
    consumed: tuple[str, ...]
    already_assembled: bool


def excerpt(value: str) -> str:
    """A bounded, printable excerpt of untrusted text for a message."""
    value = value.strip()
    shown = value[:MAX_EXCERPT] + ("..." if len(value) > MAX_EXCERPT else "")
    return repr(shown)


def parse_fragment(name: str, text: str) -> tuple[list[Entry], list[dict[str, str]], list[str], list[str]]:
    """Parse one fragment into entries; return (entries, breaking, problems, warnings)."""
    problems: list[str] = []
    warnings: list[str] = []
    if text.startswith("\ufeff"):
        problems.append(f"{name} starts with a byte-order mark")
    if "\r" in text:
        problems.append(f"{name} must use LF line endings")
    unsafe = UNSAFE.search(text.removeprefix("\ufeff"))
    if unsafe:
        line = text.removeprefix("\ufeff").count("\n", 0, unsafe.start()) + 1
        problems.append(f"{name}:{line} contains a control or bidirectional character (U+{ord(unsafe.group()):04X})")
    if problems:
        return [], [], problems, warnings
    lines = text.split("\n")
    first = lines[0].rstrip()
    if first not in CATEGORIES:
        problems.append(
            f"{name} must start with exactly one category ({', '.join(CATEGORIES)}); the first line is {excerpt(lines[0])}"
        )
        return [], [], problems, warnings

    sections: list[tuple[str, list[str]]] = [(first, [])]
    previous_blank = False
    for line in lines[1:]:
        blank = line.strip() == ""
        if not blank and previous_blank and line.rstrip() in CATEGORIES:
            sections.append((line.rstrip(), []))
        else:
            sections[-1][1].append(line)
        previous_blank = blank

    entries: list[Entry] = []
    breaking: list[dict[str, str]] = []
    heading_noted = False
    for category, body in sections:
        while body and body[0].strip() == "":
            body.pop(0)
        while body and body[-1].strip() == "":
            body.pop()
        if not body or not body[0].startswith("- "):
            problems.append(f"{name} must contain Markdown bullet entries ('- ') under {category}")
            continue
        bullets = 0
        previous = ""
        for offset, line in enumerate(body):
            top_level = line != "" and not line.startswith((" ", "\t"))
            if top_level and line.startswith("- "):
                bullets += 1
            elif top_level and HEADING.match(line):
                if not heading_noted:
                    warnings.append(
                        f"{name} has a heading inside its body ({excerpt(line)}); it is copied as written "
                        "and does not start a category"
                    )
                    heading_noted = True
            elif top_level and previous.strip() == "":
                problems.append(
                    f"{name} has text outside a '- ' bullet list under {category} ({excerpt(line)}); "
                    "indent a continuation under its bullet"
                )
                break
            stripped = line.strip()
            if stripped.startswith("- "):
                stripped = stripped[2:].lstrip()
            if stripped.startswith(BREAKING_MARKER):
                breaking.append({"fragment": name, "category": category, "text": excerpt(stripped)[1:-1]})
            previous = line
        else:
            entries.append(Entry(name, category, "\n".join(body), bullets))
    if problems:
        return [], [], problems, warnings
    return entries, breaking, problems, warnings


def scan(fragments: list[Fragment], problems: list[str] | None = None, warnings: list[str] | None = None) -> Scan:
    """Parse every fragment in name order; collect every problem instead of stopping at the first."""
    result = Scan([], [], list(problems or []), list(warnings or []), len(fragments))
    for fragment in sorted(fragments, key=lambda item: item.name):
        entries, breaking, bad, notes = parse_fragment(fragment.name, fragment.text)
        result.entries.extend(entries)
        result.breaking.extend(breaking)
        result.problems.extend(bad)
        result.warnings.extend(notes)
    return result


def validate_label(version: str) -> None:
    if not LABEL.fullmatch(version):
        raise ChangelogError([f"the version label {excerpt(version)} may only use letters, digits and . _ + - and spaces"])


def validate_prefix(prefix: str) -> None:
    if not LINK_PREFIX.fullmatch(prefix):
        raise ChangelogError([f"the link prefix {excerpt(prefix)} may only repeat '../' up to 8 times"])


def validate_date(date: str) -> None:
    if not ISO_DATE.fullmatch(date):
        raise ChangelogError([f"the date {excerpt(date)} must use YYYY-MM-DD"])
    try:
        datetime.date.fromisoformat(date)
    except ValueError:
        raise ChangelogError([f"the date {excerpt(date)} is not a real calendar date"]) from None


def category_counts(entries: list[Entry]) -> dict[str, int]:
    return {category: sum(e.bullets for e in entries if e.category == category) for category in CATEGORIES}


def relink(text: str, prefix: str = "") -> str:
    """Point `](../x)` links, written relative to changes/, at the page that will show the text.

    `prefix` is the path from that page back to the repository root (empty for the
    changelog at the root, `../../../` for a page three folders down).
    """
    return FRAGMENT_LINK.sub(lambda match: match.group(1) + prefix, text)


def groups_markdown(entries: list[Entry], prefix: str = "") -> str:
    """The category groups, in the fixed category order, each entry in fragment-name order."""
    blocks = []
    for category in CATEGORIES:
        texts = [relink(entry.text, prefix) for entry in entries if entry.category == category]
        if texts:
            blocks.append(f"### {category}\n\n" + "\n".join(texts) + "\n")
    return "\n".join(blocks)


def has_version_heading(changelog: str, version: str) -> bool:
    return re.search(rf"^## \[{re.escape(version)}\]", changelog, re.MULTILINE) is not None


def assemble(changelog: str, result: Scan, version: str, date: str, prefix: str = "") -> Plan:
    """Pure core: the new changelog text and the consumed fragments, or every reason it cannot be done."""
    validate_label(version)
    validate_date(date)
    validate_prefix(prefix)
    problems = list(result.problems)
    if problems:
        raise ChangelogError(problems)
    if changelog.startswith("\ufeff"):
        raise ChangelogError([f"{CHANGELOG} starts with a byte-order mark"])
    if "\r" in changelog:
        raise ChangelogError([f"{CHANGELOG} must use LF line endings"])
    exists = has_version_heading(changelog, version)
    if not result.entries and result.fragments == 0:
        if not exists:
            raise ChangelogError(
                [f"release has neither changelog fragments nor an assembled [{version}] section in {CHANGELOG}"]
            )
        return Plan(changelog, "", "", (), True)
    if exists:
        raise ChangelogError(
            [
                f"[{version}] is already assembled in {CHANGELOG} but unconsumed fragments remain; "
                f"if an earlier assembly was interrupted, restore {CHANGELOG} from git before running it again"
            ]
        )
    matches = list(UNRELEASED.finditer(changelog))
    if not matches:
        raise ChangelogError([f"{CHANGELOG} is missing the '## [Unreleased]' heading"])
    if len(matches) > 1:
        raise ChangelogError([f"{CHANGELOG} has {len(matches)} '## [Unreleased]' headings; it needs exactly one"])
    after = matches[0].end()
    following = NEXT_SECTION.search(changelog, after)
    boundary = following.start() if following else len(changelog)
    if changelog[after:boundary].strip():
        raise ChangelogError(["move Unreleased changelog text into reviewed fragments before assembly"])
    notes = groups_markdown(result.entries, prefix)
    section = f"## [{version}] - {date}\n\n{notes}"
    head = changelog[:after] if changelog[:after].endswith("\n") else changelog[:after] + "\n"
    rest = changelog[boundary:]
    text = f"{head}\n{section}{chr(10) if rest else ''}{rest}"
    consumed = tuple(sorted({f"{FRAGMENTS}/{entry.fragment}" for entry in result.entries}))
    return Plan(text, section, notes, consumed, False)


def report(result: Scan, version: str | None, date: str | None, assembled: bool | None) -> dict[str, object]:
    counts = category_counts(result.entries)
    return {
        "schema": REPORT_SCHEMA,
        "ok": not result.problems,
        "version": version,
        "date": date,
        "fragments": result.fragments,
        "entries": sum(counts.values()),
        "categories": counts,
        "user_visible": sum(counts.values()) > 0,
        "breaking": result.breaking,
        "assembled": assembled,
        "problems": capped(result.problems),
        "warnings": capped(result.warnings),
        "consumed": sorted({f"{FRAGMENTS}/{entry.fragment}" for entry in result.entries}),
    }


def read_text(path: Path, limit: int, label: str, problems: list[str]) -> str | None:
    try:
        with path.open("rb") as stream:
            data = stream.read(limit + 1)
    except OSError as error:
        problems.append(f"could not read {label}: {error.strerror or error}")
        return None
    if len(data) > limit:
        problems.append(f"{label} is larger than {limit // 1024} KiB")
        return None
    try:
        return data.decode("utf-8")
    except UnicodeDecodeError:
        problems.append(f"{label} is not strict UTF-8")
        return None


def load_fragments(root: Path) -> tuple[list[Fragment], list[str], list[str]]:
    """Read the top-level fragments of changes/; return (fragments, problems, warnings)."""
    directory = root / FRAGMENTS
    fragments: list[Fragment] = []
    problems: list[str] = []
    warnings: list[str] = []
    total = 0
    try:
        entries = sorted(os.scandir(directory), key=lambda item: item.name)
    except OSError as error:
        return [], [f"could not read {FRAGMENTS}/: {error.strerror or error}"], []
    for entry in entries:
        name = entry.name
        label = f"{FRAGMENTS}/{name}"
        if name.startswith(".") or name == README:
            continue
        if entry.is_symlink():
            problems.append(f"{label} is a symbolic link; a fragment must be a regular file")
        elif entry.is_dir(follow_symlinks=False):
            nested = sum(1 for _ in Path(entry.path).glob("*.md"))
            warnings.append(
                f"{label}/ is a folder with {nested} Markdown file(s) that are not assembled; "
                f"move them to {FRAGMENTS}/ or remove them"
            )
        elif not entry.is_file(follow_symlinks=False):
            problems.append(f"{label} is not a regular file")
        elif not name.endswith(".md"):
            warnings.append(f"{label} is not a Markdown fragment and is ignored")
        elif len(fragments) >= MAX_FRAGMENTS:
            problems.append(f"{FRAGMENTS}/ holds more than {MAX_FRAGMENTS} fragments")
            break
        else:
            text = read_text(Path(entry.path), MAX_FRAGMENT_BYTES, label, problems)
            if text is not None:
                total += len(text.encode("utf-8"))
                if total > MAX_TOTAL_FRAGMENT_BYTES:
                    problems.append(f"{FRAGMENTS}/ holds more than {MAX_TOTAL_FRAGMENT_BYTES // (1024 * 1024)} MiB of fragments")
                    break
                fragments.append(Fragment(name, text))
    return fragments, problems, warnings


def read_changelog(root: Path) -> str:
    problems: list[str] = []
    text = read_text(root / CHANGELOG, MAX_CHANGELOG_BYTES, CHANGELOG, problems)
    if text is None:
        raise ChangelogError(problems)
    return text


def replace_atomically(path: Path, data: bytes) -> None:
    """Write `data` next to `path` and rename it over `path`; never leaves a partial file."""
    descriptor, temporary_name = tempfile.mkstemp(dir=path.parent, prefix=f".{path.name}.", suffix=".tmp")
    temporary = Path(temporary_name)
    try:
        with os.fdopen(descriptor, "wb") as stream:
            stream.write(data)
            stream.flush()
            os.fsync(stream.fileno())
        shutil.copymode(path, temporary)
        os.replace(temporary, path)
    except BaseException:
        temporary.unlink(missing_ok=True)
        raise


def write_plan(root: Path, plan: Plan, fragments: list[Fragment], original: str) -> None:
    """Write the changelog, then consume the fragments; restore everything if any step fails."""
    by_name = {f"{FRAGMENTS}/{fragment.name}": fragment for fragment in fragments}
    for consumed in plan.consumed:
        try:
            current = (root / consumed).read_bytes()
        except OSError as error:
            raise ChangelogError([f"{consumed} could not be read again: {error.strerror or error}"]) from None
        if current != by_name[consumed].text.encode("utf-8"):
            raise ChangelogError([f"{consumed} changed while the changelog was being assembled; run it again"])
    path = root / CHANGELOG
    try:
        replace_atomically(path, plan.text.encode("utf-8"))
    except OSError as error:
        raise ChangelogError(
            [f"could not write {CHANGELOG}: {error.strerror or error}; no fragment was removed"]
        ) from None
    removed: list[str] = []
    try:
        for consumed in plan.consumed:
            (root / consumed).unlink()
            removed.append(consumed)
    except OSError as error:
        failed = f"{FRAGMENTS}/?" if len(removed) >= len(plan.consumed) else plan.consumed[len(removed)]
        try:
            for consumed in removed:
                (root / consumed).write_bytes(by_name[consumed].text.encode("utf-8"))
            replace_atomically(path, original.encode("utf-8"))
        except OSError:
            raise ChangelogError(
                [
                    f"could not remove {failed}: {error.strerror or error}; restoring also failed, "
                    f"so run 'git checkout -- {CHANGELOG} {FRAGMENTS}' to return to the committed state"
                ]
            ) from None
        raise ChangelogError(
            [f"could not remove {failed}: {error.strerror or error}; {CHANGELOG} and the fragments were restored"]
        ) from None


def capped(messages: list[str]) -> list[str]:
    if len(messages) <= MAX_MESSAGES:
        return messages
    return [*messages[:MAX_MESSAGES], f"... and {len(messages) - MAX_MESSAGES} more"]


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--root", type=Path, default=ROOT, help="repository root (default: this checkout)")
    parser.add_argument("--version", help="version label of the new section, for example 0.0.7-alpha")
    parser.add_argument("--date", help="release date, YYYY-MM-DD; there is no hidden clock")
    parser.add_argument("--check", action="store_true", help="succeed only when the version is assembled and no fragment remains")
    parser.add_argument("--dry-run", action="store_true", help="print the section and the fragment list, write nothing")
    parser.add_argument("--json", action="store_true", help="print a machine-readable report, write nothing")
    parser.add_argument("--notes-section", action="store_true", help="print the category groups for the release notes")
    parser.add_argument("--strict", action="store_true", help="treat warnings as problems")
    parser.add_argument("--link-prefix", default="", help="path from the page that shows the text back to the "
                        "repository root, for example ../../../ for release notes (default: none, for CHANGELOG.md)")
    return parser


def use_utf8_output() -> None:
    """Print Markdown as UTF-8 even where the console default is a legacy code page."""
    for stream in (sys.stdout, sys.stderr):
        reconfigure = getattr(stream, "reconfigure", None)
        if reconfigure is not None:
            reconfigure(encoding="utf-8", errors="replace")


def main(argv: list[str] | None = None) -> int:
    use_utf8_output()
    parser = build_parser()
    args = parser.parse_args(argv)
    reporting = args.dry_run or args.json or args.notes_section
    if args.check and (args.dry_run or args.notes_section or args.json):
        parser.error("--check cannot be combined with another mode")
    if args.check and not args.version:
        parser.error("--check needs --version")
    if (args.dry_run or not (reporting or args.check)) and not (args.version and args.date):
        parser.error("assembling and --dry-run need both --version and --date")
    if args.date and not args.version:
        parser.error("--date needs --version")
    if not LINK_PREFIX.fullmatch(args.link_prefix):
        parser.error("--link-prefix may only repeat '../' up to 8 times")
    root = args.root.resolve()
    fragments, problems, warnings = load_fragments(root)
    result = scan(fragments, problems, warnings)
    if args.strict:
        result.problems.extend(f"{warning} (--strict)" for warning in result.warnings)
        result.warnings = []
    plan: Plan | None = None
    failure: list[str] = list(result.problems)
    changelog: str | None = None
    if args.version:
        try:
            validate_label(args.version)
            if args.date:
                validate_date(args.date)
            changelog = read_changelog(root)
            if args.check:
                if result.fragments or not has_version_heading(changelog, args.version):
                    failure = failure or [
                        f"[{args.version}] is not assembled in {CHANGELOG}"
                        if not has_version_heading(changelog, args.version)
                        else f"[{args.version}] is assembled but {result.fragments} fragment(s) remain in {FRAGMENTS}/"
                    ]
            elif args.date:
                plan = assemble(changelog, result, args.version, args.date, args.link_prefix)
        except ChangelogError as error:
            failure = list(dict.fromkeys([*failure, *error.problems]))
    assembled = has_version_heading(changelog, args.version) if changelog is not None and args.version else None
    if args.json:
        data = report(result, args.version, args.date, assembled)
        data["ok"] = not failure
        data["problems"] = capped(failure)
        print(json.dumps(data, indent=2))
        return 0 if not failure else 1
    for warning in capped(result.warnings):
        print(f"warning: {warning}", file=sys.stderr)
    if failure:
        for problem in capped(failure):
            print(f"changelog_assemble: {problem}", file=sys.stderr)
        return 1
    if args.check:
        print(f"PASS: [{args.version}] is assembled and no fragment remains")
        return 0
    if args.notes_section:
        sys.stdout.write(groups_markdown(result.entries, args.link_prefix))
        return 0
    if plan is None or changelog is None:
        return 0
    if plan.already_assembled:
        print(f"PASS: [{args.version}] is already assembled and no fragment remains; nothing to do")
        return 0
    counts = category_counts(result.entries)
    summary = ", ".join(f"{category} {count}" for category, count in counts.items() if count)
    if args.dry_run:
        print(f"Dry run: [{args.version}] - {args.date} would consume {len(plan.consumed)} fragment(s) ({summary})")
        for consumed in capped(list(plan.consumed)):
            print(f"  {consumed}")
        print()
        sys.stdout.write(plan.section)
        return 0
    try:
        write_plan(root, plan, fragments, changelog)
    except ChangelogError as error:
        for problem in error.problems:
            print(f"changelog_assemble: {problem}", file=sys.stderr)
        return 1
    print(
        f"PASS: assembled [{args.version}] - {args.date} from {len(plan.consumed)} fragment(s) ({summary}); "
        "review and commit the release-preparation changes before tagging"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
