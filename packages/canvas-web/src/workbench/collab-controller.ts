/**
 * Controlador da Sala Colaborativa ao Vivo no Workbench Web (`packages/canvas-web`).
 *
 * Cuida do popover da sala, da barra "ao vivo" no canvas, do modo Seguir câmera, do bloqueio
 * somente-leitura do Viewer, da entrada automática por `#room=` e dos cursores/halos remotos.
 */

import {
  COLLAB_HOST_MODE,
  COLLAB_HTTP,
  COLLAB_ACT,
  COLLAB_LABEL,
  COLLAB_LIMITS,
  COLLAB_MSG,
  COLLAB_P2P_SETTINGS,
  COLLAB_ROLE,
  COLLAB_ROOM_ORIGIN,
  COLLAB_ROUTES,
  COLLAB_SHELL_MODE,
  COLLAB_STORAGE_KEY,
  COLLAB_UI,
  ID_COLLAB_ANSWER_INPUT,
  ID_COLLAB_BAR,
  ID_COLLAB_JOIN_INPUT,
  ID_COLLAB_NAME_INPUT,
  ID_COLLAB_OVERLAY,
  ID_COLLAB_P2P_NOTICE,
  ID_COLLAB_POPOVER,
  ID_COLLAB_RELAY_INPUT,
  ID_COLLAB_RELAY_SECRET_INPUT,
  ID_COLLAB_STUN_INPUT,
  type CollabHostMode,
} from '../constants';
import {
  COLLAB_CAPABILITY,
  COLLAB_CLOSE_CODE,
  COLLAB_DEFAULT_DISPLAY_NAME,
  COLLAB_RTC,
  CollabCipher,
  CollabClient,
  type CollabLayoutSnapshot,
  type CollabTransport,
  type ControlMessage,
  HybridCollabTransport,
  type ParsedInviteLink,
  type PeerRole,
  type RemotePeerState,
  type TransportState,
  WsCollabTransport,
  clampDisplayName,
  parseInviteLink,
  resolveRoomWsUrl,
} from '../../../collab-protocol/src/index';
import { parseDetail, toSidecarDetail } from '../card-detail';
import { t } from '../i18n';
import type { SidecarLayout } from '../types';
import { STYLE_CHANGE, diffStyle, type LayoutStyleSnapshot } from './collab-style';
import {
  type CollabTransportStatus,
  DIRECT_FAILURE,
  DirectGuestTransport,
  DirectHostApi,
  type DirectInviteInfo,
  type DirectRoomInfo,
  DirectRoomError,
  directFailureMessage,
  formatStunList,
  normalizeStunServers,
  parseStunList,
  renderQrSvg,
  startDirectGuest,
  transportStatusLabel,
} from './collab-p2p';
import { WorkbenchPart } from './part';
import { ICON, esc } from './shared';

interface HostRoomResponse {
  room_id: string;
  editor_url: string;
  viewer_url: string;
  host_token: string;
  key: string;
  relay?: string;
  /** Chave `#h=` do Host quando a sala é P2P (D15: ausente nas demais). */
  host_key?: string;
}

/** Resposta de `GET /api/room/status` (só o que a aba do dono usa). */
interface HostRoomStatusResponse {
  active: boolean;
  room?: HostRoomResponse & { p2p?: boolean; origin?: string };
}

/** Tipo de sala ativa: só `p2p` e `direct` mostram aviso/estado de transporte (D15). */
const ROOM_KIND = { PLAIN: 'plain', P2P: 'p2p', DIRECT: 'direct' } as const;
type RoomKind = (typeof ROOM_KIND)[keyof typeof ROOM_KIND];

const HOST_MODES: readonly string[] = Object.values(COLLAB_HOST_MODE);
const P2P_HOST_MODES: readonly string[] = [COLLAB_HOST_MODE.P2P_RELAY, COLLAB_HOST_MODE.P2P_DIRECT];

function loadHostMode(): CollabHostMode {
  const saved = loadStorage(COLLAB_STORAGE_KEY.HOST_MODE);
  return HOST_MODES.includes(saved) ? (saved as CollabHostMode) : COLLAB_HOST_MODE.LOCAL;
}

/** Transporte da sala que expõe o estado `Direto (P2P)` (Hybrid no relay; Direct na Sala direta). */
type P2pTransport = HybridCollabTransport | DirectGuestTransport;

export class CollabController extends WorkbenchPart {
  private client: CollabClient | null = null;
  private hostInfo: HostRoomResponse | null = null;
  private popoverOpen = false;
  private hostMode: CollabHostMode = loadHostMode();
  private roomKind: RoomKind = ROOM_KIND.PLAIN;
  private p2pTransport: P2pTransport | null = null;
  private unsubP2pStatus: (() => void) | null = null;
  private directHostInfo: DirectRoomInfo | null = null;
  private directInvite: DirectInviteInfo | null = null;
  /** Código de resposta do convidado da Sala direta (copiar/QR) enquanto o Host não o aceita. */
  private directAnswerCode: string | null = null;
  /** Mensagem inline (sem modal) da Sala direta; chave i18n. */
  private directMessage: string | null = null;
  /** Erro (já traduzido) de `POST /api/room/start`, exibido no painel do anfitrião (#259). */
  private hostStartError: string | null = null;
  private readonly directApi = new DirectHostApi(() => sessionAuthHeaders());
  private followingPeerId: string | null = null;
  private displayName: string = loadStorage(COLLAB_STORAGE_KEY.DISPLAY_NAME) || COLLAB_DEFAULT_DISPLAY_NAME;
  private relayUrl: string = loadStorage(COLLAB_STORAGE_KEY.RELAY_URL) || '';
  /** Segredo do relay: só em memória (nunca vai para o localStorage). */
  private relaySecret = '';
  private overlayEl: HTMLElement | null = null;
  private applyingRemote = false;
  /** Último estilo (cores/grupos) local visto: base para detectar o que o usuário mudou. */
  private styleBaseline: LayoutStyleSnapshot = { colors: {}, groups: {} };
  private lastReadOnlyToast = Number.NEGATIVE_INFINITY;
  private connectTimer: ReturnType<typeof setTimeout> | null = null;
  /** Host em sala LAN/relay aguarda o primeiro `SyncStep2` do servidor para reconciliar edições feitas antes (#240). */
  private awaitingInitialSync = false;
  private pendingHostSource: string | null = null;
  /** Gravação pendente do `.dbml` na Sala direta (o documento vive neste navegador; debounce). */
  private roomSaveTimer: ReturnType<typeof setTimeout> | null = null;
  /** Última gravação disparada ao desconectar; `stopRoom` a aguarda para a base de conflito ficar em dia. */
  private roomSaveFlush: Promise<unknown> = Promise.resolve();
  /** `dbml run --share`: a consulta da sala já aberta pelo terminal acontece uma única vez. */
  private sharedRoomChecked = false;
  private readonly pendingHostPositions = new Map<string, { x: number; y: number }>();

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

