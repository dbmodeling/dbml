/**
 * `CollabTransport` pronto para WebRTC, transporte WebSocket (`WsCollabTransport`) e `CollabClient` Yjs.
 *
 * Neutro: sem DOM nem `window`. O WebSocket vem de uma fábrica injetável (padrão:
 * `globalThis.WebSocket`, presente no navegador e no Node 22 do extension host).
 */

import * as Y from 'yjs';
import * as encoding from 'lib0/encoding';
import * as decoding from 'lib0/decoding';
import {
  COLLAB_CLOSE_CODE,
  COLLAB_CLOSE_REASON,
  COLLAB_DEFAULT_DISPLAY_NAME,
  COLLAB_DEFAULT_PEER_COLOR,
  COLLAB_DEFAULT_ROLE,
  COLLAB_DETAIL_ALIASES,
  COLLAB_DETAIL_LEVEL,
  COLLAB_DOC_KEYS,
  COLLAB_FRAME,
  COLLAB_LIMITS,
  COLLAB_ORIGIN,
  COLLAB_PEER_COLORS,
  COLLAB_PEER_COLOR_PATTERN,
  COLLAB_PROTOCOL_VERSION,
  COLLAB_TERMINAL_CLOSE_CODES,
  COLLAB_ROUTES,
  COLLAB_URL_SCHEME,
  WS_BINARY_TYPE,
  WS_READY_STATE_OPEN,
} from './constants.js';
import {
  CollabCipher,
  HybridNonceGenerator,
  UnencryptedFrameRejectedError,
  clampDisplayName,
  decodeRoutedFrame,
  encodeRoutedFrame,
  sanitizeCapabilities,
  utf8Decode,
  utf8Encode,
} from './crypto.js';

export type PeerRole = 'host' | 'editor' | 'viewer';
export type FrameReliability = 'reliable' | 'unreliable';
export type TransportState = 'connecting' | 'connected' | 'reconnecting' | 'closed';
export type TransportVia = 'rtc' | 'ws';

export interface PeerCursor {
  x: number;
  y: number;
}

export interface PeerViewport {
  pan_x: number;
  pan_y: number;
  zoom: number;
}

export interface PeerInfo {
  peer_id: string;
  display_name: string;
  color: string;
  role: PeerRole;
  capabilities?: string[];
}

export interface PeerAwareness {
  peer_id: string;
  display_name: string;
  color: string;
  role: PeerRole;
  seq: number;
  cursor?: PeerCursor;
  selected_table?: string;
  dragging_table?: string;
  viewport?: PeerViewport;
}

export type ControlMessage =
  | {
      type: 'client_hello';
      protocol_version: number;
      token: string;
      display_name: string;
      capabilities?: string[];
    }
  | {
      type: 'welcome';
      peer_id: string;
      role: PeerRole;
      color: string;
      room_id: string;
      peers: PeerInfo[];
      host_connected: boolean;
    }
  | { type: 'peer_joined'; peer: PeerInfo }
  | { type: 'peer_left'; peer_id: string }
  | { type: 'host_disconnected' }
  | { type: 'host_reconnected' }
  | { type: 'transport_switched'; via: TransportVia }
  | { type: 'room_closed'; reason: string }
  | { type: 'error'; code: string; message: string };

/** Código e razão do fechamento definitivo (a UI escolhe a mensagem: 4409 sala cheia, 4401, 4410...). */
export interface CollabCloseInfo {
  code: number;
  reason: string;
}

/** Phase 2 WebRTC-ready transport abstraction (`reliable` vs `unreliable`, optional `targetPeerId`). */
export interface CollabTransport {
  send(frame: Uint8Array, reliability: FrameReliability, targetPeerId?: string): void;
  onFrame(cb: (frame: Uint8Array, fromPeerId?: string) => void): () => void;
  onStateChange(cb: (state: TransportState) => void): () => void;
  close(code?: number, reason?: string): void;
  /** Motivo do estado `closed` definitivo, se o transporte souber (`null` enquanto vivo). */
  closeInfo?(): CollabCloseInfo | null;
  /** Notificação opcional quando o transporte alterna WS <-> RTC e precisa reconciliar com `SyncStep1`. */
  onReconcileNeeded?(cb: () => void): () => void;
}

/** Raw `lib0` Yjs SyncMessage tag constants matching `yrs::sync::SyncMessage`. */
const YJS_SYNC_STEP1 = 0;
const YJS_SYNC_STEP2 = 1;
const YJS_SYNC_UPDATE = 2;

export function encodeYjsSyncStep1(doc: Y.Doc): Uint8Array {
  const enc = encoding.createEncoder();
  encoding.writeVarUint(enc, YJS_SYNC_STEP1);
  encoding.writeVarUint8Array(enc, Y.encodeStateVector(doc));
  return encoding.toUint8Array(enc);
}

export function encodeYjsSyncStep2(doc: Y.Doc, remoteStateVector: Uint8Array): Uint8Array {
  const enc = encoding.createEncoder();
  encoding.writeVarUint(enc, YJS_SYNC_STEP2);
  encoding.writeVarUint8Array(enc, Y.encodeStateAsUpdate(doc, remoteStateVector));
  return encoding.toUint8Array(enc);
}

export function encodeYjsUpdate(update: Uint8Array): Uint8Array {
  const enc = encoding.createEncoder();
  encoding.writeVarUint(enc, YJS_SYNC_UPDATE);
  encoding.writeVarUint8Array(enc, update);
  return encoding.toUint8Array(enc);
}

export function encodeControlFrame(msg: ControlMessage): Uint8Array {
  const payload = utf8Encode(JSON.stringify(msg));
  const frame = new Uint8Array(1 + payload.length);
  frame[0] = COLLAB_FRAME.CONTROL;
  frame.set(payload, 1);
  return frame;
}

