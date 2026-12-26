#!/usr/bin/env python3
"""Exercises stream-capture: synthetic source, X11 on Xvfb, PipeWire and the error paths.

Usage: test-capture.py [--bin DIR] [--only GROUP,...] [--soak SECONDS]
Groups: basic, synthetic, x11, pipewire, portal, errors, memory.
Without --bin the program is built into a temporary directory. Needs ffmpeg, Xvfb, xrandr, xdotool,
pipewire, wireplumber, gst-launch-1.0 and a C compiler; what is missing is reported as skipped.
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import signal
import socket
import struct
import subprocess as sp
import sys
import tempfile
import threading
import time

ROOT = Path(__file__).resolve().parent
RESULTS = []
BIN = None


def check(name, ok, detail=""):
    RESULTS.append((name, bool(ok)))
    print(f"{'ok  ' if ok else 'FAIL'} {name} {detail}", flush=True)


def skip(name, why):
    print(f"skip {name}: {why}", flush=True)


class Capture:
    def __init__(self, source, selector, encoder="libx264", fps=60, kbps=8000, seconds=0, env=None, pass_fds=()):
        environment = {k: v for k, v in os.environ.items() if not k.startswith("STREAM_")}
        environment.update(env or {})
        self.process = sp.Popen([str(BIN), source, selector, encoder, str(fps), str(kbps), str(seconds)],
                                stdin=sp.PIPE, stdout=sp.PIPE, stderr=sp.PIPE, env=environment, pass_fds=pass_fds)
        self.packets = []  # (arrival, bytes)
        self.cursor = []   # (arrival, message)
        self.lines = []
        self.codec = 0
        self.bad = None
        self.readers = [threading.Thread(target=f, daemon=True) for f in (self._stdout, self._stderr)]
        for t in self.readers:
            t.start()

    def _exact(self, n):
        data = self.process.stdout.read(n)
        if len(data) != n:
            raise EOFError
        return data

    def _stdout(self):
        try:
            if self._exact(4) != b"R1FR":
                self.bad = "magic"
                return
            self.codec = self._exact(1)[0]
            while True:
                size = struct.unpack("<I", self._exact(4))[0]
                if size == 0xFFFFFFFE:
                    size = struct.unpack("<I", self._exact(4))[0]
                    if not 0 < size <= 300000:
                        self.bad = "cursor size"
                        return
                    self.cursor.append((time.monotonic(), self._exact(size)))
                    continue
                if not 0 < size <= 8388608:
                    self.bad = "frame size"
                    return
                data = self._exact(size)
                self.packets.append((time.monotonic(), data))
        except EOFError:
            pass

    def _stderr(self):
        for line in self.process.stderr:
            self.lines.append(line.decode(errors="replace").rstrip())

    def send(self, data):
        self.process.stdin.write(data)
        self.process.stdin.flush()

    def wait_packets(self, n=1, timeout=8):
        end = time.monotonic() + timeout
        while len(self.packets) < n and time.monotonic() < end and self.process.poll() is None:
            time.sleep(0.005)
        return len(self.packets) >= n

    def finish(self, timeout=10, close=True):
        if close:
            try:
                self.process.stdin.close()
            except OSError:
                pass
        try:
            code = self.process.wait(timeout)
        except sp.TimeoutExpired:
            self.process.kill()
            code = "timeout"
        for t in self.readers:
            t.join(5)
        return code

    def has(self, text):
        return any(text in line for line in self.lines)


def nals(data):
    i = data.find(b"\0\0\1")
    while i >= 0:
        yield i + 3
        i = data.find(b"\0\0\1", i + 3)


def obus(data):
    i = 0
    while i < len(data):
        head = data[i]
        kind = (head >> 3) & 15
        i += 1 + ((head >> 2) & 1)
        size, shift = 0, 0
        while head & 2:
            byte = data[i]
            i += 1
            size |= (byte & 127) << shift
            shift += 7
            if not byte & 128:
                break
        yield kind
        i += size


def is_key(codec, data):
    if codec == 1:
        types = {data[i] & 31 for i in nals(data)}
        return 5 in types and {7, 8} <= types
    if codec == 2:
        types = {(data[i] >> 1) & 63 for i in nals(data)}
        return bool(types & {19, 20}) and {32, 33, 34} <= types
    return 1 in set(obus(data))  # AV1 repeats the sequence header on key frames


DEMUXER = {1: "h264", 2: "hevc", 3: "obu"}


def stream_info(codec, packets):
    out = sp.run(["ffprobe", "-v", "error", "-f", DEMUXER[codec], "-i", "-", "-show_entries",
                  "stream=width,height,color_space,color_range", "-of", "json"],
                 input=b"".join(p for _, p in packets[:30]), stdout=sp.PIPE, check=True).stdout
    return json.loads(out)["streams"][0]


def decode(codec, packets, width, height, pix="gray"):
    out = sp.run(["ffmpeg", "-v", "error", "-threads", "4", "-f", DEMUXER[codec], "-i", "-", "-fps_mode",
                  "passthrough", "-f", "rawvideo", "-pix_fmt", pix, "-"],
                 input=b"".join(p for _, p in packets), stdout=sp.PIPE, check=True).stdout
    size = width * height * (3 if pix == "rgb24" else 1)
    return [out[i:i + size] for i in range(0, len(out), size)]


def marks(frame, width):
    block = width // 32
    values = []
    for row in range(2):
        y = row * block + block // 2
        values.append(sum(1 << bit for bit in range(32) if frame[y * width + bit * block + block // 2] > 128))
    return values


def rate_kbps(packets, start, end):
    return sum(len(p) for t, p in packets if start <= t < end) * 8 / 1000 / (end - start)


def pixel(codec, packets, width, height, x, y, index=-1):
    frame = decode(codec, packets, width, height, "rgb24")[index]
    at = (y * width + x) * 3
    return tuple(frame[at:at + 3])


def close_to(a, b, slack=14):
    return all(abs(x - y) <= slack for x, y in zip(a, b))


def group_basic():
    out = sp.run([str(BIN), "--self-test"], capture_output=True, text=True)
    check("self-test", out.returncode == 0 and "self_test=ok" in out.stdout, out.stderr.strip())
    out = sp.run([str(BIN), "--probe"], capture_output=True, text=True, timeout=60)
    probe = json.loads(out.stdout)
    check("probe", out.returncode == 0 and "libx264" in probe["encoders"], out.stdout.strip())
    return probe


def synthetic(encoder, probe):
    name = f"test {encoder}"
    if encoder not in probe["encoders"]:
        return skip(name, "encoder not available")
    c = Capture("test", "1280x720", encoder, env={"STREAM_ENDLESS_GOP": "1"})
    c.wait_packets(1)
    time.sleep(3)
    before_i = len(c.packets)
    c.send(b"I")
    time.sleep(1)
    rate_at = time.monotonic()
    before_rate = len(c.packets)
    c.send(b"B002000\n")
    time.sleep(5)
    end = time.monotonic()
    before_v = len(c.packets)
    c.send(b"V3:5\n")
    time.sleep(0.5)
    code = c.finish()
    packets = c.packets
    check(f"{name}: exit and framing", code == 0 and not c.bad and packets, f"code={code} {c.bad or ''}")
    if not packets:
        print("\n".join(c.lines))
        return
    keys = [i for i, (_, p) in enumerate(packets) if is_key(c.codec, p)]
    check(f"{name}: starts with a key frame carrying parameter sets", keys[:1] == [0])
    check(f"{name}: status lines",
          c.has("gpu_nv12=0") and c.has(f"linux_capture source=test encoder={encoder} transfer=cpu")
          and c.has("yuv444=0 fps=60"))
    info = stream_info(c.codec, packets)
    check(f"{name}: BT.709 limited", info.get("color_space") == "bt709" and info.get("color_range") == "tv", str(info))
    frames = decode(c.codec, packets, 1280, 720)
    check(f"{name}: every packet decodes", len(frames) == len(packets), f"{len(frames)}/{len(packets)}")
    # Read before the rate drop: at a quarter of the rate the noise blurs the marks.
    frames = frames[:before_rate]
    values = [marks(f, 1280) for f in frames]
    # Key frames are left out: with a buffer of a frame and a half over noise they can be too blurred to read.
    readable = [i for i in range(len(values)) if not is_key(c.codec, packets[i][1])]
    wrong = [(i, values[i][0] - values[j][0] - (i - j)) for j, i in zip(readable, readable[1:])
             if values[i][0] - values[j][0] != i - j]
    check(f"{name}: no repeated or lost picture", not wrong, f"wrong={wrong[:4]}")
    print("     " + next((l for l in c.lines if l.startswith("encoded=")), ""))
    window = [t for t, _ in packets[30:before_i]]
    fps = (len(window) - 1) / (window[-1] - window[0])
    gaps = sorted(b - a for a, b in zip(window, window[1:]))
    check(f"{name}: pace", 58 <= fps <= 61.5 and gaps[-1] < 0.05,
          f"fps={fps:.2f} gap_p99={gaps[int(len(gaps) * .99)] * 1000:.1f}ms max={gaps[-1] * 1000:.1f}ms")
    delays = sorted(((int(t * 1e6) - v[1]) & 0xFFFFFFFF) / 1000 for i, ((t, _), v) in enumerate(zip(packets, values)) if i >= 30 and i in readable)
    check(f"{name}: capture to pipe delay", delays[len(delays) // 2] < 25,
          f"median={delays[len(delays) // 2]:.1f}ms p95={delays[int(len(delays) * .95)]:.1f}ms")
    after = [k - before_i for k in keys if k >= before_i]
    check(f"{name}: I gives a key frame within 2", after and after[0] <= 2, f"offset={after[:1]}")
    high = rate_kbps(packets, rate_at - 2, rate_at)
    low = rate_kbps(packets, end - 2, end)
    check(f"{name}: B changes the measured rate", 5500 <= high <= 11000 and 1300 <= low <= 2800,
          f"{high:.0f} -> {low:.0f} kbps")
    rate_keys = [k for k in keys if rate_at <= packets[k][0] < end]
    expected = 0 if encoder == "libx264" else 1
    check(f"{name}: key frames caused by the rate change", len(rate_keys) <= expected, f"{len(rate_keys)}")
    after_v = [k - before_v for k in keys if k >= before_v]
    check(f"{name}: V gives a key frame", after_v and after_v[0] <= 2, f"offset={after_v[:1]}")


def group_synthetic(probe):
    for encoder in ("libx264", "h264_nvenc", "hevc_nvenc", "av1_nvenc"):
        synthetic(encoder, probe)

    c = Capture("test", "1280x720", env={"STREAM_MAX_WIDTH": "640", "STREAM_YUV444": "1"}, seconds=1)
    code = c.finish(close=False)
    info = stream_info(c.codec, c.packets)
    check("reduced size", (info["width"], info["height"]) == (640, 360), f"{info['width']}x{info['height']}")
    check("seconds limit ends with 0", code == 0 and 50 <= len(c.packets) <= 70, f"code={code} n={len(c.packets)}")
    check("4:4:4 refused with a note", c.has("capture_format_refused yuv444=1"))

    for endless, wanted in ((False, 2), (True, 1)):
        c = Capture("test", "640x360", env={"STREAM_ENDLESS_GOP": "1"} if endless else {}, seconds=7, fps=30, kbps=2000)
        c.finish(close=False)
        keys = sum(is_key(c.codec, p) for _, p in c.packets)
        check(f"{'endless' if endless else 'periodic'} GOP", keys == wanted, f"key frames={keys} in 7 s")

    c = Capture("test", "1280x720", env={"STREAM_CURSOR_SYNC": "1"}, kbps=40000)
    c.wait_packets(20)
    time.sleep(0.3)
    kinds = [m[0] for _, m in c.cursor]
    check("separate pointer: active and shape", kinds == [1, 4], str(kinds))
    if kinds == [1, 4]:
        _, w, h, _, _, sw, sh = struct.unpack("<QHHHHHH", c.cursor[1][1][1:21])
        check("separate pointer: shape layout", (w, h, sw, sh) == (12, 16, 1280, 720)
              and len(c.cursor[1][1]) == 21 + w * h * 4)
    at = (645, 374)  # inside the arrow of the synthetic source, next to a colored bar
    check("separate pointer: not in the picture", not close_to(pixel(c.codec, c.packets, 1280, 720, *at), (255,) * 3))
    c.send(b"C1")
    time.sleep(0.5)
    n = len(c.packets)
    check("C1 draws the pointer into the picture", close_to(pixel(c.codec, c.packets[:n], 1280, 720, *at), (255,) * 3, 30))
    c.send(b"C0")
    time.sleep(0.5)
    check("C0 takes it out again", not close_to(pixel(c.codec, c.packets, 1280, 720, *at), (255,) * 3))
    check("pointer capture ends on EOF", c.finish() == 0)


XWIN = r"""
#include <stdio.h>
#include <string.h>
#include <X11/Xlib.h>
#include <X11/cursorfont.h>
#include <poll.h>
#include <unistd.h>
#include <time.h>
// xwin X Y W H COLOR: a solid window driven by lines on stdin.
int main(int argc, char **argv) {
    Display *d = XOpenDisplay(NULL);
    unsigned long color = strtoul(argv[5], 0, 16);
    XSetWindowAttributes a = {.background_pixel = color, .override_redirect = True};
    Window w = XCreateWindow(d, DefaultRootWindow(d), atoi(argv[1]), atoi(argv[2]), atoi(argv[3]), atoi(argv[4]),
                             0, CopyFromParent, InputOutput, CopyFromParent, CWBackPixel | CWOverrideRedirect, &a);
    XDefineCursor(d, w, XCreateFontCursor(d, XC_crosshair));
    XMapRaised(d, w);
    XSync(d, False);
    printf("%lu\n", w);
    fflush(stdout);
    int animate = 0;
    char line[64];
    for (;;) {
        struct pollfd p = {0, POLLIN, 0};
        if (poll(&p, 1, animate ? 4 : 100) > 0) {
            ssize_t n = read(0, line, sizeof line - 1);
            if (n <= 0) return 0;
            line[n] = 0;
            unsigned v, h;
            if (sscanf(line, "color %x", &v) == 1) { color = v; XSetWindowBackground(d, w, v); XClearWindow(d, w); }
            else if (sscanf(line, "size %u %u", &v, &h) == 2) XResizeWindow(d, w, v, h);
            else if (!strncmp(line, "animate", 7)) animate = !animate;
            else if (!strncmp(line, "remap", 5)) XUnmapWindow(d, w), XMapWindow(d, w);
            else if (!strncmp(line, "destroy", 7)) XDestroyWindow(d, w), animate = 0;
            XSync(d, False);
        }
        if (animate) {
            static int step;
            GC gc = XCreateGC(d, w, 0, 0);
            XSetForeground(d, gc, (++step & 1) ? 0xffffff : color);
            XFillRectangle(d, w, gc, step % 100, 40, 20, 20);
            XFreeGC(d, gc);
            XSync(d, False);
        }
    }
}
"""


class Window:
    def __init__(self, helper, env, x, y, w, h, color):
        self.process = sp.Popen([helper, str(x), str(y), str(w), str(h), color], stdin=sp.PIPE, stdout=sp.PIPE, env=env)
        self.id = int(self.process.stdout.readline())

    def send(self, text):
        self.process.stdin.write(text.encode() + b"\n")
        self.process.stdin.flush()

    def close(self):
        self.process.kill()
        self.process.wait()


def group_x11(work):
    if not shutil.which("Xvfb"):
        return skip("x11", "Xvfb missing")
    helper = str(work / "xwin")
    source = work / "xwin.c"
    source.write_text("#include <stdlib.h>\n" + XWIN)
    sp.run(["cc", "-O2", str(source), "-o", helper, "-lX11"], check=True)
    # A fixed number: where /tmp/.X11-unix is read only, Xvfb cannot choose one by itself.
    number = next(n for n in range(90, 200) if not Path(f"/tmp/.X{n}-lock").exists())
    display = f":{number}"
    server = sp.Popen(["Xvfb", display, "-screen", "0", "1280x720x24", "-nolisten", "tcp"],
                      stdout=sp.DEVNULL, stderr=sp.DEVNULL)
    for _ in range(100):
        if sp.run(["xrandr", "-d", display], capture_output=True).returncode == 0:
            break
        time.sleep(0.05)
    env = {**os.environ, "DISPLAY": display}
    windows = []
    try:
        time.sleep(0.3)
        out = sp.run([str(BIN), "--monitors", display], capture_output=True, text=True)
        monitors = json.loads(out.stdout or "[]")
        if not monitors:
            print(out.stderr)
        check("x11 --monitors", monitors and monitors[0]["width"] == 1280 and monitors[0]["height"] == 720,
              json.dumps(monitors))
        first = Window(helper, env, 100, 100, 400, 300, "ff0000")
        windows.append(first)

        c = Capture("x11", display)
        c.wait_packets(1)
        time.sleep(3)
        now = time.monotonic()
        idle = sum(1 for t, _ in c.packets if now - 2 <= t < now) / 2
        check("x11 still screen repeats slowly", 4.5 <= idle <= 7.5, f"{idle:.1f} packets/s")
        red = pixel(c.codec, c.packets, 1280, 720, 300, 250)
        check("x11 color", close_to(red, (255, 0, 0)), str(red))
        check("x11 status line", c.has("linux_capture source=x11 encoder=libx264 transfer=cpu"))
        delays = []
        for color in ("00ff00", "0000ff", "00ff00", "0000ff", "00ff00"):
            time.sleep(0.4)
            n, at = len(c.packets), time.monotonic()
            first.send(f"color {color}")
            # The next packet after the change is the changed one unless an idle repeat was in flight.
            c.wait_packets(n + 1)
            delays.append((c.packets[n][0] - at) * 1000)
        time.sleep(0.3)
        green = pixel(c.codec, c.packets, 1280, 720, 300, 250)
        check("x11 change arrives at once", sorted(delays)[2] < 50 and close_to(green, (0, 255, 0)),
              f"median={sorted(delays)[2]:.1f}ms {green}")
        first.send("animate")
        time.sleep(3)
        now = time.monotonic()
        busy = sum(1 for t, _ in c.packets if now - 2 <= t < now) / 2
        check("x11 moving screen at the requested rate", 56 <= busy <= 62, f"{busy:.1f} fps")
        first.send("animate")

        sp.run(["xrandr", "--fb", "1024x600"], env=env, capture_output=True)
        current = sp.run(["xrandr", "--current"], env=env, capture_output=True, text=True).stdout
        if "current 1024 x 600" in current:
            time.sleep(1)
            tail = [i for i, (_, p) in enumerate(c.packets) if is_key(c.codec, p)][-1]
            info = stream_info(c.codec, c.packets[tail:])
            check("x11 resolution change in flight", (info["width"], info["height"]) == (1024, 600)
                  and c.process.poll() is None, f"{info['width']}x{info['height']}")
            sp.run(["xrandr", "--fb", "1280x720"], env=env, capture_output=True)
            time.sleep(0.5)
        else:
            skip("x11 resolution change", "Xvfb refused xrandr")
        check("x11 ends on EOF", c.finish() == 0, "\n".join(c.lines[-3:]) if c.process.returncode else "")

        c = Capture("x11", f"{display}+100,100,400,300")
        c.wait_packets(3)
        info = stream_info(c.codec, c.packets)
        green = pixel(c.codec, c.packets, 400, 300, 200, 150)
        check("x11 region", (info["width"], info["height"]) == (400, 300) and close_to(green, (0, 255, 0)), str(green))
        c.finish()

        target = f"{display}/{first.id:#x}"
        c = Capture("x11-window", target)
        c.wait_packets(3)
        first.send("color ff0000")
        time.sleep(0.6)
        red = pixel(c.codec, c.packets, 400, 300, 150, 120)
        check("x11 window color", close_to(red, (255, 0, 0)), str(red))
        cover = Window(helper, env, 150, 150, 200, 200, "ffff00")
        windows.append(cover)
        first.send("color ff00ff")
        time.sleep(0.6)
        magenta = pixel(c.codec, c.packets, 400, 300, 150, 120)
        check("x11 window, covered by another one", close_to(magenta, (255, 0, 255)), str(magenta))
        cover.close()
        first.send("size 320 240")
        time.sleep(0.8)
        tail = [i for i, (_, p) in enumerate(c.packets) if is_key(c.codec, p)][-1]
        info = stream_info(c.codec, c.packets[tail:])
        check("x11 window resize", (info["width"], info["height"]) == (320, 240), f"{info['width']}x{info['height']}")
        # Hidden and shown in one go: the old backing picture is gone and no longer changes.
        first.send("remap")
        time.sleep(0.5)
        first.send("color 00ffff")
        time.sleep(0.6)
        cyan = pixel(c.codec, c.packets[tail:], 320, 240, 150, 120)
        check("x11 window shown again keeps moving", close_to(cyan, (0, 255, 255)), str(cyan))
        first.send("destroy")
        code = c.finish(close=False)
        check("x11 closed window", code == 3 and c.has("capture_access=lost") and c.has("CAPTURE_ERROR=window-closed"),
              f"code={code}")

        under = Window(helper, env, 0, 0, 640, 480, "000000")
        windows.append(under)
        move = lambda x, y: sp.run(["xdotool", "mousemove", str(x), str(y)], env=env, check=True)
        move(320, 240)
        c = Capture("x11", f"{display}+0,0,640,480", env={"STREAM_CURSOR_SYNC": "1"})
        c.wait_packets(3)
        time.sleep(0.5)
        kinds = [m[0] for _, m in c.cursor]
        check("x11 pointer: active and shape", kinds == [1, 4], str(kinds))
        move(900, 600)
        time.sleep(0.3)
        check("x11 pointer leaving the area hides it", c.cursor[-1][1][0] == 2)
        move(330, 250)
        time.sleep(0.3)
        check("x11 pointer coming back reuses the shape", c.cursor[-1][1][0] == 3 and len(c.cursor[-1][1]) == 9)
        def brightest(left, top):
            frame = decode(c.codec, c.packets, 640, 480)[-1]
            return max(frame[y * 640 + x] for y in range(top, top + 30) for x in range(left, left + 30))

        clean = brightest(315, 235)
        c.send(b"C1")
        time.sleep(0.5)
        drawn = brightest(315, 235)
        check("x11 C1 draws the pointer", clean < 40 and drawn > 120, f"{clean} -> {drawn}")
        n = len(c.packets)
        move(100, 100)
        time.sleep(0.3)
        moved = brightest(85, 85)
        check("x11 drawn pointer follows the mouse", len(c.packets) > n and moved > 120, str(moved))
        c.finish()

        c = Capture("x11", display)
        c.wait_packets(3)
        for w in windows:
            w.close()
        server.terminate()
        server.wait(10)
        code = c.finish(close=False)
        check("x11 server gone", code == 3 and c.has("CAPTURE_ERROR=display-lost"), f"code={code}")
    finally:
        for w in windows:
            w.close()
        if server.poll() is None:
            server.terminate()
            server.wait(10)


PRODUCER = r"""
#include <stdio.h>
#include <string.h>
#include <pipewire/pipewire.h>
#include <spa/param/video/format-utils.h>
#include <spa/param/buffers.h>
#include <spa/buffer/meta.h>
// Screen-like producer: solid color, pointer as metadata, size change after 3 s.
static struct pw_stream *stream;
static struct pw_main_loop *loop;
static struct spa_video_info_raw format;
static int ticks, node_printed;
static const struct spa_pod *offer(struct spa_pod_builder *b, int w, int h) {
    return spa_pod_builder_add_object(b, SPA_TYPE_OBJECT_Format, SPA_PARAM_EnumFormat,
        SPA_FORMAT_mediaType, SPA_POD_Id(SPA_MEDIA_TYPE_video),
        SPA_FORMAT_mediaSubtype, SPA_POD_Id(SPA_MEDIA_SUBTYPE_raw),
        SPA_FORMAT_VIDEO_format, SPA_POD_Id(SPA_VIDEO_FORMAT_BGRx),
        SPA_FORMAT_VIDEO_size, SPA_POD_Rectangle(&SPA_RECTANGLE(w, h)),
        SPA_FORMAT_VIDEO_framerate, SPA_POD_Fraction(&SPA_FRACTION(0, 1)));
}
static void on_param(void *data, uint32_t id, const struct spa_pod *param) {
    if (!param || id != SPA_PARAM_Format) return;
    spa_format_video_raw_parse(param, &format);
    uint8_t storage[1024];
    struct spa_pod_builder b = SPA_POD_BUILDER_INIT(storage, sizeof storage);
    const struct spa_pod *params[2];
    int stride = format.size.width * 4;
    params[0] = spa_pod_builder_add_object(&b, SPA_TYPE_OBJECT_ParamBuffers, SPA_PARAM_Buffers,
        SPA_PARAM_BUFFERS_buffers, SPA_POD_CHOICE_RANGE_Int(4, 2, 8),
        SPA_PARAM_BUFFERS_blocks, SPA_POD_Int(1),
        SPA_PARAM_BUFFERS_size, SPA_POD_Int(stride * (int)format.size.height),
        SPA_PARAM_BUFFERS_stride, SPA_POD_Int(stride),
        SPA_PARAM_BUFFERS_dataType, SPA_POD_CHOICE_FLAGS_Int(1 << SPA_DATA_MemFd));
    params[1] = spa_pod_builder_add_object(&b, SPA_TYPE_OBJECT_ParamMeta, SPA_PARAM_Meta,
        SPA_PARAM_META_type, SPA_POD_Id(SPA_META_Cursor),
        SPA_PARAM_META_size, SPA_POD_Int(sizeof(struct spa_meta_cursor) + sizeof(struct spa_meta_bitmap) + 24 * 24 * 4));
    pw_stream_update_params(stream, params, 2);
}
static void on_process(void *data) {
    struct pw_buffer *p = pw_stream_dequeue_buffer(stream);
    if (!p) return;
    struct spa_data *d = &p->buffer->datas[0];
    int stride = format.size.width * 4, size = stride * format.size.height;
    if (d->data && (int)d->maxsize >= size) {
        uint32_t color = ticks < 90 ? 0x0000ff : 0x00ff00;
        for (int i = 0; i < size / 4; ++i) ((uint32_t *)d->data)[i] = color;
        d->chunk->offset = 0; d->chunk->stride = stride; d->chunk->size = size;
    }
    struct spa_meta_cursor *m = spa_buffer_find_meta_data(p->buffer, SPA_META_Cursor, sizeof *m);
    if (m) {
        memset(m, 0, sizeof *m);
        m->id = 1; m->position.x = 100 + ticks % 50; m->position.y = 80; m->hotspot.x = 2; m->hotspot.y = 3;
        m->bitmap_offset = sizeof *m;
        struct spa_meta_bitmap *bm = SPA_PTROFF(m, m->bitmap_offset, struct spa_meta_bitmap);
        bm->format = SPA_VIDEO_FORMAT_BGRA; bm->size = SPA_RECTANGLE(24, 24); bm->stride = 96; bm->offset = sizeof *bm;
        uint8_t *px = SPA_PTROFF(bm, bm->offset, uint8_t);
        // As compositors do while the pointer is on another screen.
        if (ticks >= 110 && ticks < 130) m->id = 0;
        for (int i = 0; i < 24 * 24; ++i) { px[i * 4] = 0; px[i * 4 + 1] = 0; px[i * 4 + 2] = 128; px[i * 4 + 3] = 128; }
    }
    pw_stream_queue_buffer(stream, p);
}
static void on_timeout(void *data, uint64_t n) {
    if (!node_printed && pw_stream_get_node_id(stream) != SPA_ID_INVALID) {
        printf("%u\n", pw_stream_get_node_id(stream));
        fflush(stdout);
        node_printed = 1;
    }
    if (pw_stream_get_state(stream, NULL) != PW_STREAM_STATE_STREAMING) return;
    if (++ticks == 90) {
        uint8_t storage[1024];
        struct spa_pod_builder b = SPA_POD_BUILDER_INIT(storage, sizeof storage);
        const struct spa_pod *params[1] = {offer(&b, 800, 450)};
        pw_stream_update_params(stream, params, 1);
    }
    pw_stream_trigger_process(stream);
}
static const struct pw_stream_events events = {PW_VERSION_STREAM_EVENTS, .param_changed = on_param, .process = on_process};
int main(void) {
    pw_init(NULL, NULL);
    loop = pw_main_loop_new(NULL);
    stream = pw_stream_new_simple(pw_main_loop_get_loop(loop), "producer",
        pw_properties_new(PW_KEY_MEDIA_CLASS, "Video/Source", PW_KEY_NODE_NAME, "producer", NULL), &events, NULL);
    uint8_t storage[1024];
    struct spa_pod_builder b = SPA_POD_BUILDER_INIT(storage, sizeof storage);
    const struct spa_pod *params[1] = {offer(&b, 640, 360)};
    pw_stream_connect(stream, PW_DIRECTION_OUTPUT, PW_ID_ANY, PW_STREAM_FLAG_DRIVER | PW_STREAM_FLAG_MAP_BUFFERS, params, 1);
    struct spa_source *timer = pw_loop_add_timer(pw_main_loop_get_loop(loop), on_timeout, NULL);
    struct timespec every = {0, 33333333};
    pw_loop_update_timer(pw_main_loop_get_loop(loop), timer, &every, &every, false);
    pw_main_loop_run(loop);
    return 0;
}
"""


class Session:
    """A private D-Bus session with PipeWire and WirePlumber."""

    def __init__(self, work, extra=None):
        runtime = work / "runtime"
        runtime.mkdir(mode=0o700, exist_ok=True)
        config = work / "config"
        config.mkdir(exist_ok=True)
        self.env = {**os.environ, "XDG_RUNTIME_DIR": str(runtime), "XDG_CONFIG_HOME": str(config),
                    "XDG_STATE_HOME": str(work / "state"), **(extra or {})}
        for name in ("DISPLAY", "WAYLAND_DISPLAY", "PIPEWIRE_REMOTE"):
            self.env.pop(name, None)
        self.children = []
        self.log = open(work / "session.log", "ab")
        bus = self.start(["dbus-daemon", "--session", "--nofork", "--print-address=1"], stdout=sp.PIPE)
        self.env["DBUS_SESSION_BUS_ADDRESS"] = bus.stdout.readline().decode().strip()
        self.start(["pipewire"])
        self.wait_for(runtime / "pipewire-0")
        self.start(["wireplumber"])
        time.sleep(1.5)
        self.socket = str(runtime / "pipewire-0")

    def start(self, command, **kwargs):
        kwargs.setdefault("stdout", self.log)
        child = sp.Popen(command, stderr=self.log, env=self.env, start_new_session=True, **kwargs)
        self.children.append(child)
        return child

    def wait_for(self, path, timeout=10):
        end = time.monotonic() + timeout
        while not path.exists() and time.monotonic() < end:
            time.sleep(0.05)

    def node(self, name, timeout=10):
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            out = sp.run(["pw-dump"], env=self.env, capture_output=True, text=True).stdout
            for item in json.loads(out or "[]"):
                if item.get("info", {}).get("props", {}).get("node.name") == name:
                    return item["id"]
            time.sleep(0.2)
        return None

    def connect(self):
        s = socket.socket(socket.AF_UNIX)
        s.connect(self.socket)
        return s

    def capture(self, node, fd=None, **kwargs):
        own = None
        if fd is None:
            own = self.connect()
            fd = own.fileno()
        c = Capture("pipewire", f"fd={fd}:node={node}", pass_fds=(fd,), **kwargs)
        if own:
            own.close()
        return c

    def close(self):
        for child in reversed(self.children):
            if child.poll() is None:
                os.killpg(child.pid, signal.SIGTERM)
        for child in reversed(self.children):
            try:
                child.wait(5)
            except sp.TimeoutExpired:
                os.killpg(child.pid, signal.SIGKILL)
        self.log.close()


def group_pipewire(work):
    needed = ("pipewire", "wireplumber", "dbus-daemon", "pw-dump")
    if any(not shutil.which(n) for n in needed):
        return skip("pipewire", "daemons missing")
    session = Session(work)
    try:
        if shutil.which("gst-launch-1.0"):
            producer = session.start(["gst-launch-1.0", "-q", "videotestsrc", "is-live=true", "pattern=red", "!",
                                      "video/x-raw,format=BGRx,width=640,height=360,framerate=30/1", "!",
                                      "pipewiresink", "mode=provide",
                                      "stream-properties=p,media.class=Video/Source,node.name=gstsource"])
            node = session.node("gstsource")
            c = session.capture(node)
            got = c.wait_packets(60)
            check("pipewire gstreamer source", got, "" if got else "\n".join(c.lines))
            if got:
                red = pixel(c.codec, c.packets, 640, 360, 320, 180)
                times = [t for t, _ in c.packets[20:]]
                fps = (len(times) - 1) / (times[-1] - times[0])
                check("pipewire color and rate", close_to(red, (255, 0, 0)) and 28 <= fps <= 36,
                      f"{red} {fps:.1f} fps")
                check("pipewire status line", c.has("linux_capture source=pipewire encoder=libx264 transfer=cpu"))
            os.killpg(producer.pid, signal.SIGKILL)
            code = c.finish(close=False)
            check("pipewire source gone", code == 3 and c.has("capture_access=lost")
                  and c.has("CAPTURE_ERROR=portal-closed"), f"code={code} {c.lines[-3:]}")

        binary = str(work / "producer")
        (work / "producer.c").write_text(PRODUCER)
        flags = sp.run(["pkg-config", "--cflags", "--libs", "libpipewire-0.3"], capture_output=True, text=True,
                       check=True).stdout.split()
        sp.run(["cc", "-O2", str(work / "producer.c"), "-o", binary, *flags], check=True)
        producer = session.start([binary], stdout=sp.PIPE)
        node = int(producer.stdout.readline())
        c = session.capture(node, env={"STREAM_CURSOR_SYNC": "1"})
        got = c.wait_packets(20)
        check("pipewire pointer producer", got, "" if got else "\n".join(c.lines))
        time.sleep(5.5)
        if got:
            kinds = [m[0] for _, m in c.cursor]
            check("pipewire pointer metadata", kinds[:2] == [1, 4], str(kinds[:6]))
            shapes = [m for _, m in c.cursor if m[0] == 4]
            if shapes:
                _, w, h, hx, hy, sw, sh = struct.unpack("<QHHHHHH", shapes[0][1:21])
                # Premultiplied half red arrives as straight red.
                check("pipewire pointer shape", (w, h, hx, hy, sw, sh) == (24, 24, 2, 3, 640, 360)
                      and tuple(shapes[0][21:25]) == (255, 0, 0, 128), f"{(w, h, hx, hy, sw, sh)} {tuple(shapes[0][21:25])}")
            check("pipewire pointer on another screen", kinds.count(2) == 1 and kinds[-1] in (3, 4), str(kinds))
            tail = [i for i, (_, p) in enumerate(c.packets) if is_key(c.codec, p)][-1]
            info = stream_info(c.codec, c.packets[tail:])
            green = pixel(c.codec, c.packets[tail:], info["width"], info["height"], 400, 300)
            check("pipewire format change in flight", (info["width"], info["height"]) == (800, 450)
                  and close_to(green, (0, 255, 0)), f"{info['width']}x{info['height']} {green}")
            c.send(b"C1")
            time.sleep(0.5)
            frame = decode(c.codec, c.packets[tail:], 800, 450, "rgb24")[-1]
            row = frame[85 * 800 * 3:86 * 800 * 3]
            blended = any(row[x * 3] > 90 and row[x * 3 + 1] < 170 for x in range(90, 175))
            check("pipewire C1 draws the pointer", blended)
        check("pipewire ends on EOF", c.finish() == 0)
    finally:
        session.close()


def portal_call(connection, GLib, Gio, method, signature, arguments, token, fds=False):
    sender = connection.get_unique_name()[1:].replace(".", "_")
    path = f"/org/freedesktop/portal/desktop/request/{sender}/{token}"
    loop, answer = GLib.MainLoop(), []

    def on_response(*args):
        answer.append(args[5].unpack())
        loop.quit()

    subscription = connection.signal_subscribe("org.freedesktop.portal.Desktop", "org.freedesktop.portal.Request",
                                               "Response", path, None, Gio.DBusSignalFlags.NONE, on_response)
    connection.call_sync("org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop",
                         "org.freedesktop.portal.ScreenCast", method, GLib.Variant(signature, arguments), None,
                         Gio.DBusCallFlags.NONE, 10000, None)
    GLib.timeout_add_seconds(15, loop.quit)
    loop.run()
    connection.signal_unsubscribe(subscription)
    if not answer or answer[0][0] != 0:
        raise RuntimeError(f"portal {method} failed: {answer}")
    return answer[0][1]


def group_portal(work):
    """sway without a screen and the wlroots ScreenCast portal: the path a real desktop takes."""
    wlr = Path("/usr/libexec/xdg-desktop-portal-wlr")
    if not shutil.which("sway") or not wlr.exists():
        return skip("portal", "sway or xdg-desktop-portal-wlr missing")
    try:
        from gi.repository import Gio, GLib
    except ImportError:
        return skip("portal", "python3-gi missing")
    base = work / "portal"
    base.mkdir()
    (base / "config" / "xdg-desktop-portal").mkdir(parents=True)
    (base / "config" / "xdg-desktop-portal-wlr").mkdir(parents=True)
    (base / "config" / "xdg-desktop-portal" / "sway-portals.conf").write_text(
        "[preferred]\ndefault=none\norg.freedesktop.impl.portal.ScreenCast=wlr\n")
    (base / "config" / "xdg-desktop-portal-wlr" / "config").write_text("[screencast]\nchooser_type=none\n")
    (base / "sway.conf").write_text("output * resolution 960x540\noutput * bg #3050c0 solid_color\n")
    session = Session(base, {"XDG_CURRENT_DESKTOP": "sway", "WLR_BACKENDS": "headless", "WLR_RENDERER": "pixman",
                             "WLR_LIBINPUT_NO_DEVICES": "1"})
    try:
        runtime = Path(session.env["XDG_RUNTIME_DIR"])
        sway = session.start(["sway", "-c", str(base / "sway.conf")])
        end = time.monotonic() + 10
        sockets = []
        while time.monotonic() < end and not sockets and sway.poll() is None:
            sockets = [p for p in runtime.glob("wayland-*") if not p.name.endswith(".lock")]
            time.sleep(0.1)
        if not sockets:
            return skip("portal", "sway did not start")
        session.env["WAYLAND_DISPLAY"] = sockets[0].name
        sp.run(["dbus-update-activation-environment", "WAYLAND_DISPLAY", "XDG_CURRENT_DESKTOP"], env=session.env,
               capture_output=True)
        session.start([str(wlr), "-c", str(base / "config" / "xdg-desktop-portal-wlr" / "config")])
        time.sleep(1)
        session.start(["/usr/libexec/xdg-desktop-portal"])
        time.sleep(2)
        connection = Gio.DBusConnection.new_for_address_sync(
            session.env["DBUS_SESSION_BUS_ADDRESS"],
            Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION, None, None)
        text = lambda v: GLib.Variant("s", v)
        created = portal_call(connection, GLib, Gio, "CreateSession", "(a{sv})",
                              ({"handle_token": text("t1"), "session_handle_token": text("s1")},), "t1")
        handle = created["session_handle"]
        portal_call(connection, GLib, Gio, "SelectSources", "(oa{sv})",
                    (handle, {"handle_token": text("t2"), "types": GLib.Variant("u", 1)}), "t2")
        started = portal_call(connection, GLib, Gio, "Start", "(osa{sv})",
                              (handle, "", {"handle_token": text("t3")}), "t3")
        node = started["streams"][0][0]
        reply, descriptors = connection.call_with_unix_fd_list_sync(
            "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", "org.freedesktop.portal.ScreenCast",
            "OpenPipeWireRemote", GLib.Variant("(oa{sv})", (handle, {})), None, Gio.DBusCallFlags.NONE, 10000, None,
            None)
        fd = descriptors.get(reply.unpack()[0])
        c = session.capture(node, fd=fd)
        os.close(fd)
        got = c.wait_packets(5, 10)
        check("portal wlroots screencast", got, "" if got else "\n".join(c.lines[-10:]))
        if got:
            time.sleep(1)
            info = stream_info(c.codec, c.packets)
            blue = pixel(c.codec, c.packets, info["width"], info["height"], 480, 270)
            check("portal picture", (info["width"], info["height"]) == (960, 540) and close_to(blue, (0x30, 0x50, 0xc0)),
                  f"{info['width']}x{info['height']} {blue}")
        sway.send_signal(signal.SIGTERM)
        code = c.finish(close=False)
        check("portal compositor gone", code == 3 and c.has("CAPTURE_ERROR=portal-closed"), f"code={code}")
    except Exception as error:  # the portal stack depends on the machine
        check("portal wlroots screencast", False, repr(error))
    finally:
        session.close()


def group_errors(probe):
    def run(name, arguments, code, text):
        c = Capture(*arguments)
        got = c.finish(close=False)
        check(name, got == code and c.has(text), f"code={got} {c.lines[-2:]}")

    run("remote display refused", ("x11", "example.invalid:0"), 2, "CAPTURE_ERROR=display-remote")
    run("display not there", ("x11", ":987"), 2, "CAPTURE_ERROR=display-unavailable")
    run("kms without a device", ("kms", "card=7:crtc=auto"), 4, "CAPTURE_ERROR=kms-unavailable")
    run("bad pipewire descriptor", ("pipewire", "fd=99:node=1"), 64, "CAPTURE_ERROR=selector")
    for encoder in ("h264_vaapi", "h264_v4l2m2m"):
        if encoder not in probe["encoders"]:
            run(f"{encoder} unavailable", ("test", "640x360", encoder), 5, "CAPTURE_ERROR=encoder-unavailable")
    usage = sp.run([str(BIN), "test", "640x360", "mpeg4", "60", "1000", "0"], capture_output=True)
    check("unknown encoder", usage.returncode == 64)


def resident_kb(pid):
    for line in Path(f"/proc/{pid}/status").read_text().splitlines():
        if line.startswith("VmRSS:"):
            return int(line.split()[1])
    return 0


def group_memory(probe, seconds):
    for encoder in ("libx264", "hevc_nvenc"):
        if encoder not in probe["encoders"]:
            continue
        c = Capture("test", "1280x720", encoder, env={"STREAM_CURSOR_SYNC": "1"})
        c.wait_packets(1)
        samples = []
        start = time.monotonic()
        step = 0
        while time.monotonic() - start < seconds:
            time.sleep(2)
            step += 1
            c.send(b"C1" if step % 2 else b"C0I")
            if step % 3 == 0:
                c.send(b"B006000\n" if step % 2 else b"B008000\n")
            samples.append(resident_kb(c.process.pid))
        count = len(c.packets)
        code = c.finish()
        third = max(1, len(samples) // 3)
        early, late = max(samples[third:2 * third] or samples), max(samples[-third:])
        check(f"memory {encoder} {seconds} s", code == 0 and late - early < 3000,
              f"rss {early} -> {late} kB, {count} packets, {count / seconds:.1f}/s")


def main():
    global BIN
    parser = argparse.ArgumentParser()
    parser.add_argument("--bin", type=Path)
    parser.add_argument("--only", default="basic,synthetic,x11,pipewire,portal,errors,memory")
    parser.add_argument("--soak", type=int, default=60)
    args = parser.parse_args()
    groups = set(args.only.split(","))
    with tempfile.TemporaryDirectory(prefix="stream-capture-") as temporary:
        work = Path(temporary)
        directory = args.bin
        if not directory:
            directory = work / "bin"
            sp.run(["sh", str(ROOT / "capture" / "build.sh"), str(directory)], check=True)
        BIN = (directory / "stream-capture").resolve()
        probe = group_basic()
        if "synthetic" in groups:
            group_synthetic(probe)
        if "x11" in groups:
            group_x11(work)
        if "pipewire" in groups:
            group_pipewire(work)
        if "portal" in groups:
            group_portal(work)
        if "errors" in groups:
            group_errors(probe)
        if "memory" in groups:
            group_memory(probe, args.soak)
    failed = [n for n, ok in RESULTS if not ok]
    print(f"\n{len(RESULTS) - len(failed)}/{len(RESULTS)} passed")
    for name in failed:
        print(f"  failed: {name}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
