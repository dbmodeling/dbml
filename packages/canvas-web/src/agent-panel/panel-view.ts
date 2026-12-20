/**
 * View do painel ACP: gera o HTML (cabeçalho, gavetas de sessões/agentes/config, transcript,
 * cartões de permissão, seletores pesquisáveis e composer) e delega os eventos de DOM ao controller.
 * Todo texto vindo do agente/usuário passa por `AgentMarkdownRenderer.escapeHtml`.
 */

import { diffLineCounts, filterAgents, type AcpChatEntry, type AcpPanelState, type SchemaContext } from '../acp-protocol';
import {
  ACP_ACT,
  ACP_AGENT_LIST_MAX_H_PX,
  ACP_ATTR,
  ACP_COMMANDS_LIST_ID,
  ACP_DATASET,
  ACP_ELLIPSIS,
  ACP_ERROR_CLEANUP,
  ACP_HEADER_TITLE_MAX,
  ACP_ICON_PX,
  ACP_INSTALL_COMMAND,
  ACP_MODE_CATEGORY,
  ACP_MODE_PICKER_KEY,
  ACP_PLAN_MARK,
  ACP_PANEL_WIDTH_PX,
  ACP_PROGRESS,
  ACP_QUICK_PROMPTS,
  ACP_SCROLL_BOTTOM_THRESHOLD_PX,
  ACP_SELF_INSTALLING_COMMANDS,
  ACP_STATUS,
  ACP_TEXT,
} from '../constants';
import { iconSvg as ICON } from '../icons';
import { t } from '../i18n';
import { AgentMarkdownRenderer } from './markdown-renderer';
import type { SavedWebSession, StoredProfile } from './session-store';

const esc = AgentMarkdownRenderer.escapeHtml;
const sel = (attr: string) => `[${attr}]`;

/** Instantâneo do estado que a view precisa para desenhar. */
export interface AgentPanelViewModel {
  state: AcpPanelState;
  sessions: SavedWebSession[];
  activeThreadId: string | null;
  profile: StoredProfile;
  menuOpen: boolean;
  sessionsOpen: boolean;
  configOpen: boolean;
  openPickerKey: string | null;
  pickerQuery: string;
  agentQuery: string;
  showAllAgents: boolean;
  refreshingAgents: boolean;
  activeAgentLabel: string | null;
  context: SchemaContext;
}

/** Intenções do usuário que a view repassa ao controller. */
export interface AgentPanelActions {
  /** O agente está respondendo: o ACP só aceita um turno por vez. */
  isBusy(): boolean;
  sendPrompt(text: string): void;
  quickPrompt(index: number): void;
  resumeSession(id: string | undefined): void;
  deleteSession(id: string): void;
  pickAgent(id: string | undefined): void;
  pickFirstAgent(): void;
  refreshAgents(): void;
  setAgentQuery(query: string): void;
  toggleAllAgents(): void;
  retry(): void;
  toggleSessions(): void;
  toggleMenu(): void;
  toggleConfig(): void;
  saveConnect(command: string, args: string): void;
  disconnect(): void;
  close(): void;
  cancel(): void;
  /** Abre/fecha o seletor `key`; devolve se ficou aberto. */
  togglePicker(key: string | null): boolean;
  closePicker(): void;
  setPickerQuery(query: string): void;
  pickValue(value: string | undefined): void;
  resolvePermission(requestId: string, optionId: string | undefined): void;
  authenticate(methodId: string): void;
}

type PickerItem = { value: string; name: string; selected: boolean };

export class AgentPanelView {
  /** Último painel desenhado por inteiro: com o mesmo HTML fora do transcript, só o transcript é refeito. */
  private lastEl: HTMLElement | null = null;
  private lastShell = '';

  constructor(private readonly actions: AgentPanelActions) {}

  private static isAtBottom(node: HTMLElement): boolean {
    return node.scrollHeight - node.scrollTop - node.clientHeight <= ACP_SCROLL_BOTTOM_THRESHOLD_PX;
  }

  /** Quem estava no fim acompanha a resposta; quem rolou para cima fica onde estava. */
  private static restoreScroll(node: HTMLElement, atBottom: boolean, oldTop: number): void {
    node.scrollTop = atBottom ? node.scrollHeight : oldTop;
  }

  /** Esconde o painel fechado. */
  public hide(el: HTMLElement): void {
    el.style.display = 'none';
  }

