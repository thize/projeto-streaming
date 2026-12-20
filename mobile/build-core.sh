#!/bin/bash
set -eu
cd "$(dirname "$0")/.."
case "$1" in
  android)
    export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$HOME/Library/Android/sdk/ndk/28.2.13676358}"
    export PATH="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/darwin-x86_64/bin:$PATH"
    export CC_aarch64_linux_android=aarch64-linux-android26-clang AR_aarch64_linux_android=llvm-ar
    export CMAKE_TOOLCHAIN_FILE_aarch64_linux_android="$ANDROID_NDK_HOME/build/cmake/android.toolchain.cmake"
    export ANDROID_ABI=arm64-v8a ANDROID_PLATFORM=android-26
    target=aarch64-linux-android ;;
  iphonesimulator) target=aarch64-apple-ios-sim ;;
  iphoneos) target=aarch64-apple-ios ;;
  *) exit 2 ;;
esac
unset SDKROOT
export IPHONEOS_DEPLOYMENT_TARGET=17.0
cargo build --locked -p stream-mobile --target "$target" --release
