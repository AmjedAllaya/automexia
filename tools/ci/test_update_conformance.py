#!/usr/bin/env python3
"""The update library and the release tooling must agree on the same vectors.

`automexia-update/tests/conformance.rs` checks the Rust side of
`automexia-update/tests/fixtures/release-conformance.json`; this checks that the
vectors still describe what the release pipeline publishes.
"""
from __future__ import annotations

import json
from pathlib import Path
import re
import unittest

import check_public_release_metadata
import release_downloads
import release_identity
from source_map import SourceTree

ROOT = SourceTree.at(Path(__file__).resolve().parents[2])
VECTORS = ROOT / "automexia-update/tests/fixtures/release-conformance.json"
KEYS = ROOT / "automexia-update/src/keys.rs"


class ConformanceTests(unittest.TestCase):
    def setUp(self):
        self.vectors = json.loads(VECTORS.read_text(encoding="utf-8"))

    def test_the_library_pins_the_published_release_key(self):
        pinned = re.findall(r'public_key: "([A-Za-z0-9+/=]+)"', KEYS.read_text(encoding="utf-8"))
        self.assertEqual(pinned, [check_public_release_metadata.PUBLIC_KEY])
        self.assertEqual(self.vectors["public_key"], check_public_release_metadata.PUBLIC_KEY)

    def test_invalid_versions_are_refused_by_the_release_tooling(self):
        for text in self.vectors["invalid_versions"]:
            with self.subTest(text=text), self.assertRaises(ValueError):
                release_identity.split_version(text)

    def test_versions_order_the_same_way(self):
        ordered = self.vectors["ordered_versions"]
        self.assertEqual(sorted(ordered, key=release_identity.version_key), ordered)
        self.assertEqual(len(set(map(release_identity.version_key, ordered))), len(ordered))

    def test_tags_name_the_same_versions(self):
        for version, tag in self.vectors["tags"].items():
            self.assertEqual(release_identity.release_tag(version), tag)
            self.assertEqual(release_identity.version_from_tag(tag), version)
        for tag in self.vectors["rejected_tags"]:
            with self.subTest(tag=tag):
                self.assertIsNone(release_identity.version_from_tag(tag))

    def test_package_names_are_the_published_asset_names(self):
        published = release_downloads.package_names(self.vectors["package_version"])
        self.assertEqual(sorted(published.values()), sorted(self.vectors["package_names"]))


if __name__ == "__main__":
    unittest.main()
