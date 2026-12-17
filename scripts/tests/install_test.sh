#!/usr/bin/env bash
# Testes da verificação de integridade de scripts/install.sh (sem rede nem sudo).
# Uso: ./scripts/tests/install_test.sh
set -uo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
FIXTURES="$(mktemp -d)"
trap 'rm -rf "$FIXTURES"' EXIT

DBML_INSTALL_LIB=1 source "$HERE/../install.sh"
set +e # as funções sob teste retornam != 0 de propósito

FAILS=0
ok() { echo "ok   - $1"; }
fail() { echo "FAIL - $1"; FAILS=$((FAILS + 1)); }
expect_ok() { local name="$1"; shift; if "$@" 2>/dev/null; then ok "$name"; else fail "$name"; fi; }
expect_err() { local name="$1"; shift; if "$@" 2>/dev/null; then fail "$name"; else ok "$name"; fi; }

# --- verify_sha256 -----------------------------------------------------------
printf 'pacote-bom' > "$FIXTURES/pkg.deb"
GOOD="$(sha256_of "$FIXTURES/pkg.deb")"
printf '%s  pkg.deb\n%s  outro.rpm\n' "$GOOD" "0000" > "$FIXTURES/sums.txt"
printf '%s *pkg.deb\n' "$GOOD" > "$FIXTURES/sums-binary.txt"
printf '%s  pkg.deb\n' "$(printf x | sha256sum | awk '{print $1}')" > "$FIXTURES/sums-bad.txt"
printf '%s  other.deb\n' "$GOOD" > "$FIXTURES/sums-missing.txt"

expect_ok  "hash correto passa"                       verify_sha256 "$FIXTURES/pkg.deb" pkg.deb "$FIXTURES/sums.txt"
expect_ok  "formato binário (*nome) passa"            verify_sha256 "$FIXTURES/pkg.deb" pkg.deb "$FIXTURES/sums-binary.txt"
expect_err "hash divergente aborta"                   verify_sha256 "$FIXTURES/pkg.deb" pkg.deb "$FIXTURES/sums-bad.txt"
expect_err "arquivo ausente do SHA256SUMS aborta"     verify_sha256 "$FIXTURES/pkg.deb" pkg.deb "$FIXTURES/sums-missing.txt"
expect_err "nome parcial não casa (outro.rpm != pkg)" verify_sha256 "$FIXTURES/pkg.deb" pk "$FIXTURES/sums.txt"

# --- download_verified com curl simulado --------------------------------------
REL="$FIXTURES/release"
mkdir -p "$REL"
CALLS="$FIXTURES/calls"
: > "$CALLS"
# Simula `curl -fsSL URL -o DEST` copiando do diretório da "release".
curl() {
    local url="" dest="" prev=""
    for a in "$@"; do
        [ "$prev" = "-o" ] && dest="$a"
        case "$a" in http*) url="$a" ;; esac
        prev="$a"
    done
    echo "$url" >> "$CALLS"
    local src="$REL/$(basename "$url")"
    [ -f "$src" ] || return 22
    cp "$src" "$dest"
}

cp "$FIXTURES/pkg.deb" "$REL/pkg.deb"
cp "$FIXTURES/sums.txt" "$REL/$SUMS_FILE"
expect_ok "download verificado grava o arquivo" download_verified v9.9.9 pkg.deb "$FIXTURES/out.deb"
[ -f "$FIXTURES/out.deb" ] && ok "arquivo presente após sucesso" || fail "arquivo presente após sucesso"
grep -q '/releases/download/v9.9.9/pkg.deb' "$CALLS" && ok "baixa pela tag resolvida, não por latest" || fail "baixa pela tag resolvida"
grep -q 'releases/latest' "$CALLS" && fail "não usa releases/latest" || ok "não usa releases/latest"

printf 'adulterado' > "$REL/pkg.deb"
rm -f "$FIXTURES/out2.deb"
expect_err "pacote adulterado aborta" download_verified v9.9.9 pkg.deb "$FIXTURES/out2.deb"
[ -e "$FIXTURES/out2.deb" ] && fail "pacote adulterado é apagado" || ok "pacote adulterado é apagado"

