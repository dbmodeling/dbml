/**
 * Preferências de aparência (`PrefsStore`) e snapshots de sessão por documento em `localStorage` (`SessionStore`).
 */

import {
  BARS_DEFAULT,
  COLLAB_P2P_SETTINGS,
  DIFF_PANE_ID,
  LOCAL_SESSION_PREFIX,
  MAX_LOCAL_SESSIONS,
  type RailHideableId,
  type RailSide,
  type ToolsDock,
} from '../constants';
import { SessionSnapshot } from '../types';
import { Mode } from '../glass';
import { Language, systemLanguage } from '../i18n';
import { parseRailHidden, parseRailSide, parseToolsDock } from './bars-layout';
import { normalizeStunServers } from './collab-p2p';
import { UI_STEPS } from './shared';
import { WorkbenchPart } from './part';

export interface Prefs {
  mode: Mode;
  lang: Language;
  uiScale: number;
  translucent: boolean;
  autoHide: boolean;
  inspector: boolean;
  sidebar: boolean;
  legend: boolean;
  /** Minimapa escolhido pelo usuário; `null` = nunca escolheu (abre só em diagramas grandes, #251). */
  minimapOpen: boolean | null;
  /** Export SQL inclui `INSERT` dos `Records`. */
  sqlRecords: boolean;
  /** `collab.p2p.allowAsGuest`: o convidado pode tentar a conexão direta (padrão `true`). */
  collabP2pAllowAsGuest: boolean;
  /** `collab.p2p.stunServers`: no máximo 2 públicos por padrão; `[]` desliga o STUN. */
  collabStunServers: string[];
  /** Lado do rail; o painel lateral anda junto e o inspector vai para o lado oposto. */
  railSide: RailSide;
  /** Borda do canvas onde a ilha de ferramentas fica encaixada. */
  toolsDock: ToolsDock;
  /** Ilha de ferramentas recolhida ao botão da ferramenta ativa. */
  toolsCollapsed: boolean;
  /** Botões do rail ocultos (nunca `palette` nem `appearance`). */
  railHidden: RailHideableId[];
}

export function loadPrefs(): Prefs {
  const d: Prefs = {
    mode: 'dark',
    lang: systemLanguage(typeof navigator === 'undefined' ? 'en' : navigator.language),
    uiScale: 1,
    translucent: false,
    autoHide: true,
    inspector: true,
    sidebar: true,
    legend: false,
    minimapOpen: null,
    sqlRecords: false,
    collabP2pAllowAsGuest: COLLAB_P2P_SETTINGS.ALLOW_AS_GUEST_DEFAULT,
    collabStunServers: [...COLLAB_P2P_SETTINGS.STUN_SERVERS_DEFAULT],
    railSide: BARS_DEFAULT.RAIL_SIDE,
    toolsDock: BARS_DEFAULT.TOOLS_DOCK,
    toolsCollapsed: BARS_DEFAULT.TOOLS_COLLAPSED,
    railHidden: [],
  };
  try {
    const {
      glass: _legacyGlass,
      glassLevel: _legacyLevel,
      translucent_cards: _legacyCards,
      minimap: legacyMinimap,
      ...saved
    } = JSON.parse(localStorage.getItem('dbmodeling.prefs') || '{}');
    // transparência desativada (decisão de produto, 2026-11-16): ignora preferência antiga
    return {
      ...d,
      ...saved,
      translucent: false,
      collabP2pAllowAsGuest:
        typeof saved.collabP2pAllowAsGuest === 'boolean' ? saved.collabP2pAllowAsGuest : d.collabP2pAllowAsGuest,
      collabStunServers: normalizeStunServers(saved.collabStunServers),
      // layout das barras: valor desconhecido ou de versão futura cai no padrão, sem quebrar o resto
      railSide: parseRailSide(saved.railSide),
      toolsDock: parseToolsDock(saved.toolsDock),
      toolsCollapsed: saved.toolsCollapsed === true,
      railHidden: parseRailHidden(saved.railHidden),
      // `minimap: true` antigo era o padrão (não dá para saber se foi escolha): volta ao automático
      minimapOpen:
        typeof saved.minimapOpen === 'boolean' ? saved.minimapOpen : legacyMinimap === false ? false : null,
    };
  } catch {
    return d;
  }
}

