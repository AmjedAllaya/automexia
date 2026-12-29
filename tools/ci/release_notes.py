#!/usr/bin/env python3
"""Draft and check the per-version release notes in docs/public-release/notes/.

Each release has one notes file, `docs/public-release/notes/<version>.md`, kept
forever. `generate` writes it from `TEMPLATE.md` and the changelog fragments in
`changes/`; the mechanical parts (the download table, the signing disclosure, the
changes by category, the compare link) come from one source each, so the notes can
never claim more than the build has, and the highlights are drafted for a person to
finish. `check` validates the structure and refuses an unreviewed draft.

  generate --version V   write notes/V.md; refuses to overwrite an existing file
  check [--version V]    validate one file (default: the workspace version); a draft
                         or a file without the current format fails
  check --all            validate every file in the folder and the template; legacy
                         files from before the template are accepted, drafts are too
  highlights --version V print the highlights, one line each, without the draft marker

The owner-run publisher posts the file as the release body, which GitHub shows
without HTML comments and without a way to resolve relative links, so the notes use
absolute links only. Nothing here needs signing credentials, a compiler or the network.
"""
from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

import changelog_assemble as changelog
import config_roundtrip
from check_public_release_metadata import PUBLIC_KEY
from release_downloads import REPOSITORY_URL, download_guide, notes_path
from release_identity import release_tag, split_version, version_from_tag, version_key

ROOT = Path(__file__).resolve().parents[2]
NOTES_DIRECTORY = "docs/public-release/notes"
TEMPLATE = "TEMPLATE.md"
FORMAT_MARKER = "<!-- release-notes-format: 2 -->"
MAX_BYTES = 64 * 1024
# Room under that limit for the highlights to be rewritten after the draft.
REWRITE_HEADROOM = 4 * 1024
MAX_HIGHLIGHTS = 5
# The Debian changelog takes the highlights as bullets, so it sets their length.
MAX_HIGHLIGHT_CHARACTERS = 300
# A backticked `DRAFT` names the marker in a change description; any other one is a marker left behind.
DRAFT = re.compile(r"(?<!`)\bDRAFT\b(?!`)")
SECTIONS = (
    "Highlights",
    "Choose your download",
    "Signing and trust",
    "Verify your download",
    "Upgrade and roll back",
    "Known issues",
    "Changes by category",
    "Full changelog",
)
PLACEHOLDER = re.compile(r"\{\{[a-z_]+\}\}")
# The bare scheme names no file; a file address does only with something after it.
LOCAL_PATH = re.compile(r"(?i)(?:\b[a-z]:\\|file://(?=[^\s`'\")\]>])|(?<![\w/.-])/(?:home|users|tmp|var|root|mnt|private)/)")
LINK = re.compile(r"!?\[[^\]]*\]\(([^)\s]*)[^)]*\)")
# Highest category first: what protects users, what breaks them, then what is new.
HIGHLIGHT_ORDER = ("Security", "Added", "Fixed", "Changed", "Removed", "Deprecated")
DRAFT_COMMENT = '<!-- DRAFT: review the highlights, then delete this comment and every "DRAFT:" prefix. -->'

SIGNING_UNSIGNED_ALPHA = """\
**Windows packages are unsigned. macOS is not notarized.** The macOS app has
an ad-hoc signature needed for local execution; it does not identify a verified
Apple developer. Windows or macOS may warn about or block these downloads.
Do not disable antivirus, SmartScreen or Gatekeeper globally. If your device
policy requires publisher-signed/notarized software, use a permitted build
from source or wait for an appropriately signed release."""

VERIFY_TEXT = """\
Verify the downloaded artifact against SHA256SUMS. SHA256SUMS.minisig is signed
with the project's existing release key; this protects package integrity and
is separate from operating-system publisher trust. The release includes a
source-bound manifest and SPDX/CycloneDX dependency inventories.

Public verification key:

```text
{key}
```"""

UPGRADE_TEXT = """\
Updates are explicit downloads: Automexia does not update itself. Install the new
package the same way you installed the old one (installer, package manager or
extracted archive), and back up your configuration first because this is prerelease
software. To go back, install the previous release's package from the Releases page;
older releases stay available and are unchanged. Settings saved by a newer release
can be unreadable to an older one."""

# A declared rollback break is one more paragraph, after the standard wording.
ROLLBACK_PREFIX = "\n\nRolling back: "


