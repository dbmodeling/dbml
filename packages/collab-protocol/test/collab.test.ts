import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  CollabCipher,
  DecryptFailedError,
  HybridNonceGenerator,
  InviteLinkError,
  nonceFromParts,
  parseInviteLinkOrThrow,
  UnencryptedFrameRejectedError,
  base64UrlEncode,
  buildInviteLink,
  clampDisplayName,
  decodeRoutedFrame,
  encodeRoutedFrame,
  parseInviteLink,
  utf8Decode,
  utf8Encode,
} from '../src/crypto.js';
import {
  CollabClient,
  type CollabTransport,
  type FrameReliability,
  type TransportState,
  type CollabSocket,
  type PeerAwareness,
  type PeerInfo,
  WsCollabTransport,
  encodeControlFrame,
  encodeYjsSyncStep1,
  encodeYjsSyncStep2,
  encodeYjsUpdate,
} from '../src/client.js';
import { COLLAB_CLOSE_CODE, COLLAB_FRAME, COLLAB_LIMITS, COLLAB_PEER_COLORS } from '../src/constants.js';
import * as Y from 'yjs';
import * as decoding from 'lib0/decoding';

const GOLDEN_KEY = new Uint8Array([
  0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f,
  0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f,
]);
const GOLDEN_NONCE = new Uint8Array([
  0xaa, 0xbb, 0xcc, 0xdd, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x07,
]);
const GOLDEN_ROOM_ID = 'room_golden_01';
const GOLDEN_TEXT = '// Usuário padrão 🚀';

class MockTransport implements CollabTransport {
  peer: MockTransport | null = null;
  private readonly frameCbs = new Set<(frame: Uint8Array) => void>();
  private readonly stateCbs = new Set<(state: TransportState) => void>();
  closed = false;

  send(frame: Uint8Array, _reliability: FrameReliability): void {
    if (this.closed || !this.peer) return;
    const copy = frame.slice();
    queueMicrotask(() => {
      if (this.peer && !this.peer.closed) {
        this.peer.deliver(copy);
      }
    });
  }

  deliver(frame: Uint8Array): void {
    for (const cb of this.frameCbs) cb(frame);
  }

  onFrame(cb: (frame: Uint8Array) => void): () => void {
    this.frameCbs.add(cb);
    return () => this.frameCbs.delete(cb);
  }

  onStateChange(cb: (state: TransportState) => void): () => void {
    this.stateCbs.add(cb);
    return () => this.stateCbs.delete(cb);
  }

  close(): void {
    this.closed = true;
    for (const cb of this.stateCbs) cb('closed');
  }
}

function createMockPair(): [MockTransport, MockTransport] {
  const a = new MockTransport();
  const b = new MockTransport();
  a.peer = b;
  b.peer = a;
  return [a, b];
}

