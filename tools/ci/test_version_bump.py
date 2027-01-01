"""The workspace version in Cargo.toml is the only hand-typed version.

Every test works on a copy of the repository's real version-bearing files, so a
check that passes here passes on the same shapes the release uses.
"""
from __future__ import annotations

import contextlib
import datetime
import hashlib
import io
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

import first_alpha
import release_identity as identity
import version_bump as bump

ROOT = Path(__file__).resolve().parents[2]
NOTE = "Keep the weekly cadence."


def _release_plan() -> tuple[str, str, str, str]:
    """The next alpha and a following one, and dates after the newest recorded release.

    Derived from the checkout so these tests stay valid after every real bump.
    """
    tree = bump.Tree(ROOT)
    major, minor, patch = (int(part) for part in identity.native_version(bump.Workspace(tree).version).split("."))
    _, releases = bump.metainfo_releases(tree)
    newest = datetime.date.fromisoformat(releases[0].get("date"))
    week = datetime.timedelta(days=7)
    return (f"{major}.{minor}.{patch + 1}-alpha", (newest + week).isoformat(),
            f"{major}.{minor}.{patch + 2}-alpha", (newest + 2 * week).isoformat())


NEW, DATE, SECOND, SECOND_DATE = _release_plan()


def copy_version_files(destination: Path) -> None:
    tree = bump.Tree(ROOT)
    packaging = [path.relative_to(ROOT).as_posix() for path in (ROOT / bump.METAINFO_DIRECTORY).iterdir()
                 if path.name.endswith(bump.METAINFO_SUFFIX) or path.name == "changelog.Debian"]
    for relative in [*tree.manifests, *tree.locks, *packaging, *bump.VERSION_FREE_DOCUMENTS]:
        target = destination / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(ROOT / relative, target)


def snapshot(root: Path) -> dict[str, str]:
    return {path.relative_to(root).as_posix(): hashlib.sha256(path.read_bytes()).hexdigest()
            for path in sorted(root.rglob("*")) if path.is_file()}


def run(root: Path, *arguments: str) -> tuple[int, str, str]:
    out, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        code = bump.main(["--root", str(root), *arguments])
    return code, out.getvalue(), err.getvalue()


def bump_arguments(version: str = NEW, date: str = DATE, notes: tuple[str, ...] = (NOTE,), *extra: str) -> list[str]:
    arguments = ["set", version, "--date", date, "--no-git-tags", *extra]
    for note in notes:
        arguments += ["--note", note]
    return arguments


class Fixture(unittest.TestCase):
    template: tempfile.TemporaryDirectory
    old: str

    @classmethod
    def setUpClass(cls) -> None:
        cls.template = tempfile.TemporaryDirectory()
        copy_version_files(Path(cls.template.name))
        cls.old = identity.cargo_version(ROOT)

    @classmethod
    def tearDownClass(cls) -> None:
        cls.template.cleanup()

    def setUp(self) -> None:
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name) / "repo"
        shutil.copytree(self.template.name, self.root)

    def edit(self, relative: str, old: str, new: str, count: int = 1) -> None:
        path = self.root / relative
        text = path.read_text(encoding="utf-8")
        self.assertGreaterEqual(text.count(old), count, f"{relative} has no {old!r}")
        path.write_text(text.replace(old, new, count), encoding="utf-8")

    def metainfo(self) -> str:
        return bump.Tree(self.root).metainfo()


