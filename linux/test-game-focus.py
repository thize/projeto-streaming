#!/usr/bin/env python3
"""Checks that a game profile on Linux only controls the program it was made for.

Opens two X11 windows on the desktop of this session (sway with XWayland, or a plain X11 session with a
window manager that honours xdotool), shares the screen for one of them and types from a client on a
virtual screen: the keys must reach the first window only while it has the focus.

Needs python3-gi with GTK 3, xdotool and xvfb, and access to /dev/uinput or an X11 session.

    python3 linux/test-game-focus.py path/to/stream
"""
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

WINDOW = '''
import gi, os, sys
gi.require_version("Gtk", "3.0")
from gi.repository import Gtk, Gdk
out = open(sys.argv[2], "a", buffering=1)
window = Gtk.Window(title=sys.argv[1])
window.set_default_size(400, 300)
window.connect("key-press-event", lambda _, e: out.write(Gdk.keyval_name(e.keyval).lower() + "\\n") and False)
window.show_all()
out.write(f"pid={os.getpid()}\\n")
Gtk.main()
'''


def main() -> int:
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    stream = Path(sys.argv[1]).resolve()
    root = Path(tempfile.mkdtemp(prefix="stream-focus-"))
    children = []

    def start(name, command, env=None, stdin=None):
        child = subprocess.Popen([str(c) for c in command], env=os.environ | (env or {}), stdin=stdin,
                                 stdout=(root / f"{name}.log").open("a"), stderr=subprocess.STDOUT)
        children.append(child)
        return child

    def wait(name, pattern, seconds=30):
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            log = root / f"{name}.log"
            text = log.read_text(errors="replace") if log.exists() else ""
            if found := re.search(pattern, text, re.M):
                return found
            time.sleep(0.1)
        raise AssertionError(f"{name}: não apareceu {pattern!r}\n{text[-2000:]}")

    def xdo(display, *command):
        return subprocess.run(["xdotool", *map(str, command)], env=os.environ | {"DISPLAY": display}, check=True,
                              capture_output=True, text=True).stdout.split()

    def focus(title):
        if os.environ.get("SWAYSOCK"):
            subprocess.run(["swaymsg", f'[title="{title}"] focus'], check=True, stdout=subprocess.DEVNULL)
        else:
            xdo(here, "windowactivate", "--sync", xdo(here, "search", "--name", title)[-1])
        time.sleep(0.5)

    failures = 0

    def check(condition, name, detail=""):
        nonlocal failures
        print(("ok: " if condition else "FALHA: ") + name, detail, flush=True)
        failures += not condition

    def typed(name):
        return [line for line in (root / f"{name}.log").read_text().split() if not line.startswith("pid=")]

    here = os.environ.get("DISPLAY", ":0")
    try:
        (root / "window.py").write_text(WINDOW)
        for name in ("jogo", "outra"):
            start(name + "-out", [sys.executable, root / "window.py", f"stream-{name}", root / f"{name}.log"],
                  {"GDK_BACKEND": "x11"})
        pid = wait("jogo", r"pid=(\d+)").group(1)
        wait("outra", r"pid=")
        time.sleep(1)
        start("screen", ["Xvfb", ":89", "-screen", "0", "1280x800x24", "-nolisten", "tcp"])
        start("host", [stream, "host", "desktop", "127.0.0.1:48741"],
              {"HOME": str(root / "h"), "STREAM_INPUT": "1", "STREAM_GAME_PID": pid})
        invite = wait("host", r"^(\S{60,})\s*$").group(1)
        client = {"HOME": str(root / "c"), "DISPLAY": ":89", "SDL_VIDEO_DRIVER": "x11", "STREAM_NATIVE": "1",
                  "STREAM_INPUT": "1", "STREAM_MOUSE": "absolute", "STREAM_LINUX_DECODER": "software",
                  "XDG_SESSION_TYPE": "x11"}
        os.environ.pop("WAYLAND_DISPLAY", None)
        player = start("client", [stream, "play", "127.0.0.1:48741"], client, subprocess.PIPE)
        player.stdin.write((invite + "\n").encode())
        player.stdin.flush()
        wait("client", r"first_frame_rendered=1")
        time.sleep(1)
        window = xdo(":89", "search", "--onlyvisible", "--class", "stream")[-1]
        xdo(":89", "windowfocus", window)
        # The keys follow the pointer, which has to be over the picture first.
        xdo(":89", "mousemove", "--window", window, 300, 300)
        focus("stream-jogo")
        xdo(":89", "key", "--delay", "80", "w", "a", "s", "d")
        time.sleep(1)
        check(typed("jogo") == ["w", "a", "s", "d"], "com o jogo em foco as teclas chegam", typed("jogo"))
        focus("stream-outra")
        xdo(":89", "key", "--delay", "80", "w", "a")
        time.sleep(1)
        check(not typed("outra") and len(typed("jogo")) == 4, "com outra janela em foco nada é digitado",
              typed("outra"))
        focus("stream-jogo")
        xdo(":89", "key", "e")
        time.sleep(1)
        check(typed("jogo")[-1:] == ["e"], "o controle volta com o foco", typed("jogo"))
        xdo(":89", "key", "--delay", "80", "p", "Return")
        time.sleep(1)
        check(typed("jogo")[-1:] == ["e"], "teclas fora do perfil não passam", typed("jogo"))
    except (AssertionError, subprocess.SubprocessError, OSError, IndexError) as error:
        check(False, str(error))
    finally:
        for child in reversed(children):
            child.terminate()
        for child in children:
            child.wait()
        if failures:
            print(f"registros em {root}")
        else:
            shutil.rmtree(root, ignore_errors=True)
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
