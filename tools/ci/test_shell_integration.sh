#!/usr/bin/env bash
set -euo pipefail

# Exercise the production parser and publishers, including distro-neutral names.
python3 - "$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)" <<'PY_OS_IDENTITY'
import base64
import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import sys
import tempfile

root = Path(sys.argv[1])
helper = root / "shell-integration/posix/automexia-os.sh"
with tempfile.TemporaryDirectory(prefix="automexia-os-") as temporary:
    temp = Path(temporary)
    release = temp / "os-release"
    def detect(data, kernel="Linux"):
        release.write_bytes(data)
        result = subprocess.run(["sh", str(helper), str(release), kernel],
                                check=True, capture_output=True, timeout=5)
        return result.stdout.decode().splitlines()
    cases = [
        (b'NAME="Linux Mint"\nID=linuxmint\nVERSION_ID="22.2"\n', ["Linux Mint", "22.2"]),
        (b'NAME="LMDE"\nID=linuxmint\nVERSION_ID=7\n', ["LMDE", "7"]),
        (b'NAME="Debian GNU/Linux"\nID=debian\n', ["Debian GNU/Linux", ""]),
        (b'NAME="Fedora Linux"\n', ["Fedora Linux", ""]),
        (b'NAME=Arch\n', ["Arch", ""]),
        (b'NAME="An Unknown Distribution"\n', ["An Unknown Distribution", ""]),
        (b'PRETTY_NAME="Mint Custom Edition"\n', ["Mint Custom Edition", ""]),
        (b'ID=custom-distro\n', ["custom-distro", ""]),
        (b'NAME=""\nID=alpine\n', ["alpine", ""]),
        (b'NAME=Old\nNAME="New Edition"\n', ["New Edition", ""]),
        (b'NAME="broken\nID=valid-id\n', ["valid-id", ""]),
        (b'NAME="a""b"\n', ["Linux", ""]),
        (b'NAME="bad\x1bname"\n', ["Linux", ""]),
        (b'NAME="' + b'x' * 257 + b'"\n', ["Linux", ""]),
        (b'NAME="Mint"\n' + b'#' * 65536, ["Linux", ""]),
        (b'# empty data\n', ["Linux", ""]),
        ('NAME="发行版"\n'.encode(), ["发行版", ""]),
        (b'NAME="Mint \\"Edition\\""\n', ['Mint "Edition"', ""]),
    ]
    for distro_id, name in [("manjaro", "Manjaro Linux"), ("opensuse-tumbleweed", "openSUSE Tumbleweed"),
                           ("nixos", "NixOS"), ("alpine", "Alpine Linux"), ("pop", "Pop!_OS"),
                           ("rhel", "Red Hat Enterprise Linux"), ("rocky", "Rocky Linux"),
                           ("almalinux", "AlmaLinux"), ("kali", "Kali GNU/Linux")]:
        assert detect(('NAME="' + name + '"\nID=' + distro_id + '\nID_LIKE=ubuntu\n').encode())[0] == name
        assert detect(('ID=' + distro_id + '\n').encode())[0] == distro_id
    for data, expected in cases:
        assert detect(data) == expected, (data[:64], expected, detect(data))
    for kernel, expected in [("Darwin", "macOS"), ("FreeBSD", "FreeBSD"), ("OpenBSD", "OpenBSD"), ("MINGW64_NT", "Windows")]:
        assert detect(b'NAME=Linux\n', kernel) == [expected, ""]
    marker = temp / "must-not-execute"
    payload = '$(touch ' + shlex.quote(str(marker)) + ')'
    assert detect(('NAME="' + payload + '"\n').encode())[0] == payload
    assert not marker.exists(), "os-release data was executed"
    release.unlink()
    assert subprocess.check_output(["sh", str(helper), str(release), "Linux"]).decode().splitlines() == ["Linux", ""]
    os.mkfifo(release)
    assert subprocess.run(["sh", str(helper), str(release), "Linux"], timeout=2, capture_output=True, check=True).stdout == b'Linux\n\n'
    release.unlink()
    release.write_text('NAME="Linux Mint"\nVERSION_ID="22.2"\n')
    for shell, relative, source in [
        ("bash", "bash/automexia.bash", '. "$1"; printf "%s%s" "$__automexia_identity_frame" "$__automexia_identity_frame"'),
        ("zsh", "zsh/automexia.zsh", 'source "$1"; printf "%s%s" "$__automexia_identity_frame" "$__automexia_identity_frame"'),
        ("fish", "fish/automexia.fish", 'source $argv[1]; __automexia_fish_prompt; __automexia_fish_prompt'),
    ]:
        if not shutil.which(shell):
            print("EXTERNAL: OS publisher test needs", shell)
            continue
        for flattened in [False, True]:
            directory = temp / (shell + ("-flat" if flattened else "-tree"))
            script = directory / ("integration." + shell if flattened else relative)
            script.parent.mkdir(parents=True)
            shutil.copyfile(root / "shell-integration" / relative, script)
            adapter = directory / ("automexia-os.sh" if flattened else "posix/automexia-os.sh")
            adapter.parent.mkdir(parents=True, exist_ok=True)
            calls = directory / "calls"
            adapter.write_text('printf x >> ' + shlex.quote(str(calls)) + '\nexec sh ' + shlex.quote(str(helper)) + ' ' + shlex.quote(str(release)) + ' Linux\n')
            env = dict(os.environ, TERM_PROGRAM="Automexia", AUTOMEXIA_SHELL_INTEGRATION="1", AUTOMEXIA_PLAIN_LS="1", AUTOMEXIA_AMX="0")
            env.pop("WSL_DISTRO_NAME", None)
            # Every shell on Linux parses the usual file in its own process; the
            # fixture takes the place of the system file, as the helper's first
            # argument does.
            in_process = sys.platform.startswith("linux")
            if in_process:
                env["AUTOMEXIA_OS_RELEASE_FILE"] = str(release)
            argv = [shell, "--no-config", "-c", source, str(script)] if shell == "fish" else [shell, "-c", source, "os-test", str(script)]
            # Flattened installs may be sourced by a bare relative filename.
            if flattened:
                argv[-1] = script.name
            result = subprocess.run(argv, cwd=script.parent, env=env, capture_output=True, check=True, timeout=10)
            values = re.findall(rb'SetUserVar=automexia_os_name=([^\x07]*)\x07', result.stdout)
            # Bash line 213 and Zsh line 150 deliberately emit a startup frame,
            # then this probe replays two cached frames. Fish emits only on prompts.
            expected_publications = 2 if shell == 'fish' else 3
            assert len(values) == expected_publications and all(base64.b64decode(v) == b'Linux Mint' for v in values), (shell, flattened, result.stderr, values)
            expected_calls = '' if in_process else 'x'
            assert (calls.read_text() if calls.exists() else '') == expected_calls, "OS files reread on each prompt"
            assert b'SetUserVar=automexia_distro=\x07' in result.stdout, "native distro leaked into WSL launch identity"
    print("PASS: OS parser fixtures and cached Bash/Zsh/Fish publishers")
PY_OS_IDENTITY

# The in-process Bash, Zsh and Fish parsers must give the helper's answer for
# every file they answer for, since the awk helper remains the reference for
# every shell on other systems. Compare them on the structural limits, quoting
# rules, key matching and a seeded generated corpus, and prove that a file the
# shell cannot read this way is handed to the helper. Fish has no byte-level
# strings, so it answers only for printable ASCII well inside the limits and
# hands every other file to the helper; the test pins exactly which files those
# are, so a parser that quietly declined everything would fail.
python3 - "$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)" "$BASH" <<'PY_OS_PARITY'
import os
import random
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

root, bash = Path(sys.argv[1]), sys.argv[2]
helper = root / "shell-integration/posix/automexia-os.sh"
# Each shell's argument vector for a driver script, the driver text (which
# appends status, name and version, NUL-separated, to the file named by its
# first argument for every file it is given: Zsh's prompt hooks also write to
# standard output) and the one-line program that prints the startup identity
# frames.
def fish_answers(data):
    """The files Fish's in-process parser answers for: printable ASCII and newlines,
    at most 60,000 bytes and 2,000 lines. Bytes that are not valid UTF-8 are kept
    by the read and sent to the helper like every other non-ASCII byte."""
    lines = data.split(b"\n")
    if data.endswith(b"\n") or not data:
        lines.pop()
    return (all(0x20 <= byte <= 0x7e or byte == 0x0a for byte in data)
            and len(data) <= 60000 and len(lines) <= 2000)

shells = [("bash", "bash/automexia.bash", [bash, "--noprofile", "--norc"],
           'out=$1; . "$2" >/dev/null 2>&1\nshift 2\nfor f in "$@"; do __automexia_os_identity "$f"; '
           'printf "%s\\0%s\\0%s\\0" "$?" "$__automexia_os_name" "$__automexia_os_version" >> "$out"; done\n',
           '. "$1"; printf "%s" "$__automexia_identity_frame"', None)]
