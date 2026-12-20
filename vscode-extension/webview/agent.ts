import {
  AGENT_HOST_MESSAGE,
  AGENT_HOST_STATUS,
  AGENT_VIEW_COMMAND,
  CHAT_ROLE,
  CONNECTION_STATE,
  NOTICE,
  applyAgentAction,
  createAgentViewState,
  denyDecision,
  diffLineCounts,
  type AgentViewState,
  type AgentViewToHost,
  type HostToAgentView,
  type ToolDiff,
} from '../shared/agent.js';
import { CLI_DOWNLOAD_URL } from '../shared/cli.js';
import { DIAGRAM_ROOT_ID } from '../shared/protocol.js';
import {
  AGENT_ACTION,
  AGENT_ATTR,
  AGENT_CLS,
  AGENT_KEY,
  AGENT_MESSAGE_CLASS_PREFIX,
  AGENT_METRICS,
  INPUT_ROWS,
  PLAN_GLYPH,
  PLAN_GLYPH_FALLBACK,
  SLASH,
} from './agent-constants.js';
import { agentTextFor, type AgentText } from './agent-i18n.js';
import { AGENT_STYLESHEET } from './agent-styles.js';
import { STYLE_TAG, WINDOW_MESSAGE_EVENT } from './constants.js';
import { installThemeTokens, type ThemeDocument } from './theme-tokens.js';

export interface AgentVsCodeApi {
  postMessage(message: AgentViewToHost): void;
}
export type AgentWindow = Pick<Window, 'addEventListener'>;

declare function acquireVsCodeApi(): AgentVsCodeApi;

const TAG = { LINK: 'a', DIV: 'div', BUTTON: 'button', SELECT: 'select', OPTION: 'option', TEXTAREA: 'textarea', SPAN: 'span' } as const;
const EVENT = { CLICK: 'click', INPUT: 'input', KEYDOWN: 'keydown', CHANGE: 'change' } as const;
const PATH_SEPARATOR = /[\\/]/;
const percent = (done: number, total: number): number => Math.min(100, Math.round((done / total) * 100));

/**
 * View nativa do agente ACP (ADR 0015): lista de agentes, transcript, plano, permissões, login e
 * composer. Não executa nada: só manda ao host o id do agente e as respostas do usuário; o comando
 * a rodar sai da lista que o núcleo descobriu. Os eventos chegam do host e passam pelo mesmo
 * redutor (`shared/agent.ts`) que o host usa.
 */
export class AgentApp {
  private state: AgentViewState = createAgentViewState();
  private readonly text: AgentText;
  private selectedAgentId: string | undefined;
  private readonly doc: Document;
  private readonly picker: HTMLSelectElement;
  private readonly connectButton: HTMLButtonElement;
  private readonly disconnectButton: HTMLButtonElement;
  private readonly refreshButton: HTMLButtonElement;
  private readonly status: HTMLElement;
  private readonly warnings: HTMLElement;
  private readonly banner: HTMLElement;
  private readonly plan: HTMLElement;
  private readonly transcript: HTMLElement;
  private readonly suggestions: HTMLElement;
  private readonly input: HTMLTextAreaElement;
  private readonly sendButton: HTMLButtonElement;
  private readonly cancelButton: HTMLButtonElement;

  constructor(
    private readonly root: HTMLElement,
    private readonly host: AgentVsCodeApi,
    private readonly win: AgentWindow
  ) {
    this.doc = root.ownerDocument;
    this.text = agentTextFor(this.doc.documentElement?.lang ?? '');
    this.picker = this.el(TAG.SELECT, AGENT_CLS.SELECT);
    this.connectButton = this.button(AGENT_ACTION.CONNECT, '', true);
    this.disconnectButton = this.button(AGENT_ACTION.DISCONNECT, this.text.DISCONNECT);
    this.refreshButton = this.button(AGENT_ACTION.REFRESH, this.text.REFRESH);
    this.status = this.el(TAG.DIV, AGENT_CLS.STATUS);
    this.warnings = this.el(TAG.DIV, AGENT_CLS.WARNING);
    this.banner = this.el(TAG.DIV, AGENT_CLS.BANNER);
    this.plan = this.el(TAG.DIV, AGENT_CLS.PLAN);
    this.transcript = this.el(TAG.DIV, AGENT_CLS.TRANSCRIPT);
    this.suggestions = this.el(TAG.DIV, AGENT_CLS.SUGGESTIONS);
    this.input = this.el(TAG.TEXTAREA, AGENT_CLS.INPUT);
    this.input.value = '';
    this.sendButton = this.button(AGENT_ACTION.SEND, this.text.SEND, true);
    this.cancelButton = this.button(AGENT_ACTION.CANCEL, this.text.CANCEL);
  }

