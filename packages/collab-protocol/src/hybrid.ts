/**
 * Transporte híbrido (`HybridCollabTransport`): envolve `WsCollabTransport` + `WebRtcCollabTransport`
 * mantendo a interface `CollabTransport` intacta, com upgrade progressivo, verificação ECDSA P-256
 * da `answer` do Host, fallback convergente (§3.1) e controle explícito de P2P/relay.
 */

import {
  COLLAB_CAPABILITY,
  COLLAB_CLOSE_CODE,
  COLLAB_CLOSE_REASON,
  COLLAB_FRAME,
  COLLAB_LIMITS,
  COLLAB_RTC,
} from './constants.js';
import { CollabCipher, HybridNonceGenerator, utf8Decode } from './crypto.js';
import {
  type AbortReason,
  type SignalMessage,
  decodeSignalFrame,
  encodeSignalFrame,
  generateUpgradeId,
  verifyHostAnswerSignature,
} from './signal.js';
import {
  type CollabCloseInfo,
  type CollabSocketFactory,
  type CollabTransport,
  type ControlMessage,
  type FrameReliability,
  type PeerInfo,
  type TransportState,
  WsCollabTransport,
  encodeControlFrame,
} from './client.js';
import {
  type RtcIceCandidateLike,
  type RtcPeerConnectionFactory,
  WebRtcCollabTransport,
} from './webrtc.js';

export type HybridTransportStatus =
  | typeof COLLAB_RTC.STATUS_WS
  | typeof COLLAB_RTC.STATUS_CONNECTING
  | typeof COLLAB_RTC.STATUS_RTC;

export interface HybridCollabTransportOptions {
  wsUrl: string;
  roomId: string;
  token: string;
  displayName: string;
  /** Chave E2EE `#k=` (obrigatória para P2P, D4). */
  cipher?: CollabCipher | null;
  /** Chave pública ECDSA P-256 comprimida do Host `#h=` em base64url (obrigatória para P2P, D4/D12). */
  hostPublicKey?: string | null;
  /** Preferência do usuário (`collab.p2p.allowAsGuest`, padrão `true`). */
  allowP2p?: boolean;
  /** Lista de servidores STUN (`[]` desliga STUN; padrão: `COLLAB_RTC.DEFAULT_STUN_SERVERS`). */
  stunServers?: readonly string[];
  socketFactory?: CollabSocketFactory;
  peerConnectionFactory?: RtcPeerConnectionFactory;
  upgradeTimeoutMs?: number;
  retryBackoffMs?: number;
  maxUpgradeAttempts?: number;
  iceDisconnectedGraceMs?: number;
  onStatusChange?: (status: HybridTransportStatus) => void;
  onReconcile?: () => void;
}

interface PendingIceCandidate {
  candidate: string;
  sdpMid: string | null;
  sdpMlineIndex: number | null;
}

function peerSupportsP2p(peer: PeerInfo): boolean {
  return Array.isArray(peer.capabilities) && peer.capabilities.includes(COLLAB_CAPABILITY.P2P_V1);
}

/**
 * Implementa `CollabTransport` com entrada pelo WebSocket do relay e upgrade progressivo para
 * WebRTC DataChannels quando `#k=`, `#h=`, preferência local e capacidade `p2p-v1` do Host estão
 * presentes. Qualquer falha no RTC faz fallback convergente imediato para o WebSocket.
 */
export class HybridCollabTransport implements CollabTransport {
  private readonly roomId: string;
  private readonly cipher: CollabCipher | null;
  private readonly hostPublicKey: string | null;
  private readonly stunServers: readonly string[];
  private readonly peerConnectionFactory?: RtcPeerConnectionFactory;
  private readonly upgradeTimeoutMs: number;
  private readonly retryBackoffMs: number;
  private readonly maxUpgradeAttempts: number;
  private readonly iceDisconnectedGraceMs: number;