if zsh := shutil.which("zsh"):
    shells.append(("zsh", "zsh/automexia.zsh", [zsh, "-f"],
                   'out=$1; source "$2" >/dev/null 2>&1\nshift 2\nfor f in "$@"; do __automexia_os_identity "$f"; '
                   'printf "%s\\0%s\\0%s\\0" "$?" "$__automexia_os_name" "$__automexia_os_version" >> "$out"; done\n',
                   'source "$1"; printf "%s" "$__automexia_identity_frame"', None))
else:
    print("EXTERNAL: Zsh os-release parity test needs zsh")
if fish := shutil.which("fish"):
    shells.append(("fish", "fish/automexia.fish", [fish, "--no-config"],
                   'set out $argv[1]\nsource $argv[2] >/dev/null 2>&1\nfor f in $argv[3..-1]\n'
                   '__automexia_os_identity $f\nset -l rc $status\n'
                   'printf "%s\\0%s\\0%s\\0" $rc "$__automexia_os_name" "$__automexia_os_version" >> $out\nend\n',
                   'source $argv[2]; __automexia_fish_prompt', fish_answers))
else:
    print("EXTERNAL: Fish os-release parity test needs fish")
rng = random.Random(20260209)
values = [
    b'"Linux Mint"', b"'Single Quoted'", b'bare', b'bare-word_1.2', b'""', b"''", b'', b'   ',
    b'"  padded  "', b'  "lead"', b'"trail"  \t', b'"a\\"b"', b'"a\\\\b"', b'"a\\$b"', b'"a\\`b"',
    b'"a\\nb"', b"'a\\\"b'", b'"a\'b"', b"'a\"b'", b'"a""b"', b"'a''b'", b'"unterminated',
    b'unterminated"', b'"end\\"', b'"\\', b'"', b"'", b'a b', b'a\tb', b'a"b', b"a'b", b'a\\b',
    b'"bad\x1bname"', b'"tab\there"', b'"del\x7f"', b'bare\r', b'"cr"\r',
    b'"' + b'x' * 256 + b'"', b'"' + b'x' * 257 + b'"', b'x' * 256, b'x' * 257,
    b'"' + b'y' * 1022 + b'"', b'"' + b'y' * 1023 + b'"', '"发行版"'.encode(), b'"caf\xc3\xa9"',
    b'"bad\xff\xfeutf"', b'22.04', b'7', b'"22.2"', b'$(touch x)', b'"$(touch x)"', b'`id`',
    b'"a\\\\\\"b"', b'"\\\\"', b'"\\a"', b'"\\\\\\\\"', b"'\\'", b'"x\\', b'"\\"', b'"a b" ',
    b'Mixed-Case', b'with.dots_and-dashes0',
]
keys = [b'NAME', b'PRETTY_NAME', b'ID', b'VERSION_ID', b'ID_LIKE', b'VERSION', b'VERSION_CODENAME',
        b'name', b' NAME', b'NAME ', b'NAME =', b'export NAME', b'NAME', b'ID', b'NAME', b'VERSION_ID']
fillers = [b'', b'# comment', b'#NAME=commented', b'HOME_URL="https://example.invalid/"', b'   ',
           b'\t', b'ANSI_COLOR="0;32"', b'=', b'NAME', b'ID']

def line():
    if rng.random() < 0.12:
        return rng.choice(fillers)
    return rng.choice(keys) + b'=' + rng.choice(values)

corpus = []
for _ in range(500):
    lines = [line() for _ in range(rng.choice([0, 1, 2, 3, 4, 5, 8, 12, 30]))]
    eol = rng.choice([b'\n', b'\n', b'\n', b'\r\n'])
    data = eol.join(lines)
    if lines and rng.random() < 0.8:
        data += eol
    corpus.append(data)
corpus += [b'NAME="Mint"\n' + b'#' * 65536, b'NAME="Mint"\n' + b'#' * 65520 + b'\n']
for total in (65534, 65535, 65536, 65537, 65538):
    body = b'NAME="Edge"\nVERSION_ID=1\n'
    pad = total - len(body) - 1
    corpus += [body + b'#' * pad + b'\n', body + b'#' * (pad + 1)]
for count in (2046, 2047, 2048, 2049, 2050):
    corpus += [b'NAME="Many"\n' + b'#\n' * (count - 1), b'NAME="Many"' + b'\n#' * (count - 1)]
# Files as distributions ship them, which every in-process parser must answer.
real_world = [
    b'PRETTY_NAME="Ubuntu 24.04 LTS"\nNAME="Ubuntu"\nVERSION_ID="24.04"\nVERSION="24.04 LTS (Noble Numbat)"\n'
    b'VERSION_CODENAME=noble\nID=ubuntu\nID_LIKE=debian\nHOME_URL="https://www.ubuntu.com/"\n'
    b'SUPPORT_URL="https://help.ubuntu.com/"\nUBUNTU_CODENAME=noble\nLOGO=ubuntu-logo\n',
    b'PRETTY_NAME="Debian GNU/Linux 12 (bookworm)"\nNAME="Debian GNU/Linux"\nVERSION_ID="12"\nVERSION_CODENAME=bookworm\nID=debian\n',
    b'NAME="Fedora Linux"\nVERSION="40 (Workstation Edition)"\nID=fedora\nVERSION_ID=40\nPRETTY_NAME="Fedora Linux 40 (Workstation Edition)"\n'
    b'ANSI_COLOR="0;38;2;60;110;180"\nLOGO=fedora-logo-icon\n',
    b'NAME="Arch Linux"\nPRETTY_NAME="Arch Linux"\nID=arch\nBUILD_ID=rolling\nANSI_COLOR="38;2;23;147;209"\n',
    b'NAME="Alpine Linux"\nID=alpine\nVERSION_ID=3.20.3\nPRETTY_NAME="Alpine Linux v3.20"\n',
    b'NAME="Linux Mint"\nVERSION="22 (Wilma)"\nID=linuxmint\nID_LIKE="ubuntu debian"\nVERSION_ID="22"\n',
    b'NAME="openSUSE Tumbleweed"\n# VERSION="20240901"\nID="opensuse-tumbleweed"\nID_LIKE="opensuse suse"\n',
    b'NAME="Red Hat Enterprise Linux"\nVERSION="9.4 (Plow)"\nID="rhel"\nID_LIKE="fedora"\nVERSION_ID="9.4"\n',
]
corpus += real_world
corpus += [b'\n', b'\n\n', b'NAME=A', b'NAME=A\n\n\nID=b\n', b'NAME=Old\nNAME="New Edition"\n',
           b'NAME=Old\nNAME="broken\nID=valid-id\n', b'ID=UPPER\n', b'ID=ok\nVERSION_ID="1"\n',
           b'ID=\nVERSION_ID=9\n', b'VERSION_ID=9\n', b'']

with tempfile.TemporaryDirectory(prefix="automexia-os-parity-") as temporary:
    temp = Path(temporary)
    files = []
    for index, data in enumerate(corpus):
        path = temp / f"case-{index}"
        path.write_bytes(data)
        files.append(path)
    nul = temp / "nul"
    nul.write_bytes(b'NAME="A"\n\x00NAME="B"\n')
    references = []
    for path in files:
        reference = subprocess.run(["sh", str(helper), str(path), "Linux"], capture_output=True,
                                   check=True, timeout=10).stdout.split(b"\n")
        references.append((b"0", reference[0], reference[1]))
    calls = temp / "calls"
    adapter = temp / "posix" / "automexia-os.sh"
    adapter.parent.mkdir()
    adapter.write_text('printf x >> ' + str(calls) + '\nprintf "From helper\\n9\\n"\n')
    answered = {}
    for shell, relative, invocation, driver_text, startup, fast_path in shells:
        integration = root / "shell-integration" / relative
        driver = temp / f"driver-{shell}"
        driver.write_text(driver_text)
        env = dict(os.environ, TERM_PROGRAM="Automexia", AUTOMEXIA_SHELL_INTEGRATION="1", AUTOMEXIA_AMX="0")
        env.pop("AUTOMEXIA_OS_RELEASE_FILE", None)
        answers = temp / f"answers-{shell}"
        subprocess.run([*invocation, str(driver), str(answers), str(integration), *map(str, files), str(nul)],
                       env=env, capture_output=True, check=True, timeout=60)
        parts = answers.read_bytes().split(b"\0")[:-1]
        found = [tuple(parts[index:index + 3]) for index in range(0, len(parts), 3)]
        assert len(found) == len(files) + 1, (shell, len(found), len(files))
        mismatches = []
        for path, answer, expected in zip(files, found, references):
            if fast_path is None or fast_path(path.read_bytes()):
                if answer != expected:
                    mismatches.append((shell, path.name, answer, expected, path.read_bytes()[:80]))
            elif answer[0] != b"1":
                mismatches.append((shell, path.name, answer, "must go to the helper", path.read_bytes()[:80]))
        assert not mismatches, mismatches[:5]
        if fast_path is not None:
            assert all(fast_path(data) for data in real_world), "the in-process parser must answer shipped files"
        answered[shell] = sum(1 for path in files if fast_path is None or fast_path(path.read_bytes()))
        named = {name for (status, name, _), expected in zip(found[:-1], references) if status == b"0"}
        assert len(named) > 20, (shell, "the corpus must reach many distinct answers")
        assert found[-1][0] == b"1", (shell, "a NUL byte must send the caller to the helper")
        # The publisher then asks the helper, exactly once.
        calls.unlink(missing_ok=True)
        copy = temp / shell
        copy.mkdir()
        script = copy / Path(relative).name
        script.write_bytes(integration.read_bytes())
        env["AUTOMEXIA_OS_RELEASE_FILE"] = str(nul)
        run = subprocess.run([*invocation, "-c", startup, "x", str(script)],
                             env=env, capture_output=True, check=True, timeout=10)
        assert calls.read_text() == "x", (shell, run.stderr)
        assert b"SetUserVar=automexia_os_name=RnJvbSBoZWxwZXI=" in run.stdout, (shell, run.stdout)
        print("PASS:", shell, "os-release parser matches the awk helper on", answered[shell], "of", len(corpus),
              "files and defers NUL files to it")
