/**
 * Controlador da Sala Colaborativa ao Vivo no Workbench Web (`packages/canvas-web`).
 *
 * Cuida do popover da sala, da barra "ao vivo" no canvas, do modo Seguir câmera, do bloqueio
 * somente-leitura do Viewer, da entrada automática por `#room=` e dos cursores/halos remotos.
 */

import {
  COLLAB_HOST_MODE,
  COLLAB_HTTP,
  COLLAB_LABEL,
  COLLAB_LIMITS,
  COLLAB_MSG,
  COLLAB_ROLE,
  COLLAB_ROUTES,
  COLLAB_SHELL_MODE,
  COLLAB_STORAGE_KEY,
  COLLAB_UI,
  ID_COLLAB_BAR,
  ID_COLLAB_OVERLAY,
  ID_COLLAB_POPOVER,
} from '../constants';
import {
  COLLAB_CLOSE_CODE,
  COLLAB_DEFAULT_DISPLAY_NAME,
  CollabCipher,
  CollabClient,
  type CollabLayoutSnapshot,
  type ControlMessage,
  type RemotePeerState,
  type TransportState,
  WsCollabTransport,
  clampDisplayName,
  parseInviteLink,
  resolveRoomWsUrl,
} from '../../../collab-protocol/src/index';
import { CARD_W, cardH } from '../glass';
import { t } from '../i18n';
import type { SidecarLayout } from '../types';
import { STYLE_CHANGE, diffStyle } from './collab-style';
import { WorkbenchPart } from './part';
import { esc } from './shared';

interface HostRoomResponse {
  room_id: string;
  editor_url: string;
  viewer_url: string;
  host_token: string;
  key: string;
  relay?: string;
}

export class CollabController extends WorkbenchPart {
  private client: CollabClient | null = null;
  private hostInfo: HostRoomResponse | null = null;
  private popoverOpen = false;
  private hostMode: (typeof COLLAB_HOST_MODE)[keyof typeof COLLAB_HOST_MODE] = COLLAB_HOST_MODE.LOCAL;
  private followingPeerId: string | null = null;
  private displayName: string = loadStorage(COLLAB_STORAGE_KEY.DISPLAY_NAME) || COLLAB_DEFAULT_DISPLAY_NAME;
  private relayUrl: string = loadStorage(COLLAB_STORAGE_KEY.RELAY_URL) || '';
  private overlayEl: HTMLElement | null = null;
  private applyingRemote = false;
  /** Último estilo (cores/grupos) local visto: base para detectar o que o usuário mudou. */
  private styleBaseline: Pick<CollabLayoutSnapshot, 'colors' | 'groups'> = { colors: {}, groups: {} };
  private lastReadOnlyToast = Number.NEGATIVE_INFINITY;

  isActive(): boolean {
    return this.client !== null;
  }

  isViewer(): boolean {
    return this.client !== null && !this.client.canEdit();
  }

  isPopoverOpen(): boolean {
    return this.popoverOpen;
  }

  getPeers(): RemotePeerState[] {
    return this.client ? this.client.getPeers() : [];
  }

  togglePopover(): void {
    this.popoverOpen = !this.popoverOpen;
    this.renderPopover();
    this.ctx.chrome.renderIslands();
  }

  closePopover(): void {
    if (!this.popoverOpen) return;
    this.popoverOpen = false;
    this.renderPopover();
  }

  /** Confere o `window.location.hash` na carga: com `#room=...` entra na sala sozinho. */
  tryAutoJoinFromLocationHash(): void {
    if (typeof window === 'undefined') return;
    const hash = window.location.hash;
    if (!hash || !hash.includes(COLLAB_SHELL_MODE.ROOM_HASH_MARKER)) return;
    void this.joinFromLink(window.location.href);
  }

