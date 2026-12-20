#!/usr/bin/env bash
# Testes de scripts/render-homebrew-tap.sh (cask + fórmula do tap, #313). Sem rede.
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
TARGETS=(aarch64-apple-darwin x86_64-apple-darwin aarch64-unknown-linux-musl x86_64-unknown-linux-musl)

# Hash falso e único por arquivo: 64 hex derivados do índice.
hash_for() { printf '%064x' "$1"; }
sums() {
  local i=1 name
  {
    echo "$(hash_for 100)  db-modeling-macos-arm64.dmg"
    echo "$(hash_for 101)  db-modeling-windows-setup.exe"
    for t in "${TARGETS[@]}"; do
      echo "$(hash_for $i)  dbml-${VERSION}-${t}.tar.gz"
      echo "$(hash_for 999)  dbml-${VERSION}-${t}.tar.gz.sha256"
      i=$((i + 1))
    done
  } > "$1"
}

sums "$TMP/SHA256SUMS.txt"
TAP="$TMP/tap"
mkdir -p "$TAP"
if "$RENDER" "$VERSION" "$TMP/SHA256SUMS.txt" "$TAP" > "$TMP/out.log" 2>&1; then
  ok "gera cask e fórmula"
else
  fail "script falhou: $(cat "$TMP/out.log")"
fi

CASK="$(cat "$TAP/Casks/db-modeling.rb" 2>/dev/null)"
FORMULA="$(cat "$TAP/Formula/dbml.rb" 2>/dev/null)"

contains "$CASK" "version \"$VERSION\"" && ok "cask: versão" || fail "cask: versão"
contains "$CASK" "sha256 \"$(hash_for 100)\"" && ok "cask: sha256 do dmg" || fail "cask: sha256 do dmg"
contains "$CASK" "depends_on arch: :arm64" && ok "cask: só arm64" || fail "cask: só arm64"
contains "$CASK" "auto_updates true" && ok "cask: auto_updates (o app se atualiza sozinho)" || fail "cask: auto_updates (o app se atualiza sozinho)"
contains "$CASK" "xattr -dr com.apple.quarantine" && ok "cask: caveats de quarentena" || fail "cask: caveats de quarentena"

contains "$FORMULA" "version \"$VERSION\"" && ok "fórmula: versão" || fail "fórmula: versão"
contains "$FORMULA" 'bin.install "dbml"' && ok "fórmula: bin.install" || fail "fórmula: bin.install"
contains "$FORMULA" "dbml --version" && ok "fórmula: test do" || fail "fórmula: test do"
contains "$FORMULA" 'license "Apache-2.0"' && ok "fórmula: licença" || fail "fórmula: licença"
i=1
for t in "${TARGETS[@]}"; do
  contains "$FORMULA" "dbml-#{version}-${t}.tar.gz" && ok "fórmula: url de $t" || fail "fórmula: url de $t"
  contains "$FORMULA" "sha256 \"$(hash_for $i)\"" && ok "fórmula: sha256 de $t" || fail "fórmula: sha256 de $t"
  i=$((i + 1))
done
contains "$FORMULA" "$(hash_for 999)" && fail "fórmula: usou o hash do .sha256" || ok "fórmula: ignora linhas .sha256"

# Idempotência: rodar de novo dá saída idêntica.
cp -r "$TAP" "$TMP/tap1"
"$RENDER" "$VERSION" "$TMP/SHA256SUMS.txt" "$TAP" > /dev/null 2>&1
diff -r "$TMP/tap1" "$TAP" > /dev/null && ok "idempotente" || fail "idempotente"

# Aceita a tag com `v`.
mkdir -p "$TMP/tapv"
"$RENDER" "v$VERSION" "$TMP/SHA256SUMS.txt" "$TMP/tapv" > /dev/null 2>&1
diff -r "$TMP/tapv" "$TAP" > /dev/null && ok "aceita prefixo v" || fail "aceita prefixo v"

# Falta um hash: falha com mensagem clara e não escreve nada.
grep -v "x86_64-unknown-linux-musl.tar.gz$" "$TMP/SHA256SUMS.txt" > "$TMP/falta.txt"
mkdir -p "$TMP/tap2"
if out="$("$RENDER" "$VERSION" "$TMP/falta.txt" "$TMP/tap2" 2>&1)"; then
  fail "hash ausente deveria falhar"
else
  contains "$out" "dbml-${VERSION}-x86_64-unknown-linux-musl.tar.gz" && ok "hash ausente: mensagem cita o arquivo" || fail "hash ausente: mensagem sem o arquivo ($out)"
  [ -z "$(ls -A "$TMP/tap2")" ] && ok "hash ausente: nada escrito" || fail "hash ausente: escreveu arquivos"
fi

# Sem o dmg também falha.
grep -v "macos-arm64.dmg" "$TMP/SHA256SUMS.txt" > "$TMP/semdmg.txt"
"$RENDER" "$VERSION" "$TMP/semdmg.txt" "$TMP/tap2" > /dev/null 2>&1 && fail "dmg ausente deveria falhar" || ok "dmg ausente falha"

# Versão inválida.
"$RENDER" "abc" "$TMP/SHA256SUMS.txt" "$TMP/tap2" > /dev/null 2>&1 && fail "versão inválida deveria falhar" || ok "versão inválida falha"

[ "$FAILS" -eq 0 ] && { echo "todos passaram"; exit 0; }
echo "$FAILS falha(s)"
exit 1