PY_OS_PARITY

# A new Bash, Zsh or Fish shell on Linux must start nothing to learn the system
# identity or attach its prompt hooks: with no command on PATH at all the
# integration still publishes the right identity and prints no error, and where
# strace exists it makes no subshell or program start beyond the shell itself.
python3 - "$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)" "$BASH" <<'PY_NO_PROCESS_STARTUP'
import base64
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

root, bash = Path(sys.argv[1]), sys.argv[2]
if not sys.platform.startswith("linux"):
    print("EXTERNAL: process-free shell startup test needs Linux")
    raise SystemExit(0)
version = subprocess.run([bash, "-c", 'printf "%s.%s" "${BASH_VERSINFO[0]}" "${BASH_VERSINFO[1]}"'],
                         capture_output=True, check=True, text=True).stdout
major, minor = map(int, version.split("."))
# Name, integration, argument vector, the program that sources it and prints the
# startup frames, and a reason when fork counting cannot apply.
shells = [("Bash", root / "shell-integration/bash/automexia.bash", [bash, "--noprofile", "--norc"],
           '. "$1"; printf "%s" "$__automexia_identity_frame"',
           None if (major, minor) >= (4, 4) else "needs Bash 4.4 or newer")]
if zsh := shutil.which("zsh"):
    shells.append(("Zsh", root / "shell-integration/zsh/automexia.zsh", [zsh, "-f"],
                   'source "$1"; printf "%s" "$__automexia_identity_frame"', None))
else:
    print("EXTERNAL: process-free Zsh startup test needs zsh")
if fish := shutil.which("fish"):
    # Fish publishes its identity frames from its prompt event handler.
    shells.append(("Fish", root / "shell-integration/fish/automexia.fish", [fish, "--no-config"],
                   'source $argv[2]; __automexia_fish_prompt', None))
else:
    print("EXTERNAL: process-free Fish startup test needs fish")
with tempfile.TemporaryDirectory(prefix="automexia-noproc-") as temporary:
    temp = Path(temporary)
    release = temp / "os-release"
    release.write_text('NAME="Linux Mint"\nVERSION_ID="22.2"\n')
    empty = temp / "empty-path"
    empty.mkdir()
    env = dict(os.environ, TERM_PROGRAM="Automexia", AUTOMEXIA_SHELL_INTEGRATION="1", AUTOMEXIA_AMX="0",
               AUTOMEXIA_PLAIN_LS="1", AUTOMEXIA_OS_RELEASE_FILE=str(release), PATH=str(empty))
    env.pop("WSL_DISTRO_NAME", None)
    for name, integration, invocation, program, unsupported in shells:
        # Bash alone takes a PROMPT_COMMAND; the other shells have one shape.
        prompt_commands = (None, "true", "echo one; echo two;") if name == "Bash" else (None,)
        for prompt_command in prompt_commands:
            run_env = dict(env)
            run_env.pop("PROMPT_COMMAND", None)
            if prompt_command is not None:
                run_env["PROMPT_COMMAND"] = prompt_command
            result = subprocess.run([*invocation, "-c", program, "x", str(integration)],
                                    env=run_env, capture_output=True, timeout=10)
            assert result.returncode == 0 and result.stderr == b"", (name, prompt_command, result.returncode, result.stderr)
            names = re.findall(rb'SetUserVar=automexia_os_name=([^\x07]*)\x07', result.stdout)
            versions = re.findall(rb'SetUserVar=automexia_os_version=([^\x07]*)\x07', result.stdout)
            # The integration prints the frame once at startup; the probe prints it again.
            assert names and {base64.b64decode(v) for v in names} == {b"Linux Mint"}, (name, prompt_command, result.stdout)
            assert versions and {base64.b64decode(v) for v in versions} == {b"22.2"}, (name, prompt_command, result.stdout)
        strace = shutil.which("strace")
        if not strace or unsupported:
            print(f"EXTERNAL: {name} fork counting needs strace" + (f" and {unsupported[6:]}" if unsupported else ""))
            continue
        run_env = dict(os.environ, TERM_PROGRAM="Automexia", AUTOMEXIA_SHELL_INTEGRATION="1", AUTOMEXIA_AMX="0",
                       AUTOMEXIA_PLAIN_LS="1", AUTOMEXIA_OS_RELEASE_FILE=str(release))
        run_env.pop("WSL_DISTRO_NAME", None)
        trace = temp / f"trace-{name}"
        probe = subprocess.run([strace, "-f", "-o", str(trace), "-e", "trace=execve,clone,clone3,fork,vfork",
                                *invocation, "-c", {"Bash": '. "$1"', "Zsh": 'source "$1"', "Fish": 'source $argv[2]'}[name],
                                "x", str(integration)],
                               env=run_env, capture_output=True, timeout=30)
        if probe.returncode != 0 and not trace.exists():
            print("EXTERNAL: strace could not trace this environment:", probe.stderr[:120])
        else:
            # Fish starts a thread of its own at launch; a thread is not a process.
            events = [line for line in trace.read_text().splitlines()
                      if re.search(r'\b(execve|clone3?|fork|vfork)\(', line) and 'ENOENT' not in line
                      and 'CLONE_THREAD' not in line]
            starts = [line for line in events if 'execve(' in line]
            spawns = [line for line in events if 'execve(' not in line]
            assert len(starts) == 1 and not spawns, (f"{name} startup spawned processes", events)
        print(f"PASS: {name} startup identity and prompt hooks start no process or subshell on Linux")
    if zsh:
        # Zsh finds its own path by looking through PATH up to the first match,
        # as `whence -p zsh` did: relative and empty entries, a file that is not
        # executable and a directory called zsh are all passed over, and with no
        # match the published path is $SHELL.
        def published_path(search, shell_variable="/fixture/login-shell"):
            shell_env = dict(env, PATH=search, SHELL=shell_variable)
            output = subprocess.run([zsh, "-f", "-c", 'source "$1"; printf "%s" "$__automexia_identity_frame"', "x",
                                     str(root / "shell-integration/zsh/automexia.zsh")],
                                    env=shell_env, capture_output=True, check=True, timeout=10).stdout
            paths = re.findall(rb'SetUserVar=automexia_shell_path=([^\x07]*)\x07', output)
            assert paths and len(set(paths)) == 1, output
            return base64.b64decode(paths[0]).decode()
        locations = temp / "locations"
        plain, folder, good, later = (locations / part for part in ("plain", "folder", "good", "later"))
        for directory in (plain, folder / "zsh", good, later):
            directory.mkdir(parents=True)
        (plain / "zsh").write_text("not executable\n")
        for fixture in (good, later):
            (fixture / "zsh").write_text("#!/bin/sh\n")
            (fixture / "zsh").chmod(0o755)
        search = ":".join(["relative", "", str(plain), str(folder), str(good), str(later)])
        assert published_path(search) == str(good / "zsh"), published_path(search)
        reference = subprocess.run([zsh, "-f", "-c", "builtin whence -p zsh"], env=dict(env, PATH=search),
                                   capture_output=True, timeout=10).stdout.decode().strip()
        assert reference == str(good / "zsh"), ("whence disagrees about the fixture", reference)
        assert published_path(f"{plain}:{folder}") == "/fixture/login-shell"
        print("PASS: Zsh publishes the first executable zsh on PATH and falls back to SHELL")
PY_NO_PROCESS_STARTUP

# Bash, Zsh and Fish encode SetUserVar values in-process: every new WSL shell
# used to pay for one base64|tr pipeline per value. Compare each encoder with
# RFC 4648 for every byte and every padding length, and prove that startup and
# prompt replay launch no encoder process.
python3 - "$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)" "$BASH" <<'PY_SHELL_BASE64'
import base64
import os
from pathlib import Path
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

root, bash = Path(sys.argv[1]), sys.argv[2]
posix_encode = ('. "$1" >/dev/null; shift; for value in "$@"; do '
                '__automexia_base64 "$value"; printf "%s\\n" "${RESULT}"; done')
posix_replay = ('. "$1"; export AWS_PROFILE=changed-profile KUBECONFIG="$HOME/other/config"; '
                '__automexia_publish_location_hints; __automexia_publish_selector_hints')
