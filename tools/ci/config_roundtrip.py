#!/usr/bin/env python3
"""Prove that settings survive an upgrade, and what a rollback keeps, with the shipped binaries.

``prepare`` runs on Linux: it checks the previous release's signature and the hashes of both
releases' portable packages, and lays them out per platform. ``run`` runs on each platform: it
extracts both packages and, in throwaway home and configuration directories, lets each
release write its starter settings and has the other one check them with
``automexia config check``. Nothing a person owns is read or written.

``tests/fixtures/config-roundtrip/compat.json`` says what is expected to break on purpose
when upgrading from one named release, so a declaration cannot excuse a later break.
Exit status: 0 when the platform passed, or the gate only warns; 1 when it failed and the
gate blocks; 2 when the gate itself could not run.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import zipfile
from collections.abc import Callable, Iterator, Mapping, Sequence
from contextlib import contextmanager
from pathlib import Path, PurePosixPath
from typing import Any

from check_public_release_metadata import PUBLIC_KEY
from release_identity import version_from_tag, version_key

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / ".github/scripts"))
import build_release_manifest as inventory  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = "tests/fixtures/config-roundtrip"
SCHEMA = 1
# The portable package of each platform the gate runs on. Portable packages run without
# being installed, so no machine state is changed.
PLATFORMS = {
    "linux-x64": "Linux x64 tarball",
    "windows-x64": "Windows x64 ZIP",
    "macos": "macOS Universal DMG",
}
MODES = ("warn", "block")
PASS, FAIL, NOT_RUN = "pass", "fail", "not run"
RUN_SECONDS = 60
MAX_OUTPUT = 16 * 1024
MAX_DETAIL = 600
MAX_PACKAGE_BYTES = 1024 * 1024 * 1024
MAX_EXTRACTED_BYTES = 2 * 1024 * 1024 * 1024
MAX_MEMBERS = 20000
MAX_JSON_BYTES = 8 * 1024 * 1024
SHA_LINE = re.compile(r"^([0-9a-f]{64}) [ *]([^/\\\r\n]{1,200})$")
UNREAD = re.compile(r"^warning: `(.+)` is not a setting this version reads$")
VERSION_SHAPE = re.compile(r"^\d+\.\d+\.\d+(-[0-9A-Za-z.]{1,32})?$")
COMMIT_SHAPE = re.compile(r"^[0-9a-f]{40}$")

Runner = Callable[[Sequence[str], Mapping[str, str]], tuple[int, str]]


class RoundTripError(Exception):
    """The gate could not run; says why."""


# ---------------------------------------------------------------------------------------
# Inputs
# ---------------------------------------------------------------------------------------


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def read_json(path: Path, what: str) -> Any:
    try:
        if path.stat().st_size > MAX_JSON_BYTES:
            raise RoundTripError(f"{what} is too large")
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        raise RoundTripError(f"{what} could not be read: {error}") from None


def load_compat(path: Path) -> dict[str, Any]:
    """What is expected to break on purpose when upgrading from `previous_release`."""
    value = read_json(path, "compat.json")
    fields = {"schema", "previous_release", "downgrade_breaks", "removed_settings"}
    if not isinstance(value, dict) or set(value) != fields:
        raise RoundTripError(f"compat.json must hold exactly {', '.join(sorted(fields))}")
    if value["schema"] != SCHEMA:
        raise RoundTripError(f"compat.json must have schema {SCHEMA}")
    sentence = value["downgrade_breaks"]
    if sentence is not None and not (isinstance(sentence, str) and 0 < len(sentence.strip()) <= MAX_DETAIL
                                     and "\n" not in sentence):
        raise RoundTripError("downgrade_breaks must be null or one sentence for the release notes")
    removed = value["removed_settings"]
    if not isinstance(removed, list) or not all(isinstance(name, str) and name for name in removed):
        raise RoundTripError("removed_settings must be a list of dotted setting names")
    release = value["previous_release"]
    if release is None:
        if sentence is not None or removed:
            raise RoundTripError("a declaration must name the previous_release it was written for")
    elif not (isinstance(release, str) and VERSION_SHAPE.fullmatch(release)):
        raise RoundTripError("previous_release must be null or a release version")
    return value


def declared_for(compat: Mapping[str, Any], previous: str) -> tuple[str | None, list[str]]:
    """The declared downgrade break and removed settings, if they are about `previous`."""
    if compat["previous_release"] != previous:
        return None, []
    return compat["downgrade_breaks"], list(compat["removed_settings"])


def checksums(directory: Path) -> dict[str, str]:
    """The names and hashes SHA256SUMS lists."""
    path = directory / "SHA256SUMS"
    try:
        if path.stat().st_size > MAX_JSON_BYTES:
            raise RoundTripError("SHA256SUMS is too large")
        lines = path.read_text(encoding="utf-8").splitlines()
    except OSError as error:
        raise RoundTripError(f"SHA256SUMS could not be read: {error}") from None
    found: dict[str, str] = {}
    for line in lines:
        match = SHA_LINE.fullmatch(line)
        if match is None or match[2] in found:
            raise RoundTripError("SHA256SUMS has a line that is not one hash and one file name")
        found[match[2]] = match[1]
    return found


def select_package(directory: Path, version: str, platform: str) -> Path:
    """The one package of `platform`, checked against SHA256SUMS."""
    # The release inventory owns which file names fill which slot.
    pattern = inventory._artifact_patterns(version)[PLATFORMS[platform]]
    found = [path for path in sorted(directory.iterdir())
             if pattern.fullmatch(path.name) and path.is_file() and not path.is_symlink()]
    if len(found) != 1:
        raise RoundTripError(f"expected one {PLATFORMS[platform]} of {version}, found {len(found)}")
    package = found[0]
    if package.stat().st_size > MAX_PACKAGE_BYTES:
        raise RoundTripError(f"{package.name} is larger than a package can be")
    listed = checksums(directory).get(package.name)
    if listed is None or listed != sha256(package):
        raise RoundTripError(f"{package.name} does not match SHA256SUMS")
    return package


def verify_signature(directory: Path, run: Runner | None = None) -> None:
    """Check the previous release's SHA256SUMS against the published release key."""
    argv = ["minisign", "-V", "-P", PUBLIC_KEY, "-m", str(directory / "SHA256SUMS"),
            "-x", str(directory / "SHA256SUMS.minisig")]
    code, output = (run or execute)(argv, dict(os.environ))
    if code != 0:
        raise RoundTripError(f"the previous release's signature does not verify: {output[:MAX_DETAIL]}")