  /**
   * `dbml run --share`: a sala já foi aberta pelo terminal. A aba do dono (URL com token) consulta
   * `GET /api/room/status` uma vez e entra nela como Host, como se tivesse aberto a sala pela
   * paleta: mostra a barra "ao vivo", os participantes e passa a editar pelo documento da sala.
   * Sem servidor de sala, sem sala ativa ou com erro de rede, não faz nada.
   */
  async adoptSharedRoom(): Promise<boolean> {
    if (this.client || this.sharedRoomChecked) return false;
    this.sharedRoomChecked = true;
    try {
      const res = await fetch(COLLAB_ROUTES.API_ROOM_STATUS, { headers: sessionAuthHeaders() });
      if (!res.ok) return false;
      const status = (await res.json()) as HostRoomStatusResponse;
      const info = status.active ? status.room : undefined;
      // Só a sala aberta pelo terminal é adotada: a aberta pela paleta de outra aba tem o seu Host.
      if (info?.origin !== COLLAB_ROOM_ORIGIN.SHARE) return false;
      // A sala pode ter sido aberta pela paleta (ou por link de convite) enquanto a consulta ia.
      if (!info || this.client) return false;
      this.hostInfo = info;
      this.connectClient(info.room_id, info.host_token, info.key, info.relay ?? undefined, undefined, undefined, true);
      this.awaitingInitialSync = true;
      this.roomKind = info.p2p ? ROOM_KIND.P2P : ROOM_KIND.PLAIN;
      this.renderAllCollabUi();
      return true;
    } catch {
      return false;
    }
  }

  /** Inicia uma sala local como Host (`POST /api/room/start`) e entra nela. */
  async startRoom(): Promise<void> {
    if (this.hostMode === COLLAB_HOST_MODE.P2P_DIRECT) {
      await this.startDirectRoom();
      return;
    }
    this.hostStartError = null;
    try {
      const headers: Record<string, string> = { [COLLAB_HTTP.CONTENT_TYPE]: COLLAB_HTTP.JSON, ...sessionAuthHeaders() };

      const p2p = this.hostMode === COLLAB_HOST_MODE.P2P_RELAY;
      const usesRelay = this.hostMode === COLLAB_HOST_MODE.RELAY || p2p;
      // D15: os modos LAN/relay mantêm o corpo da v0.6 (sem `p2p`); só a Sala P2P anuncia `p2p-v1`.
      const relayUrl = usesRelay ? this.relayUrl.trim() : '';
      const relaySecret = relayUrl ? this.relaySecret.trim() : '';
      const body = {
        base_url: window.location.origin,
        relay: relayUrl || null,
        ...(relaySecret ? { relay_secret: relaySecret } : {}),
        ...(p2p ? { p2p: true, stun_servers: this.stunServers() } : {}),
      };
      const res = await fetch(COLLAB_ROUTES.API_ROOM_START, {
        method: COLLAB_HTTP.METHOD_POST,
        headers,
        body: JSON.stringify(body),
      });
      if (!res.ok) {
        if (res.status === COLLAB_HTTP.STATUS_BAD_GATEWAY) {
          this.hostStartError = t(COLLAB_MSG.RELAY_REGISTER_FAILED, (await res.text()).trim());
          this.popoverOpen = true;
          this.renderPopover();
        }
        this.ctx.chrome.toast(t('Não foi possível iniciar a sala ao vivo'));
        return;
      }
      const info = (await res.json()) as HostRoomResponse;
      this.hostInfo = info;
      this.connectClient(info.room_id, info.host_token, info.key, info.relay ?? undefined, undefined, undefined, true);
      this.awaitingInitialSync = true;
      this.roomKind = p2p ? ROOM_KIND.P2P : ROOM_KIND.PLAIN;
      this.renderAllCollabUi();
      this.ctx.chrome.toast(t('Sala ao vivo iniciada'));
    } catch {
      this.ctx.chrome.toast(t('Erro ao iniciar sala ao vivo'));
    }
  }

  /**
   * Sala P2P direta (sem servidor): o servidor local só liga o hub à porta UDP; o navegador entra pelo
   * WebSocket local como o peer Host que guarda o documento e cada convidado entra por convite de uso único.
   */
  private async startDirectRoom(): Promise<void> {
    this.directMessage = null;
    try {
      const info = await this.directApi.start({
        base_url: window.location.origin,
        stun_servers: this.stunServers(),
      });
      this.directHostInfo = info;
      this.connectClient(info.room_id, info.host_token, info.key, undefined, undefined, undefined, true);
      this.roomKind = ROOM_KIND.DIRECT;
      const extra = this.s.extraLayout;
      const normalizedDetail = toSidecarDetail(parseDetail(extra.detail));
      this.client?.seedInitial(this.s.source, {
        tables: { ...this.s.positions },
        colors: { ...(extra.colors ?? {}) },
        groups: structuredClone(extra.groups ?? {}),
        ...(normalizedDetail ? { detail: normalizedDetail } : {}),
      });
      this.renderAllCollabUi();
      this.ctx.chrome.toast(t('Sala ao vivo iniciada'));
      await this.createDirectInvite();
    } catch (err) {
      this.directHostInfo = null;
      this.ctx.chrome.toast(t(err instanceof DirectRoomError ? directFailureMessage(err.failure) : 'Erro ao iniciar sala ao vivo'));
    }
  }

