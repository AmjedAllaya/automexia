#!/usr/bin/env python3
"""Tests for the workspace architecture rules checker."""

from __future__ import annotations

import contextlib
import io
import tempfile
import textwrap
import unittest
from pathlib import Path

import check_architecture as architecture

RULES = """
schema = 1

[areas.low]
summary = "Leaf crates."
may_depend_on = []
members = ["leaf"]

[areas.mid]
summary = "Middle crates."
may_depend_on = ["low"]
members = ["middle"]

[areas.top]
summary = "Entry points."
may_depend_on = ["low", "mid"]
members = ["entry"]
"""

MANIFESTS = {
    "leaf": "",
    "middle": 'leaf = { path = "../leaf" }',
    "entry": 'middle = { path = "../middle" }\nleaf = { path = "../leaf" }',
}


def write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(textwrap.dedent(text).lstrip(), encoding="utf-8")


def make_workspace(
    root: Path,
    rules: str = RULES,
    manifests: dict[str, str] | None = None,
    workspace_dependencies: str = "",
    extra_sections: dict[str, str] | None = None,
) -> None:
    manifests = MANIFESTS if manifests is None else manifests
    members = ", ".join(f'"{name}"' for name in manifests)
    write(
        root / "Cargo.toml",
        f"[workspace]\nmembers = [{members}]\n\n[workspace.dependencies]\n{workspace_dependencies}\n",
    )
    for name, dependencies in manifests.items():
        extra = (extra_sections or {}).get(name, "")
        write(
            root / name / "Cargo.toml",
            f'[package]\nname = "{name}"\nversion = "0.1.0"\n\n[dependencies]\n{dependencies}\n{extra}\n',
        )
    write(root / architecture.RULES_RELATIVE, rules)


