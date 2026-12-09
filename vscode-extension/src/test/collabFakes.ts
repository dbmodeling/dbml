/**
 * Dublês da sala ao vivo para testes: transporte em memória (par de peers sem servidor),
 * documento de texto e UI da sessão.
 */
import {
  encodeControlFrame,
  type CollabTransport,
  type FrameReliability,
  type PeerRole,
  type TransportState,
} from '../../../packages/collab-protocol/src/index.js';
import type { CollabStateBody } from '../../shared/protocol.js';
import type { NoticeKind, SessionUi } from '../collab/session.js';
import { edgeWsUrl, type EdgeTransportStatus, type RtcEdge, type RtcEdgeCommand, type RtcEdgeEvent, type RtcEdgeMode } from '../collab/rtcEdge.js';
import type { DocumentPort } from '../collab/textBinding.js';

export const TEST_ROOM_ID = 'room_test_01';

/** Transporte em memória: entrega cada frame ao par na próxima microtarefa. */
export class MemoryTransport implements CollabTransport {
  peer: MemoryTransport | null = null;
  closed = false;
  /** `peer_id` deste lado (definido pelo `welcome`): o servidor real envelopa o frame com a origem. */
  selfId: string | undefined;
  private readonly frameCbs = new Set<(frame: Uint8Array, from?: string) => void>();
  private readonly stateCbs = new Set<(state: TransportState) => void>();

  send(frame: Uint8Array, _reliability: FrameReliability): void {
    if (this.closed || !this.peer) return;
    const copy = frame.slice();
    const target = this.peer;
    const from = this.selfId;
    queueMicrotask(() => {
      if (!target.closed) target.deliver(copy, from);
    });
  }
  deliver(frame: Uint8Array, from?: string): void {
    for (const cb of this.frameCbs) cb(frame, from);
  }
  onFrame(cb: (frame: Uint8Array, from?: string) => void): () => void {
    this.frameCbs.add(cb);
    return () => this.frameCbs.delete(cb);
  }
  onStateChange(cb: (state: TransportState) => void): () => void {
    this.stateCbs.add(cb);
    return () => this.stateCbs.delete(cb);
  }
  emitState(state: TransportState): void {
    for (const cb of this.stateCbs) cb(state);
  }
  close(): void {
    this.closed = true;
    this.emitState('closed');
  }
}

export function memoryPair(): [MemoryTransport, MemoryTransport] {
  const a = new MemoryTransport();
  const b = new MemoryTransport();
  a.peer = b;
  b.peer = a;
  return [a, b];
}

/** Simula o `Welcome` que o servidor/relay manda logo após o `ClientHello`. */
export function welcome(transport: MemoryTransport, peerId: string, role: PeerRole, peers: { peer_id: string; display_name: string; color: string; role: PeerRole }[] = []): void {
  transport.selfId = peerId;
  transport.deliver(
    encodeControlFrame({ type: 'welcome', peer_id: peerId, role, color: '#589aed', room_id: TEST_ROOM_ID, peers, host_connected: true })
  );
}

export const settle = (ms = 20): Promise<void> => new Promise((resolve) => setTimeout(resolve, ms));

/** Documento de texto falso: `replace` aplica e dispara o evento de mudança (como o VS Code). */
export class FakeDocument implements DocumentPort {
  listener: (() => void) | null = null;
  constructor(public text: string) {}
  getText(): string {
    return this.text;
  }
  async replace(start: number, end: number, insert: string): Promise<boolean> {
    this.text = this.text.slice(0, start) + insert + this.text.slice(end);
    this.listener?.();
    return true;
  }
  type(start: number, end: number, insert: string): void {
    this.text = this.text.slice(0, start) + insert + this.text.slice(end);
    this.listener?.();
  }
}

export class FakeSessionUi implements SessionUi {
  readonly document: FakeDocument;
  layout: unknown;
  readonly applied: Array<Record<string, { x: number; y: number }>> = [];
  readonly persisted: Array<Record<string, unknown>> = [];
  readonly states: CollabStateBody[] = [];
  readonly notices: Array<{ kind: NoticeKind; text: string }> = [];
  changes = 0;
  constructor(text: string, layout: unknown = null) {
    this.document = new FakeDocument(text);
    this.layout = layout;
  }
  readLayout(): unknown {
    return this.layout;
  }
  applyLayout(layout: Record<string, unknown>, tables: Record<string, { x: number; y: number }>): void {
    this.layout = layout;
    this.applied.push(tables);
  }
  async persistLayout(layout: Record<string, unknown>): Promise<void> {
    this.persisted.push(layout);
  }
  postState(state: CollabStateBody): void {
    this.states.push(state);
  }
  changed(): void {
    this.changes += 1;
  }
  notify(kind: NoticeKind, text: string): void {
    this.notices.push({ kind, text });
  }
  get lastState(): CollabStateBody | undefined {
    return this.states[this.states.length - 1];
  }
}

/** `rtc-edge` falso: guarda o que a extensão mandou e deixa o teste injetar eventos. */
export class FakeRtcEdge implements RtcEdge {
  readonly port = FAKE_EDGE_PORT;
  readonly token = FAKE_EDGE_TOKEN;
  status: EdgeTransportStatus = 'ws';
  stopped = 0;
  sent: RtcEdgeCommand[] = [];
  private readonly listeners = new Set<(event: RtcEdgeEvent) => void>();
  private exitListener: (() => void) | undefined;
  private readonly events = new Map<string, RtcEdgeEvent>();
  constructor(
    readonly mode: RtcEdgeMode,
    readonly hostKey: string | undefined = undefined
  ) {}
  wsUrl = (roomId: string): string => edgeWsUrl(FAKE_EDGE_PORT, roomId, FAKE_EDGE_TOKEN);
  send(command: RtcEdgeCommand): void {
    this.sent.push(command);
  }
  latest<K extends RtcEdgeEvent['event']>(kind: K): Extract<RtcEdgeEvent, { event: K }> | undefined {
    return this.events.get(kind) as Extract<RtcEdgeEvent, { event: K }> | undefined;
  }
  onEvent(listener: (event: RtcEdgeEvent) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }
  onExit(listener: () => void): void {
    this.exitListener = listener;
  }
  stop(): void {
    this.stopped += 1;
  }
  emit(event: RtcEdgeEvent): void {
    this.events.set(event.event, event);
    if (event.event === 'transport') this.status = event.via;
    for (const listener of [...this.listeners]) listener(event);
  }
  exit(): void {
    this.exitListener?.();
  }
}

export const FAKE_EDGE_PORT = 40999;
export const FAKE_EDGE_TOKEN = 'edge-token-fake';