describe('collab-crypto (AES-256-GCM Subtle + Noble LAN fallback)', () => {
  it('produces byte-identical ciphertext across Web Crypto Subtle and @noble/ciphers fallback', async () => {
    const subtleCipher = new CollabCipher(GOLDEN_KEY, { forceFallback: false });
    const nobleCipher = new CollabCipher(GOLDEN_KEY, { forceFallback: true });
    const plaintext = utf8Encode(GOLDEN_TEXT);

    const encSubtle = await subtleCipher.encryptFrame(
      COLLAB_FRAME.SYNC_UPDATE,
      GOLDEN_ROOM_ID,
      plaintext,
      GOLDEN_NONCE,
    );
    const encNoble = await nobleCipher.encryptFrame(
      COLLAB_FRAME.SYNC_UPDATE,
      GOLDEN_ROOM_ID,
      plaintext,
      GOLDEN_NONCE,
    );

    expect(encSubtle).toEqual(encNoble);
    expect(encSubtle[0]).toBe(COLLAB_FRAME.SYNC_UPDATE | COLLAB_FRAME.ENCRYPTED_FLAG);
    expect(encSubtle.length).toBe(1 + 12 + plaintext.length + 16);

    // Cross-decrypt Subtle <-> Noble
    const decFromNoble = await subtleCipher.decryptFrame(encNoble, GOLDEN_ROOM_ID);
    const decFromSubtle = await nobleCipher.decryptFrame(encSubtle, GOLDEN_ROOM_ID);
    expect(utf8Decode(decFromNoble.plaintext)).toBe(GOLDEN_TEXT);
    expect(utf8Decode(decFromSubtle.plaintext)).toBe(GOLDEN_TEXT);
  });

  it('rejects tampering, cross-room AAD mismatch, and plaintext downgrade', async () => {
    const cipher = new CollabCipher(GOLDEN_KEY, { forceFallback: true });
    const encrypted = await cipher.encryptFrame(
      COLLAB_FRAME.SYNC_UPDATE,
      GOLDEN_ROOM_ID,
      utf8Encode(GOLDEN_TEXT),
      GOLDEN_NONCE,
    );

    const tampered = encrypted.slice();
    tampered[tampered.length - 1] ^= 0x01;
    await expect(cipher.decryptFrame(tampered, GOLDEN_ROOM_ID)).rejects.toThrow(DecryptFailedError);

    await expect(cipher.decryptFrame(encrypted, 'other_room')).rejects.toThrow(DecryptFailedError);

    const plaintextFrame = new Uint8Array([COLLAB_FRAME.SYNC_UPDATE, 1, 2, 3]);
    await expect(cipher.decryptFrame(plaintextFrame, GOLDEN_ROOM_ID)).rejects.toThrow(
      UnencryptedFrameRejectedError,
    );
  });

  it('roundtrips #room invite links and clamps UTF-8 display names', () => {
    const keyB64 = base64UrlEncode(GOLDEN_KEY);
    const url = buildInviteLink({
      baseUrl: 'http://192.168.1.42:3000',
      roomId: GOLDEN_ROOM_ID,
      token: 'tok123',
      key: keyB64,
      relay: 'wss://relay.example.com/ws/room',
    });
    expect(url).toContain(`#room=${GOLDEN_ROOM_ID}&t=tok123&k=${keyB64}`);
    expect(url).not.toContain('?');

    const parsed = parseInviteLink(url);
    expect(parsed).toEqual({
      baseUrl: 'http://192.168.1.42:3000',
      roomId: GOLDEN_ROOM_ID,
      token: 'tok123',
      key: keyB64,
      relay: 'wss://relay.example.com/ws/room',
    });

    const clamped = clampDisplayName('🚀'.repeat(20));
    expect(utf8Encode(clamped).length).toBeLessThanOrEqual(48);
  });
});

describe('CollabClient CRDT convergence & Viewer lock', () => {
  it('converges concurrent UTF-8 schema, position, and color edits over E2EE', async () => {
    const [tA, tB] = createMockPair();
    const cipherA = new CollabCipher(GOLDEN_KEY, { forceFallback: true });
    const cipherB = new CollabCipher(GOLDEN_KEY, { forceFallback: false });

    const clientA = new CollabClient({ roomId: GOLDEN_ROOM_ID, transport: tA, cipher: cipherA });
    const clientB = new CollabClient({ roomId: GOLDEN_ROOM_ID, transport: tB, cipher: cipherB });

    tA.deliver(
      encodeControlFrame({
        type: 'welcome',
        peer_id: 'peer-a',
        role: 'host',
        color: '#589aed',
        room_id: GOLDEN_ROOM_ID,
        peers: [],
        host_connected: true,
      }),
    );
    tB.deliver(
      encodeControlFrame({
        type: 'welcome',
        peer_id: 'peer-b',
        role: 'editor',
        color: '#00b1ba',
        room_id: GOLDEN_ROOM_ID,
        peers: [],
        host_connected: true,
      }),
    );

    clientA.applyLocalDbmlText('// Usuário padrão 🚀\nTable users {\n  id int\n}\n');
    clientA.setTablePos('users', 200.5, 120.25);

    // B só hidrata depois do SyncStep2 de A; antes disso a escrita de layout seria descartada.
    await vi.waitFor(() => {
      expect(clientB.isHydrated()).toBe(true);
    });
    clientB.setTableColor('users', '#589aed');
    await vi.waitFor(() => {
      expect(clientA.exportLayout().colors.users).toBe('#589aed');
    });

    expect(clientB.dbmlText.toString()).toBe(clientA.dbmlText.toString());
    expect(clientA.exportLayout()).toEqual(clientB.exportLayout());
    expect(clientA.exportLayout().tables.users).toEqual({ x: 200.5, y: 120.25 });
    expect(clientA.exportLayout().colors.users).toBe('#589aed');

    clientA.destroy();
    clientB.destroy();
  });

  it('blocks mutations when role is viewer', () => {
    const [tA] = createMockPair();
    const client = new CollabClient({ roomId: GOLDEN_ROOM_ID, transport: tA });
    tA.deliver(
      encodeControlFrame({
        type: 'welcome',
        peer_id: 'peer-v',
        role: 'viewer',
        color: '#4eb068',
        room_id: GOLDEN_ROOM_ID,
        peers: [],
        host_connected: true,
      }),
    );

    expect(client.canEdit()).toBe(false);
    client.applyLocalDbmlText('Table hacked { id int }');
    client.setTablePos('hacked', 10, 20);
    expect(client.dbmlText.toString()).toBe('');
    expect(client.exportLayout().tables).toEqual({});

    client.destroy();
  });
});

