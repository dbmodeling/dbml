#!/usr/bin/env bash
# ==============================================================================
# Gera os ativos web compartilhados: Wasm (dbml-wasm) -> packages/canvas-web ->
# crates/cli/web/ (embutido no binário da CLI via rust-embed).
#
# Usado por scripts/sync-build.sh, pelo job `web-bundle` do CI (que falha se o
# bundle versionado divergir do reconstruído) e pelo workflow de release (que
# reconstrói a partir da tag em vez de confiar no bundle commitado).
#
# Uso: ./scripts/build-web-assets.sh [--dev] [--opt]
#   --dev  Wasm em perfil debug (mais rápido, maior; NÃO use para o bundle versionado)
#   --opt  roda `wasm-opt -Oz` no .wasm quando o binário existir no PATH
#          (reduz o módulo; o resultado depende da versão do binaryen, por isso
#          o bundle versionado e verificado pelo CI é gerado sem esta flag)
#
# Reprodutibilidade: caminhos absolutos são remapeados para que o mesmo commit
# gere os mesmos bytes em qualquer máquina.
# ==============================================================================
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

PROFILE="release"
OPT=0
for arg in "$@"; do
  case "$arg" in
    --dev) PROFILE="dev" ;;
    --opt) OPT=1 ;;
    *) echo "Uso: $0 [--dev] [--opt]" >&2; exit 2 ;;
  esac
done

WASM_DIR="packages/canvas-web/src/wasm"
LOCKED_BINDGEN="$(awk '/^name = "wasm-bindgen"$/ {getline; gsub(/[version = "]/, ""); print; exit}' Cargo.lock)"

if ! command -v wasm-bindgen >/dev/null 2>&1; then
  echo "Erro: 'wasm-bindgen' não encontrado no PATH (instale wasm-bindgen-cli ${LOCKED_BINDGEN})." >&2
  exit 1
fi
CLI_BINDGEN="$(wasm-bindgen --version | awk '{print $2}')"
if [[ "$CLI_BINDGEN" != "$LOCKED_BINDGEN" ]]; then
  echo "Erro: wasm-bindgen CLI ${CLI_BINDGEN} difere da biblioteca travada no Cargo.lock (${LOCKED_BINDGEN})." >&2
  exit 1
fi

SYSROOT="$(rustc --print sysroot)"
RUSTC_HASH="$(rustc -vV | awk '/^commit-hash:/ {print $2}')"
REMAP="--remap-path-prefix=${ROOT_DIR}=. --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=${SYSROOT}/lib/rustlib/src/rust=/rustc/${RUSTC_HASH} --remap-path-prefix=${RUSTUP_HOME:-$HOME/.rustup}=/rustup"
export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }${REMAP}"

echo "==> Compilando dbml-wasm (${PROFILE})..."
if [[ "$PROFILE" == "release" ]]; then
  cargo build --locked -p dbml-wasm --target wasm32-unknown-unknown --release
  WASM_IN="target/wasm32-unknown-unknown/release/dbml_wasm.wasm"
else
  cargo build --locked -p dbml-wasm --target wasm32-unknown-unknown
  WASM_IN="target/wasm32-unknown-unknown/debug/dbml_wasm.wasm"
fi

echo "==> wasm-bindgen -> ${WASM_DIR}"
mkdir -p "$WASM_DIR"
wasm-bindgen --target web --out-dir "$WASM_DIR" "$WASM_IN"
rm -f "$WASM_DIR/.gitignore"

WASM_OUT="$WASM_DIR/dbml_wasm_bg.wasm"

# A seção custom `producers` grava as versões do wasm-bindgen/walrus, que mudam conforme o
# binário foi instalado (prebuilt do CI vs `cargo install` local) e quebram a reprodutibilidade.
python3 -I - "$WASM_OUT" <<'PY'
import sys

path = sys.argv[1]
data = open(path, "rb").read()


def leb(buf, i):
    v = s = 0
    while True:
        b = buf[i]
        i += 1
        v |= (b & 0x7F) << s
        if not b & 0x80:
            return v, i
        s += 7


out = bytearray(data[:8])
i = 8
while i < len(data):
    start = i
    sec_id = data[i]
    size, j = leb(data, i + 1)
    end = j + size
    if sec_id == 0:
        nlen, k = leb(data, j)
        if data[k:k + nlen] == b"producers":
            i = end
            continue
    out += data[start:end]
    i = end
open(path, "wb").write(out)
PY
# No Windows o .wasm nunca sai igual ao do Linux (o CI é a referência): o rustc grava os
# caminhos com `\` e o hash de metadados de cada crate depende do caminho local. Se o Rust
# que entra no Wasm não mudou desde o último .wasm commitado, reusa esse binário.
case "$(uname -s)" in
  MINGW* | MSYS* | CYGWIN*)
    WASM_INPUTS=(crates/dbml-wasm crates/core)
    COMMITTED_WASM="$(git ls-tree --name-only HEAD crates/cli/web/assets/ | grep -E '/dbml_wasm_bg-[^/]+\.wasm$' | head -n1 || true)"
    INPUTS_REV="$(git rev-list -1 HEAD -- "${WASM_INPUTS[@]}")"
    WASM_REV="$(git rev-list -1 HEAD -- "$COMMITTED_WASM")"
    if [[ -n "$COMMITTED_WASM" ]] && git diff --quiet HEAD -- "${WASM_INPUTS[@]}" \
      && git merge-base --is-ancestor "$INPUTS_REV" "$WASM_REV"; then
      echo "==> Windows: Rust do Wasm sem mudança; reusando ${COMMITTED_WASM} (gerado no Linux)"
      git show "HEAD:${COMMITTED_WASM}" > "$WASM_OUT"
    else
      echo "Aviso: Rust do Wasm mudou; o .wasm gerado no Windows não bate com o do CI (Linux)." >&2
      echo "       O job Web vai recusar crates/cli/web: gere o bundle no Linux/macOS ou no WSL." >&2
    fi
    ;;
esac
BEFORE="$(wc -c < "$WASM_OUT")"
if [[ "$OPT" == 1 ]]; then
  if command -v wasm-opt >/dev/null 2>&1; then
    echo "==> wasm-opt -Oz"
    wasm-opt -Oz \
      --enable-bulk-memory --enable-sign-ext --enable-nontrapping-float-to-int \
      --enable-mutable-globals --enable-reference-types --enable-multivalue \
      -o "$WASM_OUT.opt" "$WASM_OUT"
    mv "$WASM_OUT.opt" "$WASM_OUT"
  else
    echo "Aviso: --opt pedido mas 'wasm-opt' (binaryen) não está no PATH; mantendo o .wasm sem otimizar." >&2
  fi
fi
echo "    dbml_wasm_bg.wasm: ${BEFORE} -> $(wc -c < "$WASM_OUT") bytes"

echo "==> Garantindo dependências de packages/collab-protocol (yjs/lib0/@noble, importado pelo canvas-web e pela extensão)..."
(
  cd packages/collab-protocol
  if [[ ! -d node_modules ]]; then npm ci; fi
)

echo "==> Compilando packages/canvas-web (lib + app)..."
(
  cd packages/canvas-web
  if [[ ! -d node_modules ]]; then npm ci; fi
  npm run build
  npm run build:app
)

echo "==> Sincronizando crates/cli/web/ (limpa saídas antigas)..."
find crates/cli/web -mindepth 1 -delete
cp -r packages/canvas-web/dist-app/* crates/cli/web/
echo "✓ Ativos web gerados."