shells = [("bash", [bash, "--noprofile", "--norc"],
           posix_encode.replace("RESULT", "__automexia_base64_value"), posix_replay,
           '. "$1" >/dev/null', ["bash"])]
for shell in ("zsh", "fish"):
    if not shutil.which(shell):
        print(f"EXTERNAL: in-process {shell} SetUserVar encoding test needs {shell}")
if zsh := shutil.which("zsh"):
    shells.append(("zsh", [zsh, "-f"], posix_encode.replace("RESULT", "REPLY"), posix_replay,
                   '. "$1" >/dev/null', ["zsh"]))
if fish := shutil.which("fish"):
    # Fish publishes locations and selectors from its prompt event handler.
    shells.append(("fish", [fish, "--no-config"],
                   'source $argv[1] >/dev/null; for value in $argv[2..-1]; '
                   '__automexia_base64 "$value" 1000000; printf "\\n"; end',
                   'source $argv[1]; __automexia_fish_prompt; set -gx AWS_PROFILE changed-profile; '
                   'set -gx KUBECONFIG "$HOME/other/config"; __automexia_fish_prompt',
                   'source $argv[1] >/dev/null; __automexia_fish_prompt >/dev/null', ["fish", "fish"]))
values = [bytes([byte]) for byte in range(1, 256)]
values += [bytes(range(start, start + 3)) for start in range(1, 254)]
values += [b"", b"A", b"AB", b"ABC", b"ABCD", b"ABCDE", b"Linux Mint", "发行版".encode(),
           b"it's \"quoted\" \\ %s %d $HOME `x` -n --", b"\x7f\x80\xfe\xff", b"\n\t\r",
           b"/home/fixture/" + b"p" * 4082]
for shell, invocation, encode, replay, startup, shell_names in shells:
    adapter = str(root / f"shell-integration/{shell}/automexia.{shell}")
    # `sh -c` binds its first operand to $0; Fish passes every operand in $argv.
    def operands(name, *rest):
        return [*rest] if shell == "fish" else [name, *rest]
    with tempfile.TemporaryDirectory(prefix=f"automexia-{shell}-base64-") as temporary:
        temp = Path(temporary)
        fixture_bin = temp / "bin"
        fixture_bin.mkdir()
        calls = temp / "encoder-calls"
        for program in ("base64", "tr"):
            fake = fixture_bin / program
            fake.write_text("#!/bin/sh\nprintf '%s\\n' " + program + " >> '" + str(calls) + "'\nexit 1\n")
            fake.chmod(0o755)
        env = dict(os.environ, PATH=str(fixture_bin) + os.pathsep + os.environ["PATH"],
                   HOME=temporary, AUTOMEXIA_CONFIG_HOME=temporary, XDG_CONFIG_HOME=temporary,
                   XDG_DATA_HOME=temporary, ZDOTDIR=temporary, TERM_PROGRAM="Automexia",
                   AUTOMEXIA_SHELL_INTEGRATION="1", AUTOMEXIA_PLAIN_LS="1", AUTOMEXIA_AMX="0",
                   LANG="C.UTF-8", KUBECONFIG=temporary + "/kube/config", AWS_PROFILE="fixture-profile")
        env.pop("LC_ALL", None)
        result = subprocess.run([*invocation, "-c", encode, *operands("base64-fixture", adapter, *values)],
                                env=env, capture_output=True, check=True, timeout=120)
        actual = result.stdout.decode("ascii").split("\n")[:-1]
        expected = [base64.b64encode(value).decode("ascii") for value in values]
        mismatches = [(value[:16], got, want) for value, got, want in zip(values, actual, expected) if got != want]
        assert len(actual) == len(values) and not mismatches, (shell, len(actual), len(values), mismatches[:5], result.stderr[-2000:])

        # Startup publishes identity, locations and selectors; the prompt path then
        # re-encodes the changed location and selector.
        result = subprocess.run([*invocation, "-c", replay, *operands("startup-fixture", adapter)],
                                env=env, capture_output=True, check=True, timeout=10)
        assert not calls.exists(), (shell, calls.read_text())

        def published(name):
            return [base64.b64decode(value).decode() for value in
                    re.findall(rb"SetUserVar=" + name.encode() + rb"=([^\x07]*)\x07", result.stdout)]

        assert published("automexia_env_HOME") == [temporary, temporary], (shell, published("automexia_env_HOME"))
        assert published("automexia_env_KUBECONFIG") == [temporary + "/kube/config", temporary + "/other/config"], shell
        assert published("automexia_env_AWS_PROFILE") == ["fixture-profile", "changed-profile"], shell
        assert published("automexia_shell_name") == shell_names, (shell, published("automexia_shell_name"))

        # Informational startup cost on this runner; the gate above is the contract.
        samples = []
        for _ in range(15):
            started = time.perf_counter()
            subprocess.run([*invocation, "-c", startup, *operands("startup-cost", adapter)],
                           env=env, check=True, timeout=10)
            samples.append((time.perf_counter() - started) * 1000)
        print(f"INFO: {shell} integration source median {statistics.median(samples):.1f} ms over {len(samples)} runs")
    print(f"PASS: in-process {shell} SetUserVar encoding matches RFC 4648 and spawns no encoder")
PY_SHELL_BASE64

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)

# Exercise Bash's own interactive PROMPT_COMMAND dispatch. Running the hook
# with eval inside a conditional would mask the errexit failure under test.
python3 - "$root" "$BASH" "${BASH_VERSINFO[0]}" "${BASH_VERSINFO[1]}" <<'PY_STRICT_PROMPT'
import os
from pathlib import Path
import re
import shlex
import subprocess
import sys
import tempfile

root, bash, major, minor = sys.argv[1:]
adapter = shlex.quote(str(Path(root) / 'shell-integration/bash/automexia.bash'))
user_hook = "printf 'user-status=%s\\n' \"$?\""
user_err_trap = "trap 'printf \"user-err=%s\\n\" \"$?\"' ERR"
commands = b'''set -euo pipefail
! :
printf 'strict-negation=%s\\n' "$?"
(exit 7) && :
printf 'strict-and-list=%s\\n' "$?"
set +e
(exit 11)
printf 'normal-failure=%s\\n' "$?"
set -e
command __automexia_test_missing_command
printf 'strict-command-continued\\n'
'''

with tempfile.TemporaryDirectory(prefix='automexia-bash-prompt-') as temporary:
    env = dict(os.environ, HOME=temporary, XDG_CONFIG_HOME=temporary,
               AUTOMEXIA_CONFIG_HOME=temporary, HISTFILE=os.devnull,
               TERM_PROGRAM='Automexia', AUTOMEXIA_SHELL_INTEGRATION='1',
               AUTOMEXIA_PLAIN_LS='1', AUTOMEXIA_AMX='0')
    for inherited in ('BASH_ENV', 'BASHOPTS', 'SHELLOPTS', 'ENV', 'PROMPT_COMMAND'):
        env.pop(inherited, None)
    rcfile = Path(temporary) / 'bashrc'
    prompt_forms = {'string': 'PROMPT_COMMAND=' + shlex.quote(user_hook)}
    if (int(major), int(minor)) >= (5, 1):
        prompt_forms['array'] = (
            'PROMPT_COMMAND=(' + shlex.quote(user_hook) + " 'printf \"second-hook\\n\"')"
        )
    for form, prompt in prompt_forms.items():
        for integrated in [False, True]:
            integration = f'. {adapter}\n' if integrated else ''
            rcfile.write_text(f'{prompt}\n{integration}{user_err_trap}\n')
            setup = f'. {shlex.quote(str(rcfile))}\n'.encode()
            result = subprocess.run(
                [bash, '--noprofile', '--norc', '--noediting', '-i'],
                input=setup + commands, env=env, capture_output=True, timeout=10,
            )
            case = (form, integrated, result.returncode)
            output = result.stdout
            assert result.returncode == 127, case
            for marker in (b'strict-negation=', b'strict-and-list=', b'normal-failure='):
                assert marker in output, (case, marker)
            assert b'strict-command-continued' not in output, case
            assert re.findall(rb'user-err=(\d+)\n', output) == [b'11', b'127'], case
            for status in (1, 7, 11):
                assert f'user-status={status}\n'.encode() in output, (case, status)
                if integrated:
                    assert f'\x1b]133;D;{status}\x07'.encode() in output, (case, status)
            if integrated:
                for marker in (b'strict-negation=1\n', b'strict-and-list=7\n', b'normal-failure=11\n'):
                    assert marker in output, (case, marker)
            if form == 'array':
                assert output.count(b'second-hook\n') == output.count(b'user-status='), case
    print('PASS: interactive Bash preserves conditional failures and native strict-mode exit')
PY_STRICT_PROMPT

# Exercise the real startup notice with a PTY for diagnostics and a pipe for
# listing output. The fixture PATH makes eza availability deterministic.
python3 - "$root" "$BASH" <<'PY_WSL_LISTING_NOTICE'
import errno
import os
from pathlib import Path
import pty
import shutil
import subprocess
import sys
import tempfile