  private readonly ws: WsCollabTransport;
  private readonly signalNonces = new HybridNonceGenerator();
  private readonly frameListeners = new Set<(frame: Uint8Array, fromPeerId?: string) => void>();
  private readonly stateListeners = new Set<(state: TransportState) => void>();
  private readonly statusListeners = new Set<(status: HybridTransportStatus) => void>();
  private readonly reconcileListeners = new Set<() => void>();

  private readonly unsubWsFrame: () => void;
  private readonly unsubWsState: () => void;

  private rtc: WebRtcCollabTransport | null = null;
  private unsubRtcFrame: (() => void) | null = null;
  private activeDataPath: 'ws' | 'rtc' = 'ws';
  private status: HybridTransportStatus = COLLAB_RTC.STATUS_WS;
  private allowP2p: boolean;
  private sessionP2pDisabled = false;
  private closed = false;

  private guestPeerId: string | null = null;
  private hostPeerId: string | null = null;
  private hostSupportsP2p = false;

  private activeUpgradeId: string | null = null;
  private remoteAnswerApplied = false;
  private pendingRemoteIce: PendingIceCandidate[] = [];
  private upgradeAttempts = 0;

  private upgradeTimeoutTimer: ReturnType<typeof setTimeout> | null = null;
  private retryTimer: ReturnType<typeof setTimeout> | null = null;
  private iceDisconnectedTimer: ReturnType<typeof setTimeout> | null = null;

  constructor(options: HybridCollabTransportOptions) {
    this.roomId = options.roomId;
    this.cipher = options.cipher ?? null;
    this.hostPublicKey = options.hostPublicKey?.trim() ? options.hostPublicKey.trim() : null;
    this.allowP2p = options.allowP2p ?? true;
    this.stunServers = options.stunServers ?? COLLAB_RTC.DEFAULT_STUN_SERVERS;
    this.peerConnectionFactory = options.peerConnectionFactory;
    this.upgradeTimeoutMs = options.upgradeTimeoutMs ?? COLLAB_LIMITS.RTC_UPGRADE_TIMEOUT_MS;
    this.retryBackoffMs = options.retryBackoffMs ?? COLLAB_LIMITS.RTC_RETRY_BACKOFF_MS;
    this.maxUpgradeAttempts = options.maxUpgradeAttempts ?? COLLAB_LIMITS.RTC_MAX_UPGRADE_ATTEMPTS;
    this.iceDisconnectedGraceMs =
      options.iceDisconnectedGraceMs ?? COLLAB_LIMITS.RTC_ICE_DISCONNECTED_GRACE_MS;

    if (options.onStatusChange) {
      this.statusListeners.add(options.onStatusChange);
    }
    if (options.onReconcile) {
      this.reconcileListeners.add(options.onReconcile);
    }

    const advertiseP2p = this.hasP2pPrerequisites() && this.allowP2p;
    const capabilities = advertiseP2p ? [COLLAB_CAPABILITY.P2P_V1] : undefined;

    this.ws = new WsCollabTransport(
      options.wsUrl,
      options.token,
      options.displayName,
      options.socketFactory,
      capabilities,
    );

    this.unsubWsFrame = this.ws.onFrame((frame, fromPeerId) => {
      this.handleWsFrame(frame, fromPeerId);
    });
    this.unsubWsState = this.ws.onStateChange((state) => {
      for (const cb of this.stateListeners) cb(state);
    });
  }

  /** Status atual do caminho de dados (`'ws' | 'connecting' | 'rtc'`). */
  getStatus(): HybridTransportStatus {
    return this.status;
  }

  /** Assina mudanças de status (`'ws' | 'connecting' | 'rtc'`). */
  onStatusChange(cb: (status: HybridTransportStatus) => void): () => void {
    this.statusListeners.add(cb);
    return () => this.statusListeners.delete(cb);
  }

  /** Indica se a preferência local de P2P está habilitada. */
  isP2pEnabled(): boolean {
    return this.allowP2p;
  }