  /** "Colaboração: convidar sem servidor" — gera um convite de uso único (copiar texto + QR). */
  async createDirectInvite(): Promise<void> {
    if (!this.directHostInfo) return;
    try {
      this.directInvite = await this.directApi.createInvite(COLLAB_ROLE.EDITOR);
      this.directMessage = null;
    } catch (err) {
      this.directInvite = null;
      this.directMessage = err instanceof DirectRoomError ? directFailureMessage(err.failure) : COLLAB_MSG.DIRECT_UNAVAILABLE;
    }
    this.renderPopover();
  }

  /** "Colaboração: aceitar resposta de convidado" — consome o código colado pelo Host. */
  async acceptDirectAnswer(code: string): Promise<boolean> {
    if (!this.directHostInfo || !code.trim()) return false;
    try {
      await this.directApi.acceptAnswer(code);
      this.directMessage = null;
      this.directInvite = null;
      this.ctx.chrome.toast(t(COLLAB_LABEL.ANSWER_ACCEPTED));
      this.renderPopover();
      return true;
    } catch (err) {
      this.directMessage = err instanceof DirectRoomError ? directFailureMessage(err.failure) : COLLAB_MSG.DIRECT_UNAVAILABLE;
      this.renderPopover();
      return false;
    }
  }

  /** Encerra a sala hospedada (`POST /api/room/stop`) e desconecta. */
  async stopRoom(): Promise<void> {
    const shouldStopServer = Boolean(this.hostInfo || this.directHostInfo);
    this.hostInfo = null;
    this.directHostInfo = null;
    this.disconnectClient();
    this.renderAllCollabUi();
    if (shouldStopServer) {
      try {
        await fetch(COLLAB_ROUTES.API_ROOM_STOP, { method: COLLAB_HTTP.METHOD_POST, headers: sessionAuthHeaders() });
      } catch {
        // erro de rede ao encerrar: a desconexão local já foi feita
      }
    }
    // Sala direta: o que ainda não foi ao disco é gravado agora, e o Salvar seguinte parte do conteúdo gravado.
    await this.roomSaveFlush;
  }

  /** Lê um link de convite (`#room=...&t=...&k=...`) e entra na sala. */
  async joinFromLink(rawInput: string): Promise<boolean> {
    const parsed = parseInviteLink(rawInput);
    if (!parsed) {
      this.ctx.chrome.toast(t(COLLAB_MSG.INVITE_INVALID));
      return false;
    }
    this.hostInfo = null;
    this.directHostInfo = null;
    if (parsed.offer) return this.joinDirect(parsed as ParsedInviteLink & { key: string });
    this.connectClient(parsed.roomId, parsed.token, parsed.key, parsed.relay, parsed.baseUrl, parsed.hostKey);
    this.roomKind = parsed.hostKey ? ROOM_KIND.P2P : ROOM_KIND.PLAIN;
    this.popoverOpen = false;
    this.renderAllCollabUi();
    return true;
  }

  /** Convite direto (`#o=`/`#os=`): valida a assinatura, mostra o código de resposta e aguarda o Host. */
  private async joinDirect(invite: ParsedInviteLink & { key: string }): Promise<boolean> {
    this.disconnectClient();
    this.directMessage = null;
    try {
      const session = await startDirectGuest({
        invite,
        displayName: this.displayName,
        stunServers: this.stunServers(),
      });
      this.directAnswerCode = session.answerCode;
      this.attachClient(invite.roomId, session.transport, CollabCipher.fromBase64Url(invite.key));
      this.watchP2pTransport(session.transport);
      this.roomKind = ROOM_KIND.DIRECT;
      this.popoverOpen = true;
      this.renderAllCollabUi();
      return true;
    } catch (err) {
      const failure = err instanceof DirectRoomError ? err.failure : DIRECT_FAILURE.INVALID;
      this.directMessage = directFailureMessage(failure);
      this.popoverOpen = true;
      this.renderAllCollabUi();
      return false;
    }
  }

  leaveRoom(): void {
    this.hostInfo = null;
    this.directHostInfo = null;
    this.disconnectClient();
    this.renderAllCollabUi();
  }

  // ---- Sala P2P: estado, preferências e comandos da palette ----

  /** Texto do estado do transporte para o painel e a barra de status (`null` fora de Sala P2P). */
  transportStatusText(): string | null {
    return this.p2pTransport ? t(transportStatusLabel(this.p2pTransport.getStatus())) : null;
  }

  /** Estado do transporte (`ws`/`connecting`/`rtc`) ou `null` quando a sala não é P2P. */
  transportStatus(): CollabTransportStatus | null {
    return this.p2pTransport ? this.p2pTransport.getStatus() : null;
  }

  isP2pRoom(): boolean {
    return this.client !== null && this.roomKind !== ROOM_KIND.PLAIN;
  }

  /** `collab.p2p.allowAsGuest` (padrão `true`). */
  allowP2pAsGuest(): boolean {
    return this.s.prefs?.collabP2pAllowAsGuest ?? COLLAB_P2P_SETTINGS.ALLOW_AS_GUEST_DEFAULT;
  }

  /** Lista STUN configurada (`[]` desliga o STUN). */
  stunServers(): string[] {
    return normalizeStunServers(this.s.prefs?.collabStunServers);
  }

  /** "Colaboração: alternar conexão direta (P2P)" — liga/desliga a preferência e o link em curso. */
  toggleP2p(): void {
    const next = !this.allowP2pAsGuest();
    this.setAllowP2pAsGuest(next);
    this.ctx.chrome.toast(t(next ? COLLAB_MSG.P2P_ENABLED : COLLAB_MSG.P2P_DISABLED));
  }

  setAllowP2pAsGuest(enabled: boolean): void {
    if (this.s.prefs) {
      this.s.prefs.collabP2pAllowAsGuest = enabled;
      this.ctx.prefsStore?.savePrefs();
    }
    if (this.p2pTransport instanceof HybridCollabTransport) this.p2pTransport.setP2pEnabled(enabled);
    this.renderAllCollabUi();
  }

  setStunServers(servers: readonly string[]): void {
    if (this.s.prefs) {
      this.s.prefs.collabStunServers = [...servers];
      this.ctx.prefsStore?.savePrefs();
    }
  }