  /** Inicia uma sala local como Host (`POST /api/room/start`) e entra nela. */
  async startRoom(): Promise<void> {
    try {
      const headers: Record<string, string> = { [COLLAB_HTTP.CONTENT_TYPE]: COLLAB_HTTP.JSON, ...sessionAuthHeaders() };

      const body = {
        base_url: window.location.origin,
        relay: this.hostMode === COLLAB_HOST_MODE.RELAY && this.relayUrl.trim() ? this.relayUrl.trim() : null,
      };
      const res = await fetch(COLLAB_ROUTES.API_ROOM_START, {
        method: COLLAB_HTTP.METHOD_POST,
        headers,
        body: JSON.stringify(body),
      });
      if (!res.ok) {
        this.ctx.chrome.toast(t('Não foi possível iniciar a sala ao vivo'));
        return;
      }
      const info = (await res.json()) as HostRoomResponse;
      this.hostInfo = info;
      this.connectClient(
        info.room_id,
        info.host_token,
        info.key,
        info.relay ?? undefined,
      );
      this.renderAllCollabUi();
      this.ctx.chrome.toast(t('Sala ao vivo iniciada'));
    } catch {
      this.ctx.chrome.toast(t('Erro ao iniciar sala ao vivo'));
    }
  }

  /** Encerra a sala hospedada (`POST /api/room/stop`) e desconecta. */
  async stopRoom(): Promise<void> {
    if (this.hostInfo) {
      try {
        await fetch(COLLAB_ROUTES.API_ROOM_STOP, { method: COLLAB_HTTP.METHOD_POST, headers: sessionAuthHeaders() });
      } catch {
        // erro de rede ao encerrar: a desconexão local segue mesmo assim
      }
    }
    this.hostInfo = null;
    this.disconnectClient();
    this.renderAllCollabUi();
  }

  /** Lê um link de convite (`#room=...&t=...&k=...`) e entra na sala. */
  async joinFromLink(rawInput: string): Promise<boolean> {
    const parsed = parseInviteLink(rawInput);
    if (!parsed) {
      this.ctx.chrome.toast(t(COLLAB_MSG.INVITE_INVALID));
      return false;
    }
    this.hostInfo = null;
    this.connectClient(parsed.roomId, parsed.token, parsed.key, parsed.relay, parsed.baseUrl);
    this.popoverOpen = false;
    this.renderAllCollabUi();
    return true;
  }

  leaveRoom(): void {
    this.hostInfo = null;
    this.disconnectClient();
    this.renderAllCollabUi();
  }

  /**
   * Repassa a edição local do DBML ao `CollabClient` (sala ativa e sem aplicação remota em curso).
   * Antes de hidratar o cliente recusa a publicação (`false`): o texto da sala vai substituir o local.
   */
  notifyLocalSourceChange(source: string): void {
    if (!this.client || this.applyingRemote || !this.client.canEdit() || !this.client.isHydrated()) return;
    this.client.applyLocalDbmlText(source);
  }

  /** `true` (com aviso) quando o Viewer tenta editar: nada deve mudar localmente. */
  blockViewerEdit(): boolean {
    if (!this.isViewer()) return false;
    const now = Date.now();
    if (now - this.lastReadOnlyToast >= COLLAB_UI.READ_ONLY_TOAST_INTERVAL_MS) {
      this.lastReadOnlyToast = now;
      this.ctx.chrome.toast(t(COLLAB_MSG.VIEWER_READ_ONLY));
    }
    return true;
  }

  /** Aviso de que desfazer/refazer não reescreve o texto numa sala (apagaria edições dos peers). */
  warnTextUndoInRoom(): void {
    this.ctx.chrome.toast(t(COLLAB_MSG.TEXT_UNDO_IN_ROOM));
  }

