/**
 * Zed-style collapsible Web Agent Panel for ACP (Agent Client Protocol),
 * with persisted sessions (resume & delete), live ACP Registry discovery,
 * 1-click Download/Use + progress bar, and native Mode/Model selectors.
 */

import {
  AcpChatEntry,
  AcpPanelState,
  AgentCommand,
  AgentEvent,
  AgentProfile,
  BUILTIN_EXTERNAL_AGENTS,
  SchemaContext,
  applyAcpEvent,
  createAcpPanelState,
  parseAgentProfile,
  pushAcpEntry,
} from './acp-protocol';
import {
  ACP_MAX_SAVED_SESSIONS,
  ACP_PANEL_ID,
  ACP_PANEL_WIDTH_PX,
  ACP_QUICK_PROMPTS,
  ACP_SESSIONS_STORAGE_KEY,
  ACP_STORAGE_KEY,
} from './constants';
import { iconSvg as ICON } from './icons';

interface StoredProfile {
  command: string;
  args: string;
  label?: string;
}

export interface SavedWebSession {
  id: string;
  title: string;
  profile: AgentProfile;
  updatedAt: number;
  messages: AcpChatEntry[];
}

function escapeHtml(raw: string): string {
  return raw
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function renderInlineMarkdown(escaped: string): string {
  return escaped
    .replace(
      /`([^`]+)`/g,
      '<code style="font-family:var(--font-mono);color:var(--accent);background:var(--hover);padding:1px 4px;border-radius:4px;font-size:11px;">$1</code>'
    )
    .replace(/\*\*([^*]+)\*\*/g, '<strong style="font-weight:600;color:var(--text);">$1</strong>')
    .replace(
      /\[([^\]]+)\]\(([^)]+)\)/g,
      '<span style="color:var(--accent);text-decoration:underline;">$1</span>'
    )
    .replace(/(^|[^*])\*([^*]+)\*/g, '$1<em>$2</em>');
}

function renderMarkdownHtml(raw: string): string {
  const lines = raw.split('\n');
  const out: string[] = [];
  let inCode = false;
  let codeLines: string[] = [];

  for (const line of lines) {
    const trimmed = line.trim();
    if (trimmed.startsWith('```')) {
      if (inCode) {
        out.push(
          `<pre style="margin:4px 0;padding:8px;border-radius:6px;background:var(--sidebar);border:1px solid var(--edge-soft);font-family:var(--font-mono);font-size:11px;overflow-x:auto;white-space:pre-wrap;">${escapeHtml(codeLines.join('\n'))}</pre>`
        );
        codeLines = [];
        inCode = false;
      } else {
        inCode = true;
      }
      continue;
    }
    if (inCode) {
      codeLines.push(line);
      continue;
    }
    if (!trimmed) {
      out.push('<div style="height:4px;"></div>');
      continue;
    }
    if (trimmed === '---' || trimmed === '***') {
      out.push('<hr style="border:none;border-top:1px solid var(--edge-soft);margin:6px 0;" />');
      continue;
    }
    const headingMatch = trimmed.match(/^#{1,4}\s+(.+)$/);
    if (headingMatch) {
      out.push(
        `<div style="padding-top:6px;font-size:13px;font-weight:600;color:var(--text);">${renderInlineMarkdown(escapeHtml(headingMatch[1]))}</div>`
      );
      continue;
    }
    const bulletMatch = trimmed.match(/^[*-]\s+(.+)$/);
    if (bulletMatch) {
      out.push(
        `<div style="display:flex;align-items:flex-start;gap:6px;padding-left:4px;"><span style="width:4px;height:4px;border-radius:999px;background:var(--text-faint);margin-top:7px;flex:0 0 auto;"></span><div style="flex:1 1 auto;min-width:0;">${renderInlineMarkdown(escapeHtml(bulletMatch[1]))}</div></div>`
      );
      continue;
    }
    out.push(`<div>${renderInlineMarkdown(escapeHtml(line))}</div>`);
  }

  if (inCode && codeLines.length > 0) {
    out.push(
      `<pre style="margin:4px 0;padding:8px;border-radius:6px;background:var(--sidebar);border:1px solid var(--edge-soft);font-family:var(--font-mono);font-size:11px;overflow-x:auto;white-space:pre-wrap;">${escapeHtml(codeLines.join('\n'))}</pre>`
    );
  }
  return out.join('');
}

