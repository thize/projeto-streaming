#!/usr/bin/env python3
import os
from pathlib import Path
import subprocess
import sys

NDK_VERSION = "28.2.13676358"


def find_ndk() -> Path:
    ndk_home = os.environ.get("ANDROID_NDK_HOME", "").strip()
    if ndk_home:
        return Path(ndk_home)
    android_home = os.environ.get("ANDROID_HOME", "").strip()
    if android_home:
        return Path(android_home) / "ndk" / NDK_VERSION
    if sys.platform == "win32":
        local_app_data = os.environ.get("LOCALAPPDATA", "").strip()
        base = Path(local_app_data) if local_app_data else Path.home() / "AppData" / "Local"
        return base / "Android" / "Sdk" / "ndk" / NDK_VERSION
    if sys.platform == "darwin":
        return Path.home() / "Library" / "Android" / "sdk" / "ndk" / NDK_VERSION
    return Path.home() / "Android" / "Sdk" / "ndk" / NDK_VERSION


def android_prebuilt_tag(prebuilt_root: Path) -> str:
    if sys.platform == "win32":
        return "windows-x86_64"
    if sys.platform == "darwin":
        if (prebuilt_root / "darwin-x86_64").is_dir():
            return "darwin-x86_64"
        if (prebuilt_root / "darwin-arm64").is_dir():
            return "darwin-arm64"
        return "darwin-x86_64"
    return "linux-x86_64"


def main() -> int:
    if len(sys.argv) != 2:
        return 2

    platform = sys.argv[1]
    env = os.environ.copy()

    if platform == "android":
        ndk = find_ndk()
        prebuilt_root = ndk / "toolchains" / "llvm" / "prebuilt"
        tag = android_prebuilt_tag(prebuilt_root)
        bin_dir = prebuilt_root / tag / "bin"
        if not bin_dir.is_dir():
            print(f"Android NDK LLVM bin directory not found: {bin_dir}", file=sys.stderr)
            return 1

        is_win = sys.platform == "win32"
        cc = "aarch64-linux-android26-clang.cmd" if is_win else "aarch64-linux-android26-clang"
        ar = "llvm-ar.exe" if is_win else "llvm-ar"

        env["ANDROID_NDK_HOME"] = str(ndk)
        env["PATH"] = f"{bin_dir}{os.pathsep}{env.get('PATH', '')}"
        env["CC_aarch64_linux_android"] = cc
        env["AR_aarch64_linux_android"] = ar
        # The engine crate also builds a shared library, which has to be linked for the phone.
        env["CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER"] = cc
        env["CMAKE_TOOLCHAIN_FILE_aarch64_linux_android"] = str(
            ndk / "build" / "cmake" / "android.toolchain.cmake"
        )
        env["ANDROID_ABI"] = "arm64-v8a"
        env["ANDROID_PLATFORM"] = "android-26"
        target = "aarch64-linux-android"
    elif platform == "iphonesimulator":
        target = "aarch64-apple-ios-sim"
    elif platform == "iphoneos":
        target = "aarch64-apple-ios"
    else:
        return 2

    env.pop("SDKROOT", None)
    env["IPHONEOS_DEPLOYMENT_TARGET"] = "17.0"

    repo_root = Path(__file__).resolve().parent.parent
    result = subprocess.run(
        ["cargo", "build", "--locked", "-p", "stream-mobile", "--target", target, "--release"],
        cwd=repo_root,
        env=env,
    )
    return result.returncode


if __name__ == "__main__":
    raise SystemExit(main())
