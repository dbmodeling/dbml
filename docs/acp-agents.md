# ACP Agent Integration (Agent Client Protocol)

DB Modeling supports Zed's **Agent Client Protocol (ACP v1)** across all three targets (**Desktop GPUI**, **CLI Web**, and **VS Code Extension**), allowing you to connect any locally installed ACP-compatible coding agent directly inside the workbench.

## Opening the Agent Panel

- **Topbar button:** Click **ACP** in the top-right toolbar.
- **Keyboard shortcut:** `Ctrl+Shift+A` (`Cmd+Shift+A` on macOS).
- **Command Palette:** Search for **Alternar agente ACP** (`ToggleAgentPanel`).

## Configuring an ACP Agent

DB Modeling does not manage LLM API keys or bundle third-party agents. Instead, configure the executable and optional arguments for any ACP v1 agent already installed on your machine:

| Agent | Command | Arguments |
| :--- | :--- | :--- |
| **Claude Code** | `claude-code-acp` | *(none)* |
| **Gemini CLI** | `gemini` | `--experimental-acp` |
| **Codex** | `codex-acp` | *(none)* |

### Where Configuration Is Stored

Agent settings are always stored locally per target and are **never** written into `.dbml` files or `.layout.json` sidecars (ADR-0002):

- **Desktop (`crates/app`)**: `settings.txt` under your OS config directory (`acp_command`, `acp_args`, `acp_label`).
- **CLI Web (`dbml run`)**: Browser `localStorage` (`dbmodeling.acp.profile`), bridged to `crates/acp-client` over the authenticated WebSocket.
- **VS Code Extension**: Machine-scoped settings `dbmodeling.acpCommand` and `dbmodeling.acpArgs` (restricted in untrusted workspaces).

## Formatos de distribuição suportados (instalação pelo registry)

Ao escolher um agente do ACP Registry que ainda não está instalado, o app baixa o arquivo da plataforma atual para o cache do sistema (`<cache>/db-modeling/acp-agents/<id>/<versão>/`). O formato é detectado pelos primeiros bytes do arquivo baixado, não pela URL:

| Formato | Exemplo no registry | O que o app faz |
| :--- | :--- | :--- |
| `.zip` | vários agentes (Windows, macOS e Linux) | extrai com `tar` (Windows) ou `unzip` (Unix) |
| `.tar.gz`, `.tar.bz2`, `.tar.xz` | `goose` usa `.tar.bz2` | extrai com `tar -xf`, que reconhece a compressão sozinho |
| Executável solto | `antigravity-acp`, `gitlab-duo`, `muse-code` (a URL do `muse-code` tem query string) | salva com o nome do campo `cmd` e marca como executável no Unix |

Regras que valem para todos os formatos:

- O `cmd` do registry pode vir como `./bin\devin.exe`. O app normaliza para `bin/devin.exe` e, se o executável estiver numa subpasta do arquivo, procura por ele até 4 níveis abaixo.
- O campo `env` do registry (por exemplo `VT_ACP_ENABLED=1` no `vtcode` e `MUSE_EXPERIMENTAL_ACP=on` no `muse-code`) vai para o perfil do agente e é aplicado ao processo na hora de iniciar. Perfis salvos antes desse campo continuam válidos.
- Quando o registry oferece `npx` e binário (`claude-acp`, `kilo`, `sigit`), o app prefere `npx` se ele estiver instalado e usa o binário caso contrário. O mesmo vale para `uvx`.
- As plataformas reconhecidas são `linux-x86_64`, `linux-aarch64`, `darwin-x86_64`, `darwin-aarch64`, `windows-x86_64` e `windows-aarch64`.

## Autenticação do agente

Alguns agentes (Gemini CLI, Claude Agent, Codex) só criam a sessão depois do login. Quando isso acontece, o painel mostra o cartão **Login necessário** com um botão por método de autenticação que o agente oferece (por exemplo, entrar com a conta Google ou usar uma chave de API):

1. O agente responde `session/new` com `auth_required` (código `-32000`) e anuncia os métodos em `authMethods`, na resposta do `initialize`.
2. Clique no método (ou use **Autenticar agente ACP** na command palette, que escolhe o primeiro método). O app chama `authenticate` e o próprio agente conduz o login, em geral abrindo o navegador. Há até 5 minutos para concluir.
3. Com o login feito, o app cria a sessão de novo e o painel chega a Ready.
4. Se o login falhar, o erro aparece no transcript e o cartão volta com os mesmos métodos. **Disconnect** cancela a espera a qualquer momento.

Métodos do tipo `terminal` (o agente precisa rodar num console interativo) não são oferecidos: faça o login pelo terminal e conecte de novo. As mensagens são as mesmas no Desktop e na CLI Web: o evento `authRequired` e o comando `authenticate`.

## Instalação em segundo plano

- O download de um agente não bloqueia o app: na CLI Web ele roda numa tarefa própria (edições do canvas seguem sendo gravadas) e, no Desktop, o fim de uma instalação antiga é ignorado se você já conectou outro agente.
- **Stop** (ou a ação "Parar agente ACP" da paleta) cancela o download em andamento: o arquivo parcial (`<versão>.partial`) é apagado e o painel volta a Disconnected.
- **Try again** repete a última ação de conexão, inclusive a instalação. Se a conexão com a CLI Web cair, o painel mostra Disconnected e os comandos feitos sem conexão mostram um erro em vez de ficarem parados.
- Com `dbml run --public-demo` o painel de agente não aparece.

## Active Schema Context & Live Canvas Sync

- Prompts submitted from the Agent Panel automatically attach the active `.dbml` file path, currently selected table, and active `dbml-analysis` diagnostics.
- When an agent writes changes to the active `.dbml` file via ACP `fs/write_text_file`, edits flow through the host editor buffer (Desktop `EditorState::replace_all`, VS Code `WorkspaceEdit`, or CLI `notify` watcher), preserving undo history (`Ctrl+Z`) and updating the visual canvas live.

## Security Guardrails

1. **Workspace Containment:** All `fs/read_text_file` and `fs/write_text_file` paths are canonicalized against the active workspace root. Parent-directory traversal (`..`) and symlinks escaping the workspace are rejected.
2. **Sidecar Protection:** Access to any `.layout.json` sidecar file is unconditionally blocked so agents can only modify strict DBML.
3. **Explicit Permission Approval:** Every ACP `session/request_permission` request is surfaced inline in the Agent Panel with explicit option buttons and a **Deny** button. Pending requests are automatically cancelled on disconnect.
4. **Restricted Modes:** ACP execution is disabled in `dbml run --public-demo`, in untrusted VS Code workspaces, and in browser-only VS Code web hosts (`vscode.dev`).
