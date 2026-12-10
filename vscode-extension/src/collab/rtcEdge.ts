/**
 * Cliente do sidecar `dbml rtc-edge` (ADR 0014, design §10.1), neutro de plataforma: tipos do
 * canal de controle (stdin/stdout em JSON de uma linha), a ponte `EdgeCollabTransport` e os pedidos
 * de convite/resposta da sala direta. Quem de fato cria o processo é `rtcEdge.node.ts`; no
 * extension host web (vscode.dev) não há processos e nada daqui é usado.
 *
 * O edge fala o **protocolo de sala inalterado** num WebSocket em loopback, então a extensão usa o
 * `WsCollabTransport` de sempre apontado para ele. O edge não tem documento: a cada troca de caminho
 * (WS <-> DataChannel) ele emite `reconcile`, e a ponte repassa isso como `onReconcileNeeded` para o
 * `CollabClient` reenviar `SyncStep1` (fallback convergente, §3.1).
 */
import {
  COLLAB_RTC,
  WsCollabTransport,
  type CollabCloseInfo,
  type CollabSocketFactory,
  type CollabTransport,
  type FrameReliability,
  type PeerRole,
  type TransportState,
} from '../../../packages/collab-protocol/src/index.js';
import { COLLAB_RTC_EDGE, COLLAB_TEXT } from '../constants.js';

export type RtcEdgeMode = (typeof COLLAB_RTC_EDGE.MODE)[keyof typeof COLLAB_RTC_EDGE.MODE];

/** Estado do caminho de dados (`Via relay` / `Conectando direto…` / `Direto (P2P)`). */
export type EdgeTransportStatus = typeof COLLAB_RTC.STATUS_WS | typeof COLLAB_RTC.STATUS_CONNECTING | typeof COLLAB_RTC.STATUS_RTC;

/** Primeira (e única) linha de configuração enviada ao stdin do edge; nomes iguais aos do Rust. */
export interface RtcEdgeConfig {
  mode: RtcEdgeMode;
  /** Token efêmero que o WebSocket local exige (gerado pela extensão). */
  edge_token: string;
  room_id?: string;
  room_key?: string;
  invite?: string;
  ws_url?: string;
  host_key?: string;
  host_private_key?: string;
  tokens?: { host: string; editor: string; viewer: string };
  /** `[]` desliga o STUN; ausente usa os padrões do edge. */
  stun_servers?: readonly string[];
  allow_p2p?: boolean;
  base_url?: string;
}

/** Comandos de controle (linhas seguintes do stdin). */
export type RtcEdgeCommand =
  | { cmd: typeof COLLAB_RTC_EDGE.CMD.CREATE_DIRECT_INVITE; role?: PeerRole }
  | { cmd: typeof COLLAB_RTC_EDGE.CMD.ACCEPT_ANSWER; code: string }
  | { cmd: typeof COLLAB_RTC_EDGE.CMD.FORCE_RELAY }
  | { cmd: typeof COLLAB_RTC_EDGE.CMD.SET_P2P_ENABLED; enabled: boolean };

/** Eventos do stdout (um objeto JSON por linha; `event` é o discriminante). */
export type RtcEdgeEvent =
  | { event: typeof COLLAB_RTC_EDGE.EVENT.LISTENING; port: number; mode: RtcEdgeMode; host_key?: string }
  | { event: typeof COLLAB_RTC_EDGE.EVENT.TRANSPORT; via: EdgeTransportStatus }
  | { event: typeof COLLAB_RTC_EDGE.EVENT.RECONCILE }
  | { event: typeof COLLAB_RTC_EDGE.EVENT.DIRECT_INVITE; link: string; upgrade_id: string; role: PeerRole; expires_in_ms: number }
  | { event: typeof COLLAB_RTC_EDGE.EVENT.DIRECT_ANSWER; code: string; upgrade_id: string }
  | { event: typeof COLLAB_RTC_EDGE.EVENT.DIRECT_ACCEPTED; link_id: string }
  | { event: typeof COLLAB_RTC_EDGE.EVENT.DIRECT_CLOSED; reason: string }
  | { event: typeof COLLAB_RTC_EDGE.EVENT.DIRECT_RECONNECTING; attempt: number; max: number }
  | { event: typeof COLLAB_RTC_EDGE.EVENT.ERROR; code: string; message: string };

const KNOWN_EVENTS: ReadonlySet<string> = new Set(Object.values(COLLAB_RTC_EDGE.EVENT));

