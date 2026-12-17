#!/usr/bin/env python3
"""Real Bash, Zsh and Fish sessions: the `ssh` helper of the shell integration.

The helper must route a typed `ssh` through `automexia +ssh --integration
terminal` only when the session's own Automexia CLI is usable, and must otherwise
leave `ssh` exactly as the system provides it. It must never shadow a function or
alias the user defined, must be switchable off, and must stay inert outside an
Automexia session. The CLI and the SSH client are fixtures that only record the
arguments they receive; no network or real SSH client is involved.
"""
from __future__ import annotations

import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
ARGUMENTS = ["-p", "2222", "fixture host", "printf '%s' \"$HOME; spaces\"", "-"]

SHELLS = {
    "bash": ("bash/automexia.bash", ["bash", "--noprofile", "--norc", "-c"]),
    "zsh": ("zsh/automexia.zsh", ["zsh", "-f", "-c"]),
    "fish": ("fish/automexia.fish", ["fish", "--no-config", "-c"]),
}


def recorder(path: Path, record: Path, status: int) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    # One argument per line, NUL-free, so quoting mistakes show up exactly.
    path.write_text(
        "#!/bin/sh\n"
        f'for argument in "$@"; do printf "%s\\n" "$argument" >> {record}; done\n'
        f'printf "%s\\n" "--end--" >> {record}\n'
        f"exit {status}\n"
    )
    path.chmod(0o755)


def run(shell: str, workdir: Path, *, environment: dict[str, str], prelude: str = "",
        arguments: list[str] | None = None) -> tuple[int, str]:
    relative, command = SHELLS[shell]
    script = str(ROOT / "shell-integration" / relative)
    body = {
        "bash": f'{prelude}\n. "$1"; shift\nssh "$@"; printf "%s" "$?" > "$STATUS_FILE"',
        "zsh": f'{prelude}\nsource "$1"; shift\nssh "$@"; printf "%s" "$?" > "$STATUS_FILE"',
        "fish": f'{prelude}\nsource $argv[1]\nssh $argv[2..-1]\nprintf "%s" $status > "$STATUS_FILE"',
    }[shell]
    status_file = workdir / "status"
    status_file.unlink(missing_ok=True)
    env = dict(environment, STATUS_FILE=str(status_file))
    argv = command + [body]
    if shell == "bash":
        argv += ["automexia-test", script]
    elif shell == "zsh":
        argv += ["automexia-test", script]
    else:
        argv += [script]
    argv += ARGUMENTS if arguments is None else arguments
    result = subprocess.run(argv, cwd=workdir, env=env, capture_output=True, timeout=60)
    assert status_file.exists(), (shell, result.stderr.decode(errors="replace"))
    return int(status_file.read_text()), result.stderr.decode(errors="replace")


def calls(record: Path) -> list[list[str]]:
    if not record.exists():
        return []
    invocations, current = [], []
    for line in record.read_text().splitlines():
        if line == "--end--":
            invocations.append(current)
            current = []
        else:
            current.append(line)
    return invocations