// Vetor golden do envelope roteado — idêntico a `GOLDEN_ROUTED_*` em `crates/collab/src/tests.rs`.
const GOLDEN_ROUTED_PEER_ID = 'peer-1';
const GOLDEN_ROUTED_INNER = new Uint8Array([0x83, 0x01, 0x02]);
const GOLDEN_ROUTED_FRAME = new Uint8Array([
  0x04, 0x06, 0x70, 0x65, 0x65, 0x72, 0x2d, 0x31, 0x83, 0x01, 0x02,
]);

describe('envelope roteado (FRAME_ROUTED)', () => {
  it('codifica o vetor golden byte a byte igual ao Rust e faz round-trip', () => {
    const frame = encodeRoutedFrame(GOLDEN_ROUTED_PEER_ID, GOLDEN_ROUTED_INNER);
    expect(Array.from(frame)).toEqual(Array.from(GOLDEN_ROUTED_FRAME));
    const decoded = decodeRoutedFrame(GOLDEN_ROUTED_FRAME);
    expect(decoded?.peerId).toBe(GOLDEN_ROUTED_PEER_ID);
    expect(Array.from(decoded?.inner ?? [])).toEqual(Array.from(GOLDEN_ROUTED_INNER));
  });

  it('rejeita peer_id inválido, interno proibido e flag de criptografia', () => {
    const inner = new Uint8Array([COLLAB_FRAME.SYNC_STEP1, 0x00]);
    expect(() => encodeRoutedFrame('', inner)).toThrow();
    expect(() => encodeRoutedFrame('p'.repeat(COLLAB_LIMITS.MAX_ROUTED_PEER_ID_BYTES + 1), inner)).toThrow();
    expect(() => encodeRoutedFrame('p'.repeat(COLLAB_LIMITS.MAX_ROUTED_PEER_ID_BYTES), inner)).not.toThrow();
    expect(() => encodeRoutedFrame('peer-1', new Uint8Array([COLLAB_FRAME.CONTROL, 0x7b]))).toThrow();
    expect(() => encodeRoutedFrame('peer-1', GOLDEN_ROUTED_FRAME)).toThrow();
    expect(() => encodeRoutedFrame('peer-1', new Uint8Array())).toThrow();

    const flagged = GOLDEN_ROUTED_FRAME.slice();
    flagged[0] = COLLAB_FRAME.ROUTED | COLLAB_FRAME.ENCRYPTED_FLAG;
    expect(decodeRoutedFrame(flagged)).toBeNull();
    expect(decodeRoutedFrame(new Uint8Array([COLLAB_FRAME.ROUTED, 0x09, 0x61]))).toBeNull();
    expect(decodeRoutedFrame(new Uint8Array([COLLAB_FRAME.ROUTED, 0x00, 0x00]))).toBeNull();
    expect(decodeRoutedFrame(new Uint8Array([COLLAB_FRAME.ROUTED, 0x01, 0x61]))).toBeNull();
  });
});

class FakeWebSocket {
  static readonly OPEN = 1;
  static last: FakeWebSocket | null = null;
  readyState = FakeWebSocket.OPEN;
  binaryType = 'blob';
  sent: Uint8Array[] = [];
  onopen: (() => void) | null = null;
  onmessage: ((event: { data: unknown }) => void) | null = null;
  onclose: ((event: { code: number; reason?: string }) => void) | null = null;
  onerror: (() => void) | null = null;
  constructor(_url: string) {
    FakeWebSocket.last = this;
  }
  send(data: Uint8Array): void {
    this.sent.push(data);
  }
  close(): void {}
}