def prepare(previous: Path, previous_version: str, candidate: Path, candidate_version: str, commit: str,
            out: Path, fixture: Path | None = None,
            verify: Callable[[Path], None] = verify_signature) -> dict[str, Any]:
    """Verify both releases' packages and lay them out per platform under `out`."""
    for version in (previous_version, candidate_version):
        if not VERSION_SHAPE.fullmatch(version):
            raise RoundTripError(f"{version!r} is not a release version")
    if not COMMIT_SHAPE.fullmatch(commit):
        raise RoundTripError("the candidate commit must be a full commit id")
    verify(previous)
    platforms: dict[str, Any] = {}
    for platform in PLATFORMS:
        entry: dict[str, str] = {}
        for role, directory, version in (("previous", previous, previous_version),
                                         ("candidate", candidate, candidate_version)):
            package = select_package(directory, version, platform)
            target = out / platform / role
            target.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(package, target / package.name)
            entry[role] = package.name
            entry[f"{role}_sha256"] = sha256(package)
        platforms[platform] = entry
    if fixture is not None:
        shutil.copyfile(fixture, out / "previous-maximal.toml")
    inputs = {"schema": SCHEMA, "previous": previous_version, "candidate": candidate_version, "commit": commit,
              "previous_fixture": fixture is not None, "platforms": platforms}
    (out / "inputs.json").write_text(json.dumps(inputs, indent=2) + "\n", encoding="utf-8")
    return inputs


