import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  COLLAB_CAPABILITY,
  COLLAB_CHUNK_FLAG,
  COLLAB_CRYPTO,
  COLLAB_FRAME,
  COLLAB_LIMITS,
  COLLAB_RTC,
  CollabCipher,
  CollabClient,
  HybridCollabTransport,
  HybridNonceGenerator,
  WS_READY_STATE_OPEN,
  WebRtcCollabTransport,
  base64UrlEncode,
  decodeRoutedFrame,
  decodeSignalFrame,
  encodeControlFrame,
  encodeRoutedFrame,
  encodeSignalFrame,
  generateRoomKey,
  utf8Decode,
  utf8Encode,
  type CollabSocket,
  type ControlMessage,
  type HybridTransportStatus,
  type PeerAwareness,
  type RtcConfigurationLike,
  type RtcDataChannelInitLike,
  type RtcDataChannelLike,
  type RtcIceCandidateInitLike,
  type RtcIceCandidateLike,
  type RtcPeerConnectionLike,
  type RtcSessionDescriptionLike,
  type SignalMessage,
} from '../src/index.js';

// ---- Helpers: Real WebCrypto ECDSA P-256 Host identity for tests ----

async function generateTestHostKeypair(): Promise<{
  privateKey: CryptoKey;
  compressedB64: string;
}> {
  const kp = await globalThis.crypto.subtle.generateKey(
    { name: COLLAB_CRYPTO.ECDSA_ALGORITHM, namedCurve: COLLAB_CRYPTO.P256_CURVE },
    true,
    ['sign', 'verify'],
  );
  const rawUncompressed = new Uint8Array(
    await globalThis.crypto.subtle.exportKey('raw', kp.publicKey),
  );
  // Compress 65-byte (0x04 || x || y) to 33-byte (0x02/0x03 || x)
  const compressed = new Uint8Array(COLLAB_CRYPTO.P256_COMPRESSED_KEY_LEN);
  const yIsOdd = (rawUncompressed[64] & 1) === 1;
  compressed[0] = yIsOdd ? COLLAB_CRYPTO.P256_SEC1_ODD : COLLAB_CRYPTO.P256_SEC1_EVEN;
  compressed.set(rawUncompressed.subarray(1, 33), 1);
  return {
    privateKey: kp.privateKey,
    compressedB64: base64UrlEncode(compressed),
  };
}

async function signTestAnswer(
  privateKey: CryptoKey,
  roomId: string,
  upgradeId: string,
  guestPeerId: string,
  answerSdp: string,
): Promise<string> {
  const sdpHash = new Uint8Array(
    await globalThis.crypto.subtle.digest('SHA-256', new Uint8Array(utf8Encode(answerSdp))),
  );
  const parts = [
    utf8Encode(COLLAB_CRYPTO.P2P_SIG_DOMAIN_V1),
    utf8Encode(roomId),
    utf8Encode(upgradeId),
    utf8Encode(guestPeerId),
    sdpHash,
  ];
  let total = 0;
  for (const p of parts) total += p.length;
  const transcript = new Uint8Array(total);
  let off = 0;
  for (const p of parts) {
    transcript.set(p, off);
    off += p.length;
  }
  const sig = new Uint8Array(
    await globalThis.crypto.subtle.sign(
      { name: COLLAB_CRYPTO.ECDSA_ALGORITHM, hash: COLLAB_CRYPTO.TOKEN_HASH_ALGORITHM },
      privateKey,
      transcript,
    ),
  );
  return base64UrlEncode(sig);
}

// ---- Mocks: CollabSocket & RTCPeerConnection / RTCDataChannel ----

class MockSocket implements CollabSocket {
  binaryType = 'arraybuffer';
  readyState = WS_READY_STATE_OPEN;
  onopen: ((ev: unknown) => void) | null = null;
  onmessage: ((ev: { data: unknown }) => void) | null = null;
  onclose: ((ev: { code: number; reason?: string }) => void) | null = null;
  onerror: ((ev: unknown) => void) | null = null;
  readonly sent: Uint8Array[] = [];

  send(data: Uint8Array): void {
    this.sent.push(data.slice());
  }

  close(code = 1000, reason = ''): void {
    this.readyState = 3;
    this.onclose?.({ code, reason });
  }

  triggerOpen(): void {
    this.readyState = WS_READY_STATE_OPEN;
    this.onopen?.({});
  }

  deliver(frame: Uint8Array): void {
    const ab = frame.buffer.slice(frame.byteOffset, frame.byteOffset + frame.byteLength);
    this.onmessage?.({ data: ab });
  }
}