export class PrefsStore extends WorkbenchPart {
  savePrefs(): void {
    try {
      // modo estreito: os painéis fechados à força não viram preferência (#252)
      const prefs = this.s.narrowSaved ? { ...this.s.prefs, ...this.s.narrowSaved } : this.s.prefs;
      localStorage.setItem('dbmodeling.prefs', JSON.stringify(prefs));
    } catch {
      /* ignorado */
    }
  }

  stepUi(d: number): void {
    let i = UI_STEPS.findIndex((s) => Math.abs(s - this.s.prefs.uiScale) < 0.05);
    if (i < 0) i = 0;
    this.s.prefs.uiScale = UI_STEPS[Math.min(Math.max(i + d, 0), UI_STEPS.length - 1)];
  }
}

export class SessionStore extends WorkbenchPart {
  private sessionKey(): string {
    return `dbmodeling.session:${this.s.title || 'default'}`;
  }

  loadDocSession(): SessionSnapshot | null {
    const hostSession = this.s.transport.getSession?.();
    if (hostSession) return hostSession;
    try {
      const raw = localStorage.getItem(this.sessionKey());
      return raw ? (JSON.parse(raw) as SessionSnapshot) : null;
    } catch {
      return null;
    }
  }

  saveDocSession(): void {
    const snap: SessionSnapshot = {
      // o modo Comparar não é persistido: a sessão guarda o painel que ele substituiu
      pane: this.s.pane === DIFF_PANE_ID ? this.s.diffPrevPane : this.s.pane,
      editorOpen: this.s.editorOpen,
      zoom: this.s.zoom,
      pan: { x: this.s.pan.x, y: this.s.pan.y },
      selection: [...this.s.selection],
      selectedEnum: this.s.selectedEnum,
      savedAt: Date.now(),
    };
    try {
      localStorage.setItem(this.sessionKey(), JSON.stringify(snap));
      this.pruneLocalSessions();
    } catch {
      /* ignorado */
    }
    this.s.transport.saveSession?.(snap);
  }

  /** Mantém no máximo `MAX_LOCAL_SESSIONS` entradas `dbmodeling.session:*` no `localStorage` (#128). */
  private pruneLocalSessions(): void {
    const prefix = LOCAL_SESSION_PREFIX;
    const currentKey = this.sessionKey();
    const entries: Array<{ key: string; savedAt: number }> = [];
    for (let i = 0; i < localStorage.length; i++) {
      const key = localStorage.key(i);
      if (!key || !key.startsWith(prefix)) continue;
      let savedAt = 0;
      try {
        const parsed = JSON.parse(localStorage.getItem(key) || '{}') as SessionSnapshot;
        if (typeof parsed.savedAt === 'number' && Number.isFinite(parsed.savedAt)) savedAt = parsed.savedAt;
      } catch {
        savedAt = 0;
      }
      entries.push({ key, savedAt });
    }
    if (entries.length <= MAX_LOCAL_SESSIONS) return;
    entries.sort((a, b) => a.savedAt - b.savedAt);
    let toRemove = entries.length - MAX_LOCAL_SESSIONS;
    for (const entry of entries) {
      if (toRemove <= 0) break;
      if (entry.key === currentKey) continue;
      localStorage.removeItem(entry.key);
      toRemove--;
    }
  }

  scheduleSessionSave(): void {
    if (this.s.sessionTimer !== null) window.clearTimeout(this.s.sessionTimer);
    this.s.sessionTimer = window.setTimeout(() => {
      this.s.sessionTimer = null;
      this.saveDocSession();
    }, 150);
  }
}