  /**
   * Publica na sala as mudanças de cor de tabela/grupo e collapse do layout local (diferença para o
   * último layout local, não para a sala: um layout defasado nunca reverte a cor remota).
   */
  notifyLocalLayoutStyle(layout: SidecarLayout): void {
    const next = { colors: { ...(layout.colors ?? {}) }, groups: structuredClone(layout.groups ?? {}) };
    const changes = diffStyle(this.styleBaseline, next);
    this.styleBaseline = next;
    if (!this.client || this.applyingRemote || !this.client.canEdit()) return;
    for (const change of changes) {
      if (change.kind === STYLE_CHANGE.TABLE_COLOR) this.client.setTableColor(change.key, change.color);
      else if (change.kind === STYLE_CHANGE.GROUP_COLOR) this.client.setGroupColor(change.key, change.color);
      else this.client.setGroupCollapsed(change.key, change.collapsed);
    }
  }

  /** Repassa a posição de um cartão arrastado (ou restaurado por desfazer) ao `CollabClient`. */
  notifyLocalTablePos(tableKey: string, x: number, y: number): void {
    if (!this.client || this.applyingRemote || !this.client.canEdit()) return;
    this.client.setTablePos(tableKey, x, y);
  }

  /** Broadcasts throttled pointer/selection/viewport awareness to peers. */
  notifyLocalAwareness(worldX?: number, worldY?: number): void {
    if (!this.client) return;
    const cursor =
      typeof worldX === 'number' && typeof worldY === 'number' && Number.isFinite(worldX) && Number.isFinite(worldY)
        ? { x: worldX, y: worldY }
        : undefined;
    const dragging =
      this.s.drag?.kind === 'cards' ? this.s.selection[0] : undefined;
    this.client.updateLocalAwareness({
      cursor,
      selected_table: this.s.selection[0],
      dragging_table: dragging,
      viewport: { pan_x: this.s.pan.x, pan_y: this.s.pan.y, zoom: this.s.zoom },
    });
  }

  /** Immediately exits Follow Camera Mode (triggered by manual pan, wheel zoom, or FitView). */
  stopFollowing(): void {
    if (!this.followingPeerId) return;
    this.followingPeerId = null;
    this.renderLiveBar();
  }

  toggleFollowPeer(peerId: string): void {
    this.followingPeerId = this.followingPeerId === peerId ? null : peerId;
    this.applyFollowedViewport();
    this.renderLiveBar();
  }

  /** Renders all collab UI surfaces (Live Bar, Popover, Tool Island active state, Overlay). */
  renderAllCollabUi(): void {
    this.ctx.chrome.renderIslands();
    this.renderLiveBar();
    this.renderPopover();
    this.renderOverlay();
  }

  renderLiveBar(): void {
    const surface = this.s.els['surface'];
    if (!surface) return;
    const existing = surface.querySelector(`#${ID_COLLAB_BAR}`);
    if (!this.client) {
      existing?.remove();
      return;
    }

    const peers = this.client.getPeers();
    const visible = peers.slice(0, COLLAB_LIMITS.MAX_VISIBLE_AVATARS);
    const overflow = Math.max(0, peers.length - visible.length);
    const roleLabel = this.isViewer()
      ? t(COLLAB_LABEL.VIEW_ONLY)
      : this.client.role === COLLAB_ROLE.HOST
        ? t(COLLAB_LABEL.HOST)
        : t(COLLAB_LABEL.LIVE);
    const hostWarn = !this.client.hostConnected
      ? `<span class="collab-warn" title="${esc(t('Host desconectado — gravação em disco pausada'))}">⚠ ${esc(t('Host offline'))}</span>`
      : '';

    const avatarsHtml = visible
      .map((p) => {
        const initial = esc((p.info.display_name || '?').slice(0, 1).toUpperCase());
        const activeCls = this.followingPeerId === p.info.peer_id ? ' following' : '';
        return `<button class="collab-avatar${activeCls}" data-follow-peer="${esc(p.info.peer_id)}" style="background:${esc(p.info.color)}" title="${esc(p.info.display_name)} (${esc(t('Clique para seguir'))})">${initial}</button>`;
      })
      .join('');
    const overflowHtml = overflow > 0 ? `<span class="collab-overflow">+${overflow}</span>` : '';

    const html = `
      <span class="collab-dot"></span>
      <span class="collab-role">${esc(roleLabel)}</span>
      <span class="collab-count">${peers.length + 1}</span>
      ${hostWarn}
      <div class="collab-avatars">${avatarsHtml}${overflowHtml}</div>
      <button class="ib sm" data-collab-act="toggle-popover" title="${esc(t('Gerenciar sala'))}">⋯</button>`;

    const bar = existing ?? createSurfaceChild(surface, ID_COLLAB_BAR, 'island collab-live-bar');
    bar.innerHTML = html;
    bar.querySelectorAll<HTMLElement>('[data-follow-peer]').forEach((btn) => {
      btn.onclick = () => {
        const pid = btn.dataset['followPeer'];
        if (pid) this.toggleFollowPeer(pid);
      };
    });
    const manageBtn = bar.querySelector<HTMLElement>('[data-collab-act="toggle-popover"]');
    if (manageBtn) manageBtn.onclick = () => this.togglePopover();
  }

