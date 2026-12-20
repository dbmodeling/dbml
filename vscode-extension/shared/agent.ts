/**
 * Contrato do agente ACP na extensão (ADR 0015): os mesmos `AgentCommand`/`AgentEvent` que o
 * Desktop e a CLI Web trocam com o `acp-client`, mais as mensagens entre a view nativa e o host e o
 * redutor que o host e a view compartilham. Sem `vscode` e sem DOM: roda nos dois lados e em testes.
 *
 * A fonte dos formatos é `crates/acp-client/src/protocol.rs`; este arquivo só tipa o que a extensão usa.
 */

/** Teto de mensagens guardadas no transcript (igual ao painel do Desktop e da Web). */
export const AGENT_MAX_MESSAGES = 200;

export const CONNECTION_STATE = {
  DISCONNECTED: 'disconnected',
  CONNECTING: 'connecting',
  READY: 'ready',
  BUSY: 'busy',
} as const;
export type ConnectionState = (typeof CONNECTION_STATE)[keyof typeof CONNECTION_STATE];

/** `type` dos eventos que o `acp-bridge` escreve no stdout. */
export const AGENT_EVENT = {
  STATE_CHANGED: 'stateChanged',
  TEXT_DELTA: 'textDelta',
  THOUGHT_DELTA: 'thoughtDelta',
  TOOL_CALL_UPDATED: 'toolCallUpdated',
  PLAN: 'plan',
  COMMANDS: 'commands',
  PERMISSION_REQUESTED: 'permissionRequested',
  AUTH_REQUIRED: 'authRequired',
  CONTEXT_NOT_RESTORED: 'contextNotRestored',
  TURN_COMPLETED: 'turnCompleted',
  MODES_UPDATED: 'modesUpdated',
  CONFIG_OPTIONS_UPDATED: 'configOptionsUpdated',
  AGENTS_UPDATED: 'agentsUpdated',
  INSTALL_PROGRESS: 'installProgress',
  ERROR: 'error',
} as const;

/** `type` dos comandos que a extensão escreve no stdin do `acp-bridge`. */
export const AGENT_COMMAND = {
  CONNECT: 'connect',
  DISCONNECT: 'disconnect',
  SEND_PROMPT: 'sendPrompt',
  CANCEL_TURN: 'cancelTurn',
  LIST_AGENTS: 'listAgents',
  INSTALL_AND_CONNECT: 'installAndConnect',
  AUTHENTICATE: 'authenticate',
  RESOLVE_PERMISSION: 'resolvePermission',
} as const;

/** Pedidos de arquivo que o `acp-bridge` faz à extensão (stdout) e as respostas dela (stdin). */
export const BRIDGE_FS = {
  READ: 'fsRead',
  WRITE: 'fsWrite',
  READ_RESULT: 'fsReadResult',
  WRITE_RESULT: 'fsWriteResult',
} as const;

export interface AgentProfile {
  id?: string;
  label: string;
  command: string;
  args: string[];
  env?: Record<string, string>;
}

export interface DiscoveredAgent {
  id: string;
  label: string;
  command: string;
  args: string[];
  installed: boolean;
  source: string;
  version?: string;
  downloadUrl?: string;
  sha256?: string;
  env?: Record<string, string>;
}

export interface SchemaDiagnostic {
  severity: string;
  message: string;
  line?: number;
}

export interface SchemaContext {
  dbmlPath?: string;
  selectedTable?: string;
  diagnostics?: SchemaDiagnostic[];
}

export type PermissionDecision = { outcome: 'selected'; optionId: string } | { outcome: 'cancelled' };

export interface PermissionOption {
  optionId: string;
  name: string;
  kind: string;
}

export interface AuthMethod {
  id: string;
  name: string;
  description?: string;
}

export interface PlanEntry {
  content: string;
  status: string;
}

export interface SlashCommand {
  name: string;
  description: string;
}

export interface ToolDiff {
  path: string;
  oldText?: string;
  newText: string;
}

export interface InstallProgress {
  agentId: string;
  label: string;
  stage: string;
  downloadedBytes: number;
  totalBytes?: number;
}

export type AgentCommand =
  | { type: typeof AGENT_COMMAND.CONNECT; profile: AgentProfile }
  | { type: typeof AGENT_COMMAND.DISCONNECT }
  | { type: typeof AGENT_COMMAND.SEND_PROMPT; text: string; context?: SchemaContext }
  | { type: typeof AGENT_COMMAND.CANCEL_TURN }
  | { type: typeof AGENT_COMMAND.LIST_AGENTS }
  | { type: typeof AGENT_COMMAND.INSTALL_AND_CONNECT; agent: DiscoveredAgent }
  | { type: typeof AGENT_COMMAND.AUTHENTICATE; methodId: string }
  | { type: typeof AGENT_COMMAND.RESOLVE_PERMISSION; requestId: string; decision: PermissionDecision };

