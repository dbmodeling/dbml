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
contains "$OUT" ".vsix" && fail "não oferece o .vsix para baixar" || ok "não oferece o .vsix para baixar"
contains "$OUT" "Open VSX" && fail "não cita o Open VSX" || ok "não cita o Open VSX"
contains "$OUT" "dbmodeling.dbmodeling-vscode" && ok "cita o Marketplace" || fail "cita o Marketplace"
contains "$OUT" "{{" && fail "nenhum placeholder sobra" || ok "nenhum placeholder sobra"
contains "$OUT" "Mac com processador Intel" && contains "$OUT" "Não existe build para Intel" && ok "diz que não há build para Mac Intel" || fail "diz que não há build para Mac Intel"
contains "$OUT" "pendente" && fail "texto do Mac Intel sem tom de pendente" || ok "texto do Mac Intel sem tom de pendente"
for legacy in db-modeling-macos-setup.pkg db-modeling-windows-x86_64.exe; do
    contains "$OUT" "$legacy" && fail "tabela não lista o alias legado ${legacy}" || ok "tabela não lista o alias legado ${legacy}"
done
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

# CLI avulsa (#310): a tabela cita o padrão do nome e os 5 alvos, e o release.yml compila exatamente esses alvos.
OUT="$("$RENDER" v1.2.3)"
contains "$OUT" 'dbml-1.2.3-<alvo>.tar.gz' && ok "tabela cita o nome da CLI avulsa com a versão" || fail "tabela cita o nome da CLI avulsa"
contains "$OUT" 'sha256sum -c' && ok "tabela explica como conferir a CLI avulsa" || fail "tabela explica como conferir a CLI avulsa"
for target in x86_64-unknown-linux-musl aarch64-unknown-linux-musl aarch64-apple-darwin x86_64-apple-darwin x86_64-pc-windows-msvc; do
    grep -qF "\`${target}\`" "$ROOT/.github/release-notes-template.md" && ok "template cita o alvo ${target}" || fail "template cita o alvo ${target}"
    grep -qE "target: ${target}," "$ROOT/.github/workflows/release.yml" && ok "release.yml compila a CLI avulsa para ${target}" || fail "release.yml compila a CLI avulsa para ${target}"
done
grep -q 'dbml.*Microsoft Store\|CLI avulsa' "$ROOT/.github/release-notes-template.md" && ok "linha da Microsoft Store aponta para a CLI avulsa" || fail "linha da Microsoft Store aponta para a CLI avulsa"

# Os aliases com versão no nome (o mesmo arquivo repetido na página) não voltam.
for pattern in 'db-modeling-v[$]{VERSION}' 'db-modeling-v[$]cleanVersion' 'aarch64[.]dmg'; do
    if grep -rqE "$pattern" "$ROOT/.github/workflows/release.yml" "$ROOT/scripts/build-deb.sh" \
        "$ROOT/scripts/build-fedora.sh" "$ROOT/scripts/build-macos.sh" "$ROOT/scripts/windows/build-msix.ps1" "$ROOT/scripts/install.sh"; then
        fail "alias duplicado removido: ${pattern}"
    else
        ok "alias duplicado removido: ${pattern}"
    fi
done

# Aliases legados (links antigos): ficam publicados e só eles podem repetir conteúdo.
WF="$ROOT/.github/workflows/release.yml"
grep -qE '^  LEGACY_ALIAS_ASSETS: "db-modeling-macos-setup.pkg db-modeling-windows-x86_64.exe"$' "$WF" && ok "release.yml tem a allowlist dos aliases legados" || fail "allowlist dos aliases legados"
grep -q 'cp db-modeling-macos-arm64.pkg db-modeling-macos-setup.pkg' "$WF" && ok "release.yml publica o alias macos-setup.pkg" || fail "alias macos-setup.pkg"
grep -q 'cp dist/db-modeling-windows-setup.exe dist/db-modeling-windows-x86_64.exe' "$WF" && ok "release.yml publica o alias windows-x86_64.exe" || fail "alias windows-x86_64.exe"

DUP="$ROOT/scripts/check-release-duplicates.sh"
LEGACY="db-modeling-macos-setup.pkg db-modeling-windows-x86_64.exe"
H1="$(printf 1 | sha256sum | cut -d' ' -f1)"; H2="$(printf 2 | sha256sum | cut -d' ' -f1)"; H3="$(printf 3 | sha256sum | cut -d' ' -f1)"
printf '%s  db-modeling-macos-arm64.pkg\n%s  db-modeling-macos-setup.pkg\n%s  db-modeling-windows-setup.exe\n%s  db-modeling-windows-x86_64.exe\n%s  outro.rpm\n%s  SHA256SUMS.txt\n' "$H1" "$H1" "$H2" "$H2" "$H3" "$H3" > "$TMP/sums-ok.txt"
LEGACY_ALIAS_ASSETS="$LEGACY" "$DUP" "$TMP/sums-ok.txt" >/dev/null 2>&1 && ok "aliases legados passam na checagem de duplicatas" || fail "aliases legados passam na checagem de duplicatas"
"$DUP" "$TMP/sums-ok.txt" >/dev/null 2>&1 && fail "sem allowlist, os aliases falham" || ok "sem allowlist, os aliases falham"
printf '%s  db-modeling-macos-arm64.pkg\n%s  db-modeling-macos-setup.pkg\n%s  db-modeling-v1.0.0-arm64.pkg\n' "$H1" "$H1" "$H1" > "$TMP/sums-bad.txt"
LEGACY_ALIAS_ASSETS="$LEGACY" "$DUP" "$TMP/sums-bad.txt" >/dev/null 2>&1 && fail "outra duplicata continua falhando" || ok "outra duplicata continua falhando"
printf '%s  a.deb\n%s  b.deb\n' "$H1" "$H1" > "$TMP/sums-bad2.txt"
LEGACY_ALIAS_ASSETS="$LEGACY" "$DUP" "$TMP/sums-bad2.txt" >/dev/null 2>&1 && fail "duplicata fora da allowlist falha" || ok "duplicata fora da allowlist falha"

echo
if [ "$FAILS" -ne 0 ]; then
    echo "$FAILS teste(s) falharam."
    exit 1
fi
echo "Todos os testes passaram."