  /** "Colaboração: forçar via relay" — fecha o link direto; a edição continua pelo relay. */
  forceRelay(): void {
    if (this.p2pTransport instanceof HybridCollabTransport) {
      this.p2pTransport.forceRelay();
      this.ctx.chrome.toast(t(COLLAB_MSG.P2P_FORCED_RELAY));
      this.renderAllCollabUi();
    } else {
      this.ctx.chrome.toast(t(COLLAB_MSG.P2P_NOT_ACTIVE));
    }
  }

  /** "Colaboração: hospedar sala P2P" — escolhe o modo e abre o painel com o aviso de IP (sem iniciar). */
  openHostP2pRoom(): void {
    if (!this.isActive() && !P2P_HOST_MODES.includes(this.hostMode)) this.setHostMode(COLLAB_HOST_MODE.P2P_RELAY);
    this.openPopoverFocus(`[data-collab-act="${COLLAB_ACT.START}"]`);
  }

  /** "Colaboração: convidar sem servidor" — com a sala direta ativa gera o convite; senão prepara o modo. */
  openInviteDirect(): void {
    if (this.directHostInfo) {
      this.popoverOpen = true;
      void this.createDirectInvite();
      return;
    }
    if (!this.isActive()) this.setHostMode(COLLAB_HOST_MODE.P2P_DIRECT);
    this.openPopoverFocus(`[data-collab-act="${COLLAB_ACT.START}"]`);
  }

  /** "Colaboração: aceitar resposta de convidado" — foca o campo do código de resposta. */
  openAcceptAnswer(): void {
    this.openPopoverFocus(`#${ID_COLLAB_ANSWER_INPUT}`);
  }

  /** "Colaboração: entrar em sala" — foca o campo de convite. */
  openJoinRoom(): void {
    this.openPopoverFocus(`#${ID_COLLAB_JOIN_INPUT}`);
  }

  private openPopoverFocus(selector: string): void {
    this.popoverOpen = true;
    this.renderPopover();
    this.ctx.chrome.renderIslands();
    const surface = this.s.els['surface'];
    surface?.querySelector<HTMLElement>(selector)?.focus();
  }

  private setHostMode(mode: CollabHostMode): void {
    this.hostMode = mode;
    saveStorage(COLLAB_STORAGE_KEY.HOST_MODE, mode);
  }

  /**
   * Repassa a edição local do DBML ao `CollabClient` (sala ativa e sem aplicação remota em curso).
   * Antes de hidratar/sincronizar: o Host guarda a última edição local para reconciliar após `SyncStep2`
   * (sem perder edições feitas antes do `welcome`, #240); demais papéis recusam a publicação.
   */
  notifyLocalSourceChange(source: string): void {
    if (!this.client || this.applyingRemote || !this.client.canEdit()) return;
    if (!this.client.isHydrated() || this.awaitingInitialSync) {
      if (this.client.role === COLLAB_ROLE.HOST) this.pendingHostSource = source;
      return;
    }
    this.client.applyLocalDbmlText(source);
  }

  /**
   * `true` quando este navegador hospeda a Sala direta: o hub do servidor só repassa quadros cifrados, então o
   * documento vive aqui e a gravação do `.dbml` é daqui (na sala com servidor, o ator da sala grava).
   */
  persistsRoomOnClient(): boolean {
    return this.client !== null && this.roomKind === ROOM_KIND.DIRECT && this.directHostInfo !== null;
  }

  /** Agenda a gravação (debounce) do documento da Sala direta pelo caminho normal de salvar. */
  scheduleRoomSave(): void {
    if (this.roomSaveTimer !== null) clearTimeout(this.roomSaveTimer);
    this.roomSaveTimer = setTimeout(() => {
      this.roomSaveTimer = null;
      void this.ctx.doc.saveDocument();
    }, COLLAB_UI.DIRECT_SAVE_DEBOUNCE_MS);
  }

  /** Grava já a edição pendente da Sala direta (ao desconectar), sem esperar o debounce. */
  private flushRoomSave(): void {
    if (this.roomSaveTimer === null) return;
    clearTimeout(this.roomSaveTimer);
    this.roomSaveTimer = null;
    this.roomSaveFlush = this.ctx.doc.saveDocument();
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
    const normalizedDetail = toSidecarDetail(parseDetail(layout.detail));
    const next: LayoutStyleSnapshot = {
      colors: { ...(layout.colors ?? {}) },
      groups: structuredClone(layout.groups ?? {}),
      ...(normalizedDetail ? { detail: normalizedDetail } : {}),
    };
    const changes = diffStyle(this.styleBaseline, next);
    this.styleBaseline = next;
    if (!this.client || this.applyingRemote || !this.client.canEdit()) return;
    for (const change of changes) {
      if (change.kind === STYLE_CHANGE.TABLE_COLOR) this.client.setTableColor(change.key, change.color);
      else if (change.kind === STYLE_CHANGE.DETAIL_DEFAULT) this.client.setDetailDefault(change.level);
      else if (change.kind === STYLE_CHANGE.TABLE_DETAIL) this.client.setTableDetail(change.key, change.level);
      else if (change.kind === STYLE_CHANGE.GROUP_COLOR) this.client.setGroupColor(change.key, change.color);
      else this.client.setGroupCollapsed(change.key, change.collapsed);
    }
  }

