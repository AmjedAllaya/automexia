"""Exact-pinned Cargo crates must stay out of Dependabot's grouped updates."""
from pathlib import Path
import tempfile
import unittest

import yaml

import check_dependabot_pins as pins


class DependabotPinTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)

    def write(self, relative: str, text: str) -> None:
        path = self.root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")

    def repository(self, manifests: dict[str, str], ignore: list) -> None:
        for name, text in manifests.items():
            self.write(name, text)
        self.write(".github/dependabot.yml", yaml.safe_dump({
            "version": 2,
            "updates": [{"package-ecosystem": "cargo", "directories": ["/"], "ignore": ignore},
                        {"package-ecosystem": "github-actions", "directory": "/"}],
        }))

    def test_pins_in_every_manifest_shape_are_found(self):
        self.write("Cargo.toml", '''[workspace.dependencies]
zip = { version = "=9.0.5", default-features = false }
flate2 = "=1.1.9"
loose = "1.2.3"
caret = "^1.0"
inherited = { workspace = true }
[dependencies.table_form]
version = "=0.3.1"
''')
        self.write("crates/a/Cargo.toml", '''[dependencies]
renamed = { package = "real_name", version = "= 2.0.0" }
[target.'cfg(windows)'.dependencies]
windows-sys = "=0.61.2"
[dev-dependencies]
dev_pin = "=1.0.0"
''')
        self.write("target/debug/Cargo.toml", '[dependencies]\nbuild_output = "=1.0.0"\n')
        found = pins.exact_pins(self.root)
        self.assertEqual(sorted(found), ["dev-pin", "flate2", "real-name", "table-form", "windows-sys", "zip"])
        self.assertEqual(found["real-name"], ["crates/a/Cargo.toml"])

    def test_every_pin_must_be_ignored_and_every_ignore_must_still_be_a_pin(self):
        manifest = {"Cargo.toml": '[dependencies]\nzip = "=9.0.5"\nsha2 = "0.11"\n'}
        self.repository(manifest, [{"dependency-name": "zip"}])
        self.assertEqual(pins.validate(self.root), {"pinned": 1})
        # Spelling differences Cargo ignores must not count as a different crate.
        self.repository({"Cargo.toml": '[dependencies]\nserde_saphyr = "=1.3.0"\n'}, [{"dependency-name": "serde-saphyr"}])
        self.assertEqual(pins.validate(self.root), {"pinned": 1})
        self.repository(manifest, [])
        with self.assertRaisesRegex(ValueError, r"missing from the Cargo ignore list.*zip \(Cargo.toml\)"):
            pins.validate(self.root)
        self.repository(manifest, [{"dependency-name": "zip"}, {"dependency-name": "sha2"}])
        with self.assertRaisesRegex(ValueError, r"no longer exactly pinned: sha2"):
            pins.validate(self.root)

    def test_a_limited_or_malformed_ignore_does_not_protect_a_pin(self):
        manifest = {"Cargo.toml": '[dependencies]\nzip = "=9.0.5"\n'}
        for ignore in ([{"dependency-name": "zip", "versions": ["9.x"]}],
                       [{"dependency-name": "zip", "update-types": ["version-update:semver-major"]}],
                       [{"dependency-name": "zi*"}], [{"dependency-name": ["zip"]}], ["zip"], [None]):
            with self.subTest(ignore=ignore):
                self.repository(manifest, ignore)
                with self.assertRaises(ValueError):
                    pins.validate(self.root)

    def test_only_cargo_entries_count(self):
        self.write("Cargo.toml", '[dependencies]\nzip = "=9.0.5"\n')
        self.write(".github/dependabot.yml", yaml.safe_dump({
            "version": 2,
            "updates": [{"package-ecosystem": "github-actions", "directory": "/", "ignore": [{"dependency-name": "zip"}]}],
        }))
        with self.assertRaises(ValueError):
            pins.validate(self.root)

    def test_unreadable_inputs_fail_closed(self):
        self.repository({"Cargo.toml": "[dependencies\n"}, [])
        with self.assertRaises(Exception):
            pins.validate(self.root)

    def test_this_repository_keeps_its_pins_out_of_grouped_updates(self):
        counts = pins.validate()
        self.assertGreaterEqual(counts["pinned"], 1)
        config = yaml.safe_load((pins.ROOT / ".github/dependabot.yml").read_text(encoding="utf-8"))
        cargo = next(entry for entry in config["updates"] if entry["package-ecosystem"] == "cargo")
        # Majors get their own pull requests; minor and patch releases share one.
        self.assertEqual(cargo["groups"]["cargo"]["update-types"], ["minor", "patch"])
        self.assertNotIn("update-types", cargo["groups"]["cargo-security"])


if __name__ == "__main__":
    unittest.main()