def previous_release(releases: Any, candidate: str) -> dict[str, str]:
    """The newest published release older than `candidate`, from GitHub's release list."""
    if not isinstance(releases, list):
        raise RoundTripError("the release list is not a list")
    if not VERSION_SHAPE.fullmatch(candidate):
        raise RoundTripError(f"{candidate!r} is not a release version")
    older = []
    for release in releases:
        if not isinstance(release, dict) or release.get("draft") or not release.get("published_at"):
            continue
        tag = release.get("tag_name")
        version = version_from_tag(tag) if isinstance(tag, str) else None
        if version is not None and version_key(version) < version_key(candidate):
            older.append((version_key(version), version, tag))
    if not older:
        raise RoundTripError(f"no published release is older than {candidate}")
    _, version, tag = max(older)
    return {"version": version, "tag": tag}


# ---------------------------------------------------------------------------------------
# Packages
# ---------------------------------------------------------------------------------------


def _safe_member(name: str) -> None:
    path = PurePosixPath(name.replace("\\", "/"))
    if path.is_absolute() or ".." in path.parts or (path.parts and ":" in path.parts[0]):
        raise RoundTripError(f"the package has an unsafe path: {name[:200]!r}")


def extract_tar(package: Path, destination: Path) -> None:
    with tarfile.open(package, "r:gz") as archive:
        members = archive.getmembers()
        if len(members) > MAX_MEMBERS or sum(member.size for member in members) > MAX_EXTRACTED_BYTES:
            raise RoundTripError("the package holds more than a release package can")
        for member in members:
            _safe_member(member.name)
            if not (member.isfile() or member.isdir()):
                raise RoundTripError(f"the package holds a link or a special file: {member.name[:200]!r}")
        for member in members:
            archive.extract(member, destination, set_attrs=False)
            if member.isfile() and member.mode & 0o111:
                (destination / member.name).chmod(0o755)


def extract_zip(package: Path, destination: Path) -> None:
    with zipfile.ZipFile(package) as archive:
        members = archive.infolist()
        if len(members) > MAX_MEMBERS or sum(member.file_size for member in members) > MAX_EXTRACTED_BYTES:
            raise RoundTripError("the package holds more than a release package can")
        for member in members:
            _safe_member(member.filename)
        archive.extractall(destination)


@contextmanager
def opened(package: Path, work: Path, run: Runner) -> Iterator[Path]:
    """The package's files under a directory, for as long as the block runs."""
    target = work / "files"
    target.mkdir(parents=True)
    if package.name.endswith(".tar.gz"):
        extract_tar(package, target)
        yield target
    elif package.name.endswith(".zip"):
        extract_zip(package, target)
        yield target
    elif package.name.endswith(".dmg"):
        environment = dict(os.environ)
        code, output = run(["hdiutil", "attach", str(package), "-nobrowse", "-readonly", "-mountpoint",
                            str(target)], environment)
        if code != 0:
            raise RoundTripError(f"the disk image could not be attached: {output[:MAX_DETAIL]}")
        try:
            yield target
        finally:
            run(["hdiutil", "detach", str(target), "-force"], environment)
    else:
        raise RoundTripError(f"{package.name} is not a package the gate can open")


def find_executable(root: Path) -> Path:
    """The application in an extracted package: the one file named `automexia`."""
    found = []
    for directory, names, files in os.walk(root):
        names[:] = [name for name in names if name != "shell-integration"]
        for name in files:
            path = Path(directory) / name
            if name.lower() in ("automexia", "automexia.exe") and not path.is_symlink():
                found.append(path)
    if len(found) != 1:
        raise RoundTripError(f"expected one automexia executable in the package, found {len(found)}")
    return found[0]


# ---------------------------------------------------------------------------------------
# Running the releases
# ---------------------------------------------------------------------------------------


