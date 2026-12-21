#!/usr/bin/env bash
# Testes de scripts/render-homebrew-tap.sh (cask do tap, #313). Sem rede.
# Uso: ./scripts/tests/homebrew_tap_test.sh
set -uo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

FAILS=0
ok() { echo "ok   - $1"; }
fail() { echo "FAIL - $1"; FAILS=$((FAILS + 1)); }
contains() { grep -qF -- "$2" <<< "$1"; }

RENDER="$ROOT/scripts/render-homebrew-tap.sh"
VERSION="1.2.3"

# Hash falso e único por arquivo: 64 hex derivados do índice.
hash_for() { printf '%064x' "$1"; }
sums() {
  {
    echo "$(hash_for 100)  db-modeling-macos-arm64.dmg"
    echo "$(hash_for 101)  db-modeling-windows-setup.exe"
  } > "$1"
}

sums "$TMP/SHA256SUMS.txt"
TAP="$TMP/tap"
mkdir -p "$TAP"
if "$RENDER" "$VERSION" "$TMP/SHA256SUMS.txt" "$TAP" > "$TMP/out.log" 2>&1; then
  ok "gera o cask"
else
  fail "script falhou: $(cat "$TMP/out.log")"
fi

CASK="$(cat "$TAP/Casks/db-modeling.rb" 2>/dev/null)"

contains "$CASK" "version \"$VERSION\"" && ok "cask: versão" || fail "cask: versão"
contains "$CASK" "sha256 \"$(hash_for 100)\"" && ok "cask: sha256 do dmg" || fail "cask: sha256 do dmg"
contains "$CASK" "depends_on arch: :arm64" && ok "cask: só arm64" || fail "cask: só arm64"
contains "$CASK" "auto_updates true" && ok "cask: auto_updates (o app se atualiza sozinho)" || fail "cask: auto_updates (o app se atualiza sozinho)"
contains "$CASK" 'o `brew upgrade` não reinstala' && ok "cask: crases do comentário não viram comando" || fail "cask: crases do comentário não viram comando"
contains "$CASK" "xattr -dr com.apple.quarantine" && ok "cask: caveats de quarentena" || fail "cask: caveats de quarentena"

# Idempotência: rodar de novo dá saída idêntica.
cp -r "$TAP" "$TMP/tap1"
"$RENDER" "$VERSION" "$TMP/SHA256SUMS.txt" "$TAP" > /dev/null 2>&1
diff -r "$TMP/tap1" "$TAP" > /dev/null && ok "idempotente" || fail "idempotente"

# Aceita a tag com `v`.
mkdir -p "$TMP/tapv"
"$RENDER" "v$VERSION" "$TMP/SHA256SUMS.txt" "$TMP/tapv" > /dev/null 2>&1
diff -r "$TMP/tapv" "$TAP" > /dev/null && ok "aceita prefixo v" || fail "aceita prefixo v"

# Sem o hash do dmg: falha com mensagem clara e não escreve nada.
grep -v "macos-arm64.dmg" "$TMP/SHA256SUMS.txt" > "$TMP/semdmg.txt"
mkdir -p "$TMP/tap2"
if out="$("$RENDER" "$VERSION" "$TMP/semdmg.txt" "$TMP/tap2" 2>&1)"; then
  fail "dmg ausente deveria falhar"
else
  contains "$out" "db-modeling-macos-arm64.dmg" && ok "dmg ausente: mensagem cita o arquivo" || fail "dmg ausente: mensagem sem o arquivo ($out)"
  [ -z "$(ls -A "$TMP/tap2")" ] && ok "dmg ausente: nada escrito" || fail "dmg ausente: escreveu arquivos"
fi

# Versão inválida.
"$RENDER" "abc" "$TMP/SHA256SUMS.txt" "$TMP/tap2" > /dev/null 2>&1 && fail "versão inválida deveria falhar" || ok "versão inválida falha"

[ "$FAILS" -eq 0 ] && { echo "todos passaram"; exit 0; }
echo "$FAILS falha(s)"
exit 1
