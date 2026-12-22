#!/usr/bin/env python3
"""The upgrade gate: package verification, safe extraction, and the round trip with fake releases."""

from __future__ import annotations

import contextlib
import hashlib
import io
import json
import sys
import tarfile
import tempfile
import unittest
import zipfile
from pathlib import Path

import config_roundtrip as gate

COMMIT = "c" * 40
PREVIOUS, CANDIDATE = "1.4.8-alpha", "1.4.9-alpha"
COMPAT = {"schema": 1, "previous_release": None, "downgrade_breaks": None, "removed_settings": []}


def names(version: str) -> dict[str, str]:
    return {"linux-x64": f"automexia-{version}-linux-x64-portable.tar.gz",
            "windows-x64": f"automexia-{version}-windows-x64-portable.zip",
            "macos": f"automexia-{version}-macos-apple-silicon-and-intel.dmg"}


def tar_package(path: Path, members: dict[str, bytes], link: str | None = None) -> None:
    with tarfile.open(path, "w:gz") as archive:
        for name, content in members.items():
            information = tarfile.TarInfo(name)
            information.size = len(content)
            information.mode = 0o755 if name.endswith("automexia") else 0o644
            archive.addfile(information, io.BytesIO(content))
        if link:
            information = tarfile.TarInfo(link)
            information.type = tarfile.SYMTYPE
            information.linkname = "/etc/passwd"
            archive.addfile(information)


def zip_package(path: Path, members: dict[str, bytes]) -> None:
    with zipfile.ZipFile(path, "w") as archive:
        for name, content in members.items():
            archive.writestr(name, content)


def release_directory(directory: Path, version: str) -> Path:
    directory.mkdir(parents=True, exist_ok=True)
    package = names(version)
    tar_package(directory / package["linux-x64"], {"automexia": b"linux " + version.encode()})
    zip_package(directory / package["windows-x64"], {"automexia.exe": b"windows " + version.encode()})
    (directory / package["macos"]).write_bytes(b"disk image " + version.encode())
    write_sums(directory)
    return directory


def write_sums(directory: Path) -> None:
    lines = [f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.name}\n"
             for path in sorted(directory.iterdir()) if path.name != "SHA256SUMS"]
    (directory / "SHA256SUMS").write_text("".join(lines), encoding="utf-8")


class FakeReleases:
    """Both releases' executables and the macOS disk image tool, told apart by their paths."""

    def __init__(self) -> None:
        self.calls: list[list[str]] = []
        self.environments: list[dict[str, str]] = []
        self.previous_has_check = True
        # (release, file name) -> (exit status, output of `config check`)
        self.checks: dict[tuple[str, str], tuple[int, str]] = {}
        self.writes_fail: set[str] = set()

    def __call__(self, argv, environment):
        argv = list(argv)
        self.calls.append(argv)
        self.environments.append(dict(environment))
        if argv[0] == "hdiutil":
            if argv[1] == "attach":
                mountpoint = Path(argv[argv.index("-mountpoint") + 1])
                application = mountpoint / "Automexia Terminal.app/Contents/MacOS"
                application.mkdir(parents=True)
                (application / "automexia").write_bytes(b"mac")
            return 0, ""
        release = "previous" if "previous" in Path(argv[0]).parts else "candidate"
        arguments = argv[1:]
        if arguments[0] == "--write-config":
            if release in self.writes_fail:
                return 1, "disk full"
            Path(arguments[1]).write_text(f"# starter of the {release} release\n", encoding="utf-8")
            return 0, "Configuration file created."
        if arguments[:2] != ["config", "check"]:
            raise AssertionError(f"unexpected call: {arguments}")
        if release == "previous" and not self.previous_has_check:
            return 2, "error: unrecognized subcommand 'config'"
        if arguments[2] == "--help":
            return 0, "Usage"
        return self.checks.get((release, Path(arguments[2]).name), (0, "Result: Automexia loads this file."))


