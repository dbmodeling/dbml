# Tarefas

## 1. Release

- [x] 1.1 Remover o job `publish-openvsx` e `OVSX_VERSION`; o segredo `OVSX_PAT` deixa de ser usado
- [x] 1.2 Parar de anexar o `.vsix` à Release e ao `SHA256SUMS.txt`, mantendo-o como artefato interno do job do Marketplace
- [ ] 1.3 Ajustar `scripts/tests/release_notes_test.sh` (feito) e conferir numa pré-release de teste que os anexos saem sem `.vsix` (só dá para conferir no CI)

## 2. Textos do produto

- [x] 2.1 `README.md`: tirar Open VSX e o download do `.vsix` da instalação (o empacotamento local fica na seção de desenvolvimento)
- [x] 2.2 `.github/release-notes-template.md`: linha do VS Code só com o Marketplace
- [x] 2.3 CHANGELOG: registrar a remoção como mudança incompatível
- [x] 2.4 `SECURITY.md` e `docs/06-roadmap.md`: tirar o `.vsix` anexado à Release

## 3. Landing (dbmodeling/dbml-landing-page, outro repositório)

- [ ] 3.1 `DownloadCTA.tsx` e `Footer.tsx`: tirar o `.vsix`
- [ ] 3.2 `instalacao-vscode.mdx` e `atualizacoes.mdx` (pt-BR e en): tirar a seção do `.vsix` e o SHA-256 dele
