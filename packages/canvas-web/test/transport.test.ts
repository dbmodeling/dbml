// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AgentEvent } from '../src/acp-protocol';
import { SESSION_TOKEN, TRANSPORT_COMMAND, TRANSPORT_ERROR, TRANSPORT_HTTP } from '../src/constants';
import { RECONNECT_MAX_MS, WebSocketTransport, reconnectDelay, resolveSessionToken } from '../src/transport';
import type { DocumentMetadata, TextPatch } from '../src/types';

class FakeSocket {
  static OPEN = 1;
  static instances: FakeSocket[] = [];
  readyState = 0;
  sent: Array<{ type: string; payload: Record<string, unknown>; id: number }> = [];
  onopen: (() => void) | null = null;
  onclose: ((e?: CloseEvent) => void) | null = null;
  onmessage: ((e: { data: string }) => void) | null = null;
  constructor(public url: string) {
    FakeSocket.instances.push(this);
  }
  send(data: string) {
    this.sent.push(JSON.parse(data));
  }
  /** Mensagem do servidor para o transporte. */
  receive(msg: unknown) {
    this.onmessage?.({ data: JSON.stringify(msg) });
  }
  close(code?: number) {
    this.readyState = 3;
    this.onclose?.(code === undefined ? undefined : ({ code } as CloseEvent));
  }
  open() {
    this.readyState = 1;
    this.onopen?.();
  }
}

function setHidden(hidden: boolean) {
  Object.defineProperty(document, 'hidden', { configurable: true, get: () => hidden });
  document.dispatchEvent(new Event('visibilitychange'));
}

describe('reconnectDelay', () => {
  it('cresce exponencialmente com jitter e respeita o teto de 30 s', () => {
    expect(reconnectDelay(0, () => 0)).toBe(500);
    expect(reconnectDelay(0, () => 1)).toBe(1000);
    expect(reconnectDelay(2, () => 1)).toBe(4000);
    expect(reconnectDelay(50, () => 1)).toBe(RECONNECT_MAX_MS);
    expect(reconnectDelay(50, () => 0)).toBe(RECONNECT_MAX_MS / 2);
  });
});

