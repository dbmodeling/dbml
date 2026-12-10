import { describe, expect, it } from 'vitest';
import type { CollabSocket } from '../../../packages/collab-protocol/src/index.js';
import { COLLAB_RTC_EDGE } from '../constants.js';
import {
  EdgeCollabTransport,
  edgeWsUrl,
  parseEdgeEvent,
  requestDirectInvite,
  submitDirectAnswer,
  type EdgeTransportStatus,
  type RtcEdge,
  type RtcEdgeEvent,
} from './rtcEdge.js';

const PORT = 40123;
const TOKEN = 'tok';

describe('parseEdgeEvent', () => {
  it('aceita eventos conhecidos e descarta o resto', () => {
    expect(parseEdgeEvent('{"event":"reconcile"}')).toEqual({ event: 'reconcile' });
    expect(parseEdgeEvent('{"event":"transport","via":"rtc"}')).toEqual({ event: 'transport', via: 'rtc' });
    expect(parseEdgeEvent('{"event":"direct_reconnecting","attempt":2,"max":3}')).toEqual({
      event: 'direct_reconnecting',
      attempt: 2,
      max: 3,
    });
    expect(parseEdgeEvent('')).toBeUndefined();
    expect(parseEdgeEvent('não é json')).toBeUndefined();
    expect(parseEdgeEvent('{"event":"outro"}')).toBeUndefined();
    expect(parseEdgeEvent('42')).toBeUndefined();
    expect(parseEdgeEvent(`{"event":"reconcile","x":"${'a'.repeat(COLLAB_RTC_EDGE.MAX_LINE_CHARS)}"}`)).toBeUndefined();
  });
});

describe('edgeWsUrl', () => {
  it('monta ws em loopback com o token na query', () => {
    expect(edgeWsUrl(PORT, 'r1', 'a b')).toBe(`ws://127.0.0.1:${PORT}/ws/room/r1?edge_token=a%20b`);
  });
});

class FakeEdge implements RtcEdge {
  readonly port = PORT;
  readonly mode = COLLAB_RTC_EDGE.MODE.GUEST;
  readonly hostKey = undefined;
  readonly token = TOKEN;
  status: EdgeTransportStatus = 'ws';
  sent: unknown[] = [];
  private readonly listeners = new Set<(e: RtcEdgeEvent) => void>();
  wsUrl = (roomId: string): string => edgeWsUrl(PORT, roomId, TOKEN);
  send(command: unknown): void {
    this.sent.push(command);
  }
  latest(): undefined {
    return undefined;
  }
  onEvent(l: (e: RtcEdgeEvent) => void): () => void {
    this.listeners.add(l);
    return () => this.listeners.delete(l);
  }
  onExit(): void {}
  stop(): void {}
  emit(e: RtcEdgeEvent): void {
    if (e.event === 'transport') this.status = e.via;
    for (const l of [...this.listeners]) l(e);
  }
}

class FakeSocket implements CollabSocket {
  binaryType = '';
  readyState = 0;
  onopen: ((ev: unknown) => void) | null = null;
  onmessage: ((ev: { data: unknown }) => void) | null = null;
  onclose: ((ev: { code: number; reason?: string }) => void) | null = null;
  onerror: ((ev: unknown) => void) | null = null;
  constructor(readonly url: string) {}
  send(): void {}
  close(): void {}
}

describe('EdgeCollabTransport', () => {
  it('conecta no WebSocket local do edge e repassa reconcile/status', () => {
    const edge = new FakeEdge();
    const sockets: FakeSocket[] = [];
    const transport = new EdgeCollabTransport(edge, 'r1', 'tk', 'Ana', (url) => {
      const s = new FakeSocket(url);
      sockets.push(s);
      return s;
    });
    expect(sockets[0].url).toBe(edge.wsUrl('r1'));
    let reconciles = 0;
    const statuses: EdgeTransportStatus[] = [];
    transport.onReconcileNeeded(() => (reconciles += 1));
    transport.onStatusChange((s) => statuses.push(s));
    edge.emit({ event: 'transport', via: 'rtc' });
    edge.emit({ event: 'reconcile' });
    expect(reconciles).toBe(1);
    expect(statuses).toEqual(['rtc']);
    expect(transport.getStatus()).toBe('rtc');
    transport.close();
    edge.emit({ event: 'reconcile' });
    expect(reconciles).toBe(1);
  });
});

const flush = (): Promise<void> => new Promise((resolve) => setTimeout(resolve, 0));

const inviteEvent = (upgrade_id: string): RtcEdgeEvent => ({
  event: 'direct_invite',
  link: `https://x/#o=${upgrade_id}`,
  upgrade_id,
  role: 'editor',
  expires_in_ms: 1000,
});

describe('pedidos de convite/resposta ao edge', () => {
  it('erro sem relação com o pedido (convite expirado, convidado recusado) não o rejeita', async () => {
    const edge = new FakeEdge();
    const pending = requestDirectInvite(edge, 'editor');
    await flush();
    edge.emit({ event: 'error', code: COLLAB_RTC_EDGE.ERROR_INVITE_EXPIRED, message: 'u0' });
    edge.emit({ event: 'error', code: 'direct_refused', message: 'recusado' });
    edge.emit(inviteEvent('u1'));
    await expect(pending).resolves.toMatchObject({ upgradeId: 'u1' });
  });

  it('erro de comando (`direct_failed`) rejeita o pedido pendente', async () => {
    const edge = new FakeEdge();
    const pending = submitDirectAnswer(edge, 'dbml-answer:x');
    await flush();
    edge.emit({ event: 'error', code: 'direct_failed', message: 'convite já usado' });
    await expect(pending).rejects.toMatchObject({ code: 'direct_failed', message: 'convite já usado' });
  });

  it('serializa pedidos concorrentes: cada um recebe o próprio convite de uso único', async () => {
    const edge = new FakeEdge();
    const first = requestDirectInvite(edge, 'editor');
    const second = requestDirectInvite(edge, 'viewer');
    await flush();
    expect(edge.sent).toHaveLength(1);
    edge.emit(inviteEvent('u1'));
    await expect(first).resolves.toMatchObject({ upgradeId: 'u1' });
    await flush();
    expect(edge.sent).toHaveLength(2);
    edge.emit(inviteEvent('u2'));
    await expect(second).resolves.toMatchObject({ upgradeId: 'u2' });
  });

  it('falha de um pedido não trava a fila', async () => {
    const edge = new FakeEdge();
    const first = submitDirectAnswer(edge, 'ruim');
    const second = requestDirectInvite(edge, 'editor');
    await flush();
    edge.emit({ event: 'error', code: 'direct_failed', message: 'x' });
    await expect(first).rejects.toBeDefined();
    await flush();
    edge.emit(inviteEvent('u3'));
    await expect(second).resolves.toMatchObject({ upgradeId: 'u3' });
  });
});
