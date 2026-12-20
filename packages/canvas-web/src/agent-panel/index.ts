/**
 * Zed-style collapsible Web Agent Panel for ACP (Agent Client Protocol),
 * with persisted sessions (resume & delete), live ACP Registry discovery,
 * 1-click Download/Use + progress bar, and native Mode/Model selectors.
 *
 * `AgentPanelController` guarda o estado e fala com o host; delega persistência a
 * `AgentSessionStore`, Markdown a `AgentMarkdownRenderer` e DOM/eventos a `AgentPanelView`.
 */

import {
  AcpPanelState,
  AgentCommand,
  AgentEvent,
  AgentProfile,
  BUILTIN_EXTERNAL_AGENTS,
  DiscoveredAgent,
  SchemaContext,
  applyAcpEvent,
  createAcpPanelState,
  denyDecision,
  filterAgents,
  parseAgentProfile,
  pushAcpEntry,
} from '../acp-protocol';
import {
  ACP_ELLIPSIS,
  ACP_MODE_PICKER_KEY,
  ACP_PANEL_ID,
  ACP_QUICK_PROMPTS,
  ACP_SESSION_TITLE_MAX,
  ACP_TEXT,
  ACP_THREAD_ID_PREFIX,
} from '../constants';
import { AgentPanelView, type AgentPanelActions, type AgentPanelViewModel } from './panel-view';
import { AgentSessionStore, type SavedWebSession } from './session-store';

export { AgentMarkdownRenderer } from './markdown-renderer';
export { AgentPanelView } from './panel-view';
export type { AgentPanelActions, AgentPanelViewModel } from './panel-view';
export { AgentSessionStore } from './session-store';
export type { SavedWebSession, StoredProfile } from './session-store';

export interface AgentPanelHost {
  sendCommand(command: AgentCommand): void;
  getSchemaContext(): SchemaContext;
  onClose?(): void;
}

type ConnectionAction = Extract<AgentCommand, { type: 'connect' | 'installAndConnect' }>;

const copyProfile = (p: AgentProfile): AgentProfile => ({ ...p, args: [...p.args] });

export class AgentPanelController implements AgentPanelActions {
  public open = false;
  public menuOpen = false;
  public sessionsOpen = false;
  public configOpen = false;
  private openPickerKey: string | null = null;
  private pickerQuery = '';
  private agentQuery = '';
  private showAllAgents = false;
  private refreshingAgents = false;
  public readonly state: AcpPanelState = createAcpPanelState();
  private readonly store = new AgentSessionStore();
  private activeThreadId: string | null = null;
  private activeProfile: AgentProfile | null = null;
  /** Id da sessão viva no agente; é salvo com a conversa para o `session/load` ao retomar. */
  private activeAgentSessionId: string | undefined;
  /** Última ação de conexão (conectar ou instalar e conectar): é o que "Try again" repete. */
  private lastConnection: ConnectionAction | null = null;
  private container: HTMLElement | null = null;
  private host: AgentPanelHost;
  private readonly view = new AgentPanelView(this);

  constructor(host: AgentPanelHost) {
    this.host = host;
  }

  /** Sessões salvas (mais recente primeiro). */
  public get savedSessions(): SavedWebSession[] {
    return this.store.sessions;
  }

  public set savedSessions(sessions: SavedWebSession[]) {
    this.store.sessions = sessions;
  }

  // ---- Ciclo de vida ------------------------------------------------------------------------

  public mount(container: HTMLElement): void {
    this.container = container;
    this.container.id = ACP_PANEL_ID;
    this.render();
  }

  public toggle(): void {
    this.open = !this.open;
    if (this.open) {
      this.requestAgents();
    } else {
      this.menuOpen = false;
      this.sessionsOpen = false;
    }
    this.renderAgentList();
  }

  public close(): void {
    this.open = false;
    this.menuOpen = false;
    this.sessionsOpen = false;
    this.render();
    this.host.onClose?.();
  }

  public handleEvent(event: AgentEvent): void {
    applyAcpEvent(this.state, event);
    if (event.type === 'agentsUpdated' || event.type === 'error') this.refreshingAgents = false;
    if (event.type === 'turnCompleted') {
      this.persistActiveSession();
    }
    // O agente pode ter aberto outra sessão no lugar da salva: o histórico guarda o id vivo.
    if (event.type === 'stateChanged' && event.state === 'ready' && event.sessionId && event.sessionId !== this.activeAgentSessionId) {
      this.activeAgentSessionId = event.sessionId;
      this.persistActiveSession();
    }
    this.render();
  }

  public render(): void {
    const el = this.container;
    if (!el) return;
    if (!this.open) {
      this.view.hide(el);
      return;
    }
    this.view.render(el, this.viewModel());
  }

