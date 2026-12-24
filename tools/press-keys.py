#!/usr/bin/python3
"""Presses real keys in the Terminal section, on the invisible screen of the tests.

    cargo build
    sh tools/hidden-screen.sh tools/press-keys.py target/debug/docker-service-gui

The other tests call the program directly. Only this one shows that the window leaves keys
like Ctrl+R to the shell. Needs python3-gi. The shell gets an empty home folder.
"""

import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from gi.repository import Gio, GLib

DESKTOP = "org.gnome.Mutter.RemoteDesktop"
SESSION = DESKTOP + ".Session"
KEYS = {"Enter": 0xFF0D, "Down": 0xFF54, "Tab": 0xFF09, "Esc": 0xFF1B, "Ctrl": 0xFFE3}

failed = False


class Keyboard:
    def __init__(self):
        self.bus = Gio.bus_get_sync(Gio.BusType.SESSION)
        self.session = self.call("/org/gnome/Mutter/RemoteDesktop", DESKTOP, "CreateSession")[0]
        self.call(self.session, SESSION, "Start")

    def call(self, path, interface, method, arguments=None):
        flags = Gio.DBusCallFlags.NONE
        return self.bus.call_sync(
            DESKTOP, path, interface, method, arguments, None, flags, 5000, None
        ).unpack()

    def turn(self, key, is_down):
        code = KEYS.get(key) or ord(key)
        self.call(
            self.session, SESSION, "NotifyKeyboardKeysym", GLib.Variant("(ub)", (code, is_down))
        )
        time.sleep(0.02)

    def press(self, *keys):
        for key in keys:
            self.turn(key, True)
        for key in reversed(keys):
            self.turn(key, False)

    def enter(self, text):
        for letter in text:
            self.press(letter)
        self.press("Enter")


def until(ready, seconds=8):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if ready():
            return True
        time.sleep(0.1)
    return False


def check(what, file):
    """The command has worked if it made this file."""
    global failed
    is_there = until(file.exists)
    failed = failed or not is_there
    print("ok    " if is_there else "FAILED", what, flush=True)
    file.unlink(missing_ok=True)


def run(program, home):
    protocol = home / "protocol"
    environment = {
        **os.environ,
        "HOME": str(home),
        "XDG_CONFIG_HOME": str(home / "config"),
        "HISTFILE": str(home / "history"),
        "SHELL": "/bin/bash",
        # Tells when the window gets the keyboard.
        "WAYLAND_DEBUG": "client",
    }
    with protocol.open("w") as errors:
        app = subprocess.Popen([program], env=environment, stderr=errors)
    try:
        press_all(Keyboard(), home, protocol)
    finally:
        app.terminate()
        app.wait(10)


def press_all(keyboard, home, protocol):
    def has_focus():
        lines = protocol.read_text().splitlines()
        return any("wl_keyboard" in line and ".enter(" in line for line in lines)

    until(lambda: "wl_surface" in protocol.read_text())
    # GNOME begins with its overview, in front of the window.
    for _ in range(6):
        if until(has_focus, 2):
            break
        keyboard.press("Esc")
    time.sleep(0.5)

    # With the arrows past the other sections: the terminal takes the keys only after Enter.
    for _ in range(6):
        keyboard.press("Down")
        time.sleep(0.25)
    keyboard.press("Enter")
    time.sleep(2)
    made = home / "made"
    keyboard.enter(f"echo first >{made}")
    check("typing", made)
    keyboard.press("Ctrl", "r")
    time.sleep(0.4)
    keyboard.enter("first")
    check("Ctrl+R searches in the history", made)
    (home / "a-long-name").touch()
    for letter in f"cp {home}/a-lo":
        keyboard.press(letter)
    keyboard.press("Tab")
    time.sleep(0.5)
    keyboard.enter(str(made))
    check("Tab completes a name", made)
    keyboard.enter("sleep 30")
    time.sleep(0.8)
    keyboard.press("Ctrl", "c")
    keyboard.enter(f"echo second >{made}")
    check("Ctrl+C ends a program", made)
    keyboard.enter("exit")
    time.sleep(1)
    keyboard.press("Enter")
    time.sleep(1.5)
    keyboard.enter(f"echo third >{made}")
    check("Enter starts a new shell", made)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    folder = Path(__file__).resolve().parent.parent / "target"
    with tempfile.TemporaryDirectory(prefix="keys.", dir=folder) as home:
        run(sys.argv[1], Path(home))
    sys.exit(failed)
