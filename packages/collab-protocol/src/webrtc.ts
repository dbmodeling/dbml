/**
 * Transporte WebRTC (`WebRtcCollabTransport`) com dois DataChannels (`sync` e `presence`),
 * backpressure real via `bufferedAmount`/`bufferedamountlow` e fragmentação estrita de 16 KiB.
 *
 * Neutro: usa interfaces mínimas compatíveis com `RTCPeerConnection` do navegador e com mocks
 * determinísticos em Vitest/Node.
 */

import {
  COLLAB_FRAME,
  COLLAB_LIMITS,
  COLLAB_RTC,
} from './constants.js';
import { decodeRoutedFrame } from './crypto.js';
import { ChunkProtocolError, Reassembler, chunkFrame } from './chunk.js';
import type {
  CollabCloseInfo,
  CollabTransport,
  FrameReliability,
  PeerRole,
  TransportState,
} from './client.js';

export interface RtcSessionDescriptionLike {
  type: 'offer' | 'answer' | 'pranswer' | 'rollback';
  sdp?: string;
}

export interface RtcIceCandidateInitLike {
  candidate?: string;
  sdpMid?: string | null;
  sdpMLineIndex?: number | null;
}

export interface RtcIceCandidateLike {
  readonly candidate: string;
  readonly sdpMid: string | null;
  readonly sdpMLineIndex: number | null;
}

export interface RtcDataChannelInitLike {
  ordered?: boolean;
  maxRetransmits?: number;
}

export interface RtcDataChannelLike {
  readonly label: string;
  readonly readyState: string;
  binaryType: string;
  readonly bufferedAmount: number;
  bufferedAmountLowThreshold: number;
  onopen: ((ev: unknown) => void) | null;
  onclose: ((ev: unknown) => void) | null;
  onerror: ((ev: unknown) => void) | null;
  onmessage: ((ev: { data: unknown }) => void) | null;
  onbufferedamountlow: ((ev: unknown) => void) | null;
  send(data: Uint8Array | ArrayBuffer): void;
  close(): void;
}

export interface RtcConfigurationLike {
  iceServers?: Array<{ urls: string | string[] }>;
}

export interface RtcPeerConnectionLike {
  readonly iceConnectionState: string;
  onicecandidate: ((ev: { candidate: RtcIceCandidateLike | null }) => void) | null;
  oniceconnectionstatechange: ((ev: unknown) => void) | null;
  ondatachannel?: ((ev: { channel: RtcDataChannelLike }) => void) | null;
  createDataChannel(label: string, init?: RtcDataChannelInitLike): RtcDataChannelLike;
  createOffer(options?: { iceRestart?: boolean }): Promise<RtcSessionDescriptionLike>;
  createAnswer(): Promise<RtcSessionDescriptionLike>;
  setLocalDescription(desc: RtcSessionDescriptionLike): Promise<void>;
  setRemoteDescription(desc: RtcSessionDescriptionLike): Promise<void>;
  addIceCandidate(candidate: RtcIceCandidateInitLike | null): Promise<void>;
  close(): void;
}

export type RtcPeerConnectionFactory = (config: RtcConfigurationLike) => RtcPeerConnectionLike;

type RtcPeerConnectionCtor = new (config?: RtcConfigurationLike) => unknown;

/** Fábrica padrão sobre `globalThis.RTCPeerConnection` (navegador). */
export function defaultRtcPeerConnectionFactory(): RtcPeerConnectionFactory {
  const ctor = (globalThis as { RTCPeerConnection?: RtcPeerConnectionCtor }).RTCPeerConnection;
  if (!ctor) {
    throw new Error('RTCPeerConnection indisponível neste runtime');
  }
  return (config) => new ctor(config) as RtcPeerConnectionLike;
}

