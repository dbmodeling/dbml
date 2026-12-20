#!/usr/bin/env bash
# ==============================================================================
# Empacota a extensão VS Code (.vsix) para UMA plataforma, com o `dbml` dentro de
# bin/<alvo>/ (ADR 0015: a extensão inicia `dbml acp-bridge` a partir dele).
#
# Uso: ./scripts/package-vsix.sh <alvo> <binario-dbml> <saida.vsix>
#   alvo          win32-x64 | win32-arm64 | linux-x64 | linux-arm64 | darwin-x64 | darwin-arm64
#                 (os mesmos de `vsce package --target`)
#   binario-dbml  o executável `dbml` (ou `dbml.exe`) já compilado para esse alvo
#   saida.vsix    caminho do pacote gerado
#
# Pré-requisito: `vscode-extension/dist/` construído (./scripts/sync-build.sh ou `npm run build`).
# O `bin/` é temporário: não fica no repositório (.gitignore) e sai ao fim, com sucesso ou erro.
# ==============================================================================
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# Manter igual a VSCE_VERSION em .github/workflows/release.yml.
VSCE_VERSION="${VSCE_VERSION:-4.1.1}"

if [[ $# -ne 3 ]]; then
  echo "Uso: $0 <alvo> <binario-dbml> <saida.vsix>" >&2
  exit 2
fi
TARGET="$1"
BINARY="$2"
OUT="$3"

case "$TARGET" in
  win32-x64 | win32-arm64 | linux-x64 | linux-arm64 | darwin-x64 | darwin-arm64) ;;
  *)
    echo "Erro: alvo '$TARGET' inválido (esperado win32|linux|darwin + x64|arm64)." >&2
    exit 2
    ;;
esac
[[ -f "$BINARY" ]] || { echo "Erro: binário '$BINARY' não existe." >&2; exit 1; }

EXE="dbml"
[[ "$TARGET" == win32-* ]] && EXE="dbml.exe"

mkdir -p "$(dirname "$OUT")"
OUT="$(cd "$(dirname "$OUT")" && pwd)/$(basename "$OUT")"

BIN_DIR="$ROOT_DIR/vscode-extension/bin"
cleanup() { rm -rf "$BIN_DIR"; }
trap cleanup EXIT
rm -rf "$BIN_DIR"
mkdir -p "$BIN_DIR/$TARGET"
cp -f "$BINARY" "$BIN_DIR/$TARGET/$EXE"
chmod +x "$BIN_DIR/$TARGET/$EXE"

echo "==> Empacotando a extensão para $TARGET com $EXE..."
(
  cd "$ROOT_DIR/vscode-extension"
  npx -y "@vscode/vsce@${VSCE_VERSION}" package --no-dependencies --target "$TARGET" --out "$OUT"
)
echo "✅ $OUT"