/** Forma mínima de WebSocket usada pelo transporte (navegador ou Node 22). */
export interface CollabSocket {
  binaryType: string;
  readonly readyState: number;
  onopen: ((ev: unknown) => void) | null;
  onmessage: ((ev: { data: unknown }) => void) | null;
  onclose: ((ev: { code: number; reason?: string }) => void) | null;
  onerror: ((ev: unknown) => void) | null;
  send(data: Uint8Array): void;
  close(code?: number, reason?: string): void;
}

export type CollabSocketFactory = (url: string) => CollabSocket;

type WebSocketCtor = new (url: string) => unknown;

/** Fábrica padrão sobre `globalThis.WebSocket`; falha com mensagem clara se o runtime não tiver. */
export function defaultSocketFactory(): CollabSocketFactory {
  const ctor = (globalThis as { WebSocket?: WebSocketCtor }).WebSocket;
  if (!ctor) {
    throw new Error('WebSocket indisponível neste runtime (requer navegador ou Node 22+)');
  }
  return (url) => new ctor(url) as CollabSocket;
}

/** Implementação WebSocket do `CollabTransport`, com autenticação `ClientHello` no primeiro frame. */
export class WsCollabTransport implements CollabTransport {
  private readonly wsUrl: string;
  private readonly helloFrame: Uint8Array;
  private readonly socketFactory: CollabSocketFactory;
  private socket: CollabSocket | null = null;
  private readonly frameListeners = new Set<(frame: Uint8Array, fromPeerId?: string) => void>();
  private readonly stateListeners = new Set<(state: TransportState) => void>();
  private closedPermanently = false;
  private reconnectAttempt = 0;
  private reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  private lastCloseInfo: CollabCloseInfo | null = null;

  constructor(
    wsUrl: string,
    token: string,
    displayName: string,
    socketFactory?: CollabSocketFactory,
    capabilities?: readonly string[],
  ) {
    this.wsUrl = wsUrl;
    this.socketFactory = socketFactory ?? defaultSocketFactory();
    const sanitizedCaps = sanitizeCapabilities(capabilities);
    const hello: ControlMessage =
      sanitizedCaps.length > 0
        ? {
            type: 'client_hello',
            protocol_version: COLLAB_PROTOCOL_VERSION,
            token,
            display_name: clampDisplayName(displayName),
            capabilities: sanitizedCaps,
          }
        : {
            type: 'client_hello',
            protocol_version: COLLAB_PROTOCOL_VERSION,
            token,
            display_name: clampDisplayName(displayName),
          };
    this.helloFrame = encodeControlFrame(hello);
    this.connect();
  }

  /** Halts auto-reconnect (called when `ControlMessage::RoomClosed` arrives). */
  stopReconnect(): void {
    this.closedPermanently = true;
    if (this.reconnectTimer !== null) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
  }

  /** Com `targetPeerId`, envelopa em `FRAME_ROUTED` para unicast via servidor/relay. */
  send(frame: Uint8Array, _reliability: FrameReliability, targetPeerId?: string): void {
    if (this.socket && this.socket.readyState === WS_READY_STATE_OPEN) {
      let wire = frame;
      if (targetPeerId !== undefined) {
        try {
          wire = encodeRoutedFrame(targetPeerId, frame);
        } catch {
          return;
        }
      }
      this.socket.send(wire);
    }
  }

  onFrame(cb: (frame: Uint8Array, fromPeerId?: string) => void): () => void {
    this.frameListeners.add(cb);
    return () => this.frameListeners.delete(cb);
  }

  onStateChange(cb: (state: TransportState) => void): () => void {
    this.stateListeners.add(cb);
    return () => this.stateListeners.delete(cb);
  }

  /** Código/razão do fechamento definitivo (`null` enquanto conectado ou reconectando). */
  closeInfo(): CollabCloseInfo | null {
    return this.lastCloseInfo;
  }

  close(code: number = COLLAB_CLOSE_CODE.NORMAL, reason: string = COLLAB_CLOSE_REASON.CLIENT_LEFT): void {
    this.stopReconnect();
    this.lastCloseInfo ??= { code, reason };
    if (this.socket) {
      try {
        this.socket.close(code, reason);
      } catch {
        // ignore
      }
      this.socket = null;
    }
    this.emitState('closed');
  }

  private connect(): void {
    if (this.closedPermanently) return;
    this.emitState(this.reconnectAttempt === 0 ? 'connecting' : 'reconnecting');
    const ws = this.socketFactory(this.wsUrl);
    ws.binaryType = WS_BINARY_TYPE;
    this.socket = ws;

    ws.onopen = () => {
      this.reconnectAttempt = 0;
      ws.send(this.helloFrame);
      this.emitState('connected');
    };

    ws.onmessage = (event) => {
      if (event.data instanceof ArrayBuffer) {
        const bytes = new Uint8Array(event.data);
        if (bytes[0] === COLLAB_FRAME.ROUTED) {
          // Servidor→cliente: o `peer_id` do envelope é a ORIGEM.
          const routed = decodeRoutedFrame(bytes);
          if (!routed) return;
          for (const cb of this.frameListeners) cb(routed.inner, routed.peerId);
          return;
        }
        for (const cb of this.frameListeners) cb(bytes);
      }
    };

    ws.onclose = (event) => {
      this.socket = null;
      const reason = event.reason ?? '';
      // 4401 Unauthorized, 4409 sala cheia e 4410 RoomClosed encerram o ciclo de reconexão.
      if (this.closedPermanently || COLLAB_TERMINAL_CLOSE_CODES.includes(event.code)) {
        this.finishClosed({ code: event.code, reason });
        return;
      }
      if (this.reconnectAttempt >= COLLAB_LIMITS.MAX_RECONNECT_ATTEMPTS) {
        this.finishClosed({ code: event.code, reason: reason || COLLAB_CLOSE_REASON.RECONNECT_EXHAUSTED });
        return;
      }
      this.scheduleReconnect();
    };

    ws.onerror = () => {
      // onclose handles backoff
    };
  }

