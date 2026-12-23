#!/usr/bin/env python3
"""Keep the weekly release train record and its runbook honest.

ADR 0113 records the shape of the train and the runbook records what exists, so
these tests pin the contract between them: the decision keeps its required
sections and its off-switch, holds no clock times and links no private material;
the decision index lists it; and every runbook section says whether it exists,
so the guide never claims more than the repository can do. Each rule also has a
mutation test, so the validators here cannot silently stop checking.
"""

from __future__ import annotations

import importlib.util
from pathlib import Path
import re
import unittest


ROOT = Path(__file__).resolve().parents[2]
ADR_PATH = ROOT / "docs/adr/0113-weekly-release-train.md"
RUNBOOK_PATH = ROOT / "docs/RELEASE-TRAIN.md"
DECISIONS_PATH = ROOT / "docs/DECISIONS.md"
DOCS_INDEX_PATH = ROOT / "docs/index.md"

ADR_NUMBER = "0113"
ADR_SECTIONS = (
    "## Context",
    "## Decision",
    "## Alternatives and why they were rejected",
    "## Contract and boundaries",
    "## Consequences",
    "## Off-switch and rollback",
)
OFF_SWITCH = "AUTOMEXIA_RELEASE_TRAIN=off"
# "Keep it under two pages": the shape of the decision, not its schedule.
ADR_MAX_WORDS = 1200
CLOCK_TIME = re.compile(r"(?<![\w.])(?:[01]?\d|2[0-3]):[0-5]\d(?!\w|\.\d)")
EXTERNAL_LINK = re.compile(r"\]\((?:[a-z][a-z0-9+.-]*:|//)", re.IGNORECASE)

RUNBOOK_SECTIONS = (
    "What exists today",
    "Calendar",
    "Roles",
    "Skip rules",
    "Checklists",
    "Turning the train off",
    "Break-glass",
)
STATUS_LINE = re.compile(
    r"Status: (?:Available|Not implemented \(planned, step [1-9][0-9]*\))"
)
FENCE = re.compile(r"^ {0,3}(`{3,}|~{3,})")


def load_module(name: str, filename: str):
    path = Path(__file__).with_name(filename)
    spec = importlib.util.spec_from_file_location(name, path)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"could not load {filename}")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


HYGIENE = load_module("automexia_release_train_hygiene", "check_documentation_hygiene.py")


def read(path: Path) -> str:
    return path.read_text(encoding="utf-8")


def level_two_sections(text: str) -> list[tuple[str, list[str]]]:
    """Return each `## ` section outside code fences as (title, body lines)."""
    sections: list[tuple[str, list[str]]] = []
    fence: tuple[str, int] | None = None
    for line in text.splitlines():
        opener = FENCE.match(line)
        if fence is not None:
            if opener and opener.group(1)[0] == fence[0] and len(opener.group(1)) >= fence[1]:
                fence = None
        elif opener:
            fence = (opener.group(1)[0], len(opener.group(1)))
        elif line.startswith("## "):
            sections.append((line[3:].strip(), []))
            continue
        if sections:
            sections[-1][1].append(line)
    return sections


def adr_problems(text: str) -> list[str]:
    problems: list[str] = []
    if not text.startswith("# ADR 0113: "):
        problems.append("the title must be `# ADR 0113: ...`")
    if not re.search(r"^Status: Accepted\b", text, re.MULTILINE):
        problems.append("the status must start with `Status: Accepted`")
    lines = set(text.splitlines())
    for heading in ADR_SECTIONS:
        if heading not in lines:
            problems.append(f"missing section {heading!r}")
    if OFF_SWITCH not in text:
        problems.append(f"the off-switch {OFF_SWITCH} is not documented")
    if CLOCK_TIME.search(text):
        problems.append("a clock time belongs in the runbook, not in the decision")
    if EXTERNAL_LINK.search(text):
        problems.append("the decision must be self-contained and link only repository files")
    if ".automexia-private" in text:
        problems.append("the decision must not reference private documentation")
    if len(text.split()) > ADR_MAX_WORDS:
        problems.append(f"the decision exceeds {ADR_MAX_WORDS} words")
    return problems


def runbook_problems(text: str) -> list[str]:
    problems: list[str] = []
    sections = level_two_sections(text)
    titles = [title for title, _ in sections]
    if titles != list(RUNBOOK_SECTIONS):
        problems.append(
            f"sections must be exactly {list(RUNBOOK_SECTIONS)} in order, found {titles}"
        )
    for title, body in sections:
        statuses = [line for line in body if line.startswith("Status:")]
        if len(statuses) != 1:
            problems.append(f"{title}: expected exactly one status line, found {len(statuses)}")
            continue
        status = statuses[0]
        if not STATUS_LINE.fullmatch(status):
            problems.append(f"{title}: unknown status {status!r}")
        first = next((line for line in body if line.strip()), "")
        if first != status:
            problems.append(f"{title}: the status line must come first")
    status_of = {
        title: next((line for line in body if line.startswith("Status:")), "")
        for title, body in sections
    }
    if status_of.get("What exists today") != "Status: Available":
        problems.append("What exists today describes the current process, so it is Available")
    return problems


def decision_index_problems(text: str, adr_filename: str) -> list[str]:
    row = re.compile(
        rf"^\| \[{ADR_NUMBER}\]\(adr/{re.escape(adr_filename)}\) \| .+ \|$", re.MULTILINE
    )
    return [] if row.search(text) else [f"docs/DECISIONS.md has no row for {adr_filename}"]


