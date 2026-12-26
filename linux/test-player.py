#!/usr/bin/env python3
"""End to end test of the native Linux player on virtual displays. Nothing real is touched.

    python3 linux/test-player.py [--player PATH] [--soak SECONDS] [--only NAME,...]

Needs ffmpeg, Xvfb, xdotool; cage for Wayland and openbox for fullscreen. The "pads" part needs root (/dev/uinput);
"dmabuf" needs root and a DRM device such as the vgem module.
"""
import argparse
import array
import fcntl
import os
from pathlib import Path
import select
import shutil
import socket
import struct
import subprocess as sp
import sys
import tempfile
import threading
import time

ROOT = Path(__file__).resolve().parents[1]
LINK_LOST, CAPTURE_LOST, HOST_CURSOR = 0x80000001, 0x80000002, 0x80000003
CODECS = {"h264": 1, "hevc": 2, "av1": 3}


def run(*args, **kwargs):
    return sp.run([str(a) for a in args], check=True, **kwargs)


def wait_for(predicate, seconds, what):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        value = predicate()
        if value:
            return value
        time.sleep(0.02)
    raise AssertionError("timeout: " + what)


# ---------------------------------------------------------------- video

def encode(work, name, codec, source, size="640x360", seconds=2, gop=30):
    """Access units (H.264/HEVC, Annex B) or temporal units (AV1) as a list of bytes."""
    out = work / name
    out.mkdir()
    base = ["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i", f"{source}{':' if '=' in source else '='}size={size}:rate=30",
            "-t", str(seconds), "-vf", "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p",
            "-colorspace", "bt709", "-color_range", "tv", "-g", str(gop), "-bf", "0", "-threads", "4"]
    if codec == "av1":
        run(*base, "-c:v", "libsvtav1", "-preset", "10", "-svtav1-params", "pred-struct=1:lp=4",
            "-f", "ivf", out / "v.ivf")
        data = (out / "v.ivf").read_bytes()[32:]
        units = []
        while data:
            size_ = struct.unpack("<I", data[:4])[0]
            units.append(data[12:12 + size_])
            data = data[12 + size_:]
        return units
    encoder = ["libx264", "-preset", "ultrafast", "-tune", "zerolatency"] if codec == "h264" else \
        ["libx265", "-preset", "ultrafast", "-tune", "zerolatency", "-x265-params", "log-level=error:repeat-headers=1"]
    run(*base, "-c:v", *encoder, "-f", "image2", out / f"%05d.{codec}")
    return [p.read_bytes() for p in sorted(out.iterdir())]


def encode444(work, name, source):
    out = work / name
    out.mkdir()
    run("ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i", f"{source}:size=640x360:rate=30", "-t", "1",
        "-vf", "scale=out_color_matrix=bt709:out_range=tv,format=yuv444p", "-colorspace", "bt709",
        "-color_range", "tv", "-bf", "0", "-c:v", "libx264", "-preset", "ultrafast", "-tune", "zerolatency",
        "-threads", "4", "-f", "image2", out / "%05d.h264")
    return [p.read_bytes() for p in sorted(out.iterdir())]


def sized(payload):
    return struct.pack("<I", len(payload)) + payload


def cursor_shape(tag_hash, side=32):
    head = struct.pack("<BQHHHHHH", 4, tag_hash, side, side, 0, 0, 640, 360)
    return head + b"\xff\xff\xff\xff" * (side * side)


# ---------------------------------------------------------------- player

class Player:
    def __init__(self, path, env, wrapper=(), pass_fds=()):
        clean = {k: v for k, v in os.environ.items() if not k.startswith("STREAM_")}
        clean.update(env)
        self.process = sp.Popen([*wrapper, str(path)], stdin=sp.PIPE, stdout=sp.PIPE, stderr=sp.PIPE,
                                env=clean, pass_fds=pass_fds)
        self.lines, self.records = [], []
        self.threads = [threading.Thread(target=self._lines, daemon=True),
                        threading.Thread(target=self._records, daemon=True)]
        for t in self.threads:
            t.start()

    def _lines(self):
        for line in self.process.stderr:
            self.lines.append(line.decode(errors="replace").rstrip())

    def _records(self):
        while True:
            data = self.process.stdout.read(24)
            if len(data) < 24:
                return
            self.records.append(data)

    def write(self, data):
        self.process.stdin.write(data)
        self.process.stdin.flush()

    def start(self, codec):
        self.write(bytes([CODECS[codec]]))

    def frames(self, units, rate=30):
        for unit in units:
            self.write(sized(unit))
            if rate:
                time.sleep(1 / rate)

    def line(self, text, seconds=15):
        try:
            return wait_for(lambda: next((s for s in self.lines if text in s), None), seconds, text)
        except AssertionError:
            raise AssertionError(f"no line with {text!r}; stderr:\n" + "\n".join(self.lines[-30:]))

    def record(self, predicate, what, since=0, seconds=5):
        return wait_for(lambda: next((r for r in self.records[since:] if predicate(r)), None), seconds, what)

    def finish(self, seconds=20):
        try:
            self.process.stdin.close()
        except BrokenPipeError:
            pass
        code = self.process.wait(timeout=seconds)
        for t in self.threads:
            t.join(timeout=5)
        errors = [s for s in self.lines if "Sanitizer" in s or "runtime error:" in s]
        assert not errors, "\n".join(self.lines[-60:])
        return code

    def kill(self):
        if self.process.poll() is None:
            self.process.kill()
            self.process.wait()


