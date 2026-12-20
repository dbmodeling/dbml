# Proposta: Extensão VS Code só pelo Marketplace, sem Open VSX e sem download do `.vsix`

> **Decisão do mantenedor (20/12/2026):** a extensão é distribuída só pela loja do VS Code (Marketplace). Não haverá Open VSX nem opção de baixar o build (`.vsix`). A extensão continua como **Preview** na v1. Origem: issue #308.

## Por quê

A 0.9.4 adicionou a publicação no Open VSX (#272) e o README já manda Cursor, Windsurf e VSCodium para lá, mas a extensão não existe no Open VSX ("Extension Not Found"), e a release, o README e a landing ainda oferecem o `.vsix` para baixar. O mantenedor decidiu que o único canal é o Marketplace.

## O que muda

- **INCOMPATÍVEL** para quem instalou por `.vsix`: as releases deixam de anexar `dbmodeling-vscode-<versão>.vsix`; essas instalações passam a atualizar pelo Marketplace.
- Sai o job `publish-openvsx` e a variável `OVSX_VERSION` do `.github/workflows/release.yml`.
- O `.vsix` continua sendo empacotado no CI, mas só como artefato interno para o job do Marketplace, não como anexo da Release.
- README, notas da release, guias e landing citam só o Marketplace.
- A marca `"preview": true` em `vscode-extension/package.json` fica como está.

## Capabilities

### Capabilities novas
- `distribuicao/extensao-vscode`: por onde a extensão é publicada e instalada.

### Capabilities modificadas
- (nenhuma)

## Fora de escopo

- Tirar a marca Preview (decidido: continua na v1).
- Mudanças na Microsoft Store (decidido: fica como está).
- Gerar `.vsix` localmente pelo código-fonte continua possível para quem desenvolve (`npx @vscode/vsce package` no README de desenvolvimento).

## Impacto

- `.github/workflows/release.yml`: passo de download do `.vsix` no `publish`, job `publish-openvsx` e `OVSX_VERSION`. O artefato `artifacts-vscode` segue existindo para o `publish-vscode`.
- `.github/release-notes-template.md` (linha do VS Code), `README.md`, `SECURITY.md`, `docs/06-roadmap.md`, `CHANGELOG.md` e `scripts/tests/release_notes_test.sh`.
- `dbmodeling/dbml-landing-page` (outro repositório): `src/components/ui/DownloadCTA.tsx`, `src/components/layout/Footer.tsx`, `src/content/docs/{pt-BR,en}/comecar/instalacao-vscode.mdx` e `ajuda/atualizacoes.mdx`.
- O segredo `OVSX_PAT` deixa de ser usado e pode ser apagado do repositório.