  private viewModel(): AgentPanelViewModel {
    return {
      state: this.state,
      sessions: this.store.sessions,
      activeThreadId: this.activeThreadId,
      profile: this.store.profile,
      menuOpen: this.menuOpen,
      sessionsOpen: this.sessionsOpen,
      configOpen: this.configOpen,
      openPickerKey: this.openPickerKey,
      pickerQuery: this.pickerQuery,
      agentQuery: this.agentQuery,
      showAllAgents: this.showAllAgents,
      refreshingAgents: this.refreshingAgents,
      activeAgentLabel: this.activeProfile?.label ?? null,
      context: this.host.getSchemaContext(),
    };
  }

  // ---- Sessões ------------------------------------------------------------------------------

  private persistActiveSession(): void {
    if (!this.activeThreadId || !this.activeProfile) return;
    const firstUser = this.state.messages.find((m) => m.role === 'user');
    const rawTitle = firstUser?.text.split('\n')[0]?.trim() ?? '';
    const title =
      rawTitle.length > 0
        ? rawTitle.length > ACP_SESSION_TITLE_MAX
          ? `${rawTitle.slice(0, ACP_SESSION_TITLE_MAX)}${ACP_ELLIPSIS}`
          : rawTitle
        : ACP_TEXT.NEW_THREAD(this.activeProfile.label || this.activeProfile.command);

    this.store.upsert({
      id: this.activeThreadId,
      title,
      profile: copyProfile(this.activeProfile),
      updatedAt: Date.now(),
      messages: this.state.messages.filter((m) => m.role !== 'notice').map((m) => ({ ...m })),
      ...(this.activeAgentSessionId && { agentSessionId: this.activeAgentSessionId }),
      ...(this.activeProfile.id && { agentId: this.activeProfile.id }),
    });
  }

  public deleteSession(sessionId: string): void {
    this.store.delete(sessionId);
    if (this.activeThreadId === sessionId) {
      this.host.sendCommand({ type: 'disconnect' });
      this.state.messages = [];
      this.activeThreadId = null;
      this.activeProfile = null;
      this.activeAgentSessionId = undefined;
    }
    this.render();
  }

  public resumeSession(id: string | undefined): void {
    const saved = this.store.find(id);
    if (!saved) return;
    this.activeThreadId = saved.id;
    this.activeProfile = copyProfile(saved.profile);
    this.activeAgentSessionId = saved.agentSessionId;
    this.state.messages = saved.messages.map((m) => ({ ...m }));
    this.state.agentName = saved.profile.label || saved.profile.command;
    this.closeDrawers();
    this.startConnection({
      type: 'connect',
      profile: this.activeProfile,
      ...(saved.agentSessionId && { resumeSessionId: saved.agentSessionId }),
    });
    this.render();
  }

  private closeDrawers(): void {
    this.menuOpen = false;
    this.sessionsOpen = false;
    this.configOpen = false;
  }

  /** Abre uma thread nova (id por timestamp) para `profile`, zerando o transcript. */
  private startThread(profile: AgentProfile, agentName: string): void {
    this.activeThreadId = `${ACP_THREAD_ID_PREFIX}${Date.now()}`;
    this.activeProfile = copyProfile(profile);
    this.activeAgentSessionId = undefined;
    this.state.messages = [];
    this.state.agentName = agentName;
  }

  // ---- Conexão --------------------------------------------------------------------------------

  private connectProfile(profile: AgentProfile): void {
    if (!profile.command.trim()) {
      this.configOpen = true;
      this.render();
      return;
    }
    this.store.saveProfile({
      command: profile.command,
      args: profile.args.join(' '),
      label: profile.label,
    });
    this.startThread(profile, profile.label || profile.command);
    this.closeDrawers();
    this.persistActiveSession();
    this.startConnection({ type: 'connect', profile });
    this.render();
  }

  /** Envia a ação de conexão e a guarda para o "Try again"; instalar mostra o card de progresso já. */
  private startConnection(command: ConnectionAction): void {
    this.lastConnection = command;
    if (command.type === 'installAndConnect') {
      this.state.installProgress = {
        agentId: command.agent.id,
        label: command.agent.label,
        stage: ACP_TEXT.PREPARING_DOWNLOAD,
        downloadedBytes: 0,
      };
    }
    this.host.sendCommand(command);
  }

  /** Ao abrir/fechar, a lista volta a mostrar só os instalados, com a busca limpa e focada. */
  private renderAgentList(): void {
    this.showAllAgents = false;
    this.agentQuery = '';
    this.render();
    if (this.open && this.container) this.view.focusAgentSearch(this.container);
  }

  private requestAgents(): void {
    this.refreshingAgents = true;
    this.host.sendCommand({ type: 'listAgents' });
  }

  public refreshAgents(): void {
    this.requestAgents();
    this.render();
  }

  public setAgentQuery(query: string): void {
    this.agentQuery = query;
    this.render();
  }

  public toggleAllAgents(): void {
    this.showAllAgents = !this.showAllAgents;
    this.render();
  }