describe('WsCollabTransport + CollabClient com roteamento unicast', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('envelopa quando há targetPeerId e desembrulha a origem ao receber', () => {
    vi.stubGlobal('WebSocket', FakeWebSocket);
    const transport = new WsCollabTransport('ws://x/ws/room/r', 'tok', 'Ana');
    const ws = FakeWebSocket.last;
    expect(ws).not.toBeNull();
    if (!ws) return;

    transport.send(GOLDEN_ROUTED_INNER, 'reliable', GOLDEN_ROUTED_PEER_ID);
    transport.send(GOLDEN_ROUTED_INNER, 'reliable');
    expect(Array.from(ws.sent[0])).toEqual(Array.from(GOLDEN_ROUTED_FRAME));
    expect(Array.from(ws.sent[1])).toEqual(Array.from(GOLDEN_ROUTED_INNER));

    const received: Array<[number[], string | undefined]> = [];
    transport.onFrame((frame, from) => received.push([Array.from(frame), from]));
    ws.onmessage?.({ data: GOLDEN_ROUTED_FRAME.slice().buffer });
    ws.onmessage?.({ data: GOLDEN_ROUTED_INNER.slice().buffer });
    expect(received).toEqual([
      [Array.from(GOLDEN_ROUTED_INNER), GOLDEN_ROUTED_PEER_ID],
      [Array.from(GOLDEN_ROUTED_INNER), undefined],
    ]);
    transport.close();
  });

  it('responde SyncStep1 roteado com SyncStep2 em unicast para a origem', async () => {
    const sent: Array<{ frame: Uint8Array; target?: string }> = [];
    let deliver: ((frame: Uint8Array, from?: string) => void) | null = null;
    const transport: CollabTransport = {
      send: (frame, _reliability, target) => {
        sent.push({ frame, target });
      },
      onFrame: (cb) => {
        deliver = cb;
        return () => {};
      },
      onStateChange: () => () => {},
      close: () => {},
    };
    const host = new CollabClient({ roomId: GOLDEN_ROOM_ID, transport });
    const push = (frame: Uint8Array, from?: string) => deliver?.(frame, from);
    push(
      encodeControlFrame({
        type: 'welcome',
        peer_id: 'peer-h',
        role: 'host',
        color: '#589aed',
        room_id: GOLDEN_ROOM_ID,
        peers: [],
        host_connected: true,
      }),
    );
    host.applyLocalDbmlText('Table t { id int }');
    await new Promise((r) => setTimeout(r, 10));
    sent.length = 0;

    const joinerStep1 = encodeYjsSyncStep1(new Y.Doc());
    const frame = new Uint8Array(1 + joinerStep1.length);
    frame[0] = COLLAB_FRAME.SYNC_STEP1;
    frame.set(joinerStep1, 1);
    push(frame, 'peer-7');
    await new Promise((r) => setTimeout(r, 10));

    expect(sent).toHaveLength(1);
    expect(sent[0].target).toBe('peer-7');
    expect(sent[0].frame[0]).toBe(COLLAB_FRAME.SYNC_UPDATE);
    host.destroy();
  });
});

// ---- Vetor golden fixo (idêntico a `GOLDEN_*` em `crates/collab/src/tests.rs`) ----
const GOLDEN_SALT = new Uint8Array([0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8]);
const GOLDEN_COUNTER = 7;
const GOLDEN_FRAME_HEX =
  '83a1a2a3a4a5a6a7a800000007e798a54ea0876d0395a2252cecfb68a983e27c47e63c942b7871d3930794cdeec9f01405fe69b314';

const hex = (bytes: Uint8Array): string => Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
const unhex = (s: string): Uint8Array => new Uint8Array(s.match(/../g)!.map((h) => parseInt(h, 16)));

describe('nonce [8B sal || 4B contador u32 BE] e vetor golden (C2)', () => {
  it('monta o nonce com sal de 8 bytes e contador u32 big-endian', () => {
    expect(Array.from(nonceFromParts(GOLDEN_SALT, GOLDEN_COUNTER))).toEqual([
      0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0, 0, 0, 7,
    ]);
    const gen = new HybridNonceGenerator(GOLDEN_SALT, GOLDEN_COUNTER);
    expect(hex(gen.nextNonce())).toBe('a1a2a3a4a5a6a7a800000007');
    expect(hex(gen.nextNonce())).toBe('a1a2a3a4a5a6a7a800000008');
  });

  it('ao esgotar o contador sorteia sal novo e recomeça do zero', () => {
    const gen = new HybridNonceGenerator(GOLDEN_SALT, 0xffffffff);
    expect(hex(gen.nextNonce())).toBe('a1a2a3a4a5a6a7a8ffffffff');
    const rotated = gen.nextNonce();
    expect(hex(rotated.subarray(0, 8))).not.toBe(hex(GOLDEN_SALT));
    expect(hex(rotated.subarray(8))).toBe('00000000');
    expect(hex(gen.nextNonce().subarray(8))).toBe('00000001');
  });

  it.each([false, true])('cifra e decifra o mesmo hex do Rust (forceFallback=%s)', async (forceFallback) => {
    const cipher = new CollabCipher(GOLDEN_KEY, { forceFallback });
    const frame = await cipher.encryptFrame(
      COLLAB_FRAME.SYNC_UPDATE,
      GOLDEN_ROOM_ID,
      utf8Encode(GOLDEN_TEXT),
      nonceFromParts(GOLDEN_SALT, GOLDEN_COUNTER),
    );
    expect(hex(frame)).toBe(GOLDEN_FRAME_HEX);
    const dec = await cipher.decryptFrame(unhex(GOLDEN_FRAME_HEX), GOLDEN_ROOM_ID);
    expect(dec.rawTag).toBe(COLLAB_FRAME.SYNC_UPDATE);
    expect(utf8Decode(dec.plaintext)).toBe(GOLDEN_TEXT);
  });
});