class Prepared(unittest.TestCase):
    def setUp(self) -> None:
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.previous = release_directory(self.root / "previous-assets", PREVIOUS)
        self.candidate = release_directory(self.root / "candidate-assets", CANDIDATE)
        self.fixture = self.root / "old-maximal.toml"
        self.fixture.write_text("copy-on-select = true\n", encoding="utf-8")
        self.current = self.root / "maximal.toml"
        self.current.write_text("copy-on-select = true\n", encoding="utf-8")
        self.compat = self.root / "compat.json"
        self.compat.write_text(json.dumps(COMPAT), encoding="utf-8")
        self.verified: list[Path] = []

    def prepare(self, fixture: bool = True) -> Path:
        out = self.root / f"inputs-{len(list(self.root.glob('inputs-*')))}"
        out.mkdir()
        gate.prepare(self.previous, PREVIOUS, self.candidate, CANDIDATE, COMMIT, out,
                     self.fixture if fixture else None, verify=self.verified.append)
        return out

    def declare(self, **values) -> None:
        declared = {**COMPAT, "previous_release": PREVIOUS, **values}
        self.compat.write_text(json.dumps(declared), encoding="utf-8")

    def run_platform(self, fakes: FakeReleases, platform: str = "linux-x64", fixture: bool = True,
                     mode: str = "block") -> dict:
        return gate.run_platform(self.prepare(fixture), platform, self.compat, self.current, mode, fakes)

    @staticmethod
    def states(result: dict) -> dict[str, str]:
        return {check["name"]: check["state"] for check in result["checks"]}


class InputTests(Prepared):
    def test_prepare_lays_out_both_releases_for_every_platform(self) -> None:
        out = self.prepare()
        inputs = json.loads((out / "inputs.json").read_text(encoding="utf-8"))
        self.assertEqual(self.verified, [self.previous])
        self.assertEqual(sorted(inputs["platforms"]), ["linux-x64", "macos", "windows-x64"])
        for platform, entry in inputs["platforms"].items():
            self.assertEqual(entry["previous"], names(PREVIOUS)[platform])
            self.assertEqual(entry["candidate"], names(CANDIDATE)[platform])
            self.assertTrue((out / platform / "candidate" / entry["candidate"]).is_file())
        self.assertTrue(inputs["previous_fixture"])
        self.assertTrue((out / "previous-maximal.toml").is_file())
        self.assertFalse(json.loads((self.prepare(False) / "inputs.json").read_text())["previous_fixture"])

    def test_prepare_stops_on_a_signature_that_does_not_verify(self) -> None:
        def refuse(_directory: Path) -> None:
            raise gate.RoundTripError("bad signature")

        out = self.root / "out"
        with self.assertRaisesRegex(gate.RoundTripError, "bad signature"):
            gate.prepare(self.previous, PREVIOUS, self.candidate, CANDIDATE, COMMIT, out, verify=refuse)
        self.assertFalse(out.exists())

    def test_prepare_rejects_a_version_or_commit_that_is_neither(self) -> None:
        for previous, commit in (("latest", COMMIT), (PREVIOUS, "abc")):
            with self.assertRaises(gate.RoundTripError):
                gate.prepare(self.previous, previous, self.candidate, CANDIDATE, commit, self.root / "out",
                             verify=self.verified.append)

    def test_a_package_that_does_not_match_its_checksum_is_refused(self) -> None:
        (self.candidate / names(CANDIDATE)["linux-x64"]).write_bytes(b"changed")
        with self.assertRaisesRegex(gate.RoundTripError, "does not match SHA256SUMS"):
            gate.select_package(self.candidate, CANDIDATE, "linux-x64")

    def test_a_missing_package_is_refused(self) -> None:
        (self.candidate / names(CANDIDATE)["macos"]).unlink()
        with self.assertRaisesRegex(gate.RoundTripError, "found 0"):
            gate.select_package(self.candidate, CANDIDATE, "macos")

    def test_a_checksum_file_must_be_one_hash_and_name_a_line(self) -> None:
        sums = self.candidate / "SHA256SUMS"
        good = f"{'a' * 64}  file.zip\n"
        for bad in ("nonsense\n", f"{'a' * 64}  ../file\n", good + good):
            sums.write_text(bad, encoding="utf-8")
            with self.assertRaises(gate.RoundTripError):
                gate.checksums(self.candidate)
        sums.write_text(good + f"{'b' * 64} *other.zip\n", encoding="utf-8")
        self.assertEqual(gate.checksums(self.candidate), {"file.zip": "a" * 64, "other.zip": "b" * 64})

    def test_the_signature_is_checked_with_the_published_key(self) -> None:
        calls = []

        def accept(argv, _environment):
            calls.append(list(argv))
            return 0, ""

        gate.verify_signature(self.previous, accept)
        self.assertEqual(calls[0][:4], ["minisign", "-V", "-P", gate.PUBLIC_KEY])
        with self.assertRaisesRegex(gate.RoundTripError, "does not verify"):
            gate.verify_signature(self.previous, lambda _argv, _environment: (1, "Signature verification failed"))

    def test_compat_holds_exactly_the_declared_fields(self) -> None:
        path = self.root / "compat.json"
        valid = {"schema": 1, "previous_release": PREVIOUS,
                 "downgrade_breaks": "Older releases cannot read the new list.",
                 "removed_settings": ["window.old"]}
        path.write_text(json.dumps(valid), encoding="utf-8")
        self.assertEqual(gate.load_compat(path), valid)
        for change in ({"extra": 1}, {"schema": 2}, {"downgrade_breaks": "two\nlines"},
                       {"downgrade_breaks": ""}, {"removed_settings": [""]}, {"removed_settings": "x"},
                       {"previous_release": None}, {"previous_release": "latest"}):
            path.write_text(json.dumps({**valid, **change}), encoding="utf-8")
            with self.assertRaises(gate.RoundTripError, msg=change):
                gate.load_compat(path)

    def test_the_repository_compat_file_is_valid(self) -> None:
        gate.load_compat(gate.ROOT / gate.FIXTURES / "compat.json")


