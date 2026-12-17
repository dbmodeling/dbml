#!/usr/bin/env bash
# ==============================================================================
# Gera as notas do topo da release (#249): tabela "qual arquivo baixar" + "o que mudou".
#
# Uso: render-release-notes.sh <tag> [saída]   (saída padrão: stdout)
#   <tag>   vMAJOR.MINOR.PATCH[sufixo]
#
# A tabela vem de .github/release-notes-template.md; "o que mudou" é a seção `## [X.Y.Z]` do
# CHANGELOG.md. O workflow publica este texto antes da lista automática de PRs.
#
# Variáveis opcionais (testes): RELEASE_NOTES_TEMPLATE, CHANGELOG_FILE.
# ==============================================================================
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# shellcheck source=lib/glibc-min.sh
source "${ROOT_DIR}/scripts/lib/glibc-min.sh"

readonly TEMPLATE="${RELEASE_NOTES_TEMPLATE:-${ROOT_DIR}/.github/release-notes-template.md}"
readonly CHANGELOG="${CHANGELOG_FILE:-${ROOT_DIR}/CHANGELOG.md}"
readonly TAG_REGEX='^v[0-9]+\.[0-9]+\.[0-9]+([-+.][0-9A-Za-z.-]+)?$'
readonly NO_CHANGELOG_TEXT="Esta versão não tem entrada no CHANGELOG; veja a lista de mudanças abaixo."
readonly CHANGES_PLACEHOLDER="{{CHANGES}}"

# Corpo da seção `## [versão]` do CHANGELOG (sem o título, sem linhas em branco nas pontas).
changelog_section() {
  local version="$1"
  [ -f "$CHANGELOG" ] || return 0
  awk -v ver="$version" '
    /^## \[/ {
      if (inside) exit
      inside = (index($0, "## [" ver "]") == 1)
      next
    }
    inside { lines[++n] = $0 }
    END {
      first = 1
      while (first <= n && lines[first] ~ /^[[:space:]]*$/) first++
      while (n >= first && lines[n] ~ /^[[:space:]]*$/) n--
      for (i = first; i <= n; i++) print lines[i]
    }
  ' "$CHANGELOG"
}

render() {
  local tag="$1" version changes line
  printf '%s' "$tag" | grep -Eq "$TAG_REGEX" || { echo "Tag inválida: '${tag}'." >&2; return 1; }
  [ -f "$TEMPLATE" ] || { echo "Template não encontrado: ${TEMPLATE}" >&2; return 1; }
  version="${tag#v}"
  changes="$(changelog_section "$version")"
  [ -n "$changes" ] || changes="$NO_CHANGELOG_TEXT"

  while IFS= read -r line || [ -n "$line" ]; do
    if [ "$line" = "$CHANGES_PLACEHOLDER" ]; then
      printf '%s\n' "$changes"
      continue
    fi
    line="${line//\{\{TAG\}\}/$tag}"
    line="${line//\{\{VERSION\}\}/$version}"
    line="${line//\{\{MIN_GLIBC\}\}/$LINUX_MIN_GLIBC}"
    printf '%s\n' "$line"
  done < "$TEMPLATE"
}

main() {
  local tag="${1:?uso: render-release-notes.sh <tag> [saída]}" out="${2:-}"
  if [ -n "$out" ]; then
    render "$tag" > "$out"
  else
    render "$tag"
  fi
}

if [ "${BASH_SOURCE[0]}" = "$0" ]; then
  main "$@"
fi