  public render(el: HTMLElement, m: AgentPanelViewModel): void {
    this.applyContainerStyle(el);
    const connected = m.state.state === 'ready' || m.state.state === 'busy';
    const busy = m.state.state === 'busy';

    const top = [this.headerHtml(m, connected), this.sessionsDrawerHtml(m), this.agentPickerHtml(m), this.configHtml(m)].join('\n      ');
    const bottom = this.composerHtml(m, connected, busy);
    const transcriptHtml = `
        ${this.progressHtml(m.state)}
        ${this.emptyConnectedHtml(m.state, connected)}
        ${m.state.messages.map((entry) => this.entryHtml(entry, m.state.state === 'disconnected', m.state)).join('')}${this.planHtml(m.state)}
        ${this.permissionsHtml(m.state)}${this.authHtml(m.state)}
      `;

    const old = el.querySelector<HTMLElement>(sel(ACP_ATTR.TRANSCRIPT));
    const atBottom = !old || AgentPanelView.isAtBottom(old);
    const oldTop = old?.scrollTop ?? 0;

    // Só o transcript mudou (parte da resposta): o resto do painel, com o composer, fica intocado.
    const shell = `${top}${bottom}`;
    if (old && this.lastEl === el && this.lastShell === shell) {
      old.innerHTML = transcriptHtml;
      this.bindEvents(old);
      AgentPanelView.restoreScroll(old, atBottom, oldTop);
      return;
    }

    const searchFocus = this.agentSearchSelection(el);
    const draft = this.promptDraft(el);
    el.innerHTML = `
      ${top}
      <div ${ACP_ATTR.TRANSCRIPT} style="flex:1 1 auto;overflow-y:auto;padding:12px;display:flex;flex-direction:column;gap:10px;">${transcriptHtml}</div>
      ${bottom}
    `;
    this.lastEl = el;
    this.lastShell = shell;

    this.bindEvents(el);
    const fresh = el.querySelector<HTMLElement>(sel(ACP_ATTR.TRANSCRIPT));
    if (fresh) AgentPanelView.restoreScroll(fresh, atBottom, oldTop);
    if (draft) {
      const prompt = el.querySelector<HTMLInputElement>(sel(ACP_ATTR.PROMPT));
      if (prompt) {
        prompt.value = draft.value;
        if (draft.selection) {
          prompt.focus();
          prompt.setSelectionRange(...draft.selection);
        }
      }
    }
    if (searchFocus) {
      const search = el.querySelector<HTMLInputElement>(sel(ACP_ATTR.AGENT_SEARCH));
      search?.focus();
      search?.setSelectionRange(...searchFocus);
    }
  }

  public focusAgentSearch(el: HTMLElement): void {
    el.querySelector<HTMLInputElement>(sel(ACP_ATTR.AGENT_SEARCH))?.focus();
  }

  /** Cursor da busca de agentes, se ela tiver o foco (o redesenho recria o campo). */
  private agentSearchSelection(el: HTMLElement): [number, number] | null {
    const search = el.querySelector<HTMLInputElement>(sel(ACP_ATTR.AGENT_SEARCH));
    if (!search || document.activeElement !== search) return null;
    const end = search.value.length;
    return [search.selectionStart ?? end, search.selectionEnd ?? end];
  }

  /** Texto do composer (e cursor, se ele tiver o foco) para sobreviver ao redesenho completo. */
  private promptDraft(el: HTMLElement): { value: string; selection: [number, number] | null } | null {
    const prompt = el.querySelector<HTMLInputElement>(sel(ACP_ATTR.PROMPT));
    if (!prompt || !prompt.value) return null;
    const end = prompt.value.length;
    const selection: [number, number] | null =
      document.activeElement === prompt ? [prompt.selectionStart ?? end, prompt.selectionEnd ?? end] : null;
    return { value: prompt.value, selection };
  }

  private applyContainerStyle(el: HTMLElement): void {
    el.style.display = 'flex';
    el.style.width = `${ACP_PANEL_WIDTH_PX}px`;
    el.style.flex = '0 0 auto';
    el.style.flexDirection = 'column';
    el.style.borderLeft = '1px solid var(--edge)';
    el.style.background = 'var(--surface)';
    el.style.height = '100%';
    el.style.overflow = 'hidden';
  }

  // ---- HTML -------------------------------------------------------------------------------

  private static truncate(text: string, max: number): string {
    return text.length > max ? `${text.slice(0, max)}${ACP_ELLIPSIS}` : text;
  }

  private headerHtml(m: AgentPanelViewModel, connected: boolean): string {
    const st = m.state.state;
    const statusDotColor =
      st === 'ready' ? 'var(--ok)' : st === 'busy' || st === 'connecting' ? 'var(--accent)' : 'var(--text-faint)';
    const firstUser = m.state.messages.find((msg) => msg.role === 'user')?.text.split('\n')[0]?.trim();
    const headerTitle = firstUser
      ? AgentPanelView.truncate(firstUser, ACP_HEADER_TITLE_MAX)
      : m.state.agentName
        ? ACP_TEXT.NEW_THREAD(m.state.agentName)
        : ACP_TEXT.DEFAULT_TITLE;
    const count = m.sessions.length;
    return `<div style="height:38px;padding:0 10px;background:var(--chrome);border-bottom:1px solid var(--edge-soft);display:flex;align-items:center;justify-content:space-between;gap:6px;flex:0 0 auto;">
        <div style="display:flex;align-items:center;gap:7px;min-width:0;flex:1 1 auto;">
          <span style="width:7px;height:7px;border-radius:999px;background:${statusDotColor};flex:0 0 auto;"></span>
          <span style="font-size:12px;font-weight:600;color:var(--text);overflow:hidden;text-overflow:ellipsis;white-space:nowrap;">${esc(headerTitle)}</span>
        </div>
        <div style="display:flex;align-items:center;gap:2px;flex:0 0 auto;">
          <button ${ACP_ATTR.ACT}="${ACP_ACT.TOGGLE_SESSIONS}" class="ib sm" title="${ACP_TEXT.SAVED_SESSIONS}" style="width:auto;padding:0 5px;gap:3px;">${ICON('List', ACP_ICON_PX.MD)}${count > 0 ? `<span style="font-size:10px;color:var(--text-faint);">${count}</span>` : ''}</button>
          <button ${ACP_ATTR.ACT}="${ACP_ACT.TOGGLE_MENU}" class="ib sm" title="${ACP_TEXT.NEW_AGENT_THREAD}">${ICON('Plus', ACP_ICON_PX.LG)}</button>
          ${connected || m.state.installProgress ? `<button ${ACP_ATTR.ACT}="${ACP_ACT.DISCONNECT}" class="btn" style="font-size:11px;padding:2px 6px;">${ACP_TEXT.STOP}</button>` : ''}
          <button ${ACP_ATTR.ACT}="${ACP_ACT.CLOSE}" class="ib sm" title="${ACP_TEXT.CLOSE_PANEL}">${ICON('X', ACP_ICON_PX.LG)}</button>
        </div>
      </div>`;
  }