def isolated_environment(home: Path, inherited: Mapping[str, str] | None = None) -> dict[str, str]:
    """An environment in which a release reads and writes only under `home`."""
    base = os.environ if inherited is None else inherited
    withheld = ("TOKEN", "SECRET", "PASSWORD", "KEY")
    environment = {
        name: value for name, value in base.items()
        if not name.upper().startswith(("AUTOMEXIA_", "RIO_", "ACTIONS_", "GITHUB_"))
        and not any(word in name.upper() for word in withheld)
    }
    directories = {
        "HOME": home, "USERPROFILE": home, "XDG_CONFIG_HOME": home / "xdg-config",
        "XDG_DATA_HOME": home / "xdg-data", "XDG_STATE_HOME": home / "xdg-state",
        "XDG_CACHE_HOME": home / "xdg-cache", "APPDATA": home / "appdata",
        "LOCALAPPDATA": home / "local-appdata", "AUTOMEXIA_CONFIG_HOME": home / "automexia",
    }
    for name, path in directories.items():
        path.mkdir(parents=True, exist_ok=True)
        environment[name] = str(path)
    environment["NO_COLOR"] = "1"
    return environment


def execute(argv: Sequence[str], environment: Mapping[str, str]) -> tuple[int, str]:
    try:
        done = subprocess.run(list(argv), env=dict(environment), stdin=subprocess.DEVNULL,
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=RUN_SECONDS, check=False)
    except subprocess.TimeoutExpired:
        return 124, f"did not finish within {RUN_SECONDS} seconds"
    except OSError as error:
        return 127, f"could not start: {error.strerror or error}"
    return done.returncode, done.stdout[:MAX_OUTPUT].decode("utf-8", "replace")


class Release:
    """One release's executable, run with its own throwaway home."""

    def __init__(self, executable: Path, home: Path, run: Runner) -> None:
        self.executable = executable
        self.environment = isolated_environment(home)
        self.run = run

    def __call__(self, *arguments: str) -> tuple[int, str]:
        return self.run([str(self.executable), *arguments], self.environment)

    def write_starter(self, path: Path) -> str | None:
        """Why the release wrote no starter configuration to `path`, if it did not."""
        code, output = self("--write-config", str(path))
        if code != 0 or not path.is_file():
            return f"no starter configuration was written: {output.strip()[:MAX_DETAIL]}"
        return None

    def has_config_check(self) -> bool:
        return self("config", "check", "--help")[0] == 0

    def check(self, path: Path) -> tuple[bool, list[str], str]:
        """Whether the release loads `path`, the warnings it gave, and what it said."""
        code, output = self("config", "check", str(path))
        lines = output.splitlines()
        # Its closing line proves the check was heard: an executable whose output was
        # lost would otherwise pass with no warnings.
        if code == 0 and not any(line.startswith("Result: ") for line in lines):
            return False, [], f"the check gave no result: {output}"
        return code == 0, [line for line in lines if line.startswith("warning: ")], output


# ---------------------------------------------------------------------------------------
# The round trip
# ---------------------------------------------------------------------------------------


def _check(name: str, state: str, detail: str) -> dict[str, str]:
    return {"name": name, "state": state, "detail": detail[:MAX_DETAIL]}


def upgrade_check(name: str, candidate: Release, settings: Path, removed: Sequence[str]) -> dict[str, str]:
    """The candidate loads `settings` and reads everything in it that it did not drop on purpose."""
    loads, warnings, output = candidate.check(settings)
    if not loads:
        return _check(name, FAIL, f"the new release does not load it: {output.strip()}")
    unexpected = []
    for warning in warnings:
        match = UNREAD.fullmatch(warning)
        if match is None or match[1] not in removed:
            unexpected.append(warning.removeprefix("warning: "))
    if unexpected:
        return _check(name, FAIL, "settings are no longer used: " + "; ".join(unexpected))
    return _check(name, PASS, "the new release loads it and reads every setting")


