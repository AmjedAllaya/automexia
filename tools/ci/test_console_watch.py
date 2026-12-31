"""The daily watch reports a newer bundled Windows console; run its real steps."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import textwrap
import unittest

import release_train


ROOT = Path(__file__).resolve().parents[2]
WORKFLOW = ROOT / ".github/workflows/dependency-watch.yml"


def step_script(name):
    step = WORKFLOW.read_text(encoding="utf-8").split(f"      - name: {name}\n", 1)[1]
    step = step.split("\n      - name: ", 1)[0]
    lines = step.split("        run: |\n", 1)[1].splitlines(keepends=True)
    body = []
    for line in lines:
        if line.strip() and not line.startswith("          "):
            break
        body.append(line)
    return textwrap.dedent("".join(body))


@unittest.skipUnless(os.name == "posix" and shutil.which("bash") and shutil.which("jq"),
                     "the steps need the bash and jq of the hosted Linux runner")
class ConsoleWatchTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory(prefix="console-watch-")
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        recipe = self.root / "packaging/windows/conpty-runtime.json"
        recipe.parent.mkdir(parents=True)
        self.recipe = recipe
        self.pin("1.9.261218001")
        self.tools = self.root / "bin"
        self.tools.mkdir()
        self.output = self.root / "output"
        self.log = self.root / "gh.log"

    def pin(self, version):
        self.recipe.write_text(json.dumps({"package": {"version": version}}), encoding="utf-8")

    def stub(self, name, script):
        path = self.tools / name
        path.write_text("#!/bin/sh\n" + script, encoding="utf-8")
        path.chmod(0o755)

    def run_step(self, name, **environment):
        env = dict(os.environ, PATH=f"{self.tools}{os.pathsep}{os.environ['PATH']}",
                   RUNNER_TEMP=str(self.root), GITHUB_OUTPUT=str(self.output), **environment)
        # The same shell options GitHub uses for `shell: bash`.
        return subprocess.run(["bash", "--noprofile", "--norc", "-eo", "pipefail", "-c", step_script(name)],
                              cwd=self.root, env=env, capture_output=True, text=True, timeout=60)

    def compare(self, *published):
        index = self.root / "index.json"
        index.write_text(json.dumps({"versions": list(published)}), encoding="utf-8")
        self.stub("curl", f"cat '{index}'\n")
        self.output.write_text("", encoding="utf-8")
        result = self.run_step("Compare the bundled Windows console with NuGet")
        outputs = dict(line.split("=", 1) for line in self.output.read_text().splitlines())
        return result, outputs

    def test_the_newest_stable_release_is_compared_by_number(self):
        for published, status, latest in (
            (["1.9.261218001", "1.9.261001001", "9.0.0-preview"], "current", "1.9.261218001"),
            (["1.9.261218001", "1.10.260101001"], "behind", "1.10.260101001"),
            (["1.10.0", "1.9.0"], "behind", "1.10.0"),
            (["1.8.260101001"], "current", "1.8.260101001"),
        ):
            with self.subTest(published=published):
                result, outputs = self.compare(*published)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual((outputs["status"], outputs["latest"]), (status, latest))
                self.assertEqual("::warning " in result.stdout, status == "behind")

    def test_a_failed_or_unusable_answer_fails_the_step(self):
        self.stub("curl", "exit 22\n")
        self.output.write_text("", encoding="utf-8")
        self.assertNotEqual(self.run_step("Compare the bundled Windows console with NuGet").returncode, 0)
        result, outputs = self.compare("1.0.0-preview")
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(outputs, {})

    def issue_calls(self, status, open_issues):
        listing = self.root / "issues.json"
        listing.write_text(json.dumps(open_issues), encoding="utf-8")
        self.log.write_text("", encoding="utf-8")
        self.stub("gh", f"if [ \"$2\" = list ]; then cat '{listing}'; else echo \"$2 $3\" >> '{self.log}'; fi\n")
        result = self.run_step("Open, refresh or close the console issue",
                               STATUS=status, PINNED="1.9.0", LATEST="1.10.0")
        self.assertEqual(result.returncode, 0, result.stderr)
        return self.log.read_text().split("\n")[:-1]

    def test_one_issue_is_opened_refreshed_and_closed(self):
        title = "Dependency watch: a newer Windows console is available"
        mine = [{"number": 7, "title": title}]
        self.assertEqual(self.issue_calls("behind", []), ["create --title"])
        self.assertEqual(self.issue_calls("behind", mine), ["edit 7"])
        self.assertEqual(self.issue_calls("current", mine), ["close 7"])
        self.assertEqual(self.issue_calls("current", []), [])
        # An older console must not hold a release as a failing audit does.
        self.assertNotEqual(title, release_train.DEPENDENCY_WATCH_TITLE)
        self.assertIn(title, step_script("Open, refresh or close the console issue"))


if __name__ == "__main__":
    unittest.main()
