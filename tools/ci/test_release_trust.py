#!/usr/bin/env python3
"""Mutation and resource-contract tests for final release trust validation."""

from __future__ import annotations

import copy
import importlib.util
import json
from pathlib import Path
import tempfile
import unittest
from unittest import mock


MODULE_PATH = Path(__file__).with_name("release_trust.py")
SPEC = importlib.util.spec_from_file_location("automexia_release_trust", MODULE_PATH)
if SPEC is None or SPEC.loader is None:
    raise RuntimeError("could not load tools/ci/release_trust.py")
TRUST = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(TRUST)


PUBLISHER = "CN=Automexia Test"

VALID_NAMES = (
    "automexia-terminal-0.4.0-x86_64-pc-windows-msvc.msi",
    "automexia-terminal-0.4.0-aarch64-pc-windows-msvc.msi",
    "automexia-terminal-0.4.0-x86_64-pc-windows-msvc.zip",
    "automexia-terminal-0.4.0-aarch64-pc-windows-msvc.zip",
    "automexia-terminal-0.4.0-universal.dmg",
    "automexia-terminal_0.4.0-1_amd64.deb",
    "automexia-terminal_0.4.0-1_arm64.deb",
    "automexia-terminal-0.4.0-1.x86_64.rpm",
    "automexia-terminal-0.4.0-1.aarch64.rpm",
    "automexia-terminal-0.4.0-x86_64-unknown-linux-gnu.tar.gz",
    "automexia-terminal-0.4.0-aarch64-unknown-linux-gnu.tar.gz",
)