class PreviousReleaseTests(Prepared):
    @staticmethod
    def release(tag: str, draft: bool = False, published: str | None = "2026-10-01T00:00:00Z") -> dict:
        return {"tag_name": tag, "draft": draft, "published_at": published}

    def test_the_newest_published_older_release_is_chosen(self) -> None:
        # A release that was published and then turned back into a draft keeps its date.
        releases = [self.release("v0.1.0", draft=True, published=None), self.release("v1.4.8", draft=True),
                    self.release("v1.4.9-alpha"),
                    self.release("v1.4.8-alpha"), self.release("v1.4.7-alpha"), self.release("nightly"),
                    self.release("v1.4.10-alpha"), "junk", {"draft": False}]
        self.assertEqual(gate.previous_release(releases, "1.4.9-alpha"),
                         {"version": "1.4.8-alpha", "tag": "v1.4.8-alpha"})
        self.assertEqual(gate.previous_release(releases, "1.4.11-alpha")["version"], "1.4.10-alpha")

    def test_without_an_older_release_the_gate_cannot_run(self) -> None:
        for releases, candidate in (([self.release("v1.4.9-alpha")], "1.4.9-alpha"), ({}, "1.4.9-alpha"),
                                    ([], "latest")):
            with self.assertRaises(gate.RoundTripError):
                gate.previous_release(releases, candidate)

    def test_the_command_writes_the_chosen_release(self) -> None:
        releases = self.root / "releases.json"
        releases.write_text(json.dumps([self.release("v1.4.8-alpha")]), encoding="utf-8")
        out = self.root / "previous.json"
        with contextlib.redirect_stdout(io.StringIO()):
            code = gate.main(["previous", "--releases", str(releases), "--candidate", CANDIDATE, "--out", str(out)])
        self.assertEqual(code, 0)
        self.assertEqual(json.loads(out.read_text(encoding="utf-8"))["tag"], "v1.4.8-alpha")