  start(): void {
    const style = this.doc.createElement(STYLE_TAG);
    style.textContent = AGENT_STYLESHEET;
    const app = this.el(TAG.DIV, AGENT_CLS.ROOT);
    const picker = this.el(TAG.DIV, AGENT_CLS.PICKER);
    picker.append(this.picker, this.connectButton);
    const header = this.el(TAG.DIV, AGENT_CLS.HEADER);
    const secondary = this.el(TAG.DIV, AGENT_CLS.ACTIONS);
    secondary.append(this.refreshButton, this.disconnectButton);
    header.append(picker, secondary, this.status, this.warnings);
    const composer = this.el(TAG.DIV, AGENT_CLS.COMPOSER);
    const actions = this.el(TAG.DIV, AGENT_CLS.ACTIONS);
    actions.append(this.cancelButton, this.sendButton);
    composer.append(this.suggestions, this.input, actions);
    app.append(header, this.banner, this.plan, this.transcript, composer);
    this.root.replaceChildren(style, app);

    this.input.setAttribute('placeholder', this.text.PLACEHOLDER);
    this.input.setAttribute('rows', String(INPUT_ROWS));
    this.input.addEventListener(EVENT.INPUT, () => this.renderSuggestions());
    this.input.addEventListener(EVENT.KEYDOWN, (event: KeyboardEvent) => {
      if (event.key === AGENT_KEY.ENTER && !event.shiftKey) {
        event.preventDefault();
        this.send();
      }
    });
    this.picker.addEventListener(EVENT.CHANGE, () => void (this.selectedAgentId = this.picker.value));

    this.win.addEventListener(WINDOW_MESSAGE_EVENT, (event: MessageEvent) => this.onMessage(event.data));
    this.render();
    this.post({ command: AGENT_VIEW_COMMAND.READY });
  }

  private post(message: AgentViewToHost): void {
    this.host.postMessage(message);
  }

  private onMessage(raw: unknown): void {
    if (typeof raw !== 'object' || raw === null) return;
    const message = raw as HostToAgentView;
    if (message.type === AGENT_HOST_MESSAGE.SNAPSHOT) this.state = message.state;
    else if (message.type === AGENT_HOST_MESSAGE.ACTION) applyAgentAction(this.state, message.action);
    else return;
    this.render();
  }

  // ---- ações do usuário ----

  private onAction(action: string): void {
    switch (action) {
      case AGENT_ACTION.CONNECT:
        if (this.selectedAgentId) this.post({ command: AGENT_VIEW_COMMAND.CONNECT, agentId: this.selectedAgentId });
        break;
      case AGENT_ACTION.DISCONNECT:
        this.post({ command: AGENT_VIEW_COMMAND.DISCONNECT });
        break;
      case AGENT_ACTION.REFRESH:
        this.post({ command: AGENT_VIEW_COMMAND.REFRESH_AGENTS });
        break;
      case AGENT_ACTION.CANCEL:
        this.post({ command: AGENT_VIEW_COMMAND.CANCEL_TURN });
        break;
      case AGENT_ACTION.SEND:
        this.send();
        break;
      default:
        break;
    }
  }

  private send(): void {
    const text = this.input.value.trim();
    if (!text || this.state.connection !== CONNECTION_STATE.READY) return;
    this.post({ command: AGENT_VIEW_COMMAND.SEND_PROMPT, text });
    this.input.value = '';
    this.renderSuggestions();
  }

  // ---- renderização ----

  private render(): void {
    this.renderHeader();
    this.renderBanner();
    this.renderPlan();
    this.renderTranscript();
    this.renderComposer();
  }

  private renderHeader(): void {
    const { agents, host, connection } = this.state;
    if (!agents.some((a) => a.id === this.selectedAgentId)) this.selectedAgentId = agents[0]?.id;
    this.picker.replaceChildren(
      ...(agents.length === 0
        ? [this.option('', this.text.NO_AGENTS)]
        : agents.map((a) => this.option(a.id, a.installed ? a.label : `${a.label} (${this.text.NOT_INSTALLED})`)))
    );
    this.picker.value = this.selectedAgentId ?? '';
    const usable = host === AGENT_HOST_STATUS.OK;
    const busy = connection === CONNECTION_STATE.CONNECTING || connection === CONNECTION_STATE.BUSY;
    this.picker.disabled = !usable;
    this.connectButton.textContent = this.hasError() ? this.text.RETRY : this.text.CONNECT;
    this.connectButton.disabled = !usable || !this.selectedAgentId || busy;
    this.refreshButton.disabled = !usable;
    this.disconnectButton.disabled = connection === CONNECTION_STATE.DISCONNECTED;
    this.status.textContent = this.statusLine();
    this.warnings.textContent = this.state.warnings.join(' · ');
  }

