"""Check the package registry manifests rendered from a release."""
import contextlib
import hashlib
import io
import json
from pathlib import Path
import re
import subprocess
import tempfile
import unittest
from unittest import mock

import yaml

import package_channels as channels
from check_public_release_metadata import PUBLIC_KEY
from release_downloads import package_names


VERSION = "1.2.3-alpha"
CODES = {
    "x64": {"ProductCode": "{11111111-2222-3333-4444-555555555555}",
            "UpgradeCode": "{66666666-7777-8888-9999-AAAAAAAAAAAA}"},
    "arm64": {"ProductCode": "{BBBBBBBB-CCCC-DDDD-EEEE-FFFFFFFFFFFF}",
              "UpgradeCode": "{01234567-89AB-CDEF-0123-456789ABCDEF}"},
}


def properties(path):
    arch = "arm64" if "arm64" in path.name else "x64"
    return {"ProductName": "Automexia Terminal", "Manufacturer": "Automexia Contributors",
            "ProductVersion": "1.2.3", **CODES[arch]}


class PackageChannelTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.assets = Path(temporary.name) / "assets"
        self.output = Path(temporary.name) / "output"
        self.assets.mkdir()
        self.digests = {}
        for name in package_names(VERSION).values():
            data = name.encode()
            self.digests[name] = hashlib.sha256(data).hexdigest()
            if name.endswith(".msi"):
                (self.assets / name).write_bytes(data)
        self.write_sums()
        (self.assets / "SHA256SUMS.minisig").write_bytes(b"signature")
        self.verified = []

    def write_sums(self):
        lines = "".join(f"{digest}  {name}\n" for name, digest in self.digests.items())
        (self.assets / "SHA256SUMS").write_text(lines, encoding="ascii")

    def release(self, **options):
        options.setdefault("verify", lambda *paths: self.verified.append(paths))
        options.setdefault("properties", properties)
        return channels.Release(VERSION, self.assets, **options)

    def url(self, slot):
        return ("https://github.com/AmjedAllaya/automexia/releases/download/"
                f"v{VERSION}/{package_names(VERSION)[slot]}")

    def digest(self, slot):
        return self.digests[package_names(VERSION)[slot]]

    def test_signature_is_checked_before_the_checksums_are_used(self):
        self.release()
        self.assertEqual(self.verified, [(self.assets / "SHA256SUMS", self.assets / "SHA256SUMS.minisig")])

        def reject(*paths):
            raise subprocess.CalledProcessError(1, "minisign")

        with self.assertRaises(subprocess.CalledProcessError):
            self.release(verify=reject)

    def test_minisign_is_given_the_pinned_release_key(self):
        with mock.patch.object(channels.subprocess, "run") as run:
            channels.verify_signature(Path("sums"), Path("signature"))
        command = run.call_args.args[0]
        self.assertEqual(command[0], "minisign")
        self.assertEqual(command[command.index("-P") + 1], PUBLIC_KEY)
        self.assertTrue(run.call_args.kwargs["check"])

    def test_winget_manifests_name_each_installer(self):
        documents = channels.winget_manifests(self.release())
        folder = f"winget/manifests/a/AmjedAllaya/Automexia/{VERSION}"
        parsed = {name.removeprefix(folder + "/"): yaml.safe_load(text) for name, text in documents.items()}
        self.assertEqual(set(parsed), {"AmjedAllaya.Automexia.yaml", "AmjedAllaya.Automexia.installer.yaml",
                                       "AmjedAllaya.Automexia.locale.en-US.yaml"})
        for document in parsed.values():
            self.assertEqual(document["PackageIdentifier"], "AmjedAllaya.Automexia")
            self.assertEqual(document["PackageVersion"], VERSION)
        installer = parsed["AmjedAllaya.Automexia.installer.yaml"]
        for entry, arch, slot in zip(installer["Installers"], ("x64", "arm64"),
                                     ("Windows x64 MSI", "Windows ARM64 MSI"), strict=True):
            self.assertEqual(entry["Architecture"], arch)
            self.assertEqual(entry["InstallerUrl"], self.url(slot))
            self.assertEqual(entry["InstallerSha256"], self.digest(slot).upper())
            self.assertEqual(entry["ProductCode"], CODES[arch]["ProductCode"])
            listed = entry["AppsAndFeaturesEntries"][0]
            # Windows records the numeric version, which winget compares on upgrade.
            self.assertEqual(listed["DisplayVersion"], "1.2.3")
            self.assertEqual(listed["UpgradeCode"], CODES[arch]["UpgradeCode"])

    def test_homebrew_scoop_and_arch_use_the_published_files(self):
        release = self.release()
        cask = channels.homebrew_cask(release)["homebrew/Casks/automexia.rb"]
        self.assertIn(f'sha256 "{self.digest("macOS Universal DMG")}"', cask)
        url = re.search(r'url "([^"]+)"', cask).group(1).replace("#{version}", VERSION)
        self.assertEqual(url, self.url("macOS Universal DMG"))
        self.assertIn("\n  auto_updates true\n", cask)

        scoop = json.loads(channels.scoop_manifest(release)["scoop/bucket/automexia.json"])
        for key, slot in (("64bit", "Windows x64 ZIP"), ("arm64", "Windows ARM64 ZIP")):
            self.assertEqual(scoop["architecture"][key], {"url": self.url(slot), "hash": self.digest(slot)})
        self.assertIn("install-receipt.json", scoop["post_install"])

        documents = channels.aur_package(release)
        build = documents["aur/automexia-bin/PKGBUILD"]
        info = documents["aur/automexia-bin/.SRCINFO"]
        # pacman orders "1.2.3alpha" before "1.2.3"; a hyphen is not allowed.
        self.assertIn("\npkgver=1.2.3alpha\n", build)
        self.assertIn("\tpkgver = 1.2.3alpha\n", info)
        # pacman owns updates, so nothing that lets the copy update itself is kept.
        for removed in ("install-receipt.json", "automexia-update-helper", ".policy"):
            self.assertIn(removed, build)
        for machine, slot in (("x86_64", "Linux x64 DEB"), ("aarch64", "Linux ARM64 DEB")):
            source = f"automexia-1.2.3alpha-{machine}.deb::{self.url(slot)}"
            self.assertIn(f"source_{machine}=('{source}')", build)
            self.assertIn(f"\tsource_{machine} = {source}\n", info)
            self.assertIn(f"sha256sums_{machine}=('{self.digest(slot)}')", build)
            self.assertIn(f"\tsha256sums_{machine} = {self.digest(slot)}\n", info)

    def test_incomplete_or_changed_releases_are_refused(self):
        first_msi = package_names(VERSION)["Windows x64 MSI"]
        (self.assets / first_msi).write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "does not match SHA256SUMS"):
            self.release()
        (self.assets / first_msi).write_bytes(first_msi.encode())

        del self.digests[package_names(VERSION)["macOS Universal DMG"]]
        self.write_sums()
        with self.assertRaisesRegex(ValueError, "does not list"):
            self.release()

    def test_malformed_checksum_files_are_refused(self):
        digest = "a" * 64
        for text in (f"{digest}  ../escape\n", f"{digest}  name\n{digest}  name\n",
                     "short  name\n", f"{digest}  name with space\n"):
            with self.subTest(text=text), self.assertRaisesRegex(ValueError, "malformed or repeated"):
                channels.parse_checksums(text)
        (self.assets / "SHA256SUMS").write_bytes(b"a" * (channels.MAX_SUMS_BYTES + 1))
        with self.assertRaisesRegex(ValueError, "size limit"):
            self.release()

    def test_an_installer_for_something_else_is_refused(self):
        for key, value, message in (
            ("ProductName", "Other", "another product"),
            ("Manufacturer", "Other", "another product"),
            ("ProductVersion", "9.9.9", "another version"),
            ("ProductCode", "not-a-code", "product and upgrade codes"),
            ("UpgradeCode", "", "product and upgrade codes"),
        ):
            with self.subTest(key=key), self.assertRaisesRegex(ValueError, message):
                self.release(properties=lambda path: {**properties(path), key: value})

    def test_msi_properties_are_read_from_the_property_table(self):
        table = b"Property\tValue\r\ns72\tl0\r\nProperty\tProperty\r\nProductName\tAutomexia Terminal\r\n"
        with mock.patch.object(channels.subprocess, "run",
                               return_value=subprocess.CompletedProcess([], 0, table)):
            self.assertEqual(channels.msi_properties(Path("x.msi"))["ProductName"], "Automexia Terminal")

    def test_command_writes_every_channel_or_nothing(self):
        arguments = ["--version", VERSION, "--assets", str(self.assets), "--output", str(self.output)]
        with mock.patch.object(channels, "Release", side_effect=ValueError("unusable")):
            with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                channels.main(arguments)
        self.assertFalse(self.output.exists())

        release = self.release()
        printed = io.StringIO()
        with mock.patch.object(channels, "Release", return_value=release):
            with contextlib.redirect_stdout(printed):
                channels.main(arguments)
        written = sorted(path.relative_to(self.output).as_posix()
                         for path in self.output.rglob("*") if path.is_file())
        self.assertEqual(written, printed.getvalue().split())
        self.assertEqual(len(written), 7)


if __name__ == "__main__":
    unittest.main()