  renderPopover(): void {
    const surface = this.s.els['surface'];
    if (!surface) return;
    const existing = surface.querySelector(`#${ID_COLLAB_POPOVER}`);
    if (!this.popoverOpen) {
      existing?.remove();
      return;
    }

    const pop = existing ?? createSurfaceChild(surface, ID_COLLAB_POPOVER, 'island collab-popover');
    pop.innerHTML = this.buildPopoverHtml();
    this.bindPopoverEvents(pop);
  }

  renderOverlay(): void {
    const surface = this.s.els['surface'];
    if (!surface) return;
    if (!this.client) {
      this.overlayEl?.remove();
      this.overlayEl = null;
      return;
    }
    if (!this.overlayEl) {
      this.overlayEl = createSurfaceChild(surface, ID_COLLAB_OVERLAY, 'collab-overlay');
    }

    const peers = this.client.getPeers();
    let html = '';
    for (const peer of peers) {
      const aw = peer.awareness;
      if (!aw) continue;

      const tableKey = aw.dragging_table ?? aw.selected_table;
      if (tableKey && this.s.positions[tableKey]) {
        const pos = this.s.positions[tableKey];
        const tbl = this.s.schema.tables.find((x) => x.name === tableKey);
        const h = tbl ? cardH(tbl.columns.length) : COLLAB_UI.FALLBACK_CARD_H;
        const sx = pos.x * this.s.zoom + this.s.pan.x;
        const sy = pos.y * this.s.zoom + this.s.pan.y;
        const sw = CARD_W * this.s.zoom;
        const sh = h * this.s.zoom;
        const pad = COLLAB_UI.HALO_PAD;
        html += `<div class="collab-halo" style="left:${sx - pad}px;top:${sy - pad}px;width:${sw + 2 * pad}px;height:${sh + 2 * pad}px;border-color:${esc(peer.info.color)}">
          <span class="collab-halo-tag" style="background:${esc(peer.info.color)}">${esc(peer.info.display_name.slice(0, COLLAB_UI.NAME_MAX_CHARS))}</span>
        </div>`;
      }

      if (aw.cursor && Number.isFinite(aw.cursor.x) && Number.isFinite(aw.cursor.y)) {
        const cx = aw.cursor.x * this.s.zoom + this.s.pan.x;
        const cy = aw.cursor.y * this.s.zoom + this.s.pan.y;
        html += `<div class="collab-cursor" style="transform:translate(${cx}px,${cy}px)">
          <svg width="14" height="16" viewBox="0 0 14 16"><path d="M1 1 L1 14 L5 10.5 L11 10.5 Z" fill="${esc(peer.info.color)}" stroke="#fff" stroke-width="1.4"/></svg>
          <span class="collab-cursor-name" style="background:${esc(peer.info.color)}">${esc(peer.info.display_name.slice(0, COLLAB_UI.NAME_MAX_CHARS))}</span>
        </div>`;
      }
    }
    this.overlayEl.innerHTML = html;
  }