rm -f "$REL/$SUMS_FILE"
expect_err "release sem SHA256SUMS aborta" download_verified v9.9.9 pkg.deb "$FIXTURES/out3.deb"
[ -e "$FIXTURES/out3.deb" ] && fail "sem SHA256SUMS não deixa arquivo" || ok "sem SHA256SUMS não deixa arquivo"

# --- resolve_tag -------------------------------------------------------------
DBML_VERSION=v1.2.3 resolve_tag | grep -qx 'v1.2.3' && ok "DBML_VERSION fixa a tag" || fail "DBML_VERSION fixa a tag"
curl() { echo '{"tag_name": "v4.5.6", "name": "x"}'; }
unset DBML_VERSION
[ "$(resolve_tag)" = "v4.5.6" ] && ok "tag vem de releases/latest da API" || fail "tag vem da API"
curl() { echo '{"message": "Not Found"}'; }
expect_err "resposta sem tag_name aborta" resolve_tag

# --- macOS: Mac Intel aborta antes de baixar; Apple Silicon segue ----------------------------
MAC="$FIXTURES/macos"
mkdir -p "$MAC/release"
MAC_CALLS="$MAC/calls"
MAC_SUDO="$MAC/sudo"
WORKDIR="$MAC/work"
mkdir -p "$WORKDIR"
printf 'pkg-fake' > "$MAC/release/$MACOS_PKG_ASSET"
printf '%s  %s\n' "$(sha256_of "$MAC/release/$MACOS_PKG_ASSET")" "$MACOS_PKG_ASSET" > "$MAC/release/$SUMS_FILE"
# curl de mentira: registra toda chamada e serve a "release".
curl() {
    local url="" dest="" prev="" a
    for a in "$@"; do
        [ "$prev" = "-o" ] && dest="$a"
        case "$a" in http*) url="$a" ;; esac
        prev="$a"
    done
    echo "$url" >> "$MAC_CALLS"
    case "$url" in
        *api.github.com*) echo '{"tag_name": "v7.7.7"}'; return 0 ;;
    esac
    [ -f "$MAC/release/$(basename "$url")" ] || return 22
    cp "$MAC/release/$(basename "$url")" "$dest"
}
sudo() { echo "$*" >> "$MAC_SUDO"; }
reset_mac() { : > "$MAC_CALLS"; : > "$MAC_SUDO"; }

sysctl() { echo 0; }   # Mac Intel (ou arm64 sob a chave ausente)
reset_mac
expect_err "Mac Intel (hw.optional.arm64=0) aborta"       install_macos
[ -s "$MAC_CALLS" ] && fail "Mac Intel não chama curl (nem a API)" || ok "Mac Intel não chama curl (nem a API)"
[ -s "$MAC_SUDO" ] && fail "Mac Intel não chama sudo/installer" || ok "Mac Intel não chama sudo/installer"
MSG="$(install_macos 2>&1 >/dev/null)"
case "$MSG" in *"Mac Intel ainda não tem build do"*"releases"*) ok "mensagem cita Mac Intel e a página de releases" ;; *) fail "mensagem cita Mac Intel e a página de releases" ;; esac

sysctl() { return 1; } # chave inexistente (Intel antigo): sysctl sai != 0
reset_mac
expect_err "sysctl sem a chave aborta"                    install_macos
[ -s "$MAC_CALLS" ] && fail "sysctl sem a chave não chama curl" || ok "sysctl sem a chave não chama curl"

sysctl() { echo 1; }   # Apple Silicon (inclusive terminal sob Rosetta: uname -m não entra na decisão)
reset_mac
expect_ok  "Apple Silicon (hw.optional.arm64=1) segue"    install_macos
grep -q "/releases/download/v7.7.7/$MACOS_PKG_ASSET" "$MAC_CALLS" && ok "baixa o .pkg da tag resolvida" || fail "baixa o .pkg da tag resolvida"
grep -q "^installer -pkg $WORKDIR/db-modeling-setup.pkg -target /\$" "$MAC_SUDO" && ok "instala com sudo installer" || fail "instala com sudo installer"
unset -f curl sudo sysctl