def round_trip(previous: Release, candidate: Release, work: Path, declared: tuple[str | None, Sequence[str]],
               current_fixture: Path, previous_fixture: Path | None) -> list[dict[str, str]]:
    checks = []
    breaks, removed = declared
    starter = work / "previous-starter.toml"
    problem = previous.write_starter(starter)
    if problem:
        checks.append(_check("upgrade-starter", FAIL, f"previous release: {problem}"))
    else:
        checks.append(upgrade_check("upgrade-starter", candidate, starter, removed))
    if previous_fixture is None:
        checks.append(_check("upgrade-settings", NOT_RUN,
                             "the previous release has no full settings file to carry over"))
    else:
        checks.append(upgrade_check("upgrade-settings", candidate, previous_fixture, removed))
    checks.append(upgrade_check("current-settings", candidate, current_fixture, []))

    if not previous.has_config_check():
        checks.append(_check("downgrade", NOT_RUN,
                             "the previous release has no config check, so a rollback cannot be proven yet"))
        return checks
    starter = work / "candidate-starter.toml"
    problem = candidate.write_starter(starter)
    failures = [f"new release: {problem}"] if problem else []
    for settings in ([] if problem else [starter]) + [current_fixture]:
        loads, _, output = previous.check(settings)
        if not loads:
            failures.append(f"the previous release does not load {settings.name}: {output.strip()}")
    if not failures:
        checks.append(_check("downgrade", PASS, "the previous release loads what the new one writes"))
    elif breaks and not problem:
        checks.append(_check("downgrade", PASS, f"expected and declared: {breaks}"))
    else:
        checks.append(_check("downgrade", FAIL, "; ".join(failures)))
    return checks


def outcome(checks: Sequence[Mapping[str, str]]) -> str:
    return FAIL if any(check["state"] == FAIL for check in checks) else PASS


def run_platform(inputs: Path, platform: str, compat_path: Path, current_fixture: Path, mode: str,
                 run: Runner = execute) -> dict[str, Any]:
    """The result of the round trip for `platform`, from the files `prepare` laid out."""
    if platform not in PLATFORMS:
        raise RoundTripError(f"the platform must be one of {', '.join(PLATFORMS)}")
    if mode not in MODES:
        raise RoundTripError(f"the mode must be one of {', '.join(MODES)}")
    described = read_json(inputs / "inputs.json", "inputs.json")
    entry = described["platforms"][platform]
    compat = load_compat(compat_path)
    packages = {}
    for role in ("previous", "candidate"):
        package = inputs / platform / role / Path(entry[role]).name
        if not package.is_file() or sha256(package) != entry[f"{role}_sha256"]:
            raise RoundTripError(f"the {role} package changed after it was verified")
        packages[role] = package
    previous_fixture = inputs / "previous-maximal.toml" if described["previous_fixture"] else None
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as temporary:
        work = Path(temporary)
        with opened(packages["previous"], work / "previous", run) as previous_files, \
                opened(packages["candidate"], work / "candidate", run) as candidate_files:
            previous = Release(find_executable(previous_files), work / "previous-home", run)
            candidate = Release(find_executable(candidate_files), work / "candidate-home", run)
            # Copies, so that a release cannot write into the files under test.
            current = Path(shutil.copyfile(current_fixture, work / "current-maximal.toml"))
            older = None
            if previous_fixture is not None:
                older = Path(shutil.copyfile(previous_fixture, work / "previous-maximal.toml"))
            declared = declared_for(compat, described["previous"])
            checks = round_trip(previous, candidate, work, declared, current, older)
    return {"schema": SCHEMA, "kind": "upgrade-result", "platform": platform, "mode": mode,
            "previous": described["previous"], "candidate": described["candidate"], "commit": described["commit"],
            "state": outcome(checks), "checks": checks}