  destroy(): void {
    this.disconnectClient();
    this.overlayEl?.remove();
    this.overlayEl = null;
  }

  private connectClient(
    roomId: string,
    token: string,
    key?: string,
    relay?: string,
    baseUrl?: string,
  ): void {
    this.disconnectClient();
    const wsUrl = roomWsUrl(roomId, relay, baseUrl);
    const cipher = key ? CollabCipher.fromBase64Url(key) : null;
    const transport = new WsCollabTransport(wsUrl, token, this.displayName);

    const client = new CollabClient({
      roomId,
      transport,
      cipher,
      callbacks: {
        onDbmlChange: (text) => this.handleRemoteDbml(text),
        onHydrated: () => this.handleHydrated(),
        onLayoutChange: (layout) => this.handleRemoteLayout(layout),
        onTransportState: (state) => this.handleTransportState(state),
        onPeersChange: () => {
          this.applyFollowedViewport();
          this.renderLiveBar();
          this.renderOverlay();
          if (this.popoverOpen) this.renderPopover();
        },
        onControlEvent: (msg) => this.handleControlEvent(msg),
      },
    });
    client.displayName = clampDisplayName(this.displayName);
    this.client = client;
    const extra = this.s.extraLayout;
    this.styleBaseline = { colors: { ...(extra.colors ?? {}) }, groups: structuredClone(extra.groups ?? {}) };
    this.syncEditorLock();
  }

  private disconnectClient(): void {
    if (this.client) {
      this.client.destroy();
      this.client = null;
    }
    this.followingPeerId = null;
    this.syncEditorLock();
  }

  /** O editor DBML vira somente leitura para o Viewer (digitar nele divergiria da sala). */
  private syncEditorLock(): void {
    const ta = this.s.els['code'] as HTMLTextAreaElement | undefined;
    if (ta) ta.readOnly = this.isViewer();
  }

  /** Hidratação concluída: o texto da sala substitui o local (mesmo vazio ou igual ao anterior). */
  private handleHydrated(): void {
    if (this.client) this.handleRemoteDbml(this.client.dbmlText.toString());
    this.syncEditorLock();
  }

  /** Fechamento definitivo da conexão: avisa pelo código e volta ao modo local. */
  private handleTransportState(state: TransportState): void {
    if (state !== 'closed' || !this.client) return;
    const code = this.client.closeInfo()?.code;
    const message =
      code === COLLAB_CLOSE_CODE.UNAUTHORIZED
        ? COLLAB_MSG.ROOM_UNAUTHORIZED
        : code === COLLAB_CLOSE_CODE.ROOM_FULL
          ? COLLAB_MSG.ROOM_FULL
          : code === COLLAB_CLOSE_CODE.ROOM_CLOSED
            ? COLLAB_MSG.ROOM_CLOSED
            : COLLAB_MSG.CONNECTION_LOST;
    this.ctx.chrome.toast(t(message));
    this.hostInfo = null;
    this.disconnectClient();
    this.renderAllCollabUi();
  }

  private handleRemoteDbml(text: string): void {
    if (text === this.s.source) return;
    this.applyingRemote = true;
    try {
      this.s.source = text;
      this.s.hostSource = text;
      this.ctx.editor.syncEditorValue();
      this.ctx.doc.reanalyze();
      this.ctx.render.renderAll();
    } finally {
      this.applyingRemote = false;
    }
  }

  private handleRemoteLayout(layout: CollabLayoutSnapshot): void {
    this.applyingRemote = true;
    try {
      for (const [k, pos] of Object.entries(layout.tables)) {
        this.s.positions[k] = { x: pos.x, y: pos.y };
      }
      // Cores e grupos da sala entram no layout em memória (o próximo `saveLayout` não os reverte) e
      // viram a base local: não são mudança do usuário.
      const next: Partial<SidecarLayout> = { ...this.s.extraLayout };
      if (Object.keys(layout.colors).length > 0) next.colors = { ...layout.colors };
      else delete next.colors;
      if (Object.keys(layout.groups).length > 0) next.groups = structuredClone(layout.groups);
      else delete next.groups;
      this.s.extraLayout = next;
      this.styleBaseline = { colors: { ...layout.colors }, groups: structuredClone(layout.groups) };
      this.ctx.render.scheduleRender();
    } finally {
      this.applyingRemote = false;
    }
  }

