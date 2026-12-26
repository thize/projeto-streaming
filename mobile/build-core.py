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


# Android ABI -> Rust target and the prefix of the NDK compiler. Phones use arm64; many TVs still ship a
# 32-bit system; x86_64 is for the emulator.
ANDROID_TARGETS = {
    "arm64-v8a": ("aarch64-linux-android", "aarch64-linux-android"),
    "armeabi-v7a": ("armv7-linux-androideabi", "armv7a-linux-androideabi"),
    "x86_64": ("x86_64-linux-android", "x86_64-linux-android"),
}
ANDROID_API = 26
APPLE_TARGETS = {
    "iphonesimulator": ("aarch64-apple-ios-sim", "IPHONEOS_DEPLOYMENT_TARGET"),
    "iphoneos": ("aarch64-apple-ios", "IPHONEOS_DEPLOYMENT_TARGET"),
    "appletvsimulator": ("aarch64-apple-tvos-sim", "TVOS_DEPLOYMENT_TARGET"),
    "appletvos": ("aarch64-apple-tvos", "TVOS_DEPLOYMENT_TARGET"),
}


def android_env(env: dict[str, str], ndk: Path, bin_dir: Path, abi: str) -> tuple[dict[str, str], str]:
    target, compiler = ANDROID_TARGETS[abi]
    is_win = sys.platform == "win32"
    cc = f"{compiler}{ANDROID_API}-clang" + (".cmd" if is_win else "")
    ar = "llvm-ar.exe" if is_win else "llvm-ar"
    key = target.replace("-", "_")
    env = env.copy()
    env["ANDROID_NDK_HOME"] = str(ndk)
    env["PATH"] = f"{bin_dir}{os.pathsep}{env.get('PATH', '')}"
    env[f"CC_{key}"] = cc
    env[f"AR_{key}"] = ar
    # The engine crate also builds a shared library, which has to be linked for the device.
    env[f"CARGO_TARGET_{key.upper()}_LINKER"] = cc
    env[f"CMAKE_TOOLCHAIN_FILE_{key}"] = str(ndk / "build" / "cmake" / "android.toolchain.cmake")
    env["ANDROID_ABI"] = abi
    env["ANDROID_PLATFORM"] = f"android-{ANDROID_API}"
    return env, target


def cargo(env: dict[str, str], target: str) -> int:
    repo_root = Path(__file__).resolve().parent.parent
    return subprocess.run(
        ["cargo", "build", "--locked", "-p", "stream-mobile", "--target", target, "--release"],
        cwd=repo_root,
        env=env,
    ).returncode


def main() -> int:
    if len(sys.argv) < 2:
        return 2

    platform, abis = sys.argv[1], sys.argv[2:]
    env = os.environ.copy()
    env.pop("SDKROOT", None)

    if platform == "android":
        abis = abis or ["arm64-v8a"]
        unknown = [abi for abi in abis if abi not in ANDROID_TARGETS]
        if unknown:
            print(f"Unknown Android ABI: {', '.join(unknown)}", file=sys.stderr)
            return 2
        ndk = find_ndk()
        prebuilt_root = ndk / "toolchains" / "llvm" / "prebuilt"
        bin_dir = prebuilt_root / android_prebuilt_tag(prebuilt_root) / "bin"
        if not bin_dir.is_dir():
            print(f"Android NDK LLVM bin directory not found: {bin_dir}", file=sys.stderr)
            return 1
        for abi in abis:
            code = cargo(*android_env(env, ndk, bin_dir, abi))
            if code:
                return code
        return 0

    if platform not in APPLE_TARGETS or abis:
        return 2
    target, deployment = APPLE_TARGETS[platform]
    env[deployment] = "17.0"
    return cargo(env, target)


if __name__ == "__main__":
    raise SystemExit(main())
