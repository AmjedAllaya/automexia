"""The native macOS QA tools install where Homebrew builds no bottles, and nowhere unpinned."""
import hashlib
import io
import os
import re
import subprocess
import tarfile
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import install_macos_qa_tools as installer

ROOT = Path(__file__).resolve().parents[2]
WORKFLOWS = ROOT / ".github" / "workflows"


class BackendTests(unittest.TestCase):
    def test_intel_macs_use_prebuilt_packages_and_apple_silicon_keeps_homebrew(self):
        self.assertEqual(installer.choose_backend("auto", "Darwin", "x86_64"), "conda")
        self.assertEqual(installer.choose_backend("auto", "Darwin", "arm64"), "homebrew")
        self.assertEqual(installer.choose_backend("conda", "Darwin", "arm64"), "conda")
        self.assertEqual(installer.choose_backend("homebrew", "Darwin", "x86_64"), "homebrew")

    def test_other_operating_systems_are_refused(self):
        for system in ("Linux", "Windows"):
            with self.assertRaises(ValueError):
                installer.choose_backend("auto", system, "x86_64")

    def test_only_the_three_known_tools_are_installable(self):
        self.assertEqual(sorted(installer.TOOLS), ["bash", "fish", "imagemagick"])


class CommandTests(unittest.TestCase):
    def test_homebrew_installs_exactly_the_requested_formulae(self):
        self.assertEqual(installer.homebrew_command(["fish", "bash", "imagemagick"]),
                         ["brew", "install", "fish", "bash", "imagemagick"])
        self.assertEqual(installer.homebrew_command(["fish"]), ["brew", "install", "fish"])

    def test_conda_environment_uses_only_the_pinned_channel_and_exact_versions(self):
        argv = installer.conda_command(Path("/tmp/mm"), Path("/tmp/env"), ["fish", "imagemagick"])
        self.assertEqual(argv, ["/tmp/mm", "create", "--yes", "--prefix", "/tmp/env",
                                "--override-channels", "--channel", "conda-forge",
                                "fish==4.9.3", "imagemagick==7.1.2_31"])
        for tool in installer.TOOLS.values():
            self.assertRegex(tool.conda, r"^[a-z]+==[0-9][0-9._]*$", "exact version pin")

    def test_downloads_must_use_https_and_a_size_ceiling(self):
        argv = installer.download_command(installer.MICROMAMBA_URL, Path("/tmp/out"))
        self.assertIn("--max-filesize", argv)
        self.assertEqual(argv[argv.index("--proto") + 1], "=https")
        self.assertEqual(argv[-1], installer.MICROMAMBA_URL)
        with self.assertRaises(ValueError):
            installer.download_command("http://example.invalid/micromamba", Path("/tmp/out"))

    def test_pinned_digests_are_sha256_values_for_the_pinned_conda_forge_package(self):
        self.assertRegex(installer.MICROMAMBA_PACKAGE_SHA256, r"^[0-9a-f]{64}$")
        self.assertRegex(installer.MICROMAMBA_SHA256, r"^[0-9a-f]{64}$")
        self.assertNotEqual(installer.MICROMAMBA_PACKAGE_SHA256, installer.MICROMAMBA_SHA256)
        self.assertEqual(
            installer.MICROMAMBA_URL,
            "https://conda.anaconda.org/conda-forge/osx-64/"
            f"micromamba-{installer.MICROMAMBA_VERSION}.tar.bz2")
        self.assertEqual(installer.MICROMAMBA_MEMBER, "bin/micromamba")

    def test_the_bootstrap_does_not_depend_on_a_replaceable_release_asset(self):
        source = Path(installer.__file__).read_text(encoding="utf-8")
        self.assertNotIn("micromamba-releases", re.sub(r"(?m)^\s*#.*$", "", source))


def package_bytes(members):
    """A conda-style .tar.bz2 holding the given (name, payload or TarInfo, payload) members."""
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w:bz2") as archive:
        for name, payload, kind in members:
            info = tarfile.TarInfo(name)
            info.type = kind
            if kind == tarfile.SYMTYPE:
                info.linkname = "/etc/passwd"
                archive.addfile(info)
            else:
                info.size = len(payload)
                archive.addfile(info, io.BytesIO(payload))
    return buffer.getvalue()