  private sessionsDrawerHtml(m: AgentPanelViewModel): string {
    if (!m.sessionsOpen) return '';
    const rows =
      m.sessions.length === 0
        ? `<div style="padding:8px 6px;font-size:12px;color:var(--text-muted);">${ACP_TEXT.NO_SESSIONS}</div>`
        : m.sessions.map((s) => this.sessionRowHtml(s, s.id === m.activeThreadId)).join('');
    return `<div style="padding:8px;max-height:260px;overflow-y:auto;border-bottom:1px solid var(--edge);background:var(--sidebar);display:flex;flex-direction:column;gap:4px;">
          <div style="padding:0 6px 2px;font-size:11px;font-weight:500;color:var(--text-faint);">${ACP_TEXT.SAVED_SESSIONS}</div>
          ${rows}
        </div>`;
  }

  private sessionRowHtml(s: SavedWebSession, active: boolean): string {
    const agentName = s.profile.label || s.profile.command;
    return `<div style="display:flex;align-items:center;justify-content:space-between;gap:6px;padding:5px 6px;border-radius:6px;${active ? 'background:var(--hover);' : ''}">
                      <button ${ACP_ATTR.RESUME}="${esc(s.id)}" style="flex:1 1 auto;min-width:0;text-align:left;background:transparent;border:none;cursor:pointer;padding:0;display:flex;flex-direction:column;gap:2px;">
                        <span style="font-size:12px;font-weight:${active ? '600' : '400'};color:var(--text);overflow:hidden;text-overflow:ellipsis;white-space:nowrap;">${esc(s.title)}</span>
                        <span style="font-size:11px;color:var(--text-faint);">${esc(agentName)} · ${s.messages.length} ${ACP_TEXT.MSGS}</span>
                      </button>
                      <button ${ACP_ATTR.DEL_SESSION}="${esc(s.id)}" class="ib sm" title="${ACP_TEXT.DELETE_SESSION}">${ICON('Trash', ACP_ICON_PX.SM)}</button>
                    </div>`;
  }

  private agentPickerHtml(m: AgentPanelViewModel): string {
    const show =
      m.menuOpen ||
      (m.state.state === 'disconnected' && m.state.messages.length === 0 && !m.configOpen && !m.sessionsOpen);
    if (!show) return '';
    const agents = m.state.agents;
    const missing = agents.filter((a) => !a.installed).length;
    const canToggle = missing > 0 && missing < agents.length && m.agentQuery.trim() === '';
    const visible = filterAgents(agents, m.agentQuery, m.showAllAgents);
    const rows = visible.length
      ? visible.map((a) => this.agentRowHtml(a, a.label === m.activeAgentLabel)).join('')
      : `<div style="padding:8px;font-size:11px;color:var(--text-faint);">${ACP_TEXT.NO_AGENTS}</div>`;
    const warnings = m.state.agentWarnings
      .map((w) => `<div role="alert" style="padding:4px 8px;font-size:11px;color:var(--warning);">${esc(w)}</div>`)
      .join('');
    const footerBtn = (act: string, icon: string, label: string) =>
      `<button ${ACP_ATTR.ACT}="${act}" class="btn" style="width:100%;justify-content:flex-start;gap:6px;padding:5px 8px;font-size:12px;background:transparent;border:none;color:var(--text-muted);">${icon}<span>${label}</span></button>`;
    const explore = canToggle
      ? footerBtn(
          ACP_ACT.TOGGLE_ALL_AGENTS,
          ICON('List', ACP_ICON_PX.SM),
          m.showAllAgents ? ACP_TEXT.SHOW_INSTALLED : ACP_TEXT.EXPLORE(missing)
        )
      : '';
    // Só há o que fechar quando o menu foi aberto pelo `+`.
    const close = m.menuOpen
      ? `<button ${ACP_ATTR.ACT}="${ACP_ACT.TOGGLE_MENU}" class="ib sm" title="${ACP_TEXT.CLOSE_AGENTS}">${ICON('X', ACP_ICON_PX.SM)}</button>`
      : '';
    return `<div style="flex:0 1 auto;min-height:0;margin:10px;padding:8px;border-radius:10px;background:var(--sidebar);border:1px solid var(--edge);display:flex;flex-direction:column;gap:6px;">
          <div style="display:flex;align-items:center;justify-content:space-between;">
            <span style="font-size:11px;font-weight:600;color:var(--text-muted);">${ACP_TEXT.AGENT}</span>
            <span style="display:flex;align-items:center;gap:2px;">
              <button ${ACP_ATTR.ACT}="${ACP_ACT.REFRESH_AGENTS}" class="btn" ${m.refreshingAgents ? 'disabled' : ''} style="font-size:11px;padding:2px 6px;background:transparent;border:none;">${m.refreshingAgents ? ACP_TEXT.REFRESHING : ACP_TEXT.REFRESH}</button>
              ${close}
            </span>
          </div>
          <input ${ACP_ATTR.AGENT_SEARCH} type="text" value="${esc(m.agentQuery)}" placeholder="${ACP_TEXT.SEARCH_AGENTS}" aria-label="${ACP_TEXT.SEARCH_AGENTS}" style="width:100%;flex:0 0 auto;padding:5px 7px;border-radius:6px;border:1px solid var(--edge-soft);background:var(--bg);color:var(--text);font-size:12px;" />
          <div style="flex:0 1 auto;min-height:0;max-height:${ACP_AGENT_LIST_MAX_H_PX}px;overflow-y:auto;display:flex;flex-direction:column;gap:2px;">${rows}</div>${warnings}
          <div style="flex:0 0 auto;padding-top:4px;border-top:1px solid var(--edge-soft);">
            ${explore}${footerBtn(ACP_ACT.TOGGLE_CONFIG, ICON('Plus', ACP_ICON_PX.SM), ACP_TEXT.ADD_AGENTS)}
          </div>
        </div>`;
  }