  private handleControlEvent(msg: ControlMessage): void {
    if (msg.type === 'room_closed') {
      this.ctx.chrome.toast(t(COLLAB_MSG.ROOM_CLOSED));
      this.hostInfo = null;
      this.disconnectClient();
      this.renderAllCollabUi();
    } else if (msg.type === 'host_disconnected' || msg.type === 'host_reconnected') {
      this.renderLiveBar();
    } else if (msg.type === 'welcome') {
      this.syncEditorLock();
      this.renderAllCollabUi();
    }
  }

  private applyFollowedViewport(): void {
    if (!this.followingPeerId || !this.client) return;
    const peer = this.client.getPeers().find((p) => p.info.peer_id === this.followingPeerId);
    const vp = peer?.awareness?.viewport;
    if (!vp) return;
    this.s.pan = { x: vp.pan_x, y: vp.pan_y };
    this.s.zoom = vp.zoom;
    this.ctx.render.scheduleRender();
  }

  private buildPopoverHtml(): string {
    const active = this.isActive();
    const peers = this.getPeers();
    const peerItems = peers
      .map(
        (p) =>
          `<div class="collab-peer-row"><span class="collab-peer-dot" style="background:${esc(p.info.color)}"></span><span>${esc(p.info.display_name)}</span><span class="collab-peer-role">${esc(p.info.role)}</span></div>`,
      )
      .join('');

    const shareSection = this.hostInfo
      ? `<div class="collab-links">
           <button class="collab-btn primary" data-collab-act="copy-editor">${esc(t('Copiar link Editor'))}</button>
           <button class="collab-btn" data-collab-act="copy-viewer">${esc(t('Copiar link Viewer'))}</button>
         </div>`
      : '';

    const activeSection = active
      ? `<div class="collab-section">
           <div class="collab-status-row"><span class="collab-dot"></span><strong>${esc(t('Sala ativa'))}</strong> <span class="collab-peer-role">${esc(this.client?.role ?? '')}</span></div>
           ${shareSection}
           <div class="collab-peer-list">${peerItems || `<div class="collab-empty">${esc(t('Aguardando participantes…'))}</div>`}</div>
           <button class="collab-btn danger" data-collab-act="${this.hostInfo ? 'stop' : 'leave'}">${esc(this.hostInfo ? t('Encerrar sala') : t('Sair da sala'))}</button>
         </div>`
      : `<div class="collab-section">
           <label class="collab-label">${esc(t('Seu nome'))}</label>
           <input id="collab-name-input" class="collab-input" maxlength="48" value="${esc(this.displayName)}" />
           <div class="collab-mode-row">
             <button class="collab-mode-btn ${this.hostMode === COLLAB_HOST_MODE.LOCAL ? 'on' : ''}" data-collab-mode="${COLLAB_HOST_MODE.LOCAL}">${esc(t(COLLAB_LABEL.MODE_LOCAL))}</button>
             <button class="collab-mode-btn ${this.hostMode === COLLAB_HOST_MODE.RELAY ? 'on' : ''}" data-collab-mode="${COLLAB_HOST_MODE.RELAY}">${esc(t(COLLAB_LABEL.MODE_RELAY))}</button>
           </div>
           ${
             this.hostMode === COLLAB_HOST_MODE.RELAY
               ? `<input id="collab-relay-input" class="collab-input" placeholder="wss://relay.example.com" value="${esc(this.relayUrl)}" />`
               : ''
           }
           <button class="collab-btn primary" data-collab-act="start">${esc(t('Iniciar sala'))}</button>
           <div class="collab-sep"></div>
           <label class="collab-label">${esc(t('Entrar com link'))}</label>
           <div class="collab-join-row">
             <input id="collab-join-input" class="collab-input" placeholder="#room=...&t=...&k=..." />
             <button class="collab-btn" data-collab-act="join">${esc(t('Entrar'))}</button>
           </div>
         </div>`;

    return `<div class="collab-pop-head"><span>${esc(t('Modo Ao Vivo (E2EE)'))}</span><button class="ib sm" data-collab-act="close">✕</button></div>${activeSection}`;
  }