class PackageTests(Prepared):
    def test_an_archive_cannot_write_outside_its_directory(self) -> None:
        tar = self.root / "bad.tar.gz"
        zipped = self.root / "bad.zip"
        for unsafe in ("../outside", "/absolute", "a/../../outside"):
            tar_package(tar, {unsafe: b"x"})
            zip_package(zipped, {unsafe: b"x"})
            with self.assertRaisesRegex(gate.RoundTripError, "unsafe path"):
                gate.extract_tar(tar, self.root / "tar-out")
            with self.assertRaisesRegex(gate.RoundTripError, "unsafe path"):
                gate.extract_zip(zipped, self.root / "zip-out")
        self.assertFalse((self.root / "outside").exists())

    def test_a_tar_archive_cannot_hold_a_link(self) -> None:
        tar = self.root / "link.tar.gz"
        tar_package(tar, {"automexia": b"x"}, link="shortcut")
        with self.assertRaisesRegex(gate.RoundTripError, "link or a special file"):
            gate.extract_tar(tar, self.root / "out")

    def test_the_executable_keeps_its_mode(self) -> None:
        tar = self.root / "package.tar.gz"
        tar_package(tar, {"automexia": b"x", "README.md": b"y"})
        out = self.root / "out"
        out.mkdir()
        gate.extract_tar(tar, out)
        if sys.platform != "win32":
            self.assertTrue((out / "automexia").stat().st_mode & 0o100)

    def test_one_executable_is_found_wherever_the_package_puts_it(self) -> None:
        root = self.root / "files"
        (root / "shell-integration").mkdir(parents=True)
        (root / "shell-integration/automexia").write_text("script", encoding="utf-8")
        with self.assertRaisesRegex(gate.RoundTripError, "found 0"):
            gate.find_executable(root)
        (root / "bin").mkdir()
        (root / "bin/automexia.exe").write_bytes(b"x")
        self.assertEqual(gate.find_executable(root), root / "bin/automexia.exe")
        (root / "automexia").write_bytes(b"x")
        with self.assertRaisesRegex(gate.RoundTripError, "found 2"):
            gate.find_executable(root)

    def test_the_releases_see_only_a_throwaway_home(self) -> None:
        home = self.root / "home"
        inherited = {"PATH": "/usr/bin", "HOME": "/real", "AUTOMEXIA_CONFIG_HOME": "/real/config",
                     "RIO_CONFIG_HOME": "/real/rio", "GH_TOKEN": "secret", "ACTIONS_RUNTIME_TOKEN": "secret",
                     "GITHUB_ENV": "/runner/env", "SIGNING_KEY": "secret"}
        environment = gate.isolated_environment(home, inherited)
        self.assertEqual(environment["PATH"], "/usr/bin")
        for name in ("HOME", "USERPROFILE", "XDG_CONFIG_HOME", "APPDATA", "LOCALAPPDATA",
                     "AUTOMEXIA_CONFIG_HOME"):
            self.assertTrue(Path(environment[name]).is_relative_to(home), name)
        for name in ("RIO_CONFIG_HOME", "GH_TOKEN", "ACTIONS_RUNTIME_TOKEN", "GITHUB_ENV", "SIGNING_KEY"):
            self.assertNotIn(name, environment)

    def test_a_program_that_cannot_start_or_finish_is_a_failure(self) -> None:
        code, output = gate.execute([str(self.root / "missing")], {})
        self.assertEqual(code, 127, output)
        original = gate.RUN_SECONDS
        gate.RUN_SECONDS = 0.2
        self.addCleanup(setattr, gate, "RUN_SECONDS", original)
        code, output = gate.execute([sys.executable, "-c", "import time; time.sleep(5)"], {})
        self.assertEqual(code, 124, output)