def upgrade_text(root: Path, previous: str | None) -> str:
    """The standard wording, with what a rollback to `previous` loses when that was declared."""
    path = root / config_roundtrip.FIXTURES / "compat.json"
    if previous is None or not path.is_file():
        return UPGRADE_TEXT
    try:
        sentence, _ = config_roundtrip.declared_for(config_roundtrip.load_compat(path), previous)
    except config_roundtrip.RoundTripError as error:
        raise NotesError([str(error)]) from None
    return UPGRADE_TEXT if sentence is None else UPGRADE_TEXT + ROLLBACK_PREFIX + sentence.strip()


KNOWN_ISSUES_DEFAULT = """\
Native CI does not certify every distribution, GPU, assistive technology or desktop
environment, and this alpha does not claim stable-release or long-duration
certification. Check the [Releases page](https://github.com/AmjedAllaya/automexia/releases)
for corrections after publication."""


class NotesError(ValueError):
    """Release notes cannot be generated or fail their checks; `problems` lists every reason."""

    def __init__(self, problems: list[str]) -> None:
        super().__init__("; ".join(problems))
        self.problems = problems


def signing_section(version: str) -> str:
    """The signing disclosure for the channel this version ships on; the one source of the claim."""
    if not split_version(version)[1]:
        raise NotesError([f"no signing disclosure is defined for the channel of {version}; add it with the signing work"])
    return SIGNING_UNSIGNED_ALPHA


def verify_section(key: str) -> str:
    return VERIFY_TEXT.format(key=key)


def first_sentence(text: str) -> str:
    text = re.sub(r"!?\[([^\]]*)\]\([^)]*\)", r"\1", text)
    text = re.sub(r"\s+", " ", text).strip()
    match = re.search(r"(?<=[.!?])\s", text)
    sentence = text[: match.start()] if match else text
    if len(sentence) > MAX_HIGHLIGHT_CHARACTERS - len("DRAFT: "):
        sentence = sentence[: MAX_HIGHLIGHT_CHARACTERS - len("DRAFT: ") - 3].rstrip() + "..."
    return sentence


def bullets_of(entry: changelog.Entry) -> list[str]:
    """The top-level bullets of an entry, each joined onto one line."""
    bullets: list[list[str]] = []
    for line in entry.text.split("\n"):
        if line.startswith("- "):
            bullets.append([line[2:]])
        elif bullets:
            bullets[-1].append(line.strip())
    return [" ".join(part for part in bullet if part) for bullet in bullets]


def draft_highlights(result: changelog.Scan) -> list[str]:
    """Up to five one-line drafts: security first, then breaking changes, then the rest by category."""
    breaking = {(item["fragment"], item["category"]) for item in result.breaking}
    candidates: list[tuple[int, int, int, str]] = []
    for entry in result.entries:
        rank = HIGHLIGHT_ORDER.index(entry.category)
        flagged = (entry.fragment, entry.category) in breaking
        for position, bullet in enumerate(bullets_of(entry)):
            if bullet and not bullet.startswith("#"):
                priority = 0 if entry.category == "Security" else 1 if flagged else 2 + rank
                candidates.append((position, priority, len(candidates), bullet))
    # The first bullet of every entry competes first, so one large fragment cannot fill the list.
    lines: list[str] = []
    seen: set[str] = set()
    for _, _, _, bullet in sorted(candidates, key=lambda item: (item[0] > 0, item[1], item[2])):
        sentence = first_sentence(bullet)
        if sentence and sentence not in seen:
            seen.add(sentence)
            lines.append(f"- DRAFT: {sentence}")
        if len(lines) == MAX_HIGHLIGHTS:
            break
    return lines


def sections_of(text: str) -> tuple[list[tuple[str, str]], str]:
    """The level-two sections outside code fences, and the text before the first one."""
    sections: list[tuple[str, list[str]]] = []
    head: list[str] = []
    fence: str | None = None
    for line in text.split("\n"):
        marker = re.match(r"^(`{3,}|~{3,})", line)
        if marker and fence is None:
            fence = marker.group(1)[0]
        elif marker and fence == marker.group(1)[0]:
            fence = None
        if fence is None and line.startswith("## "):
            sections.append((line[3:].strip(), []))
        elif sections:
            sections[-1][1].append(line)
        else:
            head.append(line)
    return [(name, "\n".join(body).strip("\n")) for name, body in sections], "\n".join(head)