export interface WebRtcCollabTransportOptions {
  /** Instância `RTCPeerConnection` já criada (ou use `createPeerConnection` + `stunServers`). */
  peerConnection?: RtcPeerConnectionLike;
  /** Fábrica de `RTCPeerConnection` quando `peerConnection` não é fornecido. */
  peerConnectionFactory?: RtcPeerConnectionFactory;
  /** Lista de servidores STUN (`[]` desliga STUN; padrão: `COLLAB_RTC.DEFAULT_STUN_SERVERS`). */
  stunServers?: readonly string[];
  /** Papel do peer remoto usado na política do `Reassembler` no `FIRST` (padrão: `'host'`). */
  remoteRole?: PeerRole;
  /** Se `true` (padrão para convidado offerer), cria os canais `sync` e `presence` localmente. */
  createChannels?: boolean;
  /** Callback de candidato ICE local (trickle; `null` indica fim da coleta). */
  onIceCandidate?: (candidate: RtcIceCandidateLike | null) => void;
  /** Callback de mudança de `iceConnectionState`. */
  onIceConnectionStateChange?: (state: string) => void;
  /** Callback quando ambos os DataChannels (`sync` e `presence`) abrem. */
  onOpen?: () => void;
  /** Callback quando o link RTC fecha por qualquer motivo (incluindo `chunk_protocol` ou `rtc_queue_full`). */
  onClose?: (reason: string) => void;
  /** Callback específico de violação de `FRAME_CHUNK`. */
  onChunkProtocolError?: (err: ChunkProtocolError) => void;
}

function toUint8Array(data: unknown): Uint8Array | null {
  if (data instanceof Uint8Array) return data;
  if (data instanceof ArrayBuffer) return new Uint8Array(data);
  if (ArrayBuffer.isView(data)) {
    return new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
  }
  return null;
}

/**
 * Transporte WebRTC (`CollabTransport`) com canais `sync` (confiável/ordenado + chunking 16 KiB
 * + backpressure `bufferedAmount`) e `presence` (`ordered: false, maxRetransmits: 0`).
 */
export class WebRtcCollabTransport implements CollabTransport {
  private readonly pc: RtcPeerConnectionLike;
  private readonly remoteRole: PeerRole;
  private readonly reassembler = new Reassembler();
  private readonly frameListeners = new Set<(frame: Uint8Array, fromPeerId?: string) => void>();
  private readonly stateListeners = new Set<(state: TransportState) => void>();
  private readonly onIceCandidateCb?: (candidate: RtcIceCandidateLike | null) => void;
  private readonly onIceConnectionStateChangeCb?: (state: string) => void;
  private readonly onOpenCb?: () => void;
  private readonly onCloseCb?: (reason: string) => void;
  private readonly onChunkProtocolErrorCb?: (err: ChunkProtocolError) => void;

  private syncChannel: RtcDataChannelLike | null = null;
  private presenceChannel: RtcDataChannelLike | null = null;
  private readonly outboundSyncQueue: Uint8Array[] = [];
  private state: TransportState = 'connecting';
  private closed = false;
  private openedNotified = false;
  private lastCloseInfo: CollabCloseInfo | null = null;

  constructor(options: WebRtcCollabTransportOptions = {}) {
    this.remoteRole = options.remoteRole ?? 'host';
    this.onIceCandidateCb = options.onIceCandidate;
    this.onIceConnectionStateChangeCb = options.onIceConnectionStateChange;
    this.onOpenCb = options.onOpen;
    this.onCloseCb = options.onClose;
    this.onChunkProtocolErrorCb = options.onChunkProtocolError;

    if (options.peerConnection) {
      this.pc = options.peerConnection;
    } else {
      const factory = options.peerConnectionFactory ?? defaultRtcPeerConnectionFactory();
      const stunServers = options.stunServers ?? COLLAB_RTC.DEFAULT_STUN_SERVERS;
      const iceServers = stunServers.length > 0 ? [{ urls: [...stunServers] }] : [];
      this.pc = factory({ iceServers });
    }

    this.pc.onicecandidate = (ev) => {
      if (this.closed) return;
      this.onIceCandidateCb?.(ev.candidate ?? null);
    };

    this.pc.oniceconnectionstatechange = () => {
      if (this.closed) return;
      this.onIceConnectionStateChangeCb?.(this.pc.iceConnectionState);
    };

    const createChannels = options.createChannels ?? true;
    if (createChannels) {
      this.attachSyncChannel(
        this.pc.createDataChannel(COLLAB_RTC.CHANNEL_SYNC, { ordered: true }),
      );
      this.attachPresenceChannel(
        this.pc.createDataChannel(COLLAB_RTC.CHANNEL_PRESENCE, {
          ordered: COLLAB_RTC.PRESENCE_ORDERED,
          maxRetransmits: COLLAB_RTC.PRESENCE_MAX_RETRANSMITS,
        }),
      );
    } else {
      this.pc.ondatachannel = (ev) => {
        if (this.closed) return;
        if (ev.channel.label === COLLAB_RTC.CHANNEL_SYNC) {
          this.attachSyncChannel(ev.channel);
        } else if (ev.channel.label === COLLAB_RTC.CHANNEL_PRESENCE) {
          this.attachPresenceChannel(ev.channel);
        }
      };
    }
  }