class FetchTests(unittest.TestCase):
    def fetch(self, package, *, package_digest=None, binary_digest=None, maximum=None):
        """Run fetch_micromamba with `package` as the download and the given pins."""
        with tempfile.TemporaryDirectory() as temporary:
            destination = Path(temporary) / "micromamba"
            requested = []

            def fake_run(argv, **kwargs):
                requested.append(argv)
                Path(argv[argv.index("--output") + 1]).write_bytes(package)
                return subprocess.CompletedProcess(argv, 0)

            patches = [
                mock.patch.object(installer.subprocess, "run", fake_run),
                mock.patch.object(installer, "MICROMAMBA_PACKAGE_SHA256",
                                  package_digest or hashlib.sha256(package).hexdigest()),
            ]
            if binary_digest is not None:
                patches.append(mock.patch.object(installer, "MICROMAMBA_SHA256", binary_digest))
            if maximum is not None:
                patches.append(mock.patch.object(installer, "MICROMAMBA_MAX_BYTES", maximum))
            for patch in patches:
                patch.start()
            try:
                try:
                    result = installer.fetch_micromamba(destination)
                    outcome = (result, destination.read_bytes(),
                               os.access(destination, os.X_OK) or os.name == "nt")
                except Exception as error:
                    outcome = error
                leftovers = sorted(path.name for path in Path(temporary).iterdir())
            finally:
                for patch in reversed(patches):
                    patch.stop()
            return outcome, leftovers, requested

    def test_a_package_that_differs_from_its_pinned_digest_is_refused_and_removed(self):
        package = package_bytes([("bin/micromamba", b"payload", tarfile.REGTYPE)])
        outcome, leftovers, requested = self.fetch(package, package_digest="0" * 64)
        self.assertIsInstance(outcome, RuntimeError)
        self.assertRegex(str(outcome), "package .* does not match its pinned digest")
        self.assertEqual(leftovers, [], "neither the package nor the binary may remain")
        self.assertEqual(len(requested), 1)
        self.assertEqual(requested[0][-1], installer.MICROMAMBA_URL)

    def test_a_binary_that_differs_from_its_pinned_digest_is_refused_and_removed(self):
        package = package_bytes([("bin/micromamba", b"another binary", tarfile.REGTYPE)])
        outcome, leftovers, _ = self.fetch(package, binary_digest=hashlib.sha256(b"pinned").hexdigest())
        self.assertIsInstance(outcome, RuntimeError)
        self.assertRegex(str(outcome), "micromamba .* does not match its pinned digest")
        self.assertEqual(leftovers, [])

    def test_the_pinned_bytes_are_accepted_and_made_executable(self):
        payload = b"pinned fixture"
        package = package_bytes([("info/index.json", b"{}", tarfile.REGTYPE),
                                 ("bin/micromamba", payload, tarfile.REGTYPE)])
        outcome, leftovers, _ = self.fetch(package, binary_digest=hashlib.sha256(payload).hexdigest())
        self.assertNotIsInstance(outcome, Exception)
        _, content, executable = outcome
        self.assertEqual(content, payload)
        self.assertTrue(executable)
        self.assertEqual(leftovers, ["micromamba"], "the package download must not remain")

    def test_a_package_without_the_binary_is_refused(self):
        package = package_bytes([("bin/other", b"payload", tarfile.REGTYPE)])
        outcome, leftovers, _ = self.fetch(package)
        self.assertIsInstance(outcome, RuntimeError)
        self.assertRegex(str(outcome), "does not contain bin/micromamba")
        self.assertEqual(leftovers, [])

    def test_a_link_in_place_of_the_binary_is_refused(self):
        package = package_bytes([("bin/micromamba", b"", tarfile.SYMTYPE)])
        outcome, leftovers, _ = self.fetch(package)
        self.assertIsInstance(outcome, RuntimeError)
        self.assertRegex(str(outcome), "not a regular file")
        self.assertEqual(leftovers, [])

    def test_an_oversized_binary_is_refused_before_it_is_read(self):
        package = package_bytes([("bin/micromamba", b"x" * 64, tarfile.REGTYPE)])
        outcome, leftovers, _ = self.fetch(package, maximum=16)
        self.assertIsInstance(outcome, RuntimeError)
        self.assertRegex(str(outcome), "too large")
        self.assertEqual(leftovers, [])

    def test_an_unreadable_package_with_the_pinned_digest_is_an_error_not_a_crash(self):
        outcome, leftovers, _ = self.fetch(b"not a bzip2 tar archive")
        self.assertIsInstance(outcome, RuntimeError)
        self.assertRegex(str(outcome), "cannot be read")
        self.assertEqual(leftovers, [])


