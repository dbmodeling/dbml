#!/usr/bin/env bash
# ==============================================================================
# Confere que os binários Linux da release abrem nas distros suportadas (#247).
#
# O binário é linkado contra a glibc do runner que o compilou; se o runner sobe de versão, o mínimo
# exigido sobe junto e o app deixa de abrir no Ubuntu LTS (foi o que houve na v0.9.1, GLIBC_2.43).
#
# Uso:
#   check-glibc-compat.sh symbols <executável>...   falha se algum pedir símbolo GLIBC_ > LINUX_MIN_GLIBC
#   check-glibc-compat.sh containers <pasta>        abre os executáveis da pasta em cada imagem de
#                                                   LINUX_COMPAT_IMAGES (docker) e falha em
#                                                   "version `GLIBC_...' not found" ou se `dbml --version` falhar
#   check-glibc-compat.sh --self-test               testa as funções acima (sem docker)
#
# `ldd` basta para o app GPUI: nas imagens limpas faltam as libs gráficas (xkbcommon, vulkan...), mas
# o `ldd` aponta versão de símbolo ausente separadamente de biblioteca ausente. A CLI `dbml` tem
# poucas dependências, então também é executada de verdade.
# ==============================================================================
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# shellcheck source=lib/glibc-min.sh
source "${ROOT_DIR}/scripts/lib/glibc-min.sh"

readonly CLI_EXECUTABLE="dbml"
readonly CLI_VERSION_FLAG="--version"
readonly CLI_RUNTIME_APT_PKG="libdbus-1-3"
readonly CONTAINER_MOUNT="/opt/dbm"
readonly MISSING_VERSION_REGEX="version .[A-Za-z_]+[0-9.]+. not found"

# Maior GLIBC_x.y que o executável exige (vazio se não houver nenhum símbolo versionado).
max_glibc_required() {
  objdump -T "$1" 2>/dev/null \
    | grep -oE 'GLIBC_[0-9]+(\.[0-9]+)+' \
    | sed 's/^GLIBC_//' \
    | sort -V \
    | tail -n 1 || true
}

# 0 se `have` <= `limit` (comparação por versão).
version_le() {
  [ "$(printf '%s\n%s\n' "$1" "$2" | sort -V | tail -n 1)" = "$2" ]
}

check_symbols() {
  local bin max failed=0
  [ "$#" -gt 0 ] || { echo "::error::symbols: informe ao menos um executável." >&2; return 2; }
  if ! command -v objdump >/dev/null 2>&1; then
    echo "::error::objdump não encontrado no PATH (instale binutils)." >&2
    return 2
  fi
  for bin in "$@"; do
    [ -f "$bin" ] || { echo "::error::executável não encontrado: ${bin}" >&2; return 2; }
    max="$(max_glibc_required "$bin")"
    if [ -z "$max" ]; then
      echo "::warning::${bin}: nenhum símbolo GLIBC_ versionado encontrado (binário estático?)."
      continue
    fi
    if version_le "$max" "$LINUX_MIN_GLIBC"; then
      echo "ok: ${bin} exige glibc ${max} (mínima declarada: ${LINUX_MIN_GLIBC})"
    else
      echo "::error::${bin} exige glibc ${max}, acima da mínima ${LINUX_MIN_GLIBC}. Compile num runner com glibc <= ${LINUX_MIN_GLIBC} ou suba LINUX_MIN_GLIBC (scripts/lib/glibc-min.sh e scripts/install.sh) sabendo que distros antigas deixam de ser suportadas." >&2
      failed=1
    fi
  done
  return "$failed"
}

# Imprime as linhas de `ldd` que acusam versão de símbolo ausente; 0 se achou alguma.
missing_version_lines() {
  grep -E "$MISSING_VERSION_REGEX" <<< "$1"
}