/** Lê uma linha do stdout; `undefined` para linha vazia, não-JSON ou evento desconhecido. */
export function parseEdgeEvent(line: string): RtcEdgeEvent | undefined {
  const trimmed = line.trim();
  if (!trimmed || trimmed.length > COLLAB_RTC_EDGE.MAX_LINE_CHARS) return undefined;
  let value: unknown;
  try {
    value = JSON.parse(trimmed);
  } catch {
    return undefined;
  }
  if (typeof value !== 'object' || value === null) return undefined;
  const kind = (value as { event?: unknown }).event;
  return typeof kind === 'string' && KNOWN_EVENTS.has(kind) ? (value as RtcEdgeEvent) : undefined;
}

/** Processo `rtc-edge` em execução (implementado por `rtcEdge.node.ts`; falso nos testes). */
export interface RtcEdge {
  /** Porta efêmera do WebSocket local (loopback). */
  readonly port: number;
  readonly mode: RtcEdgeMode;
  /** Chave pública `#h=` do Host (modos Host); vai nos convites. */
  readonly hostKey: string | undefined;
  /** Token efêmero que o WebSocket local exige. */
  readonly token: string;
  /** Último estado do caminho de dados anunciado pelo edge. */
  readonly status: EdgeTransportStatus;
  /** URL do WebSocket local para o `WsCollabTransport`, com o token na query. */
  wsUrl(roomId: string): string;
  send(command: RtcEdgeCommand): void;
  /** Último evento recebido do tipo `kind` (eventos que podem chegar antes de alguém ouvir). */
  latest<K extends RtcEdgeEvent['event']>(kind: K): Extract<RtcEdgeEvent, { event: K }> | undefined;
  onEvent(listener: (event: RtcEdgeEvent) => void): () => void;
  /** Avisa se o processo terminar (também chamado na hora se já terminou). */
  onExit(listener: () => void): void;
  /** Fecha o stdin (o edge encerra em até `RTC_SHUTDOWN_GRACE_MS`) e mata o processo se ele não sair. */
  stop(): void;
}

/** URL do WebSocket local do edge: `ws://127.0.0.1:<porta>/ws/room/<sala>?edge_token=<token>`. */
export function edgeWsUrl(port: number, roomId: string, token: string): string {
  const path = `${COLLAB_RTC_EDGE.WS_ROOM_PATH_PREFIX}${encodeURIComponent(roomId)}`;
  return `${COLLAB_RTC_EDGE.WS_SCHEME}${COLLAB_RTC_EDGE.LOOPBACK}:${port}${path}?${COLLAB_RTC_EDGE.TOKEN_QUERY_PARAM}=${encodeURIComponent(token)}`;
}

/** Erro de um comando ao edge (`code` é o código estável do evento `error`). */
export class RtcEdgeError extends Error {
  constructor(
    message: string,
    readonly code: string | undefined
  ) {
    super(message);
    this.name = 'RtcEdgeError';
  }
}

type EventOf<K extends RtcEdgeEvent['event']> = Extract<RtcEdgeEvent, { event: K }>;

/**
 * Espera o evento `kind`; rejeita com o `error` do edge, se o processo sair ou no prazo. Com `replay`,
 * um evento desse tipo que já chegou antes da chamada vale como resposta (ex.: `direct_answer`, que o
 * edge emite logo depois do `listening`). Com `rejectOnCodes`, só os `error` desses códigos rejeitam: os
 * demais (ex.: `invite_expired`, convidado recusado) não respondem a este pedido e são ignorados.
 */
export function awaitEdgeEvent<K extends RtcEdgeEvent['event']>(
  edge: RtcEdge,
  kind: K,
  timeoutMs: number,
  timeoutMessage: string,
  replay = false,
  rejectOnCodes?: readonly string[]
): Promise<EventOf<K>> {
  const already = replay ? edge.latest(kind) : undefined;
  if (already) return Promise.resolve(already);
  return new Promise((resolve, reject) => {
    let settled = false;
    const finish = (action: () => void): void => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      unsubscribe();
      action();
    };
    const timer = setTimeout(() => finish(() => reject(new RtcEdgeError(timeoutMessage, undefined))), timeoutMs);
    const unsubscribe = edge.onEvent((event) => {
      if (event.event === kind) finish(() => resolve(event as EventOf<K>));
      else if (event.event === COLLAB_RTC_EDGE.EVENT.ERROR && (!rejectOnCodes || rejectOnCodes.includes(event.code))) finish(() => reject(new RtcEdgeError(event.message, event.code)));
    });
    edge.onExit(() => finish(() => reject(new RtcEdgeError(COLLAB_TEXT.EDGE_EXITED, undefined))));
  });
}

export interface DirectInvite {
  link: string;
  upgradeId: string;
  role: PeerRole;
  expiresInMs: number;
}

/** Cauda da fila de comandos de cada edge: o canal de controle não tem id de correlação. */
const commandQueues = new WeakMap<RtcEdge, Promise<unknown>>();

