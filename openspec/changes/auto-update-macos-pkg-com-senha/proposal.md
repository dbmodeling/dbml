# Proposta: Auto-update do macOS em instalações pelo `.pkg`, pedindo a senha de admin

## Por quê

No macOS, `scripts/install.sh` e o instalador gráfico usam o `.pkg`, que instala o bundle como `root:wheel`. Desde a change `corrigir-auto-update-macos-pkg`, o app detecta isso e **desliga** a atualização (`SystemManaged`). Na prática, quem instala pelo caminho oficial no Mac nunca recebe atualização automática. Caso real em 15/12/2026: 0.9.0 instalada pelo `install.sh`, com o aviso "Installed by another user or by the .pkg installer".

Nas outras plataformas, a instalação de sistema se atualiza pedindo a senha: no Linux, `.deb`/`.rpm` pelo `pkexec`; no Windows, pelo UAC. O Mac é a única plataforma em que a instalação de sistema fica sem atualização automática.

Uma auditoria do caminho de instalação e atualização no Mac (em `design.md`, "Auditoria") achou outros problemas, que esta change corrige ou registra.

## O que muda

- **Instalação pelo `.pkg` passa a se atualizar:** o app baixa o `.pkg` da versão nova (verificado pelo manifesto assinado), pede a senha de administrador pelo diálogo nativo do macOS e roda `installer`. O bundle continua do `root`, o recibo do `pkgutil` continua coerente e a CLI em `/usr/local/bin` acompanha a versão.
- **Manifesto de atualização:** ganha a plataforma `macos-aarch64-pkg` (como `linux-x86_64-deb`/`-rpm`).
- **Política:** bundle do `root` **com** recibo `com.dbmodeling.app` deixa de ser `SystemManaged` e vira instalação por pacote. Sem recibo (bundle de outro usuário comum), continua `SystemManaged`.
- **Senha só por clique:** o app baixa e avisa "pronta para instalar"; a senha só é pedida quando o usuário escolhe instalar (botão ou command palette). Cancelar mostra "cancelada" e não pede de novo sozinho.
- **Pacote não relocável e conferência pós-instalação:** o `.pkg` passa a atualizar só `/Applications`, e o app confere a versão instalada antes de oferecer reiniciar.
- **Mac Intel:** o `install.sh` para com uma mensagem clara em vez de instalar o `.pkg` só para Apple Silicon.
- **Cache:** versões antigas baixadas são apagadas também quando a atualização está desativada (hoje ficam para sempre: 64 MB no caso real).
- **Build sem assinatura:** o bundle recebe uma assinatura ad-hoc completa (com selo dos recursos), para `codesign --verify` passar.
- **Mensagem `SystemManaged`:** o texto passa a valer só para o caso que sobra (bundle de outro usuário).

## Capabilities

### Capabilities novas
- `auto-update/instalacao-pkg-macos`: como o Desktop instala uma atualização sobre uma instalação feita pelo `.pkg` no macOS.
- `instalacao/macos`: o que o instalador por linha de comando garante no macOS.

### Capabilities modificadas
<!-- `auto-update/elegibilidade` ainda não está em `openspec/specs/`: ela nasce na change
     `corrigir-auto-update-macos-pkg`, que precisa ser arquivada antes desta. -->
- `auto-update/elegibilidade`: MODIFIED das duas regras do macOS da change anterior (o `.pkg` em `/Applications` com recibo passa a ser elegível) e ADDED da limpeza do cache. O `openspec archive` só aceita o MODIFIED depois de arquivar `corrigir-auto-update-macos-pkg`.

## Fora de escopo

- **`postinstall` com `chown`:** continua rejeitado (D3 de `corrigir-auto-update-macos-pkg`).
- **Instalação sem sudo pelo `.dmg` no `install.sh`:** desnecessária com esta change. Fica como ideia se a elevação se mostrar ruim de usar.
- **Suporte a Mac Intel** (artefato `x86_64`): registrado na auditoria (A4).
- **Developer ID e notarização:** dependem dos segredos do repositório.
- Windows, Linux, CLI Web e extensão VS Code: o auto-update é só do Desktop.

## Impacto

- **Código:**
  - `crates/updater` (`policy/`: recibo do `.pkg`, constantes da plataforma nova);
  - `crates/app` (`install_macos/`: caminho do `.pkg` com elevação; `auto_update/`: limpeza do cache e senha cancelada; `updater_ui.rs`, `i18n/catalog.rs`).
- **Scripts e CI:** `scripts/generate-update-manifest.sh`, `scripts/verify-update-manifest.sh`, `scripts/install.sh` (só a checagem de arquitetura), `scripts/build-macos.sh` (ad-hoc) e `release.yml`.
- **Docs:** `docs/auto-update.md`. O `0010-auto-update-desktop.md` citado no `CLAUDE.md` ainda não existe (tarefa 3.2 aberta na change anterior). Esta change registra a decisão de elevação no macOS lá ou num ADR próprio.
- **Riscos:**
  - TOCTOU entre a verificação e o `installer` (o mesmo do `pkexec`, R3 em `docs/pesquisa/auto-update-desktop.md`). Mitigação: o script elevado copia o `.pkg` para uma pasta do root e confere o SHA-256 lá dentro (D2).
  - Injeção de comando no script elevado. Mitigação: argumentos via `argv` do `osascript`, nunca interpolados (D2).