# Roda uma imagem e devolve a saída de `ldd` de cada executável + a versão da CLI.
# Os valores entram como argumentos do `sh -c` (nunca interpolados no script do contêiner).
run_in_image() {
  local image="$1" dir="$2"
  docker run --rm -v "${dir}:${CONTAINER_MOUNT}:ro" "$image" sh -c '
    mount="$1"; cli="$2"; flag="$3"; runtime_pkg="$4"; status=0
    for f in "$mount"/*; do
      echo "== ldd $f"
      ldd "$f" 2>&1 || true
    done
    if [ -x "$mount/$cli" ]; then
      if command -v apt-get >/dev/null 2>&1 && [ -n "$runtime_pkg" ]; then
        DEBIAN_FRONTEND=noninteractive apt-get update -qq >/dev/null
        DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends "$runtime_pkg" >/dev/null
      fi
      echo "== $cli $flag"
      "$mount/$cli" "$flag" 2>&1 || status=$?
      echo "== exit $status"
    fi
  ' sh "$CONTAINER_MOUNT" "$CLI_EXECUTABLE" "$CLI_VERSION_FLAG" "$CLI_RUNTIME_APT_PKG" 2>&1
}

check_containers() {
  local dir="$1" image output failed=0 lines
  [ -d "$dir" ] || { echo "::error::pasta não encontrada: ${dir}" >&2; return 2; }
  dir="$(cd "$dir" && pwd)"
  for image in "${LINUX_COMPAT_IMAGES[@]}"; do
    echo "==> ${image}"
    if ! output="$(run_in_image "$image" "$dir")"; then
      echo "$output"
      echo "::error::${image}: falha ao executar o contêiner." >&2
      failed=1
      continue
    fi
    echo "$output"
    if lines="$(missing_version_lines "$output")"; then
      echo "::error::${image}: binário pede versão de símbolo que a imagem não tem:" >&2
      echo "$lines" >&2
      failed=1
    fi
    if grep -qE '^== exit [1-9]' <<< "$output"; then
      echo "::error::${image}: '${CLI_EXECUTABLE} ${CLI_VERSION_FLAG}' falhou." >&2
      failed=1
    fi
  done
  return "$failed"
}

# --- testes ---------------------------------------------------------------------------------
self_test() {
  local fails=0 tmp
  tmp="$(mktemp -d)"
  t_ok() { echo "ok   - $1"; }
  t_fail() { echo "FAIL - $1"; fails=$((fails + 1)); }

  version_le 2.35 2.35 && t_ok "2.35 <= 2.35" || t_fail "2.35 <= 2.35"
  version_le 2.9 2.35 && t_ok "2.9 <= 2.35 (numérico)" || t_fail "2.9 <= 2.35 (numérico)"
  version_le 2.43 2.35 && t_fail "2.43 > 2.35" || t_ok "2.43 > 2.35"

  local out='/opt/dbm/db-modeling: /lib/x86_64-linux-gnu/libm.so.6: version `GLIBC_2.43'"'"' not found (required by /opt/dbm/db-modeling)'
  missing_version_lines "$out" >/dev/null && t_ok "detecta 'version GLIBC_2.43 not found'" || t_fail "detecta 'version GLIBC_2.43 not found'"
  out='/opt/dbm/db-modeling: /lib/x86_64-linux-gnu/libstdc++.so.6: version `GLIBCXX_3.4.34'"'"' not found'
  missing_version_lines "$out" >/dev/null && t_ok "detecta versão ausente de libstdc++" || t_fail "detecta versão ausente de libstdc++"
  out=$'\tlibxkbcommon.so.0 => not found\n\tlibc.so.6 => /lib/x86_64-linux-gnu/libc.so.6'
  missing_version_lines "$out" >/dev/null && t_fail "biblioteca ausente não é versão ausente" || t_ok "biblioteca ausente não é versão ausente"

  # objdump de mentira: o maior GLIBC_ ganha, em ordem numérica.
  mkdir -p "$tmp/bin"
  printf '#!/bin/sh\nprintf "0 g DF .text 0 GLIBC_2.9 a\\n0 g DF .text 0 GLIBC_2.35 b\\n0 g DF .text 0 GLIBC_2.17 c\\n"\n' > "$tmp/bin/objdump"
  chmod +x "$tmp/bin/objdump"
  : > "$tmp/exe"
  [ "$(PATH="$tmp/bin:$PATH" max_glibc_required "$tmp/exe")" = "2.35" ] && t_ok "max_glibc_required pega a maior versão" || t_fail "max_glibc_required pega a maior versão"
  PATH="$tmp/bin:$PATH" check_symbols "$tmp/exe" >/dev/null && t_ok "symbols: 2.35 passa com mínima ${LINUX_MIN_GLIBC}" || t_fail "symbols: 2.35 passa com mínima ${LINUX_MIN_GLIBC}"
  printf '#!/bin/sh\nprintf "0 g DF .text 0 GLIBC_2.43 a\\n"\n' > "$tmp/bin/objdump"
  PATH="$tmp/bin:$PATH" check_symbols "$tmp/exe" >/dev/null 2>&1 && t_fail "symbols: 2.43 deve falhar" || t_ok "symbols: 2.43 falha"
  mkdir -p "$tmp/empty"
  PATH="$tmp/empty" check_symbols "$tmp/exe" >/dev/null 2>&1 && t_fail "symbols: sem objdump deve falhar" || t_ok "symbols: sem objdump falha"

  # docker de mentira: uma imagem limpa, uma com versão ausente.
  cat > "$tmp/bin/docker" <<'EOF'
#!/bin/sh
case "$*" in
  *ubuntu:22.04*) printf '== ldd /opt/dbm/db-modeling\n\tlibc.so.6 => ok\n== dbml --version\ndbml 1.0\n== exit 0\n' ;;
  *ubuntu:24.04*) printf '== ldd /opt/dbm/db-modeling\n\tlibc.so.6 => ok\n== exit 0\n' ;;
  *) printf '== ldd /opt/dbm/db-modeling\nx: version `GLIBC_2.43'"'"' not found (required by x)\n== exit 0\n' ;;
esac
EOF
  chmod +x "$tmp/bin/docker"
  mkdir -p "$tmp/dist"
  PATH="$tmp/bin:$PATH" check_containers "$tmp/dist" >/dev/null 2>&1 && t_fail "containers: debian:12 com versão ausente deve falhar" || t_ok "containers: versão ausente em uma imagem falha"
  cat > "$tmp/bin/docker" <<'EOF'
#!/bin/sh
printf '== ldd /opt/dbm/db-modeling\n\tlibc.so.6 => ok\n== dbml --version\ndbml 1.0\n== exit 0\n'
EOF
  PATH="$tmp/bin:$PATH" check_containers "$tmp/dist" >/dev/null 2>&1 && t_ok "containers: tudo limpo passa" || t_fail "containers: tudo limpo passa"
  cat > "$tmp/bin/docker" <<'EOF'
#!/bin/sh
printf '== dbml --version\nerror\n== exit 127\n'
EOF
  PATH="$tmp/bin:$PATH" check_containers "$tmp/dist" >/dev/null 2>&1 && t_fail "containers: dbml --version com erro deve falhar" || t_ok "containers: dbml --version com erro falha"

  rm -rf "$tmp"
  [ "$fails" -eq 0 ] || { echo "$fails teste(s) falharam."; return 1; }
  echo "Todos os testes passaram."
}

main() {
  case "${1:-}" in
    symbols) shift; check_symbols "$@" ;;
    containers) shift; check_containers "${1:?uso: containers <pasta>}" ;;
    --self-test) self_test ;;
    *) sed -n '2,18p' "${BASH_SOURCE[0]}" >&2; return 2 ;;
  esac
}

if [ "${BASH_SOURCE[0]}" = "$0" ]; then
  main "$@"
fi
