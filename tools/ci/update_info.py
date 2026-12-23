#!/usr/bin/env python3
"""Build and check `update-info.json`, what a release tells an installed build.

The file is generated from the release notes, listed in `SHA256SUMS` and
therefore covered by the release signature. An installed build reads it from a
verified release, never from the release text on the website, which can be
edited after publication. No network access.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import plistlib
import re
import sys

import release_notes
from release_identity import release_tag

ROOT = Path(__file__).resolve().parents[2]
NAME = "update-info.json"
SCHEMA = 1
PRODUCT = "automexia-terminal"
URGENCIES = ("normal", "security")
MODES = ("release", "rehearsal")
MAX_BYTES = 64 * 1024
MAX_NOTES_BYTES = 64 * 1024
MAX_SECTIONS = 32
MAX_TITLE = 120
MAX_SUMMARY = 2000
MAX_TEXT = 4000
INFO_PLIST = ROOT / "packaging/macos/Info.plist"

SECTION = re.compile(r"\*\*(?P<title>[^*\n]{1,200}?)\*\*\s*(?P<text>.*)", re.DOTALL)
LINK = re.compile(r"\[([^\]]*)\]\([^)]*\)")
DOTTED_VERSION = re.compile(r"[0-9]{1,3}(?:\.[0-9]{1,3}){1,2}")
COMMIT = re.compile(r"[0-9a-f]{40}")


class UpdateInfoError(ValueError):
    """The notes or the file do not meet the contract."""


def _plain(text: str) -> str:
    """Markdown prose as one line of inert text, without links, code or bold marks."""
    text = LINK.sub(r"\1", text).replace("`", "").replace("**", "")
    text = " ".join(text.split())
    if not text.isprintable():
        raise UpdateInfoError("release notes contain control or invisible characters")
    return text


def _bounded(value: str, maximum: int, label: str) -> str:
    if not value or len(value) > maximum:
        raise UpdateInfoError(f"the {label} must be 1 to {maximum} characters")
    return value


def _highlights(markdown: str, strict: bool) -> list[dict]:
    """The reviewed highlights of generated notes, as changes without a title."""
    section = dict(release_notes.sections_of(markdown)[0]).get("Highlights", "")
    if release_notes.DRAFT.search(section):
        if strict:
            raise UpdateInfoError("the highlights are still drafts; review them first")
        print("::warning::the release highlights are still drafts", file=sys.stderr)
    changes = [{"title": None, "text": _bounded(_plain(text), MAX_TEXT, "highlight")}
               for text in release_notes.highlights_of(markdown)]
    if not changes:
        raise UpdateInfoError("the release notes list no highlight")
    return changes


def parse_notes(markdown: str, version: str, *, strict_title: bool = True) -> dict:
    """The summary and the changes of one release's notes.

    The summary is the prose between the title and the first change. In generated
    notes the changes are the reviewed highlights. In older notes each paragraph
    before the first `##` section that opens with a bold title is one change, and
    plain paragraphs after the first title are housekeeping and left out.
    """
    markdown = markdown.replace("\r\n", "\n")
    head = markdown.split("\n## ", 1)[0]
    generated = release_notes.FORMAT_MARKER in head
    paragraphs = [part.strip() for part in re.split(r"\n[ \t]*\n", head)
                  if part.strip() and not part.strip().startswith("<!--")]
    if not paragraphs or not paragraphs[0].startswith("# "):
        raise UpdateInfoError("release notes must start with a title")
    expected = f"# Automexia Terminal {version}"
    if paragraphs[0] != expected:
        if strict_title:
            raise UpdateInfoError(f"release notes are titled {paragraphs[0]!r}, expected {expected!r}")
        print(f"::warning::release notes are titled for another version than {version}", file=sys.stderr)
    summary: list[str] = []
    sections: list[dict[str, str]] = []
    for paragraph in paragraphs[1:]:
        match = SECTION.fullmatch(paragraph)
        if match:
            sections.append({
                "title": _bounded(_plain(match["title"]).rstrip("."), MAX_TITLE, "change title"),
                "text": _bounded(_plain(match["text"]), MAX_TEXT, "change description"),
            })
        elif not sections:
            summary.append(_plain(paragraph))
    if generated:
        sections = _highlights(markdown, strict_title)
    if len(sections) > MAX_SECTIONS:
        raise UpdateInfoError(f"release notes have more than {MAX_SECTIONS} changes")
    return {"summary": _bounded(" ".join(summary), MAX_SUMMARY, "release summary"), "sections": sections}


def build(*, version: str, commit: str, notes: str, linux_glibc: str, macos: str,
          urgency: str = "normal", strict_title: bool = True) -> bytes:
    """The exact bytes of `update-info.json`. The same inputs give the same bytes."""
    if COMMIT.fullmatch(commit) is None:
        raise UpdateInfoError("the commit must be a full lowercase hash")
    if urgency not in URGENCIES:
        raise UpdateInfoError(f"urgency must be one of {URGENCIES}")
    for label, value in (("glibc", linux_glibc), ("macOS", macos)):
        if DOTTED_VERSION.fullmatch(value) is None:
            raise UpdateInfoError(f"the minimum {label} version must be dotted numbers")
    document = {
        "schema": SCHEMA,
        "product": PRODUCT,
        "version": version,
        "tag": release_tag(version),
        "source_commit": commit,
        "urgency": urgency,
        # No release has needed a stepping stone yet; a null allows any older build.
        "requires": {"previous_version": None, "linux_glibc": linux_glibc, "macos": macos},
        "notes": parse_notes(notes, version, strict_title=strict_title),
    }
    data = (json.dumps(document, indent=2, sort_keys=True, ensure_ascii=False) + "\n").encode("utf-8")
    if len(data) > MAX_BYTES:
        raise UpdateInfoError(f"{NAME} exceeds {MAX_BYTES} bytes")
    return data


def _unique_keys(pairs: list[tuple[str, object]]) -> dict:
    value: dict = {}
    for key, item in pairs:
        if key in value:
            raise UpdateInfoError(f"{NAME} repeats the key {key!r}")
        value[key] = item
    return value


def validate(data: bytes, *, version: str, commit: str) -> dict:
    """Refuse a file that is not exactly this release's, in the shape this module writes."""
    if len(data) > MAX_BYTES:
        raise UpdateInfoError(f"{NAME} exceeds {MAX_BYTES} bytes")
    try:
        document = json.loads(data.decode("utf-8"), object_pairs_hook=_unique_keys)
    except (UnicodeDecodeError, json.JSONDecodeError) as error:
        raise UpdateInfoError(f"{NAME} is not UTF-8 JSON") from error
    keys = {"schema", "product", "version", "tag", "source_commit", "urgency", "requires", "notes"}
    if not isinstance(document, dict) or set(document) != keys:
        raise UpdateInfoError(f"{NAME} must have exactly the keys {sorted(keys)}")
    if (document["schema"] != SCHEMA or document["product"] != PRODUCT
            or document["version"] != version or document["tag"] != release_tag(version)
            or document["source_commit"] != commit or document["urgency"] not in URGENCIES):
        raise UpdateInfoError(f"{NAME} describes a different release")
    requires, notes = document["requires"], document["notes"]
    if not isinstance(requires, dict) or set(requires) != {"previous_version", "linux_glibc", "macos"}:
        raise UpdateInfoError(f"{NAME} requirements are incomplete")
    if not isinstance(notes, dict) or set(notes) != {"summary", "sections"} or not isinstance(notes["sections"], list):
        raise UpdateInfoError(f"{NAME} notes are incomplete")
    texts = [(notes["summary"], MAX_SUMMARY)]
    if len(notes["sections"]) > MAX_SECTIONS:
        raise UpdateInfoError(f"{NAME} has too many changes")
    for section in notes["sections"]:
        if not isinstance(section, dict) or set(section) != {"title", "text"}:
            raise UpdateInfoError(f"{NAME} has a malformed change")
        if section["title"] is not None:
            texts.append((section["title"], MAX_TITLE))
        texts.append((section["text"], MAX_TEXT))
    if any(not isinstance(text, str) or not 0 < len(text) <= limit or not text.isprintable()
           for text, limit in texts):
        raise UpdateInfoError(f"{NAME} has missing, oversized or unprintable text")
    return document


