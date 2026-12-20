#!/usr/bin/env bash
# ==============================================================================
# Gera o cask `db-modeling` e a fórmula `dbml` do tap Homebrew (#313). Sem rede.
#
# Uso: render-homebrew-tap.sh <versão> <SHA256SUMS.txt> <dir-do-tap>
#   <versão>  X.Y.Z (aceita o prefixo `v`)
#
# Reescreve por inteiro Casks/db-modeling.rb e Formula/dbml.rb, com a versão e os SHA-256 lidos
# do SHA256SUMS.txt da Release. Falta o hash de qualquer arquivo esperado: falha sem escrever nada.
# ==============================================================================
set -euo pipefail

readonly VERSION_REGEX='^[0-9]+\.[0-9]+\.[0-9]+$'
readonly RELEASE_URL_BASE="https://github.com/dbmodeling/dbml/releases/download"
readonly HOMEPAGE="https://dbml.vercel.app"
readonly LICENSE_ID="Apache-2.0"
readonly CASK_FILE="Casks/db-modeling.rb"
readonly FORMULA_FILE="Formula/dbml.rb"
readonly DMG_NAME="db-modeling-macos-arm64.dmg"
readonly APP_NAME="DB Modeling"
# Alvos da CLI avulsa (job build-cli-standalone do release.yml): `dbml-<versão>-<alvo>.tar.gz`.
readonly TARGET_MAC_ARM="aarch64-apple-darwin"
readonly TARGET_MAC_X64="x86_64-apple-darwin"
readonly TARGET_LINUX_ARM="aarch64-unknown-linux-musl"
readonly TARGET_LINUX_X64="x86_64-unknown-linux-musl"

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
tarball() { printf 'dbml-%s-%s.tar.gz' "$version" "$1"; }
# Mesmo nome, com a versão interpolada pelo Ruby da fórmula.
tarball_rb() { printf 'dbml-#{version}-%s.tar.gz' "$1"; }

sha_dmg="$(hash_of "$DMG_NAME")"
sha_mac_arm="$(hash_of "$(tarball "$TARGET_MAC_ARM")")"
sha_mac_x64="$(hash_of "$(tarball "$TARGET_MAC_X64")")"
sha_linux_arm="$(hash_of "$(tarball "$TARGET_LINUX_ARM")")"
sha_linux_x64="$(hash_of "$(tarball "$TARGET_LINUX_X64")")"

# `#{version}` abaixo é interpolação do Ruby (o heredoc do bash não a toca).
release_url="${RELEASE_URL_BASE}/v#{version}"

mkdir -p "$tap/$(dirname "$CASK_FILE")" "$tap/$(dirname "$FORMULA_FILE")"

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

  # O app tem auto-update próprio: o `brew upgrade` não reinstala por cima dele.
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

cat > "$tap/$FORMULA_FILE" <<RUBY
class Dbml < Formula
  desc "CLI and local web server of DB Modeling (DBML editor)"
  homepage "${HOMEPAGE}"
  version "${version}"
  license "${LICENSE_ID}"

  livecheck do
    url :stable
    strategy :github_latest
  end

  on_macos do
    on_arm do
      url "${release_url}/$(tarball_rb "$TARGET_MAC_ARM")"
      sha256 "${sha_mac_arm}"
    end
    on_intel do
      url "${release_url}/$(tarball_rb "$TARGET_MAC_X64")"
      sha256 "${sha_mac_x64}"
    end
  end

  on_linux do
    on_arm do
      url "${release_url}/$(tarball_rb "$TARGET_LINUX_ARM")"
      sha256 "${sha_linux_arm}"
    end
    on_intel do
      url "${release_url}/$(tarball_rb "$TARGET_LINUX_X64")"
      sha256 "${sha_linux_x64}"
    end
  end

  def install
    bin.install "dbml"
  end

  def caveats
    <<~EOS
      Se o app ${APP_NAME} (instalador .pkg) também estiver instalado, pode haver
      dois comandos dbml no PATH.
    EOS
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/dbml --version")
  end
end
RUBY

echo "Tap atualizado para ${version}: ${CASK_FILE} e ${FORMULA_FILE}."
