#!/usr/bin/env bash
# ==============================================================================
# Falha se a release publicar o mesmo arquivo com dois nomes (#249).
#
# Uso: check-release-duplicates.sh <SHA256SUMS.txt>
# Env: LEGACY_ALIAS_ASSETS  nomes (separados por espaço) que PODEM repetir o conteúdo de outro ativo.
#      São aliases mantidos só para não quebrar links antigos (ver release.yml).
#
# Para cada SHA-256 repetido, os nomes da allowlist são ignorados; se sobrar mais de um nome, falha.
# ==============================================================================
set -euo pipefail

readonly SUMS_SELF="SHA256SUMS.txt"
sums="${1:?uso: check-release-duplicates.sh <SHA256SUMS.txt>}"
legacy="${LEGACY_ALIAS_ASSETS:-}"

duplicated="$(awk -v legacy="$legacy" -v self="$SUMS_SELF" '
  BEGIN { n = split(legacy, l, " "); for (i = 1; i <= n; i++) allowed[l[i]] = 1 }
  { name = $2; sub(/^\*/, "", name) }
  name == self { next }
  !(name in allowed) { count[$1]++; names[$1] = names[$1] " " name }
  END { for (h in count) if (count[h] > 1) print h ":" names[h] }
' "$sums")"

if [ -n "$duplicated" ]; then
  echo "::error::Ativos repetidos com nomes diferentes (mesmo SHA-256); publique um nome só ou, se for alias de link antigo, ponha na allowlist:" >&2
  echo "$duplicated" >&2
  exit 1
fi
echo "ok: nenhum ativo repetido (aliases legados permitidos: ${legacy:-nenhum})"