export type AgentEvent =
  | { type: typeof AGENT_EVENT.STATE_CHANGED; state: ConnectionState; sessionId?: string; agentName?: string }
  | { type: typeof AGENT_EVENT.TEXT_DELTA; text: string }
  | { type: typeof AGENT_EVENT.THOUGHT_DELTA; text: string }
  | { type: typeof AGENT_EVENT.TOOL_CALL_UPDATED; toolCallId: string; title: string; status: string; diffs?: ToolDiff[] }
  | { type: typeof AGENT_EVENT.PLAN; entries: PlanEntry[] }
  | { type: typeof AGENT_EVENT.COMMANDS; list: SlashCommand[] }
  | { type: typeof AGENT_EVENT.PERMISSION_REQUESTED; requestId: string; title: string; options: PermissionOption[] }
  | { type: typeof AGENT_EVENT.AUTH_REQUIRED; methods: AuthMethod[] }
  | { type: typeof AGENT_EVENT.CONTEXT_NOT_RESTORED }
  | { type: typeof AGENT_EVENT.TURN_COMPLETED; stopReason: string }
  | { type: typeof AGENT_EVENT.MODES_UPDATED }
  | { type: typeof AGENT_EVENT.CONFIG_OPTIONS_UPDATED }
  | { type: typeof AGENT_EVENT.AGENTS_UPDATED; agents: DiscoveredAgent[]; warnings?: string[] }
  | ({ type: typeof AGENT_EVENT.INSTALL_PROGRESS } & InstallProgress)
  | { type: typeof AGENT_EVENT.ERROR; message: string };

/** Pedido de arquivo do agente (stdout do bridge). */
export type BridgeFsRequest =
  | { type: typeof BRIDGE_FS.READ; id: number; path: string }
  | { type: typeof BRIDGE_FS.WRITE; id: number; path: string; content: string };

/** Resposta da extensão a um [`BridgeFsRequest`] (stdin do bridge). */
export type BridgeFsReply =
  | { type: typeof BRIDGE_FS.READ_RESULT; id: number; content: string | null; error?: string }
  | { type: typeof BRIDGE_FS.WRITE_RESULT; id: number; handled: boolean; error?: string };

// ---- Estado da view (redutor compartilhado entre o host e o webview) ----

/** Por que a view pode não conseguir iniciar um agente (a spec `acp/vscode`). */
export const AGENT_HOST_STATUS = {
  OK: 'ok',
  UNTRUSTED: 'untrusted',
  NO_BINARY: 'noBinary',
  NO_DOCUMENT: 'noDocument',
} as const;
export type AgentHostStatus = (typeof AGENT_HOST_STATUS)[keyof typeof AGENT_HOST_STATUS];

export const CHAT_ROLE = { USER: 'user', ASSISTANT: 'assistant', THOUGHT: 'thought', TOOL: 'tool', ERROR: 'error', NOTICE: 'notice' } as const;
export type ChatRole = (typeof CHAT_ROLE)[keyof typeof CHAT_ROLE];

/** Chave do aviso (o texto sai do i18n da view); `contextNotRestored` vem do núcleo (19.3). */
export const NOTICE = { CONTEXT_NOT_RESTORED: 'contextNotRestored' } as const;

export interface ChatEntry {
  role: ChatRole;
  /** `notice`: chave de [`NOTICE`]; nos outros, o texto. */
  text: string;
  toolCallId?: string;
  toolStatus?: string;
}

export interface PendingPermission {
  requestId: string;
  title: string;
  options: PermissionOption[];
}

export interface AgentViewState {
  host: AgentHostStatus;
  connection: ConnectionState;
  agentName?: string;
  agents: DiscoveredAgent[];
  warnings: string[];
  installProgress?: InstallProgress;
  messages: ChatEntry[];
  pendingPermissions: PendingPermission[];
  pendingAuth: AuthMethod[];
  plan: PlanEntry[];
  commands: SlashCommand[];
  /** Diffs por id de ferramenta; só da sessão ao vivo. */
  toolDiffs: Record<string, ToolDiff[]>;
}

/** Ações que mudam o estado: os eventos do bridge e os dois fatos que só o host conhece. */
export type AgentAction =
  | AgentEvent
  | { type: 'userPrompt'; text: string }
  | { type: 'permissionResolved'; requestId: string }
  | { type: 'hostStatus'; status: AgentHostStatus };