class ReleaseTrustTests(unittest.TestCase):
    def setUp(self) -> None:
        # Use small, distinct artifact bytes: inventory digests can then prove
        # package identity without expensive release-sized fixture archives.
        self.temporary = tempfile.TemporaryDirectory()
        self.root = Path(self.temporary.name)
        self.packages = self.root / "packages"
        self.packages.mkdir()
        for index, name in enumerate(VALID_NAMES, start=1):
            (self.packages / name).write_bytes(bytes([index]) * 32)
        self.policy = TRUST.load_policy()

    def tearDown(self) -> None:
        self.temporary.cleanup()

    def write_checksums(self, final: Path) -> None:
        lines = [
            f"{TRUST.digest(path, 7)}  {path.name}"
            for path in sorted(final.iterdir(), key=lambda value: value.name.casefold())
            if path.name != "SHA256SUMS"
        ]
        (final / "SHA256SUMS").write_text("\n".join(lines) + "\n", encoding="utf-8")

    def prepare_final(self, name: str = "final") -> Path:
        # Assemble the same final-directory boundary consumed by publication;
        # validation must not rely on intermediate build directories.
        final = self.root / name
        final.mkdir()
        for source in self.packages.iterdir():
            (final / source.name).write_bytes(source.read_bytes())
        TRUST.inventory(
            self.packages,
            "0.4.0",
            final / "release-manifest.json",
            final / "release-trust-benchmark.json",
            self.policy,
        )
        # Both SBOM formats describe the same minimum viable component graph so
        # semantic validation, rather than file presence, is the oracle.
        components = [
            ("automexia-terminal", "0.4.0"),
            *[(f"dependency-{index}", f"1.0.{index}") for index in range(1, 10)],
        ]
        (final / "automexia-terminal.spdx.json").write_text(
            json.dumps(
                {
                    "spdxVersion": "SPDX-2.3",
                    "SPDXID": "SPDXRef-DOCUMENT",
                    "dataLicense": "CC0-1.0",
                    "name": "Automexia Terminal",
                    "documentNamespace": "https://example.invalid/automexia/sbom/fixture",
                    "creationInfo": {
                        "created": "2026-08-16T10:00:00Z",
                        "creators": ["Tool: Automexia fixture"],
                    },
                    "packages": [
                        {
                            "name": name,
                            "versionInfo": component_version,
                            "SPDXID": f"SPDXRef-Package-{index}",
                            "externalRefs": [
                                {
                                    "referenceCategory": "PACKAGE-MANAGER",
                                    "referenceType": "purl",
                                    "referenceLocator": f"pkg:cargo/{name}@{component_version}",
                                }
                            ],
                        }
                        for index, (name, component_version) in enumerate(components)
                    ],
                }
            ),
            encoding="utf-8",
        )
        (final / "automexia-terminal.cdx.json").write_text(
            json.dumps(
                {
                    "bomFormat": "CycloneDX",
                    "specVersion": "1.6",
                    "serialNumber": "urn:uuid:12345678-1234-1234-1234-123456789abc",
                    "version": 1,
                    "metadata": {"timestamp": "2026-08-16T10:00:00Z"},
                    "components": [
                        {
                            "type": "library",
                            "name": name,
                            "version": component_version,
                            "purl": f"pkg:cargo/{name}@{component_version}",
                        }
                        for name, component_version in components
                    ],
                }
            ),
            encoding="utf-8",
        )
        windows_packages = sorted(
            (
                path
                for path in self.packages.iterdir()
                if path.suffix.casefold() in {".msi", ".zip"}
            ),
            key=lambda path: path.name.casefold(),
        )
        windows_bytes = sum(path.stat().st_size for path in windows_packages)
        windows_artifacts = [
            {
                "name": path.name,
                "size": path.stat().st_size,
                "sha256": TRUST.digest(path, self.policy["chunk_bytes"]),
            }
            for path in windows_packages
        ]
        (final / "release-trust-windows.json").write_text(
            json.dumps(
                {
                    "schema": 5,
                    "version": "0.4.0",
                    "scanner": "Microsoft Defender Antivirus",
                    "scanner_version": "1.1.1",
                    "security_intelligence_version": "1.2.3",
                    "security_intelligence_updated_utc": "2026-08-16T10:00:00Z",
                    "artifact_count": 4,
                    "artifact_bytes": windows_bytes,
                    "artifacts": windows_artifacts,
                    "signature_count": 10,
                    "embedded_script_signature_count": 16,
                    "vendor_signature_count": 20,
                    "vendor_package": TRUST.vendor_package_identity(),
                    "vendor_editor_package": TRUST.editor_package_identity(),
                    "publisher": PUBLISHER,
                    "scan_milliseconds": 10,
                    "scan_timeout_seconds": 900,
                    "result": "pass",
                }
            ),
            encoding="utf-8",
        )
        TRUST.add_vendor_sbom(final, self.policy)
        self.write_checksums(final)
        return final

    def test_current_policy_and_complete_matrix_pass(self) -> None:
        artifacts = TRUST.package_files(self.packages, "0.4.0", self.policy)
        self.assertEqual(len(artifacts), 11)

    def test_raw_executable_is_rejected(self) -> None:
        (self.packages / "automexia.exe").write_bytes(b"unsigned")
        with self.assertRaisesRegex(TRUST.ReleaseTrustError, "forbidden raw"):
            TRUST.package_files(self.packages, "0.4.0", self.policy)

    def test_unknown_sidecar_is_rejected(self) -> None:
        (self.packages / "notes.txt").write_text("not allowlisted", encoding="utf-8")
        with self.assertRaisesRegex(TRUST.ReleaseTrustError, "unallowlisted"):
            TRUST.package_files(self.packages, "0.4.0", self.policy)

    def test_missing_architecture_is_rejected(self) -> None:
        (self.packages / VALID_NAMES[1]).unlink()
        replacement = self.packages / "automexia-terminal-0.4.0-second-x64.msi"
        replacement.write_bytes(b"replacement")
        with self.assertRaisesRegex(TRUST.ReleaseTrustError, "architecture token"):
            TRUST.package_files(self.packages, "0.4.0", self.policy)

    def test_one_filename_cannot_satisfy_two_architectures(self) -> None:
        (self.packages / VALID_NAMES[1]).unlink()
        replacement = self.packages / (
            "automexia-terminal-0.4.0-x86_64-pc-windows-msvc-"
            "aarch64-pc-windows-msvc.msi"
        )
        replacement.write_bytes(b"replacement")
        with self.assertRaisesRegex(TRUST.ReleaseTrustError, "exactly one architecture"):
            TRUST.package_files(self.packages, "0.4.0", self.policy)

    def test_oversized_artifact_is_rejected_without_reading_it(self) -> None:
        policy = copy.deepcopy(self.policy)
        policy["artifacts"][0]["max_bytes"] = 8
        with self.assertRaisesRegex(TRUST.ReleaseTrustError, "outside"):
            TRUST.package_files(self.packages, "0.4.0", policy)

    def test_empty_artifact_is_rejected(self) -> None:
        (self.packages / VALID_NAMES[0]).write_bytes(b"")
        with self.assertRaisesRegex(TRUST.ReleaseTrustError, "outside"):
            TRUST.package_files(self.packages, "0.4.0", self.policy)

    def test_inventory_is_sorted_streamed_and_atomic(self) -> None:
        manifest = self.root / "metadata" / "release-manifest.json"
        benchmark = self.root / "metadata" / "benchmark.json"
        result = TRUST.inventory(
            self.packages, "0.4.0", manifest, benchmark, self.policy
        )
        parsed = json.loads(manifest.read_text(encoding="utf-8"))
        names = [entry["name"] for entry in parsed["artifacts"]]
        self.assertEqual(names, sorted(names, key=str.casefold))
        self.assertTrue(all(len(entry["sha256"]) == 64 for entry in parsed["artifacts"]))
        self.assertEqual(result["artifact_count"], 11)
        self.assertGreater(result["throughput_mib_per_second"], 0)
        self.assertFalse(list(manifest.parent.glob("*.tmp")))

    def test_final_assets_require_exact_metadata_and_checksums(self) -> None:
        final = self.prepare_final("final-evidence")
        TRUST.verify_final(final, "0.4.0", self.policy, PUBLISHER)

    def test_windows_release_requires_pinned_vendor_sbom(self) -> None:
        final = self.prepare_final("missing-vendor")
        for name, key in (("automexia-terminal.spdx.json", "packages"),
                          ("automexia-terminal.cdx.json", "components")):
            path = final / name
            document = json.loads(path.read_text(encoding="utf-8"))
            document[key] = [item for item in document[key]
                             if item["name"] != "Microsoft.Windows.Console.ConPTY"]
            path.write_text(json.dumps(document), encoding="utf-8")
        self.write_checksums(final)
        with self.assertRaisesRegex(TRUST.ReleaseTrustError, "ConPTY"):
            TRUST.verify_final(final, "0.4.0", self.policy, PUBLISHER)

    def test_invalid_vendor_recipe_is_a_typed_release_failure(self) -> None:
        with mock.patch.object(TRUST.CONPTY, "load_recipe",
                               side_effect=TRUST.CONPTY.RuntimeError("fixture failure")):
            with self.assertRaisesRegex(TRUST.ReleaseTrustError, "vendor recipe"):
                TRUST.vendor_package_identity()

    def test_windows_evidence_is_bound_to_final_packages_and_release_identity(self) -> None:
        mutations = (
            ("schema", 1, "exact passing trust evidence"),
            ("schema", 2, "exact passing trust evidence"),
            ("schema", 3, "exact passing trust evidence"),
            ("schema", 4, "exact passing trust evidence"),
            ("vendor_signature_count", 5, "exact passing trust evidence"),
            ("vendor_signature_count", 7, "exact passing trust evidence"),
            ("vendor_signature_count", 19, "exact passing trust evidence"),
            ("vendor_signature_count", 21, "exact passing trust evidence"),
            ("vendor_package", {}, "exact passing trust evidence"),
            ("vendor_editor_package", {}, "exact passing trust evidence"),
            ("signature_count", 4, "exact passing trust evidence"),
            ("signature_count", 7, "exact passing trust evidence"),
            ("signature_count", 8, "exact passing trust evidence"),
            ("signature_count", 9, "exact passing trust evidence"),
            ("signature_count", 11, "exact passing trust evidence"),
            ("artifact_bytes", 1, "exact passing trust evidence"),
            ("artifacts", [], "exact passing trust evidence"),
            ("publisher", "CN=Unexpected", "exact passing trust evidence"),
            ("version", "9.9.9", "exact passing trust evidence"),
            ("unexpected", True, "exact passing trust evidence"),
            ("scan_timeout_seconds", 59, "outside 60..3600"),
            ("scan_milliseconds", 910_001, "exceeds its timeout"),
        )
        for index, (field, value, message) in enumerate(mutations):
            with self.subTest(field=field):
                final = self.prepare_final(f"final-windows-evidence-{index}")
                evidence_path = final / "release-trust-windows.json"
                evidence = json.loads(evidence_path.read_text(encoding="utf-8"))
                evidence[field] = value
                evidence_path.write_text(json.dumps(evidence), encoding="utf-8")
                self.write_checksums(final)
                with self.assertRaisesRegex(TRUST.ReleaseTrustError, message):
                    TRUST.verify_final(final, "0.4.0", self.policy, PUBLISHER)

        final = self.prepare_final("final-windows-hash-evidence")
        evidence_path = final / "release-trust-windows.json"
        evidence = json.loads(evidence_path.read_text(encoding="utf-8"))
        evidence["artifacts"][0]["sha256"] = "0" * 64
        evidence_path.write_text(json.dumps(evidence), encoding="utf-8")
        self.write_checksums(final)
        with self.assertRaisesRegex(
            TRUST.ReleaseTrustError, "exact passing trust evidence"
        ):
            TRUST.verify_final(final, "0.4.0", self.policy, PUBLISHER)

        final = self.prepare_final("final-empty-publisher")
        with self.assertRaisesRegex(TRUST.ReleaseTrustError, "must not be empty"):
            TRUST.verify_final(final, "0.4.0", self.policy, " ")

    def test_vendor_sbom_identity_license_hash_and_duplicates_fail_closed(self) -> None:
        mutations = (("versionInfo", "version", "0.0.0"),
                     ("checksums", "hashes", []),
                     ("licenseDeclared", "licenses", "unreviewed"),
                     ("externalRefs", "purl", []))
        for index, (spdx_key, cdx_key, value) in enumerate(mutations):
            for kind, key in (("spdx", spdx_key), ("cdx", cdx_key)):
                with self.subTest(kind=kind, field=key):
                    final = self.prepare_final(f"vendor-{index}-{kind}")
                    path = final / f"automexia-terminal.{kind}.json"
                    document = json.loads(path.read_text(encoding="utf-8"))
                    entries = document["packages" if kind == "spdx" else "components"]
                    entries[-1][key] = value
                    path.write_text(json.dumps(document), encoding="utf-8")
                    self.write_checksums(final)
                    with self.assertRaisesRegex(TRUST.ReleaseTrustError, "ConPTY"):
                        TRUST.verify_final(final, "0.4.0", self.policy, PUBLISHER)
        final = self.prepare_final("vendor-duplicate")
        path = final / "automexia-terminal.spdx.json"
        document = json.loads(path.read_text(encoding="utf-8"))
        document["packages"].append(copy.deepcopy(document["packages"][-1]))
        path.write_text(json.dumps(document), encoding="utf-8")
        with self.assertRaisesRegex(TRUST.ReleaseTrustError, "conflicting ConPTY"):
            TRUST.add_vendor_sbom(final, self.policy)

    def test_editor_vendor_sbom_requires_exact_identity_license_and_hash(self) -> None:
        mutations = (("versionInfo", "version", "0.0.0"),
                     ("checksums", "hashes", []),
                     ("licenseDeclared", "licenses", "unreviewed"))
        for index, (spdx_key, cdx_key, value) in enumerate(mutations):
            for kind, key in (("spdx", spdx_key), ("cdx", cdx_key)):
                with self.subTest(kind=kind, field=key):
                    final = self.prepare_final(f"editor-{index}-{kind}")
                    path = final / f"automexia-terminal.{kind}.json"
                    document = json.loads(path.read_text(encoding="utf-8"))
                    entries = document["packages" if kind == "spdx" else "components"]
                    editor = next(item for item in entries if item["name"] == "PSReadLine")
                    editor[key] = value
                    path.write_text(json.dumps(document), encoding="utf-8")
                    self.write_checksums(final)
                    with self.assertRaisesRegex(TRUST.ReleaseTrustError, "PSReadLine"):
                        TRUST.verify_final(final, "0.4.0", self.policy, PUBLISHER)

    def test_editor_vendor_sbom_cannot_be_missing_or_duplicated(self) -> None:
        final = self.prepare_final("editor-missing")
        path = final / "automexia-terminal.spdx.json"
        document = json.loads(path.read_text(encoding="utf-8"))
        editor = next(item for item in document["packages"] if item["name"] == "PSReadLine")
        document["packages"].remove(editor)
        with self.assertRaisesRegex(TRUST.ReleaseTrustError, "PSReadLine"):
            TRUST.validate_vendor_sboms(document, json.loads((final / "automexia-terminal.cdx.json").read_text()))
        document["packages"].extend([editor, copy.deepcopy(editor)])
        path.write_text(json.dumps(document), encoding="utf-8")
        with self.assertRaisesRegex(TRUST.ReleaseTrustError, "conflicting PSReadLine"):
            TRUST.add_vendor_sbom(final, self.policy)

    def test_vendor_enrichment_is_idempotent_and_preserves_non_windows_sboms(self) -> None:
        final = self.prepare_final("vendor-enrichment")
        names = ("automexia-terminal.spdx.json", "automexia-terminal.cdx.json")
        before = [(final / name).read_bytes() for name in names]
        TRUST.add_vendor_sbom(final, self.policy)
        self.assertEqual(before, [(final / name).read_bytes() for name in names])
        unrelated = self.root / "non-windows"
        unrelated.mkdir()
        for name in names:
            (unrelated / name).write_text("scanner-owned fixture", encoding="utf-8")
        TRUST.add_vendor_sbom(unrelated, self.policy)
        self.assertEqual([(unrelated / name).read_text() for name in names],
                         ["scanner-owned fixture"] * 2)

    def test_conflicting_vendor_enrichment_does_not_rewrite_either_document(self) -> None:
        final = self.prepare_final("vendor-conflict")
        names = ("automexia-terminal.spdx.json", "automexia-terminal.cdx.json")
        path = final / names[1]
        document = json.loads(path.read_text(encoding="utf-8"))
        document["components"][-1]["version"] = "unreviewed"
        path.write_text(json.dumps(document), encoding="utf-8")
        before = [(final / name).read_bytes() for name in names]
        with self.assertRaisesRegex(TRUST.ReleaseTrustError, "conflicting ConPTY"):
            TRUST.add_vendor_sbom(final, self.policy)
        self.assertEqual(before, [(final / name).read_bytes() for name in names])

    def test_checksum_tampering_is_rejected(self) -> None:
        final = self.prepare_final()
        lines = [
            f"{'0' * 64}  {path.name}"
            for path in sorted(final.iterdir(), key=lambda value: value.name.casefold())
            if path.name != "SHA256SUMS"
        ]
        (final / "SHA256SUMS").write_text("\n".join(lines) + "\n", encoding="utf-8")
        with self.assertRaisesRegex(TRUST.ReleaseTrustError, "checksum mismatch"):
            TRUST.verify_final(final, "0.4.0", self.policy, PUBLISHER)

    def test_manifest_tampering_is_rejected_even_with_updated_checksum(self) -> None:
        final = self.prepare_final()
        manifest = json.loads((final / "release-manifest.json").read_text(encoding="utf-8"))
        manifest["artifacts"][0]["sha256"] = "0" * 64
        (final / "release-manifest.json").write_text(
            json.dumps(manifest), encoding="utf-8"
        )
        self.write_checksums(final)
        with self.assertRaisesRegex(TRUST.ReleaseTrustError, "does not describe"):
            TRUST.verify_final(final, "0.4.0", self.policy, PUBLISHER)

    def test_invalid_sbom_and_failed_scan_evidence_are_rejected(self) -> None:
        final = self.prepare_final()
        (final / "automexia-terminal.cdx.json").write_text("{}", encoding="utf-8")
        self.write_checksums(final)
        with self.assertRaisesRegex(TRUST.ReleaseTrustError, "CycloneDX"):
            TRUST.verify_final(final, "0.4.0", self.policy, PUBLISHER)

    def test_semantically_empty_sboms_are_rejected(self) -> None:
        for filename, mutation, message in (
            ("automexia-terminal.spdx.json", ("packages", []), "SPDX packages"),
            ("automexia-terminal.cdx.json", ("components", []), "CycloneDX components"),
        ):
            with self.subTest(filename=filename):
                final = self.prepare_final(f"empty-{filename}")
                path = final / filename
                document = json.loads(path.read_text(encoding="utf-8"))
                document[mutation[0]] = mutation[1]
                path.write_text(json.dumps(document), encoding="utf-8")
                self.write_checksums(final)
                with self.assertRaisesRegex(TRUST.ReleaseTrustError, message):
                    TRUST.verify_final(final, "0.4.0", self.policy, PUBLISHER)

    def test_syft_versionless_files_and_directory_root_preserve_package_requirements(self) -> None:
        final = self.prepare_final()
        spdx_path = final / "automexia-terminal.spdx.json"
        cdx_path = final / "automexia-terminal.cdx.json"
        spdx = json.loads(spdx_path.read_text(encoding="utf-8"))
        cdx = json.loads(cdx_path.read_text(encoding="utf-8"))
        spdx["packages"].append({"name": "sbom-input", "SPDXID": "SPDXRef-DocumentRoot-fixture",
                                  "primaryPackagePurpose": "FILE", "filesAnalyzed": False})
        file = {"type": "file", "name": "Cargo.lock", "bom-ref": "file-lock",
                "hashes": [{"alg": "SHA-1", "content": "a" * 40}, {"alg": "SHA-256", "content": "b" * 64}]}
        cdx["components"].append(file)
        spdx_path.write_text(json.dumps(spdx), encoding="utf-8")
        cdx_path.write_text(json.dumps(cdx), encoding="utf-8")
        self.write_checksums(final)
        TRUST.verify_final(final, "0.4.0", self.policy, PUBLISHER)
        # Syft 1.57 marks the scanned directory analyzed once it lists file entries.
        spdx["packages"][-1]["filesAnalyzed"] = True
        spdx_path.write_text(json.dumps(spdx), encoding="utf-8")
        self.write_checksums(final)
        TRUST.verify_final(final, "0.4.0", self.policy, PUBLISHER)
        for unknown in ("yes", None):
            spdx["packages"][-1]["filesAnalyzed"] = unknown
            with self.assertRaisesRegex(TRUST.ReleaseTrustError, "package identity"):
                TRUST.validate_sboms(spdx, cdx, "0.4.0", self.policy)
        spdx["packages"][-1]["filesAnalyzed"] = False
        for bad_file in (dict(file, hashes=[]), dict(file, hashes=file["hashes"][:1]),
                         dict(file, hashes=[{"alg": "SHA-256", "content": "invalid"}]),
                         dict(file, **{"bom-ref": ""})):
            cdx["components"][-1] = bad_file
            with self.assertRaisesRegex(TRUST.ReleaseTrustError, "file identity"):
                TRUST.validate_sboms(spdx, cdx, "0.4.0", self.policy)
        # File counts cannot replace the required cross-format dependency graph.
        cdx["components"] = [cdx["components"][0], *[file] * 20]
        with self.assertRaisesRegex(TRUST.ReleaseTrustError, "must agree"):
            TRUST.validate_sboms(spdx, cdx, "0.4.0", self.policy)

    def test_sboms_must_identify_the_exact_product_version(self) -> None:
        final = self.prepare_final("wrong-sbom-product-version")
        path = final / "automexia-terminal.cdx.json"
        document = json.loads(path.read_text(encoding="utf-8"))
        document["components"][0]["version"] = "9.9.9"
        path.write_text(json.dumps(document), encoding="utf-8")
        self.write_checksums(final)
        with self.assertRaisesRegex(TRUST.ReleaseTrustError, "released Automexia version"):
            TRUST.verify_final(final, "0.4.0", self.policy, PUBLISHER)

        final = self.prepare_final("final-failed-evidence")
        evidence_path = final / "release-trust-windows.json"
        evidence = json.loads(evidence_path.read_text(encoding="utf-8"))
        evidence["result"] = "fail"
        evidence_path.write_text(json.dumps(evidence), encoding="utf-8")
        self.write_checksums(final)
        with self.assertRaisesRegex(TRUST.ReleaseTrustError, "trust evidence"):
            TRUST.verify_final(final, "0.4.0", self.policy, PUBLISHER)

    def test_oversized_metadata_is_rejected_before_json_parsing(self) -> None:
        final = self.prepare_final()
        policy = copy.deepcopy(self.policy)
        for rule in policy["final_metadata"]:
            if rule["name"] == "automexia-terminal.spdx.json":
                rule["max_bytes"] = 8
        with self.assertRaisesRegex(TRUST.ReleaseTrustError, "outside"):
            TRUST.verify_final(final, "0.4.0", policy, PUBLISHER)

    def test_policy_rejects_count_token_drift(self) -> None:
        policy = copy.deepcopy(self.policy)
        policy["artifacts"][0]["count"] = 3
        with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as output:
            json.dump(policy, output)
            path = Path(output.name)
        try:
            with self.assertRaisesRegex(TRUST.ReleaseTrustError, "one architecture"):
                TRUST.load_policy(path)
        finally:
            path.unlink()

    def test_policy_rejects_unreviewed_fields_and_metadata_formats(self) -> None:
        for mutation, message in (
            (("unexpected", True), "define exactly"),
            (("final-format", "vendor-private"), "unsupported final metadata"),
        ):
            policy = copy.deepcopy(self.policy)
            if mutation[0] == "unexpected":
                policy[mutation[0]] = mutation[1]
            else:
                policy["final_metadata"][0]["format"] = mutation[1]
            path = self.root / f"{mutation[0]}.json"
            path.write_text(json.dumps(policy), encoding="utf-8")
            with self.assertRaisesRegex(TRUST.ReleaseTrustError, message):
                TRUST.load_policy(path)


if __name__ == "__main__":
    unittest.main()