# --- instalação de usuário (tarball em ~/.local, sem sudo) -----------------------
ROOT="$(cd "$HERE/../.." && pwd)"
LX="$FIXTURES/linux"
mkdir -p "$LX/home" "$LX/fakebin" "$LX/dist"
# sudo/apt/dnf/pkexec de mentira: qualquer chamada vira falha registrada.
for tool in sudo apt-get dnf pkexec; do
    printf '#!/bin/sh\necho "%s $*" >> "%s/forbidden.log"\nexit 1\n' "$tool" "$LX" > "$LX/fakebin/$tool"
    chmod +x "$LX/fakebin/$tool"
done
make_tarball() { # <conteúdo do executável> <saída>
    printf '#!/bin/sh\necho %s\n' "$1" > "$LX/stub"
    chmod +x "$LX/stub"
    printf '#!/bin/sh\necho cli-%s\n' "$1" > "$LX/stub-cli"
    chmod +x "$LX/stub-cli"
    DBML_APP_BIN="$LX/stub" DBML_CLI_BIN="$LX/stub-cli" DIST_DIR="$2" "$ROOT/scripts/build-linux-tarball.sh" >/dev/null
}
run_install() { # roda o script de verdade com HOME falso e sem sudo real
    env -i HOME="$LX/home" PATH="$LX/fakebin:/usr/bin:/bin" "$ROOT/scripts/install.sh" "$@" >"$LX/out.log" 2>&1
}
APP="$LX/home/.local/db-modeling.app"
DATA="$LX/home/.local/share"

make_tarball v1 "$LX/dist"
expect_ok  "install.sh padrão instala o tarball local" run_install "$LX/dist/$LINUX_TARBALL"
[ -x "$APP/bin/db-modeling" ] && ok "binário em ~/.local/db-modeling.app/bin" || fail "binário em ~/.local/db-modeling.app/bin"
[ "$(readlink "$LX/home/.local/bin/db-modeling")" = "$APP/bin/db-modeling" ] && ok "symlink em ~/.local/bin" || fail "symlink em ~/.local/bin"
[ -x "$APP/bin/dbml" ] && ok "CLI dbml vem no tarball (bin/dbml)" || fail "CLI dbml vem no tarball (bin/dbml)"
[ "$(readlink "$LX/home/.local/bin/dbml")" = "$APP/bin/dbml" ] && ok "symlink dbml em ~/.local/bin" || fail "symlink dbml em ~/.local/bin"
grep -qx "Exec=\"$APP/bin/db-modeling\" %F" "$DATA/applications/db-modeling.desktop" && ok ".desktop com Exec absoluto" || fail ".desktop com Exec absoluto"
grep -qx "Icon=$APP/share/icons/hicolor/256x256/apps/db-modeling.png" "$DATA/applications/db-modeling.desktop" && ok ".desktop com Icon absoluto" || fail ".desktop com Icon absoluto"
[ -f "$DATA/icons/hicolor/scalable/apps/db-modeling.svg" ] && [ -f "$DATA/icons/hicolor/256x256/apps/db-modeling.png" ] && ok "ícones do usuário" || fail "ícones do usuário"
[ -f "$DATA/mime/packages/db-modeling.xml" ] && ok "tipo MIME do usuário" || fail "tipo MIME do usuário"
[ -e "$LX/forbidden.log" ] && fail "nunca chama sudo/apt/dnf/pkexec" || ok "nunca chama sudo/apt/dnf/pkexec"

