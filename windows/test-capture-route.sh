#!/bin/bash
# Run the monitor selection and retry policy without touching physical displays.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p target
work=$(mktemp -d "$PWD/target/capture-route.XXXXXX")
trap 'rm -rf "$work"' EXIT
clang++ -std=c++17 -Wall -Wextra -Werror -fsanitize=address,undefined \
    windows/capture_route_test.cpp -o "$work/test"
"$work/test"
clang++ -std=c++17 -Wall -Wextra -Werror -fsanitize=address,undefined \
    windows/decode_retry_test.cpp -o "$work/decode"
"$work/decode"
clang++ -std=c++17 -Wall -Wextra -Werror -fsanitize=address,undefined \
    windows/capture_pace_test.cpp -o "$work/pace"
"$work/pace"
clang++ -std=c++17 -Wall -Wextra -Werror -fsanitize=address,undefined \
    windows/host_cursor_test.cpp -o "$work/cursor"
"$work/cursor"
clang++ -std=c++17 -Wall -Wextra -Werror -fsanitize=address,undefined \
    windows/pointer_hold_test.cpp -o "$work/hold"
clang++ -std=c++17 -Wall -Wextra -Werror -fsanitize=address,undefined \
    windows/host_traits_test.cpp -o "$work/traits"
"$work/traits"
"$work/hold"
if [[ -n "${STREAM_FFMPEG_HEADERS:-}" ]]; then
    x86_64-w64-mingw32-g++ -std=c++17 -O2 -c -I"$STREAM_FFMPEG_HEADERS" \
        windows/capture.cpp -o "$work/capture.o"
    file "$work/capture.o" | grep 'amd64 COFF'
fi