  private finishClosed(info: CollabCloseInfo): void {
    this.closedPermanently = true;
    this.lastCloseInfo ??= info;
    this.emitState('closed');
  }

  private scheduleReconnect(): void {
    const delay = Math.min(
      COLLAB_LIMITS.RECONNECT_BASE_MS * 2 ** this.reconnectAttempt,
      COLLAB_LIMITS.RECONNECT_MAX_MS,
    );
    this.reconnectAttempt += 1;
    this.emitState('reconnecting');
    this.reconnectTimer = setTimeout(() => {
      this.reconnectTimer = null;
      this.connect();
    }, delay);
  }

  private emitState(state: TransportState): void {
    for (const cb of this.stateListeners) cb(state);
  }
}

export interface RemotePeerState {
  info: PeerInfo;
  awareness?: PeerAwareness;
  lastSeq: number;
  lastSeenMs: number;
}

export type CollabDetailLevel = (typeof COLLAB_DETAIL_LEVEL)[keyof typeof COLLAB_DETAIL_LEVEL];

export interface CollabDetailConfig {
  default?: CollabDetailLevel;
  tables?: Record<string, CollabDetailLevel>;
}

export interface CollabLayoutSnapshot {
  tables: Record<string, { x: number; y: number }>;
  colors: Record<string, string>;
  groups: Record<string, { color?: string; collapsed?: boolean }>;
  detail?: CollabDetailConfig;
}

export interface CollabClientCallbacks {
  /** Texto `dbml` mudou por origem não local (peer remoto). */
  onDbmlChange?: (text: string) => void;
  /** Só quando `layout_tables`/`layout_groups` mudam por origem não local (nunca por texto puro). */
  onLayoutChange?: (layout: CollabLayoutSnapshot) => void;
  /**
   * Doc hidratado (primeiro `SyncStep2` recebido, ou na hora para o Host que semeia). Antes disso
   * `applyLocalDbmlText` é recusado; o consumidor deve então adotar `dbmlText` como fonte.
   */
  onHydrated?: () => void;
  /** Disparado sempre que um `SyncStep2` remoto termina de ser aplicado ao `Y.Doc`. */
  onSyncStep2?: () => void;
  onPeersChange?: (peers: RemotePeerState[]) => void;
  onControlEvent?: (msg: ControlMessage) => void;
  onTransportState?: (state: TransportState) => void;
}

export interface CollabClientOptions {
  roomId: string;
  transport: CollabTransport;
  cipher?: CollabCipher | null;
  callbacks?: CollabClientCallbacks;
  /**
   * Papel assumido antes do `Welcome`. Quem abre a sala (já tem o `host_token`) passa `host` para
   * poder editar enquanto o transporte conecta; o `Welcome` do servidor continua sendo a palavra final.
   * Padrão: `viewer` (quem entra por link só ganha permissão quando o servidor a concede).
   */
  initialRole?: PeerRole;
}

/**
 * Yjs CRDT + E2EE + Presence client for a single Live Collaborative Room.
 *
 * Joining peers always start with an empty `Y.Doc` and hydrate via `SyncStep1`/`SyncStep2`.
 *
 * Contrato para consumidores (Web/VS Code):
 * - **Hidratação:** `isHydrated()` / `onHydrated`. Antes de hidratar, `applyLocalDbmlText` devolve
 *   `false` e não publica nada (o texto local do joiner duplicaria o da sala). Ao hidratar, adote
 *   `dbmlText.toString()` como fonte. O Host fica hidratado ao chamar `seedInitial` (ou ao receber
 *   `Welcome` com papel `host`).
 * - **Reconexão:** a cada `Welcome`, quem pode editar e já está hidratado empurra o estado completo
 *   (edições feitas offline) além do `SyncStep1`.
 * - **Layout:** publique posição/cor/grupo com `setTablePos`, `setTableColor`, `setGroupColor` e
 *   `setGroupCollapsed` (todas devolvem `false` e não publicam sem permissão ou antes de hidratar);
 *   `onLayoutChange` só dispara quando os maps de layout mudam por origem remota.
 * - **Fechamento:** `closeInfo()` expõe código/razão quando o transporte desiste (4409, 4401, 4410
 *   ou tentativas de reconexão esgotadas).
 */
export class CollabClient {
  readonly doc: Y.Doc;
  readonly dbmlText: Y.Text;
  readonly layoutTables: Y.Map<unknown>;
  readonly layoutGroups: Y.Map<unknown>;

  readonly roomId: string;
  private readonly transport: CollabTransport;
  private readonly cipher: CollabCipher | null;
  private readonly nonces = new HybridNonceGenerator();
  private readonly callbacks: CollabClientCallbacks;

  peerId: string | null = null;
  role: PeerRole = COLLAB_DEFAULT_ROLE;
  color: string = COLLAB_DEFAULT_PEER_COLOR;
  displayName: string = COLLAB_DEFAULT_DISPLAY_NAME;
  hostConnected = true;

