#!/usr/bin/env python3
"""Checks the KMS capture against a real card with a wlroots desktop on it.

Run it as root on a machine (or a virtual one) where sway shows one window with a title bar on the card.
The pointer is moved with swaymsg, and the pictures are compared with the ones grim takes from the desktop.

    sudo --preserve-env=SWAYSOCK,XDG_RUNTIME_DIR,WAYLAND_DISPLAY python3 linux/test-kms.py path/to/stream-capture
"""
import importlib.util
import subprocess as sp
import sys
import time
from pathlib import Path

if len(sys.argv) != 2:
    sys.exit(__doc__)
binary = Path(sys.argv[1]).resolve()
sys.argv = [sys.argv[0], str(binary)]
spec = importlib.util.spec_from_file_location("capture_tests", Path(__file__).with_name("test-capture.py"))
tests = importlib.util.module_from_spec(spec)
spec.loader.exec_module(tests)
tests.BIN = binary


def sway(*words):
    sp.run(["swaymsg", *words], check=True, stdout=sp.DEVNULL)


def screenshot(width, height, pointer):
    raw = sp.run(["grim", *(["-c"] if pointer else []), "-t", "ppm", "-"], capture_output=True, check=True).stdout
    header, data = raw[:-width * height * 3], raw[-width * height * 3:]
    assert header.split()[1:3] == [str(width).encode(), str(height).encode()], header
    return data


def patch(data, width, x, y, side=24):
    return b"".join(data[((y + r) * width + x) * 3:((y + r) * width + x + side) * 3] for r in range(side))


def distance(a, b):
    return sum(abs(p - q) for p, q in zip(a, b)) / max(len(a), 1)


def hardware_pointer():
    """A screenshot leaves the pointer drawn by software until its shape changes, as on a title bar."""
    for x, y in ((100, 12), (X, Y)):
        sway("seat", "-", "cursor", "set", str(x), str(y))
        time.sleep(0.3)


def capture(env, commands=b"", seconds=1.5):
    c = tests.Capture("kms", "card=auto:crtc=auto", env=env)
    assert c.wait_packets(5), c.lines
    if commands:
        c.send(commands)
    time.sleep(seconds)
    return c


def picture(c):
    info = tests.stream_info(c.codec, c.packets)
    width, height = info["width"], info["height"]
    frames = tests.decode(c.codec, c.packets, width, height, "rgb24")
    return width, height, frames[-1]


X, Y = 700, 420
hardware_pointer()
c = capture({"STREAM_CURSOR_SYNC": "1"}, seconds=2.5)
code = c.finish()
width, height, shown = picture(c)
rate = (len(c.packets) - 1) / (c.packets[-1][0] - c.packets[0][0])
tests.check("kms closes with the parent", code == 0, f"code={code} {c.lines[-2:]}")
tests.check("kms rate", 50 < rate < 65, f"{rate:.1f} fps")
flat = screenshot(width, height, False)
tests.check("kms picture equals the desktop", distance(patch(shown, width, X, Y), patch(flat, width, X, Y)) < 6,
            f"{width}x{height}")
images = [m for _, m in c.cursor if len(m) > 64]
tests.check("kms sends the pointer apart", bool(images), f"{len(c.cursor)} mensagens")

for name, env, commands in (("asked at the start", {}, b""), ("asked by the client", {"STREAM_CURSOR_SYNC": "1"}, b"C1")):
    hardware_pointer()
    c = capture(env, commands)
    c.finish()
    width, height, shown = picture(c)
    with_pointer = screenshot(width, height, True)
    a = distance(patch(shown, width, X, Y), patch(with_pointer, width, X, Y))
    b = distance(patch(shown, width, X, Y), patch(flat, width, X, Y))
    tests.check(f"kms draws the pointer, {name}", a < b / 2 and b > 4, f"com ponteiro {a:.1f}, sem {b:.1f}")

sys.exit(0 if all(ok for _, ok in tests.RESULTS) else 1)