export function createAgentViewState(host: AgentHostStatus = AGENT_HOST_STATUS.OK): AgentViewState {
  return {
    host,
    connection: CONNECTION_STATE.DISCONNECTED,
    agents: [],
    warnings: [],
    messages: [],
    pendingPermissions: [],
    pendingAuth: [],
    plan: [],
    commands: [],
    toolDiffs: {},
  };
}

function push(state: AgentViewState, entry: ChatEntry): void {
  if (state.messages.length >= AGENT_MAX_MESSAGES) state.messages.shift();
  state.messages.push(entry);
}

function appendText(state: AgentViewState, role: typeof CHAT_ROLE.ASSISTANT | typeof CHAT_ROLE.THOUGHT, text: string): void {
  const last = state.messages[state.messages.length - 1];
  if (last?.role === role) last.text += text;
  else push(state, { role, text });
}

/** Aplica uma ação no estado (muta; o chamador é dono do objeto). */
export function applyAgentAction(state: AgentViewState, action: AgentAction): void {
  switch (action.type) {
    case 'hostStatus':
      state.host = action.status;
      break;
    case 'userPrompt':
      push(state, { role: CHAT_ROLE.USER, text: action.text });
      break;
    case 'permissionResolved':
      state.pendingPermissions = state.pendingPermissions.filter((p) => p.requestId !== action.requestId);
      break;
    case AGENT_EVENT.STATE_CHANGED:
      state.connection = action.state;
      state.agentName = action.agentName;
      // Conexão nova ou fim dela: nada do agente anterior sobrevive.
      if (action.state === CONNECTION_STATE.DISCONNECTED || action.state === CONNECTION_STATE.CONNECTING) {
        state.pendingPermissions = [];
        state.pendingAuth = [];
        state.plan = [];
        state.commands = [];
        state.toolDiffs = {};
        if (action.state === CONNECTION_STATE.DISCONNECTED) state.installProgress = undefined;
      } else if (action.state === CONNECTION_STATE.READY) {
        state.pendingAuth = [];
        state.installProgress = undefined;
      }
      break;
    case AGENT_EVENT.TEXT_DELTA:
      appendText(state, CHAT_ROLE.ASSISTANT, action.text);
      break;
    case AGENT_EVENT.THOUGHT_DELTA:
      appendText(state, CHAT_ROLE.THOUGHT, action.text);
      break;
    case AGENT_EVENT.TOOL_CALL_UPDATED: {
      // Atualização sem conteúdo não apaga o diff já recebido.
      if (action.diffs && action.diffs.length > 0) state.toolDiffs[action.toolCallId] = action.diffs;
      const known = [...state.messages].reverse().find((m) => m.role === CHAT_ROLE.TOOL && m.toolCallId === action.toolCallId);
      if (known) {
        if (action.title) known.text = action.title;
        if (action.status) known.toolStatus = action.status;
      } else {
        push(state, { role: CHAT_ROLE.TOOL, text: action.title, toolCallId: action.toolCallId, toolStatus: action.status });
      }
      break;
    }
    case AGENT_EVENT.PLAN:
      state.plan = action.entries;
      break;
    case AGENT_EVENT.COMMANDS:
      state.commands = action.list;
      break;
    case AGENT_EVENT.PERMISSION_REQUESTED:
      state.pendingPermissions.push({ requestId: action.requestId, title: action.title, options: action.options });
      break;
    case AGENT_EVENT.AUTH_REQUIRED:
      state.pendingAuth = action.methods;
      break;
    case AGENT_EVENT.CONTEXT_NOT_RESTORED:
      push(state, { role: CHAT_ROLE.NOTICE, text: NOTICE.CONTEXT_NOT_RESTORED });
      break;
    case AGENT_EVENT.TURN_COMPLETED:
      // Fim do turno: nenhum pedido continua pendente (inclusive os cancelados pelo núcleo).
      state.pendingPermissions = [];
      break;
    case AGENT_EVENT.AGENTS_UPDATED:
      state.agents = action.agents;
      state.warnings = action.warnings ?? [];
      break;
    case AGENT_EVENT.INSTALL_PROGRESS:
      state.installProgress = {
        agentId: action.agentId,
        label: action.label,
        stage: action.stage,
        downloadedBytes: action.downloadedBytes,
        totalBytes: action.totalBytes,
      };
      break;
    case AGENT_EVENT.ERROR:
      state.installProgress = undefined;
      push(state, { role: CHAT_ROLE.ERROR, text: action.message });
      break;
    default:
      break;
  }
}

/** Resposta de "Negar": a opção de rejeição que o agente ofereceu (uma vez; na falta dela, sempre). */
export const DENY_KINDS: readonly string[] = ['reject_once', 'reject_always'];

