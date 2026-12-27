#!/usr/bin/env python3
"""Keep Cargo Audit warning exceptions aligned with the reviewed Deny policy."""

from __future__ import annotations

import hashlib
import re
import tomllib
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[2]
RIO_VT_BACKPORT = "RUSTSEC-2026-0430"
ZBUS_BACKPORT = "RUSTSEC-2026-0724"
# The reviewed local zbus sources; review any change against third-party/zbus/UPSTREAM.md.
ZBUS_SOURCE_DIGEST = "c778b0e024b381b9889e4710795194c39f6db46e6dedc90cd9ad3aeb1e15b3e4"
REGISTRY_EXCEPTIONS = {
    "RUSTSEC-2024-0436",
    "RUSTSEC-2025-0141",
    "RUSTSEC-2026-0192",
    "RUSTSEC-2026-0249",
    "RUSTSEC-2026-0370",
    "RUSTSEC-2026-0371",
    "RUSTSEC-2026-0372",
}


def advisory_ids(path: Path) -> set[str]:
    return set(re.findall(r"RUSTSEC-[0-9]{4}-[0-9]{4}", path.read_text(encoding="utf-8")))


def source_digest(directory: Path) -> str:
    """Digest every file name and text, independent of the checkout's line endings."""
    digest = hashlib.sha256()
    files = sorted(
        (path for path in directory.rglob("*") if not path.is_dir()),
        key=lambda path: path.relative_to(directory).as_posix(),
    )
    for path in files:
        text = path.read_text(encoding="utf-8")
        name = path.relative_to(directory).as_posix()
        digest.update(f"{name}\0{len(text)}\0{text}".encode())
    return digest.hexdigest()


class RustsecExceptionTests(unittest.TestCase):
    def test_audit_and_deny_exceptions_are_exactly_the_reviewed_set(self) -> None:
        self.assertEqual(
            advisory_ids(ROOT / ".cargo/audit.toml"),
            REGISTRY_EXCEPTIONS | {RIO_VT_BACKPORT, ZBUS_BACKPORT},
        )
        self.assertEqual(advisory_ids(ROOT / "deny.toml"), REGISTRY_EXCEPTIONS)

    def test_every_exception_has_a_documented_upstream_remediation_path(self) -> None:
        source = (ROOT / ".cargo/audit.toml").read_text(encoding="utf-8")
        for advisory in REGISTRY_EXCEPTIONS:
            with self.subTest(advisory=advisory):
                position = source.index(advisory)
                preceding = source[max(0, position - 260):position]
                self.assertIn("replacement", preceding)

    def test_rio_vt_backport_exception_covers_only_the_local_fork(self) -> None:
        for lockfile in ("Cargo.lock", "fuzz/Cargo.lock"):
            with self.subTest(lockfile=lockfile):
                with (ROOT / lockfile).open("rb") as source:
                    packages = tomllib.load(source)["package"]
                rio_vt = [package for package in packages if package["name"] == "rio-vt"]
                self.assertEqual(
                    [(package["version"], package.get("source")) for package in rio_vt],
                    [("0.4.0", None)],
                )

    def test_zbus_backport_exception_covers_only_the_reviewed_local_copy(self) -> None:
        for manifest, directory in (
            ("Cargo.toml", "third-party/zbus"),
            ("fuzz/Cargo.toml", "../third-party/zbus"),
        ):
            with self.subTest(manifest=manifest):
                with (ROOT / manifest).open("rb") as source:
                    patches = tomllib.load(source)["patch"]["crates-io"]
                self.assertEqual(patches.get("zbus"), {"path": directory})
        for lockfile in ("Cargo.lock", "fuzz/Cargo.lock"):
            with self.subTest(lockfile=lockfile):
                with (ROOT / lockfile).open("rb") as source:
                    packages = tomllib.load(source)["package"]
                zbus = [package for package in packages if package["name"] == "zbus"]
                self.assertEqual(
                    [(package["version"], package.get("source")) for package in zbus],
                    [("5.18.0", None)],
                )
        self.assertEqual(source_digest(ROOT / "third-party/zbus"), ZBUS_SOURCE_DIGEST)

    def test_advisory_database_uses_the_runner_owned_path_neutral_cargo_home(self) -> None:
        source = (ROOT / ".cargo/audit.toml").read_text(encoding="utf-8")
        self.assertNotIn("path =", source)
        runner = (ROOT / "tools/ci/github_free_assurance.py").read_text(
            encoding="utf-8"
        )
        self.assertIn('environment["CARGO_HOME"] = str(runtime / "cargo-home")', runner)
        self.assertIn("dev_cache.runtime_root(root=ROOT)", runner)
        self.assertIn('url = "https://github.com/RustSec/advisory-db.git"', source)
        self.assertIn("fetch = true", source)
        self.assertIn("stale = false", source)

    def test_cargo_vet_baseline_is_source_controlled_and_path_free(self) -> None:
        config = (ROOT / "supply-chain/config.toml").read_text(encoding="utf-8")
        guide = (ROOT / "supply-chain/README.md").read_text(encoding="utf-8")
        self.assertIn('[cargo-vet]\nversion = "0.10"', config)
        self.assertIn("[policy.sugarloaf]", config)
        self.assertIn("[[exemptions.", config)
        self.assertNotRegex(config, r"(?i)([a-z]:\\|/home/|/users/)")
        self.assertIn("ratchet", guide)
        self.assertRegex(guide, r"does\s+not\s+certify")


if __name__ == "__main__":
    unittest.main(verbosity=2)
