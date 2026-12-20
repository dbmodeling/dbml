#!/usr/bin/env bash
# ==============================================================================
# Confere o layout do .vsix por plataforma (ADR 0015): o `dbml` deve ir em
# extension/bin/<alvo>/ e o pacote deve declarar o alvo no manifesto. Usa um arquivo
# qualquer no lugar do `dbml` (só o layout importa) e exige `vscode-extension/dist/`.
#
# Uso: ./scripts/check-vsix-layout.sh
# ==============================================================================
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
printf 'stub' > "$WORK/dbml"

check() { # <alvo> <executável esperado>
  local target="$1" exe="$2" out="$WORK/$1.vsix"
  ./scripts/package-vsix.sh "$target" "$WORK/dbml" "$out" > /dev/null
  local listing
  listing="$(unzip -Z1 "$out")"
  grep -Fxq "extension/bin/$target/$exe" <<< "$listing" \
    || { echo "::error::$target: faltou extension/bin/$target/$exe no pacote." >&2; exit 1; }
  # Nenhum binário de outra plataforma vaza para o pacote.
  [[ "$(grep -c '^extension/bin/' <<< "$listing")" -eq 1 ]] \
    || { echo "::error::$target: o pacote tem mais de um arquivo em bin/." >&2; exit 1; }
  unzip -p "$out" extension.vsixmanifest | grep -Fq "TargetPlatform=\"$target\"" \
    || { echo "::error::$target: o manifesto não declara TargetPlatform." >&2; exit 1; }
  echo "ok: $target -> bin/$target/$exe"
}

check linux-x64 dbml
check win32-x64 dbml.exe
check darwin-arm64 dbml