def previous_version(root: Path, version: str, explicit: str | None) -> str | None:
    """The newest published release older than `version`, from `--previous-tag` or the local tags."""
    if explicit is not None:
        found = version_from_tag(explicit)
        if found is None:
            raise NotesError([f"--previous-tag {explicit!r} is not a release tag"])
        return found
    from version_bump import published_tags

    older = [
        candidate for tag in published_tags(root, [], True)
        if (candidate := version_from_tag(tag)) is not None and version_key(candidate) < version_key(version)
    ]
    return max(older, key=version_key) if older else None


def known_issues_seed(root: Path, previous: str | None) -> str:
    """Carry the previous release's known issues forward, so a person edits instead of retyping."""
    if previous is None:
        return KNOWN_ISSUES_DEFAULT
    path = root / notes_path(previous)
    if not path.is_file():
        return KNOWN_ISSUES_DEFAULT
    sections, _ = sections_of(path.read_text(encoding="utf-8"))
    for wanted in ("Known issues", "Scope and known limitations"):
        for name, body in sections:
            if name == wanted and body.strip():
                return body.strip()
    return KNOWN_ISSUES_DEFAULT


def compare_text(version: str, previous: str | None) -> str:
    tag = release_tag(version)
    if previous is None:
        return "No earlier release is published, so there is nothing to compare with."
    return f"Compare with the previous release: {REPOSITORY_URL}/compare/{release_tag(previous)}...{tag}"


def condensed_changes(entries: list[changelog.Entry], tag: str) -> tuple[str, str]:
    """Two shorter forms of the changes section, for a release too large to quote in full."""
    full = f"The full text of every change is in the [changelog]({REPOSITORY_URL}/blob/{tag}/{changelog.CHANGELOG})."
    groups = {category: [bullet for entry in entries if entry.category == category for bullet in bullets_of(entry)]
              for category in changelog.CATEGORIES}
    lines = [f"### {category}\n\n" + "\n".join(f"- {first_sentence(bullet)}" for bullet in bullets)
             for category, bullets in groups.items() if bullets]
    counts = "\n".join(f"- {category}: {len(bullets)}" for category, bullets in groups.items() if bullets)
    return "\n\n".join([full, *lines]), full + "\n\n" + counts


def render(root: Path, version: str, previous_tag: str | None = None) -> str:
    split_version(version)
    fragments, problems, warnings = changelog.load_fragments(root)
    result = changelog.scan(fragments, problems, warnings)
    if result.problems:
        raise NotesError(result.problems)
    if not result.entries:
        raise NotesError(["changes/ holds no fragment, so there is nothing to put in the notes"])
    template_path = root / NOTES_DIRECTORY / TEMPLATE
    try:
        template = template_path.read_text(encoding="utf-8")
    except OSError as error:
        raise NotesError([f"could not read {NOTES_DIRECTORY}/{TEMPLATE}: {error.strerror or error}"]) from None
    previous = previous_version(root, version, previous_tag)
    tag = release_tag(version)
    values = {
        "version": version,
        "highlights": DRAFT_COMMENT + "\n\n" + "\n".join(draft_highlights(result)),
        "download_guide": download_guide(version).rstrip("\n"),
        "signing": signing_section(version),
        "verify": verify_section(PUBLIC_KEY),
        "upgrade": upgrade_text(root, previous),
        "known_issues": known_issues_seed(root, previous),
        "changes": changelog.groups_markdown(result.entries, f"{REPOSITORY_URL}/blob/{tag}/").rstrip("\n"),
        "compare": compare_text(version, previous),
    }
    unknown = sorted(set(PLACEHOLDER.findall(template)) - {"{{" + name + "}}" for name in values})
    if unknown:
        raise NotesError([f"{TEMPLATE} uses unknown placeholders: {', '.join(unknown)}"])
    # A busy week can hold more than the publisher accepts; the changelog keeps what the notes then leave out.
    for changes in (values["changes"], *condensed_changes(result.entries, tag)):
        values["changes"] = changes
        text = PLACEHOLDER.sub(lambda match: values[match.group()[2:-2]], template)
        if len(text.encode("utf-8")) <= MAX_BYTES - REWRITE_HEADROOM:
            break
    return text if text.endswith("\n") else text + "\n"