root, bash = sys.argv[1:]
notice = b'Automexia warning: eza is missing. Install it in this WSL distribution for file icons.'
with tempfile.TemporaryDirectory(prefix='automexia-wsl-listing-') as temporary:
    directory = Path(temporary)
    fixture_bin = directory / 'bin'
    fixture_bin.mkdir()
    for program in ('sh', 'uname', 'awk', 'dd', 'base64', 'tr', 'zsh'):
        if source := shutil.which(program):
            (fixture_bin / program).symlink_to(source)
    native_ls = fixture_bin / 'ls'
    native_ls.write_text("#!/bin/sh\nprintf '%s\\n' native-listing\n")
    native_ls.chmod(0o755)
    eza = fixture_bin / 'eza'
    drivers = [('bash', bash, ['--noprofile', '--norc', '--noediting'])]
    if zsh := shutil.which('zsh'):
        drivers.append(('zsh', zsh, ['-f']))
    else:
        print('EXTERNAL: optional-listing notice test needs zsh')
    for shell, executable, flags in drivers:
        adapter = str(Path(root) / 'shell-integration' / shell / f'automexia.{shell}')
        # Windows folders WSL adds to PATH are skipped when looking for eza, so
        # a missing eza costs no scan of them; the result must not change.
        for case, wsl, interactive, tty, opt_out, installed, enabled in [
            ('missing', True, True, True, False, False, True),
            ('missing behind Windows folders', True, True, True, False, False, True),
            ('installed', True, True, True, False, True, True),
            ('installed behind Windows folders', True, True, True, False, True, True),
            ('disabled listings', True, True, True, True, False, True),
            ('disabled integration', True, True, True, False, False, False),
            ('non-WSL', False, True, True, False, False, True),
            ('non-interactive', True, False, True, False, False, True),
            ('redirected stderr', True, True, False, False, False, True),
        ]:
            if installed:
                eza.write_text("#!/bin/sh\nprintf 'enhanced %s\\n' \"$*\"\n")
                eza.chmod(0o755)
            else:
                eza.unlink(missing_ok=True)
            search = str(fixture_bin)
            if case.endswith('behind Windows folders'):
                search = f'/mnt/z/automexia-fixture:/mnt/z:{search}:/mnt/y/automexia-fixture'
            env = dict(PATH=search, HOME=temporary, ZDOTDIR=temporary,
                       AUTOMEXIA_CONFIG_HOME=temporary, XDG_CONFIG_HOME=temporary,
                       TERM='xterm-256color', TERM_PROGRAM='Automexia',
                       AUTOMEXIA_SHELL_INTEGRATION=str(int(enabled)), AUTOMEXIA_AMX='0')
            if wsl:
                env['WSL_DISTRO_NAME'] = 'Fixture-Distro'
            if opt_out:
                env['AUTOMEXIA_PLAIN_LS'] = '1'
            argv = [executable, *flags, *(['-i'] if interactive else []), '-c',
                    '. "$1" >/dev/null; . "$1" >/dev/null; ls | while IFS= read -r row; do printf "%s\\n" "$row"; done',
                    'listing-notice-fixture', adapter]
            if tty:
                master, slave = pty.openpty()
                try:
                    try:
                        result = subprocess.run(argv, env=env, stdin=subprocess.DEVNULL,
                                                stdout=subprocess.PIPE, stderr=slave, check=True, timeout=10)
                    finally:
                        os.close(slave)
                    output = bytearray()
                    while True:
                        try:
                            chunk = os.read(master, 4096)
                        except OSError as error:
                            if error.errno != errno.EIO:
                                raise
                            break
                        if not chunk:
                            break
                        output.extend(chunk)
                finally:
                    os.close(master)
            else:
                result = subprocess.run(argv, env=env, stdin=subprocess.DEVNULL,
                                        capture_output=True, check=True, timeout=10)
                output = result.stderr
            assert output.count(notice) == int(case.startswith('missing')), (shell, case, output)
            expected = (b'enhanced --icons=auto --color=auto --group-directories-first\n'
                        if installed else b'native-listing\n')
            assert result.stdout == expected, (shell, case, result.stdout)
    print('PASS: WSL listing notice is bounded and preserves pipeline output')
PY_WSL_LISTING_NOTICE

# The diagnostic reads the managed block without executing shell startup code.
python3 - "$root" <<'PY_WSL_SETUP_REPORT'
from pathlib import Path
import os
import shlex
import subprocess
import sys
import tempfile

probe = (Path(sys.argv[1]) / 'apps/automexia-terminal/src/automexia/wsl/setup_probe.sh').read_bytes()
with tempfile.TemporaryDirectory(prefix='automexia-wsl-setup-') as temporary:
    home = Path(temporary)
    tools = home / 'bin'
    tools.mkdir()
    hook_dir = home / '.config' / 'automexia'
    hook_dir.mkdir(parents=True)
    env = dict(HOME=temporary, SHELL='/bin/bash', PATH=str(tools),
               WSL_DISTRO_NAME='Fixture-Distro')

    def check(hook, listing, *, script=probe, installer=None, **overrides):
        result = subprocess.run(['/bin/sh', '-s'], input=script,
                                env=env | overrides, capture_output=True, check=True, timeout=5)
        *payload, capability, uid = result.stdout.decode().splitlines()
        assert payload == ['amx-wsl-setup-v2', 'Fixture-Distro', 'bash', hook, listing], payload
        expected_uid = str(os.getuid()) if os.getuid() and overrides.get('AUTOMEXIA_SHELL_INTEGRATION') != '0' else '-'
        assert uid == expected_uid, (uid, expected_uid)
        assert capability in {'apt', 'apt-no-package', 'unavailable'} and result.stderr == b'', result
        if installer is not None:
            assert capability == installer, result.stdout

    check('missing', 'missing')
    (hook_dir / 'shell-integration.bash').write_text('exit 99\n')
    check('adapter-only', 'missing')
    source = '${AUTOMEXIA_CONFIG_HOME:-${XDG_CONFIG_HOME:-$HOME/.config}/automexia}/shell-integration.bash'
    (home / '.bashrc').write_text(
        'exit 99\n# >>> AUTOMEXIA SHELL INTEGRATION >>>\n'
        f'[ -r "{source}" ] && . "{source}"\n'
        '# <<< AUTOMEXIA SHELL INTEGRATION <<<\n'
    )
    check('managed', 'missing')
    check('managed', 'disabled', AUTOMEXIA_PLAIN_LS='1')
    check('managed', 'disabled', AUTOMEXIA_SHELL_INTEGRATION='0')
    # An eza the person installed by hand lands in a per-user folder that only
    # their shell startup adds to PATH. The probe must see it there too.
    cargo_bin = home / '.cargo' / 'bin'
    cargo_bin.mkdir(parents=True)
    (cargo_bin / 'eza').symlink_to('/bin/sh')
    check('managed', 'present')
    (cargo_bin / 'eza').unlink()
    check('managed', 'missing')
    (tools / 'eza').symlink_to('/bin/sh')
    check('managed', 'present')

    # Redirect only the system paths in the fixture. None of the stand-in
    # programs should run. Ubuntu's sudo path traverses an alternatives link.
    sudo = home / 'sudo'
    alternative = home / 'sudo-alternative'
    sudo_target = home / 'sudo-rs'
    apt_get = home / 'apt-get'
    apt_cache = home / 'apt-cache'
    release = home / 'os-release'
    for executable in [sudo_target, apt_get]:
        executable.write_text('#!/bin/sh\nexit 99\n')
        executable.chmod(0o755)
    # Stands in for `apt-cache policy eza`: the candidate comes from the test.
    apt_cache.write_text('#!/bin/sh\n'
                         'printf \'eza:\\n  Installed: (none)\\n  Candidate: %s\\n\' '
                         '"$AMX_FIXTURE_CANDIDATE"\n')
    apt_cache.chmod(0o755)
    alternative.symlink_to(sudo_target.name)
    sudo.symlink_to(alternative.name)
    fixture = probe
    for system_path, path in [(b'/usr/bin/sudo', sudo), (b'/usr/bin/apt-get', apt_get),
                              (b'/usr/bin/apt-cache', apt_cache), (b'/etc/os-release', release)]:
        fixture = fixture.replace(system_path, shlex.quote(str(path)).encode())
    release.write_text('ID=ubuntu\n')
    check('managed', 'present', script=fixture, installer='apt')
    # APT is offered for a missing eza only when its package lists carry one. A
    # new distribution has empty lists and older releases never had the package.
    (tools / 'eza').unlink()
    check('managed', 'missing', script=fixture, installer='apt',
          AMX_FIXTURE_CANDIDATE='0.18.2-1')
    check('managed', 'missing', script=fixture, installer='apt-no-package',
          AMX_FIXTURE_CANDIDATE='(none)')
    apt_cache.unlink()
    check('managed', 'missing', script=fixture, installer='apt-no-package',
          AMX_FIXTURE_CANDIDATE='0.18.2-1')
    apt_cache.write_text('#!/bin/sh\nexit 99\n')
    apt_cache.chmod(0o755)
    check('managed', 'missing', script=fixture, installer='apt-no-package')
    (tools / 'eza').symlink_to('/bin/sh')
    release.write_text('ID=fedora\n')
    check('managed', 'present', script=fixture, installer='unavailable')
    release.write_text('ID=ubuntu\n')
    sudo_target.unlink()
    check('managed', 'present', script=fixture, installer='unavailable')