export function denyDecision(options: readonly PermissionOption[]): PermissionDecision {
  for (const kind of DENY_KINDS) {
    const option = options.find((o) => o.kind === kind);
    if (option) return { outcome: 'selected', optionId: option.optionId };
  }
  return { outcome: 'cancelled' };
}

/** Linhas adicionadas e removidas por um diff, comparando as linhas dos dois textos como multiconjuntos. */
export function diffLineCounts(diff: ToolDiff): { added: number; removed: number } {
  const pool = new Map<string, number>();
  const lines = (text: string): string[] => (text === '' ? [] : text.replace(/\r?\n$/, '').split(/\r?\n/));
  for (const line of lines(diff.oldText ?? '')) pool.set(line, (pool.get(line) ?? 0) + 1);
  let added = 0;
  for (const line of lines(diff.newText)) {
    const left = pool.get(line) ?? 0;
    if (left > 0) pool.set(line, left - 1);
    else added++;
  }
  let removed = 0;
  for (const left of pool.values()) removed += left;
  return { added, removed };
}

// ---- Mensagens entre a view e o host ----

export const AGENT_VIEW_COMMAND = {
  READY: 'ready',
  REFRESH_AGENTS: 'refreshAgents',
  CONNECT: 'connect',
  DISCONNECT: 'disconnect',
  SEND_PROMPT: 'sendPrompt',
  CANCEL_TURN: 'cancelTurn',
  AUTHENTICATE: 'authenticate',
  RESOLVE_PERMISSION: 'resolvePermission',
} as const;

/** View -> host. A view só nomeia o agente pelo `id`: o comando a executar sai da lista do núcleo. */
export type AgentViewToHost =
  | { command: typeof AGENT_VIEW_COMMAND.READY }
  | { command: typeof AGENT_VIEW_COMMAND.REFRESH_AGENTS }
  | { command: typeof AGENT_VIEW_COMMAND.CONNECT; agentId: string }
  | { command: typeof AGENT_VIEW_COMMAND.DISCONNECT }
  | { command: typeof AGENT_VIEW_COMMAND.SEND_PROMPT; text: string }
  | { command: typeof AGENT_VIEW_COMMAND.CANCEL_TURN }
  | { command: typeof AGENT_VIEW_COMMAND.AUTHENTICATE; methodId: string }
  | { command: typeof AGENT_VIEW_COMMAND.RESOLVE_PERMISSION; requestId: string; decision: PermissionDecision };

export const AGENT_HOST_MESSAGE = { SNAPSHOT: 'snapshot', ACTION: 'action' } as const;

/** Host -> view. */
export type HostToAgentView =
  | { type: typeof AGENT_HOST_MESSAGE.SNAPSHOT; state: AgentViewState }
  | { type: typeof AGENT_HOST_MESSAGE.ACTION; action: AgentAction };

const isRecord = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null;
const isText = (value: unknown): value is string => typeof value === 'string';

function parseDecision(value: unknown): PermissionDecision | undefined {
  if (!isRecord(value)) return undefined;
  if (value.outcome === 'cancelled') return { outcome: 'cancelled' };
  if (value.outcome === 'selected' && isText(value.optionId)) return { outcome: 'selected', optionId: value.optionId };
  return undefined;
}

/**
 * Valida uma mensagem vinda do webview (fronteira de confiança: o webview roda HTML do agente).
 * Qualquer campo que não seja o de cada comando é descartado; em particular, nenhum comando
 * executável atravessa esta fronteira.
 */
export function parseAgentViewMessage(raw: unknown): AgentViewToHost | undefined {
  if (!isRecord(raw)) return undefined;
  switch (raw.command) {
    case AGENT_VIEW_COMMAND.READY:
    case AGENT_VIEW_COMMAND.REFRESH_AGENTS:
    case AGENT_VIEW_COMMAND.DISCONNECT:
    case AGENT_VIEW_COMMAND.CANCEL_TURN:
      return { command: raw.command };
    case AGENT_VIEW_COMMAND.CONNECT:
      return isText(raw.agentId) ? { command: raw.command, agentId: raw.agentId } : undefined;
    case AGENT_VIEW_COMMAND.SEND_PROMPT:
      return isText(raw.text) ? { command: raw.command, text: raw.text } : undefined;
    case AGENT_VIEW_COMMAND.AUTHENTICATE:
      return isText(raw.methodId) ? { command: raw.command, methodId: raw.methodId } : undefined;
    case AGENT_VIEW_COMMAND.RESOLVE_PERMISSION: {
      const decision = parseDecision(raw.decision);
      return isText(raw.requestId) && decision ? { command: raw.command, requestId: raw.requestId, decision } : undefined;
    }
    default:
      return undefined;
  }
}