describe('convite exige chave k (C4)', () => {
  it('recusa convite sem k com erro claro', () => {
    expect(parseInviteLink('http://h:3000/#room=r1&t=tok')).toBeNull();
    expect(() => parseInviteLinkOrThrow('http://h:3000/#room=r1&t=tok')).toThrow(InviteLinkError);
    try {
      parseInviteLinkOrThrow('#room=r1&t=tok');
    } catch (e) {
      expect((e as InviteLinkError).code).toBe('missing_key');
    }
    expect(() => parseInviteLinkOrThrow('#room=r1&t=tok&k=curta')).toThrow(InviteLinkError);
    expect(() => parseInviteLinkOrThrow('#t=tok&k=x')).toThrow(InviteLinkError);
  });
});

// ---- Harness de cliente com transporte manual ----

interface Sent {
  frame: Uint8Array;
  target?: string;
}

function manualClient(
  callbacks: ConstructorParameters<typeof CollabClient>[0]['callbacks'] = {},
  initialRole?: ConstructorParameters<typeof CollabClient>[0]['initialRole'],
) {
  const sent: Sent[] = [];
  let deliver: ((frame: Uint8Array, from?: string) => void) | null = null;
  const transport: CollabTransport = {
    send: (frame, _r, target) => {
      sent.push({ frame, target });
    },
    onFrame: (cb) => {
      deliver = cb;
      return () => {};
    },
    onStateChange: () => () => {},
    close: () => {},
  };
  const client = new CollabClient({ roomId: GOLDEN_ROOM_ID, transport, callbacks, initialRole });
  const push = (frame: Uint8Array, from?: string) => deliver?.(frame, from);
  return { client, sent, push };
}

function welcome(peerId: string, role: 'host' | 'editor' | 'viewer', peers: PeerInfo[] = []): Uint8Array {
  return encodeControlFrame({
    type: 'welcome',
    peer_id: peerId,
    role,
    color: '#589aed',
    room_id: GOLDEN_ROOM_ID,
    peers,
    host_connected: true,
  });
}

function plainFrame(tag: number, payload: Uint8Array): Uint8Array {
  const f = new Uint8Array(1 + payload.length);
  f[0] = tag;
  f.set(payload, 1);
  return f;
}

function awarenessFrame(aw: Partial<PeerAwareness> & { peer_id: string; seq: number }): Uint8Array {
  return plainFrame(
    COLLAB_FRAME.AWARENESS,
    utf8Encode(JSON.stringify({ display_name: 'X', color: '#00b1ba', role: 'editor', ...aw })),
  );
}

const tick = () => new Promise((r) => setTimeout(r, 5));
const PEER_B: PeerInfo = { peer_id: 'peer-b', display_name: 'Bob', color: '#00b1ba', role: 'editor' };