print('PASS: WSL setup probe reports prerequisites and accepts valid APT alternatives links')
PY_WSL_SETUP_REPORT

# Exercise the guest writer against disposable profiles using the bundled bytes.
if [[ $(uname -s) == Linux ]]; then
python3 - "$root" <<'PY_WSL_BASH_INSTALL'
import os
from pathlib import Path
import subprocess
import sys
import tempfile

root = Path(sys.argv[1])
installer = (root / 'apps/automexia-terminal/src/automexia/wsl/install_bash.sh').read_bytes()
bundle = root / 'shell-integration'
assets = {
    'shell-integration.bash': (bundle / 'bash/automexia.bash').read_bytes(),
    'automexia-completion.bash': (bundle / 'completion/bash/automexia-completion.bash').read_bytes(),
    'automexia-os.sh': (bundle / 'posix/automexia-os.sh').read_bytes(),
    'automexia-eza-filter.pl': (bundle / 'posix/automexia-eza-filter.pl').read_bytes(),
}
payload = b'install_bash_assets() {\n' + b''.join(
    f'install_asset "$cfg/{name}" <<\'AMX_FIXTURE_ASSET\'\n'.encode()
    + content + b'AMX_FIXTURE_ASSET\n' for name, content in assets.items()
) + b'}\n' + installer
uid = os.geteuid() or 65534
child_account = {'user': uid, 'group': uid, 'extra_groups': []} if os.geteuid() == 0 else {}

with tempfile.TemporaryDirectory(prefix='automexia-wsl-bash-') as temporary:
    home = Path(temporary).resolve()
    if child_account:
        os.chown(home, uid, uid)
    rc = home / '.bashrc'
    original = b'# keep user startup bytes\nprintf custom-command'
    rc.write_bytes(original)
    rc.chmod(0o640)
    if child_account:
        os.chown(rc, uid, uid)
    env = dict(HOME=str(home), SHELL='/bin/bash', WSL_DISTRO_NAME='Fixture')

    def install(distro='Fixture', account=uid, **overrides):
        return subprocess.run(['/bin/sh', '-s', '--', distro, str(account)],
                              input=payload, env=env | overrides, capture_output=True,
                              timeout=10, **child_account)

    assert install('Elsewhere').returncode != 0
    assert install(account=uid + 1).returncode != 0
    assert install(AUTOMEXIA_SHELL_INTEGRATION='0').returncode != 0
    assert rc.read_bytes() == original and not (home / '.config').exists()

    result = install()
    assert result.returncode == 0 and result.stdout == b'amx-wsl-bash-install-v1\n', result
    cfg = home / '.config/automexia'
    assert {file.name: file.read_bytes() for file in cfg.iterdir()} == assets
    installed = rc.read_bytes()
    assert installed.startswith(original + b'\n')
    assert installed.count(b'# >>> AUTOMEXIA SHELL INTEGRATION >>>\n') == 1
    assert rc.stat().st_mode & 0o777 == 0o640
    before = {path: path.stat().st_ino for path in [rc, *cfg.iterdir()]}
    assert install().returncode == 0 and rc.read_bytes() == installed
    assert before == {path: path.stat().st_ino for path in before}

    rc.write_bytes(original + b'\n# >>> AUTOMEXIA SHELL INTEGRATION >>>\n')
    assert install().returncode != 0
    assert rc.read_bytes() == original + b'\n# >>> AUTOMEXIA SHELL INTEGRATION >>>\n'
    rc.unlink()
    sibling = home / '.zshrc'
    sibling.write_bytes(b'custom-zsh-content\n')
    rc.symlink_to(sibling)
    assert install().returncode != 0 and sibling.read_bytes() == b'custom-zsh-content\n'
    assert not list(home.glob('.automexia-bash.*'))
print('PASS: WSL Bash installation requires confirmed consent scope and preserves profile contents')
PY_WSL_BASH_INSTALL
fi

export TERM_PROGRAM=Automexia
PROMPT_COMMAND='printf user-hook >/dev/null'

# Use a controlled eza stand-in so this test proves alias behavior without
# making the contributor machine install an optional presentation tool.
fixture_bin=$(mktemp -d)
trap 'rm -rf "$fixture_bin"' EXIT
export AUTOMEXIA_CONFIG_HOME="$fixture_bin/config"
completion_root="$AUTOMEXIA_CONFIG_HOME/generated/completion/bash"
mkdir -p "$completion_root"
printf '%s\n' 'complete -W "managed-candidate" kubectl' >"$completion_root/kubectl.bash"
kubectl_digest=$(sha256sum "$completion_root/kubectl.bash" | awk '{print $1}')
# Simulate an interrupted refresh: the candidate digest may be the second entry.
printf '%064d\n%s\n' 0 "$kubectl_digest" >"$completion_root/kubectl.bash.sha256"
printf '%s\n' 'complete -W "must-not-load" docker' >"$completion_root/docker.bash"
sha256sum "$completion_root/docker.bash" | awk '{print $1}' >"$completion_root/docker.bash.sha256"
complete -W 'native-candidate' docker
cat >"$fixture_bin/eza" <<'EOF'
#!/usr/bin/env sh
printf '%s\n' "$*"
EOF
chmod +x "$fixture_bin/eza"
PATH="$fixture_bin:$PATH"
alias_generation=$(
  python3 "$root/tools/ci/create_cp31_alias_fixture.py" \
    --config-root "$AUTOMEXIA_CONFIG_HOME" --alias axt --value first
)
[[ $alias_generation =~ ^[0-9a-f]{64}$ ]]
shopt -s expand_aliases
# Reproduce Ubuntu's default interactive profile. Defining a same-named shell
# function while this alias is active used to make Bash reject the integration.
alias ls='ls --color=auto'

# shellcheck source=/dev/null
source "$root/shell-integration/bash/automexia.bash" >/dev/null
# shellcheck source=/dev/null
source "$root/shell-integration/bash/automexia.bash" >/dev/null