  /** Peers anunciados pelo servidor (`Welcome`/`PeerJoined`); só eles têm awareness aceita. */
  private readonly announced = new Map<string, AnnouncedPeer>();
  /** Presença viva (awareness recente); o prune remove a entrada do peer silencioso. */
  private readonly presence = new Map<string, PresenceEntry>();
  private hydrated = false;
  private awarenessSeq = 0;
  private lastAwarenessSentAt = 0;
  private pendingAwarenessTimer: ReturnType<typeof setTimeout> | null = null;
  private pendingAwarenessDraft: Omit<PeerAwareness, 'peer_id' | 'display_name' | 'color' | 'role' | 'seq'> | null = null;
  private readonly pruneTimer: ReturnType<typeof setInterval>;
  private readonly unsubFrame: () => void;
  private readonly unsubState: () => void;
  private readonly unsubReconcile: () => void;

  constructor(options: CollabClientOptions) {
    this.roomId = options.roomId;
    this.transport = options.transport;
    this.cipher = options.cipher ?? null;
    this.callbacks = options.callbacks ?? {};
    this.role = options.initialRole ?? COLLAB_DEFAULT_ROLE;

    this.doc = new Y.Doc({ gc: true });
    this.dbmlText = this.doc.getText(COLLAB_DOC_KEYS.TEXT_DBML);
    this.layoutTables = this.doc.getMap(COLLAB_DOC_KEYS.MAP_LAYOUT_TABLES);
    this.layoutGroups = this.doc.getMap(COLLAB_DOC_KEYS.MAP_LAYOUT_GROUPS);

    this.doc.on('update', (update: Uint8Array, origin: unknown) => {
      if (origin === COLLAB_ORIGIN.REMOTE) return;
      if (!this.canEdit()) return;
      void this.sendDataFrame(COLLAB_FRAME.SYNC_UPDATE, encodeYjsUpdate(update), 'reliable');
    });
    // Um disparo por transação, e só para o que mudou de fato (texto vs. maps de layout).
    this.doc.on('afterTransaction', (tr: Y.Transaction) => {
      if (tr.origin === COLLAB_ORIGIN.LOCAL) return;
      // `changed` é indexado pelos tipos raiz; o cast evita a variância dos genéricos de evento.
      const changed = tr.changed as Map<unknown, unknown>;
      if (changed.has(this.dbmlText)) {
        this.callbacks.onDbmlChange?.(this.dbmlText.toString());
      }
      if (changed.has(this.layoutTables) || changed.has(this.layoutGroups)) {
        this.callbacks.onLayoutChange?.(this.exportLayout());
      }
    });

    this.unsubFrame = this.transport.onFrame((frame, fromPeerId) => {
      void this.handleInboundFrame(frame, fromPeerId);
    });
    this.unsubState = this.transport.onStateChange((state) => {
      this.callbacks.onTransportState?.(state);
    });
    this.unsubReconcile =
      this.transport.onReconcileNeeded?.(() => {
        void this.sendSyncStep1();
      }) ?? (() => {});
    this.pruneTimer = setInterval(() => this.pruneStalePeers(), COLLAB_LIMITS.PRUNE_INTERVAL_MS);
  }

  /** `true` após o primeiro `Welcome`: antes dele o papel é só o assumido (`initialRole`/viewer). */
  hasWelcome(): boolean {
    return this.peerId !== null;
  }

  canEdit(): boolean {
    return this.role === 'host' || this.role === 'editor';
  }

  /** `true` após o primeiro `SyncStep2` (ou na hora para o Host que semeia). */
  isHydrated(): boolean {
    return this.hydrated;
  }

  /** Código/razão do fechamento definitivo do transporte, se houver. */
  closeInfo(): CollabCloseInfo | null {
    return this.transport.closeInfo?.() ?? null;
  }

  /** Peers anunciados, com a awareness viva de cada um (se houver). */
  getPeers(): RemotePeerState[] {
    return Array.from(this.announced.values(), (peer) => {
      const live = this.presence.get(peer.info.peer_id);
      return {
        info: peer.info,
        awareness: live?.awareness,
        lastSeq: peer.lastSeq,
        lastSeenMs: live?.lastSeenMs ?? peer.joinedAtMs,
      };
    });
  }

  /** Entradas de presença vivas (diagnóstico/testes do prune). */
  presenceEntryCount(): number {
    return this.presence.size;
  }

  /**
   * Semeia o documento do Host (texto + layout) sob `ORIGIN_LOCAL`, antes de qualquer peer entrar
   * (espelha `CollabDoc::from_initial`). Só o Host semeia; quem entra hidrata por `SyncStep1/2`.
   */
  seedInitial(text: string, layout?: Partial<CollabLayoutSnapshot>): void {
    this.doc.transact(() => {
      if (text) this.dbmlText.insert(0, text);
      for (const [key, pos] of Object.entries(layout?.tables ?? {})) {
        if (!Number.isFinite(pos.x) || !Number.isFinite(pos.y)) continue;
        this.layoutTables.set(`${COLLAB_DOC_KEYS.PREFIX_POS}${key}`, [roundPos(pos.x), roundPos(pos.y)]);
      }
      for (const [key, color] of Object.entries(layout?.colors ?? {})) {
        this.layoutTables.set(`${COLLAB_DOC_KEYS.PREFIX_COLOR}${key}`, color);
      }
      const detailDefault = layout?.detail?.default;
      const effectiveDefault =
        typeof detailDefault === 'string'
          ? (COLLAB_DETAIL_ALIASES[detailDefault] ?? COLLAB_DETAIL_LEVEL.FULL)
          : COLLAB_DETAIL_LEVEL.FULL;
      if (effectiveDefault !== COLLAB_DETAIL_LEVEL.FULL) {
        this.layoutTables.set(COLLAB_DOC_KEYS.DETAIL_DEFAULT, effectiveDefault);
      }
      for (const [key, rawLevel] of Object.entries(layout?.detail?.tables ?? {})) {
        const level = typeof rawLevel === 'string' ? COLLAB_DETAIL_ALIASES[rawLevel] : undefined;
        if (level && level !== effectiveDefault) {
          this.layoutTables.set(`${COLLAB_DOC_KEYS.PREFIX_DETAIL}${key}`, level);
        }
      }
      for (const [key, group] of Object.entries(layout?.groups ?? {})) {
        if (group.color) this.layoutGroups.set(`${COLLAB_DOC_KEYS.PREFIX_COLOR}${key}`, group.color);
        if (group.collapsed) this.layoutGroups.set(`${COLLAB_DOC_KEYS.PREFIX_COLLAPSED}${key}`, true);
      }
    }, COLLAB_ORIGIN.LOCAL);
    // Só depois de semear: `onHydrated` lê `dbmlText` e não pode ver o documento vazio (#241).
    this.markHydrated();
  }