  /** Retorna `true` quando ambos os DataChannels (`sync` e `presence`) estão abertos e ativos. */
  isOpen(): boolean {
    return (
      !this.closed &&
      this.syncChannel !== null &&
      this.presenceChannel !== null &&
      this.syncChannel.readyState === COLLAB_RTC.DATA_CHANNEL_OPEN &&
      this.presenceChannel.readyState === COLLAB_RTC.DATA_CHANNEL_OPEN
    );
  }

  /** Cria o SDP offer e o define como `localDescription`. */
  async createOffer(options?: { iceRestart?: boolean }): Promise<string> {
    const offer = await this.pc.createOffer(options);
    await this.pc.setLocalDescription(offer);
    if (!offer.sdp) {
      throw new Error('RTCPeerConnection.createOffer returned empty SDP');
    }
    return offer.sdp;
  }

  /** Aplica o SDP answer autenticado pelo Host como `remoteDescription`. */
  async applyRemoteAnswer(sdp: string): Promise<void> {
    if (this.closed) return;
    await this.pc.setRemoteDescription({ type: 'answer', sdp });
  }

  /** Adiciona um candidato ICE remoto (trickle). */
  async addRemoteIceCandidate(
    candidate: string,
    sdpMid: string | null,
    sdpMlineIndex: number | null,
  ): Promise<void> {
    if (this.closed) return;
    await this.pc.addIceCandidate({
      candidate,
      sdpMid,
      sdpMLineIndex: sdpMlineIndex,
    });
  }