class RoundTripTests(Prepared):
    def test_a_compatible_release_passes_every_check(self) -> None:
        fakes = FakeReleases()
        result = self.run_platform(fakes)
        self.assertEqual(result["state"], "pass", result)
        self.assertEqual(self.states(result), {"upgrade-starter": "pass", "upgrade-settings": "pass",
                                               "current-settings": "pass", "downgrade": "pass"})
        self.assertEqual((result["previous"], result["candidate"], result["commit"]),
                         (PREVIOUS, CANDIDATE, COMMIT))
        homes = {environment["AUTOMEXIA_CONFIG_HOME"] for environment in fakes.environments}
        self.assertEqual(len(homes), 2, "each release has its own home")

    def test_every_platform_package_opens(self) -> None:
        for platform in ("windows-x64", "macos"):
            fakes = FakeReleases()
            result = self.run_platform(fakes, platform)
            self.assertEqual(result["state"], "pass", result)
        attached = [argv for argv in fakes.calls if argv[:2] == ["hdiutil", "attach"]]
        detached = [argv for argv in fakes.calls if argv[:2] == ["hdiutil", "detach"]]
        self.assertEqual(len(attached), 2)
        self.assertEqual(len(detached), 2)
        self.assertTrue(all("-readonly" in argv for argv in attached))

    def test_a_release_that_no_longer_loads_old_settings_fails(self) -> None:
        fakes = FakeReleases()
        fakes.checks[("candidate", "previous-maximal.toml")] = (1, "error: unknown variant `Metal`")
        result = self.run_platform(fakes)
        self.assertEqual(self.states(result)["upgrade-settings"], "fail")
        self.assertEqual(result["state"], "fail")
        self.assertIn("unknown variant", result["checks"][1]["detail"])

    def test_a_setting_that_is_no_longer_read_fails_unless_it_was_declared(self) -> None:
        fakes = FakeReleases()
        said = "warning: `window.old` is not a setting this version reads\nResult: loads"
        fakes.checks[("candidate", "previous-maximal.toml")] = (0, said)
        result = self.run_platform(fakes)
        self.assertEqual(self.states(result)["upgrade-settings"], "fail")
        self.assertIn("window.old", result["checks"][1]["detail"])
        self.declare(removed_settings=["window.old"])
        self.assertEqual(self.run_platform(fakes)["state"], "pass")
        self.declare(removed_settings=["window.old"], previous_release="1.4.7-alpha")
        self.assertEqual(self.run_platform(fakes)["state"], "fail", "a stale declaration excused a break")

    def test_any_other_warning_fails_the_upgrade(self) -> None:
        fakes = FakeReleases()
        said = "warning: the agent workspace ignores its table: bad\nResult: loads, with 1 warning."
        fakes.checks[("candidate", "previous-starter.toml")] = (0, said)
        result = self.run_platform(fakes)
        self.assertEqual(self.states(result)["upgrade-starter"], "fail")
        self.assertIn("agent workspace", result["checks"][0]["detail"])

    def test_a_check_that_says_nothing_is_not_a_pass(self) -> None:
        for said in ("", "Checking config.toml"):
            fakes = FakeReleases()
            fakes.checks[("candidate", "current-maximal.toml")] = (0, said)
            result = self.run_platform(fakes)
            self.assertEqual(self.states(result)["current-settings"], "fail", said)
            self.assertIn("gave no result", result["checks"][2]["detail"])

    def test_the_removed_list_does_not_excuse_the_current_settings(self) -> None:
        fakes = FakeReleases()
        said = "warning: `window.old` is not a setting this version reads\nResult: loads, with 1 warning."
        fakes.checks[("candidate", "current-maximal.toml")] = (0, said)
        self.declare(removed_settings=["window.old"])
        self.assertEqual(self.states(self.run_platform(fakes))["current-settings"], "fail")

    def test_without_an_older_full_file_that_check_is_not_run(self) -> None:
        result = self.run_platform(FakeReleases(), fixture=False)
        self.assertEqual(self.states(result)["upgrade-settings"], "not run")
        self.assertEqual(result["state"], "pass")

    def test_a_previous_release_without_the_check_cannot_prove_a_rollback(self) -> None:
        fakes = FakeReleases()
        fakes.previous_has_check = False
        result = self.run_platform(fakes)
        self.assertEqual(self.states(result)["downgrade"], "not run")
        self.assertEqual(result["state"], "pass")

    def test_a_broken_rollback_fails_unless_it_was_declared(self) -> None:
        fakes = FakeReleases()
        fakes.checks[("previous", "current-maximal.toml")] = (1, "error: unknown variant")
        result = self.run_platform(fakes)
        self.assertEqual(self.states(result)["downgrade"], "fail")
        declared = "Releases before this one cannot read the new option."
        self.declare(downgrade_breaks=declared)
        result = self.run_platform(fakes)
        self.assertEqual(self.states(result)["downgrade"], "pass")
        self.assertIn(declared, result["checks"][-1]["detail"])

    def test_a_release_that_writes_no_starter_fails(self) -> None:
        for release, check in (("previous", "upgrade-starter"), ("candidate", "downgrade")):
            fakes = FakeReleases()
            fakes.writes_fail.add(release)
            self.declare(downgrade_breaks="Declared.")
            result = self.run_platform(fakes)
            self.assertEqual(self.states(result)[check], "fail", release)

    def test_a_package_changed_after_verification_is_refused(self) -> None:
        inputs = self.prepare()
        (inputs / "linux-x64/candidate" / names(CANDIDATE)["linux-x64"]).write_bytes(b"swapped")
        with self.assertRaisesRegex(gate.RoundTripError, "changed after it was verified"):
            gate.run_platform(inputs, "linux-x64", self.compat, self.current, "block", FakeReleases())