def check_text(text: str, version: str, *, allow_draft: bool = False, allow_legacy: bool = False,
               public_key: str = PUBLIC_KEY) -> list[str]:
    """Every reason these notes cannot ship as the notes of `version`; empty when they can."""
    problems: list[str] = []
    data = text.encode("utf-8")
    if text.startswith("\ufeff"):
        problems.append("the notes start with a byte-order mark")
    if "\r" in text:
        problems.append("the notes must use LF line endings")
    if changelog.UNSAFE.search(text.removeprefix("\ufeff")):
        problems.append("the notes contain a control or bidirectional character")
    if len(data) > MAX_BYTES:
        problems.append(f"the notes are {len(data)} bytes; the publisher rejects more than {MAX_BYTES}")
    if not text.endswith("\n"):
        problems.append("the notes must end with a newline")
    first = text.split("\n", 1)[0]
    if first != f"# Automexia Terminal {version}":
        problems.append(f"the first line must be '# Automexia Terminal {version}'")
    if LOCAL_PATH.search(text):
        problems.append("the notes name a local path")
    if PLACEHOLDER.search(text):
        problems.append("the notes still contain a template placeholder")
    for target in LINK.findall(text):
        if not (target.startswith("https://") and "@" not in target.split("/", 3)[2]) and not target.startswith("#"):
            problems.append(f"link {target!r} must be an absolute https link or an in-page anchor")
    sections, head = sections_of(text)
    names = [name for name, _ in sections]
    guide = download_guide(version).split("\n", 1)[1].strip("\n")
    bodies = dict(sections)
    if names.count("Choose your download") != 1 or bodies.get("Choose your download") != guide:
        problems.append("the download section must equal the generated download guide")
    if FORMAT_MARKER not in head:
        if not allow_legacy:
            problems.append(f"the notes lack {FORMAT_MARKER}; regenerate them from {TEMPLATE}")
        elif "Signing and verification" not in names:
            problems.append("a legacy note must keep its 'Signing and verification' section")
        return problems
    if names != list(SECTIONS):
        problems.append("the sections must be, in order: " + ", ".join(SECTIONS))
        return problems
    bullets = [line for line in bodies["Highlights"].split("\n") if line.startswith("- ")]
    if not 1 <= len(bullets) <= MAX_HIGHLIGHTS:
        problems.append(f"give between 1 and {MAX_HIGHLIGHTS} highlights")
    for bullet in bullets:
        if len(bullet) - 2 > MAX_HIGHLIGHT_CHARACTERS:
            problems.append(f"a highlight is longer than {MAX_HIGHLIGHT_CHARACTERS} characters")
    if DRAFT.search(text) and not allow_draft:
        problems.append("the notes still carry a DRAFT marker; review the highlights and remove it")
    try:
        if bodies["Signing and trust"] != signing_section(version):
            problems.append("the signing section must equal the disclosure for this channel")
    except NotesError as error:
        problems.extend(error.problems)
    if bodies["Verify your download"] != verify_section(public_key):
        problems.append("the verify section must carry the release's public key and the checking steps")
    declared = bodies["Upgrade and roll back"].removeprefix(UPGRADE_TEXT)
    if bodies["Upgrade and roll back"] != UPGRADE_TEXT and not (
            declared.startswith(ROLLBACK_PREFIX) and len(declared) > len(ROLLBACK_PREFIX)
            and "\n" not in declared[len(ROLLBACK_PREFIX):]):
        problems.append("the upgrade section must keep the standard wording")
    if not bodies["Known issues"].strip():
        problems.append("the known issues section is empty")
    if not bodies["Changes by category"].strip():
        problems.append("the changes section is empty")
    compare = bodies["Full changelog"]
    tag = release_tag(version)
    if not (re.fullmatch(re.escape(f"Compare with the previous release: {REPOSITORY_URL}/compare/") + r"[^\s]+\.\.\." + re.escape(tag), compare)
            or compare == compare_text(version, None)):
        problems.append("the last section must be the compare link ending at this release's tag, or the no-earlier-release sentence")
    return problems


def highlights_of(text: str) -> list[str]:
    sections, _ = sections_of(text)
    body = dict(sections).get("Highlights", "")
    return [re.sub(r"^DRAFT:\s*", "", line[2:]).strip() for line in body.split("\n") if line.startswith("- ")]


def read_notes(root: Path, version: str) -> str:
    path = root / notes_path(version)
    try:
        data = path.read_bytes()
    except OSError as error:
        raise NotesError([f"could not read {notes_path(version)}: {error.strerror or error}"]) from None
    if len(data) > MAX_BYTES * 2:
        raise NotesError([f"{notes_path(version)} is far larger than the {MAX_BYTES} bytes the publisher accepts"])
    try:
        return data.decode("utf-8")
    except UnicodeDecodeError:
        raise NotesError([f"{notes_path(version)} is not strict UTF-8"]) from None