  /** Linha no estilo do seletor de modelo; os não instalados dizem o que o clique faz. */
  private agentRowHtml(a: AcpPanelState['agents'][number], active: boolean): string {
    const hint = a.installed
      ? ''
      : ACP_SELF_INSTALLING_COMMANDS.includes(a.command)
        ? ACP_TEXT.SET_UP
        : a.downloadUrl
          ? ACP_TEXT.DOWNLOAD
          : ACP_TEXT.NOT_FOUND;
    return `<button ${ACP_ATTR.AGENT}="${esc(a.id)}" style="width:100%;flex:0 0 auto;text-align:left;padding:5px 8px;border-radius:6px;border:none;cursor:pointer;display:flex;align-items:center;justify-content:space-between;gap:6px;font-size:12px;background:${active ? 'var(--hover)' : 'transparent'};color:${active ? 'var(--text)' : 'var(--text-muted)'};font-weight:${active ? '600' : '400'};">
                <span style="flex:1 1 auto;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;">${esc(a.label)}</span>
                ${hint ? `<span style="flex:0 0 auto;font-size:11px;font-weight:400;color:var(--text-faint);">${hint}</span>` : ''}
                ${active ? '<span style="width:6px;height:6px;border-radius:999px;background:var(--accent);flex:0 0 auto;"></span>' : ''}
              </button>`;
  }

  private configHtml(m: AgentPanelViewModel): string {
    if (!m.configOpen) return '';
    return `<div style="padding:10px;border-bottom:1px solid var(--edge);background:var(--sidebar);display:flex;flex-direction:column;gap:6px;">
          <div style="font-size:12px;font-weight:600;color:var(--text);">${ACP_TEXT.CUSTOM_AGENT}</div>
          <input ${ACP_ATTR.CMD} type="text" value="${esc(m.profile.command)}" placeholder="${ACP_TEXT.CMD_PLACEHOLDER}" style="width:100%;padding:5px 8px;border-radius:6px;border:1px solid var(--edge);background:var(--bg);color:var(--text);font-size:12px;" />
          <input ${ACP_ATTR.ARGS} type="text" value="${esc(m.profile.args)}" placeholder="${ACP_TEXT.ARGS_PLACEHOLDER}" style="width:100%;padding:5px 8px;border-radius:6px;border:1px solid var(--edge);background:var(--bg);color:var(--text);font-size:12px;" />
          <div style="display:flex;justify-content:flex-end;">
            <button ${ACP_ATTR.ACT}="${ACP_ACT.SAVE_CONNECT}" class="btn primary" style="font-size:11px;padding:4px 10px;">${ACP_TEXT.CONNECT}</button>
          </div>
        </div>`;
  }

  private progressHtml(state: AcpPanelState): string {
    const p = state.installProgress;
    if (!p) return '';
    const hasTotal = Boolean(p.totalBytes && p.totalBytes > 0);
    const pct = hasTotal
      ? Math.min(ACP_PROGRESS.MAX_PCT, Math.round((p.downloadedBytes / p.totalBytes!) * ACP_PROGRESS.MAX_PCT))
      : p.downloadedBytes > 0
        ? ACP_PROGRESS.PARTIAL_PCT
        : ACP_PROGRESS.IDLE_PCT;
    const mb = (bytes: number) => (bytes / ACP_PROGRESS.BYTES_PER_MB).toFixed(ACP_PROGRESS.MB_DECIMALS);
    const detail = hasTotal
      ? `${p.stage} · ${mb(p.downloadedBytes)} / ${mb(p.totalBytes!)} ${ACP_TEXT.MB} (${pct}%)`
      : p.downloadedBytes > 0
        ? `${p.stage} · ${mb(p.downloadedBytes)} ${ACP_TEXT.MB}`
        : p.stage;
    return `<div style="padding:10px;border:1px solid var(--edge);border-radius:8px;background:var(--sidebar);display:flex;flex-direction:column;gap:6px;">
            <div style="font-size:12px;font-weight:600;color:var(--text);">${ACP_TEXT.SETTING_UP} ${esc(p.label)}</div>
            <div style="font-size:11px;color:var(--text-muted);">${esc(detail)}</div>
            <div style="width:100%;height:5px;border-radius:999px;background:var(--hover);overflow:hidden;">
              <div style="height:100%;width:${pct}%;background:var(--accent);border-radius:999px;transition:width 120ms ease;"></div>
            </div>
          </div>`;
  }