# ---------------------------------------------------------------- X11

class Xvfb:
    def __init__(self):
        # Not -displayfd: under WSLg it picks :0, which is taken.
        for number in range(90 + os.getpid() % 40, 200):
            if Path(f"/tmp/.X{number}-lock").exists():
                continue
            self.display = f":{number}"
            self.process = sp.Popen(["Xvfb", self.display, "-screen", "0", "1280x800x24", "-nolisten", "tcp"],
                                    stdout=sp.DEVNULL, stderr=sp.DEVNULL)
            probe = {**os.environ, "DISPLAY": self.display}
            for _ in range(100):
                if sp.run(["xdotool", "getmouselocation"], env=probe, capture_output=True).returncode == 0:
                    return
                if self.process.poll() is not None:
                    break
                time.sleep(0.05)
            self.close()
        raise RuntimeError("Xvfb did not start")

    def env(self, **more):
        return {"DISPLAY": self.display, "SDL_VIDEO_DRIVER": "x11", "SDL_AUDIO_DRIVER": "dummy",
                "WAYLAND_DISPLAY": "", **more}

    def tool(self, *args):
        return run("xdotool", *args, env={**os.environ, "DISPLAY": self.display}, capture_output=True).stdout.decode()

    def window(self):
        env = {**os.environ, "DISPLAY": self.display}

        def found():
            ids = sp.run(["xdotool", "search", "--name", "^Stream$"], capture_output=True, env=env).stdout.split()
            # The window of the player that just ended may still be in the list.
            asked = ids and sp.run(["xdotool", "getwindowgeometry", "--shell", ids[-1]], capture_output=True, env=env)
            return asked and not asked.returncode and (ids[-1].decode(), asked.stdout.decode())

        win, text = wait_for(found, 10, "window")
        geometry = dict(line.split("=") for line in text.split())
        return win, int(geometry["X"]), int(geometry["Y"]), int(geometry["WIDTH"]), int(geometry["HEIGHT"])

    def pixel(self, x, y):
        out = run("ffmpeg", "-loglevel", "error", "-f", "x11grab", "-draw_mouse", "0", "-video_size", "2x2",
                  "-i", f"{self.display}+{x},{y}", "-frames:v", "1", "-pix_fmt", "rgb24", "-f", "rawvideo", "-",
                  capture_output=True).stdout
        return tuple(out[:3])

    def close(self):
        self.process.terminate()
        self.process.wait()


def near(pixel, want, tolerance=8):
    return all(abs(a - b) <= tolerance for a, b in zip(pixel, want))


def expect_pixel(x, at, want, seconds=5, what="pixel"):
    last = []

    def check():
        last[:] = [x.pixel(*at)]
        return near(last[0], want)

    try:
        wait_for(check, seconds, what)
    except AssertionError:
        raise AssertionError(f"{what}: {last} instead of {want}")


# ---------------------------------------------------------------- tests