  /**
   * Replaces the `Y.Text('dbml')` content with a minimal prefix/suffix diff under `ORIGIN_LOCAL`.
   *
   * Devolve `false` (e não publica) sem permissão de edição ou antes de hidratar.
   */
  applyLocalDbmlText(nextText: string): boolean {
    if (!this.canEdit() || !this.hydrated) return false;
    const prev = this.dbmlText.toString();
    if (prev === nextText) return true;

    let start = 0;
    const minLen = Math.min(prev.length, nextText.length);
    while (start < minLen && prev.charCodeAt(start) === nextText.charCodeAt(start)) {
      start += 1;
    }
    let endPrev = prev.length;
    let endNext = nextText.length;
    while (
      endPrev > start &&
      endNext > start &&
      prev.charCodeAt(endPrev - 1) === nextText.charCodeAt(endNext - 1)
    ) {
      endPrev -= 1;
      endNext -= 1;
    }

    this.doc.transact(() => {
      if (endPrev > start) {
        this.dbmlText.delete(start, endPrev - start);
      }
      if (endNext > start) {
        this.dbmlText.insert(start, nextText.slice(start, endNext));
      }
    }, COLLAB_ORIGIN.LOCAL);
    return true;
  }

  /**
   * Layout só é publicado com permissão de edição e depois de hidratar: antes do primeiro
   * `SyncStep2` o doc local está vazio e uma escrita criaria estado concorrente com o da sala.
   */
  private canWriteLayout(): boolean {
    return this.canEdit() && this.hydrated;
  }

  /**
   * Atomically sets `pos:<tableKey>` = `[x, y]` in flat root `Y.Map('layout_tables')`.
   *
   * Devolve `false` (e não publica) sem permissão, antes de hidratar ou com coordenada inválida.
   */
  setTablePos(tableKey: string, x: number, y: number): boolean {
    if (!this.canWriteLayout() || !Number.isFinite(x) || !Number.isFinite(y)) return false;
    this.doc.transact(() => {
      this.layoutTables.set(`${COLLAB_DOC_KEYS.PREFIX_POS}${tableKey}`, [roundPos(x), roundPos(y)]);
    }, COLLAB_ORIGIN.LOCAL);
    return true;
  }

  /** Sets or deletes `color:<tableKey>` in flat root `Y.Map('layout_tables')`. Devolve `false` se não publicou. */
  setTableColor(tableKey: string, color: string | null): boolean {
    if (!this.canWriteLayout()) return false;
    const key = `${COLLAB_DOC_KEYS.PREFIX_COLOR}${tableKey}`;
    this.doc.transact(() => {
      if (color) {
        this.layoutTables.set(key, color);
      } else {
        this.layoutTables.delete(key);
      }
    }, COLLAB_ORIGIN.LOCAL);
    return true;
  }

  /** Sets or deletes `detail_default` in flat root `Y.Map('layout_tables')`. */
  setDetailDefault(level: CollabDetailLevel | null): boolean {
    if (!this.canWriteLayout()) return false;
    this.doc.transact(() => {
      if (level && level !== COLLAB_DETAIL_LEVEL.FULL) {
        this.layoutTables.set(COLLAB_DOC_KEYS.DETAIL_DEFAULT, level);
      } else {
        this.layoutTables.delete(COLLAB_DOC_KEYS.DETAIL_DEFAULT);
      }
    }, COLLAB_ORIGIN.LOCAL);
    return true;
  }

  /** Sets or deletes `detail:<tableKey>` in flat root `Y.Map('layout_tables')`. */
  setTableDetail(tableKey: string, level: CollabDetailLevel | null): boolean {
    if (!this.canWriteLayout()) return false;
    const key = `${COLLAB_DOC_KEYS.PREFIX_DETAIL}${tableKey}`;
    this.doc.transact(() => {
      if (level) {
        this.layoutTables.set(key, level);
      } else {
        this.layoutTables.delete(key);
      }
    }, COLLAB_ORIGIN.LOCAL);
    return true;
  }

  /** Sets or deletes `color:<groupKey>` in flat root `Y.Map('layout_groups')`. Devolve `false` se não publicou. */
  setGroupColor(groupKey: string, color: string | null): boolean {
    if (!this.canWriteLayout()) return false;
    const key = `${COLLAB_DOC_KEYS.PREFIX_COLOR}${groupKey}`;
    this.doc.transact(() => {
      if (color) {
        this.layoutGroups.set(key, color);
      } else {
        this.layoutGroups.delete(key);
      }
    }, COLLAB_ORIGIN.LOCAL);
    return true;
  }