count=$(grep -o '__automexia_pre_prompt' <<<"$PROMPT_COMMAND" | wc -l)
[[ $count -eq 1 ]]
[[ ${PROMPT_COMMAND#'__automexia_legacy_install && :;'} == '__automexia_capture_status && :;printf user-hook'* ]]
[[ $(grep -o __automexia_capture_status <<<"$PROMPT_COMMAND" | wc -l) -eq 1 ]]

failure_marker="$fixture_bin/bash-failure-marker"
set +e
false
__automexia_pre_prompt >"$failure_marker"
status=$?
set -e
[[ $status -eq 1 ]]
grep -qF $'\e]133;D;1\a' "$failure_marker"
grep -qF $'\e]133;A;aid=' "$failure_marker"
# Run the complete prompt chain: a successful user hook must not erase the
# failed command result. The capture also returns that status to the hook.
set +e
false
eval "$PROMPT_COMMAND" >"$failure_marker"
status=$?
set -e
[[ $status -eq 1 ]]
grep -qF $'\e]133;D;1\a' "$failure_marker"

# Prompt, path, listing and editor colors name ANSI palette entries so they
# follow the active theme; fixed 24-bit or 256-color values would not.
if grep -rnE '38;[25];' "$root/shell-integration/bash" "$root/shell-integration/zsh" \
    "$root/shell-integration/cmd" "$root/shell-integration/powershell" \
    "$root/shell-integration/posix"; then
  echo 'shell integration bypasses the terminal theme with fixed colors' >&2
  exit 1
fi
grep -qF "AUTOMEXIA_SHELL_INTEGRATION" "$root/shell-integration/bash/automexia.bash"
grep -qF '\xCE\xBB' "$root/shell-integration/bash/automexia.bash"
# A locale without UTF-8 splits the glyph's two bytes across \[ \] so that
# readline counts one column, so compare the text with those markers removed.
prompt_text=${PS1//'\['/}
prompt_text=${prompt_text//'\]'/}
[[ $prompt_text == *$'\xCE\xBB'* ]]
[[ $PS1 != *'\w'* ]]
# Leave native explicit syntax colors authoritative; plain input starts in the
# default foreground so the shared command/option accent can be displayed.
[[ $PS1 == *'\[\e]133;B\a\]' ]]
if grep -qF 'PROMPT_DIRTRIM' "$root/shell-integration/bash/automexia.bash"; then exit 1; fi
if grep -qF '__automexia_git_segment' "$root/shell-integration/bash/automexia.bash"; then exit 1; fi
grep -qF '133;A;aid=%s\a \n' "$root/shell-integration/bash/automexia.bash"
grep -qF '133;P;k=c;aid=%s\a' "$root/shell-integration/bash/automexia.bash"
grep -qF '133;A;aid=%s\a' "$root/shell-integration/fish/automexia.fish"
grep -qF 'SetUserVar=automexia_prompt_active=MQ==\a' "$root/shell-integration/fish/automexia.fish"
grep -qF '133;A;aid=%s\a \n' "$root/shell-integration/fish/automexia.fish"
grep -qF '133;P;k=c;aid=%s\a' "$root/shell-integration/fish/automexia.fish"
grep -qF 'SetUserVar=automexia_prompt_active=MA==\a' "$root/shell-integration/fish/automexia.fish"
grep -qF 'fish_preexec' "$root/shell-integration/fish/automexia.fish"
grep -qF '133;C\a' "$root/shell-integration/fish/automexia.fish"
grep -qF 'fish_postexec' "$root/shell-integration/fish/automexia.fish"
grep -qF 'fish_posterror' "$root/shell-integration/fish/automexia.fish"
grep -qF '133;D;%s\a' "$root/shell-integration/fish/automexia.fish"
# shellcheck disable=SC2016 # Search for the literal integration contract.
grep -qF '__automexia_print_colored_path "$PWD"' "$root/shell-integration/bash/automexia.bash"
[[ $PS1 != *'PWD'* ]]
grep -qF '__automexia_prompt_is_active=0' "$root/shell-integration/bash/automexia.bash"
if grep -Eiq 'alias (docker|kubectl)=|function (ax|kgp)' "$root/shell-integration/bash/automexia.bash"; then exit 1; fi
sample_path='/srv/cloud project/region/production'
expected_path=$'\e[90m/\e[34msrv\e[90m/\e[36mcloud project\e[90m/\e[35mregion\e[90m/\e[32mproduction\e[0m'
[[ $(__automexia_print_colored_path "$sample_path") == "$expected_path" ]]
[[ $(type -t ls) == function ]]
[[ $(type -t ll) == function ]]
[[ $(ls -ll) == '--icons=auto --color=auto --group-directories-first --header --group --time-style=long-iso -ll' ]]
[[ $(ll) == '--icons=auto --color=auto --group-directories-first --header --group --time-style=long-iso -lah --git' ]]
[[ $EZA_COLORS == reset:* ]]
[[ $EZA_COLORS == *'ur=36'* ]]
[[ $EZA_COLORS == *'uw=93'* ]]
[[ $EZA_COLORS == *'ux=32'* ]]
[[ $EZA_COLORS == *'hd=1;94'* ]]
[[ $EZA_COLORS == *'di=1;34'* ]]
[[ $EZA_COLORS == *'ex=39'* ]]
complete -p kubectl | grep -qF 'managed-candidate'
complete -p docker | grep -qF 'native-candidate'
! complete -p docker | grep -qF 'must-not-load'
automexia_completion_health | grep -qF 'loaded=kubectl'
automexia_completion_health | grep -qF 'collisions=docker'
automexia_aliases_health | grep -qF 'state=ready'
[[ $(axt) == first ]]

performance_failed=0
alias_samples=''
for iteration in {1..25}; do
  sample=$(
    TIMEFORMAT='%R'
    { time automexia_aliases_reload >/dev/null; } 2>&1
  )
  (( iteration > 5 )) && alias_samples+="$sample"$'\n'
done
bash_alias_reload_p95=$(printf '%s' "$alias_samples" | sort -n | sed -n '19p')
printf 'SHELL_BENCHMARK shell=bash operation=alias-reload p95=%s unit=s\n' "$bash_alias_reload_p95"
awk -v p95="$bash_alias_reload_p95" 'BEGIN { if (p95 !~ /^[0-9]+([.][0-9]+)?$/ || p95 > 0.050) { print "FAIL: Bash alias reload p95 invalid or exceeds 0.050s: " p95 > "/dev/stderr"; exit 1 } }' || performance_failed=1

second_alias_generation=$(
  python3 "$root/tools/ci/create_cp31_alias_fixture.py" \
    --config-root "$AUTOMEXIA_CONFIG_HOME" --alias ayt --value second
)
[[ $second_alias_generation != "$alias_generation" ]]
ayt() { printf '%s' native; }
if automexia_aliases_reload; then exit 1; fi
[[ $(axt) == first ]]
[[ $(ayt) == native ]]
automexia_aliases_health | grep -qF 'state=collision'
unset -f ayt
automexia_aliases_reload
[[ -z $(type -t axt 2>/dev/null || true) ]]
[[ $(ayt) == second ]]
wrong_compiler_generation=$(
  python3 "$root/tools/ci/create_cp31_alias_fixture.py" \
    --config-root "$AUTOMEXIA_CONFIG_HOME" --alias azt --value wrong \
    --generator automexia-devops/999.0.0
)
[[ $wrong_compiler_generation != "$second_alias_generation" ]]
if automexia_aliases_reload; then exit 1; fi
[[ $(ayt) == second ]]
[[ -z $(type -t azt 2>/dev/null || true) ]]
automexia_aliases_health | grep -qF 'state=tampered'
printf '%s\n' "$second_alias_generation" >"$AUTOMEXIA_CONFIG_HOME/generated/aliases/current"
chmod 600 "$AUTOMEXIA_CONFIG_HOME/generated/aliases/current"

current_alias_generation=$(<"$AUTOMEXIA_CONFIG_HOME/generated/aliases/current")
printf '%s\n' '# tampered' >>"$AUTOMEXIA_CONFIG_HOME/generated/aliases/generations/$current_alias_generation/bash/automexia-aliases.bash"
if automexia_aliases_reload; then exit 1; fi
[[ $(ayt) == second ]]
automexia_aliases_health | grep -qF 'state=tampered'
printf '%s\n' disabled >"$AUTOMEXIA_CONFIG_HOME/generated/aliases/current"
chmod 600 "$AUTOMEXIA_CONFIG_HOME/generated/aliases/current"
AUTOMEXIA_TEST_ROOT="$root" bash --noprofile --norc -c '
  shopt -s expand_aliases
  source "$AUTOMEXIA_TEST_ROOT/shell-integration/bash/automexia.bash" >/dev/null
  [[ -z $(type -t ayt 2>/dev/null || true) ]]
  automexia_aliases_health | grep -qF "state=disabled"
'

for category_color in \
  '*secret=1;31' '*config=33' '*logs=93' \
  '*src=36' '*docs=32' '*tests=35' \
  '*target=91' '*assets=95' '*data=34' \
  '*cache=90' '*infra=34' '*packaging=33'; do
  [[ $EZA_COLORS == *"$category_color"* ]]
done

badge_filter="$root/shell-integration/posix/automexia-eza-filter.pl"
[[ -r $badge_filter ]]
# UTF-8 bytes rather than \u escapes, which a locale without UTF-8 leaves as text.
badge_input=$'\e[38;5;39m\xEE\x97\xBF \e[1mconfig\e[0m  \e[38;5;39m\xEE\x97\xBF \e[1mrio-vt\e[0m  \e[38;5;39m\xEE\x97\xBF \e[1mordinary\e[0m'
badge_output=$(printf '%s\n' "$badge_input" | perl -CS "$badge_filter")
[[ $badge_output == *$'\xF3\xB1\x81\xBF \e[1mconfig'* ]]
[[ $badge_output == *$'\xF3\xB1\xA7\xB6 \e[1mrio-vt'* ]]
[[ $badge_output == *$'\xEE\x97\xBF \e[1mordinary'* ]]
[[ $badge_output == *$'\e[33m'* ]]
[[ $badge_output == *$'\e[36m'* ]]

unset -f ls l ll la lA tree __automexia_eza __automexia_run_eza
export AUTOMEXIA_PLAIN_LS=1
# shellcheck source=/dev/null
source "$root/shell-integration/bash/automexia.bash" >/dev/null
[[ $(type -t ls) != function ]]

unset AUTOMEXIA_COMPLETION_ADAPTER_BASH_LOADED
export AUTOMEXIA_COMPLETION_DISABLED=1
complete -r kubectl
source "$root/shell-integration/completion/bash/automexia-completion.bash"
! complete -p kubectl >/dev/null 2>&1
automexia_completion_health | grep -qF 'state=disabled'

adapter_samples=''
for iteration in {1..25}; do
  sample=$(
    unset AUTOMEXIA_COMPLETION_ADAPTER_BASH_LOADED AUTOMEXIA_COMPLETION_DISABLED
    complete -r kubectl 2>/dev/null || true
    TIMEFORMAT='%R'
    { time source "$root/shell-integration/completion/bash/automexia-completion.bash" >/dev/null; } 2>&1
  )
  (( iteration > 5 )) && adapter_samples+="$sample"$'\n'
done
bash_adapter_p95=$(printf '%s' "$adapter_samples" | sort -n | sed -n '19p')
printf 'SHELL_BENCHMARK shell=bash operation=adapter p95=%s unit=s\n' "$bash_adapter_p95"
awk -v p95="$bash_adapter_p95" 'BEGIN { if (p95 !~ /^[0-9]+([.][0-9]+)?$/ || p95 > 0.050) { print "FAIL: Bash completion adapter p95 invalid or exceeds 0.050s: " p95 > "/dev/stderr"; exit 1 } }' || performance_failed=1

unset AUTOMEXIA_COMPLETION_ADAPTER_BASH_LOADED AUTOMEXIA_COMPLETION_DISABLED
complete -r kubectl 2>/dev/null || true
unsafe_completion="$fixture_bin/unsafe-bash"
mkdir -p "$unsafe_completion"
printf '%s\n' 'complete -W "linked-candidate" kubectl' >"$unsafe_completion/kubectl.bash"
sha256sum "$unsafe_completion/kubectl.bash" | awk '{print $1}' >"$unsafe_completion/kubectl.bash.sha256"
rm -rf -- "$completion_root"
ln -s "$unsafe_completion" "$completion_root"
source "$root/shell-integration/completion/bash/automexia-completion.bash"
! complete -p kubectl >/dev/null 2>&1
automexia_completion_health | grep -qF 'state=unsafe-path/native-fallback'

unset AUTOMEXIA_COMPLETION_ADAPTER_BASH_LOADED
export AUTOMEXIA_CONFIG_HOME=relative-config-root
source "$root/shell-integration/completion/bash/automexia-completion.bash"
automexia_completion_health | grep -qF 'state=unsafe-path/native-fallback'

# The declared path ceiling must fail before any filesystem probe.
unset AUTOMEXIA_COMPLETION_ADAPTER_BASH_LOADED
printf -v overlong_root '%*s' 4097 ''
overlong_root=${overlong_root// /x}
export AUTOMEXIA_CONFIG_HOME="/$overlong_root"
source "$root/shell-integration/completion/bash/automexia-completion.bash"
automexia_completion_health | grep -qF 'state=unsafe-path/native-fallback'

# One accepted command line is exactly one command-start boundary, in every Bash
# the integration supports. Bash 4.4+ emits it from PS0; older Bash (macOS ships
# 3.2) emits it from a DEBUG trap armed by PS1. This run drives a real PTY with the
# integration as shipped and again with the version gate forced to the legacy
# path, so the legacy path is exercised on whatever Bash the runner has. The
# regression it guards: the prompt function armed the DEBUG latch itself, so the
# trailing `:` of its PROMPT_COMMAND entry, or any user prompt hook after it, was
# taken for a typed command and a second boundary appeared before the prompt.
python3 - "$root" "$BASH" <<'PY_LEGACY_PREEXEC'
import errno
import os
import pty
import re
import select
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path

root, bash = Path(sys.argv[1]), sys.argv[2]
if not sys.platform.startswith(("linux", "darwin")):
    print("EXTERNAL: Bash command-boundary PTY test needs Linux or macOS")
    raise SystemExit(0)

GATE = "if (( BASH_VERSINFO[0] < 4 || (BASH_VERSINFO[0] == 4 && BASH_VERSINFO[1] < 4) )); then"
COMMANDS = [
    b"printf 'AMX_ONE\\n'\n",
    b"\n",  # A blank Enter is not a command and must not emit a boundary.
    b"false\n",
    b"printf 'AMX_PIPE\\n' | cat\n",
    b"amx_fixture() { printf 'AMX_FUNCTION\\n'; }; amx_fixture\n",
    b"exit 0\n",
]
EXPECTED = sum(1 for command in COMMANDS if command.strip())


def drive(integration_root, user_hook, commands=COMMANDS, keep_prompt=False):
    with tempfile.TemporaryDirectory(prefix="automexia-boundary-") as temporary:
        home = Path(temporary)
        hook = "PROMPT_COMMAND=\"${PROMPT_COMMAND:+$PROMPT_COMMAND;}printf 'AMX_USER_HOOK\\\\n'\"\n" if user_hook else ""
        if user_hook == "prompt tool":
            # As Starship does: PS1 is rebuilt before every prompt.
            hook = "amx_tool() { PS1='AMX_TOOL> \\[\\e]133;B\\a\\]'; }\nPROMPT_COMMAND=amx_tool\n"
        (home / ".bashrc").write_text("export AMX_TEST_USER_RC=loaded\n" + hook)
        env = {"PATH": os.environ.get("PATH", "/usr/bin:/bin"), "HOME": str(home), "HISTFILE": "/dev/null",
               "TERM": "xterm-256color", "TERM_PROGRAM": "Automexia", "AUTOMEXIA_SHELL_INTEGRATION": "1",
               "AUTOMEXIA_SHELL_INTEGRATION_ROOT": str(integration_root), "AUTOMEXIA_ALIASES": "0",
               "AUTOMEXIA_LS": "0", "AUTOMEXIA_AMX": "0", "XDG_CONFIG_HOME": str(home / ".config"),
               "AUTOMEXIA_CONFIG_HOME": str(home / ".config/automexia")}
        if keep_prompt:
            env["AUTOMEXIA_KEEP_PROMPT"] = "1"
        argv = [bash, "--rcfile", str(integration_root / "bash/session.bash"), "-i"]
        pid, fd = pty.fork()
        if pid == 0:
            os.execvpe(argv[0], argv, env)
        output = bytearray()
        pending = list(commands)
        prompts = 0
        status = None
        deadline = time.monotonic() + 20
        try:
            while time.monotonic() < deadline:
                ready, _, _ = select.select([fd], [], [], 0.05)
                if ready:
                    try:
                        chunk = os.read(fd, 4096)
                    except OSError as error:
                        if error.errno != errno.EIO:
                            raise
                        break
                    if not chunk:
                        break
                    output.extend(chunk)
                    if len(output) > 262144:
                        raise AssertionError("shell probe output limit")
                    seen = output.count(b"\x1b]133;B")
                    if seen > prompts and pending:
                        prompts = seen
                        os.write(fd, pending.pop(0))
                if status is None:
                    done, state = os.waitpid(pid, os.WNOHANG)
                    if done:
                        status = state
        finally:
            if status is None:
                done, state = os.waitpid(pid, os.WNOHANG)
                if not done:
                    os.kill(pid, signal.SIGKILL)
                    os.waitpid(pid, 0)
            os.close(fd)
        return bytes(output)


def check(label, output):
    marks = [match.group(1).decode() for match in re.finditer(rb"\x1b\]133;([ABCD])", output)]
    starts = marks.count("C")
    assert starts == EXPECTED, (label, "command-start boundaries", starts, "expected", EXPECTED, " ".join(marks))
    # A command starts only after its prompt is drawn: every C directly follows a B.
    for index, mark in enumerate(marks):
        assert mark != "C" or marks[index - 1] == "B", (label, "boundary before the prompt was drawn", " ".join(marks))
    assert b"AMX_ONE" in output and b"AMX_FUNCTION" in output, (label, "commands did not run")


with tempfile.TemporaryDirectory(prefix="automexia-legacy-gate-") as temporary:
    legacy = Path(temporary) / "shell-integration"
    shutil.copytree(root / "shell-integration", legacy)
    script = legacy / "bash/automexia.bash"
    text = script.read_text(encoding="utf-8")
    # Force the Bash < 4.4 path and drop PS0, which such a Bash does not have, so
    # the DEBUG-trap boundary is the only emitter. Fail loudly if the gate moves.
    assert text.count(GATE) == 1, "the Bash version gate changed; update this test"
    text = text.replace(GATE, "if true; then")
    text, removed = re.subn(r"(?m)^PS0=.*\n", "", text)
    assert removed == 1, "the PS0 assignment changed; update this test"
    script.write_text(text, encoding="utf-8")
    for label, integration_root in (("as shipped", root / "shell-integration"), ("legacy path", legacy)):
        for user_hook in (False, True):
            check(f"{label}, user prompt hook={user_hook}", drive(integration_root, user_hook))
        # Automexia's prompt replaces one that a tool rebuilds, unless the
        # person asked to keep theirs.
        output = drive(integration_root, "prompt tool")
        check(f"{label}, prompt tool", output)
        assert b"AMX_TOOL>" not in output, (label, "a prompt tool replaced Automexia's prompt")
        assert output.count(b"\x1b[36m\xce\xbb") >= EXPECTED, (label, "Automexia's prompt is missing")
        kept = drive(integration_root, "prompt tool", keep_prompt=True)
        check(f"{label}, kept prompt tool", kept)
        assert b"AMX_TOOL>" in kept and b"\x1b[36m\xce\xbb" not in kept, (label, "the kept prompt was replaced")
        # What a tool adds around the prompt stays, as a virtual environment does.
        prefixed = drive(integration_root, False, [b'PS1="(amx-env) $PS1"\n', b"\n", b"exit 0\n"])
        assert prefixed.count(b"(amx-env) ") >= 2 and b"\x1b[36m\xce\xbb" in prefixed.rsplit(b"(amx-env) ", 1)[1], (
            label, "an added prefix was lost")
print("PASS: every accepted Bash command line emits exactly one command boundary, on the shipped and the legacy (<4.4) path")
PY_LEGACY_PREEXEC

python3 "$root/tools/ci/test_shell_artifact_validation.py" --shell bash
echo 'PASS: Bash behavioral assertions completed'
if (( performance_failed )); then exit 1; fi
echo "PASS: Bash integration is prompt-safe, native-first, digest-verified, linked-parent-safe, disable-safe, idempotent, adapter-p95=${bash_adapter_p95}s, alias-reload-p95=${bash_alias_reload_p95}s, and readable icon-listing aware"
