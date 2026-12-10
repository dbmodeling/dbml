/**
 * Sala P2P no Workbench Web (`collab-p2p-webrtc`, tarefas 7.1 e 7.4): peças sem DOM.
 *
 * - Rótulos de estado do transporte e normalização da lista STUN.
 * - QR (`qrcode-generator`, JS puro sem dependências) do convite e do código de resposta.
 * - Cliente HTTP da Sala direta hospedada pelo servidor local (`dbml run`).
 * - Convidado da Sala direta no navegador (`DirectGuestTransport`): valida o convite assinado
 *   **antes** de criar a resposta, devolve o código de resposta e fala o protocolo da sala
 *   inteiro pelo DataChannel `sync` (sem WebSocket nem fallback).
 */

import qrcode from 'qrcode-generator';
import {
  COLLAB_CAPABILITY,
  COLLAB_COMPACT_SDP,
  COLLAB_LIMITS,
  COLLAB_PROTOCOL_VERSION,
  COLLAB_RTC,
  CollabCipher,
  HybridNonceGenerator,
  WebRtcCollabTransport,
  clampDisplayName,
  compactFromSdp,
  compactToSdp,
  encodeControlFrame,
  openVerifiedDirectOffer,
  sealDirectAnswerCode,
  trimCandidatesToBudget,
  type CollabCloseInfo,
  type CollabTransport,
  type FrameReliability,
  type ParsedInviteLink,
  type RtcPeerConnectionFactory,
  type RtcPeerConnectionLike,
  type RtcSessionDescriptionLike,
  type TransportState,
  defaultRtcPeerConnectionFactory,
} from '../../../collab-protocol/src/index';
import {
  COLLAB_DIRECT_ERROR,
  COLLAB_DIRECT_ROUTES,
  COLLAB_DIRECT_UI,
  COLLAB_HTTP,
  COLLAB_LABEL,
  COLLAB_MSG,
  COLLAB_P2P_SETTINGS,
} from '../constants';

/** Estado do transporte da sala (igual ao do `HybridCollabTransport`). */
export type CollabTransportStatus =
  | typeof COLLAB_RTC.STATUS_WS
  | typeof COLLAB_RTC.STATUS_CONNECTING
  | typeof COLLAB_RTC.STATUS_RTC;

/** Chave i18n do estado: `Direto (P2P)` · `Conectando direto…` · `Via relay`. */
export function transportStatusLabel(status: CollabTransportStatus): string {
  switch (status) {
    case COLLAB_RTC.STATUS_RTC:
      return COLLAB_LABEL.STATUS_DIRECT;
    case COLLAB_RTC.STATUS_CONNECTING:
      return COLLAB_LABEL.STATUS_CONNECTING;
    default:
      return COLLAB_LABEL.STATUS_RELAY;
  }
}

/** Um servidor STUN válido começa por `stun:`/`stuns:` e tem host depois do prefixo. */
function isStunUri(value: string): boolean {
  const prefix = COLLAB_P2P_SETTINGS.STUN_URI_PREFIXES.find((p) => value.startsWith(p));
  return prefix !== undefined && value.length > prefix.length;
}

/** Texto do campo (um por linha, ou separado por vírgula) → lista STUN sem repetidos nem inválidos. */
export function parseStunList(text: string): string[] {
  const out: string[] = [];
  for (const raw of text.split(COLLAB_P2P_SETTINGS.STUN_SEPARATOR_RE)) {
    const uri = raw.trim();
    if (!isStunUri(uri) || out.includes(uri)) continue;
    out.push(uri);
    if (out.length >= COLLAB_P2P_SETTINGS.STUN_SERVERS_MAX) break;
  }
  return out;
}

/** Lista STUN → texto do campo. */
export function formatStunList(servers: readonly string[]): string {
  return servers.join('\n');
}

/**
 * Normaliza o valor salvo na preferência: lista (inclusive vazia, que desliga o STUN) com URIs válidas;
 * qualquer outro tipo volta ao padrão.
 */