def test_codecs(t):
    """Every codec on software and NVDEC decoding, with the color read back from the screen."""
    have_cuda = Path("/usr/lib/wsl/lib/libnvcuvid.so.1").exists() or shutil.which("nvidia-smi")
    for codec in CODECS:
        units = encode(t.work, f"red-{codec}", codec, "color=c=red", seconds=1)
        for decoder in ["software"] + (["cuda"] if have_cuda else []):
            p = t.player(t.x.env(STREAM_RAW_INPUT="1", STREAM_LINUX_DECODER=decoder))
            p.start(codec)
            p.frames(units)
            info = p.line("linux_player ")
            p.line("first_frame_rendered=1")
            assert f"decoder={decoder}" in info and "backend=x11" in info and "transfer=cpu" in info, info
            _, x, y, w, h = t.x.window()
            expect_pixel(t.x, (x + w // 2, y + h // 4), (255, 0, 0), what=f"{codec} {decoder}")
            assert p.finish() == 0
            print(f"  {codec:5} {info}")


def test_fallback(t):
    """auto goes past what this machine does not have; damaged data asks for a keyframe."""
    units = encode(t.work, "fallback", "h264", "color=c=blue", seconds=1, gop=300)
    for setting in ["auto", "vaapi", "v4l2m2m"]:
        p = t.player(t.x.env(STREAM_RAW_INPUT="1", STREAM_LINUX_DECODER=setting))
        p.start("h264")
        p.frames(units[:10])
        info = p.line("linux_player ")
        print(f"  {setting:7} -> {info.split('decoder=')[1]}")
        _, x, y, w, h = t.x.window()
        before = len(p.records)
        p.write(sized(b"\x00\x00\x00\x01\x41" + b"\x5a" * 400))
        time.sleep(0.3)
        p.frames(units)
        expect_pixel(t.x, (x + w // 2, y + h // 2), (0, 0, 255), what="after damage")
        assert p.process.poll() is None
        assert not any("player_decoder_failed" in s for s in p.lines)
        print(f"          keyframe requests after damage: {sum(r[4] == 22 for r in p.records[before:])}")
        assert p.finish() == 0
    # A stream that begins without its parameters cannot be decoded: the player asks for a keyframe.
    hevc = encode(t.work, "late", "hevc", "color=c=red", seconds=1, gop=300)
    p = t.player(t.x.env(STREAM_RAW_INPUT="1", STREAM_LINUX_DECODER="software"))
    p.start("hevc")
    p.frames(hevc[1:8])
    p.record(lambda r: r[4] == 22, "keyframe request")
    p.frames(hevc)
    p.line("first_frame_rendered=1")
    assert p.finish() == 0
    print("  no parameters -> keyframe request (type 22), then the picture")
    # A stream the hardware cannot do, at the start and in the middle: the next path takes the same
    # keyframe and the window stays.
    plain = encode(t.work, "plain", "h264", "color=c=blue", seconds=1)
    full = encode444(t.work, "full", "color=c=red")
    for first in (False, True):
        p = t.player(t.x.env(STREAM_RAW_INPUT="1", STREAM_LINUX_DECODER="cuda"))
        p.start("h264")
        if first:
            p.frames(plain)
            p.line("decoder=cuda")
        p.frames(full)
        p.line("decoder=software")
        _, x, y, w, h = t.x.window()
        expect_pixel(t.x, (x + w // 2, y + h // 2), (255, 0, 0), what="4:4:4 after fallback")
        assert p.process.poll() is None and sum("linux_player " in s for s in p.lines) == (2 if first else 1)
        print("  4:4:4", "mid stream" if first else "at start", "->",
              [s for s in p.lines if s.startswith("decoder_fallback")])
        assert p.finish() == 0
    # Nothing decodable at all: every path gives up and the player says so.
    p = t.player(t.x.env(STREAM_RAW_INPUT="1"))
    p.start("h264")
    try:
        for _ in range(400):
            p.write(sized(b"\x00\x00\x00\x01\x65" + os.urandom(200)))
            time.sleep(0.005)
    except BrokenPipeError:
        pass
    p.line("player_decoder_failed=1")
    print("  garbage -> player_decoder_failed=1, exit", p.finish())


def focus(t, win):
    t.x.tool("windowfocus", "--sync", win)
    time.sleep(0.2)


def root_window(t):
    out = run("xwininfo", "-root", env={**os.environ, "DISPLAY": t.x.display}, capture_output=True).stdout.decode()
    return int(out.split("Window id: ")[1].split()[0], 16)


def keys(records):
    return [(r[5], r[6]) for r in records if r[4] == 16 and r[5] != 3]


def test_input(t):
    """Real X events become the 24-byte records."""
    units = encode(t.work, "input", "h264", "testsrc2", seconds=1)
    p = t.player(t.x.env(STREAM_RAW_INPUT="1", STREAM_DESKTOP_INPUT="1", STREAM_MOUSE="absolute",
                         STREAM_MIC_GRANTED="1"))
    p.start("h264")
    p.frames(units)
    p.line("first_frame_rendered=1")
    win, x, y, w, h = t.x.window()
    t.x.tool("mousemove", str(x + w // 2), str(y + h // 2))
    focus(t, win)

    n = len(p.records)
    t.x.tool("keydown", "a")
    p.record(lambda r: r[4] == 16 and r[5] == 1 and r[6] == 0x1e, "a down", n)
    p.record(lambda r: r[4] == 16 and r[5] == 3, "pulse while held", n)
    time.sleep(0.8)  # X autorepeat must not reach the host
    t.x.tool("keyup", "a")
    p.record(lambda r: r[4] == 16 and r[5] == 0 and r[6] == 0x1e, "a up", n)
    assert keys(p.records[n:]) == [(1, 0x1e), (0, 0x1e)], keys(p.records[n:])
    for name, scan in [("Control_R", 0x9d), ("Alt_R", None), ("Up", 0xc8), ("KP_Enter", 0x9c),
                       ("Shift_R", 0x36), ("Super_L", 0xdb), ("Print", 0xb7), ("F9", 0x43)]:
        n = len(p.records)
        t.x.tool("key", name)
        if scan:
            p.record(lambda r: r[4] == 16 and r[5] == 1 and r[6] == scan, name, n)
    print("  keys: scancodes, pulse and no autorepeat")

    n = len(p.records)
    t.x.tool("mousemove", str(x + w - 1), str(y + h - 1))
    r = p.record(lambda r: r[4] == 10 and r[6:14] == struct.pack(">II", 65535, 65535), "corner", n)
    assert r[14] == 1 and r[16] == 1
    n = len(p.records)
    t.x.tool("mousemove", str(x + w // 4), str(y + h // 4))
    t.x.tool("mousedown", "1")
    r = p.record(lambda r: r[4] == 10 and r[15] == 1, "left", n)
    px, py = struct.unpack(">II", r[6:14])
    assert abs(px - 16384) < 200 and abs(py - 16384) < 250, (px, py)
    t.x.tool("mouseup", "1")
    p.record(lambda r: r[4] == 10 and r[15] == 0, "release", n + 1)
    for button, byte, bit in [("3", 15, 2), ("2", 18, 4), ("8", 18, 8), ("9", 18, 16)]:
        n = len(p.records)
        t.x.tool("click", button)
        p.record(lambda r: r[4] == 10 and r[byte] == bit, "button " + button, n)
    for button, want in [("4", (120, 0)), ("5", (-120, 0)), ("6", (0, -120)), ("7", (0, 120))]:
        n = len(p.records)
        t.x.tool("click", button)
        r = p.record(lambda r: r[4] == 17, "wheel " + button, n)
        assert struct.unpack(">hh", r[5:9]) == want, (button, struct.unpack(">hh", r[5:9]))
    print("  pointer: absolute position, buttons, wheel both axes")

    n = len(p.records)
    t.x.tool("key", "ctrl+alt+shift+F8")
    p.record(lambda r: r[4] == 10 and r[17] == 1, "mic muted", n)

    n = len(p.records)
    t.x.tool("key", "ctrl+alt+shift+m")
    time.sleep(0.2)
    t.x.tool("mousemove_relative", "--", "40", "20")
    p.record(lambda r: r[4] == 10 and r[16] == 0 and r[6:10] != b"\0\0\0\0", "relative", n)
    last = [r for r in p.records if r[4] == 10][-1]
    print("  relative accumulated:", struct.unpack(">ii", last[6:14]))
    t.x.tool("key", "ctrl+alt+shift+m")

    n = len(p.records)
    t.x.tool("key", "ctrl+alt+shift+z")
    p.record(lambda r: r[4] == 10 and r[14] == 0, "released", n)
    assert not any(k == (1, 0x2c) for k in keys(p.records[n:])), "the Z stayed here"
    n = len(p.records)
    t.x.tool("key", "b")
    time.sleep(0.2)
    assert not any(a == 1 for a, _ in keys(p.records[n:]))
    t.x.tool("click", "1")
    p.record(lambda r: r[4] == 10 and r[14] == 1, "recaptured", n)
    assert not any(r[4] == 10 and r[15] for r in p.records[n:]), "the recapture click stayed here"
    print("  release with Ctrl+Alt+Shift+Z and click to recapture")

    n = len(p.records)
    t.x.tool("keydown", "c")
    t.x.tool("windowfocus", "--sync", str(root_window(t)))
    p.record(lambda r: r[4] == 16 and r[5] == 2, "release all on focus loss", n)
    t.x.tool("keyup", "c")
    print("  focus loss releases everything")
    focus(t, win)

    win, x, y, w, h = t.x.window()
    t.x.tool("windowsize", "--sync", win, "960", "700")
    expect_pixel(t.x, (x + 480, y + 20), (0, 0, 0), what="letterbox")
    print("  letterbox keeps the proportion")

    focus(t, win)
    t.x.tool("key", "ctrl+alt+shift+q")
    assert p.process.wait(timeout=10) == 0
    assert p.records[-1][4] in (10, 16)
    print("  Ctrl+Alt+Shift+Q exits 0")


def test_window(t):
    """Fullscreen needs a window manager: F11, Alt+Enter and the Gamescope or Steam Deck default."""
    if not shutil.which("openbox"):
        print("  skipped: no openbox")
        return
    manager = sp.Popen(["openbox", "--sm-disable"], stdout=sp.DEVNULL, stderr=sp.DEVNULL,
                       env={**os.environ, "DISPLAY": t.x.display})
    try:
        time.sleep(1)
        width = lambda: t.x.window()[3]
        p = t.player(t.x.env(STREAM_RAW_INPUT="1", STREAM_DESKTOP_INPUT="1", STREAM_MOUSE="absolute"))
        p.start("h264")
        p.frames(encode(t.work, "window", "h264", "testsrc2", seconds=1))
        p.line("first_frame_rendered=1")
        focus(t, t.x.window()[0])
        for shortcut in ["F11", "alt+Return", "ctrl+alt+shift+x"]:
            n = len(p.records)
            t.x.tool("key", shortcut)
            wait_for(lambda: width() == 1280, 5, shortcut + " fullscreen")
            time.sleep(0.3)
            t.x.tool("key", shortcut)
            wait_for(lambda: width() == 960, 5, shortcut + " windowed")
            time.sleep(0.3)
            assert not any(k in ((1, 0x57), (1, 0x1c), (1, 0x2d)) for k in keys(p.records[n:])), keys(p.records[n:])
        assert p.finish() == 0
        print("  F11, Alt+Enter and Ctrl+Alt+Shift+X toggle fullscreen and stay local")
        for name, value in [("SteamDeck", "1"), ("GAMESCOPE_WAYLAND_DISPLAY", "gamescope-0"),
                            ("STREAM_FULLSCREEN", "1")]:
            p = t.player(t.x.env(STREAM_RAW_INPUT="1", **{name: value}))
            p.start("h264")
            wait_for(lambda: width() == 1280, 10, name)
            assert p.finish() == 0
            print(f"  {name} opens in fullscreen")
    finally:
        manager.terminate()
        manager.wait()


def test_specials(t):
    """Notices, the pointer channel on stdin and on its socket, statistics and the overlay."""
    units = encode(t.work, "special", "h264", "color=c=red", seconds=1)
    stats_ours, stats_theirs = socket.socketpair(socket.AF_UNIX, socket.SOCK_DGRAM)
    cursor_ours, cursor_theirs = socket.socketpair(socket.AF_UNIX, socket.SOCK_STREAM)
    fds = (stats_theirs.fileno(), cursor_theirs.fileno())
    p = t.player(t.x.env(STREAM_RAW_INPUT="1", STREAM_DESKTOP_INPUT="1", STREAM_MOUSE="absolute",
                         STREAM_STATS_FD=str(fds[0]), STREAM_CURSOR_FD=str(fds[1])), pass_fds=fds)
    p.start("h264")
    p.frames(units)
    p.line("first_frame_rendered=1")
    win, x, y, w, h = t.x.window()
    center = (x + w // 2 - 1, y + h // 2 - 1)
    card = (x + w // 2 - 150, y + h // 2 - 36)  # inside the card, left of its text
    for notice in (LINK_LOST, CAPTURE_LOST):
        p.write(struct.pack("<I", notice))
        wait_for(lambda: not near(t.x.pixel(*card), (255, 0, 0), 60), 5, "notice card")
        p.frames(units[:3])
        expect_pixel(t.x, card, (255, 0, 0), what="card gone")
    # A lost link means the next picture is the first of a new session.
    assert sum("first_frame_rendered=1" in s for s in p.lines) == 2, p.lines
    print("  link and capture notices show and leave with the next frame")
    stats_ours.send(b"\x01")
    wait_for(lambda: not near(t.x.pixel(*card), (255, 0, 0), 60), 5, "notice from the socket")
    stats_ours.send(b"\x00")
    expect_pixel(t.x, card, (255, 0, 0), what="socket clears")
    print("  the same notices through the statistics socket")

    focus(t, win)
    t.x.tool("mousemove", str(x + w // 2 - 10), str(y + h // 2 - 10))
    message = cursor_shape(7)
    p.write(struct.pack("<I", HOST_CURSOR) + sized(message))
    expect_pixel(t.x, center, (255, 255, 255), what="pointer from stdin")
    cursor_ours.sendall(sized(b"\x02"))
    expect_pixel(t.x, center, (255, 0, 0), what="pointer hidden")
    cursor_ours.sendall(sized(struct.pack("<BQ", 3, 7)))
    expect_pixel(t.x, center, (255, 255, 255), what="pointer shown by hash")
    cursor_ours.sendall(struct.pack("<I", 0))
    expect_pixel(t.x, center, (255, 0, 0), what="pointer forgotten")
    print("  the other computer's pointer: stdin and socket, hide, reuse, forget")

    stats_ours.send(struct.pack(">9I", 12500, 8000, 990, 10, 4, 1, 0, 8000, 9000))
    corner = (x + 14, y + 14)
    t.x.tool("key", "ctrl+alt+shift+o")
    wait_for(lambda: not near(t.x.pixel(*corner), (255, 0, 0), 60), 5, "statistics")
    time.sleep(1.2)
    if t.shot:
        run("ffmpeg", "-loglevel", "error", "-y", "-f", "x11grab", "-video_size", f"{w}x{h}", "-i",
            f"{t.x.display}+{x},{y}", "-frames:v", "1", t.shot)
    t.x.tool("key", "ctrl+alt+shift+o")
    expect_pixel(t.x, corner, (255, 0, 0), what="statistics hidden")
    print("  statistics overlay toggles")
    assert p.finish() == 0
    for s in (stats_ours, stats_theirs, cursor_ours, cursor_theirs):
        s.close()


def test_container(t):
    """MPEG-TS and Matroska with sound."""
    for kind, audio, mkv in [("mpegts", "libopus", False), ("mpegts", "aac", False), ("matroska", "libopus", True)]:
        out = t.work / f"{kind}-{audio}"
        run("ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i", "color=c=red:size=640x360:rate=30",
            "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000", "-t", "2",
            "-vf", "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p", "-colorspace", "bt709",
            "-c:v", "libx264", "-preset", "ultrafast", "-tune", "zerolatency", "-threads", "4",
            "-c:a", audio, "-f", kind, out)
        env = t.x.env(SDL_AUDIO_DRIVER="disk", SDL_AUDIO_DISK_OUTPUT_FILE=str(out) + ".pcm")
        if mkv:
            env["STREAM_CONTAINER_MKV"] = "1"
        p = t.player(env)
        data = out.read_bytes()
        step = len(data) // 60
        for i in range(0, len(data), step):
            p.write(data[i:i + step])
            time.sleep(1 / 30)
        p.line("first_frame_rendered=1")
        assert p.finish() == 0
        sound = array.array("f", Path(str(out) + ".pcm").read_bytes()[:len(Path(str(out) + ".pcm").read_bytes()) // 4 * 4])
        loud = max((abs(v) for v in sound), default=0)
        assert loud > 0.05, ("silent", loud)
        print(f"  {kind}+{audio}: video shown, sound peak {loud:.2f}")


def test_wayland(t):
    """Under a headless Wayland compositor."""
    if not shutil.which("cage"):
        print("  skipped: no cage")
        return
    runtime = t.work / "xdg"
    runtime.mkdir(mode=0o700)
    units = encode(t.work, "wayland", "h264", "testsrc2", seconds=1)
    env = {"XDG_RUNTIME_DIR": str(runtime), "WLR_BACKENDS": "headless", "WLR_LIBINPUT_NO_DEVICES": "1",
           "WLR_RENDERER": "pixman", "DISPLAY": "", "SDL_VIDEO_DRIVER": "wayland", "SDL_AUDIO_DRIVER": "dummy",
           "STREAM_RAW_INPUT": "1"}
    p = t.player(env, wrapper=("cage", "--"))
    p.start("h264")
    p.frames(units)
    info = p.line("linux_player ")
    p.line("first_frame_rendered=1")
    assert "backend=wayland" in info, info
    p.finish()
    print("  ", info)


def resident(pid):
    return int(Path(f"/proc/{pid}/statm").read_text().split()[1]) * os.sysconf("SC_PAGESIZE") // 1024


def test_soak(t):
    """A long stream must not grow."""
    seconds = t.soak
    units = encode(t.work, "soak", "h264", "testsrc2", size="1280x720", seconds=2, gop=60)
    p = t.player(t.x.env(STREAM_RAW_INPUT="1", STREAM_DESKTOP_INPUT="1", STREAM_MOUSE="absolute",
                         STREAM_OVERLAY="1"))
    p.start("h264")
    start = time.monotonic()
    samples, i = [], 0
    while (now := time.monotonic() - start) < seconds:
        p.write(sized(units[i % len(units)]))
        i += 1
        if len(samples) < int(now // 5):
            samples.append(resident(p.process.pid))
        time.sleep(max(0, i / 60 - (time.monotonic() - start)))
    assert p.finish() == 0
    print("  ", p.lines[-1], f"sent={i}")
    print("   RSS KiB every 5 s:", samples)
    assert samples[-1] - samples[1] < 8192, "memory grows"


# ---------------------------------------------------------------- controllers (root)

def ioc(direction, number, size):
    return direction << 30 | size << 16 | ord("U") << 8 | number


class VirtualPad:
    """An Xbox 360 controller made with uinput, answering force feedback uploads."""
    BUTTONS = [0x130, 0x131, 0x133, 0x134, 0x136, 0x137, 0x13a, 0x13b, 0x13c, 0x13d, 0x13e]
    AXES = {0: (-32768, 32767), 1: (-32768, 32767), 2: (0, 255), 3: (-32768, 32767), 4: (-32768, 32767),
            5: (0, 255), 16: (-1, 1), 17: (-1, 1)}
    # struct uinput_ff_upload: id, retval, then two struct ff_effect (48 bytes each on 64-bit).
    UPLOAD, ERASE = 8 + 48 * 2, 12

    def __init__(self):
        self.fd = os.open("/dev/uinput", os.O_RDWR | os.O_NONBLOCK)
        bits = lambda number, value: fcntl.ioctl(self.fd, ioc(1, number, 4), value)
        for kind in (1, 3, 0x15):
            bits(100, kind)
        for button in self.BUTTONS:
            bits(101, button)
        for axis, (low, high) in self.AXES.items():
            bits(103, axis)
            fcntl.ioctl(self.fd, ioc(1, 4, 28), struct.pack("H2x6i", axis, 0, low, high, 0, 0, 0))
        bits(107, 0x50)  # FF_RUMBLE
        setup = struct.pack("4H80sI", 3, 0x045e, 0x028e, 0x114, b"Stream test pad", 16)
        fcntl.ioctl(self.fd, ioc(1, 3, len(setup)), setup)
        fcntl.ioctl(self.fd, ioc(0, 1, 0))
        self.rumbles, self.alive = [], True
        self.thread = threading.Thread(target=self._serve, daemon=True)
        self.thread.start()

    def _serve(self):
        while self.alive:
            if not select.select([self.fd], [], [], 0.05)[0]:
                continue
            _, _, kind, code, value = struct.unpack("llHHi", os.read(self.fd, 24))
            if kind != 0x0101:  # EV_UINPUT
                continue
            if code == 1:  # upload
                data = bytearray(self.UPLOAD)
                struct.pack_into("I", data, 0, value)
                fcntl.ioctl(self.fd, ioc(3, 200, self.UPLOAD), data)
                strong, weak = struct.unpack_from("HH", data, 8 + 16)
                self.rumbles.append((strong, weak))
                struct.pack_into("i", data, 4, 0)
                fcntl.ioctl(self.fd, ioc(1, 201, self.UPLOAD), data)
            elif code == 2:  # erase
                data = bytearray(self.ERASE)
                struct.pack_into("I", data, 0, value)
                fcntl.ioctl(self.fd, ioc(3, 202, self.ERASE), data)
                fcntl.ioctl(self.fd, ioc(1, 203, self.ERASE), data)

    def emit(self, kind, code, value):
        os.write(self.fd, struct.pack("llHHi", 0, 0, kind, code, value))
        os.write(self.fd, struct.pack("llHHi", 0, 0, 0, 0, 0))

    def close(self):
        self.alive = False
        self.thread.join()
        fcntl.ioctl(self.fd, ioc(0, 2, 0))
        os.close(self.fd)


def test_pads(t):
    """A uinput controller: records, slot, vibration and removal."""
    if os.geteuid() != 0:
        print("  skipped: needs root for /dev/uinput")
        return
    ours, theirs = socket.socketpair(socket.AF_UNIX, socket.SOCK_DGRAM)
    p = t.player(t.x.env(STREAM_RAW_INPUT="1", STREAM_DESKTOP_INPUT="1", STREAM_VIRTUAL_PAD="1",
                         STREAM_RUMBLE_FD=str(theirs.fileno()), SDL_JOYSTICK_DISABLE_UDEV="1"),
                 pass_fds=(theirs.fileno(),))
    p.start("h264")
    p.frames(encode(t.work, "pads", "h264", "testsrc2", seconds=1))
    p.line("first_frame_rendered=1")
    win, x, y, w, h = t.x.window()
    t.x.tool("mousemove", str(x + 100), str(y + 100))
    focus(t, win)
    pad = VirtualPad()
    try:
        r = p.record(lambda r: r[4] == 7 and r[6] == 1, "attached", seconds=10)
        assert r[5] == 0
        n = len(p.records)
        pad.emit(1, 0x130, 1)  # A
        pad.emit(1, 0x136, 1)  # LB
        pad.emit(3, 1, -32768)  # left stick up
        pad.emit(3, 3, 12345)  # right stick x
        pad.emit(3, 5, 255)  # right trigger
        pad.emit(3, 17, -1)  # D-pad up
        r = p.record(lambda r: r[4] == 7 and r[7:9] == b"\x11\x01" and r[10] == 255, "state", n)
        lx, ly, rx, ry = struct.unpack(">hhhh", r[11:19])
        assert ly == 32767 and rx == 12345, (lx, ly, rx, ry)
        print(f"  slot 0: buttons=0x{r[7]:02x}{r[8]:02x} rt={r[10]} lx={lx} ly={ly} rx={rx} ry={ry}")
        time.sleep(0.2)
        repeats = sum(r[4] == 7 for r in p.records[n:])
        assert repeats >= 4, repeats
        ours.send(bytes([0, 100, 50]))
        wait_for(lambda: (100 * 257, 50 * 257) in pad.rumbles, 5, f"rumble {pad.rumbles}")
        ours.send(bytes([0, 0, 0, 0, 8, 0, 200, 10]))
        wait_for(lambda: (200 * 257, 10 * 257) in pad.rumbles, 5, f"rumble datagram {pad.rumbles}")
        print("  vibration reaches the controller:", pad.rumbles[:3])
        n = len(p.records)
    finally:
        pad.close()
    r = p.record(lambda r: r[4] == 7 and r[6] == 0, "detached", n)
    assert r[5] == 0 and r[7:19] == bytes(12)
    print(f"  removal sends a neutral, detached report ({repeats} repeats while held)")
    assert p.finish() == 0
    ours.close()
    theirs.close()


def test_dmabuf(t):
    cards = sorted(Path("/dev/dri").glob("card*")) if Path("/dev/dri").exists() else []
    source = "/dev/udmabuf" if os.access("/dev/udmabuf", os.W_OK) else None
    source = "udmabuf" if source else next((str(c) for c in cards if os.access(c, os.W_OK)), None)
    if not source:
        print("  skipped: no udmabuf or DRM device to make a buffer")
        return
    result = sp.run([str(t.path), "--self-test-dmabuf", source], capture_output=True, text=True,
                    env={**os.environ, "SDL_VIDEO_DRIVER": "offscreen"}, timeout=60)
    print("  ", result.stderr.strip().splitlines()[-1])
    assert result.returncode == 0, result.stderr


TESTS = {"codecs": test_codecs, "fallback": test_fallback, "input": test_input, "specials": test_specials,
         "container": test_container, "wayland": test_wayland, "window": test_window, "pads": test_pads,
         "dmabuf": test_dmabuf, "soak": test_soak}


class Context:
    def __init__(self, path, work, soak, shot):
        self.path, self.work, self.soak, self.shot = path, work, soak, shot
        self.x = Xvfb()
        self.players = []

    def player(self, env, **kwargs):
        p = Player(self.path, env, **kwargs)
        self.players.append(p)
        return p


def main():
    arguments = argparse.ArgumentParser(description=__doc__)
    arguments.add_argument("--player")
    arguments.add_argument("--soak", type=int, default=60)
    arguments.add_argument("--only")
    arguments.add_argument("--screenshot", help="save the window with the statistics open")
    options = arguments.parse_args()
    os.nice(10)
    failed = []
    with tempfile.TemporaryDirectory(prefix="stream-player-") as temporary:
        work = Path(temporary)
        path = Path(options.player).resolve() if options.player else work / "bin/stream-player"
        if not options.player:
            run("bash", ROOT / "linux/player/build.sh", work / "bin")
        check = sp.run([str(path), "--self-test"], capture_output=True, text=True, timeout=120,
                       env={**os.environ, "SDL_VIDEO_DRIVER": "offscreen"})
        print(check.stderr.strip().splitlines()[-1])
        assert check.returncode == 0, check.stderr
        t = Context(path, work, options.soak, options.screenshot)
        try:
            for name in options.only.split(",") if options.only else TESTS:
                print(name)
                try:
                    TESTS[name](t)
                except Exception as error:
                    failed.append(name)
                    print(f"  FAILED: {error}")
                    for p in t.players:
                        time.sleep(0.2)
                        print(f"  player exit={p.process.poll()} stderr:", *p.lines[-25:], sep="\n    ")
                finally:
                    for p in t.players:
                        p.kill()
                    t.players.clear()
        finally:
            t.x.close()
    print("FAILED: " + ", ".join(failed) if failed else "OK")
    sys.exit(bool(failed))


if __name__ == "__main__":
    main()