def check(root: Path, version: str, *, allow_draft: bool = False, allow_legacy: bool = False,
          public_key: str = PUBLIC_KEY) -> None:
    problems = check_text(read_notes(root, version), version, allow_draft=allow_draft,
                          allow_legacy=allow_legacy, public_key=public_key)
    if problems:
        raise NotesError([f"{notes_path(version)}: {problem}" for problem in problems])


def check_template(root: Path) -> None:
    path = root / NOTES_DIRECTORY / TEMPLATE
    try:
        text = path.read_text(encoding="utf-8")
    except OSError as error:
        raise NotesError([f"could not read {NOTES_DIRECTORY}/{TEMPLATE}: {error.strerror or error}"]) from None
    sections, head = sections_of(text)
    problems = []
    if FORMAT_MARKER not in head:
        problems.append(f"{TEMPLATE} must carry {FORMAT_MARKER}")
    # The generated download guide brings its own "Choose your download" heading.
    expected = [name for name in SECTIONS if name != "Choose your download"]
    if [name for name, _ in sections] != expected:
        problems.append(f"{TEMPLATE} must hold the sections, in order: " + ", ".join(expected))
    placeholders = {"version", "highlights", "download_guide", "signing", "verify", "upgrade",
                    "known_issues", "changes", "compare"}
    missing = sorted(placeholders - {match[2:-2] for match in PLACEHOLDER.findall(text)})
    if missing:
        problems.append(f"{TEMPLATE} is missing the placeholders: {', '.join(missing)}")
    if problems:
        raise NotesError(problems)


def check_all(root: Path, *, allow_draft: bool = True, public_key: str = PUBLIC_KEY) -> int:
    """Check the template and every notes file; return how many notes files there are."""
    check_template(root)
    directory = root / NOTES_DIRECTORY
    problems: list[str] = []
    count = 0
    for path in sorted(directory.glob("*.md")):
        if path.name == TEMPLATE:
            continue
        version = path.name[:-3]
        try:
            split_version(version)
        except ValueError:
            problems.append(f"{NOTES_DIRECTORY}/{path.name} is not named <version>.md")
            continue
        count += 1
        try:
            check(root, version, allow_draft=allow_draft, allow_legacy=True, public_key=public_key)
        except NotesError as error:
            problems.extend(error.problems)
    if problems:
        raise NotesError(problems)
    return count


def workspace_version(root: Path) -> str:
    from version_bump import Tree, Workspace

    return Workspace(Tree(root)).version


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--root", type=Path, default=ROOT, help="repository root (default: this checkout)")
    commands = parser.add_subparsers(dest="command", required=True)
    generate = commands.add_parser("generate", help="write the notes of a new version from the template and the fragments")
    generate.add_argument("--version", required=True)
    generate.add_argument("--previous-tag", help="tag of the previous release (default: the newest older local tag)")
    check_parser = commands.add_parser("check", help="validate the notes of one version, or all of them")
    check_parser.add_argument("--version", help="default: the workspace version")
    check_parser.add_argument("--all", action="store_true", help="every notes file and the template; legacy files and drafts pass")
    check_parser.add_argument("--allow-draft", action="store_true", help="accept the DRAFT marker (a release pull request in review)")
    check_parser.add_argument("--public-key", default=PUBLIC_KEY, help="the release's public key, for example from the repository variable")
    show = commands.add_parser("highlights", help="print the highlights without the draft marker")
    show.add_argument("--version", required=True)
    args = parser.parse_args(argv)
    root = args.root.resolve()
    try:
        if args.command == "generate":
            path = root / notes_path(args.version)
            if path.exists():
                raise NotesError([f"{notes_path(args.version)} exists; edit it, or delete it to draft it again"])
            text = render(root, args.version, args.previous_tag)
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text, encoding="utf-8", newline="\n")
            print(f"Drafted {notes_path(args.version)}: review the highlights, then run check")
        elif args.command == "check":
            if args.all:
                print(f"PASS: {check_all(root, public_key=args.public_key)} release notes files and the template are valid")
            else:
                version = args.version or workspace_version(root)
                check(root, version, allow_draft=args.allow_draft, public_key=args.public_key)
                print(f"PASS: the release notes of {version} are ready")
        else:
            for line in highlights_of(read_notes(root, args.version)):
                print(line)
    except NotesError as error:
        for problem in error.problems:
            print(f"release_notes: {problem}", file=sys.stderr)
        return 1
    except ValueError as error:
        print(f"release_notes: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
