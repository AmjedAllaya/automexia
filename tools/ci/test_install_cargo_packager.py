"""The release packager installs without runner-image extractors or prebuilt binaries."""
import os
import re
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import install_cargo_packager as installer

ROOT = Path(__file__).resolve().parents[2]
WORKFLOWS = ROOT / ".github" / "workflows"
PINNED_ACTION_TOOL = re.compile(r"tool:\s*cargo-packager@(?P<version>\S+)")


class InstallCommandTests(unittest.TestCase):
    def test_builds_the_exact_crate_with_its_own_lockfile_into_the_requested_root(self):
        root = Path(tempfile.gettempdir()) / "cargo-packager-root"
        self.assertEqual(
            installer.install_command("0.11.8", root),
            ["cargo", "install", "cargo-packager", "--version", "0.11.8", "--locked",
             "--root", str(root)])

    def test_version_report_must_be_one_exact_line(self):
        self.assertEqual(installer.reported_version("cargo-packager 0.11.8\n"), "0.11.8")
        self.assertEqual(installer.reported_version("cargo-packager 0.11.8\r\n"), "0.11.8")
        for output in ["", "\n", "cargo-packager\n", "other-tool 0.11.8\n",
                       "cargo-packager 0.11.8 extra\n",
                       "cargo-packager 0.11.8\ncargo-packager 0.11.9\n"]:
            self.assertIsNone(installer.reported_version(output), output)

    def test_install_runs_outside_the_repository_and_verifies_the_result(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "prefix"
            calls = []

            def fake_run(argv, **kwargs):
                calls.append((argv, kwargs))
                if argv[:2] == ["cargo", "install"]:
                    executable = root / "bin" / (
                        "cargo-packager.exe" if os.name == "nt" else "cargo-packager")
                    executable.parent.mkdir(parents=True)
                    executable.write_text("")
                    executable.chmod(0o755)
                    return subprocess.CompletedProcess(argv, 0)
                return subprocess.CompletedProcess(argv, 0, stdout="cargo-packager 0.11.8\n")

            with mock.patch.object(installer.subprocess, "run", fake_run):
                self.assertEqual(installer.install("0.11.8", root), root / "bin")
            build_argv, build_options = calls[0]
            self.assertEqual(build_argv, installer.install_command("0.11.8", root))
            # The repository's Cargo configuration must not shape this build.
            self.assertTrue(build_options["check"])
            self.assertNotEqual(Path(build_options["cwd"]).resolve(), ROOT)
            self.assertFalse(
                (Path(build_options["cwd"]) / ".cargo").exists(), "neutral working folder")

    def test_install_refuses_a_missing_or_wrong_version_executable(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "prefix"

            def build_nothing(argv, **kwargs):
                return subprocess.CompletedProcess(argv, 0)

            with mock.patch.object(installer.subprocess, "run", build_nothing):
                with self.assertRaises(RuntimeError):
                    installer.install("0.11.8", root)

            def build_wrong_version(argv, **kwargs):
                if argv[:2] == ["cargo", "install"]:
                    executable = root / "bin" / (
                        "cargo-packager.exe" if os.name == "nt" else "cargo-packager")
                    executable.parent.mkdir(parents=True, exist_ok=True)
                    executable.write_text("")
                    executable.chmod(0o755)
                    return subprocess.CompletedProcess(argv, 0)
                return subprocess.CompletedProcess(argv, 0, stdout="cargo-packager 0.11.7\n")

            with mock.patch.object(installer.subprocess, "run", build_wrong_version):
                with self.assertRaises(RuntimeError):
                    installer.install("0.11.8", root)

    def test_publish_path_appends_to_the_actions_path_file_only_when_present(self):
        with tempfile.TemporaryDirectory() as temporary:
            path_file = Path(temporary) / "github_path"
            path_file.write_text("existing\n")
            bin_directory = Path(temporary) / "bin"
            with mock.patch.dict(os.environ, {"GITHUB_PATH": str(path_file)}):
                installer.publish_path(bin_directory)
            self.assertEqual(path_file.read_text(), f"existing\n{bin_directory}\n")
            with mock.patch.dict(os.environ, clear=True):
                installer.publish_path(bin_directory)
            self.assertEqual(path_file.read_text(), f"existing\n{bin_directory}\n")


class WorkflowInstallTests(unittest.TestCase):
    """The step that failed the 0.0.5-alpha release must not come back."""

    def test_windows_packaging_uses_the_repository_installer_not_a_runner_extractor(self):
        for name in ["release.yml", "first-alpha.yml", "nightly.yml"]:
            text = (WORKFLOWS / name).read_text(encoding="utf-8")
            self.assertTrue("python tools/ci/install_cargo_packager.py" in text, name)
            for match in PINNED_ACTION_TOOL.finditer(text):
                # A hosted action may still fetch a prebuilt tool on macOS, where
                # tar is always present, but never for the Windows packager.
                before = text[:match.start()]
                step = before[before.rfind("\n    - "):]
                self.assertFalse("windows" in step.lower(), name)

    def test_remaining_action_pins_match_the_installer_pin(self):
        for name in ["release.yml", "first-alpha.yml", "nightly.yml"]:
            text = (WORKFLOWS / name).read_text(encoding="utf-8")
            for match in PINNED_ACTION_TOOL.finditer(text):
                self.assertEqual(match.group("version"), installer.PINNED_VERSION, name)

    def test_only_the_x64_windows_package_job_builds_the_msi_with_the_packager(self):
        # ARM64 uses the repository-owned WiX 5 source and never runs the packager.
        for name in ["release.yml", "first-alpha.yml"]:
            text = (WORKFLOWS / name).read_text(encoding="utf-8")
            index = text.index("python tools/ci/install_cargo_packager.py")
            step = text[text.rfind("\n    - ", 0, index):index]
            self.assertTrue("matrix.target == 'x86_64-pc-windows-msvc'" in step, name)


if __name__ == "__main__":
    unittest.main()