class ExposeAndVerifyTests(unittest.TestCase):
    def make_environment(self, root: Path, names):
        for name in names:
            executable = root / "bin" / installer.TOOLS[name].executable
            executable.parent.mkdir(parents=True, exist_ok=True)
            executable.write_text("")
            executable.chmod(0o755)

    @unittest.skipIf(os.name == "nt", "symbolic links need privileges on Windows")
    def test_only_the_requested_executables_are_exposed(self):
        with tempfile.TemporaryDirectory() as temporary:
            prefix, exposed = Path(temporary) / "env", Path(temporary) / "bin"
            self.make_environment(prefix, ["fish", "bash", "imagemagick"])
            (prefix / "bin" / "python3").write_text("")
            installer.expose(prefix, exposed, ["fish", "imagemagick"])
            self.assertEqual(sorted(path.name for path in exposed.iterdir()), ["fish", "magick"])
            self.assertEqual((exposed / "fish").resolve(), (prefix / "bin" / "fish").resolve())

    def test_a_missing_executable_is_an_error(self):
        with tempfile.TemporaryDirectory() as temporary:
            with self.assertRaisesRegex(RuntimeError, "did not provide fish"):
                installer.expose(Path(temporary) / "env", Path(temporary) / "bin", ["fish"])

    def test_version_reports_are_checked(self):
        outputs = {
            "fish": "fish, version 4.9.3\n",
            "bash": "GNU bash, version 5.3.0(1)-release (x86_64-apple-darwin)\nmore\n",
            "magick": "Version: ImageMagick 7.1.2-31 Q16-HDRI x86_64\n",
        }

        def fake_run(argv, **kwargs):
            executable = Path(argv[0]).name
            if "xc:red" in argv:
                return subprocess.CompletedProcess(argv, 0, stdout=installer.PNG_SIGNATURE + b"data")
            return subprocess.CompletedProcess(argv, 0, stdout=outputs[executable])

        with mock.patch.object(installer.shutil, "which", lambda name, path=None: "/x/" + name), \
                mock.patch.object(installer.subprocess, "run", fake_run):
            installer.verify(["fish", "bash", "imagemagick"], "/x")
            outputs["bash"] = "GNU bash, version 3.2.57(1)-release\n"
            with self.assertRaisesRegex(RuntimeError, "bash does not report"):
                installer.verify(["bash"], "/x")
            outputs["fish"] = "fish, version 3.7.1\n"
            with self.assertRaisesRegex(RuntimeError, "fish does not report"):
                installer.verify(["fish"], "/x")

    def test_imagemagick_must_write_png_images(self):
        def fake_run(argv, **kwargs):
            if "xc:red" in argv:
                return subprocess.CompletedProcess(argv, 0, stdout=b"GIF89a")
            return subprocess.CompletedProcess(argv, 0, stdout="Version: ImageMagick 7.1.2-31\n")

        with mock.patch.object(installer.shutil, "which", lambda name, path=None: "/x/" + name), \
                mock.patch.object(installer.subprocess, "run", fake_run):
            with self.assertRaisesRegex(RuntimeError, "PNG"):
                installer.verify(["imagemagick"], "/x")

    def test_a_missing_tool_is_an_error(self):
        with mock.patch.object(installer.shutil, "which", lambda name, path=None: None):
            with self.assertRaisesRegex(RuntimeError, "not available"):
                installer.verify(["fish"], "/nowhere")

    def test_the_tools_folder_is_published_to_later_steps(self):
        with tempfile.TemporaryDirectory() as temporary:
            github_path = Path(temporary) / "github-path"
            with mock.patch.dict(os.environ, {"GITHUB_PATH": str(github_path)}):
                installer.publish_path(Path(temporary) / "bin")
            self.assertEqual(github_path.read_text(), f"{Path(temporary) / 'bin'}\n")


class WorkflowTests(unittest.TestCase):
    def test_no_workflow_compiles_these_tools_with_homebrew_directly(self):
        pattern = re.compile(r"brew install[^\n]*\b(fish|bash|imagemagick)\b")
        for workflow in sorted(WORKFLOWS.glob("*.yml")):
            self.assertIsNone(pattern.search(workflow.read_text(encoding="utf-8")), workflow.name)

    def test_native_macos_jobs_install_through_the_shared_installer(self):
        expectations = {
            "accessibility-native.yml": "tools/ci/install_macos_qa_tools.py fish bash imagemagick",
            "first-alpha.yml": "tools/ci/install_macos_qa_tools.py fish",
            "windows-package-review.yml": "tools/ci/install_macos_qa_tools.py fish",
        }
        for name, command in expectations.items():
            text = (WORKFLOWS / name).read_text(encoding="utf-8")
            self.assertTrue(command in text, name)


if __name__ == "__main__":
    unittest.main()
