#!/bin/sh
# Exercises update.sh with throwaway keys and tiny stand-ins for the AppImage. Needs cc and the stream binary.
#   linux/test-update.sh target/release/stream
set -eu
stream="$(realpath "$1")"
here="$(cd "$(dirname "$0")" && pwd)"
root="$(mktemp -d)"
trap 'rm -rf "$root"' EXIT
export XDG_DATA_HOME="$root/data"
name="Stream-$(uname -m).AppImage"
failures=0
ok() { if [ "$1" = "$2" ]; then echo "ok: $3"; else echo "FALHA: $3 (esperado $2, veio $1)"; failures=$((failures+1)); fi; }

# An ELF with the AppImage type 2 magic that prints its version, or fails to open.
fake() { # version exit-code destination
  printf '#include <stdio.h>\n#include <string.h>\nint main(int n,char**a){if(n>1&&!strcmp(a[1],"permissions"))return %s;puts("%s");return 0;}\n' "$2" "$1" >"$root/fake.c"
  cc -o "$3" "$root/fake.c"
  printf 'AI\002' | dd of="$3" bs=1 seek=8 conv=notrunc 2>/dev/null
}
folder() { # name version exit-code build channel key
  mkdir "$root/$1"
  fake "$2" "$3" "$root/$1/$name"
  "$stream" update-sign "$root/$1" "$5" "$4" "$(($(date +%s) + 3600))" "$name" <"$root/$6.key" >/dev/null
}
run() { sh "$here/update.sh" "$stream" "$app" "$@" >"$root/out" 2>&1 && echo aceita || echo recusada; }
intact() { ok "$("$app")" "$1" "o programa instalado continua na versão $1"; }

"$stream" update-keygen "$root/good.key" "$root/good.pub" >/dev/null
"$stream" update-keygen "$root/other.key" "$root/other.pub" >/dev/null
mkdir "$root/apps dir"
app="$root/apps dir/Stream.AppImage"
fake 1 0 "$app"

folder v2 2 0 2 stable good
ok "$(run update stable "$root/v2" "$root/good.pub")" aceita "atualização assinada"
intact 2
ok "$(run update stable "$root/v2" "$root/good.pub")" recusada "a mesma versão de novo"

folder v3 3 0 3 stable good
ok "$(run update beta "$root/v3" "$root/good.pub")" recusada "canal trocado"
ok "$(run update stable "$root/v3" "$root/other.pub")" recusada "chave de outra pessoa"
printf x >>"$root/v3/$name"
ok "$(run update stable "$root/v3" "$root/good.pub")" recusada "pacote alterado"

folder v4 4 1 4 stable good
ok "$(run update stable "$root/v4" "$root/good.pub")" recusada "versão que não abre neste sistema"

folder v5 5 0 5 stable good
printf '\377\377' | dd of="$root/v5/$name" bs=1 seek=18 conv=notrunc 2>/dev/null
"$stream" update-sign "$root/v5" stable 5 "$(($(date +%s) + 3600))" "$name" <"$root/good.key" >/dev/null
ok "$(run update stable "$root/v5" "$root/good.pub")" recusada "pacote de outro processador"

intact 2

rollback="$XDG_DATA_HOME/stream/appimage/rollback"
id="$(ls "$rollback")"
ok "$(run restore ../x)" recusada "ID com caminho"
ok "$(run restore 20000101-000000)" recusada "cópia que não existe"
cp "$rollback/$id/Stream.AppImage" "$root/kept"
printf x >>"$rollback/$id/Stream.AppImage"
ok "$(run restore "$id")" recusada "cópia danificada"
intact 2
cp "$root/kept" "$rollback/$id/Stream.AppImage"
ok "$(run restore "$id")" aceita "volta para a versão anterior"
intact 1
ok "$(run update stable "$root/v2" "$root/good.pub")" aceita "atualiza de novo depois de voltar"
intact 2
ok "$(ls -A "$root/apps dir")" Stream.AppImage "nenhum arquivo temporário sobrou"

# Only the three newest copies stay.
for build in 11 12 13 14; do
  folder "v$build" "$build" 0 "$build" stable good
  sleep 1
  ok "$(run update stable "$root/v$build" "$root/good.pub")" aceita "atualização $build"
done
ok "$(ls "$rollback" | wc -l)" 3 "ficam as três cópias mais novas"
intact 14
[ "$failures" = 0 ] || { cat "$root/out"; exit 1; }