  private bindPopoverEvents(pop: Element): void {
    const nameInput = pop.querySelector<HTMLInputElement>('#collab-name-input');
    if (nameInput) {
      nameInput.oninput = () => {
        this.displayName = clampDisplayName(nameInput.value);
        saveStorage(COLLAB_STORAGE_KEY.DISPLAY_NAME, this.displayName);
      };
    }
    const relayInput = pop.querySelector<HTMLInputElement>('#collab-relay-input');
    if (relayInput) {
      relayInput.oninput = () => {
        this.relayUrl = relayInput.value.trim();
        saveStorage(COLLAB_STORAGE_KEY.RELAY_URL, this.relayUrl);
      };
    }
    pop.querySelectorAll<HTMLElement>('[data-collab-mode]').forEach((btn) => {
      btn.onclick = () => {
        this.hostMode = btn.dataset['collabMode'] === COLLAB_HOST_MODE.RELAY ? COLLAB_HOST_MODE.RELAY : COLLAB_HOST_MODE.LOCAL;
        this.renderPopover();
      };
    });
    pop.querySelectorAll<HTMLElement>('[data-collab-act]').forEach((btn) => {
      btn.onclick = () => {
        const act = btn.dataset['collabAct'];
        if (act === 'close') this.closePopover();
        else if (act === 'start') void this.startRoom();
        else if (act === 'stop') void this.stopRoom();
        else if (act === 'leave') this.leaveRoom();
        else if (act === 'copy-editor' && this.hostInfo) {
          void copyText(this.hostInfo.editor_url);
          this.ctx.chrome.toast(t('Link de Editor copiado'));
        } else if (act === 'copy-viewer' && this.hostInfo) {
          void copyText(this.hostInfo.viewer_url);
          this.ctx.chrome.toast(t('Link de Viewer copiado'));
        } else if (act === 'join') {
          const inp = pop.querySelector<HTMLInputElement>('#collab-join-input');
          if (inp?.value) void this.joinFromLink(inp.value);
        }
      };
    });
  }
}

/** Cabeçalho `Authorization` com o token de sessão do documento (vazio quando não há token). */
function sessionAuthHeaders(): Record<string, string> {
  const token = (window as unknown as Record<string, string | undefined>)[COLLAB_HTTP.TOKEN_GLOBAL];
  return token ? { [COLLAB_HTTP.AUTHORIZATION]: `${COLLAB_HTTP.BEARER_PREFIX}${token}` } : {};
}

function roomWsUrl(roomId: string, relay?: string, baseUrl?: string): string {
  const origin = typeof window !== 'undefined' ? window.location.origin : '';
  return resolveRoomWsUrl(roomId, relay, baseUrl, origin);
}

function createSurfaceChild(surface: HTMLElement, id: string, className: string): HTMLElement {
  const el = document.createElement('div');
  el.id = id;
  el.className = className;
  surface.appendChild(el);
  return el;
}

function loadStorage(key: string): string {
  try {
    return typeof localStorage !== 'undefined' ? localStorage.getItem(key) || '' : '';
  } catch {
    return '';
  }
}

function saveStorage(key: string, value: string): void {
  try {
    if (typeof localStorage !== 'undefined') localStorage.setItem(key, value);
  } catch {
    // ignore storage errors
  }
}

async function copyText(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    // fallback ignored in headless environments
  }
}