  /**
   * Alterna a preferência local de P2P:
   * - `false`: equivalente a `forceRelay()` (fecha RTC e volta ao WS).
   * - `true`: habilita P2P, zera o contador de tentativas e inicia upgrade se o Host anunciar `p2p-v1`.
   */
  setP2pEnabled(enabled: boolean): void {
    if (this.closed) return;
    if (!enabled) {
      this.forceRelay();
      return;
    }
    this.allowP2p = true;
    this.sessionP2pDisabled = false;
    this.upgradeAttempts = 0;
    if (this.activeDataPath === 'ws' && this.activeUpgradeId === null) {
      this.maybeStartUpgrade();
    }
  }

  /**
   * "Colaboração: forçar via relay" — fecha imediatamente qualquer link RTC ativo ou pendente,
   * envia `TransportSwitched { via: "ws" }` + dispara reconciliação `SyncStep1` e desabilita novas
   * tentativas automáticas até `setP2pEnabled(true)`.
   */
  forceRelay(): void {
    if (this.closed) return;
    this.allowP2p = false;
    this.clearRetryTimer();
    const upgradeId = this.activeUpgradeId;
    if (upgradeId && this.activeDataPath !== 'rtc' && this.hostPeerId) {
      void this.sendSignal(this.hostPeerId, {
        kind: 'abort',
        upgrade_id: upgradeId,
        reason: COLLAB_RTC.ABORT_DISABLED,
      });
    }
    this.fallbackToWs(false);
  }

  /** Encaminha `stopReconnect` ao WS interno (chamado em `ControlMessage::RoomClosed`). */
  stopReconnect(): void {
    this.ws.stopReconnect();
  }

  send(frame: Uint8Array, reliability: FrameReliability, targetPeerId?: string): void {
    if (this.closed || frame.length === 0) return;

    const rawTag = frame[0] & ~COLLAB_FRAME.ENCRYPTED_FLAG;
    if (rawTag === COLLAB_FRAME.CONTROL || rawTag === COLLAB_FRAME.SIGNAL) {
      this.ws.send(frame, reliability, targetPeerId);
      return;
    }

    if (this.activeDataPath === 'rtc' && this.rtc && this.rtc.isOpen()) {
      this.rtc.send(frame, reliability, targetPeerId);
      return;
    }

    this.ws.send(frame, reliability, targetPeerId);
  }

  onFrame(cb: (frame: Uint8Array, fromPeerId?: string) => void): () => void {
    this.frameListeners.add(cb);
    return () => this.frameListeners.delete(cb);
  }

  onStateChange(cb: (state: TransportState) => void): () => void {
    this.stateListeners.add(cb);
    return () => this.stateListeners.delete(cb);
  }

  onReconcileNeeded(cb: () => void): () => void {
    this.reconcileListeners.add(cb);
    return () => this.reconcileListeners.delete(cb);
  }

  closeInfo(): CollabCloseInfo | null {
    return this.ws.closeInfo();
  }

  close(
    code: number = COLLAB_CLOSE_CODE.NORMAL,
    reason: string = COLLAB_CLOSE_REASON.CLIENT_LEFT,
  ): void {
    if (this.closed) return;
    this.closed = true;
    this.clearAllTimers();
    this.teardownRtc(COLLAB_RTC.REASON_RTC_DETACHED);
    this.unsubWsFrame();
    this.unsubWsState();
    this.ws.close(code, reason);
    this.setStatus(COLLAB_RTC.STATUS_WS);
  }

  private hasP2pPrerequisites(): boolean {
    return this.cipher !== null && this.hostPublicKey !== null;
  }

  private canStartUpgrade(): boolean {
    return (
      !this.closed &&
      this.allowP2p &&
      !this.sessionP2pDisabled &&
      this.hasP2pPrerequisites() &&
      this.guestPeerId !== null &&
      this.hostPeerId !== null &&
      this.hostSupportsP2p &&
      this.upgradeAttempts < this.maxUpgradeAttempts
    );
  }

