"""Run the release installers against a local copy of a release listing."""
import hashlib
import http.server
import io
import json
import os
from pathlib import Path
import platform
import re
import shlex
import shutil
import subprocess
import sys
import tarfile
import tempfile
import threading
import unittest

import release_downloads as downloads
from check_public_release_metadata import PUBLIC_KEY


ROOT = Path(__file__).resolve().parents[2]
SHELL_INSTALLER = ROOT / "packaging/install/install.sh"
POWERSHELL_INSTALLER = ROOT / "packaging/install/install.ps1"
API_PATH = "/repos/AmjedAllaya/automexia/releases"
ARCHITECTURE = {"x86_64": "x64", "amd64": "x64", "aarch64": "arm64", "arm64": "arm64"}.get(
    platform.machine().lower(), "x64")
# Only these tools are on PATH, so the host's package managers cannot be reached.
TOOLS = (
    "awk", "cat", "chmod", "curl", "dirname", "getconf", "grep", "gzip", "head", "id",
    "ln", "mkdir", "mktemp", "mv", "readlink", "rm", "sed", "sh", "sha256sum", "sort", "tar",
    "tr", "uname",
)


class ReleaseServer:
    """Serve a release list and release files from memory and record requests."""

    def __init__(self):
        self.files = {}
        self.releases = []
        self.indent = 2
        self.requests = []
        owner = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                owner.requests.append(self.path)
                path = self.path.split("?", 1)[0]
                if path == API_PATH:
                    body = json.dumps(owner.releases, indent=owner.indent).encode()
                else:
                    body = owner.files.get(path)
                if body is None:
                    self.send_error(404)
                    return
                self.send_response(200)
                self.send_header("Content-Type", "application/json" if path == API_PATH
                                 else "application/octet-stream")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, *args):
                pass

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_address[1]}"
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()

    def close(self):
        self.server.shutdown()
        self.server.server_close()
        self.thread.join(timeout=10)

    def add_release(self, version, *, draft=False, body="notes"):
        self.releases.append({
            "url": "https://example.invalid/release",
            "tag_name": "v" + version,
            "name": "Automexia " + version,
            "draft": draft,
            "prerelease": True,
            "assets": [{"name": "SHA256SUMS", "label": None}],
            "body": body,
        })

    def add_file(self, version, name, data, *, listed_digest=None):
        self.files[f"/download/v{version}/{name}"] = data
        sums = f"/download/v{version}/SHA256SUMS"
        digest = listed_digest or hashlib.sha256(data).hexdigest()
        self.files[sums] = self.files.get(sums, b"") + f"{digest}  {name}\n".encode()


def portable_archive(version):
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w:gz") as archive:
        for name in ("automexia", "amx"):
            data = f"#!/bin/sh\necho {name} {version}\n".encode()
            member = tarfile.TarInfo(name)
            member.size = len(data)
            member.mode = 0o755
            archive.addfile(member, io.BytesIO(data))
    return buffer.getvalue()


def portable_name(version):
    return f"automexia-{version}-linux-{ARCHITECTURE}-portable.tar.gz"


