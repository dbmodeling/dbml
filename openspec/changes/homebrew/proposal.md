> **Decisão do mantenedor (20/12/2026):** instalação pelo Homebrew entra na v1. Os instaladores continuam sem assinatura nem notarização. Issue: #313.

## Por quê

No Mac, muita gente procura primeiro no Homebrew. Hoje o DB Modeling só se instala baixando o `.dmg` ou o `.pkg` da release.

## O que muda

- Tap próprio `dbmodeling/homebrew-tap` (repositório novo) com:
  - cask `db-modeling` para o app (Apple Silicon, `db-modeling-macos-arm64.dmg`).
- O release estável atualiza versão e SHA-256 do cask no tap, sem passo manual.
- README e guia de macOS da landing citam `brew install`.

## Capabilities

### Capabilities novas
- `distribuicao/homebrew`: instalar e atualizar o app pelo Homebrew.

### Capabilities modificadas
- (nenhuma)

## Fora de escopo

- Fórmula separada para a CLI `dbml`: o mantenedor decidiu não distribuir a CLI avulsa; ela vem só com o app.
- Publicar no repositório oficial `homebrew/cask`: pelas regras atuais dele, o app precisa passar no Gatekeeper (assinado e notarizado), e a decisão é seguir sem assinatura.
- Mac Intel para o app (não existe build).

## Impacto

- Repositório novo `dbmodeling/homebrew-tap`, com a deploy key como segredo `HOMEBREW_TAP_DEPLOY_KEY` no dbml.
- `scripts/render-homebrew-tap.sh` (gera o cask a partir do `SHA256SUMS.txt` da Release) e `scripts/tests/homebrew_tap_test.sh`.
- `.github/workflows/release.yml`: job `publish-homebrew` depois do `publish` (só tags estáveis).
- `README.md` e `CHANGELOG.md`. Na landing: `comecar/instalacao-macos.mdx` (pt-BR e en) e `comecar/instalacao.mdx` (repositório da landing, fora desta branch).
- Risco: app sem notarização instalado pelo cask continua com a marca de quarentena; o guia de macOS já explica o aviso de "danificado" e o `xattr`, e o `caveats` do cask repete o comando. Conferir o comportamento atual do Homebrew com app não notarizado antes de fechar.