  public pickFirstAgent(): void {
    this.pickAgent(filterAgents(this.state.agents, this.agentQuery, this.showAllAgents)[0]?.id);
  }

  /** Repete a última ação de conexão (inclusive a instalação) sem perder a conversa. */
  public retry(): void {
    if (!this.lastConnection) {
      this.toggleMenu();
      return;
    }
    this.state.messages = this.state.messages.filter((m) => m.role !== 'error');
    this.startConnection(this.lastConnection);
    this.render();
  }

  public pickAgent(id: string | undefined): void {
    const found =
      this.state.agents.find((a) => a.id === id) ?? BUILTIN_EXTERNAL_AGENTS.find((a) => a.id === id);
    if (!found) return;
    const profile: AgentProfile = {
      id: found.id,
      label: found.label,
      command: found.command,
      args: [...found.args],
      ...(found.env && { env: { ...found.env } }),
    };
    if (found.installed) {
      this.connectProfile(profile);
    } else {
      this.installAndConnect(found, profile);
    }
  }

  private installAndConnect(found: DiscoveredAgent, profile: AgentProfile): void {
    this.closeDrawers();
    this.startThread(profile, found.label);
    this.persistActiveSession();
    this.startConnection({ type: 'installAndConnect', agent: found });
    this.render();
  }

  public saveConnect(command: string, args: string): void {
    this.connectProfile(parseAgentProfile(command, args, ''));
  }

  public disconnect(): void {
    this.host.sendCommand({ type: 'disconnect' });
  }

  // ---- Gavetas ------------------------------------------------------------------------------

  public toggleSessions(): void {
    this.sessionsOpen = !this.sessionsOpen;
    if (this.sessionsOpen) this.menuOpen = false;
    this.render();
  }

  public toggleMenu(): void {
    this.menuOpen = !this.menuOpen;
    if (this.menuOpen) {
      this.sessionsOpen = false;
      this.requestAgents();
    }
    this.renderAgentList();
  }

  public toggleConfig(): void {
    this.menuOpen = false;
    this.configOpen = !this.configOpen;
    this.render();
  }

  // ---- Prompt -------------------------------------------------------------------------------

  public isBusy(): boolean {
    return this.state.state === 'busy';
  }

  public sendPrompt(rawText: string): void {
    const text = rawText.trim();
    if (!text || this.isBusy()) return;
    pushAcpEntry(this.state, { role: 'user', text });
    this.persistActiveSession();
    const context = this.host.getSchemaContext();
    this.host.sendCommand({ type: 'sendPrompt', text, context });
    this.render();
  }

  public quickPrompt(index: number): void {
    const prompt = ACP_QUICK_PROMPTS[index];
    if (prompt) this.sendPrompt(prompt);
  }

  public cancel(): void {
    this.host.sendCommand({ type: 'cancelTurn' });
    // o núcleo responde `cancelled` aos pedidos pendentes; os cartões saem da tela já
    this.state.pendingPermissions = [];
    this.render();
  }

  // ---- Seletores (modo / config options) ----------------------------------------------------

  public togglePicker(key: string | null): boolean {
    this.openPickerKey = this.openPickerKey === key ? null : key;
    this.pickerQuery = '';
    this.render();
    return Boolean(this.openPickerKey);
  }

  public closePicker(): void {
    this.openPickerKey = null;
    this.pickerQuery = '';
    this.render();
  }

  public setPickerQuery(query: string): void {
    this.pickerQuery = query;
    this.render();
  }

  public pickValue(value: string | undefined): void {
    const key = this.openPickerKey;
    if (!value || !key) return;
    if (key === ACP_MODE_PICKER_KEY) {
      this.state.currentModeId = value;
      this.host.sendCommand({ type: 'setMode', modeId: value });
    } else {
      const opt = this.state.configOptions.find((o) => o.id === key);
      if (opt) opt.currentValue = value;
      this.host.sendCommand({ type: 'setConfigOption', configId: key, value });
    }
    this.closePicker();
  }

  // ---- Login --------------------------------------------------------------------------------

  /** Autentica com `methodId`; sem argumento (paleta) usa o primeiro método oferecido. */
  public authenticate(methodId?: string): void {
    const id = methodId ?? this.state.pendingAuth[0]?.id;
    if (!id) return;
    this.state.pendingAuth = [];
    this.host.sendCommand({ type: 'authenticate', methodId: id });
    this.render();
  }

  // ---- Permissões ---------------------------------------------------------------------------

  public resolvePermission(requestId: string, optionId: string | undefined): void {
    const perm = this.state.pendingPermissions.find((p) => p.requestId === requestId);
    if (perm) perm.resolved = true;
    const decision = optionId
      ? ({ outcome: 'selected', optionId } as const)
      : denyDecision(perm?.options ?? []);
    this.host.sendCommand({ type: 'resolvePermission', requestId, decision });
    this.render();
  }
}
