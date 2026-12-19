/**
 * Shared ACP (Agent Client Protocol) command/event contract and UI state reducer
 * for `packages/canvas-web` (used by both CLI Web and VS Code Extension).
 */

import { ACP_MAX_MESSAGES } from './constants';

export interface AgentProfile {
  label: string;
  command: string;
  args: string[];
  /** Variáveis de ambiente que o agente exige para falar ACP (ausente em perfis antigos). */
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
  selectedGroup?: string;
  diagnostics?: SchemaDiagnostic[];
}

export type AcpConnectionState = 'disconnected' | 'connecting' | 'ready' | 'busy';

export interface PermissionOptionDto {
  optionId: string;
  name: string;
  kind: string;
}

export type PermissionDecision =
  | { outcome: 'selected'; optionId: string }
  | { outcome: 'cancelled' };

/** Método de login oferecido pelo agente (`authMethods` do `initialize`). */
export interface AuthMethodDto {
  id: string;
  name: string;
  description?: string;
}

export interface SessionModeDto {
  id: string;
  name: string;
  description?: string;
}

export interface ConfigChoiceDto {
  value: string;
  name: string;
}

export interface ConfigOptionDto {
  id: string;
  name: string;
  category?: string;
  currentValue: string;
  choices: ConfigChoiceDto[];
}

export interface DiscoveredAgent {
  id: string;
  label: string;
  command: string;
  args: string[];
  installed?: boolean;
  source?: string;
  version?: string;
  downloadUrl?: string;
  sha256?: string;
  env?: Record<string, string>;
}

export interface InstallProgressDto {
  agentId: string;
  label: string;
  stage: string;
  downloadedBytes: number;
  totalBytes?: number;
}

export const BUILTIN_EXTERNAL_AGENTS: readonly DiscoveredAgent[] = [
  { id: 'claude-agent', label: 'Claude Agent', command: 'claude-code-acp', args: [] },
  { id: 'codex', label: 'Codex', command: 'codex-acp', args: [] },
  { id: 'gemini', label: 'Gemini CLI', command: 'gemini', args: ['--experimental-acp'] },
  { id: 'google-antigravity', label: 'Google Antigravity', command: 'agy', args: ['acp'] },
  { id: 'amp', label: 'Amp', command: 'amp', args: ['--acp'] },
  { id: 'cline', label: 'Cline', command: 'cline', args: ['--acp'] },
  { id: 'opencode', label: 'OpenCode', command: 'opencode', args: ['acp'] },
  { id: 'pi-acp', label: 'pi ACP', command: 'pi-acp', args: [] },
];

export type AgentCommand =
  | { type: 'connect'; profile: AgentProfile }
  | { type: 'disconnect' }
  | { type: 'sendPrompt'; text: string; context?: SchemaContext }
  | { type: 'cancelTurn' }
  | { type: 'setMode'; modeId: string }
  | { type: 'setConfigOption'; configId: string; value: string }
  | { type: 'listAgents' }
  | { type: 'installAndConnect'; agent: DiscoveredAgent }
  | { type: 'authenticate'; methodId: string }
  | { type: 'resolvePermission'; requestId: string; decision: PermissionDecision };

export type AgentEvent =
  | {
      type: 'stateChanged';
      state: AcpConnectionState;
      sessionId?: string;
      agentName?: string;
    }
  | { type: 'textDelta'; text: string }
  | { type: 'thoughtDelta'; text: string }
  | { type: 'toolCallUpdated'; toolCallId: string; title: string; status: string }
  | {
      type: 'permissionRequested';
      requestId: string;
      title: string;
      options: PermissionOptionDto[];
    }
  | { type: 'authRequired'; methods: AuthMethodDto[] }
  | { type: 'turnCompleted'; stopReason: string }
  | { type: 'modesUpdated'; currentModeId: string; modes: SessionModeDto[] }
  | { type: 'configOptionsUpdated'; options: ConfigOptionDto[] }
  | { type: 'agentsUpdated'; agents: DiscoveredAgent[] }
  | { type: 'installProgress'; agentId: string; label: string; stage: string; downloadedBytes: number; totalBytes?: number }
  | { type: 'error'; message: string };

export interface AcpChatEntry {
  role: 'user' | 'assistant' | 'thought' | 'tool' | 'error';
  text: string;
  toolCallId?: string;
  toolStatus?: string;
}

export interface AcpPendingPermission {
  requestId: string;
  title: string;
  options: PermissionOptionDto[];
  resolved: boolean;
}

export interface AcpPanelState {
  state: AcpConnectionState;
  sessionId?: string;
  agentName?: string;
  agents: DiscoveredAgent[];
  installProgress?: InstallProgressDto;
  modes: SessionModeDto[];
  currentModeId?: string;
  configOptions: ConfigOptionDto[];
  messages: AcpChatEntry[];
  pendingPermissions: AcpPendingPermission[];
  /** Métodos de login oferecidos; vazio quando nenhum login espera o usuário. */
  pendingAuth: AuthMethodDto[];
  lastError?: string;
}