def macos_minimum(plist: Path = INFO_PLIST) -> str:
    """The minimum macOS version the packaged application already declares."""
    if plist.is_symlink() or plist.stat().st_size > MAX_NOTES_BYTES:
        raise UpdateInfoError("the bundle template must be a small regular file")
    value = plistlib.loads(plist.read_bytes()).get("LSMinimumSystemVersion")
    if not isinstance(value, str):
        raise UpdateInfoError("the bundle template declares no minimum macOS version")
    return value


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("build",))
    parser.add_argument("--version", required=True)
    parser.add_argument("--commit", required=True)
    parser.add_argument("--notes", type=Path, required=True)
    parser.add_argument("--linux-glibc", required=True)
    parser.add_argument("--urgency", choices=URGENCIES, default="normal")
    parser.add_argument("--mode", choices=MODES, default="release",
                        help="a rehearsal warns about notes titled for another version instead of failing")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    try:
        if args.notes.is_symlink() or not args.notes.is_file() or args.notes.stat().st_size > MAX_NOTES_BYTES:
            raise UpdateInfoError("release notes must be a small regular file")
        data = build(
            version=args.version, commit=args.commit, notes=args.notes.read_text(encoding="utf-8"),
            linux_glibc=args.linux_glibc, macos=macos_minimum(), urgency=args.urgency,
            strict_title=args.mode == "release",
        )
        with args.output.open("xb") as handle:  # never replace an existing release file
            handle.write(data)
    except (ValueError, OSError, KeyError, plistlib.InvalidFileException) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