  private handleWsFrame(frame: Uint8Array, fromPeerId?: string): void {
    if (this.closed || frame.length === 0) return;

    const header = frame[0];
    const isEncrypted = (header & COLLAB_FRAME.ENCRYPTED_FLAG) !== 0;
    const rawTag = header & ~COLLAB_FRAME.ENCRYPTED_FLAG;

    // Sinalização WebRTC: sempre cifrada (0x85); 0x05 em claro é descartado (§6.1).
    if (rawTag === COLLAB_FRAME.SIGNAL) {
      if (!isEncrypted) return;
      void this.handleEncryptedSignal(frame, fromPeerId);
      return;
    }

    if (rawTag === COLLAB_FRAME.CONTROL && !isEncrypted) {
      this.inspectControlFrame(frame);
    }

    for (const cb of this.frameListeners) cb(frame, fromPeerId);
  }

  private inspectControlFrame(frame: Uint8Array): void {
    let msg: ControlMessage;
    try {
      msg = JSON.parse(utf8Decode(frame.subarray(1))) as ControlMessage;
    } catch {
      return;
    }

    switch (msg.type) {
      case 'welcome': {
        this.guestPeerId = msg.peer_id;
        const host = msg.peers.find((p) => p.role === 'host');
        this.hostPeerId = host?.peer_id ?? null;
        this.hostSupportsP2p = host ? peerSupportsP2p(host) : false;
        if (this.activeDataPath === 'rtc') {
          // Reconexão WS enquanto RTC estava ativo: reconcilia via WS primeiro.
          this.fallbackToWs(false);
        }
        this.upgradeAttempts = 0;
        this.maybeStartUpgrade();
        break;
      }
      case 'peer_joined': {
        if (msg.peer.role === 'host') {
          this.hostPeerId = msg.peer.peer_id;
          this.hostSupportsP2p = peerSupportsP2p(msg.peer);
          if (this.activeDataPath === 'ws' && this.activeUpgradeId === null) {
            this.maybeStartUpgrade();
          }
        }
        break;
      }
      case 'host_disconnected': {
        this.hostPeerId = null;
        this.hostSupportsP2p = false;
        this.clearRetryTimer();
        this.fallbackToWs(false);
        break;
      }
      case 'room_closed': {
        this.clearAllTimers();
        this.teardownRtc(COLLAB_RTC.REASON_RTC_DETACHED);
        this.ws.stopReconnect();
        break;
      }
      default:
        break;
    }
  }

  private maybeStartUpgrade(): void {
    if (!this.canStartUpgrade()) return;
    if (this.activeUpgradeId !== null || this.activeDataPath === 'rtc') return;
    this.startUpgrade(false);
  }