  /**
   * Sets or removes `collapsed:<groupKey>` in flat root `Y.Map('layout_groups')`. Expandido é o padrão:
   * `collapsed = false` remove a chave (igual a `CollabDoc::set_group_collapsed` do Rust).
   * Devolve `false` se não publicou.
   */
  setGroupCollapsed(groupKey: string, collapsed: boolean): boolean {
    if (!this.canWriteLayout()) return false;
    const key = `${COLLAB_DOC_KEYS.PREFIX_COLLAPSED}${groupKey}`;
    this.doc.transact(() => {
      if (collapsed) this.layoutGroups.set(key, true);
      else this.layoutGroups.delete(key);
    }, COLLAB_ORIGIN.LOCAL);
    return true;
  }

  /** Sends throttled (20 Hz / 50ms) ephemeral presence updates over `FRAME_AWARENESS`. */
  updateLocalAwareness(
    draft: Omit<PeerAwareness, 'peer_id' | 'display_name' | 'color' | 'role' | 'seq'>,
  ): void {
    if (!this.peerId) return;
    this.pendingAwarenessDraft = draft;
    const now = Date.now();
    const elapsed = now - this.lastAwarenessSentAt;
    if (elapsed >= COLLAB_LIMITS.AWARENESS_THROTTLE_MS) {
      this.flushAwareness();
    } else if (this.pendingAwarenessTimer === null) {
      this.pendingAwarenessTimer = setTimeout(() => {
        this.pendingAwarenessTimer = null;
        this.flushAwareness();
      }, COLLAB_LIMITS.AWARENESS_THROTTLE_MS - elapsed);
    }
  }

  /** Exports flat root `Y.Map`s into a deterministic sorted-key layout snapshot. */
  exportLayout(): CollabLayoutSnapshot {
    const tables: Record<string, { x: number; y: number }> = {};
    const colors: Record<string, string> = {};
    const groups: Record<string, { color?: string; collapsed?: boolean }> = {};
    let detailDefault: CollabDetailLevel = COLLAB_DETAIL_LEVEL.FULL;
    const rawDetailTables: Record<string, CollabDetailLevel> = {};

    const tableKeys = Array.from(this.layoutTables.keys()).sort();
    for (const key of tableKeys) {
      const value = this.layoutTables.get(key);
      if (key.startsWith(COLLAB_DOC_KEYS.PREFIX_POS) && Array.isArray(value) && value.length === 2) {
        const [x, y] = value;
        if (typeof x === 'number' && typeof y === 'number' && Number.isFinite(x) && Number.isFinite(y)) {
          tables[key.slice(COLLAB_DOC_KEYS.PREFIX_POS.length)] = { x, y };
        }
      } else if (key.startsWith(COLLAB_DOC_KEYS.PREFIX_COLOR) && typeof value === 'string') {
        colors[key.slice(COLLAB_DOC_KEYS.PREFIX_COLOR.length)] = value;
      } else if (key === COLLAB_DOC_KEYS.DETAIL_DEFAULT && typeof value === 'string') {
        const parsed = COLLAB_DETAIL_ALIASES[value];
        if (parsed) detailDefault = parsed;
      } else if (key.startsWith(COLLAB_DOC_KEYS.PREFIX_DETAIL) && typeof value === 'string') {
        const parsed = COLLAB_DETAIL_ALIASES[value];
        if (parsed) rawDetailTables[key.slice(COLLAB_DOC_KEYS.PREFIX_DETAIL.length)] = parsed;
      }
    }

    const detailTables: Record<string, CollabDetailLevel> = {};
    for (const [tk, lvl] of Object.entries(rawDetailTables)) {
      if (lvl !== detailDefault) detailTables[tk] = lvl;
    }

    const groupKeys = Array.from(this.layoutGroups.keys()).sort();
    for (const key of groupKeys) {
      const value = this.layoutGroups.get(key);
      if (key.startsWith(COLLAB_DOC_KEYS.PREFIX_COLOR) && typeof value === 'string') {
        const gk = key.slice(COLLAB_DOC_KEYS.PREFIX_COLOR.length);
        groups[gk] = { ...groups[gk], color: value };
      } else if (key.startsWith(COLLAB_DOC_KEYS.PREFIX_COLLAPSED) && value === true) {
        // `false` (de peer antigo) é o padrão: não entra no layout nem cria entrada de grupo
        const gk = key.slice(COLLAB_DOC_KEYS.PREFIX_COLLAPSED.length);
        groups[gk] = { ...groups[gk], collapsed: true };
      }
    }

    const detail: CollabDetailConfig = {};
    if (detailDefault !== COLLAB_DETAIL_LEVEL.FULL) detail.default = detailDefault;
    if (Object.keys(detailTables).length > 0) detail.tables = detailTables;

    return Object.keys(detail).length > 0 ? { tables, colors, groups, detail } : { tables, colors, groups };
  }

  /** Initiates Yjs state-vector sync (`FRAME_SYNC_STEP1`). */
  async sendSyncStep1(): Promise<void> {
    await this.sendDataFrame(COLLAB_FRAME.SYNC_STEP1, encodeYjsSyncStep1(this.doc), 'reliable');
  }

  destroy(): void {
    clearInterval(this.pruneTimer);
    if (this.pendingAwarenessTimer !== null) {
      clearTimeout(this.pendingAwarenessTimer);
      this.pendingAwarenessTimer = null;
    }
    this.unsubFrame();
    this.unsubState();
    this.unsubReconcile();
    this.transport.close();
    this.doc.destroy();
  }

  private flushAwareness(): void {
    if (!this.peerId || !this.pendingAwarenessDraft) return;
    const draft = this.pendingAwarenessDraft;
    this.pendingAwarenessDraft = null;
    this.lastAwarenessSentAt = Date.now();
    this.awarenessSeq += 1;

    const packet: PeerAwareness = {
      peer_id: this.peerId,
      display_name: this.displayName,
      color: this.color,
      role: this.role,
      seq: this.awarenessSeq,
      ...draft,
    };
    const payload = utf8Encode(JSON.stringify(packet));
    void this.sendDataFrame(COLLAB_FRAME.AWARENESS, payload, 'unreliable');
  }

