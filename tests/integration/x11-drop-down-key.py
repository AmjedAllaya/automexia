#!/usr/bin/env python3
"""The drop-down window shows and hides with its own system-wide key on X11.

Run it under its own X server, for example with ``xvfb-run``. It needs xdotool
and xwininfo, and uses a fresh home folder that it removes afterwards.
"""

from __future__ import annotations

import argparse
import os
from pathlib import Path
import signal
import subprocess
import tempfile
import time

HOTKEY = "ctrl+alt+space"
CONFIG = """confirm-before-quit = false
[renderer]
use-cpu = true
[session-recovery]
enabled = false
[bindings]
keys = [{ key = "space", with = "control | alt", action = "ToggleQuake" }]
"""


class Failure(RuntimeError):
    pass


def tool(*args: str) -> str:
    return subprocess.run(args, capture_output=True, text=True, timeout=10).stdout


def windows(pid: int) -> set[str]:
    return set(tool("xdotool", "search", "--onlyvisible", "--pid", str(pid)).split())


def shown(window: str) -> bool:
    return "Map State: IsViewable" in tool("xwininfo", "-id", window)


def wait(process: subprocess.Popen, predicate, message: str, seconds: float = 30):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if process.poll() is not None:
            raise Failure(f"the application exited with {process.returncode}")
        value = predicate()
        if value:
            return value
        time.sleep(0.1)
    raise Failure(message)


def focus(process: subprocess.Popen, window: str) -> None:
    # No window manager runs here, so give the focus as one would.
    tool("xdotool", "windowfocus", "--sync", window)
    wait(process, lambda: tool("xdotool", "getwindowfocus").strip() == window,
         "the window did not take the focus", 10)
    # Let the application read its focus event before the next key.
    time.sleep(1.0)


def press() -> None:
    # Hold the key as a hand does, shorter than the key repeat delay. The
    # application answers while the key is down, which is when its grab has the
    # keyboard. A press and release in one instant would pass without that.
    subprocess.run(["xdotool", "keydown", HOTKEY], check=True, timeout=10)
    time.sleep(0.3)
    subprocess.run(["xdotool", "keyup", HOTKEY], check=True, timeout=10)


def run(binary: Path) -> None:
    with tempfile.TemporaryDirectory(prefix="automexia-drop-down-") as temporary:
        home = Path(temporary).resolve()
        config = home / "config"
        config.mkdir()
        (config / "config.toml").write_text(CONFIG, encoding="utf-8")
        env = {name: os.environ[name] for name in ("PATH", "DISPLAY", "XAUTHORITY", "LANG", "LC_ALL")
               if name in os.environ}
        env.update(HOME=str(home), XDG_CONFIG_HOME=str(home / ".config"),
                   XDG_DATA_HOME=str(home / ".local/share"), XDG_CACHE_HOME=str(home / ".cache"),
                   XDG_STATE_HOME=str(home / ".local/state"), XDG_RUNTIME_DIR=str(home),
                   AUTOMEXIA_CONFIG_HOME=str(config), RIO_CONFIG_HOME=str(home / "legacy-config"),
                   WINIT_UNIX_BACKEND="x11", SHELL="/bin/sh", HISTFILE="/dev/null", RUST_LOG="error")
        process = subprocess.Popen([str(binary), "--working-dir", str(home)], cwd=home, env=env,
                                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                   start_new_session=True)
        try:
            main = wait(process, lambda: windows(process.pid), "no first window")
            focus(process, next(iter(main)))
            press()
            drop_down = next(iter(wait(
                process, lambda: windows(process.pid) - main, "the key did not open the drop-down")))
            for turn in (1, 2):
                focus(process, drop_down)
                press()
                wait(process, lambda: not shown(drop_down),
                     f"the key did not hide the focused drop-down (time {turn})", 10)
                press()
                wait(process, lambda: shown(drop_down),
                     f"the key did not show the hidden drop-down (time {turn})", 10)
        finally:
            try:
                os.killpg(process.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            process.wait(timeout=10)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    args = parser.parse_args()
    try:
        run(args.binary.resolve())
    except (Failure, OSError, subprocess.SubprocessError) as error:
        print(f"drop-down key: FAILED: {error}")
        return 1
    print("drop-down key: passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
