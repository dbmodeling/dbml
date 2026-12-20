## 1. Tap

- [x] 1.1 Criar `dbmodeling/homebrew-tap` (mantenedor) e a credencial de escrita como segredo no dbml (deploy key SSH em vez de token; o segredo se chama `HOMEBREW_TAP_DEPLOY_KEY`)
- [x] 1.2 Cask `db-modeling` (arm64 apenas, `depends_on arch: :arm64`) e fórmula `dbml` com os binários da CLI avulsa (`scripts/render-homebrew-tap.sh`, com teste em `scripts/tests/homebrew_tap_test.sh`)
- [ ] 1.3 `brew audit` e `brew install` verdes num Mac Apple Silicon e num Linux

## 2. Release

- [x] 2.1 Job pós-`publish` (`publish-homebrew`) que atualiza versão e SHA-256 no tap, só em tag estável

## 3. Documentação

- [x] 3.1 README com `brew install`, incluindo o aviso de app não notarizado
- [ ] 3.2 Guia de macOS da landing (`comecar/instalacao-macos.mdx` pt-BR e en, e `comecar/instalacao.mdx`) com `brew install`
