#!/usr/bin/env python3
"""Mutation tests for CP3.3 native imports and workspace task bridges."""

from __future__ import annotations

import copy
import json
from pathlib import Path
import tempfile
import unittest
from unittest import mock

import check_command_productivity_cp33 as policy
from source_map import logical


class Cp33ContractTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.contract = json.loads(policy.bounded_text(policy.CONTRACT))

    def validate_mutation(self, mutate) -> None:
        # Serialize the changed document and re-enter through the bounded file
        # parser, rather than validating a privileged in-memory object.
        document = copy.deepcopy(self.contract)
        mutate(document)
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "contract.json"
            path.write_text(json.dumps(document), encoding="utf-8")
            with self.assertRaises(policy.Cp33Error):
                policy.load_contract(path)

    def test_canonical_repository_contract_and_sources_pass(self) -> None:
        self.assertEqual(
            policy.validate_repository(),
            {
                "native_sources": 6,
                "task_runners": 3,
                "commands": 6,
                "tests": 14,
                "documents": 9,
            },
        )

    def test_workspace_lock_requires_the_shared_acquisition_and_release_owner(self) -> None:
        owner = policy.cp31.validate_write_lock_lifecycle
        with mock.patch.object(policy.cp31, "validate_write_lock_lifecycle", wraps=owner) as called:
            policy.validate_sources(self.contract)
        called.assert_called_once_with(policy.ROOT)
        original = policy.cp31.bounded_text

        def changed(path, maximum=policy.cp31.MAX_POLICY_BYTES):
            source = original(path, maximum)
            if logical(path).name == "private_fs.rs":
                return source.replace("let _ = self.file.unlock();", "// let _ = self.file.unlock();", 1)
            return source

        with mock.patch.object(policy.cp31, "bounded_text", side_effect=changed):
            with self.assertRaisesRegex(policy.Cp33Error, "explicitly unlock"):
                policy.validate_sources(self.contract)

    def test_contract_inventories_cannot_drift(self) -> None:
        self.validate_mutation(lambda document: document["native_sources"].pop())
        self.validate_mutation(lambda document: document["task_runners"].pop())
        self.validate_mutation(lambda document: document["management_commands"].pop())
        self.validate_mutation(
            lambda document: document.__setitem__("status", "partially-done")
        )
        self.validate_mutation(
            lambda document: document["source_files"].append("apps/unreviewed_writer.rs")
        )

    def test_security_and_lifecycle_claims_cannot_weaken(self) -> None:
        for key, expected in policy.EXPECTED_SECURITY.items():
            self.validate_mutation(
                lambda document, key=key, expected=expected: document[
                    "security"
                ].__setitem__(key, not expected)
            )
        for key in policy.EXPECTED_LIFECYCLE:
            self.validate_mutation(
                lambda document, key=key: document["lifecycle"].__setitem__(
                    key, False
                )
            )

    def test_duplicate_contract_key_is_rejected(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "contract.json"
            path.write_text('{"schema":1,"schema":1}', encoding="utf-8")
            with self.assertRaisesRegex(policy.Cp33Error, "duplicate"):
                policy.load_contract(path)

    def test_parser_trust_runtime_and_ui_guards_cannot_disappear(self) -> None:
        original = policy.bounded_text

        def mutated(path, maximum=policy.MAX_POLICY_BYTES):
            # Fault injection happens after the real bounded read, preserving
            # path and size behavior while removing one required source marker.
            source = original(path, maximum)
            replacements = {
                "imports.rs": ("parse_git_inventory", "removed_git_parser"),
                "workspace.rs": (
                    "open_existing_read_only",
                    "removed_read_only_trust_lookup",
                ),
                "worker.rs": (
                    "WORKSPACE_AUTHORIZATION_TTL",
                    "REMOVED_AUTHORIZATION_TTL",
                ),
                "action_surface.rs": (
                    "ensure_selected_workspace_action_authorized",
                    "removed_insertion_guard",
                ),
            }
            if logical(path).name in replacements:
                source = source.replace(*replacements[logical(path).name])
            return source

        with mock.patch.object(policy, "bounded_text", side_effect=mutated):
            with self.assertRaisesRegex(policy.Cp33Error, "missing CP3.3 evidence"):
                policy.validate_sources(self.contract)

    def test_dry_run_cas_and_lifecycle_dispatch_cannot_disappear(self) -> None:
        original = policy.bounded_text

        def mutated(path, maximum=policy.MAX_POLICY_BYTES):
            source = original(path, maximum)
            if logical(path).as_posix().endswith("/src/cli.rs"):
                source = source.replace(
                    'requires = "expected_revision"',
                    'requires = "removed_revision"',
                )
            if logical(path).name == "native_import.rs":
                source = source.replace("replace_conflicts", "removed_conflict_guard")
            return source

        with mock.patch.object(policy, "bounded_text", side_effect=mutated):
            with self.assertRaisesRegex(policy.Cp33Error, "missing CP3.3 evidence"):
                policy.validate_sources(self.contract)

    def test_test_benchmark_fuzz_and_nightly_evidence_cannot_disappear(self) -> None:
        original = policy.bounded_text

        def mutated(path, maximum=policy.MAX_POLICY_BYTES):
            source = original(path, maximum)
            if logical(path).name == "quick_action_imports.rs":
                source = source.replace(
                    "duplicate_secret_control_and_oversized_inventories_fail_closed",
                    "removed_hostile_fixture_test",
                )
            if logical(path).name == "quick_actions.rs":
                source = source.replace(
                    "quick_action_workspace_trust_verify",
                    "removed_trust_benchmark",
                )
            if logical(path).name == "Cargo.toml" and logical(path).parent.name == "fuzz":
                source = source.replace("quick_action_imports", "removed_import_fuzz")
            return source

        with mock.patch.object(policy, "bounded_text", side_effect=mutated):
            with self.assertRaises(policy.Cp33Error):
                policy.validate_sources(self.contract)


if __name__ == "__main__":
    unittest.main()