  private emptyConnectedHtml(state: AcpPanelState, connected: boolean): string {
    if (!(connected && state.messages.length === 0 && !state.installProgress)) return '';
    return `<div style="padding-top:14px;display:flex;flex-direction:column;gap:8px;">
            <div style="font-size:13px;font-weight:600;color:var(--text);">${esc(state.agentName || ACP_TEXT.AGENT_READY)}</div>
            <div style="font-size:12px;color:var(--text-muted);line-height:1.4;">${ACP_TEXT.EDITS_HINT}</div>
            ${ACP_QUICK_PROMPTS.map(
              (q, idx) =>
                `<button ${ACP_ATTR.QUICK}="${idx}" style="text-align:left;padding:7px 10px;border-radius:7px;border:1px solid var(--edge-soft);background:var(--sidebar);color:var(--text-muted);font-size:12px;cursor:pointer;">${esc(q)}</button>`
            ).join('')}
          </div>`;
  }

  private entryHtml(entry: AcpChatEntry, canRetry: boolean, state: AcpPanelState): string {
    switch (entry.role) {
      case 'user':
        return `<div style="padding:8px 10px;border-radius:8px;background:var(--hover);font-size:12px;color:var(--text);white-space:pre-wrap;word-break:break-word;">${esc(entry.text)}</div>`;
      case 'assistant':
        return `<div style="padding:2px;font-size:12px;line-height:1.55;color:var(--text);display:flex;flex-direction:column;gap:4px;word-break:break-word;">${AgentMarkdownRenderer.render(entry.text)}</div>`;
      case 'thought':
        return `<div style="padding:4px 8px;border-left:1px solid var(--edge);font-size:12px;color:var(--text-faint);white-space:pre-wrap;word-break:break-word;">${esc(entry.text)}</div>`;
      case 'tool': {
        const diff = AgentPanelView.diffHtml(entry.toolCallId ? state.toolDiffs[entry.toolCallId] : undefined);
        return `<div style="padding:5px 8px;border-radius:6px;background:var(--sidebar);border:1px solid var(--edge-soft);display:flex;${diff ? 'flex-wrap:wrap;' : ''}align-items:center;justify-content:space-between;gap:6px;font-size:11px;">
            <span style="color:var(--text-muted);overflow:hidden;text-overflow:ellipsis;white-space:nowrap;">${esc(entry.text)}</span>
            <span style="color:var(--text-faint);flex:0 0 auto;">${esc(entry.toolStatus || ACP_TEXT.TOOL_RUNNING)}</span>${diff}
          </div>`;
      }
      case 'notice':
        return `<div ${ACP_ATTR.NOTICE} style="padding:4px 8px;font-size:11px;line-height:1.4;color:var(--text-faint);">${esc(t(entry.text))}</div>`;
      default:
        return this.errorEntryHtml(entry.text, canRetry);
    }
  }

  /** Resumo do diff no card da ferramenta: `arquivo +adicionadas -removidas`, um por arquivo. */
  private static diffHtml(diffs: AcpPanelState['toolDiffs'][string] | undefined): string {
    if (!diffs || diffs.length === 0) return '';
    const summary = diffs
      .map((d) => {
        const { added, removed } = diffLineCounts(d);
        const name = d.path.split(/[\\/]/).pop() || d.path;
        return `${name} +${added} -${removed}`;
      })
      .join(', ');
    return `<div ${ACP_ATTR.DIFF} style="flex:0 0 100%;color:var(--text-faint);overflow:hidden;text-overflow:ellipsis;white-space:nowrap;">${esc(summary)}</div>`;
  }

  /** Cartão com o plano do agente: uma linha por entrada, com o status de cada uma. */
  private planHtml(state: AcpPanelState): string {
    if (state.plan.length === 0) return '';
    const rows = state.plan
      .map((entry) => {
        const mark = ACP_PLAN_MARK[entry.status] ?? ACP_PLAN_MARK[ACP_STATUS.PENDING];
        const color =
          entry.status === ACP_STATUS.IN_PROGRESS ? 'var(--accent)' : entry.status === ACP_STATUS.COMPLETED ? 'var(--text-muted)' : 'var(--text-faint)';
        return `<div ${ACP_ATTR.PLAN_ENTRY}="${esc(entry.status)}" style="display:flex;gap:6px;font-size:12px;color:${color};"><span style="flex:0 0 auto;">${mark}</span><span style="word-break:break-word;">${esc(entry.content)}</span></div>`;
      })
      .join('');
    return `<div ${ACP_ATTR.PLAN} style="padding:9px;border:1px solid var(--edge-soft);border-radius:8px;background:var(--sidebar);display:flex;flex-direction:column;gap:4px;">
          <div style="font-size:12px;font-weight:600;color:var(--text);">${t(ACP_TEXT.PLAN)}</div>
          ${rows}
        </div>`;
  }

  /** Comandos `/` do agente como sugestões nativas do campo do composer. */
  private commandsDatalistHtml(state: AcpPanelState): string {
    if (state.commands.length === 0) return '';
    const options = state.commands
      .map((c) => `<option value="/${esc(c.name)}">${esc(c.description)}</option>`)
      .join('');
    return `<datalist id="${ACP_COMMANDS_LIST_ID}">${options}</datalist>`;
  }