class CheckTests(Fixture):
    def test_the_repository_agrees_with_its_workspace_version(self) -> None:
        self.assertGreaterEqual(bump.check(ROOT), 6)
        self.assertEqual(bump.check(self.root), bump.check(ROOT))
        self.assertEqual(run(self.root, "show")[1].strip(), identity.cargo_version(ROOT))

    def test_changing_only_the_workspace_version_makes_check_fail_and_names_every_file(self) -> None:
        self.edit("Cargo.toml", f'version = "{self.old}"\nauthors', f'version = "{NEW}"\nauthors')
        code, _, error = run(self.root, "check")
        self.assertEqual(code, 1)
        for relative in ("Cargo.toml", "Cargo.lock", "fuzz/Cargo.lock", "librio-wasm/Cargo.toml",
                         bump.CHANGELOG, self.metainfo()):
            with self.subTest(file=relative):
                self.assertIn(relative, error)

    def test_every_single_file_drift_is_detected(self) -> None:
        first_pin = f'version = "{self.old}" }}'
        local_lock = f'name = "automexia-terminal"\nversion = "{self.old}"'
        stale_lock = local_lock.replace(self.old, "0.0.5-alpha")
        changelog = (self.root / bump.CHANGELOG).read_text(encoding="utf-8")
        metainfo = (self.root / self.metainfo()).read_text(encoding="utf-8")
        weekday = re.search(r"  (\w{3}), \d{2} \w{3} \d{4} ", changelog)[1]
        other_day = "Mon" if weekday != "Mon" else "Tue"
        newest_release = re.search(r"<release [^>]*/>", metainfo)[0]
        released = datetime.date.fromisoformat(re.search(r'date="([0-9-]+)"', newest_release)[1])
        drifts = {
            "workspace dependency pin": ("Cargo.toml", first_pin, first_pin.replace(self.old, "0.0.5-alpha")),
            "librio-wasm pin": ("librio-wasm/Cargo.toml", f'version = "{self.old}"', 'version = "0.0.5-alpha"'),
            "runtime lock entry": ("Cargo.lock", local_lock, stale_lock),
            "fuzz lock entry": ("fuzz/Cargo.lock", local_lock, stale_lock),
            "changelog version": (bump.CHANGELOG, f"({self.old.replace('-', '~')}-1)", "(0.0.5~alpha-1)"),
            "changelog weekday": (bump.CHANGELOG, f"  {weekday}, ", f"  {other_day}, "),
            "changelog date": (bump.CHANGELOG, f" {released.year} 00:00:00", f" {released.year - 1} 00:00:00"),
            "changelog date a week off": (bump.CHANGELOG, bump.rfc2822_date(released),
                                          bump.rfc2822_date(released - datetime.timedelta(days=7))),
            "metainfo newest release": (self.metainfo(), newest_release, newest_release.replace(self.old, "0.0.5-alpha")),
            "metainfo duplicate release": (self.metainfo(), newest_release, newest_release + newest_release),
            "metainfo alpha typed stable": (self.metainfo(), newest_release, newest_release.replace("development", "stable")),
            "metainfo date after the release above": (
                self.metainfo(), "<release version=\"0.0.5-alpha\" date=\"2026-12-13\"",
                "<release version=\"0.0.5-alpha\" date=\"2027-01-13\""),
        }
        for name, (relative, old, new) in drifts.items():
            with self.subTest(drift=name):
                scratch = self.root.parent / name.replace(" ", "-")
                shutil.copytree(self.root, scratch)
                path = scratch / relative
                text = path.read_text(encoding="utf-8")
                self.assertIn(old, text)
                path.write_text(text.replace(old, new, 1), encoding="utf-8")
                code, _, error = run(scratch, "check")
                self.assertEqual(code, 1, error)
                self.assertIn("disagree", error)

    def test_user_facing_release_pages_must_not_name_the_workspace_version(self) -> None:
        for relative in bump.VERSION_FREE_DOCUMENTS:
            for mention in (f"`v{self.old}`", f"`{self.old}`", f"version {self.old}.", f"({self.old})"):
                with self.subTest(document=relative, mention=mention):
                    scratch = self.root.parent / (relative.replace("/", "-") + str(abs(hash(mention))))
                    shutil.copytree(self.root, scratch)
                    with (scratch / relative).open("a", encoding="utf-8") as handle:
                        handle.write(f"\nThe release is {mention} today.\n")
                    code, _, error = run(scratch, "check")
                    self.assertEqual(code, 1)
                    self.assertIn(f"{relative}: names the workspace version", error)

    def test_pages_may_name_other_versions_and_look_alikes(self) -> None:
        major, minor, patch = (int(part) for part in identity.native_version(self.old).split("."))
        others = ("0.0.1_alpha", "v0.0.1-alpha", "0.0.5-alpha", f"{major}.{minor}.{patch + 1}-alpha",
                  f"{major}.{minor}.{patch}-alpha-2", f"{major}.{minor}.{patch}-alphabet",
                  f"{major}0.{minor}.{patch}-alpha", f"{major}.{minor}.{patch}0-alpha", "X.Y.Z-alpha")
        with (self.root / "README.md").open("a", encoding="utf-8") as handle:
            handle.write("\n" + " ".join(others) + "\n")
        self.assertGreater(bump.check(self.root), 0)

    def test_a_missing_page_is_an_error_not_a_pass(self) -> None:
        (self.root / "docs/INSTALLATION.md").unlink()
        code, _, error = run(self.root, "check")
        self.assertEqual(code, 1)
        self.assertIn("docs/INSTALLATION.md", error)

    def test_unreadable_sources_are_reported_not_trusted(self) -> None:
        cases = {
            "invalid TOML": ("Cargo.toml", lambda path: path.write_text("[workspace.package\n")),
            "no workspace version": ("Cargo.toml", lambda path: path.write_text("[workspace]\nmembers = []\n")),
            "malformed version": ("Cargo.toml", lambda path: path.write_text(
                '[workspace.package]\nversion = "0.0.7-beta"\n')),
            "carriage returns": (bump.CHANGELOG, lambda path: path.write_bytes(path.read_bytes().replace(b"\n", b"\r\n"))),
            "not UTF-8": (bump.CHANGELOG, lambda path: path.write_bytes(b"\xff\xfe")),
            "oversized": (bump.CHANGELOG, lambda path: path.write_bytes(b"x" * (bump.MAX_FILE_BYTES + 1))),
            "empty changelog": (bump.CHANGELOG, lambda path: path.write_text("")),
            "metainfo without releases": (self.metainfo(), lambda path: path.write_text(
                '<component><releases></releases></component>')),
            "metainfo not XML": (self.metainfo(), lambda path: path.write_text("<component>")),
        }
        for name, (relative, damage) in cases.items():
            with self.subTest(case=name):
                scratch = self.root.parent / name.replace(" ", "-")
                shutil.copytree(self.root, scratch)
                damage(scratch / relative)
                code, _, error = run(scratch, "check")
                self.assertEqual(code, 1)
                self.assertTrue(error.startswith("version_bump: "), error)
                self.assertNotIn(str(scratch), error)

    def test_a_symlinked_version_file_is_refused(self) -> None:
        target = self.root / bump.CHANGELOG
        real = self.root / "changelog.real"
        shutil.move(target, real)
        try:
            os.symlink(real, target)
        except (OSError, NotImplementedError):
            self.skipTest("symbolic links are unavailable")
        code, _, error = run(self.root, "check")
        self.assertEqual(code, 1)
        self.assertIn("regular file", error)

    def test_repository_validation_runs_the_check(self) -> None:
        source = (ROOT / "tools/ci/validate_repository.py").read_text(encoding="utf-8")
        self.assertIn("from version_bump import check as check_version_sources", source)
        self.assertIn("check_version_sources(ROOT)", source)