class GraphTests(unittest.TestCase):
    def check(self, **kwargs) -> list[str]:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            make_workspace(root, **kwargs)
            rules = architecture.load_rules(root)
            packages, workspace_dependencies = architecture.workspace_packages(root)
            edges = architecture.internal_edges(packages, workspace_dependencies)
            return architecture.check_graph(rules, packages, edges)

    def test_allowed_edges_pass(self) -> None:
        self.assertEqual(self.check(), [])

    def test_a_denied_edge_names_both_crates_and_areas(self) -> None:
        manifests = dict(MANIFESTS, leaf='entry = { path = "../entry" }')
        failures = self.check(manifests=manifests)
        joined = "\n".join(failures)
        self.assertIn("leaf (low) has a normal dependency on entry (top)", joined)

    def test_dev_and_target_specific_edges_are_checked(self) -> None:
        sections = {
            "leaf": '[dev-dependencies]\nmiddle = { path = "../middle" }',
            "middle": "[target.'cfg(windows)'.dependencies]\nentry = { path = \"../entry\" }",
        }
        failures = "\n".join(self.check(extra_sections=sections))
        self.assertIn("leaf (low) has a dev dependency on middle (mid)", failures)
        self.assertIn("middle (mid) has a normal dependency on entry (top)", failures)

    def test_a_workspace_inherited_renamed_dependency_is_resolved(self) -> None:
        manifests = dict(MANIFESTS, leaf="alias = { workspace = true }")
        failures = self.check(
            manifests=manifests,
            workspace_dependencies='alias = { package = "entry", path = "entry" }',
        )
        self.assertTrue(any("leaf (low) has a normal dependency on entry (top)" in f for f in failures))

    def test_an_exception_allows_one_edge_and_goes_stale_when_unused(self) -> None:
        manifests = dict(MANIFESTS, leaf='middle = { path = "../middle" }', middle="", entry="")
        excepted = RULES + (
            '\n[[exceptions]]\nfrom = "leaf"\nto = "middle"\nuntil = "P9"\nreason = "temporary"\n'
        )
        self.assertEqual(self.check(rules=excepted, manifests=manifests), [])
        stale = self.check(rules=excepted, manifests=dict(MANIFESTS, leaf="", middle=""))
        self.assertEqual(len(stale), 1)
        self.assertIn("exception leaf -> middle (until P9) no longer matches", stale[0])

    def test_an_exception_for_an_allowed_edge_is_stale(self) -> None:
        excepted = RULES + (
            '\n[[exceptions]]\nfrom = "entry"\nto = "leaf"\nuntil = "P9"\nreason = "not needed"\n'
        )
        self.assertIn("no longer matches", "\n".join(self.check(rules=excepted)))

    def test_a_crate_without_an_area_fails(self) -> None:
        manifests = dict(MANIFESTS, extra="")
        failures = "\n".join(self.check(manifests=manifests))
        self.assertIn("workspace member extra has no area", failures)

    def test_an_area_member_that_does_not_exist_fails(self) -> None:
        rules = RULES.replace('members = ["leaf"]', 'members = ["leaf", "ghost"]')
        self.assertIn("lists ghost, which is not a workspace member", "\n".join(self.check(rules=rules)))

    def test_a_crate_in_two_areas_is_rejected(self) -> None:
        rules = RULES.replace('members = ["middle"]', 'members = ["middle", "leaf"]')
        with self.assertRaisesRegex(ValueError, "leaf is in both area"):
            self.check(rules=rules)

    def test_a_cycle_is_reported(self) -> None:
        rules = RULES.replace('may_depend_on = []\nmembers = ["leaf"]', 'may_depend_on = ["mid"]\nmembers = ["leaf"]')
        manifests = dict(MANIFESTS, leaf='middle = { path = "../middle" }', middle='leaf = { path = "../leaf" }')
        self.assertIn("dependency cycle: leaf -> middle -> leaf", "\n".join(self.check(rules=rules, manifests=manifests)))

    def test_a_dev_only_loop_is_not_a_cycle(self) -> None:
        rules = RULES.replace('may_depend_on = []\nmembers = ["leaf"]', 'may_depend_on = ["mid"]\nmembers = ["leaf"]')
        sections = {"leaf": '[dev-dependencies]\nmiddle = { path = "../middle" }'}
        self.assertEqual(self.check(rules=rules, extra_sections=sections), [])


class RulesFileTests(unittest.TestCase):
    def load(self, text: str) -> dict:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            make_workspace(root, rules=text)
            return architecture.load_rules(root)

    def test_an_unknown_allowed_area_is_rejected(self) -> None:
        with self.assertRaisesRegex(ValueError, "allows unknown area nowhere"):
            self.load(RULES.replace('may_depend_on = ["low"]', 'may_depend_on = ["nowhere"]'))

    def test_an_exception_needs_a_removal_step_and_a_reason(self) -> None:
        text = RULES + '\n[[exceptions]]\nfrom = "leaf"\nto = "middle"\nreason = "r"\n'
        with self.assertRaisesRegex(ValueError, "no until"):
            self.load(text)

    def test_the_schema_is_checked(self) -> None:
        with self.assertRaisesRegex(ValueError, "schema must be 1"):
            self.load(RULES.replace("schema = 1", "schema = 2"))


