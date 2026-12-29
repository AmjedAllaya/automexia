#!/usr/bin/env python3
"""The importable ruleset for main must say what the protection contract says."""

from __future__ import annotations

import json
from pathlib import Path
import unittest


ROOT = Path(__file__).resolve().parents[2]
# The app id of GitHub Actions: only its runs satisfy a required check.
GITHUB_ACTIONS_APP = 15368


def load(relative: str) -> dict:
    return json.loads((ROOT / relative).read_text(encoding="utf-8"))


class MainRulesetTests(unittest.TestCase):
    def setUp(self) -> None:
        self.ruleset = load(".github/rulesets/main.json")
        self.rules = {rule["type"]: rule.get("parameters", {}) for rule in self.ruleset["rules"]}

    def test_it_binds_everyone_on_the_default_branch(self) -> None:
        self.assertEqual(self.ruleset["enforcement"], "active")
        self.assertEqual(self.ruleset["bypass_actors"], [])
        self.assertEqual(
            self.ruleset["conditions"]["ref_name"], {"include": ["~DEFAULT_BRANCH"], "exclude": []}
        )

    def test_history_cannot_be_rewritten_or_bypass_a_pull_request(self) -> None:
        for rule in ("deletion", "non_fast_forward", "required_linear_history"):
            self.assertIn(rule, self.rules)
        self.assertEqual(self.rules["pull_request"]["allowed_merge_methods"], ["squash"])

    def test_it_requires_the_contract_checks_on_an_up_to_date_branch(self) -> None:
        checks = self.rules["required_status_checks"]
        self.assertTrue(checks["strict_required_status_checks_policy"])
        required = load(".github/repository-protection.json")["ordinary_ci"]["required_checks"]
        self.assertEqual([item["context"] for item in checks["required_status_checks"]], required)
        self.assertEqual(
            {item["integration_id"] for item in checks["required_status_checks"]},
            {GITHUB_ACTIONS_APP},
        )


if __name__ == "__main__":
    unittest.main()
