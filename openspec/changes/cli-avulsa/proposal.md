> Decisão do mantenedor (20/12/2026): a CLI `dbml` avulsa entra na v1. Traz para a v1 a #280 (fase B de #194), que tem os detalhes de build. Issue: dbmodeling/dbml#310.

# Proposta

## Por quê

Desde a 0.9.5 o agente da extensão do VS Code roda `dbml acp-bridge` e usa o `dbml` do PATH, e a conexão com banco também depende da CLI. Hoje a CLI só vem dentro do instalador `.exe` do Windows, do `.pkg` do macOS e dos pacotes Linux. Quem instala só a extensão pelo Marketplace, ou o app pela Microsoft Store (que fica sem a CLI), não tem como rodar `dbml run` nem o agente no VS Code.

## O que muda

- Cada release estável publica a CLI `dbml` sozinha para Linux x64 e arm64 (musl, estática), macOS Apple Silicon e Intel, e Windows x64, com `.sha256` por arquivo (#280).
- A extensão do VS Code, quando não acha o `dbml`, mostra uma mensagem com o link para baixar a CLI avulsa (além do app).
- README, notas da release, guias de instalação e o guia da Store citam a CLI avulsa como o caminho para quem não usa o instalador do Desktop.

## Decisões de implementação

- **musl estático e `libdbus`:** o cofre de senhas (`keyring` com `sync-secret-service`) puxa `dbus` e `libdbus-sys`, que por padrão ligam `libdbus-1.so` via pkg-config. No alvo `target_env = "musl"`, `db-introspect` liga a feature `vendored` do `dbus`, que compila o libdbus junto (C, via `musl-gcc`). O cofre continua funcionando no binário avulso e nada muda nos pacotes glibc do Desktop. Saída de reserva, se o CI mostrar que o libdbus embutido não compila na musl: tirar o `keychain` só do alvo musl e dizer na CLI que o cofre de senhas não existe nesse binário.
- **Runners:** Linux x64 em `ubuntu-24.04` e Linux arm64 em `ubuntu-24.04-arm` (nativo, o smoke test roda o binário de verdade), macOS Apple Silicon em `macos-latest`, macOS Intel em `macos-15-intel` e Windows em `windows-latest`.
- **Fora do manifesto:** o `generate-update-manifest.sh` escolhe os ativos por nome; os nomes `dbml-<versão>-<alvo>` não estão na lista, então a CLI avulsa não entra em `latest.json` (ADR 0010).

## Capabilities

### Capabilities novas
- `distribuicao/cli-avulsa`: download e uso da CLI `dbml` sem instalar o app Desktop.

### Capabilities modificadas
- (nenhuma)

## Fora de escopo

- Assinatura dos binários (decisão de 20/12: os instaladores continuam sem assinatura; a CLI avulsa também).
- Auto-update da CLI avulsa (ela não se atualiza sozinha; ver ADR 0010).
- GitHub Action (fase E, #283).

## Impacto

- `.github/workflows/release.yml` (novo job de matriz `build-cli-standalone`, anexos no `publish`).
- `crates/db-introspect/Cargo.toml` (`dbus` com `vendored` só no musl).
- `vscode-extension/src` e `vscode-extension/webview`: mensagem quando o `dbml` não é encontrado; `vscode-extension/README.md`.
- `README.md`, `.github/release-notes-template.md`, `scripts/tests/release_notes_test.sh` e, na landing, `instalacao.mdx`, `instalacao-windows.mdx` (seção da Store), `instalacao-vscode.mdx`, `guias/agentes-ia-acp.mdx`.
- Homebrew (#313) usa estes binários para a fórmula `dbml`.