function loadStoredProfile(): StoredProfile {
  try {
    const raw = window.localStorage.getItem(ACP_STORAGE_KEY);
    if (!raw) return { command: '', args: '' };
    const parsed = JSON.parse(raw) as Partial<StoredProfile>;
    return {
      command: typeof parsed.command === 'string' ? parsed.command : '',
      args: typeof parsed.args === 'string' ? parsed.args : '',
      label: typeof parsed.label === 'string' ? parsed.label : '',
    };
  } catch {
    return { command: '', args: '' };
  }
}

function saveStoredProfile(profile: StoredProfile): void {
  try {
    window.localStorage.setItem(ACP_STORAGE_KEY, JSON.stringify(profile));
  } catch {
    // Ignore storage quota or sandbox restrictions.
  }
}

function loadSavedSessions(): SavedWebSession[] {
  try {
    const raw = window.localStorage.getItem(ACP_SESSIONS_STORAGE_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return (parsed as SavedWebSession[])
      .filter((s) => s && typeof s.id === 'string' && s.profile && typeof s.profile.command === 'string')
      .sort((a, b) => (b.updatedAt ?? 0) - (a.updatedAt ?? 0));
  } catch {
    return [];
  }
}

function persistSavedSessions(sessions: SavedWebSession[]): void {
  try {
    window.localStorage.setItem(
      ACP_SESSIONS_STORAGE_KEY,
      JSON.stringify(sessions.slice(0, ACP_MAX_SAVED_SESSIONS))
    );
  } catch {
    // Ignore storage quota or sandbox restrictions.
  }
}

export interface AgentPanelHost {
  sendCommand(command: AgentCommand): void;
  getSchemaContext(): SchemaContext;
  onClose?(): void;
}

export class AgentPanelController {
  public open = false;
  public menuOpen = false;
  public sessionsOpen = false;
  public configOpen = false;
  private openPickerKey: string | null = null;
  private pickerQuery = '';
  public readonly state: AcpPanelState = createAcpPanelState();
  public savedSessions: SavedWebSession[] = loadSavedSessions();
  private activeThreadId: string | null = null;
  private activeProfile: AgentProfile | null = null;
  private stored: StoredProfile = loadStoredProfile();
  private container: HTMLElement | null = null;
  private host: AgentPanelHost;

  constructor(host: AgentPanelHost) {
    this.host = host;
  }

  public mount(container: HTMLElement): void {
    this.container = container;
    this.container.id = ACP_PANEL_ID;
    this.render();
  }

  public toggle(): void {
    this.open = !this.open;
    if (this.open) {
      this.host.sendCommand({ type: 'listAgents' });
    } else {
      this.menuOpen = false;
      this.sessionsOpen = false;
    }
    this.render();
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
    if (event.type === 'turnCompleted') {
      this.persistActiveSession();
    }
    this.render();
  }

  private persistActiveSession(): void {
    if (!this.activeThreadId || !this.activeProfile) return;
    const firstUser = this.state.messages.find((m) => m.role === 'user');
    const rawTitle = firstUser?.text.split('\n')[0]?.trim() ?? '';
    const title =
      rawTitle.length > 0
        ? rawTitle.length > 48
          ? `${rawTitle.slice(0, 48)}…`
          : rawTitle
        : `New ${this.activeProfile.label || this.activeProfile.command} Thread`;

    const updated: SavedWebSession = {
      id: this.activeThreadId,
      title,
      profile: { ...this.activeProfile, args: [...this.activeProfile.args] },
      updatedAt: Date.now(),
      messages: this.state.messages.map((m) => ({ ...m })),
    };
    this.savedSessions = [
      updated,
      ...this.savedSessions.filter((s) => s.id !== updated.id),
    ].slice(0, ACP_MAX_SAVED_SESSIONS);
    persistSavedSessions(this.savedSessions);
  }

  private deleteSession(sessionId: string): void {
    this.savedSessions = this.savedSessions.filter((s) => s.id !== sessionId);
    persistSavedSessions(this.savedSessions);
    if (this.activeThreadId === sessionId) {
      this.host.sendCommand({ type: 'disconnect' });
      this.state.messages = [];
      this.activeThreadId = null;
      this.activeProfile = null;
    }
    this.render();
  }

  private resumeSession(saved: SavedWebSession): void {
    this.activeThreadId = saved.id;
    this.activeProfile = { ...saved.profile, args: [...saved.profile.args] };
    this.state.messages = saved.messages.map((m) => ({ ...m }));
    this.state.agentName = saved.profile.label || saved.profile.command;
    this.menuOpen = false;
    this.sessionsOpen = false;
    this.configOpen = false;
    this.host.sendCommand({ type: 'connect', profile: this.activeProfile });
    this.render();
  }

  private connectProfile(profile: AgentProfile): void {
    if (!profile.command.trim()) {
      this.configOpen = true;
      this.render();
      return;
    }
    this.stored = {
      command: profile.command,
      args: profile.args.join(' '),
      label: profile.label,
    };
    saveStoredProfile(this.stored);
    this.activeThreadId = `thread-${Date.now()}`;
    this.activeProfile = { ...profile, args: [...profile.args] };
    this.state.messages = [];
    this.state.agentName = profile.label || profile.command;
    this.menuOpen = false;
    this.sessionsOpen = false;
    this.configOpen = false;
    this.persistActiveSession();
    this.host.sendCommand({ type: 'connect', profile });
    this.render();
  }

  public render(): void {
    const el = this.container;
    if (!el) return;

    if (!this.open) {
      el.style.display = 'none';
      return;
    }

    el.style.display = 'flex';
    el.style.width = `${ACP_PANEL_WIDTH_PX}px`;
    el.style.flex = '0 0 auto';
    el.style.flexDirection = 'column';
    el.style.borderLeft = '1px solid var(--edge)';
    el.style.background = 'var(--surface)';
    el.style.height = '100%';
    el.style.overflow = 'hidden';

    const connected = this.state.state === 'ready' || this.state.state === 'busy';
    const busy = this.state.state === 'busy';

    const statusDotColor =
      this.state.state === 'ready'
        ? 'var(--ok)'
        : this.state.state === 'busy' || this.state.state === 'connecting'
          ? 'var(--accent)'
          : 'var(--text-faint)';

    const firstUser = this.state.messages.find((m) => m.role === 'user')?.text.split('\n')[0]?.trim();
    const headerTitle = firstUser
      ? firstUser.length > 34
        ? `${firstUser.slice(0, 34)}…`
        : firstUser
      : this.state.agentName
        ? `New ${this.state.agentName} Thread`
        : 'ACP Agent';

    const sessionsDrawerHtml = this.sessionsOpen
      ? `<div style="padding:8px;max-height:260px;overflow-y:auto;border-bottom:1px solid var(--edge);background:var(--sidebar);display:flex;flex-direction:column;gap:4px;">
          <div style="padding:0 6px 2px;font-size:11px;font-weight:500;color:var(--text-faint);">Saved Sessions</div>
          ${
            this.savedSessions.length === 0
              ? '<div style="padding:8px 6px;font-size:12px;color:var(--text-muted);">No saved sessions yet. Start a thread with + to save it automatically.</div>'
              : this.savedSessions
                  .map((s) => {
                    const active = s.id === this.activeThreadId;
                    const agentName = s.profile.label || s.profile.command;
                    return `<div style="display:flex;align-items:center;justify-content:space-between;gap:6px;padding:5px 6px;border-radius:6px;${active ? 'background:var(--hover);' : ''}">
                      <button data-acp-resume="${escapeHtml(s.id)}" style="flex:1 1 auto;min-width:0;text-align:left;background:transparent;border:none;cursor:pointer;padding:0;display:flex;flex-direction:column;gap:2px;">
                        <span style="font-size:12px;font-weight:${active ? '600' : '400'};color:var(--text);overflow:hidden;text-overflow:ellipsis;white-space:nowrap;">${escapeHtml(s.title)}</span>
                        <span style="font-size:11px;color:var(--text-faint);">${escapeHtml(agentName)} · ${s.messages.length} msgs</span>
                      </button>
                      <button data-acp-del-session="${escapeHtml(s.id)}" class="ib sm" title="Delete session">${ICON('Trash', 12)}</button>
                    </div>`;
                  })
                  .join('')
          }
        </div>`
      : '';

    const showAgentPicker =
      this.menuOpen ||
      (this.state.state === 'disconnected' &&
        this.state.messages.length === 0 &&
        !this.configOpen &&
        !this.sessionsOpen);

    const agentPickerHtml = showAgentPicker
      ? `<div style="padding:8px;max-height:270px;overflow-y:auto;border-bottom:1px solid var(--edge);background:var(--sidebar);display:flex;flex-direction:column;gap:2px;">
          <div style="padding:0 6px 4px;font-size:11px;font-weight:500;color:var(--text-faint);">External Agents</div>
          ${this.state.agents
            .map((a) => {
              const canDownload = Boolean(a.downloadUrl) || a.command === 'npx' || a.command === 'uvx';
              const actionLabel = a.installed ? 'Use' : canDownload ? 'Download' : 'Not found';
              const actionColor = a.installed
                ? 'var(--ok)'
                : canDownload
                  ? 'var(--accent)'
                  : 'var(--text-faint)';
              return `<button data-acp-agent="${escapeHtml(a.id)}" class="btn" style="justify-content:space-between;text-align:left;width:100%;padding:5px 8px;font-size:12px;background:transparent;border:none;">
                <span style="display:flex;align-items:center;gap:7px;">
                  <span style="width:6px;height:6px;border-radius:999px;background:${actionColor};flex:0 0 auto;"></span>
                  <span>${escapeHtml(a.label)}</span>
                </span>
                <span style="font-size:10px;font-weight:600;color:${actionColor};padding:2px 6px;border-radius:4px;background:var(--hover);">${actionLabel}</span>
              </button>`;
            })
            .join('')}
          <div style="margin-top:4px;padding-top:4px;border-top:1px solid var(--edge-soft);">
            <button data-acp-act="toggle-config" class="btn" style="width:100%;justify-content:flex-start;gap:6px;padding:5px 8px;font-size:12px;background:transparent;border:none;color:var(--text-muted);">
              ${ICON('Plus', 12)}<span>Add More Agents</span>
            </button>
          </div>
        </div>`
      : '';

    const configHtml = this.configOpen
      ? `<div style="padding:10px;border-bottom:1px solid var(--edge);background:var(--sidebar);display:flex;flex-direction:column;gap:6px;">
          <div style="font-size:12px;font-weight:600;color:var(--text);">Custom ACP Agent</div>
          <input data-acp-cmd type="text" value="${escapeHtml(this.stored.command)}" placeholder="e.g. agy, claude-code-acp, gemini" style="width:100%;padding:5px 8px;border-radius:6px;border:1px solid var(--edge);background:var(--bg);color:var(--text);font-size:12px;" />
          <input data-acp-args type="text" value="${escapeHtml(this.stored.args)}" placeholder="Arguments (optional)" style="width:100%;padding:5px 8px;border-radius:6px;border:1px solid var(--edge);background:var(--bg);color:var(--text);font-size:12px;" />
          <div style="display:flex;justify-content:flex-end;">
            <button data-acp-act="save-connect" class="btn primary" style="font-size:11px;padding:4px 10px;">Connect</button>
          </div>
        </div>`
      : '';

    const progressHtml = this.state.installProgress
      ? (() => {
          const p = this.state.installProgress;
          const pct =
            p.totalBytes && p.totalBytes > 0
              ? Math.min(100, Math.round((p.downloadedBytes / p.totalBytes) * 100))
              : p.downloadedBytes > 0
                ? 55
                : 35;
          const detail =
            p.totalBytes && p.totalBytes > 0
              ? `${p.stage} · ${(p.downloadedBytes / 1048576).toFixed(1)} / ${(p.totalBytes / 1048576).toFixed(1)} MB (${pct}%)`
              : p.downloadedBytes > 0
                ? `${p.stage} · ${(p.downloadedBytes / 1048576).toFixed(1)} MB`
                : p.stage;
          return `<div style="padding:10px;border:1px solid var(--edge);border-radius:8px;background:var(--sidebar);display:flex;flex-direction:column;gap:6px;">
            <div style="font-size:12px;font-weight:600;color:var(--text);">Setting up ${escapeHtml(p.label)}</div>
            <div style="font-size:11px;color:var(--text-muted);">${escapeHtml(detail)}</div>
            <div style="width:100%;height:5px;border-radius:999px;background:var(--hover);overflow:hidden;">
              <div style="height:100%;width:${pct}%;background:var(--accent);border-radius:999px;transition:width 120ms ease;"></div>
            </div>
          </div>`;
        })()
      : '';

    const emptyConnectedHtml =
      connected && this.state.messages.length === 0 && !this.state.installProgress
        ? `<div style="padding-top:14px;display:flex;flex-direction:column;gap:8px;">
            <div style="font-size:13px;font-weight:600;color:var(--text);">${escapeHtml(this.state.agentName || 'Agent ready')}</div>
            <div style="font-size:12px;color:var(--text-muted);line-height:1.4;">Edits apply directly to your DBML buffer with full undo support.</div>
            ${ACP_QUICK_PROMPTS.map(
              (q, idx) =>
                `<button data-acp-quick="${idx}" style="text-align:left;padding:7px 10px;border-radius:7px;border:1px solid var(--edge-soft);background:var(--sidebar);color:var(--text-muted);font-size:12px;cursor:pointer;">${escapeHtml(q)}</button>`
            ).join('')}
          </div>`
        : '';

    const entriesHtml = this.state.messages
      .map((entry) => {
        if (entry.role === 'user') {
          return `<div style="padding:8px 10px;border-radius:8px;background:var(--hover);font-size:12px;color:var(--text);white-space:pre-wrap;word-break:break-word;">${escapeHtml(entry.text)}</div>`;
        }
        if (entry.role === 'assistant') {
          return `<div style="padding:2px;font-size:12px;line-height:1.55;color:var(--text);display:flex;flex-direction:column;gap:4px;word-break:break-word;">${renderMarkdownHtml(entry.text)}</div>`;
        }
        if (entry.role === 'thought') {
          return `<div style="padding:4px 8px;border-left:1px solid var(--edge);font-size:12px;color:var(--text-faint);white-space:pre-wrap;word-break:break-word;">${escapeHtml(entry.text)}</div>`;
        }
        if (entry.role === 'tool') {
          return `<div style="padding:5px 8px;border-radius:6px;background:var(--sidebar);border:1px solid var(--edge-soft);display:flex;align-items:center;justify-content:space-between;gap:6px;font-size:11px;">
            <span style="color:var(--text-muted);overflow:hidden;text-overflow:ellipsis;white-space:nowrap;">${escapeHtml(entry.text)}</span>
            <span style="color:var(--text-faint);flex:0 0 auto;">${escapeHtml(entry.toolStatus || 'running')}</span>
          </div>`;
        }
        const cleanErr = entry.text
          .replace(/^ACP protocol error:\s*/i, '')
          .replace(/^Internal error:\s*/i, '')
          .replace(/:\s*\{[\s\S]*\}\s*$/, '')
          .trim();
        return `<div style="padding:10px;border-radius:8px;background:var(--sidebar);border:1px solid var(--danger);display:flex;flex-direction:column;gap:6px;">
          <div style="font-size:12px;font-weight:600;color:var(--danger);">Could not start agent</div>
          <div style="font-size:12px;color:var(--text);line-height:1.45;word-break:break-word;">${renderInlineMarkdown(escapeHtml(cleanErr))}</div>
          <div style="display:flex;gap:6px;padding-top:2px;">
            <button data-acp-act="toggle-menu" class="btn" style="font-size:11px;padding:3px 8px;">Choose another agent</button>
          </div>
        </div>`;
      })
      .join('');

    const permsHtml = this.state.pendingPermissions
      .filter((p) => !p.resolved)
      .map((perm) => {
        const opts = perm.options
          .map(
            (opt) =>
              `<button data-acp-perm="${escapeHtml(perm.requestId)}" data-acp-opt="${escapeHtml(opt.optionId)}" class="btn primary" style="font-size:11px;padding:3px 8px;">${escapeHtml(opt.name)}</button>`
          )
          .join('');
        return `<div style="padding:9px;border:1px solid var(--accent);border-radius:8px;background:var(--sidebar);display:flex;flex-direction:column;gap:6px;">
          <div style="font-size:12px;font-weight:600;color:var(--text);">Permission required: ${escapeHtml(perm.title)}</div>
          <div style="display:flex;flex-wrap:wrap;gap:6px;">
            ${opts}
            <button data-acp-perm="${escapeHtml(perm.requestId)}" data-acp-deny="1" class="btn" style="font-size:11px;padding:3px 8px;">Deny</button>
          </div>
        </div>`;
      })
      .join('');

    const modeSelectorHtml =
      this.state.modes.length > 0
        ? (() => {
            const cur =
              this.state.modes.find((m) => m.id === this.state.currentModeId) ?? this.state.modes[0];
            return `<button data-acp-open-picker="__mode__" class="btn" style="font-size:11px;padding:3px 7px;background:transparent;border:1px solid var(--edge-soft);">${escapeHtml(cur.name)} ▾</button>`;
          })()
        : '';

    const hasModes = this.state.modes.length > 0;
    const configSelectorsHtml = this.state.configOptions
      .filter((o) => o.choices.length > 0 && !(hasModes && o.category === 'mode'))
      .map((opt) => {
        const cur = opt.choices.find((c) => c.value === opt.currentValue) ?? opt.choices[0];
        return `<button data-acp-open-picker="${escapeHtml(opt.id)}" title="${escapeHtml(opt.name)}" class="btn" style="font-size:11px;padding:3px 7px;background:transparent;border:1px solid var(--edge-soft);max-width:160px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;">${escapeHtml(cur.name)} ▾</button>`;
      })
      .join('');

    const pickerPopupHtml = this.openPickerKey
      ? (() => {
          const q = this.pickerQuery.trim().toLowerCase();
          let title = '';
          let items: Array<{ value: string; name: string; selected: boolean }> = [];
          if (this.openPickerKey === '__mode__') {
            title = 'Select Mode';
            items = this.state.modes
              .filter((m) => !q || m.name.toLowerCase().includes(q) || m.id.toLowerCase().includes(q))
              .map((m) => ({ value: m.id, name: m.name, selected: m.id === this.state.currentModeId }));
          } else {
            const opt = this.state.configOptions.find((o) => o.id === this.openPickerKey);
            if (opt) {
              title = opt.name;
              items = opt.choices
                .filter((c) => !q || c.name.toLowerCase().includes(q) || c.value.toLowerCase().includes(q))
                .map((c) => ({ value: c.value, name: c.name, selected: c.value === opt.currentValue }));
            }
          }
          const rows =
            items.length === 0
              ? '<div style="padding:8px;font-size:11px;color:var(--text-faint);">No matching options</div>'
              : items
                  .map(
                    (it) =>
                      `<button data-acp-pick-val="${escapeHtml(it.value)}" style="width:100%;text-align:left;padding:5px 8px;border-radius:6px;border:none;cursor:pointer;display:flex;align-items:center;justify-content:space-between;gap:6px;font-size:12px;background:${it.selected ? 'var(--hover)' : 'transparent'};color:${it.selected ? 'var(--text)' : 'var(--text-muted)'};font-weight:${it.selected ? '600' : '400'};">
                        <span style="overflow:hidden;text-overflow:ellipsis;white-space:nowrap;">${escapeHtml(it.name)}</span>
                        ${it.selected ? '<span style="width:6px;height:6px;border-radius:999px;background:var(--accent);flex:0 0 auto;"></span>' : ''}
                      </button>`
                  )
                  .join('');
          return `<div style="margin-bottom:6px;padding:8px;border-radius:10px;background:var(--sidebar);border:1px solid var(--edge);display:flex;flex-direction:column;gap:6px;">
            <div style="display:flex;align-items:center;justify-content:space-between;">
              <span style="font-size:11px;font-weight:600;color:var(--text-muted);">${escapeHtml(title)}</span>
              <button data-acp-close-picker class="ib sm">${ICON('X', 12)}</button>
            </div>
            <input data-acp-picker-search type="text" value="${escapeHtml(this.pickerQuery)}" placeholder="Search…" style="width:100%;padding:5px 7px;border-radius:6px;border:1px solid var(--edge-soft);background:var(--bg);color:var(--text);font-size:12px;" />
            <div style="max-height:210px;overflow-y:auto;display:flex;flex-direction:column;gap:2px;">${rows}</div>
          </div>`;
        })()
      : '';

    const ctx = this.host.getSchemaContext();
    const ctxChip = ctx.dbmlPath
      ? `<div style="display:flex;align-items:center;"><span style="padding:2px 6px;border-radius:4px;background:var(--hover);font-size:11px;color:var(--text-muted);">${escapeHtml(ctx.selectedTable ? `${ctx.dbmlPath} · ${ctx.selectedTable}` : ctx.dbmlPath)}</span></div>`
      : '';

    el.innerHTML = `
      <div style="height:38px;padding:0 10px;background:var(--chrome);border-bottom:1px solid var(--edge-soft);display:flex;align-items:center;justify-content:space-between;gap:6px;flex:0 0 auto;">
        <div style="display:flex;align-items:center;gap:7px;min-width:0;flex:1 1 auto;">
          <span style="width:7px;height:7px;border-radius:999px;background:${statusDotColor};flex:0 0 auto;"></span>
          <span style="font-size:12px;font-weight:600;color:var(--text);overflow:hidden;text-overflow:ellipsis;white-space:nowrap;">${escapeHtml(headerTitle)}</span>
        </div>
        <div style="display:flex;align-items:center;gap:2px;flex:0 0 auto;">
          <button data-acp-act="toggle-sessions" class="ib sm" title="Saved Sessions" style="width:auto;padding:0 5px;gap:3px;">${ICON('List', 13)}${this.savedSessions.length > 0 ? `<span style="font-size:10px;color:var(--text-faint);">${this.savedSessions.length}</span>` : ''}</button>
          <button data-acp-act="toggle-menu" class="ib sm" title="New External Agent Thread">${ICON('Plus', 14)}</button>
          ${connected ? '<button data-acp-act="disconnect" class="btn" style="font-size:11px;padding:2px 6px;">Stop</button>' : ''}
          <button data-acp-act="close" class="ib sm" title="Close Agent Panel">${ICON('X', 14)}</button>
        </div>
      </div>
      ${sessionsDrawerHtml}
      ${agentPickerHtml}
      ${configHtml}
      <div data-acp-transcript style="flex:1 1 auto;overflow-y:auto;padding:12px;display:flex;flex-direction:column;gap:10px;">
        ${progressHtml}
        ${emptyConnectedHtml}
        ${entriesHtml}
        ${permsHtml}
      </div>
      <div style="padding:10px;border-top:1px solid var(--edge-soft);flex:0 0 auto;">
        ${pickerPopupHtml}
        <div style="padding:8px;border-radius:10px;background:var(--sidebar);border:1px solid var(--edge);display:flex;flex-direction:column;gap:8px;">
          ${ctxChip}
          <input data-acp-prompt type="text" placeholder="Ask about this schema… (Enter to send)" ${connected ? '' : 'disabled'} style="width:100%;padding:5px 6px;border-radius:6px;border:1px solid var(--edge-soft);background:var(--bg);color:var(--text);font-size:12px;" />
          <div style="display:flex;align-items:center;justify-content:space-between;gap:6px;">
            <div style="display:flex;flex-wrap:wrap;align-items:center;gap:4px;flex:1 1 auto;min-width:0;">
              ${modeSelectorHtml}
              ${configSelectorsHtml}
            </div>
            ${
              busy
                ? '<button data-acp-act="cancel" class="btn" style="font-size:11px;padding:4px 9px;">Cancel</button>'
                : `<button data-acp-act="send" class="btn primary" ${connected ? '' : 'disabled'} style="font-size:11px;padding:4px 9px;">Send</button>`
            }
          </div>
        </div>
      </div>
    `;

    this.bindEvents(el);
  }

  private sendPromptText(rawText: string): void {
    const text = rawText.trim();
    if (!text) return;
    pushAcpEntry(this.state, { role: 'user', text });
    this.persistActiveSession();
    const context = this.host.getSchemaContext();
    this.host.sendCommand({ type: 'sendPrompt', text, context });
    this.render();
  }

  private bindEvents(el: HTMLElement): void {
    const sendPrompt = () => {
      const promptEl = el.querySelector<HTMLInputElement>('[data-acp-prompt]');
      const text = promptEl?.value ?? '';
      if (promptEl) promptEl.value = '';
      this.sendPromptText(text);
    };

    el.querySelectorAll<HTMLButtonElement>('[data-acp-quick]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const idx = Number(btn.dataset.acpQuick);
        const prompt = ACP_QUICK_PROMPTS[idx];
        if (prompt) this.sendPromptText(prompt);
      });
    });

    el.querySelectorAll<HTMLButtonElement>('[data-acp-resume]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const id = btn.dataset.acpResume;
        const found = this.savedSessions.find((s) => s.id === id);
        if (found) this.resumeSession(found);
      });
    });

    el.querySelectorAll<HTMLButtonElement>('[data-acp-del-session]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const id = btn.dataset.acpDelSession;
        if (id) this.deleteSession(id);
      });
    });

    el.querySelectorAll<HTMLButtonElement>('[data-acp-agent]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const id = btn.dataset.acpAgent;
        const found =
          this.state.agents.find((a) => a.id === id) ??
          BUILTIN_EXTERNAL_AGENTS.find((a) => a.id === id);
        if (!found) return;
        if (found.installed) {
          this.connectProfile({ label: found.label, command: found.command, args: [...found.args] });
        } else {
          this.menuOpen = false;
          this.sessionsOpen = false;
          this.configOpen = false;
          this.activeThreadId = `thread-${Date.now()}`;
          this.activeProfile = { label: found.label, command: found.command, args: [...found.args] };
          this.state.messages = [];
          this.state.agentName = found.label;
          this.state.installProgress = {
            agentId: found.id,
            label: found.label,
            stage: 'Preparing download…',
            downloadedBytes: 0,
          };
          this.persistActiveSession();
          this.host.sendCommand({ type: 'installAndConnect', agent: found });
          this.render();
        }
      });
    });

    el.querySelectorAll<HTMLButtonElement>('[data-acp-act]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const act = btn.dataset.acpAct;
        if (act === 'toggle-sessions') {
          this.sessionsOpen = !this.sessionsOpen;
          if (this.sessionsOpen) this.menuOpen = false;
          this.render();
        } else if (act === 'toggle-menu') {
          this.menuOpen = !this.menuOpen;
          if (this.menuOpen) {
            this.sessionsOpen = false;
            this.host.sendCommand({ type: 'listAgents' });
          }
          this.render();
        } else if (act === 'toggle-config') {
          this.menuOpen = false;
          this.configOpen = !this.configOpen;
          this.render();
        } else if (act === 'save-connect') {
          const cmdEl = el.querySelector<HTMLInputElement>('[data-acp-cmd]');
          const argsEl = el.querySelector<HTMLInputElement>('[data-acp-args]');
          const profile = parseAgentProfile(cmdEl?.value ?? '', argsEl?.value ?? '', '');
          this.connectProfile(profile);
        } else if (act === 'disconnect') {
          this.host.sendCommand({ type: 'disconnect' });
        } else if (act === 'close') {
          this.close();
        } else if (act === 'send') {
          sendPrompt();
        } else if (act === 'cancel') {
          this.host.sendCommand({ type: 'cancelTurn' });
        }
      });
    });

    el.querySelectorAll<HTMLButtonElement>('[data-acp-open-picker]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const key = btn.dataset.acpOpenPicker ?? null;
        this.openPickerKey = this.openPickerKey === key ? null : key;
        this.pickerQuery = '';
        this.render();
        if (this.openPickerKey) {
          el.querySelector<HTMLInputElement>('[data-acp-picker-search]')?.focus();
        }
      });
    });

    el.querySelector<HTMLButtonElement>('[data-acp-close-picker]')?.addEventListener('click', () => {
      this.openPickerKey = null;
      this.pickerQuery = '';
      this.render();
    });

    const pickerSearch = el.querySelector<HTMLInputElement>('[data-acp-picker-search]');
    pickerSearch?.addEventListener('input', () => {
      this.pickerQuery = pickerSearch.value;
      const pos = pickerSearch.selectionStart ?? this.pickerQuery.length;
      this.render();
      const refreshed = el.querySelector<HTMLInputElement>('[data-acp-picker-search]');
      if (refreshed) {
        refreshed.focus();
        refreshed.setSelectionRange(pos, pos);
      }
    });

    el.querySelectorAll<HTMLButtonElement>('[data-acp-pick-val]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const value = btn.dataset.acpPickVal;
        const key = this.openPickerKey;
        if (!value || !key) return;
        if (key === '__mode__') {
          this.state.currentModeId = value;
          this.host.sendCommand({ type: 'setMode', modeId: value });
        } else {
          const opt = this.state.configOptions.find((o) => o.id === key);
          if (opt) opt.currentValue = value;
          this.host.sendCommand({ type: 'setConfigOption', configId: key, value });
        }
        this.openPickerKey = null;
        this.pickerQuery = '';
        this.render();
      });
    });

    el.querySelectorAll<HTMLButtonElement>('[data-acp-perm]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const requestId = btn.dataset.acpPerm;
        if (!requestId) return;
        const perm = this.state.pendingPermissions.find((p) => p.requestId === requestId);
        if (perm) perm.resolved = true;
        const optionId = btn.dataset.acpOpt;
        const decision = optionId
          ? ({ outcome: 'selected', optionId } as const)
          : ({ outcome: 'cancelled' } as const);
        this.host.sendCommand({ type: 'resolvePermission', requestId, decision });
        this.render();
      });
    });

    const promptEl = el.querySelector<HTMLInputElement>('[data-acp-prompt]');
    promptEl?.addEventListener('keydown', (ev) => {
      if (ev.key === 'Enter' && !ev.shiftKey) {
        ev.preventDefault();
        sendPrompt();
      }
    });
  }
}
