#!/usr/bin/env python3
"""Mutation tests for the planned CP2/CP3 alias specification contract."""

from __future__ import annotations

from copy import deepcopy
import importlib.util
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import check_command_productivity_cp22 as CP22
from source_map import SourceTree, logical


ROOT = SourceTree.at(Path(__file__).resolve().parents[2])
SPEC = importlib.util.spec_from_file_location(
    "check_devops_alias_spec",
    ROOT / "tools/ci/check_devops_alias_spec.py",
)
if SPEC is None or SPEC.loader is None:
    raise RuntimeError("could not load CP2/CP3 alias specification checker")
POLICY = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(POLICY)
CONTRACT = json.loads(
    (ROOT / "tests/fixtures/command-productivity/cp2-cp3-alias-spec-v1.json")
    .read_text(encoding="utf-8")
)


class AliasSpecificationTests(unittest.TestCase):
    def test_alias_persistence_requires_the_shared_lock_retirement_owner(self) -> None:
        owner = POLICY.cp31.validate_write_lock_lifecycle
        with patch.object(POLICY.cp31, "validate_write_lock_lifecycle", wraps=owner) as called:
            POLICY.validate_model_evidence(ROOT)
        called.assert_called_once_with(ROOT)
        original = POLICY.cp31.bounded_text

        def changed(path, maximum=POLICY.cp31.MAX_POLICY_BYTES):
            source = original(path, maximum)
            if logical(path).name == "private_fs.rs":
                return source.replace("let _ = self.file.unlock();", "// let _ = self.file.unlock();", 1)
            return source

        with patch.object(POLICY.cp31, "bounded_text", side_effect=changed):
            with self.assertRaisesRegex(POLICY.AliasSpecError, "explicitly unlock"):
                POLICY.validate_model_evidence(ROOT)

    def test_alias_worker_calls_existing_cp22_owner_with_exact_root(self) -> None:
        POLICY.validate_model_evidence(ROOT)
        owner = POLICY.cp22.validate_worker_lifecycle
        with patch.object(POLICY.cp22, "validate_worker_lifecycle", wraps=owner) as called:
            POLICY.validate_model_evidence(ROOT)
        called.assert_called_once_with(ROOT)

    def test_alias_worker_rejects_missing_shared_join(self) -> None:
        POLICY.validate_model_evidence(ROOT)
        original = POLICY.cp22.bounded_text
        runtime_path = ROOT / POLICY.cp22.EXTENSION_WORKER
        self.assertIn("job.handle.join()", original(runtime_path))

        def changed(path, maximum=POLICY.cp22.MAX_POLICY_BYTES):
            text = original(path, maximum)
            if path == runtime_path:
                return text.replace("job.handle.join()", "removed_shared_join()", 1)
            return text

        with patch.object(POLICY.cp22, "bounded_text", side_effect=changed):
            with self.assertRaisesRegex(POLICY.AliasSpecError, "worker-local native cleanup owner"):
                POLICY.validate_model_evidence(ROOT)

    def test_alias_worker_rejects_disconnected_application_shutdown(self) -> None:
        POLICY.validate_model_evidence(ROOT)
        original = POLICY.cp22.bounded_text
        worker_path = ROOT / POLICY.PERSISTENCE_FILES[7]
        source = original(worker_path)
        self.assertIn("self.0.request_shutdown();", source)

        def changed(path, maximum=POLICY.cp22.MAX_POLICY_BYTES):
            text = original(path, maximum)
            if path == worker_path:
                return text.replace("self.0.request_shutdown();", "removed_shutdown();", 1)
            return text

        with patch.object(POLICY.cp22, "bounded_text", side_effect=changed):
            with self.assertRaisesRegex(POLICY.AliasSpecError, "public cancellation owner"):
                POLICY.validate_model_evidence(ROOT)

    def test_alias_worker_retains_search_and_route_requirements(self) -> None:
        POLICY.validate_model_evidence(ROOT)
        original = POLICY.bounded_text
        worker_path = ROOT / POLICY.PERSISTENCE_FILES[7]
        for token in ("SEARCH_COALESCE_INTERVAL", "forget_route"):
            with self.subTest(token=token):
                self.assertIn(token, original(worker_path, POLICY.MAX_APPLICATION_SOURCE_BYTES, "worker fixture"))

                def changed(path, maximum, owner):
                    text = original(path, maximum, owner)
                    return text.replace(token, "REMOVED_REQUIRED_TOKEN") if path == worker_path else text

                with patch.object(POLICY, "bounded_text", side_effect=changed):
                    with self.assertRaisesRegex(POLICY.AliasSpecError, "application tokens"):
                        POLICY.validate_model_evidence(ROOT)

    def test_alias_worker_uses_the_supplied_repository_root(self) -> None:
        POLICY.validate_model_evidence(ROOT)
        read_alias = POLICY.bounded_text
        read_cp22 = POLICY.cp22.bounded_text
        read_cp31 = POLICY.cp31.bounded_text
        with tempfile.TemporaryDirectory() as directory:
            other_root = Path(directory) / "isolated-checkout"
            paths = []

            def alias_read(path, maximum, owner):
                paths.append(path)
                return read_alias(ROOT / path.relative_to(other_root), maximum, owner)

            def cp22_read(path, maximum=POLICY.cp22.MAX_POLICY_BYTES):
                paths.append(path)
                return read_cp22(ROOT / path.relative_to(other_root), maximum)

            def cp31_read(path, maximum=POLICY.cp31.MAX_POLICY_BYTES):
                paths.append(path)
                return read_cp31(ROOT / path.relative_to(other_root), maximum)

            with patch.object(POLICY, "bounded_text", side_effect=alias_read), \
                 patch.object(POLICY.cp22, "bounded_text", side_effect=cp22_read), \
                 patch.object(POLICY.cp31, "bounded_text", side_effect=cp31_read):
                POLICY.validate_model_evidence(other_root)
            self.assertIn(other_root / POLICY.cp22.EXTENSION_WORKER, paths)
            self.assertIn(other_root / POLICY.PERSISTENCE_FILES[7], paths)

    def test_alias_worker_requires_the_installed_shared_checker(self) -> None:
        POLICY.validate_model_evidence(ROOT)
        with patch.object(POLICY.cp22, "validate_worker_lifecycle", None):
            with self.assertRaisesRegex(POLICY.AliasSpecError, "CP2.2 shared lifecycle checker is unavailable"):
                POLICY.validate_model_evidence(ROOT)

    def test_repository_contract_validates(self) -> None:
        counts = POLICY.validate_repository(ROOT)
        self.assertEqual(
            counts,
            {
                "shells": 5,
                "providers": 11,
                "scopes": 6,
                "verification_domains": 10,
                "ux_invariants": 8,
                "model_files": 7,
                "persistence_files": 13,
                "hostile_cases": 11,
                "wiring": 10,
            },
        )

    def test_worker_local_join_literal_is_neither_required_nor_sufficient(self) -> None:
        worker = ROOT / POLICY.PERSISTENCE_FILES[7]
        self.assertNotIn("handle.join()", worker.read_text(encoding="utf-8"))
        POLICY.validate_model_evidence(ROOT)
        CP22.validate_worker_lifecycle()
        original = CP22.bounded_text
        actual_join = "                    match job.handle.join() {"
        replacement = "                    match Ok::<(), Box<dyn std::any::Any + Send>>(()) {"
        native = original(CP22.ROOT / CP22.EXTENSION_WORKER)
        self.assertEqual(native.count(actual_join), 1)

        def disconnected(path: Path, maximum: int = CP22.MAX_POLICY_BYTES) -> str:
            source = original(path, maximum)
            if path == CP22.ROOT / CP22.EXTENSION_WORKER:
                return source.replace(actual_join, replacement, 1)
            if path == worker:
                return source + "\n// Inert old-owner proof: handle.join()\n"
            return source

        with patch.object(CP22, "bounded_text", side_effect=disconnected):
            with self.assertRaisesRegex(CP22.Cp22Error, "Quick Action lifecycle"):
                CP22.validate_worker_lifecycle()

    def test_worker_coalescing_and_route_retirement_tokens_remain_required(self) -> None:
        original = POLICY.bounded_text
        worker = ROOT / POLICY.PERSISTENCE_FILES[7]
        for token in ("SEARCH_COALESCE_INTERVAL", "forget_route"):
            with self.subTest(token=token):
                source = original(worker, POLICY.MAX_APPLICATION_SOURCE_BYTES, "CP2-CP3.3 application source")
                self.assertIn(token, source)

                def disconnected(path: Path, maximum: int, label: str) -> str:
                    text = original(path, maximum, label)
                    return text.replace(token, "removed worker contract") if path == worker else text

                with patch.object(POLICY, "bounded_text", side_effect=disconnected):
                    with self.assertRaisesRegex(POLICY.AliasSpecError, token):
                        POLICY.validate_model_evidence(ROOT)

    def test_runtime_activation_is_rejected(self) -> None:
        changed = deepcopy(CONTRACT)
        changed["status"] = "active"
        with self.assertRaisesRegex(POLICY.AliasSpecError, "remain planned"):
            POLICY.validate_contract(changed)

    def test_cp33_stage_cannot_regress_or_overclaim_later_phases(self) -> None:
        for stage in (
            "CP2.2-action-search-review-insert-copy",
            "CP3.0-pure-projection-compiler-activation-disabled",
            "CP3.1-persistent-explicit-opt-in-aliases",
            "CP3.3-context-aware-pack-automation",
        ):
            with self.subTest(stage=stage):
                changed = deepcopy(CONTRACT)
                changed["implemented_stage"] = stage
                with self.assertRaisesRegex(POLICY.AliasSpecError, "through reviewed CP3.3"):
                    POLICY.validate_contract(changed)

    def test_pure_model_source_boundary_cannot_expand(self) -> None:
        changed = deepcopy(CONTRACT)
        changed["model_files"].append("automexia-command-productivity/src/actions/runtime.rs")
        with self.assertRaisesRegex(POLICY.AliasSpecError, "pure model source"):
            POLICY.validate_contract(changed)

    def test_hostile_fixture_authority_cannot_move(self) -> None:
        changed = deepcopy(CONTRACT)
        changed["hostile_fixture"] = "tests/fixtures/unreviewed.json"
        with self.assertRaisesRegex(POLICY.AliasSpecError, "hostile fixture authority"):
            POLICY.validate_contract(changed)

    def test_cp33_application_source_boundary_cannot_expand(self) -> None:
        changed = deepcopy(CONTRACT)
        changed["activation_files"].append("shell-integration/aliases.sh")
        with self.assertRaisesRegex(POLICY.AliasSpecError, "application source"):
            POLICY.validate_contract(changed)

    def test_missing_shell_is_rejected(self) -> None:
        changed = deepcopy(CONTRACT)
        del changed["shells"]["fish"]
        with self.assertRaisesRegex(POLICY.AliasSpecError, "shell/platform"):
            POLICY.validate_contract(changed)

    def test_missing_provider_is_rejected(self) -> None:
        changed = deepcopy(CONTRACT)
        changed["providers"].remove("openshift")
        with self.assertRaisesRegex(POLICY.AliasSpecError, "provider catalog"):
            POLICY.validate_contract(changed)

    def test_precedence_change_is_rejected(self) -> None:
        changed = deepcopy(CONTRACT)
        changed["scopes"][0:2] = ["capsule", "session"]
        with self.assertRaisesRegex(POLICY.AliasSpecError, "scope precedence"):
            POLICY.validate_contract(changed)

    def test_resource_ceiling_increase_is_rejected(self) -> None:
        changed = deepcopy(CONTRACT)
        changed["limits"]["enabled_aliases"] += 1
        with self.assertRaisesRegex(POLICY.AliasSpecError, "resource ceilings"):
            POLICY.validate_contract(changed)

    def test_default_alias_activation_is_rejected(self) -> None:
        changed = deepcopy(CONTRACT)
        changed["defaults"]["builtin_aliases_enabled"] = True
        with self.assertRaisesRegex(POLICY.AliasSpecError, "safe defaults"):
            POLICY.validate_contract(changed)

    def test_destructive_alias_eligibility_is_rejected(self) -> None:
        changed = deepcopy(CONTRACT)
        changed["risk_alias_eligibility"]["Destructive"] = "eligible"
        with self.assertRaisesRegex(POLICY.AliasSpecError, "risk eligibility"):
            POLICY.validate_contract(changed)

    def test_capability_escalation_is_rejected(self) -> None:
        changed = deepcopy(CONTRACT)
        changed["capabilities"]["secret_read"] = True
        with self.assertRaisesRegex(POLICY.AliasSpecError, "capability boundary"):
            POLICY.validate_contract(changed)

    def test_unknown_contract_field_is_rejected(self) -> None:
        changed = deepcopy(CONTRACT)
        changed["unreviewed"] = True
        with self.assertRaisesRegex(POLICY.AliasSpecError, "contract keys"):
            POLICY.validate_contract(changed)

    def test_typed_action_field_removal_is_rejected(self) -> None:
        changed = deepcopy(CONTRACT)
        changed["required_action_fields"].remove("risk")
        with self.assertRaisesRegex(POLICY.AliasSpecError, "typed action fields"):
            POLICY.validate_contract(changed)

    def test_typed_document_field_removal_is_rejected(self) -> None:
        changed = deepcopy(CONTRACT)
        changed["required_document_fields"].remove("revision")
        with self.assertRaisesRegex(POLICY.AliasSpecError, "typed document fields"):
            POLICY.validate_contract(changed)

    def test_non_atomic_persistence_is_rejected(self) -> None:
        changed = deepcopy(CONTRACT)
        changed["persistence"]["publication"] = "best-effort"
        with self.assertRaisesRegex(POLICY.AliasSpecError, "persistence contract"):
            POLICY.validate_contract(changed)

    def test_missing_assurance_domain_is_rejected(self) -> None:
        changed = deepcopy(CONTRACT)
        changed["verification_domains"].remove("ui-and-accessibility")
        with self.assertRaisesRegex(POLICY.AliasSpecError, "verification matrix"):
            POLICY.validate_contract(changed)

    def test_shell_evaluation_escalation_is_rejected(self) -> None:
        changed = deepcopy(CONTRACT)
        changed["capabilities"]["shell_evaluation"] = True
        with self.assertRaisesRegex(POLICY.AliasSpecError, "capability boundary"):
            POLICY.validate_contract(changed)

    def test_unreviewed_model_enum_is_rejected(self) -> None:
        changed = deepcopy(CONTRACT)
        changed["model_enums"]["templates"].append("ShellText")
        with self.assertRaisesRegex(POLICY.AliasSpecError, "typed model enums"):
            POLICY.validate_contract(changed)

    def test_weakened_alias_grammar_is_rejected(self) -> None:
        changed = deepcopy(CONTRACT)
        changed["alias_policy"]["portable_pattern"] = ".*"
        with self.assertRaisesRegex(POLICY.AliasSpecError, "portable alias policy"):
            POLICY.validate_contract(changed)

    def test_missing_shell_projection_mode_is_rejected(self) -> None:
        changed = deepcopy(CONTRACT)
        del changed["projection_modes"]["cmd"]
        with self.assertRaisesRegex(POLICY.AliasSpecError, "shell projection modes"):
            POLICY.validate_contract(changed)

    def test_missing_health_state_is_rejected(self) -> None:
        changed = deepcopy(CONTRACT)
        changed["health_states"].remove("Tampered artifact")
        with self.assertRaisesRegex(POLICY.AliasSpecError, "health-state model"):
            POLICY.validate_contract(changed)

    def test_performance_regression_is_rejected(self) -> None:
        changed = deepcopy(CONTRACT)
        changed["performance_targets"]["warm_load_p95_ms"] += 1
        with self.assertRaisesRegex(POLICY.AliasSpecError, "performance ratchets"):
            POLICY.validate_contract(changed)

    def test_missing_accessibility_invariant_is_rejected(self) -> None:
        changed = deepcopy(CONTRACT)
        changed["ux_invariants"].remove("responsive-at-400-percent")
        with self.assertRaisesRegex(POLICY.AliasSpecError, "UX/accessibility"):
            POLICY.validate_contract(changed)

    def test_duplicate_json_key_is_rejected(self) -> None:
        with self.assertRaisesRegex(POLICY.AliasSpecError, "duplicate JSON key"):
            POLICY.load_contract('{"schema": 1, "schema": 2}')

    def test_nonstandard_json_constant_is_rejected(self) -> None:
        with self.assertRaisesRegex(POLICY.AliasSpecError, "non-standard JSON"):
            POLICY.load_contract('{"schema": NaN}')

    def test_document_performance_drift_is_rejected(self) -> None:
        text = (ROOT / "docs/DEVOPS-ALIASES.md").read_text(encoding="utf-8")
        changed = text.replace(
            "<= 16 ms p95; deterministic and allocation-bounded",
            "<= 32 ms p95; deterministic and allocation-bounded",
        )
        with self.assertRaisesRegex(POLICY.AliasSpecError, "controls missing"):
            POLICY.validate_spec_text(changed)

    def test_missing_security_section_is_rejected(self) -> None:
        text = (ROOT / "docs/DEVOPS-ALIASES.md").read_text(encoding="utf-8")
        changed = text.replace("## Security and privacy", "## Safety")
        with self.assertRaisesRegex(POLICY.AliasSpecError, "headings missing"):
            POLICY.validate_spec_text(changed)

    def test_false_shipped_claim_is_rejected(self) -> None:
        text = (ROOT / "docs/DEVOPS-ALIASES.md").read_text(encoding="utf-8")
        changed = text.replace(
            "Status: CP2.0-CP3.3",
            "Status: shipped CP2.0-CP3.3",
            1,
        )
        with self.assertRaisesRegex(POLICY.AliasSpecError, "must not overclaim"):
            POLICY.validate_spec_text(changed)

    def test_missing_cross_link_is_rejected(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for relative in POLICY.WIRING:
                destination = root / relative
                destination.parent.mkdir(parents=True, exist_ok=True)
                content = (ROOT / relative).read_text(encoding="utf-8")
                if relative == "docs/ROADMAP.md":
                    content = content.replace("DEVOPS-ALIASES.md", "missing.md")
                destination.write_bytes(content.encode("utf-8"))
            with self.assertRaisesRegex(POLICY.AliasSpecError, "ROADMAP.md"):
                POLICY.validate_wiring(root)

    def test_missing_ci_owner_is_rejected(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for relative in POLICY.WIRING:
                destination = root / relative
                destination.parent.mkdir(parents=True, exist_ok=True)
                content = (ROOT / relative).read_text(encoding="utf-8")
                if relative == ".github/workflows/ci.yml":
                    content = content.replace(
                        "python3 -m unittest discover -s tools/ci -p 'test_*.py'",
                        "python3 -m unittest discover -s tools/ci -p 'test_none.py'",
                    )
                destination.write_bytes(content.encode("utf-8"))
            with self.assertRaisesRegex(POLICY.AliasSpecError, "ci.yml"):
                POLICY.validate_wiring(root)

    def test_policy_reader_rejects_symbolic_links(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "contract.json"
            path.write_text("{}\n", encoding="utf-8")
            with patch.object(Path, "is_symlink", return_value=True):
                with self.assertRaisesRegex(POLICY.AliasSpecError, "symbolic link"):
                    POLICY.bounded_text(path, 64, "test contract")

    def test_policy_reader_rejects_oversized_files(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "contract.json"
            path.write_bytes(b"x" * 65)
            with self.assertRaisesRegex(POLICY.AliasSpecError, "exceeds"):
                POLICY.bounded_text(path, 64, "test contract")


if __name__ == "__main__":
    unittest.main()