def summarize(directory: Path, mode: str) -> dict[str, Any]:
    """One line for the go/no-go report from every platform's result under `directory`.

    `mode` is the owner's setting at the time of the report, so it also holds when the
    checks did not run at all and there is no result to read it from.
    """
    results = {}
    for path in sorted(directory.rglob("upgrade-*.json")):
        value = read_json(path, path.name)
        if not isinstance(value, dict) or value.get("kind") != "upgrade-result" or value.get("schema") != SCHEMA:
            raise RoundTripError(f"{path.name} is not an upgrade result")
        if value.get("platform") not in PLATFORMS or value["platform"] in results:
            raise RoundTripError(f"{path.name} names no platform, or one that another result names")
        results[value["platform"]] = value
    if not results:
        return {"state": NOT_RUN, "detail": "the upgrade gate gave no result", "mode": mode}
    releases = {(value["previous"], value["candidate"], value["commit"]) for value in results.values()}
    if len(releases) != 1:
        return {"state": NOT_RUN, "detail": "the upgrade results are for different releases", "mode": mode}
    previous, candidate, commit = next(iter(releases))
    summary = {"mode": mode, "commit": commit}
    failed = [f"{platform}: {check['name']}: {check['detail']}" for platform, value in results.items()
              for check in value["checks"] if check["state"] == FAIL]
    missing = sorted(set(PLATFORMS) - set(results))
    if failed:
        summary.update(state=FAIL, detail=failed[0] + (f" (and {len(failed) - 1} more)" if len(failed) > 1 else ""))
    elif missing:
        summary.update(state=NOT_RUN, detail=f"no result for {', '.join(missing)}")
    else:
        unproven = any(check["name"] == "downgrade" and check["state"] == NOT_RUN
                       for value in results.values() for check in value["checks"])
        detail = f"settings of {previous} carry over to {candidate} on every platform"
        summary.update(state=PASS, detail=detail + ("; rollback cannot be proven yet" if unproven else ""))
    return summary


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    command = commands.add_parser("previous", help="name the release an upgrade starts from")
    command.add_argument("--releases", type=Path, required=True, help="GitHub's release list as JSON")
    command.add_argument("--candidate", required=True, help="the version being released")
    command.add_argument("--out", type=Path, required=True)
    command = commands.add_parser("prepare", help="verify both releases' packages and lay them out")
    command.add_argument("--previous", type=Path, required=True, help="directory of the previous release's assets")
    command.add_argument("--previous-version", required=True)
    command.add_argument("--candidate", type=Path, required=True, help="directory of the rehearsal bundle")
    command.add_argument("--candidate-version", required=True)
    command.add_argument("--commit", required=True, help="the commit the candidate was built from")
    command.add_argument("--previous-fixture", type=Path, help="maximal.toml as the previous release had it")
    command.add_argument("--out", type=Path, required=True)
    command = commands.add_parser("run", help="round trip one platform's packages")
    command.add_argument("--inputs", type=Path, required=True, help="what prepare wrote")
    command.add_argument("--platform", required=True, choices=sorted(PLATFORMS))
    command.add_argument("--compat", type=Path, default=ROOT / FIXTURES / "compat.json")
    command.add_argument("--fixture", type=Path, default=ROOT / FIXTURES / "maximal.toml")
    command.add_argument("--mode", default="warn", choices=MODES)
    command.add_argument("--out", type=Path, required=True)
    return parser


def main(argv: list[str] | None = None, run: Runner = execute) -> int:
    args = build_parser().parse_args(argv)
    try:
        if args.command == "previous":
            found = previous_release(read_json(args.releases, "the release list"), args.candidate)
            args.out.write_text(json.dumps(found) + "\n", encoding="utf-8")
            print(f"the upgrade starts from {found['version']}")
            return 0
        if args.command == "prepare":
            prepare(args.previous, args.previous_version, args.candidate, args.candidate_version, args.commit,
                    args.out, args.previous_fixture)
            return 0
        result = run_platform(args.inputs, args.platform, args.compat, args.fixture, args.mode, run)
        args.out.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    except (RoundTripError, OSError, KeyError, TypeError, ValueError, tarfile.TarError, zipfile.BadZipFile) as error:
        print(f"config_roundtrip: error: {str(error)[:MAX_DETAIL]}", file=sys.stderr)
        return 2
    for check in result["checks"]:
        print(f"{check['state']:8} {check['name']}: {check['detail']}")
    print(f"{args.platform}: {result['state']}")
    return 1 if result["state"] == FAIL and args.mode == "block" else 0


if __name__ == "__main__":
    raise SystemExit(main())