  /** Envia um frame no canal `sync` (confiável + chunking + backpressure) ou `presence` (não confiável). */
  send(frame: Uint8Array, reliability: FrameReliability, _targetPeerId?: string): void {
    if (this.closed) return;

    if (reliability === 'unreliable') {
      const ch = this.presenceChannel;
      if (
        !ch ||
        ch.readyState !== COLLAB_RTC.DATA_CHANNEL_OPEN ||
        ch.bufferedAmount >= COLLAB_LIMITS.RTC_BUFFERED_HIGH_WATER
      ) {
        // Presença é efêmera: descarta em vez de acumular fila.
        return;
      }
      try {
        ch.send(frame);
      } catch {
        // ignore ephemeral send errors
      }
      return;
    }

    const ch = this.syncChannel;
    if (!ch || ch.readyState !== COLLAB_RTC.DATA_CHANNEL_OPEN) return;

    let chunks: Uint8Array[];
    try {
      chunks = chunkFrame(frame);
    } catch {
      return;
    }

    for (const chunk of chunks) {
      if (
        this.outboundSyncQueue.length === 0 &&
        ch.bufferedAmount < COLLAB_LIMITS.RTC_BUFFERED_HIGH_WATER
      ) {
        try {
          ch.send(chunk);
        } catch {
          this.teardown(COLLAB_RTC.REASON_RTC_CLOSED);
          return;
        }
      } else {
        if (this.outboundSyncQueue.length >= COLLAB_LIMITS.RTC_OUTBOUND_QUEUE_MAX_CHUNKS) {
          this.teardown(COLLAB_RTC.REASON_RTC_QUEUE_FULL);
          return;
        }
        this.outboundSyncQueue.push(chunk);
      }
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

  closeInfo(): CollabCloseInfo | null {
    return this.lastCloseInfo;
  }

  close(_code?: number, reason: string = COLLAB_RTC.REASON_RTC_DETACHED): void {
    this.teardown(reason);
  }

  /** Quantidade de chunks aguardando `bufferedamountlow` (útil para diagnósticos/testes). */
  queuedSyncChunkCount(): number {
    return this.outboundSyncQueue.length;
  }

  private attachSyncChannel(ch: RtcDataChannelLike): void {
    this.syncChannel = ch;
    ch.binaryType = COLLAB_RTC.DATA_CHANNEL_BINARY_TYPE;
    ch.bufferedAmountLowThreshold = COLLAB_LIMITS.RTC_BUFFERED_LOW_WATER;

    ch.onopen = () => this.checkBothOpen();
    ch.onbufferedamountlow = () => this.drainSyncQueue();
    ch.onmessage = (ev) => {
      if (this.closed) return;
      const bytes = toUint8Array(ev.data);
      if (!bytes) return;
      try {
        const assembled = this.reassembler.push(bytes, this.remoteRole);
        if (assembled !== null) {
          this.deliverFrame(assembled);
        }
      } catch (err) {
        const chunkErr =
          err instanceof ChunkProtocolError ? err : new ChunkProtocolError(String(err));
        this.onChunkProtocolErrorCb?.(chunkErr);
        this.teardown(COLLAB_RTC.REASON_CHUNK_PROTOCOL);
      }
    };
    ch.onclose = () => this.teardown(COLLAB_RTC.REASON_RTC_CLOSED);
    ch.onerror = () => this.teardown(COLLAB_RTC.REASON_RTC_CLOSED);

    if (ch.readyState === COLLAB_RTC.DATA_CHANNEL_OPEN) {
      this.checkBothOpen();
    }
  }

  private attachPresenceChannel(ch: RtcDataChannelLike): void {
    this.presenceChannel = ch;
    ch.binaryType = COLLAB_RTC.DATA_CHANNEL_BINARY_TYPE;

    ch.onopen = () => this.checkBothOpen();
    ch.onmessage = (ev) => {
      if (this.closed) return;
      const bytes = toUint8Array(ev.data);
      if (!bytes || bytes.length === 0) return;
      this.deliverFrame(bytes);
    };
    ch.onclose = () => this.teardown(COLLAB_RTC.REASON_RTC_CLOSED);
    ch.onerror = () => this.teardown(COLLAB_RTC.REASON_RTC_CLOSED);

    if (ch.readyState === COLLAB_RTC.DATA_CHANNEL_OPEN) {
      this.checkBothOpen();
    }
  }

  private checkBothOpen(): void {
    if (this.closed || this.openedNotified || !this.isOpen()) return;
    this.openedNotified = true;
    this.emitState('connected');
    this.onOpenCb?.();
  }

  private drainSyncQueue(): void {
    const ch = this.syncChannel;
    if (this.closed || !ch || ch.readyState !== COLLAB_RTC.DATA_CHANNEL_OPEN) return;
    while (
      this.outboundSyncQueue.length > 0 &&
      ch.bufferedAmount < COLLAB_LIMITS.RTC_BUFFERED_HIGH_WATER
    ) {
      const next = this.outboundSyncQueue.shift();
      if (!next) break;
      try {
        ch.send(next);
      } catch {
        this.teardown(COLLAB_RTC.REASON_RTC_CLOSED);
        return;
      }
    }
  }

  private deliverFrame(bytes: Uint8Array): void {
    if (bytes[0] === COLLAB_FRAME.ROUTED) {
      const routed = decodeRoutedFrame(bytes);
      if (!routed) return;
      for (const cb of this.frameListeners) cb(routed.inner, routed.peerId);
      return;
    }
    for (const cb of this.frameListeners) cb(bytes);
  }

  private teardown(reason: string): void {
    if (this.closed) return;
    this.closed = true;
    this.reassembler.reset();
    this.outboundSyncQueue.length = 0;
    this.lastCloseInfo = { code: 0, reason };

    if (this.syncChannel) {
      this.syncChannel.onopen = null;
      this.syncChannel.onclose = null;
      this.syncChannel.onerror = null;
      this.syncChannel.onmessage = null;
      this.syncChannel.onbufferedamountlow = null;
      try {
        this.syncChannel.close();
      } catch {
        // ignore
      }
      this.syncChannel = null;
    }

    if (this.presenceChannel) {
      this.presenceChannel.onopen = null;
      this.presenceChannel.onclose = null;
      this.presenceChannel.onerror = null;
      this.presenceChannel.onmessage = null;
      try {
        this.presenceChannel.close();
      } catch {
        // ignore
      }
      this.presenceChannel = null;
    }

    this.pc.onicecandidate = null;
    this.pc.oniceconnectionstatechange = null;
    if (this.pc.ondatachannel !== undefined) {
      this.pc.ondatachannel = null;
    }
    try {
      this.pc.close();
    } catch {
      // ignore
    }

    this.emitState('closed');
    this.onCloseCb?.(reason);
  }

  private emitState(next: TransportState): void {
    if (this.state === next) return;
    this.state = next;
    for (const cb of this.stateListeners) cb(next);
  }
}