class SetTests(Fixture):
    def test_set_moves_every_version_bearing_file_and_nothing_else(self) -> None:
        before = snapshot(self.root)
        code, output, error = run(self.root, *bump_arguments(notes=(NOTE, "Second change.")))
        self.assertEqual((code, error), (0, ""), output)
        after = snapshot(self.root)
        changed = {name for name in after if before.get(name) != after[name]}
        self.assertEqual(changed, {"Cargo.toml", "Cargo.lock", "fuzz/Cargo.lock", "librio-wasm/Cargo.toml",
                                   bump.CHANGELOG, self.metainfo()})
        self.assertEqual(set(after), set(before), "no temporary file may remain")
        for relative in ("Cargo.toml", "Cargo.lock", "fuzz/Cargo.lock", "librio-wasm/Cargo.toml"):
            with self.subTest(file=relative):
                text = (self.root / relative).read_text(encoding="utf-8")
                self.assertNotIn(self.old, text)
                original = (self.template_path(relative)).read_text(encoding="utf-8")
                self.assertEqual(text, original.replace(self.old, NEW))
        self.assertGreater(bump.check(self.root), 0)

    def template_path(self, relative: str) -> Path:
        return Path(self.template.name) / relative

    def test_set_writes_the_debian_entry_and_the_appstream_release(self) -> None:
        code, _, error = run(self.root, *bump_arguments(notes=(NOTE, "Second change.")))
        self.assertEqual((code, error), (0, ""))
        original = self.template_path(bump.CHANGELOG).read_text(encoding="utf-8")
        maintainer = re.search(r" -- (.+?)  \w{3}, ", original)[1]
        entry = (f"automexia-terminal ({NEW.replace('-', '~')}-1) unstable; urgency=medium\n\n  * {NOTE}\n"
                 f"  * Second change.\n\n -- {maintainer}  "
                 f"{bump.rfc2822_date(datetime.date.fromisoformat(DATE))} 00:00:00 +0000\n\n")
        self.assertEqual((self.root / bump.CHANGELOG).read_text(encoding="utf-8"), entry + original)
        release = f'<release version="{NEW}" date="{DATE}" type="development" />'
        original_metainfo = self.template_path(self.metainfo()).read_text(encoding="utf-8")
        updated = (self.root / self.metainfo()).read_text(encoding="utf-8")
        self.assertEqual(updated, original_metainfo.replace("<releases>", "<releases>" + release, 1))

    def test_the_debian_bullets_can_come_from_the_highlights_of_the_release_notes(self) -> None:
        notes = self.root / "docs/public-release/notes" / f"{NEW}.md"
        notes.parent.mkdir(parents=True)
        notes.write_text(
            f"# Automexia Terminal {NEW}\n\n## Highlights\n\n<!-- DRAFT: review -->\n\n"
            "- DRAFT: Add a thing.\n- Fix another thing.\n\n## Choose your download\n", encoding="utf-8")
        code, _, err = run(self.root, "set", NEW, "--date", DATE, "--no-git-tags", "--from-release-notes")
        self.assertEqual((code, err), (0, ""))
        entry = (self.root / bump.CHANGELOG).read_text(encoding="utf-8").split("\n\n -- ", 1)[0]
        self.assertIn("  * Add a thing.\n  * Fix another thing.", entry)
        self.assertNotIn("DRAFT", entry)

    def test_the_release_notes_flag_refuses_a_missing_file_a_second_source_and_no_highlights(self) -> None:
        before = snapshot(self.root)
        code, _, err = run(self.root, "set", NEW, "--date", DATE, "--no-git-tags", "--from-release-notes")
        self.assertEqual(code, 1)
        self.assertIn("could not read the highlights of the release notes", err)
        code, _, err = run(self.root, *bump_arguments(NEW, DATE, (NOTE,), "--from-release-notes"))
        self.assertEqual(code, 1)
        self.assertIn("either --note or --from-release-notes", err)
        notes = self.root / "docs/public-release/notes" / f"{NEW}.md"
        notes.parent.mkdir(parents=True)
        notes.write_text(f"# Automexia Terminal {NEW}\n\n## Highlights\n\n## Choose your download\n", encoding="utf-8")
        before[f"docs/public-release/notes/{NEW}.md"] = hashlib.sha256(notes.read_bytes()).hexdigest()
        code, _, err = run(self.root, "set", NEW, "--date", DATE, "--no-git-tags", "--from-release-notes")
        self.assertEqual(code, 1)
        self.assertIn("between 1 and", err)
        self.assertEqual(snapshot(self.root), before)

    def test_set_leaves_the_release_pages_version_free(self) -> None:
        pages = {relative: (self.root / relative).read_bytes() for relative in bump.VERSION_FREE_DOCUMENTS}
        self.assertEqual(run(self.root, *bump_arguments())[0], 0)
        self.assertEqual({relative: (self.root / relative).read_bytes() for relative in pages}, pages)
        self.assertEqual(run(self.root, "check")[0], 0)

    def test_a_new_alpha_needs_no_change_under_tools_ci(self) -> None:
        self.assertEqual(run(self.root, *bump_arguments())[0], 0)
        self.assertEqual(first_alpha.current_alpha(self.root), (NEW, "v" + NEW))
        for field, expected in (("tag", "v" + NEW), ("native", NEW.removesuffix("-alpha")), ("prerelease", "true")):
            with self.subTest(field=field):
                result = subprocess.run([sys.executable, str(ROOT / "tools/ci/release_identity.py"), field, NEW],
                                        capture_output=True, text=True, timeout=10)
                self.assertEqual((result.returncode, result.stdout.strip()), (0, expected))
        identity.assert_newer(NEW, [f"v{self.old}", "0.0.1_alpha"])

    def test_set_also_handles_the_next_alpha_a_stable_release_and_a_minor(self) -> None:
        major, minor, patch = (int(part) for part in identity.native_version(self.old).split("."))
        cases = [(f"{major}.{minor + 1}.0-alpha", f"{major}.{minor + 1}.0~alpha-1", "development"),
                 (f"{major + 1}.0.0", f"{major + 1}.0.0-1", "stable")]
        if identity.is_alpha(self.old):
            cases.append((f"{major}.{minor}.{patch}", f"{major}.{minor}.{patch}-1", "stable"))
        for version, header, kind in cases:
            with self.subTest(version=version):
                scratch = self.root.parent / version
                shutil.copytree(self.root, scratch)
                code, _, error = run(scratch, *bump_arguments(version))
                self.assertEqual((code, error), (0, ""))
                self.assertTrue((scratch / bump.CHANGELOG).read_text(encoding="utf-8")
                                .startswith(f"automexia-terminal ({header}) unstable"))
                self.assertIn(f'<release version="{version}" date="{DATE}" type="{kind}" />',
                              (scratch / self.metainfo()).read_text(encoding="utf-8"))
                self.assertEqual(identity.cargo_version(scratch), version)

    def test_a_second_bump_follows_the_first_and_repeating_it_is_refused(self) -> None:
        self.assertEqual(run(self.root, *bump_arguments())[0], 0)
        code, _, error = run(self.root, *bump_arguments())
        self.assertEqual(code, 1)
        self.assertIn("not newer", error)
        self.assertEqual(run(self.root, *bump_arguments(SECOND, SECOND_DATE))[0], 0)
        self.assertEqual(identity.cargo_version(self.root), SECOND)
        self.assertGreater(bump.check(self.root), 0)

    def test_invalid_requests_are_refused_and_write_nothing(self) -> None:
        before = snapshot(self.root)
        cases = {
            "beta suffix": bump_arguments("0.0.7-beta"),
            "leading zero": bump_arguments("00.0.7-alpha"),
            "patch above 65535": bump_arguments("0.0.65536-alpha"),
            "major above 255": bump_arguments("256.0.0-alpha"),
            "trailing newline": bump_arguments("0.0.7-alpha\n"),
            "uppercase suffix": bump_arguments("0.0.7-ALPHA"),
            "build metadata": bump_arguments("0.0.7+build"),
            "same version": bump_arguments(self.old),
            "older alpha": bump_arguments("0.0.5-alpha"),
            "older stable": bump_arguments("0.0.5"),
            "not above the latest tag": bump_arguments(NEW, DATE, (NOTE,), "--published-tag", f"v{SECOND}"),
            "equal to a published tag": bump_arguments(NEW, DATE, (NOTE,), "--published-tag", f"v{NEW}"),
            "not above the first alpha tag": bump_arguments("0.0.1-alpha", DATE, (NOTE,),
                                                            "--published-tag", "0.0.1_alpha"),
            "date not a date": bump_arguments(NEW, "2026-02-30"),
            "date in another format": bump_arguments(NEW, "20261227"),
            "date with time": bump_arguments(NEW, "2026-12-27T10:00"),
            "date before the newest release": bump_arguments(
                NEW, (datetime.date.fromisoformat(DATE) - datetime.timedelta(days=8)).isoformat()),
            "no notes": bump_arguments(NEW, DATE, ()),
            "empty note": bump_arguments(NEW, DATE, ("",)),
            "multi-line note": bump_arguments(NEW, DATE, ("one\ntwo",)),
            "padded note": bump_arguments(NEW, DATE, (" padded",)),
            "control character in a note": bump_arguments(NEW, DATE, ("bell\x07",)),
            "oversized note": bump_arguments(NEW, DATE, ("x" * 301,)),
            "too many notes": bump_arguments(NEW, DATE, tuple(f"note {index}" for index in range(17))),
        }
        for name, arguments in cases.items():
            with self.subTest(case=name):
                code, output, error = run(self.root, *arguments)
                self.assertEqual(code, 1, output)
                self.assertTrue(error.startswith("version_bump: "), error)
                self.assertEqual(snapshot(self.root), before)

    def test_ignored_foreign_tags_do_not_block_a_release(self) -> None:
        code, _, error = run(self.root, *bump_arguments(NEW, DATE, (NOTE,), "--published-tag", "nightly",
                                                         "--published-tag", f"v{self.old}",
                                                         "--published-tag", "refs/tags/v9.9.9"))
        self.assertEqual((code, error), (0, ""))

    def test_an_unsupported_dependency_layout_is_refused_before_anything_is_written(self) -> None:
        self.edit("librio-wasm/Cargo.toml", f'librio = {{ path = "../librio", version = "{self.old}", '
                  'default-features = false }',
                  f'[dependencies.librio]\npath = "../librio"\nversion = "{self.old}"\ndefault-features = false\n#')
        before = snapshot(self.root)
        code, _, error = run(self.root, *bump_arguments())
        self.assertEqual(code, 1)
        self.assertIn("nothing was written", error)
        self.assertEqual(snapshot(self.root), before)

    def test_a_failed_write_restores_the_files_already_replaced(self) -> None:
        before = snapshot(self.root)
        real = os.replace
        calls = []

        def failing(source, target):
            calls.append(target)
            if len(calls) == 3:
                raise PermissionError(13, "Permission denied")
            return real(source, target)

        with mock.patch.object(bump.os, "replace", failing):
            code, _, error = run(self.root, *bump_arguments())
        self.assertEqual(code, 1)
        self.assertIn("restored", error)
        self.assertEqual(snapshot(self.root), before)

    def test_published_git_tags_are_read_and_a_missing_git_only_warns(self) -> None:
        git = shutil.which("git")
        if git is None:
            self.skipTest("git is unavailable")
        environment = {**os.environ, "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@example.invalid",
                       "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": "t@example.invalid"}
        for arguments in (["init", "-q", "."], ["add", "-A"], ["commit", "-q", "-m", "fixture"],
                          ["tag", "-a", f"v{SECOND}", "-m", "fixture"], ["tag", "nightly"]):
            subprocess.run([git, *arguments], cwd=self.root, env=environment, check=True,
                           capture_output=True, timeout=60)
        arguments = ["set", NEW, "--date", DATE, "--note", NOTE]
        before = snapshot(self.root)
        code, _, error = run(self.root, *arguments)
        self.assertEqual(code, 1)
        self.assertIn(SECOND, error)
        self.assertEqual(snapshot(self.root), before)
        with mock.patch.object(bump.subprocess, "run", side_effect=FileNotFoundError("git")):
            code, _, error = run(self.root, *arguments)
        self.assertEqual(code, 0)
        self.assertIn("warning: published tags were not checked", error)


if __name__ == "__main__":
    unittest.main(verbosity=2)