class WeeklyReleaseTrainDecisionTests(unittest.TestCase):
    def test_the_decision_is_the_only_file_with_its_number(self) -> None:
        matches = sorted((ROOT / "docs/adr").glob(f"{ADR_NUMBER}-*.md"))
        self.assertEqual([path.name for path in matches], [ADR_PATH.name])
        self.assertEqual(HYGIENE.adr_number_collisions(ROOT), {})

    def test_the_decision_keeps_its_contract(self) -> None:
        self.assertEqual(adr_problems(read(ADR_PATH)), [])

    def test_the_decision_index_lists_the_decision(self) -> None:
        self.assertEqual(decision_index_problems(read(DECISIONS_PATH), ADR_PATH.name), [])

    def test_the_documentation_index_reaches_the_runbook(self) -> None:
        self.assertIn("(RELEASE-TRAIN.md)", read(DOCS_INDEX_PATH))

    def test_the_decision_and_runbook_link_each_other(self) -> None:
        self.assertIn("(../RELEASE-TRAIN.md)", read(ADR_PATH))
        self.assertIn(f"(adr/{ADR_PATH.name}", read(RUNBOOK_PATH))

    def test_the_decision_names_the_ownership_model_it_builds_on(self) -> None:
        text = read(ADR_PATH)
        self.assertIn("(0040-owner-authorized-linux-releases.md)", text)
        self.assertIn(
            "separated by environment and credential, not by headcount",
            " ".join(text.split()),
        )

    def test_each_decision_rule_is_enforced(self) -> None:
        text = read(ADR_PATH)
        mutations = {
            "wrong title": text.replace("# ADR 0113: ", "# ADR 0114: ", 1),
            "not accepted": text.replace("Status: Accepted", "Status: Proposed", 1),
            "missing context": text.replace("## Context", "## Background", 1),
            "missing alternatives": text.replace(
                "## Alternatives and why they were rejected", "## Alternatives", 1
            ),
            "missing off-switch": text.replace(OFF_SWITCH, "AUTOMEXIA_RELEASE_TRAIN"),
            "clock time": text + "\nThe cut is at 14:41.\n",
            "external link": text + "\nSee [plan](https://example.invalid/plan).\n",
            "private reference": text + "\nSee .automexia-private/notes.\n",
            "too long": text + "\n" + "word " * ADR_MAX_WORDS + "\n",
        }
        for name, mutated in mutations.items():
            with self.subTest(mutation=name):
                self.assertNotEqual(mutated, text)
                self.assertTrue(adr_problems(mutated), f"{name} was not caught")

    def test_a_decision_index_without_the_row_is_rejected(self) -> None:
        text = read(DECISIONS_PATH)
        without_row = "\n".join(
            line for line in text.splitlines() if f"adr/{ADR_PATH.name}" not in line
        )
        self.assertNotEqual(without_row, text)
        self.assertTrue(decision_index_problems(without_row, ADR_PATH.name))
        wrong_target = text.replace(f"adr/{ADR_PATH.name}", "adr/0113-other.md")
        self.assertTrue(decision_index_problems(wrong_target, ADR_PATH.name))

    def test_clock_time_detection_ignores_versions_and_dates(self) -> None:
        for text in ("0.0.7-alpha", "2026-12-20", "ADR 0113: title", "v1.2:3"):
            with self.subTest(text=text):
                self.assertIsNone(CLOCK_TIME.search(text))
        for text in ("at 14:41 UTC", "Sunday 06:29", "(05:43)", "cut at 14:41."):
            with self.subTest(text=text):
                self.assertIsNotNone(CLOCK_TIME.search(text))


class ReleaseTrainRunbookTests(unittest.TestCase):
    def test_the_runbook_has_every_section_with_an_honest_status(self) -> None:
        self.assertEqual(runbook_problems(read(RUNBOOK_PATH)), [])

    def test_each_runbook_rule_is_enforced(self) -> None:
        text = read(RUNBOOK_PATH)
        # Any section that is still planned will do; sections become available step by step.
        planned = re.search(r"Status: Not implemented \(planned, step [1-9][0-9]*\)", text).group(0)
        mutations = {
            "missing section": text.replace("## Roles", "## People", 1),
            "reordered sections": text.replace("## Calendar", "## Zebra", 1).replace(
                "## Roles", "## Calendar", 1
            ).replace("## Zebra", "## Roles", 1),
            "missing status": text.replace(planned + "\n", "", 1),
            "duplicate status": text.replace(planned, planned + "\n\n" + planned, 1),
            "planned without a step": text.replace(planned, "Status: Not implemented (planned)", 1),
            "step zero": text.replace(planned, "Status: Not implemented (planned, step 0)", 1),
            "vague status": text.replace(planned, "Status: Coming soon", 1),
            "status not first": text.replace(
                planned, "Times are UTC.\n\n" + planned, 1
            ),
            "today is not available": text.replace(
                "## What exists today\n\nStatus: Available",
                "## What exists today\n\nStatus: Not implemented (planned, step 21)",
                1,
            ),
        }
        for name, mutated in mutations.items():
            with self.subTest(mutation=name):
                self.assertNotEqual(mutated, text)
                self.assertTrue(runbook_problems(mutated), f"{name} was not caught")

    def test_headings_inside_code_fences_are_not_sections(self) -> None:
        text = "# Title\n\n## Calendar\n\nStatus: Available\n\n```text\n## Roles\n```\n"
        self.assertEqual([title for title, _ in level_two_sections(text)], ["Calendar"])


if __name__ == "__main__":
    unittest.main()