describe('awareness com origem (C1) e cor do peer', () => {
  it('aceita só awareness envelopada, com peer_id == origem e origem anunciada', async () => {
    const { client, push } = manualClient();
    push(welcome('peer-a', 'editor', [PEER_B]));

    push(awarenessFrame({ peer_id: 'peer-b', seq: 1 })); // crua: sem origem
    push(awarenessFrame({ peer_id: 'peer-b', seq: 2 }), 'peer-c'); // origem diferente
    push(awarenessFrame({ peer_id: 'peer-x', seq: 3 }), 'peer-x'); // não anunciado
    await tick();
    expect(client.getPeers().find((p) => p.info.peer_id === 'peer-b')?.awareness).toBeUndefined();
    expect(client.getPeers().map((p) => p.info.peer_id)).toEqual(['peer-b']);

    push(awarenessFrame({ peer_id: 'peer-b', seq: 4, cursor: { x: 1, y: 2 } }), 'peer-b');
    await tick();
    expect(client.getPeers()[0].awareness?.cursor).toEqual({ x: 1, y: 2 });

    // Peer anunciado depois por PeerJoined passa a ser aceito.
    push(encodeControlFrame({ type: 'peer_joined', peer: { ...PEER_B, peer_id: 'peer-x' } }));
    push(awarenessFrame({ peer_id: 'peer-x', seq: 1 }), 'peer-x');
    await tick();
    expect(client.getPeers().find((p) => p.info.peer_id === 'peer-x')?.awareness).toBeDefined();
    client.destroy();
  });

  it('substitui cor inválida do awareness pela paleta', async () => {
    const { client, push } = manualClient();
    push(welcome('peer-a', 'editor', [PEER_B]));
    push(awarenessFrame({ peer_id: 'peer-b', seq: 1, color: 'red;background:url(x)' }), 'peer-b');
    await tick();
    const color = client.getPeers()[0].awareness?.color ?? '';
    expect(color).toMatch(/^#[0-9a-fA-F]{6}$/);
    expect(COLLAB_PEER_COLORS as readonly string[]).toContain(color);

    push(awarenessFrame({ peer_id: 'peer-b', seq: 2, color: '#ABCdef' }), 'peer-b');
    await tick();
    expect(client.getPeers()[0].awareness?.color).toBe('#ABCdef');
    client.destroy();
  });

  it('prune remove a entrada de presença do peer silencioso', async () => {
    vi.useFakeTimers();
    try {
      const { client, push } = manualClient();
      push(welcome('peer-a', 'editor', [PEER_B]));
      push(awarenessFrame({ peer_id: 'peer-b', seq: 1 }), 'peer-b');
      await vi.advanceTimersByTimeAsync(1);
      expect(client.getPeers()[0].awareness).toBeDefined();
      await vi.advanceTimersByTimeAsync(COLLAB_LIMITS.AWARENESS_STALE_PEER_MS + COLLAB_LIMITS.PRUNE_INTERVAL_MS);
      expect(client.getPeers()[0].awareness).toBeUndefined();
      expect(client.presenceEntryCount()).toBe(0);
      // Replay do seq antigo segue barrado depois do prune.
      push(awarenessFrame({ peer_id: 'peer-b', seq: 1 }), 'peer-b');
      await vi.advanceTimersByTimeAsync(1);
      expect(client.presenceEntryCount()).toBe(0);
      client.destroy();
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('hidratação e reconexão (C5)', () => {
  it('joiner só hidrata no primeiro SyncStep2 e não publica texto antes disso', async () => {
    const hydrated = vi.fn();
    const { client, sent, push } = manualClient({ onHydrated: hydrated });
    push(welcome('peer-j', 'editor', [PEER_B]));
    await tick();
    expect(client.isHydrated()).toBe(false);
    sent.length = 0;
    expect(client.applyLocalDbmlText('Table local { id int }')).toBe(false);
    await tick();
    expect(sent).toHaveLength(0);
    expect(client.dbmlText.toString()).toBe('');

    const host = new Y.Doc();
    host.getText('dbml').insert(0, 'Table remote { id int }');
    push(plainFrame(COLLAB_FRAME.SYNC_UPDATE, encodeYjsSyncStep2(host, Y.encodeStateVector(new Y.Doc()))), 'peer-b');
    await tick();
    expect(client.isHydrated()).toBe(true);
    expect(hydrated).toHaveBeenCalledTimes(1);
    expect(client.applyLocalDbmlText('Table remote { id int pk }')).toBe(true);
    client.destroy();
  });

  it('joiner não publica layout (posição, cor, collapse) entre o Welcome e o SyncStep2', async () => {
    const { client, sent, push } = manualClient();
    push(welcome('peer-j', 'editor', [PEER_B]));
    await tick();
    expect(client.canEdit()).toBe(true);
    expect(client.isHydrated()).toBe(false);
    sent.length = 0;
    client.setTablePos('users', 10, 20);
    client.setTableColor('users', '#589aed');
    client.setGroupColor('core', '#589aed');
    client.setGroupCollapsed('core', true);
    await tick();
    expect(sent).toHaveLength(0);
    expect(client.exportLayout().tables).toEqual({});

    const host = new Y.Doc();
    host.getText('dbml').insert(0, 'Table users { id int }');
    push(plainFrame(COLLAB_FRAME.SYNC_UPDATE, encodeYjsSyncStep2(host, Y.encodeStateVector(new Y.Doc()))), 'peer-b');
    await tick();
    expect(client.isHydrated()).toBe(true);
    client.setTablePos('users', 10, 20);
    expect(client.exportLayout().tables.users).toEqual({ x: 10, y: 20 });
    client.destroy();
  });

  it('grupo expandido sem cor não aparece no layout exportado e collapsed false não fica gravado', async () => {
    const { client, push } = manualClient();
    push(welcome('peer-h', 'host'));
    await tick();
    client.seedInitial('Table t { id int }');
    client.setGroupCollapsed('core', true);
    expect(client.exportLayout().groups).toEqual({ core: { collapsed: true } });
    client.setGroupCollapsed('core', false);
    expect(client.exportLayout().groups).toEqual({});
    client.setGroupColor('tinto', '#589aed');
    client.setGroupCollapsed('tinto', false);
    expect(client.exportLayout().groups).toEqual({ tinto: { color: '#589aed' } });
    client.destroy();
  });

  it('Host que semeia fica hidratado na hora', () => {
    const hydrated = vi.fn();
    const { client } = manualClient({ onHydrated: hydrated });
    client.seedInitial('Table t { id int }');
    expect(client.isHydrated()).toBe(true);
    expect(hydrated).toHaveBeenCalledTimes(1);
    client.destroy();
  });

  it('seedInitial insere texto e layout antes de disparar onHydrated (#241)', () => {
    const seen: Array<{ text: string; layout: unknown }> = [];
    let clientRef: CollabClient | null = null;
    const { client } = manualClient({
      onHydrated: () => {
        seen.push({ text: clientRef!.dbmlText.toString(), layout: clientRef!.exportLayout().tables });
      },
    });
    clientRef = client;
    client.seedInitial('Table a { id int }', { tables: { a: { x: 10, y: 20 } } });
    expect(seen).toEqual([{ text: 'Table a { id int }', layout: { a: { x: 10, y: 20 } } }]);
    client.destroy();
  });

  it('initialRole host: edita desde o início, antes do Welcome (#240)', () => {
    const { client } = manualClient({}, 'host');
    expect(client.role).toBe('host');
    expect(client.canEdit()).toBe(true);
    expect(client.hasWelcome()).toBe(false);
    client.destroy();
  });

  it('sem initialRole o cliente segue como viewer até o Welcome', async () => {
    const { client, push } = manualClient();
    expect(client.canEdit()).toBe(false);
    expect(client.hasWelcome()).toBe(false);
    push(welcome('peer-e', 'editor'));
    await tick();
    expect(client.canEdit()).toBe(true);
    expect(client.hasWelcome()).toBe(true);
    client.destroy();
  });

  it('Welcome com outro papel sobrescreve o initialRole', async () => {
    const { client, push } = manualClient({}, 'host');
    push(welcome('peer-v', 'viewer'));
    await tick();
    expect(client.role).toBe('viewer');
    expect(client.canEdit()).toBe(false);
    client.destroy();
  });

  it('onSyncStep2 dispara mesmo quando o Host já hidratou no Welcome', async () => {
    const syncStep2 = vi.fn();
    const { client, push } = manualClient({ onSyncStep2: syncStep2 }, 'host');
    push(welcome('peer-h', 'host'));
    await tick();
    expect(client.isHydrated()).toBe(true);
    expect(syncStep2).not.toHaveBeenCalled();

    const server = new Y.Doc();
    server.getText('dbml').insert(0, 'Table s { id int }');
    push(plainFrame(COLLAB_FRAME.SYNC_UPDATE, encodeYjsSyncStep2(server, Y.encodeStateVector(new Y.Doc()))), 'peer-b');
    await tick();
    expect(syncStep2).toHaveBeenCalledTimes(1);
    client.destroy();
  });

  it('Welcome de reconexão empurra o estado completo além do SyncStep1', async () => {
    const { client, sent, push } = manualClient();
    client.seedInitial('Table t { id int }');
    push(welcome('peer-h', 'host'));
    await tick();
    const tags = sent.map((s) => s.frame[0]);
    expect(tags).toContain(COLLAB_FRAME.SYNC_STEP1);
    const full = sent.find((s) => s.frame[0] === COLLAB_FRAME.SYNC_UPDATE);
    expect(full).toBeDefined();
    const replica = new Y.Doc();
    const dec = decoding.createDecoder(full!.frame.subarray(1));
    expect(decoding.readVarUint(dec)).toBe(2); // Yjs Update
    Y.applyUpdate(replica, decoding.readVarUint8Array(dec));
    expect(replica.getText('dbml').toString()).toBe('Table t { id int }');

    // Viewer ou doc não hidratado: só SyncStep1.
    const viewer = manualClient();
    viewer.push(welcome('peer-v', 'viewer'));
    await tick();
    expect(viewer.sent.map((s) => s.frame[0])).toEqual([COLLAB_FRAME.SYNC_STEP1]);
    client.destroy();
    viewer.client.destroy();
  });

  it('onLayoutChange dispara só quando os maps de layout mudam', async () => {
    const layout = vi.fn();
    const text = vi.fn();
    const { client, push } = manualClient({ onLayoutChange: layout, onDbmlChange: text });
    push(welcome('peer-a', 'editor', [PEER_B]));
    const remote = new Y.Doc();
    remote.getText('dbml').insert(0, 'Table r { id int }');
    push(plainFrame(COLLAB_FRAME.SYNC_UPDATE, encodeYjsUpdate(Y.encodeStateAsUpdate(remote))), 'peer-b');
    await tick();
    expect(text).toHaveBeenCalledTimes(1);
    expect(layout).not.toHaveBeenCalled();

    const sv = Y.encodeStateVector(remote);
    remote.getMap('layout_groups').set('collapsed:g', true);
    push(plainFrame(COLLAB_FRAME.SYNC_UPDATE, encodeYjsUpdate(Y.encodeStateAsUpdate(remote, sv))), 'peer-b');
    await tick();
    expect(layout).toHaveBeenCalledTimes(1);
    expect(text).toHaveBeenCalledTimes(1);
    expect(layout.mock.calls[0][0].groups.g).toEqual({ collapsed: true });
    client.destroy();
  });
});

describe('WsCollabTransport: códigos terminais e limite de reconexão (C5c)', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it.each([COLLAB_CLOSE_CODE.ROOM_FULL, COLLAB_CLOSE_CODE.UNAUTHORIZED, COLLAB_CLOSE_CODE.ROOM_CLOSED])(
    'fecha de vez no código %s e expõe código/razão',
    (code) => {
      vi.stubGlobal('WebSocket', FakeWebSocket);
      const states: TransportState[] = [];
      const transport = new WsCollabTransport('ws://x/ws/room/r', 'tok', 'Ana');
      transport.onStateChange((s) => states.push(s));
      FakeWebSocket.last?.onclose?.({ code, reason: 'motivo' });
      expect(states).toEqual(['closed']);
      expect(transport.closeInfo()).toEqual({ code, reason: 'motivo' });
    },
  );

  it('desiste após MAX_RECONNECT_ATTEMPTS e fica closed', async () => {
    vi.useFakeTimers();
    vi.stubGlobal('WebSocket', FakeWebSocket);
    let created = 0;
    const factory = (url: string) => {
      created += 1;
      return new FakeWebSocket(url) as unknown as CollabSocket;
    };
    const states: TransportState[] = [];
    const transport = new WsCollabTransport('ws://x/ws/room/r', 'tok', 'Ana', factory);
    transport.onStateChange((s) => states.push(s));
    for (let i = 0; i <= COLLAB_LIMITS.MAX_RECONNECT_ATTEMPTS; i += 1) {
      FakeWebSocket.last?.onclose?.({ code: 1006 });
      await vi.advanceTimersByTimeAsync(COLLAB_LIMITS.RECONNECT_MAX_MS);
    }
    expect(created).toBe(1 + COLLAB_LIMITS.MAX_RECONNECT_ATTEMPTS);
    expect(states.at(-1)).toBe('closed');
    expect(transport.closeInfo()?.code).toBe(1006);
  });
});

describe('CollabClient detail CRDT sync', () => {
  it('semeia, sincroniza e normaliza detail_default e detail:<tabela>', () => {
    const tHost = new MockTransport();
    const host = new CollabClient({ roomId: GOLDEN_ROOM_ID, transport: tHost });
    tHost.deliver(
      encodeControlFrame({
        type: 'welcome',
        peer_id: 'peer-host',
        role: 'host',
        color: '#589aed',
        room_id: GOLDEN_ROOM_ID,
        peers: [],
        host_connected: true,
      }),
    );
    host.seedInitial('Table users { id int }\nTable orders { id int }\n', {
      tables: { users: { x: 10, y: 20 } },
      detail: { default: 'keys_only', tables: { users: 'collapsed', orders: 'keys_only' } },
    });

    expect(host.exportLayout().detail).toEqual({
      default: 'keys_only',
      tables: { users: 'collapsed' },
    });

    host.setDetailDefault('collapsed');
    host.setTableDetail('orders', 'full');
    expect(host.exportLayout().detail).toEqual({
      default: 'collapsed',
      tables: { orders: 'full' },
    });

    host.setDetailDefault(null);
    host.setTableDetail('users', null);
    host.setTableDetail('orders', null);
    expect(host.exportLayout().detail).toBeUndefined();
    host.destroy();
  });
});