  private async sendDataFrame(
    rawTag: number,
    payload: Uint8Array,
    reliability: FrameReliability,
    targetPeerId?: string,
  ): Promise<void> {
    let wire: Uint8Array;
    if (this.cipher) {
      wire = await this.cipher.encryptFrame(rawTag, this.roomId, payload, this.nonces.nextNonce());
    } else {
      wire = new Uint8Array(1 + payload.length);
      wire[0] = rawTag;
      wire.set(payload, 1);
    }
    this.transport.send(wire, reliability, targetPeerId);
  }

  private async handleInboundFrame(frame: Uint8Array, fromPeerId?: string): Promise<void> {
    if (frame.length === 0) return;
    const header = frame[0];
    const isEncrypted = (header & COLLAB_FRAME.ENCRYPTED_FLAG) !== 0;
    const rawTag = header & ~COLLAB_FRAME.ENCRYPTED_FLAG;

    if (rawTag === COLLAB_FRAME.CONTROL) {
      if (isEncrypted || frame.length > COLLAB_LIMITS.MAX_CONTROL_FRAME_BYTES) return;
      try {
        const msg = JSON.parse(utf8Decode(frame.subarray(1))) as ControlMessage;
        this.handleControlMessage(msg);
      } catch {
        // ignore malformed control frame
      }
      return;
    }

    let payload: Uint8Array;
    try {
      if (this.cipher) {
        if (!isEncrypted) throw new UnencryptedFrameRejectedError(header);
        const decrypted = await this.cipher.decryptFrame(frame, this.roomId);
        payload = decrypted.plaintext;
      } else {
        if (isEncrypted) return;
        payload = frame.subarray(1);
      }
    } catch {
      return;
    }

    if (rawTag === COLLAB_FRAME.SYNC_STEP1) {
      this.handleSyncStep1Payload(payload, fromPeerId);
    } else if (rawTag === COLLAB_FRAME.SYNC_UPDATE) {
      this.handleSyncUpdatePayload(payload);
    } else if (rawTag === COLLAB_FRAME.AWARENESS) {
      this.handleAwarenessPayload(payload, fromPeerId);
    }
  }

  private handleControlMessage(msg: ControlMessage): void {
    switch (msg.type) {
      case 'welcome':
        this.peerId = msg.peer_id;
        this.role = msg.role;
        this.color = sanitizePeerColor(msg.color, 0);
        this.hostConnected = msg.host_connected;
        this.announced.clear();
        this.presence.clear();
        for (const p of msg.peers) this.announcePeer(p);
        if (msg.role === 'host') this.markHydrated();
        this.callbacks.onPeersChange?.(this.getPeers());
        void this.sendSyncStep1();
        // Reconexão: empurra o estado completo (edições feitas offline) além do SyncStep1.
        if (this.canEdit() && this.hydrated) {
          void this.sendDataFrame(
            COLLAB_FRAME.SYNC_UPDATE,
            encodeYjsUpdate(Y.encodeStateAsUpdate(this.doc)),
            'reliable',
          );
        }
        break;
      case 'peer_joined':
        this.announcePeer(msg.peer);
        this.callbacks.onPeersChange?.(this.getPeers());
        break;
      case 'peer_left': {
        const known = this.announced.delete(msg.peer_id);
        this.presence.delete(msg.peer_id);
        if (known) this.callbacks.onPeersChange?.(this.getPeers());
        break;
      }
      case 'host_disconnected':
        this.hostConnected = false;
        break;
      case 'host_reconnected':
        this.hostConnected = true;
        break;
      case 'room_closed':
        (this.transport as Partial<Pick<WsCollabTransport, 'stopReconnect'>>).stopReconnect?.();
        break;
      default:
        break;
    }
    this.callbacks.onControlEvent?.(msg);
  }

  /** Com `fromPeerId` (pedido roteado pelo relay), responde em unicast para a origem. */
  private handleSyncStep1Payload(payload: Uint8Array, fromPeerId?: string): void {
    try {
      const dec = decoding.createDecoder(payload);
      const msgType = decoding.readVarUint(dec);
      if (msgType !== YJS_SYNC_STEP1) return;
      const remoteSv = decoding.readVarUint8Array(dec);
      if (!this.canEdit()) return;
      const step2 = encodeYjsSyncStep2(this.doc, remoteSv);
      void this.sendDataFrame(COLLAB_FRAME.SYNC_UPDATE, step2, 'reliable', fromPeerId);
    } catch {
      // ignore malformed SyncStep1
    }
  }

  private handleSyncUpdatePayload(payload: Uint8Array): void {
    try {
      const dec = decoding.createDecoder(payload);
      const msgType = decoding.readVarUint(dec);
      if (msgType !== YJS_SYNC_STEP2 && msgType !== YJS_SYNC_UPDATE) return;
      const update = decoding.readVarUint8Array(dec);
      Y.applyUpdate(this.doc, update, COLLAB_ORIGIN.REMOTE);
      if (msgType === YJS_SYNC_STEP2) {
        this.markHydrated();
        this.callbacks.onSyncStep2?.();
      }
    } catch {
      // ignore malformed update
    }
  }

  private markHydrated(): void {
    if (this.hydrated) return;
    this.hydrated = true;
    this.callbacks.onHydrated?.();
  }

  private announcePeer(info: PeerInfo): void {
    const index = this.announced.size;
    this.announced.set(info.peer_id, {
      info: {
        ...info,
        display_name: clampDisplayName(info.display_name),
        color: sanitizePeerColor(info.color, index),
      },
      index,
      lastSeq: 0,
      joinedAtMs: Date.now(),
    });
  }