export function normalizeStunServers(value: unknown): string[] {
  if (!Array.isArray(value)) return [...COLLAB_P2P_SETTINGS.STUN_SERVERS_DEFAULT];
  return parseStunList(value.filter((v): v is string => typeof v === 'string').join('\n'));
}

/** SVG do QR de `text`, ou `null` quando o texto passa da capacidade (a UI mostra só o texto). */
export function renderQrSvg(text: string): string | null {
  if (!text || text.length > COLLAB_DIRECT_UI.QR_MAX_CHARS) return null;
  try {
    const qr = qrcode(COLLAB_DIRECT_UI.QR_AUTO_TYPE, COLLAB_DIRECT_UI.QR_ECC);
    qr.addData(text);
    qr.make();
    return qr.createSvgTag({
      cellSize: COLLAB_DIRECT_UI.QR_CELL_SIZE,
      margin: COLLAB_DIRECT_UI.QR_MARGIN,
      scalable: true,
    });
  } catch {
    return null;
  }
}

// ---- Sala direta: erros ----

/** Causa de uma falha da Sala direta; a UI mostra `message`. */
export const DIRECT_FAILURE = {
  USED: 'used',
  EXPIRED: 'expired',
  INVALID: 'invalid',
  LOST: 'lost',
  /** O link não abriu até o prazo do convite. */
  EXHAUSTED: 'exhausted',
  UNAVAILABLE: 'unavailable',
} as const;

export type DirectFailure = (typeof DIRECT_FAILURE)[keyof typeof DIRECT_FAILURE];

const DIRECT_FAILURE_MESSAGE: Record<DirectFailure, string> = {
  [DIRECT_FAILURE.USED]: COLLAB_MSG.DIRECT_INVITE_USED,
  [DIRECT_FAILURE.EXPIRED]: COLLAB_MSG.DIRECT_INVITE_EXPIRED,
  [DIRECT_FAILURE.INVALID]: COLLAB_MSG.DIRECT_INVITE_INVALID,
  [DIRECT_FAILURE.LOST]: COLLAB_MSG.DIRECT_CONNECTION_LOST,
  [DIRECT_FAILURE.EXHAUSTED]: COLLAB_MSG.DIRECT_RECONNECT_EXHAUSTED,
  [DIRECT_FAILURE.UNAVAILABLE]: COLLAB_MSG.DIRECT_UNAVAILABLE,
};

/** Chave i18n da mensagem de `failure`. */
export function directFailureMessage(failure: DirectFailure): string {
  return DIRECT_FAILURE_MESSAGE[failure];
}

export class DirectRoomError extends Error {
  readonly failure: DirectFailure;
  constructor(failure: DirectFailure, detail?: string) {
    super(detail ?? DIRECT_FAILURE_MESSAGE[failure]);
    this.name = 'DirectRoomError';
    this.failure = failure;
  }
}

// ---- Sala direta: Host (HTTP no servidor local) ----

export interface DirectRoomInfo {
  room_id: string;
  host_token: string;
  key: string;
  host_key: string;
  editor_url: string;
  viewer_url: string;
}

export interface DirectInviteInfo {
  link: string;
  upgrade_id: string;
  role: string;
  expires_in_ms: number;
}

export type FetchLike = (input: string, init?: RequestInit) => Promise<Response>;

function failureFromCode(code: unknown, status: number): DirectFailure {
  switch (code) {
    case COLLAB_DIRECT_ERROR.USED:
      return DIRECT_FAILURE.USED;
    case COLLAB_DIRECT_ERROR.EXPIRED:
      return DIRECT_FAILURE.EXPIRED;
    case COLLAB_DIRECT_ERROR.INVALID:
    case COLLAB_DIRECT_ERROR.LIMIT:
      return DIRECT_FAILURE.INVALID;
    default:
      return status === 404 ? DIRECT_FAILURE.UNAVAILABLE : DIRECT_FAILURE.INVALID;
  }
}

