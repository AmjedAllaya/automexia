"""Keep runtime companions reachable in each declarative package format."""

import json
from pathlib import Path
import re
import tomllib
import unittest
import xml.etree.ElementTree as ET

import yaml
from source_map import SourceTree


ROOT = SourceTree.at(Path(__file__).resolve().parents[2])
RUNTIME_BINARIES = ("automexia", "amx", "automexia-suggestion-helper", "automexia-ssh-helper",
                    "automexia-update-helper")


class PackageContentsTests(unittest.TestCase):
    def test_windows_installers_include_the_exact_vendor_layout(self):
        for name, namespace, source in (
            ("automexia.wxs", "http://schemas.microsoft.com/wix/2006/wi", "$(env.CARGO_PACKAGER_AUTOMEXIA_CONPTY_ROOT)"),
            ("automexia-arm64.wxs", "http://wixtoolset.org/schemas/v4/wxs", "$(var.ConptyRuntimeRoot)"),
        ):
            with self.subTest(installer=name):
                document = ET.parse(ROOT / "packaging/windows" / name)
                ns = {"w": namespace}
                components = document.findall(".//w:Component", ns)
                references = [item.attrib["Id"] for item in document.findall(".//w:ComponentRef", ns)]
                for relative in ("conpty.dll", "x64\\OpenConsole.exe", "arm64\\OpenConsole.exe"):
                    matches = [(component, file) for component in components
                               for file in component.findall("w:File", ns)
                               if file.attrib.get("Source") == source + "\\" + relative]
                    self.assertEqual(len(matches), 1, relative)
                    self.assertEqual(references.count(matches[0][0].attrib["Id"]), 1)
                root = document.find(".//w:DirectoryRef[@Id='INSTALLDIR']", ns)
                if root is None:
                    root = document.find(".//w:Directory[@Id='INSTALLFOLDER']", ns)
                self.assertIsNotNone(root)
                for arch in ("x64", "arm64"):
                    self.assertIsNotNone(root.find(f"w:Directory[@Name='{arch}']/w:Component/w:File[@Name='OpenConsole.exe']", ns))
                self.assertIsNone(root.find("w:Component/w:File[@Name='OpenConsole.exe']", ns))

    def test_release_trust_expects_the_receipt_the_portable_zip_carries(self):
        script = (ROOT / "tools/ci/test_release_trust_windows.ps1").read_text(encoding="utf-8")
        listed = re.search(r"\$expectedFiles\s*=\s*@\((.*?)\n\s*\)", script, re.DOTALL)
        self.assertIsNotNone(listed)
        writer = (ROOT / "tools/xtask/src/install_receipt.rs").read_text(encoding="utf-8")
        name = re.search(r'staging\.join\("([^"]+)"\)', writer).group(1)
        self.assertIn(f"'{name}'", listed.group(1))

    def test_windows_installers_carry_the_receipt_of_their_architecture(self):
        for name, namespace, source, arch in (
            ("automexia.wxs", "http://schemas.microsoft.com/wix/2006/wi",
             "$(env.CARGO_PACKAGER_AUTOMEXIA_RECEIPT)", "x64"),
            ("automexia-arm64.wxs", "http://wixtoolset.org/schemas/v4/wxs",
             "$(var.InstallReceiptPath)", "arm64"),
        ):
            with self.subTest(installer=name):
                document = ET.parse(ROOT / "packaging/windows" / name)
                ns = {"w": namespace}
                matches = [(component, file)
                           for component in document.findall(".//w:Component", ns)
                           for file in component.findall("w:File", ns)
                           if file.attrib.get("Name") == "install-receipt.json"]
                self.assertEqual(len(matches), 1)
                component, file = matches[0]
                self.assertEqual(file.attrib["Source"], source)
                references = [item.attrib["Id"]
                              for item in document.findall(".//w:ComponentRef", ns)]
                self.assertEqual(references.count(component.attrib["Id"]), 1)
                receipt = ROOT / "packaging/windows" / f"install-receipt-{arch}.json"
                self.assertEqual(json.loads(receipt.read_text(encoding="utf-8")),
                                 {"schema": 1, "package": "windows-msi", "arch": arch})
        # The packager that builds the x64 installer is told where its receipt is,
        # and the ARM64 build is given its own.
        packager = (ROOT / "tools/ci/release_identity.py").read_text(encoding="utf-8")
        self.assertIn('"install-receipt-x64.json"', packager)
        arm64 = (ROOT / "tools/xtask/src/windows_package.rs").read_text(encoding="utf-8")
        self.assertIn('"packaging/windows/install-receipt-arm64.json"', arm64)

    def test_windows_installers_register_one_sign_in_warm_up(self):
        source = (ROOT / "apps/automexia-terminal/src/automexia/wsl/keep_warm.rs").read_text(encoding="utf-8")
        match = re.search(r'pub const WARM_UP_FLAG: &str = "([^"]+)";', source)
        self.assertIsNotNone(match)
        flag = match.group(1)
        for name, namespace, executable in (
            ("automexia.wxs", "http://schemas.microsoft.com/wix/2006/wi", "[!Path]"),
            ("automexia-arm64.wxs", "http://wixtoolset.org/schemas/v4/wxs", "[#AutomexiaExecutable]"),
        ):
            with self.subTest(installer=name):
                document = ET.parse(ROOT / "packaging/windows" / name)
                ns = {"w": namespace}
                references = [item.attrib["Id"] for item in document.findall(".//w:ComponentRef", ns)]
                entries = [(component, value) for component in document.findall(".//w:Component", ns)
                           for value in component.iter(f"{{{namespace}}}RegistryValue")
                           if value.attrib.get("Key", "").lower()
                           == "software\\microsoft\\windows\\currentversion\\run"]
                self.assertEqual(len(entries), 1)
                component, value = entries[0]
                # Per machine, so uninstall removes it for everyone; each
                # person's warm-up decides for itself whether to run.
                self.assertEqual(value.attrib["Root"], "HKLM")
                self.assertEqual(value.attrib["Type"], "string")
                self.assertEqual(value.attrib["Value"], f'"{executable}" {flag}')
                self.assertEqual(references.count(component.attrib["Id"]), 1)

    def test_arm64_msi_has_complete_shell_tree_and_repairable_components(self):
        document = ET.parse(ROOT / "packaging/windows/automexia-arm64.wxs")
        ns = {"w": "http://wixtoolset.org/schemas/v4/wxs"}
        components = document.findall(".//w:Component", ns)
        references = [entry.attrib["Id"] for entry in document.findall(".//w:Feature/w:ComponentRef", ns)]
        self.assertEqual(len(references), len(set(references)))
        self.assertCountEqual(references, [entry.attrib["Id"] for entry in components])
        for component in components:
            files = component.findall("w:File", ns)
            with self.subTest(component=component.attrib["Id"]):
                self.assertEqual(component.attrib["Guid"], "*")
                # Automatic GUIDs require a single unversioned key-path file.
                self.assertEqual(len(files), 1)
                self.assertEqual(files[0].attrib.get("KeyPath"), "yes")
        prefix = "$(var.ShellIntegrationRoot)\\"
        files = document.findall(".//w:File", ns)
        shipped = [entry.attrib["Source"][len(prefix):].replace("\\", "/")
                   for entry in files if entry.attrib["Source"].startswith(prefix)]
        expected = [path.relative_to(ROOT / "shell-integration").as_posix()
                    for path in (ROOT / "shell-integration").rglob("*") if path.is_file()]
        self.assertCountEqual(shipped, expected)
        self.assertIn("zsh/session/.zshenv", shipped)
        self.assertIn("posix/automexia-os.sh", shipped)

    def test_wix3_fragment_compiles_with_the_packager_isolated_environment(self):
        import os
        import shutil
        import subprocess
        import tempfile
        executable = shutil.which("candle.exe")
        if executable is None and os.name == "nt":
            cached = Path(os.environ.get("LOCALAPPDATA", "")) / ".cargo-packager/WixTools/candle.exe"
            executable = str(cached) if cached.is_file() else None
        if executable is None:
            self.skipTest("WiX 3 unavailable; native release packaging compiles the fragment")
        with tempfile.TemporaryDirectory(prefix="automexia-wix-compiler-") as directory:
            root = Path(directory)
            env = {key: value for key, value in os.environ.items()
                   if key.upper() in ("SYSTEMROOT", "TMP", "TEMP")}
            env["CARGO_PACKAGER_AUTOMEXIA_CONPTY_ROOT"] = str(root / "vendor runtime")
            env["CARGO_PACKAGER_AUTOMEXIA_EDITOR_ROOT"] = str(root / "editor runtime")
            env["CARGO_PACKAGER_AUTOMEXIA_RECEIPT"] = str(root / "install-receipt.json")
            output = root / "fragment.wixobj"
            result = subprocess.run([executable, "-arch", "x64", "-out", str(output),
                                     str(ROOT / "packaging/windows/automexia.wxs")],
                                    env=env, capture_output=True, text=True, timeout=30)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertTrue(output.is_file())

    def test_cargo_packager_declares_each_runtime_binary_once(self):
        manifest = tomllib.loads(
            (ROOT / "apps/automexia-terminal/Cargo.toml").read_text(encoding="utf-8")
        )
        self.assertEqual(manifest["package"]["metadata"]["packager"]["homepage"], "https://github.com/AmjedAllaya/automexia")
        binaries = manifest["package"]["metadata"]["packager"]["binaries"]
        self.assertCountEqual([entry["path"] for entry in binaries], RUNTIME_BINARIES)
        self.assertEqual(
            [entry["path"] for entry in binaries if entry.get("main")], ["automexia"]
        )

    def test_linux_installs_each_runtime_binary_as_executable(self):
        package = yaml.safe_load(
            (ROOT / "packaging/linux/nfpm.yaml").read_text(encoding="utf-8")
        )
        sources = (
            "${AUTOMEXIA_BINARY}",
            "${AUTOMEXIA_CLI_BINARY}",
            "${AUTOMEXIA_SUGGESTION_HELPER_BINARY}",
            "${AUTOMEXIA_SSH_HELPER_BINARY}",
            "${AUTOMEXIA_UPDATE_HELPER_BINARY}",
        )
        self.assertEqual(len(sources), len(RUNTIME_BINARIES))
        for name, source in zip(RUNTIME_BINARIES, sources):
            with self.subTest(binary=name):
                matches = [
                    entry for entry in package["contents"]
                    if entry.get("dst") == f"/usr/bin/{name}"
                ]
                self.assertEqual(len(matches), 1)
                self.assertEqual(matches[0]["src"], source)
                self.assertIs(matches[0]["expand"], True)
                self.assertEqual(matches[0]["file_info"]["mode"], 0o755)

    def test_linux_packages_say_what_they_are_and_name_the_approval(self):
        package = yaml.safe_load(
            (ROOT / "packaging/linux/nfpm.yaml").read_text(encoding="utf-8")
        )
        receipts = {
            entry["packager"]: entry["src"] for entry in package["contents"]
            if entry.get("dst") == "/usr/share/automexia/install-receipt.json"
        }
        self.assertEqual(receipts, {
            "deb": "${AUTOMEXIA_DEB_RECEIPT}", "rpm": "${AUTOMEXIA_RPM_RECEIPT}",
        })
        policy = "io.github.AmjedAllaya.AutomexiaTerminal.policy"
        entries = [
            entry for entry in package["contents"]
            if entry.get("dst") == "/usr/share/polkit-1/actions/" + policy
        ]
        self.assertEqual([entry["src"] for entry in entries], ["packaging/linux/" + policy])
        action = ET.parse(ROOT / "packaging/linux" / policy).getroot().find("action")
        annotations = {entry.attrib["key"]: entry.text for entry in action.findall("annotate")}
        # The approval is for one command of one program, asked for every time.
        self.assertEqual(annotations, {
            "org.freedesktop.policykit.exec.path": "/usr/bin/automexia-update-helper",
            "org.freedesktop.policykit.exec.argv1": "install-system",
        })
        self.assertEqual([entry.text for entry in action.find("defaults")], ["auth_admin"] * 3)

    def test_arm64_msi_references_each_companion_component(self):
        document = ET.parse(ROOT / "packaging/windows/automexia-arm64.wxs")
        ns = {"w": "http://wixtoolset.org/schemas/v4/wxs"}
        references = [entry.attrib["Id"] for entry in document.findall(".//w:Feature/w:ComponentRef", ns)]
        sources = ("BinaryPath", "CliBinaryPath", "SuggestionHelperPath", "SshHelperPath",
                   "UpdateHelperPath")
        self.assertEqual(len(sources), len(RUNTIME_BINARIES))
        for name, source in zip(RUNTIME_BINARIES, sources):
            with self.subTest(binary=name):
                components = [
                    entry for entry in document.findall(".//w:Component", ns)
                    if any(file.attrib.get("Name") == f"{name}.exe" for file in entry.findall("w:File", ns))
                ]
                self.assertEqual(len(components), 1)
                component = components[0]
                self.assertEqual(component.attrib["Bitness"], "always64")
                self.assertEqual(references.count(component.attrib["Id"]), 1)
                file = component.find("w:File", ns)
                self.assertEqual(file.attrib["Source"], f"$(var.{source})")
                self.assertEqual(file.attrib["KeyPath"], "yes")


if __name__ == "__main__":
    unittest.main()