  private errorEntryHtml(text: string, canRetry: boolean): string {
    const cleanErr = ACP_ERROR_CLEANUP.reduce((acc, re) => acc.replace(re, ''), text).trim();
    const installCmd = ACP_INSTALL_COMMAND.exec(cleanErr)?.[1];
    const copyBtn = installCmd
      ? `<button ${ACP_ATTR.COPY}="${esc(installCmd)}" class="btn primary" style="font-size:11px;padding:3px 8px;">${ACP_TEXT.COPY_INSTALL}</button>`
      : '';
    const retryBtn = canRetry
      ? `<button ${ACP_ATTR.ACT}="${ACP_ACT.RETRY}" class="btn" style="font-size:11px;padding:3px 8px;">${ACP_TEXT.RETRY}</button>`
      : '';
    return `<div style="padding:10px;border-radius:8px;background:var(--sidebar);border:1px solid var(--danger);display:flex;flex-direction:column;gap:6px;">
          <div style="font-size:12px;font-weight:600;color:var(--danger);">${installCmd ? ACP_TEXT.INSTALL_REQUIRED : ACP_TEXT.START_FAILED}</div>
          <div style="font-size:12px;color:var(--text);line-height:1.45;word-break:break-word;">${AgentMarkdownRenderer.renderInlineText(cleanErr)}</div>
          <div style="display:flex;flex-wrap:wrap;gap:6px;padding-top:2px;">
            ${copyBtn}${retryBtn}<button ${ACP_ATTR.ACT}="${ACP_ACT.TOGGLE_MENU}" class="btn" style="font-size:11px;padding:3px 8px;">${ACP_TEXT.CHOOSE_ANOTHER}</button>
          </div>
        </div>`;
  }

  private permissionsHtml(state: AcpPanelState): string {
    return state.pendingPermissions
      .filter((p) => !p.resolved)
      .map((perm) => {
        const opts = perm.options
          .map(
            (opt) =>
              `<button ${ACP_ATTR.PERM}="${esc(perm.requestId)}" ${ACP_ATTR.OPT}="${esc(opt.optionId)}" class="btn primary" style="font-size:11px;padding:3px 8px;">${esc(opt.name)}</button>`
          )
          .join('');
        return `<div style="padding:9px;border:1px solid var(--accent);border-radius:8px;background:var(--sidebar);display:flex;flex-direction:column;gap:6px;">
          <div style="font-size:12px;font-weight:600;color:var(--text);">${ACP_TEXT.PERMISSION_REQUIRED} ${esc(perm.title)}</div>
          <div style="display:flex;flex-wrap:wrap;gap:6px;">
            ${opts}
            <button ${ACP_ATTR.PERM}="${esc(perm.requestId)}" ${ACP_ATTR.DENY}="1" class="btn" style="font-size:11px;padding:3px 8px;">${ACP_TEXT.DENY}</button>
          </div>
        </div>`;
      })
      .join('');
  }

  /** Cartão de login: um botão por método que o agente ofereceu. */
  private authHtml(state: AcpPanelState): string {
    if (state.pendingAuth.length === 0) return '';
    const buttons = state.pendingAuth
      .map(
        (method) =>
          `<button ${ACP_ATTR.AUTH}="${esc(method.id)}" title="${esc(method.description ?? '')}" class="btn primary" style="font-size:11px;padding:3px 8px;">${esc(method.name)}</button>`
      )
      .join('');
    return `<div style="padding:9px;border:1px solid var(--accent);border-radius:8px;background:var(--sidebar);display:flex;flex-direction:column;gap:6px;">
          <div style="font-size:12px;font-weight:600;color:var(--text);">${t('Login necessário')}</div>
          <div style="font-size:12px;color:var(--text-muted);">${t('O agente pede que você faça login antes de continuar.')}</div>
          <div style="display:flex;flex-wrap:wrap;gap:6px;">${buttons}</div>
        </div>`;
  }

  private modeSelectorHtml(state: AcpPanelState): string {
    if (state.modes.length === 0) return '';
    const cur = state.modes.find((md) => md.id === state.currentModeId) ?? state.modes[0];
    return `<button ${ACP_ATTR.OPEN_PICKER}="${ACP_MODE_PICKER_KEY}" class="btn" style="font-size:11px;padding:3px 7px;background:transparent;border:1px solid var(--edge-soft);">${esc(cur.name)} ▾</button>`;
  }

  private configSelectorsHtml(state: AcpPanelState): string {
    const hasModes = state.modes.length > 0;
    return state.configOptions
      .filter((o) => o.choices.length > 0 && !(hasModes && o.category === ACP_MODE_CATEGORY))
      .map((opt) => {
        const cur = opt.choices.find((c) => c.value === opt.currentValue) ?? opt.choices[0];
        return `<button ${ACP_ATTR.OPEN_PICKER}="${esc(opt.id)}" title="${esc(opt.name)}" class="btn" style="font-size:11px;padding:3px 7px;background:transparent;border:1px solid var(--edge-soft);max-width:160px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;">${esc(cur.name)} ▾</button>`;
      })
      .join('');
  }

  /** Título e itens filtrados do seletor aberto (`__mode__` ou id de config option). */
  private static pickerItems(m: AgentPanelViewModel): { title: string; items: PickerItem[] } {
    const q = m.pickerQuery.trim().toLowerCase();
    const matches = (...fields: string[]) => !q || fields.some((f) => f.toLowerCase().includes(q));
    if (m.openPickerKey === ACP_MODE_PICKER_KEY) {
      return {
        title: ACP_TEXT.SELECT_MODE,
        items: m.state.modes
          .filter((md) => matches(md.name, md.id))
          .map((md) => ({ value: md.id, name: md.name, selected: md.id === m.state.currentModeId })),
      };
    }
    const opt = m.state.configOptions.find((o) => o.id === m.openPickerKey);
    if (!opt) return { title: '', items: [] };
    return {
      title: opt.name,
      items: opt.choices
        .filter((c) => matches(c.name, c.value))
        .map((c) => ({ value: c.value, name: c.name, selected: c.value === opt.currentValue })),
    };
  }