  /** Repassa a posição de um cartão arrastado (ou restaurado por desfazer) ao `CollabClient`. */
  notifyLocalTablePos(tableKey: string, x: number, y: number): void {
    if (!this.client || this.applyingRemote || !this.client.canEdit()) return;
    if (!this.client.isHydrated() || this.awaitingInitialSync) {
      if (this.client.role === COLLAB_ROLE.HOST) this.pendingHostPositions.set(tableKey, { x, y });
      return;
    }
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
    const roleLabel = !this.client.hasWelcome()
      ? t(COLLAB_LABEL.CONNECTING)
      : this.isViewer()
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
      <button class="ib sm" data-collab-act="${COLLAB_ACT.TOGGLE_POPOVER}" title="${esc(t('Gerenciar sala'))}">⋯</button>`;

    const bar = existing ?? createSurfaceChild(surface, ID_COLLAB_BAR, 'island collab-live-bar');
    bar.innerHTML = html;
    bar.querySelectorAll<HTMLElement>('[data-follow-peer]').forEach((btn) => {
      btn.onclick = () => {
        const pid = btn.dataset['followPeer'];
        if (pid) this.toggleFollowPeer(pid);
      };
    });
    const manageBtn = bar.querySelector<HTMLElement>(`[data-collab-act="${COLLAB_ACT.TOGGLE_POPOVER}"]`);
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
      // tabela escondida em grupo recolhido: a presença aparece no bloco
      const rect = tableKey ? this.ctx.canvas.nodeRectOfTable(tableKey) : null;
      if (rect) {
        const sx = rect.x * this.s.zoom + this.s.pan.x;
        const sy = rect.y * this.s.zoom + this.s.pan.y;
        const sw = rect.w * this.s.zoom;
        const sh = rect.h * this.s.zoom;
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

  /**
   * Conecta pelo WebSocket. Só um convite com `#h=` (Sala P2P, D15) usa o transporte híbrido, que
   * anuncia `p2p-v1` e tenta o upgrade; os demais modos seguem com `WsCollabTransport` como na v0.6.
   */
  private connectClient(
    roomId: string,
    token: string,
    key?: string,
    relay?: string,
    baseUrl?: string,
    hostKey?: string,
    host = false,
  ): void {
    this.disconnectClient();
    const wsUrl = roomWsUrl(roomId, relay, baseUrl);
    const cipher = key ? CollabCipher.fromBase64Url(key) : null;
    let transport: CollabTransport;
    if (hostKey && cipher) {
      const hybrid = new HybridCollabTransport({
        wsUrl,
        roomId,
        token,
        displayName: this.displayName,
        cipher,
        hostPublicKey: hostKey,
        allowP2p: this.allowP2pAsGuest(),
        stunServers: this.stunServers(),
      });
      this.watchP2pTransport(hybrid);
      transport = hybrid;
    } else {
      transport = new WsCollabTransport(wsUrl, token, this.displayName);
    }
    this.attachClient(roomId, transport, cipher, host ? COLLAB_ROLE.HOST : undefined);
    this.armConnectTimeout();
  }

  /**
   * Sem `welcome` no prazo a sala não conectou (WebSocket bloqueado, servidor fora): avisa e volta ao
   * modo local, em vez de deixar quem abriu a sala preso num estado de conexão eterno.
   */
  private armConnectTimeout(): void {
    const client = this.client;
    this.clearConnectTimeout();
    this.connectTimer = setTimeout(() => {
      this.connectTimer = null;
      if (this.client !== client || !client || client.hasWelcome()) return;
      this.ctx.chrome.toast(t(COLLAB_MSG.CONNECT_TIMEOUT));
      void this.stopRoom();
    }, COLLAB_UI.CONNECT_TIMEOUT_MS);
  }

  private clearConnectTimeout(): void {
    if (this.connectTimer === null) return;
    clearTimeout(this.connectTimer);
    this.connectTimer = null;
  }

  /** Reage a `Direto (P2P)` · `Conectando direto…` · `Via relay` no painel e na barra de status. */
  private watchP2pTransport(transport: P2pTransport): void {
    this.p2pTransport = transport;
    this.unsubP2pStatus = transport.onStatusChange(() => {
      this.ctx.chrome.renderStatus();
      if (this.popoverOpen) this.renderPopover();
    });
    this.ctx.chrome.renderStatus();
  }

  private attachClient(
    roomId: string,
    transport: CollabTransport,
    cipher: CollabCipher | null,
    initialRole?: PeerRole,
  ): void {
    const client = new CollabClient({
      roomId,
      transport,
      cipher,
      initialRole,
      callbacks: {
        onDbmlChange: (text) => this.handleRemoteDbml(text),
        onHydrated: () => this.handleHydrated(),
        onSyncStep2: () => this.flushPendingHostEdits(),
        onLayoutChange: (layout) => this.handleRemoteLayout(layout),
        onTransportState: (state) => this.handleTransportState(state),
        onPeersChange: () => {
          this.clearConnectTimeout();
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
    const normalizedDetail = toSidecarDetail(parseDetail(extra.detail));
    this.styleBaseline = {
      colors: { ...(extra.colors ?? {}) },
      groups: structuredClone(extra.groups ?? {}),
      ...(normalizedDetail ? { detail: normalizedDetail } : {}),
    };
    this.syncEditorLock();
  }

  private disconnectClient(): void {
    this.clearConnectTimeout();
    this.flushRoomSave();
    this.awaitingInitialSync = false;
    this.pendingHostSource = null;
    this.pendingHostPositions.clear();
    if (this.client) {
      this.client.destroy();
      this.client = null;
    }
    this.unsubP2pStatus?.();
    this.unsubP2pStatus = null;
    const hadP2p = this.p2pTransport !== null;
    this.p2pTransport = null;
    this.roomKind = ROOM_KIND.PLAIN;
    this.directInvite = null;
    this.directAnswerCode = null;
    if (hadP2p) this.ctx.chrome?.renderStatus?.();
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
    if (this.client && !this.isEmptyHydrationOfHost(this.client.dbmlText.toString())) {
      this.handleRemoteDbml(this.client.dbmlText.toString());
    }
    this.syncEditorLock();
    if (this.directAnswerCode !== null) {
      // O Host aceitou o código de resposta: a sala abriu e o painel volta ao normal.
      this.directAnswerCode = null;
      this.popoverOpen = false;
      this.renderAllCollabUi();
    }
  }

  /**
   * Hidratação vazia do Host (o servidor ainda não mandou o texto, ou o documento não foi semeado):
   * adotá-la apagaria, fora do desfazer, o diagrama que o Host acabou de abrir (#241).
   */
  private isEmptyHydrationOfHost(text: string): boolean {
    return text === '' && this.client?.role === COLLAB_ROLE.HOST && this.s.source.trim() !== '';
  }

  /** Fechamento definitivo da conexão: avisa pelo código e volta ao modo local. */
  private handleTransportState(state: TransportState): void {
    if (state !== 'closed' || !this.client) return;
    const code = this.client.closeInfo()?.code;
    const direct = this.roomKind === ROOM_KIND.DIRECT && this.directHostInfo === null;
    const exhausted = this.client.closeInfo()?.reason === COLLAB_RTC.REASON_DIRECT_RECONNECT_EXHAUSTED;
    const message = direct
      ? exhausted
        ? COLLAB_MSG.DIRECT_RECONNECT_EXHAUSTED
        : COLLAB_MSG.DIRECT_CONNECTION_LOST
      : code === COLLAB_CLOSE_CODE.UNAUTHORIZED
        ? COLLAB_MSG.ROOM_UNAUTHORIZED
        : code === COLLAB_CLOSE_CODE.ROOM_FULL
          ? COLLAB_MSG.ROOM_FULL
          : code === COLLAB_CLOSE_CODE.ROOM_CLOSED
            ? COLLAB_MSG.ROOM_CLOSED
            : COLLAB_MSG.CONNECTION_LOST;
    this.ctx.chrome.toast(t(message));
    this.hostInfo = null;
    this.directHostInfo = null;
    this.disconnectClient();
    this.renderAllCollabUi();
  }

  /** Reconcilia edições locais que o Host fez antes do `SyncStep2` inicial do servidor (#240). */
  private flushPendingHostEdits(): void {
    if (!this.awaitingInitialSync) return;
    this.awaitingInitialSync = false;
    const pendingSource = this.pendingHostSource;
    this.pendingHostSource = null;
    if (pendingSource !== null && this.client?.canEdit() && this.client.isHydrated()) {
      this.client.applyLocalDbmlText(pendingSource);
    }
    if (this.pendingHostPositions.size > 0) {
      const positions = new Map(this.pendingHostPositions);
      this.pendingHostPositions.clear();
      for (const [key, pos] of positions) {
        this.s.positions[key] = pos;
        this.client?.setTablePos(key, pos.x, pos.y);
      }
    }
  }

  private handleRemoteDbml(text: string): void {
    if (this.awaitingInitialSync && this.pendingHostSource !== null) {
      const pendingSource = this.pendingHostSource;
      this.pendingHostSource = null;
      if (this.client?.canEdit() && this.client.isHydrated()) {
        this.client.applyLocalDbmlText(pendingSource);
      }
      return;
    }
    if (text === this.s.source) return;
    this.applyingRemote = true;
    try {
      this.s.source = text;
      if (this.persistsRoomOnClient()) this.scheduleRoomSave();
      else this.s.hostSource = text;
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
        if (!this.pendingHostPositions.has(k)) this.s.positions[k] = { x: pos.x, y: pos.y };
      }
      // Cores, detalhe e grupos da sala entram no layout em memória (o próximo `saveLayout` não os reverte) e
      // viram a base local: não são mudança do usuário.
      const next: Partial<SidecarLayout> = { ...this.s.extraLayout };
      if (Object.keys(layout.colors).length > 0) next.colors = { ...layout.colors };
      else delete next.colors;
      if (Object.keys(layout.groups).length > 0) next.groups = structuredClone(layout.groups);
      else delete next.groups;
      if (layout.detail && (layout.detail.default || (layout.detail.tables && Object.keys(layout.detail.tables).length > 0))) {
        next.detail = structuredClone(layout.detail);
      } else {
        delete next.detail;
      }
      this.s.extraLayout = next;
      this.styleBaseline = {
        colors: { ...layout.colors },
        groups: structuredClone(layout.groups),
        ...(layout.detail ? { detail: structuredClone(layout.detail) } : {}),
      };
      this.ctx.doc.refreshDetail?.();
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
      this.clearConnectTimeout();
      if (msg.role !== COLLAB_ROLE.HOST) {
        this.awaitingInitialSync = false;
        this.pendingHostSource = null;
        this.pendingHostPositions.clear();
      }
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

  /** Ícone de link direto do participante (capacidade `p2p-v1` anunciada numa Sala P2P). */
  private peerLinkHtml(peer: RemotePeerState): string {
    if (this.roomKind === ROOM_KIND.PLAIN || !peer.info.capabilities?.includes(COLLAB_CAPABILITY.P2P_V1)) return '';
    const title = esc(t(COLLAB_LABEL.PEER_DIRECT_ICON_TITLE));
    return `<span class="collab-peer-link" role="img" aria-label="${title}" title="${title}">${ICON('Link2', 12)}</span>`;
  }

  /** Aviso inline (sem modal) sobre a exposição do IP. */
  private p2pNoticeHtml(): string {
    return `<div id="${ID_COLLAB_P2P_NOTICE}" class="collab-notice" role="note">${esc(t(COLLAB_LABEL.P2P_IP_NOTICE))}</div>`;
  }

  /** Linha com o estado do transporte (+ "Forçar via relay" enquanto há link direto ou tentativa). */
  private transportRowHtml(): string {
    const status = this.transportStatus();
    if (status === null) return '';
    const force =
      this.p2pTransport instanceof HybridCollabTransport && status !== 'ws'
        ? `<button class="collab-btn" data-collab-act="${COLLAB_ACT.FORCE_RELAY}">${esc(t(COLLAB_LABEL.FORCE_RELAY))}</button>`
        : '';
    return `<div class="collab-status-row"><span class="collab-transport" role="status" data-transport="${status}" title="${esc(t(COLLAB_LABEL.STATUS_TITLE))}">${esc(t(transportStatusLabel(status)))}</span>${force}</div>`;
  }

  private qrHtml(text: string, alt: string): string {
    const svg = renderQrSvg(text);
    return svg
      ? `<div class="collab-qr" role="img" aria-label="${esc(t(alt))}">${svg}</div>`
      : `<div class="collab-empty">${esc(t(COLLAB_LABEL.INVITE_QR_TOO_LONG))}</div>`;
  }

  private directMessageHtml(): string {
    const message = this.hostStartError ?? (this.directMessage ? t(this.directMessage) : null);
    return message ? `<div class="collab-error" role="alert">${esc(message)}</div>` : '';
  }

  /** Host da Sala direta: convite de uso único (texto + QR) e campo para colar o código de resposta. */
  private directHostHtml(): string {
    const invite = this.directInvite
      ? `<textarea class="collab-input collab-code" readonly rows="3" aria-label="${esc(t(COLLAB_LABEL.INVITE_DIRECT))}">${esc(this.directInvite.link)}</textarea>
         <button class="collab-btn primary" data-collab-act="${COLLAB_ACT.COPY_DIRECT_INVITE}">${esc(t(COLLAB_LABEL.INVITE_COPY))}</button>
         ${this.qrHtml(this.directInvite.link, COLLAB_LABEL.INVITE_QR_ALT)}`
      : '';
    return `<div class="collab-links">
        <button class="collab-btn ${this.directInvite ? '' : 'primary'}" data-collab-act="${COLLAB_ACT.NEW_DIRECT_INVITE}">${esc(t(COLLAB_LABEL.INVITE_DIRECT))}</button>
      </div>
      ${invite}
      <label class="collab-label" for="${ID_COLLAB_ANSWER_INPUT}">${esc(t(COLLAB_LABEL.ANSWER_LABEL))}</label>
      <div class="collab-join-row">
        <input id="${ID_COLLAB_ANSWER_INPUT}" class="collab-input" placeholder="dbml-answer:…" autocomplete="off" />
        <button class="collab-btn" data-collab-act="${COLLAB_ACT.ACCEPT_ANSWER}">${esc(t(COLLAB_LABEL.ANSWER_ACCEPT))}</button>
      </div>`;
  }

  /** Convidado da Sala direta: código de resposta (copiar + QR) até o Host aceitar. */
  private directGuestHtml(): string {
    if (this.directAnswerCode === null) return '';
    return `<label class="collab-label">${esc(t(COLLAB_LABEL.ANSWER_CODE_LABEL))}</label>
      <textarea class="collab-input collab-code" readonly rows="3" aria-label="${esc(t(COLLAB_LABEL.ANSWER_CODE_LABEL))}">${esc(this.directAnswerCode)}</textarea>
      <button class="collab-btn primary" data-collab-act="${COLLAB_ACT.COPY_DIRECT_ANSWER}">${esc(t(COLLAB_LABEL.ANSWER_COPY))}</button>
      ${this.qrHtml(this.directAnswerCode, COLLAB_LABEL.ANSWER_QR_ALT)}
      <div class="collab-empty">${esc(t(COLLAB_LABEL.DIRECT_WAITING))}</div>`;
  }

  /** Preferências `collab.p2p.*` (recolhidas): permitir P2P ao entrar e lista STUN. */
  private p2pSettingsHtml(): string {
    return `<details class="collab-p2p-settings">
        <summary>${esc(t(COLLAB_LABEL.P2P_SETTINGS))}</summary>
        <label class="collab-check"><input type="checkbox" data-collab-act="${COLLAB_ACT.TOGGLE_ALLOW_P2P}" ${this.allowP2pAsGuest() ? 'checked' : ''} /> ${esc(t(COLLAB_LABEL.ALLOW_P2P))}</label>
        <label class="collab-label" for="${ID_COLLAB_STUN_INPUT}">${esc(t(COLLAB_LABEL.STUN_LABEL))}</label>
        <textarea id="${ID_COLLAB_STUN_INPUT}" class="collab-input" rows="2" spellcheck="false">${esc(formatStunList(this.stunServers()))}</textarea>
      </details>`;
  }

  private modeButtonHtml(mode: CollabHostMode, label: string): string {
    return `<button class="collab-mode-btn ${this.hostMode === mode ? 'on' : ''}" role="radio" aria-checked="${this.hostMode === mode}" data-collab-mode="${mode}">${esc(t(label))}</button>`;
  }

  private buildPopoverHtml(): string {
    const active = this.isActive();
    const peers = this.getPeers();
    const peerItems = peers
      .map(
        (p) =>
          `<div class="collab-peer-row"><span class="collab-peer-dot" style="background:${esc(p.info.color)}"></span><span>${esc(p.info.display_name)}</span>${this.peerLinkHtml(p)}<span class="collab-peer-role">${esc(p.info.role)}</span></div>`,
      )
      .join('');

    const shareSection = this.hostInfo
      ? `<div class="collab-links">
           <button class="collab-btn primary" data-collab-act="${COLLAB_ACT.COPY_EDITOR}">${esc(t('Copiar link Editor'))}</button>
           <button class="collab-btn" data-collab-act="${COLLAB_ACT.COPY_VIEWER}">${esc(t('Copiar link Viewer'))}</button>
         </div>`
      : '';
    const directSection = this.directHostInfo ? this.directHostHtml() : this.directGuestHtml();
    const notice = this.isP2pRoom() ? this.p2pNoticeHtml() : '';
    const leaving = this.hostInfo || this.directHostInfo;

    const activeSection = active
      ? `<div class="collab-section">
           <div class="collab-status-row"><span class="collab-dot"></span><strong>${esc(t('Sala ativa'))}</strong> <span class="collab-peer-role">${esc(this.client?.role ?? '')}</span></div>
           ${this.transportRowHtml()}
           ${notice}
           ${shareSection}
           ${directSection}
           ${this.directMessageHtml()}
           <div class="collab-peer-list">${peerItems || `<div class="collab-empty">${esc(t('Aguardando participantes…'))}</div>`}</div>
           <button class="collab-btn danger" data-collab-act="${leaving ? COLLAB_ACT.STOP : COLLAB_ACT.LEAVE}">${esc(leaving ? t('Encerrar sala') : t('Sair da sala'))}</button>
         </div>`
      : `<div class="collab-section">
           <label class="collab-label" for="${ID_COLLAB_NAME_INPUT}">${esc(t('Seu nome'))}</label>
           <input id="${ID_COLLAB_NAME_INPUT}" class="collab-input" maxlength="48" value="${esc(this.displayName)}" />
           <div class="collab-mode-row" role="radiogroup" aria-label="${esc(t(COLLAB_LABEL.HOST_MODE_GROUP))}">
             ${this.modeButtonHtml(COLLAB_HOST_MODE.LOCAL, COLLAB_LABEL.MODE_LOCAL)}
             ${this.modeButtonHtml(COLLAB_HOST_MODE.RELAY, COLLAB_LABEL.MODE_RELAY)}
             ${this.modeButtonHtml(COLLAB_HOST_MODE.P2P_RELAY, COLLAB_LABEL.MODE_P2P_RELAY)}
             ${this.modeButtonHtml(COLLAB_HOST_MODE.P2P_DIRECT, COLLAB_LABEL.MODE_P2P_DIRECT)}
           </div>
           ${P2P_HOST_MODES.includes(this.hostMode) ? this.p2pNoticeHtml() : ''}
           ${
             this.hostMode === COLLAB_HOST_MODE.RELAY || this.hostMode === COLLAB_HOST_MODE.P2P_RELAY
               ? `<input id="${ID_COLLAB_RELAY_INPUT}" class="collab-input" placeholder="wss://relay.example.com" value="${esc(this.relayUrl)}" aria-label="Relay" />
                  <input id="${ID_COLLAB_RELAY_SECRET_INPUT}" class="collab-input" type="password" autocomplete="off" placeholder="${esc(t(COLLAB_LABEL.RELAY_SECRET))}" value="${esc(this.relaySecret)}" aria-label="${esc(t(COLLAB_LABEL.RELAY_SECRET))}" />`
               : ''
           }
           <button class="collab-btn primary" data-collab-act="${COLLAB_ACT.START}">${esc(t('Iniciar sala'))}</button>
           ${this.directMessageHtml()}
           <div class="collab-sep"></div>
           <label class="collab-label" for="${ID_COLLAB_JOIN_INPUT}">${esc(t('Entrar com link'))}</label>
           <div class="collab-join-row">
             <input id="${ID_COLLAB_JOIN_INPUT}" class="collab-input" placeholder="#room=...&t=...&k=..." />
             <button class="collab-btn" data-collab-act="${COLLAB_ACT.JOIN}">${esc(t('Entrar'))}</button>
           </div>
           ${this.p2pSettingsHtml()}
         </div>`;

    return `<div class="collab-pop-head"><span>${esc(t('Modo Ao Vivo (E2EE)'))}</span><button class="ib sm" data-collab-act="${COLLAB_ACT.CLOSE}">✕</button></div>${activeSection}`;
  }

  private bindPopoverEvents(pop: Element): void {
    const nameInput = pop.querySelector<HTMLInputElement>(`#${ID_COLLAB_NAME_INPUT}`);
    if (nameInput) {
      nameInput.oninput = () => {
        this.displayName = clampDisplayName(nameInput.value);
        saveStorage(COLLAB_STORAGE_KEY.DISPLAY_NAME, this.displayName);
      };
    }
    const relayInput = pop.querySelector<HTMLInputElement>(`#${ID_COLLAB_RELAY_INPUT}`);
    if (relayInput) {
      relayInput.oninput = () => {
        this.relayUrl = relayInput.value.trim();
        saveStorage(COLLAB_STORAGE_KEY.RELAY_URL, this.relayUrl);
      };
    }
    const secretInput = pop.querySelector<HTMLInputElement>(`#${ID_COLLAB_RELAY_SECRET_INPUT}`);
    if (secretInput) secretInput.oninput = () => (this.relaySecret = secretInput.value);
    const stunInput = pop.querySelector<HTMLTextAreaElement>(`#${ID_COLLAB_STUN_INPUT}`);
    if (stunInput) stunInput.onchange = () => this.setStunServers(parseStunList(stunInput.value));
    pop.querySelectorAll<HTMLElement>('[data-collab-mode]').forEach((btn) => {
      btn.onclick = () => {
        const mode = btn.dataset['collabMode'] ?? '';
        this.setHostMode(HOST_MODES.includes(mode) ? (mode as CollabHostMode) : COLLAB_HOST_MODE.LOCAL);
        this.directMessage = null;
        this.hostStartError = null;
        this.renderPopover();
      };
    });
    pop.querySelectorAll<HTMLElement>('[data-collab-act]').forEach((btn) => {
      const act = btn.dataset['collabAct'];
      if (act === COLLAB_ACT.TOGGLE_ALLOW_P2P) {
        btn.onchange = () => this.setAllowP2pAsGuest((btn as HTMLInputElement).checked);
        return;
      }
      btn.onclick = () => this.runPopoverAction(pop, act);
    });
    const answerInput = pop.querySelector<HTMLInputElement>(`#${ID_COLLAB_ANSWER_INPUT}`);
    if (answerInput) {
      answerInput.onkeydown = (ev) => {
        if (ev.key === 'Enter') void this.acceptDirectAnswer(answerInput.value);
      };
    }
    const joinInput = pop.querySelector<HTMLInputElement>(`#${ID_COLLAB_JOIN_INPUT}`);
    if (joinInput) {
      joinInput.onkeydown = (ev) => {
        if (ev.key === 'Enter' && joinInput.value) void this.joinFromLink(joinInput.value);
      };
    }
  }

  private runPopoverAction(pop: Element, act: string | undefined): void {
    if (act === COLLAB_ACT.CLOSE) this.closePopover();
    else if (act === COLLAB_ACT.START) void this.startRoom();
    else if (act === COLLAB_ACT.STOP) void this.stopRoom();
    else if (act === COLLAB_ACT.LEAVE) this.leaveRoom();
    else if (act === COLLAB_ACT.FORCE_RELAY) this.forceRelay();
    else if (act === COLLAB_ACT.NEW_DIRECT_INVITE) void this.createDirectInvite();
    else if (act === COLLAB_ACT.ACCEPT_ANSWER) {
      const inp = pop.querySelector<HTMLInputElement>(`#${ID_COLLAB_ANSWER_INPUT}`);
      if (inp?.value) void this.acceptDirectAnswer(inp.value);
    } else if (act === COLLAB_ACT.COPY_DIRECT_INVITE && this.directInvite) {
      void copyText(this.directInvite.link);
      this.ctx.chrome.toast(t(COLLAB_LABEL.INVITE_COPIED));
    } else if (act === COLLAB_ACT.COPY_DIRECT_ANSWER && this.directAnswerCode) {
      void copyText(this.directAnswerCode);
      this.ctx.chrome.toast(t(COLLAB_LABEL.ANSWER_COPIED));
    } else if (act === COLLAB_ACT.COPY_EDITOR && this.hostInfo) {
      void copyText(this.hostInfo.editor_url);
      this.ctx.chrome.toast(t('Link de Editor copiado'));
    } else if (act === COLLAB_ACT.COPY_VIEWER && this.hostInfo) {
      void copyText(this.hostInfo.viewer_url);
      this.ctx.chrome.toast(t('Link de Viewer copiado'));
    } else if (act === COLLAB_ACT.JOIN) {
      const inp = pop.querySelector<HTMLInputElement>(`#${ID_COLLAB_JOIN_INPUT}`);
      if (inp?.value) void this.joinFromLink(inp.value);
    }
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