class SummaryTests(Prepared):
    def results(self, change=None) -> Path:
        directory = self.root / f"results-{len(list(self.root.glob('results-*')))}"
        directory.mkdir()
        inputs = self.prepare()
        for platform in gate.PLATFORMS:
            result = gate.run_platform(inputs, platform, self.compat, self.current, "block", FakeReleases())
            if change:
                result = change(platform, result)
            if result is not None:
                (directory / f"upgrade-{platform}.json").write_text(json.dumps(result), encoding="utf-8")
        return directory

    def test_passing_platforms_pass(self) -> None:
        summary = gate.summarize(self.results(), "block")
        self.assertEqual((summary["state"], summary["mode"], summary["commit"]), ("pass", "block", COMMIT))
        self.assertIn(f"settings of {PREVIOUS} carry over to {CANDIDATE}", summary["detail"])
        self.assertNotIn("rollback", summary["detail"])

    def test_an_unproven_rollback_is_said(self) -> None:
        def unproven(_platform, result):
            result["checks"][-1]["state"] = "not run"
            return result

        self.assertIn("rollback cannot be proven", gate.summarize(self.results(unproven), "block")["detail"])

    def test_one_failing_platform_fails(self) -> None:
        def fail(platform, result):
            if platform == "macos":
                result["checks"][0].update(state="fail", detail="broke")
            return result

        summary = gate.summarize(self.results(fail), "block")
        self.assertEqual(summary["state"], "fail")
        self.assertIn("macos: upgrade-starter: broke", summary["detail"])

    def test_a_missing_platform_is_not_a_pass(self) -> None:
        summary = gate.summarize(self.results(lambda platform, result: None if platform == "macos" else result), "block")
        self.assertEqual(summary["state"], "not run")
        self.assertIn("macos", summary["detail"])
        self.assertEqual(gate.summarize(self.root / "nothing", "warn"),
                         {"state": "not run", "detail": "the upgrade gate gave no result", "mode": "warn"})

    def test_results_of_different_releases_are_not_combined(self) -> None:
        def other(platform, result):
            if platform == "macos":
                result["commit"] = "d" * 40
            return result

        self.assertEqual(gate.summarize(self.results(other), "block")["state"], "not run")

    def test_a_file_that_is_not_a_result_is_refused(self) -> None:
        directory = self.results()
        (directory / "upgrade-other.json").write_text("{}", encoding="utf-8")
        with self.assertRaises(gate.RoundTripError):
            gate.summarize(directory, "block")


class CommandTests(Prepared):
    def call(self, *arguments: str, run=None) -> tuple[int, str, str]:
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = gate.main(list(arguments), run or FakeReleases())
        return code, out.getvalue(), err.getvalue()

    def test_the_exit_status_follows_the_mode(self) -> None:
        inputs = self.prepare()
        fakes = FakeReleases()
        fakes.checks[("candidate", "previous-starter.toml")] = (1, "error: broke")
        for mode, expected in (("warn", 0), ("block", 1)):
            out = self.root / f"upgrade-{mode}.json"
            code, said, _ = self.call("run", "--inputs", str(inputs), "--platform", "linux-x64", "--compat",
                                      str(self.compat), "--fixture", str(self.current), "--mode", mode,
                                      "--out", str(out), run=fakes)
            self.assertEqual(code, expected, said)
            self.assertEqual(json.loads(out.read_text(encoding="utf-8"))["state"], "fail")

    def test_a_gate_that_cannot_run_exits_with_two(self) -> None:
        code, _, problem = self.call("run", "--inputs", str(self.root / "none"), "--platform", "linux-x64",
                                     "--out", str(self.root / "o.json"))
        self.assertEqual(code, 2)
        self.assertIn("config_roundtrip: error:", problem)


if __name__ == "__main__":
    unittest.main()
