#!/bin/bash
# Install only a locally built, verified bundle. Preserve the previous bundle
# outside Launch Services search paths and verify the rollback archive.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ $# != 0 && ( $# != 2 || "${1:-}" != --restore ) && ( $# != 3 || "${1:-}" != --update ) ]]; then
  echo "Uso: $0 [--restore ID_DA_COPIA | --update beta|stable PASTA_ABSOLUTA]" >&2
  exit 2
fi
dest="$HOME/Applications/Stream.app"
src="$PWD/target/Stream.app"
mkdir -p "$HOME/Applications" dist/local/rollback target
[[ ! -L "$dest" && ( ! -e "$dest" || -d "$dest" ) ]] || exit 1
if pgrep -f "^$dest/Contents/MacOS/StreamClient$" >/dev/null; then
  echo "Encerre a cópia instalada antes de atualizar."; exit 1
fi
verify() {
  [[ "$(plutil -extract CFBundleIdentifier raw "$1/Contents/Info.plist")" == local.stream.desktop ]] || return 1
  codesign --verify --deep --strict "$1"
}
stage=""
scratch=""
committed=0
candidate=""
previous=""
# Both paths are inside ~/Applications. Never degrade a failed exchange to
# two moves: a crash between them would leave the destination missing.
publish() {
  swift - "$@" <<'SWIFT'
import Darwin
let args = CommandLine.arguments
guard args.count == 4, ["swap","new"].contains(args[1]) else { exit(2) }
let flags = UInt32(args[1] == "swap" ? RENAME_SWAP : RENAME_EXCL)
if renamex_np(args[2], args[3], flags) != 0 {
    perror("renamex_np")
    exit(1)
}
SWIFT
}
identity() { stat -f '%d:%i' "$1"; }
cleanup() {
  local status=$?
  trap - EXIT
  trap '' HUP INT TERM
  if [[ -n "$stage" && -d "$stage" ]]; then
    # A signal can arrive on either side of the syscall, before shell state
    # is updated. Determine which directory currently occupies the destination.
    if [[ -n "$candidate" && "$committed" == 0 ]]; then
      if [[ -d "$dest" && "$(identity "$dest")" == "$candidate" ]]; then
        if [[ -n "$previous" ]]; then
          if [[ "$(identity "$stage/Stream.app")" != "$previous" ]] ||
             ! publish swap "$stage/Stream.app" "$dest" || ! verify "$dest"; then
            echo "Falha ao restaurar. Confira $stage e a cópia em $backup." >&2
            exit 1
          fi
        else
          publish new "$dest" "$stage/failed.app" || exit 1
        fi
      elif [[ "$(identity "$stage/Stream.app")" != "$candidate" ]]; then
        echo "Destino alterado durante a instalação. Confira $stage." >&2
        exit 1
      fi
    fi
    rm -r "$stage"
  fi
  if [[ -n "$scratch" && -d "$scratch" ]]; then rm -r "$scratch"; fi
  exit "$status"
}
trap cleanup EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
if [[ $# == 3 ]]; then
  [[ "$2" == beta || "$2" == stable ]] || exit 2
  [[ "$3" == /* && -d "$3" ]] || exit 2
  key="$PWD/macos/update-keys/$2.pub"
  [[ -f "$key" && ! -L "$key" ]] || exit 1
  current=0
  if [[ -d "$dest" ]]; then
    verify "$dest"
    current="$(plutil -extract CFBundleVersion raw "$dest/Contents/Info.plist")"
  fi
  scratch="$(mktemp -d "$PWD/target/update.XXXXXX")"
  for file in Stream.json Stream.sig Stream-Mac.zip; do
    [[ -f "$3/$file" && ! -L "$3/$file" ]] || exit 1
    cp "$3/$file" "$scratch/$file"
  done
  build="$(swift macos/Update.swift verify "$scratch" "$2" "$key" "$current")"
  ditto -x -k "$scratch/Stream-Mac.zip" "$scratch/unpacked"
  src="$scratch/unpacked/Stream.app"
  [[ -d "$src" && ! -L "$src" ]] || exit 1
  [[ "$(plutil -extract CFBundleVersion raw "$src/Contents/Info.plist")" == "$build" ]] || exit 1
elif [[ $# == 2 ]]; then
  [[ "$2" =~ ^[0-9]{8}-[0-9]{6}\.[A-Za-z0-9]{6}$ ]] || exit 2
  archive="$PWD/dist/local/rollback/$2"
  [[ -d "$archive" && ! -L "$archive" && -f "$archive/Stream.zip" && ! -L "$archive/Stream.zip" ]] || exit 1
  expected="$(cat "$archive/Stream.sha256")"
  [[ "$expected" =~ ^[a-f0-9]{64}$ ]] || exit 1
  scratch="$(mktemp -d "$PWD/target/restore.XXXXXX")"
  cp "$archive/Stream.zip" "$scratch/Stream.zip"
  [[ "$(shasum -a 256 "$scratch/Stream.zip" | cut -d' ' -f1)" == "$expected" ]] || exit 1
  ditto -x -k "$scratch/Stream.zip" "$scratch"
  src="$scratch/Stream.app"
  [[ -d "$src" && ! -L "$src" ]] || exit 1
fi
verify "$src"
stage="$(mktemp -d "$HOME/Applications/.stream-install.XXXXXX")"
ditto "$src" "$stage/Stream.app"
verify "$stage/Stream.app"
if [[ -d "$dest" ]]; then
  verify "$dest"
  backup="$(mktemp -d "$PWD/dist/local/rollback/$(date +%Y%m%d-%H%M%S).XXXXXX")"
  ditto -c -k --keepParent "$dest" "$backup/Stream.zip"
  ditto -x -k "$backup/Stream.zip" "$stage/check"
  verify "$stage/check/Stream.app"
  diff -qr "$dest" "$stage/check/Stream.app"
  shasum -a 256 "$backup/Stream.zip" | cut -d' ' -f1 > "$backup/Stream.sha256"
  echo "Cópia anterior em $backup/Stream.zip"
  previous="$(identity "$dest")"
fi
candidate="$(identity "$stage/Stream.app")"
if [[ -n "$previous" ]]; then
  publish swap "$stage/Stream.app" "$dest"
else
  publish new "$stage/Stream.app" "$dest"
fi
[[ "$(identity "$dest")" == "$candidate" ]]
verify "$dest"
committed=1
echo "Instalado em $dest"
