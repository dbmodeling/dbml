#!/usr/bin/env bash
# ==============================================================================
# Gera o cask `db-modeling` do tap Homebrew (#313). Sem rede.
#
# Uso: render-homebrew-tap.sh <versão> <SHA256SUMS.txt> <dir-do-tap>
#   <versão>  X.Y.Z (aceita o prefixo `v`)
#
# Reescreve por inteiro Casks/db-modeling.rb, com a versão e o SHA-256 do dmg lidos do
# SHA256SUMS.txt da Release. Falta o hash: falha sem escrever nada.
# ==============================================================================
set -euo pipefail

readonly VERSION_REGEX='^[0-9]+\.[0-9]+\.[0-9]+$'
readonly RELEASE_URL_BASE="https://github.com/dbmodeling/dbml/releases/download"
readonly HOMEPAGE="https://dbml.vercel.app"
readonly CASK_FILE="Casks/db-modeling.rb"
readonly DMG_NAME="db-modeling-macos-arm64.dmg"
readonly APP_NAME="DB Modeling"

if [ "$#" -ne 3 ]; then
  echo "Uso: $0 <versão> <SHA256SUMS.txt> <dir-do-tap>" >&2
  exit 2
fi
version="${1#v}"
sums="$2"
tap="$3"
[[ "$version" =~ $VERSION_REGEX ]] || { echo "Versão inválida: '$1' (esperado X.Y.Z)." >&2; exit 1; }
[ -f "$sums" ] || { echo "SHA256SUMS não encontrado: $sums" >&2; exit 1; }
[ -d "$tap" ] || { echo "Diretório do tap não encontrado: $tap" >&2; exit 1; }

# SHA-256 do arquivo no SHA256SUMS (`<hash>  <nome>`); aborta se faltar.
hash_of() {
  local h
  h="$(awk -v n="$1" '$2 == n || $2 == "*" n { print $1; exit }' "$sums")"
  [[ "$h" =~ ^[0-9a-f]{64}$ ]] || { echo "Sem SHA-256 de '$1' em $sums." >&2; exit 1; }
  printf '%s' "$h"
}

sha_dmg="$(hash_of "$DMG_NAME")"

# `#{version}` abaixo é interpolação do Ruby (o heredoc do bash não a toca).
release_url="${RELEASE_URL_BASE}/v#{version}"

mkdir -p "$tap/$(dirname "$CASK_FILE")"

cat > "$tap/$CASK_FILE" <<RUBY
cask "db-modeling" do
  version "${version}"
  sha256 "${sha_dmg}"

  url "${release_url}/${DMG_NAME}",
      verified: "github.com/dbmodeling/dbml/"
  name "${APP_NAME}"
  desc "Visual database modeling with DBML"
  homepage "${HOMEPAGE}"

  livecheck do
    url :url
    strategy :github_latest
  end

  # O app tem auto-update próprio: o \`brew upgrade\` não reinstala por cima dele.
  auto_updates true

  depends_on arch: :arm64
  depends_on macos: ">= :big_sur"

  app "${APP_NAME}.app"

  caveats <<~EOS
    O ${APP_NAME} não é assinado nem notarizado. Se o macOS disser que o app está
    "danificado" ou bloquear a abertura, rode:
      xattr -dr com.apple.quarantine "/Applications/${APP_NAME}.app"
  EOS
end
RUBY

echo "Tap atualizado para ${version}: ${CASK_FILE}."