class ProductReferenceTests(unittest.TestCase):
    def count(self, files: dict[str, str]) -> int:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            make_workspace(root)
            for name, text in files.items():
                write(root / name, text)
            packages, _ = architecture.workspace_packages(root)
            return architecture.product_references(root, packages, ["leaf"])["leaf"]

    def test_code_and_strings_count_but_comments_do_not(self) -> None:
        source = '''
            // Automexia in a line comment
            /* automexia in a /* nested */ block comment */
            /// Automexia in a doc comment
            fn name() -> &'static str { "https://example.test/Automexia" }
            use automexia_keybindings::Key;
            const RAW: &str = r#"AUTOMEXIA // not a comment"#;
        '''
        self.assertEqual(self.count({"leaf/src/lib.rs": source}), 3)

    def test_a_character_literal_does_not_hide_following_code(self) -> None:
        self.assertEqual(self.count({"leaf/src/lib.rs": "fn a<'a>(c: char) -> bool { c == '\"' } fn automexia() {}"}), 1)

    def test_test_files_are_not_counted(self) -> None:
        files = {
            "leaf/src/lib.rs": "fn automexia() {}",
            "leaf/src/lib_tests.rs": "fn automexia() {}",
            "leaf/tests/api.rs": "fn automexia() {}",
            "leaf/benches/speed.rs": "fn automexia() {}",
        }
        self.assertEqual(self.count(files), 1)

    def test_more_mentions_than_recorded_fail_and_fewer_notice(self) -> None:
        rules = {"engine_product_references": {"leaf": 2}}
        failures, notices = architecture.check_references(rules, {"leaf": 3})
        self.assertEqual((len(failures), notices), (1, []))
        failures, notices = architecture.check_references(rules, {"leaf": 1})
        self.assertEqual((failures, len(notices)), ([], 1))
        failures, _ = architecture.check_references({}, {"leaf": 1})
        self.assertEqual(len(failures), 1)

    def test_a_recorded_crate_that_is_not_an_engine_crate_fails(self) -> None:
        failures, _ = architecture.check_references({"engine_product_references": {"ghost": 1}}, {})
        self.assertIn("ghost, which is not an engine crate", failures[0])


class DuplicateCrateTests(unittest.TestCase):
    def lockfile(self, *packages: tuple[str, str]) -> Path:
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        root = Path(temporary.name)
        write(root / "Cargo.lock", "".join(
            f'[[package]]\nname = "{name}"\nversion = "{version}"\n' for name, version in packages
        ))
        return root

    def test_only_a_name_with_two_versions_is_counted(self) -> None:
        root = self.lockfile(("one", "1.0.0"), ("two", "1.0.0"), ("two", "2.0.0"))
        self.assertEqual(architecture.duplicated_crates(root), ["two"])
        self.assertEqual(architecture.duplicated_crates(root / "absent"), [])

    def test_more_duplicates_than_recorded_fail_and_fewer_notice(self) -> None:
        rules = {"lockfile": {"duplicated_crates": 1}}
        self.assertEqual(architecture.check_duplicates(rules, ["a"]), ([], []))
        failures, notices = architecture.check_duplicates(rules, ["a", "b"])
        self.assertIn("2 crates in more than one version, over the 1", failures[0])
        self.assertEqual(notices, [])
        failures, notices = architecture.check_duplicates(rules, [])
        self.assertEqual(failures, [])
        self.assertIn("below the recorded 1", notices[0])


class RepositoryTests(unittest.TestCase):
    def test_the_repository_follows_its_rules(self) -> None:
        with contextlib.redirect_stderr(io.StringIO()):
            self.assertGreater(architecture.validate(architecture.ROOT), 0)

    def test_a_seeded_violation_in_the_repository_graph_fails(self) -> None:
        rules = architecture.load_rules(architecture.ROOT)
        packages, workspace_dependencies = architecture.workspace_packages(architecture.ROOT)
        edges = architecture.internal_edges(packages, workspace_dependencies)
        edges.add(("rio-fonts", "automexia-ui-model", "normal"))
        failures = architecture.check_graph(rules, packages, edges)
        self.assertTrue(any("rio-fonts (engine) has a normal dependency on automexia-ui-model (domain)" in f for f in failures))

    def test_the_command_line_reports_failure_with_a_nonzero_status(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            make_workspace(root, manifests=dict(MANIFESTS, leaf='entry = { path = "../entry" }'))
            with contextlib.redirect_stderr(io.StringIO()) as errors:
                status = architecture.main(["--root", str(root)])
            self.assertEqual(status, 1)
            self.assertIn("FAIL: architecture rules failed", errors.getvalue())


if __name__ == "__main__":
    unittest.main()