  private pickerPopupHtml(m: AgentPanelViewModel): string {
    if (!m.openPickerKey) return '';
    const { title, items } = AgentPanelView.pickerItems(m);
    const rows =
      items.length === 0
        ? `<div style="padding:8px;font-size:11px;color:var(--text-faint);">${ACP_TEXT.NO_MATCHES}</div>`
        : items.map((it) => this.pickerRowHtml(it)).join('');
    return `<div style="margin-bottom:6px;padding:8px;border-radius:10px;background:var(--sidebar);border:1px solid var(--edge);display:flex;flex-direction:column;gap:6px;">
            <div style="display:flex;align-items:center;justify-content:space-between;">
              <span style="font-size:11px;font-weight:600;color:var(--text-muted);">${esc(title)}</span>
              <button ${ACP_ATTR.CLOSE_PICKER} class="ib sm">${ICON('X', ACP_ICON_PX.SM)}</button>
            </div>
            <input ${ACP_ATTR.PICKER_SEARCH} type="text" value="${esc(m.pickerQuery)}" placeholder="${ACP_TEXT.SEARCH}" style="width:100%;padding:5px 7px;border-radius:6px;border:1px solid var(--edge-soft);background:var(--bg);color:var(--text);font-size:12px;" />
            <div style="max-height:210px;overflow-y:auto;display:flex;flex-direction:column;gap:2px;">${rows}</div>
          </div>`;
  }

  private pickerRowHtml(it: PickerItem): string {
    return `<button ${ACP_ATTR.PICK_VAL}="${esc(it.value)}" style="width:100%;text-align:left;padding:5px 8px;border-radius:6px;border:none;cursor:pointer;display:flex;align-items:center;justify-content:space-between;gap:6px;font-size:12px;background:${it.selected ? 'var(--hover)' : 'transparent'};color:${it.selected ? 'var(--text)' : 'var(--text-muted)'};font-weight:${it.selected ? '600' : '400'};">
                        <span style="overflow:hidden;text-overflow:ellipsis;white-space:nowrap;">${esc(it.name)}</span>
                        ${it.selected ? '<span style="width:6px;height:6px;border-radius:999px;background:var(--accent);flex:0 0 auto;"></span>' : ''}
                      </button>`;
  }

  private contextChipHtml(ctx: SchemaContext): string {
    if (!ctx.dbmlPath) return '';
    const label = ctx.selectedTable ? `${ctx.dbmlPath} · ${ctx.selectedTable}` : ctx.dbmlPath;
    return `<div style="display:flex;align-items:center;"><span style="padding:2px 6px;border-radius:4px;background:var(--hover);font-size:11px;color:var(--text-muted);">${esc(label)}</span></div>`;
  }

  private composerHtml(m: AgentPanelViewModel, connected: boolean, busy: boolean): string {
    const action = busy
      ? `<button ${ACP_ATTR.ACT}="${ACP_ACT.CANCEL}" class="btn" style="font-size:11px;padding:4px 9px;">${ACP_TEXT.CANCEL}</button>`
      : `<button ${ACP_ATTR.ACT}="${ACP_ACT.SEND}" class="btn primary" ${connected ? '' : 'disabled'} style="font-size:11px;padding:4px 9px;">${ACP_TEXT.SEND}</button>`;
    return `<div style="padding:10px;border-top:1px solid var(--edge-soft);flex:0 0 auto;">
        ${this.pickerPopupHtml(m)}
        <div style="padding:8px;border-radius:10px;background:var(--sidebar);border:1px solid var(--edge);display:flex;flex-direction:column;gap:8px;">
          ${this.contextChipHtml(m.context)}
          <input ${ACP_ATTR.PROMPT} type="text" ${m.state.commands.length > 0 ? `list="${ACP_COMMANDS_LIST_ID}" ` : ''}placeholder="${ACP_TEXT.PROMPT_PLACEHOLDER}" ${connected ? '' : 'disabled'} style="width:100%;padding:5px 6px;border-radius:6px;border:1px solid var(--edge-soft);background:var(--bg);color:var(--text);font-size:12px;" />${this.commandsDatalistHtml(m.state)}
          <div style="display:flex;align-items:center;justify-content:space-between;gap:6px;">
            <div style="display:flex;flex-wrap:wrap;align-items:center;gap:4px;flex:1 1 auto;min-width:0;">
              ${this.modeSelectorHtml(m.state)}
              ${this.configSelectorsHtml(m.state)}
            </div>
            ${action}
          </div>
        </div>
      </div>`;
  }

  // ---- Eventos ----------------------------------------------------------------------------

  private bindEvents(el: HTMLElement): void {
    this.bindListButtons(el);
    this.bindActButtons(el);
    this.bindPicker(el);
    this.bindPermissions(el);
    this.onAll(el, ACP_ATTR.AUTH, (btn) => {
      const methodId = btn.dataset[ACP_DATASET.AUTH];
      if (methodId) this.actions.authenticate(methodId);
    });
    this.bindPrompt(el);
  }