  private hasError(): boolean {
    return this.state.connection === CONNECTION_STATE.DISCONNECTED && this.state.messages.at(-1)?.role === CHAT_ROLE.ERROR;
  }

  private statusLine(): string {
    const { connection, agentName, installProgress } = this.state;
    if (installProgress) {
      const { label, stage, downloadedBytes, totalBytes } = installProgress;
      const progress = totalBytes ? ` ${percent(downloadedBytes, totalBytes)}%` : '';
      return `${this.text.INSTALLING} ${label}: ${stage}${progress}`;
    }
    const label = {
      [CONNECTION_STATE.DISCONNECTED]: this.text.STATE_DISCONNECTED,
      [CONNECTION_STATE.CONNECTING]: this.text.STATE_CONNECTING,
      [CONNECTION_STATE.READY]: this.text.STATE_READY,
      [CONNECTION_STATE.BUSY]: this.text.STATE_BUSY,
    }[connection];
    return agentName ? `${agentName} · ${label}` : label;
  }

  private renderBanner(): void {
    const message = {
      [AGENT_HOST_STATUS.OK]: '',
      [AGENT_HOST_STATUS.UNTRUSTED]: this.text.UNTRUSTED,
      [AGENT_HOST_STATUS.NO_BINARY]: this.text.NO_BINARY,
      [AGENT_HOST_STATUS.NO_DOCUMENT]: this.text.NO_DOCUMENT,
    }[this.state.host];
    this.banner.textContent = message;
    if (this.state.host === AGENT_HOST_STATUS.NO_BINARY) this.banner.append(this.cliDownloadLink());
    this.banner.style.display = message ? '' : 'none';
  }

  /** Link para a release mais recente; o VS Code abre links http(s) do webview no navegador. */
  private cliDownloadLink(): HTMLAnchorElement {
    const link = this.el(TAG.LINK);
    link.setAttribute('href', CLI_DOWNLOAD_URL);
    link.textContent = this.text.DOWNLOAD_CLI;
    return link;
  }

  private renderPlan(): void {
    const { plan } = this.state;
    this.plan.style.display = plan.length > 0 ? '' : 'none';
    const title = this.el(TAG.DIV, AGENT_CLS.PLAN_TITLE);
    title.textContent = this.text.PLAN;
    this.plan.replaceChildren(
      title,
      ...plan.map((entry) => {
        const row = this.el(TAG.DIV, AGENT_CLS.PLAN_ENTRY);
        row.setAttribute(AGENT_ATTR.ROLE, entry.status);
        row.textContent = `${PLAN_GLYPH[entry.status] ?? PLAN_GLYPH_FALLBACK} ${entry.content}`;
        return row;
      })
    );
  }

  private renderTranscript(): void {
    const pinned = this.isPinnedToBottom();
    this.transcript.replaceChildren(
      ...this.state.messages.map((m) => this.messageNode(m)),
      ...this.state.pendingPermissions.map((p) => this.permissionNode(p)),
      ...(this.state.pendingAuth.length > 0 ? [this.authNode()] : [])
    );
    if (pinned) this.transcript.scrollTop = this.transcript.scrollHeight;
  }

  private isPinnedToBottom(): boolean {
    const t = this.transcript;
    return !t.scrollHeight || t.scrollHeight - t.scrollTop - t.clientHeight <= AGENT_METRICS.GAP * 3;
  }

  private messageNode(message: AgentViewState['messages'][number]): HTMLElement {
    const node = this.el(TAG.DIV, AGENT_CLS.MESSAGE, `${AGENT_MESSAGE_CLASS_PREFIX}${message.role}`);
    node.setAttribute(AGENT_ATTR.ROLE, message.role);
    node.textContent =
      message.role === CHAT_ROLE.NOTICE && message.text === NOTICE.CONTEXT_NOT_RESTORED ? this.text.CONTEXT_NOT_RESTORED : message.text;
    if (message.role === CHAT_ROLE.TOOL) {
      if (message.toolStatus) node.textContent = `${message.text} (${message.toolStatus})`;
      for (const diff of this.state.toolDiffs[message.toolCallId ?? ''] ?? []) node.append(this.diffNode(diff));
    }
    return node;
  }

  /** Resumo do diff: arquivo e linhas adicionadas/removidas, como no Desktop e na Web. */
  private diffNode(diff: ToolDiff): HTMLElement {
    const { added, removed } = diffLineCounts(diff);
    const node = this.el(TAG.SPAN, AGENT_CLS.TOOL_DIFF);
    node.textContent = this.text.diffSummary(diff.path.split(PATH_SEPARATOR).pop() ?? diff.path, added, removed);
    return node;
  }