  /**
   * Awareness só é aceita envelopada (`fromPeerId` = origem real posta pelo servidor), com
   * `peer_id` igual à origem e origem anunciada por `Welcome`/`PeerJoined` (contrato C1).
   */
  private handleAwarenessPayload(payload: Uint8Array, fromPeerId?: string): void {
    if (fromPeerId === undefined) return;
    const peer = this.announced.get(fromPeerId);
    if (!peer) return;
    try {
      const parsed = JSON.parse(utf8Decode(payload)) as PeerAwareness;
      if (parsed.peer_id !== fromPeerId) return;
      if (typeof parsed.seq !== 'number' || !Number.isFinite(parsed.seq)) return;
      if (parsed.cursor && (!Number.isFinite(parsed.cursor.x) || !Number.isFinite(parsed.cursor.y))) {
        return;
      }
      if (
        parsed.viewport &&
        (!Number.isFinite(parsed.viewport.pan_x) ||
          !Number.isFinite(parsed.viewport.pan_y) ||
          !Number.isFinite(parsed.viewport.zoom) ||
          parsed.viewport.zoom <= 0)
      ) {
        return;
      }
      // Anti-replay: o último seq fica no peer anunciado, então sobrevive ao prune da presença.
      if (parsed.seq <= peer.lastSeq) return;
      peer.lastSeq = parsed.seq;
      this.presence.set(fromPeerId, {
        awareness: {
          ...parsed,
          display_name: clampDisplayName(String(parsed.display_name ?? '')),
          color: sanitizePeerColor(parsed.color, peer.index),
        },
        lastSeenMs: Date.now(),
      });
      this.callbacks.onPeersChange?.(this.getPeers());
    } catch {
      // ignore malformed awareness
    }
  }

  /** Remove a entrada de presença de quem ficou em silêncio além do limite. */
  private pruneStalePeers(): void {
    const cutoff = Date.now() - COLLAB_LIMITS.AWARENESS_STALE_PEER_MS;
    let changed = false;
    for (const [id, entry] of this.presence) {
      if (entry.lastSeenMs < cutoff) {
        this.presence.delete(id);
        changed = true;
      }
    }
    if (changed) {
      this.callbacks.onPeersChange?.(this.getPeers());
    }
  }
}

interface AnnouncedPeer {
  info: PeerInfo;
  /** Ordem de anúncio (índice da paleta quando a cor recebida é inválida). */
  index: number;
  lastSeq: number;
  joinedAtMs: number;
}

interface PresenceEntry {
  awareness: PeerAwareness;
  lastSeenMs: number;
}

/** Aceita só `#rrggbb`; qualquer outra coisa vira a cor da paleta pelo índice. */
export function sanitizePeerColor(color: unknown, index: number): string {
  if (typeof color === 'string' && COLLAB_PEER_COLOR_PATTERN.test(color)) return color;
  return COLLAB_PEER_COLORS[Math.abs(Math.trunc(index)) % COLLAB_PEER_COLORS.length];
}

function roundPos(v: number): number {
  return Math.round(v * COLLAB_LIMITS.POSITION_ROUNDING) / COLLAB_LIMITS.POSITION_ROUNDING;
}

function toWsScheme(url: string): string {
  const lower = url.toLowerCase();
  if (lower.startsWith(COLLAB_URL_SCHEME.HTTPS)) return COLLAB_URL_SCHEME.WSS + url.slice(COLLAB_URL_SCHEME.HTTPS.length);
  if (lower.startsWith(COLLAB_URL_SCHEME.HTTP)) return COLLAB_URL_SCHEME.WS + url.slice(COLLAB_URL_SCHEME.HTTP.length);
  return url;
}

function trimTrailingSlashes(url: string): string {
  return url.replace(/\/+$/, '');
}

/**
 * URL `ws(s)://.../ws/room/<id>` da sala (espelha `resolve_ws_url` do Desktop): com `relay`, usa o
 * relay (aceita `.../ws/room` no fim); senão, a origem do link (`baseUrl`) ou `fallbackOrigin`.
 */
export function resolveRoomWsUrl(roomId: string, relay?: string, baseUrl?: string, fallbackOrigin = ''): string {
  if (relay) {
    const base = trimTrailingSlashes(toWsScheme(relay));
    return base.endsWith(COLLAB_ROUTES.WS_ROOM_SUFFIX) ? `${base}/${roomId}` : `${base}${COLLAB_ROUTES.WS_ROOM_PREFIX}${roomId}`;
  }
  const origin = trimTrailingSlashes(toWsScheme(baseUrl || fallbackOrigin));
  return `${origin}${COLLAB_ROUTES.WS_ROOM_PREFIX}${roomId}`;
}

/** Origem HTTP(S) de uma URL de relay (`wss://r/ws/room` → `https://r`), para `POST /api/relay/rooms` e links. */
export function relayHttpOrigin(relay: string): string {
  let base = trimTrailingSlashes(relay.trim());
  const lower = base.toLowerCase();
  if (lower.startsWith(COLLAB_URL_SCHEME.WSS)) base = COLLAB_URL_SCHEME.HTTPS + base.slice(COLLAB_URL_SCHEME.WSS.length);
  else if (lower.startsWith(COLLAB_URL_SCHEME.WS)) base = COLLAB_URL_SCHEME.HTTP + base.slice(COLLAB_URL_SCHEME.WS.length);
  if (base.endsWith(COLLAB_ROUTES.WS_ROOM_SUFFIX)) base = base.slice(0, -COLLAB_ROUTES.WS_ROOM_SUFFIX.length);
  return trimTrailingSlashes(base);
}
