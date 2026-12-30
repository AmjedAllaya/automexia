"""The console tests run beside the pinned console, never in Cargo's folders."""

import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest import mock

import windows_conpty_tests as console_tests


def message(executable, test=True, reason="compiler-artifact"):
    return json.dumps({"reason": reason, "executable": executable, "profile": {"test": test},
                       "manifest_path": "/work/teletypewriter/Cargo.toml"})


class ConsoleTestRunnerTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory(prefix="conpty-runner-")
        self.addCleanup(temporary.cleanup)
        self.deps = Path(temporary.name)
        self.program = self.deps / "teletypewriter-1234.exe"
        self.program.write_bytes(b"inert test program")
        self.addCleanup(mock.patch.stopall)
        self.prepare = mock.patch.object(console_tests.runtime, "prepare_runtime").start()
        mock.patch.object(console_tests.runtime, "pe_architecture", return_value="x64").start()
        mock.patch.object(console_tests.runtime, "runtime_version", return_value="9.9.9").start()

    def cargo(self, result="test result: ok. 3 passed; 0 failed; 0 ignored;", code=0):
        calls = []
        def run(argv, **kwargs):
            calls.append((argv, kwargs))
            if argv[0] == "cargo":
                return subprocess.CompletedProcess(argv, 0, "   Compiling x\n" + message(str(self.program)))
            self.assertTrue(Path(argv[0]).is_file(), "the program is copied before it runs")
            return subprocess.CompletedProcess(argv, code, result)
        return run, calls

    def test_only_test_programs_are_taken_from_cargo_messages(self):
        output = "\n".join(["warning: text", message("/work/a.exe"), message("/work/b.exe", test=False),
                            message(None), message("/work/c.exe", reason="compiler-message")])
        self.assertEqual(console_tests.test_programs(output),
                         [(Path("/work/a.exe"), Path("/work/teletypewriter"))])

    def test_the_program_runs_from_a_fresh_folder_with_the_console_beside_it(self):
        run, calls = self.cargo()
        console_tests.run_selection(("-p", "teletypewriter"), ("--ignored",), run=run)
        build, started = calls
        self.assertEqual(started[0][1:], ["--ignored"])
        self.assertIn("--no-run", build[0])
        folder = Path(started[0][0]).parent
        self.assertNotEqual(folder, self.deps)
        self.prepare.assert_called_once_with(folder, "x64")
        self.assertEqual(started[1]["cwd"], Path("/work/teletypewriter"))
        self.assertEqual(started[1]["env"]["CARGO_MANIFEST_DIR"], str(Path("/work/teletypewriter")))
        self.assertFalse(folder.exists())
        self.assertEqual(sorted(self.deps.iterdir()), [self.program])

    def test_a_failure_or_no_test_at_all_fails(self):
        run, _ = self.cargo(code=101)
        with self.assertRaisesRegex(SystemExit, "failed beside the bundled console"):
            console_tests.run_selection(("-p", "teletypewriter"), run=run)
        run, _ = self.cargo(result="test result: ok. 0 passed; 0 failed; 0 ignored;")
        with self.assertRaises(ValueError):
            console_tests.run_selection(("-p", "teletypewriter"), run=run)

    def test_the_long_table_tests_run_only_for_a_new_console(self):
        with mock.patch.object(console_tests.published_update, "paths_changed", return_value=False) as changed:
            self.assertEqual(console_tests.selections("a" * 40), console_tests.ALWAYS)
        changed.assert_called_once_with("a" * 40, (console_tests.RECIPE_PATH,))
        with mock.patch.object(console_tests.published_update, "paths_changed", return_value=True):
            self.assertEqual(console_tests.selections("a" * 40),
                             console_tests.ALWAYS + console_tests.ON_NEW_CONSOLE)
        self.assertTrue((console_tests.ROOT / console_tests.RECIPE_PATH).is_file())


if __name__ == "__main__":
    unittest.main()