  private permissionNode(permission: AgentViewState['pendingPermissions'][number]): HTMLElement {
    const node = this.el(TAG.DIV, AGENT_CLS.PERMISSION);
    const title = this.el(TAG.DIV);
    title.textContent = `${this.text.PERMISSION} ${permission.title}`;
    const actions = this.el(TAG.DIV, AGENT_CLS.PERMISSION_ACTIONS);
    for (const option of permission.options) {
      const choose = this.button(AGENT_ACTION.PERMISSION, option.name, true);
      choose.setAttribute(AGENT_ATTR.OPTION_ID, option.optionId);
      choose.addEventListener(EVENT.CLICK, () =>
        this.post({
          command: AGENT_VIEW_COMMAND.RESOLVE_PERMISSION,
          requestId: permission.requestId,
          decision: { outcome: 'selected', optionId: option.optionId },
        })
      );
      actions.append(choose);
    }
    const deny = this.button(AGENT_ACTION.DENY, this.text.DENY);
    deny.addEventListener(EVENT.CLICK, () =>
      this.post({
        command: AGENT_VIEW_COMMAND.RESOLVE_PERMISSION,
        requestId: permission.requestId,
        decision: denyDecision(permission.options),
      })
    );
    actions.append(deny);
    node.append(title, actions);
    return node;
  }

  private authNode(): HTMLElement {
    const node = this.el(TAG.DIV, AGENT_CLS.AUTH);
    const title = this.el(TAG.DIV);
    title.textContent = this.text.AUTH;
    const actions = this.el(TAG.DIV, AGENT_CLS.PERMISSION_ACTIONS);
    for (const method of this.state.pendingAuth) {
      const login = this.button(AGENT_ACTION.AUTHENTICATE, method.name, true);
      login.setAttribute(AGENT_ATTR.METHOD_ID, method.id);
      if (method.description) login.setAttribute('title', method.description);
      login.addEventListener(EVENT.CLICK, () => this.post({ command: AGENT_VIEW_COMMAND.AUTHENTICATE, methodId: method.id }));
      actions.append(login);
    }
    node.append(title, actions);
    return node;
  }

  private renderComposer(): void {
    const { connection } = this.state;
    const connected = connection === CONNECTION_STATE.READY || connection === CONNECTION_STATE.BUSY;
    this.input.disabled = !connected;
    this.sendButton.disabled = connection !== CONNECTION_STATE.READY;
    this.cancelButton.disabled = connection !== CONNECTION_STATE.BUSY;
    this.renderSuggestions();
  }

  /** Comandos `/` do agente que combinam com o começo do texto digitado. */
  private renderSuggestions(): void {
    const value = this.input.value;
    const query = value.startsWith(SLASH) && !/\s/.test(value) ? value.slice(SLASH.length).toLowerCase() : undefined;
    const matches =
      query === undefined
        ? []
        : this.state.commands.filter((c) => c.name.toLowerCase().startsWith(query)).slice(0, AGENT_METRICS.MAX_SUGGESTIONS);
    this.suggestions.style.display = matches.length > 0 ? '' : 'none';
    this.suggestions.replaceChildren(
      ...matches.map((command) => {
        const item = this.button(AGENT_ACTION.SUGGEST, `${SLASH}${command.name}  ${command.description}`);
        item.setAttribute('class', AGENT_CLS.SUGGESTION);
        item.setAttribute(AGENT_ATTR.COMMAND_NAME, command.name);
        item.addEventListener(EVENT.CLICK, () => {
          this.input.value = `${SLASH}${command.name} `;
          this.renderSuggestions();
          this.input.focus();
        });
        return item;
      })
    );
  }

  // ---- fábricas de DOM ----

  private el<K extends keyof HTMLElementTagNameMap>(tag: K, ...classes: string[]): HTMLElementTagNameMap[K] {
    const node = this.doc.createElement(tag);
    for (const cls of classes) node.classList.add(cls);
    return node;
  }

  private option(value: string, label: string): HTMLOptionElement {
    const node = this.el(TAG.OPTION);
    node.setAttribute('value', value);
    node.value = value;
    node.textContent = label;
    return node;
  }

  private button(action: string, label: string, primary = false): HTMLButtonElement {
    const node = this.el(TAG.BUTTON, AGENT_CLS.BUTTON, ...(primary ? [AGENT_CLS.BUTTON_PRIMARY] : []));
    node.setAttribute(AGENT_ATTR.ACTION, action);
    node.textContent = label;
    node.addEventListener(EVENT.CLICK, () => this.onAction(action));
    return node;
  }
}

if (typeof document !== 'undefined' && typeof acquireVsCodeApi === 'function') {
  const root = document.getElementById(DIAGRAM_ROOT_ID);
  if (root) {
    installThemeTokens(document as unknown as ThemeDocument);
    new AgentApp(root, acquireVsCodeApi(), window).start();
  }
}
