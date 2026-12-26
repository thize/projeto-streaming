#!/bin/bash
# Apple TV pointer and panel logic. Needs only swiftc, on macOS or Linux.
set -eu
cd "$(dirname "$0")"
out="$(mktemp -d)"
trap 'rm -rf "$out"' EXIT
swiftc -parse-as-library TV/RemotePointer.swift TVTests/RemotePointerTest.swift -o "$out/test"
"$out/test"
