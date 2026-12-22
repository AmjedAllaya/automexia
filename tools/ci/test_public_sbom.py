#!/usr/bin/env python3
"""Regression tests for the privacy-checked public SBOM projection."""

from __future__ import annotations

import copy
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest import mock

import public_sbom


VERSION = "1.2.3"
LOCK_ONLY = frozenset({"Cargo.lock"})


def sbom_documents(version: str = VERSION) -> tuple[dict, dict]:
    # A real package graph plus a versionless, hashed file reproduces Syft output;
    # header-only JSON cannot prove that release dependencies were inventoried.
    packages = [("automexia-terminal", version), *[(f"dependency-{i}", "1.0.0") for i in range(9)]]
    spdx = {
        "spdxVersion": "SPDX-2.3", "SPDXID": "SPDXRef-DOCUMENT",
        "dataLicense": "CC0-1.0", "name": "sbom-input",
        "documentNamespace": "https://example.invalid/sbom/fixture",
        "creationInfo": {"created": "2026-01-01T00:00:00Z", "creators": ["Tool: syft-fixture"]},
        "packages": [
            {"SPDXID": f"SPDXRef-Package-{i}", "name": name, "versionInfo": version,
             "downloadLocation": "NOASSERTION", "filesAnalyzed": False,
             "externalRefs": [{"referenceCategory": "PACKAGE-MANAGER", "referenceType": "purl",
                               "referenceLocator": f"pkg:cargo/{name}@{version}"}]}
            for i, (name, version) in enumerate(packages)
        ],
        "files": [{"SPDXID": "SPDXRef-File-lock", "fileName": "Cargo.lock",
                   "checksums": [{"algorithm": "SHA256", "checksumValue": "a" * 64}]}],
        "relationships": [{"spdxElementId": "SPDXRef-Package-0", "relationshipType": "CONTAINS",
                           "relatedSpdxElement": "SPDXRef-File-lock"}],
    }
    cdx = {
        "bomFormat": "CycloneDX", "specVersion": "1.7", "version": 1,
        "serialNumber": "urn:uuid:12345678-1234-1234-1234-123456789abc",
        "metadata": {"component": {"name": "sbom-input", "type": "file", "bom-ref": "scan-root"}},
        "components": [
            {"type": "library", "bom-ref": f"package-{i}", "name": name, "version": version,
             "purl": f"pkg:cargo/{name}@{version}", "licenses": [{"license": {"id": "MIT"}}]}
            for i, (name, version) in enumerate(packages)
        ] + [{"type": "file", "bom-ref": "file-lock", "name": "Cargo.lock",
              "hashes": [{"alg": "SHA-256", "content": "a" * 64}]}],
        "dependencies": [{"ref": "package-0", "dependsOn": ["package-1"]}],
    }
    return spdx, cdx


class PublicSbomPreparationTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        # Match the scanner's canonical root even when Windows TEMP uses 8.3 names.
        self.root = Path(self.temporary.name).resolve()
        self.source, self.output, self.scan = (self.root / name for name in ("private", "public", "scan"))
        for directory in (self.source, self.output, self.scan):
            directory.mkdir()

    def write(self, spdx: dict, cdx: dict) -> None:
        for name, payload in (("spdx", spdx), ("cdx", cdx)):
            (self.source / f"automexia-terminal.{name}.json").write_text(json.dumps(payload), encoding="utf-8")

    def prepare(self) -> None:
        public_sbom.prepare_public_sboms(self.source, self.output, self.scan, VERSION,
                                         allowed_inputs=LOCK_ONLY)

    def test_any_well_formed_alpha_is_prepared_without_a_list_of_releases(self) -> None:
        for version in ("0.0.7-alpha", "0.0.100-alpha", "1.0.0-alpha"):
            with self.subTest(version=version):
                self.write(*sbom_documents(version))
                public_sbom.prepare_public_sboms(self.source, self.output, self.scan, version,
                                                 allowed_inputs=LOCK_ONLY)
                self.assertEqual(sorted(path.name for path in self.output.iterdir()),
                                 ["automexia-terminal.cdx.json", "automexia-terminal.spdx.json"])
                for path in self.output.iterdir():
                    path.unlink()

    def test_malformed_prerelease_is_rejected_before_outputs_are_written(self) -> None:
        self.write(*sbom_documents())
        for version in ("0.0.2-beta", "v0.0.2-alpha", "00.0.7-alpha", "0.0.7-ALPHA", "0.0.7-alpha-1",
                        "0.0.65536-alpha", "0.0.7-alpha\n"):
            with self.subTest(version=version):
                with self.assertRaisesRegex(public_sbom.PublicSbomError, "numeric or an alpha"):
                    public_sbom.prepare_public_sboms(self.source, self.output, self.scan, version,
                                                 allowed_inputs=LOCK_ONLY)
                self.assertEqual(list(self.output.iterdir()), [])

    def test_preparation_preserves_graph_hashes_and_licenses_and_never_copies_raw_paths(self) -> None:
        spdx, cdx = sbom_documents()
        spdx["packages"].append({"SPDXID": "SPDXRef-DocumentRoot-Directory-fixture", "name": "sbom-input",
                                  "filesAnalyzed": False, "primaryPackagePurpose": "FILE"})
        spdx["packages"][0]["sourceInfo"] = "acquired package info from rust cargo manifest: /Cargo.lock"
        cdx["components"][0]["properties"] = [{"name": "syft:location:0:path", "value": "/Cargo.lock"}]
        expected_spdx, expected_cdx = copy.deepcopy(spdx), copy.deepcopy(cdx)
        expected_spdx["packages"][0]["sourceInfo"] = "acquired package info from rust cargo manifest: Cargo.lock"
        expected_cdx["components"][0]["properties"][0]["value"] = "Cargo.lock"
        spdx["files"][0]["fileName"] = "./Cargo.lock"
        cdx["components"][-1]["name"] = str(self.scan / "Cargo.lock")
        self.write(spdx, cdx)
        before = {p.name: p.read_bytes() for p in self.source.iterdir()}
        self.prepare()
        for suffix, expected in (("spdx", expected_spdx), ("cdx", expected_cdx)):
            data = (self.output / f"automexia-terminal.{suffix}.json").read_bytes()
            self.assertEqual(json.loads(data), expected)
            self.assertNotIn(str(self.root).encode(), data)
        self.assertEqual(before, {p.name: p.read_bytes() for p in self.source.iterdir()})
        first = {p.name: p.read_bytes() for p in self.output.iterdir()}
        self.prepare()
        self.assertEqual(first, {p.name: p.read_bytes() for p in self.output.iterdir()})

    def test_file_entries_rooted_in_the_virtual_scan_filesystem_reduce_to_approved_names(self) -> None:
        # Syft 1.57 writes file entries as "/Cargo.lock" and "/packages/NAME"
        # instead of the host path that earlier releases wrote.
        package = "packages/automexia-terminal-fixture.deb"
        allowed = frozenset({"Cargo.lock", package})
        digest = [{"algorithm": "SHA256", "checksumValue": "b" * 64}]
        spdx, cdx = sbom_documents()
        spdx["files"][0]["fileName"] = "/Cargo.lock"
        spdx["files"].append({"SPDXID": "SPDXRef-File-package", "fileName": "/" + package, "checksums": digest})
        cdx["components"][-1]["name"] = "/Cargo.lock"
        cdx["components"].append({"type": "file", "bom-ref": "file-package", "name": "/" + package,
                                  "hashes": [{"alg": "SHA-256", "content": "b" * 64}]})
        self.write(spdx, cdx)
        public_sbom.prepare_public_sboms(self.source, self.output, self.scan, VERSION, allowed_inputs=allowed)
        written_spdx = json.loads((self.output / "automexia-terminal.spdx.json").read_text(encoding="utf-8"))
        written_cdx = json.loads((self.output / "automexia-terminal.cdx.json").read_text(encoding="utf-8"))
        self.assertEqual({file["fileName"] for file in written_spdx["files"]}, allowed)
        self.assertEqual({c["name"] for c in written_cdx["components"] if c["type"] == "file"}, allowed)
        # Without an approval for the package, the same rooted name stays rejected.
        before = {p.name: p.read_bytes() for p in self.output.iterdir()}
        with self.assertRaises(public_sbom.PublicSbomError):
            public_sbom.prepare_public_sboms(self.source, self.output, self.scan, VERSION,
                                              allowed_inputs=frozenset({"Cargo.lock"}))
        self.assertEqual(before, {p.name: p.read_bytes() for p in self.output.iterdir()})
        for value in ("/packages/unapproved.deb", "/etc/passwd"):
            spdx_bad = copy.deepcopy(spdx)
            spdx_bad["files"][0]["fileName"] = value
            self.write(spdx_bad, cdx)
            with self.assertRaises(public_sbom.PublicSbomError):
                public_sbom.prepare_public_sboms(self.source, self.output, self.scan, VERSION,
                                                  allowed_inputs=allowed)
            self.assertEqual(before, {p.name: p.read_bytes() for p in self.output.iterdir()})

    def test_rejected_paths_or_unknown_metadata_leave_both_outputs_untouched(self) -> None:
        self.write(*sbom_documents())
        self.prepare()
        before = {p.name: p.read_bytes() for p in self.output.iterdir()}
        for value in (str(self.root / "other" / "Cargo.lock"), str(self.scan / ".." / "Cargo.lock"),
                      "../Cargo.lock", "packages/unapproved.deb", "file:///Cargo.lock", "%2FCargo.lock",
                      "/packages/unapproved.deb", "/etc/passwd", "//Cargo.lock", "/./Cargo.lock"):
            with self.subTest(case="rejected location"):
                spdx, cdx = sbom_documents()
                cdx["components"][-1]["name"] = value
                self.write(spdx, cdx)
                with self.assertRaises(public_sbom.PublicSbomError) as raised:
                    self.prepare()
                self.assertNotIn(value, str(raised.exception))
                self.assertEqual(before, {p.name: p.read_bytes() for p in self.output.iterdir()})
        for value in (str(self.scan / "Cargo.lock"), "file%253A%252F%252F%252FCargo.lock",
                      "https://alice:private-canary@example.invalid/package", "unsafe\u202epath",
                      "https://localhost/package", "https://devbox.local/package", "https://127.0.0.1/package",
                      "https://[::1]/package"):
            spdx, cdx = sbom_documents()
            cdx["metadata"]["unknown"] = {"value": value}
            self.write(spdx, cdx)
            with self.assertRaises(public_sbom.PublicSbomError):
                self.prepare()
            self.assertEqual(before, {p.name: p.read_bytes() for p in self.output.iterdir()})

    def test_malformed_bounded_input_and_file_identity_fail_without_output(self) -> None:
        for data in (b'{"private-canary":1,"private-canary":2}', b'{"value":1e999}',
                     b'{"value":NaN}', b'\xff', b'{"a":' * 1000 + b'0' + b'}' * 1000):
            self.write(*sbom_documents())
            (self.source / "automexia-terminal.cdx.json").write_bytes(data)
            with self.assertRaises(public_sbom.PublicSbomError) as raised:
                self.prepare()
            self.assertNotIn("private-canary", str(raised.exception))
            self.assertEqual(list(self.output.iterdir()), [])
        for field in ("hashes", "bom-ref", "name"):
            spdx, cdx = sbom_documents()
            del cdx["components"][-1][field]
            self.write(spdx, cdx)
            with self.assertRaises(public_sbom.PublicSbomError):
                self.prepare()
        self.write(*sbom_documents())
        for limit, size in (("MAX_SBOM_BYTES", 64), ("MAX_SBOM_NODES", 10), ("MAX_SBOM_DEPTH", 2)):
            with mock.patch.object(public_sbom, limit, size):
                with self.assertRaises(public_sbom.PublicSbomError):
                    self.prepare()
        self.assertEqual(list(self.output.iterdir()), [])

    def test_privacy_guard_and_shape_limits_have_exact_boundaries(self) -> None:
        for value in ("https://example.invalid/license", "pkg:cargo/fixture@1.2.3", "MIT AND Apache-2.0"):
            public_sbom._sbom_structure(value, privacy=True)
        with mock.patch.object(public_sbom, "MAX_SBOM_DEPTH", 2):
            public_sbom._sbom_structure([[0]], privacy=True)
            with self.assertRaises(public_sbom.PublicSbomError):
                public_sbom._sbom_structure([[[0]]], privacy=True)
        with mock.patch.object(public_sbom, "MAX_SBOM_NODES", 3):
            public_sbom._sbom_structure([0, 1], privacy=True)
            with self.assertRaises(public_sbom.PublicSbomError):
                public_sbom._sbom_structure([0, 1, 2], privacy=True)

    def test_public_graph_file_checksums_and_package_count_cannot_be_fabricated(self) -> None:
        mutations = (
            lambda spdx, cdx: spdx.update(files=[]),
            lambda spdx, cdx: cdx["components"].pop(),
            lambda spdx, cdx: cdx["components"][-1]["hashes"][0].update(content="b" * 64),
            lambda spdx, cdx: cdx["components"][-1].update(hashes=[{"alg": "SHA-1", "content": "a" * 40}]),
            lambda spdx, cdx: spdx["files"][0].update(checksums=[]),
            lambda spdx, cdx: spdx["packages"][1].update(SPDXID=spdx["packages"][0]["SPDXID"]),
            lambda spdx, cdx: cdx["components"][1].update({"bom-ref": cdx["components"][0]["bom-ref"]}),
            lambda spdx, cdx: cdx["dependencies"][0].update(dependsOn=["unknown"]),
            lambda spdx, cdx: spdx["relationships"][0].update(relatedSpdxElement="unknown"),
            lambda spdx, cdx: cdx.update(version=True),
            lambda spdx, cdx: cdx.update(components=[cdx["components"][0], *[dict(cdx["components"][-1], **{"bom-ref": str(i)}) for i in range(20)]]),
        )
        for index, mutation in enumerate(mutations):
            with self.subTest(mutation=index):
                spdx, cdx = sbom_documents()
                mutation(spdx, cdx)
                with self.assertRaises(public_sbom.PublicSbomError):
                    public_sbom.validate_public_sboms(spdx, cdx, VERSION, allowed_inputs=LOCK_ONLY)

    def test_atomic_sbom_output_preserves_previous_bytes_and_cleans_owned_temporary(self) -> None:
        self.write(*sbom_documents())
        self.prepare()
        before = {p.name: p.read_bytes() for p in self.output.iterdir()}
        with mock.patch.object(public_sbom.os, "replace", side_effect=PermissionError("private-canary")):
            with self.assertRaises(OSError):
                self.prepare()
        self.assertEqual(before, {p.name: p.read_bytes() for p in self.output.iterdir()})
        scratch = self.output / f".automexia-terminal.spdx.json.{os.getpid()}.tmp"
        scratch.write_text("unrelated sentinel", encoding="utf-8")
        with self.assertRaises(public_sbom.PublicSbomError):
            self.prepare()
        self.assertEqual(scratch.read_text(encoding="utf-8"), "unrelated sentinel")

    def test_header_only_or_wrong_product_inventories_are_rejected(self) -> None:
        spdx, cdx = sbom_documents()
        wrong_product = copy.deepcopy(cdx)
        wrong_product["components"][0]["version"] = "9.9.9"
        for candidate in ({"bomFormat": "CycloneDX"}, wrong_product):
            with self.assertRaises(public_sbom.PublicSbomError):
                public_sbom.validate_public_sboms(spdx, candidate, VERSION, allowed_inputs=LOCK_ONLY)


if __name__ == "__main__":
    unittest.main(verbosity=2)