class MockDataChannel implements RtcDataChannelLike {
  readonly label: string;
  readonly init?: RtcDataChannelInitLike;
  readyState = 'connecting';
  binaryType = 'arraybuffer';
  bufferedAmount = 0;
  bufferedAmountLowThreshold = 0;
  onopen: ((ev: unknown) => void) | null = null;
  onclose: ((ev: unknown) => void) | null = null;
  onerror: ((ev: unknown) => void) | null = null;
  onmessage: ((ev: { data: unknown }) => void) | null = null;
  onbufferedamountlow: ((ev: unknown) => void) | null = null;
  readonly sent: Uint8Array[] = [];

  constructor(label: string, init?: RtcDataChannelInitLike) {
    this.label = label;
    this.init = init;
  }

  send(data: Uint8Array | ArrayBuffer): void {
    const bytes = data instanceof Uint8Array ? data.slice() : new Uint8Array(data).slice();
    this.sent.push(bytes);
  }

  close(): void {
    if (this.readyState === 'closed') return;
    this.readyState = 'closed';
    this.onclose?.({});
  }

  open(): void {
    this.readyState = 'open';
    this.onopen?.({});
  }

  deliver(bytes: Uint8Array): void {
    const ab = bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength);
    this.onmessage?.({ data: ab });
  }

  triggerBufferedAmountLow(): void {
    this.onbufferedamountlow?.({});
  }
}

class MockPeerConnection implements RtcPeerConnectionLike {
  readonly config: RtcConfigurationLike;
  iceConnectionState = 'new';
  onicecandidate: ((ev: { candidate: RtcIceCandidateLike | null }) => void) | null = null;
  oniceconnectionstatechange: ((ev: unknown) => void) | null = null;
  ondatachannel: ((ev: { channel: RtcDataChannelLike }) => void) | null = null;
  readonly channels = new Map<string, MockDataChannel>();
  readonly addedIceCandidates: Array<RtcIceCandidateInitLike | null> = [];
  readonly offerOptions: Array<{ iceRestart?: boolean } | undefined> = [];
  remoteDescription: RtcSessionDescriptionLike | null = null;
  localDescription: RtcSessionDescriptionLike | null = null;
  closed = false;

  constructor(config: RtcConfigurationLike) {
    this.config = config;
  }

  createDataChannel(label: string, init?: RtcDataChannelInitLike): RtcDataChannelLike {
    const ch = new MockDataChannel(label, init);
    this.channels.set(label, ch);
    return ch;
  }

  async createOffer(options?: { iceRestart?: boolean }): Promise<RtcSessionDescriptionLike> {
    this.offerOptions.push(options);
    return {
      type: 'offer',
      sdp: options?.iceRestart ? 'v=0\r\na=ice-restart\r\n' : 'v=0\r\na=guest-offer\r\n',
    };
  }

  async createAnswer(): Promise<RtcSessionDescriptionLike> {
    return { type: 'answer', sdp: 'v=0\r\na=answer\r\n' };
  }

  async setLocalDescription(desc: RtcSessionDescriptionLike): Promise<void> {
    this.localDescription = desc;
  }

  async setRemoteDescription(desc: RtcSessionDescriptionLike): Promise<void> {
    this.remoteDescription = desc;
  }

  async addIceCandidate(candidate: RtcIceCandidateInitLike | null): Promise<void> {
    this.addedIceCandidates.push(candidate);
  }

  close(): void {
    this.closed = true;
    this.iceConnectionState = 'closed';
  }

  openChannels(): void {
    this.channels.get(COLLAB_RTC.CHANNEL_SYNC)?.open();
    this.channels.get(COLLAB_RTC.CHANNEL_PRESENCE)?.open();
  }

  setIceState(state: string): void {
    this.iceConnectionState = state;
    this.oniceconnectionstatechange?.({});
  }
}

async function flushAsync(): Promise<void> {
  // Permite que promessas do threadpool do WebCrypto (`crypto.subtle`) concluam sem depender de timers.
  for (let i = 0; i < 2; i += 1) {
    await new Promise<void>((resolve) => {
      const ch = new MessageChannel();
      ch.port1.onmessage = () => {
        ch.port1.close();
        ch.port2.close();
        resolve();
      };
      ch.port2.postMessage(null);
    });
  }
}

/** Prazo máximo para os sinais P2P (oferta/resposta) aparecerem no socket simulado. */
const SIGNAL_WAIT_TIMEOUT_MS = 5_000;
/** Trava de segurança caso um teste falsifique `performance` (o prazo não andaria). */
const SIGNAL_WAIT_MAX_ROUNDS = 20_000;

async function waitForSignals(
  sent: Uint8Array[],
  roomId: string,
  cipher: CollabCipher,
  minCount: number,
): Promise<Array<{ targetPeerId: string; msg: SignalMessage }>> {
  // Prazo em tempo real, não em número de rodadas: num runner lento o WebCrypto (cifrar e
  // assinar a oferta) leva mais que 50 rodadas de microtasks. Sem setTimeout, para valer
  // também nos testes com timers falsos.
  const deadline = performance.now() + SIGNAL_WAIT_TIMEOUT_MS;
  for (let round = 0; round < SIGNAL_WAIT_MAX_ROUNDS && performance.now() < deadline; round += 1) {
    const signals = await findSentSignals(sent, roomId, cipher);
    if (signals.length >= minCount) return signals;
    await flushAsync();
  }
  return findSentSignals(sent, roomId, cipher);
}