/**
 * Serializa os comandos de um edge: o evento de resposta não carrega id, então só um pedido por vez
 * pode estar em andamento (dois `create_direct_invite` concorrentes receberiam o mesmo convite).
 */
function runExclusive<T>(edge: RtcEdge, task: () => Promise<T>): Promise<T> {
  const tail = commandQueues.get(edge) ?? Promise.resolve();
  const result = tail.then(task, task);
  commandQueues.set(edge, result.catch(() => undefined));
  return result;
}

/** Host da sala direta: pede um convite de uso único para `role`. */
export function requestDirectInvite(edge: RtcEdge, role: PeerRole): Promise<DirectInvite> {
  return runExclusive(edge, async () => {
    const reply = awaitEdgeEvent(
      edge,
      COLLAB_RTC_EDGE.EVENT.DIRECT_INVITE,
      COLLAB_RTC_EDGE.COMMAND_TIMEOUT_MS,
      COLLAB_TEXT.EDGE_COMMAND_TIMEOUT,
      false,
      COLLAB_RTC_EDGE.COMMAND_REPLY_ERRORS
    );
    edge.send({ cmd: COLLAB_RTC_EDGE.CMD.CREATE_DIRECT_INVITE, role });
    const event = await reply;
    return { link: event.link, upgradeId: event.upgrade_id, role: event.role, expiresInMs: event.expires_in_ms };
  });
}

/** Host da sala direta: entrega o código de resposta colado pelo usuário; devolve o id do link. */
export function submitDirectAnswer(edge: RtcEdge, code: string): Promise<string> {
  return runExclusive(edge, async () => {
    const reply = awaitEdgeEvent(
      edge,
      COLLAB_RTC_EDGE.EVENT.DIRECT_ACCEPTED,
      COLLAB_RTC_EDGE.COMMAND_TIMEOUT_MS,
      COLLAB_TEXT.EDGE_COMMAND_TIMEOUT,
      false,
      COLLAB_RTC_EDGE.COMMAND_REPLY_ERRORS
    );
    edge.send({ cmd: COLLAB_RTC_EDGE.CMD.ACCEPT_ANSWER, code });
    return (await reply).link_id;
  });
}

/**
 * `CollabTransport` da extensão sobre o WebSocket local do edge: o `WsCollabTransport` de sempre,
 * mais `onReconcileNeeded` (alimentado pelos eventos `reconcile` do edge) e o status do caminho.
 * Fechar o transporte não derruba o processo: quem o criou (a sessão) o encerra com `edge.stop()`.
 */
export class EdgeCollabTransport implements CollabTransport {
  private readonly ws: WsCollabTransport;
  private readonly reconcileListeners = new Set<() => void>();
  private readonly statusListeners = new Set<(status: EdgeTransportStatus) => void>();
  private readonly unsubscribeEdge: () => void;

  constructor(
    private readonly edge: RtcEdge,
    roomId: string,
    token: string,
    displayName: string,
    socketFactory?: CollabSocketFactory
  ) {
    this.ws = new WsCollabTransport(edge.wsUrl(roomId), token, displayName, socketFactory);
    this.unsubscribeEdge = edge.onEvent((event) => {
      if (event.event === COLLAB_RTC_EDGE.EVENT.RECONCILE) {
        for (const cb of [...this.reconcileListeners]) cb();
      } else if (event.event === COLLAB_RTC_EDGE.EVENT.TRANSPORT) {
        for (const cb of [...this.statusListeners]) cb(event.via);
      }
    });
  }

  /** Caminho atual dos dados (`ws` / `connecting` / `rtc`). */
  getStatus(): EdgeTransportStatus {
    return this.edge.status;
  }

  onStatusChange(cb: (status: EdgeTransportStatus) => void): () => void {
    this.statusListeners.add(cb);
    return () => this.statusListeners.delete(cb);
  }

  onReconcileNeeded(cb: () => void): () => void {
    this.reconcileListeners.add(cb);
    return () => this.reconcileListeners.delete(cb);
  }

  send(frame: Uint8Array, reliability: FrameReliability, targetPeerId?: string): void {
    this.ws.send(frame, reliability, targetPeerId);
  }

  onFrame(cb: (frame: Uint8Array, fromPeerId?: string) => void): () => void {
    return this.ws.onFrame(cb);
  }

  onStateChange(cb: (state: TransportState) => void): () => void {
    return this.ws.onStateChange(cb);
  }

  closeInfo(): CollabCloseInfo | null {
    return this.ws.closeInfo();
  }

  close(code?: number, reason?: string): void {
    this.unsubscribeEdge();
    this.reconcileListeners.clear();
    this.statusListeners.clear();
    this.ws.close(code, reason);
  }
}
