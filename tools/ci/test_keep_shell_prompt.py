#!/usr/bin/env python3
"""Real Bash and Zsh sessions with `keep-shell-prompt`: the person's own prompt
stays, with Automexia's command marks around it.

Without the setting the integration must still replace the prompt, so the same
profile is run both ways.
"""
from __future__ import annotations

from pathlib import Path
import os
import shutil
import tempfile
import unittest

from test_prompt_width import POSIX, ROOT, Session

START = b"\x1b]133;A;aid="
INPUT = b"\x1b]133;B\x07"
OUTPUT = b"\x1b]133;C\x07"
OWN_STYLE = b"SetUserVar=automexia_prompt_style=b3du\x07"
DEFAULT_STYLE = b"SetUserVar=automexia_prompt_style=\x07"
GLYPH = "\u03bb".encode("utf-8")


class KeptSession(Session):
    """A session whose profile sets a prompt before the integration loads."""

    def __init__(self, shell: str, profile: str, directory: Path, keep: bool) -> None:
        integration = ROOT / "shell-integration" / shell / f"automexia.{shell}"
        super().__init__(
            shell,
            "C.UTF-8",
            directory,
            profile=f"{profile}\nsource '{integration}'\n",
            environment={"AUTOMEXIA_KEEP_PROMPT": "1"} if keep else {},
        )

    def run(self, command: str) -> bytes:
        """Run a command and return what it printed up to the next prompt."""
        start = len(self.output)
        self.send(command + "\r")
        if not self.read_until(lambda: INPUT in self.output[start:]):
            raise AssertionError(f"no prompt: {bytes(self.output[start:])[-400:]!r}")
        return bytes(self.output[start:])


@unittest.skipUnless(POSIX, "needs a POSIX pseudo-terminal")
class KeepShellPromptTests(unittest.TestCase):
    def session(self, shell: str, profile: str, keep: bool = True) -> KeptSession:
        if not shutil.which(shell):
            self.skipTest(f"{shell} is not installed")
        temporary = tempfile.TemporaryDirectory(prefix="automexia-keep-prompt-")
        self.addCleanup(temporary.cleanup)
        session = KeptSession(shell, profile, Path(temporary.name), keep)
        self.addCleanup(session.close)
        session.prompt()
        return session

    def assert_kept(self, printed: bytes, *texts: bytes) -> None:
        """One start mark, then the person's prompt, then the input mark."""
        prompt = printed[: printed.rindex(INPUT)]
        self.assertEqual(prompt.count(START), 1, printed)
        shown = prompt[prompt.index(START):]
        for text in texts:
            self.assertIn(text, shown, printed)
        self.assertNotIn(GLYPH, printed)

    def test_bash_keeps_a_prompt_set_once(self) -> None:
        session = self.session("bash", "PS1='OWN> '")
        self.assertIn(OWN_STYLE, session.output)
        for _ in range(3):
            # Marks must not pile up on a prompt that is never rebuilt.
            self.assert_kept(session.run("true"), b"OWN> ")

    def test_bash_keeps_a_prompt_rebuilt_by_a_hook(self) -> None:
        profile = (
            "own_prompt() { local code=$?; PS1=\"top $code\\nOWN> \"; }\n"
            "PROMPT_COMMAND=own_prompt\n"
            "PS0='<ps0>'"
        )
        session = self.session("bash", profile)
        printed = session.run("false")
        self.assertIn(OUTPUT, printed)
        self.assertIn(b"<ps0>", printed)
        self.assertIn(b"\x1b]133;D;1\x07", printed)
        self.assert_kept(printed, b"top 1", b"OWN> ")
        self.assert_kept(session.run("true"), b"top 0", b"OWN> ")

    def test_zsh_keeps_a_prompt_set_once(self) -> None:
        session = self.session("zsh", "PROMPT='%(?..failed )OWN> '")
        self.assertIn(OWN_STYLE, session.output)
        printed = session.run("false")
        self.assertIn(OUTPUT, printed)
        self.assert_kept(printed, b"failed", b"OWN> ")
        self.assert_kept(session.run("true"), b"OWN> ")

    def test_zsh_keeps_a_prompt_rebuilt_by_a_hook(self) -> None:
        profile = (
            "own_prompt() { PROMPT=$'top\\nOWN> ' }\n"
            "precmd_functions+=(own_prompt)"
        )
        session = self.session("zsh", profile)
        for _ in range(2):
            self.assert_kept(session.run("true"), b"top", b"OWN> ")

    def test_the_prompt_is_replaced_without_the_setting(self) -> None:
        for shell, profile in (("bash", "PS1='OWN> '"), ("zsh", "PROMPT='OWN> '")):
            with self.subTest(shell=shell):
                session = self.session(shell, profile, keep=False)
                printed = session.run("true")
                self.assertIn(DEFAULT_STYLE, printed)
                self.assertIn(GLYPH, printed)
                self.assertNotIn(b"OWN> ", printed)


if __name__ == "__main__":
    unittest.main()
