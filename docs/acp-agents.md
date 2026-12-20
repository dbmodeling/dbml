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
- **VS Code Extension**: sem configuração própria. O comando de cada agente vem da lista que o núcleo Rust descobre (registry ACP e agentes instalados); a extensão só envia o `id` escolhido na view. As configurações antigas `dbmodeling.acpCommand` e `dbmodeling.acpArgs` foram removidas (ver a seção "VS Code").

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

## VS Code

A extensão não tem cliente ACP próprio em TypeScript (ADR 0015). O mesmo núcleo Rust (`crates/acp-client`) roda num processo filho, `dbml acp-bridge --root <pasta>`, e a extensão só desenha a view nativa **Agente** (barra lateral DB Modeling) e traduz as mensagens.

- **Comandos** (paleta, só com o host Node): `Agente: mostrar a view do agente`, `Agente: conectar agente`, `Agente: cancelar a resposta do agente`, `Agente: desconectar agente` e `Agente: autenticar agente`.
- **Binário `dbml`**: o `.vsix` é um só para todas as plataformas e não leva o executável. A extensão usa o `dbml` do `PATH` (instalado com o Desktop); se não achar, a view avisa e nenhum processo é iniciado. Ela ainda procura antes um `bin/<plataforma>-<arquitetura>/dbml[.exe]` dentro da extensão, que o release não gera. A configuração `dbmodeling.cliPath` **não** é usada aqui, de propósito (é um executável escolhido pelo usuário).
- **Desenvolvimento**: `cargo build -p dbml-cli` e coloque `target/debug` no `PATH` antes de abrir o VS Code (ou `./scripts/sync-build.sh --package` para gerar o `.vsix` da sua máquina em `target/vsix/`).
- **Escritas do agente**: a ponte pede o conteúdo ao host (`fsRead`) e entrega a escrita (`fsWrite`); a extensão aplica num `WorkspaceEdit` do buffer aberto, então `Ctrl+Z` desfaz. Arquivo fechado: a extensão responde `handled: false` e a ponte grava no disco com a mesma proteção de caminho do Desktop.
- **Segurança**: só em workspace confiável e fora de hosts web (`vscode.dev`). O processo é iniciado sem shell (`shell: false`); o comando do agente vem da lista do núcleo, nunca da view; a stderr da ponte vai para o canal de log "DB Modeling: Agente"; o processo termina quando o último editor fecha.
- **Ainda não há na view do VS Code**: seletores de modo/configuração do agente, histórico de sessões salvas e renderização Markdown das respostas (texto simples).

### Protocolo da ponte (stdio, uma linha JSON por mensagem)

- **stdin (extensão para a ponte):** os mesmos `AgentCommand` do WebSocket da CLI (`listAgents`, `connect`, `installAndConnect`, `sendPrompt`, `resolvePermission`, `authenticate`, `cancelTurn`, `disconnect`) e as respostas `{"type":"fsReadResult","id":N,"content":"..."|null}` e `{"type":"fsWriteResult","id":N,"handled":true|false}` (com `error` opcional).
- **stdout (ponte para a extensão):** os mesmos `AgentEvent` do WebSocket, mais os pedidos `{"type":"fsRead","id":N,"path":"..."}` e `{"type":"fsWrite","id":N,"path":"...","content":"..."}`.
- **stderr:** só diagnóstico. **EOF no stdin** encerra o agente e o processo.

## Active Schema Context & Live Canvas Sync

- Prompts submitted from the Agent Panel automatically attach the active `.dbml` file path, currently selected table, and active `dbml-analysis` diagnostics.
- When an agent writes changes to the active `.dbml` file via ACP `fs/write_text_file`, edits flow through the host editor buffer (Desktop `EditorState::replace_all`, VS Code `WorkspaceEdit`, or CLI `notify` watcher), preserving undo history (`Ctrl+Z`) and updating the visual canvas live.

## Security Guardrails

1. **Workspace Containment:** All `fs/read_text_file` and `fs/write_text_file` paths are canonicalized against the active workspace root. Parent-directory traversal (`..`) and symlinks escaping the workspace are rejected.
2. **Sidecar Protection:** Access to any `.layout.json` sidecar file is unconditionally blocked so agents can only modify strict DBML.
3. **Explicit Permission Approval:** Every ACP `session/request_permission` request is surfaced inline in the Agent Panel with explicit option buttons and a **Deny** button. Pending requests are automatically cancelled on disconnect.
4. **Restricted Modes:** ACP execution is disabled in `dbml run --public-demo`, in untrusted VS Code workspaces, and in browser-only VS Code web hosts (`vscode.dev`).
