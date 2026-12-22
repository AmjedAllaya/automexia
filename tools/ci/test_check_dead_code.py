"""Tests for the dead-code allowance check."""

from __future__ import annotations

import tempfile
import unittest
from pathlib import Path

import check_dead_code


def lines(source: str) -> list[int]:
    return [line for line, _ in check_dead_code.silencing_attributes(source)]


class DeadCodeAllowanceTests(unittest.TestCase):
    def check(self, files: dict[str, str]) -> int:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for name, text in files.items():
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text, encoding="utf-8", newline="\n")
            return check_dead_code.validate(root)

    def test_every_form_of_the_allowance_is_found(self) -> None:
        source = (
            "#![allow(dead_code)]\n"
            "#[allow(unused)]\nfn a() {}\n"
            "#[cfg_attr(not(windows), allow(dead_code))]\nfn b() {}\n"
            "#[allow(\n    non_snake_case,\n    dead_code,\n)]\nfn c() {}\n"
            "struct D(#[allow(dead_code)] u8);\n"
        )
        self.assertEqual(lines(source), [1, 2, 4, 6, 11])

    def test_other_lints_comments_and_strings_are_ignored(self) -> None:
        source = (
            "#[allow(unused_imports)]\nuse a::b;\n"
            "// #[allow(dead_code)]\n"
            "/* #[allow(dead_code)] */\n"
            'const TEXT: &str = "#[allow(dead_code)]";\n'
        )
        self.assertEqual(lines(source), [])

    def test_an_allowance_with_a_reason_passes(self) -> None:
        source = '#[allow(dead_code, reason = "read by Windows only")]\nfn a() {}\n'
        self.assertEqual(self.check({"src/lib.rs": source}), 1)

    def test_an_allowance_without_a_reason_names_the_line(self) -> None:
        for attribute in (
            "#[allow(dead_code)]",
            '#[allow(dead_code, reason = "")]',
            '#[allow(dead_code, reason = "  ")]',
        ):
            with self.subTest(attribute=attribute):
                with self.assertRaisesRegex(ValueError, "src/lib.rs:2"):
                    self.check({"src/lib.rs": f"// top\n{attribute}\nfn a() {{}}\n"})

    def test_vendored_crates_are_exempt(self) -> None:
        source = "#[allow(dead_code)]\nfn a() {}\n"
        self.assertEqual(self.check({"third-party/crate/src/lib.rs": source}), 0)


if __name__ == "__main__":
    unittest.main()