  private startUpgrade(iceRestart: boolean): void {
    if (!this.canStartUpgrade()) return;
    const hostPeerId = this.hostPeerId;
    if (!hostPeerId) return;

    this.clearAllTimers();
    this.teardownRtc(COLLAB_RTC.REASON_RTC_DETACHED);

    this.upgradeAttempts += 1;
    const upgradeId = generateUpgradeId();
    this.activeUpgradeId = upgradeId;
    this.remoteAnswerApplied = false;
    this.pendingRemoteIce = [];
    this.setStatus(COLLAB_RTC.STATUS_CONNECTING);

    this.upgradeTimeoutTimer = setTimeout(() => {
      this.upgradeTimeoutTimer = null;
      if (this.activeUpgradeId !== upgradeId || this.activeDataPath === 'rtc') return;
      if (this.hostPeerId) {
        void this.sendSignal(this.hostPeerId, {
          kind: 'abort',
          upgrade_id: upgradeId,
          reason: COLLAB_RTC.ABORT_ERROR,
        });
      }
      this.teardownRtc(COLLAB_RTC.REASON_RTC_DETACHED);
      this.setStatus(COLLAB_RTC.STATUS_WS);
      this.scheduleRetry();
    }, this.upgradeTimeoutMs);

    let rtc: WebRtcCollabTransport;
    try {
      rtc = new WebRtcCollabTransport({
        peerConnectionFactory: this.peerConnectionFactory,
        stunServers: this.stunServers,
        remoteRole: 'host',
        createChannels: true,
        onIceCandidate: (candidate) => this.handleLocalIceCandidate(upgradeId, candidate),
        onIceConnectionStateChange: (state) => this.handleIceConnectionState(upgradeId, state),
        onOpen: () => this.handleRtcOpen(upgradeId),
        onClose: (reason) => this.handleRtcClose(upgradeId, reason),
      });
    } catch {
      this.clearUpgradeTimeout();
      this.activeUpgradeId = null;
      this.setStatus(COLLAB_RTC.STATUS_WS);
      this.scheduleRetry();
      return;
    }

    this.rtc = rtc;
    this.unsubRtcFrame = rtc.onFrame((frame, fromPeerId) => {
      if (this.closed || this.activeUpgradeId !== upgradeId) return;
      for (const cb of this.frameListeners) cb(frame, fromPeerId);
    });

    void rtc
      .createOffer(iceRestart ? { iceRestart: true } : undefined)
      .then((sdp) => {
        if (this.closed || this.activeUpgradeId !== upgradeId) return;
        return this.sendSignal(hostPeerId, {
          kind: 'offer',
          upgrade_id: upgradeId,
          sdp,
        });
      })
      .catch(() => {
        if (this.closed || this.activeUpgradeId !== upgradeId) return;
        this.teardownRtc(COLLAB_RTC.REASON_RTC_DETACHED);
        this.setStatus(COLLAB_RTC.STATUS_WS);
        this.scheduleRetry();
      });
  }

  private handleLocalIceCandidate(
    upgradeId: string,
    candidate: RtcIceCandidateLike | null,
  ): void {
    if (this.closed || this.activeUpgradeId !== upgradeId || !this.hostPeerId) return;
    if (candidate === null) {
      void this.sendSignal(this.hostPeerId, {
        kind: 'ice_end',
        upgrade_id: upgradeId,
      });
      return;
    }
    void this.sendSignal(this.hostPeerId, {
      kind: 'ice',
      upgrade_id: upgradeId,
      candidate: candidate.candidate,
      sdp_mid: candidate.sdpMid ?? null,
      sdp_mline_index: candidate.sdpMLineIndex ?? null,
    });
  }

  private async handleEncryptedSignal(frame: Uint8Array, fromPeerId?: string): Promise<void> {
    if (!this.cipher || !fromPeerId || fromPeerId !== this.hostPeerId) return;
    let msg: SignalMessage;
    try {
      msg = await decodeSignalFrame(frame, this.roomId, this.cipher);
    } catch {
      return;
    }

    if (this.closed || !this.activeUpgradeId || msg.upgrade_id !== this.activeUpgradeId) {
      return;
    }

    switch (msg.kind) {
      case 'answer':
        await this.handleRemoteAnswer(msg.upgrade_id, msg.sdp, msg.sig);
        break;
      case 'ice':
        await this.handleRemoteIce(msg.upgrade_id, msg.candidate, msg.sdp_mid, msg.sdp_mline_index);
        break;
      case 'ice_end':
        break;
      case 'abort':
        this.handleRemoteAbort(msg.upgrade_id, msg.reason);
        break;
      case 'offer':
        // Convidado é sempre offerer (D2/§5); ignora offer remoto.
        break;
    }
  }