/** Cliente HTTP da Sala direta (Host Web = `dbml run`); só dispara em modo `P2P_DIRECT`. */
export class DirectHostApi {
  constructor(
    private readonly headers: () => Record<string, string>,
    private readonly fetcher: FetchLike = (input, init) => fetch(input, init),
  ) {}

  private async post<T>(route: string, body: unknown): Promise<T> {
    let res: Response;
    try {
      res = await this.fetcher(route, {
        method: COLLAB_HTTP.METHOD_POST,
        headers: { [COLLAB_HTTP.CONTENT_TYPE]: COLLAB_HTTP.JSON, ...this.headers() },
        body: JSON.stringify(body),
      });
    } catch {
      throw new DirectRoomError(DIRECT_FAILURE.UNAVAILABLE);
    }
    if (!res.ok) {
      let code: unknown;
      try {
        code = ((await res.json()) as { code?: unknown }).code;
      } catch {
        code = undefined;
      }
      throw new DirectRoomError(failureFromCode(code, res.status));
    }
    return (await res.json()) as T;
  }

  start(body: { base_url: string; stun_servers: readonly string[]; host_display_name?: string }): Promise<DirectRoomInfo> {
    return this.post<DirectRoomInfo>(COLLAB_DIRECT_ROUTES.START, body);
  }

  createInvite(role: string): Promise<DirectInviteInfo> {
    return this.post<DirectInviteInfo>(COLLAB_DIRECT_ROUTES.INVITE, { role });
  }

  async acceptAnswer(code: string): Promise<void> {
    await this.post<unknown>(COLLAB_DIRECT_ROUTES.ACCEPT, { code: code.trim() });
  }
}

// ---- Sala direta: convidado no navegador ----

/** `RTCPeerConnection` real expõe `localDescription` (o tipo mínimo do protocolo não declara). */
type WithLocalDescription = RtcPeerConnectionLike & { localDescription?: RtcSessionDescriptionLike | null };

export interface DirectGuestOptions {
  invite: ParsedInviteLink & { key: string };
  displayName: string;
  stunServers: readonly string[];
  peerConnectionFactory?: RtcPeerConnectionFactory;
  /** Espera máxima pela coleta de candidatos da resposta. */
  gatherTimeoutMs?: number;
  /** Janela de `disconnected` antes de desistir do link. */
  iceDisconnectedGraceMs?: number;
  /** Prazo para o link abrir pela primeira vez (padrão: validade do convite). */
  connectDeadlineMs?: number;
}

export interface DirectGuestSession {
  transport: DirectGuestTransport;
  /** `dbml-answer:…` para copiar/QR e entregar ao Host. */
  answerCode: string;
  upgradeId: string;
}

/**
 * Transporte do convidado da Sala direta: todo o protocolo (`ClientHello`/`Welcome` incluídos) passa
 * pelo DataChannel `sync`; sem WebSocket, a queda do link encerra a sessão (peça novo convite).
 *
 * Antes da primeira conexão, `failed`/`disconnected` do ICE são ignorados: o navegador desiste das
 * checagens em ~30 s quando o Host ainda não colou a resposta, mas continua respondendo às checagens
 * que chegam depois (as do Host, inclusive as das retentativas dele, feitas com as mesmas
 * credenciais). Só o prazo próprio (validade do convite) encerra, com
 * `REASON_DIRECT_RECONNECT_EXHAUSTED`. Depois de aberto não há como recriar o link sem sinalização
 * (o navegador não deixa fixar `ufrag`/`pwd` locais nem retomar o DTLS), então a queda encerra.
 */
export class DirectGuestTransport implements CollabTransport {
  private readonly frameListeners = new Set<(frame: Uint8Array, fromPeerId?: string) => void>();
  private readonly stateListeners = new Set<(state: TransportState) => void>();
  private readonly statusListeners = new Set<(status: CollabTransportStatus) => void>();
  private status: CollabTransportStatus = COLLAB_RTC.STATUS_CONNECTING;
  private info: CollabCloseInfo | null = null;
  private closed = false;
  private disconnectTimer: ReturnType<typeof setTimeout> | null = null;
  private connectTimer: ReturnType<typeof setTimeout> | null = null;
  private everConnected = false;
  private rtc: WebRtcCollabTransport | null = null;