  private onAll(el: HTMLElement, attr: string, handler: (btn: HTMLButtonElement) => void): void {
    el.querySelectorAll<HTMLButtonElement>(sel(attr)).forEach((btn) => {
      btn.addEventListener('click', () => handler(btn));
    });
  }

  /** Lê e limpa o composer, depois envia. */
  private submitPrompt(el: HTMLElement): void {
    // Em Busy o Enter não envia nem apaga o que o usuário digitou.
    if (this.actions.isBusy()) return;
    const promptEl = el.querySelector<HTMLInputElement>(sel(ACP_ATTR.PROMPT));
    const text = promptEl?.value ?? '';
    if (promptEl) promptEl.value = '';
    this.actions.sendPrompt(text);
  }

  private bindListButtons(el: HTMLElement): void {
    this.onAll(el, ACP_ATTR.QUICK, (btn) => this.actions.quickPrompt(Number(btn.dataset[ACP_DATASET.QUICK])));
    this.onAll(el, ACP_ATTR.RESUME, (btn) => this.actions.resumeSession(btn.dataset[ACP_DATASET.RESUME]));
    this.onAll(el, ACP_ATTR.DEL_SESSION, (btn) => {
      const id = btn.dataset[ACP_DATASET.DEL_SESSION];
      if (id) this.actions.deleteSession(id);
    });
    this.onAll(el, ACP_ATTR.COPY, (btn) => {
      void navigator.clipboard?.writeText(btn.dataset[ACP_DATASET.COPY] ?? '').catch(() => undefined);
    });
    const search = el.querySelector<HTMLInputElement>(sel(ACP_ATTR.AGENT_SEARCH));
    search?.addEventListener('input', () => this.actions.setAgentQuery(search.value));
    search?.addEventListener('keydown', (ev) => {
      if (ev.key !== 'Enter' || ev.isComposing) return;
      ev.preventDefault();
      this.actions.pickFirstAgent();
    });
    this.onAll(el, ACP_ATTR.AGENT, (btn) => this.actions.pickAgent(btn.dataset[ACP_DATASET.AGENT]));
  }

  private bindActButtons(el: HTMLElement): void {
    this.onAll(el, ACP_ATTR.ACT, (btn) => {
      switch (btn.dataset[ACP_DATASET.ACT]) {
        case ACP_ACT.TOGGLE_SESSIONS:
          return this.actions.toggleSessions();
        case ACP_ACT.TOGGLE_MENU:
          return this.actions.toggleMenu();
        case ACP_ACT.TOGGLE_CONFIG:
          return this.actions.toggleConfig();
        case ACP_ACT.SAVE_CONNECT: {
          const cmdEl = el.querySelector<HTMLInputElement>(sel(ACP_ATTR.CMD));
          const argsEl = el.querySelector<HTMLInputElement>(sel(ACP_ATTR.ARGS));
          return this.actions.saveConnect(cmdEl?.value ?? '', argsEl?.value ?? '');
        }
        case ACP_ACT.DISCONNECT:
          return this.actions.disconnect();
        case ACP_ACT.CLOSE:
          return this.actions.close();
        case ACP_ACT.SEND:
          return this.submitPrompt(el);
        case ACP_ACT.CANCEL:
          return this.actions.cancel();
        case ACP_ACT.REFRESH_AGENTS:
          return this.actions.refreshAgents();
        case ACP_ACT.TOGGLE_ALL_AGENTS:
          return this.actions.toggleAllAgents();
        case ACP_ACT.RETRY:
          return this.actions.retry();
      }
    });
  }

  private bindPicker(el: HTMLElement): void {
    this.onAll(el, ACP_ATTR.OPEN_PICKER, (btn) => {
      if (this.actions.togglePicker(btn.dataset[ACP_DATASET.OPEN_PICKER] ?? null)) {
        el.querySelector<HTMLInputElement>(sel(ACP_ATTR.PICKER_SEARCH))?.focus();
      }
    });

    el.querySelector<HTMLButtonElement>(sel(ACP_ATTR.CLOSE_PICKER))?.addEventListener('click', () => {
      this.actions.closePicker();
    });

    const pickerSearch = el.querySelector<HTMLInputElement>(sel(ACP_ATTR.PICKER_SEARCH));
    pickerSearch?.addEventListener('input', () => {
      const query = pickerSearch.value;
      const pos = pickerSearch.selectionStart ?? query.length;
      this.actions.setPickerQuery(query);
      const refreshed = el.querySelector<HTMLInputElement>(sel(ACP_ATTR.PICKER_SEARCH));
      if (refreshed) {
        refreshed.focus();
        refreshed.setSelectionRange(pos, pos);
      }
    });

    this.onAll(el, ACP_ATTR.PICK_VAL, (btn) => this.actions.pickValue(btn.dataset[ACP_DATASET.PICK_VAL]));
  }

  private bindPermissions(el: HTMLElement): void {
    this.onAll(el, ACP_ATTR.PERM, (btn) => {
      const requestId = btn.dataset[ACP_DATASET.PERM];
      if (!requestId) return;
      this.actions.resolvePermission(requestId, btn.dataset[ACP_DATASET.OPT]);
    });
  }

  private bindPrompt(el: HTMLElement): void {
    const promptEl = el.querySelector<HTMLInputElement>(sel(ACP_ATTR.PROMPT));
    promptEl?.addEventListener('keydown', (ev) => {
      if (ev.key === 'Enter' && !ev.shiftKey) {
        ev.preventDefault();
        this.submitPrompt(el);
      }
    });
  }
}