export function createAcpPanelState(): AcpPanelState {
  return {
    state: 'disconnected',
    agents: BUILTIN_EXTERNAL_AGENTS.map((a) => ({ ...a, args: [...a.args] })),
    modes: [],
    configOptions: [],
    messages: [],
    pendingPermissions: [],
    pendingAuth: [],
  };
}

export function parseAgentProfile(command: string, argsRaw: string, label = ''): AgentProfile {
  const args = argsRaw
    .trim()
    .split(/\s+/)
    .filter((token) => token.length > 0);
  return {
    label: label.trim(),
    command: command.trim(),
    args,
  };
}

export function pushAcpEntry(panel: AcpPanelState, entry: AcpChatEntry): void {
  if (panel.messages.length >= ACP_MAX_MESSAGES) {
    panel.messages.shift();
  }
  panel.messages.push(entry);
}

export function applyAcpEvent(panel: AcpPanelState, event: AgentEvent): void {
  switch (event.type) {
    case 'stateChanged':
      panel.state = event.state;
      panel.sessionId = event.sessionId;
      panel.agentName = event.agentName;
      // conexão nova ou fim dela: nada do agente anterior sobrevive (os ids de permissão recomeçam em perm-1)
      if (event.state === 'disconnected' || event.state === 'connecting') {
        panel.pendingPermissions = [];
        panel.pendingAuth = [];
        panel.modes = [];
        panel.currentModeId = undefined;
        panel.configOptions = [];
        if (event.state === 'disconnected') panel.installProgress = undefined;
      } else if (event.state === 'ready') {
        panel.pendingAuth = [];
        panel.installProgress = undefined;
      }
      break;
    case 'textDelta': {
      const last = panel.messages[panel.messages.length - 1];
      if (last && last.role === 'assistant') {
        last.text += event.text;
      } else {
        pushAcpEntry(panel, { role: 'assistant', text: event.text });
      }
      break;
    }
    case 'thoughtDelta': {
      const last = panel.messages[panel.messages.length - 1];
      if (last && last.role === 'thought') {
        last.text += event.text;
      } else {
        pushAcpEntry(panel, { role: 'thought', text: event.text });
      }
      break;
    }
    case 'toolCallUpdated': {
      for (let i = panel.messages.length - 1; i >= 0; i--) {
        const entry = panel.messages[i];
        if (entry.role === 'tool' && entry.toolCallId === event.toolCallId) {
          if (event.title) entry.text = event.title;
          if (event.status) entry.toolStatus = event.status;
          return;
        }
      }
      pushAcpEntry(panel, {
        role: 'tool',
        text: event.title,
        toolCallId: event.toolCallId,
        toolStatus: event.status,
      });
      break;
    }
    case 'permissionRequested':
      panel.pendingPermissions.push({
        requestId: event.requestId,
        title: event.title,
        options: event.options,
        resolved: false,
      });
      break;
    case 'authRequired':
      panel.pendingAuth = event.methods;
      break;
    case 'turnCompleted':
      // fim do turno: nenhum pedido continua pendente (inclusive os cancelados pelo núcleo)
      panel.pendingPermissions = [];
      break;
    case 'modesUpdated':
      panel.currentModeId = event.currentModeId;
      if (event.modes && event.modes.length > 0) {
        panel.modes = event.modes;
      }
      break;
    case 'configOptionsUpdated':
      panel.configOptions = event.options;
      break;
    case 'agentsUpdated':
      if (event.agents.length > 0) {
        panel.agents = event.agents;
      }
      break;
    case 'installProgress':
      panel.installProgress = {
        agentId: event.agentId,
        label: event.label,
        stage: event.stage,
        downloadedBytes: event.downloadedBytes,
        totalBytes: event.totalBytes,
      };
      break;
    case 'error':
      panel.installProgress = undefined;
      panel.lastError = event.message;
      pushAcpEntry(panel, { role: 'error', text: event.message });
      break;
  }
}

/**
 * Agentes visíveis na lista (mesma regra de `filter_agents` em `crates/acp-client`): a busca olha
 * o catálogo inteiro; sem busca, só os instalados, a menos que `showAll` ou não haja nenhum.
 */
export function filterAgents(agents: DiscoveredAgent[], query: string, showAll: boolean): DiscoveredAgent[] {
  const q = query.trim().toLowerCase();
  if (q) return agents.filter((a) => a.label.toLowerCase().includes(q) || a.id.toLowerCase().includes(q));
  return showAll || !agents.some((a) => a.installed) ? agents : agents.filter((a) => a.installed);
}