function findControlMessages(sent: Uint8Array[]): ControlMessage[] {
  const out: ControlMessage[] = [];
  for (const frame of sent) {
    if (frame[0] === COLLAB_FRAME.CONTROL) {
      out.push(JSON.parse(utf8Decode(frame.subarray(1))) as ControlMessage);
    }
  }
  return out;
}

async function findSentSignals(
  sent: Uint8Array[],
  roomId: string,
  cipher: CollabCipher,
): Promise<Array<{ targetPeerId: string; msg: SignalMessage }>> {
  const out: Array<{ targetPeerId: string; msg: SignalMessage }> = [];
  for (const frame of sent) {
    if (frame[0] !== COLLAB_FRAME.ROUTED) continue;
    const routed = decodeRoutedFrame(frame);
    if (!routed || routed.inner[0] !== COLLAB_FRAME.SIGNAL_ENCRYPTED) continue;
    const msg = await decodeSignalFrame(routed.inner, roomId, cipher);
    out.push({ targetPeerId: routed.peerId, msg });
  }
  return out;
}

afterEach(() => {
  vi.useRealTimers();
});

describe('Phase 5: WebRtcCollabTransport & HybridCollabTransport', () => {
  it('completes progressive upgrade, verifies Host P-256 sig, switches data to RTC, and reconciles', async () => {
    const roomId = 'room-p2p-1';
    const cipher = CollabCipher.fromBase64Url(generateRoomKey());
    const hostNonces = new HybridNonceGenerator();
    const hostKeys = await generateTestHostKeypair();

    let socket!: MockSocket;
    const pcs: MockPeerConnection[] = [];
    const statuses: HybridTransportStatus[] = [];
    let reconcileCount = 0;

    const transport = new HybridCollabTransport({
      wsUrl: 'wss://relay.example/ws/room/room-p2p-1',
      roomId,
      token: 'tok-editor',
      displayName: 'Alice',
      cipher,
      hostPublicKey: hostKeys.compressedB64,
      socketFactory: () => {
        socket = new MockSocket();
        return socket;
      },
      peerConnectionFactory: (cfg) => {
        const pc = new MockPeerConnection(cfg);
        pcs.push(pc);
        return pc;
      },
      onStatusChange: (s) => statuses.push(s),
      onReconcile: () => {
        reconcileCount += 1;
      },
    });

    socket.triggerOpen();

    // ClientHello advertises p2p-v1
    const hellos = findControlMessages(socket.sent);
    expect(hellos[0]).toMatchObject({
      type: 'client_hello',
      capabilities: [COLLAB_CAPABILITY.P2P_V1],
    });

    // Relay sends Welcome with Host advertising p2p-v1
    socket.deliver(
      encodeControlFrame({
        type: 'welcome',
        peer_id: 'peer-1',
        role: 'editor',
        color: '#00b1ba',
        room_id: roomId,
        host_connected: true,
        peers: [
          {
            peer_id: 'host',
            display_name: 'Host',
            color: '#589aed',
            role: 'host',
            capabilities: [COLLAB_CAPABILITY.P2P_V1],
          },
        ],
      }),
    );

    await flushAsync();
    expect(pcs.length).toBe(1);
    expect(transport.getStatus()).toBe('connecting');
    expect(statuses).toEqual(['connecting']);

    // Verify DataChannel options (sync reliable, presence unordered maxRetransmits: 0)
    const syncDc = pcs[0].channels.get(COLLAB_RTC.CHANNEL_SYNC)!;
    const presenceDc = pcs[0].channels.get(COLLAB_RTC.CHANNEL_PRESENCE)!;
    expect(syncDc.init).toEqual({ ordered: true });
    expect(presenceDc.init).toEqual({ ordered: false, maxRetransmits: 0 });

    // Guest sent encrypted offer routed to host
    const signals = await waitForSignals(socket.sent, roomId, cipher, 1);
    expect(signals.length).toBe(1);
    expect(signals[0].targetPeerId).toBe('host');
    expect(signals[0].msg.kind).toBe('offer');
    const upgradeId = signals[0].msg.upgrade_id;

    // Host replies with validly signed answer + ICE candidate over encrypted 0x85
    const answerSdp = 'v=0\r\na=host-answer\r\n';
    const sig = await signTestAnswer(hostKeys.privateKey, roomId, upgradeId, 'peer-1', answerSdp);
    const answerWire = await encodeSignalFrame(
      { kind: 'answer', upgrade_id: upgradeId, sdp: answerSdp, sig },
      roomId,
      cipher,
      hostNonces,
    );
    socket.deliver(encodeRoutedFrame('host', answerWire));

    const iceWire = await encodeSignalFrame(
      {
        kind: 'ice',
        upgrade_id: upgradeId,
        candidate: 'candidate:1 1 UDP 2122252543 198.51.100.1 50000 typ srflx',
        sdp_mid: '0',
        sdp_mline_index: 0,
      },
      roomId,
      cipher,
      hostNonces,
    );
    socket.deliver(encodeRoutedFrame('host', iceWire));

    await flushAsync();
    // Wait a tick for WebCrypto verify + setRemoteDescription
    await new Promise((r) => setTimeout(r, 15));
    expect(pcs[0].remoteDescription?.sdp).toBe(answerSdp);
    expect(pcs[0].addedIceCandidates.length).toBe(1);

    // Open both DataChannels -> switches to RTC
    const wsSentBeforeOpen = socket.sent.length;
    pcs[0].openChannels();
    expect(transport.getStatus()).toBe('rtc');
    expect(statuses).toEqual(['connecting', 'rtc']);
    expect(reconcileCount).toBe(1);

    // Sent TransportSwitched { via: 'rtc' } over WS
    const ctrlAfterOpen = findControlMessages(socket.sent.slice(wsSentBeforeOpen));
    expect(ctrlAfterOpen).toContainEqual({ type: 'transport_switched', via: 'rtc' });

    // Data frames now go over RTC (sync vs presence) and NOT over WS
    const wsCountNow = socket.sent.length;
    const syncFrame = new Uint8Array([COLLAB_FRAME.SYNC_UPDATE | COLLAB_FRAME.ENCRYPTED_FLAG, 1, 2, 3]);
    const presenceFrame = new Uint8Array([COLLAB_FRAME.AWARENESS | COLLAB_FRAME.ENCRYPTED_FLAG, 4, 5]);
    transport.send(syncFrame, 'reliable');
    transport.send(presenceFrame, 'unreliable');

    expect(socket.sent.length).toBe(wsCountNow);
    expect(syncDc.sent).toEqual([syncFrame]);
    expect(presenceDc.sent).toEqual([presenceFrame]);

    transport.close();
  });

  it('aborts with bad_signature and stays on WS when Host answer signature is invalid', async () => {
    const roomId = 'room-bad-sig';
    const cipher = CollabCipher.fromBase64Url(generateRoomKey());
    const hostNonces = new HybridNonceGenerator();
    const realHost = await generateTestHostKeypair();
    const attacker = await generateTestHostKeypair();

    let socket!: MockSocket;
    const pcs: MockPeerConnection[] = [];

    const transport = new HybridCollabTransport({
      wsUrl: 'wss://relay.example/ws/room/room-bad-sig',
      roomId,
      token: 'tok-editor',
      displayName: 'Alice',
      cipher,
      hostPublicKey: realHost.compressedB64,
      socketFactory: () => {
        socket = new MockSocket();
        return socket;
      },
      peerConnectionFactory: (cfg) => {
        const pc = new MockPeerConnection(cfg);
        pcs.push(pc);
        return pc;
      },
    });

    socket.triggerOpen();
    socket.deliver(
      encodeControlFrame({
        type: 'welcome',
        peer_id: 'peer-1',
        role: 'editor',
        color: '#00b1ba',
        room_id: roomId,
        host_connected: true,
        peers: [
          {
            peer_id: 'host',
            display_name: 'Host',
            color: '#589aed',
            role: 'host',
            capabilities: [COLLAB_CAPABILITY.P2P_V1],
          },
        ],
      }),
    );

    const offers = await waitForSignals(socket.sent, roomId, cipher, 1);
    const upgradeId = offers[0].msg.upgrade_id;

    // Attacker signs answer with wrong key
    const badSig = await signTestAnswer(
      attacker.privateKey,
      roomId,
      upgradeId,
      'peer-1',
      'v=0\r\na=mitm\r\n',
    );
    const badAnswerWire = await encodeSignalFrame(
      { kind: 'answer', upgrade_id: upgradeId, sdp: 'v=0\r\na=mitm\r\n', sig: badSig },
      roomId,
      cipher,
      hostNonces,
    );
    socket.deliver(encodeRoutedFrame('host', badAnswerWire));

    await new Promise((r) => setTimeout(r, 20));

    expect(transport.getStatus()).toBe('ws');
    expect(pcs[0].closed).toBe(true);
    expect(pcs[0].remoteDescription).toBeNull();

    const allSignals = await findSentSignals(socket.sent, roomId, cipher);
    expect(allSignals.some((s) => s.msg.kind === 'abort' && s.msg.reason === 'bad_signature')).toBe(
      true,
    );

    transport.close();
  });

  it('retries with backoff on upgrade timeout up to maxUpgradeAttempts and stays on WS', async () => {
    vi.useFakeTimers();
    const roomId = 'room-timeout';
    const cipher = CollabCipher.fromBase64Url(generateRoomKey());
    const hostKeys = await generateTestHostKeypair();

    let socket!: MockSocket;
    const pcs: MockPeerConnection[] = [];

    const transport = new HybridCollabTransport({
      wsUrl: 'wss://relay.example/ws/room/room-timeout',
      roomId,
      token: 'tok-editor',
      displayName: 'Alice',
      cipher,
      hostPublicKey: hostKeys.compressedB64,
      upgradeTimeoutMs: 1_000,
      retryBackoffMs: 500,
      maxUpgradeAttempts: 3,
      socketFactory: () => {
        socket = new MockSocket();
        return socket;
      },
      peerConnectionFactory: (cfg) => {
        const pc = new MockPeerConnection(cfg);
        pcs.push(pc);
        return pc;
      },
    });

    socket.triggerOpen();
    socket.deliver(
      encodeControlFrame({
        type: 'welcome',
        peer_id: 'peer-1',
        role: 'editor',
        color: '#00b1ba',
        room_id: roomId,
        host_connected: true,
        peers: [
          {
            peer_id: 'host',
            display_name: 'Host',
            color: '#589aed',
            role: 'host',
            capabilities: [COLLAB_CAPABILITY.P2P_V1],
          },
        ],
      }),
    );

    await vi.advanceTimersByTimeAsync(0);
    expect(pcs.length).toBe(1);
    expect(transport.getStatus()).toBe('connecting');

    // Attempt 1 times out -> backoff -> Attempt 2
    await vi.advanceTimersByTimeAsync(1_000);
    expect(transport.getStatus()).toBe('ws');
    await vi.advanceTimersByTimeAsync(500);
    expect(pcs.length).toBe(2);

    // Attempt 2 times out -> backoff -> Attempt 3
    await vi.advanceTimersByTimeAsync(1_000);
    await vi.advanceTimersByTimeAsync(500);
    expect(pcs.length).toBe(3);

    // Attempt 3 times out -> no more retries
    await vi.advanceTimersByTimeAsync(1_000);
    await vi.advanceTimersByTimeAsync(5_000);
    expect(pcs.length).toBe(3);
    expect(transport.getStatus()).toBe('ws');

    transport.close();
  });

  it('never sends offer when #k= or #h= is missing, or when Host lacks p2p-v1', async () => {
    const hostKeys = await generateTestHostKeypair();
    const cipher = CollabCipher.fromBase64Url(generateRoomKey());

    const cases = [
      { name: 'missing #k=', cipher: null, hostPublicKey: hostKeys.compressedB64, hostCaps: [COLLAB_CAPABILITY.P2P_V1] },
      { name: 'missing #h=', cipher, hostPublicKey: null, hostCaps: [COLLAB_CAPABILITY.P2P_V1] },
      { name: 'Host without p2p-v1', cipher, hostPublicKey: hostKeys.compressedB64, hostCaps: undefined },
    ];

    for (const c of cases) {
      let socket!: MockSocket;
      let pcCreated = 0;

      const transport = new HybridCollabTransport({
        wsUrl: 'wss://relay.example/ws/room/room-nop2p',
        roomId: 'room-nop2p',
        token: 'tok-editor',
        displayName: 'Alice',
        cipher: c.cipher,
        hostPublicKey: c.hostPublicKey,
        socketFactory: () => {
          socket = new MockSocket();
          return socket;
        },
        peerConnectionFactory: (cfg) => {
          pcCreated += 1;
          return new MockPeerConnection(cfg);
        },
      });

      socket.triggerOpen();
      socket.deliver(
        encodeControlFrame({
          type: 'welcome',
          peer_id: 'peer-1',
          role: 'editor',
          color: '#00b1ba',
          room_id: 'room-nop2p',
          host_connected: true,
          peers: [
            {
              peer_id: 'host',
              display_name: 'Host',
              color: '#589aed',
              role: 'host',
              ...(c.hostCaps ? { capabilities: c.hostCaps } : {}),
            },
          ],
        }),
      );

    await flushAsync();
      expect(pcCreated, c.name).toBe(0);
      expect(transport.getStatus(), c.name).toBe('ws');

      const hello = findControlMessages(socket.sent)[0];
      if (!c.cipher || !c.hostPublicKey) {
        expect((hello as { capabilities?: string[] }).capabilities, c.name).toBeUndefined();
      }
      transport.close();
    }
  });

  it('triggers convergent fallback (TransportSwitched ws + SyncStep1) on abrupt DC drop and chunk error', async () => {
    const roomId = 'room-fallback';
    const cipher = CollabCipher.fromBase64Url(generateRoomKey());
    const hostNonces = new HybridNonceGenerator();
    const hostKeys = await generateTestHostKeypair();

    for (const trigger of ['dc_drop', 'chunk_violation'] as const) {
      let socket!: MockSocket;
      const pcs: MockPeerConnection[] = [];
      let reconcileCount = 0;

      const transport = new HybridCollabTransport({
        wsUrl: 'wss://relay.example/ws/room/room-fallback',
        roomId,
        token: 'tok-editor',
        displayName: 'Alice',
        cipher,
        hostPublicKey: hostKeys.compressedB64,
        retryBackoffMs: 60_000,
        socketFactory: () => {
          socket = new MockSocket();
          return socket;
        },
        peerConnectionFactory: (cfg) => {
          const pc = new MockPeerConnection(cfg);
          pcs.push(pc);
          return pc;
        },
        onReconcile: () => {
          reconcileCount += 1;
        },
      });

      socket.triggerOpen();
      socket.deliver(
        encodeControlFrame({
          type: 'welcome',
          peer_id: 'peer-1',
          role: 'editor',
          color: '#00b1ba',
          room_id: roomId,
          host_connected: true,
          peers: [
            {
              peer_id: 'host',
              display_name: 'Host',
              color: '#589aed',
              role: 'host',
              capabilities: [COLLAB_CAPABILITY.P2P_V1],
            },
          ],
        }),
      );
      const offers = await waitForSignals(socket.sent, roomId, cipher, 1);
      const upgradeId = offers[0].msg.upgrade_id;
      const sig = await signTestAnswer(hostKeys.privateKey, roomId, upgradeId, 'peer-1', 'v=0\r\n');
      socket.deliver(
        encodeRoutedFrame(
          'host',
          await encodeSignalFrame(
            { kind: 'answer', upgrade_id: upgradeId, sdp: 'v=0\r\n', sig },
            roomId,
            cipher,
            hostNonces,
          ),
        ),
      );
      await new Promise((r) => setTimeout(r, 15));
      pcs[0].openChannels();
      expect(transport.getStatus()).toBe('rtc');
      expect(reconcileCount).toBe(1);

      const wsLenBeforeDrop = socket.sent.length;
      const syncDc = pcs[0].channels.get(COLLAB_RTC.CHANNEL_SYNC)!;
      if (trigger === 'dc_drop') {
        syncDc.close();
      } else {
        // Forbidden FIRST|LAST chunk -> chunk_protocol violation
        syncDc.deliver(
          new Uint8Array([COLLAB_FRAME.CHUNK, COLLAB_CHUNK_FLAG.FIRST_LAST, 0, 0, 0, 2, 0x83, 1]),
        );
      }

      expect(transport.getStatus()).toBe('ws');
      expect(reconcileCount).toBe(2);
      const ctrls = findControlMessages(socket.sent.slice(wsLenBeforeDrop));
      expect(ctrls).toContainEqual({ type: 'transport_switched', via: 'ws' });

      // Subsequent sends route back through WS
      const wsBeforeSend = socket.sent.length;
      const frame = new Uint8Array([COLLAB_FRAME.SYNC_UPDATE | COLLAB_FRAME.ENCRYPTED_FLAG, 9, 9]);
      transport.send(frame, 'reliable');
      expect(socket.sent.length).toBe(wsBeforeSend + 1);
      expect(socket.sent[socket.sent.length - 1]).toEqual(frame);

      transport.close();
    }
  });

  it('handles ICE disconnected grace period (recovery vs ICE restart) and forceRelay / setP2pEnabled', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval'] });
    const roomId = 'room-ice';
    const cipher = CollabCipher.fromBase64Url(generateRoomKey());
    const hostNonces = new HybridNonceGenerator();
    const hostKeys = await generateTestHostKeypair();

    let socket!: MockSocket;
    const pcs: MockPeerConnection[] = [];
    let reconcileCount = 0;

    const transport = new HybridCollabTransport({
      wsUrl: 'wss://relay.example/ws/room/room-ice',
      roomId,
      token: 'tok-editor',
      displayName: 'Alice',
      cipher,
      hostPublicKey: hostKeys.compressedB64,
      iceDisconnectedGraceMs: 1_000,
      socketFactory: () => {
        socket = new MockSocket();
        return socket;
      },
      peerConnectionFactory: (cfg) => {
        const pc = new MockPeerConnection(cfg);
        pcs.push(pc);
        return pc;
      },
      onReconcile: () => {
        reconcileCount += 1;
      },
    });

    socket.triggerOpen();
    socket.deliver(
      encodeControlFrame({
        type: 'welcome',
        peer_id: 'peer-1',
        role: 'editor',
        color: '#00b1ba',
        room_id: roomId,
        host_connected: true,
        peers: [
          {
            peer_id: 'host',
            display_name: 'Host',
            color: '#589aed',
            role: 'host',
            capabilities: [COLLAB_CAPABILITY.P2P_V1],
          },
        ],
      }),
    );
    await vi.advanceTimersByTimeAsync(0);

    const offers = await waitForSignals(socket.sent, roomId, cipher, 1);
    const sig = await signTestAnswer(
      hostKeys.privateKey,
      roomId,
      offers[0].msg.upgrade_id,
      'peer-1',
      'v=0\r\n',
    );
    socket.deliver(
      encodeRoutedFrame(
        'host',
        await encodeSignalFrame(
          { kind: 'answer', upgrade_id: offers[0].msg.upgrade_id, sdp: 'v=0\r\n', sig },
          roomId,
          cipher,
          hostNonces,
        ),
      ),
    );
    await flushAsync();
    pcs[0].openChannels();
    expect(transport.getStatus()).toBe('rtc');

    // Brief ICE disconnect that recovers before grace -> stays on RTC
    pcs[0].setIceState('disconnected');
    await vi.advanceTimersByTimeAsync(500);
    pcs[0].setIceState('connected');
    await vi.advanceTimersByTimeAsync(1_000);
    expect(transport.getStatus()).toBe('rtc');
    expect(pcs.length).toBe(1);

    // Sustained ICE disconnect past grace -> fallback to WS + ICE restart
    pcs[0].setIceState('disconnected');
    await vi.advanceTimersByTimeAsync(1_000);
    expect(pcs.length).toBe(2);
    expect(pcs[1].offerOptions[0]).toEqual({ iceRestart: true });
    expect(reconcileCount).toBe(2);

    // Open restarted PC and test forceRelay() + setP2pEnabled(true)
    const offers2 = await waitForSignals(socket.sent, roomId, cipher, 2);
    const lastOffer = offers2.filter((s) => s.msg.kind === 'offer').at(-1)!;
    const sig2 = await signTestAnswer(
      hostKeys.privateKey,
      roomId,
      lastOffer.msg.upgrade_id,
      'peer-1',
      'v=0\r\n',
    );
    socket.deliver(
      encodeRoutedFrame(
        'host',
        await encodeSignalFrame(
          { kind: 'answer', upgrade_id: lastOffer.msg.upgrade_id, sdp: 'v=0\r\n', sig: sig2 },
          roomId,
          cipher,
          hostNonces,
        ),
      ),
    );
    await flushAsync();
    pcs[1].openChannels();
    expect(transport.getStatus()).toBe('rtc');

    const wsBeforeForce = socket.sent.length;
    transport.forceRelay();
    expect(transport.getStatus()).toBe('ws');
    expect(transport.isP2pEnabled()).toBe(false);
    expect(findControlMessages(socket.sent.slice(wsBeforeForce))).toContainEqual({
      type: 'transport_switched',
      via: 'ws',
    });

    // Re-enabling P2P initiates a fresh upgrade
    transport.setP2pEnabled(true);
    await vi.advanceTimersByTimeAsync(0);
    expect(transport.isP2pEnabled()).toBe(true);
    expect(pcs.length).toBe(3);
    expect(transport.getStatus()).toBe('connecting');

    transport.close();
  });

  it('roundtrips chunked >16 KiB frames and respects bufferedAmount backpressure on WebRtcCollabTransport', () => {
    const pcA = new MockPeerConnection({});
    const pcB = new MockPeerConnection({});

    const tx = new WebRtcCollabTransport({ peerConnection: pcA, createChannels: true });
    const rx = new WebRtcCollabTransport({ peerConnection: pcB, createChannels: true });

    const syncA = pcA.channels.get(COLLAB_RTC.CHANNEL_SYNC)!;
    const syncB = pcB.channels.get(COLLAB_RTC.CHANNEL_SYNC)!;
    pcA.openChannels();
    pcB.openChannels();

    const received: Uint8Array[] = [];
    rx.onFrame((f) => received.push(f));

    // 40 KiB frame -> 3 chunks
    const big = new Uint8Array(40_000);
    big[0] = COLLAB_FRAME.SYNC_UPDATE | COLLAB_FRAME.ENCRYPTED_FLAG;
    for (let i = 1; i < big.length; i += 1) big[i] = (i * 17 + 3) & 0xff;

    tx.send(big, 'reliable');
    expect(syncA.sent.length).toBe(3);
    for (const chunk of syncA.sent) {
      expect(chunk.length).toBeLessThanOrEqual(COLLAB_LIMITS.RTC_CHUNK_MAX_FRAME_BYTES);
      syncB.deliver(chunk);
    }
    expect(received.length).toBe(1);
    expect(received[0]).toEqual(big);

    // Backpressure: bufferedAmount >= HIGH_WATER queues chunks until bufferedamountlow
    syncA.sent.length = 0;
    syncA.bufferedAmount = COLLAB_LIMITS.RTC_BUFFERED_HIGH_WATER;
    const small = new Uint8Array([COLLAB_FRAME.SYNC_STEP1 | COLLAB_FRAME.ENCRYPTED_FLAG, 1, 2, 3]);
    tx.send(small, 'reliable');
    expect(syncA.sent.length).toBe(0);
    expect(tx.queuedSyncChunkCount()).toBe(1);

    syncA.bufferedAmount = COLLAB_LIMITS.RTC_BUFFERED_LOW_WATER;
    syncA.triggerBufferedAmountLow();
    expect(syncA.sent.length).toBe(1);
    expect(syncA.sent[0]).toEqual(small);
    expect(tx.queuedSyncChunkCount()).toBe(0);

    tx.close();
    rx.close();
  });

  it('discards out-of-order awareness seq <= lastAppliedSeq across WS <-> RTC transport switches (Task 5.4)', async () => {
    const roomId = 'room-awareness-seq';
    const cipher = CollabCipher.fromBase64Url(generateRoomKey());
    const hostNonces = new HybridNonceGenerator();
    const hostKeys = await generateTestHostKeypair();

    let socket!: MockSocket;
    const pcs: MockPeerConnection[] = [];

    const transport = new HybridCollabTransport({
      wsUrl: 'wss://relay.example/ws/room/room-awareness-seq',
      roomId,
      token: 'tok-editor',
      displayName: 'Alice',
      cipher,
      hostPublicKey: hostKeys.compressedB64,
      socketFactory: () => {
        socket = new MockSocket();
        return socket;
      },
      peerConnectionFactory: (cfg) => {
        const pc = new MockPeerConnection(cfg);
        pcs.push(pc);
        return pc;
      },
    });

    const client = new CollabClient({ roomId, transport, cipher });

    socket.triggerOpen();
    socket.deliver(
      encodeControlFrame({
        type: 'welcome',
        peer_id: 'peer-1',
        role: 'editor',
        color: '#00b1ba',
        room_id: roomId,
        host_connected: true,
        peers: [
          {
            peer_id: 'host',
            display_name: 'Host',
            color: '#589aed',
            role: 'host',
            capabilities: [COLLAB_CAPABILITY.P2P_V1],
          },
          {
            peer_id: 'peer-2',
            display_name: 'Bob',
            color: '#4eb068',
            role: 'editor',
          },
        ],
      }),
    );

    const offers = await waitForSignals(socket.sent, roomId, cipher, 1);
    const sig = await signTestAnswer(
      hostKeys.privateKey,
      roomId,
      offers[0].msg.upgrade_id,
      'peer-1',
      'v=0\r\n',
    );
    socket.deliver(
      encodeRoutedFrame(
        'host',
        await encodeSignalFrame(
          { kind: 'answer', upgrade_id: offers[0].msg.upgrade_id, sdp: 'v=0\r\n', sig },
          roomId,
          cipher,
          hostNonces,
        ),
      ),
    );
    await new Promise((r) => setTimeout(r, 15));
    pcs[0].openChannels();
    expect(transport.getStatus()).toBe('rtc');

    const makeAwarenessWire = async (seq: number, x: number): Promise<Uint8Array> => {
      const pkt: PeerAwareness = {
        peer_id: 'peer-2',
        display_name: 'Bob',
        color: '#4eb068',
        role: 'editor',
        seq,
        cursor: { x, y: 10 },
      };
      const enc = await cipher.encryptFrame(
        COLLAB_FRAME.AWARENESS,
        roomId,
        utf8Encode(JSON.stringify(pkt)),
        hostNonces.nextNonce(),
      );
      return encodeRoutedFrame('peer-2', enc);
    };

    // Deliver seq=5 over RTC presence channel
    const presenceDc = pcs[0].channels.get(COLLAB_RTC.CHANNEL_PRESENCE)!;
    presenceDc.deliver(await makeAwarenessWire(5, 500));
    await new Promise((r) => setTimeout(r, 10));
    expect(client.getPeers().find((p) => p.info.peer_id === 'peer-2')?.awareness?.cursor?.x).toBe(
      500,
    );

    // Delayed seq=4 and duplicate seq=5 arrive over WS -> MUST be discarded!
    socket.deliver(await makeAwarenessWire(4, 400));
    socket.deliver(await makeAwarenessWire(5, 555));
    await new Promise((r) => setTimeout(r, 10));
    expect(client.getPeers().find((p) => p.info.peer_id === 'peer-2')?.awareness?.cursor?.x).toBe(
      500,
    );

    // Fallback to WS, then seq=6 arrives over WS -> MUST be accepted!
    transport.forceRelay();
    expect(transport.getStatus()).toBe('ws');
    socket.deliver(await makeAwarenessWire(6, 600));
    await new Promise((r) => setTimeout(r, 10));
    expect(client.getPeers().find((p) => p.info.peer_id === 'peer-2')?.awareness?.cursor?.x).toBe(
      600,
    );

    client.destroy();
  });
});
