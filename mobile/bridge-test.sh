#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export MACOSX_DEPLOYMENT_TARGET="$(sw_vers -productVersion | cut -d. -f1-2)"
export CARGO_TARGET_DIR="${STREAM_BRIDGE_TARGET:-$PWD/target/bridge}"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"
cargo build --locked -p stream-mobile
out="${CARGO_TARGET_DIR:-target}/debug"
clang -std=c11 -Wall -Wextra -Werror -fsanitize=address,undefined -fno-omit-frame-pointer \
  mobile/bridge-test.c "$out/libstream_mobile.a" -framework Security -framework CoreFoundation \
  -framework SystemConfiguration $(pkg-config --libs opus) -o "$out/stream-bridge-test"
"$out/stream-bridge-test"