# reinstalar troca a pasta inteira e não mexe no resto de ~/.local
touch "$APP/arquivo-velho" "$LX/home/.local/bin/meu-script"
make_tarball v2 "$LX/dist"
expect_ok  "reinstalar atualiza" run_install "$LX/dist/$LINUX_TARBALL"
grep -q v2 "$APP/bin/db-modeling" && ok "versão nova no lugar" || fail "versão nova no lugar"
grep -q cli-v2 "$APP/bin/dbml" && ok "CLI atualizada junto com o app" || fail "CLI atualizada junto com o app"
[ "$(readlink "$LX/home/.local/bin/dbml")" = "$APP/bin/dbml" ] && ok "symlink dbml idempotente na reinstalação" || fail "symlink dbml idempotente na reinstalação"
[ -e "$APP/arquivo-velho" ] && fail "reinstalar remove o que a versão nova não tem" || ok "reinstalar remove o que a versão nova não tem"
[ -e "$LX/home/.local/bin/meu-script" ] && ok "arquivos do usuário em ~/.local intactos" || fail "arquivos do usuário em ~/.local intactos"

# um arquivo comum em ~/.local/bin não é sobrescrito pelo symlink
rm "$LX/home/.local/bin/db-modeling"
printf 'meu' > "$LX/home/.local/bin/db-modeling"
expect_ok  "binário do usuário em ~/.local/bin é preservado" run_install "$LX/dist/$LINUX_TARBALL"
[ "$(cat "$LX/home/.local/bin/db-modeling")" = "meu" ] && ok "arquivo comum não vira symlink" || fail "arquivo comum não vira symlink"
rm "$LX/home/.local/bin/db-modeling"

# um dbml do usuário em ~/.local/bin não é sobrescrito pelo symlink
rm "$LX/home/.local/bin/dbml"
printf 'meu-dbml' > "$LX/home/.local/bin/dbml"
expect_ok  "dbml do usuário em ~/.local/bin é preservado" run_install "$LX/dist/$LINUX_TARBALL"
[ "$(cat "$LX/home/.local/bin/dbml")" = "meu-dbml" ] && [ ! -L "$LX/home/.local/bin/dbml" ] && ok "dbml comum não vira symlink" || fail "dbml comum não vira symlink"
rm "$LX/home/.local/bin/dbml"
expect_ok  "reinstalar recria o symlink dbml ausente" run_install "$LX/dist/$LINUX_TARBALL"
[ "$(readlink "$LX/home/.local/bin/dbml")" = "$APP/bin/dbml" ] && ok "symlink dbml recriado" || fail "symlink dbml recriado"

# tarball inválido não deixa nada para trás
printf 'lixo' > "$LX/ruim.tar.gz"
expect_err "tarball inválido aborta" run_install "$LX/ruim.tar.gz"
grep -q v2 "$APP/bin/db-modeling" && ok "instalação anterior intacta após falha" || fail "instalação anterior intacta após falha"

expect_ok  "--uninstall remove a instalação de usuário sem sudo" run_install --uninstall
[ -e "$APP" ] || [ -e "$DATA/applications/db-modeling.desktop" ] && fail "--uninstall remove app e atalho" || ok "--uninstall remove app e atalho"
[ -e "$LX/home/.local/bin/dbml" ] || [ -L "$LX/home/.local/bin/dbml" ] && fail "--uninstall remove o symlink dbml" || ok "--uninstall remove o symlink dbml"
[ -e "$LX/home/.local/bin/meu-script" ] && ok "--uninstall preserva arquivos do usuário" || fail "--uninstall preserva arquivos do usuário"
[ -e "$LX/forbidden.log" ] && fail "--uninstall de usuário nunca chama sudo" || ok "--uninstall de usuário nunca chama sudo"
expect_err "opção desconhecida aborta" run_install --nao-existe

# --- glibc mínima (#247): o binário Linux exige glibc >= LINUX_MIN_GLIBC -----------------------
ldd() { printf '%s\n' "$FAKE_LDD_LINE"; }
FAKE_LDD_LINE="ldd (Ubuntu GLIBC 2.39-0ubuntu8.12) 2.39"
[ "$(host_glibc_version)" = "2.39" ] && ok "lê a glibc do 'ldd --version' (Ubuntu 24.04)" || fail "lê a glibc do 'ldd --version' (Ubuntu 24.04)"
FAKE_LDD_LINE="ldd (GNU libc) 2.35"
[ "$(host_glibc_version)" = "2.35" ] && ok "lê a glibc do 'ldd --version' (GNU libc)" || fail "lê a glibc do 'ldd --version' (GNU libc)"
FAKE_LDD_LINE="musl libc (x86_64)"
expect_err "musl: versão da glibc desconhecida" host_glibc_version

