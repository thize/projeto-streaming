"""Serialize UI fixtures before installing an APK or stopping the test app."""
import os
from pathlib import Path


def reserve():
    root = Path(__file__).resolve().parents[2] / "runs" / "mobile"
    root.mkdir(parents=True,exist_ok=True)
    handle = (root / "android-test.lock").open("a+b")
    try:
        if os.name == "nt":
            import msvcrt
            handle.seek(0)
            msvcrt.locking(handle.fileno(),msvcrt.LK_NBLCK,1)
        else:
            import fcntl
            fcntl.flock(handle,fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError:
        handle.close()
        raise SystemExit("Another Android test owns the emulator. Wait for it to finish.")
    return handle