  constructor(
    private readonly hello: Uint8Array,
    private readonly graceMs: number,
    connectDeadlineMs: number = COLLAB_LIMITS.DIRECT_INVITE_TTL_MS,
  ) {
    this.connectTimer = setTimeout(() => {
      this.connectTimer = null;
      if (!this.everConnected) this.close(0, COLLAB_RTC.REASON_DIRECT_RECONNECT_EXHAUSTED);
    }, connectDeadlineMs);
  }

  /** Liga o transporte WebRTC já criado (chamado por `startDirectGuest`). */
  attach(rtc: WebRtcCollabTransport): void {
    this.rtc = rtc;
    rtc.onFrame((frame, from) => {
      for (const cb of this.frameListeners) cb(frame, from);
    });
    rtc.onStateChange((state) => {
      if (this.closed) return;
      if (state === 'connected') {
        this.everConnected = true;
        this.clearConnectTimer();
        // `ClientHello` é o primeiro frame do canal `sync` (a Sala direta não tem WebSocket).
        rtc.send(this.hello, 'reliable');
        this.setStatus(COLLAB_RTC.STATUS_RTC);
        this.emitState('connected');
      } else if (state === 'closed') {
        this.finish(rtc.closeInfo()?.reason ?? COLLAB_RTC.REASON_RTC_CLOSED);
      }
    });
  }

  /**
   * Eventos ICE do `RTCPeerConnection`: depois de aberto, `disconnected` tem janela de graça e
   * `failed` encerra; antes, só `closed` encerra (o prazo do convite governa o resto).
   */
  handleIceState(state: string): void {
    if (this.closed) return;
    if (state === COLLAB_RTC.ICE_STATE_CLOSED) {
      this.close(0, COLLAB_RTC.REASON_RTC_CLOSED);
    } else if (!this.everConnected) {
      return;
    } else if (state === COLLAB_RTC.ICE_STATE_FAILED) {
      this.close(0, COLLAB_RTC.REASON_RTC_CLOSED);
    } else if (state === COLLAB_RTC.ICE_STATE_DISCONNECTED) {
      this.disconnectTimer ??= setTimeout(() => this.close(0, COLLAB_RTC.REASON_RTC_CLOSED), this.graceMs);
    } else if (this.disconnectTimer !== null) {
      clearTimeout(this.disconnectTimer);
      this.disconnectTimer = null;
    }
  }

  getStatus(): CollabTransportStatus {
    return this.status;
  }

  onStatusChange(cb: (status: CollabTransportStatus) => void): () => void {
    this.statusListeners.add(cb);
    return () => this.statusListeners.delete(cb);
  }

  send(frame: Uint8Array, reliability: FrameReliability, targetPeerId?: string): void {
    if (!this.closed) this.rtc?.send(frame, reliability, targetPeerId);
  }

  onFrame(cb: (frame: Uint8Array, fromPeerId?: string) => void): () => void {
    this.frameListeners.add(cb);
    return () => this.frameListeners.delete(cb);
  }

  onStateChange(cb: (state: TransportState) => void): () => void {
    this.stateListeners.add(cb);
    return () => this.stateListeners.delete(cb);
  }

  closeInfo(): CollabCloseInfo | null {
    return this.info;
  }

  close(code = 0, reason: string = COLLAB_RTC.REASON_RTC_DETACHED): void {
    this.finish(reason, code);
  }

  private finish(reason: string, code = 0): void {
    if (this.closed) return;
    this.closed = true;
    if (this.disconnectTimer !== null) clearTimeout(this.disconnectTimer);
    this.disconnectTimer = null;
    this.clearConnectTimer();
    this.info = { code, reason };
    this.rtc?.close(code, reason);
    this.setStatus(COLLAB_RTC.STATUS_WS);
    this.emitState('closed');
  }

  private clearConnectTimer(): void {
    if (this.connectTimer !== null) clearTimeout(this.connectTimer);
    this.connectTimer = null;
  }