glibc_at_least 2.35 2.35 && ok "2.35 atende o mínimo 2.35" || fail "2.35 atende o mínimo 2.35"
glibc_at_least 2.39 2.35 && ok "2.39 atende o mínimo 2.35" || fail "2.39 atende o mínimo 2.35"
glibc_at_least 2.9 2.35 && fail "2.9 não atende (comparação numérica, não de texto)" || ok "2.9 não atende (comparação numérica, não de texto)"
glibc_at_least 2.31 2.35 && fail "2.31 não atende o mínimo 2.35" || ok "2.31 não atende o mínimo 2.35"

FAKE_LDD_LINE="ldd (Ubuntu GLIBC 2.31-0ubuntu9.9) 2.31"
expect_err "glibc 2.31 (Ubuntu 20.04) aborta antes de baixar" require_min_glibc
MSG="$(require_min_glibc 2>&1 >/dev/null)"
case "$MSG" in *"$LINUX_MIN_GLIBC"*"2.31"*) ok "mensagem cita a mínima e a glibc da máquina" ;; *) fail "mensagem cita a mínima e a glibc da máquina" ;; esac
FAKE_LDD_LINE="ldd (Ubuntu GLIBC 2.35-0ubuntu3.8) 2.35"
expect_ok  "glibc 2.35 (Ubuntu 22.04) segue" require_min_glibc
FAKE_LDD_LINE="musl libc (x86_64)"
expect_ok  "glibc desconhecida só avisa e segue" require_min_glibc
FAKE_LDD_LINE="ldd (Ubuntu GLIBC 2.31-0ubuntu9.9) 2.31"
DBML_IGNORE_GLIBC_CHECK=1 require_min_glibc 2>/dev/null && ok "DBML_IGNORE_GLIBC_CHECK=1 deixa seguir" || fail "DBML_IGNORE_GLIBC_CHECK=1 deixa seguir"
unset -f ldd

# o valor do install.sh (autônomo, vai por curl | bash) tem de ser o mesmo da fonte dos pacotes
PKG_MIN="$(sed -n 's/^readonly LINUX_MIN_GLIBC="\(.*\)"$/\1/p' "$ROOT/scripts/lib/glibc-min.sh")"
[ -n "$PKG_MIN" ] && [ "$PKG_MIN" = "$LINUX_MIN_GLIBC" ] && ok "install.sh e scripts/lib/glibc-min.sh têm a mesma glibc mínima" || fail "install.sh e scripts/lib/glibc-min.sh têm a mesma glibc mínima"

# o script de verdade, com um ldd de máquina antiga: aborta antes de baixar ou instalar
printf '#!/bin/sh\necho "ldd (Ubuntu GLIBC 2.31-0ubuntu9.9) 2.31"\n' > "$LX/fakebin/ldd"
chmod +x "$LX/fakebin/ldd"
rm -rf "$LX/home/.local"
expect_err "install.sh em glibc antiga aborta" run_install "$LX/dist/$LINUX_TARBALL"
grep -q "$LINUX_MIN_GLIBC" "$LX/out.log" && ok "install.sh explica a glibc mínima" || fail "install.sh explica a glibc mínima"
[ -e "$LX/home/.local/db-modeling.app" ] && fail "glibc antiga não instala nada" || ok "glibc antiga não instala nada"
expect_err "install.sh --system em glibc antiga aborta" run_install --system "$LX/dist/$LINUX_TARBALL"
[ -e "$LX/forbidden.log" ] && fail "glibc antiga não chama sudo/apt/dnf" || ok "glibc antiga não chama sudo/apt/dnf"
rm -f "$LX/fakebin/ldd"

echo
if [ "$FAILS" -ne 0 ]; then
    echo "$FAILS teste(s) falharam."
    exit 1
fi
echo "Todos os testes passaram."
