#!/usr/bin/env python3
"""Checks that the KMS capture sends only the part of the buffer that the monitor shows.

Some X11 setups keep every monitor in one buffer. This draws a buffer with twice the size of the monitor, a
colour in each quarter, and shows its middle. Run it as root with no desktop on the card.

    sudo python3 linux/test-kms-part.py path/to/stream-capture [/dev/dri/card0]
"""
import ctypes as C
import importlib.util
import mmap
import os
import sys
from pathlib import Path

if len(sys.argv) not in (2, 3):
    sys.exit(__doc__)
binary, card = Path(sys.argv[1]).resolve(), sys.argv[2] if len(sys.argv) == 3 else "/dev/dri/card0"
sys.argv = [sys.argv[0], str(binary)]
spec = importlib.util.spec_from_file_location("capture_tests", Path(__file__).with_name("test-capture.py"))
tests = importlib.util.module_from_spec(spec)
spec.loader.exec_module(tests)
tests.BIN = binary

U32 = C.c_uint32


class Mode(C.Structure):
    _fields_ = [("clock", U32), ("h", C.c_uint16 * 5), ("v", C.c_uint16 * 5), ("rest", U32 * 3), ("name", C.c_char * 32)]


class Resources(C.Structure):
    _fields_ = [(n, t) for kind in ("fbs", "crtcs", "connectors", "encoders")
                for n, t in ((f"count_{kind}", C.c_int), (kind, C.POINTER(U32)))] + [("limits", U32 * 4)]


class Connector(C.Structure):
    _fields_ = [("id", U32), ("encoder", U32), ("type", U32 * 2), ("connection", C.c_int), ("size", U32 * 2),
                ("subpixel", C.c_int), ("count_modes", C.c_int), ("modes", C.POINTER(Mode))]


drm = C.CDLL("libdrm.so.2", use_errno=True)
drm.drmModeGetResources.restype = C.POINTER(Resources)
drm.drmModeGetConnector.restype = C.POINTER(Connector)


def ask(name, *args):
    if getattr(drm, name)(*args):
        raise OSError(C.get_errno(), f"{name}: {os.strerror(C.get_errno())}")


fd = os.open(card, os.O_RDWR | os.O_CLOEXEC)
resources = drm.drmModeGetResources(fd).contents
connectors = [drm.drmModeGetConnector(fd, resources.connectors[i]).contents for i in range(resources.count_connectors)]
connector = next(c for c in connectors if c.connection == 1 and c.count_modes)
mode = connector.modes[0]
width, height = mode.h[0], mode.v[0]

handle, pitch, size, offset, buffer = U32(), U32(), C.c_uint64(), C.c_uint64(), U32()
ask("drmModeCreateDumbBuffer", fd, width * 2, height * 2, 32, 0, C.byref(handle), C.byref(pitch), C.byref(size))
ask("drmModeMapDumbBuffer", fd, handle, C.byref(offset))
colours = [[(200, 30, 30), (30, 200, 30)], [(30, 30, 200), (200, 200, 200)]]
with mmap.mmap(fd, size.value, offset=offset.value) as memory:
    for y in range(height * 2):
        row = b"".join(bytes((b, g, r, 0)) * width for r, g, b in colours[y // height])
        memory[y * pitch.value:y * pitch.value + len(row)] = row
ask("drmModeAddFB", fd, width * 2, height * 2, 24, 32, pitch, handle, C.byref(buffer))
ask("drmModeSetCrtc", fd, resources.crtcs[0], buffer, width // 2, height // 2, C.byref(U32(connector.id)), 1,
    C.byref(mode))

c = tests.Capture("kms", "card=auto:crtc=auto", env={"STREAM_CURSOR_SYNC": "1"})
received = c.wait_packets(10)
c.finish()
tests.check("the part of the buffer is captured", received, " ".join(c.lines[-2:]))
if received:
    info = tests.stream_info(c.codec, c.packets)
    tests.check("the picture has the size of the monitor", (info["width"], info["height"]) == (width, height),
                f"{info['width']}x{info['height']} de {width}x{height}")
    frame = tests.decode(c.codec, c.packets, info["width"], info["height"], "rgb24")[-1]
    for row in (0, 1):
        for column in (0, 1):
            at = ((height // 4 + row * height // 2) * info["width"] + width // 4 + column * width // 2) * 3
            tests.check(f"quarter {row}{column} is in its place",
                        max(abs(a - b) for a, b in zip(frame[at:at + 3], colours[row][column])) < 20,
                        str(tuple(frame[at:at + 3])))
sys.exit(0 if all(ok for _, ok in tests.RESULTS) else 1)