def main() -> int:
    ran = 0
    for shell in SHELLS:
        if shutil.which(shell) is None:
            print(f"EXTERNAL: ssh helper test needs {shell}")
            continue
        with tempfile.TemporaryDirectory(prefix="automexia-ssh-function-") as temporary:
            base = Path(temporary)
            ssh_record = base / "ssh-calls"
            cli_record = base / "cli-calls"
            recorder(base / "bin" / "ssh", ssh_record, 41)
            recorder(base / "cli" / "automexia", cli_record, 37)
            nonexecutable = base / "cli" / "not-executable"
            nonexecutable.write_text("#!/bin/sh\nexit 0\n")
            nonexecutable.chmod(0o644)
            windows_binary = base / "cli" / "automexia.exe"
            recorder(windows_binary, cli_record, 37)

            def session(**extra: str) -> dict[str, str]:
                environment = {
                    "PATH": f"{base / 'bin'}:/usr/bin:/bin",
                    "HOME": str(base),
                    "TERM_PROGRAM": "Automexia",
                    "AUTOMEXIA_SHELL_INTEGRATION": "1",
                    "AUTOMEXIA_AMX": "0",
                    "AUTOMEXIA_PLAIN_LS": "1",
                    "AUTOMEXIA_CLI": str(base / "cli" / "automexia"),
                }
                environment.update(extra)
                return environment

            def fresh() -> None:
                for record in (ssh_record, cli_record):
                    record.unlink(missing_ok=True)

            # The session CLI receives the exact arguments after `--`, and its
            # exit status becomes the command's status.
            fresh()
            status, error = run(shell, base, environment=session())
            assert status == 37, (shell, status, error)
            assert calls(cli_record) == [
                ["+ssh", "--integration", "terminal", "--"] + ARGUMENTS
            ], (shell, calls(cli_record))
            assert calls(ssh_record) == [], shell

            # Plain `ssh` with no arguments is still passed on, not swallowed.
            fresh()
            status, error = run(shell, base, environment=session(), arguments=[])
            assert status == 37 and calls(cli_record) == [
                ["+ssh", "--integration", "terminal", "--"]
            ], (shell, status, error)

            # Anything that makes the session CLI unusable leaves system ssh as is.
            for label, value in [
                ("unset", None),
                ("missing", str(base / "cli" / "missing")),
                ("not executable", str(nonexecutable)),
                ("windows executable", str(windows_binary)),
                ("empty", ""),
            ]:
                fresh()
                extra = {} if value is None else {"AUTOMEXIA_CLI": value}
                environment = session(**extra)
                if value is None:
                    del environment["AUTOMEXIA_CLI"]
                status, error = run(shell, base, environment=environment)
                assert status == 41, (shell, label, status, error)
                assert calls(ssh_record) == [ARGUMENTS], (shell, label, calls(ssh_record))
                assert calls(cli_record) == [], (shell, label)

            # The switch, and sessions that are not Automexia's, define nothing.
            for label, environment in [
                ("AUTOMEXIA_SSH=0", session(AUTOMEXIA_SSH="0")),
                ("integration disabled", session(AUTOMEXIA_SHELL_INTEGRATION="0")),
                ("outside Automexia", {
                    key: value for key, value in session().items()
                    if key not in ("TERM_PROGRAM", "AUTOMEXIA_SHELL_INTEGRATION")
                }),
            ]:
                fresh()
                status, error = run(shell, base, environment=environment)
                assert status == 41, (shell, label, status, error)
                assert calls(ssh_record) == [ARGUMENTS], (shell, label)
                assert calls(cli_record) == [], (shell, label)

            # A function or alias of the user's own is never replaced.
            user_function = {
                "bash": 'ssh() { printf "%s" user >> "$USER_RECORD"; return 5; }',
                "zsh": 'ssh() { printf "%s" user >> "$USER_RECORD"; return 5 }',
                "fish": 'function ssh; printf "%s" user >> "$USER_RECORD"; return 5; end',
            }[shell]
            fresh()
            user_record = base / "user-record"
            user_record.unlink(missing_ok=True)
            status, error = run(
                shell, base,
                environment=session(USER_RECORD=str(user_record)),
                prelude=user_function,
            )
            assert status == 5 and user_record.read_text() == "user", (shell, status, error)
            assert calls(cli_record) == [] and calls(ssh_record) == [], shell
            if shell in ("bash", "zsh"):
                fresh()
                user_record.unlink(missing_ok=True)
                alias = "alias ssh='printf user >> \"$USER_RECORD\"; false'"
                if shell == "bash":
                    alias = "shopt -s expand_aliases\n" + alias
                status, error = run(
                    shell, base,
                    environment=session(USER_RECORD=str(user_record)),
                    prelude=alias, arguments=["x"],
                )
                assert calls(cli_record) == [], (shell, "alias was replaced", error)
                assert user_record.exists() or shell == "zsh", (shell, "alias not used", error)
            ran += 1
    if ran == 0:
        print("EXTERNAL: no supported shell was available")
        return 0
    print(f"PASS: ssh helper routes typed ssh through the session CLI in {ran} real shell(s) "
          "and otherwise leaves system ssh untouched")
    return 0


if __name__ == "__main__":
    sys.exit(main())
