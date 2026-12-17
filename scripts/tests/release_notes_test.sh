#!/usr/bin/env bash
# Testes de scripts/render-release-notes.sh e dos nomes dos arquivos publicados (#249). Sem rede.
# Uso: ./scripts/tests/release_notes_test.sh
set -uo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

FAILS=0
ok() { echo "ok   - $1"; }
fail() { echo "FAIL - $1"; FAILS=$((FAILS + 1)); }
contains() { grep -qF -- "$2" <<< "$1"; }

cat > "$TMP/CHANGELOG.md" <<'MD'
# Changelog

## [Unreleased]

### Added
- coisa futura

## [1.2.3] — 2026-01-01

### Fixed
- conserto A & B

### Added
- item novo

## [1.2.2]

### Fixed
- antigo
MD
export CHANGELOG_FILE="$TMP/CHANGELOG.md"
RENDER="$ROOT/scripts/render-release-notes.sh"

OUT="$("$RENDER" v1.2.3)"
contains "$OUT" "## Qual arquivo baixar" && ok "tabela 'qual arquivo baixar' no topo" || fail "tabela no topo"
[ "$(printf '%s\n' "$OUT" | head -n 1)" = "## Qual arquivo baixar" ] && ok "a tabela é a primeira coisa das notas" || fail "a tabela é a primeira coisa das notas"
contains "$OUT" "conserto A & B" && ok "traz a seção da versão do CHANGELOG (com &)" || fail "traz a seção da versão do CHANGELOG"
contains "$OUT" "coisa futura" && fail "não mistura o [Unreleased]" || ok "não mistura o [Unreleased]"
contains "$OUT" "antigo" && fail "não mistura a versão anterior" || ok "não mistura a versão anterior"
contains "$OUT" "## O que mudou em v1.2.3" && ok "título 'o que mudou' com a tag" || fail "título 'o que mudou' com a tag"
contains "$OUT" "dbmodeling-vscode-1.2.3.vsix" && ok "nome do .vsix leva a versão" || fail "nome do .vsix leva a versão"
contains "$OUT" "dbmodeling.dbmodeling-vscode" && ok "cita o Marketplace" || fail "cita o Marketplace"
contains "$OUT" "{{" && fail "nenhum placeholder sobra" || ok "nenhum placeholder sobra"
contains "$OUT" "Mac com processador Intel" && contains "$OUT" "(sem build)" && ok "diz que não há build para Mac Intel" || fail "diz que não há build para Mac Intel"
MIN="$(sed -n 's/^readonly LINUX_MIN_GLIBC="\(.*\)"$/\1/p' "$ROOT/scripts/lib/glibc-min.sh")"
contains "$OUT" "glibc ${MIN} ou mais nova" && ok "cita a glibc mínima" || fail "cita a glibc mínima"

OUT="$("$RENDER" v9.9.9)"
contains "$OUT" "não tem entrada no CHANGELOG" && ok "sem seção no CHANGELOG: texto de fallback" || fail "fallback sem seção"

"$RENDER" "nao-e-tag" >/dev/null 2>&1 && fail "tag inválida aborta" || ok "tag inválida aborta"
"$RENDER" v1.2.3 "$TMP/saida.md" && [ -s "$TMP/saida.md" ] && ok "grava no arquivo de saída" || fail "grava no arquivo de saída"

# Todo arquivo citado na tabela é um nome que o release.yml realmente publica (um nome por arquivo).
unset CHANGELOG_FILE
for name in db-modeling-windows-setup.exe db-modeling-windows-x86_64.msix db-modeling-linux-amd64.deb \
    db-modeling-install.sh db-modeling-linux-x86_64.rpm db-modeling-linux-x86_64.tar.gz \
    db-modeling-macos-arm64.dmg db-modeling-macos-arm64.pkg; do
    grep -qF "\`${name}\`" "$ROOT/.github/release-notes-template.md" && ok "template cita ${name}" || fail "template cita ${name}"
done

# Os aliases com versão no nome (o mesmo arquivo repetido na página) não voltam.
for pattern in 'db-modeling-v[$]{VERSION}' 'db-modeling-v[$]cleanVersion' 'aarch64[.]dmg' 'macos-setup[.]pkg' 'windows-x86_64[.]exe' ; do
    if grep -rqE "$pattern" "$ROOT/.github/workflows/release.yml" "$ROOT/scripts/build-deb.sh" \
        "$ROOT/scripts/build-fedora.sh" "$ROOT/scripts/build-macos.sh" "$ROOT/scripts/windows/build-msix.ps1" "$ROOT/scripts/install.sh"; then
        fail "alias duplicado removido: ${pattern}"
    else
        ok "alias duplicado removido: ${pattern}"
    fi
done

echo
if [ "$FAILS" -ne 0 ]; then
    echo "$FAILS teste(s) falharam."
    exit 1
fi
echo "Todos os testes passaram."