  private async handleRemoteAnswer(upgradeId: string, sdp: string, sig: string): Promise<void> {
    if (!this.hostPublicKey || !this.guestPeerId || !this.hostPeerId) return;

    const valid = await verifyHostAnswerSignature(
      this.hostPublicKey,
      this.roomId,
      upgradeId,
      this.guestPeerId,
      sdp,
      sig,
    );

    if (this.closed || this.activeUpgradeId !== upgradeId) return;

    if (!valid) {
      // Falha de autenticidade do Host: aborta imediatamente com `bad_signature` e fica no WS.
      void this.sendSignal(this.hostPeerId, {
        kind: 'abort',
        upgrade_id: upgradeId,
        reason: COLLAB_RTC.ABORT_BAD_SIGNATURE,
      });
      this.sessionP2pDisabled = true;
      this.clearAllTimers();
      this.teardownRtc(COLLAB_RTC.ABORT_BAD_SIGNATURE);
      this.setStatus(COLLAB_RTC.STATUS_WS);
      return;
    }

    const rtc = this.rtc;
    if (!rtc) return;

    try {
      await rtc.applyRemoteAnswer(sdp);
      if (this.closed || this.activeUpgradeId !== upgradeId) return;
      this.remoteAnswerApplied = true;
      const queued = this.pendingRemoteIce.splice(0);
      for (const ice of queued) {
        await rtc.addRemoteIceCandidate(ice.candidate, ice.sdpMid, ice.sdpMlineIndex);
      }
    } catch {
      if (this.closed || this.activeUpgradeId !== upgradeId) return;
      this.teardownRtc(COLLAB_RTC.REASON_RTC_DETACHED);
      this.setStatus(COLLAB_RTC.STATUS_WS);
      this.scheduleRetry();
    }
  }

  private async handleRemoteIce(
    upgradeId: string,
    candidate: string,
    sdpMid: string | null,
    sdpMlineIndex: number | null,
  ): Promise<void> {
    if (this.activeUpgradeId !== upgradeId || !this.rtc) return;
    if (!this.remoteAnswerApplied) {
      this.pendingRemoteIce.push({ candidate, sdpMid, sdpMlineIndex });
      return;
    }
    try {
      await this.rtc.addRemoteIceCandidate(candidate, sdpMid, sdpMlineIndex);
    } catch {
      // ignore invalid remote ICE candidate
    }
  }

  private handleRemoteAbort(upgradeId: string, reason: AbortReason): void {
    if (this.activeUpgradeId !== upgradeId) return;
    this.clearUpgradeTimeout();
    this.teardownRtc(reason);
    this.setStatus(COLLAB_RTC.STATUS_WS);
    if (reason === COLLAB_RTC.ABORT_DISABLED || reason === COLLAB_RTC.ABORT_BAD_SIGNATURE) {
      this.sessionP2pDisabled = true;
      return;
    }
    this.scheduleRetry();
  }

  private handleRtcOpen(upgradeId: string): void {
    if (this.closed || this.activeUpgradeId !== upgradeId) return;
    this.clearUpgradeTimeout();
    this.clearIceDisconnectedTimer();
    this.activeDataPath = 'rtc';
    this.setStatus(COLLAB_RTC.STATUS_RTC);

    // Avisa o relay para pausar broadcasts de dados neste peer e reconcilia via DataChannel.
    this.ws.send(
      encodeControlFrame({ type: 'transport_switched', via: COLLAB_RTC.VIA_RTC }),
      'reliable',
    );
    this.emitReconcileNeeded();
  }

  private handleIceConnectionState(upgradeId: string, state: string): void {
    if (this.closed || this.activeUpgradeId !== upgradeId) return;

    if (
      state === COLLAB_RTC.ICE_STATE_CONNECTED ||
      state === COLLAB_RTC.ICE_STATE_COMPLETED
    ) {
      this.clearIceDisconnectedTimer();
      return;
    }

    if (state === COLLAB_RTC.ICE_STATE_DISCONNECTED && this.activeDataPath === 'rtc') {
      if (this.iceDisconnectedTimer === null) {
        this.iceDisconnectedTimer = setTimeout(() => {
          this.iceDisconnectedTimer = null;
          if (this.closed || this.activeUpgradeId !== upgradeId) return;
          // Grace expirou: volta para o WS (§3.1) e tenta ICE restart se houver tentativas.
          this.fallbackToWs(false);
          if (this.canStartUpgrade()) {
            this.startUpgrade(true);
          }
        }, this.iceDisconnectedGraceMs);
      }
      return;
    }

    if (state === COLLAB_RTC.ICE_STATE_FAILED || state === COLLAB_RTC.ICE_STATE_CLOSED) {
      this.fallbackToWs(true);
    }
  }

