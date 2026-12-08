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

## Active Schema Context & Live Canvas Sync

- Prompts submitted from the Agent Panel automatically attach the active `.dbml` file path, currently selected table, and active `dbml-analysis` diagnostics.
- When an agent writes changes to the active `.dbml` file via ACP `fs/write_text_file`, edits flow through the host editor buffer (Desktop `EditorState::replace_all`, VS Code `WorkspaceEdit`, or CLI `notify` watcher), preserving undo history (`Ctrl+Z`) and updating the visual canvas live.

## Security Guardrails

1. **Workspace Containment:** All `fs/read_text_file` and `fs/write_text_file` paths are canonicalized against the active workspace root. Parent-directory traversal (`..`) and symlinks escaping the workspace are rejected.
2. **Sidecar Protection:** Access to any `.layout.json` sidecar file is unconditionally blocked so agents can only modify strict DBML.
3. **Explicit Permission Approval:** Every ACP `session/request_permission` request is surfaced inline in the Agent Panel with explicit option buttons and a **Deny** button. Pending requests are automatically cancelled on disconnect.
4. **Restricted Modes:** ACP execution is disabled in `dbml run --public-demo`, in untrusted VS Code workspaces, and in browser-only VS Code web hosts (`vscode.dev`).