  private setStatus(next: CollabTransportStatus): void {
    if (this.status === next) return;
    this.status = next;
    for (const cb of this.statusListeners) cb(next);
  }

  private emitState(state: TransportState): void {
    for (const cb of this.stateListeners) cb(state);
  }
}

/**
 * Consome um convite direto: abre o offer (`#o=`) e confere a assinatura (`#os=`) com a chave `#h=`
 * **antes** de criar qualquer `RTCPeerConnection`; depois gera a resposta (sem trickle: os candidatos
 * vão dentro do código) e devolve o transporte que aguarda o Host aceitar o código.
 *
 * @throws {DirectRoomError} `invalid` para convite adulterado, sem `#h=`/`#o=`/`#os=` ou sem candidatos úteis.
 */
export async function startDirectGuest(options: DirectGuestOptions): Promise<DirectGuestSession> {
  const { invite } = options;
  if (!invite.offer || !invite.offerSig || !invite.hostKey) throw new DirectRoomError(DIRECT_FAILURE.INVALID);
  const cipher = CollabCipher.fromBase64Url(invite.key);

  let opened: Awaited<ReturnType<typeof openVerifiedDirectOffer>>;
  try {
    opened = await openVerifiedDirectOffer(invite.offer, invite.offerSig, invite.roomId, cipher, invite.hostKey);
  } catch {
    throw new DirectRoomError(DIRECT_FAILURE.INVALID);
  }

  const factory = options.peerConnectionFactory ?? defaultRtcPeerConnectionFactory();
  const iceServers = options.stunServers.length > 0 ? [{ urls: [...options.stunServers] }] : [];
  const pc = factory({ iceServers }) as WithLocalDescription;
  const gatherTimeoutMs = options.gatherTimeoutMs ?? COLLAB_DIRECT_UI.GATHER_TIMEOUT_MS;
  const graceMs = options.iceDisconnectedGraceMs ?? COLLAB_LIMITS.RTC_ICE_DISCONNECTED_GRACE_MS;
  const hello = encodeControlFrame({
    type: 'client_hello',
    protocol_version: COLLAB_PROTOCOL_VERSION,
    token: invite.token,
    display_name: clampDisplayName(options.displayName),
    capabilities: [COLLAB_CAPABILITY.P2P_V1],
  });
  const transport = new DirectGuestTransport(
    hello,
    graceMs,
    options.connectDeadlineMs ?? COLLAB_LIMITS.DIRECT_INVITE_TTL_MS,
  );

  let gathered!: () => void;
  const gatheredPromise = new Promise<void>((resolve) => {
    gathered = resolve;
  });
  const rtc = new WebRtcCollabTransport({
    peerConnection: pc,
    createChannels: false,
    onIceCandidate: (candidate) => {
      if (candidate === null) gathered();
    },
    onIceConnectionStateChange: (state) => transport.handleIceState(state),
  });
  transport.attach(rtc);

  try {
    await pc.setRemoteDescription({ type: 'offer', sdp: compactToSdp(opened.compact, 'offer') });
    const answer = await pc.createAnswer();
    await pc.setLocalDescription(answer);
    await Promise.race([gatheredPromise, new Promise<void>((resolve) => setTimeout(resolve, gatherTimeoutMs))]);
    const localSdp = pc.localDescription?.sdp ?? answer.sdp;
    if (!localSdp) throw new DirectRoomError(DIRECT_FAILURE.INVALID);
    const compact = trimCandidatesToBudget(
      compactFromSdp(localSdp),
      COLLAB_COMPACT_SDP.UPGRADE_ID_BYTES_LEN,
    );
    const answerCode = await sealDirectAnswerCode(
      opened.upgradeId,
      compact,
      invite.roomId,
      cipher,
      new HybridNonceGenerator(),
    );
    return { transport, answerCode, upgradeId: opened.upgradeId };
  } catch (err) {
    transport.close();
    throw err instanceof DirectRoomError ? err : new DirectRoomError(DIRECT_FAILURE.INVALID);
  }
}