class InstallerCase(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.temporary = Path(temporary.name)
        self.home = self.temporary / "home"
        self.fake = self.temporary / "fake"
        self.home.mkdir()
        self.fake.mkdir()
        self.server = ReleaseServer()
        self.addCleanup(self.server.close)

    def environment(self, path, **extra):
        return {
            "PATH": path,
            "HOME": str(self.home),
            "TMPDIR": str(self.temporary),
            "LANG": "C",
            "AUTOMEXIA_API_BASE": self.server.url,
            "AUTOMEXIA_DOWNLOAD_BASE": self.server.url + "/download",
            "NO_PROXY": "127.0.0.1",
            **extra,
        }


@unittest.skipUnless(sys.platform.startswith("linux"), "the shell installer tests need Linux")
class ShellInstallerTests(InstallerCase):
    def setUp(self):
        super().setUp()
        self.tools = self.temporary / "tools"
        self.tools.mkdir()
        for tool in TOOLS:
            found = shutil.which(tool)
            self.assertIsNotNone(found, f"the test needs {tool}")
            if tool == "sh":
                (self.tools / tool).symlink_to(found)
                continue
            # A tool that is itself a wrapper script keeps the host PATH it expects.
            shim = self.tools / tool
            shim.write_text(f"#!/bin/sh\nPATH={shlex.quote(os.environ['PATH'])} "
                            f"exec {shlex.quote(found)} \"$@\"\n", encoding="utf-8")
            shim.chmod(0o755)
        self.os_root = self.temporary / "os"
        self.os_root.mkdir()
        self.prefix = self.home / ".local"
        self.application = self.prefix / "opt/automexia"

    def fake_command(self, name, script):
        command = self.fake / name
        command.write_text("#!/bin/sh\n" + script, encoding="utf-8")
        command.chmod(0o755)

    def run_installer(self, *arguments, script=None, **environment):
        env = self.environment(f"{self.fake}:{self.tools}", AUTOMEXIA_OS_ROOT=str(self.os_root),
                               **environment)
        command = ["sh", str(SHELL_INSTALLER), *arguments]
        if script is not None:
            command = ["sh", "-s", "--", *arguments]
        return subprocess.run(command, env=env, input=script, capture_output=True, text=True,
                              timeout=60, cwd=self.temporary)

    def publish(self, version="1.0.0", **options):
        self.server.add_release(version)
        self.server.add_file(version, portable_name(version), portable_archive(version), **options)

    def assert_failed(self, result, message):
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn(message, result.stderr)

    def assert_nothing_installed(self):
        self.assertFalse(self.application.exists())
        self.assertFalse((self.prefix / "bin/automexia").exists())

    def test_newest_published_release_wins_by_number_not_by_text(self):
        self.server.add_release("9.0.0", draft=True)
        self.server.add_release("0.50.0", body="Withdrawn, do not install. Use 0.10.0-alpha.")
        for version in ("0.9.0", "0.10.0-alpha", "0.2.0"):
            self.server.add_release(version)
        for indent in (2, None):
            with self.subTest(indent=indent):
                self.server.indent = indent
                result = self.run_installer("--dry-run")
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIn("version: 0.10.0-alpha\n", result.stdout)

    def test_a_stable_release_is_newer_than_its_alpha(self):
        for version in ("1.0.0", "1.0.0-alpha"):
            self.server.add_release(version)
        self.assertIn("version: 1.0.0\n", self.run_installer("--dry-run").stdout)

    def test_portable_install_runs_and_uninstall_removes_only_its_own_files(self):
        self.publish()
        settings = self.home / ".config/automexia/config.toml"
        settings.parent.mkdir(parents=True)
        settings.write_text("keep = true\n", encoding="utf-8")

        result = self.run_installer()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("Checksum verified.", result.stdout)
        self.assertIn("only the checksum is checked", result.stderr)
        program = subprocess.run([self.prefix / "bin/automexia"], capture_output=True, text=True,
                                 timeout=10)
        self.assertEqual(program.stdout, "automexia 1.0.0\n")
        self.assertTrue((self.prefix / "bin/amx").is_symlink())
        entry = self.prefix / "share/applications/automexia-terminal.desktop"
        self.assertIn(f'Exec="{self.application}/automexia"\n', entry.read_text(encoding="utf-8"))

        upgraded = self.run_installer()
        self.assertEqual(upgraded.returncode, 0, upgraded.stderr)
        self.assertFalse(Path(f"{self.application}.old").exists())
        self.assertFalse(Path(f"{self.application}.new").exists())

        removed = self.run_installer("--uninstall")
        self.assertEqual(removed.returncode, 0, removed.stderr)
        self.assert_nothing_installed()
        self.assertFalse(entry.exists())
        self.assertFalse((self.prefix / "bin/amx").is_symlink())
        self.assertTrue(settings.is_file())

    def test_uninstall_gives_back_the_earlier_default_terminal_first(self):
        self.publish()
        self.assertEqual(self.run_installer().returncode, 0)
        asked = self.temporary / "asked"
        program = self.application / "automexia"
        program.write_text(f"#!/bin/sh\nprintf '%s\\n' \"$*\" >{shlex.quote(str(asked))}\n",
                           encoding="utf-8")

        removed = self.run_installer("--uninstall")

        self.assertEqual(removed.returncode, 0, removed.stderr)
        # Root has no default terminal of its own, so nothing is asked of it.
        if os.geteuid() == 0:
            self.assertFalse(asked.exists())
        else:
            self.assertEqual(asked.read_text(encoding="utf-8"), "default-terminal disable\n")
        self.assert_nothing_installed()

    def test_libraries_loaded_at_run_time_are_reported_when_missing(self):
        self.publish()
        self.fake_command("ldconfig", "printf '\\tlibX11.so.6 (libc6) => /lib/libX11.so.6\\n'\n")
        result = self.run_installer()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("libvulkan.so.1", result.stderr)
        self.assertIn("libxkbcommon-x11.so.0", result.stderr)
        self.assertNotIn("libX11.so.6", result.stderr)

    def test_a_changed_download_installs_nothing(self):
        self.publish(listed_digest="0" * 64)
        self.assert_failed(self.run_installer(), "does not match the release checksum")
        self.assert_nothing_installed()

    def test_a_package_missing_from_the_checksums_installs_nothing(self):
        self.server.add_release("1.0.0")
        self.server.add_file("1.0.0", "another-file", b"data")
        self.assert_failed(self.run_installer(), "does not list")
        self.assert_nothing_installed()

    def test_a_folder_or_command_it_did_not_create_is_left_alone(self):
        self.publish()
        self.application.mkdir(parents=True)
        (self.application / "mine").write_text("mine", encoding="utf-8")
        self.assert_failed(self.run_installer(), "was not created by this installer")
        self.assertEqual((self.application / "mine").read_text(encoding="utf-8"), "mine")

        shutil.rmtree(self.application)
        command = self.prefix / "bin/automexia"
        command.parent.mkdir(parents=True, exist_ok=True)
        command.write_text("mine", encoding="utf-8")
        result = self.run_installer()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("already exists and was left alone", result.stderr)
        self.assertEqual(command.read_text(encoding="utf-8"), "mine")
        self.run_installer("--uninstall")
        self.assertEqual(command.read_text(encoding="utf-8"), "mine")

    def test_the_signature_is_checked_with_the_pinned_release_key(self):
        self.publish()
        self.server.files["/download/v1.0.0/SHA256SUMS.minisig"] = b"signature"
        arguments = self.temporary / "minisign-arguments"
        self.fake_command("minisign", f"printf '%s\\n' \"$@\" >'{arguments}'\n")
        result = self.run_installer("--require-signature")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("Signature verified.", result.stdout)
        self.assertEqual(arguments.read_text(encoding="utf-8").split("\n")[:3],
                         ["-V", "-P", PUBLIC_KEY])

    def test_a_bad_or_uncheckable_signature_installs_nothing(self):
        self.publish()
        self.assert_failed(self.run_installer("--require-signature"), "minisign is not installed")
        self.server.files["/download/v1.0.0/SHA256SUMS.minisig"] = b"signature"
        self.fake_command("minisign", "exit 1\n")
        self.assert_failed(self.run_installer(), "signature does not verify")
        self.assert_nothing_installed()

    def test_a_partly_downloaded_script_does_nothing(self):
        self.publish()
        source = SHELL_INSTALLER.read_text(encoding="utf-8")
        cuts = [len(source) * part // 20 for part in range(1, 20)]
        cuts += range(len(source) - 16, len(source) - 1)
        for cut in cuts:
            with self.subTest(cut=cut):
                self.run_installer(script=source[:cut])
                self.assertEqual(self.server.requests, [])
                self.assert_nothing_installed()

    def test_unsupported_systems_are_refused_before_any_download(self):
        cases = (
            ("getconf", "echo 'glibc 2.31'\n", "need glibc 2.35 or newer"),
            ("getconf", "exit 1\n", "musl systems such as Alpine"),
            ("uname", '[ "$1" = -s ] && echo Linux || echo riscv64\n', "no published package"),
        )
        for name, script, message in cases:
            with self.subTest(message=message):
                self.fake_command(name, script)
                self.assert_failed(self.run_installer(), message)
                (self.fake / name).unlink()
        (self.os_root / "etc").mkdir()
        (self.os_root / "etc/NIXOS").touch()
        self.assert_failed(self.run_installer(), "NixOS cannot run")
        self.assertEqual(self.server.requests, [])

    def test_the_package_manager_decides_the_method_and_published_names_are_used(self):
        self.server.add_release("1.0.0")
        published = downloads.package_names("1.0.0").values()
        self.fake_command("sudo", "exit 1\n")
        for managers, method in (((), "portable"), (("apt-get", "dpkg"), "deb"),
                                 (("dnf",), "rpm"), (("zypper",), "rpm")):
            for manager in managers:
                self.fake_command(manager, "exit 1\n")
            for machine in ("x86_64", "aarch64"):
                with self.subTest(method=method, machine=machine, managers=managers):
                    self.fake_command("uname", f'[ "$1" = -s ] && echo Linux || echo {machine}\n')
                    result = self.run_installer("--dry-run")
                    self.assertEqual(result.returncode, 0, result.stderr)
                    self.assertIn(f"method: {method}\n", result.stdout)
                    asset = re.search(r"^asset: (.+)$", result.stdout, re.MULTILINE).group(1)
                    self.assertIn(asset, published)
            for manager in managers:
                (self.fake / manager).unlink()

    def test_read_only_system_uses_the_portable_package(self):
        self.server.add_release("1.0.0")
        for manager in ("apt-get", "dpkg", "sudo"):
            self.fake_command(manager, "exit 1\n")
        (self.os_root / "run").mkdir()
        (self.os_root / "run/ostree-booted").touch()
        result = self.run_installer("--dry-run")
        self.assertIn("method: portable\n", result.stdout)

    def test_unusable_options_are_refused(self):
        for arguments, message in (
            (("--version", "1.0"), "a version looks like"),
            (("--version", "1.0.0;true"), "a version looks like"),
            (("--method", "snap"), "--method must be"),
            (("--prefix", "relative"), "absolute path"),
            (("--uninstall", "--dry-run"), "cannot be combined"),
            (("--unknown",), "unknown option"),
        ):
            with self.subTest(arguments=arguments):
                self.assert_failed(self.run_installer(*arguments), message)
        self.assertEqual(self.server.requests, [])


@unittest.skipUnless(shutil.which("pwsh"), "PowerShell is not installed")
class PowerShellInstallerTests(InstallerCase):
    """Cover the parts that run anywhere; Windows runners install for real."""

    def run_installer(self, *arguments):
        env = self.environment(f"{self.fake}{os.pathsep}{os.environ.get('PATH', '')}",
                               OS="Windows_NT", PROCESSOR_ARCHITECTURE="AMD64")
        for name in ("SYSTEMROOT", "TEMP", "TMP"):
            if name in os.environ:
                env[name] = os.environ[name]
        # Print the message alone: the console's error view wraps long ones.
        path = str(POWERSHELL_INSTALLER).replace("'", "''")
        command = (f"try {{ & '{path}' {' '.join(arguments)} }} "
                   "catch { [Console]::Out.WriteLine('error: ' + $_.Exception.Message); exit 1 }")
        return subprocess.run([shutil.which("pwsh"), "-NoProfile", "-NonInteractive", "-Command", command],
                              env=env, capture_output=True, text=True, timeout=180)

    def test_newest_published_release_and_published_names(self):
        self.server.add_release("9.0.0", draft=True)
        self.server.add_release("0.50.0", body="Withdrawn, do not install.")
        for version in ("0.9.0", "0.10.0-alpha", "0.2.0"):
            self.server.add_release(version)
        published = downloads.package_names("0.10.0-alpha").values()
        for arguments, method in (((), "msi"), (("-Portable",), "portable")):
            with self.subTest(method=method):
                result = self.run_installer("-DryRun", *arguments)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIn("version: 0.10.0-alpha", result.stdout)
                self.assertIn(f"method: {method}", result.stdout)
                asset = re.search(r"asset: (\S+)", result.stdout).group(1)
                self.assertIn(asset, published)

    def test_a_changed_download_stops_before_installing(self):
        name = "automexia-1.0.0-windows-x64-installer.msi"
        self.server.add_release("1.0.0")
        self.server.add_file("1.0.0", name, b"changed", listed_digest="0" * 64)
        self.server.files["/download/v1.0.0/SHA256SUMS.minisig"] = b"signature"
        # Stands in for a host copy of minisign, which would reject the fixture first.
        minisign = self.fake / "minisign"
        minisign.write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")
        minisign.chmod(0o755)
        result = self.run_installer()
        self.assertEqual(result.returncode, 1, result.stdout)
        self.assertIn("does not match the release checksum", result.stdout)
        self.assertNotIn("Starting Windows Installer", result.stdout)


class InstallerContractTests(unittest.TestCase):
    def test_both_installers_pin_the_release_signing_key(self):
        for installer in (SHELL_INSTALLER, POWERSHELL_INSTALLER):
            with self.subTest(installer=installer.name):
                keys = re.findall(r"RW[A-Za-z0-9+/]{54}", installer.read_text(encoding="utf-8"))
                self.assertEqual(keys, [PUBLIC_KEY])

    def test_scripts_are_plain_text_that_every_shell_reads_alike(self):
        for installer in (SHELL_INSTALLER, POWERSHELL_INSTALLER):
            with self.subTest(installer=installer.name):
                data = installer.read_bytes()
                data.decode("ascii")
                self.assertNotIn(b"\r", data)


if __name__ == "__main__":
    unittest.main()