describe('WebSocketTransport reconexão', () => {
  beforeEach(() => {
    FakeSocket.instances = [];
    vi.useFakeTimers();
    vi.stubGlobal('WebSocket', FakeSocket);
    vi.spyOn(Math, 'random').mockReturnValue(1);
    setHidden(false);
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  it('usa backoff crescente e zera o contador ao reconectar', () => {
    new WebSocketTransport('ws://x/ws');
    FakeSocket.instances[0].close();
    vi.advanceTimersByTime(999);
    expect(FakeSocket.instances).toHaveLength(1);
    vi.advanceTimersByTime(1);
    expect(FakeSocket.instances).toHaveLength(2);
    FakeSocket.instances[1].close();
    vi.advanceTimersByTime(1999);
    expect(FakeSocket.instances).toHaveLength(2);
    vi.advanceTimersByTime(1);
    expect(FakeSocket.instances).toHaveLength(3);
    FakeSocket.instances[2].open();
    FakeSocket.instances[2].close();
    vi.advanceTimersByTime(1000);
    expect(FakeSocket.instances).toHaveLength(4);
  });

  describe('agente ACP sem conexão', () => {
    const listen = () => {
      const events: AgentEvent[] = [];
      const t = new WebSocketTransport('ws://x/ws');
      t.onAcpEvent((e) => events.push(e));
      const ws = FakeSocket.instances[0];
      ws.open();
      return { t, ws, events };
    };

    it('queda do socket mostra Disconnected no painel', () => {
      const { ws, events } = listen();
      ws.close();
      expect(events).toEqual([{ type: 'stateChanged', state: 'disconnected' }]);
    });

    it('comando sem conexão vira erro local em vez de sumir', () => {
      const { t, ws, events } = listen();
      ws.close();
      events.length = 0;
      t.sendAcpCommand({ type: 'listAgents' });
      expect(events).toEqual([{ type: 'error', message: TRANSPORT_ERROR.ACP_OFFLINE }]);
      expect(ws.sent).toEqual([]);
    });
  });

  describe('versão do documento (#51)', () => {
    const patch: TextPatch = {
      range: { start: { line: 0, character: 0 }, end: { line: 0, character: 0 } },
      byte_start: 0,
      byte_end: 0,
      new_text: 'x',
      expected_source: 'a',
      expected_file: 'f.dbml',
    };
    const connected = () => {
      const t = new WebSocketTransport('ws://x/ws');
      const ws = FakeSocket.instances[0];
      ws.open();
      return { t, ws };
    };
    const lastSent = (ws: FakeSocket) => ws.sent[ws.sent.length - 1];

    it('envia a versão recebida em init como base_version e adota a versão devolvida no result', async () => {
      const { t, ws } = connected();
      ws.receive({ type: 'init', source: 'a', version: 4, documentId: 'f.dbml' });
      const first = t.sendPatch(patch);
      expect(lastSent(ws).payload.base_version).toBe(4);
      ws.receive({ type: 'result', id: lastSent(ws).id, version: 5 });
      await first;
      void t.sendPatch(patch).catch(() => {});
      expect(lastSent(ws).payload.base_version).toBe(5);
    });

    it('saveDocument também leva base_version', () => {
      const { t, ws } = connected();
      ws.receive({ type: 'init', source: 'a', version: 7 });
      void t.saveDocument('a', 'f.dbml').catch(() => {});
      expect(lastSent(ws)).toMatchObject({ type: 'save_document', payload: { base_version: 7, expected_source: 'a' } });
    });

    it('update e external_change avançam a versão; versão mais velha não a faz recuar', () => {
      const { t, ws } = connected();
      ws.receive({ type: 'init', source: 'a', version: 1 });
      ws.receive({ type: 'update', source: 'b', version: 3 });
      ws.receive({ type: 'external_change', source: 'c', version: 6 });
      ws.receive({ type: 'result', id: 99, version: 5 }); // resposta atrasada
      void t.sendPatch(patch).catch(() => {});
      expect(lastSent(ws).payload.base_version).toBe(6);
    });

    it('init de uma nova conexão substitui a versão (servidor reiniciado)', () => {
      const { t, ws } = connected();
      ws.receive({ type: 'init', source: 'a', version: 40 });
      ws.close();
      vi.advanceTimersByTime(1000);
      const second = FakeSocket.instances[1];
      second.open();
      second.receive({ type: 'init', source: 'a', version: 1 });
      void t.sendPatch(patch).catch(() => {});
      expect(lastSent(second).payload.base_version).toBe(1);
    });

    it('sem versão conhecida recusa o patch em vez de enviá-lo às cegas', async () => {
      const { t, ws } = connected();
      await expect(t.sendPatch(patch)).rejects.toThrow(/not synced/i);
      expect(ws.sent).toHaveLength(0);
    });

    it('patch_rejected ressincroniza pelo callback de update e o erro do result continua chegando', async () => {
      const { t, ws } = connected();
      const updates: Array<{ source: string; layout: unknown; meta?: DocumentMetadata }> = [];
      t.onDocumentUpdated((source, layout, meta) => updates.push({ source, layout, meta }));
      ws.receive({ type: 'init', source: 'a', version: 2, documentId: 'f.dbml' });
      updates.length = 0;

      const sending = t.sendPatch(patch);
      const id = lastSent(ws).id;
      ws.receive({
        type: 'patch_rejected', source: 'outro', layout: { tables: {} }, version: 3, documentId: 'f.dbml', title: 'f.dbml', saved: true,
      });
      ws.receive({ type: 'result', id, error: 'Document version changed' });

      await expect(sending).rejects.toThrow(/version changed/);
      expect(updates).toHaveLength(1);
      expect(updates[0].source).toBe('outro');
      expect(updates[0].layout).toEqual({ tables: {} });
      expect(updates[0].meta).toMatchObject({ version: 3, documentId: 'f.dbml' });
      // a próxima edição já parte da versão corrente
      void t.sendPatch(patch).catch(() => {});
      expect(lastSent(ws).payload.base_version).toBe(3);
    });
  });

  it('não agenda tentativas com a aba oculta e reconecta ao voltar', () => {
    new WebSocketTransport('ws://x/ws');
    setHidden(true);
    FakeSocket.instances[0].close();
    vi.advanceTimersByTime(120_000);
    expect(FakeSocket.instances).toHaveLength(1);
    setHidden(false);
    expect(FakeSocket.instances).toHaveLength(2);
  });
});

describe('WebSocketTransport fila offline (#75)', () => {
  beforeEach(() => {
    FakeSocket.instances = [];
    vi.useFakeTimers();
    vi.stubGlobal('WebSocket', FakeSocket);
    vi.spyOn(Math, 'random').mockReturnValue(1);
    setHidden(false);
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  it('enfileira patches offline e envia ao reconectar quando o servidor não mudou', async () => {
    const t = new WebSocketTransport('ws://x/ws');
    const ws1 = FakeSocket.instances[0];
    ws1.open();
    ws1.receive({ type: 'init', source: 'Table a { id int }', version: 1, documentId: 'f.dbml' });
    ws1.close();

    const p = t.sendPatch({
      range: { start: { line: 0, character: 0 }, end: { line: 0, character: 18 } },
      byte_start: 0,
      byte_end: 18,
      new_text: 'Table b { id int }',
      expected_source: 'Table a { id int }',
      expected_file: 'f.dbml',
    });

    vi.advanceTimersByTime(1000);
    const ws2 = FakeSocket.instances[1];
    ws2.open();
    ws2.receive({ type: 'init', source: 'Table a { id int }', version: 1, documentId: 'f.dbml' });

    expect(ws2.sent).toHaveLength(1);
    expect(ws2.sent[0]).toMatchObject({ type: 'apply_patch', payload: { base_version: 1, new_text: 'Table b { id int }' } });
    ws2.receive({ type: 'result', id: ws2.sent[0].id, version: 2 });
    await expect(p).resolves.toBeUndefined();
    t.close();
  });

  it('rejeita fila offline se o documento mudou no servidor durante a desconexão', async () => {
    const t = new WebSocketTransport('ws://x/ws');
    const ws1 = FakeSocket.instances[0];
    ws1.open();
    ws1.receive({ type: 'init', source: 'Table a { id int }', version: 1, documentId: 'f.dbml' });
    ws1.close();

    const p = t.sendPatch({
      range: { start: { line: 0, character: 0 }, end: { line: 0, character: 18 } },
      byte_start: 0,
      byte_end: 18,
      new_text: 'Table b { id int }',
      expected_source: 'Table a { id int }',
      expected_file: 'f.dbml',
    });

    vi.advanceTimersByTime(1000);
    const ws2 = FakeSocket.instances[1];
    ws2.open();
    ws2.receive({ type: 'init', source: 'Table external { id int }', version: 2, documentId: 'f.dbml' });

    await expect(p).rejects.toThrow(/changed while offline/i);
    t.close();
  });
});

describe('WebSocketTransport autenticação de sessão (#13)', () => {
  const clearToken = () => {
    delete (window as unknown as Record<string, unknown>)[SESSION_TOKEN.GLOBAL_NAME];
    sessionStorage.removeItem(SESSION_TOKEN.STORAGE_KEY);
    window.history.replaceState(null, '', '/');
  };

  beforeEach(() => {
    FakeSocket.instances = [];
    vi.useFakeTimers();
    vi.stubGlobal('WebSocket', FakeSocket);
    vi.spyOn(Math, 'random').mockReturnValue(1);
    setHidden(false);
    clearToken();
  });
  afterEach(() => {
    clearToken();
    vi.useRealTimers();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  it('lê ?token= da URL inicial uma vez, salva em memória/sessionStorage e limpa via replaceState', () => {
    window.history.replaceState(null, '', '/?foo=1&token=segredo123#sec');
    expect(resolveSessionToken()).toBe('segredo123');
    expect(window.location.search).toBe('?foo=1');
    expect(window.location.hash).toBe('#sec');
    expect(sessionStorage.getItem(SESSION_TOKEN.STORAGE_KEY)).toBe('segredo123');
    expect((window as unknown as Record<string, unknown>)[SESSION_TOKEN.GLOBAL_NAME]).toBe('segredo123');
  });

  it('abre /ws sem ?token= e envia auth como primeira mensagem em onopen e ao reconectar', () => {
    window.history.replaceState(null, '', '/?token=tok-abc');
    const t = new WebSocketTransport('ws://127.0.0.1:3000/ws');
    const ws1 = FakeSocket.instances[0];
    expect(ws1.url).toBe('ws://127.0.0.1:3000/ws');
    expect(ws1.sent).toHaveLength(0);

    ws1.open();
    expect(ws1.sent[0]).toEqual({
      type: TRANSPORT_COMMAND.AUTH,
      payload: { token: 'tok-abc' },
    });

    ws1.close();
    vi.advanceTimersByTime(1000);
    const ws2 = FakeSocket.instances[1];
    expect(ws2.url).toBe('ws://127.0.0.1:3000/ws');
    ws2.open();
    expect(ws2.sent[0]).toEqual({
      type: TRANSPORT_COMMAND.AUTH,
      payload: { token: 'tok-abc' },
    });
    t.close();
  });

  it('não tenta reconectar quando o servidor fecha com 4401 (Unauthorized)', () => {
    const t = new WebSocketTransport('ws://127.0.0.1:3000/ws', 'tok-errado');
    const ws = FakeSocket.instances[0];
    ws.open();
    ws.close(SESSION_TOKEN.WS_CLOSE_UNAUTHORIZED);
    vi.advanceTimersByTime(60_000);
    expect(FakeSocket.instances).toHaveLength(1);
    t.close();
  });

  it('envia X-DBML-Token no cabeçalho de /api/* sem pôr token na URL', async () => {
    sessionStorage.setItem(SESSION_TOKEN.STORAGE_KEY, 'tok-api');
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => ({ server: 'Postgres', schemas: [] }),
    });
    vi.stubGlobal('fetch', fetchMock);

    const t = new WebSocketTransport('ws://127.0.0.1:3000/ws');
    await t.testConnection({ dialect: 'postgres' } as never);
    expect(fetchMock).toHaveBeenCalledTimes(1);
    const [url, init] = fetchMock.mock.calls[0] as [string, RequestInit];
    expect(url).toBe(TRANSPORT_HTTP.INTROSPECT_TEST_URL);
    expect(url).not.toContain('token=');
    expect((init.headers as Record<string, string>)[SESSION_TOKEN.HEADER_NAME]).toBe('tok-api');
    t.close();
  });
});
