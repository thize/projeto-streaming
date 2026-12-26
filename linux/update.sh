#!/bin/sh
# Swaps the AppImage for a signed newer one, or brings an earlier copy back. The version already
# installed checks the new one, so an altered package never runs.
#   update.sh STREAM CURRENT.AppImage update beta|stable FOLDER KEY.pub
#   update.sh STREAM CURRENT.AppImage restore ID
set -eu
umask 077
stream="$1"; current="$2"; action="$3"
shift 3
state="${XDG_DATA_HOME:-$HOME/.local/share}/stream/appimage"
fail() { echo "$1" >&2; exit 1; }
plain() { [ -f "$1" ] && [ ! -L "$1" ] || fail "Arquivo regular esperado: $1"; }
digest() { sha256sum "$1" | cut -d' ' -f1; }
# Magic, type 2 of AppImage and the processor, all at fixed places of the ELF header.
header() { od -An -tx1 -j0 -N20 "$1" | tr -d ' \n'; }
appimage() {
  case "$(header "$1")" in 7f454c46????????414902*) ;; *) return 1 ;; esac
  [ "$(header "$1" | cut -c37-40)" = "$(header "$current" | cut -c37-40)" ]
}
plain "$current"
[ -w "$(dirname "$current")" ] || fail "Sem permissão para trocar o arquivo em $(dirname "$current")."
mkdir -p "$state/rollback"
number() { n="$(cat "$1" 2>/dev/null || echo 0)"; case "$n" in ''|*[!0-9]*) echo 0 ;; *) echo "$n" ;; esac; }
build="$(number "$state/build")"

staged="$(dirname "$current")/.stream-new-$$"
checked=""
trap 'rm -f "$staged"; [ -z "$checked" ] || rm -rf "$checked"' EXIT
case "$action" in
  update)
    [ "$#" = 3 ] || fail "Uso: --update beta|stable PASTA CHAVE.pub"
    name="Stream-$(uname -m).AppImage"
    # Others may write to the folder, so a private copy is what gets checked and installed.
    checked="$(mktemp -d "$state/new.XXXXXX")"
    for part in Stream.json Stream.sig "$name"; do
      plain "$2/$part"
      cp "$2/$part" "$checked/$part"
    done
    next="$("$stream" update-verify "$checked" "$1" "$3" "$build" "$name" | tail -n1)"
    case "$next" in ''|*[!0-9]*) fail "Atualização recusada." ;; esac
    cp "$checked/$name" "$staged" ;;
  restore)
    [ "$#" = 1 ] || fail "Uso: --restore ID. Cópias: $(ls "$state/rollback" | tr '\n' ' ')"
    case "$1" in ''|*[!0-9-]*) fail "ID inválido." ;; esac
    copy="$state/rollback/$1"
    plain "$copy/Stream.AppImage"
    cp "$copy/Stream.AppImage" "$staged"
    [ "$(digest "$staged")" = "$(cat "$copy/Stream.sha256")" ] || fail "A cópia de recuperação está danificada."
    next="$(number "$copy/build")" ;;
  *) fail "Ação desconhecida." ;;
esac
appimage "$staged" || fail "O arquivo não é um AppImage para este computador."
chmod 755 "$staged"
APPIMAGE_EXTRACT_AND_RUN=1 STREAM_NATIVE=0 "$staged" permissions >/dev/null 2>&1 ||
  fail "A versão nova não abriu neste sistema. Nada foi trocado."

if [ "$action" = update ]; then
  id="$(date +%Y%m%d-%H%M%S)"
  # The name counts seconds, and the previous copy may be from this one.
  while [ -e "$state/rollback/$id" ]; do sleep 1; id="$(date +%Y%m%d-%H%M%S)"; done
  mkdir "$state/rollback/$id"
  cp "$current" "$state/rollback/$id/Stream.AppImage"
  digest "$state/rollback/$id/Stream.AppImage" >"$state/rollback/$id/Stream.sha256"
  echo "$build" >"$state/rollback/$id/build"
  echo "Cópia anterior guardada: $id"
fi
sync "$staged" 2>/dev/null || true
mv -f "$staged" "$current"
echo "$next" >"$state/build"
# Each copy takes tens of megabytes; the three newest are enough to go back.
ls "$state/rollback" | sort -r | tail -n +4 | while read -r old; do rm -rf "${state:?}/rollback/$old"; done
echo "Stream na versão $next. Abra de novo para usar."
