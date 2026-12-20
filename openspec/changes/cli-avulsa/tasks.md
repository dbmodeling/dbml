# Tarefas

## 1. Build e release (ver #280)

- [x] 1.1 Job de matriz no `release.yml` com os cinco alvos, usando o artefato `web-bundle` (`build-cli-standalone`; `dbus` com `vendored` no musl em `crates/db-introspect/Cargo.toml`)
- [x] 1.2 Anexar `dbml-<versão>-<alvo>.tar.gz`/`.zip` e `.sha256` no `publish`, sem nomes duplicados e fora do manifesto de auto-update
- [x] 1.3 Smoke test `dbml --version` e `dbml export` em cada alvo; musl estático (escrito; só o CI confirma a compilação em musl e nos runners)

## 2. Extensão

- [x] 2.1 Mensagem com link de download quando o `dbml` não é encontrado (pt-BR e en): `CliNotFoundError` + botão "Baixar a CLI" na conexão com banco e link no banner da view do agente
- [x] 2.2 `vscode-extension/README.md`: dizer de onde vem a CLI

## 3. Documentação

- [x] 3.1 README e notas da release: linha da CLI avulsa (`README.md`, `.github/release-notes-template.md`, `scripts/tests/release_notes_test.sh`)
- [ ] 3.2 Landing (outro repositório): `instalacao.mdx`, `instalacao-windows.mdx` (seção da Store), `instalacao-vscode.mdx` e `guias/agentes-ia-acp.mdx` citam a CLI avulsa
- [ ] 3.3 Guia de instalação em `docs/` (pt-BR e en, ADR 0011): download e conferência da CLI avulsa

## 4. Confirmação no CI

- [ ] 4.1 `workflow_dispatch` ou tag de teste: 5 arquivos + 5 `.sha256`, `sha256sum -c` passando, musl "statically linked", `check-release-duplicates.sh` e `publish` verdes