  private handleRtcClose(upgradeId: string, _reason: string): void {
    if (this.closed || this.activeUpgradeId !== upgradeId) return;
    this.fallbackToWs(true);
  }

  /**
   * Fallback convergente para WebSocket (§3.1):
   * 1. Encerra o link RTC e volta `activeDataPath` para `'ws'`.
   * 2. Se estávamos em `'rtc'`, envia `TransportSwitched { via: "ws" }` e dispara reconciliação
   *    (`SyncStep1` pelo WS).
   * 3. Opcionalmente agenda nova tentativa de upgrade com backoff.
   */
  private fallbackToWs(allowRetry: boolean): void {
    const wasOnRtc = this.activeDataPath === 'rtc';
    this.clearUpgradeTimeout();
    this.clearIceDisconnectedTimer();
    this.teardownRtc(COLLAB_RTC.REASON_RTC_DETACHED);
    this.activeDataPath = 'ws';
    this.setStatus(COLLAB_RTC.STATUS_WS);

    if (wasOnRtc && !this.closed) {
      this.ws.send(
        encodeControlFrame({ type: 'transport_switched', via: COLLAB_RTC.VIA_WS }),
        'reliable',
      );
      this.emitReconcileNeeded();
    }

    if (allowRetry && !this.closed) {
      this.scheduleRetry();
    }
  }

  private scheduleRetry(): void {
    if (!this.canStartUpgrade() || this.retryTimer !== null) return;
    this.retryTimer = setTimeout(() => {
      this.retryTimer = null;
      this.maybeStartUpgrade();
    }, this.retryBackoffMs);
  }

  private async sendSignal(targetPeerId: string, msg: SignalMessage): Promise<void> {
    if (this.closed || !this.cipher) return;
    try {
      const wire = await encodeSignalFrame(msg, this.roomId, this.cipher, this.signalNonces);
      this.ws.send(wire, 'reliable', targetPeerId);
    } catch {
      // ignore signal encoding failure
    }
  }

  private teardownRtc(reason: string): void {
    this.activeUpgradeId = null;
    this.remoteAnswerApplied = false;
    this.pendingRemoteIce = [];
    if (this.unsubRtcFrame) {
      this.unsubRtcFrame();
      this.unsubRtcFrame = null;
    }
    if (this.rtc) {
      const current = this.rtc;
      this.rtc = null;
      current.close(0, reason);
    }
  }

  private setStatus(next: HybridTransportStatus): void {
    if (this.status === next) return;
    this.status = next;
    for (const cb of this.statusListeners) cb(next);
  }

  private emitReconcileNeeded(): void {
    for (const cb of this.reconcileListeners) cb();
  }

  private clearUpgradeTimeout(): void {
    if (this.upgradeTimeoutTimer !== null) {
      clearTimeout(this.upgradeTimeoutTimer);
      this.upgradeTimeoutTimer = null;
    }
  }

  private clearRetryTimer(): void {
    if (this.retryTimer !== null) {
      clearTimeout(this.retryTimer);
      this.retryTimer = null;
    }
  }

  private clearIceDisconnectedTimer(): void {
    if (this.iceDisconnectedTimer !== null) {
      clearTimeout(this.iceDisconnectedTimer);
      this.iceDisconnectedTimer = null;
    }
  }

  private clearAllTimers(): void {
    this.clearUpgradeTimeout();
    this.clearRetryTimer();
    this.clearIceDisconnectedTimer();
  }
}
